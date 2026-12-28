//! WhatsApp Status (24-hour stories) worker logic: receiving live and synced
//! statuses, computing safe audiences from synced `status_privacy`, auto-fetching
//! image attachments, lazily fetching videos on demand, posting text/image
//! statuses, marking viewed, revoking own posts, and pruning expired rows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use whatsapp_rust::MessageId;
use whatsapp_rust::download::MediaType;
use whatsapp_rust::features::{StatusPrivacySetting, StatusSendOptions};
use whatsapp_rust::prelude::{Client, Jid, wa};
use whatsapp_rust::types::message::MessageInfo;
use whatsapp_rust::wacore::download::Downloadable;
use whatsapp_rust::waproto::protobuf::{EnumValue, Enumeration as _, Message as _};

use super::{
    BaseMessage, Command, Event, Worker, download_attachment, encode_jpeg, thumbnail_jpeg,
    upload_media,
};
use crate::model::ATTACHMENT_DOWNLOAD_LIMIT;
use crate::status::{STATUS_TTL_SECS, StatusAudienceSummary, StatusFont, StatusKind, StatusPost};

/// How often the worker prunes expired status updates from the archive and cache.
const PRUNE_EVERY: Duration = Duration::from_secs(5 * 60);

/// Maximum byte size accepted for a status photo before encoding.
const MAX_STATUS_IMAGE_BYTES: u64 = 25 * 1024 * 1024;

/// In-flight status media downloads, keyed by cache path string so duplicate
/// deliveries do not spawn concurrent downloads to the same file.
fn in_flight_downloads() -> &'static Mutex<HashSet<PathBuf>> {
    static SET: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

struct DownloadGuard(PathBuf);
impl Drop for DownloadGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = in_flight_downloads().lock() {
            set.remove(&self.0);
        }
    }
}

/// Persisted audience stored with our own posted statuses so a revoke sends
/// with the exact `StatusPrivacySetting` and recipient list used at post time.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredAudience {
    setting: String,
    recipients: Vec<String>,
}

fn encode_stored_audience(setting: StatusPrivacySetting, recipients: &[String]) -> Vec<String> {
    let tag = match setting {
        StatusPrivacySetting::AllowList => "allowlist",
        StatusPrivacySetting::DenyList => "denylist",
        _ => "contacts",
    };
    let payload = StoredAudience {
        setting: tag.to_owned(),
        recipients: recipients.to_vec(),
    };
    match serde_json::to_string(&payload) {
        Ok(json) => vec![format!("__zeus_audience_v1:{json}")],
        Err(_) => recipients.to_vec(),
    }
}

fn decode_stored_audience(raw: &[String]) -> Option<(StatusPrivacySetting, Vec<String>)> {
    if raw.len() == 1
        && let Some(json) = raw[0].strip_prefix("__zeus_audience_v1:")
        && let Ok(parsed) = serde_json::from_str::<StoredAudience>(json)
    {
        let setting = match parsed.setting.as_str() {
            "allowlist" => StatusPrivacySetting::AllowList,
            "denylist" => StatusPrivacySetting::DenyList,
            "contacts" => StatusPrivacySetting::Contacts,
            _ => return None,
        };
        return Some((setting, parsed.recipients));
    }
    None
}

/// A collision-resistant filename stem derived from `(author, id)`.
fn safe_stem(author: &str, id: &str) -> String {
    let prefix: String = id
        .chars()
        .take(24)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut hasher = Sha256::new();
    hasher.update(author.as_bytes());
    hasher.update(b":");
    hasher.update(id.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}-{hex}")
}

fn extension_for_mime(mime: Option<&str>, fallback: &str) -> &'static str {
    match mime.unwrap_or_default() {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/jpeg" | "image/jpg" => "jpg",
        "video/mp4" => "mp4",
        _ => match fallback {
            "png" => "png",
            "webp" => "webp",
            "mp4" => "mp4",
            _ => "jpg",
        },
    }
}

fn font_to_proto(font: StatusFont) -> wa::message::extended_text_message::FontType {
    use wa::message::extended_text_message::FontType;
    match font {
        StatusFont::System => FontType::SYSTEM,
        StatusFont::SystemText => FontType::SYSTEM_TEXT,
        StatusFont::Script => FontType::FB_SCRIPT,
        StatusFont::Bold => FontType::SYSTEM_BOLD,
        StatusFont::MorningBreeze => FontType::MORNINGBREEZE_REGULAR,
        StatusFont::Calistoga => FontType::CALISTOGA_REGULAR,
        StatusFont::Exo2 => FontType::EXO2_EXTRABOLD,
        StatusFont::CourierPrime => FontType::COURIERPRIME_BOLD,
    }
}

fn classify_status(base: &wa::Message) -> (StatusKind, Option<Vec<u8>>) {
    if let Some(ext) = base.extended_text_message.as_option()
        && let Some(text) = ext.text.as_deref()
        && !text.is_empty()
    {
        let background_argb = ext
            .background_argb
            .unwrap_or(crate::status::TEXT_BACKGROUNDS[0]);
        let font = ext
            .font
            .map(|f| StatusFont::from_proto_i32(f.to_i32()))
            .unwrap_or_default();
        return (
            StatusKind::Text {
                text: text.to_owned(),
                background_argb,
                font,
            },
            None,
        );
    }
    if let Some(text) = base.conversation.as_deref()
        && !text.is_empty()
    {
        return (
            StatusKind::Text {
                text: text.to_owned(),
                background_argb: crate::status::TEXT_BACKGROUNDS[0],
                font: StatusFont::System,
            },
            None,
        );
    }
    if let Some(image) = base.image_message.as_option() {
        return (
            StatusKind::Image {
                caption: image.caption.clone().filter(|c| !c.trim().is_empty()),
                mime: image.mimetype.clone(),
            },
            image.jpeg_thumbnail.clone(),
        );
    }
    if let Some(video) = base.video_message.as_option() {
        return (
            StatusKind::Video {
                caption: video.caption.clone().filter(|c| !c.trim().is_empty()),
                duration: video.seconds,
                mime: video.mimetype.clone(),
            },
            video.jpeg_thumbnail.clone(),
        );
    }
    (StatusKind::Unsupported, None)
}

/// Rejects actions with custom lists selected or `modes` entries that are
/// unknown, multiple, or contradict `action.mode`.
fn validate_legacy_mode(
    action: &wa::sync_action_value::StatusPrivacyAction,
) -> Result<wa::sync_action_value::status_privacy_action::StatusDistributionMode, StatusAudienceSummary>
{
    if action
        .custom_lists
        .iter()
        .any(|list| list.is_selected == Some(true))
    {
        return Err(StatusAudienceSummary::Unsupported {
            reason: "Custom status lists are not supported yet. Post from your phone.".to_owned(),
        });
    }
    let Some(raw_mode) = action.mode else {
        return Err(StatusAudienceSummary::Unsupported {
            reason: "Your status privacy setting is incomplete. Post from your phone.".to_owned(),
        });
    };
    let mode = match raw_mode {
        EnumValue::Known(mode) => mode,
        _ => {
            return Err(StatusAudienceSummary::Unsupported {
                reason: "Your phone uses an unsupported status privacy mode. Post from your phone."
                    .to_owned(),
            });
        }
    };
    for extra in &action.modes {
        match extra {
            EnumValue::Known(entry) if *entry == mode => {}
            _ => {
                return Err(StatusAudienceSummary::Unsupported {
                    reason: "Your phone uses a custom status audience list. Post from your phone."
                        .to_owned(),
                });
            }
        }
    }
    Ok(mode)
}

/// Evaluates the phone's synced `StatusPrivacyAction` without ever assuming
/// unknown, empty, or newer multi-list modes mean "all contacts".
pub(super) fn summarize_audience(
    action: Option<&wa::sync_action_value::StatusPrivacyAction>,
) -> StatusAudienceSummary {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
    let Some(action) = action else {
        return StatusAudienceSummary::Unknown;
    };
    let mode = match validate_legacy_mode(action) {
        Ok(mode) => mode,
        Err(summary) => return summary,
    };
    match mode {
        Mode::CONTACTS => StatusAudienceSummary::Contacts,
        Mode::ALLOW_LIST => StatusAudienceSummary::AllowList {
            count: action.user_jid.len(),
        },
        Mode::DENY_LIST => StatusAudienceSummary::DenyList {
            count: action.user_jid.len(),
        },
        Mode::CLOSE_FRIENDS => StatusAudienceSummary::Unsupported {
            reason: "Close Friends status lists are not supported yet. Post from your phone."
                .to_owned(),
        },
        Mode::CUSTOM_LIST => StatusAudienceSummary::Unsupported {
            reason: "Custom status lists are not supported yet. Post from your phone.".to_owned(),
        },
        _ => StatusAudienceSummary::Unsupported {
            reason: "Your phone uses an unsupported status privacy mode. Post from your phone."
                .to_owned(),
        },
    }
}

fn is_user_jid(jid: &Jid) -> bool {
    jid.is_pn() || jid.is_lid()
}

/// Computes the explicit `(StatusPrivacySetting, Vec<Jid>)` required by
/// `whatsapp-rust`'s `Client::status()` API. Fails closed if privacy is unknown,
/// uses an unsupported mode, or has an unmapped entry in a deny list.
fn resolve_audience_recipients(
    action: Option<&wa::sync_action_value::StatusPrivacyAction>,
    known_contacts: &[String],
    self_ids: &HashSet<String>,
    canonical: &dyn Fn(&str) -> String,
    extra_denied: &HashSet<String>,
) -> Result<(StatusPrivacySetting, Vec<Jid>), String> {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
    let Some(action) = action else {
        return Err(
            "Status privacy hasn't synced from your phone yet. Reconnect or open WhatsApp on your phone, then try again."
                .to_owned(),
        );
    };
    let mode = match validate_legacy_mode(action) {
        Ok(mode) => mode,
        Err(summary) => return Err(summary.label()),
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<Jid> = Vec::new();
    let mut push_id = |raw: &str| {
        let canon = canonical(raw);
        if self_ids.contains(&canon) || self_ids.contains(raw) {
            return;
        }
        let Ok(jid) = canon.parse::<Jid>() else {
            return;
        };
        if !is_user_jid(&jid) {
            return;
        }
        let non_ad = jid.to_non_ad();
        let key = non_ad.to_string();
        if seen.insert(key) {
            out.push(non_ad);
        }
    };
    let setting = match mode {
        Mode::ALLOW_LIST => {
            for id in &action.user_jid {
                push_id(id);
            }
            StatusPrivacySetting::AllowList
        }
        Mode::DENY_LIST => {
            let mut denied: HashSet<String> = extra_denied.clone();
            for id in &action.user_jid {
                let canon = canonical(id);
                denied.insert(id.clone());
                denied.insert(canon);
            }
            for id in known_contacts {
                let canon = canonical(id);
                if denied.contains(id) || denied.contains(&canon) {
                    continue;
                }
                push_id(&canon);
            }
            StatusPrivacySetting::DenyList
        }
        Mode::CONTACTS => {
            for id in known_contacts {
                push_id(id);
            }
            StatusPrivacySetting::Contacts
        }
        Mode::CLOSE_FRIENDS => {
            return Err(
                "Close Friends status lists are not supported yet. Post from your phone."
                    .to_owned(),
            );
        }
        Mode::CUSTOM_LIST => {
            return Err(
                "Custom status lists are not supported yet. Post from your phone.".to_owned(),
            );
        }
        _ => {
            return Err(
                "Your phone uses an unsupported status privacy mode. Post from your phone."
                    .to_owned(),
            );
        }
    };
    if out.is_empty() {
        return Err(
            "No eligible contacts found for your current status privacy setting.".to_owned(),
        );
    }
    Ok((setting, out))
}

fn spawn_status_download(
    client: Arc<Client>,
    id: String,
    downloadable: Box<dyn Downloadable + Send + Sync>,
    dir: PathBuf,
    path: PathBuf,
    limit: u64,
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    is_video: bool,
) {
    if let Ok(mut set) = in_flight_downloads().lock() {
        if !set.insert(path.clone()) {
            return;
        }
    }
    tokio::spawn(async move {
        let _guard = DownloadGuard(path.clone());
        if let Err(error) = tokio::fs::create_dir_all(&dir).await {
            if is_video {
                let _ = commands.send(Command::StatusVideoReady {
                    id,
                    result: Err(error.to_string()),
                });
            }
            return;
        }
        let result = download_attachment(&client, downloadable.as_ref(), &dir, &path, limit).await;
        if is_video {
            let _ = commands.send(Command::StatusVideoReady { id, result });
        } else if let Ok(saved) = result {
            let _ = commands.send(Command::StatusMediaReady { id, path: saved });
        } else if let Err(error) = result {
            log::debug!("status image download skipped: {error}");
        }
    });
}

impl Worker {
    pub(super) fn emit_statuses(&self) {
        let now = crate::util::now();
        match self.archive.statuses(now) {
            Ok(list) => self.emit(Event::Statuses(list)),
            Err(error) => log::warn!("could not read statuses: {error}"),
        }
    }

    pub(super) fn emit_status_privacy(&self) {
        let summary = self
            .client
            .as_ref()
            .map(|client| {
                let audience = client.status().audience();
                summarize_audience(audience.as_deref())
            })
            .unwrap_or(StatusAudienceSummary::Unknown);
        self.emit(Event::StatusPrivacy(summary));
    }

    pub(super) fn prune_statuses(&mut self) {
        if self.statuses_pruned.elapsed() < PRUNE_EVERY {
            return;
        }
        self.statuses_pruned = Instant::now();
        let now = crate::util::now();
        match self.archive.prune_expired_statuses(now) {
            Ok((deleted, paths)) => {
                for path in paths {
                    let _ = std::fs::remove_file(path);
                }
                if deleted > 0 {
                    self.emit_statuses();
                }
            }
            Err(error) => log::warn!("could not prune expired statuses: {error}"),
        }
    }

    pub(super) fn ingest_status(&mut self, message: &Arc<wa::Message>, info: &MessageInfo) {
        let base = message.base_message();
        let from_me = info.source.is_from_me;
        let sender = if from_me {
            self.me()
        } else {
            self.canonical(&info.source.sender)
        };
        // Handle revokes of status updates only when the sender owns the post.
        if let Some(protocol) = base.protocol_message.as_option()
            && protocol.r#type == Some(wa::message::protocol_message::Type::REVOKE)
            && let Some(target) = protocol.key.as_option().and_then(|key| key.id.as_deref())
        {
            let allowed = self
                .archive
                .status_detail(target)
                .ok()
                .flatten()
                .is_some_and(|(existing, _, _)| {
                    (from_me && existing.from_me)
                        || (!from_me && !existing.from_me && existing.author == sender)
                });
            if allowed {
                if let Ok(Some(path)) = self.archive.delete_status(target) {
                    let _ = std::fs::remove_file(path);
                }
                self.emit_statuses();
            }
            return;
        }
        let now = crate::util::now();
        let timestamp = info.timestamp.as_secs();
        let expires_at = timestamp + STATUS_TTL_SECS;
        if expires_at <= now {
            return;
        }
        let author = sender;
        let author_name = (!info.push_name.is_empty()).then(|| info.push_name.to_string());
        let id = info.id.to_string();
        let (kind, thumbnail) = classify_status(base);
        if matches!(kind, StatusKind::Unsupported) {
            return;
        }
        let post = StatusPost {
            id: id.clone(),
            author: author.clone(),
            author_name,
            from_me,
            timestamp,
            expires_at,
            kind: kind.clone(),
            media_path: None,
            thumbnail,
            viewed: from_me,
        };
        let raw = message.encode_to_vec();
        if let Err(error) = self.archive.upsert_status(&post, Some(&raw), None) {
            log::warn!("could not store status update: {error}");
            return;
        }
        // Automatically download status photos; videos wait for `FetchStatusVideo`.
        if let StatusKind::Image { mime, .. } = &kind
            && let Some(client) = self.client.clone()
            && let Some(image) = base.image_message.as_option()
        {
            let ext = extension_for_mime(mime.as_deref(), "jpg");
            let dir = self.dirs.status_cache_dir();
            let path = dir.join(format!("{}.{ext}", safe_stem(&author, &id)));
            if !path.exists() {
                spawn_status_download(
                    client,
                    id,
                    Box::new(image.clone()),
                    dir,
                    path,
                    ATTACHMENT_DOWNLOAD_LIMIT,
                    self.commands.clone(),
                    false,
                );
            } else {
                let _ = self.archive.set_status_media_path(&id, &path);
            }
        }
        self.emit_statuses();
    }

    /// Stores statuses included in `HistorySync.status_v3_messages` (`INITIAL_STATUS_V3`).
    pub(super) fn ingest_history_statuses(&mut self, entries: Vec<wa::WebMessageInfo>) {
        if entries.is_empty() {
            return;
        }
        let now = crate::util::now();
        let mut changed = false;
        for entry in entries {
            let Some(key) = entry.key.as_option() else {
                continue;
            };
            let Some(id) = key.id.clone().filter(|id| !id.is_empty()) else {
                continue;
            };
            let Some(message) = entry.message.as_option() else {
                continue;
            };
            let timestamp = entry.message_timestamp.unwrap_or(0) as i64;
            let expires_at = timestamp + STATUS_TTL_SECS;
            if timestamp <= 0 || expires_at <= now {
                continue;
            }
            let base = message.base_message();
            let (kind, thumbnail) = classify_status(base);
            if matches!(kind, StatusKind::Unsupported) {
                continue;
            }
            let from_me = key.from_me.unwrap_or(false);
            let author = if from_me {
                self.me()
            } else if let Some(participant) = key
                .participant
                .as_deref()
                .or(entry.participant.as_deref())
            {
                self.canonical_str(participant)
            } else {
                continue;
            };
            let author_name = entry.push_name.clone().filter(|name| !name.is_empty());
            let already_viewed = from_me || entry.status_already_viewed.unwrap_or(false);
            let post = StatusPost {
                id: id.clone(),
                author: author.clone(),
                author_name,
                from_me,
                timestamp,
                expires_at,
                kind: kind.clone(),
                media_path: None,
                thumbnail,
                viewed: already_viewed,
            };
            let raw = message.encode_to_vec();
            if self.archive.upsert_status(&post, Some(&raw), None).is_ok() {
                changed = true;
                if let StatusKind::Image { mime, .. } = &kind
                    && let Some(client) = self.client.clone()
                    && let Some(image) = base.image_message.as_option()
                {
                    let ext = extension_for_mime(mime.as_deref(), "jpg");
                    let dir = self.dirs.status_cache_dir();
                    let path = dir.join(format!("{}.{ext}", safe_stem(&author, &id)));
                    if !path.exists() {
                        spawn_status_download(
                            client,
                            id,
                            Box::new(image.clone()),
                            dir,
                            path,
                            ATTACHMENT_DOWNLOAD_LIMIT,
                            self.commands.clone(),
                            false,
                        );
                    } else {
                        let _ = self.archive.set_status_media_path(&id, &path);
                    }
                }
            }
        }
        if changed {
            self.emit_statuses();
        }
    }

    pub(super) fn status_media_ready(&mut self, id: String, path: PathBuf) {
        if let Err(error) = self.archive.set_status_media_path(&id, &path) {
            log::warn!("could not record status media path: {error}");
            return;
        }
        self.emit_statuses();
    }

    pub(super) fn status_video_ready(&mut self, id: String, result: Result<PathBuf, String>) {
        match result {
            Ok(path) => self.status_media_ready(id, path),
            Err(error) => self.emit(Event::StatusVideoFailed { id, error }),
        }
    }

    pub(super) fn fetch_status_video(&mut self, id: String) {
        let Some(client) = self.client.clone() else {
            self.emit(Event::StatusVideoFailed {
                id,
                error: "Connect to WhatsApp to load this video.".to_owned(),
            });
            return;
        };
        let Ok(Some((post, Some(raw), _))) = self.archive.status_detail(&id) else {
            self.emit(Event::StatusVideoFailed {
                id,
                error: "This status is no longer available.".to_owned(),
            });
            return;
        };
        if let Some(existing) = post.media_path
            && existing.exists()
        {
            self.emit_statuses();
            return;
        }
        let mut slice = raw.as_slice();
        let Ok(message) = wa::Message::decode(&mut slice) else {
            self.emit(Event::StatusVideoFailed {
                id,
                error: "Could not read this status video.".to_owned(),
            });
            return;
        };
        let Some(video) = message.base_message().video_message.as_option() else {
            self.emit(Event::StatusVideoFailed {
                id,
                error: "This status has no video attached.".to_owned(),
            });
            return;
        };
        let dir = self.dirs.status_cache_dir();
        let path = dir.join(format!("{}.mp4", safe_stem(&post.author, &id)));
        // No automatic download limit for user-opened videos (matches ZapFast).
        spawn_status_download(
            client,
            id,
            Box::new(video.clone()),
            dir,
            path,
            u64::MAX,
            self.commands.clone(),
            true,
        );
    }

    pub(super) fn mark_status_viewed(&mut self, id: String) {
        let detail = self.archive.status_detail(&id).ok().flatten();
        let newly_viewed = self.archive.mark_status_viewed(&id).unwrap_or(false);
        if newly_viewed {
            self.emit_statuses();
        }
        if !newly_viewed {
            return;
        }
        let Some((post, _, _)) = detail else {
            return;
        };
        if post.from_me {
            return;
        }
        let (Some(client), Some(author)) = (self.client.clone(), Self::jid_of(&post.author)) else {
            return;
        };
        tokio::spawn(async move {
            let broadcast = Jid::status_broadcast();
            let ids = [id.as_str()];
            if let Err(error) = client.mark_as_read(&broadcast, Some(&author), &ids).await {
                log::debug!("status read receipt not sent: {error}");
            }
        });
    }

    fn current_audience_inputs(
        &self,
    ) -> Result<
        (
            Arc<Client>,
            Option<Arc<wa::sync_action_value::StatusPrivacyAction>>,
            Vec<String>,
            HashSet<String>,
            std::collections::HashMap<String, String>,
        ),
        String,
    > {
        let client = self
            .client
            .clone()
            .ok_or_else(|| "Connect to WhatsApp to post a status.".to_owned())?;
        let audience = client.status().audience();
        let contacts = self
            .archive
            .contacts()
            .map(|list| list.into_iter().map(|c| c.id).collect())
            .unwrap_or_default();
        let mut self_ids = HashSet::new();
        let me = self.me();
        if !me.is_empty() {
            self_ids.insert(me);
        }
        if let Some(pn) = &self.me_pn {
            self_ids.insert(pn.clone());
        }
        if let Some(lid) = &self.me_lid {
            self_ids.insert(lid.clone());
        }
        Ok((client, audience, contacts, self_ids, self.lid_to_pn.clone()))
    }

    pub(super) fn post_text_status(
        &mut self,
        text: String,
        background_argb: u32,
        font: StatusFont,
    ) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            self.emit(Event::StatusPosted(Err(
                "Write something before posting your status.".to_owned(),
            )));
            return;
        }
        let (client, audience, contacts, self_ids, lid_map) = match self.current_audience_inputs() {
            Ok(inputs) => inputs,
            Err(error) => {
                self.emit(Event::StatusPosted(Err(error)));
                return;
            }
        };
        let me = self.me();
        let me_name = self.me_name.clone();
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let outcome = async {
                let (setting, recipients) = resolve_with_lid_check(
                    &client,
                    audience.as_deref(),
                    &contacts,
                    &self_ids,
                    &lid_map,
                )
                .await?;
                let recipient_strings: Vec<String> =
                    recipients.iter().map(ToString::to_string).collect();
                let stored = encode_stored_audience(setting, &recipient_strings);
                let options = StatusSendOptions::default().with_privacy(setting);
                let sent = client
                    .status()
                    .send_text(
                        &text,
                        background_argb,
                        font_to_proto(font),
                        &recipients,
                        options,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                let now = crate::util::now();
                Ok((
                    StatusPost {
                        id: sent.message_id.to_string(),
                        author: me,
                        author_name: me_name,
                        from_me: true,
                        timestamp: now,
                        expires_at: now + STATUS_TTL_SECS,
                        kind: StatusKind::Text {
                            text,
                            background_argb,
                            font,
                        },
                        media_path: None,
                        thumbnail: None,
                        viewed: true,
                    },
                    stored,
                ))
            }
            .await;
            let _ = commands.send(Command::StatusPosted { result: outcome });
        });
    }

    pub(super) fn post_image_status(&mut self, path: PathBuf, caption: Option<String>) {
        let (client, audience, contacts, self_ids, lid_map) = match self.current_audience_inputs() {
            Ok(inputs) => inputs,
            Err(error) => {
                self.emit(Event::StatusPosted(Err(error)));
                return;
            }
        };
        let caption = caption
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty());
        let me = self.me();
        let me_name = self.me_name.clone();
        let dir = self.dirs.status_cache_dir();
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let outcome: Result<(StatusPost, Vec<String>), String> = async {
                let (setting, recipients) = resolve_with_lid_check(
                    &client,
                    audience.as_deref(),
                    &contacts,
                    &self_ids,
                    &lid_map,
                )
                .await?;
                let recipient_strings: Vec<String> =
                    recipients.iter().map(ToString::to_string).collect();
                let stored = encode_stored_audience(setting, &recipient_strings);
                let meta = tokio::fs::metadata(&path)
                    .await
                    .map_err(|error| format!("Could not read photo: {error}"))?;
                if meta.len() > MAX_STATUS_IMAGE_BYTES {
                    return Err(
                        "That photo is too large for a status update (max 25 MiB).".to_owned(),
                    );
                }
                let bytes = tokio::fs::read(&path)
                    .await
                    .map_err(|error| format!("Could not read photo: {error}"))?;
                let mime = mime_guess2::from_path(&path)
                    .first_or_octet_stream()
                    .to_string();
                let (mut jpeg, thumbnail) = tokio::task::spawn_blocking(move || {
                    let decoded = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
                    let jpeg = if mime == "image/jpeg" || mime == "image/jpg" {
                        bytes
                    } else {
                        encode_jpeg(&decoded, 88)?
                    };
                    let thumbnail = thumbnail_jpeg(&decoded).unwrap_or_default();
                    Ok::<_, String>((jpeg, thumbnail))
                })
                .await
                .map_err(|error| error.to_string())??;
                let upload = upload_media(&client, &mut jpeg, MediaType::Image)
                    .await
                    .map_err(|error| error.to_string())?;
                let options = StatusSendOptions::default().with_privacy(setting);
                let sent = client
                    .status()
                    .send_image(
                        upload,
                        thumbnail.clone(),
                        caption.as_deref(),
                        &recipients,
                        options,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                let id = sent.message_id.to_string();
                let cached = write_status_cache(&dir, &me, &id, &jpeg).await.ok();
                let now = crate::util::now();
                Ok((
                    StatusPost {
                        id,
                        author: me,
                        author_name: me_name,
                        from_me: true,
                        timestamp: now,
                        expires_at: now + STATUS_TTL_SECS,
                        kind: StatusKind::Image {
                            caption,
                            mime: Some("image/jpeg".to_owned()),
                        },
                        media_path: cached,
                        thumbnail: (!thumbnail.is_empty()).then_some(thumbnail),
                        viewed: true,
                    },
                    stored,
                ))
            }
            .await;
            let _ = commands.send(Command::StatusPosted { result: outcome });
        });
    }

    pub(super) fn status_posted(&mut self, result: Result<(StatusPost, Vec<String>), String>) {
        match result {
            Ok((post, recipients)) => {
                let id = post.id.clone();
                if let Err(error) = self.archive.upsert_status(&post, None, Some(&recipients)) {
                    log::warn!("could not save posted status: {error}");
                }
                self.emit_statuses();
                self.emit(Event::StatusPosted(Ok(id)));
            }
            Err(error) => {
                self.emit(Event::StatusPosted(Err(error)));
            }
        }
    }

    pub(super) fn revoke_status(&mut self, id: String) {
        let Some(client) = self.client.clone() else {
            self.emit(Event::Error(
                "Connect to WhatsApp to delete a status.".to_owned(),
            ));
            return;
        };
        let detail = self.archive.status_detail(&id).ok().flatten();
        let Some((post, _, stored_recipients)) = detail else {
            return;
        };
        if !post.from_me {
            return;
        }
        let Ok(message_id) = MessageId::new(&id) else {
            return;
        };
        let commands = self.commands.clone();
        let audience_inputs = self.current_audience_inputs();
        tokio::spawn(async move {
            let resolved = match stored_recipients {
                Some(ref list) if !list.is_empty() => {
                    if let Some((setting, raw_ids)) = decode_stored_audience(list) {
                        let parsed: Vec<Jid> = raw_ids
                            .iter()
                            .filter_map(|s| s.parse::<Jid>().ok())
                            .filter(is_user_jid)
                            .collect();
                        if !parsed.is_empty() {
                            Ok((setting, parsed))
                        } else {
                            Err("No saved recipients for this status.".to_owned())
                        }
                    } else {
                        let parsed: Vec<Jid> = list
                            .iter()
                            .filter_map(|s| s.parse::<Jid>().ok())
                            .filter(is_user_jid)
                            .collect();
                        if !parsed.is_empty() {
                            Ok((StatusPrivacySetting::Contacts, parsed))
                        } else {
                            Err("No saved recipients for this status.".to_owned())
                        }
                    }
                }
                _ => match audience_inputs {
                    Ok((client, audience, contacts, self_ids, lid_map)) => {
                        resolve_with_lid_check(
                            &client,
                            audience.as_deref(),
                            &contacts,
                            &self_ids,
                            &lid_map,
                        )
                        .await
                    }
                    Err(error) => Err(error),
                },
            };
            let result = match resolved {
                Ok((setting, recipients)) => {
                    let options = StatusSendOptions::default().with_privacy(setting);
                    client
                        .status()
                        .revoke(message_id, &recipients, options)
                        .await
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }
                Err(error) => Err(error),
            };
            let _ = commands.send(Command::StatusRevoked { id, result });
        });
    }

    pub(super) fn status_revoked(&mut self, id: String, result: Result<(), String>) {
        match result {
            Ok(()) => {
                if let Ok(Some(path)) = self.archive.delete_status(&id) {
                    let _ = std::fs::remove_file(path);
                }
                self.emit_statuses();
            }
            Err(error) => {
                self.emit(Event::Error(format!("Could not delete status: {error}")));
            }
        }
    }
}

/// Resolves LID/PN aliases for any `DENY_LIST` entries asynchronously via
/// `client.get_lid_pn_entry` so an unmapped `@lid` cannot accidentally bypass
/// the deny list. Fails closed if a deny-list `@lid` cannot be mapped.
async fn resolve_with_lid_check(
    client: &Client,
    action: Option<&wa::sync_action_value::StatusPrivacyAction>,
    known_contacts: &[String],
    self_ids: &HashSet<String>,
    lid_map: &std::collections::HashMap<String, String>,
) -> Result<(StatusPrivacySetting, Vec<Jid>), String> {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
    let mut extra_denied = HashSet::new();
    if let Some(action) = action
        && matches!(validate_legacy_mode(action), Ok(Mode::DENY_LIST))
    {
        for raw in &action.user_jid {
            let Ok(jid) = raw.parse::<Jid>() else {
                return Err(
                    "Your status deny list contains an unrecognized entry. Post from your phone."
                        .to_owned(),
                );
            };
            extra_denied.insert(jid.to_non_ad_string());
            if jid.is_lid() {
                if let Some(pn) = lid_map.get(jid.user_base()) {
                    extra_denied.insert(format!("{pn}@s.whatsapp.net"));
                } else if let Ok(Some(entry)) = client.get_lid_pn_entry(&jid).await {
                    extra_denied.insert(format!("{}@s.whatsapp.net", entry.phone_number));
                } else {
                    return Err(
                        "Could not verify every excluded contact on your status deny list. Post from your phone."
                            .to_owned(),
                    );
                }
            }
        }
    }
    let canonical = |id: &str| {
        if let Ok(jid) = id.parse::<Jid>()
            && jid.is_lid()
            && let Some(pn) = lid_map.get(jid.user_base())
        {
            return format!("{pn}@s.whatsapp.net");
        }
        id.to_owned()
    };
    resolve_audience_recipients(action, known_contacts, self_ids, &canonical, &extra_denied)
}

async fn write_status_cache(
    dir: &Path,
    author: &str,
    id: &str,
    bytes: &[u8],
) -> std::io::Result<PathBuf> {
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(format!("{}.jpg", safe_stem(author, id)));
    tokio::fs::write(&path, bytes).await?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;

    fn privacy_action(mode: Mode, users: &[&str]) -> wa::sync_action_value::StatusPrivacyAction {
        let mut action = wa::sync_action_value::StatusPrivacyAction::default();
        action.mode = Some(mode.into());
        action.user_jid = users.iter().map(|u| (*u).to_owned()).collect();
        action
    }

    #[test]
    fn audience_never_guesses_unknown_or_custom_modes() {
        assert_eq!(summarize_audience(None), StatusAudienceSummary::Unknown);
        assert!(!summarize_audience(Some(&privacy_action(Mode::CLOSE_FRIENDS, &[]))).can_post());
        assert!(!summarize_audience(Some(&privacy_action(Mode::CUSTOM_LIST, &[]))).can_post());
        let mut contradicting = privacy_action(Mode::CONTACTS, &[]);
        contradicting.modes = vec![Mode::CLOSE_FRIENDS.into()];
        assert!(!summarize_audience(Some(&contradicting)).can_post());
        let contacts = vec!["15550001111@s.whatsapp.net".to_owned()];
        let self_ids = HashSet::new();
        let empty = HashSet::new();
        assert!(
            resolve_audience_recipients(None, &contacts, &self_ids, &|s| s.to_owned(), &empty)
                .is_err()
        );
    }

    #[test]
    fn allow_and_deny_lists_filter_recipients_safely() {
        let contacts = vec![
            "15550001111@s.whatsapp.net".to_owned(),
            "15550002222@s.whatsapp.net".to_owned(),
            "120363000000@g.us".to_owned(),
        ];
        let mut self_ids = HashSet::new();
        self_ids.insert("15559999999@s.whatsapp.net".to_owned());
        let empty = HashSet::new();
        let allow = privacy_action(Mode::ALLOW_LIST, &["15550001111@s.whatsapp.net"]);
        let (setting, list) = resolve_audience_recipients(
            Some(&allow),
            &contacts,
            &self_ids,
            &|s| s.to_owned(),
            &empty,
        )
        .unwrap();
        assert_eq!(setting, StatusPrivacySetting::AllowList);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].to_string(), "15550001111@s.whatsapp.net");

        let deny = privacy_action(Mode::DENY_LIST, &["15550001111@s.whatsapp.net"]);
        let (setting, list) = resolve_audience_recipients(
            Some(&deny),
            &contacts,
            &self_ids,
            &|s| s.to_owned(),
            &empty,
        )
        .unwrap();
        assert_eq!(setting, StatusPrivacySetting::DenyList);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].to_string(), "15550002222@s.whatsapp.net");
    }

    #[test]
    fn stored_audience_round_trips_setting() {
        let encoded = encode_stored_audience(
            StatusPrivacySetting::DenyList,
            &["15550002222@s.whatsapp.net".to_owned()],
        );
        let (setting, list) = decode_stored_audience(&encoded).unwrap();
        assert_eq!(setting, StatusPrivacySetting::DenyList);
        assert_eq!(list, vec!["15550002222@s.whatsapp.net"]);
    }
}

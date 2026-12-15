//! Zeus for Android's WhatsApp engine.
//!
//! The same whatsapp-rust library desktop Zeus uses, behind a small API that
//! Kotlin calls through UniFFI. Everything the person sees is drawn by the
//! Kotlin app; this side links the device, keeps the connection, turns
//! protocol traffic into flat records, and sends what the person writes. It
//! never sends anything on its own: no automation, no bulk sends.

mod actions;
mod convert;
mod history;
mod logging;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use whatsapp_rust::download::DownloadLimits;
use whatsapp_rust::media::{
    AudioOptions, DocumentOptions, ImageOptions, VideoOptions, audio_message, document_message,
    image_message, video_message,
};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::{Bot, BotHandle, Client, Jid, wa};
use whatsapp_rust::store::SqliteStore;
use whatsapp_rust::types::events as wa_events;
use whatsapp_rust::types::presence::ReceiptType;
use whatsapp_rust::wacore::download::{Downloadable, MediaType};
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::waproto::protobuf::Message as _;

uniffi::setup_scaffolding!();

/// Where the link to WhatsApp stands.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LinkState {
    Starting,
    /// No linked device yet: show the QR code or the phone-number option.
    NeedsLink,
    Connecting,
    Connected,
    /// The phone removed this device, or it was unlinked here.
    LoggedOut,
    /// WhatsApp refused the connection for a while (a temporary ban).
    Banned {
        message: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MessageKind {
    Text,
    Image,
    Video,
    Gif,
    Audio,
    Voice,
    Document,
    Sticker,
    Location,
    Contact,
    Poll,
    Deleted,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum Delivery {
    None,
    Pending,
    Sent,
    Delivered,
    Read,
    Played,
    Failed,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatRecord {
    pub id: String,
    pub name: Option<String>,
    pub timestamp: i64,
    pub unread: u32,
    pub archived: bool,
    pub pinned: bool,
    pub muted_until: i64,
    pub is_group: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct MessageRecord {
    pub id: String,
    pub chat: String,
    pub sender: String,
    pub sender_name: Option<String>,
    pub from_me: bool,
    /// Unix seconds.
    pub timestamp: i64,
    pub kind: MessageKind,
    pub text: Option<String>,
    pub mime: Option<String>,
    pub file_name: Option<String>,
    pub seconds: u32,
    pub width: u32,
    pub height: u32,
    pub thumbnail: Option<Vec<u8>>,
    /// Opaque: hand back to `download_media` to fetch the file.
    pub media: Option<Vec<u8>>,
    pub quoted_id: Option<String>,
    pub status: Delivery,
    pub edited: bool,
    /// People the text mentions with `@`.
    pub mentions: Vec<Mention>,
    /// The text notifies everyone in the group (`@all`).
    pub mentions_all: bool,
    /// The link a text's preview card shows; its picture is `thumbnail`.
    pub link_url: Option<String>,
    pub link_title: Option<String>,
    pub link_description: Option<String>,
    pub forwarded: bool,
    pub starred: bool,
}

/// One `@` mention: the digits the text shows after `@`, and whose they are.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Mention {
    pub user: String,
    pub id: String,
}

/// A change to a chat made on the phone or another linked device.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ChatChange {
    Pinned {
        pinned: bool,
    },
    /// Unix seconds; 0 when unmuted, -1 for always.
    Muted {
        until: i64,
    },
    Archived {
        archived: bool,
    },
    /// Read, or marked unread.
    Read {
        read: bool,
    },
    /// Deleted, through `through` (Unix seconds).
    Deleted {
        through: i64,
    },
    /// Emptied, through `through` (Unix seconds).
    Cleared {
        through: i64,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ContactName {
    pub id: String,
    pub name: String,
}

/// What a sent attachment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OutgoingMedia {
    Image,
    Video,
    Audio,
    Voice,
    Document,
}

/// An attachment to send. The app prepares it (JPEG photos, a thumbnail).
#[derive(Debug, Clone, uniffi::Record)]
pub struct OutgoingFile {
    pub kind: OutgoingMedia,
    pub path: String,
    pub mime: String,
    pub file_name: Option<String>,
    pub caption: Option<String>,
    pub thumbnail: Option<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub seconds: u32,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("Not connected to WhatsApp")]
    NotConnected,
    #[error("{reason}")]
    Failed { reason: String },
}

impl CoreError {
    fn failed(error: impl std::fmt::Display) -> Self {
        CoreError::Failed {
            reason: error.to_string(),
        }
    }
}

/// Implemented in Kotlin. Called from the engine's threads.
#[uniffi::export(with_foreign)]
pub trait CoreListener: Send + Sync {
    fn on_link_state(&self, state: LinkState);
    fn on_qr_code(&self, code: String);
    fn on_pair_code(&self, code: String);
    /// Our own account id, once linked.
    fn on_me(&self, id: String, name: Option<String>);
    fn on_chats(&self, chats: Vec<ChatRecord>);
    /// `live` is a message that just arrived (notify), not history.
    fn on_messages(&self, messages: Vec<MessageRecord>, live: bool);
    fn on_receipt(&self, chat: String, ids: Vec<String>, status: Delivery);
    fn on_reaction(&self, chat: String, target: String, sender: String, emoji: String);
    fn on_revoked(&self, chat: String, id: String);
    fn on_edited(&self, chat: String, id: String, text: String);
    fn on_names(&self, names: Vec<ContactName>);
    fn on_typing(&self, chat: String, sender: String, typing: bool);
    fn on_sync_progress(&self, percent: u32, syncing: bool);
    /// Someone's profile picture changed or was removed.
    fn on_picture_changed(&self, id: String, removed: bool);
    /// A chat was pinned, muted, archived, marked or deleted elsewhere.
    fn on_chat_changed(&self, chat: String, change: ChatChange);
    /// A message was starred or unstarred.
    fn on_starred(&self, chat: String, id: String, starred: bool);
    /// A message was deleted for me on another device.
    fn on_deleted_for_me(&self, chat: String, id: String);
    /// A message was pinned in its chat until `until` (Unix seconds), or
    /// unpinned with 0.
    fn on_message_pinned(&self, chat: String, id: String, until: i64);
    /// The phone answered a request for older messages. `more` says whether
    /// it holds still older ones, when it says.
    fn on_older_done(&self, chat: String, received: u32, more: Option<bool>);
}

/// Where to fetch a profile picture. `id` changes when the picture does.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Picture {
    pub id: String,
    pub url: String,
}

/// Turns detailed logging on or off for the engine's log file.
#[uniffi::export]
pub fn set_verbose_logging(on: bool) {
    logging::set_verbose(on);
}

struct Inner {
    rt: tokio::runtime::Handle,
    data_dir: PathBuf,
    device_name: String,
    listener: Arc<dyn CoreListener>,
    client: Mutex<Option<Arc<Client>>>,
    handle: tokio::sync::Mutex<Option<BotHandle>>,
    /// Privacy ids (`@lid`) to phone-number ids, so a chat is filed once.
    lids: Mutex<HashMap<String, String>>,
    me: Mutex<Option<String>>,
    /// Requests for older messages still out, by request id: the chat.
    older: Mutex<HashMap<String, String>>,
}

impl Inner {
    fn canonical(&self, jid: &Jid) -> String {
        let id = jid.to_non_ad().to_string();
        if jid.is_lid()
            && let Some(pn) = self.lids.lock().unwrap().get(&id)
        {
            return pn.clone();
        }
        id
    }

    fn learn_lid(&self, lid: &Jid, pn: &Jid) {
        if lid.is_lid() && !pn.is_lid() {
            self.lids
                .lock()
                .unwrap()
                .insert(lid.to_non_ad().to_string(), pn.to_non_ad().to_string());
        }
    }

    fn client(&self) -> Result<Arc<Client>, CoreError> {
        self.client
            .lock()
            .unwrap()
            .clone()
            .ok_or(CoreError::NotConnected)
    }

    fn set_me(&self, client: &Client) {
        let me = client.pn().map(|jid| jid.to_non_ad().to_string());
        if let Some(me) = me {
            *self.me.lock().unwrap() = Some(me.clone());
            let name = client.push_name();
            self.listener.on_me(me, (!name.is_empty()).then_some(name));
        }
    }
}

/// The engine. One per linked account.
#[derive(uniffi::Object)]
pub struct ZeusCore {
    runtime: tokio::runtime::Runtime,
    inner: Arc<Inner>,
}

#[uniffi::export]
impl ZeusCore {
    /// `data_dir` is the app's private files folder. `device_name` is what the
    /// phone shows under Linked devices.
    #[uniffi::constructor]
    pub fn new(
        data_dir: String,
        log_dir: String,
        device_name: String,
        listener: Arc<dyn CoreListener>,
    ) -> Result<Arc<Self>, CoreError> {
        logging::init(std::path::Path::new(&log_dir));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("zeus-core")
            .enable_all()
            .build()
            .map_err(CoreError::failed)?;
        Ok(Arc::new(Self {
            inner: Arc::new(Inner {
                rt: runtime.handle().clone(),
                data_dir: PathBuf::from(data_dir),
                device_name,
                listener,
                client: Mutex::new(None),
                handle: tokio::sync::Mutex::new(None),
                lids: Mutex::new(HashMap::new()),
                me: Mutex::new(None),
                older: Mutex::new(HashMap::new()),
            }),
            runtime,
        }))
    }

    /// Opens the device store and connects. Without a linked device the
    /// listener receives QR codes until the phone links or the app asks for a
    /// pairing code instead.
    pub fn start(&self) {
        let inner = self.inner.clone();
        self.runtime.spawn(async move {
            if inner.handle.lock().await.is_some() {
                return;
            }
            inner.listener.on_link_state(LinkState::Starting);
            let _ = std::fs::create_dir_all(&inner.data_dir);
            let path = inner.data_dir.join("session.db");
            let store = match SqliteStore::open(&path.to_string_lossy()).await {
                Ok(store) => store,
                Err(error) => {
                    inner.listener.on_link_state(LinkState::Failed {
                        message: format!("Could not open the device store: {error}"),
                    });
                    return;
                }
            };
            let props = DevicePropsOverride::new()
                .with_os(inner.device_name.clone())
                .with_platform_type(wa::device_props::PlatformType::DESKTOP);
            let bot = Bot::builder()
                .with_backend(store)
                .with_device_props(props)
                .with_event_handler(Events {
                    inner: inner.clone(),
                })
                .build()
                .await;
            match bot {
                Ok(bot) => {
                    let handle = bot.spawn();
                    *inner.client.lock().unwrap() = Some(handle.client());
                    *inner.handle.lock().await = Some(handle);
                    inner.listener.on_link_state(LinkState::Connecting);
                }
                Err(error) => inner.listener.on_link_state(LinkState::Failed {
                    message: format!("Could not start WhatsApp: {error}"),
                }),
            }
        });
    }

    /// Links with a phone number instead of a QR code (the only way when
    /// WhatsApp runs on this same phone). Returns the 8-character code to type
    /// in WhatsApp > Linked devices > Link with phone number.
    pub fn link_with_phone_number(&self, phone: String) -> Result<String, CoreError> {
        let client = self.inner.client()?;
        let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
        if digits.len() < 7 {
            return Err(CoreError::failed(
                "Type the full number with its country code",
            ));
        }
        self.runtime.block_on(async move {
            client
                .pair_with_code(PairCodeOptions {
                    phone_number: digits,
                    show_push_notification: true,
                    ..Default::default()
                })
                .await
                .map_err(CoreError::failed)
        })
    }

    /// Sends text, optionally as a reply. Returns the new message's record.
    pub fn send_text(
        &self,
        chat: String,
        text: String,
        reply_to: Option<MessageRecord>,
    ) -> Result<MessageRecord, CoreError> {
        let client = self.inner.client()?;
        let jid: Jid = chat.parse().map_err(CoreError::failed)?;
        let message = actions::outgoing_text(text, reply_to.as_ref().map(reply_context), &[], None);
        let me = self.inner.me.lock().unwrap().clone().unwrap_or_default();
        let sent = self
            .runtime
            .block_on(async { client.send_message(jid, message.clone()).await })
            .map_err(CoreError::failed)?;
        let body = convert::body(&message).ok_or_else(|| CoreError::failed("Empty message"))?;
        Ok(convert::record(
            &self.inner,
            sent.message_id.to_string(),
            chat,
            me,
            None,
            true,
            now(),
            body,
            Delivery::Sent,
        ))
    }

    /// Reacts to a message with an emoji, or takes the reaction back with "".
    pub fn send_reaction(&self, target: MessageRecord, emoji: String) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid: Jid = target.chat.parse().map_err(CoreError::failed)?;
        let mut key = wa::MessageKey::default();
        key.remote_jid = Some(target.chat.clone());
        key.from_me = Some(target.from_me);
        key.id = Some(target.id.clone());
        if target.chat.ends_with("@g.us") && !target.from_me {
            key.participant = Some(target.sender.clone());
        }
        let mut reaction = wa::message::ReactionMessage::default();
        reaction.key = key.into();
        reaction.text = Some(emoji);
        reaction.sender_timestamp_ms = Some(now() * 1000);
        let mut message = wa::Message::default();
        message.reaction_message = reaction.into();
        self.runtime
            .block_on(async { client.send_message(jid, message).await })
            .map(|_| ())
            .map_err(CoreError::failed)
    }

    /// Uploads and sends an attachment.
    pub fn send_media(
        &self,
        chat: String,
        file: OutgoingFile,
        reply_to: Option<MessageRecord>,
    ) -> Result<MessageRecord, CoreError> {
        let client = self.inner.client()?;
        let jid: Jid = chat.parse().map_err(CoreError::failed)?;
        let me = self.inner.me.lock().unwrap().clone().unwrap_or_default();
        let context = reply_to
            .as_ref()
            .map(|quoted| Box::new(reply_context(quoted)));
        self.runtime.block_on(async move {
            let bytes = tokio::fs::read(&file.path)
                .await
                .map_err(CoreError::failed)?;
            let media_type = match file.kind {
                OutgoingMedia::Image => MediaType::Image,
                OutgoingMedia::Video => MediaType::Video,
                OutgoingMedia::Audio | OutgoingMedia::Voice => MediaType::Audio,
                OutgoingMedia::Document => MediaType::Document,
            };
            let upload = client
                .upload(bytes, media_type, Default::default())
                .await
                .map_err(CoreError::failed)?;
            let mut message = match file.kind {
                OutgoingMedia::Image => {
                    let mut options = ImageOptions::default().with_mimetype(file.mime.clone());
                    options.caption = file.caption.clone();
                    options.jpeg_thumbnail = file.thumbnail.clone();
                    options.context_info = context;
                    let mut message = image_message(upload, options);
                    if let Some(image) = message.image_message.as_option_mut() {
                        image.width = (file.width > 0).then_some(file.width);
                        image.height = (file.height > 0).then_some(file.height);
                    }
                    message
                }
                OutgoingMedia::Video => {
                    let mut options = VideoOptions::default().with_mimetype(file.mime.clone());
                    options.caption = file.caption.clone();
                    options.jpeg_thumbnail = file.thumbnail.clone();
                    options.duration_seconds = Some(file.seconds);
                    options.context_info = context;
                    let mut message = video_message(upload, options);
                    if let Some(video) = message.video_message.as_option_mut() {
                        video.width = (file.width > 0).then_some(file.width);
                        video.height = (file.height > 0).then_some(file.height);
                    }
                    message
                }
                OutgoingMedia::Audio | OutgoingMedia::Voice => {
                    let mut options = AudioOptions::default()
                        .with_mimetype(file.mime.clone())
                        .with_duration_seconds(file.seconds)
                        .with_ptt(file.kind == OutgoingMedia::Voice);
                    options.context_info = context;
                    audio_message(upload, options)
                }
                OutgoingMedia::Document => {
                    let mut options = DocumentOptions::default().with_mimetype(file.mime.clone());
                    options.file_name = file.file_name.clone();
                    options.title = file.file_name.clone();
                    options.caption = file.caption.clone();
                    options.jpeg_thumbnail = file.thumbnail.clone();
                    options.context_info = context;
                    document_message(upload, options)
                }
            };
            // A sent photo is shown from the local file; no need to keep it twice.
            if let Some(image) = message.image_message.as_option_mut() {
                image.jpeg_thumbnail = file.thumbnail.clone();
            }
            let sent = client
                .send_message(jid, message.clone())
                .await
                .map_err(CoreError::failed)?;
            let body = convert::body(&message).ok_or_else(|| CoreError::failed("Empty message"))?;
            Ok(convert::record(
                &self.inner,
                sent.message_id.to_string(),
                chat,
                me,
                None,
                true,
                now(),
                body,
                Delivery::Sent,
            ))
        })
    }

    /// Fetches and decrypts an attachment into `destination`.
    pub fn download_media(&self, media: Vec<u8>, destination: String) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let message = wa::Message::decode_from_slice(&media).map_err(CoreError::failed)?;
        self.runtime.block_on(async move {
            let downloadable: &dyn Downloadable =
                if let Some(image) = message.image_message.as_option() {
                    image
                } else if let Some(video) = message
                    .video_message
                    .as_option()
                    .or(message.ptv_message.as_option())
                {
                    video
                } else if let Some(audio) = message.audio_message.as_option() {
                    audio
                } else if let Some(document) = message.document_message.as_option() {
                    document
                } else if let Some(sticker) = message.sticker_message.as_option() {
                    sticker
                } else {
                    return Err(CoreError::failed("Nothing to download"));
                };
            let bytes = tokio::time::timeout(
                Duration::from_secs(300),
                client.download(downloadable, DownloadLimits::default()),
            )
            .await
            .map_err(|_| CoreError::failed("The download timed out"))?
            .map_err(CoreError::failed)?;
            let temporary = format!("{destination}.part");
            tokio::fs::write(&temporary, &bytes)
                .await
                .map_err(CoreError::failed)?;
            tokio::fs::rename(&temporary, &destination)
                .await
                .map_err(CoreError::failed)
        })
    }

    /// Sends read receipts. `sender` is the author in a group.
    pub fn mark_read(
        &self,
        chat: String,
        sender: Option<String>,
        ids: Vec<String>,
    ) -> Result<(), CoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        let client = self.inner.client()?;
        let chat: Jid = chat.parse().map_err(CoreError::failed)?;
        let sender: Option<Jid> = sender.and_then(|sender| sender.parse().ok());
        self.runtime.block_on(async move {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            client
                .mark_as_read(&chat, sender.as_ref(), &ids)
                .await
                .map_err(CoreError::failed)
        })
    }

    /// While the app is on screen the phone holds back its own notifications,
    /// as it does for WhatsApp Web; call with `false` when the app leaves.
    pub fn set_online(&self, online: bool) {
        let Ok(client) = self.inner.client() else {
            return;
        };
        self.runtime.spawn(async move {
            let presence = client.presence();
            let result = if online {
                presence.set_available().await
            } else {
                presence.set_unavailable().await
            };
            if let Err(error) = result {
                log::debug!("presence not sent: {error}");
            }
        });
    }

    /// Shows "typing…" to the other side while the person writes.
    pub fn send_typing(&self, chat: String, typing: bool) {
        let Ok(client) = self.inner.client() else {
            return;
        };
        let Ok(jid) = chat.parse::<Jid>() else {
            return;
        };
        self.runtime.spawn(async move {
            let chatstate = client.chatstate();
            let result = if typing {
                chatstate.send_composing(&jid).await
            } else {
                chatstate.send_paused(&jid).await
            };
            if let Err(error) = result {
                log::debug!("typing not sent: {error}");
            }
        });
    }

    /// Looks up a chat's or contact's profile picture: `None` when they have
    /// none or hide it from us. `full` asks for the large one.
    pub fn profile_picture(&self, id: String, full: bool) -> Result<Option<Picture>, CoreError> {
        use whatsapp_rust::wacore_binary::jid::JidExt;
        use whatsapp_rust::{ProfilePictureRequest, ProfilePictureTarget, ProfilePictureType};
        let client = self.inner.client()?;
        let me = self.inner.me.lock().unwrap().clone();
        let jid: Jid = id.parse().map_err(CoreError::failed)?;
        // Our own picture may sit under either of our ids.
        let mut candidates = vec![jid];
        if me.as_deref() == Some(id.as_str())
            && let Some(lid) = client.lid()
        {
            candidates.push(lid.to_non_ad());
        }
        self.runtime.block_on(async move {
            let mut failure = None;
            for jid in &candidates {
                let target = if jid.is_group() {
                    ProfilePictureTarget::Group(jid)
                } else {
                    ProfilePictureTarget::Contact(jid)
                };
                let size = if full {
                    ProfilePictureType::Full
                } else {
                    ProfilePictureType::Preview
                };
                let request = ProfilePictureRequest::new(target, size);
                let lookup = tokio::time::timeout(
                    Duration::from_secs(20),
                    client.pictures().lookup(request),
                )
                .await;
                match lookup {
                    Ok(Ok(found)) => {
                        if let Some(found) = found.into_found() {
                            return Ok(Some(Picture {
                                id: found.id,
                                url: found.url,
                            }));
                        }
                    }
                    Ok(Err(error)) => failure = Some(error.to_string()),
                    Err(_) => failure = Some("timed out".to_owned()),
                }
            }
            match failure {
                Some(reason) => {
                    log::info!("picture lookup failed: {reason}");
                    Err(CoreError::Failed { reason })
                }
                None => Ok(None),
            }
        })
    }

    /// Unlinks this device from the account and forgets the session.
    pub fn logout(&self) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        self.runtime.block_on(async {
            let _ = client.logout().await;
            if let Some(handle) = self.inner.handle.lock().await.take() {
                let _ = handle.shutdown().await;
            }
        });
        *self.inner.client.lock().unwrap() = None;
        let _ = std::fs::remove_file(self.inner.data_dir.join("session.db"));
        self.inner.listener.on_link_state(LinkState::LoggedOut);
        Ok(())
    }

    /// Disconnects cleanly, keeping the link.
    pub fn stop(&self) {
        self.runtime.block_on(async {
            if let Some(handle) = self.inner.handle.lock().await.take() {
                let _ = handle.shutdown().await;
            }
        });
        *self.inner.client.lock().unwrap() = None;
    }
}

pub(crate) fn reply_context(quoted: &MessageRecord) -> wa::ContextInfo {
    let mut context = wa::ContextInfo::default();
    context.stanza_id = Some(quoted.id.clone());
    if !quoted.from_me || quoted.chat.ends_with("@g.us") {
        context.participant = Some(quoted.sender.clone());
    }
    let mut body = wa::Message::default();
    body.conversation = Some(quoted.text.clone().unwrap_or_default());
    context.quoted_message = body.into();
    context
}

/// The history-sync type the phone uses for an answer to a request.
const ON_DEMAND: i32 = 6;

/// A timestamp as Unix seconds, whether it came in seconds or milliseconds.
fn seconds(timestamp: i64) -> i64 {
    if timestamp > 100_000_000_000 {
        timestamp / 1000
    } else {
        timestamp.max(0)
    }
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Turns library events into listener calls.
struct Events {
    inner: Arc<Inner>,
}

impl wa_events::EventHandler for Events {
    fn handle_event(&self, event: Arc<wa_events::Event>) {
        let inner = self.inner.clone();
        let listener = inner.listener.clone();
        use wa_events::Event;
        match &*event {
            Event::PairingQrCode(qr) => {
                listener.on_link_state(LinkState::NeedsLink);
                listener.on_qr_code(qr.code.clone());
            }
            Event::PairingCode(code) => listener.on_pair_code(code.code.clone()),
            Event::PairSuccess(_) => listener.on_link_state(LinkState::Connecting),
            Event::PairError(error) => listener.on_link_state(LinkState::Failed {
                message: format!("Linking failed: {error:?}"),
            }),
            Event::Connected(_) => {
                if let Ok(client) = inner.client() {
                    inner.set_me(&client);
                }
                listener.on_link_state(LinkState::Connected);
            }
            Event::Disconnected(_) => listener.on_link_state(LinkState::Connecting),
            Event::LoggedOut(_) => {
                *inner.client.lock().unwrap() = None;
                listener.on_link_state(LinkState::LoggedOut);
            }
            Event::TemporaryBan(ban) => listener.on_link_state(LinkState::Banned {
                message: format!("{ban:?}"),
            }),
            Event::ClientOutdated(_) => listener.on_link_state(LinkState::Failed {
                message: "WhatsApp says this version is too old. Update Zeus.".to_owned(),
            }),
            Event::Messages(batch) => {
                let live = matches!(batch.origin, wa_events::BatchOrigin::Live);
                let mut records = Vec::new();
                for inbound in batch.iter() {
                    let info = &inbound.info;
                    let source = &info.source;
                    if let Some(alt) = &source.sender_alt {
                        inner.learn_lid(&source.sender, alt);
                    }
                    if let Some(alt) = &source.recipient_alt {
                        inner.learn_lid(&source.chat, alt);
                    }
                    let chat = inner.canonical(&source.chat);
                    let sender = inner.canonical(&source.sender);
                    let message = &inbound.message;
                    if let Some((target, emoji)) = convert::reaction(message) {
                        listener.on_reaction(chat, target, sender, emoji);
                        continue;
                    }
                    if let Some(id) = convert::revoked(message) {
                        listener.on_revoked(chat, id);
                        continue;
                    }
                    if let Some((id, text)) = convert::edited(message) {
                        listener.on_edited(chat, id, text);
                        continue;
                    }
                    if let Some((id, pinned, seconds)) = convert::pinned(message) {
                        let until = if pinned {
                            info.timestamp.as_secs() + i64::from(seconds)
                        } else {
                            0
                        };
                        listener.on_message_pinned(chat, id, until);
                        continue;
                    }
                    let Some(body) = convert::body(message) else {
                        continue;
                    };
                    let name = info.push_name.to_string();
                    records.push(convert::record(
                        &inner,
                        info.id.to_string(),
                        chat,
                        sender,
                        (!name.is_empty()).then_some(name),
                        source.is_from_me,
                        info.timestamp.as_secs(),
                        body,
                        if source.is_from_me {
                            Delivery::Sent
                        } else {
                            Delivery::None
                        },
                    ));
                }
                if !records.is_empty() {
                    listener.on_messages(records, live);
                }
            }
            Event::Receipt(receipt) => {
                let status = match receipt.r#type {
                    ReceiptType::Delivered => Delivery::Delivered,
                    ReceiptType::Read | ReceiptType::ReadSelf => Delivery::Read,
                    ReceiptType::Played | ReceiptType::PlayedSelf => Delivery::Played,
                    _ => return,
                };
                let chat = inner.canonical(&receipt.source.chat);
                let ids = receipt
                    .message_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                listener.on_receipt(chat, ids, status);
            }
            Event::ChatPresence(presence) => {
                let chat = inner.canonical(&presence.source.chat);
                let sender = inner.canonical(&presence.source.sender);
                let typing = matches!(
                    presence.state,
                    whatsapp_rust::types::presence::ChatActivity::Typing
                );
                listener.on_typing(chat, sender, typing);
            }
            Event::ContactUpdate(update) => {
                let name = update
                    .action
                    .full_name
                    .clone()
                    .or_else(|| update.action.first_name.clone())
                    .filter(|name| !name.trim().is_empty());
                if let Some(name) = name {
                    if let Some(pn) = update
                        .action
                        .pn_jid
                        .as_deref()
                        .and_then(|pn| pn.parse::<Jid>().ok())
                    {
                        inner.learn_lid(&update.jid, &pn);
                    }
                    listener.on_names(vec![ContactName {
                        id: inner.canonical(&update.jid),
                        name,
                    }]);
                }
            }
            Event::PictureUpdate(update) => {
                listener.on_picture_changed(inner.canonical(&update.jid), update.removed);
            }
            Event::HistorySync(lazy) => {
                let bytes = lazy.compressed_bytes().clone();
                let progress = lazy.progress();
                let request = lazy.peer_data_request_session_id().map(str::to_owned);
                let on_demand = lazy.sync_type() == ON_DEMAND || request.is_some();
                let asked = request
                    .as_ref()
                    .and_then(|request| inner.older.lock().unwrap().remove(request));
                inner.rt.clone().spawn_blocking(move || {
                    if !on_demand && let Some(progress) = progress {
                        listener.on_sync_progress(progress.min(100), progress < 100);
                    }
                    match history::parse(&bytes, &inner) {
                        Ok(parsed) => {
                            if !parsed.names.is_empty() {
                                listener.on_names(parsed.names);
                            }
                            // An answer to "older messages" carries stale
                            // unread counts and flags: keep the chat as it is.
                            if !on_demand && !parsed.chats.is_empty() {
                                listener.on_chats(parsed.chats);
                            }
                            for chunk in parsed.messages.chunks(500) {
                                listener.on_messages(chunk.to_vec(), false);
                            }
                            if on_demand {
                                let chat = asked
                                    .or_else(|| parsed.more.first().map(|(chat, _)| chat.clone()));
                                if let Some(chat) = chat {
                                    let received = parsed
                                        .messages
                                        .iter()
                                        .filter(|message| message.chat == chat)
                                        .count()
                                        as u32;
                                    let more = parsed
                                        .more
                                        .iter()
                                        .find(|(id, _)| *id == chat)
                                        .and_then(|(_, more)| *more);
                                    listener.on_older_done(chat, received, more);
                                }
                            }
                        }
                        Err(error) => log::warn!("a history chunk could not be read: {error}"),
                    }
                });
            }
            Event::PinUpdate(update) => listener.on_chat_changed(
                inner.canonical(&update.jid),
                ChatChange::Pinned {
                    pinned: update.action.pinned.unwrap_or(false),
                },
            ),
            Event::MuteUpdate(update) => {
                let until = if update.action.muted.unwrap_or(false) {
                    match update.action.mute_end_timestamp.unwrap_or(-1) {
                        end if end <= 0 => -1,
                        end if end > 100_000_000_000 => end / 1000,
                        end => end,
                    }
                } else {
                    0
                };
                listener.on_chat_changed(inner.canonical(&update.jid), ChatChange::Muted { until });
            }
            Event::ArchiveUpdate(update) => listener.on_chat_changed(
                inner.canonical(&update.jid),
                ChatChange::Archived {
                    archived: update.action.archived.unwrap_or(false),
                },
            ),
            Event::MarkChatAsReadUpdate(update) => listener.on_chat_changed(
                inner.canonical(&update.jid),
                ChatChange::Read {
                    read: update.action.read.unwrap_or(true),
                },
            ),
            Event::DeleteChatUpdate(update) => {
                let through = update
                    .action
                    .message_range
                    .as_option()
                    .and_then(|range| range.last_message_timestamp)
                    .map(seconds)
                    .unwrap_or_else(|| update.timestamp.as_secs());
                listener.on_chat_changed(
                    inner.canonical(&update.jid),
                    ChatChange::Deleted { through },
                );
            }
            Event::ClearChatUpdate(update) => {
                let through = update
                    .action
                    .message_range
                    .as_option()
                    .and_then(|range| range.last_message_timestamp)
                    .map(seconds)
                    .unwrap_or_else(|| update.timestamp.as_secs());
                listener.on_chat_changed(
                    inner.canonical(&update.jid),
                    ChatChange::Cleared { through },
                );
            }
            Event::StarUpdate(update) => listener.on_starred(
                inner.canonical(&update.chat_jid),
                update.message_id.clone(),
                update.action.starred.unwrap_or(false),
            ),
            Event::DeleteMessageForMeUpdate(update) => listener
                .on_deleted_for_me(inner.canonical(&update.chat_jid), update.message_id.clone()),
            _ => {}
        }
    }
}

/// A QR code's modules, row by row, `size` by `size`; 1 is dark.
#[derive(Debug, Clone, uniffi::Record)]
pub struct QrMatrix {
    pub size: u32,
    pub modules: Vec<u8>,
}

/// Encodes the pairing code for the phone to scan.
#[uniffi::export]
pub fn qr_matrix(text: String) -> Result<QrMatrix, CoreError> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::L)
        .map_err(CoreError::failed)?;
    let size = code.width() as u32;
    let modules = code
        .to_colors()
        .into_iter()
        .map(|color| u8::from(color == qrcode::Color::Dark))
        .collect();
    Ok(QrMatrix { size, modules })
}

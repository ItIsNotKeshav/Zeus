//! What the person does to messages and chats beyond sending: edit, delete,
//! forward, star and pin messages; pin, mute, archive, mark and delete chats;
//! older history from the phone; group and contact info.
//!
//! Every call here is one the person made by hand. Chat changes go through
//! WhatsApp's app-state sync, so the phone and the other linked devices
//! follow, the same way desktop Zeus does it.

use std::time::Duration;

use whatsapp_rust::prelude::{Jid, MessageBuilderExt, wa};
use whatsapp_rust::wacore_binary::JidExt;
use whatsapp_rust::waproto::protobuf::Message as _;
use whatsapp_rust::{MessageId, MessageRef, PinDuration};

use crate::{CoreError, Delivery, MessageKind, MessageRecord, ZeusCore, convert, now};

/// A link preview to put under an outgoing text. The app reads the page.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OutgoingPreview {
    /// The link as it appears in the text.
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// A small JPEG.
    pub thumbnail: Option<Vec<u8>>,
    pub thumbnail_width: u32,
    pub thumbnail_height: u32,
}

/// One member of a group.
#[derive(Debug, Clone, uniffi::Record)]
pub struct GroupMember {
    /// The member's id as this app files chats: the phone number when known.
    pub id: String,
    /// The id WhatsApp lists the member under, used to mention them.
    pub wire_id: String,
    pub admin: bool,
    pub super_admin: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct GroupInfo {
    pub subject: Option<String>,
    pub description: Option<String>,
    /// Unix seconds, 0 when unknown.
    pub created: i64,
    pub creator: Option<String>,
    pub members: Vec<GroupMember>,
    /// Only admins can send.
    pub announcement: bool,
    /// Only admins can edit the group's info.
    pub locked: bool,
}

/// How long a pinned message stays pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PinFor {
    Day,
    Week,
    Month,
}

/// The `non_jid_mentions` bit that notifies everyone in a group (`@all`).
const MENTION_ALL_FLAG: u32 = 1;
/// The id the app passes for `@all`; it is not a JID.
pub const MENTION_ALL: &str = "mention-all";

fn parse(id: &str) -> Result<Jid, CoreError> {
    id.parse().map_err(CoreError::failed)
}

/// The author to name for a message in a group, when it is not ours.
fn participant(target: &MessageRecord, chat: &Jid) -> Option<Jid> {
    (chat.is_group() && !target.from_me)
        .then(|| target.sender.parse().ok())
        .flatten()
}

fn reference<'a>(
    target: &MessageRecord,
    chat: &'a Jid,
    participant: Option<&'a Jid>,
) -> Result<MessageRef<'a>, CoreError> {
    MessageId::new(&target.id)
        .and_then(|id| MessageRef::new(chat, id, participant, target.from_me))
        .map_err(CoreError::failed)
}

/// The range an archive, read mark or delete covers: through the newest
/// message the app holds for the chat.
fn range(chat: &Jid, newest: Option<&MessageRecord>) -> whatsapp_rust::SyncActionMessageRange {
    let Some(newest) =
        newest.filter(|newest| newest.timestamp > 0 && !newest.id.starts_with("local-"))
    else {
        return whatsapp_rust::message_range(now(), None, Vec::new());
    };
    let author = participant(newest, chat);
    let key = reference(newest, chat, author.as_ref()).ok();
    whatsapp_rust::message_range(
        newest.timestamp,
        None,
        key.map(|key| (key, newest.timestamp)),
    )
}

/// Builds a text body with an optional quote, mentions and link preview.
pub(crate) fn outgoing_text(
    text: String,
    quote: Option<wa::ContextInfo>,
    mentions: &[String],
    preview: Option<&OutgoingPreview>,
) -> wa::Message {
    let mut context = quote;
    let jids: Vec<String> = mentions
        .iter()
        .filter(|id| id.as_str() != MENTION_ALL)
        .cloned()
        .collect();
    let everyone = mentions.iter().any(|id| id == MENTION_ALL);
    if !jids.is_empty() || everyone {
        let ctx = context.get_or_insert_default();
        ctx.mentioned_jid = jids;
        if everyone {
            ctx.non_jid_mentions = Some(ctx.non_jid_mentions.unwrap_or(0) | MENTION_ALL_FLAG);
        }
    }
    let mut message = match context {
        Some(context) => wa::Message::text_with_context(text.clone(), context),
        None => wa::Message::text(text.clone()),
    };
    if let Some(preview) = preview.filter(|preview| text.contains(&preview.url)) {
        use wa::message::extended_text_message::PreviewType;
        let mut extended = message.extended_text_message.take().unwrap_or_default();
        if let Some(text) = message.conversation.take() {
            extended.text = Some(text);
        }
        extended.matched_text = Some(preview.url.clone());
        extended.title = preview.title.clone();
        extended.description = preview.description.clone();
        if let Some(bytes) = preview.thumbnail.as_ref().filter(|bytes| !bytes.is_empty()) {
            extended.jpeg_thumbnail = Some(bytes.clone());
            extended.thumbnail_width =
                (preview.thumbnail_width > 0).then_some(preview.thumbnail_width);
            extended.thumbnail_height =
                (preview.thumbnail_height > 0).then_some(preview.thumbnail_height);
        }
        extended.preview_type = Some(PreviewType::NONE);
        message.extended_text_message = extended.into();
    }
    message
}

/// Marks the visible part of `message` as forwarded.
fn mark_forwarded(message: &mut wa::Message) {
    fn mark(context: &mut whatsapp_rust::waproto::protobuf::MessageField<wa::ContextInfo>) {
        let mut info = context.take().unwrap_or_default();
        // A forward carries no quote or mentions from where it came.
        info.stanza_id = None;
        info.participant = None;
        info.quoted_message = Default::default();
        info.mentioned_jid = Vec::new();
        info.non_jid_mentions = None;
        info.is_forwarded = Some(true);
        info.forwarding_score = Some(info.forwarding_score.unwrap_or(0).saturating_add(1));
        *context = info.into();
    }
    if let Some(image) = message.image_message.as_option_mut() {
        mark(&mut image.context_info);
    } else if let Some(video) = message.video_message.as_option_mut() {
        mark(&mut video.context_info);
    } else if let Some(video) = message.ptv_message.as_option_mut() {
        mark(&mut video.context_info);
    } else if let Some(audio) = message.audio_message.as_option_mut() {
        mark(&mut audio.context_info);
    } else if let Some(document) = message.document_message.as_option_mut() {
        mark(&mut document.context_info);
    } else if let Some(sticker) = message.sticker_message.as_option_mut() {
        mark(&mut sticker.context_info);
    } else if let Some(text) = message.extended_text_message.as_option_mut() {
        mark(&mut text.context_info);
    }
}

#[uniffi::export]
impl ZeusCore {
    /// Sends text with optional reply, mentions and link preview. `mentions`
    /// holds members' wire ids, and [`MENTION_ALL`] for `@all`.
    pub fn send_rich_text(
        &self,
        chat: String,
        text: String,
        reply_to: Option<MessageRecord>,
        mentions: Vec<String>,
        preview: Option<OutgoingPreview>,
    ) -> Result<MessageRecord, CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        let quote = reply_to.as_ref().map(crate::reply_context);
        let message = outgoing_text(text, quote, &mentions, preview.as_ref());
        let me = self.inner.me.lock().unwrap().clone().unwrap_or_default();
        let sent = self
            .runtime
            .block_on(async { client.send_message(jid, message.clone()).await })
            .map_err(CoreError::failed)?;
        let body = convert::body(&message).ok_or_else(|| CoreError::failed("Empty message"))?;
        let record = convert::record(
            &self.inner,
            sent.message_id.to_string(),
            chat,
            me,
            None,
            true,
            now(),
            body,
            Delivery::Sent,
        );
        Ok(record)
    }

    /// Replaces the text of one of our messages (or a media caption).
    pub fn edit_text(&self, target: MessageRecord, text: String) -> Result<(), CoreError> {
        if !target.from_me {
            return Err(CoreError::failed("Only your own messages can be edited"));
        }
        let client = self.inner.client()?;
        let jid = parse(&target.chat)?;
        let message = wa::Message::text(text);
        self.runtime
            .block_on(async {
                client
                    .edit_message_raw(jid, target.id.clone(), message, Default::default())
                    .await
            })
            .map(|_| ())
            .map_err(CoreError::failed)
    }

    /// Deletes a message for everyone: ours, or anyone's as a group admin.
    pub fn delete_for_everyone(&self, target: MessageRecord) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&target.chat)?;
        let author = participant(&target, &jid);
        let reference = reference(&target, &jid, author.as_ref())?;
        self.runtime
            .block_on(async { client.revoke_message(&reference).await })
            .map(|_| ())
            .map_err(CoreError::failed)
    }

    /// Deletes a message on this account's devices only.
    pub fn delete_for_me(&self, target: MessageRecord) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&target.chat)?;
        let author = participant(&target, &jid);
        let reference = reference(&target, &jid, author.as_ref())?;
        self.runtime
            .block_on(async {
                client
                    .chat_actions()
                    .delete_message_for_me(&reference, true, Some(target.timestamp))
                    .await
            })
            .map_err(CoreError::failed)
    }

    /// Forwards a text or attachment to another chat. For an attachment,
    /// `media` is the opaque bytes the message was stored with.
    pub fn forward(
        &self,
        message: MessageRecord,
        media: Option<Vec<u8>>,
        to: String,
    ) -> Result<MessageRecord, CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&to)?;
        let mut outgoing = match (&media, message.kind) {
            (Some(bytes), _) => {
                let mut decoded =
                    wa::Message::decode_from_slice(bytes).map_err(CoreError::failed)?;
                // The caption goes along, as on the phone.
                if let Some(text) = &message.text {
                    if let Some(image) = decoded.image_message.as_option_mut() {
                        image.caption = Some(text.clone());
                    } else if let Some(video) = decoded.video_message.as_option_mut() {
                        video.caption = Some(text.clone());
                    } else if let Some(document) = decoded.document_message.as_option_mut() {
                        document.caption = Some(text.clone());
                    }
                }
                decoded
            }
            (None, MessageKind::Text) => {
                let mut extended = wa::message::ExtendedTextMessage::default();
                extended.text = message.text.clone();
                let mut out = wa::Message::default();
                out.extended_text_message = extended.into();
                out
            }
            _ => {
                return Err(CoreError::failed(
                    "This kind of message can't be forwarded yet",
                ));
            }
        };
        mark_forwarded(&mut outgoing);
        let me = self.inner.me.lock().unwrap().clone().unwrap_or_default();
        let sent = self
            .runtime
            .block_on(async { client.send_message(jid, outgoing.clone()).await })
            .map_err(CoreError::failed)?;
        let body = convert::body(&outgoing).ok_or_else(|| CoreError::failed("Empty message"))?;
        let record = convert::record(
            &self.inner,
            sent.message_id.to_string(),
            to,
            me,
            None,
            true,
            now(),
            body,
            Delivery::Sent,
        );
        Ok(record)
    }

    /// Stars or unstars a message on every linked device.
    pub fn set_starred(&self, target: MessageRecord, starred: bool) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&target.chat)?;
        let author = participant(&target, &jid);
        let reference = reference(&target, &jid, author.as_ref())?;
        self.runtime
            .block_on(async {
                let actions = client.chat_actions();
                if starred {
                    actions.star_message(&reference).await
                } else {
                    actions.unstar_message(&reference).await
                }
            })
            .map_err(CoreError::failed)
    }

    /// Pins a message to the top of its chat for everyone, or unpins it.
    pub fn set_message_pinned(
        &self,
        target: MessageRecord,
        pinned: bool,
        duration: PinFor,
    ) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&target.chat)?;
        let author = participant(&target, &jid);
        let reference = reference(&target, &jid, author.as_ref())?;
        let duration = match duration {
            PinFor::Day => PinDuration::Hours24,
            PinFor::Week => PinDuration::Days7,
            PinFor::Month => PinDuration::Days30,
        };
        self.runtime
            .block_on(async {
                if pinned {
                    client.pin_message(&reference, duration).await
                } else {
                    client.unpin_message(&reference).await
                }
            })
            .map(|_| ())
            .map_err(CoreError::failed)
    }

    /// Pins or unpins a chat in the chat list.
    pub fn set_chat_pinned(&self, chat: String, pinned: bool) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        self.runtime
            .block_on(async {
                if pinned {
                    client.chat_actions().pin_chat(&jid).await
                } else {
                    client.chat_actions().unpin_chat(&jid).await
                }
            })
            .map_err(CoreError::failed)
    }

    /// Mutes a chat until `until` (Unix seconds), for always with -1, or
    /// unmutes it with 0.
    pub fn set_chat_muted(&self, chat: String, until: i64) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        self.runtime
            .block_on(async {
                let actions = client.chat_actions();
                match until {
                    0 => actions.unmute_chat(&jid).await,
                    until if until < 0 => actions.mute_chat(&jid).await,
                    until => actions.mute_chat_until(&jid, until * 1000).await,
                }
            })
            .map_err(CoreError::failed)
    }

    /// Archives or unarchives a chat. `newest` is the newest message the app
    /// holds, so the phone archives through the same point.
    pub fn set_chat_archived(
        &self,
        chat: String,
        archived: bool,
        newest: Option<MessageRecord>,
    ) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        let range = Some(range(&jid, newest.as_ref()));
        self.runtime
            .block_on(async {
                if archived {
                    client.chat_actions().archive_chat(&jid, range).await
                } else {
                    client.chat_actions().unarchive_chat(&jid, range).await
                }
            })
            .map_err(CoreError::failed)
    }

    /// Marks a chat read or unread on every linked device.
    pub fn set_chat_read(
        &self,
        chat: String,
        read: bool,
        newest: Option<MessageRecord>,
    ) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        let range = Some(range(&jid, newest.as_ref()));
        self.runtime
            .block_on(async {
                client
                    .chat_actions()
                    .mark_chat_as_read(&jid, read, range)
                    .await
            })
            .map_err(CoreError::failed)
    }

    /// Deletes a chat and its media on every linked device.
    pub fn delete_chat(
        &self,
        chat: String,
        newest: Option<MessageRecord>,
    ) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        let range = Some(range(&jid, newest.as_ref()));
        self.runtime
            .block_on(async { client.chat_actions().delete_chat(&jid, true, range).await })
            .map_err(CoreError::failed)
    }

    /// Asks the phone for up to `count` messages older than `oldest`. They
    /// arrive later through `on_messages`, then `on_older_done`.
    pub fn fetch_older(&self, oldest: MessageRecord, count: u32) -> Result<(), CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&oldest.chat)?;
        let request = client.generate_message_id();
        // Filed first: the answer can come back before the send returns.
        self.inner
            .older
            .lock()
            .unwrap()
            .insert(request.as_str().to_owned(), oldest.chat.clone());
        let sent = self.runtime.block_on(async {
            // Despite its `Ms` name, the protocol field takes Unix seconds.
            client
                .fetch_message_history_with_id(
                    &jid,
                    &oldest.id,
                    oldest.from_me,
                    oldest.timestamp,
                    count.min(200) as i32,
                    &request,
                )
                .await
        });
        if let Err(error) = sent {
            self.inner.older.lock().unwrap().remove(request.as_str());
            return Err(CoreError::failed(error));
        }
        Ok(())
    }

    /// A group's name, description and members, from WhatsApp.
    pub fn group_info(&self, chat: String) -> Result<GroupInfo, CoreError> {
        use whatsapp_rust::wacore::iq::groups::ParticipantType;
        let client = self.inner.client()?;
        let jid = parse(&chat)?;
        let metadata = self
            .runtime
            .block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(20),
                    client.groups().fetch_metadata(&jid),
                )
                .await
            })
            .map_err(|_| CoreError::failed("WhatsApp did not answer in time"))?
            .map_err(CoreError::failed)?;
        let mut members = Vec::new();
        for member in &metadata.participants {
            if let (Some(lid), Some(pn)) = (&member.lid, &member.phone_number) {
                self.inner.learn_lid(lid, pn);
            }
            if member.jid.is_lid()
                && let Some(pn) = &member.phone_number
            {
                self.inner.learn_lid(&member.jid, pn);
            }
            members.push(GroupMember {
                id: self.inner.canonical(&member.jid),
                wire_id: member.jid.to_non_ad().to_string(),
                admin: !matches!(member.participant_type, ParticipantType::Member),
                super_admin: matches!(member.participant_type, ParticipantType::SuperAdmin),
            });
        }
        Ok(GroupInfo {
            subject: metadata.subject.clone(),
            description: metadata.description.clone(),
            created: metadata.creation_time.unwrap_or(0) as i64,
            creator: metadata
                .creator_pn
                .as_ref()
                .or(metadata.creator.as_ref())
                .map(|jid| self.inner.canonical(jid)),
            members,
            announcement: metadata.is_announcement,
            locked: metadata.is_locked,
        })
    }

    /// A contact's About text, when they share it with us.
    pub fn about(&self, id: String) -> Result<Option<String>, CoreError> {
        let client = self.inner.client()?;
        let jid = parse(&id)?;
        let found = self
            .runtime
            .block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(20),
                    client.contacts().get_user_info(std::slice::from_ref(&jid)),
                )
                .await
            })
            .map_err(|_| CoreError::failed("WhatsApp did not answer in time"))?
            .map_err(CoreError::failed)?;
        Ok(found
            .into_values()
            .next()
            .and_then(|info| info.status)
            .filter(|status| !status.trim().is_empty()))
    }
}

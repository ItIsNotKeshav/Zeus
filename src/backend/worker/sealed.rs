//! Messages someone scheduled on their phone.
//!
//! WhatsApp delivers one ahead of its time, sealed, and hands every device
//! the key when the time comes. Until then a received one stays hidden: the
//! phone gives no hint of it either. One of ours carries its key from the
//! start, so its text shows with the time it goes out.
//!
//! Zeus only shows these messages. It never schedules or sends one.

use super::*;
use crate::archive::Sealed;
use whatsapp_rust::{ScheduledMessage, ScheduledMessageMetadata, ScheduledRevealKey};

/// How long past its time a sealed message waits for its key, or for word
/// that it was sent, before Zeus says what it can about it.
const GRACE_SECS: i64 = 2 * 60;
/// The furthest ahead WhatsApp schedules, for a history copy without a time.
const FURTHEST_SECS: i64 = 14 * 24 * 60 * 60;

/// A sealed message from the phone's history.
pub(super) struct HistorySealed {
    pub(super) id: String,
    /// `None` in a direct chat, where the chat names the sender.
    pub(super) sender: Option<String>,
    pub(super) from_me: bool,
    pub(super) push_name: Option<String>,
    pub(super) timestamp: i64,
    pub(super) at: Option<i64>,
    pub(super) key: Option<ScheduledRevealKey>,
    pub(super) message: wa::Message,
}

impl HistorySealed {
    /// Reads a history entry holding a sealed message.
    pub(super) fn read(
        info: &wa::WebMessageInfo,
        id: &str,
        sender: Option<String>,
        message: &wa::Message,
    ) -> Option<Self> {
        ScheduledMessage::from_message(message)?;
        let ours = ScheduledMessageMetadata::from_history(info);
        let time = info
            .scheduled_message_metadata
            .as_option()
            .and_then(|metadata| metadata.scheduled_time)
            .filter(|time| *time > 0);
        Some(Self {
            id: id.to_owned(),
            sender,
            from_me: info
                .key
                .as_option()
                .and_then(|key| key.from_me)
                .unwrap_or(false),
            push_name: info.push_name.clone(),
            timestamp: info.message_timestamp.unwrap_or(0) as i64,
            at: time.map(|time| time as i64),
            key: ours.and_then(|metadata| metadata.reveal_key),
            message: message.clone(),
        })
    }
}

/// Whether `message` is one WhatsApp sealed until its scheduled time.
pub(super) fn is_sealed(message: &wa::Message) -> bool {
    ScheduledMessage::from_message(message).is_some()
}

impl Worker {
    /// Takes in a sealed message delivered live. Returns whether it was one.
    pub(super) fn ingest_sealed(
        &mut self,
        chat: &str,
        sender: &str,
        message: &wa::Message,
        info: &MessageInfo,
    ) -> bool {
        let Some(envelope) = ScheduledMessage::from_message(message) else {
            return false;
        };
        let scheduled = info
            .meta_info
            .as_ref()
            .and_then(|meta| meta.scheduled.as_deref());
        let sent = info.timestamp.as_secs();
        let sealed = Sealed {
            chat: chat.to_owned(),
            id: info.id.to_string(),
            key_id: envelope.reveal_key_id().to_owned(),
            sender: sender.to_owned(),
            push_name: info.push_name.to_string(),
            from_me: info.source.is_from_me,
            at: scheduled.map_or(sent, |scheduled| scheduled.scheduled_at as i64),
            raw: message.encode_to_vec(),
        };
        let key = scheduled.and_then(|scheduled| scheduled.reveal_key.as_ref());
        self.file_sealed(sealed, key, sent);
        true
    }

    /// Takes in a sealed message from the phone's history.
    pub(super) fn ingest_history_sealed(&mut self, chat: &str, entry: HistorySealed) {
        let Some(envelope) = ScheduledMessage::from_message(&entry.message) else {
            return;
        };
        let sender = if entry.from_me {
            self.me()
        } else {
            entry
                .sender
                .as_deref()
                .map_or_else(|| chat.to_owned(), |sender| self.canonical_str(sender))
        };
        let sealed = Sealed {
            chat: chat.to_owned(),
            id: entry.id,
            key_id: envelope.reveal_key_id().to_owned(),
            sender,
            push_name: entry.push_name.unwrap_or_default(),
            from_me: entry.from_me,
            at: entry.at.unwrap_or(entry.timestamp + FURTHEST_SECS),
            raw: entry.message.encode_to_vec(),
        };
        self.file_sealed(sealed, entry.key.as_ref(), entry.timestamp);
    }

    /// Opens a sealed message whose key and time are here, or keeps it.
    fn file_sealed(&mut self, sealed: Sealed, key: Option<&ScheduledRevealKey>, sent: i64) {
        if self.predates_removal(&sealed.chat, sent)
            || self.message_was_removed(&sealed.chat, &sealed.id)
        {
            return;
        }
        // Delivered again after it was opened: the message is already here.
        if let Ok(Some(known)) = self.archive.message(&sealed.chat, &sealed.id)
            && !known.content.is_placeholder()
            && !matches!(known.content, Content::Scheduled { .. })
        {
            return;
        }
        let now = crate::util::now();
        if let Some(key) = key
            && let Err(error) = self
                .archive
                .put_reveal_key(&sealed.key_id, key.as_bytes(), now)
        {
            log::warn!("could not keep a scheduled message's key: {error}");
        }
        let key = key.cloned().or_else(|| self.reveal_key_of(&sealed.key_id));
        // Someone else's key only ever comes once the time has. Ours is
        // known from the start, so the clock decides.
        if let Some(key) = &key
            && (!sealed.from_me || sealed.at <= now)
        {
            self.open_sealed(&sealed, key);
            return;
        }
        if let Err(error) = self.archive.put_sealed(&sealed) {
            log::warn!("could not keep a scheduled message: {error}");
            return;
        }
        self.sealed_due = self.archive.next_sealed_due().ok().flatten();
        if sealed.from_me
            && let Some(key) = &key
            && let Some(message) = unseal(&sealed, key)
        {
            let text = classify(&message)
                .map(|content| content.summary())
                .unwrap_or_default();
            self.archive_message(
                stand_in(
                    &sealed,
                    sent,
                    Content::Scheduled {
                        at: sealed.at,
                        text,
                    },
                ),
                Some(sealed.raw.clone()),
                None,
                false,
            );
        }
    }

    fn reveal_key_of(&self, key_id: &str) -> Option<ScheduledRevealKey> {
        self.archive
            .reveal_key(key_id)
            .ok()
            .flatten()
            .map(ScheduledRevealKey::from_bytes)
    }

    /// Files the message inside `sealed` as if it had just arrived.
    fn open_sealed(&mut self, sealed: &Sealed, key: &ScheduledRevealKey) {
        let Some(message) = unseal(sealed, key) else {
            return;
        };
        let (Some(chat), Some(sender)) = (Self::jid_of(&sealed.chat), Self::jid_of(&sealed.sender))
        else {
            return;
        };
        let _ = self.archive.drop_stand_in(&sealed.chat, &sealed.id);
        let _ = self.archive.remove_sealed(&sealed.chat, &sealed.id);
        self.sealed_due = self.archive.next_sealed_due().ok().flatten();
        let info = MessageInfo {
            id: sealed.id.as_str().into(),
            source: MessageSource {
                is_group: ChatKind::from_id(&sealed.chat) == ChatKind::Group,
                chat,
                sender,
                is_from_me: sealed.from_me,
                ..Default::default()
            },
            push_name: sealed.push_name.as_str().into(),
            timestamp: whatsapp_rust::wacore::time::from_secs(sealed.at).unwrap_or_default(),
            ..Default::default()
        };
        self.ingest(&Arc::new(message), &info);
    }

    /// WhatsApp sent a scheduled message: its key opens the copy we hold, or
    /// waits for a copy still on its way.
    pub(super) fn scheduled_revealed(&mut self, key_id: &str, key: &ScheduledRevealKey) {
        if let Err(error) = self
            .archive
            .put_reveal_key(key_id, key.as_bytes(), crate::util::now())
        {
            log::warn!("could not keep a scheduled message's key: {error}");
        }
        for sealed in self.archive.sealed_by_key(key_id).unwrap_or_default() {
            self.open_sealed(&sealed, key);
        }
    }

    /// WhatsApp sent a message we scheduled on the phone.
    pub(super) fn scheduled_posted(&mut self, key_id: &str) {
        if let Some(key) = self.reveal_key_of(key_id) {
            for sealed in self.archive.sealed_by_key(key_id).unwrap_or_default() {
                self.open_sealed(&sealed, &key);
            }
        }
    }

    /// The person who scheduled a message cancelled it. Returns whether it
    /// was one we held for them.
    pub(super) fn cancel_sealed(&mut self, chat: &str, id: &str, sender: &str) -> bool {
        let Ok(Some(sealed)) = self.archive.sealed_message(chat, id) else {
            return false;
        };
        if sealed.sender != sender {
            return false;
        }
        let _ = self.archive.remove_sealed(chat, id);
        self.sealed_due = self.archive.next_sealed_due().ok().flatten();
        if self.archive.drop_stand_in(chat, id).unwrap_or(false) {
            self.emit(Event::MessageDeleted {
                chat: chat.to_owned(),
                id: id.to_owned(),
            });
            self.emit_chat(chat);
        }
        true
    }

    /// Settles sealed messages whose time passed without a word: one of ours
    /// went out, and one whose key never came is left to the phone, saying so
    /// in the chat. Its key can still arrive later and open it.
    pub(super) fn settle_overdue_sealed(&mut self) {
        let through = crate::util::now() - GRACE_SECS;
        if self.syncing || self.sealed_due.is_none_or(|due| due > through) {
            return;
        }
        let overdue = self
            .archive
            .take_overdue_sealed(through)
            .unwrap_or_default();
        self.sealed_due = self.archive.next_sealed_due().ok().flatten();
        for sealed in overdue {
            if let Some(key) = self.reveal_key_of(&sealed.key_id) {
                self.open_sealed(&sealed, &key);
                continue;
            }
            log::info!("a scheduled message's key did not arrive");
            let push_name = (!sealed.push_name.is_empty()).then(|| sealed.push_name.clone());
            self.archive_message(
                stand_in(&sealed, sealed.at, phone_only()),
                Some(sealed.raw.clone()),
                push_name.as_deref(),
                false,
            );
        }
    }

    /// Turns scheduled messages filed as unsupported, before they were
    /// recognised, into a note that they are on the phone: their keys are
    /// long gone.
    pub(super) fn backfill_scheduled_messages(&mut self) {
        const KEY: &str = "scheduled_messages";
        const CURSOR: &str = "scheduled_messages_cursor";
        self.sealed_due = self.archive.next_sealed_due().ok().flatten();
        if self.archive.meta(KEY).ok().flatten().as_deref() == Some("1") {
            return;
        }
        let mut updated = 0;
        let mut after = backfill_cursor(&self.archive, CURSOR);
        loop {
            let rows = match self.archive.unsupported_with_raw(after) {
                Ok(rows) => rows,
                Err(error) => {
                    log::warn!("could not read archived unsupported messages: {error}");
                    return;
                }
            };
            let Some(last) = rows.last().map(|row| row.0) else {
                break;
            };
            let end = rows.len() < crate::archive::BACKFILL_BATCH;
            for (_rowid, chat, id, raw) in rows {
                if wa::Message::decode_from_slice(&raw).is_ok_and(|message| is_sealed(&message))
                    && matches!(
                        self.archive.set_content(&chat, &id, &phone_only(), false),
                        Ok(true)
                    )
                {
                    updated += 1;
                }
            }
            if !store_backfill_cursor(&self.archive, CURSOR, last) {
                log::warn!("could not store scheduled-message backfill progress");
                return;
            }
            if end {
                break;
            }
            after = last;
        }
        let _ = self.archive.set_meta(KEY, "1");
        if updated > 0 {
            log::info!("recognised {updated} archived scheduled messages");
            self.emit_chats();
        }
    }
}

/// "This message can only be seen on your phone."
pub(super) fn phone_only() -> Content {
    Content::PhoneOnly {
        view_once: false,
        live_location: false,
        once: None,
    }
}

/// The message inside, with the secret that reactions and edits need.
fn unseal(sealed: &Sealed, key: &ScheduledRevealKey) -> Option<wa::Message> {
    let raw = wa::Message::decode_from_slice(&sealed.raw).ok()?;
    match ScheduledMessage::from_message(&raw)?.open(key) {
        Ok(message) => Some(message),
        Err(error) => {
            log::warn!("could not open a scheduled message: {error}");
            None
        }
    }
}

/// The row standing for a sealed message, under the message's own id.
fn stand_in(sealed: &Sealed, timestamp: i64, content: Content) -> Message {
    Message {
        id: sealed.id.clone(),
        chat: sealed.chat.clone(),
        sender: sealed.sender.clone(),
        sender_name: (!sealed.from_me && !sealed.push_name.is_empty())
            .then(|| sealed.push_name.clone()),
        from_me: sealed.from_me,
        timestamp,
        content,
        status: Delivery::None,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: Vec::new(),
        edited: false,
        mentions: Vec::new(),
        forwarded: false,
        thumbnail: None,
        history_order: None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::receipt_tests::{PEER, worker};
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    /// A text sealed the way WhatsApp seals it, under [`KEY`].
    fn envelope(text: &str) -> wa::Message {
        use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
        let mut inner = wa::Message::default();
        inner.conversation = Some(text.to_owned());
        let nonce = [3_u8; 12];
        let mut sealed = inner.encode_to_vec();
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &KEY).unwrap())
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut sealed,
            )
            .unwrap();
        let mut reveal = wa::message::ConditionalRevealMessage::default();
        reveal.enc_payload = Some(sealed);
        reveal.enc_iv = Some(nonce.to_vec());
        reveal.reveal_key_id = Some("key-1".to_owned());
        reveal.conditional_reveal_message_type = Some(
            wa::message::conditional_reveal_message::ConditionalRevealMessageType::SCHEDULED_MESSAGE,
        );
        let mut message = wa::Message::default();
        message.conditional_reveal_message = MessageField::some(reveal);
        message
    }

    fn info(from_me: bool, sent: i64, at: i64) -> MessageInfo {
        let mut meta = whatsapp_rust::types::message::MsgMetaInfo::default();
        let mut scheduled =
            ScheduledMessageMetadata::new("key-1", at as u64, ScheduledRevealKey::from_bytes(KEY));
        if !from_me {
            scheduled.reveal_key = None;
        }
        meta.scheduled = Some(Box::new(scheduled));
        MessageInfo {
            id: "m1".into(),
            source: MessageSource {
                chat: PEER.parse().unwrap(),
                sender: PEER.parse().unwrap(),
                is_from_me: from_me,
                ..Default::default()
            },
            timestamp: whatsapp_rust::wacore::time::from_secs(sent).unwrap(),
            meta_info: Some(Box::new(meta)),
            ..Default::default()
        }
    }

    fn stored(worker: &Worker) -> Option<Message> {
        worker.archive.message(PEER, "m1").unwrap()
    }

    fn text(worker: &Worker) -> Option<String> {
        match stored(worker)?.content {
            Content::Text { text, .. } => Some(text),
            _ => None,
        }
    }

    #[test]
    fn a_received_scheduled_message_shows_when_its_key_arrives() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let now = crate::util::now();
        worker.ingest(
            &Arc::new(envelope("good morning")),
            &info(false, now, now + 600),
        );
        assert!(stored(&worker).is_none(), "nothing hints at it before");
        worker.settle_overdue_sealed();
        assert!(stored(&worker).is_none());
        worker.scheduled_revealed("key-1", &ScheduledRevealKey::from_bytes(KEY));
        assert_eq!(text(&worker).as_deref(), Some("good morning"));
        assert_eq!(stored(&worker).unwrap().timestamp, now + 600);
        // Delivered again: the opened message stays.
        worker.ingest(
            &Arc::new(envelope("good morning")),
            &info(false, now, now + 600),
        );
        assert_eq!(text(&worker).as_deref(), Some("good morning"));
    }

    #[test]
    fn a_key_that_arrives_first_opens_the_message() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let now = crate::util::now();
        worker.scheduled_revealed("key-1", &ScheduledRevealKey::from_bytes(KEY));
        worker.ingest(&Arc::new(envelope("hi")), &info(false, now - 900, now - 60));
        assert_eq!(text(&worker).as_deref(), Some("hi"));
    }

    #[test]
    fn a_message_whose_key_never_comes_points_to_the_phone() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let now = crate::util::now();
        worker.ingest(
            &Arc::new(envelope("late")),
            &info(false, now - 900, now - GRACE_SECS - 1),
        );
        assert!(stored(&worker).is_none());
        worker.settle_overdue_sealed();
        assert_eq!(stored(&worker).unwrap().content, phone_only());
        worker.scheduled_revealed("key-1", &ScheduledRevealKey::from_bytes(KEY));
        assert_eq!(text(&worker).as_deref(), Some("late"));
    }

    #[test]
    fn our_own_scheduled_message_shows_its_time_then_goes_out() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let now = crate::util::now();
        worker.ingest(&Arc::new(envelope("standup")), &info(true, now, now + 600));
        assert_eq!(
            stored(&worker).unwrap().content,
            Content::Scheduled {
                at: now + 600,
                text: "standup".to_owned()
            }
        );
        worker.scheduled_posted("key-1");
        assert_eq!(text(&worker).as_deref(), Some("standup"));
        let sent = stored(&worker).unwrap();
        assert!(sent.from_me && sent.status == Delivery::Sent);
        assert_eq!(sent.timestamp, now + 600);
    }

    #[test]
    fn a_cancelled_scheduled_message_leaves_the_chat() {
        let (mut worker, events, _inbox, _wa) = worker();
        let now = crate::util::now();
        worker.ingest(&Arc::new(envelope("oops")), &info(true, now, now + 600));
        let mut key = wa::MessageKey::default();
        key.id = Some("m1".to_owned());
        let mut protocol = wa::message::ProtocolMessage::default();
        protocol.key = MessageField::some(key);
        protocol.r#type = Some(wa::message::protocol_message::Type::MESSAGE_UNSCHEDULE);
        let mut message = wa::Message::default();
        message.protocol_message = MessageField::some(protocol);
        let mut cancel = info(false, now + 5, now + 600);
        cancel.meta_info = None;
        cancel.id = "m2".into();
        worker.ingest(&Arc::new(message.clone()), &cancel);
        assert!(stored(&worker).is_some(), "only its sender can cancel it");
        cancel.source.is_from_me = true;
        worker.ingest(&Arc::new(message), &cancel);
        assert!(stored(&worker).is_none());
        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::MessageDeleted { id, .. } if id == "m1"))
        );
        worker.scheduled_posted("key-1");
        assert!(stored(&worker).is_none());
    }
}

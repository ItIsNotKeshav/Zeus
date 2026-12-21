//! The rows in a group's conversation for people being added, joining,
//! leaving or being removed, and for its recent messages being shared.
//!
//! One change can be told several ways: WhatsApp's answer to what we did
//! here, its notice to the group, and later the phone's history. Whichever
//! comes first files the row and the others find it there.

use super::*;
use crate::model::{GROUP_NOTICE_PREFIX, GroupEvent};
use whatsapp_rust::wacore::stanza::groups::{GroupNotificationAction, GroupParticipantInfo};

impl Worker {
    /// Files the row for a group notification about its members.
    pub(super) fn group_members_changed(&mut self, chat: &str, update: &wa_events::GroupUpdate) {
        let (event, participants) = match &*update.action {
            GroupNotificationAction::Add {
                participants,
                reason,
                ..
            } => match reason.as_deref() {
                Some("invite") => (GroupEvent::Joined, participants),
                _ => (GroupEvent::Added, participants),
            },
            GroupNotificationAction::Remove { participants, .. } => {
                (GroupEvent::Removed, participants)
            }
            _ => return,
        };
        // The notice may name people only by their privacy ids, with their
        // phone numbers beside them.
        if let (Some(lid), Some(pn)) = (&update.participant, &update.participant_pn) {
            self.learn_pair(lid, pn);
        }
        let people = participants
            .iter()
            .map(|participant| self.notice_member(participant))
            .collect();
        let actor = update
            .participant_pn
            .as_ref()
            .or(update.participant.as_ref())
            .map(|jid| self.canonical(jid))
            .unwrap_or_default();
        let timestamp = update.timestamp.as_secs();
        let id = match update.notification_id.as_deref() {
            Some(notification) => {
                format!(
                    "{GROUP_NOTICE_PREFIX}{notification}-{}",
                    update.action_index
                )
            }
            None => local_id(timestamp, update.action_index),
        };
        // A group we were just added to has no row of its own yet.
        self.ensure_chat(chat, None);
        self.tell_group_notice(chat, &id, actor, timestamp, event, people);
    }

    fn notice_member(&mut self, participant: &GroupParticipantInfo) -> String {
        for other in [&participant.phone_number, &participant.lid]
            .into_iter()
            .flatten()
        {
            self.learn_pair(&participant.jid, other);
        }
        self.canonical(
            participant
                .phone_number
                .as_ref()
                .unwrap_or(&participant.jid),
        )
    }

    /// Files the row for something we did in a group's info panel.
    pub(super) fn our_group_notice(&mut self, chat: &str, event: GroupEvent, people: Vec<String>) {
        let now = crate::util::now();
        // Told apart from another change in the same second.
        let id = format!(
            "{}-{}",
            local_id(now, event as u32),
            people
                .first()
                .and_then(|id| id.split('@').next())
                .unwrap_or_default()
        );
        let me = self.me();
        self.tell_group_notice(chat, &id, me, now, event, people);
    }

    /// Files the row for WhatsApp's notice that a member shared the group's
    /// recent messages. Returns whether `base` was one.
    pub(super) fn ingest_history_notice(
        &mut self,
        chat: &str,
        sender: &str,
        base: &wa::Message,
        info: &MessageInfo,
    ) -> bool {
        let Some(Content::GroupNotice { event, people }) = from_history_notice(base) else {
            return false;
        };
        self.tell_group_notice(
            chat,
            &format!("{GROUP_NOTICE_PREFIX}{}", info.id),
            sender.to_owned(),
            info.timestamp.as_secs(),
            event,
            people,
        );
        true
    }

    /// Files a group notice and shows it in the open conversation.
    fn tell_group_notice(
        &mut self,
        chat: &str,
        id: &str,
        actor: String,
        timestamp: i64,
        event: GroupEvent,
        people: Vec<String>,
    ) {
        if let Some(notice) = self.file_group_notice(chat, id, actor, timestamp, event, people) {
            self.emit(Event::Messages {
                chat: chat.to_owned(),
                messages: vec![notice],
                older: false,
                complete: false,
            });
        }
    }

    /// Files a group notice, unless the chat has it already or was cleared
    /// since. It counts as no message: nothing is unread, nothing notifies,
    /// and the chat keeps its place in the list.
    pub(super) fn file_group_notice(
        &mut self,
        chat: &str,
        id: &str,
        actor: String,
        timestamp: i64,
        event: GroupEvent,
        people: Vec<String>,
    ) -> Option<Message> {
        if self.predates_removal(chat, timestamp) {
            return None;
        }
        let mut people: Vec<String> = people.iter().map(|id| self.canonical_str(id)).collect();
        people.sort_unstable();
        people.dedup();
        if people.is_empty() {
            return None;
        }
        let unnamed = actor.is_empty() || actor == chat;
        let alone = unnamed || people.iter().all(|id| *id == actor);
        let event = match event {
            GroupEvent::Added if alone => GroupEvent::Joined,
            GroupEvent::Removed if alone => GroupEvent::Left,
            other => other,
        };
        // Nobody else did it to them, whoever WhatsApp says let them in.
        let sender = if matches!(event, GroupEvent::Joined | GroupEvent::Left) {
            people[0].clone()
        } else {
            actor
        };
        let from_me = self.is_me(&sender);
        let content = Content::GroupNotice { event, people };
        if self
            .archive
            .has_group_notice(chat, &sender, &content, timestamp)
            .unwrap_or(false)
        {
            return None;
        }
        let notice = Message {
            id: id.to_owned(),
            chat: chat.to_owned(),
            sender,
            sender_name: None,
            from_me,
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
        };
        if let Err(error) = self.archive.insert_message(&notice, None) {
            log::warn!("could not file a group notice: {error}");
            return None;
        }
        Some(notice)
    }
}

/// An id for a notice WhatsApp gave none.
fn local_id(timestamp: i64, index: u32) -> String {
    format!("{GROUP_NOTICE_PREFIX}{timestamp}-{index}")
}

/// What a bare notice in the phone's history says about a group's members,
/// people under the ids it used.
pub(super) fn from_stub(info: &wa::WebMessageInfo) -> Option<Content> {
    use wa::web_message_info::StubType;
    let event = match info.message_stub_type? {
        StubType::GROUP_PARTICIPANT_ADD => GroupEvent::Added,
        StubType::GROUP_PARTICIPANT_INVITE | StubType::GROUP_PARTICIPANT_ACCEPT => {
            GroupEvent::Joined
        }
        StubType::GROUP_PARTICIPANT_REMOVE => GroupEvent::Removed,
        StubType::GROUP_PARTICIPANT_LEAVE => GroupEvent::Left,
        _ => return None,
    };
    notice(event, &info.message_stub_parameters)
}

/// What a member's notice that they shared the recent messages says.
pub(super) fn from_history_notice(base: &wa::Message) -> Option<Content> {
    let metadata = base
        .message_history_notice
        .as_option()?
        .message_history_metadata
        .as_option()?;
    notice(GroupEvent::SharedHistory, &metadata.history_receivers)
}

fn notice(event: GroupEvent, people: &[String]) -> Option<Content> {
    let people: Vec<String> = people
        .iter()
        .filter(|id| id.contains('@') && id.parse::<Jid>().is_ok())
        .cloned()
        .collect();
    (!people.is_empty()).then_some(Content::GroupNotice { event, people })
}

#[cfg(test)]
mod tests {
    use super::super::receipt_tests::worker;
    use super::*;

    const GROUP: &str = "120363000000000001@g.us";
    const ADA: &str = "15550000001@s.whatsapp.net";
    const GRACE: &str = "15550000002@s.whatsapp.net";

    fn group_worker() -> (Worker, std::sync::mpsc::Receiver<Event>) {
        let (worker, events, _inbox, _wa) = worker();
        worker.archive.ensure_chat(GROUP, "Club").unwrap();
        (worker, events)
    }

    fn rows(worker: &Worker) -> Vec<Message> {
        worker.archive.messages(GROUP, None, 20).unwrap()
    }

    fn text_from_ada(id: &str, timestamp: i64) -> Message {
        Message {
            id: id.to_owned(),
            chat: GROUP.to_owned(),
            sender: ADA.to_owned(),
            sender_name: None,
            from_me: false,
            timestamp,
            content: Content::text(id),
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

    fn notice_of(event: GroupEvent, people: &[&str]) -> Content {
        Content::GroupNotice {
            event,
            people: people.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    #[test]
    fn one_change_told_three_ways_is_one_row() {
        let (mut worker, _events) = group_worker();
        worker.our_group_notice(
            GROUP,
            GroupEvent::Added,
            vec![GRACE.to_owned(), ADA.to_owned()],
        );
        let now = crate::util::now();
        let me = worker.me();
        let again = worker.file_group_notice(
            GROUP,
            "zapfast-group-server",
            me,
            now + 2,
            GroupEvent::Added,
            vec![ADA.to_owned(), GRACE.to_owned()],
        );
        assert!(again.is_none());
        let rows = rows(&worker);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].content, notice_of(GroupEvent::Added, &[ADA, GRACE]));
        assert!(rows[0].from_me);
    }

    #[test]
    fn a_notice_is_no_message() {
        let (mut worker, events) = group_worker();
        let before = worker.archive.chat(GROUP).unwrap().unwrap();
        worker.tell_group_notice(
            GROUP,
            "zapfast-group-1",
            ADA.to_owned(),
            crate::util::now(),
            GroupEvent::Added,
            vec![GRACE.to_owned()],
        );
        let after = worker.archive.chat(GROUP).unwrap().unwrap();
        assert_eq!(rows(&worker).len(), 1);
        assert_eq!(after.unread, 0);
        assert_eq!(after.last_activity, before.last_activity);
        assert!(after.last.is_none(), "the chat list keeps its last message");
        assert!(
            !events
                .try_iter()
                .any(|event| matches!(event, Event::Incoming { .. }))
        );
    }

    /// A notice newer than an unread message takes neither its receipt nor
    /// its place in the unread count.
    #[test]
    fn a_notice_is_not_read_in_a_messages_place() {
        let (mut worker, _events) = group_worker();
        let now = crate::util::now();
        for (id, at) in [("m1", now - 60), ("m2", now - 50)] {
            let row = text_from_ada(id, at);
            worker.archive.insert_message(&row, None).unwrap();
        }
        worker.archive.set_unread(GROUP, 2).unwrap();
        worker.file_group_notice(
            GROUP,
            "zapfast-group-1",
            ADA.to_owned(),
            now - 10,
            GroupEvent::Added,
            vec![GRACE.to_owned()],
        );
        assert_eq!(
            worker.archive.unread_incoming(GROUP, 1).unwrap(),
            [("m2".to_owned(), ADA.to_owned())]
        );
        worker.archive.mark_read_to(GROUP, "m2").unwrap();
        assert_eq!(worker.archive.chat(GROUP).unwrap().unwrap().unread, 0);
        worker.archive.set_unread(GROUP, 2).unwrap();
        worker.archive.mark_read_through(GROUP, now - 50).unwrap();
        assert_eq!(worker.archive.chat(GROUP).unwrap().unwrap().unread, 0);
    }

    /// History that ends in a notice keeps the time of its last message.
    #[test]
    fn a_notice_in_history_does_not_move_the_chat() {
        use wa::web_message_info::StubType;
        let entry = |id: &str, at: u64| {
            let mut key = wa::MessageKey::default();
            key.id = Some(id.to_owned());
            key.remote_jid = Some(GROUP.to_owned());
            key.participant = Some(ADA.to_owned());
            let mut info = wa::WebMessageInfo::default();
            info.key = MessageField::some(key);
            info.message_timestamp = Some(at);
            info
        };
        let mut text = entry("m1", 1_000);
        let mut body = wa::Message::default();
        body.conversation = Some("hello".to_owned());
        text.message = MessageField::some(body);
        let mut joined = entry("n1", 2_000);
        joined.message_stub_type = Some(StubType::GROUP_PARTICIPANT_ADD);
        joined.message_stub_parameters = vec![GRACE.to_owned()];
        let mut conversation = wa::Conversation::default();
        conversation.id = GROUP.to_owned();
        conversation.messages = [text, joined]
            .into_iter()
            .map(|info| {
                let mut entry = wa::HistorySyncMsg::default();
                entry.message = MessageField::some(info);
                entry
            })
            .collect();
        let parsed = parse_conversation(conversation);
        assert_eq!(parsed.messages.len(), 2);
        assert_eq!(parsed.last_activity, 1_000);
    }

    #[test]
    fn acting_on_oneself_is_joining_and_leaving() {
        let (mut worker, _events) = group_worker();
        for (id, event) in [("1", GroupEvent::Added), ("2", GroupEvent::Removed)] {
            worker.file_group_notice(
                GROUP,
                &format!("{GROUP_NOTICE_PREFIX}{id}"),
                ADA.to_owned(),
                crate::util::now(),
                event,
                vec![ADA.to_owned()],
            );
        }
        let contents: Vec<_> = rows(&worker).into_iter().map(|row| row.content).collect();
        assert_eq!(
            contents,
            [
                notice_of(GroupEvent::Joined, &[ADA]),
                notice_of(GroupEvent::Left, &[ADA])
            ]
        );
    }

    #[test]
    fn the_phones_bare_notices_are_read() {
        use wa::web_message_info::StubType;
        let mut info = wa::WebMessageInfo::default();
        info.message_stub_type = Some(StubType::GROUP_PARTICIPANT_REMOVE);
        info.message_stub_parameters = vec![ADA.to_owned(), "not a person".to_owned()];
        assert_eq!(
            from_stub(&info),
            Some(notice_of(GroupEvent::Removed, &[ADA]))
        );
        info.message_stub_type = Some(StubType::GROUP_CHANGE_SUBJECT);
        assert_eq!(from_stub(&info), None);
    }
}

//! WhatsApp lists (Business labels) kept in step with the phone.
//!
//! The phone keeps custom lists and the chats on them in the `regular`
//! app-state collection. The library hands each change over as a
//! `LabelEditUpdate` (a list's name, colour, order or deletion) or a
//! `LabelAssociationUpdate` (a chat put on or taken off a list); both are filed
//! in `archive::labels` beside the local labels, which never leave this
//! computer and are never touched here.
//!
//! A change made here is filed first, so the interface answers at once, then
//! written through the library's guarded label calls, which bind the write to
//! one connection. Whatever happens, the library's verified view is read back
//! afterwards and replaces what was filed, so a refused write puts back what
//! the phone has instead of leaving the two apart.
//!
//! Chats on a list may be named by privacy id (LID). They are filed under the
//! phone-number chat the rest of Zeus uses, and the id the phone wrote is kept
//! beside it so taking the label off names the same index.

use super::*;
use crate::archive::{PhoneLabel, SYNCED_LABEL_LIMIT, phone_color_index, synced_wire_id};
use whatsapp_rust::{ChatLabel, ChatLabelChange, ChatLabelsSyncState, ChatLabelsView};

/// Archive meta key: the library was asked once to rebuild its label view for
/// an account paired before it kept one.
const REBUILT_META: &str = "phone_labels_rebuilt";

/// What the library's verified view says, in the archive's terms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneView {
    pub labels: Vec<PhoneLabel>,
    /// `(wire label id, chat id as the phone wrote it)`.
    pub memberships: Vec<(String, String)>,
}

/// What a change made here looked like before, put back when the phone
/// refused it and its view could not be read either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhoneUndo {
    /// A renamed or recoloured list, as it was.
    Label(PhoneLabel),
    /// A deleted list and the chats that wore it, as `(chat, wire chat)`.
    Deleted {
        label: PhoneLabel,
        chats: Vec<(String, String)>,
    },
    /// One chat's label changes, to be reversed.
    Chat {
        chat: String,
        changes: crate::archive::PhoneLabelChanges,
    },
}

/// What a write to the phone, or a reading of its lists, came back with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneAnswer {
    /// A list the phone took, filed before the view.
    pub written: Option<PhoneLabel>,
    /// The library's complete view, when it has one; it replaces what is
    /// filed.
    pub view: Option<PhoneView>,
    /// The phone did not take the change.
    pub failed: bool,
    /// The one-time rebuild was asked for.
    pub rebuilt: bool,
    /// The account session the work started in: an answer from before a
    /// logout or account switch is dropped.
    pub session: u64,
    /// Put back when the change failed and no view came.
    pub undo: Option<PhoneUndo>,
}

/// What one list edit from the phone does here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PhoneEdit {
    Upsert(PhoneLabel),
    Remove,
}

/// Whether a list is one Zeus shows: a custom list or a Business label, not a
/// built-in one (Unread, Groups, Favorites…) the chips already cover, and not
/// one the phone switched off.
fn shown(label: &ChatLabel) -> bool {
    label.is_custom() && label.is_active != Some(false)
}

/// Reads a list edit from the phone.
pub(super) fn edit_from_phone(
    label_id: &str,
    action: &wa::sync_action_value::LabelEditAction,
) -> PhoneEdit {
    use whatsapp_rust::waproto::protobuf::Enumeration as _;
    if action.deleted == Some(true) {
        return PhoneEdit::Remove;
    }
    let mut label = ChatLabel::new(label_id, action.name.clone().unwrap_or_default());
    label.predefined_id = action.predefined_id;
    label.is_active = action.is_active;
    label.list_type = action.r#type.map(|kind| kind.to_i32());
    if !shown(&label) || label.name.trim().is_empty() {
        return PhoneEdit::Remove;
    }
    PhoneEdit::Upsert(PhoneLabel {
        wire_id: label_id.to_owned(),
        name: label.name,
        color: action.color,
        order_index: action.order_index,
    })
}

/// The view in the archive's terms, once it is complete and verified. A
/// partial or missing view says nothing about what the phone lacks.
pub(crate) fn phone_view(view: &ChatLabelsView) -> Option<PhoneView> {
    if !view.is_synced() {
        return None;
    }
    let labels: Vec<PhoneLabel> = view
        .labels
        .iter()
        .filter(|label| shown(label))
        .map(|label| PhoneLabel {
            wire_id: label.id.clone(),
            name: label.name.clone(),
            color: label.color,
            order_index: label.order_index,
        })
        .collect();
    let memberships = view
        .memberships
        .iter()
        .filter(|membership| {
            labels
                .iter()
                .any(|label| label.wire_id == membership.label_id)
        })
        .map(|membership| (membership.label_id.clone(), membership.chat_jid.to_string()))
        .collect();
    Some(PhoneView {
        labels,
        memberships,
    })
}

/// A free id for a new list: one past the largest decimal id in use, built-in
/// lists included, as WhatsApp Web allocates them. IDs are account-wide
/// upsert keys, so reusing one would replace a list.
pub(super) fn next_list_id(labels: &[ChatLabel]) -> String {
    let largest = labels
        .iter()
        .filter_map(|label| label.id.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    (largest + 1).to_string()
}

/// Whether a new list named `name` fits: under the ceiling and not taken.
pub(super) fn creation_refusal(labels: &[ChatLabel], name: &str) -> Option<&'static str> {
    let custom: Vec<&ChatLabel> = labels.iter().filter(|label| shown(label)).collect();
    if custom.len() >= SYNCED_LABEL_LIMIT {
        return Some("full");
    }
    let lower = name.to_lowercase();
    custom
        .iter()
        .any(|label| label.name.to_lowercase() == lower)
        .then_some("taken")
}

use crate::archive::{PHONE_LABELS_NOT_WRITTEN as NOT_WRITTEN, PHONE_LABELS_OFFLINE as OFFLINE};

type WriteResult = Result<Option<PhoneLabel>, String>;

impl Worker {
    /// A list's definition arrived from the phone.
    pub(super) fn phone_label_edited(&mut self, update: &wa_events::LabelEditUpdate) {
        let chats = match edit_from_phone(&update.label_id, &update.action) {
            PhoneEdit::Upsert(label) => {
                if let Err(error) = self.archive.upsert_phone_label(&label, crate::util::now()) {
                    log::warn!("could not file a phone label: {error}");
                    return;
                }
                // Chats put on the list before its definition came show it now.
                self.archive
                    .phone_label_chats(&label.wire_id)
                    .unwrap_or_default()
            }
            PhoneEdit::Remove => match self.archive.remove_phone_label(&update.label_id) {
                Ok(chats) => chats,
                Err(error) => {
                    log::warn!("could not drop a phone label: {error}");
                    return;
                }
            },
        };
        self.emit_labels();
        for chat in chats {
            self.emit_chat(&chat);
        }
    }

    /// A chat was put on a list on the phone, or taken off.
    pub(super) async fn phone_label_worn(&mut self, update: &wa_events::LabelAssociationUpdate) {
        let chat = self.canonical_sync_chat(&update.chat_jid).await;
        let labeled = update.action.labeled.unwrap_or(false);
        match self.archive.set_phone_membership(
            &chat,
            &update.label_id,
            &update.chat_jid.to_string(),
            labeled,
        ) {
            Ok(true) => self.emit_chat(&chat),
            Ok(false) => {}
            Err(error) => log::warn!("could not file a phone label on a chat: {error}"),
        }
    }

    /// Files a complete view from the phone over the one kept here.
    pub(super) async fn apply_phone_view(&mut self, view: PhoneView) {
        let mut memberships = Vec::with_capacity(view.memberships.len());
        for (label, wire_chat) in view.memberships {
            let chat = match wire_chat.parse::<Jid>() {
                Ok(jid) => self.canonical_sync_chat(&jid).await,
                Err(_) => continue,
            };
            memberships.push((chat, label, wire_chat));
        }
        match self
            .archive
            .replace_phone_labels(&view.labels, &memberships, crate::util::now())
        {
            Ok(changed) => {
                self.emit_labels();
                for chat in changed {
                    self.emit_chat(&chat);
                }
            }
            Err(error) => log::warn!("could not file the phone's labels: {error}"),
        }
    }

    /// The answer to a write, or to a reading of the view. One that started
    /// before a logout or account switch is dropped: it would bring the old
    /// account's lists back into the archive.
    pub(super) async fn phone_labels_answered(&mut self, answer: PhoneAnswer) {
        if answer.session != self.account_session {
            log::info!("phone labels: dropped an answer from an earlier session");
            return;
        }
        if answer.rebuilt {
            self.phone_labels_rebuilt();
        }
        if answer.failed {
            self.emit(Event::Error(NOT_WRITTEN.to_owned()));
        }
        if let Some(label) = answer.written
            && self
                .archive
                .upsert_phone_label(&label, crate::util::now())
                .is_ok()
        {
            self.emit_labels();
        }
        match (answer.view, answer.undo) {
            (Some(view), _) => self.apply_phone_view(view).await,
            // Without a view, nothing says what the phone has: put back what
            // was there before the change, so it does not pass for the phone's.
            (None, Some(undo)) if answer.failed => self.undo_phone_change(undo),
            (None, _) => {}
        }
    }

    /// Reverses a change made here that the phone refused.
    fn undo_phone_change(&mut self, undo: PhoneUndo) {
        match undo {
            PhoneUndo::Label(label) => {
                if let Err(error) = self.archive.upsert_phone_label(&label, crate::util::now()) {
                    log::warn!("could not put a phone label back: {error}");
                }
                self.emit_labels();
            }
            PhoneUndo::Deleted { label, chats } => {
                if let Err(error) = self.archive.upsert_phone_label(&label, crate::util::now()) {
                    log::warn!("could not put a phone label back: {error}");
                    return;
                }
                for (chat, wire_chat) in &chats {
                    let _ =
                        self.archive
                            .set_phone_membership(chat, &label.wire_id, wire_chat, true);
                }
                self.emit_labels();
                for (chat, _) in chats {
                    self.emit_chat(&chat);
                }
            }
            PhoneUndo::Chat { chat, changes } => {
                for label in &changes.added {
                    let _ = self
                        .archive
                        .set_phone_membership(&chat, label, &chat, false);
                }
                for (label, wire_chat) in &changes.removed {
                    let _ = self
                        .archive
                        .set_phone_membership(&chat, label, wire_chat, true);
                }
                self.emit_chat(&chat);
            }
        }
    }

    /// Reads the phone's lists once the connection has caught up. An account
    /// paired before the library kept a label view has none yet; the library
    /// is asked once to rebuild it from the server's snapshot.
    pub(super) fn read_phone_labels(&self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let rebuild = !matches!(self.archive.meta(REBUILT_META), Ok(Some(_)));
        let commands = self.commands.clone();
        let session = self.account_session;
        tokio::spawn(async move {
            let labels = client.labels();
            let mut view = match labels.view().await {
                Ok(view) => view,
                Err(error) => {
                    log::warn!("could not read the phone's labels: {error}");
                    return;
                }
            };
            let mut rebuilt = false;
            if rebuild && view.sync_state == ChatLabelsSyncState::Uninitialized {
                match labels.rebuild().await {
                    Ok(answer) => {
                        rebuilt = true;
                        view = answer.view;
                    }
                    Err(error) => log::warn!("could not rebuild the phone's labels: {error}"),
                }
            }
            let _ = commands.send(Command::PhoneLabels(PhoneAnswer {
                view: phone_view(&view),
                rebuilt,
                session,
                ..PhoneAnswer::default()
            }));
        });
    }

    /// Runs one write against the phone, then reads the view back. `undo`
    /// puts back a change already filed here if the write fails and the view
    /// cannot be read.
    fn write_phone_labels<F, Fut>(&self, undo: Option<PhoneUndo>, write: F)
    where
        F: FnOnce(Arc<Client>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = WriteResult> + Send + 'static,
    {
        let Some(client) = self.client.clone() else {
            self.emit(Event::Error(OFFLINE.to_owned()));
            return;
        };
        let commands = self.commands.clone();
        let session = self.account_session;
        tokio::spawn(async move {
            let (written, failed) = match write(client.clone()).await {
                Ok(written) => (written, false),
                Err(error) => {
                    log::warn!("label change not written to the phone: {error}");
                    (None, true)
                }
            };
            let view = match client.labels().view().await {
                Ok(view) => phone_view(&view),
                Err(_) => None,
            };
            let _ = commands.send(Command::PhoneLabels(PhoneAnswer {
                written,
                view,
                failed,
                rebuilt: false,
                session,
                undo,
            }));
        });
    }

    /// Makes a new list on the phone. It is filed here once the phone took it,
    /// since only then is its id known.
    pub(super) fn create_phone_label(&mut self, name: String, color_hex: String) {
        let color = phone_color_index(&color_hex);
        self.write_phone_labels(None, move |client| async move {
            let labels = client.labels();
            let guard = labels.guard().map_err(|error| error.to_string())?;
            let view = guard.view().await.map_err(|error| error.to_string())?;
            if !view.is_synced() {
                return Err("the phone's lists are not loaded yet".to_owned());
            }
            if let Some(refusal) = creation_refusal(&view.labels, &name) {
                return Err(format!("list refused: {refusal}"));
            }
            let mut label = ChatLabel::custom(next_list_id(&view.labels), name);
            label.color = Some(color);
            guard
                .write_label(&label)
                .await
                .map_err(|error| error.to_string())?;
            Ok(Some(PhoneLabel {
                wire_id: label.id,
                name: label.name,
                color: label.color,
                order_index: label.order_index,
            }))
        });
    }

    /// Renames and recolours a list here, then on the phone. The phone's own
    /// definition is edited, so fields Zeus does not show are kept.
    pub(super) fn update_phone_label(&mut self, id: &str, name: &str, color_hex: &str) {
        let Some(wire_id) = synced_wire_id(id).map(str::to_owned) else {
            return;
        };
        if self.client.is_none() {
            self.emit(Event::Error(OFFLINE.to_owned()));
            return;
        }
        let before = self.archive.phone_label(&wire_id).ok().flatten();
        match self.archive.update_label(id, name, color_hex) {
            Ok(true) => self.emit_labels(),
            Ok(false) => {
                log::info!("phone label not updated: gone, empty, or taken");
                return;
            }
            Err(error) => {
                log::warn!("could not update a phone label: {error}");
                return;
            }
        }
        let Ok(Some(filed)) = self.archive.phone_label(&wire_id) else {
            return;
        };
        self.write_phone_labels(before.map(PhoneUndo::Label), move |client| async move {
            let labels = client.labels();
            let guard = labels.guard().map_err(|error| error.to_string())?;
            let view = guard.view().await.map_err(|error| error.to_string())?;
            let Some(mut label) = view.label(&wire_id).cloned() else {
                return Err("the list is not on the phone".to_owned());
            };
            label.name = filed.name;
            label.color = filed.color;
            guard
                .write_label(&label)
                .await
                .map_err(|error| error.to_string())?;
            Ok(None)
        });
    }

    /// Deletes a list here, then on the phone.
    pub(super) fn delete_phone_label(&mut self, id: &str) {
        let Some(wire_id) = synced_wire_id(id).map(str::to_owned) else {
            return;
        };
        if self.client.is_none() {
            self.emit(Event::Error(OFFLINE.to_owned()));
            return;
        }
        let undo = match (
            self.archive.phone_label(&wire_id),
            self.archive.phone_label_memberships(&wire_id),
        ) {
            (Ok(Some(label)), Ok(chats)) => Some(PhoneUndo::Deleted { label, chats }),
            _ => None,
        };
        match self.archive.remove_phone_label(&wire_id) {
            Ok(chats) => {
                self.emit_labels();
                for chat in chats {
                    self.emit_chat(&chat);
                }
            }
            Err(error) => {
                log::warn!("could not delete a phone label: {error}");
                return;
            }
        }
        self.write_phone_labels(undo, move |client| async move {
            let labels = client.labels();
            let guard = labels.guard().map_err(|error| error.to_string())?;
            guard
                .delete_label(&wire_id)
                .await
                .map_err(|error| error.to_string())?;
            Ok(None)
        });
    }

    /// Replaces one chat's labels: local ones here only, phone ones here and
    /// on the phone in one patch.
    pub(super) fn set_chat_labels(&mut self, chat: &str, labels: &[String]) {
        let phone_change = labels.iter().any(|label| synced_wire_id(label).is_some())
            || self
                .archive
                .chat_labels(chat)
                .unwrap_or_default()
                .iter()
                .any(|label| synced_wire_id(label).is_some());
        if phone_change && self.client.is_none() {
            // Local labels still change; phone ones wait for a connection.
            let kept: Vec<String> = self
                .archive
                .chat_labels(chat)
                .unwrap_or_default()
                .into_iter()
                .filter(|label| synced_wire_id(label).is_some())
                .chain(
                    labels
                        .iter()
                        .filter(|label| synced_wire_id(label).is_none())
                        .cloned(),
                )
                .collect();
            if let Err(error) = self.archive.set_chat_labels(chat, &kept) {
                log::warn!("could not assign labels: {error}");
            }
            if kept.len() != labels.len() || labels.iter().any(|label| !kept.contains(label)) {
                self.emit(Event::Error(OFFLINE.to_owned()));
            }
            self.emit_chat(chat);
            return;
        }
        let changes = match self.archive.set_chat_labels(chat, labels) {
            Ok(changes) => changes,
            Err(error) => {
                log::warn!("could not assign labels: {error}");
                return;
            }
        };
        self.emit_chat(chat);
        if changes.is_empty() {
            return;
        }
        let chat = chat.to_owned();
        let undo = PhoneUndo::Chat {
            chat: chat.clone(),
            changes: changes.clone(),
        };
        self.write_phone_labels(Some(undo), move |client| async move {
            let chat_jid: Jid = chat.parse().map_err(|_| "bad chat id".to_owned())?;
            let removed: Vec<(String, Jid)> = changes
                .removed
                .iter()
                .filter_map(|(label, wire_chat)| Some((label.clone(), wire_chat.parse().ok()?)))
                .collect();
            let mut batch: Vec<ChatLabelChange<'_>> = Vec::new();
            for label in &changes.added {
                batch.push(ChatLabelChange::Add {
                    label_id: label,
                    chat_jid: &chat_jid,
                });
            }
            for (label, wire_chat) in &removed {
                batch.push(ChatLabelChange::Remove {
                    label_id: label,
                    chat_jid: wire_chat,
                });
            }
            if batch.is_empty() {
                return Ok(None);
            }
            let labels = client.labels();
            let guard = labels.guard().map_err(|error| error.to_string())?;
            guard
                .apply_chat_labels(&batch)
                .await
                .map_err(|error| error.to_string())?;
            Ok(None)
        });
    }

    /// Notes that the one-time rebuild was asked for.
    pub(super) fn phone_labels_rebuilt(&self) {
        let _ = self.archive.set_meta(REBUILT_META, "1");
    }
}

#[cfg(test)]
mod tests {
    use super::super::receipt_tests::worker;
    use super::*;
    use whatsapp_rust::ChatLabelMembership;

    const PEER: &str = "4915550002222@s.whatsapp.net";
    const PEER_LID: &str = "99887766@lid";

    fn edit(name: &str) -> wa::sync_action_value::LabelEditAction {
        let mut action = wa::sync_action_value::LabelEditAction::default();
        action.name = Some(name.to_owned());
        action.color = Some(3);
        action
    }

    fn edit_event(
        id: &str,
        action: wa::sync_action_value::LabelEditAction,
    ) -> Arc<wa_events::Event> {
        Arc::new(wa_events::Event::LabelEditUpdate(
            wa_events::LabelEditUpdate::builder()
                .label_id(id.to_owned())
                .timestamp(whatsapp_rust::wacore::time::now_utc())
                .action(Box::new(action))
                .from_full_sync(false)
                .build(),
        ))
    }

    fn worn_event(id: &str, chat: &str, labeled: bool) -> Arc<wa_events::Event> {
        let mut action = wa::sync_action_value::LabelAssociationAction::default();
        action.labeled = Some(labeled);
        Arc::new(wa_events::Event::LabelAssociationUpdate(
            wa_events::LabelAssociationUpdate::builder()
                .label_id(id.to_owned())
                .chat_jid(chat.parse().unwrap())
                .timestamp(whatsapp_rust::wacore::time::now_utc())
                .action(Box::new(action))
                .from_full_sync(false)
                .build(),
        ))
    }

    #[test]
    fn built_in_and_deleted_lists_are_not_filed() {
        use wa::sync_action_value::label_edit_action::ListType;
        let mut custom = edit("Clients");
        custom.r#type = Some(ListType::CUSTOM);
        assert!(
            matches!(edit_from_phone("4", &custom), PhoneEdit::Upsert(label)
            if label.name == "Clients" && label.color == Some(3))
        );
        // A Business label made before lists had a type is still a label.
        assert!(matches!(
            edit_from_phone("5", &edit("Paid")),
            PhoneEdit::Upsert(_)
        ));
        let mut unread = edit("Unread");
        unread.r#type = Some(ListType::UNREAD);
        unread.predefined_id = Some(1);
        assert_eq!(edit_from_phone("1", &unread), PhoneEdit::Remove);
        let mut deleted = edit("Gone");
        deleted.deleted = Some(true);
        assert_eq!(edit_from_phone("6", &deleted), PhoneEdit::Remove);
        let mut off = edit("Off");
        off.r#type = Some(ListType::CUSTOM);
        off.is_active = Some(false);
        assert_eq!(edit_from_phone("7", &off), PhoneEdit::Remove);
    }

    #[test]
    fn new_list_ids_follow_the_largest_in_use() {
        assert_eq!(next_list_id(&[]), "1");
        let labels = [
            ChatLabel::custom("3", "A"),
            ChatLabel::new("12", "Built in"),
            ChatLabel::custom("__meta_ai_list__", "AI"),
        ];
        assert_eq!(next_list_id(&labels), "13");
    }

    #[test]
    fn a_new_list_respects_the_ceiling_and_unique_names() {
        let mut labels: Vec<ChatLabel> = (1..=SYNCED_LABEL_LIMIT)
            .map(|index| ChatLabel::custom(index.to_string(), format!("List {index}")))
            .collect();
        assert_eq!(creation_refusal(&labels, "Another"), Some("full"));
        labels.pop();
        assert_eq!(creation_refusal(&labels, "list 1"), Some("taken"));
        assert_eq!(creation_refusal(&labels, "Another"), None);
    }

    #[test]
    fn only_a_verified_view_is_filed() {
        let peer: Jid = PEER.parse().unwrap();
        let mut view = ChatLabelsView::uninitialized();
        assert!(phone_view(&view).is_none(), "an unknown view says nothing");
        view.sync_state = ChatLabelsSyncState::Synced { version: 4 };
        let mut unread = ChatLabel::new("1", "Unread");
        unread.predefined_id = Some(1);
        view.labels = vec![ChatLabel::custom("2", "Clients"), unread];
        view.memberships = vec![
            ChatLabelMembership::new("2", peer.clone()),
            ChatLabelMembership::new("1", peer),
        ];
        let filed = phone_view(&view).expect("a synced view");
        assert_eq!(filed.labels.len(), 1, "built-in lists are left out");
        assert_eq!(filed.labels[0].wire_id, "2");
        assert_eq!(
            filed.memberships,
            vec![("2".to_owned(), PEER.to_owned())],
            "and so are the chats on them"
        );
    }

    #[tokio::test]
    async fn lists_and_their_chats_arrive_from_the_phone() {
        let (mut worker, events, _inbox, _wa) = worker();
        worker.archive.ensure_chat(PEER, "Ana").unwrap();
        let local = worker
            .archive
            .create_label("On this computer", "#111111", 1)
            .unwrap()
            .unwrap();
        worker
            .archive
            .set_chat_labels(PEER, std::slice::from_ref(&local.id))
            .unwrap();

        // The chat is put on the list before the list itself arrives.
        worker.handle_wa_event(worn_event("8", PEER, true)).await;
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec![local.id.clone()]
        );
        worker
            .handle_wa_event(edit_event("8", edit("Clients")))
            .await;
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec![local.id.clone(), "wa:8".to_owned()],
            "the local label stays and the phone's joins it"
        );
        let shown = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Labels(labels) => Some(labels),
                _ => None,
            })
            .last()
            .expect("labels are sent");
        assert_eq!(shown.len(), 2);
        assert!(shown.iter().any(|label| label.id == "wa:8" && label.synced));

        worker.handle_wa_event(worn_event("8", PEER, false)).await;
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec![local.id.clone()]
        );

        let mut deleted = edit("Clients");
        deleted.deleted = Some(true);
        worker.handle_wa_event(edit_event("8", deleted)).await;
        assert_eq!(worker.archive.labels().unwrap(), vec![local]);
    }

    #[tokio::test]
    async fn a_list_naming_a_chat_by_privacy_id_files_it_under_the_phone_number() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.archive.ensure_chat(PEER, "Ana").unwrap();
        worker.learn_lid(
            PEER_LID.trim_end_matches("@lid"),
            PEER.trim_end_matches("@s.whatsapp.net"),
        );
        worker
            .handle_wa_event(edit_event("3", edit("Family")))
            .await;
        worker
            .handle_wa_event(worn_event("3", PEER_LID, true))
            .await;
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec!["wa:3".to_owned()]
        );
        assert!(worker.archive.chat_labels(PEER_LID).unwrap().is_empty());

        // Taking it off here names the chat the way the phone does.
        let changes = worker.archive.set_chat_labels(PEER, &[]).unwrap();
        assert_eq!(changes.removed, vec![("3".to_owned(), PEER_LID.to_owned())]);
    }

    #[tokio::test]
    async fn a_view_from_the_phone_replaces_only_phone_labels() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.archive.ensure_chat(PEER, "Ana").unwrap();
        worker.learn_lid(
            PEER_LID.trim_end_matches("@lid"),
            PEER.trim_end_matches("@s.whatsapp.net"),
        );
        let local = worker
            .archive
            .create_label("Mine", "#111111", 1)
            .unwrap()
            .unwrap();
        worker.handle_wa_event(edit_event("9", edit("Stale"))).await;
        let view = PhoneView {
            labels: vec![PhoneLabel {
                wire_id: "10".to_owned(),
                name: "Fresh".to_owned(),
                color: Some(2),
                order_index: None,
            }],
            memberships: vec![("10".to_owned(), PEER_LID.to_owned())],
        };
        let session = worker.account_session;
        worker
            .phone_labels_answered(PhoneAnswer {
                view: Some(view),
                session,
                ..PhoneAnswer::default()
            })
            .await;
        let labels = worker.archive.labels().unwrap();
        assert_eq!(
            labels
                .iter()
                .map(|label| label.id.as_str())
                .collect::<Vec<_>>(),
            vec![local.id.as_str(), "wa:10"]
        );
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec!["wa:10".to_owned()]
        );
    }

    fn failed(undo: PhoneUndo, session: u64) -> PhoneAnswer {
        PhoneAnswer {
            failed: true,
            session,
            undo: Some(undo),
            ..PhoneAnswer::default()
        }
    }

    #[tokio::test]
    async fn a_refused_change_without_a_view_is_put_back() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.archive.ensure_chat(PEER, "Ana").unwrap();
        worker
            .handle_wa_event(edit_event("2", edit("Clients")))
            .await;
        worker
            .archive
            .set_phone_membership(PEER, "2", PEER_LID, true)
            .unwrap();
        let before = worker.archive.phone_label("2").unwrap().unwrap();
        let session = worker.account_session;

        // A rename the phone refused, with no view to say what it has.
        worker
            .archive
            .update_label("wa:2", "Renamed", "#000000")
            .unwrap();
        worker
            .phone_labels_answered(failed(PhoneUndo::Label(before.clone()), session))
            .await;
        assert_eq!(
            worker.archive.phone_label("2").unwrap(),
            Some(before.clone())
        );

        // A delete the phone refused brings the list and its chat back.
        let chats = worker.archive.phone_label_memberships("2").unwrap();
        worker.archive.remove_phone_label("2").unwrap();
        worker
            .phone_labels_answered(failed(
                PhoneUndo::Deleted {
                    label: before.clone(),
                    chats,
                },
                session,
            ))
            .await;
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec!["wa:2".to_owned()]
        );

        // A chat taken off the list goes back on, under the phone's chat id.
        let changes = worker.archive.set_chat_labels(PEER, &[]).unwrap();
        worker
            .phone_labels_answered(failed(
                PhoneUndo::Chat {
                    chat: PEER.to_owned(),
                    changes,
                },
                session,
            ))
            .await;
        assert_eq!(
            worker.archive.phone_label_memberships("2").unwrap(),
            vec![(PEER.to_owned(), PEER_LID.to_owned())]
        );
    }

    #[tokio::test]
    async fn an_answer_from_an_earlier_session_is_dropped() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let stale = worker.account_session;
        worker.account_session = worker.account_session.wrapping_add(1);
        worker
            .phone_labels_answered(PhoneAnswer {
                view: Some(PhoneView {
                    labels: vec![PhoneLabel {
                        wire_id: "4".to_owned(),
                        name: "Old account".to_owned(),
                        color: None,
                        order_index: None,
                    }],
                    memberships: Vec::new(),
                }),
                written: Some(PhoneLabel {
                    wire_id: "5".to_owned(),
                    name: "Also old".to_owned(),
                    color: None,
                    order_index: None,
                }),
                session: stale,
                ..PhoneAnswer::default()
            })
            .await;
        assert!(
            worker.archive.labels().unwrap().is_empty(),
            "a logout's late answer leaves the archive alone"
        );
    }

    #[tokio::test]
    async fn offline_phone_label_changes_keep_local_ones_going() {
        let (mut worker, events, _inbox, _wa) = worker();
        worker.archive.ensure_chat(PEER, "Ana").unwrap();
        let local = worker
            .archive
            .create_label("Mine", "#111111", 1)
            .unwrap()
            .unwrap();
        worker
            .handle_wa_event(edit_event("2", edit("Clients")))
            .await;
        assert!(worker.client.is_none());
        worker.set_chat_labels(PEER, &[local.id.clone(), "wa:2".to_owned()]);
        assert_eq!(
            worker.archive.chat_labels(PEER).unwrap(),
            vec![local.id.clone()],
            "the local label goes on; the phone one waits for a connection"
        );
        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::Error(message) if message == OFFLINE))
        );
        worker.delete_phone_label("wa:2");
        assert!(
            worker.archive.phone_label("2").unwrap().is_some(),
            "nothing is deleted that the phone would bring back"
        );
    }
}

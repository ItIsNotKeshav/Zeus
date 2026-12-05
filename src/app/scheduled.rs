//! The window's side of scheduled messages (beta).
//!
//! A scheduled message is a reminder (see `crate::scheduled`), unless
//! automatic sending is turned on, when the worker sends it itself. The
//! worker keeps the list and fires it; here the window:
//!
//! - keeps the account's list for the dialogs (`Event::Scheduled`);
//! - opens, saves and cancels reminders from the schedule dialog;
//! - when one comes due (`Event::ScheduledDue`), puts its text in the chat's
//!   composer or parked draft, and announces it with a notification whose
//!   click opens the chat, ready for the person to press Send;
//! - when one was sent on its own (`Event::ScheduledSent`), says so, and
//!   when it went out late, when it was due.
//!
//! The worker has already written the text into the chat's stored draft, so
//! a crash between the two loses nothing. The window then stores its own
//! copy of the draft again, because it is the one that knows what is being
//! typed: its copy wins.

use super::App;
use crate::backend::Command;
use crate::model::{Action, ChatId, Dialog};
use crate::scheduled::{self, Scheduled};

/// The message id a reminder's notification carries. No message has an
/// empty id, so a click on it opens the chat at its end instead of jumping to
/// a message ([`notification_open`]).
pub(super) const OPEN_CHAT: &str = "";

/// What a click on a notification for `message` in `chat` does: jump to the
/// message, or, for a reminder's ([`OPEN_CHAT`]), open the chat.
pub(super) fn notification_open(chat: ChatId, message: String) -> Action {
    if message == OPEN_CHAT {
        Action::OpenChat(chat)
    } else {
        Action::OpenMessage { chat, message }
    }
}

impl App {
    /// Tells every account's worker whether reminders may come due.
    pub(super) fn send_scheduled_setting(&self) {
        for account in &self.accounts {
            account.backend.send(Command::SetScheduledMessages(
                self.settings.scheduled_messages,
            ));
        }
    }

    /// The reminders of the account the event came from.
    pub(super) fn scheduled_list(&mut self, list: Vec<Scheduled>) {
        self.scheduled = list;
        // A reminder edited in the dialog that fired or was cancelled
        // meanwhile turns the dialog into a new one, rather than saving into
        // nothing.
        if let Some(id) = self.schedule_draft.editing
            && !self.scheduled.iter().any(|scheduled| scheduled.id == id)
        {
            self.schedule_draft.editing = None;
        }
    }

    /// A reminder came due: its text joins the chat's draft, and the person
    /// is told.
    pub(super) fn scheduled_due(&mut self, message: Scheduled, late: bool) {
        self.place_reminder(&message);
        self.announce_scheduled(&message, late, false);
    }

    /// A scheduled message was sent on its own (automatic sending): the
    /// person is told, with when it was due if it went out late.
    pub(super) fn scheduled_sent(&mut self, message: Scheduled, late: bool) {
        self.announce_scheduled(&message, late, true);
    }

    /// Puts a reminder's text where the chat's next words are written: the
    /// composer when the chat is open in the window, else its parked draft.
    fn place_reminder(&mut self, message: &Scheduled) {
        let chat = message.chat.as_str();
        if !self.events_hidden && self.open_chat.as_deref() == Some(chat) {
            if self.editing.is_some() {
                // The composer holds an edit of a sent message; the text
                // waits for the edit to finish.
                self.held_reminders.push(message.clone());
                return;
            }
            self.composer = scheduled::merge_into_draft(&self.composer, &message.text);
            self.focus_composer = true;
            let text = self.composer.clone();
            self.store_draft(chat, &text);
        } else {
            let draft = self.drafts.get(chat).map_or("", String::as_str);
            let merged = scheduled::merge_into_draft(draft, &message.text);
            self.store_draft(chat, &merged);
            self.drafts.insert(chat.to_owned(), merged);
            self.draft_times.insert(chat.to_owned(), crate::util::now());
        }
    }

    /// Hands held reminders to the composer once the edit that held them
    /// is over, or to their draft once their chat is no longer open. Runs
    /// each frame; costs nothing while nothing is held.
    pub(super) fn release_held_reminders(&mut self) {
        if self.held_reminders.is_empty() || self.editing.is_some() {
            return;
        }
        for message in std::mem::take(&mut self.held_reminders) {
            self.place_reminder(&message);
        }
    }

    /// Shows a notification for a reminder, or for a message `sent` on its
    /// own (and a toast when its chat is on screen). Behind the app lock,
    /// with notification content off, or for a locked chat, it names
    /// neither the chat nor the text.
    fn announce_scheduled(&mut self, message: &Scheduled, late: bool, sent: bool) {
        let Some(chat) = self.chat(&message.chat) else {
            return;
        };
        let private =
            self.app_lock.is_locked() || !self.settings.notification_content || chat.locked;
        let name = self.chat_title(chat);
        let is_group = chat.is_group();
        let chat_sound = chat.notification_sound.clone();
        let short = if sent {
            "Scheduled message sent"
        } else {
            "Scheduled message ready to send"
        };
        if !self.events_hidden && !self.window_hidden && self.on_screen(&message.chat) && !private {
            let shown = crate::i18n::gettext(self.locale, short);
            self.toast(shown.into_owned());
        }
        self.wants_attention = true;
        if !self.account().settings.notifications || self.power.conditions().display_off {
            return;
        }
        let (title, body, picture) = if private {
            let (title, _) = crate::notify::locked_lines(self.locale);
            let body = crate::i18n::gettext(self.locale, short);
            (title, body.into_owned(), None)
        } else {
            let title = if sent {
                crate::i18n::gettext(self.locale, "Scheduled message sent to {name}")
            } else {
                crate::i18n::gettext(self.locale, "Scheduled message for {name}")
            }
            .replace("{name}", &name);
            let mut body = message.text.clone();
            if late {
                let due = crate::util::moment_stamp(self.locale, message.due_at);
                let line = if sent {
                    "Sent late, was due {time}. {text}"
                } else {
                    "Was due {time}. {text}"
                };
                body = crate::i18n::gettext(self.locale, line)
                    .replace("{time}", &due)
                    .replace("{text}", &body);
            }
            let picture = self
                .avatar(&message.chat)
                .or_else(|| self.cached_avatar(&message.chat));
            (title, body, picture)
        };
        let sound = if private {
            super::notification_sound(&self.settings, None, is_group, false)
        } else {
            super::notification_sound(&self.settings, chat_sound, is_group, false)
        };
        let waker = self.waker.clone();
        self.notifications.show(
            title,
            body,
            picture,
            sound,
            crate::notify::NotificationTarget {
                account: self.account().id.clone(),
                chat: message.chat.clone(),
                message: Some(OPEN_CHAT.to_owned()),
            },
            std::sync::Arc::clone(&self.notification_opens),
            move || waker.wake(),
            false,
        );
    }

    /// Applies the scheduled-message actions. Returns the action back when
    /// it is not one of them.
    pub(super) fn apply_scheduled(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::ComposeScheduled(chat) => {
                if !self.settings.scheduled_messages || self.chat(&chat).is_none() {
                    return None;
                }
                let text =
                    if self.open_chat.as_deref() == Some(chat.as_str()) && self.editing.is_none() {
                        self.composer.clone()
                    } else {
                        String::new()
                    };
                self.schedule_draft =
                    scheduled::Draft::new(text, crate::util::now(), &crate::util::zone());
                self.dialog = Some(Dialog::ScheduleMessage(chat));
            }
            Action::EditScheduled(id) => {
                // Gone already (fired or cancelled): the action is spent.
                let found = self.scheduled.iter().find(|s| s.id == id).cloned()?;
                self.schedule_draft = scheduled::Draft::editing(&found, &crate::util::zone());
                self.dialog = Some(Dialog::ScheduleMessage(found.chat));
            }
            Action::SaveScheduled { chat, draft } => {
                if !self.settings.scheduled_messages {
                    return None;
                }
                let due_at = match draft.validated(crate::util::now(), &crate::util::zone()) {
                    Ok(due_at) => due_at,
                    Err(invalid) => {
                        let shown = crate::i18n::gettext(self.locale, invalid.message());
                        self.toast_error(shown.into_owned());
                        return None;
                    }
                };
                let text = draft.text.clone();
                match draft.editing {
                    Some(id) => self
                        .backend
                        .send(Command::EditScheduled { id, text, due_at }),
                    None => {
                        self.backend.send(Command::ScheduleMessage {
                            chat: chat.clone(),
                            text,
                            due_at,
                        });
                        // The composer's words now wait in the reminder;
                        // left there too, they would be sent twice.
                        if self.open_chat.as_deref() == Some(chat.as_str())
                            && self.editing.is_none()
                            && self.composer.trim() == draft.text.trim()
                        {
                            self.composer.clear();
                            self.composer_mentions.clear();
                            self.store_draft(&chat, "");
                        }
                    }
                }
                let when = crate::util::due_stamp(self.locale, due_at);
                let shown = crate::i18n::gettext(self.locale, "Scheduled for {time}")
                    .replace("{time}", &when);
                self.toast(shown);
                self.schedule_draft = Default::default();
                self.dialog = None;
            }
            Action::CancelScheduled(id) => {
                self.backend.send(Command::CancelScheduled(id));
                // Shown gone at once; the worker's list follows.
                self.scheduled.retain(|scheduled| scheduled.id != id);
            }
            other => return Some(other),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use crate::backend::{Backend, Event};
    use crate::model::Chat;

    const ADA: &str = "1@s.whatsapp.net";
    const BEA: &str = "2@s.whatsapp.net";

    fn reminder(id: i64, chat: &str, text: &str) -> Scheduled {
        Scheduled {
            id,
            chat: chat.into(),
            text: text.into(),
            due_at: crate::util::now() - 5,
        }
    }

    fn saved_drafts(
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>,
    ) -> Vec<(String, String)> {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::SaveDraft { chat, text } => Some((chat, text)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_due_reminder_fills_the_open_composer_and_parks_in_other_chats() {
        let mut app = app();
        let (backend, mut commands, events) = Backend::recording_with_events();
        app.backend = backend;
        app.chats = vec![
            Chat::new(ADA.into(), "Ada".into()),
            Chat::new(BEA.into(), "Bea".into()),
        ];
        app.open_chat = Some(ADA.into());
        app.composer = "half".into();
        app.drafts.insert(BEA.into(), "parked".into());
        for (id, chat, text) in [(1, ADA, "Happy birthday!"), (2, BEA, "Call me")] {
            events
                .send(Event::ScheduledDue {
                    message: reminder(id, chat, text),
                    late: false,
                })
                .unwrap();
        }
        app.handle_events();
        assert_eq!(app.composer, "half\nHappy birthday!");
        assert_eq!(
            app.drafts.get(BEA).map(String::as_str),
            Some("parked\nCall me")
        );
        assert_eq!(
            saved_drafts(&mut commands),
            [
                (ADA.to_owned(), "half\nHappy birthday!".to_owned()),
                (BEA.to_owned(), "parked\nCall me".to_owned()),
            ],
            "the window's copy is stored over the worker's"
        );
        // Nothing went to WhatsApp.
        assert!(
            !std::iter::from_fn(|| commands.try_recv().ok())
                .any(|command| matches!(command, Command::SendText { .. }))
        );
    }

    #[test]
    fn a_sent_one_says_so_and_when_it_was_due_and_leaves_the_composer() {
        let mut app = app();
        let (backend, mut commands, events) = Backend::recording_with_events();
        app.backend = backend;
        app.chats = vec![Chat::new(ADA.into(), "Ada".into())];
        app.account_mut().settings.notifications = true;
        app.open_chat = Some(ADA.into());
        app.composer = "half typed".into();
        let mut message = reminder(1, ADA, "Happy birthday!");
        message.due_at = 1_000_000;
        events
            .send(Event::ScheduledSent {
                message,
                late: true,
            })
            .unwrap();
        app.handle_events();
        let shown = app.notifications.shown.last().expect("a notification");
        assert_eq!(shown.title, "Scheduled message sent to Ada");
        assert!(
            shown.body.starts_with("Sent late, was due "),
            "{}",
            shown.body
        );
        assert!(shown.body.ends_with("Happy birthday!"));
        assert_eq!(app.composer, "half typed", "nothing comes back to type");
        assert!(saved_drafts(&mut commands).is_empty());
    }

    #[test]
    fn a_reminder_waits_for_an_edit_in_its_chat_to_finish() {
        let mut app = app();
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        app.chats = vec![Chat::new(ADA.into(), "Ada".into())];
        app.open_chat = Some(ADA.into());
        app.editing = Some("sent-id".into());
        app.composer = "the edit".into();
        events
            .send(Event::ScheduledDue {
                message: reminder(1, ADA, "later words"),
                late: true,
            })
            .unwrap();
        app.handle_events();
        app.release_held_reminders();
        assert_eq!(app.composer, "the edit", "the edit is left alone");
        app.editing = None;
        app.composer.clear();
        app.release_held_reminders();
        assert_eq!(app.composer, "later words");
        assert!(app.held_reminders.is_empty());
    }

    #[test]
    fn a_reminder_notification_names_the_chat_and_opens_it() {
        let mut app = app();
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        app.chats = vec![Chat::new(ADA.into(), "Ada".into())];
        app.account_mut().settings.notifications = true;
        events
            .send(Event::ScheduledDue {
                message: reminder(1, ADA, "Happy birthday!"),
                late: false,
            })
            .unwrap();
        app.handle_events();
        let shown = app.notifications.shown.last().expect("a notification");
        assert_eq!(shown.title, "Scheduled message for Ada");
        assert_eq!(shown.body, "Happy birthday!");
        assert_eq!(
            notification_open(ADA.into(), OPEN_CHAT.into()),
            Action::OpenChat(ADA.into())
        );
        assert_eq!(
            notification_open(ADA.into(), "m1".into()),
            Action::OpenMessage {
                chat: ADA.into(),
                message: "m1".into()
            }
        );
    }

    #[test]
    fn behind_the_lock_a_reminder_says_nothing_of_its_chat_or_text() {
        let mut app = app();
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        let mut chat = Chat::new(ADA.into(), "Ada".into());
        chat.locked = true;
        app.chats = vec![chat];
        app.account_mut().settings.notifications = true;
        events
            .send(Event::ScheduledDue {
                message: reminder(1, ADA, "secret words"),
                late: false,
            })
            .unwrap();
        app.handle_events();
        let shown = app.notifications.shown.last().expect("a notification");
        assert!(!shown.title.contains("Ada") && !shown.body.contains("secret"));
        assert!(shown.picture.is_none());
    }

    #[test]
    fn scheduling_moves_the_composer_text_into_the_reminder() {
        let mut app = app();
        let (backend, mut commands) = Backend::recording();
        app.backend = backend;
        let ctx = egui::Context::default();
        app.settings.scheduled_messages = true;
        app.chats = vec![Chat::new(ADA.into(), "Ada".into())];
        app.open_chat = Some(ADA.into());
        app.composer = "see you tomorrow".into();
        app.apply(Action::ComposeScheduled(ADA.into()), &ctx);
        assert_eq!(app.dialog, Some(Dialog::ScheduleMessage(ADA.into())));
        assert_eq!(app.schedule_draft.text, "see you tomorrow");
        let draft = app.schedule_draft.clone();
        app.apply(
            Action::SaveScheduled {
                chat: ADA.into(),
                draft,
            },
            &ctx,
        );
        assert!(app.composer.is_empty());
        assert_eq!(app.dialog, None);
        let sent: Vec<Command> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
        assert!(sent.iter().any(|command| matches!(
            command,
            Command::ScheduleMessage { chat, text, due_at }
                if chat == ADA && text == "see you tomorrow" && *due_at > crate::util::now()
        )));
    }

    #[test]
    fn nothing_opens_or_saves_while_the_beta_is_off() {
        let mut app = app();
        let (backend, mut commands) = Backend::recording();
        app.backend = backend;
        let ctx = egui::Context::default();
        app.chats = vec![Chat::new(ADA.into(), "Ada".into())];
        app.apply(Action::ComposeScheduled(ADA.into()), &ctx);
        assert_eq!(app.dialog, None);
        let draft = scheduled::Draft::new("hi".into(), crate::util::now(), &crate::util::zone());
        app.apply(
            Action::SaveScheduled {
                chat: ADA.into(),
                draft,
            },
            &ctx,
        );
        assert!(
            !std::iter::from_fn(|| commands.try_recv().ok())
                .any(|command| matches!(command, Command::ScheduleMessage { .. }))
        );
    }
}

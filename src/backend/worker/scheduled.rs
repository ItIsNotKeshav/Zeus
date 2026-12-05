//! The worker's side of scheduled messages (beta).
//!
//! The worker owns the archive, so it keeps the reminders and decides when
//! one is due. Its main loop sleeps for [`Worker::scheduled_wait`] (the time
//! to the next reminder, at most [`crate::scheduled::MAX_SLEEP`]) and then
//! calls [`Worker::fire_due_scheduled`]. By default nothing here talks to
//! WhatsApp: a due reminder only becomes the chat's draft, and the window
//! announces it.
//!
//! With automatic sending on (`Command::SetScheduledAutoSend`, off by
//! default; it goes against "Product boundaries" in `AGENTS.md`), a due
//! message is sent like composed text instead. Nothing fires while the
//! connection is down: the timer stops and the next `Connected` wakes the
//! loop, so one that came due offline, or while Zeus was closed, goes out
//! as soon as it is back, marked late. A chat that can no longer be written
//! to (left group, admins-only) gets a reminder in its draft instead.

use super::*;
use crate::scheduled::{self, Clock};

impl Worker {
    /// How long the main loop may sleep before the next reminder, or `None`
    /// for no timer: the beta is off, the account's private content is still
    /// withheld (a reminder names its chat and carries text), or nothing is
    /// scheduled.
    pub(super) fn scheduled_wait(&self) -> Option<std::time::Duration> {
        if !self.scheduled_enabled || !self.privacy_ready {
            return None;
        }
        if self.scheduled_auto_send && self.connected_client().is_none() {
            // Woken by the next connection instead (the loop recomputes
            // this after every event), rather than spinning on a due
            // message it cannot send.
            return None;
        }
        scheduled::wait(self.scheduled_next, scheduled::SystemClock.now_ms())
    }

    /// Fires every reminder due now, at most once each (the archive deletes
    /// what it hands out), and tells the window.
    pub(super) fn fire_due_scheduled(&mut self) {
        self.fire_due_scheduled_at(&scheduled::SystemClock);
    }

    /// [`Self::fire_due_scheduled`] against any clock, for tests.
    pub(super) fn fire_due_scheduled_at(&mut self, clock: &impl Clock) {
        if !self.scheduled_enabled || !self.privacy_ready {
            return;
        }
        let now = scheduled::now_seconds(clock);
        if self.scheduled_auto_send {
            self.send_due_scheduled(now);
            return;
        }
        let due = match self.archive.take_due_scheduled(now) {
            Ok(due) => due,
            Err(error) => {
                // Left in place, so the next wake tries again. The timer
                // waits a minute first rather than spinning on a broken
                // archive.
                log::warn!("scheduled messages not fired: {error}");
                self.scheduled_next = Some(now + scheduled::MAX_SLEEP.as_secs() as i64);
                return;
            }
        };
        if due.is_empty() {
            return;
        }
        for message in due {
            log::info!(
                "scheduled message {} came due ({} s after its time)",
                message.id,
                now - message.due_at
            );
            let late = scheduled::is_late(message.due_at, now);
            self.emit(Event::ScheduledDue { message, late });
        }
        self.emit_scheduled();
    }

    /// Automatic sending: sends every message due at `now` while connected,
    /// each once (the archive deletes it first), and tells the window. One
    /// whose chat cannot be written to becomes a reminder instead.
    fn send_due_scheduled(&mut self, now: i64) {
        if self.connected_client().is_none() {
            return;
        }
        let taken = self
            .archive
            .take_due_scheduled_to_send(now, |chat| self.destination_writable(chat));
        let taken = match taken {
            Ok(taken) => taken,
            Err(error) => {
                log::warn!("scheduled messages not sent: {error}");
                self.scheduled_next = Some(now + scheduled::MAX_SLEEP.as_secs() as i64);
                return;
            }
        };
        if taken.is_empty() {
            return;
        }
        for (message, send) in taken {
            let late = scheduled::is_late(message.due_at, now);
            log::info!(
                "scheduled message {} came due ({} s after its time), {}",
                message.id,
                now - message.due_at,
                if send {
                    "sending"
                } else {
                    "chat not writable, reminding"
                }
            );
            if send {
                self.send_text(
                    message.chat.clone(),
                    message.text.clone(),
                    None,
                    Vec::new(),
                    None,
                );
                self.emit(Event::ScheduledSent { message, late });
            } else {
                self.emit(Event::ScheduledDue { message, late });
            }
        }
        self.emit_scheduled();
    }

    /// Sends the window the whole list and reloads the next due time.
    pub(super) fn emit_scheduled(&mut self) {
        self.scheduled_next = self.archive.next_scheduled_due().ok().flatten();
        match self.archive.scheduled() {
            Ok(list) => self.emit(Event::Scheduled(list)),
            Err(error) => log::warn!("could not list scheduled messages: {error}"),
        }
    }

    /// Applies one of the scheduled-message commands.
    pub(super) fn scheduled_command(&mut self, command: Command) {
        let now = crate::util::now();
        let result = match command {
            Command::ScheduleMessage { chat, text, due_at } => self
                .archive
                .add_scheduled(&chat, &text, due_at, now)
                .map(|_| ()),
            Command::EditScheduled { id, text, due_at } => {
                self.archive.edit_scheduled(id, &text, due_at).map(|found| {
                    if !found {
                        log::info!("scheduled message {id} was gone before its edit");
                    }
                })
            }
            Command::CancelScheduled(id) => self.archive.cancel_scheduled(id),
            Command::SetScheduledMessages(enabled) => {
                self.scheduled_enabled = enabled;
                Ok(())
            }
            Command::SetScheduledAutoSend(enabled) => {
                self.scheduled_auto_send = enabled;
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            log::warn!("scheduled message not stored: {error}");
            self.emit(Event::Error(
                "Could not save the scheduled message".to_owned(),
            ));
        }
        self.emit_scheduled();
        // A reminder edited to a time already past, or one that waited while
        // the beta was off, fires now rather than on the next wake.
        self.fire_due_scheduled();
    }
}

#[cfg(test)]
mod tests {
    use super::super::receipt_tests::worker;
    use super::*;
    use crate::scheduled::FakeClock;

    const ADA: &str = "1@s.whatsapp.net";

    fn due_events(events: &std::sync::mpsc::Receiver<Event>) -> Vec<(String, bool)> {
        std::iter::from_fn(|| events.try_recv().ok())
            .filter_map(|event| match event {
                Event::ScheduledDue { message, late } => Some((message.text, late)),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_reminder_fires_once_at_its_time_and_becomes_the_draft() {
        let (mut worker, events, _, _) = worker();
        worker.privacy_ready = true;
        worker.archive.ensure_chat(ADA, "Ada").unwrap();
        worker.scheduled_enabled = true;
        let at = crate::util::now() + 3600;
        worker
            .archive
            .add_scheduled(ADA, "Happy birthday!", at, 0)
            .unwrap();
        worker.emit_scheduled();
        assert!(worker.scheduled_wait().is_some());

        let clock = FakeClock::at(at - 1);
        worker.fire_due_scheduled_at(&clock);
        assert!(due_events(&events).is_empty(), "not yet");

        clock.advance(std::time::Duration::from_secs(1));
        worker.fire_due_scheduled_at(&clock);
        assert_eq!(due_events(&events), [("Happy birthday!".to_owned(), false)]);
        worker.fire_due_scheduled_at(&clock);
        assert!(due_events(&events).is_empty(), "never twice");
        assert_eq!(worker.scheduled_next, None);
        assert_eq!(worker.scheduled_wait(), None);
        assert_eq!(worker.archive.drafts().unwrap()[0].1, "Happy birthday!");
    }

    #[tokio::test]
    async fn nothing_fires_while_off_or_while_private_content_is_withheld() {
        let (mut worker, events, _, _) = worker();
        worker.archive.ensure_chat(ADA, "Ada").unwrap();
        worker.archive.add_scheduled(ADA, "missed", 100, 0).unwrap();
        worker.emit_scheduled();
        let clock = FakeClock::at(10_000);

        worker.privacy_ready = true;
        worker.scheduled_enabled = false;
        worker.fire_due_scheduled_at(&clock);
        assert_eq!(worker.scheduled_wait(), None);
        worker.scheduled_enabled = true;
        worker.privacy_ready = false;
        worker.fire_due_scheduled_at(&clock);
        assert!(due_events(&events).is_empty());

        // Allowed again: the one whose time passed fires at once, late.
        worker.privacy_ready = true;
        worker.fire_due_scheduled_at(&clock);
        assert_eq!(due_events(&events), [("missed".to_owned(), true)]);
    }

    #[tokio::test]
    async fn schedule_edit_and_cancel_answer_with_the_list() {
        let (mut worker, events, _, _) = worker();
        worker.privacy_ready = true;
        worker.scheduled_enabled = true;
        worker.archive.ensure_chat(ADA, "Ada").unwrap();
        let at = crate::util::now() + 3600;
        worker.scheduled_command(Command::ScheduleMessage {
            chat: ADA.into(),
            text: "one".into(),
            due_at: at,
        });
        let id = worker.archive.scheduled().unwrap()[0].id;
        worker.scheduled_command(Command::EditScheduled {
            id,
            text: "two".into(),
            due_at: at + 60,
        });
        worker.scheduled_command(Command::CancelScheduled(id));
        let lists: Vec<Vec<String>> = std::iter::from_fn(|| events.try_recv().ok())
            .filter_map(|event| match event {
                Event::Scheduled(list) => Some(list.into_iter().map(|s| s.text).collect()),
                _ => None,
            })
            .collect();
        assert_eq!(
            lists,
            vec![vec!["one".to_owned()], vec!["two".to_owned()], vec![]]
        );
        assert_eq!(worker.scheduled_next, None);
    }

    #[tokio::test]
    async fn auto_send_waits_for_a_connection_and_keeps_the_message() {
        let (mut worker, events, _, _) = worker();
        worker.privacy_ready = true;
        worker.scheduled_enabled = true;
        worker.scheduled_command(Command::SetScheduledAutoSend(true));
        worker.archive.ensure_chat(ADA, "Ada").unwrap();
        worker.archive.add_scheduled(ADA, "missed", 100, 0).unwrap();
        worker.emit_scheduled();
        let _ = std::iter::from_fn(|| events.try_recv().ok()).count();

        // No connection: no timer to spin on, nothing sent or reminded, and
        // the message stays scheduled for when the connection is back.
        assert_eq!(worker.scheduled_wait(), None);
        worker.fire_due_scheduled_at(&FakeClock::at(10_000));
        let fired = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| {
                matches!(
                    event,
                    Event::ScheduledDue { .. } | Event::ScheduledSent { .. }
                )
            })
            .count();
        assert_eq!(fired, 0);
        assert_eq!(worker.archive.scheduled().unwrap().len(), 1);
        assert!(worker.archive.drafts().unwrap().is_empty());

        // Turned off again, it is a reminder as before.
        worker.scheduled_command(Command::SetScheduledAutoSend(false));
        assert_eq!(due_events(&events), [("missed".to_owned(), true)]);
    }
}

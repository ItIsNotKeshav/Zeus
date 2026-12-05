//! Scheduled messages (beta), kept in the encrypted archive.
//!
//! The text is something the person wrote and has not sent, like a draft, so
//! it lives here beside the drafts and leaves with its chat. See
//! `src/scheduled.rs` for what a scheduled message is: a reminder that puts
//! the text back in the composer at its time, never a message sent on its
//! own, unless automatic sending is turned on (Settings > Experimental).
//!
//! [`Archive::take_due_scheduled`] is the only way a reminder fires. It moves
//! each due one into its chat's draft and deletes it in one savepoint, so a
//! reminder fires once: a crash before the commit leaves it scheduled, one
//! after leaves the text in the draft, and neither shows it twice. With
//! automatic sending, [`Archive::take_due_scheduled_to_send`] deletes the
//! ones to send in that same savepoint before the worker sends them, so
//! none goes out twice.

use rusqlite::{OptionalExtension, params};

use super::{Archive, Result};
use crate::scheduled::{Scheduled, merge_into_draft};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS scheduled_messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    chat TEXT NOT NULL,
    text TEXT NOT NULL,
    due_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS scheduled_messages_by_due ON scheduled_messages (due_at);
";

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Scheduled> {
    Ok(Scheduled {
        id: row.get(0)?,
        chat: row.get(1)?,
        text: row.get(2)?,
        due_at: row.get(3)?,
    })
}

impl Archive {
    /// Every scheduled message, soonest first (ties in the order made).
    pub fn scheduled(&self) -> Result<Vec<Scheduled>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, chat, text, due_at FROM scheduled_messages ORDER BY due_at, id")?;
        let rows = statement.query_map([], row)?;
        rows.collect()
    }

    /// The earliest `due_at`, for the worker's timer.
    pub fn next_scheduled_due(&self) -> Result<Option<i64>> {
        self.connection
            .query_row("SELECT MIN(due_at) FROM scheduled_messages", [], |row| {
                row.get(0)
            })
    }

    /// Schedules `text` for `chat` at `due_at` and returns its id. `now` is
    /// when it was made, kept for ordering and diagnostics.
    pub fn add_scheduled(&self, chat: &str, text: &str, due_at: i64, now: i64) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO scheduled_messages (chat, text, due_at, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![chat, text, due_at, now],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Changes a reminder's text and time. Returns false when it is gone
    /// already: it fired, or was cancelled, while the dialog was open.
    pub fn edit_scheduled(&self, id: i64, text: &str, due_at: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE scheduled_messages SET text = ?2, due_at = ?3 WHERE id = ?1",
            params![id, text, due_at],
        )?;
        Ok(changed > 0)
    }

    /// Cancels a reminder. Cancelling one that is gone does nothing.
    pub fn cancel_scheduled(&self, id: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM scheduled_messages WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Fires every reminder due at `now`: each one's text joins its chat's
    /// draft ([`merge_into_draft`]) and the reminder is deleted, all in one
    /// savepoint. Returns them soonest first; each is returned once only.
    pub fn take_due_scheduled(&self, now: i64) -> Result<Vec<Scheduled>> {
        let taken = self.take_due_scheduled_to_send(now, |_| false)?;
        Ok(taken.into_iter().map(|(scheduled, _)| scheduled).collect())
    }

    /// [`Self::take_due_scheduled`] with automatic sending on: every due
    /// message is deleted, and only those whose chat `sendable` refuses
    /// join their draft as reminders. Each comes back with whether it is to
    /// be sent (`true`) or became a reminder (`false`). The caller sends the
    /// first kind; deleting them first means a crash never sends one twice.
    pub fn take_due_scheduled_to_send(
        &self,
        now: i64,
        sendable: impl Fn(&str) -> bool,
    ) -> Result<Vec<(Scheduled, bool)>> {
        // A savepoint rather than a transaction: it nests inside a batch the
        // worker may have open, and commits with it.
        self.connection.execute_batch("SAVEPOINT scheduled_due")?;
        let taken = self.take_due_inside_savepoint(now, sendable);
        let end = match taken {
            Ok(_) => "RELEASE scheduled_due",
            Err(_) => "ROLLBACK TO scheduled_due; RELEASE scheduled_due",
        };
        self.connection.execute_batch(end)?;
        taken
    }

    fn take_due_inside_savepoint(
        &self,
        now: i64,
        sendable: impl Fn(&str) -> bool,
    ) -> Result<Vec<(Scheduled, bool)>> {
        let due: Vec<Scheduled> = {
            let mut statement = self.connection.prepare(
                "SELECT id, chat, text, due_at FROM scheduled_messages
                 WHERE due_at <= ?1 ORDER BY due_at, id",
            )?;
            statement
                .query_map(params![now], row)?
                .collect::<Result<_>>()?
        };
        let mut taken = Vec::with_capacity(due.len());
        for scheduled in due {
            if sendable(&scheduled.chat) {
                self.connection.execute(
                    "DELETE FROM scheduled_messages WHERE id = ?1",
                    params![scheduled.id],
                )?;
                taken.push((scheduled, true));
                continue;
            }
            let draft: Option<String> = self
                .connection
                .query_row(
                    "SELECT text FROM drafts WHERE chat = ?1",
                    params![scheduled.chat],
                    |row| row.get(0),
                )
                .optional()?;
            let merged = merge_into_draft(draft.as_deref().unwrap_or_default(), &scheduled.text);
            self.set_draft(&scheduled.chat, &merged, now)?;
            self.connection.execute(
                "DELETE FROM scheduled_messages WHERE id = ?1",
                params![scheduled.id],
            )?;
            taken.push((scheduled, false));
        }
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADA: &str = "1@s.whatsapp.net";
    const BEA: &str = "2@s.whatsapp.net";

    fn archive(root: &tempfile::TempDir) -> Archive {
        let archive = Archive::open_with_key(&root.path().join("fixture.db"), &[23; 32]).unwrap();
        archive.ensure_chat(ADA, "Ada").unwrap();
        archive.ensure_chat(BEA, "Bea").unwrap();
        archive
    }

    #[test]
    fn reminders_survive_a_restart_in_due_order() {
        let root = tempfile::tempdir().unwrap();
        {
            let archive = archive(&root);
            archive.add_scheduled(ADA, "later", 300, 1).unwrap();
            archive.add_scheduled(BEA, "soon", 100, 2).unwrap();
            archive.add_scheduled(ADA, "same time", 300, 3).unwrap();
        }
        let archive = Archive::open_with_key(&root.path().join("fixture.db"), &[23; 32]).unwrap();
        let texts: Vec<_> = archive
            .scheduled()
            .unwrap()
            .into_iter()
            .map(|scheduled| (scheduled.due_at, scheduled.text))
            .collect();
        assert_eq!(
            texts,
            vec![
                (100, "soon".to_owned()),
                (300, "later".to_owned()),
                (300, "same time".to_owned())
            ]
        );
        assert_eq!(archive.next_scheduled_due().unwrap(), Some(100));
    }

    #[test]
    fn to_send_ones_leave_the_draft_alone_and_unsendable_ones_remind() {
        let root = tempfile::tempdir().unwrap();
        let archive = archive(&root);
        archive.set_draft(ADA, "half typed", 1).unwrap();
        archive
            .add_scheduled(ADA, "Happy birthday!", 100, 1)
            .unwrap();
        archive.add_scheduled(BEA, "Call me", 100, 1).unwrap();
        archive.add_scheduled(BEA, "Not yet", 200, 1).unwrap();

        let taken = archive
            .take_due_scheduled_to_send(150, |chat| chat == ADA)
            .unwrap();
        assert_eq!(
            taken
                .iter()
                .map(|(s, send)| (s.text.as_str(), *send))
                .collect::<Vec<_>>(),
            [("Happy birthday!", true), ("Call me", false)]
        );
        let drafts = archive.drafts().unwrap();
        let draft = |chat: &str| {
            drafts
                .iter()
                .find(|(id, _, _)| id == chat)
                .map(|(_, text, _)| text.clone())
        };
        assert_eq!(draft(ADA).as_deref(), Some("half typed"));
        assert_eq!(draft(BEA).as_deref(), Some("Call me"));
        assert!(
            archive
                .take_due_scheduled_to_send(150, |_| true)
                .unwrap()
                .is_empty(),
            "never twice"
        );
        assert_eq!(archive.next_scheduled_due().unwrap(), Some(200));
    }

    #[test]
    fn due_reminders_move_into_the_draft_once() {
        let root = tempfile::tempdir().unwrap();
        let archive = archive(&root);
        archive.set_draft(ADA, "half typed", 1).unwrap();
        archive
            .add_scheduled(ADA, "Happy birthday!", 100, 1)
            .unwrap();
        archive.add_scheduled(BEA, "Call me", 100, 1).unwrap();
        archive.add_scheduled(BEA, "Not yet", 200, 1).unwrap();

        assert!(archive.take_due_scheduled(99).unwrap().is_empty());
        let fired = archive.take_due_scheduled(150).unwrap();
        assert_eq!(
            fired.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
            ["Happy birthday!", "Call me"]
        );
        // A second pass at the same time finds nothing: no duplicate.
        assert!(archive.take_due_scheduled(150).unwrap().is_empty());

        let mut drafts = archive.drafts().unwrap();
        drafts.sort();
        assert_eq!(
            drafts,
            vec![
                (
                    ADA.to_owned(),
                    "half typed\nHappy birthday!".to_owned(),
                    150
                ),
                (BEA.to_owned(), "Call me".to_owned(), 150),
            ]
        );
        assert_eq!(archive.next_scheduled_due().unwrap(), Some(200));
    }

    #[test]
    fn two_reminders_for_one_chat_both_reach_its_draft() {
        let root = tempfile::tempdir().unwrap();
        let archive = archive(&root);
        archive.add_scheduled(ADA, "first", 100, 1).unwrap();
        archive.add_scheduled(ADA, "second", 110, 1).unwrap();
        archive.take_due_scheduled(500).unwrap();
        assert_eq!(
            archive.drafts().unwrap(),
            vec![(ADA.to_owned(), "first\nsecond".to_owned(), 500)]
        );
    }

    #[test]
    fn edits_and_cancels_apply_only_to_reminders_still_waiting() {
        let root = tempfile::tempdir().unwrap();
        let archive = archive(&root);
        let id = archive.add_scheduled(ADA, "draft", 100, 1).unwrap();
        assert!(archive.edit_scheduled(id, "better", 400).unwrap());
        assert_eq!(archive.scheduled().unwrap()[0].text, "better");
        assert_eq!(archive.next_scheduled_due().unwrap(), Some(400));

        archive.cancel_scheduled(id).unwrap();
        assert!(archive.scheduled().unwrap().is_empty());
        assert_eq!(archive.next_scheduled_due().unwrap(), None);
        // Gone: the edit reports it, and nothing comes back.
        assert!(!archive.edit_scheduled(id, "again", 500).unwrap());
        archive.cancel_scheduled(id).unwrap();
        assert!(archive.scheduled().unwrap().is_empty());
    }

    #[test]
    fn reminders_leave_with_their_chat_and_with_unlinking() {
        let root = tempfile::tempdir().unwrap();
        let archive = archive(&root);
        archive.add_scheduled(ADA, "a", 100, 1).unwrap();
        archive.add_scheduled(BEA, "b", 100, 1).unwrap();
        archive.clear_chat(ADA).unwrap();
        let left: Vec<_> = archive
            .scheduled()
            .unwrap()
            .into_iter()
            .map(|s| s.chat)
            .collect();
        assert_eq!(left, [BEA]);
        archive.clear().unwrap();
        assert!(archive.scheduled().unwrap().is_empty());
    }
}

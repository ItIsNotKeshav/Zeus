//! A trigram index of the text a search matches, so finding a word reads
//! the index instead of every message's JSON.
//!
//! The index holds the same text as [`super::SEARCHED_TEXT`], one row per
//! message under the message's rowid. Triggers keep it in step with
//! `messages` from the moment it exists. The messages that were archived
//! before it are added a batch at a time on the worker's tick, so opening the
//! archive never waits for them; until the last batch the search scans as it
//! always did. A trigram finds any run of three or more characters, which is
//! what `LIKE '%…%'` found, so a shorter search keeps scanning too.
//!
//! A bulk history chunk pauses the insert trigger while it files, so each of
//! its thousands of rows is not parsed and indexed one at a time on the sync's
//! path. Resuming raises the ceiling over the rows filed meanwhile, and the
//! same tick batches index them. Edits and deletions keep updating the index
//! at once, paused or not.

use super::{Archive, Result, SEARCHED_TEXT, params};

/// Created after `messages` and `meta`. Each trigger reads the new row's
/// JSON the way the search does; JSON that does not parse is left out, as the
/// scan skips it.
///
/// The insert trigger stands down while [`PAUSED`] is set. The delete trigger
/// lowers the rowid kept under it to the highest one left, because SQLite
/// hands the next row the rowid after the highest: a row filed after the
/// newest ones were deleted can take a rowid at or below the one noted when
/// the pause began. The insert and delete triggers are created again on each
/// open, so an archive from before the pause gets them.
pub fn schema() -> String {
    let new_text = SEARCHED_TEXT.replace("json_extract(content,", "json_extract(new.content,");
    format!(
        "
CREATE VIRTUAL TABLE IF NOT EXISTS message_text USING fts5(body, tokenize = 'trigram');
DROP TRIGGER IF EXISTS message_text_insert;
CREATE TRIGGER message_text_insert AFTER INSERT ON messages
WHEN NOT EXISTS (SELECT 1 FROM meta WHERE key = '{PAUSED}') BEGIN
    INSERT INTO message_text (rowid, body)
    SELECT new.rowid, {new_text} WHERE json_valid(new.content);
END;
CREATE TRIGGER IF NOT EXISTS message_text_update AFTER UPDATE OF content ON messages BEGIN
    DELETE FROM message_text WHERE rowid = old.rowid;
    INSERT INTO message_text (rowid, body)
    SELECT new.rowid, {new_text} WHERE json_valid(new.content);
END;
DROP TRIGGER IF EXISTS message_text_delete;
CREATE TRIGGER message_text_delete AFTER DELETE ON messages BEGIN
    DELETE FROM message_text WHERE rowid = old.rowid;
    UPDATE meta SET value = MIN(CAST(value AS INTEGER), (SELECT COALESCE(MAX(rowid), 0) FROM messages))
    WHERE key = '{PAUSED}';
END;
"
    )
}

/// The highest rowid archived before the index, which the batches fill up to.
const CEILING: &str = "message_text_ceiling";
/// The rowid the batches have filled through.
const THROUGH: &str = "message_text_through";
/// Set while a bulk history chunk files without the insert trigger. Holds
/// the highest rowid that was indexed or due a batch when the pause began.
const PAUSED: &str = "message_text_paused";

/// The fewest characters a trigram can find.
pub const SHORTEST: usize = 3;

impl Archive {
    fn rowid_meta(&self, key: &str) -> Result<Option<i64>> {
        Ok(self.meta(key)?.and_then(|value| value.parse().ok()))
    }

    /// Adds up to `batch` messages archived before the index to it, and says
    /// whether the index now holds them all.
    pub fn fill_search_index(&self, batch: i64) -> Result<bool> {
        let ceiling = match self.rowid_meta(CEILING)? {
            Some(ceiling) => ceiling,
            None => {
                // Rows after this were indexed by the triggers. The first
                // fill after a clear starts over the same way.
                let ceiling: i64 = self.connection.query_row(
                    "SELECT COALESCE(MAX(rowid), 0) FROM messages",
                    [],
                    |row| row.get(0),
                )?;
                self.set_meta(CEILING, &ceiling.to_string())?;
                self.set_meta(THROUGH, "0")?;
                ceiling
            }
        };
        let through = self.rowid_meta(THROUGH)?.unwrap_or(0);
        if through >= ceiling {
            return Ok(true);
        }
        let until = ceiling.min(through.saturating_add(batch));
        // A row the triggers already indexed, one written again since, is
        // not indexed twice.
        self.connection.execute(
            &format!(
                "INSERT INTO message_text (rowid, body)
                 SELECT rowid, {SEARCHED_TEXT} FROM messages
                 WHERE rowid > ?1 AND rowid <= ?2 AND json_valid(content)
                 AND rowid NOT IN (SELECT rowid FROM message_text WHERE rowid > ?1 AND rowid <= ?2)"
            ),
            params![through, until],
        )?;
        self.set_meta(THROUGH, &until.to_string())?;
        Ok(until >= ceiling)
    }

    fn last_message_rowid(&self) -> Result<i64> {
        self.connection
            .query_row("SELECT COALESCE(MAX(rowid), 0) FROM messages", [], |row| {
                row.get(0)
            })
    }

    /// Stops indexing each new message as it is written, for a bulk history
    /// chunk. Edits and deletions still update the index. Must be followed
    /// by [`Self::resume_search_index`]; a pause already set is kept as it is.
    pub fn pause_search_index(&self) -> Result<()> {
        let last = self.last_message_rowid()?;
        self.connection.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
            params![PAUSED, last.to_string()],
        )?;
        Ok(())
    }

    /// Indexes new messages as they are written again, and leaves the ones
    /// filed during the pause to [`Self::fill_search_index`]. Says whether
    /// there are any for it to add. Also run on open, for a pause the app
    /// closed during.
    pub fn resume_search_index(&self) -> Result<bool> {
        let Some(before) = self.rowid_meta(PAUSED)? else {
            return Ok(false);
        };
        self.connection
            .execute("DELETE FROM meta WHERE key = ?1", params![PAUSED])?;
        let last = self.last_message_rowid()?;
        if last <= before {
            return Ok(false);
        }
        // Before the first fill, it sets the ceiling over these rows itself.
        let Some(ceiling) = self.rowid_meta(CEILING)? else {
            return Ok(true);
        };
        let through = self.rowid_meta(THROUGH)?.unwrap_or(0);
        // Rows up to `before` were in the index or due a batch before the
        // pause. With the batches done, they start at the paused rows rather
        // than read the ones the trigger indexed since. Below what they had
        // filled, a paused row took a deleted row's rowid, so they go back.
        let from = if through >= ceiling {
            before
        } else {
            through.min(before)
        };
        self.set_meta(THROUGH, &from.to_string())?;
        self.set_meta(CEILING, &ceiling.max(last).to_string())?;
        Ok(true)
    }

    /// Whether every archived message is in the index.
    pub fn search_index_ready(&self) -> Result<bool> {
        if self.meta(PAUSED)?.is_some() {
            return Ok(false);
        }
        Ok(
            match (self.rowid_meta(CEILING)?, self.rowid_meta(THROUGH)?) {
                (Some(ceiling), Some(through)) => through >= ceiling,
                _ => false,
            },
        )
    }
}

/// The FTS5 query that finds `needle` anywhere, as one quoted phrase, or
/// `None` when it is too short for a trigram.
pub fn phrase(needle: &str) -> Option<String> {
    let needle = needle.trim();
    (needle.chars().count() >= SHORTEST).then(|| format!("\"{}\"", needle.replace('"', "\"\"")))
}

#[cfg(test)]
mod tests {
    use super::super::tests::message;
    use super::*;
    use crate::model::Content;

    fn ids(archive: &Archive, needle: &str) -> Vec<String> {
        archive
            .search_messages(needle, 10)
            .expect("search")
            .into_iter()
            .map(|hit| hit.id)
            .collect()
    }

    fn text(archive: &Archive, id: &str, timestamp: i64, text: &str) {
        let mut row = message("chat", id, timestamp, false);
        row.content = Content::text(text);
        archive.insert_message(&row, None).expect("insert");
    }

    /// An archive from before the index scans until the batches have filled
    /// it, and finds the same messages either way.
    #[test]
    fn an_older_archive_is_indexed_in_batches_and_finds_the_same() {
        let archive = Archive::in_memory().expect("opens");
        archive.ensure_chat("chat", "Ada").expect("chat");
        text(&archive, "m1", 10, "The Difference Engine");
        text(&archive, "m2", 20, "an engine room");
        text(&archive, "m3", 30, "nothing of note");
        // As it was before this change: no rows in the index.
        archive
            .connection
            .execute("DELETE FROM message_text", [])
            .expect("empty the index");
        assert!(!archive.search_index_ready().unwrap());
        let scanned = ids(&archive, "ENGINE");
        assert_eq!(scanned, ["m2", "m1"]);
        let mut batches = 0;
        while !archive.fill_search_index(1).unwrap() {
            batches += 1;
            assert!(batches < 10, "the batches end");
        }
        assert!(archive.search_index_ready().unwrap());
        assert_eq!(ids(&archive, "ENGINE"), scanned, "the index finds the same");
        assert_eq!(ids(&archive, "ngin"), scanned, "inside a word too");
        let indexed: i64 = archive
            .connection
            .query_row("SELECT COUNT(*) FROM message_text", [], |row| row.get(0))
            .unwrap();
        assert_eq!(indexed, 3, "each message once");
    }

    /// Messages written, edited and deleted after the index keep it current.
    #[test]
    fn the_index_follows_new_edited_and_deleted_messages() {
        let archive = Archive::in_memory().expect("opens");
        archive.ensure_chat("chat", "Ada").expect("chat");
        while !archive.fill_search_index(100).unwrap() {}
        text(&archive, "m1", 10, "lunch at noon");
        assert_eq!(ids(&archive, "lunch"), ["m1"]);
        archive
            .connection
            .execute(
                "UPDATE messages SET content = ?1 WHERE id = 'm1'",
                params![serde_json::to_string(&Content::text("dinner at eight")).unwrap()],
            )
            .unwrap();
        assert!(ids(&archive, "lunch").is_empty(), "the old words are gone");
        assert_eq!(ids(&archive, "dinner"), ["m1"]);
        assert!(archive.delete_message("chat", "m1").unwrap());
        assert!(ids(&archive, "dinner").is_empty());
    }

    fn indexed(archive: &Archive) -> i64 {
        archive
            .connection
            .query_row("SELECT COUNT(*) FROM message_text", [], |row| row.get(0))
            .unwrap()
    }

    fn fill(archive: &Archive) {
        let mut batches = 0;
        while !archive.fill_search_index(2).unwrap() {
            batches += 1;
            assert!(batches < 100, "the batches end");
        }
    }

    /// A bulk history chunk files without indexing each message, searches
    /// scan meanwhile, and once the batches have caught up the index finds
    /// what the scan found, with each message in it once.
    #[test]
    fn a_paused_bulk_chunk_is_indexed_afterwards_and_finds_the_same() {
        let archive = Archive::in_memory().expect("opens");
        archive.ensure_chat("chat", "Ada").expect("chat");
        text(&archive, "m0", 5, "engine before the chunk");
        fill(&archive);
        assert!(archive.search_index_ready().unwrap());

        archive.pause_search_index().unwrap();
        for at in 1..=9 {
            text(
                &archive,
                &format!("h{at}"),
                10 + at,
                &format!("history engine {at}"),
            );
        }
        assert!(!archive.search_index_ready().unwrap(), "scans while paused");
        assert_eq!(indexed(&archive), 1, "the chunk's rows wait");
        // An edit during the pause updates the index at once.
        archive
            .connection
            .execute(
                "UPDATE messages SET content = ?1 WHERE id = 'm0'",
                params![serde_json::to_string(&Content::text("turbine before")).unwrap()],
            )
            .unwrap();
        assert!(archive.resume_search_index().unwrap(), "rows to index");
        assert!(!archive.search_index_ready().unwrap(), "scans until filled");
        let scanned = ids(&archive, "engine");
        assert_eq!(scanned.len(), 9);
        let turbine = ids(&archive, "turbine");
        assert_eq!(turbine, ["m0"]);

        fill(&archive);
        assert!(archive.search_index_ready().unwrap());
        assert_eq!(ids(&archive, "engine"), scanned, "the index finds the same");
        assert_eq!(ids(&archive, "turbine"), turbine);
        assert_eq!(indexed(&archive), 10, "each message once");
    }

    /// Messages that arrive one at a time, with no pause, and deletions
    /// during one keep the index current without waiting for a batch.
    #[test]
    fn live_messages_and_deletions_update_the_index_at_once() {
        let archive = Archive::in_memory().expect("opens");
        archive.ensure_chat("chat", "Ada").expect("chat");
        text(&archive, "m1", 10, "parcel arrived");
        fill(&archive);
        archive.pause_search_index().unwrap();
        assert!(archive.delete_message("chat", "m1").unwrap());
        assert_eq!(indexed(&archive), 0, "the deletion leaves the index");
        assert!(!archive.resume_search_index().unwrap(), "nothing filed");
        assert!(archive.search_index_ready().unwrap());
        text(&archive, "m2", 20, "second parcel");
        assert!(archive.search_index_ready().unwrap(), "no batch needed");
        assert_eq!(ids(&archive, "parcel"), ["m2"]);
    }

    /// A row filed during the pause after the newest one was deleted takes a
    /// rowid at or below the one noted when it began; it is still indexed.
    #[test]
    fn a_reused_rowid_filed_during_a_pause_is_indexed() {
        let archive = Archive::in_memory().expect("opens");
        archive.ensure_chat("chat", "Ada").expect("chat");
        text(&archive, "m1", 10, "first note");
        text(&archive, "m2", 20, "second note");
        fill(&archive);
        archive.pause_search_index().unwrap();
        assert!(archive.delete_message("chat", "m2").unwrap());
        text(&archive, "m3", 30, "third note");
        assert!(archive.resume_search_index().unwrap());
        fill(&archive);
        assert_eq!(ids(&archive, "note"), ["m3", "m1"]);
        assert_eq!(indexed(&archive), 2);
    }

    /// A pause the app closed during ends when the archive opens again, and
    /// the batches index what it filed.
    #[test]
    fn a_pause_left_by_a_closed_app_resumes_on_open() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("archive.db");
        let key = [7; 32];
        {
            let archive = Archive::open_encrypted_for_test(&path, &key).expect("opens");
            archive.ensure_chat("chat", "Ada").expect("chat");
            fill(&archive);
            archive.pause_search_index().unwrap();
            text(&archive, "m1", 10, "left behind");
        }
        let archive = Archive::open_encrypted_for_test(&path, &key).expect("reopens");
        assert!(!archive.search_index_ready().unwrap());
        fill(&archive);
        assert_eq!(ids(&archive, "behind"), ["m1"]);
        text(&archive, "m2", 20, "also behind");
        assert_eq!(indexed(&archive), 2, "new rows index at once again");
    }

    /// Two letters are too few for a trigram: the search scans, as before.
    #[test]
    fn a_short_search_still_finds_messages() {
        let archive = Archive::in_memory().expect("opens");
        archive.ensure_chat("chat", "Ada").expect("chat");
        text(&archive, "m1", 10, "ok then");
        while !archive.fill_search_index(100).unwrap() {}
        assert_eq!(phrase("ok"), None);
        assert_eq!(ids(&archive, "ok"), ["m1"]);
        assert_eq!(phrase(r#"say "hi""#).as_deref(), Some(r#""say ""hi""""#));
    }
}

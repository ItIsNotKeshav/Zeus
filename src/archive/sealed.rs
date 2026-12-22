//! Messages scheduled on a phone, locked until WhatsApp sends them.
//!
//! WhatsApp delivers a scheduled message ahead of its time as a sealed
//! envelope, and hands every device the key when the time comes. The envelope
//! waits here meanwhile. A key that arrives first waits too: after a time
//! offline the two can come in either order.

use rusqlite::{OptionalExtension, params};

use super::{Archive, Result};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sealed_messages (
    chat TEXT NOT NULL,
    id TEXT NOT NULL,
    key_id TEXT NOT NULL,
    sender TEXT NOT NULL,
    push_name TEXT NOT NULL DEFAULT '',
    from_me INTEGER NOT NULL,
    at INTEGER NOT NULL,
    raw BLOB NOT NULL,
    overdue INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (chat, id)
);
CREATE INDEX IF NOT EXISTS sealed_messages_by_key ON sealed_messages (key_id);
CREATE TABLE IF NOT EXISTS reveal_keys (
    key_id TEXT PRIMARY KEY,
    key BLOB NOT NULL,
    learned_at INTEGER NOT NULL
);
";

/// How long an unmatched key or a never-opened envelope is kept. WhatsApp
/// schedules at most 14 days ahead.
const KEEP_SECS: i64 = 30 * 24 * 60 * 60;

/// A sealed message waiting for its key or its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub chat: String,
    pub id: String,
    pub key_id: String,
    /// Who sent it, by canonical id.
    pub sender: String,
    pub push_name: String,
    pub from_me: bool,
    /// When WhatsApp sends it, in Unix seconds.
    pub at: i64,
    pub raw: Vec<u8>,
}

const COLUMNS: &str = "chat, id, key_id, sender, push_name, from_me, at, raw";

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Sealed> {
    Ok(Sealed {
        chat: row.get(0)?,
        id: row.get(1)?,
        key_id: row.get(2)?,
        sender: row.get(3)?,
        push_name: row.get(4)?,
        from_me: row.get(5)?,
        at: row.get(6)?,
        raw: row.get(7)?,
    })
}

impl Archive {
    /// Keeps an envelope until its key arrives.
    pub fn put_sealed(&self, sealed: &Sealed) -> Result<()> {
        self.connection.execute(
            "INSERT INTO sealed_messages (chat, id, key_id, sender, push_name, from_me, at, raw)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(chat, id) DO UPDATE SET
                 key_id = excluded.key_id, at = excluded.at, raw = excluded.raw",
            params![
                sealed.chat,
                sealed.id,
                sealed.key_id,
                sealed.sender,
                sealed.push_name,
                sealed.from_me,
                sealed.at,
                sealed.raw
            ],
        )?;
        Ok(())
    }

    /// The envelopes `key_id` opens.
    pub fn sealed_by_key(&self, key_id: &str) -> Result<Vec<Sealed>> {
        self.connection
            .prepare(&format!(
                "SELECT {COLUMNS} FROM sealed_messages WHERE key_id = ?1"
            ))?
            .query_map([key_id], row)?
            .collect()
    }

    /// One waiting envelope.
    pub fn sealed_message(&self, chat: &str, id: &str) -> Result<Option<Sealed>> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM sealed_messages WHERE chat = ?1 AND id = ?2"),
                params![chat, id],
                row,
            )
            .optional()
    }

    pub fn remove_sealed(&self, chat: &str, id: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM sealed_messages WHERE chat = ?1 AND id = ?2",
            params![chat, id],
        )?;
        Ok(())
    }

    /// The envelopes whose time passed by `now`, each handed out once: one
    /// that still cannot be opened stays for a late key.
    pub fn take_overdue_sealed(&self, now: i64) -> Result<Vec<Sealed>> {
        let due: Vec<Sealed> = self
            .connection
            .prepare(&format!(
                "SELECT {COLUMNS} FROM sealed_messages WHERE overdue = 0 AND at <= ?1 ORDER BY at"
            ))?
            .query_map([now], row)?
            .collect::<Result<_>>()?;
        self.connection.execute(
            "UPDATE sealed_messages SET overdue = 1 WHERE at <= ?1",
            [now],
        )?;
        Ok(due)
    }

    /// The earliest time an envelope falls due, for the worker's tick.
    pub fn next_sealed_due(&self) -> Result<Option<i64>> {
        self.connection.query_row(
            "SELECT MIN(at) FROM sealed_messages WHERE overdue = 0",
            [],
            |row| row.get(0),
        )
    }

    /// Remembers a key, and forgets keys and envelopes too old to matter.
    pub fn put_reveal_key(&self, key_id: &str, key: &[u8; 32], now: i64) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO reveal_keys (key_id, key, learned_at) VALUES (?1, ?2, ?3)",
            params![key_id, key.as_slice(), now],
        )?;
        self.connection.execute(
            "DELETE FROM reveal_keys WHERE learned_at < ?1",
            [now - KEEP_SECS],
        )?;
        self.connection.execute(
            "DELETE FROM sealed_messages WHERE at < ?1",
            [now - KEEP_SECS],
        )?;
        Ok(())
    }

    pub fn reveal_key(&self, key_id: &str) -> Result<Option<[u8; 32]>> {
        let key: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT key FROM reveal_keys WHERE key_id = ?1",
                [key_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(key.and_then(|key| key.try_into().ok()))
    }

    /// Drops the row that stood for a message not sent yet, so the message
    /// itself is filed at the time it went out. Unlike a deletion this leaves
    /// no barrier behind. Returns whether there was one.
    pub fn drop_stand_in(&self, chat: &str, id: &str) -> Result<bool> {
        let dropped = self.connection.execute(
            "DELETE FROM messages WHERE chat = ?1 AND id = ?2
                 AND json_extract(content, '$.kind') = 'scheduled'",
            params![chat, id],
        )?;
        Ok(dropped > 0)
    }
}

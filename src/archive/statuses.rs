//! Encrypted storage of 24-hour WhatsApp status updates.
//!
//! Each row keeps its raw protobuf so images and videos can be fetched or
//! re-downloaded, plus the recipient list for our own posted statuses so a
//! revoke reaches the same audience.

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};

use super::{Archive, Result};
use crate::status::{StatusKind, StatusPost};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS statuses (
    id TEXT PRIMARY KEY,
    author TEXT NOT NULL,
    author_name TEXT,
    from_me INTEGER NOT NULL DEFAULT 0,
    timestamp INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    content TEXT NOT NULL,
    raw BLOB,
    media_path TEXT,
    thumbnail BLOB,
    viewed INTEGER NOT NULL DEFAULT 0,
    recipients TEXT
);
CREATE INDEX IF NOT EXISTS statuses_by_expires ON statuses (expires_at);
CREATE INDEX IF NOT EXISTS statuses_by_author ON statuses (author, timestamp);
";

const COLUMNS: &str =
    "id, author, author_name, from_me, timestamp, expires_at, content, media_path, thumbnail, viewed";

fn row_to_status(row: &rusqlite::Row<'_>) -> rusqlite::Result<StatusPost> {
    let content: String = row.get(6)?;
    let kind: StatusKind = serde_json::from_str(&content).unwrap_or(StatusKind::Unsupported);
    let media_path: Option<String> = row.get(7)?;
    Ok(StatusPost {
        id: row.get(0)?,
        author: row.get(1)?,
        author_name: row.get(2)?,
        from_me: row.get::<_, i64>(3)? != 0,
        timestamp: row.get(4)?,
        expires_at: row.get(5)?,
        kind,
        media_path: media_path.map(PathBuf::from),
        thumbnail: row.get(8)?,
        viewed: row.get::<_, i64>(9)? != 0,
    })
}

impl Archive {
    /// Stores or refreshes one status post, preserving any downloaded media
    /// path, viewed state, or saved recipient list already recorded.
    pub fn upsert_status(
        &self,
        post: &StatusPost,
        raw: Option<&[u8]>,
        recipients: Option<&[String]>,
    ) -> Result<()> {
        let content = serde_json::to_string(&post.kind).unwrap_or_else(|_| {
            "{\"kind\":\"unsupported\"}".to_owned()
        });
        let media_path = post.media_path.as_ref().map(|p| p.to_string_lossy().into_owned());
        let recipients_json =
            recipients.and_then(|list| serde_json::to_string(list).ok());
        self.connection.execute(
            "INSERT INTO statuses
                (id, author, author_name, from_me, timestamp, expires_at, content, raw, media_path, thumbnail, viewed, recipients)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                author_name = COALESCE(excluded.author_name, statuses.author_name),
                content = excluded.content,
                raw = COALESCE(excluded.raw, statuses.raw),
                media_path = COALESCE(statuses.media_path, excluded.media_path),
                thumbnail = COALESCE(excluded.thumbnail, statuses.thumbnail),
                viewed = MAX(statuses.viewed, excluded.viewed),
                recipients = COALESCE(excluded.recipients, statuses.recipients)",
            params![
                post.id,
                post.author,
                post.author_name,
                i64::from(post.from_me),
                post.timestamp,
                post.expires_at,
                content,
                raw,
                media_path,
                post.thumbnail,
                i64::from(post.viewed),
                recipients_json,
            ],
        )?;
        Ok(())
    }

    /// Returns all non-expired statuses, newest first.
    pub fn statuses(&self, now: i64) -> Result<Vec<StatusPost>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM statuses WHERE expires_at > ?1 ORDER BY timestamp DESC, id DESC"
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let rows = stmt.query_map(params![now], row_to_status)?;
        rows.collect()
    }

    /// Reads one status post together with its raw protobuf and stored recipients.
    pub fn status_detail(
        &self,
        id: &str,
    ) -> Result<Option<(StatusPost, Option<Vec<u8>>, Option<Vec<String>>)>> {
        let sql = format!(
            "SELECT {COLUMNS}, raw, recipients FROM statuses WHERE id = ?1"
        );
        self.connection
            .query_row(&sql, params![id], |row| {
                let post = row_to_status(row)?;
                let raw: Option<Vec<u8>> = row.get(10)?;
                let recipients_json: Option<String> = row.get(11)?;
                let recipients = recipients_json
                    .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok());
                Ok((post, raw, recipients))
            })
            .optional()
    }

    /// Records the local cache path for a downloaded or posted status attachment.
    pub fn set_status_media_path(&self, id: &str, path: &Path) -> Result<()> {
        self.connection.execute(
            "UPDATE statuses SET media_path = ?1 WHERE id = ?2",
            params![path.to_string_lossy().as_ref(), id],
        )?;
        Ok(())
    }

    /// Marks a status post as viewed. Returns `true` when it was previously unseen.
    pub fn mark_status_viewed(&self, id: &str) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE statuses SET viewed = 1 WHERE id = ?1 AND viewed = 0",
            params![id],
        )?;
        Ok(changed > 0)
    }

    /// Removes one status post, returning its cached media path if any.
    pub fn delete_status(&self, id: &str) -> Result<Option<PathBuf>> {
        let media: Option<String> = self
            .connection
            .query_row(
                "SELECT media_path FROM statuses WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        self.connection
            .execute("DELETE FROM statuses WHERE id = ?1", params![id])?;
        Ok(media.map(PathBuf::from))
    }

    /// Removes statuses whose 24-hour window has ended, returning the number of
    /// deleted rows and their cached media paths.
    pub fn prune_expired_statuses(&self, now: i64) -> Result<(usize, Vec<PathBuf>)> {
        let mut stmt = self.connection.prepare(
            "SELECT media_path FROM statuses WHERE expires_at <= ?1 AND media_path IS NOT NULL",
        )?;
        let paths: Vec<PathBuf> = stmt
            .query_map(params![now], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let deleted = self
            .connection
            .execute("DELETE FROM statuses WHERE expires_at <= ?1", params![now])?;
        Ok((deleted, paths))
    }

    /// Moves statuses authored under a privacy id to the phone number once mapped.
    pub fn rekey_status_author(&self, from: &str, to: &str) -> Result<bool> {
        if from == to {
            return Ok(false);
        }
        let changed = self.connection.execute(
            "UPDATE statuses SET author = ?2 WHERE author = ?1",
            params![from, to],
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{STATUS_TTL_SECS, StatusFont};

    #[test]
    fn status_crud_and_expiration() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.db");
        let key = [19; 32];
        let archive = Archive::open_with_key(&path, &key).unwrap();
        let now = 1_700_000_000;
        let post = StatusPost {
            id: "st-1".into(),
            author: "123@lid".into(),
            author_name: Some("Alice".into()),
            from_me: false,
            timestamp: now,
            expires_at: now + STATUS_TTL_SECS,
            kind: StatusKind::Text {
                text: "Hello!".into(),
                background_argb: 0xFF1E6E4F,
                font: StatusFont::Bold,
            },
            media_path: None,
            thumbnail: None,
            viewed: false,
        };
        archive.upsert_status(&post, Some(&[1, 2, 3]), None).unwrap();
        assert_eq!(archive.statuses(now).unwrap().len(), 1);
        assert!(archive.rekey_status_author("123@lid", "15550001234@s.whatsapp.net").unwrap());
        let loaded = archive.statuses(now).unwrap();
        assert_eq!(loaded[0].author, "15550001234@s.whatsapp.net");
        assert!(archive.mark_status_viewed("st-1").unwrap());
        assert!(!archive.mark_status_viewed("st-1").unwrap());
        let (deleted, expired) = archive.prune_expired_statuses(now + STATUS_TTL_SECS).unwrap();
        assert_eq!(deleted, 1);
        assert!(expired.is_empty());
        assert!(archive.statuses(now + STATUS_TTL_SECS).unwrap().is_empty());
    }
}

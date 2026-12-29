//! Group member tag persistence and conflict resolution.
//!
//! Each group member's latest known tag is stored in `group_member_tags` with
//! its modification timestamp in Unix seconds. An empty `tag` string records
//! an explicit clear (tombstone) so older metadata snapshots or history replays
//! cannot resurrect a cleared tag. Non-empty tags are projected into
//! `chats.group_settings.member_tags` once the group's settings JSON exists.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::{Archive, Batch, Result};
use crate::model::GroupSettings;

/// One observed group member tag, or an explicit clear when `tag` is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberTagUpdate {
    /// Canonical member chat id.
    pub member: String,
    /// Non-empty trimmed tag, or `None` when cleared.
    pub tag: Option<String>,
    /// Modification timestamp in Unix seconds (`0` when unknown).
    pub updated_at: i64,
}

impl Archive {
    /// Whether this group's metadata has been fetched since member-tag
    /// eligibility was tracked.
    pub fn group_member_tags_known(&self, id: &str) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT member_tags_known FROM chats WHERE id = ?1",
                params![id],
                |row| row.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Applies one live or locally accepted tag update (`Some` sets, `None`
    /// clears) at `updated_at` Unix seconds. Equal timestamps replace the
    /// stored value so rapid same-second edits and clears take effect; strictly
    /// older updates are ignored.
    ///
    /// Returns whether `chats.group_settings.member_tags` changed.
    pub fn apply_member_tag_live(
        &self,
        chat: &str,
        member: &str,
        tag: Option<&str>,
        updated_at: i64,
    ) -> Result<bool> {
        if chat.is_empty() || member.is_empty() {
            return Ok(false);
        }
        let value = normalize_value(tag);
        let at = updated_at.max(0);
        let transaction = Batch::begin(&self.connection)?;
        let existing: Option<i64> = transaction
            .query_row(
                "SELECT updated_at FROM group_member_tags WHERE chat = ?1 AND member = ?2",
                params![chat, member],
                |row| row.get(0),
            )
            .optional()?;
        if existing.is_some_and(|old_at| at < old_at) {
            transaction.commit()?;
            return Ok(false);
        }
        transaction.execute(
            "INSERT INTO group_member_tags (chat, member, tag, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chat, member) DO UPDATE SET
                 tag = excluded.tag,
                 updated_at = excluded.updated_at",
            params![chat, member, value, at],
        )?;
        let changed = sync_chat_member_tags(&transaction, chat)?;
        transaction.commit()?;
        Ok(changed)
    }

    /// Merges a batch of snapshot tag observations (history sync or metadata)
    /// into `group_member_tags` without letting older or equal-timestamp
    /// snapshots undo newer tags or cleared-tag tombstones.
    ///
    /// Returns whether `chats.group_settings.member_tags` changed.
    pub fn apply_member_tags_snapshot(
        &self,
        chat: &str,
        updates: &[MemberTagUpdate],
        allow_untimestamped_overwrite: bool,
    ) -> Result<bool> {
        if chat.is_empty() || updates.is_empty() {
            return Ok(false);
        }
        let transaction = Batch::begin(&self.connection)?;
        apply_snapshot_in_batch(&transaction, chat, updates, allow_untimestamped_overwrite)?;
        let changed = sync_chat_member_tags(&transaction, chat)?;
        transaction.commit()?;
        Ok(changed)
    }

    /// Records a group's metadata settings while preserving newer member tags
    /// and cleared-tag tombstones already stored in `group_member_tags`.
    ///
    /// When `current_generation` is false (a local permission or member change
    /// landed while this metadata query was in flight), existing permissions
    /// and admin lists are preserved while newer member tags and initial
    /// `member_tags_enabled` eligibility are still recorded.
    pub fn set_group_metadata_settings(
        &self,
        chat: &str,
        settings: &GroupSettings,
        tag_updates: &[MemberTagUpdate],
        current_generation: bool,
    ) -> Result<()> {
        let transaction = Batch::begin(&self.connection)?;
        let fallback_updates: Vec<MemberTagUpdate>;
        let updates = if tag_updates.is_empty() && !settings.member_tags.is_empty() {
            fallback_updates = settings
                .member_tags
                .iter()
                .map(|(member, tag)| MemberTagUpdate {
                    member: member.clone(),
                    tag: Some(tag.clone()),
                    updated_at: 0,
                })
                .collect();
            fallback_updates.as_slice()
        } else {
            tag_updates
        };
        if !updates.is_empty() {
            apply_snapshot_in_batch(&transaction, chat, updates, current_generation)?;
        }
        let merged_tags = active_member_tags(&transaction, chat)?;
        if current_generation {
            let mut stored = settings.clone();
            stored.member_tags = merged_tags;
            let json = serde_json::to_string(&stored).unwrap_or_else(|_| "{}".into());
            transaction.execute(
                "UPDATE chats SET group_settings = ?2, member_tags_known = 1 WHERE id = ?1",
                params![chat, json],
            )?;
        } else {
            let existing: Option<(Option<String>, bool)> = transaction
                .query_row(
                    "SELECT group_settings, member_tags_known FROM chats WHERE id = ?1",
                    params![chat],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((Some(raw), known)) = existing {
                let mut stored: GroupSettings = serde_json::from_str(&raw).unwrap_or_default();
                stored.member_tags = merged_tags;
                if !known {
                    stored.member_tags_enabled = settings.member_tags_enabled;
                }
                let json = serde_json::to_string(&stored).unwrap_or_else(|_| "{}".into());
                transaction.execute(
                    "UPDATE chats SET group_settings = ?2, member_tags_known = 1 WHERE id = ?1",
                    params![chat, json],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Removes all stored member tags for a deleted group chat.
    pub(super) fn delete_member_tags(&self, chat: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM group_member_tags WHERE chat = ?1",
            params![chat],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_member_tag_writes(&self) -> Result<()> {
        self.connection.execute_batch(
            "CREATE TRIGGER fail_member_tag_writes BEFORE INSERT ON group_member_tags BEGIN
                 SELECT RAISE(ABORT, 'simulated archive error');
             END;",
        )
    }

    /// Moves group member tags filed under a privacy id (`lid`) to the person's
    /// canonical phone-number id (`pn`), keeping the newer entry on conflict
    /// and refreshing each affected group's `group_settings` JSON.
    pub(super) fn merge_member_tags(transaction: &Batch<'_>, lid: &str, pn: &str) -> Result<bool> {
        let affected: Vec<String> = transaction
            .prepare("SELECT DISTINCT chat FROM group_member_tags WHERE member = ?1")?
            .query_map([lid], |row| row.get(0))?
            .collect::<Result<Vec<_>>>()?;
        if affected.is_empty() {
            return Ok(false);
        }
        transaction.execute(
            "INSERT INTO group_member_tags (chat, member, tag, updated_at)
             SELECT chat, ?2, tag, updated_at FROM group_member_tags WHERE member = ?1
             ON CONFLICT(chat, member) DO UPDATE SET
                 tag = excluded.tag,
                 updated_at = excluded.updated_at
             WHERE excluded.updated_at > group_member_tags.updated_at",
            params![lid, pn],
        )?;
        transaction.execute("DELETE FROM group_member_tags WHERE member = ?1", [lid])?;
        let mut changed = false;
        for chat in affected {
            changed |= sync_chat_member_tags(transaction, &chat)?;
        }
        Ok(changed)
    }
}

fn normalize_value(tag: Option<&str>) -> &str {
    tag.map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("")
}

fn apply_snapshot_in_batch(
    transaction: &Batch<'_>,
    chat: &str,
    updates: &[MemberTagUpdate],
    allow_untimestamped_overwrite: bool,
) -> Result<()> {
    // Collapse multiple observations for the same member within one snapshot,
    // keeping the newest timestamp (later entry wins on an equal timestamp).
    let mut collapsed: BTreeMap<&str, (&str, i64)> = BTreeMap::new();
    for update in updates {
        if update.member.is_empty() {
            continue;
        }
        let value = normalize_value(update.tag.as_deref());
        let at = update.updated_at.max(0);
        match collapsed.get(update.member.as_str()) {
            Some(&(_, prev_at)) if at < prev_at => {}
            _ => {
                collapsed.insert(update.member.as_str(), (value, at));
            }
        }
    }
    for (member, (value, at)) in collapsed {
        let existing: Option<i64> = transaction
            .query_row(
                "SELECT updated_at FROM group_member_tags WHERE chat = ?1 AND member = ?2",
                params![chat, member],
                |row| row.get(0),
            )
            .optional()?;
        let write = match existing {
            None => true,
            Some(old_at) if at > old_at => true,
            Some(0) if at == 0 && allow_untimestamped_overwrite => true,
            Some(_) => false,
        };
        if write {
            transaction.execute(
                "INSERT INTO group_member_tags (chat, member, tag, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(chat, member) DO UPDATE SET
                     tag = excluded.tag,
                     updated_at = excluded.updated_at",
                params![chat, member, value, at],
            )?;
        }
    }
    Ok(())
}

fn active_member_tags(conn: &Connection, chat: &str) -> Result<BTreeMap<String, String>> {
    let mut statement =
        conn.prepare("SELECT member, tag FROM group_member_tags WHERE chat = ?1 AND tag <> ''")?;
    let rows = statement.query_map([chat], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut tags = BTreeMap::new();
    for row in rows {
        let (member, tag) = row?;
        tags.insert(member, tag);
    }
    Ok(tags)
}

fn sync_chat_member_tags(conn: &Connection, chat: &str) -> Result<bool> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT group_settings FROM chats WHERE id = ?1",
            params![chat],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let Some(raw) = existing else {
        return Ok(false);
    };
    let mut settings: GroupSettings = serde_json::from_str(&raw).unwrap_or_default();
    let tags = active_member_tags(conn, chat)?;
    if settings.member_tags == tags {
        return Ok(false);
    }
    settings.member_tags = tags;
    let json = serde_json::to_string(&settings).unwrap_or_else(|_| "{}".into());
    conn.execute(
        "UPDATE chats SET group_settings = ?2 WHERE id = ?1",
        params![chat, json],
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "120363000000000001@g.us";
    const ADA: &str = "15550000001@s.whatsapp.net";
    const GRACE: &str = "15550000002@s.whatsapp.net";
    const ADA_LID: &str = "900@lid";

    fn group_archive() -> Archive {
        let archive = Archive::in_memory().unwrap();
        archive.ensure_chat(GROUP, "Club").unwrap();
        archive
    }

    #[test]
    fn cleared_tag_tombstone_outlives_stale_metadata_and_history() {
        let archive = group_archive();
        let meta = GroupSettings {
            member_tags_enabled: true,
            ..GroupSettings::default()
        };
        archive
            .set_group_metadata_settings(
                GROUP,
                &meta,
                &[MemberTagUpdate {
                    member: ADA.into(),
                    tag: Some("Coach".into()),
                    updated_at: 100,
                }],
                true,
            )
            .unwrap();
        assert_eq!(
            archive.chat(GROUP).unwrap().unwrap().member_tag(ADA),
            Some("Coach")
        );
        assert!(archive.group_member_tags_known(GROUP).unwrap());

        // Live clear at 105 removes the tag and keeps a tombstone.
        assert!(
            archive
                .apply_member_tag_live(GROUP, ADA, None, 105)
                .unwrap()
        );
        assert_eq!(archive.chat(GROUP).unwrap().unwrap().member_tag(ADA), None);

        // Stale metadata (older, equal, or untimestamped) cannot resurrect it.
        for stale_at in [90, 105, 0] {
            archive
                .set_group_metadata_settings(
                    GROUP,
                    &meta,
                    &[MemberTagUpdate {
                        member: ADA.into(),
                        tag: Some("Coach".into()),
                        updated_at: stale_at,
                    }],
                    true,
                )
                .unwrap();
            assert_eq!(
                archive.chat(GROUP).unwrap().unwrap().member_tag(ADA),
                None,
                "stale metadata at {stale_at} must not undo clear"
            );
        }

        // Stale history replay cannot resurrect it either.
        assert!(
            !archive
                .apply_member_tags_snapshot(
                    GROUP,
                    &[MemberTagUpdate {
                        member: ADA.into(),
                        tag: Some("Old Coach".into()),
                        updated_at: 105,
                    }],
                    false,
                )
                .unwrap()
        );
        assert_eq!(archive.chat(GROUP).unwrap().unwrap().member_tag(ADA), None);

        // A strictly newer tag supersedes the tombstone.
        assert!(
            archive
                .apply_member_tags_snapshot(
                    GROUP,
                    &[MemberTagUpdate {
                        member: ADA.into(),
                        tag: Some("Captain".into()),
                        updated_at: 120,
                    }],
                    false,
                )
                .unwrap()
        );
        assert_eq!(
            archive.chat(GROUP).unwrap().unwrap().member_tag(ADA),
            Some("Captain")
        );
    }

    #[test]
    fn metadata_without_labels_preserves_e2ee_tags_and_merges_early_tags() {
        let archive = group_archive();
        // A live tag arrives before group metadata has ever been fetched.
        assert!(
            !archive
                .apply_member_tag_live(GROUP, ADA, Some("  Coach  "), 200)
                .unwrap(),
            "group_settings stays NULL until metadata arrives"
        );
        assert!(
            archive
                .chat(GROUP)
                .unwrap()
                .unwrap()
                .group_settings
                .is_none()
        );
        assert!(!archive.group_member_tags_known(GROUP).unwrap());

        // Metadata arrives with no participant_label attrs (typical for E2EE
        // user tags): the stored E2EE tag must surface in GroupSettings.
        archive
            .set_group_metadata_settings(
                GROUP,
                &GroupSettings {
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                &[],
                true,
            )
            .unwrap();
        let chat = archive.chat(GROUP).unwrap().unwrap();
        assert!(archive.group_member_tags_known(GROUP).unwrap());
        assert!(chat.group_settings.as_ref().unwrap().member_tags_enabled);
        assert_eq!(chat.member_tag(ADA), Some("Coach"));

        // Same-second live edit and clear both win over earlier state at 200.
        assert!(
            archive
                .apply_member_tag_live(GROUP, ADA, Some("Captain"), 200)
                .unwrap()
        );
        assert_eq!(
            archive.chat(GROUP).unwrap().unwrap().member_tag(ADA),
            Some("Captain")
        );
        assert!(
            archive
                .apply_member_tag_live(GROUP, ADA, None, 200)
                .unwrap()
        );
        assert_eq!(archive.chat(GROUP).unwrap().unwrap().member_tag(ADA), None);
    }

    #[test]
    fn stale_generation_metadata_keeps_permissions_but_learns_eligibility_and_newer_tags() {
        let archive = group_archive();
        // Legacy v0.48.0 settings row: member_tags_known starts false.
        archive
            .set_group_settings(
                GROUP,
                &GroupSettings {
                    announce: true,
                    ..GroupSettings::default()
                },
            )
            .unwrap();
        assert!(!archive.group_member_tags_known(GROUP).unwrap());

        archive
            .set_group_metadata_settings(
                GROUP,
                &GroupSettings {
                    announce: false,
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                &[MemberTagUpdate {
                    member: GRACE.into(),
                    tag: Some("Organizer".into()),
                    updated_at: 300,
                }],
                false,
            )
            .unwrap();
        let chat = archive.chat(GROUP).unwrap().unwrap();
        let settings = chat.group_settings.as_ref().unwrap();
        assert!(settings.announce, "newer local permission stays intact");
        assert!(
            settings.member_tags_enabled,
            "eligibility learned on upgrade"
        );
        assert!(archive.group_member_tags_known(GROUP).unwrap());
        assert_eq!(chat.member_tag(GRACE), Some("Organizer"));
    }

    #[test]
    fn lid_reconciliation_moves_member_tags_and_keeps_newer_entry() {
        let archive = group_archive();
        archive
            .set_group_metadata_settings(
                GROUP,
                &GroupSettings {
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                &[
                    MemberTagUpdate {
                        member: ADA_LID.into(),
                        tag: Some("Newer Tag".into()),
                        updated_at: 500,
                    },
                    MemberTagUpdate {
                        member: ADA.into(),
                        tag: Some("Older Tag".into()),
                        updated_at: 400,
                    },
                ],
                true,
            )
            .unwrap();
        assert!(archive.put_lid("900", "15550000001").unwrap());
        let chat = archive.chat(GROUP).unwrap().unwrap();
        assert_eq!(chat.member_tag(ADA_LID), None);
        assert_eq!(chat.member_tag(ADA), Some("Newer Tag"));
    }

    #[test]
    fn clear_chat_keeps_member_tags_while_delete_chat_drops_them() {
        let archive = group_archive();
        archive
            .set_group_metadata_settings(
                GROUP,
                &GroupSettings {
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                &[MemberTagUpdate {
                    member: ADA.into(),
                    tag: Some("Coach".into()),
                    updated_at: 100,
                }],
                true,
            )
            .unwrap();
        archive.clear_chat(GROUP).unwrap();
        assert_eq!(
            archive.chat(GROUP).unwrap().unwrap().member_tag(ADA),
            Some("Coach")
        );

        archive.delete_chat(GROUP).unwrap();
        archive.ensure_chat(GROUP, "Club").unwrap();
        archive
            .set_group_metadata_settings(GROUP, &GroupSettings::default(), &[], true)
            .unwrap();
        assert_eq!(archive.chat(GROUP).unwrap().unwrap().member_tag(ADA), None);
    }
}

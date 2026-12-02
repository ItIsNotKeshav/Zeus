//! Chat labels: a name, a colour, and the chats that wear them.
//!
//! Two kinds live side by side and never share a table:
//!
//! - **Local labels** (`local_labels`, `local_chat_labels`) stay on this
//!   computer. They predate phone sync and are kept exactly as they were, so
//!   nobody loses a label they made before.
//! - **Phone labels** (`synced_labels`, `synced_chat_labels`) mirror the
//!   custom lists (WhatsApp Business labels) in the account's `regular`
//!   app-state collection. The worker files what the phone sends and writes
//!   changes made here back through the library's guarded label calls.
//!
//! The interface sees one list. A phone label's id is its wire id behind
//! [`SYNCED_PREFIX`], which cannot clash with a local `label-…` id.

use rusqlite::{OptionalExtension, params};

use super::{Archive, Result};
use crate::model::Label;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS local_labels (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    color TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS local_chat_labels (
    chat TEXT NOT NULL,
    label TEXT NOT NULL,
    PRIMARY KEY (chat, label)
);
CREATE INDEX IF NOT EXISTS local_chat_labels_by_label ON local_chat_labels (label);
CREATE TABLE IF NOT EXISTS synced_labels (
    wire_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    color INTEGER,
    order_index INTEGER,
    first_seen INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS synced_chat_labels (
    chat TEXT NOT NULL,
    label TEXT NOT NULL,
    wire_chat TEXT NOT NULL,
    PRIMARY KEY (chat, label)
);
CREATE INDEX IF NOT EXISTS synced_chat_labels_by_label ON synced_chat_labels (label);
";

/// Most local labels kept, so the chip row and the chat menu stay short.
pub const LABEL_LIMIT: usize = 20;
/// Most phone labels Zeus creates. WhatsApp Business caps an account at 20
/// labels; lists made on the phone past that are still shown, never dropped.
pub const SYNCED_LABEL_LIMIT: usize = 20;
/// Longest label name kept, in characters.
pub const NAME_LIMIT: usize = 32;
/// Longest name kept from the phone, which allows more than Zeus's field.
const PHONE_NAME_LIMIT: usize = 100;
/// Colour used when the given one is not a hex colour.
pub const DEFAULT_COLOR: &str = "#3b82f6";
/// Shown when the phone did not take a label change made here. Also the
/// catalog key the interface translates.
pub const PHONE_LABELS_NOT_WRITTEN: &str =
    "Your phone didn't take the label change. Zeus shows what your phone has.";
/// Shown when a phone label is changed while signed out or offline.
pub const PHONE_LABELS_OFFLINE: &str =
    "Connect to WhatsApp to change labels that sync with your phone.";
/// What a phone label's id starts with, before its wire id.
pub const SYNCED_PREFIX: &str = "wa:";

/// WhatsApp's label palette, by wire index. The phone stores an index, not a
/// colour, and each app paints it its own way; these are the Business app's
/// colours. Indices past the end wrap round.
const PHONE_COLORS: [&str; 20] = [
    "#ff9485", "#64c4ff", "#ffd429", "#dfaef0", "#99b6c1", "#55ccb3", "#ff9dff", "#d3a91d",
    "#6d7cce", "#d7e752", "#00d0e2", "#ffc5c7", "#93ceac", "#f74848", "#00a0f2", "#83e422",
    "#ffaf04", "#b5ebff", "#9ba6ff", "#9368cf",
];

/// A phone label as the worker files it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneLabel {
    /// The id WhatsApp keys the list by, usually a small decimal number.
    pub wire_id: String,
    pub name: String,
    /// Palette index; see [`phone_color_hex`].
    pub color: Option<i32>,
    pub order_index: Option<i32>,
}

/// One chat's phone labels after an edit here: what to tell the phone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneLabelChanges {
    /// Wire ids now on the chat that were not before.
    pub added: Vec<String>,
    /// Wire ids taken off, each with the chat id the phone filed it under.
    pub removed: Vec<(String, String)>,
}

impl PhoneLabelChanges {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

/// A phone label's wire id, when `id` names one.
pub fn synced_wire_id(id: &str) -> Option<&str> {
    id.strip_prefix(SYNCED_PREFIX)
        .filter(|wire| !wire.is_empty())
}

/// The colour a phone palette index paints. No index paints the first one.
pub fn phone_color_hex(index: Option<i32>) -> String {
    let at = index.unwrap_or(0).rem_euclid(PHONE_COLORS.len() as i32) as usize;
    PHONE_COLORS[at].to_owned()
}

/// The palette index nearest to a `#rrggbb` colour, so a swatch picked here
/// lands on the phone as the closest colour it can show.
pub fn phone_color_index(hex: &str) -> i32 {
    let rgb = |hex: &str| {
        let digits = clean_color(hex);
        let channel = |at: usize| i32::from_str_radix(&digits[at..at + 2], 16).unwrap_or(0);
        (channel(1), channel(3), channel(5))
    };
    let (red, green, blue) = rgb(hex);
    PHONE_COLORS
        .iter()
        .enumerate()
        .min_by_key(|(_, candidate)| {
            let (r, g, b) = rgb(candidate);
            (r - red).pow(2) + (g - green).pow(2) + (b - blue).pow(2)
        })
        .map_or(0, |(index, _)| index as i32)
}

impl Archive {
    /// Local labels in the order they were made, then the phone's in the
    /// phone's order.
    pub fn labels(&self) -> Result<Vec<Label>> {
        let mut labels = self.local_labels()?;
        labels.extend(self.phone_labels()?);
        Ok(labels)
    }

    fn local_labels(&self) -> Result<Vec<Label>> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, color, created_at FROM local_labels ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Label {
                id: row.get(0)?,
                name: row.get(1)?,
                color_hex: row.get(2)?,
                created_at: row.get(3)?,
                synced: false,
            })
        })?;
        rows.collect()
    }

    fn phone_labels(&self) -> Result<Vec<Label>> {
        let mut statement = self.connection.prepare(
            "SELECT wire_id, name, color, first_seen FROM synced_labels
             ORDER BY order_index IS NULL, order_index ASC,
                 CAST(wire_id AS INTEGER) ASC, wire_id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Label {
                id: format!("{SYNCED_PREFIX}{}", row.get::<_, String>(0)?),
                name: row.get(1)?,
                color_hex: phone_color_hex(row.get(2)?),
                created_at: row.get(3)?,
                synced: true,
            })
        })?;
        rows.collect()
    }

    /// The phone label filed under a wire id.
    pub fn phone_label(&self, wire_id: &str) -> Result<Option<PhoneLabel>> {
        self.connection
            .query_row(
                "SELECT wire_id, name, color, order_index FROM synced_labels WHERE wire_id = ?1",
                params![wire_id],
                |row| {
                    Ok(PhoneLabel {
                        wire_id: row.get(0)?,
                        name: row.get(1)?,
                        color: row.get(2)?,
                        order_index: row.get(3)?,
                    })
                },
            )
            .optional()
    }

    /// How many phone labels are filed.
    pub fn phone_label_count(&self) -> Result<usize> {
        let count: i64 =
            self.connection
                .query_row("SELECT COUNT(*) FROM synced_labels", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    /// Creates a local label, unless the ceiling is reached or the name is
    /// taken.
    ///
    /// `created_at` is passed in so the caller owns the clock, and the id is
    /// derived from it, which keeps labels stable across restarts without a
    /// generated id in the archive.
    pub fn create_label(
        &self,
        name: &str,
        color_hex: &str,
        created_at: i64,
    ) -> Result<Option<Label>> {
        let name = clean_name(name);
        if name.is_empty() || self.local_labels()?.len() >= LABEL_LIMIT {
            return Ok(None);
        }
        let taken: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM local_labels WHERE lower(name) = lower(?1)",
            params![name],
            |row| row.get(0),
        )?;
        if taken > 0 {
            return Ok(None);
        }
        let label = Label {
            id: self.label_id(created_at)?,
            name,
            color_hex: clean_color(color_hex),
            created_at,
            synced: false,
        };
        self.connection.execute(
            "INSERT INTO local_labels (id, name, color, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![label.id, label.name, label.color_hex, label.created_at],
        )?;
        Ok(Some(label))
    }

    /// Renames and recolours a label. Returns false when the name is taken
    /// or the label is gone.
    ///
    /// A phone label takes the palette colour nearest to the one given; the
    /// worker writes the change to the phone as well.
    pub fn update_label(&self, id: &str, name: &str, color_hex: &str) -> Result<bool> {
        let name = clean_name(name);
        if name.is_empty() {
            return Ok(false);
        }
        if let Some(wire_id) = synced_wire_id(id) {
            let taken: i64 = self.connection.query_row(
                "SELECT COUNT(*) FROM synced_labels WHERE lower(name) = lower(?1) AND wire_id <> ?2",
                params![name, wire_id],
                |row| row.get(0),
            )?;
            if taken > 0 {
                return Ok(false);
            }
            let changed = self.connection.execute(
                "UPDATE synced_labels SET name = ?2, color = ?3 WHERE wire_id = ?1",
                params![wire_id, name, phone_color_index(color_hex)],
            )?;
            return Ok(changed > 0);
        }
        let taken: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM local_labels WHERE lower(name) = lower(?1) AND id <> ?2",
            params![name, id],
            |row| row.get(0),
        )?;
        if taken > 0 {
            return Ok(false);
        }
        let changed = self.connection.execute(
            "UPDATE local_labels SET name = ?2, color = ?3 WHERE id = ?1",
            params![id, name, clean_color(color_hex)],
        )?;
        Ok(changed > 0)
    }

    /// Deletes a label and takes it off every chat that wore it.
    pub fn delete_label(&self, id: &str) -> Result<bool> {
        if let Some(wire_id) = synced_wire_id(id) {
            let existed = self.phone_label(wire_id)?.is_some();
            self.remove_phone_label(wire_id)?;
            return Ok(existed);
        }
        let transaction = super::Batch::begin(&self.connection)?;
        transaction.execute(
            "DELETE FROM local_chat_labels WHERE label = ?1",
            params![id],
        )?;
        let changed = transaction.execute("DELETE FROM local_labels WHERE id = ?1", params![id])?;
        transaction.commit()?;
        Ok(changed > 0)
    }

    /// Replaces the labels of one chat; a shorter list unassigns the rest.
    ///
    /// Ids of labels that no longer exist are skipped, so a menu drawn just
    /// before a delete cannot bring a label back onto a chat. Returns what
    /// changed among the phone labels, which the worker tells the phone.
    pub fn set_chat_labels(&self, chat: &str, labels: &[String]) -> Result<PhoneLabelChanges> {
        let before = self.phone_memberships(chat)?;
        let wanted: Vec<&str> = labels.iter().filter_map(|id| synced_wire_id(id)).collect();
        let transaction = super::Batch::begin(&self.connection)?;
        transaction.execute(
            "DELETE FROM local_chat_labels WHERE chat = ?1",
            params![chat],
        )?;
        for label in labels.iter().filter(|id| synced_wire_id(id).is_none()) {
            transaction.execute(
                "INSERT OR IGNORE INTO local_chat_labels (chat, label)
                 SELECT ?1, id FROM local_labels WHERE id = ?2",
                params![chat, label],
            )?;
        }
        let mut changes = PhoneLabelChanges::default();
        for (wire_id, wire_chat) in &before {
            if !wanted.contains(&wire_id.as_str()) {
                transaction.execute(
                    "DELETE FROM synced_chat_labels WHERE chat = ?1 AND label = ?2",
                    params![chat, wire_id],
                )?;
                changes.removed.push((wire_id.clone(), wire_chat.clone()));
            }
        }
        for wire_id in wanted {
            if before.iter().any(|(worn, _)| worn == wire_id) {
                continue;
            }
            let added = transaction.execute(
                "INSERT OR IGNORE INTO synced_chat_labels (chat, label, wire_chat)
                 SELECT ?1, wire_id, ?1 FROM synced_labels WHERE wire_id = ?2",
                params![chat, wire_id],
            )?;
            if added > 0 {
                changes.added.push(wire_id.to_owned());
            }
        }
        transaction.commit()?;
        Ok(changes)
    }

    /// The label ids a chat wears: local ones in creation order, then the
    /// phone's in the phone's order.
    pub fn chat_labels(&self, chat: &str) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare(
            "SELECT local_chat_labels.label FROM local_chat_labels
             JOIN local_labels ON local_labels.id = local_chat_labels.label
             WHERE local_chat_labels.chat = ?1
             ORDER BY local_labels.created_at ASC, local_labels.rowid ASC",
        )?;
        let mut labels: Vec<String> = statement
            .query_map(params![chat], |row| row.get::<_, String>(0))?
            .collect::<Result<_>>()?;
        let mut statement = self.connection.prepare(
            "SELECT synced_chat_labels.label FROM synced_chat_labels
             JOIN synced_labels ON synced_labels.wire_id = synced_chat_labels.label
             WHERE synced_chat_labels.chat = ?1
             ORDER BY synced_labels.order_index IS NULL, synced_labels.order_index ASC,
                 CAST(synced_labels.wire_id AS INTEGER) ASC, synced_labels.wire_id ASC",
        )?;
        let phone = statement.query_map(params![chat], |row| {
            Ok(format!("{SYNCED_PREFIX}{}", row.get::<_, String>(0)?))
        })?;
        for label in phone {
            labels.push(label?);
        }
        Ok(labels)
    }

    /// The phone labels a chat wears, each with the chat id the phone used.
    ///
    /// A membership whose label has not arrived yet is left out: nobody here
    /// has seen it, so an edit here must not take it off on the phone.
    fn phone_memberships(&self, chat: &str) -> Result<Vec<(String, String)>> {
        let mut statement = self.connection.prepare(
            "SELECT synced_chat_labels.label, synced_chat_labels.wire_chat FROM synced_chat_labels
             JOIN synced_labels ON synced_labels.wire_id = synced_chat_labels.label
             WHERE synced_chat_labels.chat = ?1 ORDER BY synced_chat_labels.rowid",
        )?;
        let rows = statement.query_map(params![chat], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// The chats wearing a phone label, each with the chat id the phone used.
    pub fn phone_label_memberships(&self, wire_id: &str) -> Result<Vec<(String, String)>> {
        let mut statement = self.connection.prepare(
            "SELECT chat, wire_chat FROM synced_chat_labels WHERE label = ?1 ORDER BY chat",
        )?;
        let rows = statement.query_map(params![wire_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// The chats wearing a phone label.
    pub fn phone_label_chats(&self, wire_id: &str) -> Result<Vec<String>> {
        let mut statement = self
            .connection
            .prepare("SELECT chat FROM synced_chat_labels WHERE label = ?1 ORDER BY chat")?;
        let rows = statement.query_map(params![wire_id], |row| row.get(0))?;
        rows.collect()
    }

    /// Files a list definition from the phone, or updates the one filed.
    /// A nameless definition is ignored, as WhatsApp never shows one.
    pub fn upsert_phone_label(&self, label: &PhoneLabel, seen_at: i64) -> Result<bool> {
        let name: String = label.name.trim().chars().take(PHONE_NAME_LIMIT).collect();
        if label.wire_id.is_empty() || name.is_empty() {
            return Ok(false);
        }
        self.connection.execute(
            "INSERT INTO synced_labels (wire_id, name, color, order_index, first_seen)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(wire_id) DO UPDATE SET
                name = excluded.name, color = excluded.color, order_index = excluded.order_index",
            params![label.wire_id, name, label.color, label.order_index, seen_at],
        )?;
        Ok(true)
    }

    /// Drops a phone label and its chats. Returns the chats that wore it.
    pub fn remove_phone_label(&self, wire_id: &str) -> Result<Vec<String>> {
        let chats = self.phone_label_chats(wire_id)?;
        let transaction = super::Batch::begin(&self.connection)?;
        transaction.execute(
            "DELETE FROM synced_chat_labels WHERE label = ?1",
            params![wire_id],
        )?;
        transaction.execute(
            "DELETE FROM synced_labels WHERE wire_id = ?1",
            params![wire_id],
        )?;
        transaction.commit()?;
        Ok(chats)
    }

    /// Puts a phone label on a chat or takes it off, as the phone said.
    /// `wire_chat` is the chat id the phone wrote, kept for taking it off.
    /// Returns whether anything changed.
    pub fn set_phone_membership(
        &self,
        chat: &str,
        wire_id: &str,
        wire_chat: &str,
        labeled: bool,
    ) -> Result<bool> {
        let changed = if labeled {
            self.connection.execute(
                "INSERT INTO synced_chat_labels (chat, label, wire_chat) VALUES (?1, ?2, ?3)
                 ON CONFLICT(chat, label) DO UPDATE SET wire_chat = excluded.wire_chat
                 WHERE wire_chat <> excluded.wire_chat",
                params![chat, wire_id, wire_chat],
            )?
        } else {
            self.connection.execute(
                "DELETE FROM synced_chat_labels WHERE chat = ?1 AND label = ?2",
                params![chat, wire_id],
            )?
        };
        Ok(changed > 0)
    }

    /// Replaces every phone label and membership with a complete view from
    /// the phone. Local labels are not touched.
    ///
    /// `memberships` are `(chat, wire_id, wire_chat)`. Returns the chats
    /// whose phone labels changed, so their rows can be redrawn.
    pub fn replace_phone_labels(
        &self,
        labels: &[PhoneLabel],
        memberships: &[(String, String, String)],
        seen_at: i64,
    ) -> Result<Vec<String>> {
        let before = self.all_phone_memberships()?;
        let transaction = super::Batch::begin(&self.connection)?;
        let mut keep: Vec<&str> = Vec::with_capacity(labels.len());
        for label in labels {
            let name: String = label.name.trim().chars().take(PHONE_NAME_LIMIT).collect();
            if label.wire_id.is_empty() || name.is_empty() {
                continue;
            }
            keep.push(&label.wire_id);
            transaction.execute(
                "INSERT INTO synced_labels (wire_id, name, color, order_index, first_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(wire_id) DO UPDATE SET
                    name = excluded.name, color = excluded.color, order_index = excluded.order_index",
                params![label.wire_id, name, label.color, label.order_index, seen_at],
            )?;
        }
        let filed: Vec<String> = {
            let mut statement = transaction.prepare("SELECT wire_id FROM synced_labels")?;
            statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_>>()?
        };
        for wire_id in filed {
            if !keep.contains(&wire_id.as_str()) {
                transaction.execute(
                    "DELETE FROM synced_labels WHERE wire_id = ?1",
                    params![wire_id],
                )?;
            }
        }
        transaction.execute("DELETE FROM synced_chat_labels", [])?;
        for (chat, wire_id, wire_chat) in memberships {
            if keep.contains(&wire_id.as_str()) {
                transaction.execute(
                    "INSERT OR IGNORE INTO synced_chat_labels (chat, label, wire_chat)
                     VALUES (?1, ?2, ?3)",
                    params![chat, wire_id, wire_chat],
                )?;
            }
        }
        transaction.commit()?;
        let after = self.all_phone_memberships()?;
        let mut changed: Vec<String> = before
            .symmetric_difference(&after)
            .map(|(chat, _)| chat.clone())
            .collect();
        changed.sort();
        changed.dedup();
        Ok(changed)
    }

    fn all_phone_memberships(&self) -> Result<std::collections::HashSet<(String, String)>> {
        let mut statement = self
            .connection
            .prepare("SELECT chat, label FROM synced_chat_labels")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// An id that is free, derived from the creation time.
    fn label_id(&self, created_at: i64) -> Result<String> {
        for suffix in 0..1000 {
            let id = if suffix == 0 {
                format!("label-{created_at}")
            } else {
                format!("label-{created_at}-{suffix}")
            };
            let taken: i64 = self.connection.query_row(
                "SELECT COUNT(*) FROM local_labels WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            if taken == 0 {
                return Ok(id);
            }
        }
        Ok(format!("label-{created_at}-{}", self.local_labels()?.len()))
    }
}

/// Trims a label name and caps its length.
fn clean_name(name: &str) -> String {
    name.trim().chars().take(NAME_LIMIT).collect()
}

/// Normalises `#rgb`, `#rrggbb`, `rgb` and `rrggbb` to `#rrggbb`.
///
/// Anything else falls back to [`DEFAULT_COLOR`], so a stray paste cannot make
/// a label invisible.
pub fn clean_color(color: &str) -> String {
    let raw = color.trim().trim_start_matches('#');
    let expanded = match raw.len() {
        3 => raw.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => raw.to_owned(),
        _ => return DEFAULT_COLOR.to_owned(),
    };
    if !expanded.chars().all(|c| c.is_ascii_hexdigit()) {
        return DEFAULT_COLOR.to_owned();
    }
    format!("#{}", expanded.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive() -> Archive {
        Archive::in_memory().expect("opens")
    }

    #[test]
    fn labels_are_created_in_order_and_names_are_unique() {
        let archive = archive();
        let first = archive
            .create_label("Novos Clientes", "#FF8800", 10)
            .expect("create")
            .expect("created");
        assert_eq!(first.name, "Novos Clientes");
        assert_eq!(first.color_hex, "#ff8800", "colours normalise");
        assert_eq!(first.created_at, 10);
        let second = archive
            .create_label("Pagamento Pendente", "3b82f6", 20)
            .expect("create")
            .expect("created");
        assert_eq!(second.color_hex, "#3b82f6", "a bare hex is accepted");
        assert!(
            archive
                .create_label("novos clientes", "#000000", 30)
                .expect("create")
                .is_none(),
            "names are unique regardless of case"
        );
        assert!(
            archive
                .create_label("   ", "#000000", 40)
                .expect("create")
                .is_none()
        );
        assert_eq!(
            archive.labels().expect("labels").len(),
            2,
            "only the two good ones are stored"
        );
    }

    #[test]
    fn the_ceiling_is_twenty_labels() {
        let archive = archive();
        for index in 0..LABEL_LIMIT {
            assert!(
                archive
                    .create_label(&format!("Label {index}"), "#101010", index as i64)
                    .expect("create")
                    .is_some(),
                "label {index} fits"
            );
        }
        assert!(
            archive
                .create_label("One too many", "#101010", 99)
                .expect("create")
                .is_none(),
            "the twenty-first label is refused"
        );
        assert_eq!(archive.labels().expect("labels").len(), LABEL_LIMIT);
    }

    #[test]
    fn a_chat_can_wear_several_labels_and_deleting_one_takes_it_off() {
        let archive = archive();
        archive
            .ensure_chat("1@s.whatsapp.net", "Ana")
            .expect("chat");
        archive
            .ensure_chat("2@s.whatsapp.net", "Bia")
            .expect("chat");
        let work = archive
            .create_label("Trabalho", "#111111", 1)
            .expect("create")
            .expect("created");
        let money = archive
            .create_label("Dinheiro", "#222222", 2)
            .expect("create")
            .expect("created");
        archive
            .set_chat_labels("1@s.whatsapp.net", &[work.id.clone(), money.id.clone()])
            .expect("assign");
        archive
            .set_chat_labels("2@s.whatsapp.net", std::slice::from_ref(&money.id))
            .expect("assign");
        assert_eq!(
            archive.chat_labels("1@s.whatsapp.net").expect("labels"),
            vec![work.id.clone(), money.id.clone()]
        );
        assert_eq!(
            archive.chat_labels("2@s.whatsapp.net").expect("labels"),
            vec![money.id.clone()],
            "the money label is on both chats"
        );

        // Unassigning is assigning a shorter list.
        archive
            .set_chat_labels("1@s.whatsapp.net", std::slice::from_ref(&work.id))
            .expect("assign");
        assert_eq!(
            archive.chat_labels("1@s.whatsapp.net").expect("labels"),
            vec![work.id.clone()]
        );
        assert!(archive.delete_label(&money.id).expect("delete"));
        assert!(
            archive
                .chat_labels("2@s.whatsapp.net")
                .expect("labels")
                .is_empty(),
            "deleting a label takes it off every chat"
        );
        assert_eq!(archive.labels().expect("labels").len(), 1);
    }

    #[test]
    fn labels_made_in_the_same_second_keep_their_order() {
        let archive = archive();
        for name in ["Zeta", "Alpha", "Mid"] {
            archive
                .create_label(name, "#111111", 7)
                .expect("create")
                .expect("created");
        }
        let names: Vec<String> = archive
            .labels()
            .expect("labels")
            .into_iter()
            .map(|label| label.name)
            .collect();
        assert_eq!(names, ["Zeta", "Alpha", "Mid"]);
    }

    #[test]
    fn a_deleted_label_cannot_be_put_back_on_a_chat() {
        let archive = archive();
        archive
            .ensure_chat("1@s.whatsapp.net", "Ana")
            .expect("chat");
        archive
            .set_chat_labels("1@s.whatsapp.net", &["label-gone".to_owned()])
            .expect("assign");
        let stored: i64 = archive
            .connection
            .query_row("SELECT COUNT(*) FROM local_chat_labels", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(stored, 0);
    }

    fn phone(wire_id: &str, name: &str) -> PhoneLabel {
        PhoneLabel {
            wire_id: wire_id.to_owned(),
            name: name.to_owned(),
            color: Some(1),
            order_index: None,
        }
    }

    #[test]
    fn phone_labels_sit_beside_local_ones_without_touching_them() {
        let archive = archive();
        archive
            .ensure_chat("1@s.whatsapp.net", "Ana")
            .expect("chat");
        let local = archive
            .create_label("Mine", "#111111", 1)
            .expect("create")
            .expect("created");
        archive
            .set_chat_labels("1@s.whatsapp.net", std::slice::from_ref(&local.id))
            .expect("assign");
        assert!(
            archive
                .upsert_phone_label(&phone("7", "Clients"), 5)
                .expect("upsert")
        );
        assert!(
            archive
                .set_phone_membership("1@s.whatsapp.net", "7", "1@s.whatsapp.net", true)
                .expect("membership")
        );

        let labels = archive.labels().expect("labels");
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].id, local.id, "local labels come first");
        assert!(!labels[0].synced);
        assert_eq!(labels[1].id, "wa:7");
        assert_eq!(labels[1].name, "Clients");
        assert_eq!(labels[1].color_hex, phone_color_hex(Some(1)));
        assert!(labels[1].synced);
        assert_eq!(
            archive.chat_labels("1@s.whatsapp.net").expect("labels"),
            vec![local.id.clone(), "wa:7".to_owned()]
        );

        // A complete view from the phone that lacks the label drops it, and
        // only it: the local label and its chat stay.
        let changed = archive.replace_phone_labels(&[], &[], 9).expect("replace");
        assert_eq!(changed, vec!["1@s.whatsapp.net".to_owned()]);
        assert_eq!(archive.labels().expect("labels"), vec![local.clone()]);
        assert_eq!(
            archive.chat_labels("1@s.whatsapp.net").expect("labels"),
            vec![local.id.clone()]
        );
    }

    #[test]
    fn the_local_ceiling_does_not_count_phone_labels() {
        let archive = archive();
        for index in 0..30 {
            archive
                .upsert_phone_label(&phone(&index.to_string(), &format!("List {index}")), 1)
                .expect("upsert");
        }
        assert!(
            archive
                .create_label("Still fits", "#101010", 2)
                .expect("create")
                .is_some(),
            "phone lists past twenty are kept and do not crowd out local labels"
        );
        assert_eq!(archive.phone_label_count().expect("count"), 30);
    }

    #[test]
    fn editing_a_chats_labels_reports_the_phone_changes() {
        let archive = archive();
        let chat = "1@s.whatsapp.net";
        archive.ensure_chat(chat, "Ana").expect("chat");
        archive
            .upsert_phone_label(&phone("1", "Work"), 1)
            .expect("upsert");
        archive
            .upsert_phone_label(&phone("2", "Family"), 1)
            .expect("upsert");
        // The phone filed this chat under its privacy id.
        archive
            .set_phone_membership(chat, "1", "99@lid", true)
            .expect("membership");

        let changes = archive
            .set_chat_labels(chat, &["wa:2".to_owned()])
            .expect("assign");
        assert_eq!(changes.added, vec!["2".to_owned()]);
        assert_eq!(
            changes.removed,
            vec![("1".to_owned(), "99@lid".to_owned())],
            "taking a label off names the chat the way the phone does"
        );
        assert_eq!(
            archive.chat_labels(chat).expect("labels"),
            vec!["wa:2".to_owned()]
        );

        // The same list again changes nothing on the phone.
        assert!(
            archive
                .set_chat_labels(chat, &["wa:2".to_owned()])
                .expect("assign")
                .is_empty()
        );
        // A phone label that is gone cannot be put on.
        assert!(
            archive
                .set_chat_labels(chat, &["wa:2".to_owned(), "wa:404".to_owned()])
                .expect("assign")
                .is_empty()
        );
    }

    #[test]
    fn a_membership_before_its_label_waits_and_is_not_taken_off() {
        let archive = archive();
        let chat = "1@s.whatsapp.net";
        archive.ensure_chat(chat, "Ana").expect("chat");
        archive
            .set_phone_membership(chat, "5", chat, true)
            .expect("membership");
        assert!(
            archive.chat_labels(chat).expect("labels").is_empty(),
            "hidden until the label arrives"
        );
        assert!(
            archive
                .set_chat_labels(chat, &[])
                .expect("assign")
                .is_empty(),
            "an unseen label is never removed on the phone"
        );
        archive
            .upsert_phone_label(&phone("5", "Late"), 1)
            .expect("upsert");
        assert_eq!(
            archive.chat_labels(chat).expect("labels"),
            vec!["wa:5".to_owned()]
        );
    }

    #[test]
    fn renaming_and_deleting_a_phone_label() {
        let archive = archive();
        let chat = "1@s.whatsapp.net";
        archive.ensure_chat(chat, "Ana").expect("chat");
        archive
            .upsert_phone_label(&phone("3", "Old"), 1)
            .expect("upsert");
        archive
            .upsert_phone_label(&phone("4", "Taken"), 1)
            .expect("upsert");
        archive
            .set_phone_membership(chat, "3", chat, true)
            .expect("membership");
        assert!(
            !archive
                .update_label("wa:3", "taken", "#000000")
                .expect("update"),
            "phone names are unique too"
        );
        assert!(
            archive
                .update_label("wa:3", "New", "#f74848")
                .expect("update")
        );
        let label = archive.phone_label("3").expect("read").expect("filed");
        assert_eq!(label.name, "New");
        assert_eq!(label.color, Some(13), "the nearest palette colour");
        assert!(archive.delete_label("wa:3").expect("delete"));
        assert!(archive.chat_labels(chat).expect("labels").is_empty());
        assert!(archive.phone_label("3").expect("read").is_none());
        assert!(!archive.delete_label("wa:3").expect("delete"));
    }

    #[test]
    fn phone_labels_follow_the_phones_order() {
        let archive = archive();
        let mut first = phone("10", "Ten");
        first.order_index = Some(2);
        let mut second = phone("2", "Two");
        second.order_index = Some(1);
        archive.upsert_phone_label(&first, 1).expect("upsert");
        archive.upsert_phone_label(&second, 1).expect("upsert");
        archive
            .upsert_phone_label(&phone("9", "Nine"), 1)
            .expect("upsert");
        archive
            .upsert_phone_label(&phone("11", "Eleven"), 1)
            .expect("upsert");
        let names: Vec<String> = archive
            .labels()
            .expect("labels")
            .into_iter()
            .map(|label| label.name)
            .collect();
        assert_eq!(names, ["Two", "Ten", "Nine", "Eleven"]);
        assert!(
            !archive
                .upsert_phone_label(&phone("12", "  "), 1)
                .expect("upsert"),
            "a nameless list is not filed"
        );
    }

    #[test]
    fn phone_colours_round_trip_and_wrap() {
        for index in 0..PHONE_COLORS.len() as i32 {
            assert_eq!(phone_color_index(&phone_color_hex(Some(index))), index);
        }
        assert_eq!(phone_color_hex(Some(20)), phone_color_hex(Some(0)));
        assert_eq!(phone_color_hex(Some(-1)), phone_color_hex(Some(19)));
        assert_eq!(phone_color_hex(None), PHONE_COLORS[0]);
        assert_eq!(synced_wire_id("wa:12"), Some("12"));
        assert_eq!(synced_wire_id("wa:"), None);
        assert_eq!(synced_wire_id("label-1"), None);
    }

    #[test]
    fn colours_fall_back_to_the_default() {
        assert_eq!(clean_color("#abc"), "#aabbcc");
        assert_eq!(clean_color("AABBCC"), "#aabbcc");
        assert_eq!(clean_color(""), DEFAULT_COLOR);
        assert_eq!(clean_color("not a colour"), DEFAULT_COLOR);
        assert_eq!(clean_color("#12345"), DEFAULT_COLOR);
    }
}

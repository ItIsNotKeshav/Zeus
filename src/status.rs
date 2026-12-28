//! WhatsApp Status (24-hour stories): pure data types, presets, grouping, and
//! compose/viewer state.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// How long a WhatsApp status post stays visible (24 hours).
pub const STATUS_TTL_SECS: i64 = 24 * 60 * 60;

/// The special JID WhatsApp uses for status broadcasts.
pub const STATUS_BROADCAST_JID: &str = "status@broadcast";

/// Seconds an auto-advancing text or image status stays on screen.
pub const IMAGE_STATUS_SECS: f32 = 5.0;

/// Authentic WhatsApp status background colors as `0xAARRGGBB`.
pub const TEXT_BACKGROUNDS: &[u32] = &[
    0xFF1E6E4F, // deep teal green
    0xFF1F618D, // ocean blue
    0xFF3B5998, // slate blue
    0xFF6C3483, // plum
    0xFFB03A2E, // terracotta
    0xFF943126, // rose burgundy
    0xFFB9770E, // warm amber
    0xFF2C3E50, // charcoal
];

/// Converts a `0xAARRGGBB` color integer into an `egui::Color32`.
pub fn color_from_argb(argb: u32) -> egui::Color32 {
    let a = ((argb >> 24) & 0xFF) as u8;
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    let a = if a == 0 { 0xFF } else { a };
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Fonts supported by WhatsApp text status updates (`ExtendedTextMessage.FontType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusFont {
    #[default]
    System,
    SystemText,
    Script,
    Bold,
    MorningBreeze,
    Calistoga,
    Exo2,
    CourierPrime,
}

impl StatusFont {
    pub const ALL: [StatusFont; 8] = [
        Self::System,
        Self::SystemText,
        Self::Script,
        Self::Bold,
        Self::MorningBreeze,
        Self::Calistoga,
        Self::Exo2,
        Self::CourierPrime,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Sans",
            Self::SystemText => "Text",
            Self::Script => "Script",
            Self::Bold => "Bold",
            Self::MorningBreeze => "Breeze",
            Self::Calistoga => "Serif",
            Self::Exo2 => "Display",
            Self::CourierPrime => "Mono",
        }
    }

    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|font| *font == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    pub fn from_proto_i32(value: i32) -> Self {
        match value {
            1 => Self::SystemText,
            2 => Self::Script,
            6 => Self::Bold,
            7 => Self::MorningBreeze,
            8 => Self::Calistoga,
            9 => Self::Exo2,
            10 => Self::CourierPrime,
            _ => Self::System,
        }
    }

    pub fn to_proto_i32(self) -> i32 {
        match self {
            Self::System => 0,
            Self::SystemText => 1,
            Self::Script => 2,
            Self::Bold => 6,
            Self::MorningBreeze => 7,
            Self::Calistoga => 8,
            Self::Exo2 => 9,
            Self::CourierPrime => 10,
        }
    }

    pub fn font_id(self, size: f32) -> egui::FontId {
        match self {
            Self::Bold | Self::Exo2 => crate::theme::bold(size),
            Self::CourierPrime => egui::FontId::monospace(size),
            Self::Script | Self::Calistoga | Self::MorningBreeze => crate::theme::semibold(size),
            Self::System | Self::SystemText => crate::theme::medium(size),
        }
    }
}

/// What a single status post carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StatusKind {
    Text {
        text: String,
        background_argb: u32,
        #[serde(default)]
        font: StatusFont,
    },
    Image {
        #[serde(default)]
        caption: Option<String>,
        #[serde(default)]
        mime: Option<String>,
    },
    Video {
        #[serde(default)]
        caption: Option<String>,
        #[serde(default)]
        duration: Option<u32>,
        #[serde(default)]
        mime: Option<String>,
    },
    Unsupported,
}

impl StatusKind {
    /// Short preview text for the status list row.
    pub fn preview(&self) -> String {
        match self {
            Self::Text { text, .. } => {
                let first = text.lines().next().unwrap_or_default().trim();
                if first.is_empty() {
                    "Text status".to_owned()
                } else {
                    first.to_owned()
                }
            }
            Self::Image { caption, .. } => caption
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map_or_else(|| "Photo".to_owned(), str::to_owned),
            Self::Video { caption, .. } => caption
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map_or_else(|| "Video".to_owned(), str::to_owned),
            Self::Unsupported => "Status update".to_owned(),
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self, Self::Video { .. })
    }
}

/// One 24-hour status update stored in the encrypted archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusPost {
    pub id: String,
    pub author: String,
    pub author_name: Option<String>,
    pub from_me: bool,
    pub timestamp: i64,
    pub expires_at: i64,
    pub kind: StatusKind,
    pub media_path: Option<PathBuf>,
    pub thumbnail: Option<Vec<u8>>,
    pub viewed: bool,
}

impl StatusPost {
    pub fn is_expired(&self, now: i64) -> bool {
        self.expires_at <= now
    }

    pub fn is_unseen(&self) -> bool {
        !self.from_me && !self.viewed
    }
}

/// One author's grouped status updates, ordered oldest-first for stepping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusGroup {
    pub author: String,
    pub author_name: Option<String>,
    pub from_me: bool,
    pub posts: Vec<StatusPost>,
    pub newest: i64,
    pub unseen_count: usize,
}

impl StatusGroup {
    pub fn has_unseen(&self) -> bool {
        self.unseen_count > 0
    }
}

/// Groups non-expired status posts by author: own status first, then others
/// sorted newest-first. Posts inside each group run oldest-first.
pub fn group_statuses(posts: &[StatusPost], now: i64) -> Vec<StatusGroup> {
    use std::collections::HashMap;
    let mut by_author: HashMap<&str, StatusGroup> = HashMap::new();
    for post in posts {
        if post.is_expired(now) {
            continue;
        }
        let group = by_author
            .entry(post.author.as_str())
            .or_insert_with(|| StatusGroup {
                author: post.author.clone(),
                author_name: post.author_name.clone(),
                from_me: post.from_me,
                posts: Vec::new(),
                newest: post.timestamp,
                unseen_count: 0,
            });
        group.from_me |= post.from_me;
        if group.author_name.is_none() && post.author_name.is_some() {
            group.author_name = post.author_name.clone();
        }
        if post.timestamp > group.newest {
            group.newest = post.timestamp;
        }
        if post.is_unseen() {
            group.unseen_count += 1;
        }
        group.posts.push(post.clone());
    }
    let mut groups: Vec<StatusGroup> = by_author.into_values().collect();
    for group in &mut groups {
        group
            .posts
            .sort_by_key(|post| (post.timestamp, post.id.clone()));
    }
    groups.sort_by(|a, b| {
        b.from_me
            .cmp(&a.from_me)
            .then_with(|| b.newest.cmp(&a.newest))
            .then_with(|| a.author.cmp(&b.author))
    });
    groups
}

/// Counts how many other authors have at least one unseen, non-expired status.
pub fn unseen_author_count(posts: &[StatusPost], now: i64) -> usize {
    use std::collections::HashSet;
    let mut authors = HashSet::new();
    for post in posts {
        if !post.is_expired(now) && post.is_unseen() {
            authors.insert(post.author.as_str());
        }
    }
    authors.len()
}

/// Summary of the account's synced status privacy audience, never assuming
/// unknown or unsynced settings mean "all contacts".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StatusAudienceSummary {
    #[default]
    Unknown,
    Contacts,
    AllowList {
        count: usize,
    },
    DenyList {
        count: usize,
    },
    Unsupported {
        reason: String,
    },
}

impl StatusAudienceSummary {
    pub fn can_post(&self) -> bool {
        matches!(
            self,
            Self::Contacts | Self::AllowList { .. } | Self::DenyList { .. }
        )
    }

    pub fn label(&self) -> String {
        match self {
            Self::Unknown => "Waiting for privacy setting from phone".to_owned(),
            Self::Contacts => "Sharing with my contacts".to_owned(),
            Self::AllowList { count } => {
                if *count == 1 {
                    "Sharing with 1 selected contact".to_owned()
                } else {
                    format!("Sharing with {count} selected contacts")
                }
            }
            Self::DenyList { count } => {
                if *count == 1 {
                    "My contacts except 1".to_owned()
                } else {
                    format!("My contacts except {count}")
                }
            }
            Self::Unsupported { reason } => reason.clone(),
        }
    }
}

/// Active mode in the status composer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusComposeMode {
    #[default]
    Text,
    Image,
}

/// In-memory draft for creating a new text or image status.
#[derive(Clone, Debug, Default)]
pub struct StatusComposeDraft {
    pub mode: StatusComposeMode,
    pub text: String,
    pub background_index: usize,
    pub font: StatusFont,
    pub image_path: Option<PathBuf>,
    pub caption: String,
    pub sending: bool,
    pub error: Option<String>,
}

impl StatusComposeDraft {
    pub fn new_text() -> Self {
        Self {
            mode: StatusComposeMode::Text,
            ..Default::default()
        }
    }

    pub fn new_image(path: PathBuf) -> Self {
        Self {
            mode: StatusComposeMode::Image,
            image_path: Some(path),
            ..Default::default()
        }
    }

    pub fn background_argb(&self) -> u32 {
        TEXT_BACKGROUNDS[self.background_index % TEXT_BACKGROUNDS.len()]
    }

    pub fn cycle_background(&mut self) {
        self.background_index = (self.background_index + 1) % TEXT_BACKGROUNDS.len();
    }

    pub fn cycle_font(&mut self) {
        self.font = self.font.next();
    }

    pub fn can_submit(&self) -> bool {
        if self.sending {
            return false;
        }
        match self.mode {
            StatusComposeMode::Text => !self.text.trim().is_empty(),
            StatusComposeMode::Image => self.image_path.is_some(),
        }
    }
}

/// State of the active story viewer.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusViewerState {
    pub author: String,
    pub index: usize,
    pub paused: bool,
    pub elapsed: f32,
}

impl StatusViewerState {
    pub fn open(author: String, index: usize) -> Self {
        Self {
            author,
            index,
            paused: false,
            elapsed: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_post(id: &str, author: &str, from_me: bool, ts: i64, viewed: bool) -> StatusPost {
        StatusPost {
            id: id.to_owned(),
            author: author.to_owned(),
            author_name: None,
            from_me,
            timestamp: ts,
            expires_at: ts + STATUS_TTL_SECS,
            kind: StatusKind::Text {
                text: id.to_owned(),
                background_argb: TEXT_BACKGROUNDS[0],
                font: StatusFont::System,
            },
            media_path: None,
            thumbnail: None,
            viewed,
        }
    }

    #[test]
    fn groups_put_own_status_first_and_drop_expired() {
        let now = 10_000 + STATUS_TTL_SECS;
        let posts = vec![
            text_post("expired", "a@s.whatsapp.net", false, 5_000, false),
            text_post("a-2", "a@s.whatsapp.net", false, 10_200, false),
            text_post("a-1", "a@s.whatsapp.net", false, 10_100, true),
            text_post("me-1", "me@s.whatsapp.net", true, 10_050, true),
            text_post("b-1", "b@s.whatsapp.net", false, 10_300, false),
        ];
        let groups = group_statuses(&posts, now);
        assert_eq!(groups.len(), 3);
        assert!(groups[0].from_me);
        assert_eq!(groups[1].author, "b@s.whatsapp.net");
        assert_eq!(groups[2].author, "a@s.whatsapp.net");
        assert_eq!(
            groups[2].posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["a-1", "a-2"]
        );
        assert_eq!(groups[2].unseen_count, 1);
        assert_eq!(unseen_author_count(&posts, now), 2);
    }

    #[test]
    fn unknown_and_unsupported_audiences_cannot_post() {
        assert!(!StatusAudienceSummary::Unknown.can_post());
        assert!(
            !StatusAudienceSummary::Unsupported {
                reason: "custom".into()
            }
            .can_post()
        );
        assert!(StatusAudienceSummary::Contacts.can_post());
        assert!(StatusAudienceSummary::AllowList { count: 2 }.can_post());
        assert!(StatusAudienceSummary::DenyList { count: 1 }.can_post());
    }

    #[test]
    fn font_proto_round_trip() {
        for font in StatusFont::ALL {
            assert_eq!(StatusFont::from_proto_i32(font.to_proto_i32()), font);
        }
        assert_eq!(StatusFont::from_proto_i32(999), StatusFont::System);
    }
}

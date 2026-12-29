//! User preferences stored in JSON.

use std::collections::HashSet;
use std::path::Path;

use crate::chat_themes::{Accent, ChatTheme, Mode};
use serde::{Deserialize, Serialize};

/// Verifying the locked-chat code costs about 20 ms, paid once per distinct
/// typed string. ponytail: fixed cost, revisit if it lags the search field.
const CHAT_LOCK_ROUNDS: std::num::NonZeroU32 = std::num::NonZeroU32::new(200_000).unwrap();

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn unhex(value: &str) -> Option<Vec<u8>> {
    // Two bytes per pair: slicing a multi-byte letter in half would panic, and
    // the value comes from a file that can be edited or damaged.
    (value.is_ascii() && value.len().is_multiple_of(2))
        .then(|| {
            (0..value.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&value[at..at + 2], 16).ok())
                .collect()
        })
        .flatten()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    Dark,
    Light,
    #[default]
    System,
    /// macOS's greys, light or dark as the system is, with bubbles shaped as
    /// Messages draws them.
    Messages,
    /// Nothing OS inspired monochrome themes with translucent surfaces,
    /// offered as plain Dark and Light; `Dark` and `Light` above are
    /// WhatsApp's own colours. The names stay for saved settings.
    NothingDark,
    NothingLight,
    /// Dark with a coloured accent and own bubbles.
    Red,
    Blue,
    Green,
    Pink,
    Purple,
    Yellow,
}

impl ThemeChoice {
    /// The choices Settings offers, on every platform. Messages shows the
    /// desktop through its window where the platform can, and is opaque in
    /// its own colours elsewhere (see [`crate::backdrop`]).
    pub const ALL: &[ThemeChoice] = &[
        Self::System,
        Self::NothingLight,
        Self::NothingDark,
        Self::Red,
        Self::Blue,
        Self::Green,
        Self::Pink,
        Self::Purple,
        Self::Yellow,
        Self::Light,
        Self::Dark,
        Self::Messages,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "WhatsApp Dark",
            Self::Light => "WhatsApp Light",
            Self::System => "Follow system",
            Self::Messages => "Messages",
            Self::NothingDark => "Dark",
            Self::NothingLight => "Light",
            Self::Red => "Red",
            Self::Blue => "Blue",
            Self::Green => "Green",
            Self::Pink => "Pink",
            Self::Purple => "Purple",
            Self::Yellow => "Yellow",
        }
    }

    /// The accent of a colour theme, as RGB.
    pub fn accent(self) -> Option<[u8; 3]> {
        match self {
            Self::Red => Some([0xff, 0x45, 0x3a]),
            Self::Blue => Some([0x0a, 0x84, 0xff]),
            Self::Green => Some([0x30, 0xd1, 0x58]),
            Self::Pink => Some([0xff, 0x37, 0x8f]),
            Self::Purple => Some([0xbf, 0x5a, 0xf2]),
            Self::Yellow => Some([0xff, 0xd6, 0x0a]),
            _ => None,
        }
    }

    /// Whether the window shows the desktop through it where it can.
    pub fn vibrant(self) -> bool {
        matches!(
            self,
            Self::Messages | Self::NothingDark | Self::NothingLight
        ) || self.accent().is_some()
    }
}

/// The typeface the interface is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontChoice {
    /// The platform's own interface font.
    System,
    /// The bundled Inter, the same on every machine.
    Inter,
    /// Geist, the bundled typeface from Vercel.
    Geist,
    /// Bundled Google Sans Flex, used by the Nothing inspired appearance.
    #[default]
    GoogleSansFlex,
    /// Figtree, a friendly geometric sans.
    Figtree,
    /// Plus Jakarta Sans, a soft modern sans.
    PlusJakartaSans,
    /// Manrope, a clean semi-condensed sans.
    Manrope,
    /// DM Sans, a low contrast geometric sans.
    DmSans,
}

impl FontChoice {
    pub const ALL: [FontChoice; 8] = [
        Self::System,
        Self::Inter,
        Self::Geist,
        Self::GoogleSansFlex,
        Self::Figtree,
        Self::PlusJakartaSans,
        Self::Manrope,
        Self::DmSans,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Inter => "Inter",
            Self::Geist => "Geist",
            Self::GoogleSansFlex => "Google Sans Flex",
            Self::Figtree => "Figtree",
            Self::PlusJakartaSans => "Plus Jakarta Sans",
            Self::Manrope => "Manrope",
            Self::DmSans => "DM Sans",
        }
    }
}

/// How fast the chat's motion runs: its springs and timed animations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionSpeed {
    /// The speeds the motion was tuned at.
    #[default]
    Default,
    /// Every spring and timed animation takes 70% of its tuned time.
    Fast,
}

impl MotionSpeed {
    pub const ALL: [Self; 2] = [Self::Default, Self::Fast];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Fast => "Fast",
        }
    }

    /// The share of its tuned time each animation takes.
    pub fn factor(self) -> f64 {
        match self {
            Self::Default => 1.0,
            Self::Fast => 0.7,
        }
    }
}

/// The extra character that opens the mention list in a group's composer.
/// `@` always works; another choice is for keyboards where `@` takes a
/// modifier. The picked person is written as `@Name` either way, which is
/// what WhatsApp needs on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MentionTrigger {
    /// Only `@`.
    #[default]
    At,
    Slash,
    Plus,
    Hash,
    Ampersand,
}

impl MentionTrigger {
    pub const ALL: [Self; 5] = [
        Self::At,
        Self::Slash,
        Self::Plus,
        Self::Hash,
        Self::Ampersand,
    ];

    /// The character typed to start a mention, besides `@`.
    pub fn character(self) -> char {
        match self {
            Self::At => '@',
            Self::Slash => '/',
            Self::Plus => '+',
            Self::Hash => '#',
            Self::Ampersand => '&',
        }
    }

    /// Whether `typed` starts a mention under this choice.
    pub fn starts_mention(self, typed: char) -> bool {
        typed == '@' || typed == self.character()
    }
}

/// The doodle pattern drawn over the wallpaper colour. Each is a tile of
/// Lucide icons (ISC), see `assets/doodles` and `scripts/generate-doodles.py`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoodleStyle {
    /// The everyday icons the wallpaper has always had.
    #[default]
    #[serde(alias = "halloween")]
    Classic,
    Nature,
    Space,
    Food,
    Travel,
    Play,
    /// What the classic ones become while the festive look is on
    /// (`crate::festive`); never chosen or saved.
    #[serde(skip)]
    Festive,
}

impl DoodleStyle {
    pub const ALL: [Self; 6] = [
        Self::Classic,
        Self::Nature,
        Self::Space,
        Self::Food,
        Self::Travel,
        Self::Play,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Nature => "Nature",
            Self::Space => "Space",
            Self::Food => "Food",
            Self::Travel => "Travel",
            Self::Play => "Play",
            Self::Festive => "Festive",
        }
    }
}

/// The colour the doodles are drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoodleColor {
    /// Near-black or white, whichever stands out from the wallpaper colour.
    #[default]
    Gray,
    /// The accent colour.
    Accent,
    /// A colour of the reader's own from the doodle map.
    Custom,
}

impl DoodleColor {
    pub const ALL: [Self; 3] = [Self::Gray, Self::Accent, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gray => "Gray",
            Self::Accent => "Accent",
            Self::Custom => "Custom",
        }
    }
}

/// How much of the default doodle strength the slider scales it by.
pub const DOODLE_INTENSITY: std::ops::RangeInclusive<f32> = 0.2..=2.5;

/// How many doodles the slider shows, as a multiple of the default tile's.
pub const DOODLE_DENSITY: std::ops::RangeInclusive<f32> = 0.25..=2.0;

/// How long a downloaded attachment stays in the media cache without being
/// opened before it is deleted on its own. It downloads again when opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheAge {
    OneMonth,
    ThreeMonths,
    OneYear,
    #[default]
    Never,
}

impl CacheAge {
    pub const ALL: [Self; 4] = [
        Self::OneMonth,
        Self::ThreeMonths,
        Self::OneYear,
        Self::Never,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneMonth => "After 1 month",
            Self::ThreeMonths => "After 3 months",
            Self::OneYear => "After 1 year",
            Self::Never => "Never",
        }
    }

    /// The age past which a file goes, `None` for never.
    pub fn max_age(self) -> Option<std::time::Duration> {
        const DAY: u64 = 24 * 60 * 60;
        match self {
            Self::OneMonth => Some(std::time::Duration::from_secs(30 * DAY)),
            Self::ThreeMonths => Some(std::time::Duration::from_secs(91 * DAY)),
            Self::OneYear => Some(std::time::Duration::from_secs(365 * DAY)),
            Self::Never => None,
        }
    }
}

/// The most the media cache may hold. Past it, the attachments opened
/// longest ago are deleted until it fits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheLimit {
    OneGb,
    FiveGb,
    TenGb,
    #[default]
    NoLimit,
}

impl CacheLimit {
    pub const ALL: [Self; 4] = [Self::OneGb, Self::FiveGb, Self::TenGb, Self::NoLimit];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneGb => "1 GB",
            Self::FiveGb => "5 GB",
            Self::TenGb => "10 GB",
            Self::NoLimit => "No limit",
        }
    }

    /// The limit in bytes, `None` for none.
    pub fn max_bytes(self) -> Option<u64> {
        const GB: u64 = 1_000_000_000;
        match self {
            Self::OneGb => Some(GB),
            Self::FiveGb => Some(5 * GB),
            Self::TenGb => Some(10 * GB),
            Self::NoLimit => None,
        }
    }
}

/// Background colours offered by WhatsApp's wallpaper picker, after the
/// active theme's own chat colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperColor {
    /// The active palette's `chat` colour, so a custom theme sets the wallpaper.
    #[default]
    Theme,
    Beige,
    Cruise,
    Scandal,
    MonteCarlo,
    HawkesBlue,
    Downy,
    Seagull,
    Quartz,
    VeryLightGrey,
    Orinoco,
    Tusk,
    CapeHoney,
    Caramel,
    RoseBud,
    Bittersweet,
    RadicalRed,
    MandarinOrange,
    Flamingo,
    Buccaneer,
    BreakerBay,
    Pelorous,
    ToryBlue,
    Fiord,
    Cinder,
    Tolopea,
    Solitude,
    Canary,
    WillowBrook,
    Black,
    Nordic,
    CardinGreen,
    Tangaroa,
    Tiber,
    BlackRussian,
    Nero,
    Marshland,
    Maire,
    BlackMagic,
    CocoaBrown,
    WoodBark,
    SealBrown,
    SealBrownDarker,
    SealBrownLight,
    Cyprus,
    BlueWhale,
    BlackPearl,
    DarkTolopea,
    Woodsmoke,
    MaireTwo,
}

impl WallpaperColor {
    pub const LIGHT: [Self; 29] = [
        Self::Theme,
        Self::Beige,
        Self::Cruise,
        Self::Scandal,
        Self::MonteCarlo,
        Self::HawkesBlue,
        Self::Downy,
        Self::Seagull,
        Self::Quartz,
        Self::VeryLightGrey,
        Self::Orinoco,
        Self::Tusk,
        Self::CapeHoney,
        Self::Caramel,
        Self::RoseBud,
        Self::Bittersweet,
        Self::RadicalRed,
        Self::MandarinOrange,
        Self::Flamingo,
        Self::Buccaneer,
        Self::BreakerBay,
        Self::Pelorous,
        Self::ToryBlue,
        Self::Fiord,
        Self::Cinder,
        Self::Tolopea,
        Self::Solitude,
        Self::Canary,
        Self::WillowBrook,
    ];

    pub const DARK: [Self; 22] = [
        Self::Theme,
        Self::Black,
        Self::Nordic,
        Self::CardinGreen,
        Self::Tangaroa,
        Self::Tiber,
        Self::BlackRussian,
        Self::Nero,
        Self::Marshland,
        Self::Maire,
        Self::BlackMagic,
        Self::CocoaBrown,
        Self::WoodBark,
        Self::SealBrown,
        Self::SealBrownDarker,
        Self::SealBrownLight,
        Self::Cyprus,
        Self::BlueWhale,
        Self::BlackPearl,
        Self::DarkTolopea,
        Self::Woodsmoke,
        Self::MaireTwo,
    ];

    pub fn choices(dark: bool) -> &'static [Self] {
        if dark { &Self::DARK } else { &Self::LIGHT }
    }

    /// The colour's English name. The interface translates [`Self::Theme`]'s.
    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Beige => "Beige",
            Self::Cruise => "Cruise",
            Self::Scandal => "Scandal",
            Self::MonteCarlo => "Monte Carlo",
            Self::HawkesBlue => "Hawkes Blue",
            Self::Downy => "Downy",
            Self::Seagull => "Seagull",
            Self::Quartz => "Quartz",
            Self::VeryLightGrey => "Very light grey",
            Self::Orinoco => "Orinoco",
            Self::Tusk => "Tusk",
            Self::CapeHoney => "Cape honey",
            Self::Caramel => "Caramel",
            Self::RoseBud => "Rose bud",
            Self::Bittersweet => "Bittersweet",
            Self::RadicalRed => "Radical red",
            Self::MandarinOrange => "Mandarin Orange",
            Self::Flamingo => "Flamingo",
            Self::Buccaneer => "Buccaneer",
            Self::BreakerBay => "Breaker Bay",
            Self::Pelorous => "Pelorous",
            Self::ToryBlue => "Tory Blue",
            Self::Fiord => "Fiord",
            Self::Cinder => "Cinder",
            Self::Tolopea => "Tolopea",
            Self::Solitude => "Solitude",
            Self::Canary => "Canary",
            Self::WillowBrook => "Willow Brook",
            Self::Black => "Black",
            Self::Nordic => "Nordic",
            Self::CardinGreen => "Cardin Green",
            Self::Tangaroa => "Tangaroa",
            Self::Tiber => "Tiber",
            Self::BlackRussian => "Black Russian",
            Self::Nero => "Nero",
            Self::Marshland => "Marshland",
            Self::Maire => "Maire",
            Self::BlackMagic => "Black Magic",
            Self::CocoaBrown => "Cocoa Brown",
            Self::WoodBark => "Wood Bark",
            Self::SealBrown => "Seal Brown",
            Self::SealBrownDarker => "Seal Brown Darker",
            Self::SealBrownLight => "Seal Brown Light",
            Self::Cyprus => "Cyprus",
            Self::BlueWhale => "Blue Whale",
            Self::BlackPearl => "Black Pearl",
            Self::DarkTolopea => "Tolopea",
            Self::Woodsmoke => "Woodsmoke",
            Self::MaireTwo => "Maire 2",
        }
    }

    /// A fixed colour's value; `None` for [`Self::Theme`], which follows the
    /// palette.
    pub fn rgb(self) -> Option<[u8; 3]> {
        Some(match self {
            Self::Theme => return None,
            Self::Beige => [245, 240, 234],
            Self::Cruise => [187, 228, 229],
            Self::Scandal => [174, 216, 199],
            Self::MonteCarlo => [122, 203, 165],
            Self::HawkesBlue => [203, 218, 236],
            Self::Downy => [102, 210, 213],
            Self::Seagull => [99, 189, 207],
            Self::Quartz => [214, 208, 240],
            Self::VeryLightGrey => [206, 206, 206],
            Self::Orinoco => [209, 218, 190],
            Self::Tusk => [230, 225, 177],
            Self::CapeHoney => [254, 239, 169],
            Self::Caramel => [254, 210, 151],
            Self::RoseBud => [253, 154, 155],
            Self::Bittersweet => [253, 103, 105],
            Self::RadicalRed => [251, 70, 104],
            Self::MandarinOrange => [146, 32, 64],
            Self::Flamingo => [220, 110, 79],
            Self::Buccaneer => [100, 77, 82],
            Self::BreakerBay => [81, 126, 126],
            Self::Pelorous => [49, 144, 187],
            Self::ToryBlue => [53, 85, 138],
            Self::Fiord => [85, 98, 111],
            Self::Cinder => [29, 35, 38],
            Self::Tolopea => [48, 30, 52],
            Self::Solitude => [236, 240, 241],
            Self::Canary => [255, 254, 162],
            Self::WillowBrook => [231, 232, 210],
            Self::Black => [22, 23, 23],
            Self::Nordic => [15, 36, 36],
            Self::CardinGreen => [18, 38, 31],
            Self::Tangaroa => [17, 30, 39],
            Self::Tiber => [14, 33, 37],
            Self::BlackRussian => [31, 29, 37],
            Self::Nero => [33, 33, 33],
            Self::Marshland => [31, 33, 28],
            Self::Maire => [35, 35, 27],
            Self::BlackMagic => [38, 36, 25],
            Self::CocoaBrown => [38, 31, 23],
            Self::WoodBark => [38, 23, 23],
            Self::SealBrown => [38, 15, 16],
            Self::SealBrownDarker => [25, 5, 11],
            Self::SealBrownLight => [33, 16, 12],
            Self::Cyprus => [10, 29, 37],
            Self::BlueWhale => [13, 21, 35],
            Self::BlackPearl => [13, 15, 17],
            Self::DarkTolopea => [17, 11, 18],
            Self::Woodsmoke => [30, 31, 31],
            Self::MaireTwo => [35, 35, 31],
        })
    }

    /// The colour drawn under `palette`: [`Self::Theme`] is its chat colour,
    /// read at draw time so a theme switch or Omarchy reload shows at once.
    pub fn color32(self, palette: &crate::theme::Palette) -> egui::Color32 {
        match self.rgb() {
            Some([r, g, b]) => egui::Color32::from_rgb(r, g, b),
            None => palette.chat,
        }
    }
}

/// How long ZapFast may go without input before the app lock locks it:
/// WhatsApp Web's choices plus five, ten and thirty minutes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoLock {
    OneMinute,
    FiveMinutes,
    TenMinutes,
    #[default]
    FifteenMinutes,
    ThirtyMinutes,
    OneHour,
}

impl AutoLock {
    pub const ALL: [AutoLock; 6] = [
        Self::OneMinute,
        Self::FiveMinutes,
        Self::TenMinutes,
        Self::FifteenMinutes,
        Self::ThirtyMinutes,
        Self::OneHour,
    ];

    pub fn duration(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Self::OneMinute => 60,
            Self::FiveMinutes => 5 * 60,
            Self::TenMinutes => 10 * 60,
            Self::FifteenMinutes => 15 * 60,
            Self::ThirtyMinutes => 30 * 60,
            Self::OneHour => 60 * 60,
        })
    }

    pub fn label(self, locale: crate::i18n::Locale) -> std::borrow::Cow<'static, str> {
        match self {
            Self::OneMinute => crate::i18n::gettext(locale, "After 1 minute"),
            Self::FiveMinutes => crate::i18n::gettext(locale, "After 5 minutes"),
            Self::TenMinutes => crate::i18n::gettext(locale, "After 10 minutes"),
            Self::FifteenMinutes => crate::i18n::gettext(locale, "After 15 minutes"),
            Self::ThirtyMinutes => crate::i18n::gettext(locale, "After 30 minutes"),
            Self::OneHour => crate::i18n::gettext(locale, "After 1 hour"),
        }
    }
}

/// What a two-finger touchpad swipe does. The chat list and the open chat
/// each have a swipe left and a swipe right; [`Self::LIST`] and
/// [`Self::CHAT`] are the choices each place offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwipeAction {
    None,
    /// Replies to the message under the fingers.
    Reply,
    OpenChat,
    CloseChat,
    NextChat,
    PreviousChat,
    ToggleRead,
    TogglePin,
    ToggleArchive,
    ToggleMute,
    ToggleFavorite,
    /// Asks to delete the chat, as the menu's Delete chat does.
    Delete,
}

impl SwipeAction {
    /// The choices for a chat in the list.
    pub const LIST: [SwipeAction; 8] = [
        Self::None,
        Self::OpenChat,
        Self::ToggleRead,
        Self::TogglePin,
        Self::ToggleArchive,
        Self::ToggleMute,
        Self::ToggleFavorite,
        Self::Delete,
    ];

    /// The choices for the open chat.
    pub const CHAT: [SwipeAction; 11] = [
        Self::None,
        Self::Reply,
        Self::CloseChat,
        Self::NextChat,
        Self::PreviousChat,
        Self::ToggleRead,
        Self::TogglePin,
        Self::ToggleArchive,
        Self::ToggleMute,
        Self::ToggleFavorite,
        Self::Delete,
    ];

    pub fn label(self, locale: crate::i18n::Locale) -> std::borrow::Cow<'static, str> {
        crate::i18n::gettext(
            locale,
            match self {
                Self::None => "No shortcut",
                Self::Reply => "Reply to the message",
                Self::OpenChat => "Open the chat",
                Self::CloseChat => "Back to the chat list",
                Self::NextChat => "Next chat",
                Self::PreviousChat => "Previous chat",
                Self::ToggleRead => "Mark as read or unread",
                Self::TogglePin => "Pin or unpin",
                Self::ToggleArchive => "Archive or unarchive",
                Self::ToggleMute => "Mute or unmute",
                Self::ToggleFavorite => "Add or remove favorite",
                Self::Delete => "Delete chat",
            },
        )
    }
}

/// One of the four swipes [`Swipes`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwipeSlot {
    ListLeft,
    ListRight,
    ChatLeft,
    ChatRight,
}

impl SwipeSlot {
    pub const ALL: [SwipeSlot; 4] = [
        Self::ListLeft,
        Self::ListRight,
        Self::ChatLeft,
        Self::ChatRight,
    ];

    /// Which way the fingers move: in the open chat or over the list.
    pub fn of(in_chat: bool, right: bool) -> Self {
        match (in_chat, right) {
            (false, false) => Self::ListLeft,
            (false, true) => Self::ListRight,
            (true, false) => Self::ChatLeft,
            (true, true) => Self::ChatRight,
        }
    }

    /// The actions this place offers.
    pub fn choices(self) -> &'static [SwipeAction] {
        match self {
            Self::ListLeft | Self::ListRight => &SwipeAction::LIST,
            Self::ChatLeft | Self::ChatRight => &SwipeAction::CHAT,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ListLeft => "Swipe left on a chat",
            Self::ListRight => "Swipe right on a chat",
            Self::ChatLeft => "Swipe left in the open chat",
            Self::ChatRight => "Swipe right in the open chat",
        }
    }
}

/// What each two-finger touchpad swipe does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Swipes {
    pub list_left: SwipeAction,
    pub list_right: SwipeAction,
    pub chat_left: SwipeAction,
    pub chat_right: SwipeAction,
}

impl Default for Swipes {
    /// As on the phone: left archives a chat and replies to a message, right
    /// marks a chat read or unread and goes back from the open chat.
    fn default() -> Self {
        Self {
            list_left: SwipeAction::ToggleArchive,
            list_right: SwipeAction::ToggleRead,
            chat_left: SwipeAction::Reply,
            chat_right: SwipeAction::CloseChat,
        }
    }
}

impl Swipes {
    /// The slot's action; one a place does not offer does nothing there.
    pub fn get(&self, slot: SwipeSlot) -> SwipeAction {
        let action = match slot {
            SwipeSlot::ListLeft => self.list_left,
            SwipeSlot::ListRight => self.list_right,
            SwipeSlot::ChatLeft => self.chat_left,
            SwipeSlot::ChatRight => self.chat_right,
        };
        if slot.choices().contains(&action) {
            action
        } else {
            SwipeAction::None
        }
    }

    pub fn set(&mut self, slot: SwipeSlot, action: SwipeAction) {
        *match slot {
            SwipeSlot::ListLeft => &mut self.list_left,
            SwipeSlot::ListRight => &mut self.list_right,
            SwipeSlot::ChatLeft => &mut self.chat_left,
            SwipeSlot::ChatRight => &mut self.chat_right,
        } = action;
    }
}

/// Which chats show one notification, then stay quiet for ten minutes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationLimit {
    #[default]
    Off,
    Direct,
    Group,
    Both,
}

impl NotificationLimit {
    pub const ALL: [NotificationLimit; 4] = [Self::Off, Self::Direct, Self::Group, Self::Both];

    /// Whether a chat of this kind is limited.
    pub fn applies(self, is_group: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Direct => !is_group,
            Self::Group => is_group,
            Self::Both => true,
        }
    }

    pub fn label(self, locale: crate::i18n::Locale) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Off => crate::i18n::gettext(locale, "Off"),
            Self::Direct => crate::i18n::gettext(locale, "Direct messages"),
            Self::Group => crate::i18n::gettext(locale, "Groups"),
            Self::Both => crate::i18n::gettext(locale, "Direct messages and groups"),
        }
    }
}

/// The sound a new-message notification makes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationSound {
    /// Pidgin's message sound, the default for new messages.
    #[default]
    #[serde(alias = "chime", alias = "spooky")]
    Receive,
    /// Pidgin's alert sound, the default for mentions and replies to us.
    #[serde(alias = "ripple", alias = "witching")]
    Alert,
    /// Whatever the operating system plays for notifications.
    System,
    /// No sound.
    None,
    /// An audio file ZapFast plays itself.
    Custom(std::path::PathBuf),
}

/// Settings > General > Experimental > Frameless window: whether the window
/// buttons (Zeus's own on GNOME and Windows, AppKit's on macOS; `ui::frame`)
/// stay out of sight until the pointer comes near them, and how they show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramelessWindow {
    /// The buttons are always there, with room kept for them.
    #[default]
    Off,
    /// Hidden; a strip holding them slides down from the window's top edge
    /// over the window, which stays where it is.
    Slide,
    /// Hidden; they come down from the top edge over the window, which stays
    /// where it is.
    Overlay,
}

impl FramelessWindow {
    /// Every choice, in the order the picker shows them.
    pub const ALL: [FramelessWindow; 3] = [Self::Off, Self::Slide, Self::Overlay];

    /// The name the picker shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Slide => "Slide down",
            Self::Overlay => "Overlay",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// [`SETTINGS_VERSION`] when written; missing, and so 0, in older files.
    #[serde(default)]
    pub version: u32,
    /// The theme as releases before chat themes stored it, kept in step with
    /// the fields below so an older release still reads a fitting one. Read
    /// only by [`Settings::migrate`]; set through [`Settings::set_theme`].
    #[serde(rename = "theme")]
    pub(crate) legacy_theme: ThemeChoice,
    /// The family of colours, light or dark as [`Settings::mode`] says.
    pub chat_theme: ChatTheme,
    /// Light, dark, or as the system is.
    pub mode: Mode,
    /// An accent over the theme's own.
    pub accent: Accent,
    /// A colour from the colour wheel over `accent`; `None` keeps `accent`.
    /// A field of its own, so older releases still read the file.
    pub custom_accent: Option<crate::chat_themes::CustomAccent>,
    /// Lays conversations out as Messages does, in the theme's own colours.
    /// The Messages theme always does.
    pub imessage_style: bool,
    /// Washes the chat wallpaper with the accent.
    pub tint_wallpaper: bool,
    /// How much the interface moves.
    pub motion_preference: crate::motion::MotionPreference,
    /// The look the Custom style last used, to return to from Themes.
    pub last_look: ChatTheme,
    /// The ready-made theme last used, to return to from Custom.
    pub last_theme: ChatTheme,
    /// Frosted glass under the header and composer, and the desktop through
    /// the window where the platform offers it, for themes that draw glass:
    /// Glass short of Solid. Kept in step with `glass` by
    /// [`Settings::set_glass`], for releases that only know this switch.
    pub blur: bool,
    /// How tinted glass is, from 0 (Clear) to 1 (Solid, as Blur off was).
    pub glass: f32,
    /// Whether every bubble shows its time and ticks inside it. Zeus's own
    /// look otherwise shows them below the bubble on a click.
    pub always_show_time: bool,
    /// Whether a `"system"` theme is really Messages. The file says
    /// `"system"` for Messages, which releases before it read as Follow
    /// system instead of rejecting the whole file; this marks the rest.
    #[serde(skip_serializing)]
    pub(crate) messages_theme: bool,
    /// The interface's typeface.
    pub font: FontChoice,
    /// Interface language. `None` follows the operating system's locale.
    pub interface_language: Option<crate::i18n::Locale>,
    /// Filename of the selected local JSON palette.
    pub custom_theme: Option<String>,
    #[serde(
        default,
        deserialize_with = "fastframe_theme::read_cached_theme",
        skip_serializing_if = "Option::is_none"
    )]
    pub custom_theme_cache: Option<crate::theme::CustomTheme>,
    #[serde(
        default,
        deserialize_with = "fastframe_theme::read_cached_theme",
        skip_serializing_if = "Option::is_none"
    )]
    pub system_theme_cache: Option<crate::theme::CustomTheme>,
    /// egui zoom factor.
    pub zoom: f32,
    pub sidebar_width: f32,
    /// Width of the search pane beside the open chat.
    pub search_pane_width: f32,
    /// Width of the info panel beside the open chat.
    pub info_pane_width: f32,
    /// Whether Enter sends. Off, Enter adds a line and Ctrl+Enter (Cmd+Enter
    /// on macOS) sends.
    pub enter_sends: bool,
    /// The character that opens the mention list besides `@`.
    pub mention_trigger: MentionTrigger,
    /// How fast the chat's springs and animations run.
    pub motion: MotionSpeed,
    /// The composer's spell check language, or Off. `None` follows the
    /// system's English region ([`crate::spelling::Spelling::detect`]).
    pub spelling: Option<crate::spelling::Spelling>,
    /// Words added to the dictionary from the composer's menu.
    pub spelling_words: Vec<String>,
    /// Send read receipts, subject to the account privacy setting.
    pub send_read_receipts: bool,
    /// Send typing state while composing.
    pub send_typing: bool,
    /// Download attachments when they enter view instead of on click.
    #[serde(alias = "auto_download_images")]
    pub auto_download: bool,
    /// Whether the Halloween look, since removed, was on: read from older
    /// files only, so `Settings::migrate` can put back the grey doodle ink
    /// it had swapped for the accent.
    #[serde(rename = "halloween", skip_serializing)]
    pub legacy_halloween: bool,
    /// Christmas and New Year in the open chat, in season (`crate::festive`):
    /// snow, snowmen on the composer and festive doodles.
    pub festive: bool,
    /// With it, a snowman for each of the two in a direct chat
    /// (`crate::ui::snow::people`).
    pub festive_direct: bool,
    /// The same for everyone who is about in a group, and the most that stand
    /// there at once.
    pub festive_people: bool,
    pub festive_people_most: u8,
    /// What two-finger touchpad swipes do in the chat list and the open chat.
    pub swipes: Swipes,
    /// Show the default doodle wallpaper behind conversations.
    pub show_wallpaper: bool,
    /// Which doodles `show_wallpaper` draws.
    pub doodle_style: DoodleStyle,
    /// The colour of those doodles.
    pub doodle_color: DoodleColor,
    /// Where on the doodle colour map those doodles are inked when
    /// `doodle_color` is [`DoodleColor::Custom`].
    pub doodle_custom: Option<crate::chat_themes::CustomAccent>,
    /// How strongly they show, as a multiple of the default (1.0).
    pub doodle_intensity: f32,
    /// How many of them there are, as a multiple of the default (1.0).
    pub doodle_density: f32,
    /// The icon the Dock, window, tray and taskbar wear; never the installed
    /// bundle's own file.
    pub app_icon: crate::app_icons::AppIcon,
    /// Colour selected in the wallpaper picker.
    pub wallpaper_color: WallpaperColor,
    /// Colour selected for the dark wallpaper picker.
    pub dark_wallpaper_color: WallpaperColor,
    /// ZapFast's own copy of the chosen wallpaper image, drawn in place of the
    /// colour and doodles in light and dark mode alike.
    pub wallpaper_image: Option<std::path::PathBuf>,
    /// Last open chat. A fresh start reopens it only when
    /// [`Self::restore_last_chat`] is on.
    pub last_chat: Option<String>,
    /// Whether quitting and opening Zeus again reopens [`Self::last_chat`].
    /// Off, the chat list starts with no chat open. Hiding the window leaves
    /// the chat that was already open.
    pub restore_last_chat: bool,
    /// Hide the call buttons and call entries in chat headers. A call already
    /// in this chat still shows its hang-up button.
    pub hide_call_buttons: bool,
    /// Open web links from chats in the link reader, which shows only the
    /// page's article. Off, a click opens the browser and Alt+click (Option)
    /// or the message menu opens the reader.
    pub open_links_in_reader: bool,
    /// The hint bar under the composer, hidden with its × and shown again
    /// from the Keyboard shortcuts dialog.
    pub show_shortcut_hints: bool,
    /// The picker tab used last: the composer's button shows its icon and
    /// opens it.
    pub picker_mode: crate::model::PickerTab,
    /// Recently used emoji, newest first.
    pub recent_emoji: Vec<String>,
    /// Emoji reaction usage on this device, most-used first (recent breaks ties).
    pub reaction_emoji: Vec<(String, u32)>,
    /// User GIPHY API key. Empty uses the optional built-in key.
    pub giphy_key: String,
    /// Keep the app linked in the tray when the window closes or quit is
    /// requested. Notifications keep arriving until Quit completely.
    pub keep_running_in_background: bool,
    /// Desktop notifications while away from the chat.
    pub notifications: bool,
    /// Notifications name the chat and sender and show the message. Off,
    /// every one says only "New message", as behind the app lock.
    pub notification_content: bool,
    /// Sound for new messages, in one-to-one chats and groups alike.
    pub message_sound: NotificationSound,
    /// Sound for group messages that mention us or reply to one of ours, as
    /// Pidgin alerts when someone says your name in a chat.
    pub mention_sound: NotificationSound,
    /// Play the message sound for ordinary group messages. Mentions and
    /// replies to us sound either way.
    pub group_sounds: bool,
    /// Notification cooldown: when many messages arrive at once, such as
    /// right after the app opens, only the first sounds and each chat shows
    /// one notification.
    pub notification_cooldown: bool,
    /// Folder for new downloads. `None` keeps them in the cache. Files
    /// already downloaded stay where they are when this changes.
    pub download_folder: Option<std::path::PathBuf>,
    /// When unopened attachments leave the media cache on their own.
    pub cache_age: CacheAge,
    /// How big the media cache may grow before old attachments leave it.
    pub cache_limit: CacheLimit,
    /// Archived chats stay archived when a message arrives or is sent, as
    /// with the phone's "Keep chats archived". Off, a new message brings the
    /// chat back to the list.
    pub keep_chats_archived: bool,
    /// Proxy for WhatsApp, media, and updates, such as
    /// `socks5h://127.0.0.1:9050`. Empty follows `ALL_PROXY` / `HTTPS_PROXY`.
    /// Only the address: its sign-in lives in the OS keyring, and is here
    /// only where the keyring could not keep it. Connections and the
    /// Settings field use [`Settings::proxy_url`].
    pub proxy: String,
    /// The proxy's sign-in, read from the OS keyring; never written to
    /// settings.json.
    #[serde(skip)]
    pub proxy_credentials: Option<crate::proxy::Credentials>,
    /// Ask GitHub whether a newer release exists. Settings no longer shows
    /// it: every copy checks, and the field stays so older files still load.
    pub check_for_updates: bool,
    /// The update channel older releases offered. Every copy follows stable
    /// releases now; the field stays so files from those releases still load,
    /// and [`SETTINGS_VERSION`] 5 sets it back to Stable for them.
    pub update_channel: crate::updates::Channel,
    /// Experimental: drag a chat beside the open one, and pop one out into a
    /// window of its own.
    pub split_view: bool,
    /// Experimental: up to [`crate::app::MAX_BUBBLES`] chats as bubbles
    /// floating over other windows, each opening into a small chat.
    pub chat_bubbles: bool,
    /// Experimental: write a message now and have it put back in the
    /// composer, with a reminder, at a time picked (`crate::scheduled`).
    /// Nothing is sent without the person pressing Send.
    pub scheduled_messages: bool,
    /// Experimental: show WhatsApp Status (24-hour stories) in the top Chats
    /// dropdown to view and post status updates.
    pub status_updates: bool,
    /// Experimental: our own messages on the left in group chats, with
    /// everyone else's, instead of on the right.
    pub own_messages_left_in_groups: bool,
    /// Experimental: hide the window buttons (`ui::frame`) until the pointer
    /// comes near them, on GNOME, Windows and macOS.
    pub frameless_window: FramelessWindow,
    /// Chats whose new messages bring up their bubble while Zeus is in the
    /// background, collapsed to its picture: each turned on in its chat
    /// info. Only with [`Self::chat_bubbles`] on.
    pub auto_bubble_chats: Vec<String>,
    /// Download verified updates in the background; restarting remains explicit.
    pub download_updates_automatically: bool,
    /// Voice and audio playback speed multiplier.
    pub voice_speed: f32,
    /// The microphone calls and voice messages use; `None` follows the
    /// system default.
    pub microphone: Option<SavedDevice>,
    /// The camera video calls open; `None` opens the first one the machine
    /// lists. Found again by its name, since the platforms' ids are indexes
    /// that move when a camera is plugged in or out.
    pub camera: Option<SavedDevice>,
    /// Keeps a call's microphone silent until [`Self::push_to_talk_key`] is
    /// held.
    pub push_to_talk: bool,
    /// The key held to talk, by egui's name for it (`Key::name`).
    pub push_to_talk_key: String,
    /// Pause other apps' media while recording, or while a voice message,
    /// audio, or video plays with sound.
    pub pause_other_media: bool,
    /// The two switches `pause_other_media` replaced, read once and folded
    /// into it by [`Settings::load`].
    #[serde(skip_serializing)]
    pub pause_media_while_recording: Option<bool>,
    #[serde(skip_serializing)]
    pub pause_media_while_playing: Option<bool>,
    /// The last choice of the new-contact dialog's "Save to phone" box, which
    /// starts the next one and applies when a contact is renamed.
    pub save_contacts_to_phone: bool,
    /// Legacy plaintext code, accepted once and rewritten as a verifier.
    #[serde(skip_serializing)]
    pub chat_lock_code: Option<String>,
    /// Salted PBKDF2 verifier for the local locked-chats code, `salt$hash`.
    pub chat_lock_code_hash: Option<String>,
    /// The one-time locked-chat code hint has been opened.
    pub chat_lock_hint_dismissed: bool,
    /// Salted, slow verifier of the app lock password
    /// ([`crate::app_lock::verifier`]); `None` leaves the app lock off.
    pub app_lock_hash: Option<String>,
    /// How long ZapFast may go unused before the app lock locks it.
    pub app_lock_after: AutoLock,
    /// Last window width in logical pixels (points at zoom 1), remembered
    /// across restarts; see [`fastframe_shell::window::Geometry`]. `None`
    /// uses the default size.
    pub window_width: Option<f32>,
    /// Last window height in logical pixels. See [`Self::window_width`].
    pub window_height: Option<f32>,
    /// Last window position in logical pixels, as
    /// `ViewportBuilder::with_position` takes it. `None` lets the window
    /// manager place the window, which is also the case on Wayland where the
    /// position is not known.
    pub window_x: Option<f32>,
    /// Last window vertical position. See [`Self::window_x`].
    pub window_y: Option<f32>,
    /// Whether the window was maximized when it last closed.
    pub window_maximized: bool,
    /// Whether the first-run setup is behind us: set once an account links.
    /// Until then an unlinked window opens on the welcome and the choices
    /// before the phone link (`ui::setup`); after, only on the link. A file
    /// written before the setup existed belongs to someone already set up.
    #[serde(default = "set_up_before_setup_existed")]
    pub setup_done: bool,
}

/// What a settings file from before the first-run setup says about it: the
/// person is past it.
fn set_up_before_setup_existed() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            legacy_theme: ThemeChoice::NothingDark,
            chat_theme: ChatTheme::Zeus,
            mode: Mode::Dark,
            accent: Accent::Theme,
            custom_accent: None,
            imessage_style: false,
            tint_wallpaper: false,
            motion_preference: crate::motion::MotionPreference::Auto,
            last_look: ChatTheme::WhatsApp,
            last_theme: ChatTheme::Catppuccin,
            blur: true,
            glass: crate::backdrop::GLASS_DEFAULT,
            always_show_time: false,
            messages_theme: false,
            font: FontChoice::PlusJakartaSans,
            interface_language: None,
            custom_theme: None,
            custom_theme_cache: None,
            system_theme_cache: None,
            zoom: 1.0,
            sidebar_width: 300.0,
            search_pane_width: 380.0,
            info_pane_width: 380.0,
            enter_sends: true,
            mention_trigger: MentionTrigger::At,
            motion: MotionSpeed::Default,
            spelling: None,
            spelling_words: Vec::new(),
            send_read_receipts: true,
            send_typing: true,
            auto_download: true,
            legacy_halloween: false,
            festive: true,
            festive_direct: false,
            festive_people: false,
            festive_people_most: 5,
            swipes: Swipes::default(),
            show_wallpaper: true,
            doodle_style: DoodleStyle::Classic,
            doodle_color: DoodleColor::Gray,
            doodle_custom: None,
            doodle_intensity: 1.0,
            doodle_density: 1.0,
            app_icon: crate::app_icons::AppIcon::Default,
            wallpaper_color: WallpaperColor::Theme,
            dark_wallpaper_color: WallpaperColor::Theme,
            wallpaper_image: None,
            last_chat: None,
            restore_last_chat: false,
            hide_call_buttons: false,
            open_links_in_reader: false,
            show_shortcut_hints: true,
            picker_mode: crate::model::PickerTab::default(),
            recent_emoji: Vec::new(),
            reaction_emoji: Vec::new(),
            giphy_key: String::new(),
            keep_running_in_background: true,
            notifications: true,
            notification_content: true,
            message_sound: NotificationSound::Receive,
            mention_sound: NotificationSound::Alert,
            group_sounds: true,
            notification_cooldown: true,
            download_folder: None,
            cache_age: CacheAge::default(),
            cache_limit: CacheLimit::default(),
            keep_chats_archived: true,
            proxy: String::new(),
            proxy_credentials: None,
            check_for_updates: true,
            update_channel: crate::updates::Channel::Stable,
            split_view: false,
            chat_bubbles: false,
            scheduled_messages: false,
            status_updates: false,
            own_messages_left_in_groups: false,
            frameless_window: FramelessWindow::Off,
            auto_bubble_chats: Vec::new(),
            download_updates_automatically: true,
            save_contacts_to_phone: true,
            voice_speed: 1.0,
            microphone: None,
            camera: None,
            push_to_talk: false,
            push_to_talk_key: DEFAULT_PUSH_TO_TALK_KEY.to_owned(),
            pause_other_media: true,
            pause_media_while_recording: None,
            pause_media_while_playing: None,
            chat_lock_code: None,
            chat_lock_code_hash: None,
            chat_lock_hint_dismissed: false,
            app_lock_hash: None,
            app_lock_after: AutoLock::default(),
            window_width: None,
            window_height: None,
            window_x: None,
            window_y: None,
            window_maximized: false,
            setup_done: false,
        }
    }
}

/// The settings file's format. Files without a version predate it and are
/// migrated once by [`Settings::load`]:
///
/// 1. The wallpaper colours that were the defaults (Beige, and Black in dark
///    mode) become [`WallpaperColor::Theme`], the new default.
/// 2. The one theme menu becomes a chat theme, a mode and an accent
///    ([`Settings::set_theme`]).
/// 5. Halloween is gone; its doodles load as the classic ones.
/// 6. The Beta update channel is gone: everyone follows stable releases.
/// 7. Check for updates is no longer a choice, and automatic update
///    downloads are on: both switch on once.
pub const SETTINGS_VERSION: u32 = 7;

/// The key push to talk starts on.
pub const DEFAULT_PUSH_TO_TALK_KEY: &str = "Space";

/// A microphone or camera picked in Settings: the system's id for it, which
/// opens it, and the name it had, to say which one is missing when it is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDevice {
    pub id: String,
    pub name: String,
}

/// Optional build-time GIPHY key from `ZAPFAST_GIPHY_KEY`.
/// The previous name remains accepted for existing build setups.
pub const BUILT_IN_GIPHY_KEY: Option<&str> = match option_env!("ZAPFAST_GIPHY_KEY") {
    Some(key) if !key.is_empty() => Some(key),
    _ => option_env!("FASTSAPP_GIPHY_KEY"),
};

/// Tints `base` toward `accent` without dimming it: light chats lean toward
/// a pale wash of the accent (a plain blend with the full accent turned a
/// beige page into a dull blue-grey), dark chats toward the accent itself,
/// then the result is shifted so its perceived brightness is the base's.
fn tint_keeping_lightness(base: egui::Color32, accent: egui::Color32, dark: bool) -> egui::Color32 {
    let luma = |c: egui::Color32| {
        0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
    };
    let target = if dark {
        accent
    } else {
        crate::theme::blend(accent, egui::Color32::WHITE, 0.8)
    };
    let mixed = crate::theme::blend(base, target, if dark { 0.16 } else { 0.45 });
    let shift = luma(base) - luma(mixed);
    let move_by = |c: u8| (f32::from(c) + shift).round().clamp(0.0, 255.0) as u8;
    egui::Color32::from_rgba_unmultiplied(
        move_by(mixed.r()),
        move_by(mixed.g()),
        move_by(mixed.b()),
        mixed.a(),
    )
}

impl Settings {
    pub fn wallpaper_color_for(&self, dark: bool) -> WallpaperColor {
        if dark {
            self.dark_wallpaper_color
        } else {
            self.wallpaper_color
        }
    }

    /// The wallpaper colour for `palette`, with Theme resolved against it.
    pub fn wallpaper_background(&self, palette: &crate::theme::Palette) -> egui::Color32 {
        let base = self.wallpaper_color_for(palette.dark).color32(palette);
        if self.tint_wallpaper {
            tint_keeping_lightness(base, palette.accent, palette.dark)
        } else {
            base
        }
    }

    /// Picks a theme as releases before chat themes named them: WhatsApp's
    /// Dark and Light, Zeus's Dark, Light and Follow system, Messages, and
    /// Zeus's dark colour themes.
    pub fn set_theme(&mut self, choice: ThemeChoice) {
        self.legacy_theme = choice;
        (self.chat_theme, self.mode, self.accent) = match choice {
            ThemeChoice::Dark => (ChatTheme::WhatsApp, Mode::Dark, Accent::Theme),
            ThemeChoice::Light => (ChatTheme::WhatsApp, Mode::Light, Accent::Theme),
            ThemeChoice::System => (ChatTheme::Zeus, Mode::System, Accent::Theme),
            ThemeChoice::Messages => (ChatTheme::Messages, Mode::System, Accent::Theme),
            ThemeChoice::NothingDark => (ChatTheme::Zeus, Mode::Dark, Accent::Theme),
            ThemeChoice::NothingLight => (ChatTheme::Zeus, Mode::Light, Accent::Theme),
            ThemeChoice::Red => (ChatTheme::Zeus, Mode::Dark, Accent::Red),
            ThemeChoice::Blue => (ChatTheme::Zeus, Mode::Dark, Accent::Blue),
            ThemeChoice::Green => (ChatTheme::Zeus, Mode::Dark, Accent::Green),
            ThemeChoice::Pink => (ChatTheme::Zeus, Mode::Dark, Accent::Pink),
            ThemeChoice::Purple => (ChatTheme::Zeus, Mode::Dark, Accent::Purple),
            ThemeChoice::Yellow => (ChatTheme::Zeus, Mode::Dark, Accent::Yellow),
        };
    }

    /// The nearest theme a release before chat themes knows.
    pub fn legacy_theme(&self) -> ThemeChoice {
        let dark = self.mode != Mode::Light;
        match self.chat_theme {
            ChatTheme::Messages => ThemeChoice::Messages,
            ChatTheme::WhatsApp if dark => ThemeChoice::Dark,
            ChatTheme::WhatsApp => ThemeChoice::Light,
            ChatTheme::Zeus if self.mode == Mode::System => ThemeChoice::System,
            _ if !dark => ThemeChoice::NothingLight,
            ChatTheme::Zeus => match self.accent {
                Accent::Red => ThemeChoice::Red,
                Accent::Blue => ThemeChoice::Blue,
                Accent::Green => ThemeChoice::Green,
                Accent::Pink => ThemeChoice::Pink,
                Accent::Purple => ThemeChoice::Purple,
                Accent::Yellow => ThemeChoice::Yellow,
                _ => ThemeChoice::NothingDark,
            },
            // A ready-made theme keeps its own accent.
            _ => ThemeChoice::NothingDark,
        }
    }

    /// Draws the window in `choice`, leaving any theme file, and remembers
    /// it for when its style is chosen again.
    pub fn choose_chat_theme(&mut self, choice: ChatTheme) {
        self.chat_theme = choice;
        self.custom_theme = None;
        self.custom_theme_cache = None;
        if choice.is_look() {
            self.last_look = choice;
        } else {
            self.last_theme = choice;
        }
    }

    /// Whether the window's colours are light, dark, or the system's, for
    /// egui's own controls as well as ours. A theme file decides for itself.
    pub fn preference(&self) -> egui::ThemePreference {
        match self.cached_palette() {
            Some(palette) if palette.dark => egui::ThemePreference::Dark,
            Some(_) => egui::ThemePreference::Light,
            None => match self.mode {
                Mode::System => egui::ThemePreference::System,
                Mode::Light => egui::ThemePreference::Light,
                Mode::Dark => egui::ThemePreference::Dark,
            },
        }
    }

    /// The palette to draw with, given whether the window is dark.
    pub fn palette(&self, dark: bool) -> crate::theme::Palette {
        let palette = self.cached_palette().unwrap_or_else(|| {
            self.chat_theme
                .palette_with(dark, self.accent, self.custom_accent)
        });
        self.styled(palette)
    }

    /// `palette` laid out as these settings ask.
    pub fn styled(&self, palette: crate::theme::Palette) -> crate::theme::Palette {
        if self.imessage_style {
            palette.in_imessage_style()
        } else {
            palette
        }
    }

    /// Sets Glass, and Blur with it for older releases: on short of Solid.
    pub fn set_glass(&mut self, tint: f32) {
        self.glass = tint.clamp(0.0, 1.0);
        self.blur = self.glass < 1.0;
    }

    /// Glass as the window draws it: Solid while the system asks for less
    /// transparency.
    pub fn glass_shown(&self) -> f32 {
        if !self.blur || crate::backdrop::system_reduces_transparency() {
            1.0
        } else {
            self.glass
        }
    }

    /// Whether the window should let the desktop show through it.
    pub fn vibrant_window(&self) -> bool {
        self.blur && self.chat_theme.vibrant()
    }

    pub(crate) fn cached_palette(&self) -> Option<crate::theme::Palette> {
        let theme = if self.custom_theme.is_some() {
            self.custom_theme_cache.as_ref()
        } else if self.chat_theme == ChatTheme::Zeus && self.mode == Mode::System {
            // Follow system on Linux follows Omarchy's colours.
            self.system_theme_cache.as_ref()
        } else {
            None
        };
        // The accent lies over a theme file as over a ready-made theme.
        theme.map(|theme| {
            let palette = theme.palette;
            match crate::chat_themes::Accent::chosen_rgb(
                self.accent,
                self.custom_accent,
                palette.dark,
            ) {
                Some(rgb) => palette.with_accent(rgb),
                None => palette,
            }
        })
    }

    /// The push to talk key, or the default one when the saved name is not a
    /// key this egui knows.
    pub fn push_to_talk_key(&self) -> egui::Key {
        egui::Key::from_name(&self.push_to_talk_key)
            .filter(|key| *key != egui::Key::Escape)
            .unwrap_or(egui::Key::Space)
    }

    /// The id of the microphone calls and voice messages open.
    pub fn microphone_id(&self) -> Option<String> {
        self.microphone.as_ref().map(|device| device.id.clone())
    }

    /// Returns the user key, built-in key, or `None`.
    pub fn effective_giphy_key(&self) -> Option<String> {
        let own = self.giphy_key.trim();
        if !own.is_empty() {
            return Some(own.to_owned());
        }
        BUILT_IN_GIPHY_KEY
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
    }

    /// The remembered window geometry for the next window. A size or
    /// position counts only when both of its values are there.
    pub fn window_geometry(&self) -> fastframe_shell::window::Geometry {
        fastframe_shell::window::Geometry {
            size: self
                .window_width
                .zip(self.window_height)
                .map(<[f32; 2]>::from),
            position: self.window_x.zip(self.window_y).map(<[f32; 2]>::from),
            maximized: self.window_maximized,
        }
    }

    /// The proxy as connections use it and the Settings field shows it: the
    /// address in the file, with the sign-in from the OS keyring put back.
    pub fn proxy_url(&self) -> String {
        match &self.proxy_credentials {
            Some(credentials) if !self.proxy.trim().is_empty() => {
                crate::proxy::join(&self.proxy, credentials).unwrap_or_else(|| self.proxy.clone())
            }
            _ => self.proxy.clone(),
        }
    }

    /// Chooses the proxy. Its sign-in goes to the OS keyring and only the
    /// address stays in the settings. Where the keyring cannot keep it, the
    /// whole URL stays in the settings, as before, rather than the sign-in
    /// being lost.
    pub fn set_proxy(&mut self, value: &str, keyring: &crate::proxy::Keyring) {
        let value = value.trim();
        let split = (!value.is_empty())
            .then(|| crate::proxy::split(value).ok())
            .flatten();
        if let Some((address, Some(credentials))) = split {
            match keyring.save(&credentials) {
                Ok(()) => {
                    self.proxy = address;
                    self.proxy_credentials = Some(credentials);
                }
                Err(error) => {
                    log::warn!(
                        "the OS keyring could not keep the proxy sign-in, so the settings keep it: {error}"
                    );
                    self.proxy = value.to_owned();
                    self.proxy_credentials = None;
                }
            }
            return;
        }
        // No sign-in now, so none stays behind in the keyring.
        if self.proxy_credentials.take().is_some()
            && let Err(error) = keyring.forget()
        {
            log::warn!("could not remove the proxy sign-in from the OS keyring: {error}");
        }
        self.proxy = value.to_owned();
    }

    /// Moves a proxy sign-in that an older release wrote into settings.json
    /// to the OS keyring, or reads the keyring's back for the address the
    /// file keeps. Returns whether the file should be written again, without
    /// the sign-in. Without a proxy, the keyring is never opened; where it
    /// is unavailable, the file is left as it is and the next launch tries
    /// again.
    pub fn load_proxy_credentials(&mut self, keyring: &crate::proxy::Keyring) -> bool {
        let value = self.proxy.trim().to_owned();
        if value.is_empty() {
            return false;
        }
        let Ok((address, credentials)) = crate::proxy::split(&value) else {
            return false;
        };
        match credentials {
            Some(credentials) => match keyring.save(&credentials) {
                Ok(()) => {
                    self.proxy = address;
                    self.proxy_credentials = Some(credentials);
                    true
                }
                Err(error) => {
                    log::warn!(
                        "the OS keyring could not take the proxy sign-in, so settings.json keeps it for now: {error}"
                    );
                    false
                }
            },
            None => {
                match keyring.load() {
                    Ok(found) => self.proxy_credentials = found,
                    Err(error) => {
                        log::warn!("could not read the proxy sign-in from the OS keyring: {error}");
                    }
                }
                false
            }
        }
    }

    /// Stores the window geometry in the settings' own fields.
    pub fn set_window_geometry(&mut self, geometry: fastframe_shell::window::Geometry) {
        (self.window_width, self.window_height) = geometry.size.map(|[w, h]| (w, h)).unzip();
        (self.window_x, self.window_y) = geometry.position.map(|[x, y]| (x, y)).unzip();
        self.window_maximized = geometry.maximized;
    }

    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(contents) => match serde_json::from_str::<Self>(&contents) {
                Ok(mut settings) => {
                    settings.migrate();
                    settings.fold_legacy_media_pause();
                    if let Some(code) = settings.chat_lock_code.take() {
                        settings.set_chat_lock_code(Some(&code));
                        if let Err(error) = settings.save(path) {
                            log::warn!("could not replace the legacy locked-chat code: {error}");
                        }
                    }
                    settings
                }
                Err(_error) => {
                    log::warn!("settings file is unreadable, using defaults");
                    Self::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                log::warn!("could not read settings: {error}");
                Self::default()
            }
        }
    }

    /// Replaces the settings file whole, never leaving it half written.
    /// Waits for the disk, so never on the thread that draws the window:
    /// there, [`Self::save_to`].
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        fastframe_file::write(path, self.contents()?)
    }

    /// Hands the settings file to `files`, which replaces it off this thread.
    pub fn save_to(&self, files: &fastframe_file::Writer, path: &Path) -> std::io::Result<()> {
        files.write(path, self.contents()?, fastframe_file::Access::Default);
        Ok(())
    }

    fn contents(&self) -> std::io::Result<String> {
        serde_json::to_string_pretty(&self.to_file()?).map_err(std::io::Error::other)
    }

    /// The settings as the file stores them: Messages is written as Follow
    /// system plus a mark, so older releases still read the file.
    fn to_file(&self) -> std::io::Result<serde_json::Value> {
        let mut file = self.clone();
        file.legacy_theme = self.legacy_theme();
        let mut value = serde_json::to_value(&file).map_err(std::io::Error::other)?;
        if file.legacy_theme == ThemeChoice::Messages
            && let Some(fields) = value.as_object_mut()
        {
            fields.insert("theme".into(), serde_json::to_value(ThemeChoice::System)?);
            fields.insert("messages_theme".into(), true.into());
        }
        Ok(value)
    }

    /// Brings a file written before [`SETTINGS_VERSION`] up to date. Each
    /// step runs once: the next save records the version, so a colour chosen
    /// again afterwards is kept.
    fn migrate(&mut self) {
        if std::mem::take(&mut self.messages_theme) && self.legacy_theme == ThemeChoice::System {
            self.legacy_theme = ThemeChoice::Messages;
        }
        if self.version < 1 {
            // Old files store every field, so a default colour cannot be told
            // from a chosen one; the old defaults move to the new one.
            if self.wallpaper_color == WallpaperColor::Beige {
                self.wallpaper_color = WallpaperColor::Theme;
            }
            if self.dark_wallpaper_color == WallpaperColor::Black {
                self.dark_wallpaper_color = WallpaperColor::Theme;
            }
        }
        if self.version < 2 {
            self.set_theme(self.legacy_theme);
        }
        if self.version < 4 {
            // Blur's switch became Glass: Off is its Solid end.
            self.glass = if self.blur {
                crate::backdrop::GLASS_DEFAULT
            } else {
                1.0
            };
        }
        if self.version < 5 && std::mem::take(&mut self.legacy_halloween) {
            // Halloween, now gone, inked the doodles in the accent while it
            // was on; its doodles and sounds load as the classic ones.
            if self.doodle_color == DoodleColor::Accent {
                self.doodle_color = DoodleColor::Gray;
            }
        }
        if self.version < 6 {
            // Settings no longer offers Beta; a copy that chose it follows
            // stable releases, the one channel left.
            self.update_channel = crate::updates::Channel::Stable;
        }
        if self.version < 7 {
            // Settings no longer shows Check for updates, so every copy
            // checks; automatic downloads became the default and older files
            // stored the old default.
            self.check_for_updates = true;
            self.download_updates_automatically = true;
        }
        self.version = self.version.max(SETTINGS_VERSION);
    }

    /// Folds the former recording and playback switches into
    /// `pause_other_media`. A file that still has them was last written by a
    /// version without the merged switch, so they win: media keeps pausing
    /// only if neither was turned off, which never pauses music for someone
    /// who asked it not to be. The next save drops them.
    fn fold_legacy_media_pause(&mut self) {
        let recording = self.pause_media_while_recording.take();
        let playing = self.pause_media_while_playing.take();
        if recording.is_some() || playing.is_some() {
            self.pause_other_media = recording.unwrap_or(true) && playing.unwrap_or(true);
        }
    }

    pub fn set_chat_lock_code(&mut self, code: Option<&str>) {
        self.chat_lock_code = None;
        self.chat_lock_code_hash = code
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(Self::chat_lock_verifier);
    }

    /// Checking is deliberately slow, so callers memoize the answer.
    pub fn verifies_chat_lock_code(&self, code: &str) -> bool {
        let Some((salt, expected)) = self
            .chat_lock_code_hash
            .as_deref()
            .and_then(|stored| stored.split_once('$'))
        else {
            return false;
        };
        let (Some(salt), Some(expected)) = (unhex(salt), unhex(expected)) else {
            return false;
        };
        ring::pbkdf2::verify(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            CHAT_LOCK_ROUNDS,
            &salt,
            code.trim().as_bytes(),
            &expected,
        )
        .is_ok()
    }

    /// `salt$hash`, both hex. Codes are short enough to be guessed offline,
    /// so the stored form is salted and slow rather than a bare digest.
    fn chat_lock_verifier(code: &str) -> String {
        let salt: [u8; 16] = ring::rand::generate(&ring::rand::SystemRandom::new())
            .expect("the system random generator is unavailable")
            .expose();
        let mut hash = [0u8; 32];
        ring::pbkdf2::derive(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            CHAT_LOCK_ROUNDS,
            &salt,
            code.as_bytes(),
            &mut hash,
        );
        format!("{}${}", hex(&salt), hex(&hash))
    }
}

/// Preferences that belong to one WhatsApp account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountSettings {
    pub send_typing: bool,
    #[serde(alias = "auto_download_images")]
    pub auto_download: bool,
    pub last_chat: Option<String>,
    pub notifications: bool,
    /// Which chats notify once, then stay quiet for ten minutes.
    pub limit_notifications: NotificationLimit,
    pub save_contacts_to_phone: bool,
    /// This account's copy of the chosen chat wallpaper image.
    pub wallpaper_image: Option<std::path::PathBuf>,
    /// Whether this account's phone is asked for older history in the
    /// background. Off by default: it asks the phone for history nobody
    /// scrolled to, so an account that has never turned it on does not.
    pub history_prefetch: bool,
    /// The chip or label the chat list last showed, as
    /// [`crate::model::ListFilter::key`] writes it; `None` shows every chat.
    pub list_filter: Option<String>,
    /// The chip the Calls page last showed, as
    /// [`crate::model::CallFilter::key`] writes it; `None` shows every call.
    pub call_filter: Option<String>,
    /// Chats with a picture of their own as wallpaper, by chat id, each
    /// this account's copy of the image.
    pub chat_wallpapers: std::collections::BTreeMap<String, std::path::PathBuf>,
}

impl Default for AccountSettings {
    fn default() -> Self {
        Self {
            send_typing: true,
            auto_download: true,
            last_chat: None,
            notifications: true,
            limit_notifications: NotificationLimit::Off,
            save_contacts_to_phone: true,
            wallpaper_image: None,
            history_prefetch: false,
            list_filter: None,
            call_filter: None,
            chat_wallpapers: Default::default(),
        }
    }
}

impl AccountSettings {
    pub fn from_legacy(settings: &Settings) -> Self {
        Self {
            send_typing: settings.send_typing,
            auto_download: settings.auto_download,
            last_chat: settings.last_chat.clone(),
            notifications: settings.notifications,
            limit_notifications: NotificationLimit::Off,
            save_contacts_to_phone: settings.save_contacts_to_phone,
            wallpaper_image: settings.wallpaper_image.clone(),
            history_prefetch: false,
            list_filter: None,
            call_filter: None,
            chat_wallpapers: Default::default(),
        }
    }

    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(contents) => serde_json::from_str(&contents).unwrap_or_else(|error| {
                log::warn!("account settings are unreadable, using the defaults: {error}");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Replaces the file whole, waiting for the disk: only before the
    /// window's thread is running (the first account's migration).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let contents = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        fastframe_file::write(path, contents)
    }

    /// Hands the file to `files`, which replaces it off this thread.
    pub fn save_to(&self, files: &fastframe_file::Writer, path: &Path) -> std::io::Result<()> {
        let contents = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        files.write(path, contents, fastframe_file::Access::Default);
        Ok(())
    }
}

/// Which accounts exist on this computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountRoster {
    pub next_id: u32,
    pub active: String,
    pub order: Vec<String>,
}

impl Default for AccountRoster {
    fn default() -> Self {
        Self {
            next_id: 2,
            active: "1".into(),
            order: vec!["1".into()],
        }
    }
}

impl AccountRoster {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let mut roster = match std::fs::read_to_string(path) {
            Ok(contents) => serde_json::from_str(&contents).map_err(std::io::Error::other)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error),
        };
        roster.sanitize();
        Ok(roster)
    }

    /// Drops ids that cannot be folder names, so a hand-edited file cannot
    /// point state or a later delete at an arbitrary path. Keeps the first
    /// spelling of a repeated id so two workers never share one archive.
    pub fn sanitize(&mut self) {
        let mut seen = HashSet::new();
        self.order
            .retain(|id| crate::model::AccountId::is_safe(id) && seen.insert(id.clone()));
        if !self.order.iter().any(|id| id == &self.active) {
            self.active = self.order.first().cloned().unwrap_or_else(|| "1".into());
        }
        let highest = self
            .order
            .iter()
            .filter_map(|id| id.parse::<u32>().ok())
            .max()
            .unwrap_or(1);
        self.next_id = self.next_id.max(highest + 1).max(2);
    }

    /// Hands the file to `files`, which replaces it off this thread.
    pub fn save_to(&self, files: &fastframe_file::Writer, path: &Path) -> std::io::Result<()> {
        let contents = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        files.write(path, contents, fastframe_file::Access::Default);
        Ok(())
    }

    pub fn allocate(&mut self) -> crate::model::AccountId {
        let id = crate::model::AccountId(self.next_id.to_string());
        self.next_id += 1;
        self.order.push(id.0.clone());
        self.active = id.0.clone();
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy_keyring() -> crate::proxy::Keyring {
        crate::proxy::Keyring::in_store(keyring_core::mock::Store::new().unwrap())
    }

    /// An older release wrote the sign-in into settings.json; the next
    /// launch moves it to the keyring and writes only the address.
    #[test]
    fn a_proxy_sign_in_moves_from_the_file_to_the_keyring() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"version": 7, "proxy": "socks5h://me:hunter2@127.0.0.1:9050"}"#,
        )
        .unwrap();
        let keyring = proxy_keyring();
        let mut settings = Settings::load(&path);
        assert!(settings.load_proxy_credentials(&keyring));
        assert_eq!(settings.proxy, "socks5h://127.0.0.1:9050");
        assert_eq!(settings.proxy_url(), "socks5h://me:hunter2@127.0.0.1:9050");
        settings.save(&path).unwrap();
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(!file.contains("hunter2"), "{file}");
        assert!(!format!("{settings:?}").contains("hunter2"));

        // The next launch finds the address and reads the sign-in back.
        let mut again = Settings::load(&path);
        assert_eq!(again.proxy, "socks5h://127.0.0.1:9050");
        assert!(!again.load_proxy_credentials(&keyring));
        assert_eq!(again.proxy_url(), "socks5h://me:hunter2@127.0.0.1:9050");
    }

    /// Without a keyring, the sign-in stays where it was rather than being
    /// lost, and nothing panics.
    #[test]
    fn without_a_keyring_the_proxy_sign_in_stays_in_the_file() {
        let keyring = crate::proxy::Keyring::unavailable();
        let mut settings = Settings {
            proxy: "http://me:hunter2@proxy.example:3128".into(),
            ..Settings::default()
        };
        assert!(!settings.load_proxy_credentials(&keyring));
        assert_eq!(settings.proxy, "http://me:hunter2@proxy.example:3128");
        assert_eq!(settings.proxy_url(), settings.proxy);

        let mut chosen = Settings::default();
        chosen.set_proxy("http://you:pass@proxy.example:3128", &keyring);
        assert_eq!(chosen.proxy, "http://you:pass@proxy.example:3128");
        assert_eq!(chosen.proxy_credentials, None);
    }

    #[test]
    fn choosing_a_proxy_keeps_its_sign_in_out_of_the_file() {
        let keyring = proxy_keyring();
        let mut settings = Settings::default();
        settings.set_proxy(" http://me:hunter2@proxy.example:3128 ", &keyring);
        assert_eq!(settings.proxy, "http://proxy.example:3128");
        assert_eq!(settings.proxy_url(), "http://me:hunter2@proxy.example:3128");
        let file = settings.contents().unwrap();
        assert!(!file.contains("hunter2"), "{file}");
        assert!(keyring.load().unwrap().is_some());

        // A proxy without a sign-in leaves none behind in the keyring.
        settings.set_proxy("socks5://127.0.0.1:1080", &keyring);
        assert_eq!(settings.proxy, "socks5://127.0.0.1:1080");
        assert_eq!(settings.proxy_url(), "socks5://127.0.0.1:1080");
        assert_eq!(keyring.load().unwrap(), None);

        settings.set_proxy("", &keyring);
        assert_eq!(settings.proxy_url(), "");
    }

    /// No proxy, no keyring: a copy without one never opens it.
    #[test]
    fn without_a_proxy_the_keyring_is_left_alone() {
        let mut settings = Settings::default();
        assert!(!settings.load_proxy_credentials(&crate::proxy::Keyring::unavailable()));
        assert_eq!(settings.proxy_credentials, None);
    }

    #[test]
    fn auto_lock_offers_the_new_intervals_at_the_right_length() {
        let expected = [
            (AutoLock::OneMinute, 60),
            (AutoLock::FiveMinutes, 5 * 60),
            (AutoLock::TenMinutes, 10 * 60),
            (AutoLock::FifteenMinutes, 15 * 60),
            (AutoLock::ThirtyMinutes, 30 * 60),
            (AutoLock::OneHour, 60 * 60),
        ];
        assert_eq!(AutoLock::ALL.len(), expected.len());
        for (choice, seconds) in expected {
            assert!(AutoLock::ALL.contains(&choice));
            assert_eq!(choice.duration(), std::time::Duration::from_secs(seconds));
            assert!(!choice.label(crate::i18n::Locale::English).is_empty());
        }
    }

    #[test]
    fn tint_wallpaper_moves_toward_the_accent() {
        // A coloured accent: the default theme's own is near white, which
        // tints toward no hue at all.
        let mut settings = Settings {
            accent: Accent::Red,
            ..Settings::default()
        };
        let palette = settings.palette(true);
        let plain = settings.wallpaper_background(&palette);
        settings.tint_wallpaper = true;
        let tinted = settings.wallpaper_background(&palette);
        let spread = |c: egui::Color32| c.r().max(c.g()).max(c.b()) - c.r().min(c.g()).min(c.b());
        assert_ne!(tinted, plain);
        assert!(spread(tinted) > spread(plain));
        settings.tint_wallpaper = false;
        assert_eq!(settings.wallpaper_background(&palette), plain);
    }

    #[test]
    fn tint_wallpaper_keeps_the_base_lightness() {
        let luma = |c: egui::Color32| {
            0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
        };
        let mut settings = Settings::default();
        for dark in [false, true] {
            let palette = settings.palette(dark);
            settings.tint_wallpaper = false;
            let plain = settings.wallpaper_background(&palette);
            settings.tint_wallpaper = true;
            let tinted = settings.wallpaper_background(&palette);
            assert!(
                luma(tinted) >= luma(plain) * 0.98,
                "{plain:?} -> {tinted:?}"
            );
        }
        let beige = egui::Color32::from_rgb(0xF5, 0xF0, 0xE8);
        let blue = egui::Color32::from_rgb(0x00, 0x7A, 0xFF);
        let tinted = tint_keeping_lightness(beige, blue, false);
        assert!(luma(tinted) >= luma(beige) * 0.98);
        assert!(tinted.b() > tinted.r());
    }

    #[test]
    fn doodle_custom_fields_default_and_round_trip() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.doodle_custom, None);
        assert_eq!(old.doodle_color, DoodleColor::Gray);
        let settings = Settings {
            doodle_color: DoodleColor::Custom,
            doodle_custom: Some(crate::chat_themes::CustomAccent {
                hue: 200.0,
                strength: 0.7,
                gray: None,
            }),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.doodle_color, DoodleColor::Custom);
        assert_eq!(back.doodle_custom, settings.doodle_custom);
    }

    #[test]
    fn custom_accent_fields_default_and_round_trip() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.custom_accent, None);
        assert!(!old.tint_wallpaper);
        let settings = Settings {
            custom_accent: Some(crate::chat_themes::CustomAccent {
                hue: 42.0,
                strength: 0.5,
                gray: None,
            }),
            tint_wallpaper: true,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.custom_accent, settings.custom_accent);
        assert!(back.tint_wallpaper);
    }

    /// The iMessage style is off in older settings, is kept, and lays out a
    /// ready-made theme and a theme file alike without touching its colours.
    #[test]
    fn the_imessage_style_lies_over_any_theme() {
        use crate::theme::{BubbleStyle, Palette};
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.imessage_style);
        settings.imessage_style = true;
        let json = serde_json::to_string(&settings).unwrap();
        assert!(
            serde_json::from_str::<Settings>(&json)
                .unwrap()
                .imessage_style
        );
        let zeus = settings.palette(true);
        assert_eq!(zeus.bubbles, BubbleStyle::Messages);
        assert_eq!(zeus.panel, Palette::nothing_dark().panel);
        settings.custom_theme = Some("mine.json".into());
        settings.custom_theme_cache = Some(crate::theme::CustomTheme {
            filename: "mine.json".into(),
            palette: Palette::light(),
        });
        let file = settings.palette(true);
        assert_eq!(file.bubbles, BubbleStyle::Messages);
        assert_eq!(file.chat, Palette::light().chat);
    }

    #[test]
    fn unhex_reads_pairs_and_refuses_anything_else() {
        assert_eq!(unhex("00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(unhex(""), Some(Vec::new()));
        assert_eq!(unhex("abc"), None, "odd length");
        assert_eq!(unhex("zz"), None);
        // Four bytes, but "é" would be cut in half by the second pair.
        assert_eq!(unhex("aéa"), None);
        assert_eq!(unhex("éé"), None);
    }

    #[test]
    fn swipes_default_without_a_setting_and_ignore_a_choice_out_of_place() {
        let swipes: Swipes = serde_json::from_str(r#"{"chat_left":"close_chat"}"#).unwrap();
        assert_eq!(swipes.get(SwipeSlot::ChatLeft), SwipeAction::CloseChat);
        assert_eq!(swipes.get(SwipeSlot::ListLeft), SwipeAction::ToggleArchive);
        let mut swipes = Swipes::default();
        swipes.set(SwipeSlot::ListRight, SwipeAction::Reply);
        assert_eq!(swipes.get(SwipeSlot::ListRight), SwipeAction::None);
        for slot in SwipeSlot::ALL {
            assert!(slot.choices().contains(&Swipes::default().get(slot)));
        }
    }

    /// A file saved while the Halloween look was on loads the classic one:
    /// its doodles, its sounds and the accent ink it brought, and the look
    /// itself is not written back.
    #[test]
    fn a_file_from_halloween_loads_the_classic_look() {
        let (settings, stored) = load_from(
            r#"{"version":4,"halloween":true,"halloween_parts":{"colors":true},
                "doodle_style":"halloween","doodle_color":"accent",
                "message_sound":"spooky","mention_sound":"witching"}"#,
        );
        assert_eq!(settings.doodle_style, DoodleStyle::Classic);
        assert_eq!(settings.doodle_color, DoodleColor::Gray);
        assert_eq!(settings.message_sound, NotificationSound::Receive);
        assert_eq!(settings.mention_sound, NotificationSound::Alert);
        assert!(stored.get("halloween").is_none());
        assert!(stored.get("halloween_parts").is_none());
        // Accent ink chosen without Halloween stays.
        let (settings, _) = load_from(r#"{"version":4,"doodle_color":"accent"}"#);
        assert_eq!(settings.doodle_color, DoodleColor::Accent);
    }

    #[test]
    fn earlier_bundled_sound_names_still_load() {
        let settings: Settings =
            serde_json::from_str(r#"{"message_sound":"chime","mention_sound":"ripple"}"#).unwrap();
        assert_eq!(settings.message_sound, NotificationSound::Receive);
        assert_eq!(settings.mention_sound, NotificationSound::Alert);
    }

    #[test]
    fn the_former_group_sound_gives_way_to_mentions_and_quiet_groups() {
        // Group sound used to play for every group message; it is dropped,
        // and groups follow the message sound until they are silenced.
        let settings: Settings =
            serde_json::from_str(r#"{"message_sound":"system","group_sound":"none"}"#).unwrap();
        assert_eq!(settings.message_sound, NotificationSound::System);
        assert_eq!(settings.mention_sound, NotificationSound::Alert);
        assert!(settings.group_sounds);
    }

    /// Settings written before the font could be chosen use the current
    /// default; explicit choices are saved by name.
    #[test]
    fn every_font_is_saved_by_a_name_it_reads_back() {
        for font in FontChoice::ALL {
            let saved = serde_json::to_value(Settings {
                font,
                ..Settings::default()
            })
            .unwrap();
            let read: Settings = serde_json::from_value(saved).unwrap();
            assert_eq!(read.font, font, "{}", font.label());
        }
    }

    #[test]
    fn the_font_defaults_to_plus_jakarta_sans_and_is_saved_by_name() {
        let older: Settings = serde_json::from_str(r#"{"theme":"light"}"#).unwrap();
        assert_eq!(older.font, FontChoice::PlusJakartaSans);
        let chosen: Settings = serde_json::from_str(r#"{"font":"inter"}"#).unwrap();
        assert_eq!(chosen.font, FontChoice::Inter);
        let saved = serde_json::to_value(&chosen).unwrap();
        assert_eq!(saved["font"], "inter");
    }

    /// The Messages theme is saved by name, and palettes cached before
    /// bubble styles existed keep WhatsApp's bubbles.
    #[test]
    fn messages_theme_round_trips_and_old_palettes_keep_whatsapp_bubbles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut settings = Settings::default();
        settings.set_theme(ThemeChoice::Messages);
        settings.save(&path).unwrap();
        // Releases before Messages read the file, and see Follow system.
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["theme"], "system");
        assert_eq!(written["messages_theme"], true);
        assert_eq!(Settings::load(&path).legacy_theme(), ThemeChoice::Messages);
        // Follow system stays Follow system, without the mark.
        let mut system = Settings::default();
        system.set_theme(ThemeChoice::System);
        system.save(&path).unwrap();
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("messages_theme")
        );
        assert_eq!(Settings::load(&path).legacy_theme(), ThemeChoice::System);
        // Files written by development builds before this still load.
        let parsed: Settings = serde_json::from_str(r#"{"theme":"messages"}"#).expect("parses");
        assert_eq!(parsed.legacy_theme, ThemeChoice::Messages);
        let mut cached = serde_json::to_value(crate::theme::Palette::dark()).unwrap();
        cached.as_object_mut().unwrap().remove("bubbles");
        let cached: crate::theme::Palette = serde_json::from_value(cached).unwrap();
        assert_eq!(cached.bubbles, crate::theme::BubbleStyle::WhatsApp);
    }

    /// A file from before chat themes keeps its look: its one theme becomes
    /// a chat theme, a mode and an accent, and an older release reading the
    /// file back finds the nearest theme it knows.
    #[test]
    fn the_accent_stays_when_the_theme_changes() {
        let mut settings = Settings {
            accent: Accent::Red,
            ..Settings::default()
        };
        settings.choose_chat_theme(ChatTheme::Dracula);
        assert_eq!(settings.accent, Accent::Red);
        assert_eq!(
            settings.palette(true),
            ChatTheme::Dracula.palette(true, Accent::Red)
        );
    }

    #[test]
    fn the_old_theme_menu_becomes_a_chat_theme_mode_and_accent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for (old, chat_theme, mode, accent) in [
            ("dark", ChatTheme::WhatsApp, Mode::Dark, Accent::Theme),
            ("light", ChatTheme::WhatsApp, Mode::Light, Accent::Theme),
            ("system", ChatTheme::Zeus, Mode::System, Accent::Theme),
            ("nothingdark", ChatTheme::Zeus, Mode::Dark, Accent::Theme),
            ("nothinglight", ChatTheme::Zeus, Mode::Light, Accent::Theme),
            ("purple", ChatTheme::Zeus, Mode::Dark, Accent::Purple),
        ] {
            std::fs::write(&path, format!(r#"{{"version":1,"theme":"{old}"}}"#)).unwrap();
            let settings = Settings::load(&path);
            assert_eq!(
                (settings.chat_theme, settings.mode, settings.accent),
                (chat_theme, mode, accent),
                "{old}"
            );
            assert_eq!(settings.version, SETTINGS_VERSION);
            settings.save(&path).unwrap();
            let written: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(written["theme"], old);
        }
        // A ported theme reads as Zeus's own in an older release, and comes
        // back as itself.
        let settings = Settings {
            chat_theme: ChatTheme::Dracula,
            mode: Mode::Light,
            blur: false,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["theme"], "nothinglight");
        let loaded = Settings::load(&path);
        assert_eq!(loaded.chat_theme, ChatTheme::Dracula);
        assert_eq!(loaded.mode, Mode::Light);
        assert!(!loaded.blur);
        assert!(!loaded.vibrant_window());
    }

    #[test]
    fn a_beta_channel_moves_to_stable() {
        let (beta, _) = load_from(r#"{"version":4,"update_channel":"beta"}"#);
        assert_eq!(beta.update_channel, crate::updates::Channel::Stable);
        assert_eq!(beta.version, SETTINGS_VERSION);
        let (fresh, _) = load_from("{}");
        assert!(
            !fresh.split_view && !fresh.chat_bubbles && !fresh.scheduled_messages,
            "experiments start off"
        );
    }

    #[test]
    fn blur_off_becomes_solid_glass() {
        let (off, _) = load_from(r#"{"version":3,"blur":false}"#);
        assert_eq!(off.glass, 1.0);
        assert_eq!(off.glass_shown(), 1.0);
        let (on, _) = load_from(r#"{"version":3,"blur":true}"#);
        assert_eq!(on.glass, crate::backdrop::GLASS_DEFAULT);
        let mut chosen = on.clone();
        chosen.set_glass(1.0);
        assert!(!chosen.blur, "older releases read Solid as Blur off");
        chosen.set_glass(0.0);
        assert!(chosen.blur);
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated() {
        let parsed: Settings =
            serde_json::from_str(r#"{"theme":"light","future_field":1}"#).expect("parses");
        assert_eq!(parsed.legacy_theme, ThemeChoice::Light);
        assert!(parsed.enter_sends);
        assert!(parsed.check_for_updates);
        assert!(parsed.download_updates_automatically);
        assert!(parsed.show_wallpaper);
        assert_eq!(parsed.wallpaper_color, WallpaperColor::Theme);
        assert!(parsed.pause_other_media);
        assert_eq!(parsed.window_width, None);
        assert_eq!(parsed.window_height, None);
        assert_eq!(parsed.window_x, None);
        assert_eq!(parsed.window_y, None);
        assert!(!parsed.window_maximized);
        assert!(!parsed.restore_last_chat);
    }

    #[test]
    fn hiding_call_buttons_defaults_off_and_round_trips() {
        assert!(!Settings::default().hide_call_buttons);
        let settings = Settings {
            hide_call_buttons: true,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(
            serde_json::from_str::<Settings>(&json)
                .unwrap()
                .hide_call_buttons
        );
        // Files written before the setting existed keep it off.
        let old = json.replace(",\"hide_call_buttons\":true", "");
        assert!(
            !serde_json::from_str::<Settings>(&old)
                .unwrap()
                .hide_call_buttons
        );
    }

    #[test]
    fn the_window_geometry_defaults_to_unset() {
        // Files written before the window was remembered open with the
        // default size.
        let settings = Settings::default();
        assert_eq!(
            settings.window_geometry(),
            fastframe_shell::window::Geometry::default()
        );
        let older: Settings = serde_json::from_str(r#"{"zoom":1.25}"#).unwrap();
        assert_eq!(
            older.window_geometry(),
            fastframe_shell::window::Geometry::default()
        );
        // Half a size or position is no size or position.
        let half = Settings {
            window_width: Some(1280.0),
            window_x: Some(100.0),
            ..Settings::default()
        };
        assert_eq!(
            half.window_geometry(),
            fastframe_shell::window::Geometry::default()
        );
    }

    /// The geometry fastframe-shell remembers lands in the settings' own
    /// fields and comes back from a saved file unchanged.
    #[test]
    fn the_window_geometry_round_trips_through_the_settings_file() {
        let geometry = fastframe_shell::window::Geometry {
            size: Some([1280.0, 800.0]),
            position: Some([100.0, 50.0]),
            maximized: true,
        };
        let mut remembered = Settings {
            zoom: 1.25,
            ..Settings::default()
        };
        remembered.set_window_geometry(geometry);
        assert_eq!(
            (
                remembered.window_width,
                remembered.window_height,
                remembered.window_x,
                remembered.window_y,
                remembered.window_maximized
            ),
            (Some(1280.0), Some(800.0), Some(100.0), Some(50.0), true)
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        remembered.save(&path).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded, remembered);
        assert_eq!(loaded.window_geometry(), geometry);

        // Without a position (Wayland) none is stored.
        remembered.set_window_geometry(fastframe_shell::window::Geometry {
            position: None,
            ..geometry
        });
        assert_eq!((remembered.window_x, remembered.window_y), (None, None));
    }

    fn load_from(contents: &str) -> (Settings, serde_json::Value) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, contents).unwrap();
        let settings = Settings::load(&path);
        settings.save(&path).unwrap();
        let stored = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        (settings, stored)
    }

    /// A file from before the setup existed belongs to someone already set
    /// up; only a new installation, with no file, opens on the setup, and a
    /// setup left half way stays to be finished.
    #[test]
    fn only_a_new_installation_opens_on_the_setup() {
        assert!(!Settings::default().setup_done);
        let (settings, stored) = load_from(r#"{"version":4}"#);
        assert!(settings.setup_done);
        assert_eq!(stored["setup_done"], serde_json::json!(true));
        let (settings, _) = load_from(r#"{"version":4,"setup_done":false}"#);
        assert!(!settings.setup_done);
    }

    #[test]
    fn the_mention_trigger_defaults_to_at_and_round_trips() {
        let (old, _) = load_from(r#"{"enter_sends":true}"#);
        assert_eq!(old.mention_trigger, MentionTrigger::At);
        let chosen = Settings {
            mention_trigger: MentionTrigger::Slash,
            ..Settings::default()
        };
        let saved = serde_json::to_string(&chosen).unwrap();
        assert!(saved.contains(r#""mention_trigger":"slash""#), "{saved}");
        let read: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.mention_trigger, MentionTrigger::Slash);
    }

    #[test]
    fn every_trigger_also_accepts_at() {
        for trigger in MentionTrigger::ALL {
            assert!(trigger.starts_mention('@'));
            assert!(trigger.starts_mention(trigger.character()));
            assert!(
                !trigger.starts_mention('a'),
                "letters never start a mention"
            );
            assert!(
                !trigger.starts_mention(':'),
                "colon stays the emoji trigger"
            );
        }
        assert!(!MentionTrigger::At.starts_mention('/'));
        assert!(MentionTrigger::Slash.starts_mention('/'));
    }

    #[test]
    fn removed_settings_are_ignored_and_dropped_on_save() {
        let (settings, stored) = load_from(
            r#"{"enter_sends":false,"label_chips":true,"show_sender_pictures":true,
                "names_from_contacts":false,"collapse_chat_list":false,
                "save_contacts_to_phone":false,"keep_chat_list_position":true}"#,
        );
        assert!(!settings.enter_sends, "the rest of the file still loads");
        assert!(
            !settings.save_contacts_to_phone,
            "the old switch starts the new-contact box"
        );
        for key in [
            "label_chips",
            "show_sender_pictures",
            "names_from_contacts",
            "collapse_chat_list",
            "pause_media_while_recording",
            "pause_media_while_playing",
            "keep_chat_list_position",
        ] {
            assert!(stored.get(key).is_none(), "{key} is dropped on save");
        }
        assert_eq!(stored["pause_other_media"], true);
    }

    #[test]
    fn the_two_media_pause_switches_merge_into_one() {
        let merged = |contents: &str| {
            let (settings, stored) = load_from(contents);
            assert!(stored.get("pause_media_while_recording").is_none());
            assert!(stored.get("pause_media_while_playing").is_none());
            settings.pause_other_media
        };
        assert!(merged(
            r#"{"pause_media_while_recording":true,"pause_media_while_playing":true}"#
        ));
        assert!(!merged(
            r#"{"pause_media_while_recording":false,"pause_media_while_playing":true}"#
        ));
        assert!(!merged(
            r#"{"pause_media_while_recording":true,"pause_media_while_playing":false}"#
        ));
        assert!(!merged(r#"{"pause_media_while_playing":false}"#));
        assert!(merged(r#"{"pause_media_while_recording":true}"#));
        assert!(merged("{}"), "on by default");
        assert!(!merged(r#"{"pause_other_media":false}"#));
    }

    #[test]
    fn damaged_theme_cache_does_not_discard_other_settings() {
        let settings: Settings = serde_json::from_str(r#"{"custom_theme":"mine.json","custom_theme_cache":{"damaged":true},"enter_sends":false}"#).unwrap();
        assert!(!settings.enter_sends);
        assert!(settings.custom_theme_cache.is_none());
        assert_eq!(settings.custom_theme.as_deref(), Some("mine.json"));
    }

    #[test]
    fn round_trips_through_disk() {
        let dir = std::env::temp_dir().join(format!("zapfast-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let settings = Settings {
            zoom: 1.25,
            enter_sends: false,
            voice_speed: 1.5,
            pause_other_media: false,
            interface_language: Some(crate::i18n::Locale::German),
            message_sound: NotificationSound::None,
            mention_sound: NotificationSound::Custom("/sounds/ding.wav".into()),
            group_sounds: false,
            ..Settings::default()
        };
        settings.save(&path).expect("saves");
        assert_eq!(Settings::load(&path), settings);
        assert!(
            std::fs::read_to_string(&path)
                .expect("reads")
                .contains(r#""interface_language": "de""#),
            "the language keeps its stable serde name"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_locked_chat_verifier_is_salted_and_rejects_other_codes() {
        let mut settings = Settings::default();
        settings.set_chat_lock_code(Some(" 1234 "));
        assert!(settings.verifies_chat_lock_code("1234"));
        assert!(!settings.verifies_chat_lock_code("1235"));
        assert!(!settings.verifies_chat_lock_code(""));
        let first = settings.chat_lock_code_hash.clone();
        settings.set_chat_lock_code(Some("1234"));
        // A fresh salt every time, so the same code never stores the same value.
        assert_ne!(first, settings.chat_lock_code_hash);
        assert!(settings.verifies_chat_lock_code("1234"));
        settings.set_chat_lock_code(None);
        assert!(!settings.verifies_chat_lock_code("1234"));
    }

    #[test]
    fn legacy_locked_chat_code_is_rewritten_as_a_verifier() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"chat_lock_code":"1234"}"#).unwrap();
        let settings = Settings::load(&path);
        assert!(settings.verifies_chat_lock_code("1234"));
        // The random hex verifier may contain "1234" by chance, so check
        // fields rather than searching the file for the digits.
        let stored: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(stored.get("chat_lock_code").is_none());
        let verifier = stored["chat_lock_code_hash"].as_str().unwrap();
        assert_ne!(verifier.trim(), "1234");
        assert!(verifier.contains('$'));
    }

    #[test]
    fn wallpaper_palette_contains_the_official_colours() {
        // WhatsApp's 28 light and 21 dark colours, after the theme's own.
        assert_eq!(WallpaperColor::LIGHT.len(), 29);
        assert_eq!(WallpaperColor::DARK.len(), 22);
        assert_eq!(WallpaperColor::LIGHT[0], WallpaperColor::Theme);
        assert_eq!(WallpaperColor::DARK[0], WallpaperColor::Theme);
        assert_eq!(WallpaperColor::Beige.rgb(), Some([245, 240, 234]));
        assert_eq!(WallpaperColor::Black.rgb(), Some([22, 23, 23]));
        assert_eq!(WallpaperColor::WillowBrook.label(), "Willow Brook");
    }

    #[test]
    fn the_theme_wallpaper_is_the_palettes_chat_colour() {
        use crate::theme::Palette;
        let settings = Settings::default();
        assert_eq!(settings.wallpaper_color, WallpaperColor::Theme);
        assert_eq!(settings.dark_wallpaper_color, WallpaperColor::Theme);
        let light = Palette::light();
        let dark = Palette::dark();
        assert_eq!(settings.wallpaper_background(&light), light.chat);
        assert_eq!(settings.wallpaper_background(&dark), dark.chat);
        let mut custom = Palette::dark();
        custom.chat = egui::Color32::from_rgb(30, 30, 46);
        assert_eq!(settings.wallpaper_background(&custom), custom.chat);
        // A fixed colour ignores the palette.
        let chosen = Settings {
            dark_wallpaper_color: WallpaperColor::Nordic,
            ..Settings::default()
        };
        assert_eq!(
            chosen.wallpaper_background(&custom),
            egui::Color32::from_rgb(15, 36, 36)
        );
        assert_eq!(chosen.wallpaper_background(&light), light.chat);
    }

    /// Saves handed to the file writer write the same files `save` does,
    /// once the writer is flushed.
    #[test]
    fn saves_through_the_writer_land_after_a_flush() {
        let dir = tempfile::tempdir().unwrap();
        let files = fastframe_file::Writer::new();
        let mut settings = Settings {
            check_for_updates: false,
            ..Settings::default()
        };
        settings.set_theme(ThemeChoice::Messages);
        let settings_path = dir.path().join("settings.json");
        settings.save_to(&files, &settings_path).unwrap();
        let account = AccountSettings {
            history_prefetch: true,
            ..AccountSettings::default()
        };
        let account_path = dir.path().join("accounts").join("2").join("settings.json");
        account.save_to(&files, &account_path).unwrap();
        let mut roster = AccountRoster::default();
        roster.allocate();
        let roster_path = dir.path().join("accounts.json");
        roster.save_to(&files, &roster_path).unwrap();

        assert!(files.flush(std::time::Duration::from_secs(10)));
        assert_eq!(Settings::load(&settings_path), settings);
        assert_eq!(AccountSettings::load(&account_path), account);
        assert_eq!(AccountRoster::load(&roster_path).unwrap(), roster);
    }

    #[test]
    fn version_six_update_switches_load_on() {
        let (settings, stored) = load_from(
            r#"{"version":6,"check_for_updates":false,"download_updates_automatically":false}"#,
        );
        assert!(settings.check_for_updates);
        assert!(settings.download_updates_automatically);
        assert_eq!(stored["version"], SETTINGS_VERSION);
    }

    #[test]
    fn the_old_default_wallpaper_colours_become_the_theme_once() {
        let (settings, stored) =
            load_from(r#"{"wallpaper_color":"beige","dark_wallpaper_color":"black"}"#);
        assert_eq!(settings.wallpaper_color, WallpaperColor::Theme);
        assert_eq!(settings.dark_wallpaper_color, WallpaperColor::Theme);
        assert_eq!(stored["version"], SETTINGS_VERSION);
        assert_eq!(stored["wallpaper_color"], "theme");

        // Chosen colours survive the migration.
        let (settings, _) =
            load_from(r#"{"wallpaper_color":"cruise","dark_wallpaper_color":"nordic"}"#);
        assert_eq!(settings.wallpaper_color, WallpaperColor::Cruise);
        assert_eq!(settings.dark_wallpaper_color, WallpaperColor::Nordic);
        let (settings, _) =
            load_from(r#"{"wallpaper_color":"beige","dark_wallpaper_color":"tiber"}"#);
        assert_eq!(settings.wallpaper_color, WallpaperColor::Theme);
        assert_eq!(settings.dark_wallpaper_color, WallpaperColor::Tiber);

        // Once migrated, choosing Beige or Black again sticks.
        let (settings, _) =
            load_from(r#"{"version":1,"wallpaper_color":"beige","dark_wallpaper_color":"black"}"#);
        assert_eq!(settings.wallpaper_color, WallpaperColor::Beige);
        assert_eq!(settings.dark_wallpaper_color, WallpaperColor::Black);

        // A current file round-trips unchanged, image path included.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let chosen = Settings {
            wallpaper_color: WallpaperColor::Beige,
            dark_wallpaper_color: WallpaperColor::Black,
            wallpaper_image: Some(dir.path().join("wallpaper.png")),
            ..Settings::default()
        };
        chosen.save(&path).unwrap();
        assert_eq!(Settings::load(&path), chosen);
        assert_eq!(
            Settings::load(&path),
            chosen,
            "loading again changes nothing"
        );
    }

    #[test]
    fn a_hand_edited_account_id_cannot_leave_the_accounts_folder() {
        use crate::model::AccountId;
        assert!(AccountId::is_safe("1"));
        assert!(AccountId::is_safe("12"));
        assert!(!AccountId::is_safe(""));
        assert!(!AccountId::is_safe("0"));
        assert!(!AccountId::is_safe("01"));
        assert!(!AccountId::is_safe(".."));
        assert!(!AccountId::is_safe("/tmp"));
        assert!(!AccountId::is_safe("1/../etc"));
    }

    #[test]
    fn a_roster_drops_unsafe_ids() {
        let mut roster = AccountRoster {
            next_id: 4,
            active: "../etc".into(),
            order: vec!["1".into(), "..".into(), "/tmp".into()],
        };
        roster.sanitize();
        assert_eq!(roster.order, ["1".to_string()]);
        assert_eq!(roster.active, "1");
        assert!(roster.next_id > 1);
    }

    #[test]
    fn a_roster_keeps_the_first_copy_of_a_repeated_id() {
        let mut roster = AccountRoster {
            next_id: 3,
            active: "1".into(),
            order: vec!["1".into(), "1".into(), "2".into()],
        };
        roster.sanitize();
        assert_eq!(roster.order, ["1".to_string(), "2".to_string()]);
    }

    #[test]
    fn a_broken_roster_file_does_not_become_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.json");
        std::fs::write(&path, "{").unwrap();
        assert!(AccountRoster::load(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    }

    #[test]
    fn allocating_an_account_advances_the_roster() {
        let mut roster = AccountRoster::default();
        assert_eq!(roster.order, ["1".to_string()]);
        let second = roster.allocate();
        assert_eq!(second.as_str(), "2");
        assert_eq!(roster.next_id, 3);
        assert_eq!(roster.active, "2");
        assert_eq!(roster.order, ["1".to_string(), "2".to_string()]);
    }

    #[test]
    fn a_missing_roster_file_starts_with_the_first_account() {
        let dir = tempfile::tempdir().unwrap();
        let roster = AccountRoster::load(&dir.path().join("accounts.json")).unwrap();
        assert_eq!(roster, AccountRoster::default());
    }
}

#[cfg(test)]
mod giphy_tests {
    use super::*;

    #[test]
    fn the_users_key_wins_and_is_trimmed() {
        let settings = Settings {
            giphy_key: "  abc  ".into(),
            ..Settings::default()
        };
        assert_eq!(settings.effective_giphy_key().as_deref(), Some("abc"));
    }

    #[test]
    fn without_a_key_of_their_own_the_built_in_one_is_used() {
        let settings = Settings {
            giphy_key: "   ".into(),
            ..Settings::default()
        };
        let expected = BUILT_IN_GIPHY_KEY
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned);
        assert_eq!(settings.effective_giphy_key(), expected);
    }

    #[test]
    fn notification_limits_are_off_unless_saved() {
        let settings: AccountSettings = serde_json::from_str(r#"{"notifications":true}"#).unwrap();
        assert_eq!(settings.limit_notifications, NotificationLimit::Off);
        let saved = AccountSettings {
            limit_notifications: NotificationLimit::Group,
            ..AccountSettings::default()
        };
        let again: AccountSettings =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(again, saved);
    }

    #[test]
    fn a_notification_limit_names_the_chats_it_applies_to() {
        for (limit, direct, group) in [
            (NotificationLimit::Off, false, false),
            (NotificationLimit::Direct, true, false),
            (NotificationLimit::Group, false, true),
            (NotificationLimit::Both, true, true),
        ] {
            assert_eq!(limit.applies(false), direct, "{limit:?} for direct chats");
            assert_eq!(limit.applies(true), group, "{limit:?} for groups");
        }
    }
}

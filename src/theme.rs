//! Colors, typography, icons, and base widgets.
//!
//! The UI uses Inter's font weights and Lucide icons. [`Palette`] holds all
//! light and dark theme colors.

use egui::{Color32, CornerRadius, Response, Sense, Stroke, Vec2};

/// A local JSON palette, known by its filename in the themes directory.
pub type CustomTheme = fastframe_theme::CustomTheme<Palette>;

/// The palettes Settings offers: local files, the shared presets, and on
/// Linux the live Omarchy palette.
pub type Catalog = fastframe_theme::Catalog<Palette>;

/// What a normal launch adds to the catalogue. Demos and tests leave it out
/// and stay isolated from the desktop and its files.
pub const DESKTOP_THEMES: fastframe_theme::DesktopThemes = fastframe_theme::DesktopThemes {
    slug: "zapfast",
    omarchy_template: include_str!("../contrib/omarchy/zapfast.json.tpl"),
    // Every template ZapFast shipped before, so an untouched copy installed
    // by an older release is replaced with the current one.
    omarchy_previous_templates: &[include_str!(
        "../contrib/omarchy/previous/zapfast-1.json.tpl"
    )],
    presets: true,
};

/// The shared palettes, as ZapFast reads them.
pub fn presets() -> impl Iterator<Item = CustomTheme> {
    fastframe_theme::presets::themes::<Palette>()
}

/// What the theme setting says under it while the catalogue loads or when
/// something went wrong.
pub fn theme_status(status: fastframe_theme::Status) -> &'static str {
    use fastframe_theme::{Problem, Status};
    match status {
        Status::Loading => "Loading local themes…",
        Status::SelectedUnavailable => {
            "The selected theme is unavailable. Keeping the last usable appearance. See the log for details."
        }
        Status::Problem(Problem::Unreadable) => {
            "The themes folder could not be read. See the log for details."
        }
        Status::Problem(Problem::TooManyEntries) => {
            "The themes folder has more than 512 entries. Keep fewer files there to list the custom palettes."
        }
        Status::Problem(Problem::TooManyThemes) => {
            "Only 128 custom palettes can be listed. Keep fewer JSON files in the themes folder to see the rest."
        }
        Status::Problem(Problem::OmarchyUnreadable) => {
            "The Omarchy palette could not be loaded. Keeping the last usable appearance. See the log for details."
        }
        Status::Problem(Problem::LoaderFailed | _) => {
            "Custom themes could not be loaded. Run zeus reload-themes to try again."
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Palette {
    pub dark: bool,
    pub window: Color32,
    pub panel: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub outline: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub dim: Color32,
    pub accent: Color32,
    /// Filled controls: buttons, switches, badges, the selected segment.
    /// WhatsApp light uses its own green here. Every other palette keeps
    /// `accent`. Older palette JSON omits it and then takes `accent`.
    pub accent_fill: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub overlay: Color32,
    pub shadow: Color32,
    /// Conversation background behind message bubbles.
    pub chat: Color32,
    /// Incoming message bubble.
    pub bubble_in: Color32,
    /// Outgoing message bubble.
    pub bubble_out: Color32,
    pub link: Color32,
    /// Read-receipt blue.
    pub read: Color32,
    /// How the conversation is laid out: its bubbles, header and replies.
    /// Neither palette files nor the copy of a palette cached in settings can
    /// set it; [`Palette::in_imessage_style`] gives any palette Messages'.
    #[serde(skip)]
    pub bubbles: BubbleStyle,
    /// Whose colours and glass these are, whatever `bubbles` says. The same
    /// as `bubbles` in a palette as it comes.
    #[serde(skip)]
    pub look: BubbleStyle,
    /// The built-in WhatsApp look: [`Palette::dark`] and [`Palette::light`],
    /// including after [`Palette::with_accent`]. A palette file, a cached
    /// copy, Zeus, Messages, and anything that starts from those two as a
    /// base leave it false. Stored palettes cannot set it.
    #[serde(skip)]
    pub whatsapp: bool,
}

/// The shape of message bubbles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BubbleStyle {
    /// Softly rounded, lifted by a shadow, with a tail at the top of a run.
    #[default]
    WhatsApp,
    /// As macOS Messages draws them: rounder, flat, with a curled tail under
    /// the last message of a run.
    Messages,
    /// Translucent grouped bubbles with a restrained blue outgoing tint.
    Nothing,
}

/// A palette as stored. `accent_fill` arrived after the first palette files,
/// so a copy without it takes `accent`. `bubbles` and `whatsapp` stay out of
/// the file, as on [`Palette`].
#[derive(serde::Deserialize)]
struct StoredPalette {
    dark: bool,
    window: Color32,
    panel: Color32,
    surface: Color32,
    surface_hover: Color32,
    surface_active: Color32,
    outline: Color32,
    text: Color32,
    secondary: Color32,
    dim: Color32,
    accent: Color32,
    #[serde(default)]
    accent_fill: Option<Color32>,
    accent_hover: Color32,
    on_accent: Color32,
    danger: Color32,
    warning: Color32,
    overlay: Color32,
    shadow: Color32,
    chat: Color32,
    bubble_in: Color32,
    bubble_out: Color32,
    link: Color32,
    read: Color32,
    #[serde(skip)]
    bubbles: BubbleStyle,
    #[serde(skip)]
    whatsapp: bool,
}

impl<'de> serde::Deserialize<'de> for Palette {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        StoredPalette::deserialize(deserializer).map(Self::from)
    }
}

impl From<StoredPalette> for Palette {
    fn from(stored: StoredPalette) -> Self {
        Self {
            dark: stored.dark,
            window: stored.window,
            panel: stored.panel,
            surface: stored.surface,
            surface_hover: stored.surface_hover,
            surface_active: stored.surface_active,
            outline: stored.outline,
            text: stored.text,
            secondary: stored.secondary,
            dim: stored.dim,
            accent: stored.accent,
            accent_fill: stored.accent_fill.unwrap_or(stored.accent),
            accent_hover: stored.accent_hover,
            on_accent: stored.on_accent,
            danger: stored.danger,
            warning: stored.warning,
            overlay: stored.overlay,
            shadow: stored.shadow,
            chat: stored.chat,
            bubble_in: stored.bubble_in,
            bubble_out: stored.bubble_out,
            link: stored.link,
            read: stored.read,
            bubbles: stored.bubbles,
            look: stored.bubbles,
            whatsapp: stored.whatsapp,
        }
    }
}

impl Palette {
    /// WhatsApp's dark theme as the macOS app draws it: a black chat, a grey
    /// list, grey incoming bubbles and deep green outgoing ones.
    pub fn dark() -> Self {
        Self {
            dark: true,
            window: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            panel: Color32::from_rgb(0x1e, 0x1e, 0x1e),
            surface: Color32::from_rgb(0x24, 0x26, 0x26),
            surface_hover: Color32::from_rgb(0x2a, 0x2a, 0x2a),
            surface_active: Color32::from_rgb(0x35, 0x35, 0x35),
            outline: Color32::from_rgb(0x34, 0x34, 0x34),
            text: Color32::from_rgb(0xfa, 0xfa, 0xfa),
            // List preview, times and pin icons. They reach WCAG AA (4.5:1)
            // on the window, panel, surface and menu colours.
            secondary: Color32::from_rgb(0x95, 0x93, 0x93),
            dim: Color32::from_rgb(0x95, 0x93, 0x93),
            // The compose button. Near-black on it, as the plus is drawn.
            accent: Color32::from_rgb(0x51, 0xa7, 0x68),
            accent_fill: Color32::from_rgb(0x51, 0xa7, 0x68),
            accent_hover: Color32::from_rgb(0x70, 0xb7, 0x83),
            on_accent: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            danger: Color32::from_rgb(0xf1, 0x5c, 0x6d),
            warning: Color32::from_rgb(0xff, 0xd2, 0x79),
            overlay: Color32::from_rgb(0x24, 0x26, 0x26),
            shadow: Color32::from_black_alpha(140),
            chat: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            bubble_in: Color32::from_rgb(0x24, 0x26, 0x26),
            bubble_out: Color32::from_rgb(0x26, 0x4c, 0x39),
            link: Color32::from_rgb(0x70, 0xbb, 0xe6),
            read: Color32::from_rgb(0x68, 0xa4, 0xf6),
            bubbles: BubbleStyle::WhatsApp,
            look: BubbleStyle::WhatsApp,
            whatsapp: true,
        }
    }

    /// A dark theme in the neutral greys of macOS, with bubbles shaped and
    /// coloured as a default Mac's Messages draws them: others' in its grey,
    /// yours in iMessage blue with white text, shaded down the view. The
    /// accent is the system blue, as on the Mac.
    pub fn messages() -> Self {
        Self {
            dark: true,
            window: Color32::from_rgb(0x1e, 0x1e, 0x1e),
            panel: Color32::from_rgb(0x2a, 0x2a, 0x2c),
            surface: Color32::from_rgb(0x36, 0x36, 0x38),
            surface_hover: Color32::from_rgb(0x3f, 0x3f, 0x41),
            surface_active: Color32::from_rgb(0x4a, 0x4a, 0x4d),
            outline: Color32::from_rgb(0x3b, 0x3b, 0x3d),
            text: Color32::from_rgb(0xf5, 0xf5, 0xf7),
            secondary: Color32::from_rgb(0xb4, 0xb4, 0xb8),
            dim: Color32::from_rgb(0xa8, 0xa8, 0xad),
            // `NSColor.systemBlue` in Dark Aqua, lightening on hover to
            // Messages' own lighter blue, white on it as on the Mac.
            accent: Color32::from_rgb(0x00, 0x91, 0xff),
            accent_fill: Color32::from_rgb(0x00, 0x91, 0xff),
            accent_hover: Color32::from_rgb(0x40, 0x9c, 0xff),
            on_accent: Color32::WHITE,
            danger: Color32::from_rgb(0xff, 0x45, 0x3a),
            warning: Color32::from_rgb(0xff, 0xd6, 0x0a),
            overlay: Color32::from_rgb(0x2f, 0x2f, 0x31),
            shadow: Color32::from_black_alpha(150),
            chat: Color32::from_rgb(0x1e, 0x1e, 0x1e),
            bubble_in: MESSAGES_GRAY_DARK,
            bubble_out: MESSAGES_BLUE_DARK[0],
            link: Color32::from_rgb(0x64, 0xd2, 0xff),
            read: Color32::from_rgb(0x64, 0xd2, 0xff),
            bubbles: BubbleStyle::Messages,
            look: BubbleStyle::Messages,
            whatsapp: false,
        }
    }

    /// The Messages theme in macOS's light greys, with Messages' light grey
    /// and its light iMessage blue, white text on it.
    pub fn messages_light() -> Self {
        Self {
            dark: false,
            window: Color32::WHITE,
            panel: Color32::from_rgb(0xfc, 0xfc, 0xfd),
            surface: Color32::from_rgb(0xec, 0xec, 0xee),
            surface_hover: Color32::from_rgb(0xe3, 0xe3, 0xe5),
            surface_active: Color32::from_rgb(0xd6, 0xd6, 0xdb),
            outline: Color32::from_rgb(0xdd, 0xdd, 0xe1),
            text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
            secondary: Color32::from_rgb(0x5e, 0x5e, 0x63),
            dim: Color32::from_rgb(0x64, 0x64, 0x69),
            // `NSColor.systemBlue` in Aqua, deepening on hover to the
            // Mac's own deeper blue, `NSColor.linkColor`.
            accent: Color32::from_rgb(0x00, 0x88, 0xff),
            accent_fill: Color32::from_rgb(0x00, 0x88, 0xff),
            accent_hover: Color32::from_rgb(0x00, 0x68, 0xda),
            on_accent: Color32::WHITE,
            danger: Color32::from_rgb(0xd7, 0x00, 0x15),
            warning: Color32::from_rgb(0xa0, 0x5a, 0x00),
            overlay: Color32::WHITE,
            shadow: Color32::from_black_alpha(LIGHT_SHADOW_ALPHA),
            chat: Color32::WHITE,
            bubble_in: MESSAGES_GRAY_LIGHT,
            bubble_out: MESSAGES_BLUE_LIGHT[0],
            link: Color32::from_rgb(0x00, 0x66, 0xcc),
            read: Color32::from_rgb(0x00, 0x66, 0xcc),
            bubbles: BubbleStyle::Messages,
            look: BubbleStyle::Messages,
            whatsapp: false,
        }
    }

    /// Nothing OS inspired near-black monochrome palette with restrained glass.
    pub fn nothing_dark() -> Self {
        let mut p = Self::dark();
        p.window = Color32::from_rgb(0x0c, 0x0c, 0x0c);
        p.panel = Color32::from_rgb(0x17, 0x17, 0x17);
        p.surface = Color32::from_rgb(0x26, 0x26, 0x26);
        p.surface_hover = Color32::from_rgb(0x33, 0x33, 0x33);
        p.surface_active = Color32::from_rgb(0x3f, 0x3f, 0x3f);
        p.outline = Color32::from_rgb(0x38, 0x38, 0x38);
        p.text = Color32::from_rgb(0xfa, 0xfa, 0xfa);
        p.secondary = Color32::from_rgb(0xc2, 0xc2, 0xc2);
        p.dim = Color32::from_rgb(0xa6, 0xa6, 0xa6);
        p.accent = Color32::from_rgb(0xf4, 0xf4, 0xf4);
        p.accent_fill = p.accent;
        p.accent_hover = Color32::WHITE;
        p.on_accent = Color32::from_rgb(0x12, 0x12, 0x12);
        p.overlay = Color32::from_rgb(0x1e, 0x1e, 0x1e);
        p.chat = Color32::from_rgb(0x11, 0x11, 0x11);
        p.bubble_in = Color32::from_rgb(0x2a, 0x2a, 0x2a);
        p.bubble_out = Color32::from_rgb(0x54, 0x54, 0x54);
        p.link = Color32::from_rgb(0xd6, 0xd6, 0xd6);
        p.read = Color32::from_rgb(0xd6, 0xd6, 0xd6);
        p.bubbles = BubbleStyle::Nothing;
        p.look = BubbleStyle::Nothing;
        // Copied from dark(). Drop the WhatsApp look.
        p.whatsapp = false;
        p
    }

    /// Nothing Dark with `rgb` as its accent: buttons, links, ticks, and
    /// own bubbles in a deep shade of it.
    pub fn nothing_tinted(rgb: [u8; 3]) -> Self {
        Self::nothing_dark().with_accent(rgb)
    }

    /// This palette with `rgb` as its accent: buttons and switches in it,
    /// links and ticks in a readable tint of it, and your own bubbles washed
    /// with it (a deep shade in a dark palette, a pale one in a light one)
    /// only as far as their text stays readable.
    pub fn with_accent(mut self, [r, g, b]: [u8; 3]) -> Self {
        if [r, g, b] == INK_ACCENT {
            return self.with_ink_accent().ensure_contrast(false);
        }
        let raw = Color32::from_rgb(r, g, b);
        // A grey, from Gray or the picker's row of greys, has no hue to
        // carry it, so it is held to the contrast text needs.
        let neutral = r.max(g).max(b) - r.min(g).min(b) <= 8;
        let accent = if self.dark {
            // A deep grey vanishes as text or a switch on a dark panel.
            readable_on(self.panel, raw, Color32::WHITE, 3.0)
        } else if neutral {
            // White labels on a grey button, as on the Light theme's black
            // ones: the grey deepens until they read (4.5:1).
            readable_on(Color32::WHITE, raw, Color32::BLACK, 4.5)
        } else {
            // A bright accent vanishes as text or a switch on white.
            readable_on(self.panel, raw, Color32::BLACK, 3.0)
        };
        self.accent = accent;
        self.accent_fill = accent;
        self.accent_hover = if self.dark {
            accent.lerp_to_gamma(Color32::WHITE, 0.2)
        } else {
            accent.lerp_to_gamma(Color32::BLACK, 0.15)
        };
        // Dark text on a light accent (yellow), white on the rest. On a grey
        // whichever reads better: a mid grey takes dark text, not white at
        // barely 3:1.
        let [r, g, b, _] = accent.to_array();
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        let ink = Color32::from_rgb(0x12, 0x12, 0x12);
        self.on_accent = if neutral {
            if contrast(Color32::WHITE, accent) >= contrast(ink, accent) {
                Color32::WHITE
            } else {
                ink
            }
        } else if luma > 150.0 {
            ink
        } else {
            Color32::WHITE
        };
        let mut wash = if self.dark { 0.45 } else { 0.25 };
        loop {
            self.bubble_out = self.bubble_in.lerp_to_gamma(raw, wash);
            if wash <= 0.1 || contrast(self.text, self.bubble_out) >= 4.5 {
                break;
            }
            wash -= 0.05;
        }
        let link = if self.dark {
            raw.lerp_to_gamma(Color32::WHITE, 0.35)
        } else {
            accent
        };
        self.link = readable_on(self.chat, link, self.text, 4.5);
        self.read = self.link;
        self.ensure_contrast(false)
    }

    /// This palette in ink black, [`crate::chat_themes::Accent::Black`]:
    /// your own bubbles black. A light palette draws its buttons, links and
    /// ticks black too, with white text on the bubbles
    /// ([`Palette::own_bubble_inverted`]). A dark one keeps its buttons
    /// near-white, as black would vanish on it, and its own bubbles go
    /// black under its light text.
    fn with_ink_accent(mut self) -> Self {
        if self.dark {
            self.accent = Color32::from_rgb(0xf4, 0xf4, 0xf4);
            self.accent_fill = self.accent;
            self.accent_hover = Color32::WHITE;
            self.on_accent = Color32::from_rgb(0x12, 0x12, 0x12);
            self.bubble_out = Color32::BLACK;
            self.link = readable_on(
                self.chat,
                Color32::from_rgb(0xd6, 0xd6, 0xd6),
                self.text,
                4.5,
            );
        } else {
            self.accent = Color32::from_rgb(0x0a, 0x0a, 0x0a);
            self.accent_fill = self.accent;
            self.accent_hover = Color32::from_rgb(0x36, 0x36, 0x36);
            self.on_accent = Color32::WHITE;
            self.bubble_out = Color32::from_rgb(0x16, 0x16, 0x16);
            self.link = readable_on(self.chat, self.accent, self.text, 4.5);
        }
        self.read = self.link;
        self
    }

    /// Whether your own bubbles are dark on a light palette, so what sits
    /// on them is drawn white: the Black accent's ink bubbles.
    pub fn own_bubble_inverted(&self) -> bool {
        !self.dark && contrast(self.text, self.bubble_out) < 3.0
    }

    /// Whether this is the Messages look in Apple's own iMessage blue, kept
    /// exactly as a Mac draws it (see `own_messages_bubbles_follow_apple`).
    fn apple_blue(&self) -> bool {
        self.look == BubbleStyle::Messages
            && (self.bubble_out == MESSAGES_BLUE_DARK[0]
                || self.bubble_out == MESSAGES_BLUE_LIGHT[0])
    }

    /// What your own Messages bubbles carry: white, or near-black on a light
    /// accent (yellow, a pale grey) where white would not read.
    fn messages_own_text(&self) -> Color32 {
        if contrast(Color32::WHITE, self.bubble_out) >= contrast(LABEL_INK, self.bubble_out) {
            Color32::WHITE
        } else {
            LABEL_INK
        }
    }

    /// This palette with every pairing it draws held to WCAG AA: body and
    /// secondary text at 4.5:1 on the window, the list, surfaces, menus and
    /// the chat, links at 4.5:1 on the chat, the accent and the danger red
    /// at 3:1 (icons and controls, WCAG 1.4.11), and the label on an accent
    /// button at 4.5:1, the button deepening (or lightening) under it. A
    /// colour already that far is left alone, so it changes only what fell
    /// short. `brand` keeps a look's own button colour: WhatsApp's green and
    /// the Mac's blue, drawn as those apps draw them.
    pub fn ensure_contrast(mut self, brand: bool) -> Self {
        let grounds = [
            self.window,
            self.panel,
            self.surface,
            self.overlay,
            self.chat,
        ];
        let lift = |color: Color32, toward: Color32, target: f32| {
            grounds.iter().fold(color, |color, ground| {
                readable_on(*ground, color, toward, target)
            })
        };
        let away = if self.dark {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        self.text = lift(self.text, away, 4.5);
        self.secondary = lift(self.secondary, self.text, 4.5);
        self.dim = lift(self.dim, self.text, 3.0);
        self.danger = lift(self.danger, away, 3.0);
        let accent = lift(self.accent, away, 3.0);
        if self.accent_fill == self.accent {
            self.accent_fill = accent;
        }
        self.accent = accent;
        self.link = readable_on(self.chat, self.link, self.text, 4.5);
        if !brand {
            // Deepen the button under white, lighten it under dark text.
            let behind = if contrast(self.on_accent, Color32::BLACK)
                > contrast(self.on_accent, Color32::WHITE)
            {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            self.accent_fill = readable_on(self.on_accent, self.accent_fill, behind, 4.5);
            self.accent_hover = readable_on(self.on_accent, self.accent_hover, behind, 4.5);
        }
        if self.look == BubbleStyle::Messages && !self.apple_blue() {
            // An accent of your own in Messages: white on it where white can
            // read, deepened until it does; otherwise dark text on it.
            let on = self.messages_own_text();
            let behind = if on == Color32::WHITE {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            self.bubble_out = readable_on(on, self.bubble_out, behind, 4.5);
        }
        self
    }

    /// Nothing OS inspired paper-white palette with translucent panels.
    pub fn nothing_light() -> Self {
        let mut p = Self::light();
        p.window = Color32::from_rgb(0xfa, 0xfa, 0xfa);
        p.panel = Color32::from_rgb(0xff, 0xff, 0xff);
        p.surface = Color32::from_rgb(0xf3, 0xf3, 0xf3);
        p.surface_hover = Color32::from_rgb(0xe9, 0xe9, 0xe9);
        p.surface_active = Color32::from_rgb(0xde, 0xde, 0xde);
        p.outline = Color32::from_rgb(0xe4, 0xe4, 0xe4);
        p.text = Color32::from_rgb(0x14, 0x14, 0x14);
        p.secondary = Color32::from_rgb(0x5e, 0x5e, 0x5e);
        p.dim = Color32::from_rgb(0x6b, 0x6b, 0x6b);
        p.accent = Color32::from_rgb(0x1a, 0x1a, 0x1a);
        p.accent_fill = p.accent;
        p.accent_hover = Color32::from_rgb(0x36, 0x36, 0x36);
        p.on_accent = Color32::WHITE;
        p.overlay = Color32::WHITE;
        p.chat = Color32::from_rgb(0xfa, 0xfa, 0xfa);
        p.bubble_in = Color32::WHITE;
        p.bubble_out = Color32::from_rgb(0xe9, 0xe9, 0xe9);
        p.link = Color32::from_rgb(0x35, 0x35, 0x35);
        p.read = Color32::from_rgb(0x35, 0x35, 0x35);
        p.bubbles = BubbleStyle::Nothing;
        p.look = BubbleStyle::Nothing;
        // Copied from light(). Drop the WhatsApp look.
        p.whatsapp = false;
        p
    }

    /// WhatsApp's light theme as the macOS app draws it: a white list, a warm
    /// chat, white incoming bubbles and green outgoing ones.
    pub fn light() -> Self {
        Self {
            dark: false,
            window: Color32::WHITE,
            panel: Color32::WHITE,
            surface: Color32::WHITE,
            surface_hover: Color32::from_rgb(0xf0, 0xf0, 0xf0),
            surface_active: Color32::from_rgb(0xe5, 0xe5, 0xe5),
            outline: Color32::from_rgb(0xe6, 0xe6, 0xe6),
            text: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            // List preview, times and pin icons. They reach WCAG AA (4.5:1)
            // on the window, panel, surface, chat and menu colours.
            secondary: Color32::from_rgb(0x6a, 0x6c, 0x6c),
            dim: Color32::from_rgb(0x6a, 0x6c, 0x6c),
            // Green text and icons on white. #51a768 is about 3:1 there, so
            // this is the nearest darker green that reaches 4.5:1. Filled
            // controls use `accent_fill`, WhatsApp's own green, with white
            // on it as the macOS app draws (about 2.97:1).
            accent: Color32::from_rgb(0x4a, 0x81, 0x64),
            accent_fill: Color32::from_rgb(0x51, 0xa7, 0x68),
            accent_hover: Color32::from_rgb(0x41, 0x72, 0x58),
            on_accent: Color32::WHITE,
            danger: Color32::from_rgb(0xea, 0x00, 0x38),
            warning: Color32::from_rgb(0xa0, 0x6b, 0x00),
            overlay: Color32::WHITE,
            shadow: Color32::from_black_alpha(LIGHT_SHADOW_ALPHA),
            chat: Color32::from_rgb(0xf4, 0xf1, 0xec),
            bubble_in: Color32::WHITE,
            bubble_out: Color32::from_rgb(0xe0, 0xfc, 0xd7),
            link: Color32::from_rgb(0x02, 0x63, 0xcb),
            read: Color32::from_rgb(0x35, 0x79, 0xf4),
            bubbles: BubbleStyle::WhatsApp,
            look: BubbleStyle::WhatsApp,
            whatsapp: true,
        }
    }

    /// The two ends of the gradient your own bubbles run through in the
    /// Messages style, top of the view to bottom: ChatKit draws them with a
    /// dynamic gradient (`CKUIBehavior.shouldUseDynamicGradient`, on for the
    /// Mac). [`Palette::bubble_out`] is the top, the lighter end, against
    /// which the text on the bubble is checked. Another theme's shade a
    /// little of their own colour, away from their text. `None` elsewhere.
    pub fn bubble_out_gradient(&self) -> Option<(Color32, Color32)> {
        (self.bubbles == BubbleStyle::Messages).then(|| {
            if self.look != BubbleStyle::Messages {
                let text = self.on_bubble(true).text;
                return if contrast(text, Color32::BLACK) > contrast(text, Color32::WHITE) {
                    let deeper = blend(self.bubble_out, Color32::BLACK, 0.12);
                    (self.bubble_out, deeper)
                } else {
                    let lighter = blend(self.bubble_out, Color32::WHITE, 0.2);
                    (lighter, self.bubble_out)
                };
            }
            let blue = if self.dark {
                MESSAGES_BLUE_DARK
            } else {
                MESSAGES_BLUE_LIGHT
            };
            // An accent of your own replaces the blue. Its deeper end comes
            // from the bubble's colour alone: inside a bubble (`on_bubble`)
            // the accent is the text's ink, which shaded every bubble to grey.
            let bottom = if self.bubble_out == blue[0] {
                blue[1]
            } else {
                deeper_shade(self.bubble_out, self.messages_own_text())
            };
            (self.bubble_out, bottom)
        })
    }

    /// Whether the palette draws glass: a frosted header and composer, glass
    /// pills and tints, on every platform. Zeus and Messages always do. The
    /// WhatsApp look does too until Glass is Solid, which gives back its
    /// solid header, composer and menus exactly as they were. Whether the
    /// desktop also shows through the window is [`Palette::shows_desktop`].
    pub fn vibrant(&self) -> bool {
        match self.look {
            BubbleStyle::Messages | BubbleStyle::Nothing => true,
            BubbleStyle::WhatsApp => crate::backdrop::glass() < 1.0,
        }
    }

    /// Whether the desktop may show through the window in this palette: only
    /// Zeus and Messages, whose windows have a material to take. WhatsApp's
    /// window stays opaque at every Glass, as it always was.
    pub fn shows_desktop(&self) -> bool {
        matches!(self.look, BubbleStyle::Messages | BubbleStyle::Nothing)
    }

    /// This palette with its conversation laid out as Messages lays it out:
    /// balloons with tails, the title in the middle, replies in threads. The
    /// colours, the glass and the lists stay the theme's own. Balloons lie
    /// flat, without the outline or shadow a theme may part them from the
    /// chat by, so others' take a grey where theirs is the chat's own colour,
    /// and yours the accent where they would then look like others'.
    pub fn in_imessage_style(mut self) -> Self {
        if self.bubbles == BubbleStyle::Messages {
            return self;
        }
        self.bubbles = BubbleStyle::Messages;
        if contrast(self.bubble_in, self.chat) < 1.1 {
            self.bubble_in = blend(self.chat, self.text, 0.09);
        }
        let apart = |a: u8, b: u8| a.abs_diff(b) > 12;
        let (own, theirs) = (self.bubble_out, self.bubble_in);
        if !(apart(own.r(), theirs.r()) || apart(own.g(), theirs.g()) || apart(own.b(), theirs.b()))
        {
            // Text reads on it as it is, or turns white where it is dark on
            // a light palette (see `own_bubble_inverted`).
            self.bubble_out = self.accent_fill;
            if !self.own_bubble_inverted() {
                let behind = if self.dark {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                };
                self.bubble_out = readable_on(self.text, self.bubble_out, behind, 4.5);
            }
        }
        self
    }

    /// The chat list's background. Over a window's material it only darkens
    /// it a little; without one, it is the panel's own colour.
    pub fn sidebar(&self) -> Color32 {
        if self.look == BubbleStyle::Nothing && crate::backdrop::active() {
            window_fill(self.panel, if self.dark { 210 } else { 230 })
        } else if self.shows_desktop() && crate::backdrop::active() {
            window_multiply(self.panel, SIDEBAR_TINT)
        } else {
            self.panel
        }
    }

    /// The navigation rail's background: the chat list's, one shade darker,
    /// so the two read as separate columns without a line between them. A
    /// translucent sidebar darkens the same way, with a little more of it
    /// opaque. WhatsApp's light rail is the cool grey strip along the left
    /// edge of the macOS app, which that shade of white does not land on.
    pub fn rail(&self) -> Color32 {
        if self.whatsapp && !self.dark {
            return Color32::from_rgb(0xe3, 0xe5, 0xe6);
        }
        self.shaded_rail(self.sidebar())
    }

    /// The chat list, the settings column and the gutter around the
    /// conversation card. WhatsApp's list is the panel, flat, as the macOS
    /// app draws it. Every other look keeps the rail colour those columns
    /// were filled with.
    pub fn column(&self) -> Color32 {
        if self.whatsapp {
            self.sidebar()
        } else {
            self.rail()
        }
    }

    /// The window's title bar where the system draws it (Windows): the rail
    /// as it is at Solid Glass, opaque whatever Glass says, so the bar is the
    /// same solid colour with the desktop showing through the window or not.
    pub fn titlebar(&self) -> Color32 {
        let shaded = if self.whatsapp {
            self.rail()
        } else {
            self.shaded_rail(self.panel)
        };
        let [r, g, b, _] = shaded.to_array();
        Color32::from_rgb(r, g, b)
    }

    /// `sidebar` one shade darker, as [`Palette::rail`] lays it.
    fn shaded_rail(&self, sidebar: Color32) -> Color32 {
        let shade = if self.dark {
            DARK_RAIL_SHADE
        } else {
            RAIL_SHADE
        };
        let keep = 1.0 - shade;
        let channel = |value: u8| (f32::from(value) * keep).round() as u8;
        Color32::from_rgba_premultiplied(
            channel(sidebar.r()),
            channel(sidebar.g()),
            channel(sidebar.b()),
            (f32::from(sidebar.a()) + (255.0 - f32::from(sidebar.a())) * shade).round() as u8,
        )
    }

    /// The conversation's background on a vibrant theme: mostly `color`,
    /// with a little of the material behind the window showing through.
    pub fn vibrant_chat(&self, color: Color32) -> Color32 {
        if !crate::backdrop::blur() {
            return color;
        }
        if self.look == BubbleStyle::Nothing {
            window_fill(color, if self.dark { 218 } else { 232 })
        } else {
            window_multiply(color, CHAT_TINT)
        }
    }

    /// The veil of a vibrant header over the frosted messages under it, a
    /// light one: its name and buttons sit on pills of their own.
    pub fn vibrant_header(&self, color: Color32) -> Color32 {
        // Without the frost under it, a thin veil leaves the messages
        // sharp under the title; it starts solid and eases out instead.
        if !crate::backdrop::blur() {
            return color;
        }
        if self.look == BubbleStyle::Nothing {
            return glass_fill(color, if self.dark { 184 } else { 210 });
        }
        // A light veil over dark content reads as fog where a dark one
        // reads as shade, so the light palette's is thinner.
        glass_multiply(
            color,
            if self.dark {
                HEADER_TINT
            } else {
                LIGHT_HEADER_TINT
            },
        )
    }

    /// A glass pill under a vibrant header's name or buttons: much more of
    /// `color` than the veil, so text on it reads over any picture.
    pub fn vibrant_pill(&self, color: Color32) -> Color32 {
        if !crate::backdrop::blur() {
            return color;
        }
        if self.look == BubbleStyle::Nothing {
            return glass_fill(color, if self.dark { 224 } else { 238 });
        }
        // White glass reads as an opaque box well before dark glass does.
        glass_multiply(
            color,
            if self.dark {
                PILL_TINT
            } else {
                LIGHT_PILL_TINT
            },
        )
    }

    /// A see-through tint of the text colour, for surfaces over a vibrant
    /// window's material: white in a dark palette and black in a light one,
    /// `strength` of the way to opaque, so the blur shows through.
    pub fn tint(&self, strength: f32) -> Color32 {
        let [r, g, b, _] = self.text.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(r, g, b, (strength * 255.0).round() as u8)
    }

    /// Glass: what floats over a vibrant conversation, such as the header's
    /// pills, the composer and the day chips.
    pub fn glass(&self) -> Color32 {
        self.vibrant_pill(self.chat)
    }

    /// The fill of a menu or dialog over frosted glass: see-through enough
    /// that the colours under it show, as iOS's menus let them; solid while
    /// Settings' Blur is off.
    pub fn menu_glass(&self) -> Color32 {
        self.frosted(self.overlay)
    }

    /// `color` thinned for a surface over frosted glass, or as it is while
    /// Settings' Blur is off.
    pub fn frosted(&self, color: Color32) -> Color32 {
        if !crate::backdrop::blur() {
            return color;
        }
        // White glass reads as an opaque box well before dark glass does,
        // so the light palettes keep more of their fill.
        glass_fill(color, if self.dark { 176 } else { 200 })
    }

    /// The faint edge around glass.
    pub fn glass_edge(&self) -> Stroke {
        Stroke::new(OUTLINE_STROKE, self.text.gamma_multiply(0.08))
    }

    /// The palette for the contents of a list's selected row. The Messages
    /// style fills that row with the accent, as macOS fills a sidebar's, so
    /// its words, badges and ticks turn to what reads on it. Elsewhere the
    /// row keeps the list's colours.
    pub fn selected_row(&self) -> Self {
        if self.look != BubbleStyle::Messages {
            return *self;
        }
        let (fill, on) = (self.accent_fill, self.on_accent);
        let soft = blend(on, fill, 0.15);
        Self {
            surface: blend(fill, on, 0.2),
            outline: blend(fill, on, 0.35),
            text: on,
            secondary: soft,
            dim: soft,
            accent: on,
            accent_fill: on,
            accent_hover: on,
            on_accent: fill,
            danger: on,
            link: on,
            read: on,
            ..*self
        }
    }

    /// The scroll bars' handles in the lists: the accent, or the system's
    /// grey in the Messages style.
    pub fn scroll_handle(&self) -> Color32 {
        if self.look == BubbleStyle::Messages {
            blend(self.chat, self.text, 0.45)
        } else {
            self.accent
        }
    }

    /// The palette for a message bubble's contents. Secondary and dim text,
    /// and the read ticks, move toward the text colour just far enough to
    /// stay readable on the bubble: a grey that reads on the panel can vanish
    /// on the outgoing bubble. Works for custom themes as well.
    pub fn on_bubble(&self, own: bool) -> Self {
        let fill = if own { self.bubble_out } else { self.bubble_in };
        // Buttons and icons inside a bubble tint it with the accent, which in
        // Messages is the bubble's own blue: draw them white on your own.
        let own_messages = own && self.look == BubbleStyle::Messages;
        // Light Messages draws your own bubble saturated, with white on it,
        // and so does the Black accent its ink bubbles.
        let ink = own && self.own_bubble_inverted();
        // An accent of your own in Messages carries white or, where white
        // would not read (yellow, a pale grey), near-black, in either mode.
        let accented = own_messages && !self.apple_blue();
        if (own_messages && !self.dark) || accented || ink {
            let on = if accented {
                self.messages_own_text()
            } else {
                Color32::WHITE
            };
            let soft = on.lerp_to_gamma(fill, 0.2);
            return Self {
                text: on,
                secondary: readable_on(fill, soft, on, 4.5),
                dim: readable_on(fill, soft, on, 4.5),
                link: on,
                read: on,
                // Cards inside the bubble wash it with the window colour,
                // and buttons tint it with the accent: darker blue and white
                // keep both visible under white text.
                window: if on != Color32::WHITE {
                    fill.lerp_to_gamma(Color32::WHITE, 0.45)
                } else if ink {
                    fill.lerp_to_gamma(Color32::WHITE, 0.14)
                } else {
                    fill.lerp_to_gamma(Color32::BLACK, 0.55)
                },
                accent: on,
                accent_fill: on,
                accent_hover: on,
                on_accent: fill,
                ..*self
            };
        }
        let (accent, on_accent) = if own_messages {
            (Color32::WHITE, fill)
        } else {
            (self.accent, self.on_accent)
        };
        Self {
            secondary: readable_on(fill, self.secondary, self.text, 4.5),
            dim: readable_on(fill, self.dim, self.text, 4.5),
            // Icons need 3:1 (WCAG 1.4.11).
            read: readable_on(fill, self.read, self.text, 3.0),
            accent,
            accent_fill: if own_messages {
                accent
            } else {
                self.accent_fill
            },
            accent_hover: if own_messages {
                accent
            } else {
                self.accent_hover
            },
            on_accent,
            // The palette's cyan all but vanishes on the blue; white, as in
            // the light palette and in Messages, stands out.
            link: if own_messages {
                Color32::WHITE
            } else {
                // A link that reads on the chat can fade on a tinted bubble.
                readable_on(fill, self.link, self.text, 4.5)
            },
            ..*self
        }
    }

    /// The soft shadow that lifts date chips, the composer and the message
    /// buttons off the wallpaper (message bubbles cast none): two points
    /// down with a short blur, a little denser than
    /// the palette's own shadow colour, so custom themes steer it. A shadow
    /// alone barely darkens a dark chat; [`Palette::raised_edge`] lights
    /// the top as well.
    pub fn bubble_shadow(&self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 0,
            color: denser(self.lift_shadow(), SHADOW_DENSITY),
        }
    }

    /// The shadow under a surface that floats over the window for a moment:
    /// menus, toasts, the emoji picker, and egui's own popups. Close and
    /// short: two points down, ten wide, at half the palette's shadow, so
    /// the surface reads as just above the window rather than ringed by a
    /// grey haze. The outline draws the edge; the shadow only lifts it.
    pub fn float_shadow(&self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: self.shadow.gamma_multiply(FLOAT_SHADOW_STRENGTH),
        }
    }

    /// The shadow under a small label held just over what it names, such as
    /// a message's time: close and soft, a point down and a few wide, at
    /// the faint strength of a bubble's lift rather than a menu's depth.
    pub fn tip_shadow(&self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            offset: [0, 1],
            blur: 4,
            spread: 0,
            color: denser(self.lift_shadow(), 0.6),
        }
    }

    /// The shadow under a message's menu, five layers cast by the same
    /// outline, nearest first: a tight, dense one where the menu all but
    /// touches the window, then ever lower, wider and fainter ones, each
    /// about twice as far and as soft as the last, out to a broad ambient
    /// shade. One shadow reads as a grey box around the menu; a stack like
    /// this falls off the way light does around a raised object, the
    /// layered shadows Josh Comeau ("Designing Beautiful Shadows in CSS")
    /// and Tobias Ahlin ("Smoother and sharper shadows with layered
    /// box-shadows") describe, and shadows.brumm.af generates. The
    /// palette's shadow colour gives the hue, so custom themes steer it,
    /// while the strengths are the recipe's own; a dark palette's are 1.6
    /// times as strong, since a dark window swallows a shadow. Paint the
    /// farthest first.
    pub fn menu_shadows(&self) -> [egui::epaint::Shadow; 5] {
        // Offset down, blur and spread in points, and the alpha in a light
        // palette.
        // Kept tight: the farthest layer reaches 24 points, not 32, and the
        // ambient ones are faint, so the menu sits on the window instead of
        // floating in a grey cloud.
        const LAYERS: [(i8, u8, u8, f32); 5] = [
            (1, 2, 0, 24.0),
            (2, 4, 0, 16.0),
            (3, 8, 0, 10.0),
            (6, 16, 0, 6.0),
            (10, 24, 0, 3.0),
        ];
        let [r, g, b, _] = self.shadow.to_srgba_unmultiplied();
        let strength = if self.dark { DARK_MENU_SHADOW } else { 1.0 };
        LAYERS.map(|(offset, blur, spread, alpha)| egui::epaint::Shadow {
            offset: [0, offset],
            blur,
            spread,
            color: Color32::from_rgba_unmultiplied(
                r,
                g,
                b,
                (alpha * strength).round().min(255.0) as u8,
            ),
        })
    }

    /// The faint light just inside a message menu's outline in a dark
    /// palette, where the shadow alone barely parts the menu from the
    /// window; none in a light one, whose outline and shadow do.
    pub fn menu_inner_edge(&self) -> Option<Stroke> {
        self.dark.then_some(Stroke::new(
            1.0,
            Color32::from_white_alpha(MENU_INNER_EDGE_ALPHA),
        ))
    }

    /// The deeper shadow under a modal surface that holds the window until
    /// it closes: dialogs, the update dialog, and the image preview.
    pub fn modal_shadow(&self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: self.shadow.gamma_multiply(MODAL_SHADOW_STRENGTH),
        }
    }

    /// The palette's shadow colour, no heavier than the light theme's: a
    /// dark palette's own shadow is meant for popups and menus, and under
    /// every bubble it weighed on an otherwise flat theme.
    pub fn lift_shadow(&self) -> Color32 {
        let [r, g, b, a] = self.shadow.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(r, g, b, a.min(LIGHT_SHADOW_ALPHA))
    }

    /// The faint light along the top edge of a raised surface of colour
    /// `fill`. In a dark theme the fill moves a little toward the text
    /// colour, so it follows every dark palette, mid-dark ones included; in
    /// a light one, where the text is dark, it moves toward white instead,
    /// which shows on tinted surfaces and vanishes on white ones.
    pub fn raised_edge(&self, fill: Color32) -> Color32 {
        if self.dark {
            fill.lerp_to_gamma(self.text, DARK_EDGE_TINT)
        } else {
            fill.lerp_to_gamma(Color32::WHITE, LIGHT_EDGE_TINT)
        }
    }

    /// Group-sender color derived from the avatar hue.
    pub fn sender(&self, hue: f32) -> Color32 {
        if self.dark {
            hsl(hue, 0.6, 0.68)
        } else {
            hsl(hue, 0.65, 0.38)
        }
    }

    /// Avatar background derived from the chat hue. WhatsApp uses a pale
    /// tint of that hue. Every other look keeps the saturated fill.
    pub fn avatar(&self, hue: f32) -> Color32 {
        let (saturation, lightness) = if self.whatsapp {
            // Sampled from the macOS app's placeholders. Light fills sit
            // near #f9e3da, #e0fcd7 and #d6e7fc. Dark fills sit near
            // #32231f, #1a342a and #112540.
            if self.dark {
                (0.25, 0.16)
            } else {
                (0.78, 0.91)
            }
        } else if self.dark {
            (0.38, 0.42)
        } else {
            (0.45, 0.62)
        };
        hsl(hue, saturation, lightness)
    }

    /// The person, group or initials on an avatar with no photo. WhatsApp
    /// draws a deeper shade of the same hue in light and a brighter one in
    /// dark. Every other look draws white.
    pub fn avatar_glyph(&self, hue: f32) -> Color32 {
        if !self.whatsapp {
            return Color32::WHITE;
        }
        // Light icons near #b65a38 and #2961c4. Dark icons near #ee9c7c
        // and #68a4f6.
        let (saturation, lightness) = if self.dark {
            (0.78, 0.69)
        } else {
            (0.40, 0.40)
        };
        hsl(hue, saturation, lightness)
    }
}

impl fastframe_theme::Palette for Palette {
    fn base(base: fastframe_theme::Base) -> Self {
        let mut palette = match base {
            fastframe_theme::Base::Dark => Self::dark(),
            fastframe_theme::Base::Light => Self::light(),
        };
        // A file starts here and then replaces colours. The look stays
        // with dark() and light() themselves.
        palette.whatsapp = false;
        palette
    }

    fn set(&mut self, name: &str, color: Color32) -> bool {
        match name {
            "window" => self.window = color,
            "panel" => self.panel = color,
            "surface" => self.surface = color,
            "surface_hover" => self.surface_hover = color,
            "surface_active" => self.surface_active = color,
            "outline" => self.outline = color,
            "text" => self.text = color,
            "secondary" => self.secondary = color,
            "dim" => self.dim = color,
            "accent" => {
                self.accent = color;
                self.accent_fill = color;
            }
            "accent_hover" => self.accent_hover = color,
            "on_accent" => self.on_accent = color,
            "danger" => self.danger = color,
            "warning" => self.warning = color,
            "overlay" => self.overlay = color,
            "shadow" => self.shadow = color,
            "chat" => self.chat = color,
            "bubble_in" => self.bubble_in = color,
            "bubble_out" => self.bubble_out = color,
            "link" => self.link = color,
            "read" => self.read = color,
            _ => return false,
        }
        true
    }

    /// Spotifast palettes share the sixteen interface colours. Derive the
    /// chat-only colours when importing one, while keeping explicit ZapFast
    /// overrides.
    fn derive(&mut self, given: &std::collections::BTreeSet<&str>) {
        // Import starts from dark() or light(). The file keeps colours,
        // not the built-in WhatsApp look.
        self.whatsapp = false;
        if given.contains("window") && !given.contains("chat") {
            self.chat = self.window;
        }
        // Bubbles stand a little further from the chat than the interface's
        // surfaces do, keeping text on them at 4.5:1 in every shared palette.
        if given.contains("surface") && !given.contains("bubble_in") {
            self.bubble_in = self.surface.lerp_to_gamma(self.text, 0.05);
        }
        if given.contains("accent") {
            if !given.contains("bubble_out") {
                self.bubble_out = self.surface.lerp_to_gamma(self.accent, 0.24);
            }
            if !given.contains("link") {
                self.link = self.accent;
            }
            if !given.contains("read") {
                self.read = self.accent;
            }
        }
        if given.contains("panel") && !given.contains("overlay") {
            self.overlay = self.panel;
        }
        // A file does not name this colour. Filled controls follow the
        // accent, so a light base does not keep WhatsApp's split.
        if !given.contains("accent_fill") {
            self.accent_fill = self.accent;
        }
    }
}

// Motion. Everything that moves takes one of three times and eases out on
// one curve, so the interface keeps a single pace. Closing is quicker than
// opening: a surface leaves the way it came, in `CLOSE` of the time, fading
// and shrinking to `CLOSE_SCALE`.
/// Seconds small controls take: hovers, presses, toggles, menus and popups.
pub const MOTION_QUICK: f32 = 0.14;
/// Seconds panels, dialogs and cards take, and what moves in the transcript.
pub const MOTION_PANEL: f32 = 0.22;
/// Seconds a change to the whole window takes, as a new chat theme.
pub const MOTION_SCREEN: f32 = 0.35;
/// The share of its opening time a surface takes to close.
pub const CLOSE: f32 = 0.7;
/// How far a closing surface shrinks, about its anchor.
pub const CLOSE_SCALE: f32 = 0.96;

/// The easing curve of things that arrive, [`crate::motion::Curve::ENTER`]:
/// quick to start, gliding in, no overshoot.
pub fn ease_out(t: f32) -> f32 {
    crate::motion::Curve::ENTER.at(t)
}

/// The curve of things that leave, [`crate::motion::Curve::EXIT`].
pub fn ease_in(t: f32) -> f32 {
    crate::motion::Curve::EXIT.at(t)
}

/// A toggle's progress, 0 to 1, on a critically damped spring that rests
/// after about `seconds` (see [`crate::motion::Spring::settling_in`]). A
/// change of `on` mid-move turns it round with the speed it has, so hovers
/// and presses let go of halfway never jump. At once while motion is
/// reduced ([`crate::motion::reduced`]: Settings' Motion, the system's
/// setting, or a screen reader attached).
pub fn animate(ctx: &egui::Context, id: egui::Id, on: bool, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return if on { 1.0 } else { 0.0 };
    }
    crate::motion::spring_to(
        ctx,
        id,
        if on { 1.0 } else { 0.0 },
        crate::motion::Spring::settling_in(f64::from(seconds)),
    )
}

/// Progress of something appearing, 0 to 1, from the first frame it is seen:
/// [`animate`] toward `true` that starts at 0. Call [`forget_motion`] once it
/// has gone, so its next appearance starts anew. Whole at once while motion
/// is reduced.
pub fn appear(ctx: &egui::Context, id: egui::Id, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }
    crate::motion::spring_from(
        ctx,
        id,
        1.0,
        0.0,
        crate::motion::Spring::settling_in(f64::from(seconds)),
    )
}

/// Makes the next [`appear`] or [`animate`] of `id` start from the beginning.
pub fn forget_motion(ctx: &egui::Context, id: egui::Id) {
    crate::motion::forget(ctx, id);
}

/// `seconds`, scaled by Settings' Motion ([`crate::motion::speed`]), or
/// none at all while motion is reduced (see [`crate::motion::reduced`]):
/// every animation takes its time through here.
pub fn motion_time(ctx: &egui::Context, seconds: f32) -> f32 {
    if crate::motion::reduced(ctx) {
        0.0
    } else {
        seconds * crate::motion::speed() as f32
    }
}

/// `ctx.animate_value_with_time` over [`motion_time`].
pub fn animate_value(ctx: &egui::Context, id: egui::Id, value: f32, seconds: f32) -> f32 {
    ctx.animate_value_with_time(id, value, motion_time(ctx, seconds))
}

/// How strong the tint of a field over a vibrant window is, and of a row
/// under the pointer and a selected one.
pub const TINT_FIELD: f32 = 0.08;
pub const TINT_HOVER: f32 = 0.06;
pub const TINT_SELECTED: f32 = 0.12;
// Messages' balloon colours, as ChatKit's asset catalogue defines them
// (`/System/iOSSupport/System/Library/PrivateFrameworks/ChatKit.framework/
// Resources/Assets.car`, macOS 27 build 26A428, `assetutil --info`) and
// `CKUITheme` resolves them for light and dark. Others' balloons are
// `gray_balloonColors`, flat. Your own are iMessage blue, `blue_balloonColors`
// (`CKBlueBalloonColor0` to `CKBlueBalloonColor1`) in their default
// appearances, as a Mac with default settings draws them. White text on
// them is Apple's choice and falls short of WCAG AA (about 1.9:1 at the
// light top, 3.3:1 at the dark bottom); see `own_messages_bubbles_follow_apple`.
/// Messages' grey for others' balloons in the light appearance.
pub const MESSAGES_GRAY_LIGHT: Color32 = Color32::from_rgb(0xe9, 0xe9, 0xeb);
/// Messages' grey for others' balloons in the dark appearance.
pub const MESSAGES_GRAY_DARK: Color32 = Color32::from_rgb(0x3b, 0x3b, 0x3d);
/// iMessage blue, top and bottom, in the light appearance.
pub const MESSAGES_BLUE_LIGHT: [Color32; 2] = [
    Color32::from_rgb(0x5a, 0xc8, 0xfa),
    Color32::from_rgb(0x00, 0x88, 0xff),
];
/// iMessage blue, top and bottom, in the dark appearance.
pub const MESSAGES_BLUE_DARK: [Color32; 2] = [
    Color32::from_rgb(0x40, 0x9c, 0xff),
    Color32::from_rgb(0x00, 0x91, 0xff),
];

/// How opaque a vibrant theme's header is over the messages under it.
const HEADER_TINT: f32 = 0.3;
/// The same in a light palette, where a veil over dark content reads as fog.
const LIGHT_HEADER_TINT: f32 = 0.2;
/// How opaque the glass pills under a vibrant header's name and buttons are.
const PILL_TINT: f32 = 0.72;
/// The same in a light palette.
const LIGHT_PILL_TINT: f32 = 0.5;
/// How opaque a vibrant theme's conversation background is.
const CHAT_TINT: f32 = 0.82;
/// How much of the panel colour tints a vibrant sidebar.
const SIDEBAR_TINT: f32 = 0.35;
/// How much black the rail lays over the chat list's colour in a light
/// palette.
const RAIL_SHADE: f32 = 0.025;
/// The same in a dark palette, whose panel is already near black.
const DARK_RAIL_SHADE: f32 = 0.22;
/// How much denser than the palette's shadow colour a bubble's shadow is.
const SHADOW_DENSITY: f32 = 1.04;
/// How much of the palette's shadow colour a floating surface casts.
const FLOAT_SHADOW_STRENGTH: f32 = 0.5;
/// How much of the palette's shadow colour a modal surface casts.
const MODAL_SHADOW_STRENGTH: f32 = 0.7;
/// How much stronger a message menu's shadow is in a dark palette than in a
/// light one.
const DARK_MENU_SHADOW: f32 = 1.6;
/// The opacity of the light just inside a message menu's outline in a dark
/// palette: white at about 10%.
const MENU_INNER_EDGE_ALPHA: u8 = 26;
/// How far a dark theme's raised edge moves from the surface toward the text.
const DARK_EDGE_TINT: f32 = 0.128;
/// The light palette's shadow opacity, the most a raised surface casts.
const LIGHT_SHADOW_ALPHA: u8 = 50;
/// Hover and selection on a light list: `#000` at 5% (`13/255`).
pub const LIGHT_ROW: Color32 = Color32::from_black_alpha(13);
/// How far a light theme's raised edge moves from the surface toward white.
const LIGHT_EDGE_TINT: f32 = 0.48;
/// How thick the raised edge is, in points.
pub const RAISED_EDGE: f32 = 1.0;

/// `color` with its opacity scaled by `factor`, up to opaque.
fn denser(color: Color32, factor: f32) -> Color32 {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let alpha = (f32::from(a) * factor).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// `color` at `alpha`, the opacity it has at Settings' default Glass,
/// as Glass has it now: thinner towards Clear, opaque at Solid.
fn glass_fill(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let alpha = crate::backdrop::tinted(f32::from(alpha) / 255.0);
    Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round() as u8)
}

/// `color.gamma_multiply(factor)` for glass, as [`glass_fill`] tints it.
fn glass_multiply(color: Color32, factor: f32) -> Color32 {
    color.gamma_multiply(crate::backdrop::tinted(factor))
}

/// [`glass_fill`] for the window's own surfaces: Glass's Clear end does not
/// thin them, as [`crate::backdrop::tinted_window`] says.
fn window_fill(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let alpha = crate::backdrop::tinted_window(f32::from(alpha) / 255.0);
    Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round() as u8)
}

/// [`glass_multiply`] for the window's own surfaces.
fn window_multiply(color: Color32, factor: f32) -> Color32 {
    color.gamma_multiply(crate::backdrop::tinted_window(factor))
}

/// Converts HSL to color bytes for non-egui drawing.
pub fn hsl_rgb(hue: f32, saturation: f32, lightness: f32) -> [u8; 3] {
    let color = hsl(hue, saturation, lightness);
    [color.r(), color.g(), color.b()]
}

fn hsl(hue: f32, saturation: f32, lightness: f32) -> Color32 {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let x = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    let channel = |value: f32| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(channel(r), channel(g), channel(b))
}

// Corner radii, as round as iOS 26's glass and nested the same way: a
// shape inside a rounded surface takes the surface's radius less the room
// between them, so the two curves run together.
/// Badges, thumbnails, swatches and other small tiles.
pub const RADIUS_SMALL: u8 = 8;
/// Buttons, and egui's own widgets.
pub const RADIUS_CONTROL: u8 = 12;
/// Fields, rows, toasts, and items within a menu.
pub const RADIUS: u8 = 14;
/// Menus and popovers: [`RADIUS`] around a menu item, plus the menu's margin.
pub const RADIUS_MENU: u8 = 20;
/// Corner radius of every hover tooltip.
pub const TOOLTIP_RADIUS: u8 = 8;
/// Cards: settings groups, call tiles, previews.
pub const RADIUS_CARD: u8 = 20;
/// Dialogs and the larger surfaces that float over the window.
pub const RADIUS_DIALOG: u8 = 28;

/// The spacing scale, in points, from DESIGN.md. Every gap and padding in the
/// interface is one of these; add a step here rather than a literal.
pub const SPACE_HAIR: f32 = 2.0;
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_S: f32 = 8.0;
pub const SPACE_M: f32 = 12.0;
pub const SPACE_L: f32 = 16.0;
pub const SPACE_XL: f32 = 20.0;
pub const SPACE_XXL: f32 = 24.0;
pub const SPACE_SECTION: f32 = 32.0;
pub const SPACE_MAJOR: f32 = 40.0;

/// The gold of a starred message's mark in the footer.
pub const STAR: Color32 = Color32::from_rgb(0xEA, 0xB3, 0x08);

/// The hairline around the wallpaper page: a light rule over a dark wallpaper,
/// a dark rule over a light one.
pub fn wallpaper_rule(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgba_unmultiplied(233, 237, 239, 32)
    } else {
        Color32::from_rgba_unmultiplied(10, 10, 10, 32)
    }
}

/// The type scale, in points, from DESIGN.md. Every text size in the
/// interface is one of these; add a step here rather than a literal size.
pub const TYPE_DISPLAY: f32 = 24.0;
/// Screen and dialog titles.
pub const TYPE_TITLE: f32 = 20.0;
/// Section headings within a screen.
pub const TYPE_SECTION: f32 = 16.0;
/// Messages, names and explanations.
pub const TYPE_BODY: f32 = 14.0;
/// Buttons, fields and other controls.
pub const TYPE_CONTROL: f32 = 13.0;
/// Timestamps and other secondary metadata.
pub const TYPE_CAPTION: f32 = 12.0;
/// The smallest text, for badges and fine print.
pub const TYPE_MICRO: f32 = 11.0;
pub const FOCUS_STROKE_WIDTH: f32 = 1.0;
/// Resting outline of fields, chips and glass edges, in points. Half a point
/// is one physical pixel on a 2x display, the hairline macOS draws.
pub const OUTLINE_STROKE: f32 = 0.5;
pub const ROW_HEIGHT: f32 = 68.0;
pub const TOP_BAR_HEIGHT: f32 = 60.0;

// The type scale, as DESIGN.md's Typography lists it. Views pass one of
// these to `regular`, `medium`, `semibold` or `bold`; a size outside it
// (an emoji glyph, a pairing code) says why where it is used.
/// Badges, counts and the smallest labels.
pub const TEXT_MICRO: f32 = 11.0;
/// Timestamps and secondary metadata.
pub const TEXT_CAPTION: f32 = 12.0;
/// Controls, list previews and compact labels.
pub const TEXT_CONTROL: f32 = 13.0;
/// Messages, names in rows, and explanations.
pub const TEXT_BODY: f32 = 14.0;
/// Section headings and the open chat's name.
pub const TEXT_SECTION: f32 = 16.0;
/// A screen's or dialog's one title.
pub const TEXT_TITLE: f32 = 20.0;
/// The title of a list column (Chats, Calls, Settings), under [`TEXT_TITLE`]
/// so it sits well with the menu text it opens.
pub const TEXT_LIST_TITLE: f32 = 17.0;
/// The largest text: a call's name, the link screen's title.
pub const TEXT_DISPLAY: f32 = 24.0;

pub fn regular(size: f32) -> egui::FontId {
    fastframe_fonts::Weight::Regular.font_id(size)
}

pub fn medium(size: f32) -> egui::FontId {
    fastframe_fonts::Weight::Medium.font_id(size)
}

pub fn semibold(size: f32) -> egui::FontId {
    fastframe_fonts::Weight::SemiBold.font_id(size)
}

pub fn bold(size: f32) -> egui::FontId {
    fastframe_fonts::Weight::Bold.font_id(size)
}

/// Nudge variable faces toward a lighter cut without changing the UI's
/// weight hierarchy or the system-font option.
fn lighter_variable_weight(weight: fastframe_fonts::Weight) -> f32 {
    (weight.value() - 30.0).max(300.0)
}

/// The face for counting timers (recording, playback positions): Inter at
/// `weight`, whose figures are all one width, so a timer does not shift as
/// it counts. San Francisco and Segoe UI draw proportional figures.
pub fn tabular(weight: fastframe_fonts::Weight, size: f32) -> egui::FontId {
    egui::FontId::new(size, tabular_family(weight))
}

fn tabular_family(weight: fastframe_fonts::Weight) -> egui::FontFamily {
    egui::FontFamily::Name(format!("zapfast-tabular-{}", weight.name()).into())
}

/// Installs fonts, icons, and base style.
pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    egui_extras::install_image_loaders(ctx);
    // Chat pictures decoded at the size they are drawn.
    crate::image_cache::install(ctx);
    // Served by a loader that never forgets them, so `reduce_texture_memory`
    // below cannot leave an icon drawn at two sizes without bytes.
    fastframe_icons::install::<Icon>(ctx);
    // The drawn caption buttons' fallback glyphs.
    fastframe_titlebar::install(ctx);
    // Drop the raw bytes and the decoded pixels once a texture is on the GPU.
    // egui keeps all three copies of every image otherwise, and only ever
    // evicts the textures of SVGs.
    ctx.options_mut(|options| options.reduce_texture_memory = true);
}

/// Applies the palette to egui widgets.
pub fn apply(ctx: &egui::Context, palette: &Palette) {
    let mut style = (*ctx.global_style()).clone();
    let visuals = &mut style.visuals;
    *visuals = if palette.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = palette.dark;
    // Hinting, sub-pixel positions and glyph coverage as the desktop draws
    // them. On Linux coverage stays linear in both themes, as FreeType and
    // cairo draw it; egui's dark curve (2c - c²) made text heavier than GTK's.
    text_rendering().apply_to_visuals(visuals);
    visuals.panel_fill = palette.panel;
    visuals.window_fill = palette.overlay;
    visuals.extreme_bg_color = palette.surface;
    visuals.faint_bg_color = palette.surface;
    visuals.code_bg_color = palette.surface;
    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.secondary);
    visuals.hyperlink_color = palette.link;
    visuals.selection.bg_fill = palette.accent.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(FOCUS_STROKE_WIDTH, palette.accent);
    visuals.window_stroke = Stroke::new(1.0, palette.outline);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_DIALOG);
    visuals.window_shadow = palette.modal_shadow();
    // egui frames every tooltip from the global popup style. Each of our
    // menus brings its own frame ([`crate::ui::widgets::menu_frame`]), so
    // these values are the tooltips' alone, and give them all one look: a
    // small label with control-sized corners, a hairline, and a near, faint
    // shadow rather than a menu's pill corners and depth.
    visuals.menu_corner_radius = CornerRadius::same(TOOLTIP_RADIUS);
    visuals.popup_shadow = palette.tip_shadow();
    let corner = CornerRadius::same(RADIUS_CONTROL);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = corner;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke = Stroke::new(1.0, palette.text);
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.corner_radius = corner;
    visuals.widgets.noninteractive.bg_fill = palette.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.outline);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text);
    visuals.widgets.inactive.bg_fill = palette.surface;
    visuals.widgets.inactive.weak_bg_fill = palette.surface;
    visuals.widgets.hovered.bg_fill = palette.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.surface_hover;
    visuals.widgets.active.bg_fill = palette.surface_active;
    visuals.widgets.active.weak_bg_fill = palette.surface_active;
    visuals.widgets.open.bg_fill = palette.surface_hover;
    visuals.widgets.open.weak_bg_fill = palette.surface_hover;
    visuals.text_cursor.stroke = Stroke::new(2.0, palette.accent);
    visuals.striped = false;
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    use egui::FontFamily::{Monospace, Proportional};
    use egui::{FontId, TextStyle};
    style.text_styles = [
        (TextStyle::Small, FontId::new(TEXT_CAPTION, Proportional)),
        (TextStyle::Body, FontId::new(TEXT_BODY, Proportional)),
        (TextStyle::Button, FontId::new(TEXT_BODY, Proportional)),
        (TextStyle::Heading, FontId::new(TEXT_TITLE, Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, Monospace)),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, 28.0);
    // The tooltips' padding (see `menu_corner_radius` above), and the width
    // past which a long one wraps.
    style.spacing.menu_margin = egui::Margin::symmetric(10, 6);
    style.spacing.tooltip_width = 280.0;
    style.spacing.window_margin = egui::Margin::same(16);
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 8.0,
        floating_width: 6.0,
        floating_allocated_width: 0.0,
        handle_min_length: 28.0,
        bar_inner_margin: 3.0,
        bar_outer_margin: 2.0,
        dormant_background_opacity: 0.0,
        dormant_handle_opacity: 0.0,
        active_background_opacity: 0.0,
        active_handle_opacity: 0.55,
        interact_handle_opacity: 0.85,
        foreground_color: true,
        ..egui::style::ScrollStyle::floating()
    };
    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.4;
    style.animation_time = MOTION_QUICK;
    style.url_in_tooltip = false;
    ctx.set_global_style(style);
}

/// The chosen [`FontChoice`](crate::settings::FontChoice), as its position in
/// `FontChoice::ALL` (Settings, Appearance, Font).
static FONT_CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(3);

fn choice_index(font: crate::settings::FontChoice) -> u8 {
    crate::settings::FontChoice::ALL
        .iter()
        .position(|&candidate| candidate == font)
        .unwrap_or(0) as u8
}

fn chosen_font() -> crate::settings::FontChoice {
    let index = FONT_CHOICE.load(std::sync::atomic::Ordering::Acquire) as usize;
    crate::settings::FontChoice::ALL
        .get(index)
        .copied()
        .unwrap_or_default()
}

/// Chooses the interface's typeface and installs it. Call it before
/// [`install`] with the saved choice, and again when the choice changes.
pub fn set_font(ctx: &egui::Context, font: crate::settings::FontChoice) {
    let choice = choice_index(font);
    if FONT_CHOICE.swap(choice, std::sync::atomic::Ordering::AcqRel) != choice {
        install_fonts(ctx);
    }
}

/// The font a Settings tile shows `font` in, at `size`: the family of that
/// typeface at the regular weight. Each is registered with the others (see
/// `add_previews`); epaint reads a family's fonts only once text asks for
/// it, so the ones never drawn cost nothing.
pub fn preview_font(font: crate::settings::FontChoice, size: f32) -> egui::FontId {
    egui::FontId::new(
        size,
        egui::FontFamily::Name(format!("zapfast-preview-{}", choice_index(font)).into()),
    )
}

/// Registers every typeface on offer at the regular weight, each behind
/// what the interface draws with, for [`preview_font`]. Called before the
/// chosen typeface goes in, so System's falls back to the platform's.
fn add_previews(fonts: &mut egui::FontDefinitions) {
    use crate::settings::FontChoice;
    use fastframe_fonts::Weight;
    let behind = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for choice in FontChoice::ALL {
        let (bytes, axes): (&'static [u8], &[(&[u8; 4], f32)]) = match choice {
            FontChoice::System => (&[], &[]),
            FontChoice::Inter => (fastframe_fonts::INTER, &[]),
            FontChoice::Geist => (include_bytes!("../assets/fonts/Geist.ttf"), &[]),
            FontChoice::GoogleSansFlex => (
                include_bytes!("../assets/fonts/GoogleSansFlex.ttf"),
                &[(b"opsz", 14.0), (b"wdth", 100.0)],
            ),
            FontChoice::Figtree => (include_bytes!("../assets/fonts/Figtree.ttf"), &[]),
            FontChoice::PlusJakartaSans => {
                (include_bytes!("../assets/fonts/PlusJakartaSans.ttf"), &[])
            }
            FontChoice::Manrope => (include_bytes!("../assets/fonts/Manrope.ttf"), &[]),
            FontChoice::DmSans => (
                include_bytes!("../assets/fonts/DMSans.ttf"),
                &[(b"opsz", 14.0)],
            ),
        };
        let mut family = Vec::new();
        if !bytes.is_empty() {
            let name = format!("zapfast-preview-font-{}", choice_index(choice));
            let mut data = egui::FontData::from_static(bytes);
            let mut coords = vec![(b"wght", lighter_variable_weight(Weight::Regular))];
            coords.extend(axes.iter().map(|&(tag, value)| (tag, value)));
            data.tweak.coords = egui::epaint::text::VariationCoords::new(coords);
            fonts
                .font_data
                .insert(name.clone(), std::sync::Arc::new(data));
            family.push(name);
        }
        family.extend(behind.iter().cloned());
        fonts.families.insert(
            egui::FontFamily::Name(format!("zapfast-preview-{}", choice_index(choice)).into()),
            family,
        );
    }
}

/// Whether Inter is the chosen typeface.
#[cfg(test)]
pub fn inter_chosen() -> bool {
    chosen_font() == crate::settings::FontChoice::Inter
}

/// The typeface the interface is asked to draw with: the setting's, and
/// always Inter in tests, so layouts do not depend on the machine.
fn primary_font() -> fastframe_fonts::Primary {
    if cfg!(test) || chosen_font() == crate::settings::FontChoice::Inter {
        fastframe_fonts::Primary::Inter
    } else {
        fastframe_fonts::Primary::System
    }
}

/// The chosen interface font at four weights (the platform's, or Inter
/// where there is none), egui's own fonts behind it, and installed fonts
/// for the scripts it lacks, hinted as the desktop asks. Inter also draws
/// the [`tabular`] timers.
fn install_fonts(ctx: &egui::Context) {
    use crate::settings::FontChoice;
    let primary = primary_font();
    let mut fonts = fastframe_fonts::FontSetup::default()
        .primary(primary)
        .definitions();
    add_previews(&mut fonts);
    if !cfg!(test) {
        match chosen_font() {
            FontChoice::System | FontChoice::Inter => {}
            FontChoice::Geist => add_variable(
                &mut fonts,
                "geist",
                include_bytes!("../assets/fonts/Geist.ttf"),
                &[],
            ),
            FontChoice::GoogleSansFlex => add_variable(
                &mut fonts,
                "google-sans-flex",
                include_bytes!("../assets/fonts/GoogleSansFlex.ttf"),
                &[(b"opsz", 14.0), (b"wdth", 100.0)],
            ),
            FontChoice::Figtree => add_variable(
                &mut fonts,
                "figtree",
                include_bytes!("../assets/fonts/Figtree.ttf"),
                &[],
            ),
            FontChoice::PlusJakartaSans => add_variable(
                &mut fonts,
                "plus-jakarta-sans",
                include_bytes!("../assets/fonts/PlusJakartaSans.ttf"),
                &[],
            ),
            FontChoice::Manrope => add_variable(
                &mut fonts,
                "manrope",
                include_bytes!("../assets/fonts/Manrope.ttf"),
                &[],
            ),
            FontChoice::DmSans => add_variable(
                &mut fonts,
                "dm-sans",
                include_bytes!("../assets/fonts/DMSans.ttf"),
                &[(b"opsz", 14.0)],
            ),
        }
    }
    add_tabular(&mut fonts);
    add_atlas_marker(&mut fonts);
    add_display(&mut fonts);
    text_rendering().apply_to(&mut fonts);
    ctx.set_fonts(fonts);
}

/// Which of the two atlas markers the installed fonts carry; see
/// [`rebuild_font_atlas`].
static ATLAS_GENERATION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Adds a family nobody draws with, named for the current atlas generation.
/// egui's `set_fonts` does nothing when the definitions equal the installed
/// ones, and only a new set of definitions makes epaint build its glyph atlas
/// afresh, so a family whose name alternates is what lets the same fonts be
/// installed again to drop the glyphs they gathered. It lists the regular
/// weight's fonts: epaint binds a family's fonts only when text asks for it,
/// and this one never is asked for.
fn add_atlas_marker(fonts: &mut egui::FontDefinitions) {
    let generation = ATLAS_GENERATION.load(std::sync::atomic::Ordering::Acquire);
    let regular = fastframe_fonts::Weight::Regular.family();
    let behind = fonts.families.get(&regular).cloned().unwrap_or_default();
    fonts.families.insert(
        egui::FontFamily::Name(format!("zeus-atlas-{generation}").into()),
        behind,
    );
}

/// Throws away the glyph atlas and draws text into a fresh one, which looks
/// the same. epaint keeps every glyph it ever rasterised, at every scale,
/// until the atlas is 80% full, and the atlas is a texture as wide as the
/// GPU allows held on the CPU and the GPU both; after a zoom change or a move
/// to another display the old scale's glyphs only take room.
pub fn rebuild_font_atlas(ctx: &egui::Context) {
    ATLAS_GENERATION.fetch_xor(1, std::sync::atomic::Ordering::AcqRel);
    install_fonts(ctx);
    // New fonts take over on the next pass, which an unfocused window would
    // otherwise only run when the reader comes back.
    ctx.request_repaint();
}

/// The face for a few large titles, on the setup and the lock screen:
/// Fraunces, cut for display sizes, soft and a touch above regular weight,
/// set a little larger than the size asked for to match the interface's
/// titles in height.
pub fn display(size: f32) -> egui::FontId {
    egui::FontId::new(size * 1.04, display_family())
}

fn display_family() -> egui::FontFamily {
    egui::FontFamily::Name("zeus-display".into())
}

/// Registers the [`display`] family: the serif, then the interface's regular
/// face behind it for the scripts the serif lacks.
fn add_display(fonts: &mut egui::FontDefinitions) {
    let mut family = Vec::new();
    if !cfg!(test) {
        let mut data = egui::FontData::from_static(include_bytes!("../assets/fonts/Fraunces.ttf"));
        // Its display cut, fully soft, without the wonky alternates.
        data.tweak.coords = egui::epaint::text::VariationCoords::new([
            (b"opsz", 72.0),
            (b"wght", 480.0),
            (b"SOFT", 100.0),
            (b"WONK", 0.0),
        ]);
        fonts
            .font_data
            .insert("zeus-display".to_owned(), std::sync::Arc::new(data));
        family.push("zeus-display".to_owned());
    }
    if let Some(behind) = fonts
        .families
        .get(&fastframe_fonts::Weight::Regular.family())
    {
        family.extend(behind.iter().cloned());
    }
    fonts.families.insert(display_family(), family);
}

/// Puts a bundled variable font in front of each interface weight, with the
/// weight axis set per weight and `axes` held fixed.
fn add_variable(
    fonts: &mut egui::FontDefinitions,
    key: &str,
    bytes: &'static [u8],
    axes: &[(&[u8; 4], f32)],
) {
    use fastframe_fonts::Weight;
    let prefix = format!("zapfast-{key}-");
    for weight in Weight::ALL {
        let name = format!("{prefix}{}", weight.name());
        let mut data = egui::FontData::from_static(bytes);
        let mut coords = vec![(b"wght", lighter_variable_weight(weight))];
        coords.extend(axes.iter().map(|&(tag, value)| (tag, value)));
        data.tweak.coords = egui::epaint::text::VariationCoords::new(coords);
        fonts
            .font_data
            .insert(name.clone(), std::sync::Arc::new(data));
        let family = fonts.families.entry(weight.family()).or_default();
        family.retain(|font| !font.starts_with(&prefix));
        family.insert(0, name);
    }
}

/// Registers Inter at each weight as the [`tabular`] families, each falling
/// back like the interface family of the same weight.
fn add_tabular(fonts: &mut egui::FontDefinitions) {
    use fastframe_fonts::Weight;
    for weight in Weight::ALL {
        let name = format!("zapfast-tabular-{}", weight.name());
        let mut data = egui::FontData::from_static(fastframe_fonts::INTER);
        data.tweak.coords =
            egui::epaint::text::VariationCoords::new([(b"wght", lighter_variable_weight(weight))]);
        fonts
            .font_data
            .insert(name.clone(), std::sync::Arc::new(data));
        let mut family = vec![name];
        if let Some(behind) = fonts.families.get(&weight.family()) {
            family.extend(behind.iter().cloned());
        }
        fonts.families.insert(tabular_family(weight), family);
    }
}

/// The desktop's text rendering: read once, on the first window, and kept
/// current by [`follow_text_rendering`].
static TEXT_RENDERING: std::sync::Mutex<Option<fastframe_text::TextRendering>> =
    std::sync::Mutex::new(None);

/// Set when the desktop's text rendering changed and no window has applied
/// it yet.
static TEXT_RENDERING_CHANGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// How the desktop draws text. The first call reads its settings, which can
/// block for about a second on Linux when the desktop portal does not answer;
/// tests use the platform's defaults, so the machine does not decide them.
pub fn text_rendering() -> fastframe_text::TextRendering {
    *TEXT_RENDERING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| {
            if cfg!(test) {
                fastframe_text::TextRendering::platform_default()
            } else {
                fastframe_text::detect()
            }
        })
}

/// Follows changes to the desktop's font settings (the desktop portal on
/// Linux) and calls `wake` so a window picks them up through
/// [`apply_text_rendering_change`]. Elsewhere, and without a portal, the
/// settings read at start stay.
pub fn follow_text_rendering(wake: impl Fn() + Send + 'static) {
    let current = text_rendering();
    let watched = fastframe_text::watch::watch(current, move |rendering| {
        *TEXT_RENDERING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(rendering);
        TEXT_RENDERING_CHANGED.store(true, std::sync::atomic::Ordering::Release);
        wake();
    });
    if let Err(error) = watched {
        log::debug!("not following the desktop's font settings: {error}");
    }
}

/// Reinstalls the fonts when the desktop's text rendering changed since the
/// last call. Returns whether it did, so the caller reapplies its visuals.
pub fn apply_text_rendering_change(ctx: &egui::Context) -> bool {
    let changed = TEXT_RENDERING_CHANGED.swap(false, std::sync::atomic::Ordering::AcqRel);
    if changed {
        install_fonts(ctx);
    }
    changed
}

/// The RGB of [`crate::chat_themes::Accent::Black`]: pure black, which no
/// place on the colour wheel gives, so [`Palette::with_accent`] knows to
/// draw it as ink.
pub const INK_ACCENT: [u8; 3] = [0, 0, 0];

/// The near-black drawn on a light accent: buttons, and your own Messages
/// bubbles in a light accent.
const LABEL_INK: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);

fastframe_icons::icons! {
    /// Every icon the interface draws. Icons Spotifast ships too come from
    /// fastframe-icons (`lucide`); the rest are ZapFast's own files.
    pub enum Icon {
        prefix: "zapfast-icon-",
        directory: "../assets/icons/",
        Archive => "archive",
        ArrowDown => "arrow-down",
        ArrowLeft => lucide "arrow-left",
        ArrowLeftRight => "arrow-left-right",
        ArrowUp => "arrow-up",
        Ban => "ban",
        Bell => "bell",
        BellOff => "bell-off",
        Calendar => "calendar",
        Check => lucide "check",
        CheckCheck => "check-check",
        ChevronDown => lucide "chevron-down",
        ChevronLeft => lucide "chevron-left",
        ChevronRight => lucide "chevron-right",
        ChevronUp => lucide "chevron-up",
        ListChecks => "list-checks",
        Flask => "flask-conical",
        Columns => "columns-2",
        CircleAlert => lucide "circle-alert",
        CircleCheck => lucide "circle-check",
        CircleX => lucide "circle-x",
        Crop => "crop",
        Clock => lucide "clock",
        Contact => "contact",
        DeliveryTick => "delivery-tick",
        DeliveryTicks => "delivery-ticks",
        Copy => lucide "copy",
        Download => "download",
        Timer => "timer",
        Ellipsis => lucide "ellipsis",
        EllipsisVertical => "ellipsis-vertical",
        Eraser => "eraser",
        ExternalLink => lucide "external-link",
        Eye => lucide "eye",
        EyeOff => lucide "eye-off",
        FileText => "file-text",
        Forward => "forward",
        Gif => "gif",
        Heart => "heart",
        Highlighter => "highlighter",
        Image => "image",
        Info => lucide "info",
        Keyboard => "keyboard",
        Link => "link",
        Lock => lucide "lock",
        LockOpen => "lock-open",
        LogOut => lucide "log-out",
        MapPin => "map-pin",
        Megaphone => "megaphone",
        Maximize => lucide "maximize-2",
        MessageCircle => "message-circle",
        Mic => lucide "mic",
        MicOff => "mic-off",
        Minimize => lucide "minimize-2",
        Minus => lucide "minus",
        Monitor => lucide "monitor",
        Moon => lucide "moon",
        MoonFill => "moon-fill",
        Music => "music",
        PanelLeft => lucide "panel-left",
        PictureInPicture => "picture-in-picture-2",
        Palette => "palette",
        Paperclip => "paperclip",
        Pause => lucide "pause",
        Pencil => lucide "pencil",
        Phone => "phone",
        PhoneIncoming => "phone-incoming",
        PhoneMissed => "phone-missed",
        PhoneOff => "phone-off",
        PhoneOutgoing => "phone-outgoing",
        PhonePlus => "phone-plus",
        Pin => lucide "pin",
        PinOff => lucide "pin-off",
        Play => lucide "play",
        Plus => lucide "plus",
        QrCode => "qr-code",
        Refresh => lucide "refresh-cw",
        RotateLeft => "rotate-ccw",
        RotateRight => "rotate-cw",
        Reply => "reply",
        Search => lucide "search",
        Send => "send",
        Settings => lucide "settings",
        Shield => "shield",
        ShieldOff => "shield-off",
        ShieldCheck => "shield-check",
        Smartphone => lucide "smartphone",
        Smile => "smile",
        SparklesFill => "sparkles-fill",
        Square => lucide "square",
        SquarePen => lucide "square-pen",
        Star => "star",
        StarFill => "star-fill",
        StarOff => "star-off",
        Status => "status",
        Sticker => "sticker",
        Sun => lucide "sun",
        SunFill => "sun-fill",
        Tag => "tag",
        // The tab bar's own icons, drawn at stroke 1.5 where the rest use 2.
        TabCalls => "tab-phone",
        TabChats => "tab-message-circle",
        TabSettings => "tab-settings",
        Trash => lucide "trash-2",
        Undo => "undo-2",
        User => lucide "user",
        UserMinus => "user-minus",
        UserPlus => "user-plus",
        Users => lucide "users",
        Video => "video",
        VideoOff => "video-off",
        ViewOnce => "view-once",
        Volume2 => lucide "volume-2",
        VolumeX => lucide "volume-x",
        WifiOff => "wifi-off",
        X => lucide "x",
        Zap => "zap",
    }
}

/// A static icon.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> Response {
    ui.add(icon.image(color, size))
}

/// Paints a centered icon in `rect` without allocating space.
pub fn paint_icon(ui: &egui::Ui, icon: Icon, rect: egui::Rect, size: f32, color: Color32) {
    let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(size));
    icon.image(color, size).paint_at(ui, icon_rect);
}

/// The room an icon button keeps around its icon: one is this much wider
/// than its icon.
pub const ICON_BUTTON_PAD: f32 = 12.0;

/// Frameless icon button with hover color.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    color: Color32,
    hover: Color32,
    tooltip: &str,
) -> Response {
    let edge = size + ICON_BUTTON_PAD;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(edge), Sense::click());
    reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    if ui.is_rect_visible(rect) {
        // The tint and the press shrink ease, as the circle buttons' do.
        let ctx = ui.ctx();
        let lit = animate(
            ctx,
            response.id.with("icon-hover"),
            response.hovered() || response.has_focus(),
            MOTION_QUICK,
        );
        let press = animate(
            ctx,
            response.id.with("icon-press"),
            response.is_pointer_button_down_on(),
            PRESS_SECONDS,
        );
        let tint = color.lerp_to_gamma(hover, lit);
        let scale = 1.0 - 0.08 * press;
        paint_icon(ui, icon, rect, size * scale, tint);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// Round filled icon button.
pub fn circle_button(
    ui: &mut egui::Ui,
    icon: Icon,
    diameter: f32,
    fill: Color32,
    fill_hover: Color32,
    icon_color: Color32,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    reveal_focus(&response);
    focus_outline_on_fill(ui, response.id, rect, diameter / 2.0, fill);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    if ui.is_rect_visible(rect) {
        let scale = circle_body(ui, &response, rect, diameter, fill, fill_hover);
        let icon_size = diameter * 0.46 * scale;
        let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(icon_size));
        icon.image(icon_color, icon_size).paint_at(ui, icon_rect);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// What a morphing circle button last showed, kept between frames.
#[derive(Clone, Copy)]
struct Morph {
    from_icon: Icon,
    from_fill: Color32,
    icon: Icon,
    fill: Color32,
    start: f64,
}

/// A [`circle_button`] whose icon and fill change with a morph: the old icon
/// shrinks and fades out while the new one grows and fades in, and the fill
/// blends from the old colour, over [`MOTION_QUICK`]. The first frame it is
/// seen has no morph. `id_salt` names the button between frames.
#[allow(clippy::too_many_arguments)]
pub fn circle_button_morph(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    icon: Icon,
    diameter: f32,
    fill: Color32,
    fill_hover: Color32,
    icon_color: Color32,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    reveal_focus(&response);
    focus_outline_on_fill(ui, response.id, rect, diameter / 2.0, fill);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx().clone();
        let key = egui::Id::new(("circle-morph", id_salt));
        let now = ctx.input(|input| input.time);
        let mut morph = ctx
            .data_mut(|data| data.get_temp::<Morph>(key))
            .unwrap_or(Morph {
                from_icon: icon,
                from_fill: fill,
                icon,
                fill,
                start: f64::NEG_INFINITY,
            });
        if morph.icon != icon {
            // Start from the fill that was showing, so a change mid-morph does not jump.
            morph = Morph {
                from_icon: morph.icon,
                from_fill: morph.fill,
                icon,
                fill,
                start: now,
            };
        }
        morph.fill = fill;
        ctx.data_mut(|data| data.insert_temp(key, morph));
        let seconds = if crate::motion::reduced(&ctx) {
            0.0
        } else {
            MOTION_QUICK
        };
        let raw = if seconds <= 0.0 {
            1.0
        } else {
            ((now - morph.start) as f32 / seconds).clamp(0.0, 1.0)
        };
        if raw < 1.0 {
            ctx.request_repaint();
        }
        let t = ease_out(raw);
        let blended = morph.from_fill.lerp_to_gamma(fill, t);
        let hover_blended = morph.from_fill.lerp_to_gamma(fill_hover, t);
        let scale = circle_body(ui, &response, rect, diameter, blended, hover_blended);
        let base = diameter * 0.46 * scale;
        let paint = |icon: Icon, incoming: bool| {
            let (grow, alpha) = morph_phase(t, incoming);
            let size = base * grow;
            let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(size));
            icon.image(icon_color.gamma_multiply(alpha), size)
                .paint_at(ui, icon_rect);
        };
        if raw < 1.0 {
            paint(morph.from_icon, false);
        }
        paint(icon, true);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// Seconds a pressed circle button takes to shrink and to spring back.
const PRESS_SECONDS: f32 = 0.1;
/// How far a pressed circle button shrinks.
const PRESS_SCALE: f32 = 0.94;
/// How far a hovered circle button grows.
const HOVER_GROW: f32 = 1.05;
/// The size an icon has at the far end of its morph, in or out.
const MORPH_SCALE: f32 = 0.6;

/// The scale and opacity of an icon `t` (0 to 1, already eased) of the way
/// through a morph: the new one grows in from `MORPH_SCALE` while it fades
/// in, the old one shrinks to it while it fades out.
fn morph_phase(t: f32, incoming: bool) -> (f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let k = if incoming { t } else { 1.0 - t };
    (MORPH_SCALE + (1.0 - MORPH_SCALE) * k, k)
}

/// Paints a circle button's disc, easing hover and press instead of
/// snapping, and returns the scale of the whole button.
fn circle_body(
    ui: &egui::Ui,
    response: &Response,
    rect: egui::Rect,
    diameter: f32,
    fill: Color32,
    fill_hover: Color32,
) -> f32 {
    let ctx = ui.ctx();
    let hover = animate(
        ctx,
        response.id.with("hover"),
        response.hovered(),
        MOTION_QUICK,
    );
    let press = animate(
        ctx,
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        PRESS_SECONDS,
    );
    let scale = (1.0 + (HOVER_GROW - 1.0) * hover) * (1.0 + (PRESS_SCALE - 1.0) * press);
    let fill = fill.lerp_to_gamma(fill_hover, hover);
    ui.painter()
        .circle_filled(rect.center(), diameter / 2.0 * scale, fill);
    scale
}

/// Draws the app's mark as it ships: the lit disc and the ink bubble of
/// `packaging/icons/zapfast.svg`, rendered once per pixel size.
pub fn mark(ui: &egui::Ui, center: egui::Pos2, diameter: f32) {
    paint_mark(ui.painter(), center, diameter, diameter);
}

/// The mark drawn `diameter` across from its picture at `size`: a mark that
/// grows or shrinks as it moves keeps one picture rather than rendering one
/// for every size it passes through.
pub fn paint_mark(painter: &egui::Painter, center: egui::Pos2, diameter: f32, size: f32) {
    let ctx = painter.ctx();
    let pixels = (size * ctx.pixels_per_point()).round().max(1.0) as usize;
    // Keyed by the app icon too, so About and the linking screens show the
    // one chosen in Settings rather than the picture cached before.
    let id = egui::Id::new(("zapfast-mark", pixels, crate::app_icons::current()));
    let texture = match ctx.data_mut(|data| data.get_temp::<egui::TextureHandle>(id)) {
        Some(texture) => texture,
        None => {
            let rgba = crate::util::app_icon_rgba(pixels);
            let image = egui::ColorImage::from_rgba_unmultiplied([pixels, pixels], &rgba);
            let texture = ctx.load_texture(
                format!("zapfast-mark-{pixels}"),
                image,
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        }
    };
    let rect = egui::Rect::from_center_size(center, Vec2::splat(diameter));
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

/// Draws the logo's shape in two flat colours, for the empty conversation's
/// faint watermark.
pub fn logo(ui: &egui::Ui, center: egui::Pos2, diameter: f32, disc: Color32, glyph: Color32) {
    ui.painter().circle_filled(center, diameter / 2.0, disc);
    // Match `packaging/icons/zapfast-small.svg`: the bubble sits a little
    // right of and above the centre, where its tail balances it.
    let icon_size = diameter * 0.674;
    let icon_rect = egui::Rect::from_center_size(
        center + Vec2::new(diameter * 0.009, -diameter * 0.009),
        Vec2::splat(icon_size),
    );
    Icon::MessageCircle
        .image(glyph, icon_size)
        .paint_at(ui, icon_rect);
}

/// A pill-shaped text button: filled for the primary action, outlined otherwise.
pub fn pill_button(ui: &mut egui::Ui, palette: &Palette, label: &str, primary: bool) -> Response {
    let font = semibold(13.0);
    let color = if primary {
        palette.on_accent
    } else {
        palette.text
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let padding = Vec2::new(18.0, 8.0);
    let size = galley.size() + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    reveal_focus(&response);
    focus_outline_on_fill(
        ui,
        response.id,
        rect,
        rect.height() / 2.0,
        if primary {
            palette.accent_fill
        } else {
            Color32::TRANSPARENT
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    // A disabled Ui already fades the painter; it must not react to hover.
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let radius = rect.height() / 2.0;
        if primary {
            let fill = if hovered {
                palette.accent_hover
            } else {
                palette.accent_fill
            };
            ui.painter().rect_filled(rect, radius, fill);
        } else {
            let stroke_color = if hovered { palette.text } else { palette.dim };
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(OUTLINE_STROKE, stroke_color),
                egui::StrokeKind::Inside,
            );
        }
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// An outlined pill with an icon before its label, drawn as [`pill_button`]'s
/// secondary look, for an action that must read as a button on a card the
/// colour of [`soft_button`]'s fill.
pub fn outline_button(ui: &mut egui::Ui, palette: &Palette, icon: Icon, label: &str) -> Response {
    let font = semibold(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette.text);
    let icon_size = 15.0;
    let icon_width = icon_size + 6.0;
    let padding = Vec2::new(16.0, 8.0);
    let size = Vec2::new(galley.size().x + icon_width, galley.size().y) + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    reveal_focus(&response);
    focus_outline(ui, response.id, rect, rect.height() / 2.0);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    // A disabled Ui already fades the painter; it must not react to hover.
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let radius = rect.height() / 2.0;
        if hovered {
            ui.painter()
                .rect_filled(rect, radius, palette.surface_hover);
        }
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(
                OUTLINE_STROKE,
                if hovered { palette.text } else { palette.dim },
            ),
            egui::StrokeKind::Inside,
        );
        let x = rect.left() + padding.x;
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(x + icon_size / 2.0, rect.center().y),
            Vec2::splat(icon_size),
        );
        icon.image(palette.text, icon_size).paint_at(ui, icon_rect);
        let pos = egui::pos2(x + icon_width, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, palette.text);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Subtle button with an optional icon and label.
pub fn soft_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Option<Icon>,
    label: &str,
    active: bool,
) -> Response {
    let font = medium(13.0);
    let color = if active { palette.accent } else { palette.text };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let icon_size = 15.0;
    let icon_width = if icon.is_some() { icon_size + 6.0 } else { 0.0 };
    let padding = Vec2::new(12.0, 7.0);
    let size = Vec2::new(galley.size().x + icon_width, galley.size().y) + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
    });
    focus_outline(ui, response.id, rect, rect.height() / 2.0);
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        // Active as a selected filter chip is: a tint of the accent.
        let fill = if active {
            palette.accent.gamma_multiply(0.18)
        } else if hovered {
            palette.surface_hover
        } else {
            palette.surface
        };
        ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
        let mut x = rect.left() + padding.x;
        if let Some(icon) = icon {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(x + icon_size / 2.0, rect.center().y),
                Vec2::splat(icon_size),
            );
            icon.image(color, icon_size).paint_at(ui, icon_rect);
            x += icon_width;
        }
        let pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Calculates [`soft_button`] width before layout.
pub fn soft_button_width(ui: &egui::Ui, label: &str, icon: bool) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), medium(13.0), Color32::WHITE);
    let icon_width = if icon { 15.0 + 6.0 } else { 0.0 };
    galley.size().x + icon_width + 24.0
}

/// Whether focus last moved by keyboard, like the web's `:focus-visible`.
pub fn keyboard_focus_id() -> egui::Id {
    egui::Id::new("keyboard-focus")
}

/// The visible control may be larger than its text editor, or circular rather
/// than rectangular. Keep its outline geometry with the current frame only.
#[derive(Clone, Copy, Debug)]
pub struct FocusOutline {
    pub rect: egui::Rect,
    pub radius: f32,
    /// Corners that differ from one another, such as a message bubble's,
    /// in place of `radius`.
    pub corners: Option<egui::CornerRadius>,
    pub clip: egui::Rect,
    pub frame: u64,
    pub fill: Color32,
    /// A ring colour of its own, for a control that keeps the accent for
    /// itself (the search fields draw a quiet grey one).
    pub color: Option<Color32>,
}

pub fn focus_outline(ui: &egui::Ui, id: egui::Id, rect: egui::Rect, radius: f32) {
    focus_outline_on_fill(ui, id, rect, radius, Color32::TRANSPARENT);
}

/// The colour a focus ring is drawn in: the control's own, else the accent,
/// or the on-accent colour over a control filled with it (an inset accent
/// border would disappear there).
pub fn focus_ring_color(palette: &Palette, outline: Option<FocusOutline>) -> Color32 {
    match outline {
        Some(FocusOutline {
            color: Some(color), ..
        }) => color,
        Some(outline) if outline.fill == palette.accent || outline.fill == palette.accent_fill => {
            palette.on_accent
        }
        _ => palette.accent,
    }
}

/// [`focus_outline`] drawn in `color` instead of the accent.
pub fn focus_outline_colored(
    ui: &egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    radius: f32,
    color: Color32,
) {
    let outline = FocusOutline {
        rect,
        radius,
        corners: None,
        clip: ui.clip_rect(),
        frame: ui.ctx().cumulative_frame_nr(),
        fill: Color32::TRANSPARENT,
        color: Some(color),
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(id.with("focus-outline"), outline));
}

/// [`focus_outline`] for a control whose corners differ, so the ring runs
/// along its edge all the way round.
pub fn focus_outline_corners(
    ui: &egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    corners: egui::CornerRadius,
) {
    let outline = FocusOutline {
        rect,
        radius: f32::from(corners.nw),
        corners: Some(corners),
        clip: ui.clip_rect(),
        frame: ui.ctx().cumulative_frame_nr(),
        fill: Color32::TRANSPARENT,
        color: None,
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(id.with("focus-outline"), outline));
}

fn focus_outline_on_fill(
    ui: &egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    radius: f32,
    fill: Color32,
) {
    let outline = FocusOutline {
        rect,
        radius,
        corners: None,
        clip: ui.clip_rect(),
        frame: ui.ctx().cumulative_frame_nr(),
        fill,
        color: None,
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(id.with("focus-outline"), outline));
}

/// Scrolls a widget that keyboard focus reached into view. egui does not do
/// this itself, and a scroll target only counts when set while the widget's
/// scroll area is being laid out, so each focusable widget calls this.
pub fn reveal_focus(response: &Response) {
    reveal_focus_aligned(response, None);
}

/// [`reveal_focus`] for a widget in `ui`'s scroll area that may be too short
/// for the margin egui keeps around a scroll target (ours, and the item
/// spacing at each end): there egui would line the margin up with the top
/// and leave the widget's foot cut off, so the widget is centred instead.
pub fn reveal_focus_in(ui: &egui::Ui, response: &Response) {
    let margin = 2.0 * (FOCUS_SCROLL_MARGIN + ui.spacing().item_spacing.y);
    let short = response.rect.height() + margin > ui.clip_rect().height();
    reveal_focus_aligned(response, short.then_some(egui::Align::Center));
}

/// Room kept around a widget [`reveal_focus`] scrolls into view.
const FOCUS_SCROLL_MARGIN: f32 = 4.0;

fn reveal_focus_aligned(response: &Response, align: Option<egui::Align>) {
    let keyboard = response
        .ctx
        .data(|data| data.get_temp::<bool>(keyboard_focus_id()).unwrap_or(false));
    // Once per focus change: scrolling again before the first scroll lands
    // would overshoot.
    if keyboard && response.gained_focus() && response.interact_rect != response.rect {
        // Jump rather than glide: the focus should be visible at once.
        // A small margin avoids subpixel clipping when scroll offsets round to
        // device pixels, and leaves room for the focus stroke.
        let mut target = response.clone();
        target.rect = target.rect.expand(FOCUS_SCROLL_MARGIN);
        target.scroll_to_me_animation(align, egui::style::ScrollAnimation::none());
    }
}

/// Animated busy indicator with timer-based repainting.
pub fn spinner(ui: &mut egui::Ui, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_spinner(ui, rect, size, color);
    }
    response
}

/// Paints a centered spinner without allocating space.
pub fn paint_spinner(ui: &egui::Ui, rect: egui::Rect, size: f32, color: Color32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    crate::motion::request_frame_after(ui.ctx(), std::time::Duration::from_millis(33));
    let radius = size / 2.0 - 2.0;
    let start = ui.input(|input| input.time) * std::f64::consts::TAU * 1.2;
    let sweep = 250_f64.to_radians();
    let points = (0..20)
        .map(|index| {
            let angle = start + sweep * f64::from(index) / 19.0;
            let (sin, cos) = angle.sin_cos();
            rect.center() + radius * egui::vec2(cos as f32, sin as f32)
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(2.0, color)));
}

/// Truncated single-line text.
pub fn text(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: egui::FontId,
    color: Color32,
) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(font).color(color))
            .truncate()
            .selectable(false),
    )
}

/// Selectable text label.
pub fn selectable_text(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: egui::FontId,
    color: Color32,
) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(text).font(font).color(color)).selectable(true))
}

/// Wrapping text label.
pub fn paragraph(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: egui::FontId,
    color: Color32,
) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(font).color(color))
            .wrap()
            .selectable(false),
    )
}

/// Clickable single-line text with a hover underline.
pub fn link(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: egui::FontId,
    color: Color32,
) -> Response {
    let response = ui.add(
        egui::Label::new(egui::RichText::new(text).font(font).color(color))
            .truncate()
            .selectable(false)
            .sense(Sense::click()),
    );
    if response.hovered() {
        let rect = response.rect;
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, color));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn section_title(ui: &mut egui::Ui, palette: &Palette, label: &str) -> Response {
    text(ui, label, bold(17.0), palette.text)
}

pub fn subtle(ui: &mut egui::Ui, palette: &Palette, label: &str) -> Response {
    text(ui, label, regular(13.0), palette.secondary)
}

/// Mixes two colors; `t = 1` returns `b`.
pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// The deeper end of a bubble's gradient from `top`, as Messages runs cyan
/// into blue: a little darker and richer, its hue leaning to the nearest of
/// red, green and blue, which are darker than the hues between them (yellow
/// runs to amber, purple to blue). Never toward grey, and only as far as
/// `text` still reads on it at 4.5:1.
fn deeper_shade(top: Color32, text: Color32) -> Color32 {
    const LEAN: f32 = 9.0 / 360.0;
    let part = |value: u8| f32::from(value) / 255.0;
    // As the eye spaces them (gamma), where a small step stays small.
    let (hue, saturation, value) =
        egui::ecolor::hsv_from_rgb([part(top.r()), part(top.g()), part(top.b())]);
    let nearest = (hue * 3.0).round() / 3.0;
    let [r, g, b] = egui::ecolor::rgb_from_hsv((
        (hue + (nearest - hue).clamp(-LEAN, LEAN)).rem_euclid(1.0),
        (saturation * 1.2).min(1.0),
        value * if text == Color32::WHITE { 0.85 } else { 0.97 },
    ))
    .map(|part| (part * 255.0).round() as u8);
    let deep = Color32::from_rgb(r, g, b);
    (0..=20)
        .rev()
        .map(|step| blend(top, deep, step as f32 / 20.0))
        .find(|shade| contrast(*shade, text) >= 4.5)
        .unwrap_or(top)
}

/// WCAG contrast ratio between two opaque colours, from 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.0;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color`, blended toward `toward` only as far as needed to reach `target`
/// contrast on `background`.
pub fn readable_on(background: Color32, color: Color32, toward: Color32, target: f32) -> Color32 {
    let mut step = 0.0;
    loop {
        let candidate = blend(color, toward, step);
        if step >= 1.0 || contrast(candidate, background) >= target {
            return candidate;
        }
        step = (step + 0.05_f32).min(1.0);
    }
}

/// Whether the system draws Liquid Glass: macOS 26 or later. Earlier
/// macOS (15 and before) gets plain, opaque controls in its own style, as
/// AppKit draws them there. Read once from the system's version file.
pub fn macos_liquid_glass() -> bool {
    #[cfg(target_os = "macos")]
    {
        static GLASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *GLASS.get_or_init(|| {
            std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
                .ok()
                .and_then(|plist| {
                    let after = plist.split("<key>ProductVersion</key>").nth(1)?;
                    let version = after.split("<string>").nth(1)?.split('<').next()?;
                    version.split('.').next()?.trim().parse::<u32>().ok()
                })
                .is_none_or(|major| major >= 26)
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Native macOS layout, also selectable in offline layout previews.
pub fn macos_chrome(ctx: &egui::Context) -> bool {
    #[cfg(any(test, feature = "demo"))]
    if ctx.data(|data| {
        data.get_temp::<bool>(egui::Id::new("macos-preview"))
            .unwrap_or(false)
    }) {
        return true;
    }
    let _ = ctx;
    cfg!(target_os = "macos")
}

#[cfg(any(test, feature = "demo"))]
pub fn preview_macos(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("macos-preview"), true));
}

/// Horizontal clearance for the window's buttons at the left of its top
/// edge: the macOS traffic lights, which do not scale with UI zoom, or the
/// round buttons Zeus draws on GNOME's title line (`ui::frame`). Zero
/// elsewhere.
pub fn traffic_light_inset(ctx: &egui::Context) -> f32 {
    if cfg!(target_os = "macos") {
        fastframe_titlebar::footprint(ctx, TOP_BAR_HEIGHT).left
    } else if macos_chrome(ctx) && !ctx.input(|input| input.viewport().fullscreen.unwrap_or(false))
    {
        // The demo's preview of the macOS layout on other platforms.
        fastframe_titlebar::TRAFFIC_LIGHTS_WIDTH / ctx.zoom_factor()
    } else {
        crate::ui::frame::left_inset(ctx)
    }
}

/// Whether the window's buttons sit on the headers' title line at the top
/// left, so the headers that reach that corner leave them room: the macOS
/// traffic lights, or the buttons Zeus draws on GNOME when the desktop puts
/// them all on the left.
pub fn buttons_in_headers(ctx: &egui::Context) -> bool {
    macos_chrome(ctx) || crate::ui::frame::in_headers(ctx)
}

/// Whether the headers run to the window's top edge and share it with the
/// window's buttons: macOS's hidden title bar, or the frame Zeus draws on
/// GNOME with its buttons on the title line. The headers' tops then drag the
/// window.
pub fn chrome_in_headers(ctx: &egui::Context) -> bool {
    macos_chrome(ctx) || crate::ui::frame::drags_headers(ctx)
}

/// Traffic-light strip used only while linking, before the chat header exists.
pub fn titlebar_inset(ctx: &egui::Context) -> f32 {
    if macos_chrome(ctx) && !ctx.input(|input| input.viewport().fullscreen.unwrap_or(false)) {
        28.0 / ctx.zoom_factor()
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn morph_phase_runs_from_small_and_clear_to_full() {
        assert_eq!(super::morph_phase(0.0, true), (0.6, 0.0));
        assert_eq!(super::morph_phase(1.0, true), (1.0, 1.0));
        assert_eq!(super::morph_phase(0.0, false), (1.0, 1.0));
        assert_eq!(super::morph_phase(1.0, false), (0.6, 0.0));
        let (scale, alpha) = super::morph_phase(0.5, true);
        assert!((scale - 0.8).abs() < 1e-6 && (alpha - 0.5).abs() < 1e-6);
    }

    use super::*;

    /// Rebuilding the atlas installs the very fonts again, so epaint starts a
    /// fresh glyph atlas, and text still lays out.
    #[test]
    fn rebuilding_the_atlas_installs_the_same_fonts_under_a_new_marker() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let markers = |ctx: &egui::Context| -> Vec<String> {
            ctx.fonts(|fonts| {
                fonts
                    .definitions()
                    .families
                    .keys()
                    .filter_map(|family| match family {
                        egui::FontFamily::Name(name) if name.starts_with("zeus-atlas-") => {
                            Some(name.to_string())
                        }
                        _ => None,
                    })
                    .collect()
            })
        };
        let before = markers(&ctx);
        assert_eq!(before.len(), 1);
        rebuild_font_atlas(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let after = markers(&ctx);
        assert_eq!(after.len(), 1);
        assert_ne!(before, after, "the fonts are installed anew");
        // Text still lays out afterwards, in the interface and tabular faces.
        ctx.fonts_mut(|fonts| {
            for font in [
                regular(14.0),
                medium(14.0),
                semibold(14.0),
                tabular(fastframe_fonts::Weight::Medium, 14.0),
            ] {
                let galley = fonts.layout_no_wrap("Zeus".into(), font, egui::Color32::WHITE);
                assert!(galley.size().x > 0.0);
            }
        });
    }

    /// Timers count in Inter's tabular figures whatever face draws the
    /// rest, and fall back like the interface text of their weight.
    #[test]
    fn timers_count_in_figures_of_one_width() {
        use fastframe_fonts::Weight;
        let mut fonts = fastframe_fonts::FontSetup::default().definitions();
        add_tabular(&mut fonts);
        for weight in Weight::ALL {
            let family = &fonts.families[&tabular_family(weight)];
            assert_eq!(family[0], format!("zapfast-tabular-{}", weight.name()));
            assert_eq!(family[1..], fonts.families[&weight.family()][..]);
        }
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let widths: Vec<f32> = ["0:00", "1:11", "8:48"]
            .into_iter()
            .map(|time| {
                ctx.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap(
                            time.into(),
                            tabular(Weight::Medium, 14.0),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x
                })
            })
            .collect();
        ctx.tex_manager().write().take_delta().clear();
        assert!(
            widths.iter().all(|width| (width - widths[0]).abs() < 0.01),
            "{widths:?}"
        );
    }

    #[test]
    fn raised_surfaces_get_a_lit_edge_and_a_denser_shadow() {
        let preset = |name: &str| {
            crate::theme::presets()
                .find(|theme| theme.filename == name)
                .unwrap()
                .palette
        };
        // A mid-dark custom palette follows too.
        let mut mid = Palette::dark();
        mid.chat = Color32::from_rgb(0x3a, 0x3f, 0x4b);
        mid.bubble_in = Color32::from_rgb(0x4c, 0x52, 0x60);
        let palettes = [
            Palette::dark(),
            preset("Catppuccin.json"),
            mid,
            Palette::light(),
            preset("Catppuccin Latte.json"),
        ];
        let luminance = |color: Color32| contrast(color, Color32::BLACK);
        for palette in palettes {
            for fill in [palette.bubble_in, palette.bubble_out, palette.panel] {
                let edge = palette.raised_edge(fill);
                // Lighter than the surface, or the same where it is white.
                assert!(
                    luminance(edge) > luminance(fill) || fill == Color32::WHITE,
                    "{fill:?} -> {edge:?}"
                );
                if palette.dark {
                    // Close to a bubble: a hint, not an outline.
                    if fill != palette.panel {
                        let lift = contrast(edge, palette.chat) / contrast(fill, palette.chat);
                        assert!(lift > 1.05 && lift < 1.6, "{fill:?} -> {edge:?}: {lift}");
                    }
                } else {
                    // Toward white, never toward the dark text.
                    assert_eq!(edge, fill.lerp_to_gamma(Color32::WHITE, LIGHT_EDGE_TINT));
                }
            }
            // The same lift in every theme, as heavy as the light theme's.
            let shadow = palette.bubble_shadow();
            assert_eq!((shadow.offset, shadow.blur), ([0, 2], 6));
            assert_eq!(
                shadow.color,
                Palette::light().bubble_shadow().color,
                "{:?}",
                palette.shadow
            );
        }
    }

    /// A message menu's shadow is five layers, each lower, softer and
    /// fainter than the one before, in the palette's own shadow hue, and
    /// half as strong again and more in a dark palette, which also lights
    /// the menu's edge from inside.
    #[test]
    fn a_message_menu_casts_a_layered_shadow() {
        let mut tinted = Palette::light();
        tinted.shadow = Color32::from_rgba_unmultiplied(0x20, 0x10, 0x40, 90);
        let light = tinted.menu_shadows();
        for pair in light.windows(2) {
            let (near, far) = (pair[0], pair[1]);
            assert!(far.offset[1] > near.offset[1], "{near:?} then {far:?}");
            assert!(far.blur > near.blur, "{near:?} then {far:?}");
            assert!(far.color.a() < near.color.a(), "{near:?} then {far:?}");
        }
        // The densest layer keeps the palette's hue; the faintest ones are
        // too faint to keep it exactly through premultiplied alpha.
        let [r, g, b, _] = light[0].color.to_srgba_unmultiplied();
        for (channel, hue) in [(r, 0x20u8), (g, 0x10), (b, 0x40)] {
            assert!(channel.abs_diff(hue) <= 8, "{:?}", light[0]);
        }
        assert!(tinted.menu_inner_edge().is_none());
        let mut dark = tinted;
        dark.dark = true;
        for (on_light, on_dark) in light.iter().zip(dark.menu_shadows()) {
            assert_eq!(
                (on_light.offset, on_light.blur, on_light.spread),
                (on_dark.offset, on_dark.blur, on_dark.spread)
            );
            assert!(
                on_dark.color.a() > on_light.color.a(),
                "{on_light:?} and {on_dark:?}"
            );
        }
        assert!(dark.menu_inner_edge().is_some());
    }

    /// The palette decides the theme, and the desktop's rendering its text
    /// options: linear coverage in both themes on Linux, as GTK draws it.
    #[test]
    fn text_follows_the_desktop_rendering_in_both_themes() {
        let rendering = text_rendering();
        for palette in [Palette::dark(), Palette::light()] {
            let ctx = egui::Context::default();
            apply(&ctx, &palette);
            let options = ctx.global_style().visuals.text_options;
            assert_eq!(
                options.color_transfer_function,
                rendering.color_transfer_function(palette.dark),
                "dark: {}",
                palette.dark
            );
            assert_eq!(options.subpixel_binning, rendering.subpixel_positioning);
            #[cfg(target_os = "linux")]
            assert_eq!(
                options.color_transfer_function,
                egui::epaint::FontColorTransferFunction::Off
            );
        }
    }

    fn assert_readable(name: &str, pairs: &[(&str, Color32, Color32)], target: f32) {
        for (what, color, background) in pairs {
            let ratio = contrast(*color, *background);
            assert!(
                ratio >= target,
                "{name}: {what} is {ratio:.2}:1, needs {target}:1"
            );
        }
    }

    /// Secondary and dim carry real content: previews, times, numbers,
    /// hints. They must reach WCAG AA wherever the built-in themes put them.
    #[test]
    fn built_in_text_colours_reach_aa() {
        for (name, p) in [
            ("dark", Palette::dark()),
            ("light", Palette::light()),
            ("messages", Palette::messages()),
            ("messages light", Palette::messages_light()),
        ] {
            let mut pairs = Vec::new();
            for (surface, background) in [
                ("window", p.window),
                ("panel", p.panel),
                ("surface", p.surface),
                ("menu", p.overlay),
            ] {
                pairs.push((
                    "secondary on ".to_owned() + surface,
                    p.secondary,
                    background,
                ));
                pairs.push(("dim on ".to_owned() + surface, p.dim, background));
            }
            // The Messages palettes take the Mac's system blue as their
            // accent, with white labels on it, exactly as macOS draws its
            // own controls; Apple accepts under 4.5:1 there, so they are
            // checked against Apple's colours in `messages_accent_is_apples`
            // instead. Their text colours above still reach AA.
            if p.bubbles != BubbleStyle::Messages {
                pairs.push(("accent text on panel".into(), p.accent, p.panel));
                // WhatsApp light fills the button with #51a768 and draws
                // white on it, about 2.97:1, as the macOS app does. Checked
                // in `whatsapp_light_fills_buttons_as_whatsapp_does`.
                if !(p.whatsapp && !p.dark) {
                    pairs.push(("button label on accent".into(), p.on_accent, p.accent_fill));
                }
            }
            let pairs: Vec<_> = pairs
                .iter()
                .map(|(what, color, background)| (what.as_str(), *color, *background))
                .collect();
            assert_readable(name, &pairs, 4.5);
        }
        let light = Palette::light();
        assert_readable(
            "light",
            &[
                ("secondary on chat", light.secondary, light.chat),
                ("dim on chat", light.dim, light.chat),
            ],
            4.5,
        );
    }

    /// Links in others' Messages bubbles reach WCAG AA, as does their
    /// secondary text.
    #[test]
    fn links_read_on_messages_bubbles() {
        for palette in [Palette::messages(), Palette::messages_light()] {
            let fill = palette.bubble_in;
            let inside = palette.on_bubble(false);
            for (what, color) in [("link", inside.link), ("secondary", inside.secondary)] {
                let ratio = contrast(color, fill);
                assert!(ratio >= 4.5, "dark {}, {what}: {ratio:.2}:1", palette.dark);
            }
        }
    }

    /// WhatsApp light fills buttons with #51a768 and draws white on it, as
    /// the macOS app does. White on that green is about 2.97:1. Green text
    /// and icons on white stay the darker accent, which reaches 4.5:1.
    /// Dark uses #51a768 for both, with near-black on the fill.
    #[test]
    fn whatsapp_light_fills_buttons_as_whatsapp_does() {
        let light = Palette::light();
        assert_eq!(light.accent, Color32::from_rgb(0x4a, 0x81, 0x64));
        assert_eq!(light.accent_fill, Color32::from_rgb(0x51, 0xa7, 0x68));
        assert_eq!(light.on_accent, Color32::WHITE);
        let dark = Palette::dark();
        assert_eq!(dark.accent, Color32::from_rgb(0x51, 0xa7, 0x68));
        assert_eq!(dark.accent_fill, dark.accent);
        assert_eq!(dark.on_accent, Color32::from_rgb(0x0a, 0x0a, 0x0a));
    }

    /// Filled controls match the accent everywhere except WhatsApp light,
    /// or deepen under their label until it reads (4.5:1). A palette saved
    /// before `accent_fill` existed still loads, and the fill then is the
    /// accent.
    #[test]
    fn accent_fill_matches_the_accent_outside_whatsapp_light() {
        for palette in [
            Palette::dark(),
            Palette::messages(),
            Palette::messages_light(),
            Palette::nothing_dark(),
            Palette::nothing_light(),
            Palette::nothing_tinted([0xff, 0x45, 0x3a]),
            Palette::light().with_accent([0x00, 0x88, 0xff]),
        ] {
            assert!(
                palette.accent_fill == palette.accent
                    || contrast(palette.on_accent, palette.accent_fill) >= 4.5,
                "{palette:?}"
            );
        }
        for theme in presets() {
            assert_eq!(
                theme.palette.accent_fill, theme.palette.accent,
                "{}",
                theme.filename
            );
        }
        let parsed: Palette =
            fastframe_theme::parse_palette(r##"{"base":"light","colors":{"accent":"#203040"}}"##)
                .unwrap();
        assert_eq!(parsed.accent, Color32::from_rgb(0x20, 0x30, 0x40));
        assert_eq!(parsed.accent_fill, parsed.accent);
        let mut stored = serde_json::to_value(Palette::light()).unwrap();
        assert!(
            stored
                .as_object_mut()
                .unwrap()
                .remove("accent_fill")
                .is_some()
        );
        let loaded: Palette = serde_json::from_value(stored).unwrap();
        assert_eq!(loaded.accent_fill, loaded.accent);
        assert_eq!(loaded.bubbles, BubbleStyle::WhatsApp);
    }

    /// WhatsApp's placeholders are a pale fill and a shaded glyph of the
    /// same hue. Zeus and Messages keep the saturated fill and a white glyph.
    #[test]
    fn whatsapp_placeholders_shade_the_glyph_and_other_looks_stay_white() {
        let hue = 200.0;
        assert_eq!(
            Palette::nothing_light().avatar(hue),
            Color32::from_rgb(114, 173, 202)
        );
        assert_eq!(
            Palette::nothing_dark().avatar(hue),
            Color32::from_rgb(66, 121, 148)
        );
        assert_eq!(Palette::messages().avatar_glyph(hue), Color32::WHITE);
        assert_eq!(Palette::nothing_light().avatar_glyph(hue), Color32::WHITE);
        let light = Palette::light();
        assert_ne!(light.avatar(hue), Palette::nothing_light().avatar(hue));
        assert_ne!(light.avatar_glyph(hue), Color32::WHITE);
        assert!(contrast(light.avatar_glyph(hue), light.avatar(hue)) >= 3.0);
        assert!(contrast(light.avatar_glyph(60.0), light.avatar(60.0)) >= 3.0);
        let dark = Palette::dark();
        assert!(contrast(dark.avatar_glyph(hue), dark.avatar(hue)) >= 3.0);
    }

    /// The built-in WhatsApp palettes carry the look. Zeus, Messages, every
    /// other chat theme, every preset file and a parsed palette do not, so
    /// a preset keeps the saturated avatar.
    #[test]
    fn only_the_built_in_whatsapp_look_carries_its_flag() {
        assert!(Palette::dark().whatsapp);
        assert!(Palette::light().whatsapp);
        assert!(Palette::dark().with_accent([0xff, 0x45, 0x3a]).whatsapp);
        assert!(Palette::light().with_accent([0x00, 0x88, 0xff]).whatsapp);
        let accents = crate::chat_themes::Accent::ALL;
        for dark in [false, true] {
            for accent in accents {
                let palette = crate::chat_themes::ChatTheme::WhatsApp.palette(dark, accent);
                assert!(palette.whatsapp, "{dark} {accent:?}");
            }
            let own = crate::chat_themes::CustomAccent {
                hue: 20.0,
                strength: 0.7,
                gray: None,
            };
            let wheeled = crate::chat_themes::ChatTheme::WhatsApp.palette_with(
                dark,
                crate::chat_themes::Accent::Theme,
                Some(own),
            );
            assert!(wheeled.whatsapp);
        }
        for palette in [
            Palette::nothing_dark(),
            Palette::nothing_light(),
            Palette::nothing_tinted([0xff, 0x45, 0x3a]),
            Palette::messages(),
            Palette::messages_light(),
        ] {
            assert!(!palette.whatsapp);
        }
        for theme in crate::chat_themes::ChatTheme::ALL {
            if theme == crate::chat_themes::ChatTheme::WhatsApp {
                continue;
            }
            for dark in [false, true] {
                let palette = theme.palette(dark, crate::chat_themes::Accent::Theme);
                assert!(!palette.whatsapp, "{}", theme.label());
            }
        }
        let hue = 200.0;
        for theme in presets() {
            let palette = theme.palette;
            assert!(!palette.whatsapp, "{}", theme.filename);
            let (saturation, lightness) = if palette.dark {
                (0.38, 0.42)
            } else {
                (0.45, 0.62)
            };
            assert_eq!(
                palette.avatar(hue),
                hsl(hue, saturation, lightness),
                "{}",
                theme.filename
            );
            assert_eq!(
                palette.avatar_glyph(hue),
                Color32::WHITE,
                "{}",
                theme.filename
            );
            assert_eq!(
                palette.rail(),
                palette.shaded_rail(palette.sidebar()),
                "{}",
                theme.filename
            );
            assert_eq!(palette.column(), palette.rail(), "{}", theme.filename);
            let head = palette.shaded_rail(palette.panel);
            let [r, g, b, _] = head.to_array();
            assert_eq!(
                palette.titlebar(),
                Color32::from_rgb(r, g, b),
                "{}",
                theme.filename
            );
        }
        let parsed: Palette =
            fastframe_theme::parse_palette(r##"{"base":"dark","colors":{"window":"#101010"}}"##)
                .unwrap();
        assert!(!parsed.whatsapp);
        assert_eq!(parsed.bubbles, BubbleStyle::WhatsApp);
        let loaded: Palette =
            serde_json::from_value(serde_json::to_value(Palette::light()).unwrap()).unwrap();
        assert!(!loaded.whatsapp);
        assert_eq!(loaded.bubbles, BubbleStyle::WhatsApp);
    }

    /// The Messages palettes' accent is the Mac's system blue
    /// (`NSColor.systemBlue`, macOS 27: `#0088FF` in Aqua, `#0091FF` in
    /// Dark Aqua), with white on it, as macOS draws its controls.
    #[test]
    fn messages_accent_is_apples() {
        let light = Palette::messages_light();
        assert_eq!(light.accent, Color32::from_rgb(0x00, 0x88, 0xff));
        assert_eq!(light.on_accent, Color32::WHITE);
        let dark = Palette::messages();
        assert_eq!(dark.accent, Color32::from_rgb(0x00, 0x91, 0xff));
        assert_eq!(dark.on_accent, Color32::WHITE);
    }

    /// Your own Messages bubbles follow a default Mac exactly rather than
    /// WCAG: iMessage blue with white text, links and ticks on it, which
    /// Apple accepts at under 4.5:1 (about 1.9:1 at the light gradient's
    /// cyan top). Their colours are Apple's, and everything on them is
    /// white, the most any colour reaches on that blue.
    #[test]
    fn own_messages_bubbles_follow_apple() {
        for (palette, blue) in [
            (Palette::messages(), MESSAGES_BLUE_DARK),
            (Palette::messages_light(), MESSAGES_BLUE_LIGHT),
        ] {
            assert_eq!(palette.bubble_out_gradient(), Some((blue[0], blue[1])));
            let inside = palette.on_bubble(true);
            let white = |c: Color32| {
                contrast(c, palette.bubble_out)
                    >= contrast(Color32::WHITE, palette.bubble_out) * 0.9
            };
            assert!(white(inside.text), "dark {}: text", palette.dark);
            assert!(white(inside.link), "dark {}: link", palette.dark);
            assert_eq!(inside.accent, Color32::WHITE);
        }
    }

    /// An accent of your own shades your Messages bubbles to a deeper tone of
    /// itself, the same inside a bubble, where the palette's accent is the
    /// text's ink: yellow used to run to grey down the view.
    #[test]
    fn messages_accents_shade_to_a_deeper_tone_not_to_grey() {
        use crate::chat_themes::{Accent, ChatTheme};
        let spread = |c: Color32| {
            let [r, g, b, _] = c.to_array();
            f32::from(r.max(g).max(b) - r.min(g).min(b))
        };
        for dark in [true, false] {
            for accent in Accent::ALL {
                let palette = ChatTheme::Messages.palette(dark, accent);
                let name = format!("dark={dark} {accent:?}");
                let (top, bottom) = palette.bubble_out_gradient().expect("a gradient");
                let inside = palette.on_bubble(true);
                assert_eq!(inside.bubble_out_gradient(), Some((top, bottom)), "{name}");
                if palette.apple_blue() {
                    continue;
                }
                assert!(
                    spread(bottom) >= spread(top) * 0.9 - 2.0,
                    "{name}: {top:?} fades to {bottom:?}"
                );
                assert!(contrast(inside.text, bottom) >= 4.5, "{name}: text");
            }
        }
    }

    /// Any theme in the iMessage style keeps its colours and reads as well
    /// as before: text at 4.5:1 on both ends of your own bubbles' shade and
    /// on others', which stand off the chat and from each other unaided.
    #[test]
    fn every_theme_reads_in_the_imessage_style() {
        use crate::chat_themes::{Accent, ChatTheme};
        for theme in ChatTheme::ALL {
            for dark in [true, false] {
                for accent in Accent::ALL {
                    let own = theme.palette(dark, accent);
                    let styled = own.in_imessage_style();
                    let name = format!("{} dark={dark} {accent:?}", theme.label());
                    assert_eq!(styled.bubbles, BubbleStyle::Messages, "{name}");
                    assert_eq!(styled.in_imessage_style(), styled, "{name}: once is enough");
                    if theme == ChatTheme::Messages {
                        assert_eq!(styled, own, "{name}: already Apple's");
                        continue;
                    }
                    assert_eq!(
                        (styled.look, styled.panel, styled.chat, styled.accent),
                        (own.look, own.panel, own.chat, own.accent),
                        "{name}"
                    );
                    assert_eq!(
                        styled.selected_row(),
                        styled,
                        "{name}: the list keeps its row"
                    );
                    assert_ne!(styled.bubble_in, styled.chat, "{name}");
                    assert_ne!(styled.bubble_out, styled.bubble_in, "{name}");
                    let (top, bottom) = styled.bubble_out_gradient().expect("a shade");
                    let (mine, theirs) = (styled.on_bubble(true), styled.on_bubble(false));
                    assert_readable(
                        &name,
                        &[
                            ("own text at the top", mine.text, top),
                            ("own text at the bottom", mine.text, bottom),
                            ("own small text", mine.secondary, styled.bubble_out),
                            ("their text", theirs.text, styled.bubble_in),
                            ("their small text", theirs.secondary, styled.bubble_in),
                        ],
                        4.5,
                    );
                }
            }
        }
    }

    /// A selected row in the Messages lists is the accent with white on it,
    /// as macOS fills a sidebar's, its badges the other way round. The other
    /// looks keep the list's own colours.
    #[test]
    fn only_messages_turns_a_selected_row_white_on_the_accent() {
        for palette in [Palette::messages(), Palette::messages_light()] {
            let row = palette.selected_row();
            let best = contrast(Color32::WHITE, palette.accent_fill);
            for color in [row.text, row.secondary, row.dim, row.read, row.danger] {
                assert!(contrast(color, palette.accent_fill) >= best * 0.8);
            }
            assert_eq!(
                (row.accent_fill, row.on_accent),
                (Color32::WHITE, palette.accent_fill)
            );
        }
        for palette in [
            Palette::dark(),
            Palette::light(),
            Palette::nothing_dark(),
            Palette::nothing_light(),
        ] {
            assert_eq!(palette.selected_row(), palette);
            assert_eq!(palette.scroll_handle(), palette.accent);
        }
    }

    /// The bubble style never comes from a stored palette, so a cached or
    /// edited one cannot turn a custom theme into the Messages style.
    #[test]
    fn stored_palettes_keep_whatsapp_bubbles() {
        let mut stored = serde_json::to_value(Palette::messages()).unwrap();
        stored["bubbles"] = "messages".into();
        let palette: Palette = serde_json::from_value(stored).unwrap();
        assert_eq!(palette.bubbles, BubbleStyle::WhatsApp);
    }

    /// WhatsApp's look draws glass (its frosted header, composer and menus)
    /// while Glass is short of Solid, and its window stays opaque; Zeus and
    /// Messages keep their window material.
    #[test]
    fn whatsapp_glass_follows_the_slider_and_keeps_its_window() {
        let whatsapp = Palette::dark();
        let zeus = Palette::nothing_dark();
        let before = crate::backdrop::glass();
        crate::backdrop::set_glass(crate::backdrop::GLASS_DEFAULT);
        assert!(whatsapp.vibrant());
        assert!(!whatsapp.shows_desktop());
        assert!(zeus.vibrant() && zeus.shows_desktop());
        crate::backdrop::set_glass(1.0);
        assert!(!whatsapp.vibrant());
        assert!(zeus.vibrant());
        crate::backdrop::set_glass(before);
    }

    /// The system title bar's colour is opaque and the same at every Glass.
    #[test]
    fn titlebar_ignores_glass() {
        for palette in [
            Palette::dark(),
            Palette::light(),
            Palette::nothing_dark(),
            Palette::nothing_light(),
        ] {
            let before = crate::backdrop::glass();
            crate::backdrop::set_glass(0.0);
            let clear = palette.titlebar();
            crate::backdrop::set_glass(1.0);
            let solid = palette.titlebar();
            crate::backdrop::set_glass(before);
            assert_eq!(clear, solid);
            assert!(clear.is_opaque());
        }
    }

    /// Bubble contents stay readable for every palette, custom ones included.
    #[test]
    fn bubble_text_is_readable_in_every_palette() {
        let palettes = [
            ("dark", Palette::dark()),
            ("light", Palette::light()),
            ("messages", Palette::messages()),
            ("messages light", Palette::messages_light()),
        ]
        .into_iter()
        .map(|(name, palette)| (name.to_owned(), palette))
        .chain(presets().map(|theme| (theme.filename.clone(), theme.palette)));
        for (name, palette) in palettes {
            for own in [false, true] {
                // Your own Messages bubbles are Apple's white on iMessage
                // blue: see `own_messages_bubbles_follow_apple`.
                if own && palette.bubbles == BubbleStyle::Messages {
                    continue;
                }
                let fill = if own {
                    palette.bubble_out
                } else {
                    palette.bubble_in
                };
                let bubble = palette.on_bubble(own);
                let name = format!("{name}, {} bubble", if own { "own" } else { "their" });
                assert_readable(
                    &name,
                    &[
                        ("text", bubble.text, fill),
                        ("secondary", bubble.secondary, fill),
                        ("dim", bubble.dim, fill),
                    ],
                    4.5,
                );
                assert_readable(&name, &[("read ticks", bubble.read, fill)], 3.0);
            }
        }
    }

    /// WCAG contrast ratio between two opaque colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |color: Color32| {
            let linear = egui::Rgba::from(color);
            0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
        };
        let (light, dark) = {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b), a.min(b))
        };
        (light + 0.05) / (dark + 0.05)
    }

    #[test]
    fn spotifast_palettes_also_colour_the_conversation() {
        let themes: Vec<_> = presets().collect();
        assert_eq!(themes.len(), 8);
        for theme in themes {
            let palette = theme.palette;
            assert_eq!(palette.chat, palette.window);
            assert_eq!(
                palette.bubble_in,
                palette.surface.lerp_to_gamma(palette.text, 0.05)
            );
            assert_ne!(palette.bubble_out, palette.bubble_in);
            assert_eq!(palette.link, palette.accent);
            // Bubbles stand out from the chat more than surfaces do, and
            // their text stays readable.
            let name = &theme.filename;
            assert!(
                contrast(palette.bubble_in, palette.chat) > contrast(palette.surface, palette.chat),
                "{name}: incoming bubbles stand out"
            );
            assert!(
                contrast(palette.bubble_out, palette.chat) > 1.35,
                "{name}: outgoing bubbles stand out"
            );
            for bubble in [palette.bubble_in, palette.bubble_out] {
                assert!(
                    contrast(palette.text, bubble) >= 4.5,
                    "{name}: text on {bubble:?} is readable"
                );
            }
            assert_eq!(
                palette.dark,
                !matches!(
                    theme.filename.as_str(),
                    "Catppuccin Latte.json" | "Rose Pine Dawn.json"
                )
            );
        }
    }

    #[test]
    fn rose_pine_dawn_hovered_primary_buttons_keep_readable_content() {
        let palette = presets()
            .find(|theme| theme.filename == "Rose Pine Dawn.json")
            .unwrap()
            .palette;
        let ratio = contrast(palette.on_accent, palette.accent_hover);
        assert!(ratio >= 4.5, "hover contrast is only {ratio:.2}:1");
    }

    /// Every colour ZapFast has can be set by name, including the chat
    /// colours Spotifast's palettes lack; explicit ones win over derived ones.
    #[test]
    fn palette_files_set_every_colour_and_keep_explicit_chat_colours() {
        let palette: Palette = fastframe_theme::parse_palette(
            r##"{"base":"light","colors":{"window":"#101010","accent":"#203040","chat":"#010203","bubble_out":"#040506","shadow":"#00000080"}}"##,
        )
        .unwrap();
        assert!(!palette.dark);
        assert_eq!(palette.chat, Color32::from_rgb(1, 2, 3));
        assert_eq!(palette.bubble_out, Color32::from_rgb(4, 5, 6));
        assert_eq!(palette.link, Color32::from_rgb(0x20, 0x30, 0x40));
        assert_eq!(palette.shadow, Color32::from_black_alpha(128));
        assert_eq!(palette.panel, Palette::light().panel);
        for name in [
            "window",
            "panel",
            "surface",
            "surface_hover",
            "surface_active",
            "outline",
            "text",
            "secondary",
            "dim",
            "accent",
            "accent_hover",
            "on_accent",
            "danger",
            "warning",
            "overlay",
            "shadow",
            "chat",
            "bubble_in",
            "bubble_out",
            "link",
            "read",
        ] {
            let mut palette = Palette::dark();
            assert!(
                fastframe_theme::Palette::set(&mut palette, name, Color32::RED),
                "{name}"
            );
        }
        assert!(
            fastframe_theme::parse_palette::<Palette>(r##"{"colors":{"typo":"#ffffff"}}"##)
                .is_err()
        );
    }

    /// ZapFast's Omarchy template adds the chat colours to the base ones and
    /// renders as Omarchy's own renderer does.
    #[test]
    fn the_omarchy_template_renders_like_omarchy_in_light_and_dark_themes() {
        const TEMPLATE: &str = include_str!("../contrib/omarchy/zapfast.json.tpl");
        for (colors, expected) in [
            (
                include_str!("../tests/fixtures/omarchy/catppuccin.tsv"),
                include_str!("../tests/fixtures/omarchy/catppuccin.json"),
            ),
            (
                include_str!("../tests/fixtures/omarchy/catppuccin-latte.tsv"),
                include_str!("../tests/fixtures/omarchy/catppuccin-latte.json"),
            ),
        ] {
            let actual =
                fastframe_theme::omarchy::render_seed::<Palette>(TEMPLATE, colors).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&actual).unwrap(),
                serde_json::from_str::<serde_json::Value>(expected).unwrap()
            );
        }
        assert_eq!(DESKTOP_THEMES.omarchy_template, TEMPLATE);
        // A copy of the current template is never taken for an outdated one.
        assert!(
            !DESKTOP_THEMES
                .omarchy_previous_templates
                .contains(&TEMPLATE)
        );
    }

    /// The hook packages install must be the one fastframe-theme describes.
    /// A Windows checkout may turn its line endings into CRLF.
    #[test]
    fn the_shipped_omarchy_hook_has_not_drifted() {
        assert_eq!(
            include_str!("../contrib/omarchy/zapfast-theme").replace("\r\n", "\n"),
            fastframe_theme::omarchy::hook_script("zapfast")
        );
    }

    #[test]
    fn readable_on_leaves_a_readable_colour_alone() {
        let light = Palette::light();
        assert_eq!(
            readable_on(light.bubble_in, light.secondary, light.text, 4.5),
            light.secondary
        );
    }

    #[test]
    fn hsl_hits_the_primaries() {
        assert_eq!(hsl(0.0, 1.0, 0.5), Color32::from_rgb(255, 0, 0));
        assert_eq!(hsl(120.0, 1.0, 0.5), Color32::from_rgb(0, 255, 0));
        assert_eq!(hsl(240.0, 1.0, 0.5), Color32::from_rgb(0, 0, 255));
    }
}

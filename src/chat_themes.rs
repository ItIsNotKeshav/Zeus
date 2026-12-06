//! The chat themes Settings offers: Zeus's own, WhatsApp's and Messages',
//! and the named palettes ported from Agent Orchestrator
//! (github.com/OrchestratorInc/agent-orchestrator,
//! `packages/shared/theme/palettes.ts`, Apache-2.0). Each comes in a dark and
//! a light version; the mode and an optional accent are chosen beside it.

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::theme::{Palette, blend};

/// The family of colours the window is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChatTheme {
    /// Zeus's own monochrome glass look, the default for new installs.
    #[default]
    Zeus,
    /// WhatsApp's own colours.
    WhatsApp,
    /// macOS's greys with bubbles shaped as Messages draws them.
    Messages,
    Orchestrate,
    Vercel,
    #[serde(rename = "github")]
    GitHub,
    One,
    Catppuccin,
    TokyoNight,
    Dracula,
    Nord,
    Gruvbox,
    RosePine,
    Solarized,
    Kanagawa,
    #[serde(rename = "vscode")]
    VsCode,
    Monokai,
    Material,
    Ayu,
    NightOwl,
    Everforest,
    Vitesse,
    Flexoki,
}

impl ChatTheme {
    /// The themes Settings offers, in the order it shows them: the three
    /// looks first, then six presets that differ clearly from one another.
    /// Other variants stay so saved settings still load and render.
    pub const ALL: [ChatTheme; 9] = [
        Self::Zeus,
        Self::WhatsApp,
        Self::Messages,
        Self::Vercel,
        Self::Catppuccin,
        Self::Dracula,
        Self::Nord,
        Self::Gruvbox,
        Self::Solarized,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Zeus => "Zeus",
            Self::WhatsApp => "WhatsApp",
            Self::Messages => "Messages",
            Self::Orchestrate => "Orchestrate",
            Self::Vercel => "Vercel",
            Self::GitHub => "GitHub",
            Self::One => "One",
            Self::Catppuccin => "Catppuccin",
            Self::TokyoNight => "Tokyo Night",
            Self::Dracula => "Dracula",
            Self::Nord => "Nord",
            Self::Gruvbox => "Gruvbox",
            Self::RosePine => "Rosé Pine",
            Self::Solarized => "Solarized",
            Self::Kanagawa => "Kanagawa",
            Self::VsCode => "VS Code",
            Self::Monokai => "Monokai",
            Self::Material => "Material",
            Self::Ayu => "Ayu",
            Self::NightOwl => "Night Owl",
            Self::Everforest => "Everforest",
            Self::Vitesse => "Vitesse",
            Self::Flexoki => "Flexoki",
        }
    }

    /// Whether the theme draws glass: a frosted header and composer, and
    /// where the platform can, the desktop through the window. Every theme
    /// but WhatsApp's.
    pub fn vibrant(self) -> bool {
        self != Self::WhatsApp
    }

    /// The looks a custom style starts from, with a mode and an accent of
    /// your own.
    pub const LOOKS: [ChatTheme; 3] = [Self::Zeus, Self::WhatsApp, Self::Messages];

    /// Whether this is one of [`ChatTheme::LOOKS`] rather than a ready-made
    /// theme.
    pub fn is_look(self) -> bool {
        Self::LOOKS.contains(&self)
    }

    /// How far a ready-made theme washes its surfaces (window, lists, chat,
    /// menus, fields and others' bubbles) toward the accent, so the colour
    /// the reader picks runs through the whole window as Dracula's purple
    /// runs through its own. Each theme takes it at its own strength, over
    /// its own base tones, so two themes in one accent still differ. Light
    /// modes take a little more, since their surfaces were lifted toward
    /// white. `None` for the three looks, which keep their surfaces.
    fn tint_strength(self, dark: bool) -> Option<f32> {
        if self.is_look() {
            return None;
        }
        let strength = match self {
            Self::Vercel => 0.04,
            Self::Gruvbox | Self::Solarized => 0.045,
            _ => 0.055,
        };
        Some(if dark { strength } else { strength * 1.3 })
    }

    /// The hue a theme's surfaces lean to with no accent picked (the
    /// rainbow, "Theme"): its own, as Dracula's dark surfaces already are
    /// purple. `None` keeps the base as it is.
    fn own_tint(self, dark: bool) -> Option<u32> {
        match (self, dark) {
            (Self::Catppuccin, true) => Some(0xb4befe),
            (Self::Catppuccin, false) => Some(0x7287fd),
            (Self::Nord, true) => Some(0x88c0d0),
            (Self::Nord, false) => Some(0x5e81ac),
            (Self::Gruvbox, true) => Some(0xfe8019),
            (Self::Gruvbox, false) => Some(0xd65d0e),
            (Self::Solarized, _) => Some(0x2aa198),
            (Self::Dracula, false) => Some(0xbd93f9),
            _ => None,
        }
    }

    /// The theme's palette in the dark or light mode, with `accent` over its
    /// own: every theme takes one, drawn in the theme's own style.
    pub fn palette(self, dark: bool, accent: Accent) -> Palette {
        self.palette_with(dark, accent, None)
    }

    /// Like [`ChatTheme::palette`], with the reader's own colour from the
    /// wheel taking the place of `accent` unless it sits at the centre.
    pub fn palette_with(self, dark: bool, accent: Accent, custom: Option<CustomAccent>) -> Palette {
        let base = match self {
            Self::Zeus if dark => Palette::nothing_dark(),
            Self::Zeus => Palette::nothing_light(),
            Self::WhatsApp if dark => Palette::dark(),
            Self::WhatsApp => Palette::light(),
            Self::Messages if dark => Palette::messages(),
            Self::Messages => Palette::messages_light(),
            ported => {
                let definition = DEFINITIONS
                    .iter()
                    .find(|definition| definition.theme == ported)
                    .expect("every ported theme has a definition");
                let source = if dark {
                    &definition.dark
                } else {
                    &definition.light
                };
                source.palette(dark)
            }
        };
        let chosen = Accent::chosen_rgb(accent, custom, dark);
        // The picked accent washes the surfaces; with none, the theme's own hue.
        let mut base = base;
        if let Some(strength) = self.tint_strength(dark) {
            // Black and greys would only darken or dull the theme: it keeps
            // its own hue under them.
            let tint = chosen
                .filter(|rgb| !neutral_rgb(*rgb))
                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                .or_else(|| self.own_tint(dark).map(rgb));
            if let Some(tint) = tint {
                tint_surfaces(&mut base, tint, strength);
            }
        }
        // WhatsApp's green and the Mac's blue stay as those apps draw them.
        let brand = chosen.is_none() && matches!(self, Self::WhatsApp | Self::Messages);
        let Some(rgb) = chosen else {
            return base.ensure_contrast(brand);
        };
        let mut palette = base.with_accent(rgb);
        // Ink keeps its black bubbles in the dark: the Messages wash would
        // turn them white under white text.
        if self == Self::Messages && !(dark && rgb == crate::theme::INK_ACCENT) {
            // Messages draws your own balloons saturated, lightest at the
            // top of the view: the accent stands in for its blue, with the
            // accent itself as the deeper end.
            palette.bubble_out = palette
                .accent
                .lerp_to_gamma(Color32::WHITE, if dark { 0.22 } else { 0.3 });
        }
        palette.ensure_contrast(false)
    }
}

/// Whether the window is light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// As the operating system is.
    System,
    Light,
    #[default]
    Dark,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// A colour for buttons, links, ticks and your own bubbles, over the
/// theme's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    /// The theme's own accent.
    #[default]
    Theme,
    /// Ink black: buttons, and your own bubbles with white text on them.
    /// A dark window keeps its light buttons, which black would hide.
    Black,
    /// A neutral grey for buttons, links and your own bubbles.
    Gray,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
}

impl Accent {
    pub const ALL: [Accent; 11] = [
        Self::Theme,
        Self::Black,
        Self::Gray,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
        Self::Pink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Black => "Black",
            Self::Gray => "Gray",
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Teal => "Teal",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
        }
    }

    /// The colour laid over a theme: the reader's own from the wheel unless
    /// it sits at the centre, else the named accent's; `None` keeps the
    /// theme's own accent.
    pub fn chosen_rgb(accent: Accent, custom: Option<CustomAccent>, dark: bool) -> Option<[u8; 3]> {
        custom
            .filter(|custom| custom.strength > CustomAccent::CENTRE)
            .map(|custom| custom.rgb(dark))
            .or_else(|| accent.rgb())
    }

    /// Whether the accent has no hue: black or grey, which the wheel does
    /// not hold, so a pick on it never lands on them.
    pub fn neutral(self) -> bool {
        matches!(self, Self::Black | Self::Gray)
    }

    /// The accent as RGB, the system colours of macOS in Dark Aqua; `None`
    /// keeps the theme's.
    pub fn rgb(self) -> Option<[u8; 3]> {
        match self {
            Self::Theme => None,
            // Pure black, which no place on the wheel gives: the palette
            // draws it as ink (see `Palette::with_accent`).
            Self::Black => Some(crate::theme::INK_ACCENT),
            Self::Gray => Some([0x8e, 0x8e, 0x93]),
            Self::Red => Some([0xff, 0x45, 0x3a]),
            Self::Orange => Some([0xff, 0x9f, 0x0a]),
            Self::Yellow => Some([0xff, 0xd6, 0x0a]),
            Self::Green => Some([0x30, 0xd1, 0x58]),
            Self::Teal => Some([0x40, 0xc8, 0xe0]),
            Self::Blue => Some([0x0a, 0x84, 0xff]),
            Self::Purple => Some([0xbf, 0x5a, 0xf2]),
            Self::Pink => Some([0xff, 0x37, 0x8f]),
        }
    }
}

/// A colour of the reader's own, picked on Settings' colour wheel: a hue in
/// degrees and how far from the centre, 0 being the theme's own accent and 1
/// the wheel's edge. It is stored as a place on the wheel rather than as RGB,
/// so the light and dark modes each draw it at a lightness that reads there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomAccent {
    pub hue: f32,
    pub strength: f32,
    /// A grey from the picker's row of greys instead of a place on the
    /// wheel: its OKLab lightness, the same in both modes. Zero is black,
    /// drawn as [`Accent::Black`] is. Releases before it read the place on
    /// the wheel and leave this out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gray: Option<f32>,
}

impl CustomAccent {
    /// Below this strength the knob counts as the wheel's centre.
    pub const CENTRE: f32 = 0.02;
    const MAX_CHROMA: f32 = 0.19;

    fn lightness(dark: bool) -> f32 {
        if dark { 0.74 } else { 0.62 }
    }

    /// The colour at this place on the wheel in a dark or light mode: OKLCH
    /// at a fixed lightness, chroma growing with strength and pulled in
    /// until it fits sRGB.
    pub fn rgb(self, dark: bool) -> [u8; 3] {
        if let Some(lightness) = self.gray {
            return Self::gray_rgb(lightness);
        }
        let l = Self::lightness(dark);
        let hue = self.hue.to_radians();
        let mut chroma = self.strength.clamp(0.0, 1.0) * Self::MAX_CHROMA;
        loop {
            let lin = oklab_to_linear(l, chroma * hue.cos(), chroma * hue.sin());
            if lin.iter().all(|c| (-1e-4..=1.0 + 1e-4).contains(c)) || chroma <= 0.0 {
                return lin.map(|c| (encode(c.clamp(0.0, 1.0)) * 255.0).round() as u8);
            }
            chroma = (chroma - 0.002).max(0.0);
        }
    }

    /// A grey from the picker's row of greys, at `lightness`.
    pub fn gray(lightness: f32) -> Self {
        Self {
            hue: 0.0,
            strength: 1.0,
            gray: Some(lightness.clamp(0.0, 1.0)),
        }
    }

    /// The colour of a grey at OKLab `lightness`: black at zero, which the
    /// palette draws as ink.
    pub fn gray_rgb(lightness: f32) -> [u8; 3] {
        if lightness <= 0.0 {
            return crate::theme::INK_ACCENT;
        }
        let lin = oklab_to_linear(lightness.min(1.0), 0.0, 0.0);
        lin.map(|c| (encode(c.clamp(0.0, 1.0)) * 255.0).round() as u8)
    }

    /// The same, as a function of its parts, for drawing each dot of the wheel.
    pub fn wheel_rgb(hue: f32, strength: f32, dark: bool) -> [u8; 3] {
        Self {
            hue,
            strength,
            gray: None,
        }
        .rgb(dark)
    }

    /// The place on the wheel nearest an sRGB colour: its OKLCH hue, and its
    /// chroma against the wheel's. Lightness is ignored, since the wheel
    /// draws every dot at one.
    pub fn nearest(rgb: [u8; 3]) -> Self {
        let lin = rgb.map(|c| decode(f32::from(c) / 255.0));
        let [_, a, b] = linear_to_oklab(lin);
        let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
        let strength = (a.hypot(b) / Self::MAX_CHROMA).clamp(0.0, 1.0);
        Self {
            hue,
            strength,
            gray: None,
        }
    }
}

/// Whether `rgb` has next to no hue: black, white or a grey.
fn neutral_rgb([r, g, b]: [u8; 3]) -> bool {
    r.max(g).max(b) - r.min(g).min(b) < 8
}

fn decode(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Björn Ottosson's OKLab to linear sRGB.
fn oklab_to_linear(l: f32, a: f32, b: f32) -> [f32; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// Linear sRGB to OKLab, as `[L, a, b]`.
fn linear_to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// One mode of a ported theme, in the roles Agent Orchestrator names.
struct Source {
    /// Main canvas.
    bg: u32,
    /// The rail, a step darker than `bg` in dark mode.
    sidebar: u32,
    /// Raised cards.
    panel: u32,
    /// Hover, selected and input surfaces.
    element: u32,
    text: u32,
    /// Secondary text, readable (WCAG AA) on `bg`.
    muted: u32,
    accent: u32,
    red: u32,
    yellow: u32,
}

fn rgb(value: u32) -> Color32 {
    let [_, r, g, b] = value.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

impl Source {
    /// Zeus's glass look in the theme's colours: the rail and window in its
    /// darkest step, the chat list on its canvas, the conversation between
    /// the two, and others' bubbles on its element colour (its raised card in
    /// light mode, where that is the lightest).
    fn palette(&self, dark: bool) -> Palette {
        let mut p = if dark {
            Palette::nothing_dark()
        } else {
            Palette::nothing_light()
        };
        let [bg, sidebar, panel, element, text, muted] = [
            self.bg,
            self.sidebar,
            self.panel,
            self.element,
            self.text,
            self.muted,
        ]
        .map(rgb);
        p.text = text;
        p.secondary = muted;
        p.dim = muted;
        p.surface = element;
        p.surface_hover = blend(element, text, 0.07);
        p.surface_active = blend(element, text, 0.13);
        p.outline = blend(element, text, 0.05);
        p.danger = rgb(self.red);
        p.warning = rgb(self.yellow);
        if dark {
            p.window = sidebar;
            p.panel = bg;
            p.chat = blend(bg, sidebar, 0.5);
            p.overlay = panel;
            p.bubble_in = element;
        } else {
            // Shell and conversation lifted toward white, so every light
            // theme reads as bright as WhatsApp's; the hue stays as a tint.
            p.window = blend(bg, Color32::WHITE, 0.5);
            p.panel = blend(panel, Color32::WHITE, 0.6);
            p.chat = blend(blend(bg, element, 0.4), Color32::WHITE, 0.5);
            p.overlay = p.panel;
            // White, so a theme whose card is its canvas still sets others'
            // bubbles off the (now tinted, never pure white) conversation.
            p.bubble_in = Color32::WHITE;
        }
        let [r, g, b, _] = rgb(self.accent).to_array();
        p.with_accent([r, g, b])
    }
}

/// Washes `p`'s surfaces toward `tint` by `amount`: the window, lists and
/// chat fully, menus and fields a little less, others' bubbles by half, so
/// they still stand off the conversation. Text keeps its colour.
fn tint_surfaces(p: &mut Palette, tint: Color32, amount: f32) {
    for (colour, share) in [
        (&mut p.window, 1.0),
        (&mut p.panel, 1.0),
        (&mut p.chat, 1.0),
        (&mut p.overlay, 0.8),
        (&mut p.surface, 0.8),
        (&mut p.surface_hover, 0.8),
        (&mut p.surface_active, 0.8),
        (&mut p.outline, 0.8),
        (&mut p.bubble_in, 0.5),
    ] {
        *colour = blend(*colour, tint, amount * share);
    }
}

/// A ported theme: its dark and light palettes.
struct Definition {
    theme: ChatTheme,
    dark: Source,
    light: Source,
}

/// Agent Orchestrator's themes, as its `THEMES` lists them.
#[rustfmt::skip]
const DEFINITIONS: [Definition; 20] = [
    Definition {
        theme: ChatTheme::Orchestrate,
        dark: Source { bg: 0x181819, sidebar: 0x111212, panel: 0x212223, element: 0x2c2d2d, text: 0xf4f5f6, muted: 0xa4a5a6, accent: 0x79b0dc, red: 0xff6467, yellow: 0xfacc15 },
        light: Source { bg: 0xf5f5f5, sidebar: 0xeeeeee, panel: 0xffffff, element: 0xe9e9e9, text: 0x121212, muted: 0x636363, accent: 0x304c83, red: 0xe7000b, yellow: 0xca8a04 },
    },
    Definition {
        theme: ChatTheme::Vercel,
        dark: Source { bg: 0x0a0a0a, sidebar: 0x000000, panel: 0x111111, element: 0x1f1f1f, text: 0xededed, muted: 0xa1a1a1, accent: 0x52a8ff, red: 0xff6166, yellow: 0xffb224 },
        light: Source { bg: 0xffffff, sidebar: 0xfafafa, panel: 0xfafafa, element: 0xebebeb, text: 0x171717, muted: 0x666666, accent: 0x0068d6, red: 0xcb2a2f, yellow: 0xa35200 },
    },
    Definition {
        theme: ChatTheme::GitHub,
        dark: Source { bg: 0x0d1117, sidebar: 0x010409, panel: 0x151b23, element: 0x262c36, text: 0xe6edf3, muted: 0x9198a1, accent: 0x4493f8, red: 0xf85149, yellow: 0xd29922 },
        light: Source { bg: 0xffffff, sidebar: 0xf6f8fa, panel: 0xf6f8fa, element: 0xeaeef2, text: 0x1f2328, muted: 0x59636e, accent: 0x0969da, red: 0xd1242f, yellow: 0x9a6700 },
    },
    Definition {
        theme: ChatTheme::One,
        dark: Source { bg: 0x282c34, sidebar: 0x21252b, panel: 0x2c313a, element: 0x3a3f4b, text: 0xc8ccd4, muted: 0x9da5b4, accent: 0x61afef, red: 0xe06c75, yellow: 0xe5c07b },
        light: Source { bg: 0xfafafa, sidebar: 0xeaeaeb, panel: 0xf2f2f2, element: 0xe5e5e6, text: 0x383a42, muted: 0x696c77, accent: 0x4078f2, red: 0xe45649, yellow: 0x986801 },
    },
    Definition {
        theme: ChatTheme::Catppuccin,
        dark: Source { bg: 0x1e1e2e, sidebar: 0x181825, panel: 0x24243a, element: 0x313244, text: 0xcdd6f4, muted: 0xa6adc8, accent: 0xcba6f7, red: 0xf38ba8, yellow: 0xf9e2af },
        light: Source { bg: 0xeff1f5, sidebar: 0xe6e9ef, panel: 0xf5f6f9, element: 0xdce0e8, text: 0x474a63, muted: 0x696c81, accent: 0x8839ef, red: 0xd20f39, yellow: 0xc77800 },
    },
    Definition {
        theme: ChatTheme::TokyoNight,
        dark: Source { bg: 0x1a1b26, sidebar: 0x16161e, panel: 0x1f2335, element: 0x292e42, text: 0xc0caf5, muted: 0x9aa5ce, accent: 0x7aa2f7, red: 0xf7768e, yellow: 0xe0af68 },
        light: Source { bg: 0xe1e2e7, sidebar: 0xd5d6db, panel: 0xe9e9ed, element: 0xc4c8da, text: 0x153894, muted: 0x50609d, accent: 0x2e7de9, red: 0xf42864, yellow: 0x8c6c3e },
    },
    Definition {
        theme: ChatTheme::Dracula,
        dark: Source { bg: 0x282a36, sidebar: 0x21222c, panel: 0x2e303e, element: 0x44475a, text: 0xf8f8f2, muted: 0xa7acc8, accent: 0xbd93f9, red: 0xff5555, yellow: 0xf1fa8c },
        light: Source { bg: 0xfffbeb, sidebar: 0xf5f0dc, panel: 0xfffdf4, element: 0xecead8, text: 0x1f1f1f, muted: 0x6c664b, accent: 0x644ac9, red: 0xcb3a2a, yellow: 0x846e15 },
    },
    Definition {
        theme: ChatTheme::Nord,
        dark: Source { bg: 0x2e3440, sidebar: 0x272c36, panel: 0x343a47, element: 0x3b4252, text: 0xeceff4, muted: 0xa5afc2, accent: 0x88c0d0, red: 0xbf616a, yellow: 0xebcb8b },
        light: Source { bg: 0xeceff4, sidebar: 0xe5e9f0, panel: 0xf4f6f9, element: 0xd8dee9, text: 0x2e3440, muted: 0x4c566a, accent: 0x5e81ac, red: 0xa5434c, yellow: 0x8a6d1f },
    },
    Definition {
        theme: ChatTheme::Gruvbox,
        dark: Source { bg: 0x282828, sidebar: 0x1d2021, panel: 0x32302f, element: 0x3c3836, text: 0xebdbb2, muted: 0xa89984, accent: 0x83a598, red: 0xfb4934, yellow: 0xfabd2f },
        light: Source { bg: 0xfbf1c7, sidebar: 0xf2e5bc, panel: 0xf9f5d7, element: 0xebdbb2, text: 0x3c3836, muted: 0x776a5f, accent: 0x076678, red: 0x9d0006, yellow: 0xb57614 },
    },
    Definition {
        theme: ChatTheme::RosePine,
        dark: Source { bg: 0x191724, sidebar: 0x15131f, panel: 0x1f1d2e, element: 0x26233a, text: 0xe0def4, muted: 0x908caa, accent: 0xc4a7e7, red: 0xeb6f92, yellow: 0xf6c177 },
        light: Source { bg: 0xfaf4ed, sidebar: 0xf4ede8, panel: 0xfffaf3, element: 0xf2e9e1, text: 0x4f4a71, muted: 0x706c89, accent: 0x907aa9, red: 0xb4637a, yellow: 0xc77d00 },
    },
    Definition {
        theme: ChatTheme::Solarized,
        dark: Source { bg: 0x002b36, sidebar: 0x00212b, panel: 0x04313c, element: 0x073642, text: 0xc5cdcd, muted: 0x93a1a1, accent: 0x268bd2, red: 0xdc322f, yellow: 0xb58900 },
        light: Source { bg: 0xfdf6e3, sidebar: 0xeee8d5, panel: 0xfefaf0, element: 0xeee8d5, text: 0x073642, muted: 0x586e75, accent: 0x268bd2, red: 0xdc322f, yellow: 0xb28700 },
    },
    Definition {
        theme: ChatTheme::Kanagawa,
        dark: Source { bg: 0x1f1f28, sidebar: 0x16161d, panel: 0x2a2a37, element: 0x363646, text: 0xdcd7ba, muted: 0xa6a69c, accent: 0x7e9cd8, red: 0xe46876, yellow: 0xe6c384 },
        light: Source { bg: 0xf2ecbc, sidebar: 0xe7dba0, panel: 0xf5f0cc, element: 0xe5ddb0, text: 0x424251, muted: 0x6c695c, accent: 0x4d699b, red: 0xc84053, yellow: 0x77713f },
    },
    Definition {
        theme: ChatTheme::VsCode,
        dark: Source { bg: 0x1f1f1f, sidebar: 0x181818, panel: 0x252526, element: 0x313131, text: 0xcccccc, muted: 0x9d9d9d, accent: 0x4daafc, red: 0xf85149, yellow: 0xcca700 },
        light: Source { bg: 0xffffff, sidebar: 0xf8f8f8, panel: 0xf8f8f8, element: 0xe5e5e5, text: 0x3b3b3b, muted: 0x6e6e6e, accent: 0x005fb8, red: 0xcd3131, yellow: 0x895503 },
    },
    Definition {
        theme: ChatTheme::Monokai,
        dark: Source { bg: 0x2d2a2e, sidebar: 0x221f22, panel: 0x353236, element: 0x403e41, text: 0xfcfcfa, muted: 0xa9a8a9, accent: 0xffd866, red: 0xff6188, yellow: 0xffd866 },
        light: Source { bg: 0xfaf4f2, sidebar: 0xede7e5, panel: 0xfdf9f8, element: 0xe6e0de, text: 0x29242a, muted: 0x706b6e, accent: 0xcc7a0a, red: 0xe14775, yellow: 0xcc7a0a },
    },
    Definition {
        theme: ChatTheme::Material,
        dark: Source { bg: 0x212121, sidebar: 0x1a1a1a, panel: 0x292929, element: 0x323232, text: 0xeeffff, muted: 0xb0bec5, accent: 0x80cbc4, red: 0xf07178, yellow: 0xffcb6b },
        light: Source { bg: 0xfafafa, sidebar: 0xeeeeee, panel: 0xffffff, element: 0xe7e7e8, text: 0x37474f, muted: 0x546e7a, accent: 0x00897b, red: 0xe53935, yellow: 0xcd7e00 },
    },
    Definition {
        theme: ChatTheme::Ayu,
        dark: Source { bg: 0x1f2430, sidebar: 0x1c212b, panel: 0x232834, element: 0x2d3443, text: 0xcccac2, muted: 0x959ca8, accent: 0xffcc66, red: 0xf28779, yellow: 0xffd173 },
        light: Source { bg: 0xfcfcfc, sidebar: 0xf3f4f5, panel: 0xffffff, element: 0xe7eaed, text: 0x4e5357, muted: 0x717479, accent: 0xdb780d, red: 0xe65050, yellow: 0xc68409 },
    },
    Definition {
        theme: ChatTheme::NightOwl,
        dark: Source { bg: 0x011627, sidebar: 0x01111d, panel: 0x0b2942, element: 0x1d3b53, text: 0xd6deeb, muted: 0x8ca2b8, accent: 0x82aaff, red: 0xef5350, yellow: 0xecc48d },
        light: Source { bg: 0xfbfbfb, sidebar: 0xf0f0f0, panel: 0xffffff, element: 0xe0e7ea, text: 0x403f53, muted: 0x6a7179, accent: 0x4876d6, red: 0xde3d3b, yellow: 0xb98900 },
    },
    Definition {
        theme: ChatTheme::Everforest,
        dark: Source { bg: 0x2d353b, sidebar: 0x232a2e, panel: 0x343f44, element: 0x3d484d, text: 0xddd0b4, muted: 0x9da9a0, accent: 0xa7c080, red: 0xe67e80, yellow: 0xdbbc7f },
        light: Source { bg: 0xfdf6e3, sidebar: 0xefebd4, panel: 0xf4f0d9, element: 0xe6e2cc, text: 0x414e56, muted: 0x667465, accent: 0x849700, red: 0xf85552, yellow: 0xbf8200 },
    },
    Definition {
        theme: ChatTheme::Vitesse,
        dark: Source { bg: 0x121212, sidebar: 0x0d0d0d, panel: 0x181818, element: 0x232323, text: 0xdbd7ca, muted: 0x959da5, accent: 0x4d9375, red: 0xcb7676, yellow: 0xe6cc77 },
        light: Source { bg: 0xffffff, sidebar: 0xf7f7f7, panel: 0xfafafa, element: 0xeeeeee, text: 0x393a34, muted: 0x6b6b6b, accent: 0x1c6b48, red: 0xab5959, yellow: 0x8c6a10 },
    },
    Definition {
        theme: ChatTheme::Flexoki,
        dark: Source { bg: 0x100f0f, sidebar: 0x0a0909, panel: 0x1c1b1a, element: 0x282726, text: 0xcecdc3, muted: 0x878580, accent: 0xda702c, red: 0xd14d41, yellow: 0xd0a215 },
        light: Source { bg: 0xfffcf0, sidebar: 0xf2f0e5, panel: 0xfffefa, element: 0xe6e4d9, text: 0x100f0f, muted: 0x6f6e69, accent: 0xbc5215, red: 0xaf3029, yellow: 0xad8301 },
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{BubbleStyle, contrast};

    #[test]
    fn custom_accent_stays_in_gamut_and_nearest_round_trips() {
        for dark in [true, false] {
            for h in (0..360).step_by(15) {
                for k in 0..=10 {
                    let strength = k as f32 / 10.0;
                    let own = CustomAccent {
                        hue: h as f32,
                        strength,
                        gray: None,
                    };
                    let lin = own.rgb(dark).map(|c| decode(f32::from(c) / 255.0));
                    assert!(lin.iter().all(|c| (-0.01..=1.01).contains(c)));
                    if (0.3..=1.0).contains(&strength) {
                        let back = CustomAccent::nearest(own.rgb(dark));
                        let gap = (back.hue - own.hue).abs();
                        let gap = gap.min(360.0 - gap);
                        // Pulled in to the gamut, strength may read lower.
                        assert!(gap < 6.0, "hue {h} {strength} {dark}: {back:?}");
                        assert!(back.strength <= strength + 0.05);
                    }
                }
            }
        }
        let own = CustomAccent {
            hue: 200.0,
            strength: 0.5,
            gray: None,
        };
        let back = CustomAccent::nearest(own.rgb(true));
        assert!((back.strength - 0.5).abs() < 0.05, "{back:?}");
    }

    #[test]
    fn centre_of_the_wheel_keeps_the_themes_accent() {
        let own = Some(CustomAccent {
            hue: 120.0,
            strength: 0.0,
            gray: None,
        });
        for dark in [true, false] {
            let plain = ChatTheme::Zeus.palette(dark, Accent::Theme);
            let wheel = ChatTheme::Zeus.palette_with(dark, Accent::Theme, own);
            assert_eq!(plain.accent, wheel.accent);
            let far = Some(CustomAccent {
                hue: 120.0,
                strength: 0.8,
                gray: None,
            });
            let moved = ChatTheme::Zeus.palette_with(dark, Accent::Theme, far);
            assert_ne!(plain.accent, moved.accent);
        }
    }

    /// Every theme in both modes keeps text readable where it is drawn:
    /// body text on the conversation, the list and both kinds of bubble,
    /// secondary text on the list, and the label on an accent button.
    #[test]
    fn every_theme_keeps_its_text_readable() {
        for theme in ChatTheme::ALL {
            for dark in [true, false] {
                for accent in Accent::ALL {
                    let p = theme.palette(dark, accent);
                    let name = format!("{} {dark} {accent:?}", theme.label());
                    assert_eq!(p.dark, dark, "{name}");
                    assert!(contrast(p.text, p.panel) >= 4.5, "{name}: text on panel");
                    assert!(
                        contrast(p.text, p.bubble_in) >= 4.5,
                        "{name}: text on bubble"
                    );
                    // Messages draws white on its own blue, shading down the
                    // window, as the Mac does.
                    let own = p.on_bubble(true);
                    assert!(
                        theme == ChatTheme::Messages || contrast(own.text, p.bubble_out) >= 4.5,
                        "{name}: text on own bubble"
                    );
                    assert!(contrast(p.secondary, p.panel) >= 3.0, "{name}: secondary");
                    if theme == ChatTheme::WhatsApp && !dark && accent == Accent::Theme {
                        // White on WhatsApp's #51a768 is about 2.97:1. The
                        // macOS app draws it that way. Green text on white
                        // stays the darker accent, which reaches 4.5:1.
                        assert_eq!(p.accent_fill, Color32::from_rgb(0x51, 0xa7, 0x68));
                        assert_eq!(p.on_accent, Color32::WHITE);
                        assert!(contrast(p.accent, p.panel) >= 4.5, "{name}: accent text");
                    } else {
                        // The fill is the accent, or deepens under its
                        // label until that reads.
                        let brand = accent == Accent::Theme
                            && matches!(theme, ChatTheme::WhatsApp | ChatTheme::Messages);
                        assert!(
                            contrast(p.on_accent, p.accent_fill) >= if brand { 3.0 } else { 4.5 },
                            "{name}: label on accent"
                        );
                    }
                }
            }
        }
    }

    /// Every pairing the app draws, with the contrast it needs, for one
    /// palette: what fails, as `(what, contrast, needed)`.
    fn contrast_failures(p: &Palette) -> Vec<(&'static str, f32, f32)> {
        let own = p.on_bubble(true);
        let theirs = p.on_bubble(false);
        let checks = [
            ("text on window", p.text, p.window, 4.5),
            ("text on panel", p.text, p.panel, 4.5),
            ("text on surface", p.text, p.surface, 4.5),
            ("text on menu", p.text, p.overlay, 4.5),
            ("text on chat", p.text, p.chat, 4.5),
            ("text on their bubble", theirs.text, p.bubble_in, 4.5),
            ("text on own bubble", own.text, p.bubble_out, 4.5),
            ("secondary on panel", p.secondary, p.panel, 4.5),
            ("secondary on menu", p.secondary, p.overlay, 4.5),
            ("secondary on chat", p.secondary, p.chat, 4.5),
            ("dim on panel", p.dim, p.panel, 3.0),
            (
                "secondary on their bubble",
                theirs.secondary,
                p.bubble_in,
                4.5,
            ),
            ("secondary on own bubble", own.secondary, p.bubble_out, 4.5),
            ("accent on panel", p.accent, p.panel, 3.0),
            ("accent on menu", p.accent, p.overlay, 3.0),
            ("accent on chat", p.accent, p.chat, 3.0),
            ("label on accent", p.on_accent, p.accent_fill, 4.5),
            ("link on chat", p.link, p.chat, 4.5),
            ("link on their bubble", theirs.link, p.bubble_in, 4.5),
            ("link on own bubble", own.link, p.bubble_out, 4.5),
            ("ticks on own bubble", own.read, p.bubble_out, 3.0),
            ("danger on panel", p.danger, p.panel, 3.0),
            ("danger on menu", p.danger, p.overlay, 3.0),
        ];
        checks
            .into_iter()
            .filter_map(|(what, fg, bg, needed)| {
                let ratio = contrast(fg, bg);
                (ratio < needed).then_some((what, ratio, needed))
            })
            .collect()
    }

    /// Every palette a reader can pick: each theme in both modes under each
    /// named accent, each grey of the picker's row and the wheel's edge.
    fn every_palette() -> Vec<(String, Palette)> {
        let mut all = Vec::new();
        for theme in ChatTheme::ALL {
            for dark in [true, false] {
                let mode = if dark { "Dark" } else { "Light" };
                for accent in Accent::ALL {
                    all.push((
                        format!("{} {mode} {accent:?}", theme.label()),
                        theme.palette(dark, accent),
                    ));
                }
                for step in 0..=10 {
                    let gray = CustomAccent::gray(0.9 * (1.0 - step as f32 / 10.0));
                    all.push((
                        format!("{} {mode} grey {step}", theme.label()),
                        theme.palette_with(dark, Accent::Theme, Some(gray)),
                    ));
                }
                for hue in (0..360).step_by(30) {
                    let wheel = CustomAccent {
                        hue: hue as f32,
                        strength: 1.0,
                        gray: None,
                    };
                    all.push((
                        format!("{} {mode} wheel {hue}", theme.label()),
                        theme.palette_with(dark, Accent::Theme, Some(wheel)),
                    ));
                }
            }
        }
        all
    }

    /// Every palette a reader can pick holds every pairing it draws to its
    /// contrast. Only the looks' own brand colours with no accent picked
    /// stay as those apps draw them: WhatsApp's green button and the Mac's
    /// iMessage blue (see `own_messages_bubbles_follow_apple`).
    #[test]
    fn every_palette_meets_its_contrast() {
        let mut short = Vec::new();
        for (name, p) in every_palette() {
            let brand = name.ends_with(" Theme")
                && (name.starts_with("WhatsApp ") || name.starts_with("Messages "));
            for (what, ratio, needed) in contrast_failures(&p) {
                let apple = name.starts_with("Messages ") && what.ends_with("own bubble");
                if brand && (apple || what == "label on accent") {
                    continue;
                }
                short.push(format!("{name}: {what} {ratio:.2} < {needed}"));
            }
        }
        assert!(
            short.is_empty(),
            "{} short:\n{}",
            short.len(),
            short.join("\n")
        );
    }

    /// The old dark colour themes look as they did.
    #[test]
    fn an_accent_on_zeus_dark_is_the_old_colour_theme() {
        let p = ChatTheme::Zeus.palette(true, Accent::Red);
        assert_eq!(p.accent, Color32::from_rgb(0xff, 0x45, 0x3a));
        assert_eq!(p, Palette::nothing_tinted([0xff, 0x45, 0x3a]));
    }

    #[test]
    fn every_theme_takes_an_accent_in_its_own_style() {
        let pink = Color32::from_rgb(0xff, 0x37, 0x8f);
        for theme in ChatTheme::ALL {
            let own = theme.palette(true, Accent::Theme);
            let p = theme.palette(true, Accent::Pink);
            // Pink, lifted only where a theme's surfaces would hide it.
            assert!(
                p.accent == pink || (p.accent.r() == 0xff && p.accent.b() > p.accent.g()),
                "{}: {:?}",
                theme.label(),
                p.accent
            );
            // The bubbles keep the theme's shape. A ready-made theme's
            // surfaces lean toward the accent; the looks keep theirs.
            assert_eq!(p.bubbles, own.bubbles, "{}", theme.label());
            if theme.is_look() {
                assert_eq!(p.panel, own.panel, "{}", theme.label());
                assert_eq!(p.bubble_in, own.bubble_in, "{}", theme.label());
            } else {
                assert_ne!(p.panel, own.panel, "{}", theme.label());
                assert!(
                    p.panel.r() >= own.panel.r(),
                    "{}: the canvas leans to pink",
                    theme.label()
                );
            }
        }
        assert_eq!(
            ChatTheme::Messages.palette(true, Accent::Theme),
            Palette::messages()
        );
    }

    #[test]
    fn ported_themes_keep_their_canvas_and_accent() {
        let p = ChatTheme::Dracula.palette(true, Accent::Theme);
        assert_eq!(p.panel, Color32::from_rgb(0x28, 0x2a, 0x36));
        assert_eq!(p.accent, Color32::from_rgb(0xbd, 0x93, 0xf9));
        assert_eq!(p.bubbles, BubbleStyle::Nothing);
        let names: std::collections::HashSet<_> =
            ChatTheme::ALL.iter().map(|theme| theme.label()).collect();
        assert_eq!(names.len(), ChatTheme::ALL.len());
    }

    #[test]
    fn choices_are_stored_by_name() {
        assert_eq!(
            serde_json::to_string(&ChatTheme::TokyoNight).unwrap(),
            "\"tokyo-night\""
        );
        assert_eq!(
            serde_json::to_string(&ChatTheme::VsCode).unwrap(),
            "\"vscode\""
        );
        assert_eq!(serde_json::to_string(&Accent::Teal).unwrap(), "\"teal\"");
    }

    #[test]
    fn ported_light_themes_separate_bubbles_from_the_conversation() {
        for theme in &ChatTheme::ALL[3..] {
            let p = theme.palette(false, Accent::Theme);
            assert_ne!(p.bubble_in, p.chat, "{}", theme.label());
        }
    }
}

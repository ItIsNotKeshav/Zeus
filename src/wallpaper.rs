//! The chat wallpaper: a colour, the default doodles over it, or an image of
//! the reader's own in place of both.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use egui::epaint::RectShape;
use egui::{Color32, ColorImage, CornerRadius, Rect, TextureHandle, TextureOptions, Vec2, pos2};

pub use crate::settings::{DoodleColor, DoodleStyle};

/// A doodle tile, drawn from Lucide icons (ISC, see
/// `assets/icons/LICENSE.txt`). They are embedded so the wallpaper works
/// offline and does not depend on a third-party request at runtime.
fn svg(style: DoodleStyle) -> &'static [u8] {
    match style {
        DoodleStyle::Classic => include_bytes!("../assets/wallpaper.svg"),
        DoodleStyle::Nature => include_bytes!("../assets/doodles/nature.svg"),
        DoodleStyle::Space => include_bytes!("../assets/doodles/space.svg"),
        DoodleStyle::Food => include_bytes!("../assets/doodles/food.svg"),
        DoodleStyle::Travel => include_bytes!("../assets/doodles/travel.svg"),
        DoodleStyle::Play => include_bytes!("../assets/doodles/play.svg"),
    }
}

/// The longest side a wallpaper image keeps, which bounds its texture to about
/// 26 MB even for a square picture while staying sharp on a 1440p display.
pub const MAX_SIDE: u32 = 2560;

/// The extensions a copied wallpaper image may have.
const EXTENSIONS: [&str; 4] = ["jpg", "png", "webp", "gif"];

/// A doodle tile's texture: its style, and how much of it is drawn (see
/// [`level`]).
type TileKey = (DoodleStyle, u8);

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<TileKey, TextureHandle>>>);

/// The uploaded custom image and which image it was made from.
#[derive(Clone)]
struct ImageTexture {
    generation: u64,
    texture: TextureHandle,
}

/// What the conversation shows behind its bubbles.
#[derive(Clone)]
pub struct Look {
    /// The background colour, with the Theme choice already resolved.
    pub color: Color32,
    /// Whether the doodles are drawn over the colour.
    pub doodles: bool,
    /// Which doodles those are.
    pub style: DoodleStyle,
    /// How strongly they show, as a multiple of the default.
    pub intensity: f32,
    /// How many of them there are, as a multiple of the default (see
    /// [`level`] and [`tile_scale`]).
    pub density: f32,
    /// The accent they are drawn in, or nothing for the grey ink.
    pub accent: Option<Color32>,
    /// WhatsApp's own canvases use its doodle ink. Every other look keeps
    /// the shared ink.
    pub whatsapp: bool,
    /// A decoded image of the reader's, which wins over colour and doodles.
    pub image: Option<(u64, Arc<Pixels>)>,
}

/// The RGB the doodles are inked with, or nothing for the grey ink.
pub(crate) fn doodle_accent(
    color: DoodleColor,
    custom: Option<crate::chat_themes::CustomAccent>,
    palette_accent: Color32,
    dark: bool,
) -> Option<Color32> {
    match color {
        DoodleColor::Gray => None,
        DoodleColor::Accent => Some(palette_accent),
        DoodleColor::Custom => {
            let rgb = custom.map(|place| place.rgb(dark)).unwrap_or([
                palette_accent.r(),
                palette_accent.g(),
                palette_accent.b(),
            ]);
            Some(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
        }
    }
}

/// Paint the wallpaper over the conversation panel, rounded by `radius`:
/// colour, doodles and picture alike end at the card's curve, so nothing
/// shows past a corner whatever is behind the card.
pub fn paint(ui: &egui::Ui, look: &Look, radius: impl Into<CornerRadius>) {
    paint_in(ui, ui.max_rect(), look, radius);
}

/// Paint the wallpaper into `rect` rounded by `radius`: the image
/// cover-fitted if there is one, otherwise the colour with the SVG's
/// doodle tile (a 352 x 686 logical-pixel lattice at the default density)
/// repeated in both axes.
pub fn paint_in(ui: &egui::Ui, rect: Rect, look: &Look, radius: impl Into<CornerRadius>) {
    let radius = radius.into();
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, radius, look.color);

    match &look.image {
        Some(image) => {
            if let Some(texture) = image_texture(ui.ctx(), image) {
                let uv = cover_uv(texture.size_vec2(), rect.size());
                painter.add(
                    RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), uv),
                );
            }
            return;
        }
        None => forget_image(ui.ctx()),
    }

    if look.doodles {
        // A new density eases in rather than jumping: the doodles thin out
        // or fill in over the same time a panel takes.
        let density = eased_density(ui.ctx(), ui.id().with("doodle-density"), look.density);
        paint_doodles(
            ui,
            rect,
            radius,
            &Look {
                density,
                ..look.clone()
            },
            look.style,
        );
    }
}

/// The doodles of `style` over `rect` rounded by `radius`, inked as `look`
/// says for its background, which the caller has already painted.
pub fn paint_doodles(
    ui: &egui::Ui,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    look: &Look,
    style: DoodleStyle,
) {
    if let Some(shape) = doodle_shape(ui.ctx(), rect, radius.into(), look, style) {
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .add(shape);
    }
}

/// The doodles as one rounded rectangle filled with the repeating tile:
/// epaint fills the rounded outline itself, so the pattern stops at each
/// corner's curve, anti-aliased as the colour under it is. Square tiles cut
/// by a clip rectangle, the way they were drawn before, poked out past the
/// curve wherever the card's surroundings showed through.
fn doodle_shape(
    ctx: &egui::Context,
    rect: Rect,
    radius: CornerRadius,
    look: &Look,
    style: DoodleStyle,
) -> Option<RectShape> {
    let density = clamp_density(look.density);
    let texture = texture_at(ctx, style, level(density))?;

    // Past the default, the same tile is drawn smaller: more doodles to a
    // screenful, each a little smaller than before. Below it, the tile for
    // the nearest level is stretched the last percent or so to the exact
    // density, so a gliding density spreads the lattice smoothly.
    let tile = texture.size_vec2() * tile_scale(density) * level_fit(density);
    if tile.x <= 0.0 || tile.y <= 0.0 || !rect.is_positive() {
        return None;
    }
    // Tiles stay anchored to the window's origin, so panes side by side
    // continue one pattern.
    let uv = Rect::from_min_max(
        pos2(rect.left() / tile.x, rect.top() / tile.y),
        pos2(rect.right() / tile.x, rect.bottom() / tile.y),
    );
    Some(RectShape::filled(rect, radius, ink(look)).with_texture(texture.id(), uv))
}

/// How the density moves from one value to the next: where it started, where
/// it is going, and when it set off.
#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    start: f64,
}

/// `target` as it shows now: the density glides to a new value over
/// [`crate::theme::MOTION_PANEL`] on [`crate::theme::ease_out`], at once
/// while a screen reader is attached (see [`crate::motion`]).
fn eased_density(ctx: &egui::Context, id: egui::Id, target: f32) -> f32 {
    let target = clamp_density(target);
    let now = ctx.input(|input| input.time);
    let seconds = if crate::motion::reduced(ctx) {
        0.0
    } else {
        f64::from(crate::theme::MOTION_PANEL)
    };
    let mut glide = ctx
        .data(|data| data.get_temp::<Glide>(id))
        .unwrap_or(Glide {
            from: target,
            to: target,
            start: now,
        });
    let at = |glide: &Glide| {
        let t = if seconds > 0.0 {
            ((now - glide.start) / seconds) as f32
        } else {
            1.0
        };
        (
            egui::lerp(glide.from..=glide.to, crate::theme::ease_out(t)),
            t,
        )
    };
    if (glide.to - target).abs() > f32::EPSILON {
        glide = Glide {
            from: at(&glide).0,
            to: target,
            start: now,
        };
    }
    let (value, t) = at(&glide);
    ctx.data_mut(|data| data.insert_temp(id, glide));
    if t < 1.0 {
        ctx.request_repaint();
    }
    value
}

/// The doodle density in range, or the default when it is not a number.
fn clamp_density(density: f32) -> f32 {
    if density.is_finite() {
        density.clamp(
            *crate::settings::DOODLE_DENSITY.start(),
            *crate::settings::DOODLE_DENSITY.end(),
        )
    } else {
        1.0
    }
}

/// The level of the default density, and of every density past it.
const FULL: u8 = 40;

/// Which tile `density` draws, in fortieths of the default density. Up to the
/// default the tile's lattice is spread apart, so the same doodles sit
/// further from each other (`tile_svg`), and `FULL` is the default spacing;
/// past it the tile keeps that spacing and shrinks instead ([`tile_scale`]).
/// Fortieths keep the textures to a few, as moving the slider makes a new one
/// for each.
pub fn level(density: f32) -> u8 {
    let kept = clamp_density(density).min(1.0) * f32::from(FULL);
    (kept.round() as u8).clamp(1, FULL)
}

/// How much the tile of [`level`] is stretched to show `density` exactly: the
/// level rounds the density to a fortieth, and this makes up the rest.
fn level_fit(density: f32) -> f32 {
    let density = clamp_density(density).min(1.0);
    let rounded = f32::from(level(density)) / f32::from(FULL);
    (rounded / density).sqrt()
}

/// How large a tile is drawn, against its own size: the default, and any
/// thinner density, at its own size, a denser one smaller, so that `density`
/// times as many doodles fill a screenful.
pub fn tile_scale(density: f32) -> f32 {
    clamp_density(density).max(1.0).sqrt().recip()
}

/// The doodles' tint for `look`: the grey ink of [`doodle_ink`], or the accent
/// at the same opacity, with the opacity scaled by the intensity.
fn ink(look: &Look) -> Color32 {
    let grey = doodle_ink(look.color);
    let intensity = if look.intensity.is_finite() {
        look.intensity.clamp(
            *crate::settings::DOODLE_INTENSITY.start(),
            *crate::settings::DOODLE_INTENSITY.end(),
        )
    } else {
        1.0
    };
    if look.accent.is_none()
        && let Some(stroke) = whatsapp_stroke(look)
    {
        let alpha = (255.0 * intensity).round().min(255.0) as u8;
        return Color32::from_rgba_unmultiplied(stroke.r(), stroke.g(), stroke.b(), alpha);
    }
    let alpha = (f32::from(grey.a()) * intensity).round().min(255.0) as u8;
    let [r, g, b] = match look.accent {
        Some(accent) => [accent.r(), accent.g(), accent.b()],
        None => [grey.r(), grey.g(), grey.b()],
    };
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// WhatsApp's doodle ink on its own canvas, opaque at the default strength:
/// light `#e8e5e0` on `#f4f1ec`, dark `#212121` on `#0a0a0a`. Any other
/// wallpaper colour, and every other look, keeps [`doodle_ink`].
fn whatsapp_stroke(look: &Look) -> Option<Color32> {
    if !look.whatsapp {
        return None;
    }
    match (look.color.r(), look.color.g(), look.color.b()) {
        (0xf4, 0xf1, 0xec) => Some(Color32::from_rgb(0xe8, 0xe5, 0xe0)),
        (0x0a, 0x0a, 0x0a) => Some(Color32::from_rgb(0x21, 0x21, 0x21)),
        _ => None,
    }
}

/// The doodles' tint over `background`: whichever of near-black or white
/// stands further from it, as opaque as it takes to differ from the
/// background by a fixed step. Any theme colour then shows the doodles about
/// as faintly as WhatsApp's own colours do, mid-tones included.
pub fn doodle_ink(background: Color32) -> Color32 {
    const DARK_INK: u8 = 30;
    const LIGHT_INK: u8 = 255;
    let luma = 0.2126 * f32::from(background.r())
        + 0.7152 * f32::from(background.g())
        + 0.0722 * f32::from(background.b());
    let (ink, step) = if luma - f32::from(DARK_INK) > f32::from(LIGHT_INK) - luma {
        (DARK_INK, 23.2)
    } else {
        (LIGHT_INK, 38.0)
    };
    let distance = (luma - f32::from(ink)).abs().max(1.0);
    let alpha = (step / distance).clamp(0.1, 0.4);
    Color32::from_rgba_unmultiplied(ink, ink, ink, (alpha * 255.0).round() as u8)
}

/// The part of an image of `image` size that covers `area` while keeping its
/// aspect ratio: the whole of its shorter dimension, centred on the longer.
pub fn cover_uv(image: Vec2, area: Vec2) -> Rect {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if image.x <= 0.0 || image.y <= 0.0 || area.x <= 0.0 || area.y <= 0.0 {
        return full;
    }
    let image_aspect = image.x / image.y;
    let area_aspect = area.x / area.y;
    if image_aspect > area_aspect {
        let visible = area_aspect / image_aspect;
        let left = (1.0 - visible) / 2.0;
        Rect::from_min_max(pos2(left, 0.0), pos2(left + visible, 1.0))
    } else {
        let visible = image_aspect / area_aspect;
        let top = (1.0 - visible) / 2.0;
        Rect::from_min_max(pos2(0.0, top), pos2(1.0, top + visible))
    }
}

fn image_texture_id() -> egui::Id {
    egui::Id::new("chat-wallpaper-image")
}

/// The custom image's pixels, held on the CPU only until a window uploads
/// them. The texture is the one copy after that (about 26 MB at the largest);
/// a window that needs one again, because the last was destroyed with its
/// window or dropped by [`forget_image`], decodes the file once more.
pub struct Pixels {
    path: PathBuf,
    held: Mutex<Option<ColorImage>>,
    /// Demos and tests have no file to decode again, so they keep the pixels.
    retain: bool,
}

impl Pixels {
    fn new(path: &Path, image: ColorImage, retain: bool) -> Self {
        Self {
            path: path.to_path_buf(),
            held: Mutex::new(Some(image)),
            retain,
        }
    }

    /// The pixels for an upload: the held ones, which are let go unless kept,
    /// else the file decoded again.
    fn take(&self) -> Option<ColorImage> {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.retain {
            return held.clone();
        }
        held.take().or_else(|| match decode(&self.path) {
            Ok(image) => Some(image),
            Err(error) => {
                log::debug!("wallpaper image could not be decoded again: {error}");
                None
            }
        })
    }
}

/// The custom image's texture, uploaded once per image and window.
fn image_texture(
    ctx: &egui::Context,
    (generation, image): &(u64, Arc<Pixels>),
) -> Option<TextureHandle> {
    let cached = ctx.data(|data| data.get_temp::<ImageTexture>(image_texture_id()));
    if let Some(cached) = cached.filter(|cached| cached.generation == *generation) {
        return Some(cached.texture);
    }
    let options = TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    let texture = ctx.load_texture("chat-wallpaper-image", image.take()?, options);
    ctx.data_mut(|data| {
        data.insert_temp(
            image_texture_id(),
            ImageTexture {
                generation: *generation,
                texture: texture.clone(),
            },
        );
    });
    Some(texture)
}

/// Drops the custom image's texture, which frees it once nothing draws it.
pub fn forget_image(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<ImageTexture>(image_texture_id()));
}

/// The textures a window holds for the custom image and the doodle tile, for
/// telling them apart in painted shapes.
#[cfg(test)]
pub(crate) fn texture_ids(ctx: &egui::Context) -> (Option<egui::TextureId>, egui::TextureId) {
    let image = ctx.data(|data| data.get_temp::<ImageTexture>(image_texture_id()));
    let doodles = texture(ctx, DoodleStyle::Classic).expect("the doodle tile renders");
    (image.map(|image| image.texture.id()), doodles.id())
}

/// The whole tile of `style`, rendered once per window.
pub fn texture(ctx: &egui::Context, style: DoodleStyle) -> Option<TextureHandle> {
    texture_at(ctx, style, FULL)
}

/// The tile of `style` spread for `level` fortieths of the default density,
/// rendered when first asked for. A window keeps every style's default tile,
/// for the cards that show them, and the one spread tile the chat draws now:
/// a density that moves on lets go of the one it leaves.
pub fn texture_at(ctx: &egui::Context, style: DoodleStyle, level: u8) -> Option<TextureHandle> {
    let level = level.clamp(1, FULL);
    let cache = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(egui::Id::new("chat-wallpaper"))
            .clone()
    });
    let mut cached = cache
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(texture) = cached.get(&(style, level)) {
        return Some(texture.clone());
    }

    let image = rasterize(style, level)?;
    let texture = ctx.load_texture(
        format!("chat-wallpaper-{style:?}-{level}"),
        image,
        // The tile repeats across a whole card in one shape (see
        // [`doodle_shape`]).
        TextureOptions::LINEAR_REPEAT,
    );
    cached.retain(|(_, kept), _| *kept == FULL || *kept == level);
    cached.insert((style, level), texture.clone());
    Some(texture)
}

fn rasterize(style: DoodleStyle, level: u8) -> Option<ColorImage> {
    // The source uses currentColor. Render a white mask once, then use the
    // painter tint to adapt the line colour and opacity to the active theme.
    let source = String::from_utf8_lossy(svg(style)).replace("currentColor", "#ffffff");
    let source = tile_svg(&source, level)?;
    let tree =
        resvg::usvg::Tree::from_data(source.as_bytes(), &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let width = size.width().round() as u32;
    let height = size.height().round() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect::<Vec<u8>>();
    Some(ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &rgba,
    ))
}

/// Columns and rows of the doodle lattice in one tile. Rows are an even
/// number so the half-step offset of every other row wraps without a seam.
const COLUMNS: usize = 8;
const ROWS: usize = 18;

/// How far apart neighbouring doodles sit at the default density, in
/// logical pixels.
const SPACING: f32 = 44.0;

/// Seed for the doodles' small turns, nudges and picks, so every window and
/// every density draws the same picture in the same spot.
const SEED: u64 = 0x05ee_dd00_d1e5;

/// A number in `0..1` that depends only on `parts`, for the doodles' small
/// variations: the same lattice spot gets the same turn, nudge and picture
/// at every density, so the pattern spreads out or closes up as one piece.
fn hashed(parts: &[u64]) -> f32 {
    let mut x = SEED;
    for part in parts {
        x ^= part.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
    }
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// The tile's width and height for `level`: the lattice spread so that
/// `level` fortieths of the default density's doodles fill the same area,
/// rounded to whole pixels so the tile repeats without a seam.
fn tile_pixels(level: u8) -> (u32, u32) {
    let density = f32::from(level.clamp(1, FULL)) / f32::from(FULL);
    let spacing = SPACING / density.sqrt();
    let width = (COLUMNS as f32 * spacing).round();
    let height = (ROWS as f32 * spacing * 3f32.sqrt() / 2.0).round();
    (width as u32, height as u32)
}

/// The doodle tile of `style` at `level`, as SVG: the style's icons placed on
/// an even triangular lattice, one per spot, with a small mark in the middle
/// of every other gap. Lower densities spread the same lattice apart instead
/// of leaving holes in it, so the spacing stays even at every setting.
fn tile_svg(source: &str, level: u8) -> Option<String> {
    let defs_start = source.find("<defs>")?;
    let defs_end = source.find("</defs>")? + "</defs>".len();
    let defs = &source[defs_start..defs_end];

    // One entry per picture: a themed set can carry the same icon under
    // several ids, and neighbours should differ in what they show.
    let mut pictures: Vec<(&str, &str)> = Vec::new();
    for line in defs.lines() {
        let Some(rest) = line.trim_start().strip_prefix("<g id=\"") else {
            continue;
        };
        let Some((id, inner)) = rest.split_once("\">") else {
            continue;
        };
        if id.starts_with('i') && !pictures.iter().any(|(_, known)| *known == inner) {
            pictures.push((id, inner));
        }
    }
    let marks: Vec<&str> = ["m0", "m1", "m1", "m2", "m3", "m4"]
        .into_iter()
        .filter(|id| defs.contains(&format!("<g id=\"{id}\">")))
        .collect();
    if pictures.is_empty() {
        return None;
    }

    let (width, height) = tile_pixels(level);
    let (w, h) = (width as f32, height as f32);
    let step_x = w / COLUMNS as f32;
    let step_y = h / ROWS as f32;
    let spot = |column: usize, row: usize| {
        let shift = if row % 2 == 1 { 0.5 } else { 0.0 };
        ((column as f32 + shift) * step_x, row as f32 * step_y)
    };
    let wrapped_gap = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        let (dx, dy) = (dx.min(w - dx), dy.min(h - dy));
        (dx * dx + dy * dy).sqrt()
    };

    // Pictures, spot by spot: the one used least so far among those not
    // already on a spot within two steps, so no picture sits beside itself.
    let mut uses = vec![0usize; pictures.len()];
    let mut placed: Vec<((usize, usize), usize)> = Vec::new();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let here = spot(column, row);
            let near: Vec<usize> = placed
                .iter()
                .filter(|((c, r), _)| wrapped_gap(here, spot(*c, *r)) < step_x * 2.1)
                .map(|(_, picture)| *picture)
                .collect();
            let free: Vec<usize> = (0..pictures.len())
                .filter(|picture| !near.contains(picture))
                .collect();
            let free = if free.is_empty() {
                (0..pictures.len()).collect()
            } else {
                free
            };
            let least = free.iter().map(|picture| uses[*picture]).min().unwrap_or(0);
            let ties: Vec<usize> = free
                .into_iter()
                .filter(|picture| uses[*picture] == least)
                .collect();
            let pick = hashed(&[column as u64, row as u64, 1]);
            let picture = ties[((pick * ties.len() as f32) as usize).min(ties.len() - 1)];
            uses[picture] += 1;
            placed.push(((column, row), picture));
        }
    }

    let mut body = String::new();
    let mut place = |id: &str, at: (f32, f32), turn: f32, scale: f32| {
        // Most of an icon sits within 10 of the middle of its 24-unit box;
        // a doodle near an edge is drawn again a tile away.
        let reach = 13.0 * scale;
        let stroke = 1.0 / scale;
        for dx in [0.0, -w, w] {
            for dy in [0.0, -h, h] {
                let (x, y) = (at.0 + dx, at.1 + dy);
                if (dx != 0.0 || dy != 0.0)
                    && !(-reach < x && x < w + reach && -reach < y && y < h + reach)
                {
                    continue;
                }
                body.push_str(&format!(
                    "<use xlink:href=\"#{id}\" stroke-width=\"{stroke:.3}\" \
                     transform=\"translate({x:.2} {y:.2}) rotate({turn:.1}) \
                     scale({scale:.3}) translate(-12 -12)\"/>\n"
                ));
            }
        }
    };
    for ((column, row), picture) in &placed {
        let (column, row) = (*column, *row);
        let (x, y) = spot(column, row);
        let (c, r) = (column as u64, row as u64);
        // A nudge of a few pixels and a slight turn keep the lattice from
        // reading as a grid, without letting neighbours crowd each other.
        let nudge = SPACING * 0.07;
        let at = (
            x + (hashed(&[c, r, 2]) - 0.5) * 2.0 * nudge,
            y + (hashed(&[c, r, 3]) - 0.5) * 2.0 * nudge,
        );
        let turn = (hashed(&[c, r, 4]) - 0.5) * 44.0;
        let scale = 1.4 + hashed(&[c, r, 5]) * 0.2;
        place(pictures[*picture].0, at, turn, scale);

        // A small mark in the middle of the gap below and to the right.
        if !marks.is_empty() {
            let pick = hashed(&[c, r, 6]);
            let mark = marks[((pick * marks.len() as f32) as usize).min(marks.len() - 1)];
            let at = (x + step_x / 2.0, y + step_y / 3.0);
            let turn = (hashed(&[c, r, 7]) - 0.5) * 60.0;
            let scale = 0.85 + hashed(&[c, r, 8]) * 0.2;
            place(mark, at, turn, scale);
        }
    }

    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{width}\" \
         height=\"{height}\" viewBox=\"0 0 {width} {height}\" fill=\"none\">\n\
         {defs}\n<g stroke=\"#ffffff\" stroke-width=\"1.0\" \
         stroke-linecap=\"round\" stroke-linejoin=\"round\">\n{body}</g></svg>\n"
    ))
}

/// The wallpaper image named in the settings, decoded off the interface
/// thread. A file that is missing or cannot be decoded leaves the colour in
/// place and is not tried again until the setting changes.
#[derive(Default)]
pub struct CustomImage {
    /// The file last asked for.
    path: Option<PathBuf>,
    /// Bumped for every new file, so a window's texture of an earlier one is
    /// replaced even when the copy kept its name.
    generation: u64,
    image: Option<Arc<Pixels>>,
    pending: Option<mpsc::Receiver<Result<ColorImage, String>>>,
}

impl CustomImage {
    /// Follows the setting: decodes a newly named file on a thread, drops the
    /// image when the setting is cleared, and collects a finished decode.
    pub fn sync(&mut self, wanted: Option<&Path>, waker: &crate::backend::Waker) {
        if self.path.as_deref() != wanted {
            self.path = wanted.map(Path::to_path_buf);
            self.generation += 1;
            self.image = None;
            self.pending = None;
            if let Some(path) = self.path.clone() {
                let (sender, receiver) = mpsc::channel();
                let waker = waker.clone();
                let spawned = std::thread::Builder::new()
                    .name("wallpaper-image".into())
                    .spawn(move || {
                        let _ = sender.send(decode(&path));
                        waker.wake();
                    });
                match spawned {
                    Ok(_) => self.pending = Some(receiver),
                    Err(error) => log::debug!("could not start decoding the wallpaper: {error}"),
                }
            }
        }
        let Some(pending) = &self.pending else {
            return;
        };
        match pending.try_recv() {
            Ok(Ok(image)) => {
                if let Some(path) = &self.path {
                    self.image = Some(Arc::new(Pixels::new(path, image, false)));
                }
                self.pending = None;
            }
            Ok(Err(error)) => {
                let name = self
                    .path
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                log::debug!("wallpaper image {name} is not shown: {error}");
                self.pending = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
        }
    }

    /// Decodes the file again at the next [`Self::sync`], for a new image
    /// copied over the old one's name.
    pub fn reload(&mut self) {
        self.path = None;
    }

    /// The decoded image, if one is ready, with its generation.
    pub fn ready(&self) -> Option<(u64, Arc<Pixels>)> {
        self.image
            .as_ref()
            .map(|image| (self.generation, Arc::clone(image)))
    }

    /// Shows `image` for `path` at once, for demos and layout tests.
    #[cfg(any(test, feature = "demo"))]
    pub fn show_now(&mut self, path: &Path, image: ColorImage) {
        self.path = Some(path.to_path_buf());
        self.generation += 1;
        self.image = Some(Arc::new(Pixels::new(path, image, true)));
        self.pending = None;
    }
}

/// Reads an image for display, no larger than [`MAX_SIDE`].
pub fn decode(path: &Path) -> Result<ColorImage, String> {
    let decoded = image::ImageReader::open(path)
        .and_then(image::ImageReader::with_guessed_format)
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())?;
    let rgba = bounded(decoded).to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn bounded(image: image::DynamicImage) -> image::DynamicImage {
    if image.width().max(image.height()) > MAX_SIDE {
        image.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    }
}

/// Copies a chosen image to ZapFast's own `wallpaper.<ext>`, so the original
/// may move or go. An image larger than [`MAX_SIDE`] is scaled down first and
/// stored as JPEG, or PNG when it has transparency; a smaller one is copied as
/// it is. Earlier copies are removed once the new one is in place.
pub fn import(source: &Path, state: &Path) -> Result<PathBuf, String> {
    import_named(source, state, "wallpaper")
}

/// The folder in the state directory that holds each chat's own wallpaper.
pub fn chat_folder(state: &Path) -> PathBuf {
    state.join("chat-wallpapers")
}

/// The file name, without extension, of `chat`'s own wallpaper: a hash, so
/// no chat id or phone number is written into a file name.
pub fn chat_stem(chat: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    chat.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Copies a chosen image as `chat`'s own wallpaper, as [`import`] does the
/// account's.
pub fn import_for_chat(source: &Path, state: &Path, chat: &str) -> Result<PathBuf, String> {
    let folder = chat_folder(state);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    import_named(source, &folder, &chat_stem(chat))
}

/// Deletes `chat`'s own wallpaper image, whatever its extension.
pub fn remove_for_chat(state: &Path, chat: &str) {
    remove_named(&chat_folder(state), &chat_stem(chat));
}

/// Copies `source` into `folder` as `stem.<ext>`, as [`import`] describes.
fn import_named(source: &Path, folder: &Path, stem: &str) -> Result<PathBuf, String> {
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let format = image::guess_format(&bytes).map_err(|_| "not an image".to_owned())?;
    let decoded =
        image::load_from_memory_with_format(&bytes, format).map_err(|error| error.to_string())?;
    let (contents, extension) = if decoded.width().max(decoded.height()) > MAX_SIDE {
        encode(&bounded(decoded))?
    } else {
        let extension = match format {
            image::ImageFormat::Jpeg => "jpg",
            image::ImageFormat::Png => "png",
            image::ImageFormat::WebP => "webp",
            image::ImageFormat::Gif => "gif",
            _ => return Err("unsupported image format".to_owned()),
        };
        (bytes, extension)
    };
    let target = folder.join(format!("{stem}.{extension}"));
    fastframe_file::write(&target, contents).map_err(|error| error.to_string())?;
    for other in EXTENSIONS.into_iter().filter(|other| *other != extension) {
        let _ = std::fs::remove_file(folder.join(format!("{stem}.{other}")));
    }
    Ok(target)
}

fn encode(image: &image::DynamicImage) -> Result<(Vec<u8>, &'static str), String> {
    let mut contents = Vec::new();
    let extension = if image.color().has_alpha() {
        image
            .write_to(
                &mut std::io::Cursor::new(&mut contents),
                image::ImageFormat::Png,
            )
            .map_err(|error| error.to_string())?;
        "png"
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut contents, 90)
            .encode_image(&image.to_rgb8())
            .map_err(|error| error.to_string())?;
        "jpg"
    };
    Ok((contents, extension))
}

/// Deletes ZapFast's copy of the wallpaper image, whatever its extension.
pub fn remove(state: &Path) {
    remove_named(state, "wallpaper");
}

fn remove_named(folder: &Path, stem: &str) {
    for extension in EXTENSIONS {
        match std::fs::remove_file(folder.join(format!("{stem}.{extension}"))) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::debug!("could not delete the wallpaper image: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppDirs;
    use egui::vec2;

    /// The doodles fill the card's rounded outline and nothing past it: no
    /// vertex lies outside a corner's curve, however the tiles fall.
    #[test]
    fn doodles_end_at_the_rounded_corners() {
        let ctx = egui::Context::default();
        let look = Look {
            color: Color32::from_rgb(0x0b, 0x14, 0x1a),
            doodles: true,
            style: DoodleStyle::Classic,
            intensity: 1.0,
            density: 1.0,
            accent: None,
            whatsapp: false,
            image: None,
        };
        let card = Rect::from_min_size(pos2(301.5, 17.25), vec2(812.0, 640.0));
        let radius = 22.0;
        let shape = doodle_shape(&ctx, card, CornerRadius::same(22), &look, look.style)
            .expect("the tile renders");
        assert_eq!(shape.rect, card, "one shape covers the whole card");
        let brush = shape.brush.as_ref().expect("filled with the tile");
        let tile = texture(&ctx, DoodleStyle::Classic).expect("the tile renders");
        assert_eq!(brush.fill_texture_id, tile.id());
        let size = tile.size_vec2();
        assert!((brush.uv.left() * size.x - card.left()).abs() < 0.01);
        assert!((brush.uv.bottom() * size.y - card.bottom()).abs() < 0.01);

        let mut mesh = egui::Mesh::with_texture(tile.id());
        egui::epaint::Tessellator::new(1.0, Default::default(), [1, 1], vec![])
            .tessellate_rect(&shape, &mut mesh);
        assert!(!mesh.is_empty());
        // The curve, plus epaint's own small tweak and half a pixel of
        // anti-aliasing.
        let slack = 1.0;
        let inner = card.shrink(radius);
        for vertex in &mesh.vertices {
            let p = vertex.pos;
            assert!(card.expand(slack).contains(p), "{p:?} is outside the card");
            let corner = inner.clamp(p);
            assert!(
                p.distance(corner) <= radius + slack,
                "{p:?} pokes past a rounded corner"
            );
        }
    }

    #[test]
    fn every_doodle_tile_keeps_its_lattice_dimensions() {
        for style in DoodleStyle::ALL {
            let image = rasterize(style, FULL).expect("doodle SVG renders");
            assert_eq!(image.size, [352, 686], "{style:?}");
            assert!(image.pixels.iter().any(|pixel| pixel.a() != 0), "{style:?}");
        }
    }

    #[test]
    fn cover_fit_fills_the_area_and_crops_the_centre() {
        let close = |a: Rect, b: Rect| {
            assert!(
                (a.min - b.min).length() < 1e-5 && (a.max - b.max).length() < 1e-5,
                "{a:?} != {b:?}"
            );
        };
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        close(cover_uv(vec2(1600.0, 900.0), vec2(800.0, 450.0)), full);
        // A wide image in a square keeps its middle square.
        close(
            cover_uv(vec2(2000.0, 1000.0), vec2(500.0, 500.0)),
            Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)),
        );
        // A tall image in a wide area keeps its middle band.
        close(
            cover_uv(vec2(1000.0, 2000.0), vec2(800.0, 400.0)),
            Rect::from_min_max(pos2(0.0, 0.375), pos2(1.0, 0.625)),
        );
        // The shown part always has the area's aspect ratio.
        let uv = cover_uv(vec2(1234.0, 567.0), vec2(300.0, 700.0));
        let shown = vec2(uv.width() * 1234.0, uv.height() * 567.0);
        assert!((shown.x / shown.y - 300.0 / 700.0).abs() < 1e-4);
        close(cover_uv(vec2(0.0, 10.0), vec2(10.0, 10.0)), full);
        close(cover_uv(vec2(10.0, 10.0), vec2(0.0, 0.0)), full);
    }

    #[test]
    fn doodles_show_on_every_background() {
        for level in 0..=255u8 {
            for background in [
                Color32::from_rgb(level, level, level),
                Color32::from_rgb(level, 0, 0),
                Color32::from_rgb(0, level, level / 2),
            ] {
                let ink = doodle_ink(background).to_srgba_unmultiplied();
                let alpha = f32::from(ink[3]) / 255.0;
                let over = |channel: u8, ink: u8| {
                    f32::from(channel) * (1.0 - alpha) + f32::from(ink) * alpha
                };
                let luma = |r: f32, g: f32, b: f32| 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let before = luma(
                    f32::from(background.r()),
                    f32::from(background.g()),
                    f32::from(background.b()),
                );
                let after = luma(
                    over(background.r(), ink[0]),
                    over(background.g(), ink[1]),
                    over(background.b(), ink[2]),
                );
                assert!(
                    (after - before).abs() >= 20.0,
                    "doodles fade into {background:?}: {before} to {after}"
                );
            }
        }
        // WhatsApp's own light and dark defaults keep their familiar look.
        assert_eq!(ink_alpha(doodle_ink(Color32::from_rgb(245, 241, 235))), 28);
        assert_eq!(ink_alpha(doodle_ink(Color32::from_rgb(22, 23, 23))), 42);
    }

    fn ink_alpha(ink: Color32) -> u8 {
        ink.to_srgba_unmultiplied()[3]
    }

    fn look(intensity: f32, accent: Option<Color32>) -> Look {
        Look {
            color: Color32::from_rgb(22, 23, 23),
            doodles: true,
            style: DoodleStyle::Classic,
            intensity,
            density: 1.0,
            accent,
            image: None,
            whatsapp: false,
        }
    }

    /// WhatsApp's own canvases stroke the doodles in its ink. The same
    /// colour on another look, an accent doodle, and any other wallpaper
    /// colour keep the shared ink.
    #[test]
    fn whatsapp_doodles_use_its_ink_and_other_looks_keep_the_shared_one() {
        let mut light = look(1.0, None);
        light.color = Color32::from_rgb(0xf4, 0xf1, 0xec);
        light.whatsapp = true;
        assert_eq!(ink(&light), Color32::from_rgb(0xe8, 0xe5, 0xe0));
        let mut dark = look(1.0, None);
        dark.color = Color32::from_rgb(0x0a, 0x0a, 0x0a);
        dark.whatsapp = true;
        assert_eq!(ink(&dark), Color32::from_rgb(0x21, 0x21, 0x21));
        let mut shared = look(1.0, None);
        shared.color = light.color;
        light.whatsapp = false;
        assert_eq!(ink(&light), ink(&shared));
        light.whatsapp = true;
        light.accent = Some(Color32::from_rgb(0x51, 0xa7, 0x68));
        assert_ne!(ink(&light).to_srgba_unmultiplied()[..3], [0xe8, 0xe5, 0xe0]);
        dark.color = Color32::from_rgb(22, 23, 23);
        assert_eq!(ink(&dark), ink(&look(1.0, None)));
    }

    #[test]
    fn intensity_scales_the_doodles_and_stays_in_range() {
        let default = ink_alpha(ink(&look(1.0, None)));
        assert_eq!(
            default,
            ink_alpha(doodle_ink(Color32::from_rgb(22, 23, 23)))
        );
        assert!(ink_alpha(ink(&look(2.0, None))) > default);
        assert!(ink_alpha(ink(&look(0.5, None))) < default);
        // Out of range or not a number falls back to the slider's ends or 1.
        let range = &crate::settings::DOODLE_INTENSITY;
        assert_eq!(
            ink_alpha(ink(&look(100.0, None))),
            ink_alpha(ink(&look(*range.end(), None)))
        );
        assert_eq!(
            ink_alpha(ink(&look(-3.0, None))),
            ink_alpha(ink(&look(*range.start(), None)))
        );
        assert_eq!(ink_alpha(ink(&look(f32::NAN, None))), default);
    }

    #[test]
    fn custom_doodle_colour_uses_its_own_rgb() {
        let palette_accent = Color32::from_rgb(0x20, 0x90, 0xf0);
        let place = crate::chat_themes::CustomAccent {
            hue: 120.0,
            strength: 0.8,
            gray: None,
        };
        let custom_rgb = place.rgb(true);
        let custom = doodle_accent(DoodleColor::Custom, Some(place), palette_accent, true).unwrap();
        assert_ne!(
            custom_rgb,
            [palette_accent.r(), palette_accent.g(), palette_accent.b()]
        );
        assert_eq!([custom.r(), custom.g(), custom.b()], custom_rgb);
        assert_eq!(
            doodle_accent(DoodleColor::Accent, None, palette_accent, true),
            Some(palette_accent)
        );
        assert_eq!(
            doodle_accent(DoodleColor::Gray, None, palette_accent, true),
            None
        );
    }

    #[test]
    fn accent_doodles_take_the_accent_at_the_same_opacity() {
        let accent = Color32::from_rgb(0x20, 0x90, 0xf0);
        let grey = ink(&look(1.5, None));
        let tinted = ink(&look(1.5, Some(accent)));
        assert_eq!(ink_alpha(tinted), ink_alpha(grey));
        // The ink is stored premultiplied at a low alpha, so each channel
        // comes back within a few steps of the accent.
        let rgb = tinted.to_srgba_unmultiplied();
        for (channel, want) in rgb[..3].iter().zip([0x20u8, 0x90, 0xf0]) {
            assert!(channel.abs_diff(want) <= 3, "{rgb:?}");
        }
        assert_ne!(
            tinted.to_srgba_unmultiplied()[..3],
            grey.to_srgba_unmultiplied()[..3]
        );
    }

    /// Where a tile's SVG places each doodle, wrapped into the tile.
    fn placed(svg: &str) -> Vec<(String, (f32, f32))> {
        svg.lines()
            .filter_map(|line| {
                let line = line.trim_start().strip_prefix("<use ")?;
                let id = line.split("xlink:href=\"#").nth(1)?.split('"').next()?;
                let moved = line.split("transform=\"translate(").nth(1)?;
                let (x, rest) = moved.split_once(' ')?;
                let y = rest.split(')').next()?;
                Some((id.to_owned(), (x.parse().ok()?, y.parse().ok()?)))
            })
            .collect()
    }

    #[test]
    fn density_asks_for_a_thinner_tile_up_to_the_default_and_a_smaller_one_past_it() {
        assert_eq!(level(1.0), FULL);
        assert_eq!(level(0.5), FULL / 2);
        assert_eq!(level(0.25), FULL / 4);
        // Past the default every doodle is there, and the tile shrinks.
        assert_eq!(level(2.0), FULL);
        assert_eq!(tile_scale(1.0), 1.0);
        assert_eq!(tile_scale(0.25), 1.0);
        assert!((tile_scale(2.0) - 0.5_f32.sqrt()).abs() < 1e-6);
        // Four times the doodles in a quarter of the area is the same density.
        assert!((1.0 / (tile_scale(2.0) * tile_scale(2.0)) - 2.0).abs() < 1e-5);
        // Out of range, or not a number, falls back to the slider's ends or 1.
        assert_eq!(level(-4.0), level(*crate::settings::DOODLE_DENSITY.start()));
        assert_eq!(
            tile_scale(50.0),
            tile_scale(*crate::settings::DOODLE_DENSITY.end())
        );
        assert_eq!(level(f32::NAN), FULL);
        assert_eq!(tile_scale(f32::NAN), 1.0);
    }

    #[test]
    fn every_density_keeps_the_doodles_evenly_spaced() {
        for style in DoodleStyle::ALL {
            let source = String::from_utf8_lossy(svg(style)).replace("currentColor", "#ffffff");
            for level in [10, 15, 20, 30, FULL] {
                let tile = tile_svg(&source, level).expect("lays out");
                let (width, height) = tile_pixels(level);
                let (w, h) = (width as f32, height as f32);
                let icons: Vec<(f32, f32)> = placed(&tile)
                    .into_iter()
                    .filter(|(id, _)| id.starts_with('i'))
                    .map(|(_, (x, y))| (x.rem_euclid(w), y.rem_euclid(h)))
                    .collect();
                // Copies a tile away land on the same spot once wrapped.
                let mut spots: Vec<(f32, f32)> = Vec::new();
                for at in icons {
                    let gap = |b: &(f32, f32)| {
                        let (dx, dy) = ((at.0 - b.0).abs(), (at.1 - b.1).abs());
                        dx.min(w - dx).hypot(dy.min(h - dy))
                    };
                    if !spots.iter().any(|known| gap(known) < 1.0) {
                        spots.push(at);
                    }
                }
                assert_eq!(spots.len(), COLUMNS * ROWS, "{style:?} {level}");
                // Each doodle's nearest neighbour is about one step away:
                // never crowded, never a hole.
                let step = w / COLUMNS as f32;
                for (index, at) in spots.iter().enumerate() {
                    let nearest = spots
                        .iter()
                        .enumerate()
                        .filter(|(other, _)| *other != index)
                        .map(|(_, b)| {
                            let (dx, dy) = ((at.0 - b.0).abs(), (at.1 - b.1).abs());
                            dx.min(w - dx).hypot(dy.min(h - dy))
                        })
                        .fold(f32::MAX, f32::min);
                    assert!(
                        nearest > step * 0.75 && nearest < step * 1.1,
                        "{style:?} {level}: {nearest} against {step}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_lower_density_spreads_the_same_doodles_further_apart() {
        let source = String::from_utf8_lossy(svg(DoodleStyle::Classic)).into_owned();
        let full = placed(&tile_svg(&source, FULL).unwrap());
        let half = placed(&tile_svg(&source, FULL / 2).unwrap());
        // The same pictures in the same order, only further apart. Copies
        // drawn a tile away follow their doodle, and how many there are
        // depends on how near the edge it sits, so each run counts once:
        // neighbouring spots never share a picture.
        let ids = |tile: &[(String, (f32, f32))]| {
            let mut ids: Vec<String> = tile
                .iter()
                .filter(|(id, _)| id.starts_with('i'))
                .map(|(id, _)| id.clone())
                .collect();
            ids.dedup();
            ids
        };
        assert_eq!(ids(&full).len(), COLUMNS * ROWS);
        assert_eq!(ids(&full), ids(&half));
        let (fw, fh) = tile_pixels(FULL);
        let (hw, hh) = tile_pixels(FULL / 2);
        let area = |w: u32, h: u32| (w * h) as f32;
        assert!((area(hw, hh) / area(fw, fh) - 2.0).abs() < 0.02);

        let ink = |level| {
            let image = rasterize(DoodleStyle::Classic, level).expect("renders");
            let sum: u64 = image.pixels.iter().map(|pixel| u64::from(pixel.a())).sum();
            sum as f32 / (image.size[0] * image.size[1]) as f32
        };
        let (quarter, half, full) = (ink(FULL / 4), ink(FULL / 2), ink(FULL));
        assert!(quarter > 0.0, "something is left of the sparsest tile");
        assert!(quarter < half && half < full, "{quarter} {half} {full}");
    }

    #[test]
    fn the_tile_is_stretched_to_the_exact_density() {
        assert_eq!(level_fit(1.0), 1.0);
        assert_eq!(level_fit(0.5), 1.0);
        let fit = level_fit(0.51);
        assert!(fit < 1.0 && fit > 0.98, "{fit}");
        assert_eq!(level_fit(2.0), 1.0);
    }

    #[test]
    fn a_window_keeps_each_whole_tile_and_the_one_thinned_tile_in_use() {
        let ctx = egui::Context::default();
        let whole = texture(&ctx, DoodleStyle::Nature).expect("renders").id();
        let thin = texture_at(&ctx, DoodleStyle::Nature, 16).expect("renders");
        assert_ne!(thin.id(), whole);
        assert_eq!(
            texture_at(&ctx, DoodleStyle::Nature, 16).unwrap().id(),
            thin.id()
        );
        // Another density lets go of the one before it, but not the whole tile.
        let other = texture_at(&ctx, DoodleStyle::Nature, 24).expect("renders");
        assert_ne!(other.id(), thin.id());
        assert_eq!(texture(&ctx, DoodleStyle::Nature).unwrap().id(), whole);
        let cache = ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<Cache>(egui::Id::new("chat-wallpaper"))
                .clone()
        });
        let kept: Vec<TileKey> = cache.0.lock().unwrap().keys().copied().collect();
        assert!(!kept.contains(&(DoodleStyle::Nature, 16)), "{kept:?}");
        assert!(kept.contains(&(DoodleStyle::Nature, 24)));
        assert!(kept.contains(&(DoodleStyle::Nature, FULL)));
    }

    #[test]
    fn a_new_density_glides_in_and_does_not_jump() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("density");
        let at = |time: f64, target: f32| {
            let mut shown = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| shown = eased_density(ui.ctx(), id, target),
            );
            output.textures_delta.clear();
            shown
        };
        // The first frame shows what it is given, and so does a steady one.
        assert_eq!(at(0.0, 1.0), 1.0);
        assert_eq!(at(1.0, 1.0), 1.0);
        // A change starts from where it was, passes between, and arrives.
        assert_eq!(at(2.0, 0.5), 1.0);
        let middle = at(2.0 + f64::from(crate::theme::MOTION_PANEL) / 2.0, 0.5);
        assert!(middle < 1.0 && middle > 0.5, "{middle}");
        // Ease out: more than half the way there at half the time.
        assert!(middle < 0.75, "{middle}");
        assert_eq!(at(4.0, 0.5), 0.5);
        // A change in the middle of another starts from where that had got to.
        assert_eq!(at(5.0, 0.25), 0.5);
        let partway = at(5.0 + f64::from(crate::theme::MOTION_PANEL) / 2.0, 1.0);
        assert!(partway > 0.25 && partway < 0.5, "{partway}");
    }

    fn write_image(path: &Path, width: u32, height: u32) {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        image.save(path).unwrap();
    }

    #[test]
    fn a_chosen_image_is_copied_scaled_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under(&root.path().join("app"));
        let chosen = root.path().join("holiday.png");
        write_image(&chosen, 64, 32);

        let small = import(&chosen, &dirs.state).unwrap();
        assert_eq!(small, dirs.wallpaper_file("png"));
        assert_eq!(
            std::fs::read(&small).unwrap(),
            std::fs::read(&chosen).unwrap()
        );
        assert_eq!(decode(&small).unwrap().size, [64, 32]);
        assert!(chosen.exists(), "the original stays where it was");

        // A large photo is scaled to the bound, keeps its shape, and
        // replaces the earlier copy.
        let large = root.path().join("panorama.jpg");
        write_image(&large, 4000, 1000);
        let copy = import(&large, &dirs.state).unwrap();
        assert_eq!(copy, dirs.wallpaper_file("jpg"));
        assert!(!small.exists(), "the earlier copy is gone");
        let (width, height) = image::image_dimensions(&copy).unwrap();
        assert_eq!((width, height), (MAX_SIDE, 640));
        assert_eq!(decode(&copy).unwrap().size, [2560, 640]);

        // Something that is not an image is refused and the copy survives.
        let text = root.path().join("notes.png");
        std::fs::write(&text, "not a picture").unwrap();
        assert!(import(&text, &dirs.state).is_err());
        assert!(copy.exists());

        remove(&dirs.state);
        assert!(!copy.exists());
        assert!(
            std::fs::read_dir(&dirs.state).unwrap().next().is_none(),
            "nothing is left behind"
        );
        remove(&dirs.state);
    }

    #[test]
    fn a_chat_picture_is_kept_apart_from_the_accounts_and_removed_alone() {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under(&root.path().join("app"));
        let chosen = root.path().join("beach.png");
        write_image(&chosen, 40, 20);
        let account = import(&chosen, &dirs.state).unwrap();
        let chat = "15550001111@s.whatsapp.net";
        let own = import_for_chat(&chosen, &dirs.state, chat).unwrap();
        let other = import_for_chat(&chosen, &dirs.state, "group@g.us").unwrap();
        assert_ne!(own, other);
        assert_eq!(own.parent(), Some(chat_folder(&dirs.state).as_path()));
        // The file name never carries the chat's id or number.
        assert!(!own.to_string_lossy().contains("15550001111"));
        assert_eq!(decode(&own).unwrap().size, [40, 20]);

        remove_for_chat(&dirs.state, chat);
        assert!(!own.exists());
        assert!(other.exists(), "another chat keeps its picture");
        assert!(account.exists(), "the account's picture stays");
    }

    #[test]
    fn a_missing_or_damaged_image_falls_back_to_the_colour() {
        let root = tempfile::tempdir().unwrap();
        let damaged = root.path().join("wallpaper.png");
        std::fs::write(&damaged, "damaged").unwrap();
        let waker = crate::backend::Waker::default();
        for path in [damaged, root.path().join("missing.jpg")] {
            let mut custom = CustomImage::default();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            custom.sync(Some(&path), &waker);
            while custom.pending.is_some() && std::time::Instant::now() < deadline {
                std::thread::yield_now();
                custom.sync(Some(&path), &waker);
            }
            assert!(custom.pending.is_none());
            assert!(custom.ready().is_none());
        }
    }

    #[test]
    fn the_image_follows_the_setting() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("wallpaper.png");
        write_image(&path, 20, 10);
        let waker = crate::backend::Waker::default();
        let mut custom = CustomImage::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        custom.sync(Some(&path), &waker);
        while custom.ready().is_none() && std::time::Instant::now() < deadline {
            std::thread::yield_now();
            custom.sync(Some(&path), &waker);
        }
        let (generation, image) = custom.ready().expect("decoded");
        // The first upload takes the pixels; a later one decodes the file again.
        assert_eq!(image.take().expect("first upload").size, [20, 10]);
        assert!(image.held.lock().unwrap().is_none());
        assert_eq!(image.take().expect("decoded again").size, [20, 10]);
        custom.reload();
        custom.sync(Some(&path), &waker);
        assert!(custom.ready().is_none_or(|(next, _)| next > generation));
        custom.sync(None, &waker);
        assert!(custom.ready().is_none());
    }
}

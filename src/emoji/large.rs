//! Emoji drawn larger than fastframe-emoji's pictures.
//!
//! The library draws every emoji once, [`SHARED`] pixels tall, and the
//! graphics card scales it to the text. That suits a line of text; a message
//! of one emoji stands two or three times as tall and came out soft. Here
//! such an emoji gets a picture of its own at the size it is shown, drawn off
//! the interface thread while the library's stands in for it.

use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, mpsc};

/// How tall the library's own pictures are, in pixels.
const SHARED: u32 = 72;

/// The tallest picture drawn here: past it, an emoji placed on a photo in the
/// image editor would cost megabytes.
const TALLEST: u32 = 512;

/// How many pictures are kept; the longest unseen goes first.
const KEPT: usize = 32;

/// The side of an emoji beside the row it stands in, and how far below the
/// row's middle it sits, as the library paints them.
const SIDE: f32 = 1.08;
const DROP: f32 = 0.02;

#[derive(Default)]
struct Entry {
    texture: Option<TextureHandle>,
    /// The height last asked for, so one picture is drawn once.
    asked: u32,
    /// The pass it was last wanted in.
    seen: u64,
}

#[derive(Default)]
struct Pictures {
    entries: HashMap<String, Entry>,
    /// Drawn on the worker, to upload in the next frame.
    arrived: Vec<(String, fastframe_emoji::Picture)>,
}

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<Pictures>>);

impl Cache {
    fn of(ctx: &egui::Context) -> Self {
        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<Self>(egui::Id::new("large-emoji"))
                .clone()
        })
    }

    fn lock(&self) -> MutexGuard<'_, Pictures> {
        self.0.lock().unwrap_or_else(|broken| broken.into_inner())
    }
}

struct Job {
    cluster: String,
    height: u32,
    ctx: egui::Context,
    cache: Cache,
}

/// One thread draws every picture: DirectWrite's factories belong to the
/// thread that made them.
fn worker() -> Option<&'static Mutex<mpsc::Sender<Job>>> {
    static WORKER: OnceLock<Option<Mutex<mpsc::Sender<Job>>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (sender, jobs) = mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("large-emoji".into())
                .spawn(move || {
                    for job in jobs {
                        if let Some(picture) =
                            fastframe_emoji::get().render(&job.cluster, job.height)
                        {
                            job.cache.lock().arrived.push((job.cluster, picture));
                            job.ctx.request_repaint();
                        }
                    }
                })
                .inspect_err(|error| log::warn!("cannot start the large emoji worker: {error}"))
                .ok()?;
            Some(Mutex::new(sender))
        })
        .as_ref()
}

fn upload(ctx: &egui::Context, cluster: &str, picture: &fastframe_emoji::Picture) -> TextureHandle {
    let image = ColorImage::from_rgba_premultiplied(picture.size, &picture.rgba);
    ctx.load_texture(
        format!("large-emoji-{cluster}"),
        image,
        TextureOptions::LINEAR,
    )
}

/// The picture of `cluster` for a place `height` pixels tall, or `None` when
/// the library's is large enough or this one is still being drawn. One
/// already drawn larger serves a smaller place too.
fn picture(ctx: &egui::Context, cluster: &str, height: u32) -> Option<TextureHandle> {
    if height <= SHARED {
        return None;
    }
    let height = height.min(TALLEST);
    let cache = Cache::of(ctx);
    let mut guard = cache.lock();
    let pictures = &mut *guard;
    for (arrived, picture) in std::mem::take(&mut pictures.arrived) {
        if let Some(entry) = pictures.entries.get_mut(&arrived) {
            entry.texture = Some(upload(ctx, &arrived, &picture));
        }
    }
    let pass = ctx.cumulative_pass_nr();
    if pictures.entries.len() >= KEPT && !pictures.entries.contains_key(cluster) {
        let oldest = pictures
            .entries
            .iter()
            .filter(|(_, entry)| entry.seen < pass)
            .min_by_key(|(_, entry)| entry.seen)
            .map(|(cluster, _)| cluster.clone());
        if let Some(oldest) = oldest {
            pictures.entries.remove(&oldest);
        }
    }
    let entry = pictures.entries.entry(cluster.to_owned()).or_default();
    entry.seen = pass;
    if height > entry.asked {
        entry.asked = height;
        if super::drawn_in_frame() {
            entry.texture = fastframe_emoji::get()
                .render(cluster, height)
                .map(|picture| upload(ctx, cluster, &picture));
        } else if let Some(worker) = worker() {
            let job = Job {
                cluster: cluster.to_owned(),
                height,
                ctx: ctx.clone(),
                cache: cache.clone(),
            };
            let _ = worker
                .lock()
                .unwrap_or_else(|broken| broken.into_inner())
                .send(job);
        }
    }
    entry.texture.clone()
}

/// Paints `cluster` over `rect` as the library would, from a picture drawn at
/// that size. Returns whether it did; the library's does otherwise.
pub(super) fn paint(ui: &egui::Ui, cluster: &str, rect: Rect) -> bool {
    let ppp = ui.pixels_per_point();
    let height = (rect.height() * SIDE * ppp).round();
    let Some(texture) = picture(ui.ctx(), cluster, height as u32) else {
        return false;
    };
    let size = texture.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return false;
    }
    let scale = (rect.width() / size.x).min(rect.height() * SIDE / size.y);
    let mut place = Rect::from_center_size(
        rect.center() + vec2(0.0, rect.height() * DROP),
        size * scale,
    );
    // A picture shown at its own size goes on whole pixels, or every one of
    // them is blurred with its neighbours.
    if (place.height() * ppp - size.y).abs() < 1.0 {
        let snap = |at: f32| (at * ppp).round() / ppp;
        place = Rect::from_min_size(Pos2::new(snap(place.min.x), snap(place.min.y)), size / ppp);
    }
    ui.painter().image(
        texture.id(),
        place,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A large emoji is drawn at the size it is shown rather than stretched,
    /// one already large enough serves again, and text keeps the library's.
    #[test]
    fn a_large_emoji_gets_a_picture_of_its_size() {
        crate::emoji::warm_up();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let tall = |height| {
                picture(ui.ctx(), "\u{1F602}", height).map(|texture| texture.size()[1] as u32)
            };
            assert_eq!(tall(SHARED), None);
            assert_eq!(tall(150), Some(150));
            assert_eq!(tall(100), Some(150));
            assert_eq!(tall(210), Some(210));
            assert_eq!(tall(4000), Some(TALLEST));
        });
        output.textures_delta.clear();
    }
}

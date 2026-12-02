//! Turns a picture, an animation or a video into a WhatsApp sticker, with
//! or without a sound.
//!
//! - A picture (PNG, JPEG, still WebP) becomes a square crop scaled to 512
//!   pixels, encoded as a still WebP under WhatsApp's 100 KB limit.
//! - An animation (GIF, animated WebP, APNG) or an H.264 MP4 becomes the same
//!   square crop of a trimmed stretch of it, at most ten seconds, encoded as
//!   an animated WebP under WhatsApp's 500 KB limit. Quality, then frames
//!   per second, step down until it fits.
//! - A sound, the video's own track or a sound file, trimmed to at most ten
//!   seconds, becomes mono 48 kHz Opus in OGG, as WhatsApp's sound stickers
//!   carry. Nothing is ever recorded from a microphone.
//!
//! Every sticker carries the chosen emojis in its metadata.

use std::path::Path;
use std::time::Duration;

use crate::model::{StickerCrop, StickerFrames, StickerSource as Source, StickerSourceKind};

/// WhatsApp's sticker side, in pixels.
pub const SIDE: u32 = 512;
/// WhatsApp rejects still stickers larger than this.
const LIMIT: usize = 100 * 1024;
/// WhatsApp rejects animated stickers larger than this.
pub const ANIMATED_LIMIT: usize = 500 * 1024;
/// The longest an animated sticker or its sound may last, in milliseconds.
pub const MAX_CLIP_MS: u32 = crate::model::STICKER_CLIP_MS;
/// How much of a long animation, video or sound file the creator reads, in
/// milliseconds; trimming picks a stretch within it.
pub const MAX_SOURCE_MS: u32 = 60_000;
/// How much of a sound file is read: a song is longer than a video.
const MAX_SOUND_SOURCE_MS: u32 = 5 * 60_000;
/// Longest side of the creator's preview frames, in pixels.
const PREVIEW_SIDE: u32 = 240;
/// Most preview frames kept: a long source keeps fewer per second.
const PREVIEW_FRAMES: usize = 120;
/// Shortest gap between preview frames, in milliseconds: 15 per second.
const PREVIEW_GAP_MS: u32 = 66;
/// Longest side a video frame is decoded at before its crop is scaled to
/// the sticker: enough for a square cut from 1080p.
const VIDEO_SIDE: u32 = 1920;
/// Frames per second an animated sticker starts at, and the steps down it
/// takes, with quality, while it is over the limit.
const STEPS: [(u32, f32); 7] = [
    (15, 75.0),
    (15, 60.0),
    (12, 50.0),
    (10, 45.0),
    (10, 35.0),
    (8, 30.0),
    (6, 25.0),
];
/// Bits per second of a sticker's sound, and the fallback for a long one.
const SOUND_BITRATE: i32 = 48_000;
const SOUND_BITRATE_SMALL: i32 = 24_000;
/// A sticker's sound is kept under this many bytes.
const SOUND_LIMIT: usize = 96 * 1024;
/// Fade at each end of a trimmed sound, in samples, so it starts and stops
/// without a click.
const FADE: usize = 480;

/// Which kind of source the bytes at the start of a file are.
fn kind_of(head: &[u8]) -> StickerSourceKind {
    if head.get(4..8) == Some(b"ftyp") {
        return StickerSourceKind::Video;
    }
    let cursor = std::io::Cursor::new(head);
    let moves = if head.starts_with(b"\x89PNG") {
        image::codecs::png::PngDecoder::new(cursor)
            .and_then(|decoder| decoder.is_apng())
            .unwrap_or(false)
    } else if head.starts_with(b"GIF8") {
        gif_frames(head) > 1
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        image::codecs::webp::WebPDecoder::new(cursor)
            .map(|decoder| decoder.has_animation())
            .unwrap_or(false)
    } else {
        false
    };
    if moves {
        StickerSourceKind::Animated
    } else {
        StickerSourceKind::Still
    }
}

/// How many frames a GIF has, counting no further than two.
fn gif_frames(bytes: &[u8]) -> usize {
    use image::AnimationDecoder as _;
    image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
        .map(|decoder| decoder.into_frames().take(2).count())
        .unwrap_or(0)
}

/// Reads a chosen file for the creator. A picture is read whole; an
/// animation or video is decoded once into small preview frames, up to
/// [`MAX_SOURCE_MS`] of it.
pub fn open(path: &Path) -> Result<Source, String> {
    let head = read_head(path)?;
    match kind_of(&head) {
        StickerSourceKind::Still => {
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            let (width, height, transparent) = inspect(&bytes)?;
            Ok(Source {
                kind: StickerSourceKind::Still,
                width,
                height,
                transparent,
                duration_ms: 0,
                sound: false,
                preview: None,
            })
        }
        kind => {
            if kind == StickerSourceKind::Video {
                check_video(path)?;
            }
            let mut preview = PreviewBuilder::default();
            let mut size = (0, 0);
            let mut transparent = false;
            let length = each_frame(path, kind, PREVIEW_SIDE, |at, frame, full| {
                if preview.frames.is_empty() {
                    size = full;
                    transparent = frame.pixels().any(|pixel| pixel[3] < 255);
                }
                if at >= MAX_SOURCE_MS {
                    return false;
                }
                preview.push(at, frame);
                true
            })?;
            if preview.frames.is_empty() {
                return Err("This file has no frames to show".to_owned());
            }
            let duration_ms = length.min(MAX_SOURCE_MS).max(1);
            Ok(Source {
                kind,
                width: size.0,
                height: size.1,
                transparent: transparent && kind != StickerSourceKind::Video,
                duration_ms,
                sound: kind == StickerSourceKind::Video && crate::video::has_sound(path),
                preview: Some(preview.finish()),
            })
        }
    }
}

fn read_head(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut head = Vec::new();
    // Enough for every header kind_of reads, and a GIF's first two frames.
    file.take(4 << 20)
        .read_to_end(&mut head)
        .map_err(|error| error.to_string())?;
    Ok(head)
}

/// Refuses a video this app cannot decode, naming its codec.
fn check_video(path: &Path) -> Result<(), String> {
    match crate::video::video_codec(path) {
        Ok(None) => Ok(()),
        Ok(Some(codec)) => Err(format!(
            "This video uses {codec}, which Zeus cannot turn into a sticker. Only H.264 MP4 videos work: convert it to H.264 and try again."
        )),
        Err(error) => Err(format!("This video could not be read: {error}")),
    }
}

/// Keeps at most [`PREVIEW_FRAMES`] evenly spaced frames: once full, every
/// other frame goes and the gap between kept frames doubles.
#[derive(Default)]
struct PreviewBuilder {
    frames: Vec<(u32, image::RgbaImage)>,
    gap: u32,
    next: u32,
}

impl PreviewBuilder {
    fn push(&mut self, at: u32, frame: image::RgbaImage) {
        if self.gap == 0 {
            self.gap = PREVIEW_GAP_MS;
        }
        if !self.frames.is_empty() && at < self.next {
            return;
        }
        self.frames.push((at, frame));
        self.next = at + self.gap;
        if self.frames.len() > PREVIEW_FRAMES {
            let mut index = 0;
            self.frames.retain(|_| {
                index += 1;
                index % 2 == 1
            });
            self.gap *= 2;
        }
    }

    fn finish(self) -> StickerFrames {
        let (width, height) = self
            .frames
            .first()
            .map_or((1, 1), |(_, frame)| frame.dimensions());
        let (times, pixels) = self
            .frames
            .into_iter()
            .map(|(at, frame)| {
                let frame = if frame.dimensions() == (width, height) {
                    frame
                } else {
                    image::imageops::resize(
                        &frame,
                        width,
                        height,
                        image::imageops::FilterType::Triangle,
                    )
                };
                (at, frame.into_raw())
            })
            .unzip();
        StickerFrames::new(width, height, times, pixels)
    }
}

/// Decodes the frames of an animation or video in order, each fitted within
/// `side` on its longest side, handing `each` its start in milliseconds, the
/// frame, and the source's full size. Stops when `each` returns false.
/// Returns how long the source lasts, as far as it was read.
fn each_frame(
    path: &Path,
    kind: StickerSourceKind,
    side: u32,
    mut each: impl FnMut(u32, image::RgbaImage, (u32, u32)) -> bool,
) -> Result<u32, String> {
    if kind == StickerSourceKind::Video {
        // Crops are in the pixels of the video decoded at VIDEO_SIDE, which
        // is what a sticker is cut from; the preview decodes smaller.
        let full = crate::video::picture_size(path, VIDEO_SIDE).unwrap_or((1, 1));
        let length = crate::video::each_frame(path, side.min(VIDEO_SIDE), |at, picture| {
            let [width, height] = picture.size;
            let Some(frame) =
                image::RgbaImage::from_raw(width as u32, height as u32, picture.as_raw().to_vec())
            else {
                return true;
            };
            each(at.as_millis().min(u128::from(u32::MAX)) as u32, frame, full)
        })
        .map_err(|error| format!("This video could not be read: {error}"))?;
        return Ok(length.as_millis().min(u128::from(u32::MAX)) as u32);
    }
    use image::AnimationDecoder as _;
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let cursor = std::io::Cursor::new(&bytes[..]);
    let frames = if bytes.starts_with(b"\x89PNG") {
        image::codecs::png::PngDecoder::new(cursor)
            .and_then(|decoder| decoder.apng())
            .map(|decoder| decoder.into_frames())
    } else if bytes.starts_with(b"GIF8") {
        image::codecs::gif::GifDecoder::new(cursor).map(|decoder| decoder.into_frames())
    } else {
        image::codecs::webp::WebPDecoder::new(cursor).map(|decoder| decoder.into_frames())
    }
    .map_err(|error| format!("This animation could not be read: {error}"))?;
    let mut clock = 0u32;
    for frame in frames {
        let frame = frame.map_err(|error| format!("This animation could not be read: {error}"))?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        // Browsers show a zero or tiny delay as a tenth of a second.
        let delay = match numerator / denominator.max(1) {
            delay if delay < 20 => 100,
            delay => delay.min(10_000),
        };
        let buffer = frame.into_buffer();
        let full = buffer.dimensions();
        if !each(clock, fit(buffer, side), full) {
            return Ok(clock + delay);
        }
        clock += delay;
    }
    Ok(clock)
}

/// The frame scaled to fit `side` on its longest side, or as it is.
fn fit(frame: image::RgbaImage, side: u32) -> image::RgbaImage {
    let (width, height) = frame.dimensions();
    let longest = width.max(height);
    if longest <= side || longest == 0 {
        return frame;
    }
    let scale = f64::from(side) / f64::from(longest);
    let width = ((f64::from(width) * scale).round() as u32).max(1);
    let height = ((f64::from(height) * scale).round() as u32).max(1);
    image::imageops::resize(&frame, width, height, image::imageops::FilterType::Triangle)
}

/// A stretch of a source in milliseconds, end excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub start_ms: u32,
    pub end_ms: u32,
}

impl Clip {
    /// The clip kept within `length` and no longer than [`MAX_CLIP_MS`].
    pub fn clamped(self, length: u32) -> Self {
        let length = length.max(1);
        let start_ms = self.start_ms.min(length.saturating_sub(1));
        let end_ms = self
            .end_ms
            .clamp(start_ms + 1, length)
            .min(start_ms + MAX_CLIP_MS);
        Self { start_ms, end_ms }
    }

    pub fn length(self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

/// Makes an animated sticker from a stretch of an animation or video:
/// cropped, scaled to 512 pixels, and encoded as an animated WebP that fits
/// WhatsApp's limit, giving up quality first and then frames per second.
pub fn make_animated(
    path: &Path,
    kind: StickerSourceKind,
    crop: StickerCrop,
    clip: Clip,
    transparent: bool,
    emojis: &[String],
) -> Result<Vec<u8>, String> {
    if kind == StickerSourceKind::Video {
        check_video(path)?;
    }
    let mut smallest: Option<Vec<u8>> = None;
    let mut step = 0;
    while step < STEPS.len() {
        let (fps, quality) = STEPS[step];
        let webp = encode_clip(path, kind, crop, clip, transparent, fps, quality)?;
        if webp.len() <= ANIMATED_LIMIT {
            return Ok(with_emojis(webp, emojis));
        }
        // Far over the limit, a small step would only cost another pass.
        step += if webp.len() > ANIMATED_LIMIT * 2 {
            2
        } else {
            1
        };
        if smallest
            .as_ref()
            .is_none_or(|small| webp.len() < small.len())
        {
            smallest = Some(webp);
        }
    }
    let smallest = smallest.ok_or("Could not encode the sticker")?;
    Err(format!(
        "Even at the lowest quality this sticker is {} KB, over WhatsApp's {} KB limit. Trim it shorter and try again.",
        smallest.len() / 1024,
        ANIMATED_LIMIT / 1024
    ))
}

/// One encoding pass over the clip at `fps` and `quality`.
fn encode_clip(
    path: &Path,
    kind: StickerSourceKind,
    crop: StickerCrop,
    clip: Clip,
    transparent: bool,
    fps: u32,
    quality: f32,
) -> Result<Vec<u8>, String> {
    use webp_animation::prelude::*;
    let mut encoder = Encoder::new_with_options(
        (SIDE, SIDE),
        EncoderOptions {
            encoding_config: Some(EncodingConfig {
                quality,
                method: 4,
                encoding_type: EncodingType::Lossy(LossyEncodingConfig::default()),
            }),
            ..Default::default()
        },
    )
    .map_err(|error| format!("Could not start the encoder: {error:?}"))?;
    let gap = 1000 / fps.max(1);
    let mut next = clip.start_ms;
    // The frame showing at the clip's start, which may begin before it.
    let mut showing: Option<image::RgbaImage> = None;
    let mut added = 0usize;
    let mut failure = None;
    each_frame(path, kind, u32::MAX, |at, frame, _| {
        if at >= clip.end_ms {
            return false;
        }
        if at < clip.start_ms {
            showing = Some(frame);
            return true;
        }
        if let Some(first) = showing.take()
            && at > clip.start_ms
        {
            let square = square(&first, crop, transparent);
            if let Err(error) = encoder.add_frame(square.as_raw(), 0) {
                failure = Some(format!("{error:?}"));
                return false;
            }
            added += 1;
            next = clip.start_ms + gap;
        }
        if at < next {
            return true;
        }
        let square = square(&frame, crop, transparent);
        if let Err(error) = encoder.add_frame(square.as_raw(), (at - clip.start_ms) as i32) {
            failure = Some(format!("{error:?}"));
            return false;
        }
        added += 1;
        next = at + gap;
        true
    })?;
    if let Some(error) = failure {
        return Err(format!("Could not encode the sticker: {error}"));
    }
    // A clip inside one long frame still shows it.
    if added == 0
        && let Some(first) = showing.take()
    {
        let square = square(&first, crop, transparent);
        encoder
            .add_frame(square.as_raw(), 0)
            .map_err(|error| format!("Could not encode the sticker: {error:?}"))?;
        added = 1;
    }
    if added == 0 {
        return Err("Nothing to show in the chosen stretch".to_owned());
    }
    let webp = encoder
        .finalize(clip.length().max(1) as i32)
        .map_err(|error| format!("Could not encode the sticker: {error:?}"))?;
    Ok(webp.to_vec())
}

/// The crop of a full-size frame, scaled to the sticker's side, with
/// see-through pixels kept or filled with white.
fn square(frame: &image::RgbaImage, crop: StickerCrop, transparent: bool) -> image::RgbaImage {
    let crop = crop.clamped(frame.width(), frame.height());
    let cut = image::imageops::crop_imm(frame, crop.x, crop.y, crop.side, crop.side).to_image();
    let mut sticker =
        image::imageops::resize(&cut, SIDE, SIDE, image::imageops::FilterType::CatmullRom);
    if !transparent {
        flatten(&mut sticker);
    }
    sticker
}

/// Fills see-through pixels with white.
fn flatten(sticker: &mut image::RgbaImage) {
    for pixel in sticker.pixels_mut() {
        let alpha = f32::from(pixel[3]) / 255.0;
        for channel in 0..3 {
            pixel[channel] =
                (f32::from(pixel[channel]) * alpha + 255.0 * (1.0 - alpha)).round() as u8;
        }
        pixel[3] = 255;
    }
}

/// The WebP with WhatsApp's sticker metadata and the chosen emojis.
fn with_emojis(webp: Vec<u8>, emojis: &[String]) -> Vec<u8> {
    let info = crate::sticker_meta::StickerInfo {
        pack_id: "zapfast".to_owned(),
        pack_name: "Zeus".to_owned(),
        emojis: emojis.to_vec(),
        ..Default::default()
    };
    crate::sticker_meta::write(&webp, &info).unwrap_or(webp)
}

/// Where a sticker's sound comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundSource {
    /// The sound track of the video the sticker is made from.
    Video(std::path::PathBuf),
    /// A sound file: MP3, WAV, OGG, M4A or MP4.
    File(std::path::PathBuf),
}

/// A sound file's or video track's length in milliseconds, as far as the
/// creator reads it.
pub fn sound_length(source: &SoundSource) -> Result<u32, String> {
    let samples = sound_samples(source)?;
    if samples.is_empty() {
        return Err("This file has no sound".to_owned());
    }
    Ok(samples_to_ms(samples.len()))
}

fn samples_to_ms(samples: usize) -> u32 {
    (samples as u64 * 1000 / u64::from(crate::voice::RATE)).min(u64::from(u32::MAX)) as u32
}

fn ms_to_samples(ms: u32) -> usize {
    (u64::from(ms) * u64::from(crate::voice::RATE) / 1000) as usize
}

/// Mono samples at 48 kHz from the source, up to how much the creator reads.
fn sound_samples(source: &SoundSource) -> Result<Vec<f32>, String> {
    match source {
        SoundSource::Video(path) => {
            crate::video::sound_samples(path, Duration::from_millis(u64::from(MAX_SOURCE_MS)))
                .map_err(|error| format!("The video's sound could not be read: {error}"))
        }
        SoundSource::File(path) => {
            let head = read_head(path).unwrap_or_default();
            // An M4A or MP4 reads the way a video's track does: rodio's own
            // MP4 reader refuses some of them.
            let mut samples = if head.get(4..8) == Some(b"ftyp") {
                crate::video::sound_samples(
                    path,
                    Duration::from_millis(u64::from(MAX_SOUND_SOURCE_MS)),
                )
                .or_else(|_| crate::audio::decode_file(path))?
            } else {
                crate::audio::decode_file(path)?
            };
            samples.truncate(ms_to_samples(MAX_SOUND_SOURCE_MS));
            Ok(samples)
        }
    }
}

/// A trimmed sound, as WhatsApp's sound stickers carry it: mono 48 kHz Opus
/// in OGG, and its length to the nearest second, at least one.
pub fn make_sound(source: &SoundSource, clip: Clip) -> Result<(Vec<u8>, u32), String> {
    let samples = sound_samples(source)?;
    encode_sound(&samples, clip)
}

/// Trims mono 48 kHz samples to the clip, fades its ends and encodes it,
/// at a lower bitrate if the first pass is over the size limit.
fn encode_sound(samples: &[f32], clip: Clip) -> Result<(Vec<u8>, u32), String> {
    let clip = clip.clamped(samples_to_ms(samples.len()).max(1));
    let start = ms_to_samples(clip.start_ms).min(samples.len());
    let end = ms_to_samples(clip.end_ms).clamp(start, samples.len());
    let mut trimmed = samples[start..end].to_vec();
    if trimmed.is_empty() {
        return Err("The chosen stretch has no sound".to_owned());
    }
    let fade = FADE.min(trimmed.len() / 2);
    for index in 0..fade {
        let gain = index as f32 / fade as f32;
        trimmed[index] *= gain;
        let last = trimmed.len() - 1 - index;
        trimmed[last] *= gain;
    }
    let mut ogg = crate::voice::encode_with(&trimmed, SOUND_BITRATE, opus::Application::Audio)?;
    if ogg.len() > SOUND_LIMIT {
        ogg = crate::voice::encode_with(&trimmed, SOUND_BITRATE_SMALL, opus::Application::Audio)?;
    }
    let seconds = ((samples_to_ms(trimmed.len()) + 500) / 1000).max(1);
    Ok((ogg, seconds))
}

/// A picture's size and whether it has any transparent pixel.
pub fn inspect(bytes: &[u8]) -> Result<(u32, u32, bool), String> {
    let picture = image::load_from_memory(bytes)
        .map_err(|error| format!("This picture could not be read: {error}"))?;
    let transparent =
        picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    Ok((picture.width(), picture.height(), transparent))
}

/// Converts a downloaded sticker's first frame to PNG for saving outside
/// WhatsApp. The WebP's own metadata stays in the original file; a PNG copy
/// carries only pixels.
pub fn to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;
    let picture = image::load_from_memory(bytes)
        .map_err(|error| format!("This picture could not be read: {error}"))?
        .to_rgba8();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            picture.as_raw(),
            picture.width(),
            picture.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| format!("Could not write the sticker as PNG: {error}"))?;
    Ok(png)
}

/// Makes the sticker. Without `transparent`, see-through areas become white.
pub fn make(
    bytes: &[u8],
    crop: StickerCrop,
    transparent: bool,
    emojis: &[String],
) -> Result<Vec<u8>, String> {
    let picture = image::load_from_memory(bytes)
        .map_err(|error| format!("This picture could not be read: {error}"))?
        .to_rgba8();
    let crop = crop.clamped(picture.width(), picture.height());
    let square =
        image::imageops::crop_imm(&picture, crop.x, crop.y, crop.side, crop.side).to_image();
    let mut sticker =
        image::imageops::resize(&square, SIDE, SIDE, image::imageops::FilterType::Lanczos3);
    if !transparent {
        flatten(&mut sticker);
    }
    let webp = encode(&sticker)?;
    Ok(with_emojis(webp, emojis))
}

/// A lossy still WebP, lowering quality until it fits WhatsApp's limit.
fn encode(sticker: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut smallest = Vec::new();
    for quality in [85.0, 70.0, 55.0, 40.0, 25.0] {
        let webp = encode_at(sticker, quality)?;
        if webp.len() <= LIMIT {
            return Ok(webp);
        }
        smallest = webp;
    }
    Ok(smallest)
}

/// One pass of libwebp's simple lossy encoder, which keeps the alpha channel.
fn encode_at(sticker: &image::RgbaImage, quality: f32) -> Result<Vec<u8>, String> {
    let (width, height) = sticker.dimensions();
    let mut output: *mut u8 = std::ptr::null_mut();
    // SAFETY: the buffer holds width * height RGBA pixels with a stride of
    // width * 4, and libwebp allocates `output`, which is copied out and
    // released with WebPFree before returning.
    let bytes = unsafe {
        let size = libwebp_sys::WebPEncodeRGBA(
            sticker.as_raw().as_ptr(),
            width as i32,
            height as i32,
            (width * 4) as i32,
            quality,
            &mut output,
        );
        if output.is_null() {
            return Err("Could not encode the sticker".to_owned());
        }
        let bytes = std::slice::from_raw_parts(output, size).to_vec();
        libwebp_sys::WebPFree(output.cast());
        bytes
    };
    if bytes.is_empty() {
        return Err("Could not encode the sticker".to_owned());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, see_through: bool) -> Vec<u8> {
        use image::ImageEncoder;
        let picture = image::RgbaImage::from_fn(width, height, |x, _| {
            let alpha = if see_through && x < width / 2 { 0 } else { 255 };
            image::Rgba([200, (x % 256) as u8, 40, alpha])
        });
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(&picture, width, height, image::ExtendedColorType::Rgba8)
            .expect("encodes");
        bytes
    }

    #[test]
    fn a_picture_becomes_a_still_512_pixel_sticker_with_its_emojis() {
        let source = png(800, 600, true);
        assert_eq!(inspect(&source).expect("reads"), (800, 600, true));
        let crop = StickerCrop::centered(800, 600);
        assert_eq!((crop.x, crop.y, crop.side), (100, 0, 600));
        let sticker = make(&source, crop, true, &["🎨".to_owned()]).expect("makes");
        assert!(sticker.len() <= LIMIT);
        let decoder =
            image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&sticker)).expect("webp");
        assert!(!decoder.has_animation(), "a still sticker");
        let picture = image::load_from_memory(&sticker)
            .expect("decodes")
            .to_rgba8();
        assert_eq!(picture.dimensions(), (SIDE, SIDE));
        assert!(
            picture.get_pixel(5, 256)[3] < 16,
            "the see-through half stays"
        );
        assert_eq!(crate::sticker_meta::emojis(&sticker), vec!["🎨"]);
    }

    #[test]
    fn without_transparency_the_background_turns_white() {
        let source = png(64, 64, true);
        let sticker = make(&source, StickerCrop::centered(64, 64), false, &[]).expect("makes");
        let picture = image::load_from_memory(&sticker)
            .expect("decodes")
            .to_rgba8();
        let corner = picture.get_pixel(5, 256);
        assert_eq!(corner[3], 255);
        assert!(corner[0] > 240 && corner[1] > 240 && corner[2] > 240);
        assert!(!inspect(&png(8, 8, false)).expect("reads").2);
    }

    /// A GIF of `frames` frames, `delay_ms` apart, a square moving across.
    fn gif(width: u16, height: u16, frames: u32, delay_ms: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .expect("repeats");
            for index in 0..frames {
                let picture =
                    image::RgbaImage::from_fn(u32::from(width), u32::from(height), |x, y| {
                        let lit = (x + index * 4) % 64 < 32 && y % 40 < 30;
                        image::Rgba([(index * 9 % 256) as u8, if lit { 230 } else { 30 }, 90, 255])
                    });
                encoder
                    .encode_frame(image::Frame::from_parts(
                        picture,
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(delay_ms, 1),
                    ))
                    .expect("encodes");
            }
        }
        bytes
    }

    /// An APNG of `frames` frames, `delay_ms` apart, written with the
    /// sticker importer's own APNG reader in mind.
    fn apng(side: u32, frames: u32, delay_ms: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, side, side);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_animated(frames, 0).expect("animates");
            encoder.set_frame_delay(delay_ms, 1000).expect("delays");
            let mut writer = encoder.write_header().expect("header");
            for index in 0..frames {
                let picture = image::RgbaImage::from_fn(side, side, |x, _| {
                    let alpha = if x < side / 4 { 0 } else { 255 };
                    image::Rgba([40, (index * 20 % 256) as u8, 200, alpha])
                });
                writer.write_image_data(picture.as_raw()).expect("frame");
            }
            writer.finish().expect("finishes");
        }
        bytes
    }

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("writes");
        path
    }

    /// Frame starts of an animated WebP, in milliseconds, and its length.
    fn timeline(webp: &[u8]) -> (Vec<i32>, i32) {
        let decoder = webp_animation::Decoder::new(webp).expect("animated webp");
        let frames: Vec<_> = decoder.into_iter().collect();
        let starts = std::iter::once(0)
            .chain(frames.iter().map(|frame| frame.timestamp()))
            .take(frames.len())
            .collect();
        (starts, frames.last().map_or(0, |frame| frame.timestamp()))
    }

    #[test]
    fn a_gif_opens_with_its_length_and_preview_frames() {
        let dir = tempfile::tempdir().expect("temp");
        let path = write(dir.path(), "clip.gif", &gif(320, 200, 40, 100));
        let source = open(&path).expect("opens");
        assert_eq!(source.kind, StickerSourceKind::Animated);
        assert_eq!((source.width, source.height), (320, 200));
        assert_eq!(source.duration_ms, 4_000);
        assert!(!source.sound);
        let frames = source.preview.expect("preview frames");
        let (width, height) = frames.size();
        assert!(width <= PREVIEW_SIDE && height <= PREVIEW_SIDE);
        assert!(frames.times().len() >= 30, "a short GIF keeps most frames");
        assert_eq!(frames.take_pixels().len(), frames.times().len());
        assert_eq!(frames.frame_at(150), 1);

        // A one-frame GIF is a picture.
        let still = write(dir.path(), "still.gif", &gif(64, 64, 1, 100));
        assert_eq!(open(&still).expect("opens").kind, StickerSourceKind::Still);
    }

    #[test]
    fn a_long_animation_keeps_a_bounded_preview() {
        let mut preview = PreviewBuilder::default();
        for index in 0..2_000u32 {
            preview.push(index * 40, image::RgbaImage::new(4, 4));
        }
        let frames = preview.finish();
        assert!(frames.times().len() <= PREVIEW_FRAMES);
        assert!(frames.times().len() > PREVIEW_FRAMES / 3);
        let times = frames.times();
        assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            *times.last().unwrap() > 60_000,
            "it still spans the whole source"
        );
    }

    #[test]
    fn a_trimmed_gif_becomes_an_animated_512_pixel_sticker_under_the_limit() {
        let dir = tempfile::tempdir().expect("temp");
        // 12 seconds at 10 frames a second.
        let path = write(dir.path(), "long.gif", &gif(300, 200, 120, 100));
        let clip = Clip {
            start_ms: 2_000,
            end_ms: 5_000,
        };
        let crop = StickerCrop::centered(300, 200);
        let sticker = make_animated(
            &path,
            StickerSourceKind::Animated,
            crop,
            clip,
            false,
            &["🐸".to_owned()],
        )
        .expect("makes");
        assert!(sticker.len() <= ANIMATED_LIMIT);
        let decoder =
            image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&sticker)).expect("webp");
        assert!(decoder.has_animation(), "an animated sticker");
        assert_eq!(image::ImageDecoder::dimensions(&decoder), (SIDE, SIDE));
        let (starts, length) = timeline(&sticker);
        assert_eq!(length, 3_000, "it lasts as long as the trim");
        // Ten frames a second fit under the first step's fifteen: all thirty.
        assert_eq!(starts.len(), 30);
        assert_eq!(crate::sticker_meta::emojis(&sticker), vec!["🐸"]);
    }

    #[test]
    fn a_trim_past_ten_seconds_is_cut_to_ten() {
        assert_eq!(
            Clip {
                start_ms: 1_000,
                end_ms: 30_000
            }
            .clamped(60_000),
            Clip {
                start_ms: 1_000,
                end_ms: 11_000
            }
        );
        assert_eq!(
            Clip {
                start_ms: 9_000,
                end_ms: 100
            }
            .clamped(4_000),
            Clip {
                start_ms: 3_999,
                end_ms: 4_000
            }
        );
    }

    #[test]
    fn an_apng_keeps_its_transparency_when_asked() {
        let dir = tempfile::tempdir().expect("temp");
        let path = write(dir.path(), "wave.png", &apng(96, 12, 80));
        let source = open(&path).expect("opens");
        assert_eq!(source.kind, StickerSourceKind::Animated);
        assert!(source.transparent);
        assert_eq!(source.duration_ms, 960);
        let clip = Clip {
            start_ms: 160,
            end_ms: 800,
        };
        let sticker = make_animated(
            &path,
            StickerSourceKind::Animated,
            StickerCrop::centered(96, 96),
            clip,
            true,
            &[],
        )
        .expect("makes");
        assert!(sticker.len() <= ANIMATED_LIMIT);
        let (starts, length) = timeline(&sticker);
        assert_eq!(length, 640);
        assert_eq!(starts.len(), 8, "every frame in the trim, at 80 ms apart");
        let first = webp_animation::Decoder::new(&sticker)
            .expect("decodes")
            .into_iter()
            .next()
            .expect("a frame");
        let pixel = |x: u32, y: u32| first.data()[((y * SIDE + x) * 4 + 3) as usize];
        assert!(pixel(10, 256) < 16, "the see-through quarter stays");
        assert_eq!(pixel(400, 256), 255);
    }

    #[test]
    fn a_trimmed_sound_becomes_opus_in_ogg_of_its_length() {
        let rate = crate::voice::RATE as usize;
        let tone: Vec<f32> = (0..rate * 6)
            .map(|index| (index as f32 * 330.0 * std::f32::consts::TAU / rate as f32).sin() * 0.4)
            .collect();
        let clip = Clip {
            start_ms: 1_500,
            end_ms: 4_000,
        };
        let (ogg, seconds) = encode_sound(&tone, clip).expect("encodes");
        assert!(ogg.starts_with(b"OggS"));
        assert!(ogg.windows(8).any(|window| window == b"OpusHead"));
        assert!(ogg.len() <= SOUND_LIMIT);
        assert_eq!(seconds, 3, "2.5 seconds round to 3");
        let decoded = crate::voice::decode(&ogg).expect("decodes");
        // It lasts as long as the trim, give or take the last Opus frame.
        let expected = (rate * 5 / 2) as i64;
        assert!(
            (decoded.len() as i64 - expected).abs() < 960,
            "{}",
            decoded.len()
        );
        // The fade keeps the start quiet and the middle loud.
        assert!(decoded[0].abs() < 0.1);
        let middle = &decoded[rate..rate + 960];
        assert!(middle.iter().any(|sample| sample.abs() > 0.2));
    }

    #[test]
    fn a_sound_file_reads_whole_and_trims() {
        let dir = tempfile::tempdir().expect("temp");
        let rate = crate::voice::RATE as usize;
        let tone: Vec<f32> = (0..rate * 3)
            .map(|index| (index as f32 * 220.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3)
            .collect();
        let path = write(
            dir.path(),
            "boing.ogg",
            &crate::voice::encode(&tone).expect("encodes"),
        );
        let source = SoundSource::File(path);
        let length = sound_length(&source).expect("reads");
        assert!((2_990..=3_030).contains(&length), "{length}");
        let (ogg, seconds) = make_sound(
            &source,
            Clip {
                start_ms: 0,
                end_ms: 20_000,
            },
        )
        .expect("makes");
        assert_eq!(seconds, 3, "a trim past its end keeps what there is");
        assert!(crate::voice::decode(&ogg).is_ok());
    }

    #[test]
    fn an_unreadable_video_is_named_not_a_crash() {
        let dir = tempfile::tempdir().expect("temp");
        let mut fake = vec![0, 0, 0, 24];
        fake.extend_from_slice(b"ftypisom");
        fake.resize(64, 0);
        let path = write(dir.path(), "broken.mp4", &fake);
        let error = open(&path).expect_err("refuses");
        assert!(error.contains("video"), "{error}");
    }

    #[test]
    fn a_saved_sticker_can_be_a_png_copy() {
        let source = png(64, 64, true);
        let sticker = make(&source, StickerCrop::centered(64, 64), true, &[]).expect("makes");
        let png = to_png(&sticker).expect("converts");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let picture = image::load_from_memory(&png).expect("decodes").to_rgba8();
        assert_eq!(picture.dimensions(), (SIDE, SIDE));
    }
}

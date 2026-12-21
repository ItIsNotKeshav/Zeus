//! Makes a video file one that phones play before it is sent.
//!
//! WhatsApp hands a video message to the other side as it was uploaded, and
//! phones play only what WhatsApp's own apps make: an MP4 with H.264 video
//! (8-bit 4:2:0) and AAC sound. Anything else, such as an HEVC or AV1 clip,
//! an MKV from a screen recorder, a WebM or a QuickTime file, arrives as a
//! message that only gives an error. [`ready`] sends a file that already fits
//! as it is, with its index moved to the front so it plays while it still
//! downloads, and converts the others with the system's own encoder on
//! Windows, or with `ffmpeg` where it is installed. A file neither can read
//! is left for the caller to send as a document.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The longest side of a converted video. WhatsApp's own apps send no more.
const LONGEST_SIDE: u32 = 1920;
/// The largest index read into memory. An hour of video needs a few MiB.
const MAX_INDEX: u64 = 64 << 20;

/// The bytes to send `path` with as an MP4 video message, or `None` when it
/// is not a video phones play and could not be made one. Blocks, for as long
/// as a conversion takes, until `stopped` says nobody wants it any more.
pub(crate) fn ready(path: &Path, stopped: &dyn Fn() -> bool) -> Result<Option<Vec<u8>>, String> {
    let reason = match playable(path) {
        Ok(()) => return read(path).map(Some),
        Err(reason) => reason,
    };
    log::info!("converting a video before sending it: {reason}");
    // Closed, so the converter can write it, and deleted when dropped.
    let made = tempfile::Builder::new()
        .prefix("zeus-video-")
        .suffix(".mp4")
        .tempfile()
        .map_err(|error| error.to_string())?
        .into_temp_path();
    for (name, convert) in CONVERTERS {
        if stopped() {
            return Err("the upload was stopped".to_owned());
        }
        let outcome = convert(path, &made, stopped).and_then(|()| playable(&made));
        match outcome {
            Ok(()) => return read(&made).map(Some),
            Err(error) => log::warn!("{name} could not convert the video: {error}"),
        }
    }
    if stopped() {
        return Err("the upload was stopped".to_owned());
    }
    Ok(None)
}

type Convert = fn(&Path, &Path, &dyn Fn() -> bool) -> Result<(), String>;

#[cfg(windows)]
const CONVERTERS: &[(&str, Convert)] = &[("Windows", system::convert), ("ffmpeg", ffmpeg)];
#[cfg(not(windows))]
const CONVERTERS: &[(&str, Convert)] = &[("ffmpeg", ffmpeg)];

/// The whole file, with its index in front.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    Ok(index_first(&bytes).unwrap_or(bytes))
}

/// One box of an MP4: its type, where it starts, where its content starts,
/// and where it ends.
#[derive(Clone, Copy, Debug)]
struct Span {
    kind: [u8; 4],
    start: usize,
    content: usize,
    end: usize,
}

/// A box's type, header length, and whole length, from its first bytes and
/// what is left of the file from there.
fn header(head: &[u8], left: u64) -> Option<([u8; 4], u64, u64)> {
    let kind = head.get(4..8)?.try_into().ok()?;
    let (header, size) = match u32::from_be_bytes(head.get(..4)?.try_into().ok()?) {
        0 => (8, left),
        1 => (16, u64::from_be_bytes(head.get(8..16)?.try_into().ok()?)),
        size => (8, u64::from(size)),
    };
    (size >= header && size <= left).then_some((kind, header, size))
}

/// The boxes side by side in `bytes` from `at` to `end`, up to the first
/// that is not one.
fn boxes(bytes: &[u8], mut at: usize, end: usize) -> Vec<Span> {
    let mut found = Vec::new();
    while at < end {
        let Some((kind, header, size)) = bytes
            .get(at..end)
            .and_then(|rest| header(rest, rest.len() as u64))
        else {
            break;
        };
        found.push(Span {
            kind,
            start: at,
            content: at + header as usize,
            end: at + size as usize,
        });
        at += size as usize;
    }
    found
}

fn child(bytes: &[u8], parent: Span, kind: &[u8; 4]) -> Option<Span> {
    boxes(bytes, parent.content, parent.end)
        .into_iter()
        .find(|found| found.kind == *kind)
}

/// The box at the end of `path`, a type per level.
fn descend(bytes: &[u8], parent: Span, path: &[&[u8; 4]]) -> Option<Span> {
    path.iter()
        .try_fold(parent, |parent, kind| child(bytes, parent, kind))
}

/// Whether phones play the file at `path`, or why they do not.
fn playable(path: &Path) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    let mut at = 0;
    let mut named = false;
    while at < size {
        let mut head = Vec::with_capacity(16);
        file.seek(SeekFrom::Start(at))
            .and_then(|_| (&mut file).take(16).read_to_end(&mut head))
            .map_err(|error| error.to_string())?;
        let Some((kind, header, length)) = header(&head, size - at) else {
            return Err("it is not an MP4".to_owned());
        };
        match &kind {
            b"ftyp" => {
                named = true;
                if head.get(8..12) == Some(b"qt  ") {
                    return Err("it is a QuickTime file".to_owned());
                }
            }
            b"moov" if named => {
                if length > MAX_INDEX {
                    return Err("its index is too large".to_owned());
                }
                let mut moov = Vec::new();
                file.seek(SeekFrom::Start(at + header))
                    .and_then(|_| (&mut file).take(length - header).read_to_end(&mut moov))
                    .map_err(|error| error.to_string())?;
                return tracks_play(&moov);
            }
            _ if !named => return Err("it is not an MP4".to_owned()),
            _ => {}
        }
        at += length;
    }
    Err("it has no index".to_owned())
}

/// Whether phones play the tracks the content of a `moov` box describes.
fn tracks_play(moov: &[u8]) -> Result<(), String> {
    let mut pictures = 0;
    for part in boxes(moov, 0, moov.len()) {
        match &part.kind {
            b"mvex" => return Err("it is fragmented".to_owned()),
            b"trak" => {}
            _ => continue,
        }
        let Some(media) = child(moov, part, b"mdia") else {
            continue;
        };
        let handler = child(moov, media, b"hdlr")
            .and_then(|found| moov.get(found.content + 8..found.content + 12));
        let sound = match handler {
            Some(b"vide") => false,
            Some(b"soun") => true,
            _ => continue,
        };
        // After the version and the count come the sample entries.
        let entry = descend(moov, media, &[b"minf", b"stbl", b"stsd"])
            .and_then(|found| boxes(moov, found.content + 8, found.end).first().copied())
            .ok_or("a track does not say what it holds")?;
        let codec = String::from_utf8_lossy(&entry.kind).into_owned();
        if sound {
            if entry.kind != *b"mp4a" || !is_aac(moov, entry) {
                return Err(format!("its sound is {codec}, not AAC"));
            }
        } else {
            if entry.kind != *b"avc1" {
                return Err(format!("its picture is {codec}, not H.264"));
            }
            // Baseline, Main and High: the profiles past them hold 10-bit or
            // 4:2:2 and 4:4:4 pictures, which phones do not decode.
            match profile(moov, entry) {
                Some(66 | 77 | 100) => pictures += 1,
                Some(other) => return Err(format!("its H.264 profile is {other}")),
                None => return Err("its H.264 has no configuration".to_owned()),
            }
        }
    }
    if pictures == 0 {
        return Err("it has no picture".to_owned());
    }
    Ok(())
}

/// The H.264 profile a sample entry's `avcC` names.
fn profile(moov: &[u8], entry: Span) -> Option<u8> {
    let config = boxes(moov, entry.content + 78, entry.end)
        .into_iter()
        .find(|found| found.kind == *b"avcC")?;
    moov.get(config.content + 1).copied()
}

/// Whether an `mp4a` sample entry holds AAC: MP3 and others use it too.
fn is_aac(moov: &[u8], entry: Span) -> bool {
    let object = boxes(moov, entry.content + 28, entry.end)
        .into_iter()
        .find(|found| found.kind == *b"esds")
        .and_then(|found| object_type(moov.get(found.content + 4..found.end)?));
    // MPEG-4 AAC, then the three MPEG-2 AAC profiles.
    matches!(object, Some(0x40 | 0x66..=0x68))
}

/// The object type an elementary stream descriptor names.
fn object_type(descriptor: &[u8]) -> Option<u8> {
    // A tag, then a length of up to four bytes, the last without its top bit.
    fn open(bytes: &[u8], tag: u8) -> Option<&[u8]> {
        let rest = bytes.strip_prefix(&[tag])?;
        let last = rest.iter().take(4).position(|byte| byte & 0x80 == 0)?;
        rest.get(last + 1..)
    }
    let stream = open(descriptor, 3)?;
    let flags = *stream.get(2)?;
    let mut skip = 3;
    if flags & 0x80 != 0 {
        skip += 2;
    }
    if flags & 0x40 != 0 {
        skip += 1 + usize::from(*stream.get(skip)?);
    }
    if flags & 0x20 != 0 {
        skip += 2;
    }
    open(stream.get(skip..)?, 4)?.first().copied()
}

/// The MP4 with its index (`moov`) right after its type, so a phone can start
/// playing it before the end arrives. Recorders write the index last. `None`
/// when it is in front already or cannot be moved.
fn index_first(bytes: &[u8]) -> Option<Vec<u8>> {
    let top = boxes(bytes, 0, bytes.len());
    let kind = top.first().filter(|found| found.kind == *b"ftyp")?;
    let index = *top.iter().find(|found| found.kind == *b"moov")?;
    let data = top.iter().find(|found| found.kind == *b"mdat")?;
    // A top-level `meta` can point into the file as well.
    if index.start < data.start || top.iter().any(|found| found.kind == *b"meta") {
        return None;
    }
    let mut moov = bytes[index.start..index.end].to_vec();
    let length = moov.len() as u64;
    // What stood between the type and the index moves back by its length;
    // what followed the index stays where it was.
    let moves = kind.end as u64..index.start as u64;
    let shift = |offset: u64| {
        if moves.contains(&offset) {
            offset + length
        } else {
            offset
        }
    };
    let whole = Span {
        kind: index.kind,
        start: 0,
        content: index.content - index.start,
        end: moov.len(),
    };
    for track in boxes(&moov, whole.content, whole.end) {
        if track.kind != *b"trak" {
            continue;
        }
        let Some(table) = descend(&moov, track, &[b"mdia", b"minf", b"stbl"]) else {
            continue;
        };
        for list in boxes(&moov, table.content, table.end) {
            let width = match &list.kind {
                b"stco" => 4,
                b"co64" => 8,
                _ => continue,
            };
            // After the version and the count come the offsets.
            for entry in moov
                .get_mut(list.content + 8..list.end)?
                .chunks_exact_mut(width)
            {
                if width == 4 {
                    let offset = u32::from_be_bytes((&*entry).try_into().ok()?);
                    let offset = u32::try_from(shift(u64::from(offset))).ok()?;
                    entry.copy_from_slice(&offset.to_be_bytes());
                } else {
                    let offset = shift(u64::from_be_bytes((&*entry).try_into().ok()?));
                    entry.copy_from_slice(&offset.to_be_bytes());
                }
            }
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..kind.end]);
    out.extend_from_slice(&moov);
    out.extend_from_slice(&bytes[kind.end..index.start]);
    out.extend_from_slice(&bytes[index.end..]);
    Some(out)
}

/// Converts with the `ffmpeg` on the machine, if there is one.
fn ffmpeg(from: &Path, to: &Path, stopped: &dyn Fn() -> bool) -> Result<(), String> {
    let from = std::path::absolute(from).map_err(|error| error.to_string())?;
    // Some builds leave x264 out for another H.264 encoder.
    let quality: [&[&str]; 2] = [
        &["-c:v", "libx264", "-preset", "veryfast", "-crf", "23"],
        &["-c:v", "h264", "-b:v", "4M"],
    ];
    let mut outcome = Err("it did not run".to_owned());
    for quality in quality {
        outcome = run_ffmpeg(&from, to, quality, stopped);
        if outcome.is_ok() || stopped() {
            break;
        }
    }
    outcome
}

fn run_ffmpeg(
    from: &Path,
    to: &Path,
    quality: &[&str],
    stopped: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut command = std::process::Command::new("ffmpeg");
    command
        .args(["-v", "quiet", "-nostdin", "-y", "-i"])
        .arg(from)
        .args(["-map", "0:v:0", "-map", "0:a:0?", "-vf"])
        .arg(format!(
            "scale=w='min({LONGEST_SIDE},iw)':h='min({LONGEST_SIDE},ih)'\
             :force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuv420p"
        ))
        .args(quality)
        .args(["-c:a", "aac", "-b:a", "128k", "-ac", "2"])
        .args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(to)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // Without this a console window flashes up beside Zeus.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut running = command.spawn().map_err(|error| error.to_string())?;
    loop {
        match running.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(status.to_string()),
            Ok(None) if !stopped() => std::thread::sleep(POLL),
            waited => {
                let _ = running.kill();
                let _ = running.wait();
                return Err(match waited {
                    Err(error) => error.to_string(),
                    Ok(_) => "stopped".to_owned(),
                });
            }
        }
    }
}

/// How often a conversion looks whether it is done or no longer wanted.
const POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// The size a `width` by `height` picture is converted at: its own shape
/// within [`LONGEST_SIDE`], never larger, both sides even.
#[cfg(any(windows, test))]
fn converted_size(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    let scale = f64::from(LONGEST_SIDE.min(longest)) / f64::from(longest);
    let even = |side: u32| (((f64::from(side) * scale).round() as u32) & !1).max(2);
    (even(width), even(height))
}

/// Bits a second for a converted picture: about 5 Mbit/s for 1080p at 30
/// frames a second, less for less.
#[cfg(any(windows, test))]
fn converted_bitrate(width: u32, height: u32, fps: f64) -> u32 {
    (f64::from(width) * f64::from(height) * fps * 0.08).clamp(600_000.0, 8_000_000.0) as u32
}

/// The frame rate, as a fraction, a picture said to run at `frames` over
/// `every` is converted at. Windows says 15 for a 30 frames a second MKV, so a
/// rate below film's is not believed: too high a rate only repeats frames,
/// too low a one drops half of them.
#[cfg(any(windows, test))]
fn converted_rate(frames: u32, every: u32) -> (u32, u32) {
    let rate = f64::from(frames) / f64::from(every.max(1));
    if every > 0 && (23.0..=60.0).contains(&rate) {
        (frames, every)
    } else {
        (30, 1)
    }
}

/// Windows' own transcoder: it reads what the system has decoders for, which
/// is MP4, MOV, MKV, AVI, WMV and WebM, with HEVC and AV1 through Microsoft's
/// video extensions.
#[cfg(windows)]
mod system {
    use std::path::Path;

    use windows::Media::MediaProperties::{
        AudioEncodingProperties, MediaEncodingProfile, VideoEncodingQuality,
    };
    use windows::Media::Transcoding::{MediaTranscoder, TranscodeFailureReason};
    use windows::Storage::StorageFile;
    use windows::core::HSTRING;

    pub(super) fn convert(
        from: &Path,
        to: &Path,
        stopped: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let from = std::path::absolute(from).map_err(|error| error.to_string())?;
        transcode(&from, to, stopped).map_err(|error| error.to_string())?
    }

    fn open(path: &Path) -> windows::core::Result<StorageFile> {
        StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()
    }

    fn transcode(
        from: &Path,
        to: &Path,
        stopped: &dyn Fn() -> bool,
    ) -> windows::core::Result<Result<(), String>> {
        let source = open(from)?;
        let profile = profile(&source)?;
        let transcoder = MediaTranscoder::new()?;
        transcoder.SetAlwaysReencode(true)?;
        let prepared = transcoder
            .PrepareFileTranscodeAsync(&source, &open(to)?, &profile)?
            .join()?;
        if !prepared.CanTranscode()? {
            return Ok(Err(match prepared.FailureReason()? {
                TranscodeFailureReason::CodecNotFound => {
                    "it has no decoder for the video".to_owned()
                }
                TranscodeFailureReason::InvalidProfile => "it refused the profile".to_owned(),
                _ => "it cannot read the video".to_owned(),
            }));
        }
        let work = prepared.TranscodeAsync()?;
        // `AsyncStatus::Started`, whose name only `windows-future` exports.
        while work.Status()?.0 == 0 {
            if stopped() {
                work.Cancel()?;
                // The file is free to delete once the transcoder lets go.
                let _ = work.join();
                return Ok(Err("stopped".to_owned()));
            }
            std::thread::sleep(super::POLL);
        }
        work.join()?;
        Ok(Ok(()))
    }

    /// H.264 and AAC in an MP4, in the source's own shape and frame rate.
    fn profile(source: &StorageFile) -> windows::core::Result<MediaEncodingProfile> {
        let read = MediaEncodingProfile::CreateFromFileAsync(source)?.join()?;
        let picture = read.Video()?;
        let (width, height) = super::converted_size(picture.Width()?, picture.Height()?);
        let rate = picture.FrameRate()?;
        let (frames, every) = super::converted_rate(rate.Numerator()?, rate.Denominator()?);
        let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?;
        let video = profile.Video()?;
        video.SetWidth(width)?;
        video.SetHeight(height)?;
        video.FrameRate()?.SetNumerator(frames)?;
        video.FrameRate()?.SetDenominator(every)?;
        video.SetBitrate(super::converted_bitrate(
            width,
            height,
            f64::from(frames) / f64::from(every),
        ))?;
        if read.Audio().is_err() {
            profile.SetAudio(None::<&AudioEncodingProperties>)?;
        }
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// H.264 and AAC, as WhatsApp sends a video.
    const SAMPLE: &[u8] = include_bytes!("../tests/fixtures/video/sample.mp4");

    /// The sample with the first `from` after its `after` changed to `to`.
    fn sample_with(after: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
        assert_eq!(from.len(), to.len());
        let find = |bytes: &[u8], wanted: &[u8]| {
            bytes
                .windows(wanted.len())
                .position(|window| window == wanted)
                .expect("the sample holds it")
        };
        let mut bytes = SAMPLE.to_vec();
        let start = find(&bytes, after);
        let at = start + find(&bytes[start..], from);
        bytes[at..at + to.len()].copy_from_slice(to);
        bytes
    }

    fn file(bytes: &[u8]) -> tempfile::NamedTempFile {
        let file = tempfile::Builder::new()
            .suffix(".mp4")
            .tempfile()
            .expect("a file");
        std::fs::write(file.path(), bytes).expect("written");
        file
    }

    fn refusal(bytes: &[u8]) -> String {
        playable(file(bytes).path()).expect_err("phones refuse it")
    }

    fn quicktime() -> Vec<u8> {
        let mut bytes = SAMPLE.to_vec();
        bytes[8..12].copy_from_slice(b"qt  ");
        bytes
    }

    fn order(bytes: &[u8]) -> Vec<[u8; 4]> {
        boxes(bytes, 0, bytes.len())
            .into_iter()
            .map(|found| found.kind)
            .filter(|kind| matches!(kind, b"moov" | b"mdat"))
            .collect()
    }

    #[test]
    fn a_video_phones_play_goes_as_it_is() {
        let file = file(SAMPLE);
        assert_eq!(playable(file.path()), Ok(()));
        let sent = ready(file.path(), &|| false)
            .expect("read")
            .expect("a video");
        assert_eq!(sent.len(), SAMPLE.len());
    }

    #[test]
    fn a_video_phones_refuse_says_why() {
        assert!(refusal(&sample_with(b"stsd", b"avc1", b"hvc1")).contains("not H.264"));
        assert!(refusal(&sample_with(b"stsd", b"avc1", b"av01")).contains("not H.264"));
        assert!(refusal(&sample_with(b"stsd", b"mp4a", b"Opus")).contains("not AAC"));
        assert!(refusal(&quicktime()).contains("QuickTime"));
        assert!(refusal(b"\x1a\x45\xdf\xa3 a Matroska file").contains("not an MP4"));
        assert!(refusal(b"").contains("no index"));
        assert!(refusal(&SAMPLE[..32]).contains("no index"));
        // High 4:4:4 Predictive, as some screen recorders write.
        let avcc = SAMPLE
            .windows(4)
            .position(|window| window == b"avcC")
            .expect("a configuration");
        let mut deep = SAMPLE.to_vec();
        deep[avcc + 5] = 244;
        assert!(refusal(&deep).contains("profile is 244"));
    }

    #[test]
    fn mp3_in_an_mp4_is_not_taken_for_aac() {
        let sound = |object: u8| [3, 4, 0, 1, 0, 4, 1, object];
        assert_eq!(object_type(&sound(0x40)), Some(0x40));
        assert_eq!(object_type(&sound(0x6b)), Some(0x6b));
        // Lengths of four bytes, as many recorders write them.
        let long = [
            3, 0x80, 0x80, 0x80, 25, 0, 1, 0, 4, 0x80, 0x80, 0x80, 17, 0x40,
        ];
        assert_eq!(object_type(&long), Some(0x40));
        assert_eq!(object_type(&[3, 4, 0]), None);
        assert_eq!(object_type(&[]), None);
    }

    #[test]
    fn an_index_at_the_end_moves_to_the_front_with_its_offsets() {
        // The sample both ways round: its index moved to the end by hand,
        // each chunk's offset with it, then brought back.
        let front = index_first(SAMPLE).unwrap_or_else(|| SAMPLE.to_vec());
        assert_eq!(order(&front), [*b"moov", *b"mdat"]);
        assert_eq!(index_first(&front), None, "it is in front already");
        let top = boxes(&front, 0, front.len());
        let index = *top.iter().find(|found| found.kind == *b"moov").unwrap();
        let mut moov = front[index.start..index.end].to_vec();
        for list in 0..moov.len() - 4 {
            if &moov[list..list + 4] != b"stco" {
                continue;
            }
            let count = u32::from_be_bytes(moov[list + 8..list + 12].try_into().unwrap());
            for entry in 0..count as usize {
                let at = list + 12 + entry * 4;
                let offset = u32::from_be_bytes(moov[at..at + 4].try_into().unwrap());
                let offset = offset - (index.end - index.start) as u32;
                moov[at..at + 4].copy_from_slice(&offset.to_be_bytes());
            }
        }
        let mut last = front[..index.start].to_vec();
        last.extend_from_slice(&front[index.end..]);
        last.extend_from_slice(&moov);
        assert_eq!(order(&last), [*b"mdat", *b"moov"]);

        let moved = index_first(&last).expect("the index moves");
        assert_eq!(order(&moved), [*b"moov", *b"mdat"]);
        let picture = |bytes: &[u8]| {
            crate::animation::poster(bytes)
                .and_then(|poster| poster.picture)
                .expect("it decodes")
                .into_raw()
        };
        assert_eq!(picture(&moved), picture(SAMPLE));
    }

    #[test]
    fn a_video_phones_refuse_is_converted() {
        let ffmpeg = std::process::Command::new("ffmpeg")
            .arg("-version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok();
        // Windows converts it itself; elsewhere only ffmpeg does.
        if !cfg!(windows) && !ffmpeg {
            return;
        }
        let source = file(&quicktime());
        let sent = ready(source.path(), &|| false)
            .expect("converted")
            .expect("a video");
        assert_eq!(playable(file(&sent).path()), Ok(()));
        assert_eq!(order(&sent), [*b"moov", *b"mdat"]);
        let before = crate::animation::poster(SAMPLE).expect("a poster");
        let after = crate::animation::poster(&sent).expect("a poster");
        assert_eq!(
            (after.width, after.height, after.seconds),
            (before.width, before.height, before.seconds)
        );
        assert!(after.picture.is_some());
    }

    #[test]
    fn what_is_no_video_is_left_for_a_document() {
        // TypeScript shares its ending with MPEG transport streams.
        let code = file(b"export const answer = 42;\n");
        assert_eq!(ready(code.path(), &|| false), Ok(None));
    }

    #[test]
    fn a_stopped_upload_does_not_convert() {
        assert!(ready(file(&quicktime()).path(), &|| true).is_err());
    }

    #[test]
    fn a_converted_picture_keeps_its_shape_within_the_limit() {
        assert_eq!(converted_size(1280, 720), (1280, 720));
        assert_eq!(converted_size(3840, 2160), (1920, 1080));
        assert_eq!(converted_size(2160, 3840), (1080, 1920));
        assert_eq!(converted_size(641, 361), (640, 360));
        assert_eq!(converted_size(1, 1), (2, 2));
        assert_eq!(converted_rate(30_000, 1001), (30_000, 1001));
        assert_eq!(converted_rate(60, 1), (60, 1));
        assert_eq!(converted_rate(15, 1), (30, 1));
        assert_eq!(converted_rate(1000, 1), (30, 1));
        assert_eq!(converted_rate(30, 0), (30, 1));
        assert!(converted_bitrate(1920, 1080, 30.0) > converted_bitrate(1280, 720, 30.0));
        assert_eq!(converted_bitrate(3840, 2160, 60.0), 8_000_000);
        assert_eq!(converted_bitrate(64, 64, 30.0), 600_000);
    }
}

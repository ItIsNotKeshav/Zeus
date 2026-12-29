//! The system picker and the video source it authorizes.

use std::sync::{Mutex, mpsc};

use scrcap::{CaptureConfig, CaptureDescriptor as _, Target, VideoConfig};

use super::*;

const FRAME_WAIT: Duration = Duration::from_millis(100);
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(5);

// On macOS the native picker is a process-wide singleton. A picker from a call
// that ended can still be open until the user dismisses it.
static PICKER: Mutex<()> = Mutex::new(());

pub(super) struct ScreenCapture {
    pub(super) id: u64,
    running: Arc<AtomicBool>,
    pub(super) keyframe: Arc<AtomicBool>,
    // Capture may verify the selected source before call signaling finishes.
    // The encoder only sends once the call hands it the line.
    start: Option<mpsc::Sender<(u64, Option<u64>)>>,
}

impl ScreenCapture {
    pub(super) fn pick(parent: isize, pipe: &VideoPipeline) -> Result<Self> {
        let id = next_generation();
        let running = Arc::new(AtomicBool::new(true));
        let keyframe = Arc::new(AtomicBool::new(true));
        let (start, wait) = mpsc::channel();
        let alive = CaptureAlive(Arc::clone(&running));
        let forced = Arc::clone(&keyframe);
        let ticks = pipe.ticks.clone();
        let line = pipe.line.clone();
        let rate = Arc::clone(&pipe.rate_share);
        let diag = Arc::clone(&pipe.diag);
        std::thread::Builder::new()
            .name("zeus-screen-share".to_owned())
            .spawn(move || {
                let result = (|| {
                    let mut source = ScreenSource::pick(parent, &alive.0)?;
                    let first = source.first.as_ref().expect("picker delivered a frame");
                    let plan = SendPlan::new(
                        (first.size.0 as usize, first.size.1 as usize),
                        f64::from(VIDEO_FPS),
                        rate.load(),
                    );
                    let encoder = CameraEncoder::new(&plan)
                        .map_err(|_| Some("The screen sharing encoder could not start"))?;
                    if !alive.0.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    if ticks.send_blocking(VideoTick::ScreenReady(id)).is_err() {
                        return Ok(());
                    }
                    if let Ok((source_id, carried_us)) = wait.recv() {
                        let controls = CaptureControls {
                            stopping: &alive.0,
                            keyframe: &forced,
                            rate: &rate,
                            diag: &diag,
                            line: &line,
                            id: source_id,
                            carried_us,
                        };
                        capture_frames(
                            &mut CaptureSource::Screen(&mut source),
                            controls,
                            &ticks,
                            plan,
                            encoder,
                        );
                    }
                    Ok(())
                })();
                if alive.0.load(Ordering::Relaxed) {
                    let _ = ticks.send_blocking(VideoTick::ScreenClosed {
                        id,
                        error: result.err().flatten(),
                    });
                }
            })
            .context("The screen capture thread could not start")?;
        Ok(Self {
            id,
            running,
            keyframe,
            start: Some(start),
        })
    }

    pub(super) fn sharing(&self) -> bool {
        self.start.is_none()
    }

    pub(super) fn start(&mut self, line: &FrameLine) -> Result<()> {
        let start = self
            .start
            .take()
            .context("Screen sharing is already active")?;
        start
            .send(line.next_source())
            .map_err(|_| anyhow!("The selected screen or window stopped sharing"))
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

pub(super) struct ScreenSource {
    capture: scrcap::CaptureDesc,
    first: Option<scrcap::VideoFrame>,
}

impl ScreenSource {
    fn pick(_parent: isize, running: &AtomicBool) -> Result<Self, Option<&'static str>> {
        let picker = PICKER
            .try_lock()
            .map_err(|_| Some("Close the previous screen sharing picker first"))?;
        #[cfg(target_os = "windows")]
        let target = Target::Pick(_parent);
        #[cfg(not(target_os = "windows"))]
        let target = Target::Pick;
        let capture = CaptureConfig {
            video: VideoConfig {
                channel_capacity: 1,
                hide: Vec::new(),
                target,
                fps: Some(VIDEO_FPS),
            },
            audio: None,
        }
        .create()
        .map_err(|error| match error {
            scrcap::error::CaptureError::Cancelled => None,
            scrcap::error::CaptureError::PermissionDenied => {
                Some("Screen capture permission was denied")
            }
            scrcap::error::CaptureError::Unsupported(_) => {
                Some("Screen sharing is unavailable on this system")
            }
            _ => Some("Could not open the screen or window for sharing"),
        })?;
        drop(picker);

        let deadline = Instant::now() + FIRST_FRAME_WAIT;
        while running.load(Ordering::Relaxed) && Instant::now() < deadline {
            match capture.video().recv_timeout(FRAME_WAIT) {
                Ok(first) if packed_bgr(&first).is_some() => {
                    return Ok(Self {
                        capture,
                        first: Some(first),
                    });
                }
                Ok(_) => {}
                Err(error) if error.is_timeout() => {}
                Err(_) => break,
            }
        }
        Err(Some(
            "The selected screen or window did not deliver a picture",
        ))
    }

    pub(super) fn read(
        &mut self,
        output: Option<(&mut [u8], (usize, usize))>,
    ) -> crate::camera::Read {
        // If signaling took time, prefer the frame now waiting in the capture
        // queue to the one sampled as the picker closed.
        let first = self.first.take();
        let frame = match self.capture.video().try_recv().ok().or(first) {
            Some(frame) => frame,
            None => match self.capture.video().recv_timeout(FRAME_WAIT) {
                Ok(frame) => frame,
                Err(error) if error.is_timeout() => return crate::camera::Read::Idle,
                Err(_) => return crate::camera::Read::Ended,
            },
        };
        let acquired = Instant::now();
        if let Some((bytes, size)) = output {
            let Some(input) = packed_bgr(&frame) else {
                return crate::camera::Read::Idle;
            };
            scale_to_i420(
                input,
                (frame.size.0 as usize, frame.size.1 as usize),
                bytes,
                size,
            );
        }
        crate::camera::Read::Frame(acquired)
    }
}

fn packed_bgr(frame: &scrcap::VideoFrame) -> Option<&[[u8; 4]]> {
    let (width, height) = (frame.size.0 as usize, frame.size.1 as usize);
    let (pixels, remainder) = frame.as_ref().as_chunks::<4>();
    (width >= 2
        && height >= 2
        && width.checked_mul(height) == Some(pixels.len())
        && remainder.is_empty()
        && matches!(frame.pix_fmt, scrcap::PixFmt::Bgra | scrcap::PixFmt::Bgr0))
    .then_some(pixels)
}

/// Samples the packed source directly into the encoder-sized planes. Keep the
/// canvas stable through a window resize and pad changes in aspect with black.
fn scale_to_i420(
    input: &[[u8; 4]],
    (width, height): (usize, usize),
    output: &mut [u8],
    (out_width, out_height): (usize, usize),
) {
    let scale = (out_width as f64 / width as f64).min(out_height as f64 / height as f64);
    let even = |length: usize| (((length as f64 * scale).round() as usize) & !1).max(2);
    let fitted_width = even(width).min(out_width);
    let fitted_height = even(height).min(out_height);
    let left = ((out_width - fitted_width) / 2) & !1;
    let top = ((out_height - fitted_height) / 2) & !1;
    let (y, chroma) = output.split_at_mut(out_width * out_height);
    let (u, v) = chroma.split_at_mut(out_width * out_height / 4);
    if fitted_width != out_width || fitted_height != out_height {
        y.fill(16);
        u.fill(128);
        v.fill(128);
    }
    let sample = |pos, source, fitted| (pos * source + source / 2) / fitted;
    let columns: Vec<_> = (0..fitted_width)
        .map(|x| sample(x, width, fitted_width))
        .collect();
    for row in (0..fitted_height).step_by(2) {
        let upper = sample(row, height, fitted_height) * width;
        let lower = sample(row + 1, height, fitted_height) * width;
        let out_upper = (row + top) * out_width + left;
        let out_lower = out_upper + out_width;
        let chroma_start = ((row + top) / 2) * (out_width / 2) + left / 2;
        for (pair, &[x, next]) in columns.as_chunks::<2>().0.iter().enumerate() {
            let rgb = [
                input[upper + x],
                input[upper + next],
                input[lower + x],
                input[lower + next],
            ];
            let mut sum_r = 0;
            let mut sum_g = 0;
            let mut sum_b = 0;
            let column = pair * 2;
            for (index, [b, g, r, _]) in rgb.into_iter().enumerate() {
                let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                let offset = if index < 2 { out_upper } else { out_lower };
                y[offset + column + index % 2] =
                    (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
                sum_r += r;
                sum_g += g;
                sum_b += b;
            }
            u[chroma_start + pair] =
                (((-38 * sum_r - 74 * sum_g + 112 * sum_b + 512) >> 10) + 128) as u8;
            v[chroma_start + pair] =
                (((112 * sum_r - 94 * sum_g - 18 * sum_b + 512) >> 10) + 128) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_resize_keeps_the_picture_in_a_black_canvas() {
        let mut output = [0; 48];
        scale_to_i420(&[[0, 0, 255, 0]; 8], (2, 4), &mut output, (8, 4));
        assert_eq!(&output[..8], &[16, 16, 81, 81, 16, 16, 16, 16]);
        assert_eq!(&output[32..36], &[128, 90, 128, 128]);
        assert_eq!(&output[40..44], &[128, 240, 128, 128]);
    }
}

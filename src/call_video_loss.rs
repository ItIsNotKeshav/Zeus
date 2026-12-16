//! Tells a peer's H.264 picture that lost a reference from one that is whole.
//!
//! openh264 decodes a picture whose reference never arrived without complaint: it predicts from
//! whatever it holds, and the call shows smeared blocks until the peer's next keyframe, which an
//! iPhone sends only every several seconds unasked. Nothing else on the way says a picture went
//! missing (the engine reassembles what arrived, and `VideoFrame` carries no sequence number), so
//! the slice headers are read here: a reference picture's `frame_num` counts up by one (H.264
//! 7.4.3), so a jump past the next number is a lost reference, and a picture whose first slice does
//! not start at macroblock 0 lost its first slice.

use std::time::{Duration, Instant};

use crate::call_diag::nal_units;

/// The longest the last good picture is held while a keyframe is awaited. A peer that does not
/// answer would otherwise leave the picture still until its own next keyframe, seconds away, which
/// is worse than the blocks: past this the live picture shows again, damaged as it is.
pub const FREEZE_LIMIT: Duration = Duration::from_millis(1000);
/// How often a damaged picture asks for a keyframe again until one comes.
const ASK_AGAIN: Duration = Duration::from_millis(1000);

/// How a keyframe is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    /// A picture just lost its reference: ask at once.
    Now,
    /// The last ask went unanswered: ask again, at the engine's usual pace.
    Again,
}

/// How one peer's picture recovers from a lost reference: held still first, then shown damaged
/// once the hold has lasted [`FREEZE_LIMIT`], asking for a keyframe until one arrives.
#[derive(Debug, Default)]
pub struct Recovery {
    /// When the last good picture began to be held.
    frozen_since: Option<Instant>,
    /// The hold ran out with no keyframe: the live picture shows, damaged.
    damaged: bool,
    /// When a keyframe was last asked for.
    asked: Option<Instant>,
}

impl Recovery {
    /// One decoded picture: whether to show it, and whether to ask for a keyframe now.
    pub fn frame(&mut self, idr: bool, intact: bool, now: Instant) -> (bool, Option<Urgency>) {
        if idr && intact {
            *self = Self::default();
            return (true, None);
        }
        if !intact && self.frozen_since.is_none() && !self.damaged {
            self.frozen_since = Some(now);
            self.asked = Some(now);
            return (false, Some(Urgency::Now));
        }
        if let Some(since) = self.frozen_since {
            if now.duration_since(since) < FREEZE_LIMIT {
                return (false, None);
            }
            self.frozen_since = None;
            self.damaged = true;
        }
        if !self.damaged {
            return (true, None);
        }
        if self
            .asked
            .is_some_and(|at| now.duration_since(at) < ASK_AGAIN)
        {
            return (true, None);
        }
        self.asked = Some(now);
        (true, Some(Urgency::Again))
    }
}

/// Watches one peer's stream for pictures that cannot decode cleanly.
#[derive(Debug, Default)]
pub struct LossWatch {
    /// `log2_max_frame_num` from the stream's sequence parameter set, once one has been read.
    /// `None` while unknown, or when the set is laid out in a way this reader does not follow:
    /// then nothing is judged, rather than guessed.
    log2_max_frame_num: Option<u32>,
    /// The `frame_num` of the last reference picture.
    last_reference: Option<u32>,
}

impl LossWatch {
    /// Whether the access unit `au` follows on cleanly from the pictures before it. Reading it
    /// also moves the watch on, so each unit is given once, in order.
    pub fn intact(&mut self, au: &[u8]) -> bool {
        let mut intact = true;
        let mut first_slice = true;
        for unit in nal_units(au) {
            let Some(&header) = unit.first() else {
                continue;
            };
            match header & 0x1f {
                7 => {
                    self.log2_max_frame_num = sps_log2_max_frame_num(unit);
                    self.last_reference = None;
                }
                kind @ (1 | 5) if first_slice => {
                    first_slice = false;
                    let Some(log2) = self.log2_max_frame_num else {
                        continue;
                    };
                    let Some((first_mb, frame_num)) = slice_start(unit, log2) else {
                        continue;
                    };
                    if first_mb != 0 {
                        intact = false;
                    }
                    let reference = header & 0x60 != 0;
                    if kind == 1
                        && let Some(last) = self.last_reference
                    {
                        let next = (last + 1) & ((1 << log2) - 1);
                        if frame_num != last && frame_num != next {
                            intact = false;
                        }
                    }
                    // An IDR starts the count again; any reference picture, even one after a
                    // gap, is what the next one counts from.
                    if reference || kind == 5 {
                        self.last_reference = Some(frame_num);
                    }
                }
                _ => {}
            }
        }
        intact
    }
}

/// `log2_max_frame_num` of a sequence parameter set NAL (H.264 7.3.2.1.1), or `None` when the set
/// carries scaling matrices, which this reader does not walk.
fn sps_log2_max_frame_num(sps: &[u8]) -> Option<u32> {
    let rbsp = unescape(sps.get(1..)?);
    let mut bits = Bits::new(&rbsp);
    let profile = bits.read(8)?;
    bits.read(16)?; // constraint flags and level
    bits.ue()?; // seq_parameter_set_id
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        if bits.ue()? == 3 {
            bits.read(1)?; // separate_colour_plane_flag
        }
        bits.ue()?; // bit_depth_luma_minus8
        bits.ue()?; // bit_depth_chroma_minus8
        bits.read(1)?; // qpprime_y_zero_transform_bypass_flag
        if bits.read(1)? == 1 {
            return None;
        }
    }
    let minus4 = bits.ue()?;
    (minus4 <= 12).then_some(minus4 + 4)
}

/// `first_mb_in_slice` and `frame_num` of a slice NAL (H.264 7.3.3).
fn slice_start(slice: &[u8], log2_max_frame_num: u32) -> Option<(u32, u32)> {
    let rbsp = unescape(slice.get(1..)?);
    let mut bits = Bits::new(&rbsp);
    let first_mb = bits.ue()?;
    bits.ue()?; // slice_type
    bits.ue()?; // pic_parameter_set_id
    let frame_num = bits.read(log2_max_frame_num)?;
    Some((first_mb, frame_num))
}

/// The start of a NAL's payload with its emulation-prevention bytes taken out. The headers read
/// here sit in the first few bytes, so no more than that is copied.
fn unescape(payload: &[u8]) -> Vec<u8> {
    const HEAD: usize = 64;
    let mut out = Vec::with_capacity(HEAD.min(payload.len()));
    let mut zeros = 0;
    for &byte in payload.iter().take(HEAD) {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// Reads bits most significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    fn read(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |value, _| Some((value << 1) | self.bit()?))
    }

    /// An unsigned Exp-Golomb number.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1 << zeros) - 1 + self.read(zeros)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes bits most significant first, for building headers.
    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl Writer {
        fn put(&mut self, value: u32, count: u32) {
            for shift in (0..count).rev() {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let bit = ((value >> shift) & 1) as u8;
                let last = self.bytes.len() - 1;
                self.bytes[last] |= bit << (7 - self.bits % 8);
                self.bits += 1;
            }
        }

        fn ue(&mut self, value: u32) {
            let coded = value + 1;
            let length = 32 - coded.leading_zeros();
            self.put(0, length - 1);
            self.put(coded, length);
        }

        /// Ends with a stop bit and padding, so trailing zeros never read as a number.
        fn finish(mut self) -> Vec<u8> {
            self.put(1, 1);
            self.bytes
        }
    }

    /// A Main profile SPS with `log2_max_frame_num` of 4 + `minus4`.
    fn sps(minus4: u32) -> Vec<u8> {
        let mut bits = Writer::default();
        bits.put(77, 8);
        bits.put(0x40, 8);
        bits.put(31, 8);
        bits.ue(0);
        bits.ue(minus4);
        let mut nal = vec![0x67];
        nal.extend(bits.finish());
        nal
    }

    fn slice(idr: bool, reference: bool, first_mb: u32, frame_num: u32, log2: u32) -> Vec<u8> {
        let mut bits = Writer::default();
        bits.ue(first_mb);
        bits.ue(if idr { 7 } else { 5 });
        bits.ue(0);
        bits.put(frame_num, log2);
        let header = match (idr, reference) {
            (true, _) => 0x65,
            (false, true) => 0x41,
            (false, false) => 0x01,
        };
        let mut nal = vec![header];
        nal.extend(bits.finish());
        nal
    }

    fn au(units: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for unit in units {
            out.extend([0, 0, 0, 1]);
            out.extend(unit);
        }
        out
    }

    #[test]
    fn the_parameter_set_gives_the_frame_number_width() {
        assert_eq!(sps_log2_max_frame_num(&sps(0)), Some(4));
        assert_eq!(sps_log2_max_frame_num(&sps(4)), Some(8));
    }

    #[test]
    fn a_stream_that_counts_up_is_intact() {
        let mut watch = LossWatch::default();
        assert!(watch.intact(&au(&[sps(0), slice(true, true, 0, 0, 4)])));
        for frame_num in 1..40 {
            assert!(watch.intact(&au(&[slice(false, true, 0, frame_num % 16, 4)])));
        }
    }

    #[test]
    fn a_missing_reference_picture_is_caught() {
        let mut watch = LossWatch::default();
        assert!(watch.intact(&au(&[sps(0), slice(true, true, 0, 0, 4)])));
        assert!(watch.intact(&au(&[slice(false, true, 0, 1, 4)])));
        assert!(!watch.intact(&au(&[slice(false, true, 0, 3, 4)])));
        // The count goes on from the picture that arrived.
        assert!(watch.intact(&au(&[slice(false, true, 0, 4, 4)])));
    }

    #[test]
    fn a_missing_picture_nothing_refers_to_is_no_loss() {
        let mut watch = LossWatch::default();
        assert!(watch.intact(&au(&[sps(0), slice(true, true, 0, 0, 4)])));
        // A non-reference picture after reference 0 is numbered 1 and leaves the count at 0, so
        // losing it leaves the next reference picture, also 1, in order.
        assert!(watch.intact(&au(&[slice(false, true, 0, 1, 4)])));
        assert!(watch.intact(&au(&[slice(false, false, 0, 2, 4)])));
        assert!(watch.intact(&au(&[slice(false, true, 0, 2, 4)])));
    }

    #[test]
    fn a_picture_missing_its_first_slice_is_caught() {
        let mut watch = LossWatch::default();
        assert!(watch.intact(&au(&[sps(0), slice(true, true, 0, 0, 4)])));
        assert!(!watch.intact(&au(&[slice(false, true, 40, 1, 4)])));
    }

    #[test]
    fn nothing_is_judged_before_a_parameter_set() {
        let mut watch = LossWatch::default();
        assert!(watch.intact(&au(&[slice(false, true, 0, 5, 4)])));
        assert!(watch.intact(&au(&[slice(false, true, 0, 9, 4)])));
    }

    #[test]
    fn a_lost_reference_holds_the_picture_until_a_keyframe() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        assert_eq!(recovery.frame(false, true, start), (true, None));
        assert_eq!(
            recovery.frame(false, false, start),
            (false, Some(Urgency::Now))
        );
        let later = start + Duration::from_millis(300);
        assert_eq!(recovery.frame(false, true, later), (false, None));
        assert_eq!(recovery.frame(false, false, later), (false, None));
        let keyframe = start + Duration::from_millis(400);
        assert_eq!(recovery.frame(true, true, keyframe), (true, None));
        assert_eq!(recovery.frame(false, true, keyframe), (true, None));
    }

    #[test]
    fn an_unanswered_hold_shows_the_live_picture_and_keeps_asking() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        assert_eq!(
            recovery.frame(false, false, start),
            (false, Some(Urgency::Now))
        );
        let limit = start + FREEZE_LIMIT;
        // The hold runs out, and its first ask is a second old, so the next goes with it.
        assert_eq!(
            recovery.frame(false, true, limit),
            (true, Some(Urgency::Again))
        );
        let soon = limit + Duration::from_millis(500);
        assert_eq!(recovery.frame(false, true, soon), (true, None));
        // Further losses while damaged do not freeze it again.
        assert_eq!(recovery.frame(false, false, soon), (true, None));
        let next = limit + ASK_AGAIN;
        assert_eq!(
            recovery.frame(false, true, next),
            (true, Some(Urgency::Again))
        );
        assert_eq!(recovery.frame(true, true, next), (true, None));
        // Clean again: the next loss holds once more.
        assert_eq!(
            recovery.frame(false, false, next),
            (false, Some(Urgency::Now))
        );
    }

    #[test]
    fn emulation_prevention_bytes_are_taken_out() {
        assert_eq!(
            unescape(&[1, 0, 0, 3, 1, 0, 0, 3, 0]),
            vec![1, 0, 0, 1, 0, 0, 0]
        );
    }
}

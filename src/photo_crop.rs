//! Cropping a picture before it becomes our profile photo or a group's
//! photo, as WhatsApp does: a square that the person moves and zooms over
//! the picture, shown through a circle, and saved at 640 pixels square.
//!
//! The worker reads a picked picture's size and answers with
//! `Event::CropPhoto`; the window keeps a [`PhotoCrop`] while the cropper is
//! open and sends the kept square back as `Command::SetCroppedPhoto`, which
//! the worker cuts out of the file, scales and encodes with [`cropped`].

use std::path::PathBuf;

use crate::model::{ChatId, PictureCrop};

/// The side of the square WhatsApp keeps profile and group photos at.
pub const OUTPUT_SIDE: u32 = 640;
/// The shortest side a picture may have. Anything smaller would be blown up
/// more than three times over and look like a smudge.
pub const LEAST_SIDE: u32 = 192;
/// The smallest square the zoom closes in on, in the picture's own pixels.
pub const LEAST_CROP: f32 = 160.0;
/// The furthest the zoom goes in, as a multiple of the whole short side.
pub const MOST_ZOOM: f32 = 5.0;

/// Whose photo a cropped picture becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhotoFor {
    /// Our own profile photo.
    Profile,
    /// An existing group's photo.
    Group(ChatId),
    /// The photo of a group being made in the New chat dialog.
    NewGroup,
}

/// A picture being cropped: the square's place and zoom, in the picture's
/// own pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoCrop {
    pub target: PhotoFor,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// 1 shows the whole short side; more closes in.
    pub zoom: f32,
    /// The square's centre.
    pub centre: [f32; 2],
}

impl PhotoCrop {
    /// Opens on the largest centred square, as the picture was cropped
    /// before there was a choice.
    pub fn new(target: PhotoFor, path: PathBuf, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        Self {
            target,
            path,
            width,
            height,
            zoom: 1.0,
            centre: [width as f32 / 2.0, height as f32 / 2.0],
        }
    }

    fn short_side(&self) -> f32 {
        self.width.min(self.height) as f32
    }

    /// How far this picture's zoom may go in: never past [`MOST_ZOOM`], nor
    /// to a square smaller than [`LEAST_CROP`] pixels.
    pub fn most_zoom(&self) -> f32 {
        (self.short_side() / LEAST_CROP).clamp(1.0, MOST_ZOOM)
    }

    /// The square's side, in the picture's pixels.
    pub fn side(&self) -> f32 {
        self.short_side() / self.zoom
    }

    /// Zooms to `zoom`, about the square's centre, kept on the picture.
    pub fn set_zoom(&mut self, zoom: f32) {
        let most = self.most_zoom();
        self.zoom = if zoom.is_finite() {
            zoom.clamp(1.0, most)
        } else {
            1.0
        };
        self.keep_inside();
    }

    /// Moves the square by `by` of the picture's pixels, as far as the
    /// picture's edges let it.
    pub fn pan(&mut self, by: [f32; 2]) {
        if by.iter().all(|step| step.is_finite()) {
            self.centre = [self.centre[0] + by[0], self.centre[1] + by[1]];
        }
        self.keep_inside();
    }

    fn keep_inside(&mut self) {
        let half = self.side() / 2.0;
        let fit = |at: f32, length: u32| {
            let length = length as f32;
            if half * 2.0 >= length {
                length / 2.0
            } else {
                at.clamp(half, length - half)
            }
        };
        self.centre = [
            fit(self.centre[0], self.width),
            fit(self.centre[1], self.height),
        ];
    }

    /// The square to keep, in whole pixels, always inside the picture.
    pub fn crop(&self) -> PictureCrop {
        let short = self.width.min(self.height);
        let side = (self.side().round() as u32).clamp(1, short);
        let corner = |centre: f32, length: u32| {
            ((centre - side as f32 / 2.0).round().max(0.0) as u32).min(length - side)
        };
        PictureCrop {
            x: corner(self.centre[0], self.width),
            y: corner(self.centre[1], self.height),
            width: side,
            height: side,
        }
    }

    /// Whether the kept square has fewer pixels than the saved photo, so it
    /// is blown up and may look soft.
    pub fn soft(&self) -> bool {
        self.crop().width < OUTPUT_SIDE
    }
}

/// Whether a picture is big enough to be a profile or group photo.
pub fn check_size(width: u32, height: u32) -> Result<(), String> {
    if width.min(height) < LEAST_SIDE {
        Err(format!(
            "this picture is {width}×{height} pixels; pick one at least \
             {LEAST_SIDE}×{LEAST_SIDE}"
        ))
    } else {
        Ok(())
    }
}

/// Cuts `crop` out of `image` and scales it to the saved photo's size.
pub fn cropped(image: &image::DynamicImage, crop: PictureCrop) -> image::DynamicImage {
    let crop = crop.clamped(image.width(), image.height());
    let side = crop.width.min(crop.height);
    image.crop_imm(crop.x, crop.y, side, side).resize_exact(
        OUTPUT_SIDE,
        OUTPUT_SIDE,
        image::imageops::FilterType::Lanczos3,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crop(width: u32, height: u32) -> PhotoCrop {
        PhotoCrop::new(PhotoFor::Profile, "picture.png".into(), width, height)
    }

    #[test]
    fn opens_on_the_largest_centred_square() {
        let wide = crop(1600, 1000);
        assert_eq!(
            wide.crop(),
            PictureCrop {
                x: 300,
                y: 0,
                width: 1000,
                height: 1000
            }
        );
        let tall = crop(900, 1200);
        assert_eq!((tall.crop().x, tall.crop().y), (0, 150));
        assert_eq!(tall.crop().width, 900);
    }

    #[test]
    fn panning_stops_at_the_picture_edges() {
        let mut wide = crop(1600, 1000);
        wide.pan([-10_000.0, 500.0]);
        assert_eq!((wide.crop().x, wide.crop().y), (0, 0));
        wide.pan([10_000.0, -500.0]);
        assert_eq!((wide.crop().x, wide.crop().y), (600, 0));
        wide.pan([f32::NAN, 3.0]);
        assert_eq!(wide.crop().x, 600, "a broken step is ignored");
    }

    #[test]
    fn zooming_closes_in_about_the_centre_and_stays_in_bounds() {
        let mut picture = crop(2000, 1000);
        picture.set_zoom(2.0);
        assert_eq!(
            picture.crop(),
            PictureCrop {
                x: 750,
                y: 250,
                width: 500,
                height: 500
            }
        );
        // In a corner, zooming out pushes the square back onto the picture.
        picture.pan([-10_000.0, -10_000.0]);
        picture.set_zoom(1.0);
        assert_eq!(
            picture.crop(),
            PictureCrop {
                x: 0,
                y: 0,
                width: 1000,
                height: 1000
            }
        );
        picture.set_zoom(0.2);
        assert_eq!(picture.zoom, 1.0, "never zooms out past the short side");
        picture.set_zoom(f32::INFINITY);
        assert_eq!(picture.zoom, 1.0);
        picture.set_zoom(100.0);
        assert_eq!(picture.zoom, MOST_ZOOM);
        assert_eq!(picture.crop().width, 200);
    }

    #[test]
    fn small_pictures_zoom_less_and_say_they_are_soft() {
        let mut small = crop(300, 200);
        small.set_zoom(5.0);
        assert!((small.zoom - 1.25).abs() < 1e-4);
        assert_eq!(small.crop().width, 160);
        assert!(small.soft());
        assert!(!crop(1280, 960).soft());
    }

    #[test]
    fn pictures_under_the_least_side_are_refused() {
        assert!(check_size(191, 4000).is_err());
        assert!(check_size(192, 192).is_ok());
    }

    #[test]
    fn the_kept_square_is_saved_at_640_pixels() {
        let wide = image::RgbImage::from_fn(1600, 1000, |x, _| {
            // The left third is green; everything else is red.
            if x < 500 {
                image::Rgb([0, 200, 0])
            } else {
                image::Rgb([200, 0, 0])
            }
        });
        let mut picture = crop(1600, 1000);
        picture.set_zoom(2.0);
        picture.pan([-10_000.0, 0.0]);
        let out = cropped(&image::DynamicImage::ImageRgb8(wide), picture.crop()).to_rgb8();
        assert_eq!(out.dimensions(), (640, 640));
        for x in [2, 320, 637] {
            let pixel = out.get_pixel(x, 320);
            assert!(pixel[1] > 150 && pixel[0] < 60, "only the left is kept");
        }
        // A small picture is blown up to the same size.
        let small = image::DynamicImage::ImageRgb8(image::RgbImage::new(300, 200));
        let out = cropped(&small, crop(300, 200).crop());
        assert_eq!((out.width(), out.height()), (640, 640));
    }
}

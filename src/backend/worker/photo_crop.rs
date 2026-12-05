//! Picking a picture for a profile or group photo, and making the square the
//! person cropped from it that photo.
//!
//! The pick only reads the picture's size, and `Event::CropPhoto` opens the
//! window's cropper on it. Once a square is kept, `Command::SetCroppedPhoto`
//! decodes the picture, cuts the square out at 640 pixels and sends it on as
//! the photo it was picked for: `SetProfilePicture`, `SetGroupPicture`, or a
//! staged file for a group still being made.

use super::new_group::stage_picture;
use super::*;
use crate::model::PictureCrop;

impl Worker {
    /// Asks for a picture and, if it is big enough, hands it to the window
    /// to be cropped as `target`'s photo.
    pub(super) fn pick_photo_to_crop(&self, title: &'static str, target: PhotoFor) {
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::task::spawn_blocking(move || {
            let Some(path) = rfd::FileDialog::new()
                .set_title(title)
                .add_filter("Images", &["jpg", "jpeg", "png", "webp", "gif"])
                .pick_file()
            else {
                return;
            };
            let _ = events.send(photo_to_crop(target, path));
            waker.wake();
        });
    }

    /// Cuts `crop` out of the picture at `path` and makes it `target`'s
    /// photo.
    pub(super) fn set_cropped_photo(&mut self, target: PhotoFor, path: PathBuf, crop: PictureCrop) {
        if let PhotoFor::Group(chat) = &target
            && !self.may_edit_group(chat)
        {
            return;
        }
        let commands = self.commands.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        let staging = self.dirs.media_cache_dir();
        tokio::task::spawn_blocking(move || {
            let jpeg = cropped_photo_jpeg(&path, crop);
            match (target, jpeg) {
                (PhotoFor::Profile, Ok(jpeg)) => {
                    let _ = commands.send(Command::SetProfilePicture(jpeg));
                }
                (PhotoFor::Group(chat), Ok(jpeg)) => {
                    let _ = commands.send(Command::SetGroupPicture {
                        chat,
                        jpeg: Some(jpeg),
                    });
                }
                (PhotoFor::NewGroup, jpeg) => {
                    let staged = jpeg.and_then(|jpeg| stage_picture(&staging, &jpeg));
                    if staged.is_err() {
                        log::warn!("could not use a picture for a new group");
                    }
                    let _ = events.send(Event::NewGroupPicture(staged));
                }
                (_, Err(error)) => {
                    let _ =
                        events.send(Event::Error(format!("Could not use this picture: {error}")));
                }
            }
            waker.wake();
        });
    }
}

/// What a picked picture leads to: the cropper, or why it cannot be used.
fn photo_to_crop(target: PhotoFor, path: PathBuf) -> Event {
    let size = image::image_dimensions(&path)
        .map_err(|error| error.to_string())
        .and_then(|(width, height)| {
            crate::photo_crop::check_size(width, height).map(|()| (width, height))
        });
    match size {
        Ok((width, height)) => Event::CropPhoto {
            target,
            path,
            width,
            height,
        },
        Err(error) => Event::Error(format!("Could not use this picture: {error}")),
    }
}

/// Decodes the picture at `path` and encodes the cropped square as the JPEG
/// WhatsApp takes for a profile or group photo.
fn cropped_photo_jpeg(path: &Path, crop: PictureCrop) -> Result<Vec<u8>, String> {
    let image = image::open(path).map_err(|error| error.to_string())?;
    encode_jpeg(&crate::photo_crop::cropped(&image, crop), 85)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(dir: &Path, width: u32, height: u32) -> PathBuf {
        let path = dir.join(format!("{width}x{height}.png"));
        image::RgbImage::from_fn(width, height, |x, _| {
            // The left quarter is green, the rest red.
            if x < width / 4 {
                image::Rgb([0, 200, 0])
            } else {
                image::Rgb([200, 0, 0])
            }
        })
        .save(&path)
        .unwrap();
        path
    }

    #[test]
    fn a_picked_picture_opens_the_cropper_with_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path(), 800, 400);
        match photo_to_crop(PhotoFor::Profile, path.clone()) {
            Event::CropPhoto {
                target,
                path: picked,
                width,
                height,
            } => {
                assert_eq!(target, PhotoFor::Profile);
                assert_eq!(picked, path);
                assert_eq!((width, height), (800, 400));
            }
            other => panic!("expected the cropper, got {other:?}"),
        }
    }

    #[test]
    fn a_tiny_or_unreadable_picture_is_refused_before_cropping() {
        let dir = tempfile::tempdir().unwrap();
        let tiny = picture(dir.path(), 300, 100);
        assert!(matches!(
            photo_to_crop(PhotoFor::NewGroup, tiny),
            Event::Error(error) if error.contains("at least 192")
        ));
        let missing = dir.path().join("missing.png");
        assert!(matches!(
            photo_to_crop(PhotoFor::Profile, missing),
            Event::Error(_)
        ));
    }

    #[test]
    fn the_kept_square_is_encoded_at_640_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path(), 800, 400);
        let crop = PictureCrop {
            x: 0,
            y: 0,
            width: 200,
            height: 200,
        };
        let jpeg = cropped_photo_jpeg(&path, crop).unwrap();
        let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        assert_eq!(decoded.dimensions(), (640, 640));
        let pixel = decoded.get_pixel(320, 320);
        assert!(pixel[1] > 150 && pixel[0] < 60, "only the left is kept");
    }
}

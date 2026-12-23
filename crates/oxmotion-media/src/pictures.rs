//! The pictures of a project: images and drawings.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use oxmotion_core::{Color, Drawing, Image};

use crate::AssetError;
use crate::cache::{Cache, Content};
use crate::decode::{GIF, VIDEO, decode};
use crate::svg::Svg;

/// The memory for images: about 8 photos of 12 megapixels, and 32 if a video needs that many
/// again and again.
const IMAGE_BYTES: Range<usize> = 512 << 20..2 << 30;

/// The memory for drawings.
const DRAWING_BYTES: Range<usize> = 128 << 20..512 << 20;

/// Why a picture can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PictureError {
    #[error(transparent)]
    File(#[from] AssetError),

    #[error("{path} is {name}; only PNG, JPEG and WebP images can be used")]
    Format { path: String, name: &'static str },

    #[error("{path} is {name}; use <Video> instead of <Img>")]
    IsVideo { path: String, name: &'static str },

    #[error("{path} is an SVG drawing; use <Svg> instead of <Img>")]
    IsSvg { path: String },

    #[error("{path} is an image; use <Img> instead of <Svg>")]
    IsImage { path: String },

    #[error(
        "{path} has {width}x{height} pixels, which is too large; an image can have 65535 on each side, and 268435456 (16384x16384) in total"
    )]
    TooLarge {
        path: String,
        width: u32,
        height: u32,
    },

    #[error("can't decode {path}: {message}")]
    Broken { path: String, message: String },
}

/// The pictures that were read so far. Clones share them, so that each is decoded only once
/// for all threads.
#[derive(Clone)]
pub struct Pictures {
    images: Cache<Image>,
    drawings: Cache<Svg>,
}

impl Default for Pictures {
    fn default() -> Self {
        Pictures {
            images: Cache::new(IMAGE_BYTES),
            drawings: Cache::new(DRAWING_BYTES),
        }
    }
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pictures")
            .field("images", &self.images.paths())
            .field("drawings", &self.drawings.paths())
            .finish()
    }
}

impl Pictures {
    /// The image in a file of the project at `root`. `path` follows the rules of `read_asset`.
    pub fn image(&self, root: &Path, path: &str) -> Result<Arc<Image>, PictureError> {
        self.images.get(root, path)
    }

    /// The drawing in an SVG file. `color` is its `currentColor`.
    pub fn drawing(
        &self,
        root: &Path,
        path: &str,
        color: Color,
    ) -> Result<Arc<Drawing>, PictureError> {
        Ok(self.drawings.get(root, path)?.colored(color))
    }

    /// Looks at each file again before it is used the next time. A picture whose file is still
    /// the same isn't decoded again.
    pub fn recheck(&self) {
        self.images.recheck();
        self.drawings.recheck();
    }
}

impl Content for Image {
    fn read(path: &str, file: Vec<u8>) -> Result<Self, PictureError> {
        decode(path, &file).map_err(|error| match error {
            PictureError::Format { path, name } if matches!(name, GIF | VIDEO) => {
                PictureError::IsVideo { path, name }
            }
            error => error,
        })
    }

    fn bytes(&self) -> usize {
        self.bytes()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::{Rgb, RgbImage};

    use super::*;

    /// Writes an image of one colour.
    fn write(root: &Path, name: &str, size: (u32, u32), color: [u8; 3]) {
        let image = RgbImage::from_pixel(size.0, size.1, Rgb(color));
        image.save(root.join(name)).unwrap();
    }

    fn first_pixel(image: &Image) -> Vec<u8> {
        image.levels()[0].prepared(|pixels| pixels)[..4].to_vec()
    }

    #[test]
    fn threads_share_one_image() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.png", (300, 200), [1, 2, 3]);
        let images = Pictures::default();
        let found: Vec<Arc<Image>> = std::thread::scope(|scope| {
            let get = || images.image(dir.path(), "a.png").unwrap();
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(get)).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(found.iter().all(|image| Arc::ptr_eq(image, &found[0])));
        assert_eq!(first_pixel(&found[0]), [1, 2, 3, 255]);
    }

    #[test]
    fn a_video_is_no_image() {
        let dir = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 3] = [
            ("a GIF file", b"GIF89a"),
            ("a video", b"\0\0\0\x20ftypisom"),
            ("a video", b"\x1a\x45\xdf\xa3"),
        ];
        for (name, file) in files {
            fs::write(dir.path().join("a"), file).unwrap();
            let error = Pictures::default().image(dir.path(), "a").unwrap_err();
            let expected = format!("a is {name}; use <Video> instead of <Img>");
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn a_file_is_read_again_only_if_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.png", (3, 2), [1, 2, 3]);
        let images = Pictures::default();
        let get = || images.image(dir.path(), "a.png");
        let first = get().unwrap();
        images.recheck();
        assert!(Arc::ptr_eq(&get().unwrap(), &first));

        write(dir.path(), "a.png", (30, 20), [9, 9, 9]);
        // One project always sees one version.
        assert!(Arc::ptr_eq(&get().unwrap(), &first));
        images.recheck();
        let second = get().unwrap();
        assert_eq!((second.width(), second.height()), (30, 20));
        assert_eq!(first_pixel(&second), [9, 9, 9, 255]);

        fs::remove_file(dir.path().join("a.png")).unwrap();
        images.recheck();
        assert_eq!(get().unwrap_err().to_string(), "a.png doesn't exist");
        write(dir.path(), "a.png", (3, 2), [1, 2, 3]);
        // An error stays, too, until the project is loaded again.
        assert!(get().is_err());
        images.recheck();
        assert_eq!(first_pixel(&get().unwrap()), [1, 2, 3, 255]);
    }

    #[test]
    fn old_images_make_room_for_new_ones() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png", "c.png", "d.png"] {
            write(dir.path(), name, (10, 10), [0; 3]);
        }
        // 10x10, 5x5, 3x3, 2x2 and 1x1 pixels.
        let one = (100 + 25 + 9 + 4 + 1) * 4;
        let get = |images: &Cache<Image>, name| images.get(dir.path(), name).unwrap();
        let images = Cache::new(2 * one..9 * one);
        for name in ["a.png", "b.png", "a.png", "c.png"] {
            get(&images, name);
        }
        assert_eq!(images.paths(), ["a.png", "c.png"]);

        // What a frame is using stays, whatever it takes.
        let images = Cache::new(one..one);
        let frame = ["a.png", "b.png", "c.png"].map(|name| get(&images, name));
        assert_eq!(images.paths(), ["a.png", "b.png", "c.png"]);
        drop(frame);
        get(&images, "d.png");
        assert_eq!(images.paths(), ["d.png"]);
    }

    #[test]
    fn images_that_are_needed_again_get_more_room() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            write(dir.path(), name, (10, 10), [0; 3]);
        }
        let one = (100 + 25 + 9 + 4 + 1) * 4;
        let images: Cache<Image> = Cache::new(one..2 * one);
        let get = |name| images.get(dir.path(), name).unwrap();
        get("a.png");
        get("b.png");
        assert_eq!(images.paths(), ["b.png"]);
        get("a.png");
        assert_eq!(images.paths(), ["a.png", "b.png"]);
        // This is as far as it goes.
        for name in ["c.png", "b.png", "a.png", "c.png"] {
            get(name);
        }
        assert_eq!(images.paths(), ["a.png", "c.png"]);
    }

    #[test]
    fn jpeg_and_webp_are_images_whatever_their_names_are() {
        let dir = tempfile::tempdir().unwrap();
        let photo = RgbImage::from_pixel(16, 8, Rgb([200, 100, 50]));
        for (name, format) in [
            ("photo.txt", image::ImageFormat::Jpeg),
            ("photo.jpg", image::ImageFormat::WebP),
        ] {
            photo
                .save_with_format(dir.path().join(name), format)
                .unwrap();
            let image = Pictures::default().image(dir.path(), name).unwrap();
            assert_eq!((image.width(), image.height()), (16, 8));
            let pixel = first_pixel(&image);
            let is_close = |(a, b): (&u8, u8)| a.abs_diff(b) <= 2;
            assert!(
                pixel.iter().zip([200, 100, 50, 255]).all(is_close),
                "{pixel:?}"
            );
        }
    }
}

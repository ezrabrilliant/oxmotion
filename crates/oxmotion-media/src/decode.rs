//! Turns the bytes of an image file into pixels.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformExecutor, TransformOptions};
use oxmotion_core::Image;

use crate::PictureError;

/// The most pixels an image can have: 16384x16384, which takes 1 GiB.
const MAX_AREA: u64 = 16_384 * 16_384;

/// The most memory a decoder may take: twice as much as the largest image with 16 bits for
/// each channel.
const MAX_BYTES: u64 = MAX_AREA * 8 * 2;

/// Decodes an image as browsers show it: turned as its metadata says, in the colours of its
/// profile. Of an animation, it is the first frame. `path` is for messages.
pub(crate) fn decode(path: &str, file: &[u8]) -> Result<Image, PictureError> {
    let format = format(path, file)?;
    let broken = |error: image::ImageError| PictureError::Broken {
        path: path.to_string(),
        message: error.to_string(),
    };
    let mut reader = ImageReader::with_format(Cursor::new(file), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(broken)?;
    let (width, height) = decoder.dimensions();
    let is_small_enough = u64::from(width) * u64::from(height) <= MAX_AREA;
    if !is_small_enough || width.max(height) > u16::MAX.into() {
        return Err(PictureError::TooLarge {
            path: path.to_string(),
            width,
            height,
        });
    }
    // An image is still of use if its metadata isn't.
    let orientation = decoder.orientation();
    let profile = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(broken)?;
    if let Ok(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let mut image = image.into_rgba8();
    if let Some(transform) = profile.and_then(|profile| to_srgb(&profile)) {
        convert(image.as_mut(), &*transform);
    }
    let side = |pixels: u32| u16::try_from(pixels).expect("it was checked before");
    let (width, height) = (side(image.width()), side(image.height()));
    if width == 0 || height == 0 {
        return Err(PictureError::Broken {
            path: path.to_string(),
            message: "it has no pixels".to_string(),
        });
    }
    Ok(Image::new(path, width, height, image.into_raw()))
}

/// The names of files that a `<Video>` can show.
pub(crate) const GIF: &str = "a GIF file";
pub(crate) const VIDEO: &str = "a video";

/// The name of a file that `format` can't recognize.
pub(crate) const UNKNOWN: &str = "of an unknown kind";

/// The format of a file, by its first bytes. Its name doesn't matter, as in browsers.
pub(crate) fn format(path: &str, file: &[u8]) -> Result<ImageFormat, PictureError> {
    let format = image::guess_format(file).ok();
    let name = match format {
        Some(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) => {
            return Ok(format);
        }
        Some(ImageFormat::Gif) => GIF,
        Some(ImageFormat::Avif) => "an AVIF file",
        Some(ImageFormat::Bmp) => "a BMP file",
        Some(ImageFormat::Tiff) => "a TIFF file",
        Some(ImageFormat::Ico) => "an ICO file",
        _ if is_heic(file) => "a HEIC file",
        _ if is_video(file) => VIDEO,
        _ if is_svg(file) => {
            return Err(PictureError::IsSvg {
                path: path.to_string(),
            });
        }
        _ if file.is_empty() => "empty",
        _ => UNKNOWN,
    };
    Err(PictureError::Format {
        path: path.to_string(),
        name,
    })
}

/// Photos of iPhones are.
fn is_heic(file: &[u8]) -> bool {
    let brands: [&[u8]; 4] = [b"heic", b"heix", b"hevc", b"mif1"];
    file.get(4..8) == Some(b"ftyp") && brands.contains(&file.get(8..12).unwrap_or_default())
}

/// Whether it is an MP4, MOV, WebM or MKV file.
fn is_video(file: &[u8]) -> bool {
    file.get(4..8) == Some(b"ftyp") || file.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
}

pub(crate) fn is_svg(file: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&file[..file.len().min(4096)]);
    let start = start.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    start.starts_with('<') && start.contains("<svg")
}

type Transform = dyn TransformExecutor<u8> + Send + Sync;

/// What turns the colours of a profile into sRGB, or `None` if they are the same or the
/// profile can't be used.
fn to_srgb(profile: &[u8]) -> Option<std::sync::Arc<Transform>> {
    let profile = ColorProfile::new_from_slice(profile).ok()?;
    if profile.color_space != DataColorSpace::Rgb {
        return None;
    }
    let srgb = ColorProfile::new_srgb();
    let options = TransformOptions::default();
    let transform = profile
        .create_transform_8bit(Layout::Rgba, &srgb, Layout::Rgba, options)
        .ok()?;
    // Most profiles are sRGB with other rounding errors.
    let steps = || (0..=255u8).step_by(51);
    let colors = steps().flat_map(|r| steps().flat_map(move |g| steps().map(move |b| [r, g, b])));
    let before: Vec<u8> = colors.flat_map(|[r, g, b]| [r, g, b, 255]).collect();
    let mut after = before.clone();
    convert(&mut after, &*transform);
    let is_same = before.iter().zip(&after).all(|(a, b)| a.abs_diff(*b) <= 1);
    (!is_same).then_some(transform)
}

/// Converts pixels of 4 bytes each.
fn convert(pixels: &mut [u8], transform: &Transform) {
    let mut before = [0; 4096];
    for part in pixels.chunks_mut(before.len()) {
        let before = &mut before[..part.len()];
        before.copy_from_slice(part);
        // It only fails if the lengths don't fit.
        let _ = transform.transform(before, part);
    }
}

#[cfg(test)]
mod tests {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};
    use oxmotion_core::Level;

    use super::*;

    fn png(width: u32, height: u32, rgb: &[u8], profile: Option<&ColorProfile>) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = PngEncoder::new(&mut file);
        if let Some(profile) = profile {
            encoder.set_icc_profile(profile.encode().unwrap()).unwrap();
        }
        encoder
            .write_image(rgb, width, height, ExtendedColorType::Rgb8)
            .unwrap();
        file
    }

    fn pixels(level: &Level) -> Vec<u8> {
        level.prepared(|pixels| pixels).to_vec()
    }

    fn error(file: &[u8]) -> String {
        decode("public/a.png", file).unwrap_err().to_string()
    }

    #[test]
    fn colours_of_other_profiles_become_srgb() {
        let color = |rgb: [u8; 3], profile: ColorProfile| {
            let image = decode("a.png", &png(1, 1, &rgb, Some(&profile))).unwrap();
            pixels(&image.levels()[0])
        };
        // sRGB stays as it is, to the bit.
        assert_eq!(
            color([200, 60, 31], ColorProfile::new_srgb()),
            [200, 60, 31, 255]
        );
        // What the matrices of CSS Color 4 make of color(display-p3 0.8 0.302 0.2).
        let [r, g, b, a] = color([204, 77, 51], ColorProfile::new_display_p3())[..] else {
            panic!("a pixel has 4 bytes")
        };
        for (actual, expected) in [(r, 221), (g, 64), (b, 37), (a, 255)] {
            assert!(actual.abs_diff(expected) <= 1, "{r} {g} {b} {a}");
        }
    }

    #[test]
    fn photos_are_turned_the_right_way() {
        let file = |name: &str| {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/images/");
            decode(name, &std::fs::read(format!("{folder}{name}")).unwrap()).unwrap()
        };
        // The pixels of the second file lie on their side, and its EXIF data says so.
        let (photo, turned) = (file("photo.jpg"), file("turned.jpg"));
        assert_eq!((turned.width(), turned.height()), (96, 64));
        let pairs = pixels(&photo.levels()[2])
            .into_iter()
            .zip(pixels(&turned.levels()[2]));
        for (a, b) in pairs {
            assert!(a.abs_diff(b) < 8, "{a} {b}");
        }
    }

    #[test]
    fn errors_say_what_to_do() {
        assert_eq!(
            error(b"GIF89a..."),
            "public/a.png is a GIF file; only PNG, JPEG and WebP images can be used"
        );
        assert_eq!(
            error(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"),
            "public/a.png is a HEIC file; only PNG, JPEG and WebP images can be used"
        );
        assert_eq!(
            error(b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2"),
            "public/a.png is a video; only PNG, JPEG and WebP images can be used"
        );
        assert_eq!(
            error(b""),
            "public/a.png is empty; only PNG, JPEG and WebP images can be used"
        );
        assert_eq!(
            error(b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<svg></svg>"),
            "public/a.png is an SVG drawing; use <Svg> instead of <Img>"
        );
        let cut_off = &png(20, 20, &[7; 1200], None)[..60];
        let message = error(cut_off);
        assert!(
            message.starts_with("can't decode public/a.png: "),
            "{message}"
        );
        // Only the header is right, and says that it is large.
        let mut huge = png(1, 1, &[0; 3], None);
        huge[16..24].copy_from_slice(&[0, 0, 0x50, 0, 0, 0, 0x50, 0]);
        let crc = crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(
            error(&huge),
            "public/a.png has 20480x20480 pixels, which is too large; an image can have 65535 on each side, and 268435456 (16384x16384) in total"
        );
    }

    /// The checksum of a PNG chunk.
    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0u32, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }
}

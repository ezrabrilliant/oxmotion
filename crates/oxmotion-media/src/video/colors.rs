//! Turns the colours of a video into RGB.

use super::light::{Light, STEP_BITS};

/// How the pixels of a decoded picture are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    /// 4 bytes for each pixel.
    Rgba,
    /// First how bright each pixel is, then how blue, then how red, and then possibly how
    /// opaque. The two for the colour can have half as many columns, and half as many rows.
    Yuv {
        has_half_width: bool,
        has_half_height: bool,
        has_alpha: bool,
        /// Whether a value has 10 bits, in two bytes with the lowest one first.
        is_deep: bool,
    },
}

/// The formats that FFmpeg can choose from: it converts all others into what is closest.
const FORMATS: &str =
    "yuv420p|yuvj420p|yuva420p|yuv422p|yuvj422p|yuva422p|yuv444p|yuvj444p|yuva444p|rgba";

/// The same for HDR. With 8 bits, one would see steps in an even sky.
const DEEP_FORMATS: &str = "yuv420p10le|yuv422p10le|yuv444p10le";

/// What a file says about its colours, in FFmpeg's words.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Tags<'a> {
    pub(super) height: u32,
    pub(super) range: &'a str,
    pub(super) space: &'a str,
    pub(super) primaries: &'a str,
    pub(super) transfer: &'a str,
}

/// What the numbers of a picture mean.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Colors {
    /// How much red and blue contribute to the brightness.
    red: f64,
    blue: f64,
    /// Whether black is 0 and white is 255. Otherwise they are 16 and 235.
    is_full: bool,
    /// What has to change for a usual screen.
    light: Option<Light>,
}

impl Format {
    /// Reads FFmpeg's name of one of the formats. The other value is whether black is 0.
    pub(super) fn from_name(name: &str) -> Option<(Self, bool)> {
        if name == "rgba" {
            return Some((Format::Rgba, true));
        }
        let (planes, is_deep) = match name.strip_suffix("p10le") {
            Some(planes) => (planes, true),
            None => (name.strip_suffix('p')?, false),
        };
        let (kind, size) = planes.split_at_checked(planes.len().checked_sub(3)?)?;
        let format = Format::Yuv {
            has_half_width: size != "444",
            has_half_height: size == "420",
            has_alpha: kind == "yuva",
            is_deep,
        };
        let is_known =
            matches!(kind, "yuv" | "yuvj" | "yuva") && matches!(size, "420" | "422" | "444");
        is_known.then_some((format, kind == "yuvj"))
    }

    /// How many bytes a picture has.
    pub(super) fn bytes(self, width: usize, height: usize) -> usize {
        match self {
            Format::Rgba => width * height * 4,
            Format::Yuv {
                has_half_width,
                has_half_height,
                has_alpha,
                is_deep,
            } => {
                let colour = halved(width, has_half_width) * halved(height, has_half_height);
                let values = width * height * (1 + usize::from(has_alpha)) + 2 * colour;
                values * (1 + usize::from(is_deep))
            }
        }
    }
}

fn halved(size: usize, is_half: bool) -> usize {
    if is_half { size.div_ceil(2) } else { size }
}

impl Colors {
    /// If a file doesn't say what it has, it is what browsers take it for: the colours of HD
    /// from 720 rows on, and those of older television for less.
    pub(super) fn new(tags: &Tags<'_>) -> Self {
        let (red, blue) = match tags.space {
            "bt709" => (0.2126, 0.0722),
            "bt470bg" | "smpte170m" => (0.299, 0.114),
            "fcc" => (0.30, 0.11),
            "smpte240m" => (0.212, 0.087),
            "bt2020nc" | "bt2020c" => (0.2627, 0.0593),
            _ if tags.height < 720 => (0.299, 0.114),
            _ => (0.2126, 0.0722),
        };
        Colors {
            red,
            blue,
            is_full: tags.range == "pc",
            light: Light::new(tags),
        }
    }

    /// The formats for FFmpeg to choose from.
    pub(super) fn formats(self) -> &'static str {
        match self.light {
            Some(light) if light.is_hdr() => DEEP_FORMATS,
            _ => FORMATS,
        }
    }

    /// The pixels as RGBA. `is_full` is what the format says about black.
    pub(super) fn rgba(
        self,
        format: Format,
        is_full: bool,
        size: (usize, usize),
        pixels: &[u8],
    ) -> Vec<u8> {
        // 10 bits have 4 times as many levels.
        let is_deep = matches!(format, Format::Yuv { is_deep: true, .. });
        let bits = BITS + 2 * u32::from(is_deep);
        match self.light {
            None => {
                let half = 1 << (bits - 1);
                let byte = |value: i32| ((value + half) >> bits).clamp(0, 255) as u8;
                self.each(format, is_full, size, pixels, |rgb| rgb.map(byte))
            }
            Some(light) => {
                let convert = light.converter();
                let step = 1 << (bits - STEP_BITS);
                let steps = |value: i32| (value + step / 2) >> (bits - STEP_BITS);
                self.each(format, is_full, size, pixels, |rgb| convert(rgb.map(steps)))
            }
        }
    }

    /// Calls `finish` with the red, green and blue of each pixel, whose levels have `BITS` bits
    /// after the point.
    fn each(
        self,
        format: Format,
        is_full: bool,
        (width, height): (usize, usize),
        pixels: &[u8],
        finish: impl Fn([i32; 3]) -> [u8; 3],
    ) -> Vec<u8> {
        let mut rgba = vec![255; width * height * 4];
        let Format::Yuv {
            has_half_width,
            has_half_height,
            has_alpha,
            is_deep,
        } = format
        else {
            let pixels = pixels.as_chunks::<4>().0;
            for (to, from) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                let [red, green, blue, alpha] = *from;
                let rgb = [red, green, blue].map(|value| i32::from(value) << BITS);
                let [red, green, blue] = finish(rgb);
                *to = [red, green, blue, alpha];
            }
            return rgba;
        };
        let bytes = 1 + usize::from(is_deep);
        let columns = halved(width, has_half_width);
        let (bright, rest) = pixels.split_at(width * height * bytes);
        let (blue, rest) = rest.split_at(columns * halved(height, has_half_height) * bytes);
        let (red, alpha) = rest.split_at(blue.len());
        let factors = self.factors(is_full, is_deep);
        let mut colour = [vec![0; width], vec![0; width]];
        for (index, row) in rgba.chunks_exact_mut(width * 4).enumerate() {
            for (plane, spread) in [blue, red].into_iter().zip(&mut colour) {
                let rows = rows(plane, columns * bytes, index, has_half_height);
                if is_deep {
                    let [near, far] = rows.map(|row| row.as_chunks::<2>().0);
                    spread_row([near, far], i16::from_le_bytes, has_half_width, spread);
                } else {
                    spread_row(rows, i16::from, has_half_width, spread);
                }
            }
            let bright = &bright[index * width * bytes..][..width * bytes];
            let row = row.as_chunks_mut::<4>().0;
            if is_deep {
                let bright = bright.as_chunks::<2>().0;
                factors.row(bright, i16::from_le_bytes, &colour, row, &finish);
            } else {
                factors.row(bright, i16::from, &colour, row, &finish);
            }
            if has_alpha {
                let alpha = &alpha[index * width..][..width];
                for (pixel, alpha) in row.iter_mut().zip(alpha) {
                    pixel[3] = *alpha;
                }
            }
        }
        rgba
    }

    fn factors(self, is_full: bool, is_deep: bool) -> Factors {
        let Colors { red, blue, .. } = self;
        let green = 1.0 - red - blue;
        let levels = if is_deep { 4 } else { 1 };
        let (black, bright, colour) = if is_full || self.is_full {
            // White is 255 or 1023, and becomes 255 or 4 times that.
            let white = f64::from(255 * levels) / f64::from(256 * levels - 1);
            (0, white, white)
        } else {
            (16 * levels, 255.0 / 219.0, 255.0 / 224.0)
        };
        let fixed = |factor: f64| (factor * f64::from(1 << BITS)).round() as i32;
        let colour = |factor: f64| fixed(factor * colour / f64::from(SPREAD));
        Factors {
            black,
            gray: 128 * levels * i32::from(SPREAD),
            bright: fixed(bright),
            red_from_red: colour(2.0 * (1.0 - red)),
            green_from_blue: colour(-2.0 * blue * (1.0 - blue) / green),
            green_from_red: colour(-2.0 * red * (1.0 - red) / green),
            blue_from_blue: colour(2.0 * (1.0 - blue)),
        }
    }
}

/// The factors are whole numbers with so many bits after the point.
const BITS: u32 = 14;

/// Spreading a row makes its values so many times larger.
const SPREAD: i16 = 16;

struct Factors {
    /// The values of black and of a colour without any.
    black: i32,
    gray: i32,
    bright: i32,
    red_from_red: i32,
    green_from_blue: i32,
    green_from_red: i32,
    blue_from_blue: i32,
}

impl Factors {
    /// Calculates a row of pixels. `read` gets a value out of its bytes.
    fn row<T: Copy>(
        &self,
        bright: &[T],
        read: impl Fn(T) -> i16,
        [blue, red]: &[Vec<i16>; 2],
        rgba: &mut [[u8; 4]],
        finish: impl Fn([i32; 3]) -> [u8; 3],
    ) {
        let pixels = rgba.iter_mut();
        for (((pixel, bright), blue), red) in pixels.zip(bright).zip(blue).zip(red) {
            let bright = (i32::from(read(*bright)) - self.black) * self.bright;
            let (blue, red) = (i32::from(*blue) - self.gray, i32::from(*red) - self.gray);
            let [red, green, blue] = finish([
                bright + self.red_from_red * red,
                bright + self.green_from_blue * blue + self.green_from_red * red,
                bright + self.blue_from_blue * blue,
            ]);
            [pixel[0], pixel[1], pixel[2]] = [red, green, blue];
        }
    }
}

/// The row of the colours that a row of pixels is in, and the one that is closest to it on the
/// other side. A row has `length` bytes.
fn rows(plane: &[u8], length: usize, index: usize, has_half_height: bool) -> [&[u8]; 2] {
    let last = plane.len() / length - 1;
    let (near, far) = match has_half_height {
        false => (index, index),
        true if index.is_multiple_of(2) => (index / 2, (index / 2).saturating_sub(1)),
        true => (index / 2, (index / 2 + 1).min(last)),
    };
    [near, far].map(|row| &plane[row * length..][..length])
}

/// Gives each pixel of a row its colour, times `SPREAD`. Each row of colours is in the middle
/// of the two rows of pixels that share it, and each column at the left one of its two.
fn spread_row<T: Copy>(
    [near, far]: [&[T]; 2],
    read: impl Fn(T) -> i16,
    has_half_width: bool,
    out: &mut [i16],
) {
    let mixed = near.iter().zip(far);
    let mixed = mixed.map(|(near, far)| 3 * read(*near) + read(*far));
    if !has_half_width {
        for (out, value) in out.iter_mut().zip(mixed) {
            *out = 4 * value;
        }
        return;
    }
    let mut mixed: Vec<i16> = mixed.collect();
    mixed.push(mixed[near.len() - 1]);
    let (pairs, last) = out.as_chunks_mut::<2>();
    for ((pair, value), next) in pairs.iter_mut().zip(&mixed).zip(&mixed[1..]) {
        *pair = [4 * value, 2 * (value + next)];
    }
    if let [last] = last {
        *last = 4 * mixed[near.len()];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(range: &str, space: &str, height: u32) -> Colors {
        Colors::new(&Tags {
            range,
            space,
            height,
            ..Tags::default()
        })
    }

    fn format(name: &str) -> (Format, bool) {
        Format::from_name(name).unwrap()
    }

    #[test]
    fn the_formats_are_known() {
        for name in FORMATS.split('|').chain(DEEP_FORMATS.split('|')) {
            let (format, _) = format(name);
            let expected = match name {
                "rgba" => 35 * 4,
                name => {
                    let colour = if name.contains("444") { 7 } else { 4 };
                    let rows = if name.contains("420") { 3 } else { 5 };
                    let own = if name.contains("yuva") { 2 } else { 1 };
                    let bytes = if name.contains("10") { 2 } else { 1 };
                    (35 * own + 2 * colour * rows) * bytes
                }
            };
            assert_eq!(format.bytes(7, 5), expected, "{name}");
        }
        for name in ["", "p", "yuv420", "yuv420p12le", "yuv411p", "gbrp", "éép"] {
            assert_eq!(Format::from_name(name), None, "{name}");
        }
    }

    /// The only colour of a picture that has everywhere the same values.
    fn color(colors: Colors, name: &str, values: [u8; 3]) -> [u8; 4] {
        let (format, is_full) = format(name);
        let count = (format.bytes(3, 3) - 9) / 2;
        let [bright, blue, red] = values;
        let pixels = [vec![bright; 9], vec![blue; count], vec![red; count]].concat();
        let rgba = colors.rgba(format, is_full, (3, 3), &pixels);
        let pixels = rgba.as_chunks::<4>().0;
        assert_eq!(pixels, [pixels[0]; 9]);
        pixels[0]
    }

    #[test]
    fn colors_are_those_of_the_standard() {
        let hd = colors("tv", "bt709", 480);
        // Black, white, gray, and what is beyond both ends.
        for (bright, expected) in [(16, 0), (235, 255), (126, 128), (0, 0), (255, 255)] {
            for name in ["yuv420p", "yuv422p", "yuv444p"] {
                let gray = color(hd, name, [bright, 128, 128]);
                assert_eq!(gray, [expected, expected, expected, 255], "{name}");
            }
        }
        // Red, green and blue, as the standards define them.
        let primaries = |space: &str, red: f64, blue: f64| {
            let own = colors("tv", space, 0);
            for channel in 0..3 {
                let rgb = [0, 1, 2].map(|i| f64::from(u8::from(i == channel)));
                let bright = red * rgb[0] + (1.0 - red - blue) * rgb[1] + blue * rgb[2];
                let from_blue = (rgb[2] - bright) / (2.0 * (1.0 - blue));
                let from_red = (rgb[0] - bright) / (2.0 * (1.0 - red));
                let values = [
                    16.0 + 219.0 * bright,
                    128.0 + 224.0 * from_blue,
                    128.0 + 224.0 * from_red,
                ];
                let found = color(own, "yuv420p", values.map(|value| value.round() as u8));
                for (found, expected) in found.into_iter().zip(rgb) {
                    let expected = (expected * 255.0) as u8;
                    assert!(found.abs_diff(expected) <= 2, "{space} {channel}: {found}");
                }
            }
        };
        primaries("bt709", 0.2126, 0.0722);
        primaries("smpte170m", 0.299, 0.114);
        primaries("bt2020nc", 0.2627, 0.0593);
    }

    #[test]
    fn a_file_that_does_not_say_its_colors_has_the_usual_ones() {
        let spaces = [(719, "smpte170m"), (720, "bt709"), (2160, "bt709")];
        for (height, space) in spaces {
            assert_eq!(colors("unknown", "unknown", height), colors("tv", space, 0));
        }
    }

    #[test]
    fn black_can_be_0() {
        let full = [("pc", "yuv420p"), ("tv", "yuvj420p"), ("pc", "yuvj444p")];
        for (range, name) in full {
            let own = colors(range, "bt709", 720);
            let gray = |value| color(own, name, [value, 128, 128])[0];
            assert_eq!(
                [0, 16, 128, 255].map(gray),
                [0, 16, 128, 255],
                "{range} {name}"
            );
        }
    }

    #[test]
    fn colors_blend_into_each_other() {
        // One value for 2x2 pixels, on the left between its two rows.
        let mut out = [0; 5];
        let plane = [0, 80, 160, 160, 240, 0];
        spread_row(rows(&plane, 3, 0, true), i16::from, true, &mut out);
        assert_eq!(out.map(|v| v / SPREAD), [0, 40, 80, 120, 160]);
        spread_row(rows(&plane, 3, 1, true), i16::from, true, &mut out);
        assert_eq!(out.map(|v| v / SPREAD), [40, 80, 120, 120, 120]);
        spread_row(rows(&plane, 3, 2, true), i16::from, true, &mut out);
        assert_eq!(out.map(|v| v / SPREAD), [120, 160, 200, 120, 40]);
        spread_row(rows(&plane, 3, 3, true), i16::from, true, &mut out);
        assert_eq!(out.map(|v| v / SPREAD), [160, 200, 240, 120, 0]);
        // One for each pixel.
        let mut out = [0; 3];
        spread_row(rows(&plane, 3, 1, false), i16::from, false, &mut out);
        assert_eq!(out.map(|v| v / SPREAD), [160, 240, 0]);
    }

    #[test]
    fn opacity_is_kept() {
        let (format, is_full) = format("yuva420p");
        let bright = [235, 16, 235];
        let pixels = [&bright[..], &[128, 128], &[128, 128], &[0, 100, 255]].concat();
        let rgba = colors("tv", "bt709", 720).rgba(format, is_full, (3, 1), &pixels);
        let expected = [[255, 255, 255, 0], [0, 0, 0, 100], [255; 4]];
        assert_eq!(rgba, expected.concat());
        let same = colors("tv", "", 1).rgba(Format::Rgba, true, (1, 1), &[1, 2, 3, 4]);
        assert_eq!(same, [1, 2, 3, 4]);
    }

    #[test]
    fn ten_bits_are_more_exact_levels() {
        // As 8 bits, but with a value in between that changes nothing.
        let hd = colors("tv", "bt709", 720);
        for name in ["yuv420p", "yuv422p", "yuv444p"] {
            let (format, _) = format(name);
            let pixels = (0..format.bytes(5, 3)).map(|i| (16 + i * 53 % 220) as u8);
            let pixels: Vec<u8> = pixels.collect();
            let expected = hd.rgba(format, false, (5, 3), &pixels);
            let deep = pixels.iter().map(|value| u16::from(*value) * 4);
            let deep: Vec<u8> = deep.flat_map(u16::to_le_bytes).collect();
            let (format, is_full) = self::format(&format!("{name}10le"));
            assert_eq!(hd.rgba(format, is_full, (5, 3), &deep), expected, "{name}");
        }
        let full = colors("pc", "bt709", 720);
        let (format, _) = format("yuv444p10le");
        let white = [1023u16, 512, 512].map(u16::to_le_bytes).concat();
        assert_eq!(full.rgba(format, false, (1, 1), &white), [255; 4]);
    }

    #[test]
    fn wide_colors_are_converted_in_every_format() {
        let p3 = Colors::new(&Tags {
            range: "tv",
            space: "bt709",
            primaries: "smpte432",
            ..Tags::default()
        });
        assert_eq!(p3.formats(), FORMATS);
        let rgba = p3.rgba(
            Format::Rgba,
            true,
            (2, 1),
            &[224, 172, 105, 7, 9, 9, 9, 255],
        );
        assert_eq!(rgba, [234, 169, 92, 7, 9, 9, 9, 255]);
        // Red, as in the test above.
        assert_eq!(color(p3, "yuv420p", [63, 102, 240]), [255, 0, 0, 255]);
        let hdr = Colors::new(&Tags {
            transfer: "arib-std-b67",
            ..Tags::default()
        });
        assert_eq!(hdr.formats(), DEEP_FORMATS);
        let (format, _) = format("yuv444p10le");
        let gray = [64 + 876 * 3 / 5, 512, 512].map(|value: u16| value.to_le_bytes());
        let rgba = hdr.rgba(format, false, (1, 1), &gray.concat());
        assert_eq!(rgba, [126, 126, 126, 255]);
    }
}

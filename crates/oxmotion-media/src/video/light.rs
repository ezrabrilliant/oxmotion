//! Colours that a usual screen can't show as they are: those of HDR, which are brighter than
//! its white, and those of a wide range, which are more intense than its red, green and blue.

use super::colors::Tags;

/// A level has so many bits after the point here.
pub(super) const STEP_BITS: u32 = 4;

/// The value of white.
const WHITE: i32 = 255 << STEP_BITS;

/// The light that white has in a usual video, and the most that HDR is made for, in nits.
const USUAL_WHITE: f64 = 203.0;
const MOST: f64 = 1000.0;

/// The most light, if that of a usual white is 1.
const END: f32 = (MOST / USUAL_WHITE) as f32;

/// How the values of a colour become those of a usual screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Light {
    curve: Curve,
    /// How much of the file's red, green and blue is in the red of a usual screen, and then in
    /// its green and its blue.
    mix: [[f32; 3]; 3],
}

/// How much light a value means.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Curve {
    /// That of usual videos, which is also that of the result.
    Usual,
    /// The light to the power of this. Old televisions had 2.2 or 2.8, and some programs write
    /// videos with the light itself.
    Power(f64),
    /// SMPTE ST 2084, "PQ". HDR10 has it.
    Pq,
    /// ARIB STD-B67, "HLG". Phones record it.
    Hlg,
}

// Calculated from the coordinates of the colours in ITU-R BT.2020, SMPTE EG 432 (Display P3),
// EBU Tech 3213 (PAL), SMPTE 170M (NTSC) and ITU-R BT.709. The last three have another white,
// which becomes that of a usual screen with the method of Bradford.
const SAME: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const FROM_BT2020: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_85],
    [-0.124_55, 1.132_9, -0.008_35],
    [-0.018_151, -0.100_579, 1.118_73],
];
const FROM_P3: [[f32; 3]; 3] = [
    [1.224_94, -0.224_94, 0.0],
    [-0.042_057, 1.042_057, 0.0],
    [-0.019_638, -0.078_636, 1.098_274],
];
const FROM_PAL: [[f32; 3]; 3] = [
    [1.044_043, -0.044_043, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.011_793, 0.988_207],
];
const FROM_NTSC: [[f32; 3]; 3] = [
    [0.939_542, 0.050_181, 0.010_277],
    [0.017_772, 0.965_793, 0.016_435],
    [-0.001_622, -0.004_37, 1.005_992],
];

/// Cinemas, SMPTE RP 431-2.
const FROM_CINEMA: [[f32; 3]; 3] = [
    [1.157_516, -0.154_962, -0.002_554],
    [-0.0415, 1.045_568, -0.004_068],
    [-0.018_05, -0.078_578, 1.096_628],
];
const FROM_FILM: [[f32; 3]; 3] = [
    [1.346_176, -0.339_195, -0.006_981],
    [-0.047_351, 1.066_052, -0.018_701],
    [-0.021_665, -0.061_313, 1.082_978],
];
/// NTSC as it was in 1953.
const FROM_OLD_NTSC: [[f32; 3]; 3] = [
    [1.486_157, -0.403_555, -0.082_602],
    [-0.025_101, 0.954_025, 0.071_076],
    [-0.027_224, -0.044_095, 1.071_319],
];

impl Light {
    /// `None` if a usual screen shows the values as they are.
    pub(super) fn new(tags: &Tags<'_>) -> Option<Self> {
        let curve = match tags.transfer {
            "smpte2084" => Curve::Pq,
            "arib-std-b67" => Curve::Hlg,
            "linear" => Curve::Power(1.0),
            "bt470m" => Curve::Power(2.2),
            "bt470bg" => Curve::Power(2.8),
            _ => Curve::Usual,
        };
        let mix = match tags.primaries {
            "bt2020" => FROM_BT2020,
            "smpte432" => FROM_P3,
            "bt470bg" => FROM_PAL,
            "smpte170m" | "smpte240m" => FROM_NTSC,
            "smpte431" => FROM_CINEMA,
            "film" => FROM_FILM,
            "bt470m" => FROM_OLD_NTSC,
            "unknown" | "" if curve.is_hdr() || tags.space.starts_with("bt2020") => FROM_BT2020,
            _ => SAME,
        };
        (curve != Curve::Usual || mix != SAME).then_some(Light { curve, mix })
    }

    pub(super) fn is_hdr(self) -> bool {
        self.curve.is_hdr()
    }

    /// Converts the red, green and blue of a pixel, whose levels have `STEP_BITS` bits after
    /// the point.
    pub(super) fn converter(self) -> impl Fn([i32; 3]) -> [u8; 3] {
        /// The result is looked up in so many steps, which are finer than its levels.
        const STEPS: u16 = 1 << 14;
        let share = |value: i32| f64::from(value) / f64::from(WHITE);
        let light = (0..=WHITE).map(|value| self.curve.light(share(value)) as f32);
        let light: Vec<f32> = light.collect();
        let level = |step: u16| (value(f64::from(step) / f64::from(STEPS)) * 255.0).round() as u8;
        let levels: Vec<u8> = (0..=STEPS).map(level).collect();
        // A bright picture in HLG gets even brighter: the light of a pixel to the power of 0.2,
        // as BT.2100 says. This has the one of each square root, which is exact enough also for
        // little light.
        let power = |step: u16| (f32::from(step) / f32::from(STEPS)).powf(0.4);
        let powers: Vec<f32> = (0..=STEPS).map(power).collect();
        move |rgb| {
            let rgb = rgb.map(|value| light[value.clamp(0, WHITE) as usize]);
            let gain = match self.curve {
                Curve::Usual | Curve::Power(_) => 1.0,
                Curve::Pq => gain(brightest(rgb)),
                Curve::Hlg => {
                    let [red, green, blue] = rgb;
                    let bright = 0.2627 * red + 0.678 * green + 0.0593 * blue;
                    let root = (bright / END).min(1.0).sqrt();
                    let own = powers[(root * f32::from(STEPS) + 0.5) as usize];
                    own * gain(brightest(rgb) * own)
                }
            };
            self.mix.map(|[red, green, blue]| {
                let light = red * rgb[0] + green * rgb[1] + blue * rgb[2];
                let step = light * gain * f32::from(STEPS) + 0.5;
                levels[step.clamp(0.0, f32::from(STEPS)) as usize]
            })
        }
    }
}

fn brightest([red, green, blue]: [f32; 3]) -> f32 {
    red.max(green).max(blue)
}

impl Curve {
    fn is_hdr(self) -> bool {
        matches!(self, Curve::Pq | Curve::Hlg)
    }

    /// The light of a value from 0 to 1. That of a usual white is 1.
    fn light(self, value: f64) -> f64 {
        match self {
            Curve::Usual if value <= 0.040_45 => value / 12.92,
            Curve::Usual => ((value + 0.055) / 1.055).powf(2.4),
            Curve::Power(power) => value.powf(power),
            Curve::Pq => {
                let power = value.powf(32.0 / 2523.0);
                let light = (power - 3424.0 / 4096.0).max(0.0);
                let light = light / (2413.0 / 128.0 - 2392.0 / 128.0 * power);
                light.powf(16384.0 / 2610.0) * 10_000.0 / USUAL_WHITE
            }
            // That of what was recorded, with 1 for the most.
            Curve::Hlg => {
                let light = if value <= 0.5 {
                    value * value / 3.0
                } else {
                    let (a, b, c) = (0.178_832_77, 0.284_668_92, 0.559_910_73);
                    (((value - c) / a).exp() + b) / 12.0
                };
                light * MOST / USUAL_WHITE
            }
        }
    }
}

/// The value of a light in a usual video.
fn value(light: f64) -> f64 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

/// What the light of a pixel in HDR is multiplied with, if its brightest colour has so much.
///
/// All that isn't brighter than a usual white gets half of its light. This leaves room for what
/// is brighter: a curve goes from there to the most that HDR is made for, and flattens on the
/// way. All colours of a pixel change by the same factor, so its hue stays. Browsers do it in
/// this way too.
fn gain(light: f32) -> f32 {
    // A quadratic Bézier curve from (1, 0.5) over this point to (END, 1).
    const MIDDLE: (f32, f32) = (1.65, 0.825);
    if light <= 1.0 {
        return 0.5;
    }
    if light >= END {
        return 1.0 / light;
    }
    let a = 1.0 - 2.0 * MIDDLE.0 + END;
    let b = MIDDLE.0 - 1.0;
    let t = ((b * b - a * (1.0 - light)).sqrt() - b) / a;
    let result = 0.5 + 2.0 * t * (MIDDLE.1 - 0.5) + t * t * (1.5 - 2.0 * MIDDLE.1);
    result / light
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What becomes of the red, green and blue of a colour, from 0 to 1.
    fn shown(primaries: &str, transfer: &str, rgb: [f64; 3]) -> [u8; 3] {
        let tags = Tags {
            primaries,
            transfer,
            ..Tags::default()
        };
        let light = Light::new(&tags).unwrap();
        light.converter()(rgb.map(|value| (value * f64::from(WHITE)).round() as i32))
    }

    #[track_caller]
    fn assert_near(found: [u8; 3], expected: [u8; 3]) {
        let mut pairs = found.into_iter().zip(expected);
        let is_near = pairs.all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(is_near, "{found:?} instead of {expected:?}");
    }

    #[test]
    fn usual_colors_stay() {
        let tags = |primaries, transfer, space| {
            Light::new(&Tags {
                primaries,
                transfer,
                space,
                ..Tags::default()
            })
        };
        assert_eq!(tags("bt709", "bt709", "bt709"), None);
        assert_eq!(tags("bt709", "iec61966-2-1", "bt2020nc"), None);
        // Files that don't say it have those of a usual screen, also old ones.
        assert_eq!(tags("unknown", "unknown", "smpte170m"), None);
        assert_eq!(tags("", "", ""), None);
        let hdr = tags("bt2020", "smpte2084", "bt2020nc").unwrap();
        assert!(hdr.is_hdr());
        assert_eq!(tags("unknown", "smpte2084", "unknown"), Some(hdr));
        assert!(!tags("smpte432", "bt709", "bt709").unwrap().is_hdr());
    }

    #[test]
    fn grays_stay_gray() {
        let primaries = [
            "bt2020",
            "smpte432",
            "bt470bg",
            "smpte170m",
            "smpte431",
            "film",
            "bt470m",
        ];
        for primaries in primaries {
            for level in 0..=255u8 {
                let gray = [f64::from(level) / 255.0; 3];
                assert_eq!(shown(primaries, "bt709", gray), [level; 3], "{primaries}");
            }
        }
        let mut last = 0;
        for transfer in ["smpte2084", "arib-std-b67"] {
            for level in 0..=100 {
                let [red, green, blue] = shown("bt2020", transfer, [f64::from(level) / 100.0; 3]);
                assert!(red == green && green == blue, "{transfer}");
                assert!(level == 0 || last <= red, "{transfer} {level}");
                last = red;
            }
            assert_eq!(last, 255);
        }
    }

    /// Measured in Chrome 159.
    #[test]
    fn colors_are_as_in_a_browser() {
        let pq = |rgb| shown("bt2020", "smpte2084", rgb);
        assert_near(pq([0.2; 3]), [18; 3]);
        assert_near(pq([8.0 / 15.0; 3]), [152; 3]);
        assert_near(pq([0.6; 3]), [200; 3]);
        assert_near(pq([11.0 / 15.0; 3]), [250; 3]);
        assert_near(pq([0.5, 0.1, 0.1]), [164, 0, 0]);
        assert_near(pq([0.5, 0.42, 0.3]), [151, 82, 30]);
        assert_near(pq([0.3, 0.3, 0.58]), [0, 40, 194]);
        let hlg = |rgb| shown("bt2020", "arib-std-b67", rgb);
        assert_near(hlg([0.2; 3]), [31; 3]);
        assert_near(hlg([0.6; 3]), [126; 3]);
        assert_near(hlg([0.8; 3]), [207; 3]);
        assert_near(hlg([0.5, 0.42, 0.3]), [106, 80, 54]);
        assert_near(hlg([0.9, 0.5, 0.5]), [255, 47, 88]);
        let wide = |rgb| shown("bt2020", "bt2020-10", rgb);
        assert_near(wide([0.5, 0.42, 0.3]), [140, 104, 71]);
        assert_near(wide([0.9, 0.5, 0.5]), [255, 105, 124]);
        let skin = [224.0, 172.0, 105.0].map(|value| value / 255.0);
        assert_near(shown("smpte432", "bt709", skin), [235, 169, 91]);
        assert_near(shown("bt470bg", "bt709", skin), [227, 172, 107]);
        assert_near(shown("smpte170m", "smpte170m", skin), [222, 173, 105]);
        assert_near(shown("smpte431", "bt709", skin), [232, 169, 92]);
        assert_near(shown("film", "bt709", skin), [240, 170, 93]);
        assert_near(shown("bt470m", "bt709", skin), [248, 166, 93]);
        assert_near(shown("bt709", "linear", skin), [241, 214, 171]);
        assert_near(shown("bt709", "bt470m", skin), [226, 173, 104]);
        assert_near(shown("bt709", "bt470bg", skin), [218, 156, 81]);
    }

    #[test]
    fn the_curve_has_no_steps() {
        let result = |light: f32| light * gain(light);
        assert_eq!(result(1.0), 0.5);
        assert!((result(END) - 1.0).abs() < 1e-5);
        assert!((result(100.0) - 1.0).abs() < 1e-5);
        for step in 0..600 {
            let light = step as f32 / 100.0;
            let change = result(light + 0.01) - result(light);
            assert!((-1e-5..=0.0051).contains(&change), "{light}: {change}");
        }
    }
}

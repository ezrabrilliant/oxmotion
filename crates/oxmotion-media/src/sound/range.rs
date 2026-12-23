//! Which parts of the files have to be decoded.

use std::ops::Range;

use oxmotion_core::SAMPLE_RATE;

use super::track::Soundtrack;

/// Parts are decoded in steps of 10 seconds. So a sound that is moved a bit in the preview
/// doesn't have to be decoded again.
const STEP: u64 = 10 * SAMPLE_RATE as u64;

/// Parts with less than this between them, in samples of the file, are decoded as one. FFmpeg
/// has to go through all that comes before a part anyway, so this only takes some disk space: a
/// minute is 23 MB.
const GAP: u64 = 60 * SAMPLE_RATE as u64;

/// What is decoded after the end of what is needed, in seconds. To change the speed, a bit
/// more is needed than what is heard.
pub(super) const MARGIN: f64 = 0.1;

/// A part of a file that one or more clips need.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Need {
    pub(super) src: String,
    /// In samples of the file.
    pub(super) range: Range<u64>,
    /// The clips that need it.
    pub(super) clips: Vec<usize>,
}

/// The parts that the clips need. Parts that are close to each other are one.
pub(super) fn needs(track: &Soundtrack) -> Vec<Need> {
    let mut single: Vec<Need> = track
        .clips()
        .iter()
        .enumerate()
        .map(|(index, clip)| {
            let sound = &clip.sound;
            // A loop comes back to its start, if it is shorter than the time that it plays.
            let is_from_start = sound.is_loop || clip.lead(track.fps()) > 0.0;
            let first = if is_from_start { 0.0 } else { sound.elapsed };
            let last = clip.elapsed(clip.volumes.len(), track.fps());
            let end = sound.end.unwrap_or(f64::INFINITY);
            let last = (sound.start + last).min(end) + MARGIN * sound.rate.max(1.0);
            Need {
                src: sound.src.clone(),
                range: samples(sound.start + first) / STEP * STEP
                    ..samples(last).div_ceil(STEP) * STEP,
                clips: vec![index],
            }
        })
        .collect();
    single.sort_by(|a, b| {
        let key = |need: &Need| (need.range.start, need.range.end);
        (a.src.cmp(&b.src)).then(key(a).cmp(&key(b)))
    });
    let mut needs: Vec<Need> = Vec::new();
    for need in single {
        match needs.last_mut() {
            Some(last) if last.src == need.src && need.range.start <= last.range.end + GAP => {
                last.range.end = last.range.end.max(need.range.end);
                last.clips.extend(need.clips);
            }
            _ => needs.push(need),
        }
    }
    needs
}

/// The number of samples in a time of the file. For a time that no file has, it stays so small
/// that one can calculate with it.
pub(super) fn samples(seconds: f64) -> u64 {
    const MOST: f64 = (1u64 << 53) as f64;
    (seconds * f64::from(SAMPLE_RATE)).round().min(MOST) as u64
}

#[cfg(test)]
mod tests {
    use oxmotion_core::Sound;

    use super::*;

    fn sound(src: &str, start: f64) -> Sound {
        Sound {
            src: src.into(),
            start,
            end: None,
            elapsed: 0.0,
            rate: 1.0,
            is_loop: false,
            volume: 1.0,
            is_of_video: false,
            source: None,
        }
    }

    /// The parts that sounds of `seconds` need, in seconds, and which sounds need them.
    fn parts(sounds: &[(Sound, u32)]) -> Vec<(String, Range<u64>, Vec<usize>)> {
        let mut track = Soundtrack::new(10.0);
        let frames = sounds
            .iter()
            .map(|(_, seconds)| seconds * 10)
            .max()
            .unwrap();
        for frame in 0..frames {
            let on = sounds.iter().filter(|(_, seconds)| frame < seconds * 10);
            let sounds = on.map(|(sound, _)| Sound {
                elapsed: sound.elapsed + f64::from(frame) / 10.0 * sound.rate,
                ..sound.clone()
            });
            track.push(sounds.collect());
        }
        let seconds = |range: Range<u64>| range.start / 48_000..range.end / 48_000;
        let needs = needs(&track).into_iter();
        needs
            .map(|need| (need.src, seconds(need.range), need.clips))
            .collect()
    }

    #[test]
    fn only_what_is_played_is_decoded() {
        let trimmed = Sound {
            end: Some(63.0),
            ..sound("a", 61.0)
        };
        assert_eq!(parts(&[(trimmed, 2)]), [("a".into(), 60..70, vec![0])]);
        assert_eq!(
            parts(&[(sound("a", 0.0), 12)]),
            [("a".into(), 0..20, vec![0])]
        );
        // The last bit of a part can be needed for the change of the speed.
        assert_eq!(
            parts(&[(sound("a", 0.0), 10)]),
            [("a".into(), 0..20, vec![0])]
        );
    }

    #[test]
    fn a_file_is_decoded_once_for_parts_that_are_close() {
        let sounds = [
            (sound("b", 0.0), 3),
            (sound("a", 35.0), 3),
            (sound("a", 0.0), 15),
            (sound("a", 18.0), 4),
            (sound("a", 105.0), 3),
            (sound("a", 300.0), 3),
        ];
        assert_eq!(
            parts(&sounds),
            [
                ("a".into(), 0..110, vec![2, 3, 1, 4]),
                ("a".into(), 300..310, vec![5]),
                ("b".into(), 0..10, vec![0]),
            ]
        );
    }

    #[test]
    fn a_loop_needs_its_start() {
        let looped = Sound {
            is_loop: true,
            elapsed: 25.0,
            ..sound("a", 5.0)
        };
        assert_eq!(parts(&[(looped, 3)]), [("a".into(), 0..40, vec![0])]);
    }

    #[test]
    fn a_faster_sound_needs_more_of_its_file() {
        let fast = Sound {
            rate: 4.0,
            ..sound("a", 0.0)
        };
        let normal = sound("a", 0.0);
        assert_eq!(
            parts(&[(fast, 6), (normal, 6)]),
            [("a".into(), 0..30, vec![1, 0])]
        );
    }

    #[test]
    fn a_sound_can_begin_before_its_first_frame() {
        // It began half a frame earlier, at 9.97 seconds of the file.
        let mut track = Soundtrack::new(10.0);
        track.push(Vec::new());
        track.push(vec![Sound {
            elapsed: 0.05,
            ..sound("a", 9.97)
        }]);
        assert_eq!(needs(&track)[0].range, 0..20 * u64::from(SAMPLE_RATE));
    }

    #[test]
    fn a_part_that_no_file_has_is_not_too_far_away_to_calculate() {
        assert_eq!(
            parts(&[(sound("a", 1e300), 1), (sound("a", 0.0), 1)]).len(),
            2
        );
    }
}

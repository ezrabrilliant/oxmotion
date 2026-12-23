use std::ops::Range;
use std::sync::Arc;

use oxmotion_core::Warning;

use super::decode::Decoded;
use super::error::{SoundError, SoundProblem};
use super::range::samples;
use super::track::{Clip, Soundtrack};

/// How much too loud several sounds have to be together until it is worth a warning. Many files
/// are a bit too loud on their own, because MP3 and AAC change the waveform.
const TOO_LOUD: f32 = 1.12;

/// A decoded part of a file.
#[derive(Debug, Clone)]
pub(super) struct Part {
    /// Where it begins, in samples of the file.
    pub(super) start: u64,
    pub(super) decoded: Arc<Decoded>,
}

/// Adds up the sounds of a video, one frame after the other.
pub struct Mix {
    track: Soundtrack,
    /// One for each clip.
    voices: Vec<Voice>,
    frame: u32,
    sum: Vec<[f32; 2]>,
    /// The samples of one clip.
    own: Vec<[f32; 2]>,
    /// The loudest place at which several sounds are too loud together, and its frame.
    loudest: Option<(f32, u32)>,
}

/// Where the samples of a clip come from.
struct Voice {
    decoded: Arc<Decoded>,
    /// The part of `decoded` that it plays, once or again and again.
    range: Range<u64>,
    is_loop: bool,
    /// How many samples of the range have played when the clip begins.
    elapsed: u64,
}

impl Voice {
    fn new(clip: &Clip, part: Part, fps: f64) -> Self {
        let sound = &clip.sound;
        // A decoded sample is `rate` samples of the file.
        let decoded = |seconds: f64| (samples(seconds) as f64 / sound.rate).round() as u64;
        let before = (part.start as f64 / sound.rate).round() as u64;
        let start = decoded(sound.start).saturating_sub(before);
        let length = part.decoded.length;
        // Not all of a long file is decoded. Then the clip is over before it gets there.
        let end = match sound.end {
            Some(end) => decoded(end).saturating_sub(before).min(length),
            None => length,
        };
        let is_all_there =
            sound.end.is_some() || start + decoded(clip.elapsed(clip.volumes.len(), fps)) > length;
        Voice {
            range: start..end.max(start),
            is_loop: sound.is_loop && is_all_there,
            elapsed: decoded(sound.elapsed),
            decoded: part.decoded,
        }
    }

    /// Reads what the clip plays from its sample `position` on. Returns whether there is
    /// anything.
    fn read(&self, position: u64, samples: &mut [[f32; 2]]) -> std::io::Result<bool> {
        let length = self.range.end - self.range.start;
        let mut position = self.elapsed + position;
        if length == 0 || (position >= length && !self.is_loop) {
            return Ok(false);
        }
        let mut rest = samples;
        while !rest.is_empty() {
            if self.is_loop {
                position %= length;
            }
            let left = usize::try_from(length.saturating_sub(position)).unwrap_or(usize::MAX);
            if left == 0 {
                rest.fill([0.0; 2]);
                break;
            }
            let (now, later) = rest.split_at_mut(left.min(rest.len()));
            self.decoded.read(self.range.start + position, now)?;
            position += now.len() as u64;
            rest = later;
        }
        Ok(true)
    }
}

impl Mix {
    /// `parts` has the decoded sound of each clip.
    pub(super) fn new(track: Soundtrack, parts: Vec<Part>) -> Self {
        let voices = track.clips().iter().zip(parts);
        let voices = voices.map(|(clip, part)| Voice::new(clip, part, track.fps()));
        Mix {
            voices: voices.collect(),
            track,
            frame: 0,
            sum: Vec::new(),
            own: Vec::new(),
            loudest: None,
        }
    }

    /// The samples of the next frame, from -1 to 1, or `None` after the last one.
    pub fn next_frame(&mut self) -> Result<Option<&[[f32; 2]]>, SoundError> {
        let frame = self.frame;
        if frame >= self.track.frames() {
            return Ok(None);
        }
        self.frame += 1;
        let position = self.track.samples_before(frame);
        let count = (self.track.samples_before(frame + 1) - position) as usize;
        self.sum.clear();
        self.sum.resize(count, [0.0; 2]);
        let mut playing = 0;
        for (clip, voice) in self.track.clips().iter().zip(&self.voices) {
            let index = frame.checked_sub(clip.first_frame);
            let Some(volume) = index.and_then(|index| clip.volumes.get(index as usize)) else {
                continue;
            };
            // The volume changes evenly until the next frame. A jump at each frame would be
            // heard as a buzz.
            let index = (frame - clip.first_frame) as usize;
            let next = clip.volumes.get(index + 1).unwrap_or(volume);
            if *volume <= 0.0 && *next <= 0.0 {
                continue;
            }
            self.own.resize(count, [0.0; 2]);
            let start = self.track.samples_before(clip.first_frame);
            let is_there = voice
                .read(position - start, &mut self.own)
                .map_err(|error| SoundError {
                    location: clip.sound.source.clone(),
                    problem: SoundProblem::Storage(error),
                })?;
            if !is_there {
                continue;
            }
            playing += 1;
            let step = (next - volume) / count as f32;
            for (i, (sum, own)) in self.sum.iter_mut().zip(&self.own).enumerate() {
                let volume = volume + step * i as f32;
                sum[0] += own[0] * volume;
                sum[1] += own[1] * volume;
            }
        }
        let channels = self.sum.as_flattened_mut();
        if playing > 1 {
            let peak = channels.iter().fold(0.0, |peak: f32, v| peak.max(v.abs()));
            if peak > self.loudest.map_or(TOO_LOUD, |(loudest, _)| loudest) {
                self.loudest = Some((peak, frame));
            }
        }
        for value in channels {
            *value = value.clamp(-1.0, 1.0);
        }
        Ok(Some(&self.sum))
    }

    /// Whether the sounds were too loud together so far. `first_frame` is the number of the
    /// first frame in the composition.
    pub fn warning(&self, first_frame: u32) -> Option<Warning> {
        let (peak, frame) = self.loudest?;
        let decibels = 20.0 * peak.log10();
        let frame = first_frame + frame;
        Some(Warning {
            message: format!(
                "the sounds are too loud together, by up to {decibels:.0} dB in frame {frame}, so they sound distorted there; play some of them with a lower volume"
            ),
            group: Some("sound.loud".into()),
            hint: false,
            source: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use oxmotion_core::Sound;

    use super::*;

    /// A file whose samples are 0.001, 0.002, … on the left, and their negative on the right.
    fn ramp(length: u64) -> Arc<Decoded> {
        let mut file = tempfile::tempfile().unwrap();
        for i in 1..=length {
            let value = i as f32 / 1000.0;
            file.write_all(&value.to_le_bytes()).unwrap();
            file.write_all(&(-value).to_le_bytes()).unwrap();
        }
        Arc::new(Decoded::new(file, length))
    }

    /// A sound whose times are given in samples.
    fn sound(start: u64, end: Option<u64>, elapsed: u64) -> Sound {
        let seconds = |samples: u64| samples as f64 / 48_000.0;
        Sound {
            src: "a".into(),
            start: seconds(start),
            end: end.map(seconds),
            elapsed: seconds(elapsed),
            rate: 1.0,
            is_loop: false,
            volume: 1.0,
            source: None,
        }
    }

    /// The left channel of a video with frames of 10 samples, in thousandths. Each sound is
    /// given with the frames in which it is on, and with a part of the file that starts at a
    /// sample.
    fn mix(frames: u32, sounds: &[(Range<u32>, Sound)], part: &Part) -> (Vec<i32>, Mix) {
        let fps = 4800.0;
        let mut track = Soundtrack::new(fps);
        for frame in 0..frames {
            let on = sounds.iter().filter(|(range, _)| range.contains(&frame));
            let now = on.map(|(range, sound)| Sound {
                elapsed: sound.elapsed + f64::from(frame - range.start) / fps * sound.rate,
                ..sound.clone()
            });
            track.push(now.collect());
        }
        let parts = vec![part.clone(); track.clips().len()];
        let mut mix = Mix::new(track, parts);
        let mut left = Vec::new();
        while let Some(samples) = mix.next_frame().unwrap() {
            assert_eq!(samples.len(), 10);
            assert!(samples.iter().all(|[left, right]| *left == -right));
            left.extend(samples.iter().map(|s| (s[0] * 1000.0).round() as i32));
        }
        (left, mix)
    }

    fn whole(length: u64) -> Part {
        Part {
            start: 0,
            decoded: ramp(length),
        }
    }

    #[test]
    fn a_sound_starts_with_its_frame_and_ends_with_its_file() {
        let (left, _) = mix(5, &[(1..5, sound(0, None, 0))], &whole(25));
        let expected: Vec<i32> = [0; 10].into_iter().chain(1..=25).chain([0; 15]).collect();
        assert_eq!(left, expected);
    }

    #[test]
    fn a_trimmed_sound_plays_only_its_part() {
        let trimmed = sound(100, Some(115), 0);
        let expected: Vec<i32> = (101..=115).chain([0; 15]).collect();
        assert_eq!(mix(3, &[(0..3, trimmed.clone())], &whole(200)).0, expected);
        // The same with a file of which only the second hundred was decoded.
        let part = Part {
            start: 90,
            decoded: ramp(50),
        };
        let expected: Vec<i32> = (11..=25).chain([0; 15]).collect();
        assert_eq!(mix(3, &[(0..3, trimmed)], &part).0, expected);
        // It was on before the video began.
        let late = sound(100, None, 7);
        let expected: Vec<i32> = (108..=117).collect();
        assert_eq!(mix(1, &[(0..1, late)], &whole(200)).0, expected);
    }

    #[test]
    fn a_loop_starts_again_without_a_break() {
        let looped = |sound: Sound| Sound {
            is_loop: true,
            ..sound
        };
        let (left, _) = mix(3, &[(0..3, looped(sound(0, None, 0)))], &whole(7));
        let expected: Vec<i32> = (0..30).map(|i| i % 7 + 1).collect();
        assert_eq!(left, expected);
        let (left, _) = mix(3, &[(0..3, looped(sound(10, Some(14), 5)))], &whole(100));
        let expected: Vec<i32> = (0..30).map(|i| (i + 5) % 4 + 11).collect();
        assert_eq!(left, expected);
        // The part isn't over yet, so nothing repeats.
        let (left, _) = mix(3, &[(0..3, looped(sound(0, Some(90), 0)))], &whole(100));
        assert_eq!(left, (1..=30).collect::<Vec<i32>>());
        assert_eq!(
            mix(2, &[(0..2, looped(sound(0, None, 0)))], &whole(0)).0,
            [0; 20]
        );
    }

    #[test]
    fn sounds_add_up() {
        let sounds = [(0..2, sound(0, None, 0)), (1..2, sound(100, None, 0))];
        let expected: Vec<i32> = (1..=10).chain((11..=20).map(|i| i + i + 90)).collect();
        assert_eq!(mix(2, &sounds, &whole(200)).0, expected);
    }

    #[test]
    fn the_volume_changes_evenly_between_frames() {
        let mut track = Soundtrack::new(4800.0);
        for (frame, volume) in [0.0, 1.0, 1.0, 0.0, 0.0].into_iter().enumerate() {
            track.push(vec![Sound {
                volume,
                ..sound(99, Some(100), frame as u64 * 10)
            }]);
        }
        // One value again and again, so that only the volume changes.
        let part = whole(100);
        let looped = |clip: &Clip| Voice {
            is_loop: true,
            ..Voice::new(clip, part.clone(), 4800.0)
        };
        let voices = track.clips().iter().map(looped).collect();
        let mut mix = Mix {
            voices,
            ..Mix::new(track, vec![part.clone()])
        };
        let mut left = Vec::new();
        while let Some(samples) = mix.next_frame().unwrap() {
            left.extend(samples.iter().map(|s| (s[0] * 1000.0).round() as i32));
        }
        let up = (0..10).map(|i| i * 10);
        let down = (1..=10).rev().map(|i| i * 10);
        let expected: Vec<i32> = up.chain([100; 10]).chain(down).chain([0; 20]).collect();
        assert_eq!(left, expected);
    }

    #[test]
    fn a_mix_that_is_too_loud_is_cut_off_and_reported() {
        let one = sound(900, None, 0);
        let (left, single) = mix(2, &[(0..2, sound(1100, None, 0))], &whole(2000));
        assert_eq!(left, [1000; 20]);
        assert_eq!(single.warning(0), None);
        let (left, both) = mix(3, &[(0..3, one.clone()), (1..2, one)], &whole(2000));
        assert_eq!(left[..10], (901..=910).collect::<Vec<i32>>());
        assert_eq!(left[10..20], [1000; 10]);
        assert_eq!(
            both.warning(30).unwrap().message,
            "the sounds are too loud together, by up to 5 dB in frame 31, so they sound distorted there; play some of them with a lower volume"
        );
    }

    #[test]
    fn frames_that_are_not_whole_samples_do_not_drift() {
        let track = {
            let mut track = Soundtrack::new(29.97);
            for frame in 0..2997 {
                track.push(
                    vec![sound(0, None, 0)]
                        .into_iter()
                        .map(|s| Sound {
                            elapsed: f64::from(frame) / 29.97,
                            ..s
                        })
                        .collect(),
                );
            }
            track
        };
        assert_eq!(track.clips().len(), 1);
        let mut mix = Mix::new(track, vec![whole(10)]);
        let mut count = 0;
        while let Some(samples) = mix.next_frame().unwrap() {
            assert!((1601..=1602).contains(&samples.len()));
            count += samples.len();
        }
        assert_eq!(count, 4_800_000);
    }
}

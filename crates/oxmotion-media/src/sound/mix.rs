use std::io;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_core::{SAMPLE_RATE, Sound, Warning};

use super::error::{SoundError, SoundProblem};
use super::range::{MARGIN, samples};
use super::recording::Recording;
use super::stretch::{Source, Stretch};
use super::track::{Clip, Soundtrack};

/// How much too loud several sounds have to be together until it is worth a warning. Many files
/// are a bit too loud on their own, because MP3 and AAC change the waveform.
const TOO_LOUD: f32 = 1.12;

/// A decoded part of a file.
#[derive(Debug, Clone)]
pub(super) struct Part {
    /// Where it begins, in samples of the file.
    pub(super) start: u64,
    pub(super) decoded: Arc<Recording>,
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

/// Plays a clip.
struct Voice {
    range: ClipRange,
    /// The number of samples of the range that have played at the start of the video. It is
    /// negative if the clip begins later.
    start: f64,
    rate: f64,
    /// There is none while nothing is heard.
    stretch: Option<Stretch>,
}

/// The part of a file that a clip plays, once or again and again.
struct ClipRange {
    decoded: Arc<Recording>,
    /// In samples of `decoded`.
    range: Range<u64>,
    is_loop: bool,
}

impl ClipRange {
    fn new(sound: &Sound, part: Part) -> Self {
        let decoded = |seconds: f64| samples(seconds).saturating_sub(part.start);
        let start = decoded(sound.start);
        let mut end = sound.end.map_or(u64::MAX, decoded);
        // Not all of a long file is decoded. Then the clip is over before it gets there. The
        // loop of a video is as long as its pictures, with silence if the sound is shorter.
        if !(sound.is_loop && sound.is_of_video) {
            end = end.min(part.decoded.length());
        }
        ClipRange {
            range: start..end.max(start),
            is_loop: sound.is_loop,
            decoded: part.decoded,
        }
    }

    fn length(&self) -> u64 {
        self.range.end - self.range.start
    }

    /// Whether the file is over before the part begins.
    fn start_is_after_the_end(&self) -> bool {
        self.range.start >= self.decoded.length()
    }
}

impl Source for ClipRange {
    fn read(&self, place: i64, samples: &mut [[f32; 2]]) -> io::Result<()> {
        let before = usize::try_from(place.min(0).unsigned_abs()).unwrap_or(usize::MAX);
        let (before, samples) = samples.split_at_mut(before.min(samples.len()));
        before.fill([0.0; 2]);
        let mut place = place.max(0) as u64;
        let length = self.length();
        if self.is_loop && length > 0 {
            place %= length;
        }
        let count = |left: u64| usize::try_from(left).unwrap_or(usize::MAX);
        let left = count(length.saturating_sub(place)).min(samples.len());
        let (now, later) = samples.split_at_mut(left);
        self.decoded.read(self.range.start + place, now)?;
        if !self.is_loop || length == 0 {
            later.fill([0.0; 2]);
            return Ok(());
        }
        // The next round, until all of the part is there. The rounds after it are the same.
        let next = count(place).min(later.len());
        self.decoded.read(self.range.start, &mut later[..next])?;
        for index in left + next..samples.len() {
            samples[index] = samples[index - length as usize];
        }
        Ok(())
    }
}

impl Voice {
    fn new(clip: &Clip, part: Part, fps: f64) -> Self {
        let sound = &clip.sound;
        let start = sound.elapsed - f64::from(clip.first_frame) / fps * sound.rate;
        Voice {
            range: ClipRange::new(sound, part),
            start: start * f64::from(SAMPLE_RATE),
            rate: sound.rate,
            stretch: None,
        }
    }

    /// Plays on from a sample of the video. Returns whether there is anything.
    fn read(&mut self, sample: u64, samples: &mut [[f32; 2]]) -> io::Result<bool> {
        let place = |sample: u64| self.start + sample as f64 * self.rate;
        let length = self.range.length() as f64;
        // With another speed, it can end a bit late.
        let end = length + MARGIN * f64::from(SAMPLE_RATE) * self.rate.max(1.0);
        if length == 0.0 || (place(sample) > end && !self.range.is_loop) {
            return Ok(false);
        }
        let begin = nearest_sample(-self.start / self.rate).max(sample);
        let before = usize::try_from(begin - sample).unwrap_or(usize::MAX);
        let (before, samples) = samples.split_at_mut(before.min(samples.len()));
        before.fill([0.0; 2]);
        let place = place(begin);
        let stretch = self.stretch.get_or_insert_with(Stretch::new);
        stretch.read(&self.range, place, self.rate, samples)?;
        Ok(true)
    }
}

/// The sample that is nearest to a time, which is given in samples. A time that isn't exact
/// doesn't make a difference.
fn nearest_sample(time: f64) -> u64 {
    (time - 0.5 - 1e-3).ceil().max(0.0) as u64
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

    /// Whether there is nothing to play, because it was all of videos without a sound.
    pub fn is_empty(&self) -> bool {
        self.voices.is_empty()
    }

    /// The samples of the next frame, from -1 to 1, or `None` after the last one.
    pub fn next_frame(&mut self) -> Result<Option<&[[f32; 2]]>, SoundError> {
        let frame = self.frame;
        if frame >= self.track.frames() {
            return Ok(None);
        }
        self.frame += 1;
        let start = self.track.samples_before(frame);
        let count = (self.track.samples_before(frame + 1) - start) as usize;
        self.sum.clear();
        self.sum.resize(count, [0.0; 2]);
        self.own.resize(count, [0.0; 2]);
        let mut playing = 0;
        for (clip, voice) in self.track.clips().iter().zip(&mut self.voices) {
            let Some((volume, next)) = clip.volume(frame, self.track.fps()) else {
                continue;
            };
            if volume <= 0.0 && next <= 0.0 {
                voice.stretch = None;
                continue;
            }
            let is_there = voice
                .read(start, &mut self.own)
                .map_err(|error| SoundError::new(&clip.sound, error.into()))?;
            if !is_there {
                continue;
            }
            if clip.cut > 0.0 && clip.is_last(frame) {
                let end = f64::from(frame + 1) / self.track.fps() - clip.cut;
                let end = nearest_sample(end * f64::from(SAMPLE_RATE)).saturating_sub(start);
                self.own[count.min(end as usize)..].fill([0.0; 2]);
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

    /// Writes the whole sound into a file, or nothing if there are no frames. It stops early
    /// once `cancelled` is true.
    pub fn record(&mut self, cancelled: &AtomicBool) -> Result<Option<Recording>, SoundError> {
        let storage = |error| SoundError {
            location: None,
            is_of_video: false,
            problem: SoundProblem::Storage(error),
        };
        let mut recording = Recording::new().map_err(storage)?;
        while let Some(samples) = self.next_frame()? {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            recording.write(samples).map_err(storage)?;
        }
        Ok((recording.length() > 0).then_some(recording))
    }

    /// What doesn't sound as intended, as far as it was mixed. `first_frame` is the number of
    /// the first frame in the composition.
    pub fn warnings(&self, first_frame: u32) -> Vec<Warning> {
        let mut warnings = Vec::new();
        for (clip, voice) in self.track.clips().iter().zip(&self.voices) {
            // The sound of a video can end before its pictures.
            let has_to_sound = clip.sound.start > 0.0 && !clip.sound.is_of_video;
            if has_to_sound && voice.range.start_is_after_the_end() {
                let src = &clip.sound.src;
                warnings.push(Warning {
                    message: format!(
                        "the sound {src:?} is over before `trimBefore`, so nothing of it is heard"
                    ),
                    group: None,
                    hint: false,
                    source: clip.sound.source.clone(),
                });
            }
        }
        if let Some(clip) = self.track.jumping() {
            let src = &clip.sound.src;
            let frame = first_frame + clip.first_frame;
            warnings.push(Warning {
                message: format!(
                    "the sound {src:?} is at an unexpected place of its file in each frame from frame {frame} on, so it buzzes; its `playbackRate` and `trimBefore` can't change while it plays"
                ),
                group: None,
                hint: false,
                source: clip.sound.source.clone(),
            });
        }
        if let Some((peak, frame)) = self.loudest {
            let decibels = 20.0 * peak.log10();
            let frame = first_frame + frame;
            warnings.push(Warning {
                message: format!(
                    "the sounds are too loud together, by up to {decibels:.0} dB in frame {frame}, so they sound distorted there; play some of them with a lower volume"
                ),
                group: Some("sound.loud".into()),
                hint: false,
                source: None,
            });
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::super::stretch::tests::hits;
    use super::*;

    /// A file with the same on both sides, or its negative on the right.
    fn file(length: u64, right: f32, value: impl Fn(u64) -> f32) -> Arc<Recording> {
        let samples = (0..length).map(value).map(|value| [value, value * right]);
        let mut file = Recording::new().unwrap();
        file.write(&samples.collect::<Vec<_>>()).unwrap();
        Arc::new(file)
    }

    /// A file whose samples are 0.001, 0.002, … on the left, and their negative on the right.
    fn ramp(length: u64) -> Arc<Recording> {
        file(length, -1.0, |i| (i + 1) as f32 / 1000.0)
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
            is_of_video: false,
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
            // One value again and again, so that only the volume changes.
            track.push(vec![Sound {
                volume,
                is_loop: true,
                ..sound(99, Some(100), frame as u64 * 10)
            }]);
        }
        let mut mix = Mix::new(track, vec![whole(100)]);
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
        assert_eq!(single.warnings(0), []);
        let (left, both) = mix(3, &[(0..3, one.clone()), (1..2, one)], &whole(2000));
        assert_eq!(left[..10], (901..=910).collect::<Vec<i32>>());
        assert_eq!(left[10..20], [1000; 10]);
        assert_eq!(
            both.warnings(30)[0].message,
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

    /// Rounds of 14.5 samples, each of which starts with a 1.
    #[test]
    fn a_sound_can_start_and_end_between_two_frames() {
        let mut track = Soundtrack::new(4800.0);
        for frame in 0..=6 {
            let elapsed = f64::from(frame) * 10.0 % 14.5;
            let sounds = vec![Sound {
                elapsed: elapsed / 48_000.0,
                ..sound(0, None, 0)
            }];
            if frame < 6 {
                track.push(sounds);
            } else {
                track = track.look_ahead(sounds);
            }
        }
        let parts = vec![whole(100); track.clips().len()];
        let mut mix = Mix::new(track, parts);
        let mut left = Vec::new();
        while let Some(samples) = mix.next_frame().unwrap() {
            left.extend(samples.iter().map(|s| (s[0] * 1000.0).round() as i32));
        }
        let starts: Vec<usize> = (0..left.len()).filter(|&i| left[i] == 1).collect();
        assert_eq!(starts, [0, 14, 29, 43, 58]);
        // Nothing is heard twice or not at all.
        for two in left.windows(2) {
            assert!(two[1] == two[0] + 1 || two[1] == 1, "{left:?}");
        }
    }

    /// At twice the speed, the first of the ten samples that play before the frame are the first
    /// five of the video that aren't silent.
    #[test]
    fn a_fast_sound_can_start_between_two_frames() {
        let mut track = Soundtrack::new(4800.0);
        track.push(Vec::new());
        track.push(vec![Sound {
            rate: 2.0,
            ..sound(0, None, 10)
        }]);
        let mut mix = Mix::new(track, vec![whole(2000)]);
        let first = mix.next_frame().unwrap().unwrap();
        let left = first.iter().map(|s| (s[0] * 1000.0).round() as i32);
        assert_eq!(left.collect::<Vec<_>>(), [0, 0, 0, 0, 0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_fast_sound_goes_on_at_the_right_place_after_silence() {
        let mut track = Soundtrack::new(4800.0);
        for (frame, volume) in [1.0, 0.0, 0.0, 0.0, 1.0].into_iter().enumerate() {
            track.push(vec![Sound {
                rate: 2.0,
                volume,
                ..sound(0, None, frame as u64 * 20)
            }]);
        }
        let mut mix = Mix::new(track, vec![whole(900)]);
        for _ in 0..3 {
            mix.next_frame().unwrap();
        }
        // It gets louder, from the sample at which it would be if it had been heard.
        let samples = mix.next_frame().unwrap().unwrap();
        for (index, [left, _]) in samples.iter().enumerate() {
            let volume = index as f32 / 10.0;
            let there = (61 + index) as f32 / 1000.0;
            assert!((left - volume * there).abs() < 1e-6, "{index}: {left}");
        }
    }

    #[test]
    fn a_loop_at_another_speed_does_not_drift() {
        // A hit at the start of each second.
        let decoded = file(48_000, 1.0, |i| {
            let time = i as f32 / 48_000.0;
            (-60.0 * time).exp() * (time * 6000.0).cos()
        });
        for rate in [0.7, 1.0, 1.3, 2.0] {
            let mut track = Soundtrack::new(30.0);
            for frame in 0..590 {
                track.push(vec![Sound {
                    elapsed: f64::from(frame) / 30.0 * rate,
                    rate,
                    is_loop: true,
                    ..sound(0, None, 0)
                }]);
            }
            let part = Part {
                start: 0,
                decoded: decoded.clone(),
            };
            let mut mix = Mix::new(track, vec![part]);
            let mut left = Vec::new();
            while let Some(samples) = mix.next_frame().unwrap() {
                left.extend(samples.iter().map(|s| s[0]));
            }
            let hits = hits(&left);
            let count = (590.0 / 30.0 * rate).ceil() as usize;
            assert_eq!(hits.len(), count, "{rate}: {hits:?}");
            for (round, hit) in hits.iter().enumerate() {
                let late = *hit as f64 / 48.0 - round as f64 * 1000.0 / rate;
                assert!(late.abs() < 20.0, "{rate}, round {round}: {late} ms");
            }
        }
    }

    #[test]
    fn a_part_after_the_end_of_the_file_is_reported() {
        let (left, late) = mix(1, &[(0..1, sound(100, None, 0))], &whole(50));
        assert_eq!(left, [0; 10]);
        assert_eq!(
            late.warnings(0)[0].message,
            "the sound \"a\" is over before `trimBefore`, so nothing of it is heard"
        );
    }
}

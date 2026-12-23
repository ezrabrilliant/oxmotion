use oxmotion_core::{SAMPLE_RATE, Sound};

/// How far a sound may be from where it has to be in the next frame, in seconds, to go on
/// there. This is more than all rounding errors, and less than a sample.
const TOLERANCE: f64 = 1e-5;

/// What a video plays. It gets the sounds of one frame after the other, and joins those that go
/// on in the next frame into clips.
///
/// Elements aren't followed from frame to frame. Two sounds that can go on in the same place are
/// the same part of the same file at the same time, so it doesn't matter which one does.
#[derive(Debug, Clone, PartialEq)]
pub struct Soundtrack {
    fps: f64,
    frames: u32,
    clips: Vec<Clip>,
    /// The clips that play in the last frame.
    playing: Vec<usize>,
}

/// A sound that plays without a break.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// What it plays in its first frame.
    pub sound: Sound,
    pub first_frame: u32,
    /// How loud it is at the start of each of its frames.
    pub volumes: Vec<f32>,
}

impl Clip {
    /// How many seconds of the file have played at the start of its frame `index`.
    pub(super) fn elapsed(&self, index: usize, fps: f64) -> f64 {
        self.sound.elapsed + index as f64 * self.sound.rate / fps
    }

    fn goes_on(&self, sound: &Sound, fps: f64) -> bool {
        let part = |sound: &Sound| (sound.start, sound.end, sound.rate, sound.is_loop);
        self.sound.src == sound.src
            && part(&self.sound) == part(sound)
            && (self.elapsed(self.volumes.len(), fps) - sound.elapsed).abs() < TOLERANCE
    }
}

impl Soundtrack {
    /// A soundtrack without frames.
    pub fn new(fps: f64) -> Self {
        Soundtrack {
            fps,
            frames: 0,
            clips: Vec::new(),
            playing: Vec::new(),
        }
    }

    /// Adds the next frame.
    pub fn push(&mut self, sounds: Vec<Sound>) {
        let mut before = std::mem::take(&mut self.playing);
        for sound in sounds {
            let same = before
                .iter()
                .position(|&clip| self.clips[clip].goes_on(&sound, self.fps));
            let clip = match same {
                Some(index) => {
                    let clip = before.remove(index);
                    self.clips[clip].volumes.push(sound.volume);
                    clip
                }
                None => {
                    self.clips.push(Clip {
                        first_frame: self.frames,
                        volumes: vec![sound.volume],
                        sound,
                    });
                    self.clips.len() - 1
                }
            };
            self.playing.push(clip);
        }
        self.frames += 1;
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    pub fn fps(&self) -> f64 {
        self.fps
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// The number of samples before a frame.
    pub fn samples_before(&self, frame: u32) -> u64 {
        (f64::from(frame) / self.fps * f64::from(SAMPLE_RATE)).round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(src: &str, elapsed: f64) -> Sound {
        Sound {
            src: src.into(),
            start: 0.0,
            end: None,
            elapsed,
            rate: 1.0,
            is_loop: false,
            volume: 1.0,
            source: None,
        }
    }

    /// The clips of 30 frames per second, as file, first frame and number of frames.
    fn clips(frames: Vec<Vec<Sound>>) -> Vec<(String, u32, usize)> {
        let mut track = Soundtrack::new(30.0);
        for sounds in frames {
            track.push(sounds);
        }
        let clips = track.clips().iter();
        clips
            .map(|clip| (clip.sound.src.clone(), clip.first_frame, clip.volumes.len()))
            .collect()
    }

    #[test]
    fn a_sound_that_goes_on_is_one_clip() {
        let frames = (0..90).map(|frame| match frame {
            20..60 => vec![sound("a", f64::from(frame - 20) / 30.0)],
            _ => vec![],
        });
        assert_eq!(clips(frames.collect()), [("a".into(), 20, 40)]);
    }

    #[test]
    fn a_jump_or_a_break_starts_a_new_clip() {
        // As in a <Loop> of 10 frames.
        let looped = (0..25).map(|frame| vec![sound("a", f64::from(frame % 10) / 30.0)]);
        let expected = [
            ("a".into(), 0, 10),
            ("a".into(), 10, 10),
            ("a".into(), 20, 5),
        ];
        assert_eq!(clips(looped.collect()), expected);
        // It goes on in time, but was off for a frame.
        let broken = [0, 1, 3, 4].map(|frame| (frame, vec![sound("a", f64::from(frame) / 30.0)]));
        let mut frames = vec![vec![]; 5];
        for (frame, sounds) in broken {
            frames[frame as usize] = sounds;
        }
        assert_eq!(clips(frames), [("a".into(), 0, 2), ("a".into(), 3, 2)]);
    }

    #[test]
    fn the_order_of_the_sounds_does_not_matter() {
        let at = |frame: u32| f64::from(frame) / 30.0;
        let frames = vec![
            vec![sound("a", at(0)), sound("b", at(5)), sound("a", at(9))],
            vec![sound("a", at(10)), sound("a", at(1)), sound("b", at(6))],
            vec![sound("b", at(7)), sound("a", at(2)), sound("a", at(11))],
        ];
        let expected = ["a", "b", "a"].map(|src| (src.to_string(), 0, 3));
        assert_eq!(clips(frames), expected);
    }

    #[test]
    fn two_equal_sounds_are_two_clips() {
        let frames = (0..4).map(|f| vec![sound("a", f64::from(f) / 30.0); 2]);
        assert_eq!(
            clips(frames.collect()),
            [("a".into(), 0, 4), ("a".into(), 0, 4)]
        );
    }

    #[test]
    fn another_speed_or_part_is_another_clip() {
        let mut track = Soundtrack::new(30.0);
        track.push(vec![sound("a", 0.0)]);
        let fast = Sound {
            rate: 2.0,
            ..sound("a", 1.0 / 30.0)
        };
        track.push(vec![fast.clone()]);
        let next = Sound {
            elapsed: 3.0 / 30.0,
            volume: 0.5,
            ..fast
        };
        track.push(vec![next.clone()]);
        track.push(vec![Sound {
            start: 1.0,
            elapsed: 5.0 / 30.0,
            ..next
        }]);
        let lengths: Vec<usize> = track.clips().iter().map(|c| c.volumes.len()).collect();
        assert_eq!(lengths, [1, 2, 1]);
        assert_eq!(track.clips()[1].volumes, [1.0, 0.5]);
        assert_eq!(track.frames(), 4);
    }

    #[test]
    fn an_hour_at_a_broadcast_rate_is_one_clip() {
        for fps in [23.976, 29.97, 59.94] {
            let mut track = Soundtrack::new(fps);
            let frames = (3600.0 * fps) as u32;
            for frame in 0..frames {
                track.push(vec![Sound {
                    rate: 0.7,
                    ..sound("a", f64::from(frame) * 0.7 / fps)
                }]);
            }
            assert_eq!(track.clips().len(), 1, "{fps}");
        }
    }
}

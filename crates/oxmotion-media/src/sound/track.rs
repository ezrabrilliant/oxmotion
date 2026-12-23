use oxmotion_core::{SAMPLE_RATE, Sound};

/// How far a sound may be from where it has to be in the next frame, in seconds, to go on
/// there. This is more than all rounding errors, and less than a sample.
const TOLERANCE: f64 = 1e-5;

/// How many frames in a row a sound has to be at another place of its file until that is
/// reported.
const JUMPS: u32 = 3;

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
    /// A clip that starts again and again.
    jumping: Option<usize>,
}

/// A sound that plays without a break.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// What it plays in its first frame.
    pub sound: Sound,
    pub first_frame: u32,
    /// How loud it is at the start of each of its frames.
    pub volumes: Vec<f32>,
    /// How many seconds before the end of its last frame it is over.
    pub(super) cut: f64,
    /// How many clips of one frame were there right before it, for the same element.
    jumps: u32,
}

impl Clip {
    /// How many seconds of the file have played at the start of its frame `index`.
    pub(super) fn elapsed(&self, index: usize, fps: f64) -> f64 {
        self.sound.elapsed + index as f64 / fps * self.sound.rate
    }

    /// How many seconds before its first frame it begins, if that is within the frame before.
    /// The parts of a `<Series>` can begin between two frames.
    pub(super) fn lead(&self, fps: f64) -> f64 {
        let lead = self.sound.elapsed / self.sound.rate;
        let is_there = self.first_frame > 0 && lead < 1.0 / fps - TOLERANCE;
        if is_there { lead } else { 0.0 }
    }

    /// How loud it is at the start and at the end of a frame of the video, or `None` if it
    /// doesn't play there.
    pub(super) fn volume(&self, frame: u32, fps: f64) -> Option<(f32, f32)> {
        if frame + 1 == self.first_frame && self.lead(fps) > 0.0 {
            return self.volumes.first().map(|&volume| (volume, volume));
        }
        let index = frame.checked_sub(self.first_frame)? as usize;
        let now = *self.volumes.get(index)?;
        // The volume changes evenly until the next frame. A jump at each frame would be heard
        // as a buzz.
        Some((now, self.volumes.get(index + 1).copied().unwrap_or(now)))
    }

    /// Whether a frame of the video is the last one in which it plays.
    pub(super) fn is_last(&self, frame: u32) -> bool {
        u64::from(frame) + 1 == u64::from(self.first_frame) + self.volumes.len() as u64
    }

    fn goes_on(&self, sound: &Sound, fps: f64) -> bool {
        let part = |sound: &Sound| {
            let Sound {
                start, end, rate, ..
            } = *sound;
            (start, end, rate, sound.is_loop, sound.is_of_video)
        };
        let elapsed = self.elapsed(self.volumes.len(), fps);
        self.sound.src == sound.src
            && part(&self.sound) == part(sound)
            && (elapsed - sound.elapsed).abs() < TOLERANCE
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
            jumping: None,
        }
    }

    /// Adds the next frame.
    pub fn push(&mut self, sounds: Vec<Sound>) {
        let mut before = std::mem::take(&mut self.playing);
        let first_new = self.clips.len();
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
                        cut: 0.0,
                        jumps: 0,
                    });
                    self.clips.len() - 1
                }
            };
            self.playing.push(clip);
        }
        // The same elements can be at another place of their file now.
        let (old, new) = self.clips.split_at_mut(first_new);
        for (index, new) in new.iter_mut().enumerate() {
            let element = |clip: &Clip| (clip.sound.src.clone(), clip.sound.source.clone());
            let same = before
                .iter()
                .position(|&clip| element(&old[clip]) == element(new));
            let Some(same) = same else {
                continue;
            };
            let old = &mut old[before.swap_remove(same)];
            // As in a <Loop> whose rounds aren't a whole number of frames.
            old.cut = new.lead(self.fps);
            if old.volumes.len() == 1 {
                new.jumps = old.jumps + 1;
                if new.jumps == JUMPS {
                    self.jumping.get_or_insert(first_new + index);
                }
            }
        }
        self.frames += 1;
    }

    /// Says what would play in the frame after the last one, if the video ends earlier than its
    /// composition. The end of the last frame depends on it: its volume moves on to that of the
    /// next one, and a sound can start between the two.
    pub fn look_ahead(mut self, sounds: Vec<Sound>) -> Self {
        let jumping = self.jumping;
        self.push(sounds);
        self.frames -= 1;
        self.jumping = jumping;
        let (fps, frames) = (self.fps, self.frames);
        let is_heard = |clip: &Clip| clip.first_frame < frames || clip.lead(fps) > 0.0;
        // The others are the last ones, so the places of those that stay are the same.
        self.clips.retain(is_heard);
        self.playing.clear();
        self
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    pub(super) fn clips_mut(&mut self) -> &mut [Clip] {
        &mut self.clips
    }

    /// Leaves out some clips. No more frames can be added then.
    pub(super) fn retain(&mut self, is_kept: impl Fn(&Clip) -> bool) {
        self.jumping = self.jumping.filter(|&clip| is_kept(&self.clips[clip]));
        if let Some(jumping) = &mut self.jumping {
            let before = self.clips[..*jumping].iter();
            *jumping = before.filter(|clip| is_kept(clip)).count();
        }
        self.clips.retain(is_kept);
        self.playing.clear();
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

    /// A clip that jumps to another place of its file in each frame, which buzzes.
    pub(super) fn jumping(&self) -> Option<&Clip> {
        self.jumping.map(|clip| &self.clips[clip])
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
            is_of_video: false,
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

    #[test]
    fn a_sound_that_jumps_in_every_frame_is_found() {
        let jumping = |elapsed: fn(f64) -> f64| {
            let mut track = Soundtrack::new(30.0);
            for frame in 0..30 {
                let time = f64::from(frame) / 30.0;
                track.push(vec![sound("a", time), sound("b", elapsed(time))]);
            }
            let jumping = track.jumping();
            jumping.map(|clip| (clip.sound.src.clone(), clip.first_frame))
        };
        // A speed that changes, but isn't added up.
        assert_eq!(jumping(|time| time * (1.0 + time)), Some(("b".into(), 3)));
        assert_eq!(jumping(|time| time), None);
        // As in a <Loop> of two frames.
        assert_eq!(jumping(|time| time % (2.0 / 30.0)), None);
    }

    #[test]
    fn a_sound_can_begin_between_two_frames() {
        let lead = |frames: Vec<Vec<Sound>>| {
            let mut track = Soundtrack::new(30.0);
            frames.into_iter().for_each(|sounds| track.push(sounds));
            track.clips()[0].lead(30.0)
        };
        let lead_of = |elapsed| lead(vec![vec![], vec![sound("a", elapsed)]]);
        assert_eq!(lead_of(0.01), 0.01);
        assert_eq!(lead_of(0.0), 0.0);
        // It is a whole frame late, so it was off before.
        assert_eq!(lead_of(1.0 / 30.0), 0.0);
        assert_eq!(lead_of(1.0), 0.0);
        // The video doesn't show what was before.
        assert_eq!(lead(vec![vec![sound("a", 0.01)]]), 0.0);
        let slow = Sound {
            rate: 0.5,
            ..sound("a", 0.01)
        };
        assert_eq!(lead(vec![vec![], vec![slow]]), 0.02);
    }

    #[test]
    fn a_round_ends_where_the_next_one_begins() {
        let mut track = Soundtrack::new(30.0);
        track.push(vec![sound("a", 0.0)]);
        track.push(vec![sound("a", 1.0 / 30.0)]);
        track.push(vec![sound("a", 0.01)]);
        track.push(vec![sound("b", 0.01)]);
        let cuts: Vec<f64> = track.clips().iter().map(|clip| clip.cut).collect();
        assert_eq!(cuts, [0.01, 0.0, 0.0]);
    }

    #[test]
    fn the_frame_after_the_last_one_is_no_frame() {
        let mut track = Soundtrack::new(30.0);
        track.push(vec![]);
        let after = track.clone().look_ahead(vec![sound("a", 0.0)]);
        assert_eq!((after.frames(), after.clips()), (1, [].as_slice()));
        let after = track.look_ahead(vec![sound("a", 0.01)]);
        assert_eq!((after.frames(), after.clips().len()), (1, 1));
    }
}

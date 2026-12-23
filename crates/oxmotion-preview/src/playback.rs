/// Which frame is on, and whether the video plays. It has no clock of its own: the caller
/// passes the time in seconds.
#[derive(Debug, Default)]
pub struct Playback {
    frame: u32,
    /// While it plays: the time at which it was on `from`.
    playing: Option<Start>,
    /// The frames per second and the number of frames, as of the last update.
    video: Option<(f64, u32)>,
}

#[derive(Debug, Clone, Copy)]
struct Start {
    time: f64,
    from: u32,
    /// How many frames were on since then.
    passed: u64,
}

impl Start {
    fn new(time: f64, from: u32) -> Self {
        Start {
            time,
            from,
            passed: 0,
        }
    }

    /// Moves to the frame that is on at `now`, and returns it.
    fn update(&mut self, now: f64, (fps, duration): (f64, u32)) -> u32 {
        // A frame is on from its own time until that of the next one. Without the margin, a
        // rounding error would show the frame before.
        self.passed = ((now - self.time).max(0.0) * fps + 1e-6) as u64;
        ((u64::from(self.from) + self.passed) % u64::from(duration)) as u32
    }
}

impl Playback {
    /// The frame that is on, as of the last call of another function.
    pub fn frame(&self) -> u32 {
        self.frame
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// While it plays: how many frames were on since it started, or was moved.
    pub fn played(&self) -> Option<u64> {
        self.playing.map(|start| start.passed)
    }

    /// While it plays: how many seconds of the video come before `now`. Unlike the frame, this
    /// changes all the time.
    pub fn seconds(&self, now: f64) -> Option<f64> {
        let start = self.playing?;
        let (fps, duration) = self.video?;
        let since = (now - start.time).max(0.0);
        Some((f64::from(start.from) / fps + since) % (f64::from(duration) / fps))
    }

    /// Moves to the frame that is on at `now`, in a video of `duration` frames that starts
    /// again after its end. If the video is another one than before, because its file was
    /// saved, it goes on from the same frame, or from the last one if there are fewer now.
    pub fn update(&mut self, now: f64, fps: f64, duration: u32) -> u32 {
        let video = (fps, duration.max(1));
        let before = self.video.replace(video).unwrap_or(video);
        if let Some(start) = &mut self.playing {
            self.frame = start.update(now, before);
        }
        self.frame = self.frame.min(video.1 - 1);
        if before != video && self.is_playing() {
            self.playing = Some(Start::new(now, self.frame));
        }
        self.frame
    }

    /// Plays, or stops on the current frame.
    pub fn toggle(&mut self, now: f64) {
        self.playing = match self.playing {
            Some(_) => None,
            None => Some(Start::new(now, self.frame)),
        };
    }

    /// Goes to `frame`, and plays on from there if it was playing.
    pub fn seek(&mut self, frame: u32, now: f64) {
        self.frame = frame;
        if let Some(start) = &mut self.playing {
            *start = Start::new(now, frame);
        }
    }

    /// Stops, and goes `by` frames forwards or backwards. It doesn't go beyond the ends.
    pub fn step(&mut self, by: i64, duration: u32) {
        self.playing = None;
        let last = i64::from(duration.max(1) - 1);
        self.frame = (i64::from(self.frame) + by).clamp(0, last) as u32;
    }
}

/// `00:04.27` for frame 128 at 30 fps: minutes, seconds and hundredths.
pub fn timecode(frame: u32, fps: f64) -> String {
    // Whole hundredths first, so that 59.999 s becomes 01:00.00 and not 00:60.00.
    let hundredths = (f64::from(frame) / fps * 100.0).round() as u64;
    let (minutes, rest) = (hundredths / 6000, hundredths % 6000);
    format!("{minutes:02}:{:02}.{:02}", rest / 100, rest % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_with_the_clock_and_starts_again() {
        let mut playback = Playback::default();
        assert_eq!(playback.update(5.0, 30.0, 90), 0);
        playback.toggle(5.0);
        assert!(playback.is_playing());
        for (now, frame) in [
            (5.0, 0),
            (5.03, 0),
            (5.034, 1),
            (6.0, 30),
            (7.99, 89),
            (8.0, 0),
            (9.0, 30),
        ] {
            assert_eq!(playback.update(now, 30.0, 90), frame, "at {now}");
        }
        assert_eq!(playback.played(), Some(120));
        playback.toggle(9.0);
        assert_eq!(playback.update(20.0, 30.0, 90), 30);
        assert_eq!(playback.played(), None);
    }

    #[test]
    fn the_sound_gets_the_time_between_frames() {
        let mut playback = Playback::default();
        playback.update(0.0, 10.0, 30);
        assert_eq!(playback.seconds(0.0), None);
        playback.seek(20, 0.0);
        playback.toggle(1.0);
        let second = |playback: &Playback, now| (playback.seconds(now).unwrap() * 1e6).round();
        assert_eq!(second(&playback, 1.25), 2_250_000.0);
        // It has started again.
        assert_eq!(second(&playback, 2.05), 50_000.0);
        playback.seek(5, 3.0);
        assert_eq!(second(&playback, 3.0), 500_000.0);
    }

    #[test]
    fn every_frame_starts_exactly_at_its_time() {
        for fps in [23.976, 24.0, 29.97, 30.0, 60.0] {
            let mut playback = Playback::default();
            playback.toggle(0.1);
            for frame in 0..1000 {
                let now = 0.1 + f64::from(frame) / fps;
                assert_eq!(playback.update(now, fps, 1000), frame, "{fps} fps");
            }
        }
    }

    #[test]
    fn seeking_goes_on_playing_and_stepping_stops() {
        let mut playback = Playback::default();
        playback.toggle(0.0);
        playback.seek(60, 1.0);
        assert_eq!(playback.update(1.5, 30.0, 90), 75);
        playback.step(-1, 90);
        assert!(!playback.is_playing());
        assert_eq!(playback.update(9.0, 30.0, 90), 74);
        playback.step(100, 90);
        assert_eq!(playback.update(9.0, 30.0, 90), 89);
        playback.step(-100, 90);
        assert_eq!(playback.update(9.0, 30.0, 90), 0);
        playback.seek(12, 9.0);
        assert_eq!(playback.update(20.0, 30.0, 90), 12);
    }

    #[test]
    fn a_video_that_became_shorter_stays_on_its_last_frame() {
        let mut playback = Playback::default();
        playback.seek(80, 0.0);
        assert_eq!(playback.update(0.0, 30.0, 50), 49);
        assert_eq!(playback.update(0.0, 30.0, 0), 0);
    }

    #[test]
    fn a_video_that_changes_while_it_plays_goes_on_from_the_same_frame() {
        let mut playback = Playback::default();
        playback.toggle(0.0);
        // Three rounds and 3 frames.
        assert_eq!(playback.update(3.35, 10.0, 10), 3);
        assert_eq!(playback.played(), Some(33));
        assert_eq!(playback.update(3.4, 10.0, 9), 4);
        assert_eq!(playback.played(), Some(0));
        assert_eq!(playback.update(3.5, 10.0, 9), 5);
        assert_eq!(playback.update(3.6, 60.0, 9), 6);
        assert_eq!(playback.update(3.65, 60.0, 9), 0);
        assert_eq!(playback.update(3.75, 60.0, 9), 6);
        assert_eq!(playback.update(3.75, 60.0, 3), 2);
    }

    #[test]
    fn times_are_minutes_seconds_and_hundredths() {
        assert_eq!(timecode(0, 30.0), "00:00.00");
        assert_eq!(timecode(128, 30.0), "00:04.27");
        assert_eq!(timecode(59_999, 1000.0), "01:00.00");
        assert_eq!(timecode(30 * 60 * 75, 30.0), "75:00.00");
    }
}

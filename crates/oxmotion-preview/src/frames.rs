use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::ColorImage;
use oxmotion_render::LogMessage;

/// What became of one frame.
#[derive(Clone)]
pub struct Picture {
    /// What it looks like, or why it couldn't be drawn.
    pub image: Result<Arc<ColorImage>, Arc<str>>,
    /// What the frame printed with `console.log`.
    pub logs: Arc<[LogMessage]>,
}

/// The frames of one composition that were drawn, so that playing them again is free. If
/// they need too much memory, the ones that are needed last are forgotten.
pub struct Frames {
    ready: HashMap<u32, Picture>,
    /// Frames that a thread is drawing now.
    busy: HashSet<u32>,
    bytes: usize,
    most_bytes: usize,
}

impl Frames {
    pub fn new(most_bytes: usize) -> Self {
        Frames {
            ready: HashMap::new(),
            busy: HashSet::new(),
            bytes: 0,
            most_bytes,
        }
    }

    pub fn get(&self, frame: u32) -> Option<&Picture> {
        self.ready.get(&frame)
    }

    /// Picks the next frame to draw: the first one from `position` to `ahead` frames later
    /// that isn't there yet. After the last of `duration` frames comes frame 0.
    pub fn claim(&mut self, position: u32, ahead: u32, duration: u32) -> Option<u32> {
        let frame = (0..=ahead.min(duration - 1))
            .map(|distance| later(position, distance, duration))
            .find(|frame| !self.ready.contains_key(frame) && !self.busy.contains(frame))?;
        self.busy.insert(frame);
        Some(frame)
    }

    /// Keeps a frame that was claimed. `position` is the frame that is on now.
    pub fn put(&mut self, frame: u32, picture: Picture, position: u32, duration: u32) {
        self.busy.remove(&frame);
        self.bytes += bytes(&picture);
        if let Some(old) = self.ready.insert(frame, picture) {
            self.bytes -= bytes(&old);
        }
        while self.bytes > self.most_bytes && self.ready.len() > 1 {
            // The frame that was just on is the one that comes again last. But the new one
            // stays: if it is a bit late, it is still the best there is to show.
            let others = self.ready.keys().copied().filter(|&other| other != frame);
            let last = others.max_by_key(|&frame| until(position, frame, duration));
            if let Some(old) = last.and_then(|frame| self.ready.remove(&frame)) {
                self.bytes -= bytes(&old);
            }
        }
    }

    /// How many frames of this size can be kept.
    pub fn room_for(&self, width: u32, height: u32) -> u32 {
        let frame = (width as usize).saturating_mul(height as usize);
        let frame = frame.saturating_mul(4).max(1);
        u32::try_from(self.most_bytes / frame).unwrap_or(u32::MAX)
    }
}

fn bytes(picture: &Picture) -> usize {
    match &picture.image {
        Ok(image) => image.width() * image.height() * 4,
        Err(_) => 0,
    }
}

/// The frame that is on `distance` frames after `position`, in a video that repeats.
pub fn later(position: u32, distance: u32, duration: u32) -> u32 {
    ((u64::from(position) + u64::from(distance)) % u64::from(duration)) as u32
}

/// How many frames after `position` it takes until `frame` is on, in a video that repeats.
pub fn until(position: u32, frame: u32, duration: u32) -> u32 {
    later(frame, duration - position % duration, duration)
}

#[cfg(test)]
mod tests {
    use eframe::egui::Color32;

    use super::*;

    fn picture() -> Picture {
        // 400 bytes
        let image = ColorImage::filled([10, 10], Color32::RED);
        Picture {
            image: Ok(Arc::new(image)),
            logs: Arc::default(),
        }
    }

    #[test]
    fn frames_are_claimed_in_the_order_in_which_they_are_shown() {
        let mut frames = Frames::new(usize::MAX);
        let claimed: Vec<_> = (0..5).map(|_| frames.claim(8, 3, 10)).collect();
        assert_eq!(claimed, [Some(8), Some(9), Some(0), Some(1), None]);
        frames.put(9, picture(), 8, 10);
        assert_eq!(frames.claim(8, 3, 10), None);
        assert_eq!(frames.claim(9, 3, 10), Some(2));
        assert!(frames.get(9).is_some() && frames.get(8).is_none());
        // Never more than the whole video.
        assert_eq!(Frames::new(0).claim(0, 100, 1), Some(0));
    }

    #[test]
    fn frames_that_are_needed_last_are_forgotten_first() {
        let mut frames = Frames::new(4 * 400);
        for frame in [3, 4, 5, 6] {
            frames.put(frame, picture(), 5, 10);
        }
        // 4 is on again after 9 frames, 3 after 8.
        frames.put(7, picture(), 5, 10);
        assert!(frames.get(4).is_none());
        frames.put(8, picture(), 5, 10);
        let kept: Vec<_> = (0..10).filter(|&f| frames.get(f).is_some()).collect();
        assert_eq!(kept, [5, 6, 7, 8]);
        assert_eq!(frames.bytes, 1600);
    }

    #[test]
    fn a_frame_that_is_late_is_kept_although_memory_is_full() {
        let mut frames = Frames::new(3 * 400);
        for frame in [5, 6, 7] {
            frames.put(frame, picture(), 5, 10);
        }
        frames.put(4, picture(), 5, 10);
        let kept: Vec<_> = (0..10).filter(|&f| frames.get(f).is_some()).collect();
        assert_eq!(kept, [4, 5, 6]);
    }

    #[test]
    fn one_frame_is_kept_whatever_its_size() {
        let mut frames = Frames::new(10);
        frames.put(0, picture(), 0, 10);
        assert!(frames.get(0).is_some());
        assert_eq!(frames.room_for(1, 1), 2);
        assert_eq!(frames.room_for(1920, 1080), 0);
        assert_eq!(frames.room_for(u32::MAX, u32::MAX), 0);
    }

    #[test]
    fn distances_wrap_around_the_end() {
        assert_eq!(until(8, 1, 10), 3);
        assert_eq!(until(1, 8, 10), 7);
        assert_eq!(until(4, 4, 10), 0);
        assert_eq!(later(9, 1, 10), 0);
        assert_eq!(later(u32::MAX - 1, u32::MAX - 1, u32::MAX), u32::MAX - 2);
    }
}

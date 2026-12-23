//! Plays the sound of the video on the system's output device. The picture has the clock: the
//! sound follows it, so that both stay together when frames are dropped, the video is moved or
//! the device is changed.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, OutputCallbackInfo, SampleFormat, SizedSample, StreamConfig};
use oxmotion_render::{Recording, SAMPLE_RATE};

/// Keeps the output device open while it is needed.
pub struct Speaker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Wakes the thread.
    wake: Condvar,
}

#[derive(Default)]
struct State {
    now: Now,
    /// Whether the device has stopped working.
    is_lost: bool,
    is_closed: bool,
    error: Option<Arc<str>>,
}

/// What is to be heard.
#[derive(Clone, Default)]
struct Now {
    sound: Option<Arc<Recording>>,
    /// Where the video was at some time, in seconds. It plays since then.
    place: Option<(Instant, f64)>,
}

impl Now {
    fn is_on(&self) -> bool {
        self.sound.is_some() && self.place.is_some()
    }
}

/// How long the device stays on after the video has stopped. If it stayed on for good, the
/// computer wouldn't go to sleep.
const LINGER: Duration = Duration::from_secs(1);

/// When to try again if the device can't be opened, and when to open another one if it is gone.
const RETRY_AFTER: Duration = Duration::from_secs(2);
const REOPEN_AFTER: Duration = Duration::from_millis(300);

impl Speaker {
    /// The device isn't opened before there is something to hear.
    pub fn new() -> std::io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let work = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("oxmotion-speaker".into())
            .spawn(move || run(&work))?;
        Ok(Speaker {
            shared,
            thread: Some(thread),
        })
    }

    /// Says what is on now: the sound of the video, and at which second the video is if it
    /// plays.
    pub fn follow(&self, sound: Option<Arc<Recording>>, second: Option<f64>) {
        let now = Now {
            sound,
            place: second.map(|second| (Instant::now(), second)),
        };
        let mut state = self.shared.lock();
        let is_changed = state.now.is_on() != now.is_on();
        let _old = std::mem::replace(&mut state.now, now);
        drop(state);
        if is_changed {
            self.shared.wake.notify_all();
        }
    }

    /// Why nothing can be heard.
    pub fn error(&self) -> Option<Arc<str>> {
        self.shared.lock().error.clone()
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            // If it panicked, it has said so already.
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(
        &self,
        state: MutexGuard<'a, State>,
        time: Duration,
    ) -> (MutexGuard<'a, State>, bool) {
        let result = self.wake.wait_timeout(state, time);
        let (state, result) = result.unwrap_or_else(PoisonError::into_inner);
        (state, result.timed_out())
    }
}

/// The thread that has the device.
fn run(shared: &Arc<Shared>) {
    let mut stream: Option<cpal::Stream> = None;
    let mut is_running = false;
    let mut state = shared.lock();
    // The state is never locked while something is done with the stream, because that can wait
    // for the stream's own thread, which reports its errors to the state.
    while !state.is_closed {
        let is_on = state.now.is_on();
        if state.is_lost {
            state.is_lost = false;
            drop(state);
            stream = None;
            is_running = false;
            state = shared.wait(shared.lock(), REOPEN_AFTER).0;
        } else if is_on == is_running {
            let waited = shared.wake.wait(state);
            state = waited.unwrap_or_else(PoisonError::into_inner);
        } else if is_on {
            drop(state);
            let opened = stream.take().map_or_else(|| open(shared), Ok);
            let started = opened.and_then(|stream| stream.play().map(|()| stream));
            state = shared.lock();
            match started {
                Ok(started) => {
                    stream = Some(started);
                    is_running = true;
                    state.error = None;
                }
                Err(error) => {
                    state.error = Some(error.to_string().into());
                    state = shared.wait(state, RETRY_AFTER).0;
                }
            }
        } else {
            let (waited, is_over) = shared.wait(state, LINGER);
            state = waited;
            if is_over && !state.now.is_on() {
                drop(state);
                // A device that can't pause plays silence.
                let _ = stream.as_ref().map(StreamTrait::pause);
                is_running = false;
                state = shared.lock();
            }
        }
    }
    drop(state);
    drop(stream);
}

/// Opens the output device that the system uses by default.
fn open(shared: &Arc<Shared>) -> Result<cpal::Stream, cpal::Error> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(ErrorKind::DeviceNotAvailable)?;
    let supported = device.default_output_config()?;
    let config = supported.config();
    match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(shared, &device, config),
        SampleFormat::F64 => build::<f64>(shared, &device, config),
        SampleFormat::I8 => build::<i8>(shared, &device, config),
        SampleFormat::I16 => build::<i16>(shared, &device, config),
        SampleFormat::I24 => build::<cpal::I24>(shared, &device, config),
        SampleFormat::I32 => build::<i32>(shared, &device, config),
        SampleFormat::U8 => build::<u8>(shared, &device, config),
        SampleFormat::U16 => build::<u16>(shared, &device, config),
        SampleFormat::U32 => build::<u32>(shared, &device, config),
        other => Err(cpal::Error::with_message(
            ErrorKind::UnsupportedConfig,
            format!("the output device wants samples as {other}"),
        )),
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    shared: &Arc<Shared>,
    device: &cpal::Device,
    config: StreamConfig,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels.max(1));
    let rate = f64::from(config.sample_rate);
    let mut voice = Voice::default();
    let mut now = Now::default();
    let state = Arc::clone(shared);
    let fill = move |data: &mut [T], info: &OutputCallbackInfo| {
        // This must never wait. If the window is just changing it, the old one will do.
        if let Ok(state) = state.state.try_lock() {
            now.clone_from(&state.now);
        }
        let times = info.timestamp();
        let heard = Instant::now() + times.playback.duration_since(times.callback);
        let second = now
            .place
            .map(|(time, second)| second + heard.duration_since(time).as_secs_f64());
        voice.aim(now.sound.as_ref(), second, rate);
        for sample in data.chunks_mut(channels) {
            for (channel, value) in sample.iter_mut().zip(spread(voice.next(), channels)) {
                *channel = for_device(value);
            }
        }
    };
    let state = Arc::clone(shared);
    let fail = move |error: cpal::Error| {
        let goes_on = matches!(
            error.kind(),
            ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied
        );
        if !goes_on {
            let mut state_now = state.lock();
            state_now.is_lost = true;
            state_now.error = Some(error.to_string().into());
            drop(state_now);
            state.wake.notify_all();
        }
    };
    device.build_output_stream(config, fill, fail, None)
}

/// A value as the device wants it. What is too loud is cut off.
fn for_device<T: SizedSample + FromSample<f32>>(value: f32) -> T {
    /// The highest value of a device with 24 bits. A bit more would become the lowest one.
    const HIGHEST: f32 = 1.0 - f32::EPSILON;
    T::from_sample(value.clamp(-1.0, HIGHEST))
}

/// Left and right on the first two of a device's channels, or both on its only one.
fn spread([left, right]: [f32; 2], channels: usize) -> impl Iterator<Item = f32> {
    let first = match channels {
        1 => [0.5 * (left + right), 0.0],
        _ => [left, right],
    };
    first.into_iter().chain(std::iter::repeat(0.0))
}

/// How far the sound may be from the picture before it jumps to the right place, in seconds. If
/// it is less, but more than `CLOSE`, it plays a bit faster or slower until it is right, which
/// nobody hears.
const FAR: f64 = 0.06;
const CLOSE: f64 = 0.01;

/// How many seconds it takes until the sound is on or off. Without this, starting, stopping and
/// jumping would click.
const FADE: f64 = 0.005;

/// How many samples are read at once, about a tenth of a second.
const AHEAD: usize = 4096;

/// A sound of which a bit was read in advance. Its file was just written, so the system still
/// has it in memory, and reading takes a few microseconds.
struct Playing {
    sound: Arc<Recording>,
    near: Vec<[f32; 2]>,
    /// The place of the first one in `near`.
    first: u64,
}

impl Playing {
    fn new(sound: Arc<Recording>) -> Self {
        Playing {
            sound,
            near: Vec::new(),
            first: 0,
        }
    }

    /// The sound at a place between two samples. The last one is followed by the first, as in the
    /// window.
    fn at(&mut self, place: f64) -> [f32; 2] {
        let length = self.sound.length();
        let index = place as u64;
        let share = (place - index as f64) as f32;
        let before = (index + length - 1) % length;
        let offset = (before + length - self.first) % length;
        let mut offset = usize::try_from(offset).unwrap_or(usize::MAX);
        if offset >= self.near.len().saturating_sub(3) {
            self.read(before);
            offset = 0;
        }
        std::array::from_fn(|channel| {
            // A curve through the two samples in the middle, which looks at the other two for its
            // direction (Catmull-Rom).
            let [a, b, c, d] = std::array::from_fn(|i| self.near[offset + i][channel]);
            let slope = c - a;
            let bend = 2.0 * a - 5.0 * b + 4.0 * c - d;
            let twist = 3.0 * (b - c) + d - a;
            b + 0.5 * share * (slope + share * (bend + share * twist))
        })
    }

    /// Reads what comes from a place on.
    fn read(&mut self, first: u64) {
        self.first = first;
        self.near.resize(AHEAD, [0.0; 2]);
        let mut place = first;
        let mut rest = self.near.as_mut_slice();
        while !rest.is_empty() {
            let left = usize::try_from(self.sound.length() - place).unwrap_or(usize::MAX);
            let (now, later) = rest.split_at_mut(left.min(rest.len()));
            if self.sound.read(place, now).is_err() {
                // There is nobody to tell in here.
                now.fill([0.0; 2]);
            }
            rest = later;
            place = 0;
        }
    }
}

/// Reads a sound where the picture is.
#[derive(Default)]
struct Voice {
    playing: Option<Playing>,
    /// The next sample. It isn't a whole number if the device has another rate.
    place: f64,
    step: f64,
    is_on: bool,
    /// From 0 to 1.
    gain: f32,
    fade: f32,
    /// Where to go on once nothing is heard any more.
    jump: Option<(Arc<Recording>, f64)>,
}

impl Voice {
    /// Prepares for samples whose first one is heard when the video is at `second`, or `None` if
    /// it doesn't play. The device plays `rate` of them in a second.
    fn aim(&mut self, sound: Option<&Arc<Recording>>, second: Option<f64>, rate: f64) {
        self.step = f64::from(SAMPLE_RATE) / rate;
        self.fade = (1.0 / (FADE * rate)) as f32;
        self.jump = None;
        let (Some(sound), Some(second)) = (sound, second) else {
            self.is_on = false;
            return;
        };
        let length = sound.length() as f64;
        let wanted = (second * f64::from(SAMPLE_RATE)) % length;
        let playing = self.playing.as_ref();
        let is_same = playing.is_some_and(|playing| Arc::ptr_eq(&playing.sound, sound));
        // Around the end of the video, the shorter way leads through its start.
        let distance = wanted - self.place;
        let distance = distance - (distance / length).round() * length;
        let late = distance / f64::from(SAMPLE_RATE);
        self.is_on = is_same && self.gain > 0.0 && late.abs() < FAR;
        if !self.is_on {
            self.jump = Some((Arc::clone(sound), wanted.round()));
        } else if late.abs() > CLOSE {
            self.step *= 1.0 + 0.1 * late;
        }
    }

    fn next(&mut self) -> [f32; 2] {
        if self.gain == 0.0 && !self.is_on {
            let Some((sound, place)) = self.jump.take() else {
                return [0.0; 2];
            };
            self.place = place % sound.length() as f64;
            self.playing = Some(Playing::new(sound));
            self.is_on = true;
        }
        let Some(playing) = &mut self.playing else {
            return [0.0; 2];
        };
        self.gain = match self.is_on {
            true => (self.gain + self.fade).min(1.0),
            false => (self.gain - self.fade).max(0.0),
        };
        let sample = playing.at(self.place).map(|value| value * self.gain);
        self.place = (self.place + self.step) % playing.sound.length() as f64;
        if let Some((_, place)) = &mut self.jump {
            *place += self.step;
        }
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(samples: impl IntoIterator<Item = [f32; 2]>) -> Arc<Recording> {
        let mut recording = Recording::new().unwrap();
        let samples: Vec<_> = samples.into_iter().collect();
        recording.write(&samples).unwrap();
        Arc::new(recording)
    }

    #[test]
    fn a_sound_that_is_too_loud_is_cut_off() {
        for (value, there) in [(1.5, 0x7f_ffff), (1.0, 0x7f_ffff), (-1.5, -0x80_0000)] {
            let device = for_device::<cpal::I24>(value).inner();
            assert!((device - there).abs() <= 1, "{value}: {device}");
        }
        assert_eq!(for_device::<i16>(1.0), i16::MAX);
    }

    /// A second in which each sample says where it is.
    fn ramp() -> Arc<Recording> {
        let place = |i| i as f32 / SAMPLE_RATE as f32;
        recording((0..SAMPLE_RATE).map(|i| [place(i), -place(i)]))
    }

    /// The place that a sample of `ramp` says, in seconds.
    fn place([left, right]: [f32; 2]) -> f64 {
        assert!((left + right).abs() < 1e-3);
        f64::from(left)
    }

    /// Plays for a while from `start` on, in blocks as a device asks for them. The device's
    /// clock is `speed` times as fast as that of the picture. Returns the last sample.
    fn play(
        voice: &mut Voice,
        sound: &Arc<Recording>,
        start: f64,
        seconds: f64,
        speed: f64,
    ) -> f64 {
        const RATE: f64 = 48_000.0;
        let blocks = (seconds * RATE / 480.0) as usize;
        let mut last = [0.0; 2];
        for block in 0..blocks {
            let second = start + block as f64 * 480.0 / RATE / speed;
            voice.aim(Some(sound), Some(second), RATE);
            for _ in 0..480 {
                last = voice.next();
            }
        }
        place(last)
    }

    #[test]
    fn the_sound_starts_where_the_video_is() {
        let mut voice = Voice::default();
        let sound = ramp();
        voice.aim(Some(&sound), None, 48_000.0);
        assert_eq!(voice.next(), [0.0; 2]);
        voice.aim(Some(&sound), Some(0.25), 48_000.0);
        let samples: Vec<_> = (0..480).map(|_| voice.next()).collect();
        // It gets louder within 5 ms.
        assert!(samples[0][0] < 0.01);
        assert!((place(samples[120]) - 0.5 * 0.2525).abs() < 0.002);
        assert!((place(samples[479]) - (0.25 + 479.0 / 48_000.0)).abs() < 1e-4);
        // The video stops, and so does the sound, also not at once.
        voice.aim(Some(&sound), None, 48_000.0);
        let samples: Vec<_> = (0..480).map(|_| voice.next()).collect();
        assert!(place(samples[0]) > 0.25);
        assert_eq!(samples[300], [0.0; 2]);
    }

    #[test]
    fn a_device_with_another_rate_plays_at_the_same_speed() {
        for rate in [44_100.0, 96_000.0] {
            let mut voice = Voice::default();
            voice.aim(Some(&ramp()), Some(0.1), rate);
            let samples: Vec<_> = (0..(rate / 2.0) as usize).map(|_| voice.next()).collect();
            let last = place(samples[samples.len() - 1]);
            assert!((last - 0.6).abs() < 1e-3, "{rate}: {last}");
        }
    }

    #[test]
    fn a_device_whose_clock_is_wrong_stays_with_the_picture() {
        for speed in [0.9995, 1.0005] {
            let mut voice = Voice::default();
            // Without a correction, it would be 50 ms off after 100 seconds.
            let last = play(&mut voice, &ramp(), 0.0, 100.5, speed);
            let video = (100.5 / speed) % 1.0;
            assert!((last - video).abs() < 0.016, "{last} instead of {video}");
        }
    }

    #[test]
    fn the_sound_starts_again_with_the_video() {
        let mut voice = Voice::default();
        let sound = ramp();
        voice.aim(Some(&sound), Some(0.99), 48_000.0);
        let samples: Vec<_> = (0..960).map(|_| voice.next()).collect();
        assert!((place(samples[959]) - 959.0 / 48_000.0 + 0.01).abs() < 1e-3);
        // The two sides of the end are close to each other, so nothing jumps.
        voice.aim(Some(&sound), Some(2.0 + 0.009), 48_000.0);
        assert!(voice.is_on);
        voice.aim(Some(&sound), Some(0.998), 48_000.0);
        assert!(voice.is_on);
    }

    #[test]
    fn a_moved_video_takes_the_sound_with_it() {
        let mut voice = Voice::default();
        let sound = ramp();
        play(&mut voice, &sound, 0.1, 0.1, 1.0);
        voice.aim(Some(&sound), Some(0.7), 48_000.0);
        let samples: Vec<_> = (0..960).map(|_| voice.next()).collect();
        // The old place fades out, and then the new one fades in.
        assert!(place(samples[0]) < 0.21);
        assert!((place(samples[959]) - 0.72).abs() < 1e-3);
        let jump = samples.windows(2).map(|s| (s[1][0] - s[0][0]).abs());
        assert!(jump.fold(0.0, f32::max) < 0.01);

        // Another sound, as after a file was saved, at the same place.
        let other = recording(std::iter::repeat_n([0.03, -0.03], 48_000));
        voice.aim(Some(&other), Some(0.72), 48_000.0);
        let last = (0..960).map(|_| voice.next()).last().unwrap();
        assert!((last[0] - 0.03).abs() < 1e-6);
    }

    /// A sound can be shorter than what is read at once.
    #[test]
    fn a_short_sound_is_repeated() {
        for length in [1, 2, 3, 5, 5000] {
            let mut playing = Playing::new(recording((0..length).map(|i| [i as f32; 2])));
            for place in 0..3 * length {
                let place = place % length;
                assert_eq!(playing.at(place as f64), [place as f32; 2]);
            }
        }
        let mut playing = Playing::new(recording([[0.0; 2], [1.0; 2], [2.0; 2], [3.0; 2]]));
        assert_eq!(playing.at(1.5), [1.5; 2]);
        // Between the last one and the first one.
        assert_eq!(playing.at(3.5), [1.5; 2]);
    }

    #[test]
    fn channels_that_a_video_does_not_have_are_silent() {
        let sample = [0.5, 0.25];
        let on = |channels| spread(sample, channels).take(channels).collect::<Vec<_>>();
        assert_eq!(on(1), [0.375]);
        assert_eq!(on(2), [0.5, 0.25]);
        assert_eq!(on(6), [0.5, 0.25, 0.0, 0.0, 0.0, 0.0]);
    }
}

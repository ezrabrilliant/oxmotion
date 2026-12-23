//! Plays a sound faster or slower without changing how high it sounds.
//!
//! Short pieces of it are put together, each fading into the next. To play faster, some of the
//! sound between them is left out, and to play slower, some of it is heard twice. So that this
//! isn't audible, each piece is taken from where its waves fit best to those of the piece
//! before it, close to where it should be (WSOLA). At the normal speed, the piece before it
//! just goes on, so nothing changes at all.
//!
//! What suffers from this are hits, such as those of drums: at a high speed, they can fall into
//! what is left out, and at a low one, what was heard can come again. So after silence, a piece
//! is placed so that it has the next hit in its middle, and the last one isn't in it.

use std::io;
use std::ops::Range;

/// The length of a piece, all of which fades into the one before it: 11 ms.
const HOP: usize = 512;

/// How far from its place a piece can be: 12 ms. Then there is one wave even of a tone of 42 Hz
/// to choose from.
const REACH: i64 = 576;

/// The pieces are compared roughly first, with the sums of so many samples, and then exactly
/// around the best of those places.
const ROUGH: usize = 4;
const AROUND: usize = 32;

/// The length of a piece in such sums.
const PIECE: usize = HOP / ROUGH;

/// How much power something has that counts as silence, compared with a hit after it.
const SILENT: f64 = 0.05;

/// How much of a piece comes before a hit in its middle. Then the hit is almost as loud as it
/// can be.
const BEFORE: usize = 448;

/// Where the samples of a sound come from.
pub(super) trait Source {
    /// Reads from a place on. Before its start and after its end, a sound is silent.
    fn read(&self, place: i64, samples: &mut [[f32; 2]]) -> io::Result<()>;
}

/// A sound that is being played.
pub(super) struct Stretch {
    /// The place at which the last piece would go on. There is none before the first piece.
    next: Option<i64>,
    /// What is finished, and how much of that was read.
    ready: [[f32; 2]; HOP],
    read: usize,
}

impl Stretch {
    /// Begins at the place at which it is read first.
    pub(super) fn new() -> Self {
        Stretch {
            next: None,
            ready: [[0.0; 2]; HOP],
            read: HOP,
        }
    }

    /// Plays on: the first of `samples` is what is at `place`, and the others follow at `rate`
    /// times the normal speed.
    pub(super) fn read(
        &mut self,
        source: &impl Source,
        place: f64,
        rate: f64,
        samples: &mut [[f32; 2]],
    ) -> io::Result<()> {
        let mut done = 0;
        while done < samples.len() {
            if self.read == HOP {
                self.add_piece(source, place + done as f64 * rate, rate)?;
                self.read = 0;
            }
            let count = (HOP - self.read).min(samples.len() - done);
            let ready = &self.ready[self.read..self.read + count];
            samples[done..done + count].copy_from_slice(ready);
            self.read += count;
            done += count;
        }
        Ok(())
    }

    /// Gets the next samples ready, the first of which should be what is at `place`.
    fn add_piece(&mut self, source: &impl Source, place: f64, rate: f64) -> io::Result<()> {
        let nearest = |place: f64| (place + 0.5).floor() as i64;
        // A sound can start with a hit, so the first piece is exactly where it should be, and
        // doesn't fade in. Of the others, the middle is at the right time.
        let next = self.next.unwrap_or(nearest(place));
        source.read(next, &mut self.ready)?;
        let place = nearest(place + HOP as f64 * (rate - 1.0));
        // Frames don't begin exactly with a sample, so the place can be a bit off.
        if self.next.is_none() || (next - place).abs() <= 2 {
            self.next = Some(next + HOP as i64);
            return Ok(());
        }
        let start = best(source, &self.ready, next, place, rate)?;
        let mut new = [[0.0; 2]; HOP];
        source.read(start, &mut new)?;
        for (index, (ready, new)) in self.ready.iter_mut().zip(&new).enumerate() {
            let share = fade(index);
            for (ready, new) in ready.iter_mut().zip(new) {
                *ready += share * (new - *ready);
            }
        }
        self.next = Some(start + HOP as i64);
        Ok(())
    }
}

/// Where the next piece should begin, close to `place`. `wanted` is what would come if the last
/// one went on, from `next` on.
fn best(
    source: &impl Source,
    wanted: &[[f32; 2]],
    next: i64,
    place: i64,
    rate: f64,
) -> io::Result<i64> {
    let first = place - REACH;
    let last = 2 * REACH as usize;
    let mut near = vec![[0.0; 2]; last + 2 * HOP];
    source.read(first, &mut near)?;
    let (wanted_roughly, near_roughly) = (rough(wanted), rough(&near));
    let loud = Loudness::new(&near_roughly);
    let wanted_power = Loudness::new(&wanted_roughly).power(0..PIECE);
    // What comes before that was heard already, and what comes after the end isn't left out yet:
    // it is for the next piece.
    let heard = usize::try_from(next - first).unwrap_or(0) / ROUGH;
    let heard = heard.min(near_roughly.len());
    let skipped = ((HOP as f64 * rate) as usize).clamp(BEFORE + HOP, last / 2 + BEFORE + HOP);
    let new = heard..(last / 2 + skipped - HOP) / ROUGH + 1;
    if let Some(hit) = hit(wanted_power, &loud, new) {
        return Ok(first + (ROUGH * hit) as i64);
    }

    // After a hit, it doesn't come again: neither in this piece nor in what follows it.
    let places = 0..=last / ROUGH;
    let most = places
        .clone()
        .map(|place| loud.power(place..place + PIECE))
        .fold(0.0, f64::max);
    let is_quiet = |place: usize| loud.power(place..heard.max(place + PIECE)) < SILENT * most;
    let has_quiet = wanted_power < SILENT * most && places.clone().any(is_quiet);
    let can_be = |place: usize| !has_quiet || is_quiet(place);

    let near = &near[..last + HOP];
    let near_roughly = &near_roughly[..near.len() / ROUGH];
    let found = ROUGH * fittest(&wanted_roughly, near_roughly, places.filter(|&p| can_be(p)));
    let around = found.saturating_sub(AROUND)..=(found + AROUND).min(last);
    let around = around.filter(|place| can_be(place / ROUGH));
    Ok(first + fittest(wanted, near, around) as i64)
}

/// Where a piece begins that has a hit in its middle, if there is one after silence. There, no
/// waves have to fit. `new` are the places at which the middle can begin.
fn hit(wanted: f64, near: &Loudness, new: Range<usize>) -> Option<usize> {
    let before = BEFORE / ROUGH;
    let new = new.start.max(before)..new.end;
    let most = new
        .clone()
        .map(|place| near.power(place..place + PIECE))
        .fold(0.0, f64::max);
    if wanted >= SILENT * most {
        return None;
    }
    // The hit comes as little too early or too late as possible.
    let middle = REACH as usize / ROUGH;
    new.filter(|&place| near.power(place..place + PIECE) > 0.9 * most)
        .map(|place| place - before)
        .min_by_key(|place| place.abs_diff(middle))
}

/// How loud some samples are, of which `ROUGH` were added up each.
struct Loudness {
    /// The power of all samples before each of them.
    sums: Vec<f64>,
}

impl Loudness {
    fn new(samples: &[[f32; 2]]) -> Self {
        let mut sum = 0.0;
        let powers = samples
            .iter()
            .map(|[left, right]| left * left + right * right);
        let sums = powers.map(|power| {
            sum += f64::from(power);
            sum
        });
        Loudness {
            sums: std::iter::once(0.0).chain(sums).collect(),
        }
    }

    fn power(&self, samples: Range<usize>) -> f64 {
        self.sums[samples.end] - self.sums[samples.start]
    }
}

/// How much of a new piece is heard at one of its samples, from 0 to 1.
fn fade(index: usize) -> f32 {
    let share = (index as f32 + 0.5) / HOP as f32;
    0.5 - 0.5 * (std::f32::consts::PI * share).cos()
}

/// The same sound with fewer samples.
fn rough(samples: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let (chunks, _) = samples.as_chunks::<ROUGH>();
    let sum = |chunk: &[[f32; 2]; ROUGH], side: usize| chunk.iter().map(|s| s[side]).sum();
    chunks.iter().map(|c| [sum(c, 0), sum(c, 1)]).collect()
}

/// The one of `places` in `near` where the samples are most like `wanted`, however loud they
/// are. Of places that are about equally good, it is the one closest to the middle of `near`.
fn fittest(
    wanted: &[[f32; 2]],
    near: &[[f32; 2]],
    places: impl Iterator<Item = usize> + Clone,
) -> usize {
    let middle = (near.len() - wanted.len()) / 2;
    // In silence, all are the same.
    let closest = places.clone().min_by_key(|place| place.abs_diff(middle));
    let mut best = (0.0, closest.unwrap_or(middle));
    let middle = middle as f32;
    for place in places {
        let (mut product, mut power) = ([0.0f32; 8], [0.0f32; 8]);
        let (a, _) = wanted.as_flattened().as_chunks::<8>();
        let (b, _) = near[place..place + wanted.len()]
            .as_flattened()
            .as_chunks::<8>();
        for (a, b) in a.iter().zip(b) {
            for lane in 0..8 {
                product[lane] += a[lane] * b[lane];
                power[lane] += b[lane] * b[lane];
            }
        }
        let (product, power): (f32, f32) = (product.iter().sum(), power.iter().sum());
        let distance = (place as f32 - middle).abs() / middle;
        let likeness = product / (power + 1e-9).sqrt() * (1.0 - 0.02 * distance);
        if likeness > best.0 {
            best = (likeness, place);
        }
    }
    best.1
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const SECOND: usize = 48_000;

    struct Samples(Vec<[f32; 2]>);

    impl Source for Samples {
        fn read(&self, place: i64, samples: &mut [[f32; 2]]) -> io::Result<()> {
            for (index, sample) in samples.iter_mut().enumerate() {
                let place = usize::try_from(place + index as i64).ok();
                let there = place.and_then(|place| self.0.get(place));
                *sample = there.copied().unwrap_or_default();
            }
            Ok(())
        }
    }

    fn samples(count: usize, value: impl Fn(f32) -> f32) -> Samples {
        let samples = (0..count).map(|i| value(i as f32 / SECOND as f32));
        Samples(samples.map(|value| [value, 0.5 * value]).collect())
    }

    fn tone(hertz: f32, time: f32) -> f32 {
        // Exact for later times, too.
        (std::f32::consts::TAU * (hertz * time).fract()).sin()
    }

    /// The left side of `seconds` at the speed that `rate` returns for each frame, of which
    /// there are 30 in a second.
    fn play(sound: &Samples, seconds: usize, rate: impl Fn(usize) -> f64) -> Vec<f32> {
        let mut stretch = Stretch::new();
        let mut place = 0.0;
        let mut all = Vec::new();
        for frame in 0..seconds * 30 {
            let mut samples = [[0.0; 2]; SECOND / 30];
            let rate = rate(frame);
            stretch.read(sound, place, rate, &mut samples).unwrap();
            place += samples.len() as f64 * rate;
            assert!(samples.iter().all(|[l, r]| (l * 0.5 - r).abs() < 1e-6));
            all.extend(samples.map(|[left, _]| left));
        }
        all
    }

    #[test]
    fn nothing_changes_at_the_normal_speed() {
        let sound = samples(SECOND, |time| tone(300.0 + 200.0 * time, time));
        let played = play(&sound, 1, |_| 1.0);
        for (played, [there, _]) in played.iter().zip(&sound.0) {
            assert!((played - there).abs() < 1e-6);
        }
    }

    #[test]
    fn a_tone_stays_as_high_and_as_even() {
        for hertz in [60.0, 440.0, 5000.0] {
            let sound = samples(8 * SECOND, |time| tone(hertz, time));
            for rate in [0.5, 0.8, 1.1, 2.0, 3.0] {
                let played = play(&sound, 2, |_| rate);
                // What is left without this tone, in each tenth of a second.
                for part in played.as_chunks::<{ SECOND / 10 }>().0.iter().skip(1) {
                    let wave = |shift: f32| {
                        let time = |i| i as f32 / SECOND as f32;
                        let wave = (0..part.len()).map(move |i| tone(hertz, time(i) + shift));
                        2.0 * wave.zip(part).map(|(a, b)| a * b).sum::<f32>() / part.len() as f32
                    };
                    let level = wave(0.0).hypot(wave(0.25 / hertz));
                    assert!((level - 1.0).abs() < 0.05, "{hertz} Hz, {rate}: {level}");
                }
            }
        }
    }

    /// The samples at which a hit begins: it gets loud after silence.
    pub(in crate::sound) fn hits(played: &[f32]) -> Vec<usize> {
        let mut hits = Vec::new();
        let mut is_silent = true;
        for (index, part) in played.chunks(96).enumerate() {
            let peak = part.iter().fold(0.0, |peak: f32, v| peak.max(v.abs()));
            if is_silent && peak > 0.3 {
                hits.push(index * 96);
                is_silent = false;
            } else if peak < 0.1 {
                is_silent = true;
            }
        }
        hits
    }

    /// Drums are what suffers most from another speed.
    #[test]
    fn hits_are_heard_once_and_in_time() {
        // The first one is right at the start. Between them, it isn't completely silent.
        let sound = samples(10 * SECOND, |time| {
            let time = time % 0.25;
            (-60.0 * time).exp() * tone(1000.0, time) + 0.03 * tone(220.0, time)
        });
        for rate in [0.5, 0.8, 1.25, 1.5, 2.0, 3.0] {
            let played = play(&sound, 3, |_| rate);
            // The one right after the end can come a bit early.
            let hits = hits(&played[..played.len() - SECOND / 20]);
            assert_eq!(
                hits.len(),
                (12.0 * rate).ceil() as usize,
                "{rate}: {hits:?}"
            );
            assert_eq!(hits[0], 0);
            for (index, hit) in hits.iter().enumerate() {
                let late = *hit as f64 / 48.0 - index as f64 * 250.0 / rate;
                assert!(late.abs() < 20.0, "{rate}, hit {index}: {late} ms");
            }
        }
    }

    #[test]
    fn the_first_piece_is_exactly_there() {
        let sound = samples(SECOND, |time| (-60.0 * time).exp() * tone(1000.0, time));
        for rate in [0.5, 1.5, 3.0] {
            let played = play(&sound, 1, |_| rate);
            for (played, [there, _]) in played[..HOP].iter().zip(&sound.0) {
                assert_eq!(played, there, "{rate}");
            }
        }
    }

    /// A piece can have what came right before it in its middle.
    #[test]
    fn a_click_is_heard_once_and_as_loud() {
        let sound = samples(7 * SECOND, |time| match time % 0.21 {
            time if time < 0.0005 => 0.9,
            _ => 0.0,
        });
        for rate in [0.5, 0.9, 1.02, 1.05, 1.1, 1.2, 1.5, 2.0] {
            let played = play(&sound, 3, |_| rate);
            let hits = hits(&played[..played.len() - SECOND / 20]);
            for (index, hit) in hits.iter().enumerate() {
                let late = *hit as f64 / 48.0 - index as f64 * 210.0 / rate;
                assert!(late.abs() < 15.0, "{rate}, click {index}: {late} ms");
                let loud = played[*hit..hit + 96].iter().copied().fold(0.0, f32::max);
                assert!(loud > 0.7, "{rate}, click {index}: {loud}");
            }
        }
    }

    #[test]
    fn the_speed_can_change_all_the_time() {
        let sound = samples(8 * SECOND, |time| tone(220.0, time));
        let played = play(&sound, 3, |frame| 0.5 + frame as f64 / 60.0);
        // Nowhere is there a jump.
        let most = played.windows(2).map(|two| (two[1] - two[0]).abs());
        let most = most.fold(0.0, f32::max);
        assert!(
            most < 1.3 * std::f32::consts::TAU * 220.0 / SECOND as f32,
            "{most}"
        );
    }
}

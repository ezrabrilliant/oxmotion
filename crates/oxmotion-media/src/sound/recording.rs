use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};

/// The bytes of a sample: two channels, 32 bits each.
const SAMPLE_BYTES: u64 = 8;

/// A sound in a temporary file that is deleted with it. A minute takes 23 MB, so an hour
/// wouldn't fit well into memory.
#[derive(Debug)]
pub struct Recording {
    /// Left and right as 32-bit numbers, the lowest byte first.
    file: File,
    /// How many samples there are in the file.
    stored: u64,
    /// The same with the silence at the end, which isn't stored.
    length: u64,
}

impl Recording {
    /// A sound without samples.
    pub fn new() -> io::Result<Self> {
        Ok(Recording {
            file: tempfile::tempfile()?,
            stored: 0,
            length: 0,
        })
    }

    /// A file that is full of samples.
    pub(super) fn from_file(file: File) -> io::Result<Self> {
        let length = file.metadata()?.len() / SAMPLE_BYTES;
        Ok(Recording {
            file,
            stored: length,
            length,
        })
    }

    /// The number of samples.
    pub fn length(&self) -> u64 {
        self.length
    }

    /// Adds samples at the end.
    pub fn write(&mut self, samples: &[[f32; 2]]) -> io::Result<()> {
        if samples.iter().any(|sample| *sample != [0.0; 2]) {
            // What is between the end of the file and this place becomes zeros.
            self.file
                .seek(SeekFrom::Start(self.length * SAMPLE_BYTES))?;
            let values = samples.as_flattened().iter();
            let bytes: Vec<u8> = values.flat_map(|value| value.to_le_bytes()).collect();
            self.file.write_all(&bytes)?;
            self.stored = self.length + samples.len() as u64;
        }
        self.length += samples.len() as u64;
        Ok(())
    }

    /// Reads samples from `position` on. What comes after the end is silence.
    pub fn read(&self, position: u64, samples: &mut [[f32; 2]]) -> io::Result<()> {
        let left = self.stored.saturating_sub(position);
        let count = samples
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let (there, after) = samples.split_at_mut(count);
        after.fill([0.0; 2]);
        let mut bytes = vec![0; count * SAMPLE_BYTES as usize];
        read_exact_at(
            &self.file,
            &mut bytes,
            position.saturating_mul(SAMPLE_BYTES),
        )?;
        let (chunks, _) = bytes.as_chunks::<4>();
        let values = chunks.iter().map(|&bytes| f32::from_le_bytes(bytes));
        for (to, value) in there.as_flattened_mut().iter_mut().zip(values) {
            // A broken file can have any value.
            *to = if value.is_finite() { value } else { 0.0 };
        }
        Ok(())
    }
}

/// Reads without a position that others could change at the same time.
fn read_exact_at(file: &File, mut bytes: &mut [u8], mut position: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(file, bytes, position);
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, bytes, position);
        match read {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                bytes = &mut bytes[count..];
                position += count as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_after_the_end_are_silence() {
        let mut sound = Recording::new().unwrap();
        sound.write(&[[0.5, -0.5], [f32::NAN, 0.25]]).unwrap();
        let mut samples = [[9.0; 2]; 3];
        sound.read(0, &mut samples).unwrap();
        assert_eq!(samples, [[0.5, -0.5], [0.0, 0.25], [0.0; 2]]);
        sound.read(1, &mut samples).unwrap();
        assert_eq!(samples, [[0.0, 0.25], [0.0; 2], [0.0; 2]]);
        sound.read(u64::MAX, &mut samples).unwrap();
        assert_eq!(samples, [[0.0; 2]; 3]);
    }

    #[test]
    fn silence_at_the_end_takes_no_space() {
        let mut sound = Recording::new().unwrap();
        let size = |sound: &Recording| sound.file.metadata().unwrap().len();
        sound.write(&[[0.0; 2]; 2]).unwrap();
        assert_eq!((sound.length(), size(&sound)), (2, 0));
        sound.write(&[[1.0; 2]]).unwrap();
        // It can be read in between.
        let mut samples = [[9.0; 2]; 4];
        sound.read(1, &mut samples).unwrap();
        assert_eq!(samples, [[0.0; 2], [1.0; 2], [0.0; 2], [0.0; 2]]);
        sound.write(&[[0.0; 2]; 1000]).unwrap();
        assert_eq!((sound.length(), size(&sound)), (1003, 24));
        sound.write(&[[0.5; 2]]).unwrap();
        sound.read(1002, &mut samples).unwrap();
        assert_eq!(samples, [[0.0; 2], [0.5; 2], [0.0; 2], [0.0; 2]]);
    }
}

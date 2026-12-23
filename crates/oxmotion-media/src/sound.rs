//! The sound of a video: `Soundtrack` collects what each frame plays, `Sounds` decodes the
//! files, and `Mix` adds it all together.

mod decode;
mod error;
mod mix;
mod range;
mod recording;
mod sounds;
mod stretch;
mod track;

pub use error::{SoundError, SoundProblem};
pub use mix::Mix;
pub use recording::Recording;
pub use sounds::{Sounds, find_sound};
pub use track::{Clip, Soundtrack};

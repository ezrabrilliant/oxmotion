//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod location;

pub use location::SourceLocation;

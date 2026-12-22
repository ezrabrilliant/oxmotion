//! Turns an element tree into a display list: CSS values, flexbox layout and text.
//! It draws nothing and reads no files.

// Most of the crate has no users until the display list is built.
#![allow(dead_code, unused_imports)]

mod css;

//! Reads SVG files.

mod clip;
mod filter;
mod mask;
mod paint;
mod reader;
#[cfg(test)]
mod tests;
mod variables;

use std::panic::resume_unwind;
use std::sync::{Arc, Mutex, PoisonError};

use oxmotion_core::{Color, Drawing};
use usvg::roxmltree::{Document, Node, ParsingOptions};

use crate::PictureError;
use crate::cache::Content;
use crate::decode::is_image;

/// For how many colours a drawing is kept.
const COLORS: usize = 32;

/// How much stack a thread gets that reads a file. usvg allows 1024 groups inside of each
/// other, which is too much for a usual thread. Only what is needed becomes memory.
const STACK: usize = 32 << 20;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// An SVG file, and the drawings that were made of it.
pub(crate) struct Svg {
    /// Of the file, for messages.
    path: String,
    text: String,
    /// Where in the text the colour of the drawing can be set, if that changes anything.
    color_slot: Option<usize>,
    /// What isn't drawn, as far as it can be seen in the text.
    problems: Vec<String>,
    /// The last one was used last.
    drawings: Mutex<Vec<(Color, Arc<Drawing>)>>,
}

impl Content for Svg {
    fn read(path: &str, file: Vec<u8>) -> Result<Self, PictureError> {
        if is_image(&file) {
            return Err(PictureError::IsImage { path: path.into() });
        }
        let broken = |message: String| PictureError::Broken {
            path: path.into(),
            message,
        };
        if file.starts_with(&[0x1f, 0x8b]) {
            return Err(broken("it is compressed; save it as a plain SVG".into()));
        }
        let text = String::from_utf8(file).map_err(|_| broken("it isn't UTF-8 text".into()))?;
        let text = variables::replaced(text);
        let document = parse(&text).map_err(broken)?;
        let root = document.root_element();
        let name = root.tag_name();
        if name.name() != "svg" {
            let message = format!("its first element is <{}>, not <svg>", name.name());
            return Err(broken(message));
        }
        if name.namespace() != Some(NAMESPACE) {
            let message = format!("write <svg xmlns=\"{NAMESPACE}\"> at its start");
            return Err(broken(message));
        }
        let color_slot = color_slot(&text, root);
        let problems = missing(&document);
        let svg = Svg {
            path: path.into(),
            text,
            color_slot,
            problems,
            drawings: Mutex::default(),
        };
        // It shows whether the file can be used. This is the colour that most will want, too.
        let drawing = svg.draw(Color::BLACK).map_err(broken)?;
        svg.keep(Color::BLACK, drawing);
        Ok(svg)
    }

    fn bytes(&self) -> usize {
        let drawings = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        let drawings = drawings.iter().map(|(_, drawing)| drawing.bytes());
        self.text.len() + drawings.sum::<usize>()
    }
}

impl Svg {
    /// The drawing with this `currentColor`.
    pub(crate) fn colored(&self, color: Color) -> Arc<Drawing> {
        let color = if self.color_slot.is_some() {
            color
        } else {
            Color::BLACK
        };
        if let Some(drawing) = self.kept(color) {
            return drawing;
        }
        // Another thread may do the same right now. That is rare, and waiting takes as long.
        let drawing = self.draw(color);
        self.keep(
            color,
            drawing.expect("it could be read with another colour"),
        )
    }

    fn kept(&self, color: Color) -> Option<Arc<Drawing>> {
        let mut drawings = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        let index = drawings.iter().position(|(c, _)| *c == color)?;
        let found = drawings.remove(index);
        let drawing = Arc::clone(&found.1);
        drawings.push(found);
        Some(drawing)
    }

    fn keep(&self, color: Color, drawing: Drawing) -> Arc<Drawing> {
        let drawing = Arc::new(drawing);
        let mut drawings = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        if drawings.len() >= COLORS {
            drawings.remove(0);
        }
        drawings.push((color, Arc::clone(&drawing)));
        drawing
    }

    fn draw(&self, color: Color) -> Result<Drawing, String> {
        let read = || match self.color_slot {
            Some(slot) if color != Color::BLACK => {
                let (before, after) = self.text.split_at(slot);
                let text = format!("{before} color=\"{color}\"{after}");
                reader::read(&self.path, &parse(&text)?)
            }
            _ => reader::read(&self.path, &parse(&self.text)?),
        };
        let mut drawing = std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(STACK);
            let thread = thread.spawn_scoped(scope, read);
            let thread = thread.map_err(|error| format!("no thread for it: {error}"))?;
            thread.join().unwrap_or_else(|panic| resume_unwind(panic))
        })?;
        drawing.problems.splice(0..0, self.problems.iter().cloned());
        Ok(drawing)
    }
}

fn parse(text: &str) -> Result<Document<'_>, String> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, options).map_err(|error| error.to_string())
}

/// The end of the name in `<svg`, unless a `color` there would have no effect.
fn color_slot(text: &str, root: Node<'_, '_>) -> Option<usize> {
    let is_used = text
        .as_bytes()
        .windows("currentcolor".len())
        .any(|word| word.eq_ignore_ascii_case(b"currentcolor"));
    if !is_used || root.has_attribute("color") {
        return None;
    }
    let start = root.range().start;
    let name = text[start..].find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
    Some(start + name)
}

/// What the document contains that is never drawn.
fn missing(document: &Document<'_>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut add = |problem: &str| {
        if !problems.iter().any(|p| p == problem) {
            problems.push(problem.to_string());
        }
    };
    let elements = document.descendants().filter(Node::is_element);
    for element in elements.filter(|e| e.tag_name().namespace() == Some(NAMESPACE)) {
        match element.tag_name().name() {
            "text" => add(
                "contains text, which isn't drawn; turn it into paths in the program that made it",
            ),
            "foreignObject" => add("contains HTML, which isn't drawn"),
            "animate" | "animateTransform" | "animateMotion" | "set" => add(ANIMATED),
            "style" if element.text().is_some_and(|css| css.contains("@keyframes")) => {
                add(ANIMATED);
            }
            _ => {}
        }
    }
    problems
}

const ANIMATED: &str = "contains animations, which aren't played";

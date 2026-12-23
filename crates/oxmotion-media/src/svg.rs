//! Reads SVG files.

mod clip;
mod css;
mod filter;
mod images;
mod limits;
mod mask;
mod paint;
mod pattern;
mod reader;
mod recolor;
mod style;
#[cfg(test)]
mod tests;
mod values;

use std::panic::resume_unwind;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use oxmotion_core::{Color, Drawing};
use usvg::roxmltree::{Document, Node, ParsingOptions};

use self::images::Images;
use self::recolor::Template;
use crate::PictureError;
use crate::cache::Content;
use crate::decode::{UNKNOWN, format};

/// For how many colours a drawing is kept.
const COLORS: usize = 32;

/// From how many colours on it is worth finding out where they are.
const MANY_COLORS: usize = 4;

/// How much stack a thread gets that reads a file. `limits.rs` makes sure that it is enough.
/// Only what is needed becomes memory.
const STACK: usize = 64 << 20;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";

const ANIMATED: &str = "contains animations, which aren't played";

const TOO_DEEP: &str = "it has too many elements inside of each other, or that refer to each other";

/// An SVG file, and the drawings that were made of it.
pub(crate) struct Svg {
    /// Of the file, for messages.
    path: String,
    text: String,
    /// Where in the text the colour of the drawing can be set, if that changes anything.
    color_slot: Option<usize>,
    /// What isn't drawn, as far as it can be seen in the text.
    problems: Vec<String>,
    images: Images,
    /// The last one was used last.
    drawings: Mutex<Vec<(Color, Arc<Drawing>)>>,
    /// Makes drawings with other colours, if that is possible.
    template: OnceLock<Option<Template>>,
}

impl Content for Svg {
    fn read(path: &str, file: Vec<u8>) -> Result<Self, PictureError> {
        let broken = |message: String| PictureError::Broken {
            path: path.into(),
            message,
        };
        match format(path, &file) {
            Ok(_) => return Err(PictureError::IsImage { path: path.into() }),
            Err(PictureError::Format { name, .. }) if name != UNKNOWN => {
                return Err(broken(format!("it is {name}")));
            }
            Err(_) => {}
        }
        if file.starts_with(&[0x1f, 0x8b]) {
            return Err(broken("it is compressed; save it as a plain SVG".into()));
        }
        let text = String::from_utf8(file).map_err(|_| broken("it isn't UTF-8 text".into()))?;
        with_stack(|| Svg::of_text(path, text)).map_err(broken)
    }

    fn bytes(&self) -> usize {
        let drawings = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        let drawings = drawings.iter().map(|(_, drawing)| drawing.bytes());
        self.text.len() + self.images.bytes() + drawings.sum::<usize>()
    }
}

impl Svg {
    fn of_text(path: &str, text: String) -> Result<Self, String> {
        let Prepared { text, problems } = prepared(text)?;
        let document = parse(&text)?;
        let svg = Svg {
            path: path.into(),
            color_slot: color_slot(document.root_element()),
            problems,
            images: Images::default(),
            drawings: Mutex::default(),
            template: OnceLock::new(),
            text: String::new(),
        };
        // It shows whether the file can be used. This is the colour that most will want, too.
        let drawing = svg.draw_document(&document)?;
        svg.keep(Color::BLACK, drawing);
        drop(document);
        Ok(Svg { text, ..svg })
    }

    /// The drawing with this `currentColor`.
    pub(crate) fn colored(&self, color: Color) -> Arc<Drawing> {
        let color = if self.color_slot.is_some() {
            color
        } else {
            Color::BLACK
        };
        let (kept, count) = self.kept(color);
        if let Some(drawing) = kept {
            return drawing;
        }
        // An animated colour is another one in each frame.
        let template = (count >= MANY_COLORS).then(|| {
            let template = self
                .template
                .get_or_init(|| Template::new(|c| self.draw(c)));
            template.as_ref()?.colored(color)
        });
        // Another thread may do the same right now. That is rare, and waiting takes as long.
        let drawing = match template.flatten() {
            Some(drawing) => Ok(drawing),
            None => self.draw(color),
        };
        match drawing {
            Ok(drawing) => self.keep(color, drawing),
            // The file is fine, because it was read before.
            Err(error) => Arc::new(Drawing {
                problems: vec![format!("can't be drawn: {error}")],
                ..Drawing::default()
            }),
        }
    }

    /// The drawing with this colour if there is one, and how many there are.
    fn kept(&self, color: Color) -> (Option<Arc<Drawing>>, usize) {
        let mut drawings = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        let count = drawings.len();
        let Some(index) = drawings.iter().position(|(c, _)| *c == color) else {
            return (None, count);
        };
        let found = drawings.remove(index);
        let drawing = Arc::clone(&found.1);
        drawings.push(found);
        (Some(drawing), count)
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

    /// Reads the text again with another colour.
    fn draw(&self, color: Color) -> Result<Drawing, String> {
        with_stack(|| match self.color_slot {
            Some(slot) => {
                let (before, after) = self.text.split_at(slot);
                let text = format!("{before} color=\"{color}\"{after}");
                self.draw_document(&parse(&text)?)
            }
            None => self.draw_document(&parse(&self.text)?),
        })
    }

    fn draw_document(&self, document: &Document<'_>) -> Result<Drawing, String> {
        let mut drawing = reader::read(&self.path, document, &self.images)?;
        drawing.problems.splice(0..0, self.problems.iter().cloned());
        Ok(drawing)
    }
}

/// Runs something that needs a lot of stack.
fn with_stack<T: Send>(run: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK);
        let thread = thread.spawn_scoped(scope, run);
        let thread = thread.map_err(|error| format!("no thread for it: {error}"))?;
        thread.join().unwrap_or_else(|panic| resume_unwind(panic))
    })
}

/// A file that usvg can read.
struct Prepared {
    text: String,
    /// What isn't drawn.
    problems: Vec<String>,
}

fn prepared(text: String) -> Result<Prepared, String> {
    let document = parse(&text)?;
    let name = document.root_element().tag_name();
    if name.name() != "svg" {
        return Err(format!("its first element is <{}>, not <svg>", name.name()));
    }
    if name.namespace() != Some(NAMESPACE) {
        return Err(format!("write <svg xmlns=\"{NAMESPACE}\"> at its start"));
    }
    let mut styled = style::applied(&document)?;
    let mut problems = match &styled.text {
        Some(text) => limits::check(&parse(text)?)?,
        None => limits::check(&document)?,
    };
    drop(document);
    styled
        .problems
        .retain(|problem| !problems.contains(problem));
    problems.append(&mut styled.problems);
    Ok(Prepared {
        text: styled.text.unwrap_or(text),
        problems,
    })
}

fn parse(text: &str) -> Result<Document<'_>, String> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, options).map_err(|error| error.to_string())
}

/// Where a `color` can be added to the root element, unless it would have no effect.
fn color_slot(root: Node<'_, '_>) -> Option<usize> {
    let text = root.document().input_text();
    let is_used = text
        .as_bytes()
        .windows("currentcolor".len())
        .any(|word| word.eq_ignore_ascii_case(b"currentcolor"));
    let style = root.attribute("style").unwrap_or_default();
    let has_own =
        root.has_attribute("color") || css::declarations(style).iter().any(|d| d.name == "color");
    (is_used && !has_own).then(|| name_end(root))
}

/// The end of the name in `<svg`, where attributes can be added.
fn name_end(element: Node<'_, '_>) -> usize {
    let start = element.range().start;
    let text = &element.document().input_text()[start..];
    let end = text.find(|c: char| c.is_whitespace() || c == '>' || c == '/');
    start + end.unwrap_or(text.len())
}

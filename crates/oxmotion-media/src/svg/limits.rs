//! Looks at what an SVG file draws before usvg does: whether that is too much, and what of it
//! oxmotion can't draw.
//!
//! A shape can be filled with a pattern, whose shapes are filled with other patterns, and so on.
//! With two references at each level, 20 levels are a million shapes, in a file of 3 KB. And a
//! chain of thousands would fill the stack, which ends the program.

use std::collections::{HashMap, HashSet};

use usvg::roxmltree::{Document, Node, NodeId};

use super::css::declarations;
use super::{ANIMATED, NAMESPACE, TOO_DEEP};

/// How many elements a file can draw. One that is used twice counts twice.
const MAX_ELEMENTS: u64 = 1_000_000;

/// How many elements can be inside of each other or refer to each other. A thread that reads
/// such a file needs up to 10 KB of its stack for each of them.
const MAX_CHAIN: usize = 1500;

/// Returns what is drawn, but not by oxmotion.
pub(super) fn check(document: &Document<'_>) -> Result<Vec<String>, String> {
    let mut check = Check::default();
    for node in document.descendants() {
        if let Some(id) = node.attribute("id") {
            // Of several with the same one, the first one counts.
            check.ids.entry(id).or_insert(node);
        }
    }
    let all = check.element(document.root_element(), 0)?;
    if all.elements > MAX_ELEMENTS {
        return Err("it draws more than a million elements, if those count again that are used several times".into());
    }
    Ok(check.problems)
}

#[derive(Default)]
struct Check<'a, 'input> {
    ids: HashMap<&'a str, Node<'a, 'input>>,
    done: HashMap<NodeId, Size>,
    /// Those that lead to the current one. A reference to one of them has no effect.
    open: HashSet<NodeId>,
    problems: Vec<String>,
}

/// What drawing an element takes.
#[derive(Debug, Clone, Copy, Default)]
struct Size {
    /// How many are drawn.
    elements: u64,
    /// How many of them are shapes, which can have a pattern each.
    shapes: u64,
    /// The points of the shapes, which can have a marker each.
    points: u64,
    /// How many are inside of each other.
    depth: usize,
}

impl Size {
    fn add(&mut self, other: Size) {
        self.elements = self.elements.saturating_add(other.elements);
        self.shapes = self.shapes.saturating_add(other.shapes);
        self.points = self.points.saturating_add(other.points);
        self.depth = self.depth.max(other.depth);
    }

    /// Adds something else that is drawn this many times.
    fn add_times(&mut self, times: u64, other: Size) {
        let elements = other.elements.saturating_mul(times);
        self.elements = self.elements.saturating_add(elements);
        self.depth = self.depth.max(other.depth);
    }
}

impl<'a, 'input> Check<'a, 'input> {
    fn problem(&mut self, problem: &str) {
        if !self.problems.iter().any(|p| p == problem) {
            self.problems.push(problem.to_string());
        }
    }

    /// The size of an element with all that it refers to. `level` is how many lead to it.
    fn element(&mut self, node: Node<'a, 'input>, level: usize) -> Result<Size, String> {
        if let Some(size) = self.done.get(&node.id()) {
            return if level + size.depth > MAX_CHAIN {
                Err(TOO_DEEP.into())
            } else {
                Ok(*size)
            };
        }
        if level > MAX_CHAIN {
            return Err(TOO_DEEP.into());
        }
        if node.tag_name().namespace() != Some(NAMESPACE) || !self.open.insert(node.id()) {
            return Ok(Size::default());
        }
        let style = node.attribute("style").map(declarations);
        let style = style.unwrap_or_default();
        let property = |name: &str| {
            let last = style.iter().rev().find(|d| d.name == name);
            last.map(|d| &*d.value).or_else(|| node.attribute(name))
        };
        let mut size = Size::default();
        if property("display") != Some("none") {
            size = self.drawn(node, &property, level)?;
        }
        self.open.remove(&node.id());
        self.done.insert(node.id(), size);
        Ok(size)
    }

    fn drawn<'p>(
        &mut self,
        node: Node<'a, 'input>,
        property: &impl Fn(&str) -> Option<&'p str>,
        level: usize,
    ) -> Result<Size, String> {
        let name = node.tag_name().name();
        self.look_at(node, name, property);
        let mut size = Size::default();
        for child in node.children().filter(Node::is_element) {
            if !is_hidden(child.tag_name().name()) {
                let child = self.element(child, level + 1)?;
                size.add(child);
            }
        }
        if let Some(points) = points(node, name) {
            size.shapes += 1;
            size.points += points;
        }
        // What else is drawn for it, and how often.
        let own = size;
        let mut refer = |link: Option<&str>, times: u64| -> Result<(), String> {
            let target = link.and_then(|id| self.ids.get(id)).copied();
            if let Some(target) = target.filter(|_| times > 0) {
                let target = self.element(target, level + 1)?;
                size.add_times(times, target);
            }
            Ok(())
        };
        for name in ["fill", "stroke"] {
            refer(property(name).and_then(link), own.shapes)?;
        }
        for name in ["mask", "clip-path", "filter"] {
            refer(property(name).and_then(link), 1)?;
        }
        for (name, times) in [
            ("marker", own.points),
            ("marker-start", own.shapes),
            ("marker-mid", own.points),
            ("marker-end", own.shapes),
        ] {
            refer(property(name).and_then(link), times)?;
        }
        let href = node.attributes().find(|a| a.name() == "href");
        let target = href.and_then(|href| href.value().trim().strip_prefix('#'));
        if name == "use" {
            // Its shapes can get patterns from the elements around it.
            if let Some(target) = target.and_then(|id| self.ids.get(id)).copied() {
                if self.open.contains(&target.id()) {
                    return Err("a <use> in it refers to something that contains it".into());
                }
                size.add(self.element(target, level + 1)?);
            }
        } else if name != "a" {
            refer(target, 1)?;
        }
        // A gradient is one paint, however many use it.
        if !matches!(name, "linearGradient" | "radialGradient" | "stop") {
            size.elements += 1;
        }
        size.depth += 1;
        Ok(size)
    }

    /// Finds what isn't drawn.
    fn look_at<'p>(
        &mut self,
        node: Node<'a, 'input>,
        name: &str,
        property: &impl Fn(&str) -> Option<&'p str>,
    ) {
        match name {
            "text" => self.problem(
                "contains text, which isn't drawn; turn it into paths in the program that made it",
            ),
            // Illustrator adds data for itself in this way. Browsers don't show that, either.
            "foreignObject" if !node.has_attribute("requiredExtensions") => {
                self.problem("contains HTML, which isn't drawn");
            }
            name if is_animation(name) => self.problem(ANIMATED),
            "use" => {
                let href = node.attributes().find(|a| a.name() == "href");
                let file = href.map_or("", |href| href.value().trim());
                if !file.is_empty() && !file.starts_with('#') {
                    self.problem(&format!(
                        "refers to another file ({file}), which isn't drawn; embed it instead"
                    ));
                }
            }
            "image" => {
                let is_pixelated =
                    |value: &str| matches!(value, "pixelated" | "crisp-edges" | "optimizeSpeed");
                let around = node.ancestors().skip(1);
                let around = around.filter_map(|n| n.attribute("image-rendering")).next();
                if property("image-rendering")
                    .or(around)
                    .is_some_and(is_pixelated)
                {
                    self.problem("contains an image with sharp pixels, which are blurred");
                }
            }
            "linearGradient" | "radialGradient"
                if property("color-interpolation") == Some("linearRGB") =>
            {
                self.problem("contains a gradient in linearRGB, which is drawn in sRGB");
            }
            _ => {}
        }
    }
}

pub(super) fn is_animation(element: &str) -> bool {
    matches!(
        element,
        "animate" | "animateTransform" | "animateMotion" | "set"
    )
}

/// Whether an element is only drawn where another one refers to it.
fn is_hidden(name: &str) -> bool {
    matches!(
        name,
        "defs"
            | "symbol"
            | "clipPath"
            | "mask"
            | "pattern"
            | "marker"
            | "linearGradient"
            | "radialGradient"
            | "filter"
            | "style"
            | "metadata"
            | "title"
            | "desc"
            | "script"
    )
}

/// The id in `url(#id)`.
fn link(value: &str) -> Option<&str> {
    let inside = value.trim().strip_prefix("url(")?;
    let end = inside.find(')')?;
    let link = inside[..end].trim().trim_matches(['"', '\'']);
    link.strip_prefix('#')
}

/// About how many points a shape has, or `None` if it isn't one.
fn points(node: Node<'_, '_>, name: &str) -> Option<u64> {
    let count = |attribute: &str| {
        let text = node.attribute(attribute).unwrap_or_default();
        // Each point has at least one number.
        let is_number = |c: char| c.is_ascii_digit() || c == '.';
        let numbers = text.split(|c: char| !is_number(c));
        numbers.filter(|number| !number.is_empty()).count() as u64
    };
    match name {
        "path" => Some(count("d")),
        "polyline" | "polygon" => Some(count("points").div_ceil(2)),
        "rect" | "circle" | "ellipse" | "line" => Some(4),
        "text" => Some(1),
        _ => None,
    }
}

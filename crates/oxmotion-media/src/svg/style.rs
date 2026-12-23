//! Applies the CSS of an SVG file.
//!
//! usvg only knows the CSS of 1999: no variables, colours such as `oklch()`, units in transforms
//! or `:root`. So this works out the style of each element first, and writes it into the
//! element in a form that usvg can read. Its style sheets are gone after that.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use oxmotion_core::kurbo::Vec2;
use usvg::roxmltree::{Document, Node, NodeId};

use super::NAMESPACE;
use super::css::{Declaration, Sheet, Tested, declarations, find, shortened, without_comments};
use super::limits::is_animation;
use super::values::{Placement, filter, has_huge_number, length, paint};

/// How many groups can be inside of each other. usvg has the same limit.
pub(super) const MAX_DEPTH: usize = 1024;

/// How deep variables can refer to each other.
const MAX_VARIABLES: u32 = 32;

/// How many bytes the values of variables can have together. Those that refer to others twice
/// could otherwise make a small file fill the memory.
const MAX_GROWTH: usize = 16 << 20;

/// How many steps selectors can take together. That is a fraction of a second, and enough for
/// 1000 rules and 30,000 elements.
const MAX_STEPS: usize = 30_000_000;

/// A file with its styles applied.
#[derive(Debug, PartialEq)]
pub(super) struct Styled {
    /// `None` if it can stay as it is.
    pub(super) text: Option<String>,
    /// What has no effect.
    pub(super) problems: Vec<String>,
}

pub(super) fn applied(document: &Document<'_>) -> Result<Styled, String> {
    let sheets = sheets(document);
    let css = without_comments(&sheets);
    let mut sheet = Sheet::read(&css);
    let problems = std::mem::take(&mut sheet.problems);
    let mut styles = Styles {
        ids: document
            .descendants()
            .filter_map(|node| node.attribute("id"))
            .collect(),
        variables: HashMap::new(),
        used_variables: HashSet::new(),
        growth: MAX_GROWTH,
        problems,
        edits: Vec::new(),
        body: document.root_element().range().start,
        blends: document.input_text().contains("mix-blend-mode"),
    };
    let steps = Cell::new(MAX_STEPS);
    let mut open: Vec<Node<'_, '_>> = Vec::new();
    for node in document.descendants().filter(Node::is_element) {
        while open.last().is_some_and(|last| Some(*last) != node.parent()) {
            open.pop();
        }
        open.push(node);
        if open.len() > MAX_DEPTH {
            return Err(super::TOO_DEEP.into());
        }
        if node.tag_name().namespace() == Some(NAMESPACE) {
            let steps = &steps;
            let rules = if sheet.is_empty() {
                Vec::new()
            } else {
                sheet.matching(&Tested { node, steps })
            };
            styles.element(node, &rules);
        }
    }
    if steps.get() == 0 {
        return Err("the selectors in its CSS are too complicated".into());
    }
    if styles.growth == 0 {
        return Err("its CSS variables refer to each other too often".into());
    }
    styles.unreached_variables(document);
    let Styles {
        mut edits,
        problems,
        ..
    } = styles;
    let text = document.input_text();
    let contents = style_elements(document).filter_map(|node| content(text, node));
    edits.extend(contents.map(|place| (place, String::new())));
    Ok(Styled {
        text: (!edits.is_empty()).then(|| edited(text, edits)),
        problems,
    })
}

fn style_elements<'a, 'input>(
    document: &'a Document<'input>,
) -> impl Iterator<Item = Node<'a, 'input>> {
    let elements = document.descendants();
    elements.filter(|node| node.has_tag_name("style"))
}

/// Where the text in an element is.
fn content(text: &str, node: Node<'_, '_>) -> Option<Range<usize>> {
    let place = node.range();
    let attributes = node.attributes().map(|attribute| attribute.range().end);
    let start = attributes.max().unwrap_or(place.start);
    let start = start + text[start..place.end].find('>')? + 1;
    let end = place.start + text[place].rfind("</")?;
    (start < end).then_some(start..end)
}

/// All style sheets of the file.
fn sheets(document: &Document<'_>) -> String {
    let mut css = String::new();
    for node in style_elements(document) {
        let kind = node.attribute("type").unwrap_or_default();
        if !kind.is_empty() && !kind.eq_ignore_ascii_case("text/css") {
            continue;
        }
        // Something in `<!-- -->` isn't there, unlike in HTML.
        let texts = node.children().filter(Node::is_text);
        let texts = texts.filter_map(|child| child.text());
        let texts: String = texts.collect();
        match node.attribute("media") {
            Some(media) => css += &format!("@media {media} {{{texts}}}\n"),
            None => css += &(texts + "\n"),
        }
    }
    css
}

/// The text with other texts in these places.
fn edited(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(place, _)| (place.start, place.end));
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (place, new) in edits {
        // An element of an entity is in the document several times, but only once in the text.
        if place.start >= done {
            out += &text[done..place.start];
            out += &new;
            done = place.end;
        }
    }
    out += &text[done..];
    out
}

struct Styles<'a> {
    ids: HashSet<&'a str>,
    /// What each element sets itself.
    variables: HashMap<NodeId, HashMap<String, String>>,
    /// Those that something asks for.
    used_variables: HashSet<String>,
    /// How many bytes the values can still have.
    growth: usize,
    problems: Vec<String>,
    edits: Vec<(Range<usize>, String)>,
    /// Where the text of the root element starts. Entities are before it.
    body: usize,
    /// Whether anything blends with what is below it.
    blends: bool,
}

/// What a value is for usvg.
enum Value<'v> {
    /// Text that it can read.
    Is(Cow<'v, str>),
    /// As if there were none.
    Unset,
    /// Something that isn't a value. The one that counts less is used.
    Invalid,
}

impl Styles<'_> {
    fn problem(&mut self, problem: String) {
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    fn element(&mut self, node: Node<'_, '_>, rules: &[&Declaration<'_>]) {
        let own = node.attribute("style").map(declarations);
        let own = own.unwrap_or_default();
        let (important, usual): (Vec<_>, Vec<_>) = rules
            .iter()
            .copied()
            .chain(&own)
            .partition(|declaration| declaration.is_important);
        let all = || usual.iter().chain(&important).copied();
        for declaration in all().filter(|d| d.name.starts_with("--")) {
            let variables = self.variables.entry(node.id()).or_default();
            variables.insert(declaration.name.to_string(), declaration.value.to_string());
        }

        // From the one that counts most on.
        let mut names = HashSet::new();
        let mut found: Vec<(&str, Value<'_>)> = Vec::new();
        let mut is_changed = !rules.is_empty();
        for declaration in all().rev().filter(|d| !d.name.starts_with("--")) {
            let name = &*declaration.name;
            if names.contains(name) {
                continue;
            }
            let value = self.value(node, name, &declaration.value);
            is_changed |= !matches!(&value, Value::Is(new) if *new == declaration.value);
            if !matches!(value, Value::Invalid) {
                names.insert(name);
                found.push((name, value));
            }
        }
        found.reverse();

        let mut attributes: Vec<(&str, Option<String>)> = Vec::new();
        // In `<animate fill="freeze">`, it isn't a colour.
        let is_animation = is_animation(node.tag_name().name());
        for attribute in node.attributes().filter(|_| !is_animation) {
            let (name, value) = (attribute.name(), attribute.value());
            if attribute.namespace().is_some() || matches!(name, "style" | "class" | "id") {
                continue;
            }
            match self.value(node, name, value) {
                Value::Is(new) if new == value => {}
                Value::Is(new) => attributes.push((name, Some(new.into_owned()))),
                Value::Unset | Value::Invalid => attributes.push((name, None)),
            }
        }

        let mut style = String::new();
        if self.place(node, &found, &mut attributes) {
            is_changed = true;
        }
        for (name, value) in found {
            let value = match value {
                Value::Is(value) => value,
                Value::Unset => initial(name).into(),
                Value::Invalid => continue,
            };
            if is_placement(name) {
                continue;
            }
            if is_size(node.tag_name().name(), name) {
                // For usvg, these are only attributes.
                if let Some(value) = size(name, &value) {
                    attributes.retain(|(other, _)| *other != name);
                    attributes.push((name, Some(value)));
                    is_changed = true;
                }
                continue;
            }
            style += &format!("{name}:{value};");
        }
        // For usvg, the edges of an inner `<svg>` are a clip path as well. Only a real one keeps
        // what is inside from blending with what is below.
        if self.blends && (style.contains("clip-path:") || node.has_attribute("clip-path")) {
            // Before the others, because usvg doesn't read on after an empty declaration.
            let own = node.attribute("style").filter(|_| !is_changed);
            style = format!("isolation:isolate;{}", own.unwrap_or(&style));
            is_changed = true;
        }
        if is_changed {
            attributes.push(("style", Some(style).filter(|style| !style.is_empty())));
        }
        self.write(node, attributes);
    }

    /// Changes the attributes of an element.
    fn write(&mut self, node: Node<'_, '_>, attributes: Vec<(&str, Option<String>)>) {
        // Quotes in an entity can have another meaning.
        if attributes.is_empty() || node.range().start < self.body {
            return;
        }
        let mut new = String::new();
        for (name, value) in attributes {
            let text = value.map(|value| format!("{name}=\"{}\"", escaped(&value)));
            match node.attribute_node(name) {
                Some(old) => self.edits.push((old.range(), text.unwrap_or_default())),
                None => new.extend(text.map(|text| format!(" {text}"))),
            }
        }
        if !new.is_empty() {
            let end = super::name_end(node);
            self.edits.push((end..end, new));
        }
    }

    /// Puts all that moves an element into its `transform`. Returns whether there is any CSS
    /// that does.
    fn place(
        &mut self,
        node: Node<'_, '_>,
        found: &[(&str, Value<'_>)],
        attributes: &mut Vec<(&str, Option<String>)>,
    ) -> bool {
        let get = |name: &str| {
            let (_, value) = found.iter().find(|(other, _)| *other == name)?;
            match value {
                Value::Is(value) => Some(&**value),
                _ => None,
            }
        };
        let placement = Placement {
            translate: get("translate"),
            rotate: get("rotate"),
            scale: get("scale"),
            transform: get("transform"),
            attribute: node.attribute("transform"),
            origin: get("transform-origin"),
            attribute_origin: node.attribute("transform-origin"),
        };
        let is_css = found.iter().any(|(name, _)| is_placement(name));
        // Those of gradients and patterns aren't in the attribute `transform`.
        let has_transform = !matches!(
            node.tag_name().name(),
            "linearGradient" | "radialGradient" | "pattern"
        );
        if !is_css || !has_transform {
            return is_css;
        }
        let is_own_box = get("transform-box").is_some_and(|value| !value.contains("view-box"));
        let has_origin = placement.origin.or(placement.attribute_origin).is_some();
        let Some(matrix) = placement.matrix(view_box(node)) else {
            self.problem("uses a transform in its CSS that oxmotion can't read".into());
            return true;
        };
        if is_own_box && has_origin && matrix != Default::default() {
            self.problem(
                "uses transform-box, which has no effect; some things may be at the wrong place"
                    .into(),
            );
        }
        let [a, b, c, d, e, f] = matrix.as_coeffs();
        let matrix = format!("matrix({a} {b} {c} {d} {e} {f})");
        attributes.retain(|(name, _)| !is_placement(name));
        attributes.push(("transform", Some(matrix)));
        attributes.push(("transform-origin", Some("0 0".into())));
        true
    }

    /// The value of a property or attribute, in a form that usvg can read.
    fn value<'v>(&mut self, node: Node<'_, '_>, name: &str, text: &'v str) -> Value<'v> {
        if text.contains("var(") {
            let Some(value) = self.replaced(node, text, 0) else {
                return Value::Unset;
            };
            return match self.known_value(name, &value) {
                Value::Is(value) => Value::Is(value.into_owned().into()),
                // It is too late for one that counts less.
                Value::Unset | Value::Invalid => Value::Unset,
            };
        }
        self.known_value(name, text)
    }

    fn known_value<'v>(&mut self, name: &str, text: &'v str) -> Value<'v> {
        let is = |value: Option<Cow<'v, str>>| value.map_or(Value::Invalid, Value::Is);
        match name {
            "fill" | "stroke" | "stop-color" | "flood-color" | "lighting-color" | "color" => {
                let text = text.trim();
                match (text, name) {
                    ("initial", "fill" | "color") => return Value::Is("black".into()),
                    ("initial", "stroke") => return Value::Is("none".into()),
                    _ if is_wide(text) => return Value::Unset,
                    _ => {}
                }
                let value = paint(text);
                if value.is_none() && !text.is_empty() {
                    let text = shortened(text);
                    self.problem(format!("uses the colour \"{text}\", which isn't one"));
                }
                is(value)
            }
            "filter" => {
                if links(text).any(|id| !self.ids.contains(id)) {
                    // usvg would hide the element.
                    return Value::Unset;
                }
                let value = filter(text);
                if value.is_none() {
                    let text = shortened(text);
                    self.problem(format!("uses the filter \"{text}\", which has no effect"));
                }
                is(value)
            }
            "clip-path" | "mask" | "mask-image" => {
                let text = text.trim();
                let is_link = text.to_ascii_lowercase().starts_with("url(");
                if !is_link && !matches!(text, "none" | "inherit" | "") && !is_wide(text) {
                    let text = shortened(text);
                    self.problem(format!("uses \"{name}: {text}\", which has no effect"));
                    return Value::Unset;
                }
                Value::Is(text.into())
            }
            "vector-effect" => {
                if text.trim() == "non-scaling-stroke" {
                    self.problem(
                        "uses vector-effect, which has no effect; some lines may be too wide or too thin"
                            .into(),
                    );
                }
                Value::Is(text.into())
            }
            "d" | "points" if has_huge_number(text) => {
                self.problem("contains a shape that is too large, which isn't drawn".into());
                Value::Invalid
            }
            "d" | "points" | "href" => Value::Is(text.into()),
            // The only unit of these that usvg doesn't know and that anyone writes.
            _ if is_number(name) && text.trim_end().ends_with("rem") => {
                is(length(text, None).map(|length| length.to_string().into()))
            }
            _ if is_wide(text) => Value::Unset,
            _ if text.contains("calc(") && is_number(name) => {
                let text = shortened(text);
                self.problem(format!("uses \"{name}: {text}\", which has no effect"));
                Value::Invalid
            }
            _ => Value::Is(text.into()),
        }
    }

    /// The text with a value in the place of each `var(…)`: the variable's, or else the one
    /// after the comma. `None` if there is neither.
    fn replaced(&mut self, node: Node<'_, '_>, text: &str, depth: u32) -> Option<String> {
        if self.growth == 0 || depth > MAX_VARIABLES {
            return None;
        }
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("var(") {
            out += &rest[..start];
            let inside = &rest[start + 4..];
            // As in browsers, a parenthesis that is missing is at the end of the value.
            let end = find(inside, b")").unwrap_or(inside.len());
            let (name, fallback) = match find(&inside[..end], b",") {
                Some(comma) => (&inside[..comma], Some(&inside[comma + 1..end])),
                None => (&inside[..end], None),
            };
            let name = name.trim();
            self.used_variables.insert(name.to_string());
            let found = node.ancestors().find_map(|owner| {
                let value = self.variables.get(&owner.id())?.get(name)?;
                Some((owner, value.clone()))
            });
            let value = found.and_then(|(owner, value)| self.replaced(owner, &value, depth + 1));
            let value = match value {
                Some(value) if !is_wide(&value) => value,
                _ => self.replaced(node, fallback?.trim(), depth + 1)?,
            };
            self.growth = self.growth.saturating_sub(value.len() + 1);
            out += &value;
            rest = inside.get(end + 1..).unwrap_or_default();
        }
        out += rest;
        Some(out)
    }

    /// Looks for variables that a `<use>` sets. In browsers, they reach what it draws.
    fn unreached_variables(&mut self, document: &Document<'_>) {
        if self.variables.is_empty() {
            return;
        }
        let uses = document.descendants().filter(|n| n.has_tag_name("use"));
        for node in uses {
            let Some(own) = self.variables.get(&node.id()) else {
                continue;
            };
            let mut names: Vec<_> = own
                .keys()
                .filter(|n| self.used_variables.contains(*n))
                .collect();
            names.sort();
            if let Some(name) = names.first() {
                let problem =
                    format!("sets the CSS variable {name} on a <use>, which has no effect");
                self.problem(problem);
            }
        }
    }
}

/// The ids in the links of a `filter`.
fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split("url(").skip(1).filter_map(|rest| {
        let link = rest.split(')').next()?.trim();
        link.trim_matches(['"', '\'']).strip_prefix('#')
    })
}

/// `initial` and similar words, which every property can have.
fn is_wide(text: &str) -> bool {
    matches!(text.trim(), "initial" | "unset" | "revert" | "revert-layer")
}

/// What a property is without a value. If it isn't here, elements inherit it, or it doesn't
/// matter.
fn initial(name: &str) -> &'static str {
    match name {
        "stop-color" | "flood-color" => "black",
        "lighting-color" => "white",
        "opacity" | "stop-opacity" | "flood-opacity" => "1",
        "filter" | "clip-path" | "mask" | "mask-image" => "none",
        "display" => "inline",
        "mix-blend-mode" => "normal",
        "isolation" => "auto",
        "overflow" => "visible",
        _ => "inherit",
    }
}

/// Whether the value of this property consists of numbers.
fn is_number(name: &str) -> bool {
    const NAMES: [&str; 19] = [
        "x",
        "y",
        "width",
        "height",
        "r",
        "rx",
        "ry",
        "cx",
        "cy",
        "x1",
        "y1",
        "x2",
        "y2",
        "offset",
        "opacity",
        "stroke-width",
        "stroke-dasharray",
        "stroke-dashoffset",
        "font-size",
    ];
    NAMES.contains(&name) || name.ends_with("-opacity")
}

fn is_placement(name: &str) -> bool {
    matches!(
        name,
        "transform" | "transform-origin" | "transform-box" | "translate" | "rotate" | "scale"
    )
}

/// Whether this property is an attribute of the element in SVG 1.
fn is_size(element: &str, name: &str) -> bool {
    match name {
        "x" | "y" | "width" | "height" => {
            matches!(element, "rect" | "image" | "use" | "svg" | "foreignObject")
        }
        "rx" | "ry" => matches!(element, "rect" | "ellipse"),
        "cx" | "cy" => matches!(element, "circle" | "ellipse"),
        "r" => element == "circle",
        "d" => element == "path",
        _ => false,
    }
}

/// The value of such an attribute.
fn size(name: &str, value: &str) -> Option<String> {
    if name == "d" {
        let path = value.trim().strip_prefix("path(")?.strip_suffix(')')?;
        return Some(path.trim_matches([' ', '"', '\'']).to_string());
    }
    length(value, None).map(|length| length.to_string())
}

/// The size of the `viewBox` around an element, which percentages refer to.
fn view_box(node: Node<'_, '_>) -> Vec2 {
    let mut around = node.ancestors().skip(1);
    let svg = around.find(|n| n.has_tag_name("svg")).unwrap_or(node);
    if let Some(text) = svg.attribute("viewBox")
        && let Ok(view) = text.parse::<svgtypes::ViewBox>()
    {
        return Vec2::new(view.w, view.h);
    }
    let side = |name: &str| {
        let text = svg.attribute(name).unwrap_or_default();
        text.parse().ok().or_else(|| length(text, None))
    };
    Vec2::new(
        side("width").unwrap_or(300.0),
        side("height").unwrap_or(150.0),
    )
}

/// The text as it has to be in an attribute.
fn escaped(text: &str) -> Cow<'_, str> {
    if !text.contains(['&', '<', '"']) {
        return text.into();
    }
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('"', "&quot;").into()
}

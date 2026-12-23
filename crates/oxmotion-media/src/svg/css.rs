//! Reads the style sheets of SVG files. simplecss, which usvg uses as well, does the part about
//! selectors.

use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;

use simplecss::{AttributeOperator, Element, PseudoClass, Selector};
use usvg::roxmltree::Node;

/// How deep at-rules can be inside of each other.
const MAX_DEPTH: u32 = 16;

/// What the root element matches in place of `:root`, which simplecss doesn't know. No file has
/// an attribute with this name.
const ROOT: &str = "oxmotion-root";

/// `name: value`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Declaration<'a> {
    /// In lower case, unless it is a variable.
    pub(super) name: Cow<'a, str>,
    pub(super) value: Cow<'a, str>,
    pub(super) is_important: bool,
}

/// The rules of a file.
#[derive(Debug, Default)]
pub(super) struct Sheet<'a> {
    /// Those that count more come later.
    rules: Vec<(Selector<'a>, Range<usize>)>,
    declarations: Vec<Declaration<'a>>,
    /// What has no effect.
    pub(super) problems: Vec<String>,
}

impl<'a> Sheet<'a> {
    /// Reads a text that `without_comments` has returned.
    pub(super) fn read(css: &'a str) -> Self {
        let mut sheet = Sheet::default();
        sheet.add(css, 0);
        // The sort keeps the order of those that count the same.
        sheet
            .rules
            .sort_by_key(|(selector, _)| selector.specificity());
        sheet
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// What applies to an element. The last one of a name counts, unless one is important.
    pub(super) fn matching(&self, element: &Tested<'_, '_>) -> Vec<&Declaration<'a>> {
        let mut found = Vec::new();
        for (selector, declarations) in &self.rules {
            if selector.matches(element) {
                found.extend(&self.declarations[declarations.clone()]);
            }
        }
        found
    }

    fn problem(&mut self, problem: String) {
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    fn add(&mut self, mut css: &'a str, depth: u32) {
        while let Some(end) = find(css, b"{;}") {
            let prelude = css[..end].trim();
            let is_block = css.as_bytes()[end] == b'{';
            css = &css[end + 1..];
            if !is_block {
                if prelude.to_ascii_lowercase().starts_with("@import") {
                    self.problem("imports a style sheet, which has no effect".into());
                }
                continue;
            }
            let end = block_end(css);
            let block = &css[..end];
            css = css.get(end + 1..).unwrap_or_default();
            match prelude.strip_prefix('@') {
                Some(rule) if depth < MAX_DEPTH => self.at_rule(rule, block, depth),
                Some(_) => {}
                None => self.rule(prelude, block),
            }
        }
    }

    fn at_rule(&mut self, rule: &'a str, block: &'a str, depth: u32) {
        let end = rule.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
        let (name, condition) = rule.split_at(end.unwrap_or(rule.len()));
        match name.to_ascii_lowercase().as_str() {
            "media" => match applies(condition) {
                Some(true) => self.add(block, depth + 1),
                Some(false) => {}
                None => self.problem(format!(
                    "uses \"@media {}\", whose rules have no effect",
                    shortened(condition)
                )),
            },
            // It asks for something new, and has something older for other browsers.
            "supports" if condition.to_ascii_lowercase().contains("not") => {}
            "supports" | "layer" => self.add(block, depth + 1),
            "keyframes" | "-webkit-keyframes" => self.problem(super::ANIMATED.into()),
            "container" | "scope" => {
                self.problem(format!("uses \"@{name}\", whose rules have no effect"));
            }
            _ => {}
        }
    }

    fn rule(&mut self, selectors: &'a str, block: &'a str) {
        let start = self.declarations.len();
        let mut is_nested = false;
        read_declarations(block, &mut self.declarations, |inner| {
            is_nested |= !is_for_others(inner);
        });
        if is_nested {
            self.problem("has CSS rules inside of others, which have no effect".into());
        }
        let declarations = start..self.declarations.len();
        let mut rest = selectors;
        loop {
            let end = find(rest, b",").unwrap_or(rest.len());
            let text = rest[..end].trim();
            // simplecss panics if there is nothing before one of these.
            let selector = Selector::parse(text).filter(|_| !text.starts_with(['>', '+', '~']));
            match selector {
                Some(selector) => self.rules.push((selector, declarations.clone())),
                None if is_for_others(text) => {}
                None => self.problem(format!(
                    "uses the CSS selector \"{}\", which has no effect",
                    shortened(&text.replace(&format!("[{ROOT}]"), ":root"))
                )),
            }
            match rest.get(end + 1..) {
                Some(more) => rest = more,
                None => break,
            }
        }
    }
}

/// Whether a selector is about something that a picture doesn't have, such as a mouse.
fn is_for_others(selector: &str) -> bool {
    const OTHERS: [&str; 8] = [
        ":hover", ":focus", ":active", ":target", ":visited", "::", ":before", ":after",
    ];
    selector.is_empty() || OTHERS.iter().any(|other| selector.contains(other))
}

/// Whether the rules of a media query apply to a picture in a video, if that is known.
fn applies(query: &str) -> Option<bool> {
    let query = query.to_ascii_lowercase();
    let mut result = Some(false);
    for one in query.split(',') {
        let mut all = Some(true);
        for part in one.split(" and ") {
            let part: String = part.split_whitespace().collect();
            match part.trim_start_matches("only") {
                "" | "all" | "screen" | "(prefers-color-scheme:light)" => {}
                "print"
                | "speech"
                | "(prefers-color-scheme:dark)"
                | "(prefers-reduced-motion)"
                | "(prefers-reduced-motion:reduce)" => all = Some(false),
                _ if all == Some(false) => {}
                _ => all = None,
            }
        }
        match all {
            Some(true) => return Some(true),
            Some(false) => {}
            None => result = None,
        }
    }
    result
}

/// The declarations in a `style` attribute.
pub(super) fn declarations(text: &str) -> Vec<Declaration<'_>> {
    let mut found = Vec::new();
    match without_comments(text) {
        Cow::Borrowed(text) => read_declarations(text, &mut found, |_| {}),
        Cow::Owned(text) => {
            let mut inside = Vec::new();
            read_declarations(&text, &mut inside, |_| {});
            found.extend(inside.into_iter().map(|declaration| Declaration {
                name: declaration.name.into_owned().into(),
                value: declaration.value.into_owned().into(),
                is_important: declaration.is_important,
            }));
        }
    }
    found
}

/// Adds what is between `{` and `}`. `nested` gets the selectors of rules in it.
fn read_declarations<'a>(
    mut text: &'a str,
    out: &mut Vec<Declaration<'a>>,
    mut nested: impl FnMut(&str),
) {
    while !text.is_empty() {
        let end = find(text, b";{").unwrap_or(text.len());
        let declaration = &text[..end];
        let is_block = text[end..].starts_with('{');
        text = text.get(end + 1..).unwrap_or_default();
        if is_block {
            nested(declaration.trim());
            text = text.get(block_end(text) + 1..).unwrap_or_default();
            continue;
        }
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        let is_letter = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || !name.chars().all(is_letter) {
            continue;
        }
        let (value, is_important) = match value.rsplit_once('!') {
            Some((value, word)) if word.trim().eq_ignore_ascii_case("important") => {
                (value.trim_end(), true)
            }
            _ => (value, false),
        };
        let is_usual = name.starts_with("--") || !name.contains(|c: char| c.is_ascii_uppercase());
        if !value.is_empty() || name.starts_with("--") {
            out.push(Declaration {
                name: if is_usual {
                    name.into()
                } else {
                    name.to_ascii_lowercase().into()
                },
                value: value.into(),
                is_important,
            });
        }
    }
}

/// Where the first of these characters is, except in strings and parentheses.
pub(super) fn find(text: &str, ends: &[u8]) -> Option<usize> {
    let mut depth = 0u32;
    let mut quote = None;
    let mut bytes = text.bytes().enumerate();
    while let Some((index, byte)) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            _ if quote.is_some() => {
                if quote == Some(byte) {
                    quote = None;
                }
            }
            _ if depth == 0 && ends.contains(&byte) => return Some(index),
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// Where the `}` is for a `{` before `text`, or its end.
fn block_end(text: &str) -> usize {
    let mut depth = 0u32;
    let mut start = 0;
    // As in browsers, a parenthesis that is still open hides what comes after it.
    while let Some(end) = find(&text[start..], b"{}") {
        let end = start + end;
        match (text.as_bytes()[end], depth) {
            (b'{', _) => depth += 1,
            (_, 0) => return end,
            _ => depth -= 1,
        }
        start = end + 1;
    }
    text.len()
}

/// The text without comments, and with something in the place of `:root` that simplecss knows.
pub(super) fn without_comments(text: &str) -> Cow<'_, str> {
    let has_comments = text.contains("/*") || text.contains("<!--");
    if !has_comments && !text.contains(":root") {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Text such as `url(https://…/*.png)` isn't worth the effort.
    while let Some(start) = rest.find("/*") {
        out += &rest[..start];
        out.push(' ');
        let inside = &rest[start + 2..];
        rest = inside.split_once("*/").map_or("", |(_, after)| after);
    }
    out += rest;
    let out = out.replace("<!--", " ").replace("-->", " ");
    out.replace(":root", &format!("[{ROOT}]")).into()
}

/// Of a long text, its start.
pub(super) fn shortened(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(40) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// An element that selectors are tested with.
pub(super) struct Tested<'a, 'input> {
    pub(super) node: Node<'a, 'input>,
    /// How many steps are left for the whole file. Selectors such as `g g g g g` could
    /// otherwise take hours in deep groups.
    pub(super) steps: &'a Cell<usize>,
}

impl Tested<'_, '_> {
    /// `false` if there are none left.
    fn step(&self) -> bool {
        let left = self.steps.get().saturating_sub(1);
        self.steps.set(left);
        left > 0
    }

    fn other(&self, node: Option<Self>) -> Option<Self> {
        node.filter(|_| self.step())
    }
}

impl Element for Tested<'_, '_> {
    fn parent_element(&self) -> Option<Self> {
        let steps = self.steps;
        let parent = self.node.parent_element();
        self.other(parent.map(|node| Tested { node, steps }))
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        let steps = self.steps;
        let before = self.node.prev_sibling_element();
        self.other(before.map(|node| Tested { node, steps }))
    }

    fn has_local_name(&self, name: &str) -> bool {
        self.step() && self.node.tag_name().name() == name
    }

    fn attribute_matches(&self, name: &str, operator: AttributeOperator<'_>) -> bool {
        if !self.step() {
            return false;
        }
        if name == ROOT {
            return self.node.parent_element().is_none();
        }
        let Some(value) = self.node.attribute(name) else {
            return false;
        };
        match operator {
            AttributeOperator::Contains(word) => value.split_whitespace().any(|w| w == word),
            other => other.matches(value),
        }
    }

    fn pseudo_class_matches(&self, class: PseudoClass<'_>) -> bool {
        class == PseudoClass::FirstChild && self.node.prev_sibling_element().is_none()
    }
}

#[cfg(test)]
mod tests {
    use usvg::roxmltree::Document;

    use super::*;

    /// The values that `x` has in these rules for the last element of a document.
    fn values(css: &str, xml: &str) -> Vec<String> {
        let css = without_comments(css);
        let sheet = Sheet::read(&css);
        let document = Document::parse(xml).unwrap();
        let node = document.descendants().rfind(Node::is_element);
        let steps = Cell::new(1000);
        let element = Tested {
            node: node.unwrap(),
            steps: &steps,
        };
        let found = sheet.matching(&element);
        found.iter().map(|d| d.value.to_string()).collect()
    }

    fn problems(css: &str) -> Vec<String> {
        Sheet::read(&without_comments(css)).problems
    }

    #[test]
    fn rules_that_count_more_come_later() {
        let css = "#c { x: id } .b { x: class } p { x: type } * { x: all } .b { x: class2 } q { x: other }";
        let expected = ["all", "type", "class", "class2", "id"];
        assert_eq!(values(css, "<a><p id='c' class='a  b'/></a>"), expected);
        assert_eq!(
            values(":root { x: 1 } a:root > p { x: 2 } a { x: 3 }", "<a/>"),
            ["3", "1"]
        );
    }

    #[test]
    fn at_rules_are_followed_if_they_apply() {
        let css = "@charset 'a'; @media screen { p { x: 1 } @supports (x: 2) { p { x: 2 } } }
            @media print { p { x: 3 } } @media (prefers-color-scheme: dark) { p { x: 4 } }
            @font-face { x: 5 } @supports not (x: 6) { p { x: 6 } } p { x: 7 }";
        assert_eq!(values(css, "<p/>"), ["1", "2", "7"]);
        assert_eq!(problems(css), [""; 0]);
        assert_eq!(
            problems("@media (min-width: 9px) { p { x: 1 } } @import 'a.css';"),
            [
                "uses \"@media (min-width: 9px)\", whose rules have no effect",
                "imports a style sheet, which has no effect"
            ]
        );
    }

    #[test]
    fn what_simplecss_cannot_read_is_a_problem() {
        assert_eq!(
            problems("p:not(.a), :root ~ p, q { x: 1; .c { x: 2 } } p:hover, p::before { x: 3 }"),
            [
                "has CSS rules inside of others, which have no effect",
                "uses the CSS selector \"p:not(.a)\", which has no effect",
                "uses the CSS selector \":root ~ p\", which has no effect",
            ]
        );
        assert_eq!(problems("> p { x: 1 }").len(), 1);
        assert_eq!(values("p:not(.a), p { x: 1 }", "<p/>"), ["1"]);
        assert_eq!(values("p { .c { x: 2 } x: 1 }", "<p/>"), ["1"]);
    }

    #[test]
    fn declarations_can_have_anything_in_strings_and_parentheses() {
        let found = declarations(
            "a: url(b;c) ; /* d: e; */ F:'g;\\'h' !Important;--I:;j;k: ; l:m(n;o; p: q",
        );
        let found: Vec<_> = found
            .iter()
            .map(|d| (&*d.name, &*d.value, d.is_important))
            .collect();
        assert_eq!(
            found,
            [
                ("a", "url(b;c)", false),
                ("f", "'g;\\'h'", true),
                ("--I", "", false),
                ("l", "m(n;o; p: q", false),
            ]
        );
    }

    #[test]
    fn broken_style_sheets_end_somewhere() {
        for css in [
            "p {",
            "p { x: 1",
            "} p { x: 1 }",
            "{{{",
            "@media",
            "p { x: 1 }}",
            "\\",
        ] {
            values(css, "<p/>");
        }
        assert_eq!(values("} p { x: 1", "<p/>"), ["1"]);
    }

    #[test]
    fn selectors_cannot_take_forever() {
        let css = format!("{} b {{ x: 1 }}", "a ".repeat(20));
        let xml = format!("{}<p/>{}", "<a>".repeat(500), "</a>".repeat(500));
        assert_eq!(values(&css, &xml), [""; 0]);
        let css = format!("b {} p {{ x: 1 }}", "a ".repeat(20));
        assert_eq!(values(&css, &xml), [""; 0]);
    }
}

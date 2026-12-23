//! `measureText()` and `fitText()`: what a project asks about text while the JS of a frame runs.

use std::collections::BTreeMap;

use oxmotion_core::{ElementKind, ElementTree, Node, StyleValue, Warning};
use taffy::prelude::{auto, zero};
use taffy::style::{
    ExpandedDimension, ExpandedLengthPercentage, ExpandedLengthPercentageAuto, LengthPercentageAuto,
};

use crate::cache::StringCache;
use crate::layout::text_size;
use crate::{SceneBuilder, SceneError};

/// Font sizes are found in steps of this many pixels.
const STEP: f64 = 1.0 / 64.0;

/// The largest font size that `fit_text` finds, in steps. A text without any width would fit
/// at any size.
const MAX_STEPS: u32 = 100_000 * 64;

/// The first font size that `fit_text` tries, in steps.
const FIRST_STEPS: u32 = 100 * 64;

/// After how many tries `fit_text` halves what is left instead of estimating.
const MAX_ESTIMATES: u32 = 12;

/// The answers to earlier questions, with the warnings that belong to them. Most texts are the
/// same in every frame.
#[derive(Default)]
pub(crate) struct Answers {
    sizes: StringCache<((f64, f64), Vec<Warning>)>,
    fits: StringCache<(f64, Vec<Warning>)>,
}

impl SceneBuilder {
    /// The width and height of a `<Text>` with this style, if nothing around it limits it.
    /// Its margin doesn't count, and percentages have no effect: there is nothing that they
    /// could be a part of.
    pub fn measure_text(
        &mut self,
        text: &str,
        style: &BTreeMap<String, StyleValue>,
        warnings: &mut Vec<Warning>,
    ) -> Result<(f64, f64), SceneError> {
        let question = format!("{style:?} {text}");
        if let Some((size, known)) = self.answers.sizes.find(&question) {
            warnings.extend(known);
            return Ok(size);
        }
        let mut found = Vec::new();
        let size = self.size(&tree(text, style), Limits::Own, &mut found);
        warnings.extend(found.iter().cloned());
        let size = size?;
        self.answers.sizes.insert(&question, (size, found));
        Ok(size)
    }

    /// The largest font size with which a `<Text>` with this style is at most `width` wide
    /// without wrapping, or 0 if there is none. The font size, width and height in its style
    /// don't matter, but its padding, border and letter spacing do.
    pub fn fit_text(
        &mut self,
        text: &str,
        style: &BTreeMap<String, StyleValue>,
        width: f64,
        warnings: &mut Vec<Warning>,
    ) -> Result<f64, SceneError> {
        // The width that the layout will use.
        let width = f64::from(width as f32);
        let question = format!("{width:?} {style:?} {text}");
        if let Some((size, known)) = self.answers.fits.find(&question) {
            warnings.extend(known);
            return Ok(size);
        }
        let mut found = Vec::new();
        let size = self.largest_size(tree(text, style), width, &mut found);
        warnings.extend(found.iter().cloned());
        let size = size?;
        self.answers.fits.insert(&question, (size, found));
        Ok(size)
    }

    fn largest_size(
        &mut self,
        mut tree: ElementTree,
        width: f64,
        warnings: &mut Vec<Warning>,
    ) -> Result<f64, SceneError> {
        let mut width_at = |steps: u32, warnings: &mut Vec<Warning>| {
            let size = StyleValue::Number(f64::from(steps) * STEP);
            tree.nodes[0].style.insert("fontSize".into(), size);
            self.size(&tree, Limits::None, warnings).map(|size| size.0)
        };
        // Paddings, borders and letter spacing are there at any font size.
        let fixed = width_at(0, warnings)?;
        if fixed > width {
            return Ok(0.0);
        }
        // The first fits, and the second doesn't.
        let (mut fits, mut too_large) = (0, MAX_STEPS + 1);
        let mut next = FIRST_STEPS;
        let mut tries = 0;
        while too_large - fits > 1 {
            // Every try has the same warnings.
            let found = width_at(next, &mut Vec::new())?;
            if found <= width {
                fits = next;
            } else {
                too_large = next;
            }
            // The width grows almost evenly with the font size. It would grow evenly if fonts
            // didn't have other shapes for large sizes.
            tries += 1;
            next = if tries > MAX_ESTIMATES {
                fits + (too_large - fits) / 2
            } else {
                let estimate = f64::from(next) * (width - fixed) / (found - fixed);
                // This is 0 if it isn't a number.
                estimate as u32
            };
            next = next.clamp(fits + 1, (too_large - 1).max(fits + 1));
        }
        Ok(f64::from(fits) * STEP)
    }

    /// The size of the `<Text>` that `tree` consists of.
    fn size(
        &mut self,
        tree: &ElementTree,
        limits: Limits,
        warnings: &mut Vec<Warning>,
    ) -> Result<(f64, f64), SceneError> {
        let mut styles = self.styles.resolve_tree(tree, warnings);
        let mut paragraphs = self.text.paragraphs(tree, &styles)?;
        let Some(Some(paragraph)) = paragraphs.first_mut() else {
            return Ok((0.0, 0.0));
        };
        let style = &mut styles[0].layout;
        if limits == Limits::None {
            style.size = auto();
            style.min_size = auto();
            style.max_size = auto();
            style.aspect_ratio = None;
        }
        // Nothing that the percentages are a part of is there.
        style.size = style.size.map(|side| match side.expand() {
            ExpandedDimension::Percent(_) => auto(),
            _ => side,
        });
        style.min_size = style.min_size.map(without_percentage);
        style.max_size = style.max_size.map(without_percentage);
        style.padding = style.padding.map(|side| match side.expand() {
            ExpandedLengthPercentage::Percent(_) => zero(),
            _ => side,
        });
        let size = text_size(style, paragraph);
        Ok((size.width.into(), size.height.into()))
    }
}

fn without_percentage(side: LengthPercentageAuto) -> LengthPercentageAuto {
    match side.expand() {
        ExpandedLengthPercentageAuto::Percent(_) => auto(),
        _ => side,
    }
}

/// What limits the size of a text.
#[derive(Clone, Copy, PartialEq)]
enum Limits {
    /// The sizes in its style.
    Own,
    None,
}

fn tree(text: &str, style: &BTreeMap<String, StyleValue>) -> ElementTree {
    let node = |kind, parent| Node {
        kind,
        parent,
        style: BTreeMap::new(),
        props: BTreeMap::new(),
        text: None,
        source: None,
    };
    let mut nodes = vec![Node {
        style: style.clone(),
        ..node(ElementKind::Text, None)
    }];
    if !text.is_empty() {
        nodes.push(Node {
            text: Some(text.to_string()),
            ..node(ElementKind::Run, Some(0))
        });
    }
    ElementTree { nodes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::test_fonts;

    fn builder() -> SceneBuilder {
        SceneBuilder::new(test_fonts())
    }

    /// A style from JSON, in the test font unless it names another.
    fn style(json: &str) -> BTreeMap<String, StyleValue> {
        let mut style: BTreeMap<String, StyleValue> = serde_json::from_str(json).unwrap();
        let font = || StyleValue::Text("Test".into());
        style.entry("fontFamily".into()).or_insert_with(font);
        style
    }

    fn measure(text: &str, json: &str) -> (f64, f64) {
        let mut warnings = Vec::new();
        let size = builder().measure_text(text, &style(json), &mut warnings);
        assert_eq!(warnings, []);
        size.unwrap()
    }

    fn fit(text: &str, json: &str, width: f64) -> f64 {
        let mut warnings = Vec::new();
        let size = builder().fit_text(text, &style(json), width, &mut warnings);
        assert_eq!(warnings, []);
        size.unwrap()
    }

    /// The box and the number of lines that a `<Text>` really gets, in a frame of 2000×1000.
    fn laid_out(text: &str, style: BTreeMap<String, StyleValue>) -> (f64, f64, usize) {
        let mut tree = tree(text, &style);
        let align = StyleValue::Text("flex-start".into());
        let background = StyleValue::Text("red".into());
        let style = &mut tree.nodes[0].style;
        style.insert("alignSelf".into(), align);
        style.insert("background".into(), background);
        let mut warnings = Vec::new();
        let list = builder().build(&tree, 2000, 1000, &mut warnings).unwrap();
        assert_eq!(warnings, []);
        let mut size = None;
        let mut lines = std::collections::BTreeSet::new();
        for item in &list.items {
            match item {
                oxmotion_core::DisplayItem::Fill {
                    shape: oxmotion_core::Shape::Rounded(shape),
                    ..
                } => size = Some((shape.rect.width, shape.rect.height)),
                oxmotion_core::DisplayItem::Glyphs { run, .. } => {
                    lines.extend(run.glyphs.iter().map(|glyph| glyph.y.to_bits()));
                }
                _ => {}
            }
        }
        let (width, height) = size.unwrap();
        (width, height, lines.len())
    }

    #[test]
    fn a_text_is_as_large_as_layout_makes_it() {
        for (text, json) in [
            ("Hello", r#"{"fontSize":40}"#),
            (
                "Hello",
                r#"{"fontSize":40,"padding":"10px 20px","border":"3px solid red"}"#,
            ),
            (
                "Hello world, how are you?",
                r#"{"fontSize":40,"maxWidth":200}"#,
            ),
            (
                "Hello world, how are you?",
                r#"{"fontSize":40,"width":300,"lineHeight":2}"#,
            ),
            ("Hello", r#"{"width":300,"height":50}"#),
            (
                "one\ntwo",
                r#"{"fontSize":30,"whiteSpace":"pre","letterSpacing":5}"#,
            ),
            ("Hello", r#"{"fontSize":40,"fontWeight":700,"minWidth":10}"#),
        ] {
            let (width, height) = measure(text, json);
            let (real_width, real_height, _) = laid_out(text, style(json));
            // The real edges are whole pixels.
            assert!(
                (width - real_width).abs() <= 1.0,
                "{json}: {width} {real_width}"
            );
            assert!(
                (height - real_height).abs() <= 1.0,
                "{json}: {height} {real_height}"
            );
        }
    }

    #[test]
    fn where_a_text_is_does_not_change_its_size() {
        let plain = measure("Hello", r#"{"fontSize":40}"#);
        assert!(plain.0 > 50.0);
        for json in [
            r#"{"fontSize":40,"position":"absolute","left":10,"right":10}"#,
            r#"{"fontSize":40,"margin":50}"#,
            r#"{"fontSize":40,"flex":1}"#,
            r#"{"fontSize":40,"width":"50%","minWidth":"200%","maxWidth":"1%"}"#,
            r#"{"fontSize":40,"padding":"10%"}"#,
        ] {
            assert_eq!(measure("Hello", json), plain, "{json}");
        }
    }

    #[test]
    fn an_empty_text_has_only_its_padding() {
        assert_eq!(measure("", r#"{"fontSize":40}"#), (0.0, 0.0));
        assert_eq!(measure("", r#"{"fontSize":40,"padding":5}"#), (10.0, 10.0));
        assert_eq!(measure(" ", r#"{"fontSize":40}"#), (0.0, 0.0));
    }

    #[test]
    fn a_fitted_text_fills_the_width_in_one_line() {
        for (text, json, width) in [
            ("Hello", "{}", 600.0),
            ("Hello world, how are you?", "{}", 600.0),
            (
                "Hello world, how are you?",
                r#"{"fontWeight":700,"letterSpacing":3}"#,
                333.3,
            ),
            (
                "Hello world",
                r#"{"padding":"0 40px","border":"1px solid red"}"#,
                500.0,
            ),
            // The built-in font has other shapes for large text.
            ("Hello world", r#"{"fontFamily":"Inter"}"#, 100.0),
            ("Hello world", r#"{"fontFamily":"Inter"}"#, 1900.0),
            ("i", "{}", 1.0),
            ("a longer line\nand", r#"{"whiteSpace":"pre"}"#, 700.0),
        ] {
            let size = fit(text, json, width);
            let sized = |size: f64| {
                let mut style = style(json);
                style.insert("fontSize".into(), StyleValue::Number(size));
                style
            };
            let measured = |size| {
                let size = builder().measure_text(text, &sized(size), &mut Vec::new());
                size.unwrap().0
            };
            assert!(measured(size) <= width, "{text} {json}: {size}");
            assert!(measured(size + STEP) > width, "{text} {json}: {size}");
            // It really stays on one line in a box of that width.
            let mut style = sized(size);
            style.insert("width".into(), StyleValue::Number(width));
            let (_, _, lines) = laid_out(text, style);
            assert_eq!(lines, text.lines().count(), "{text} {json}: {size}");
        }
    }

    #[test]
    fn sizes_in_the_style_do_not_limit_a_fitted_text() {
        let size = fit("Hello", "{}", 600.0);
        for json in [
            r#"{"fontSize":3}"#,
            r#"{"width":600}"#,
            r#"{"minWidth":900}"#,
            r#"{"maxWidth":10,"height":10}"#,
        ] {
            assert_eq!(fit("Hello", json, 600.0), size, "{json}");
        }
    }

    #[test]
    fn a_fitted_text_has_a_size_also_when_nothing_or_everything_fits() {
        assert_eq!(fit("Hello", "{}", 0.0), 0.0);
        assert_eq!(fit("Hello", r#"{"padding":50}"#, 80.0), 0.0);
        assert_eq!(fit("Hello", r#"{"letterSpacing":50}"#, 80.0), 0.0);
        assert_eq!(fit("", "{}", 80.0), 100_000.0);
        assert_eq!(fit("i", "{}", 1e9), 100_000.0);
    }

    #[test]
    fn answers_and_their_warnings_are_remembered() {
        let mut scenes = builder();
        let style = style(r#"{"colour":"red"}"#);
        let mut ask = || {
            let mut warnings = Vec::new();
            let size = scenes.measure_text("Hello", &style, &mut warnings).unwrap();
            let fitted = scenes.fit_text("Hello", &style, 90.0, &mut warnings);
            (size, fitted.unwrap(), warnings)
        };
        let first = ask();
        let expected = "<Text> style.colour isn't supported, so it has no effect";
        let messages: Vec<&str> = first.2.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(messages, [expected; 2]);
        assert_eq!(ask(), first);
    }
}

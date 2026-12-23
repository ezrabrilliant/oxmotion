//! The TypeScript types of the `style` prop, for editors.

use std::fmt::Write;

use oxmotion_core::{ElementKind, StyleValue};

use super::properties::{PROPERTIES, Property};
use super::{Caches, Style, TextStyle, misplaced};

/// The declaration file with the style of each element. What a property takes is found out by
/// trying values on it, so the types can't differ from what oxmotion reads.
pub fn style_declarations() -> String {
    let mut out = String::new();
    for (name, elements, kind) in [
        ("BoxStyle", "`<Fill>` and `<Box>`", ElementKind::Box),
        ("TextStyle", "`<Text>`", ElementKind::Text),
        ("SpanStyle", "`<Span>`", ElementKind::Span),
        (
            "PictureStyle",
            "`<Img>`, `<Video>` and `<Path>`",
            ElementKind::Path,
        ),
        ("SvgStyle", "`<Svg>`", ElementKind::Svg),
    ] {
        let _ = writeln!(
            out,
            "/** The style of {elements}: CSS values. A number is in pixels where CSS takes a length. */"
        );
        let _ = writeln!(out, "export type {name} = {{");
        for property in PROPERTIES {
            if misplaced(property.applies_to, kind).is_none() {
                let _ = writeln!(out, "\t{}?: {};", property.name, value_type(property));
            }
        }
        out.push_str("};\n");
    }
    out
}

/// The values that a property takes, as a TypeScript type.
fn value_type(property: &Property) -> String {
    let attempt = |value| {
        let mut style = Style::initial(ElementKind::Box, TextStyle::default());
        (property.set)(&mut style, &value, &mut Caches::default())
    };
    // No property takes a question mark, so one that only takes certain words lists them.
    if let Err(error) = attempt(StyleValue::Text("?".into()))
        && !error.keywords().is_empty()
    {
        let words: Vec<String> = error.keywords().iter().map(|w| format!("{w:?}")).collect();
        return words.join(" | ");
    }
    if attempt(StyleValue::Number(1.0)).is_ok() {
        "number | string".to_string()
    } else {
        "string".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_element_has_the_properties_that_it_can_use() {
        let text = style_declarations();
        let types: Vec<&str> = text.split("export type ").skip(1).collect();
        let [container, paragraph, span, picture, drawing] = types[..] else {
            panic!("{text}");
        };
        for (style, expected) in [
            (
                container,
                "BoxStyle = {\n\tdisplay?: \"flex\" | \"none\";\n",
            ),
            (container, "\twidth?: number | string;\n"),
            (container, "\tbackground?: string;\n"),
            (paragraph, "TextStyle = {\n"),
            (paragraph, "\tcolor?: string;\n"),
            (paragraph, "\ttextAlign?: "),
            (paragraph, "\tfontFamily?: string;\n"),
            (span, "SpanStyle = {\n"),
            (span, "\tfontSize?: number | string;\n"),
            (picture, "PictureStyle = {\n"),
            (picture, "\twidth?: number | string;\n"),
            (picture, "\tobjectPosition?: number | string;\n"),
            (drawing, "SvgStyle = {\n"),
            (drawing, "\tobjectPosition?: number | string;\n"),
            (drawing, "\tcolor?: string;\n"),
        ] {
            assert!(
                style.contains(expected),
                "{expected:?} is missing in {style}"
            );
        }
        for (style, other) in [
            (paragraph, "\talignItems?"),
            (span, "\twidth?"),
            (picture, "\talignItems?"),
            (picture, "\tcolor?"),
            (drawing, "\tfontSize?"),
            (container, "\tobjectFit?"),
        ] {
            assert!(!style.contains(other), "{other:?} is in {style}");
        }
    }
}

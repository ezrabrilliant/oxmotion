//! Turns values that browsers know into those that usvg can read.

use std::borrow::Cow;

use oxmotion_core::Color;
use oxmotion_core::kurbo::{Affine, Vec2};

use super::css::find;
use super::reader::MAX_NUMBER;

/// A colour, or what else can be a `fill`.
pub(super) fn paint(value: &str) -> Option<Cow<'_, str>> {
    let text = value.trim();
    let lower = text.to_ascii_lowercase();
    // For svgtypes, this is black if it is spelled in another way.
    if lower == "currentcolor" && text != "currentColor" {
        return Some("currentColor".into());
    }
    if svgtypes::Paint::from_str(text).is_ok() {
        return Some(value.into());
    }
    match lower.as_str() {
        "none" | "inherit" | "context-fill" | "context-stroke" => return Some(lower.into()),
        _ => {}
    }
    if lower.starts_with("url(") {
        let end = find(&text[4..], b")")? + 4;
        let fallback = text[end + 1..].trim();
        let link = text[4..end].trim().trim_matches(['"', '\'']);
        let fallback = match fallback {
            "" => Cow::Borrowed(""),
            other => paint(other)?,
        };
        return Some(
            format!("url({link}) {fallback}")
                .trim_end()
                .to_string()
                .into(),
        );
    }
    if let Some(inside) = lower.strip_prefix("light-dark(") {
        let light = &inside[..find(inside, b",")?];
        return Some(paint(light)?.into_owned().into());
    }
    Some(Color::parse(text)?.to_string().into())
}

/// A `filter`, or `None` if it isn't one.
pub(super) fn filter(value: &str) -> Option<Cow<'_, str>> {
    if !value.to_ascii_lowercase().contains("drop-shadow(") {
        return Some(value.into());
    }
    let mut out = Vec::new();
    for (name, arguments) in functions(value)? {
        if name.eq_ignore_ascii_case("drop-shadow") {
            let mut color = None;
            let mut lengths = Vec::new();
            for word in words(arguments) {
                if word.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) {
                    lengths.push(format!("{}px", length(word, None)?));
                } else {
                    // usvg only knows short forms here.
                    let plain = Color::parse(word).map(|color| color.to_string().into());
                    color = Some(plain.or_else(|| paint(word))?);
                }
            }
            if !(2..=3).contains(&lengths.len()) {
                return None;
            }
            let color = color.unwrap_or("currentColor".into());
            out.push(format!("drop-shadow({color} {})", lengths.join(" ")));
        } else {
            out.push(format!("{name}({arguments})"));
        }
    }
    Some(out.join(" ").into())
}

/// The names of the functions in a text such as `a(1) b(2 3)`, and what is in them.
fn functions(mut text: &str) -> Option<Vec<(&str, &str)>> {
    let mut found = Vec::new();
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return Some(found);
        }
        let start = text.find('(')?;
        let inside = &text[start + 1..];
        let end = find(inside, b")")?;
        found.push((text[..start].trim(), &inside[..end]));
        text = &inside[end + 1..];
    }
}

/// What is separated by spaces, except in parentheses.
fn words(mut text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return found;
        }
        let end = find(text, b" \t\r\n").unwrap_or(text.len());
        found.push(&text[..end]);
        text = &text[end..];
    }
}

/// A number and its unit.
fn number(text: &str) -> Option<(f64, String)> {
    let text = text.trim();
    let end = text.find(|c: char| c == '%' || (c.is_ascii_alphabetic() && !"eE".contains(c)));
    // The `e` of `2em` belongs to the unit, and that of `2e3` to the number.
    let end = end.unwrap_or(text.len());
    let split = |end: usize| Some((text[..end].parse::<f64>().ok()?, &text[end..]));
    let (value, unit) = split(end).or_else(|| split(text[..end].rfind(['e', 'E'])?))?;
    value
        .is_finite()
        .then(|| (value, unit.to_ascii_lowercase()))
}

/// A length in pixels. Percentages are those of `whole`.
pub(super) fn length(text: &str, whole: Option<f64>) -> Option<f64> {
    let (value, unit) = number(text)?;
    let factor = match unit.as_str() {
        "px" => 1.0,
        "em" | "rem" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "%" => whole? / 100.0,
        "" if value == 0.0 => 1.0,
        _ => return None,
    };
    Some(value * factor)
}

/// An angle in radians.
fn angle(text: &str) -> Option<f64> {
    let (value, unit) = number(text)?;
    match unit.as_str() {
        "deg" => Some(value.to_radians()),
        "grad" => Some((value * 0.9).to_radians()),
        "rad" => Some(value),
        "turn" => Some(value * std::f64::consts::TAU),
        "" if value == 0.0 => Some(0.0),
        _ => None,
    }
}

/// A factor such as `1.5` or `150%`.
fn factor(text: &str) -> Option<f64> {
    match number(text)? {
        (value, unit) if unit.is_empty() => Some(value),
        (value, unit) if unit == "%" => Some(value / 100.0),
        _ => None,
    }
}

/// The CSS properties that move or distort an element, as far as it has them.
#[derive(Debug, Default)]
pub(super) struct Placement<'a> {
    pub(super) translate: Option<&'a str>,
    pub(super) rotate: Option<&'a str>,
    pub(super) scale: Option<&'a str>,
    /// In the notation of CSS.
    pub(super) transform: Option<&'a str>,
    /// In the notation of SVG, which counts unless there is one in CSS.
    pub(super) attribute: Option<&'a str>,
    pub(super) origin: Option<&'a str>,
    /// The `transform-origin` that isn't in CSS. Its numbers don't need units.
    pub(super) attribute_origin: Option<&'a str>,
}

impl Placement<'_> {
    /// All of them together. Percentages are those of `size`.
    pub(super) fn matrix(&self, size: Vec2) -> Option<Affine> {
        let set = |value: Option<&'_ str>| -> Option<String> {
            value
                .filter(|v| !v.eq_ignore_ascii_case("none"))
                .map(str::to_ascii_lowercase)
        };
        let mut all = Affine::IDENTITY;
        if let Some(value) = set(self.translate) {
            let words = words(&value);
            let y = words
                .get(1)
                .map_or(Some(0.0), |y| length(y, Some(size.y)))?;
            all *= Affine::translate((length(words.first()?, Some(size.x))?, y));
        }
        if let Some(value) = set(self.rotate) {
            all *= Affine::rotate(angle(&value)?);
        }
        if let Some(value) = set(self.scale) {
            let words = words(&value);
            let x = factor(words.first()?)?;
            let y = words.get(1).map_or(Some(x), |y| factor(y))?;
            all *= Affine::scale_non_uniform(x, y);
        }
        if let Some(value) = set(self.transform) {
            all *= transform(&value, size)?;
        } else if self.transform.is_none()
            && let Some(value) = self.attribute
        {
            let t: svgtypes::Transform = value.parse().ok()?;
            all *= Affine::new([t.a, t.b, t.c, t.d, t.e, t.f]);
        }
        if self.origin.is_some_and(|origin| origin.contains('(')) {
            return None;
        }
        // One without units isn't valid in CSS, so it doesn't count.
        let origin = self.origin.and_then(|origin| position(origin, size, false));
        let origin = origin.or_else(|| position(self.attribute_origin?, size, true));
        let origin = origin.unwrap_or_default();
        let all = Affine::translate(origin) * all * Affine::translate(-origin);
        let is_usual = |n: &f64| n.abs() <= MAX_NUMBER;
        all.as_coeffs().iter().all(is_usual).then_some(all)
    }
}

/// A `transform` of CSS in lower case. Unlike in SVG, its numbers have units.
fn transform(value: &str, size: Vec2) -> Option<Affine> {
    let mut all = Affine::IDENTITY;
    for (name, arguments) in functions(value)? {
        let arguments: Vec<&str> = arguments.split(',').collect();
        let numbers = || -> Option<Vec<f64>> { arguments.iter().map(|a| factor(a)).collect() };
        let x = |text: &str| length(text, Some(size.x));
        let y = |text: &str| length(text, Some(size.y));
        all *= match (name, &arguments[..]) {
            ("matrix", _) => Affine::new(numbers()?.try_into().ok()?),
            ("translate" | "translatex", [a]) => Affine::translate((x(a)?, 0.0)),
            ("translate", [a, b]) | ("translate3d", [a, b, _]) => Affine::translate((x(a)?, y(b)?)),
            ("translatey", [b]) => Affine::translate((0.0, y(b)?)),
            // Nothing is in front of or behind anything else here.
            ("translatez", [_]) | ("scalez", [_]) => Affine::IDENTITY,
            ("scale", [a]) => Affine::scale(factor(a)?),
            ("scale", [a, b]) | ("scale3d", [a, b, _]) => {
                Affine::scale_non_uniform(factor(a)?, factor(b)?)
            }
            ("scalex", [a]) => Affine::scale_non_uniform(factor(a)?, 1.0),
            ("scaley", [b]) => Affine::scale_non_uniform(1.0, factor(b)?),
            ("rotate" | "rotatez", [a]) => Affine::rotate(angle(a)?),
            ("skew" | "skewx", [a]) => Affine::skew(angle(a)?.tan(), 0.0),
            ("skewy", [b]) => Affine::skew(0.0, angle(b)?.tan()),
            ("skew", [a, b]) => Affine::skew(angle(a)?.tan(), angle(b)?.tan()),
            _ => return None,
        };
    }
    Some(all)
}

/// A `transform-origin`.
fn position(value: &str, size: Vec2, is_attribute: bool) -> Option<Vec2> {
    let value = value.to_ascii_lowercase();
    let words = words(&value);
    let (mut a, mut b) = match words[..] {
        [a] => (a, "center"),
        [a, b] | [a, b, _] => (a, b),
        _ => return None,
    };
    if matches!(a, "top" | "bottom") || matches!(b, "left" | "right") {
        (a, b) = (b, a);
    }
    let place = |word: &str, whole: f64| match word {
        "left" | "top" => Some(0.0),
        "center" => Some(whole / 2.0),
        "right" | "bottom" => Some(whole),
        other => {
            let number = other.parse().ok().filter(|_| is_attribute);
            number.or_else(|| length(other, Some(whole)))
        }
    };
    Some(Vec2::new(place(a, size.x)?, place(b, size.y)?))
}

/// Whether there is a number that is too large for the painter. usvg turns an arc into curves,
/// the more the larger it is, and would be busy with one of 1e39 for minutes.
pub(super) fn has_huge_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let digits = |from: usize| {
            let rest = &bytes[from..];
            from + rest.iter().take_while(|b| b.is_ascii_digit()).count()
        };
        index = digits(index);
        let is_long = index - start > 9;
        if bytes.get(index) == Some(&b'.') {
            index = digits(index + 1);
        }
        let mut is_scaled = false;
        if matches!(bytes.get(index), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(index + 1), Some(b'+' | b'-')));
            let end = digits(index + 1 + sign);
            if end > index + 1 + sign {
                is_scaled = true;
                index = end;
            }
        }
        let number = || text[start..index].parse::<f64>();
        if (is_long || is_scaled) && number().is_ok_and(|n| n > MAX_NUMBER) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paints() {
        for (value, expected) in [
            ("red", Some("red")),
            (" #abc ", Some(" #abc ")),
            ("url(#a) blue", Some("url(#a) blue")),
            ("CurrentColor", Some("currentColor")),
            ("NONE", Some("none")),
            ("RebeccaPurple", Some("#663399")),
            ("rgb(29 78 216 / 50%)", Some("#1d4ed880")),
            ("color(srgb 1 0 0)", Some("#ff0000")),
            ("oklch(0 0 0)", Some("#000000")),
            ("light-dark(Red, blue)", Some("red")),
            ("url('#a') OKLCH(0 0 0)", Some("url(#a) #000000")),
            ("color-mix(in srgb, red, blue)", None),
            ("undefined", None),
            ("", None),
        ] {
            assert_eq!(paint(value).as_deref(), expected, "{value}");
        }
    }

    #[test]
    fn shadows() {
        for (value, expected) in [
            ("url(#a)", Some("url(#a)")),
            (
                "blur(2px)  drop-shadow(1px 2px 3px rgba(0, 0, 0, .5))",
                Some("blur(2px) drop-shadow(#00000080 1px 2px 3px)"),
            ),
            (
                "drop-shadow(rgb(255 0 0) 1rem 0)",
                Some("drop-shadow(#ff0000 16px 0px)"),
            ),
            (
                "Drop-Shadow(1px 2px)",
                Some("drop-shadow(currentColor 1px 2px)"),
            ),
            ("drop-shadow(1px)", None),
            ("drop-shadow(1px 2px unknown)", None),
        ] {
            assert_eq!(filter(value).as_deref(), expected, "{value}");
        }
    }

    #[test]
    fn placements() {
        let at = |placement: Placement<'_>| {
            let matrix = placement.matrix(Vec2::new(100.0, 50.0))?;
            let point = matrix * oxmotion_core::kurbo::Point::new(10.0, 0.0);
            Some((point.x.round(), point.y.round()))
        };
        let css = |transform| {
            at(Placement {
                transform: Some(transform),
                ..Placement::default()
            })
        };
        assert_eq!(css("rotate(90deg)"), Some((0.0, 10.0)));
        assert_eq!(css("rotate(.25turn) translateX(1em)"), Some((0.0, 26.0)));
        assert_eq!(css("translate(50%, 50%) scale(2)"), Some((70.0, 25.0)));
        assert_eq!(css("matrix(1, 0, 0, 1, 5, 6)"), Some((15.0, 6.0)));
        assert_eq!(css("skewY(45deg)"), Some((10.0, 10.0)));
        assert_eq!(css("none"), Some((10.0, 0.0)));
        // Without units, browsers ignore it as well.
        assert_eq!(css("rotate(90)"), None);
        assert_eq!(css("perspective(9px)"), None);
        assert_eq!(css("translate(1e300px)"), None);
        let all = Placement {
            translate: Some("1px 2px"),
            rotate: Some("90deg"),
            scale: Some("2"),
            attribute: Some("translate(5)"),
            ..Placement::default()
        };
        assert_eq!(at(all), Some((1.0, 32.0)));
        for (origin, expected) in [
            ("center", (50.0, 25.0)),
            ("top left", (0.0, 0.0)),
            ("0% 100%", (0.0, 50.0)),
            ("right 4px", (100.0, 4.0)),
        ] {
            let turned = at(Placement {
                transform: Some("rotate(180deg)"),
                origin: Some(origin),
                ..Placement::default()
            });
            let (x, y) = expected;
            assert_eq!(turned, Some((2.0 * x - 10.0, 2.0 * y)), "{origin}");
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(length("2em", None), Some(32.0));
        assert_eq!(length("2e1px", None), Some(20.0));
        assert_eq!(length("1E1em", None), Some(160.0));
        assert_eq!(length("5", None), None);
        assert_eq!(length("5%", None), None);
        for (text, expected) in [
            ("M0 0L999999999 1", false),
            ("M0 0L1000000001 1", true),
            ("M1e-30 1.5e3,2em", false),
            ("a1.5e38,1", true),
            ("0000000000000001", false),
            ("1e999999999999", true),
        ] {
            assert_eq!(has_huge_number(text), expected, "{text}");
        }
    }
}

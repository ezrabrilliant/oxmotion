use oxmotion_core::{Color, Point, Rect};

/// Why a CSS value was rejected, e.g. `expected a length such as 12px, found "2x"
/// (character 6)`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub(crate) struct ValueError {
    message: String,
    /// Every word that was possible at that place, if nothing but one of them was.
    keywords: Vec<String>,
}

impl ValueError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        ValueError {
            message: message.into(),
            keywords: Vec::new(),
        }
    }

    pub(crate) fn keywords(&self) -> &[String] {
        &self.keywords
    }
}

/// The largest absolute value a number in a style can have. Styles are stored as `f32`,
/// and text layout panics when its sums of them overflow to infinity, so the limit is far
/// below what an `f32` holds, and far above any size in a video.
pub(crate) const MAX_NUMBER: f64 = 1e9;

/// A length in pixels, or a fraction of some size that layout decides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Length {
    Px(f32),
    /// 0.5 is `50%`.
    Percent(f32),
}

impl Length {
    pub(crate) const ZERO: Length = Length::Px(0.0);

    /// The length in pixels when 100% is `whole` pixels.
    pub(crate) fn resolve(self, whole: f64) -> f64 {
        match self {
            Length::Px(px) => f64::from(px),
            Length::Percent(fraction) => f64::from(fraction) * whole,
        }
    }
}

/// A point inside a box: `50% 50%`, `left 20px`, `top right`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Position {
    pub(crate) x: Length,
    pub(crate) y: Length,
}

impl Position {
    pub(crate) const CENTER: Position = Position {
        x: Length::Percent(0.5),
        y: Length::Percent(0.5),
    };

    pub(crate) fn in_rect(self, rect: Rect) -> Point {
        Point::new(
            rect.x + self.x.resolve(rect.width),
            rect.y + self.y.resolve(rect.height),
        )
    }
}

/// Parses the whole of `input` with `value`.
pub(crate) fn parse<'a, T>(
    input: &'a str,
    value: impl FnOnce(&mut Parser<'a>) -> Result<T, ValueError>,
) -> Result<T, ValueError> {
    let mut parser = Parser { input, at: 0 };
    let result = value(&mut parser)?;
    if !parser.is_at_end() {
        return Err(parser.expected("nothing more"));
    }
    Ok(result)
}

/// Reads one CSS value from left to right. Every method skips leading spaces.
pub(crate) struct Parser<'a> {
    input: &'a str,
    /// Byte offset of the next character.
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&mut self) -> &'a str {
        let rest = &self.input[self.at..];
        let trimmed = rest.trim_start();
        self.at += rest.len() - trimmed.len();
        trimmed
    }

    pub(crate) fn is_at_end(&mut self) -> bool {
        self.rest().is_empty()
    }

    /// An error that says what should have been at the current position.
    pub(crate) fn expected(&mut self, what: &str) -> ValueError {
        let found = match self.word() {
            "" => "the end".to_string(),
            word => format!("{word:?}"),
        };
        ValueError::new(format!(
            "expected {what}, found {found} (character {})",
            self.character()
        ))
    }

    /// What is next. One word or function name is enough to recognise the place, and 40 bytes
    /// have room for every number of JavaScript with its unit.
    fn word(&mut self) -> &'a str {
        let rest = self.rest();
        let end = rest
            .char_indices()
            .skip(1)
            .find(|(i, c)| c.is_whitespace() || matches!(c, ',' | '(' | ')') || *i >= 40)
            .map_or(rest.len(), |(i, _)| i);
        &rest[..end]
    }

    /// The number of the current character, from 1.
    fn character(&self) -> usize {
        self.input[..self.at].chars().count() + 1
    }

    /// Whether `symbol` is next.
    pub(crate) fn is_at(&mut self, symbol: char) -> bool {
        self.rest().starts_with(symbol)
    }

    /// Consumes `symbol` if it is next.
    pub(crate) fn eat(&mut self, symbol: char) -> bool {
        let found = self.is_at(symbol);
        if found {
            self.at += symbol.len_utf8();
        }
        found
    }

    pub(crate) fn expect(&mut self, symbol: char) -> Result<(), ValueError> {
        if self.eat(symbol) {
            Ok(())
        } else {
            Err(self.expected(&format!("\"{symbol}\"")))
        }
    }

    /// The next word (`center`, `flex-start`, `translateX`), without consuming it.
    fn peek_word(&mut self) -> &'a str {
        let rest = self.rest();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        let word = &rest[..end];
        if word.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
            return "";
        }
        word
    }

    /// Consumes the next word if it is `keyword`, ignoring case. A function name
    /// (`circle(`) isn't a keyword.
    pub(crate) fn eat_keyword(&mut self, keyword: &str) -> bool {
        let word = self.peek_word();
        let found = word.eq_ignore_ascii_case(keyword)
            && !self.input[self.at + word.len()..].starts_with('(');
        if found {
            self.at += word.len();
        }
        found
    }

    /// Consumes one of `keywords` and returns the value it stands for.
    pub(crate) fn keyword<T: Copy>(&mut self, keywords: &[(&str, T)]) -> Result<T, ValueError> {
        for (keyword, value) in keywords {
            if self.eat_keyword(keyword) {
                return Ok(*value);
            }
        }
        let names: Vec<&str> = keywords.iter().map(|(name, _)| *name).collect();
        Err(ValueError {
            keywords: names.iter().map(|name| (*name).to_string()).collect(),
            ..self.expected(&one_of(&names))
        })
    }

    /// Consumes a function's name and `(`. Returns the name as written; CSS ignores its
    /// case.
    pub(crate) fn function(&mut self) -> Option<&'a str> {
        let word = self.peek_word();
        let is_function = !word.is_empty() && self.input[self.at + word.len()..].starts_with('(');
        is_function.then(|| {
            self.at += word.len() + 1;
            word
        })
    }

    /// The byte length of the number at the start of `text`; 0 when there is none.
    fn number_length(text: &str) -> usize {
        let bytes = text.as_bytes();
        let digits = |mut i: usize| {
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            i
        };
        let start = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
        let mut end = digits(start);
        let mut count = end - start;
        if bytes.get(end) == Some(&b'.') {
            let fraction = digits(end + 1);
            count += fraction - end - 1;
            if fraction > end + 1 {
                end = fraction;
            }
        }
        if count == 0 {
            return 0;
        }
        // JS prints small numbers as 1e-7. An `e` without digits starts a unit (`2em`).
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let exponent = digits(end + 1 + sign);
            if exponent > end + 1 + sign {
                end = exponent;
            }
        }
        end
    }

    /// A number and its unit: `("12px")` is `(12.0, "px")`. The number must be at most
    /// [`MAX_NUMBER`] in either direction, and something must separate it from what follows. Consumes nothing on
    /// `None`.
    fn dimension(&mut self) -> Option<(f64, &'a str)> {
        let rest = self.rest();
        let end = Self::number_length(rest);
        let number: f64 = rest[..end].parse().ok()?;
        // Too large a number to parse is infinity here.
        if number.abs() > MAX_NUMBER {
            return None;
        }
        let unit = &rest[end..];
        let unit_end = unit
            .find(|c: char| !(c.is_ascii_alphabetic() || c == '%'))
            .unwrap_or(unit.len());
        // `1px2px` is one invalid value, not two lengths.
        let separated = unit[unit_end..]
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || matches!(c, ',' | ')' | '/' | '#'));
        if !separated {
            return None;
        }
        self.at += end + unit_end;
        Some((number, &unit[..unit_end]))
    }

    /// Whether a number (with or without a unit) is next.
    pub(crate) fn is_at_number(&mut self) -> bool {
        Self::number_length(self.rest()) > 0
    }

    /// Reads a dimension that `convert` accepts; otherwise fails at its start.
    fn dimension_as<T>(
        &mut self,
        what: &str,
        convert: impl FnOnce(f64, &str) -> Option<T>,
    ) -> Result<T, ValueError> {
        self.rest();
        let start = self.at;
        if let Some((number, unit)) = self.dimension()
            && let Some(value) = convert(number, unit)
        {
            return Ok(value);
        }
        self.at = start;
        let rest = self.rest();
        let number = rest[..Self::number_length(rest)].parse::<f64>();
        if number.is_ok_and(|number| number.abs() > MAX_NUMBER) {
            return Err(ValueError::new(format!(
                "{:?} is too large, a number can be at most {MAX_NUMBER} (character {})",
                self.word(),
                self.character()
            )));
        }
        Err(self.expected(what))
    }

    /// A plain number, such as an opacity.
    pub(crate) fn number(&mut self) -> Result<f64, ValueError> {
        self.dimension_as("a number", |n, unit| unit.is_empty().then_some(n))
    }

    /// A number, or a percentage as a fraction: `1.5` or `150%`.
    pub(crate) fn number_or_percent(&mut self) -> Result<f64, ValueError> {
        self.dimension_as("a number", |n, unit| match unit {
            "" => Some(n),
            "%" => Some(n / 100.0),
            _ => None,
        })
    }

    /// A length in pixels. Only 0 may leave out the unit, as in CSS.
    pub(crate) fn px(&mut self) -> Result<f32, ValueError> {
        self.dimension_as("a length such as 12px", |n, unit| {
            is_px(n, unit).then_some(n as f32)
        })
    }

    /// A length in pixels or a percentage.
    pub(crate) fn length(&mut self) -> Result<Length, ValueError> {
        self.dimension_as("a length such as 12px or 50%", |n, unit| match unit {
            "%" => Some(Length::Percent((n / 100.0) as f32)),
            _ => is_px(n, unit).then_some(Length::Px(n as f32)),
        })
    }

    /// An angle, in radians.
    pub(crate) fn angle(&mut self) -> Result<f64, ValueError> {
        self.dimension_as("an angle such as 45deg", |n, unit| {
            match unit.to_ascii_lowercase().as_str() {
                "deg" => Some(n.to_radians()),
                "rad" => Some(n),
                "turn" => Some(n * std::f64::consts::TAU),
                "grad" => Some(n * std::f64::consts::PI / 200.0),
                "" if n == 0.0 => Some(0.0),
                _ => None,
            }
        })
    }

    /// A length that isn't negative.
    pub(crate) fn radius(&mut self) -> Result<Length, ValueError> {
        match self.length()? {
            Length::Px(n) | Length::Percent(n) if n < 0.0 => {
                Err(ValueError::new("a radius must be 0 or more"))
            }
            length => Ok(length),
        }
    }

    /// What `border-radius` takes: up to four horizontal radii, and after a slash as many
    /// vertical ones. The result starts at the top left corner, clockwise.
    pub(crate) fn corner_radii(&mut self) -> Result<[[Length; 2]; 4], ValueError> {
        let x = self.four(Self::radius)?;
        let y = if self.eat('/') {
            self.four(Self::radius)?
        } else {
            x
        };
        Ok([0, 1, 2, 3].map(|i| [x[i], y[i]]))
    }

    /// Text in single or double quotes, without them.
    pub(crate) fn quoted(&mut self) -> Result<&'a str, ValueError> {
        let rest = self.rest();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        if let Some(quote) = quote
            && let Some(length) = rest[1..].find(quote)
        {
            self.at += length + 2;
            return Ok(&rest[1..=length]);
        }
        Err(self.expected("text in quotes"))
    }

    /// One to four values. Missing ones copy the opposite side, as in CSS.
    pub(crate) fn four<T: Copy>(
        &mut self,
        value: impl Fn(&mut Self) -> Result<T, ValueError>,
    ) -> Result<[T; 4], ValueError> {
        let mut values = vec![value(self)?];
        while values.len() < 4 && !self.is_at_list_end() {
            values.push(value(self)?);
        }
        let top = values[0];
        let right = values.get(1).copied().unwrap_or(top);
        let bottom = values.get(2).copied().unwrap_or(top);
        let left = values.get(3).copied().unwrap_or(right);
        Ok([top, right, bottom, left])
    }

    /// Whether a list of values without commas is over: at the end, or before a symbol or
    /// `round`.
    fn is_at_list_end(&mut self) -> bool {
        self.is_at_end()
            || self.is_at('/')
            || self.is_at(')')
            || self.peek_word().eq_ignore_ascii_case("round")
    }

    pub(crate) fn color(&mut self) -> Result<Color, ValueError> {
        self.eat_color()
            .ok_or_else(|| self.expected("a colour such as #7c5cff or white"))
    }

    /// Consumes a colour if one is next.
    pub(crate) fn eat_color(&mut self) -> Option<Color> {
        let (color, length) = Color::parse_prefix(self.rest())?;
        self.at += length;
        Some(color)
    }

    /// One or two of `left`, `center`, `right`, `top`, `bottom` and lengths. A missing
    /// value is `center`. Of two values, a length is x when first and y when second.
    pub(crate) fn position(&mut self) -> Result<Position, ValueError> {
        #[derive(Clone, Copy, PartialEq)]
        enum Axis {
            X,
            Y,
            Center,
            Length,
        }
        let part = |p: &mut Self| -> Result<(Axis, Length), ValueError> {
            for (name, axis, fraction) in [
                ("left", Axis::X, 0.0),
                ("right", Axis::X, 1.0),
                ("top", Axis::Y, 0.0),
                ("bottom", Axis::Y, 1.0),
                ("center", Axis::Center, 0.5),
            ] {
                if p.eat_keyword(name) {
                    return Ok((axis, Length::Percent(fraction)));
                }
            }
            match p.length() {
                Ok(length) => Ok((Axis::Length, length)),
                Err(_) => Err(p.expected("a position such as center, left or 50%")),
            }
        };
        let (first_axis, first) = part(self)?;
        let rest = self.rest();
        if rest.is_empty() || rest.starts_with([',', ')']) {
            return Ok(match first_axis {
                Axis::Y => Position {
                    y: first,
                    ..Position::CENTER
                },
                _ => Position {
                    x: first,
                    ..Position::CENTER
                },
            });
        }
        let second_start = self.at;
        let (second_axis, second) = part(self)?;
        // `top left` names the axes in the other order.
        if first_axis == Axis::Y || second_axis == Axis::X {
            // Only keywords can be swapped.
            if matches!(first_axis, Axis::X | Axis::Length)
                || matches!(second_axis, Axis::Y | Axis::Length)
            {
                self.at = second_start;
                return Err(self.expected("a position on the other axis"));
            }
            return Ok(Position {
                x: second,
                y: first,
            });
        }
        Ok(Position {
            x: first,
            y: second,
        })
    }

    /// `value, value, …` with at least one value.
    pub(crate) fn comma_separated<T>(
        &mut self,
        mut value: impl FnMut(&mut Self) -> Result<T, ValueError>,
    ) -> Result<Vec<T>, ValueError> {
        let mut values = vec![value(self)?];
        while self.eat(',') {
            values.push(value(self)?);
        }
        Ok(values)
    }
}

fn is_px(number: f64, unit: &str) -> bool {
    unit.eq_ignore_ascii_case("px") || (unit.is_empty() && number == 0.0)
}

/// `a, b or c`.
fn one_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => (*only).to_string(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error<T: std::fmt::Debug>(result: Result<T, ValueError>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn reads_numbers_the_way_js_prints_them() {
        for (text, expected) in [
            ("0", 0.0),
            ("-1.5", -1.5),
            ("+.25", 0.25),
            ("1e-7", 1e-7),
            ("1.2E+3", 1200.0),
        ] {
            assert_eq!(parse(text, Parser::number), Ok(expected), "{text}");
        }
        assert_eq!(
            error(parse("NaN", Parser::number)),
            "expected a number, found \"NaN\" (character 1)"
        );
    }

    #[test]
    fn lengths_need_a_unit_unless_they_are_0() {
        assert_eq!(parse("12px", Parser::length), Ok(Length::Px(12.0)));
        assert_eq!(parse(" 50% ", Parser::length), Ok(Length::Percent(0.5)));
        assert_eq!(parse("0", Parser::length), Ok(Length::Px(0.0)));
        assert_eq!(
            error(parse("12", Parser::length)),
            "expected a length such as 12px or 50%, found \"12\" (character 1)"
        );
        // `e` starts a unit here, not an exponent.
        assert_eq!(
            error(parse("2em", Parser::px)),
            "expected a length such as 12px, found \"2em\" (character 1)"
        );
    }

    #[test]
    fn numbers_that_overflow_are_rejected() {
        for text in ["1e999px", "1e39px", "-1e39px"] {
            assert_eq!(
                error(parse(text, Parser::px)),
                format!("{text:?} is too large, a number can be at most 1000000000 (character 1)")
            );
        }
        assert!(parse("1e39%", Parser::length).is_err());
        assert!(parse("1e999", Parser::number).is_err());
        assert!(parse("1e39", Parser::number_or_percent).is_err());
        assert!(parse("1e999deg", Parser::angle).is_err());
    }

    #[test]
    fn numbers_beyond_a_billion_are_rejected_with_any_unit() {
        assert_eq!(parse("1e9px", Parser::px), Ok(1e9));
        assert_eq!(parse("-1e9", Parser::number), Ok(-1e9));
        assert!(parse("2e9px", Parser::px).is_err());
        assert!(parse("-2e9px", Parser::length).is_err());
        assert!(parse("2e9%", Parser::length).is_err());
        assert!(parse("2e9", Parser::number).is_err());
        assert!(parse("2e9%", Parser::number_or_percent).is_err());
        assert!(parse("2e9deg", Parser::angle).is_err());
    }

    #[test]
    fn values_need_something_between_them() {
        let two = |p: &mut Parser<'_>| {
            p.px()?;
            p.px()
        };
        for text in ["1px2px", "1px-2px", "1px.5px", "0+1px"] {
            assert_eq!(
                error(parse(text, two)),
                format!("expected a length such as 12px, found \"{text}\" (character 1)")
            );
        }
        for text in ["1px,", "1px)", "1px/", "1px ", "1px#", "1px"] {
            let mut parser = Parser { input: text, at: 0 };
            assert_eq!(parser.px(), Ok(1.0), "{text}");
        }
    }

    #[test]
    fn errors_count_characters_not_bytes() {
        assert_eq!(
            error(parse("é 2x", |p| p.keyword(&[
                ("a", 1),
                ("b", 2),
                ("c", 3)
            ]))),
            "expected a, b or c, found \"é\" (character 1)"
        );
        assert_eq!(
            error(parse("1px 2x", |p| {
                p.px()?;
                p.px()
            })),
            "expected a length such as 12px, found \"2x\" (character 5)"
        );
        assert_eq!(
            error(parse("1px 2px", Parser::px)),
            "expected nothing more, found \"2px\" (character 5)"
        );
        assert_eq!(
            error(parse("", Parser::px)),
            "expected a length such as 12px, found the end (character 1)"
        );
        assert_eq!(
            error(parse("-0.000001712375340090499em", Parser::px)),
            "expected a length such as 12px, found \"-0.000001712375340090499em\" (character 1)"
        );
    }

    #[test]
    fn colors_can_be_hex_functions_or_names() {
        for (text, expected) in [
            ("#f00", Color::rgba(255, 0, 0, 255)),
            ("#f008", Color::rgba(255, 0, 0, 136)),
            ("#7c5cff", Color::rgba(124, 92, 255, 255)),
            ("#7c5cff80", Color::rgba(124, 92, 255, 128)),
            ("rgb(1, 2, 3)", Color::rgba(1, 2, 3, 255)),
            ("rgba(1, 2, 3, 0.5)", Color::rgba(1, 2, 3, 128)),
            ("rgb(1 2 3 / 50%)", Color::rgba(1, 2, 3, 128)),
            ("hsl(120, 100%, 50%)", Color::rgba(0, 255, 0, 255)),
            ("RebeccaPurple", Color::rgba(102, 51, 153, 255)),
            ("transparent", Color::TRANSPARENT),
        ] {
            assert_eq!(parse(text, Parser::color), Ok(expected), "{text}");
        }
        assert_eq!(
            error(parse("#12", Parser::color)),
            "expected a colour such as #7c5cff or white, found \"#12\" (character 1)"
        );
    }

    #[test]
    fn angles_convert_to_radians() {
        use std::f64::consts::PI;
        for text in ["180deg", "3.141592653589793rad", "0.5turn", "200grad"] {
            let angle = parse(text, Parser::angle).unwrap();
            assert!((angle - PI).abs() < 1e-12, "{text}: {angle}");
        }
        assert!(parse("45", Parser::angle).is_err());
    }

    #[test]
    fn positions_accept_keywords_in_either_order() {
        let position = |x, y| Ok(Position { x, y });
        let percent = Length::Percent;
        assert_eq!(
            parse("top left", Parser::position),
            position(percent(0.0), percent(0.0))
        );
        assert_eq!(
            parse("right 20px", Parser::position),
            position(percent(1.0), Length::Px(20.0))
        );
        assert_eq!(
            parse("bottom", Parser::position),
            position(percent(0.5), percent(1.0))
        );
        assert_eq!(
            parse("25%", Parser::position),
            position(percent(0.25), percent(0.5))
        );
        assert_eq!(
            error(parse("left right", Parser::position)),
            "expected a position on the other axis, found \"right\" (character 6)"
        );
    }

    #[test]
    fn a_length_is_x_first_and_y_second() {
        let position = |x, y| Ok(Position { x, y });
        let percent = Length::Percent;
        let px = Length::Px(20.0);
        for (text, x, y) in [
            ("left 20px", percent(0.0), px),
            ("20px top", px, percent(0.0)),
            ("center left", percent(0.0), percent(0.5)),
            ("top center", percent(0.5), percent(0.0)),
            ("center 20px", percent(0.5), px),
            ("20px", px, percent(0.5)),
        ] {
            assert_eq!(parse(text, Parser::position), position(x, y), "{text}");
        }
        assert_eq!(
            error(parse("20px left", Parser::position)),
            "expected a position on the other axis, found \"left\" (character 6)"
        );
        assert_eq!(
            error(parse("top 20px", Parser::position)),
            "expected a position on the other axis, found \"20px\" (character 5)"
        );
    }
}

//! The table of every style property oxmotion supports.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use oxmotion_core::{BlendMode, Color, FontSlant, StyleValue};
use taffy::prelude::{Dimension, LengthPercentage, LengthPercentageAuto, auto};

use super::{Caches, LineHeight, Style, TextAlign, WhiteSpace};
use crate::css::{
    Length, Parser, Position, ValueError, background, box_shadows, filters, parse, transform_list,
};

/// Which elements a property has an effect on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AppliesTo {
    /// `<Fill>`, `<Box>` and `<Text>`.
    Boxes,
    /// `<Fill>` and `<Box>`: it arranges child elements.
    Containers,
    /// `<Text>`.
    Paragraphs,
    /// `<Text>` and `<Span>`.
    Characters,
}

type Setter = fn(&mut Style, &StyleValue, &mut Caches) -> Result<(), ValueError>;

pub(super) struct Property {
    pub(super) name: &'static str,
    pub(super) applies_to: AppliesTo,
    /// Reads the value and stores it. On an error the style stays as it was.
    pub(super) set: Setter,
}

const fn property(name: &'static str, applies_to: AppliesTo, set: Setter) -> Property {
    Property {
        name,
        applies_to,
        set,
    }
}

/// The position of a property in `PROPERTIES`.
pub(super) fn find(name: &str) -> Option<usize> {
    static INDEX: LazyLock<HashMap<&str, usize>> = LazyLock::new(|| {
        PROPERTIES
            .iter()
            .enumerate()
            .map(|(index, property)| (property.name, index))
            .collect()
    });
    INDEX.get(name).copied()
}

use AppliesTo::{Boxes, Characters, Containers, Paragraphs};

/// Applied in this order, so a shorthand must come before its longhands.
pub(super) static PROPERTIES: &[Property] = &[
    // Layout
    property("display", Boxes, |s, v, _| {
        s.layout.display = keyword(
            v,
            &[
                ("flex", taffy::Display::Flex),
                ("none", taffy::Display::None),
            ],
        )?;
        Ok(())
    }),
    property("position", Boxes, |s, v, _| {
        s.layout.position = keyword(
            v,
            &[
                ("relative", taffy::Position::Relative),
                ("absolute", taffy::Position::Absolute),
            ],
        )?;
        Ok(())
    }),
    property("inset", Boxes, |s, v, _| {
        s.layout.inset = rect(sides(v, length_or_auto)?);
        Ok(())
    }),
    property("top", Boxes, |s, v, _| {
        s.layout.inset.top = one(v, length_or_auto)?;
        Ok(())
    }),
    property("right", Boxes, |s, v, _| {
        s.layout.inset.right = one(v, length_or_auto)?;
        Ok(())
    }),
    property("bottom", Boxes, |s, v, _| {
        s.layout.inset.bottom = one(v, length_or_auto)?;
        Ok(())
    }),
    property("left", Boxes, |s, v, _| {
        s.layout.inset.left = one(v, length_or_auto)?;
        Ok(())
    }),
    property("width", Boxes, |s, v, _| {
        s.layout.size.width = one(v, dimension)?;
        Ok(())
    }),
    property("height", Boxes, |s, v, _| {
        s.layout.size.height = one(v, dimension)?;
        Ok(())
    }),
    property("minWidth", Boxes, |s, v, _| {
        s.layout.min_size.width = one(v, limit)?;
        Ok(())
    }),
    property("minHeight", Boxes, |s, v, _| {
        s.layout.min_size.height = one(v, limit)?;
        Ok(())
    }),
    property("maxWidth", Boxes, |s, v, _| {
        s.layout.max_size.width = max_size(v)?;
        Ok(())
    }),
    property("maxHeight", Boxes, |s, v, _| {
        s.layout.max_size.height = max_size(v)?;
        Ok(())
    }),
    property("aspectRatio", Boxes, |s, v, _| {
        s.layout.aspect_ratio = value(v, |p| {
            if p.eat_keyword("auto") {
                return Ok(None);
            }
            let width = p.number()?;
            let height = if p.eat('/') { p.number()? } else { 1.0 };
            // Extreme terms can leave a quotient that is 0 or infinite as an `f32`.
            let ratio = (width / height) as f32;
            if width > 0.0 && height > 0.0 && ratio > 0.0 && ratio.is_finite() {
                Ok(Some(ratio))
            } else {
                Err(ValueError::new("an aspect ratio must be greater than 0"))
            }
        })?;
        Ok(())
    }),
    property("margin", Boxes, |s, v, _| {
        s.layout.margin = rect(sides(v, length_or_auto)?);
        Ok(())
    }),
    property("marginTop", Boxes, |s, v, _| {
        s.layout.margin.top = one(v, length_or_auto)?;
        Ok(())
    }),
    property("marginRight", Boxes, |s, v, _| {
        s.layout.margin.right = one(v, length_or_auto)?;
        Ok(())
    }),
    property("marginBottom", Boxes, |s, v, _| {
        s.layout.margin.bottom = one(v, length_or_auto)?;
        Ok(())
    }),
    property("marginLeft", Boxes, |s, v, _| {
        s.layout.margin.left = one(v, length_or_auto)?;
        Ok(())
    }),
    property("padding", Boxes, |s, v, _| {
        s.layout.padding = rect(sides(v, size)?);
        Ok(())
    }),
    property("paddingTop", Boxes, |s, v, _| {
        s.layout.padding.top = one(v, size)?;
        Ok(())
    }),
    property("paddingRight", Boxes, |s, v, _| {
        s.layout.padding.right = one(v, size)?;
        Ok(())
    }),
    property("paddingBottom", Boxes, |s, v, _| {
        s.layout.padding.bottom = one(v, size)?;
        Ok(())
    }),
    property("paddingLeft", Boxes, |s, v, _| {
        s.layout.padding.left = one(v, size)?;
        Ok(())
    }),
    property("alignSelf", Boxes, |s, v, _| {
        s.layout.align_self = keyword(
            v,
            &[
                ("auto", None),
                ("stretch", Some(taffy::AlignItems::STRETCH)),
                ("flex-start", Some(taffy::AlignItems::FLEX_START)),
                ("flex-end", Some(taffy::AlignItems::FLEX_END)),
                ("start", Some(taffy::AlignItems::START)),
                ("end", Some(taffy::AlignItems::END)),
                ("center", Some(taffy::AlignItems::CENTER)),
                ("baseline", Some(taffy::AlignItems::BASELINE)),
            ],
        )?;
        Ok(())
    }),
    property("flex", Boxes, |s, v, _| {
        let (grow, shrink, basis) = value(v, flex)?;
        s.layout.flex_grow = grow;
        s.layout.flex_shrink = shrink;
        s.layout.flex_basis = basis;
        Ok(())
    }),
    property("flexGrow", Boxes, |s, v, _| {
        s.layout.flex_grow = value(v, flex_factor)?;
        Ok(())
    }),
    property("flexShrink", Boxes, |s, v, _| {
        s.layout.flex_shrink = value(v, flex_factor)?;
        Ok(())
    }),
    property("flexBasis", Boxes, |s, v, _| {
        s.layout.flex_basis = one(v, dimension)?;
        Ok(())
    }),
    // Layout of the children
    property("flexDirection", Containers, |s, v, _| {
        s.layout.flex_direction = keyword(
            v,
            &[
                ("row", taffy::FlexDirection::Row),
                ("column", taffy::FlexDirection::Column),
                ("row-reverse", taffy::FlexDirection::RowReverse),
                ("column-reverse", taffy::FlexDirection::ColumnReverse),
            ],
        )?;
        Ok(())
    }),
    property("flexWrap", Containers, |s, v, _| {
        s.layout.flex_wrap = keyword(
            v,
            &[
                ("nowrap", taffy::FlexWrap::NoWrap),
                ("wrap", taffy::FlexWrap::Wrap),
                ("wrap-reverse", taffy::FlexWrap::WrapReverse),
            ],
        )?;
        Ok(())
    }),
    property("alignItems", Containers, |s, v, _| {
        s.layout.align_items = keyword(
            v,
            &[
                ("stretch", taffy::AlignItems::STRETCH),
                ("flex-start", taffy::AlignItems::FLEX_START),
                ("flex-end", taffy::AlignItems::FLEX_END),
                ("start", taffy::AlignItems::START),
                ("end", taffy::AlignItems::END),
                ("center", taffy::AlignItems::CENTER),
                ("baseline", taffy::AlignItems::BASELINE),
            ],
        )?;
        Ok(())
    }),
    property("alignContent", Containers, |s, v, _| {
        s.layout.align_content = keyword(v, DISTRIBUTIONS)?;
        Ok(())
    }),
    property("justifyContent", Containers, |s, v, _| {
        s.layout.justify_content = keyword(v, DISTRIBUTIONS)?;
        Ok(())
    }),
    property("gap", Containers, |s, v, _| {
        let [row, column] = pair(v, size)?;
        s.layout.gap = taffy::Size {
            width: column,
            height: row,
        };
        Ok(())
    }),
    property("rowGap", Containers, |s, v, _| {
        s.layout.gap.height = one(v, size)?;
        Ok(())
    }),
    property("columnGap", Containers, |s, v, _| {
        s.layout.gap.width = one(v, size)?;
        Ok(())
    }),
    // Visuals
    property("background", Boxes, |s, v, caches| {
        let parsed = caches.backgrounds.parse(&css_text(v), background)?;
        s.background_color = parsed.color;
        s.background = parsed;
        Ok(())
    }),
    property("backgroundColor", Boxes, |s, v, _| {
        s.background_color = Some(value(v, |p| p.color())?);
        Ok(())
    }),
    property("border", Boxes, |s, v, _| {
        let (width, color) = border_value(v)?;
        s.layout.border = rect([width; 4]);
        s.border_colors = [color; 4];
        Ok(())
    }),
    property("borderWidth", Boxes, |s, v, _| {
        s.layout.border = rect(sides(v, border_width)?);
        Ok(())
    }),
    property("borderColor", Boxes, |s, v, _| {
        s.border_colors = value(v, |p| four(p, Parser::color))?;
        Ok(())
    }),
    property("borderStyle", Boxes, |s, v, _| {
        // Borders are always solid here, so `solid` changes nothing. `none` removes the
        // widths set by `border` and `borderWidth`; a per-side longhand such as
        // `borderTop` is applied later and wins, as everywhere.
        if keyword(v, &[("solid", false), ("none", true)])? {
            s.layout.border = rect([LengthPercentage::length(0.0); 4]);
        }
        Ok(())
    }),
    property("borderTop", Boxes, |s, v, _| {
        (s.layout.border.top, s.border_colors[0]) = border_value(v)?;
        Ok(())
    }),
    property("borderRight", Boxes, |s, v, _| {
        (s.layout.border.right, s.border_colors[1]) = border_value(v)?;
        Ok(())
    }),
    property("borderBottom", Boxes, |s, v, _| {
        (s.layout.border.bottom, s.border_colors[2]) = border_value(v)?;
        Ok(())
    }),
    property("borderLeft", Boxes, |s, v, _| {
        (s.layout.border.left, s.border_colors[3]) = border_value(v)?;
        Ok(())
    }),
    property("borderTopWidth", Boxes, |s, v, _| {
        s.layout.border.top = one(v, border_width)?;
        Ok(())
    }),
    property("borderRightWidth", Boxes, |s, v, _| {
        s.layout.border.right = one(v, border_width)?;
        Ok(())
    }),
    property("borderBottomWidth", Boxes, |s, v, _| {
        s.layout.border.bottom = one(v, border_width)?;
        Ok(())
    }),
    property("borderLeftWidth", Boxes, |s, v, _| {
        s.layout.border.left = one(v, border_width)?;
        Ok(())
    }),
    property("borderTopColor", Boxes, |s, v, _| {
        s.border_colors[0] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderRightColor", Boxes, |s, v, _| {
        s.border_colors[1] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderBottomColor", Boxes, |s, v, _| {
        s.border_colors[2] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderLeftColor", Boxes, |s, v, _| {
        s.border_colors[3] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderRadius", Boxes, |s, v, _| {
        s.radii = match v {
            StyleValue::Number(n) => [[radius(px(*n))?; 2]; 4],
            StyleValue::Text(text) => parse(text, |p| {
                let x = four(p, corner)?;
                let y = if p.eat('/') { four(p, corner)? } else { x };
                Ok([0, 1, 2, 3].map(|i| [x[i], y[i]]))
            })?,
        };
        Ok(())
    }),
    property("borderTopLeftRadius", Boxes, |s, v, _| {
        s.radii[0] = pair(v, radius)?;
        Ok(())
    }),
    property("borderTopRightRadius", Boxes, |s, v, _| {
        s.radii[1] = pair(v, radius)?;
        Ok(())
    }),
    property("borderBottomRightRadius", Boxes, |s, v, _| {
        s.radii[2] = pair(v, radius)?;
        Ok(())
    }),
    property("borderBottomLeftRadius", Boxes, |s, v, _| {
        s.radii[3] = pair(v, radius)?;
        Ok(())
    }),
    property("boxShadow", Boxes, |s, v, caches| {
        s.shadows = caches.shadows.parse(&css_text(v), box_shadows)?;
        Ok(())
    }),
    property("opacity", Boxes, |s, v, _| {
        s.opacity = value(v, |p| p.number_or_percent())?.clamp(0.0, 1.0) as f32;
        Ok(())
    }),
    property("transform", Boxes, |s, v, caches| {
        s.transform = caches.transforms.parse(&css_text(v), transform_list)?;
        Ok(())
    }),
    property("transformOrigin", Boxes, |s, v, _| {
        s.transform_origin = match v {
            StyleValue::Number(n) => Position {
                x: Length::Px(*n as f32),
                ..Position::CENTER
            },
            StyleValue::Text(text) => parse(text, |p| p.position())?,
        };
        Ok(())
    }),
    property("filter", Boxes, |s, v, caches| {
        s.filters = caches.filters.parse(&css_text(v), filters)?;
        Ok(())
    }),
    property("mixBlendMode", Boxes, |s, v, _| {
        s.blend = keyword(
            v,
            &[
                ("normal", BlendMode::Normal),
                ("multiply", BlendMode::Multiply),
                ("screen", BlendMode::Screen),
                ("overlay", BlendMode::Overlay),
                ("darken", BlendMode::Darken),
                ("lighten", BlendMode::Lighten),
                ("color-dodge", BlendMode::ColorDodge),
                ("color-burn", BlendMode::ColorBurn),
                ("hard-light", BlendMode::HardLight),
                ("soft-light", BlendMode::SoftLight),
                ("difference", BlendMode::Difference),
                ("exclusion", BlendMode::Exclusion),
                ("hue", BlendMode::Hue),
                ("saturation", BlendMode::Saturation),
                ("color", BlendMode::Color),
                ("luminosity", BlendMode::Luminosity),
            ],
        )?;
        Ok(())
    }),
    property("overflow", Boxes, |s, v, _| {
        let overflow = keyword(
            v,
            &[
                ("visible", taffy::Overflow::Visible),
                ("hidden", taffy::Overflow::Hidden),
            ],
        )?;
        s.layout.overflow = taffy::Point {
            x: overflow,
            y: overflow,
        };
        Ok(())
    }),
    // Text
    property("textAlign", Paragraphs, |s, v, _| {
        s.text.align = keyword(
            v,
            &[
                ("left", TextAlign::Left),
                ("center", TextAlign::Center),
                ("right", TextAlign::Right),
                ("justify", TextAlign::Justify),
                ("start", TextAlign::Start),
                ("end", TextAlign::End),
            ],
        )?;
        Ok(())
    }),
    property("fontFamily", Characters, |s, v, _| {
        let family = match v {
            StyleValue::Text(text) => text,
            StyleValue::Number(n) => {
                return Err(ValueError::new(format!(
                    "expected a font family, found {n}"
                )));
            }
        };
        if family.trim().is_empty() {
            return Err(ValueError::new("expected a font family, found the end"));
        }
        s.text.family = Arc::from(family.trim());
        Ok(())
    }),
    property("fontSize", Characters, |s, v, _| {
        let size = match v {
            StyleValue::Number(n) => *n as f32,
            StyleValue::Text(text) => parse(text, |p| p.px())?,
        };
        if size < 0.0 {
            return Err(ValueError::new("a size can't be negative"));
        }
        s.text.size = size;
        Ok(())
    }),
    property("fontWeight", Characters, |s, v, _| {
        s.text.weight = value(v, |p| {
            if p.eat_keyword("normal") {
                return Ok(400.0);
            }
            if p.eat_keyword("bold") {
                return Ok(700.0);
            }
            let weight = p.number()?;
            if (1.0..=1000.0).contains(&weight) {
                Ok(weight as f32)
            } else {
                Err(ValueError::new("a font weight must be from 1 to 1000"))
            }
        })?;
        Ok(())
    }),
    property("fontStyle", Characters, |s, v, _| {
        s.text.slant = keyword(
            v,
            &[("normal", FontSlant::Normal), ("italic", FontSlant::Italic)],
        )?;
        Ok(())
    }),
    property("color", Characters, |s, v, _| {
        s.text.color = value(v, |p| p.color())?;
        Ok(())
    }),
    property("letterSpacing", Characters, |s, v, _| {
        s.text.letter_spacing = match v {
            StyleValue::Number(n) => *n as f32,
            StyleValue::Text(text) => parse(text, |p| {
                if p.eat_keyword("normal") {
                    Ok(0.0)
                } else {
                    p.px()
                }
            })?,
        };
        Ok(())
    }),
    property("lineHeight", Characters, |s, v, _| {
        let line_height = value(v, |p| {
            if p.eat_keyword("normal") {
                return Ok(LineHeight::Normal);
            }
            // A plain number is a multiple of the font size, not pixels.
            if let Ok(factor) = p.number() {
                return Ok(LineHeight::Factor(factor as f32));
            }
            p.px().map(LineHeight::Px)
        })?;
        if let LineHeight::Factor(n) | LineHeight::Px(n) = line_height
            && n < 0.0
        {
            return Err(ValueError::new("a line height can't be negative"));
        }
        s.text.line_height = line_height;
        Ok(())
    }),
    property("whiteSpace", Characters, |s, v, _| {
        s.text.white_space = keyword(
            v,
            &[
                ("normal", WhiteSpace::Normal),
                ("nowrap", WhiteSpace::NoWrap),
                ("pre", WhiteSpace::Pre),
            ],
        )?;
        Ok(())
    }),
];

const DISTRIBUTIONS: &[(&str, taffy::AlignContent)] = &[
    ("flex-start", taffy::AlignContent::FLEX_START),
    ("flex-end", taffy::AlignContent::FLEX_END),
    ("start", taffy::AlignContent::START),
    ("end", taffy::AlignContent::END),
    ("center", taffy::AlignContent::CENTER),
    ("stretch", taffy::AlignContent::STRETCH),
    ("space-between", taffy::AlignContent::SPACE_BETWEEN),
    ("space-around", taffy::AlignContent::SPACE_AROUND),
    ("space-evenly", taffy::AlignContent::SPACE_EVENLY),
];

/// The value as CSS text; a number is written out.
fn css_text(value: &StyleValue) -> std::borrow::Cow<'_, str> {
    match value {
        StyleValue::Number(n) => n.to_string().into(),
        StyleValue::Text(text) => text.as_str().into(),
    }
}

/// Parses a value in which a plain number isn't a length.
fn value<T>(
    value: &StyleValue,
    parser: impl FnOnce(&mut Parser<'_>) -> Result<T, ValueError>,
) -> Result<T, ValueError> {
    parse(&css_text(value), parser)
}

fn keyword<T: Copy>(v: &StyleValue, keywords: &[(&str, T)]) -> Result<T, ValueError> {
    value(v, |p| p.keyword(keywords))
}

/// A length, or `None` for `auto`.
type LengthOrAuto = Option<Length>;

fn px(number: f64) -> LengthOrAuto {
    Some(Length::Px(number as f32))
}

fn read(p: &mut Parser<'_>) -> Result<LengthOrAuto, ValueError> {
    if p.eat_keyword("auto") {
        Ok(None)
    } else {
        p.length().map(Some)
    }
}

/// A single length; `convert` turns it into the type the style needs.
fn one<T>(
    v: &StyleValue,
    convert: impl Fn(LengthOrAuto) -> Result<T, ValueError>,
) -> Result<T, ValueError> {
    match v {
        StyleValue::Number(n) => convert(px(*n)),
        StyleValue::Text(text) => convert(parse(text, read)?),
    }
}

/// One or two lengths; one counts for both.
fn pair<T: Copy>(
    v: &StyleValue,
    convert: impl Fn(LengthOrAuto) -> Result<T, ValueError>,
) -> Result<[T; 2], ValueError> {
    match v {
        StyleValue::Number(n) => convert(px(*n)).map(|value| [value; 2]),
        StyleValue::Text(text) => parse(text, |p| {
            let first = convert(read(p)?)?;
            let second = if p.is_at_end() {
                first
            } else {
                convert(read(p)?)?
            };
            Ok([first, second])
        }),
    }
}

/// One to four lengths, for the top, right, bottom and left side.
fn sides<T: Copy>(
    v: &StyleValue,
    convert: impl Fn(LengthOrAuto) -> Result<T, ValueError>,
) -> Result<[T; 4], ValueError> {
    match v {
        StyleValue::Number(n) => convert(px(*n)).map(|value| [value; 4]),
        StyleValue::Text(text) => parse(text, |p| four(p, |p| convert(read(p)?))),
    }
}

/// One to four values. Missing ones copy the opposite side, as in CSS.
fn four<'a, T: Copy>(
    p: &mut Parser<'a>,
    value: impl Fn(&mut Parser<'a>) -> Result<T, ValueError>,
) -> Result<[T; 4], ValueError> {
    let mut values = vec![value(p)?];
    while values.len() < 4 && !p.is_at_end() && !p.is_at('/') {
        values.push(value(p)?);
    }
    let top = values[0];
    let right = values.get(1).copied().unwrap_or(top);
    let bottom = values.get(2).copied().unwrap_or(top);
    let left = values.get(3).copied().unwrap_or(right);
    Ok([top, right, bottom, left])
}

fn rect<T>([top, right, bottom, left]: [T; 4]) -> taffy::Rect<T> {
    taffy::Rect {
        left,
        right,
        top,
        bottom,
    }
}

fn is_negative(length: Length) -> bool {
    matches!(length, Length::Px(n) | Length::Percent(n) if n < 0.0)
}

fn length_or_auto(length: LengthOrAuto) -> Result<LengthPercentageAuto, ValueError> {
    Ok(match length {
        None => auto(),
        Some(Length::Px(px)) => LengthPercentageAuto::length(px),
        Some(Length::Percent(fraction)) => LengthPercentageAuto::percent(fraction),
    })
}

/// A length that is neither negative nor `auto`.
fn size(length: LengthOrAuto) -> Result<LengthPercentage, ValueError> {
    match length {
        None => Err(ValueError::new("auto isn't possible here")),
        Some(length) if is_negative(length) => Err(ValueError::new("a size can't be negative")),
        Some(Length::Px(px)) => Ok(LengthPercentage::length(px)),
        Some(Length::Percent(fraction)) => Ok(LengthPercentage::percent(fraction)),
    }
}

fn dimension(length: LengthOrAuto) -> Result<Dimension, ValueError> {
    match length {
        None => Ok(auto()),
        Some(length) if is_negative(length) => Err(ValueError::new("a size can't be negative")),
        Some(Length::Px(px)) => Ok(Dimension::length(px)),
        Some(Length::Percent(fraction)) => Ok(Dimension::percent(fraction)),
    }
}

/// A minimum or maximum size; `None` is taffy's `auto`.
fn limit(length: LengthOrAuto) -> Result<LengthPercentageAuto, ValueError> {
    if length.is_some_and(is_negative) {
        return Err(ValueError::new("a size can't be negative"));
    }
    length_or_auto(length)
}

/// A maximum size. CSS writes "no limit" as `none` and has no `auto` here.
fn max_size(v: &StyleValue) -> Result<LengthPercentageAuto, ValueError> {
    let length = match v {
        StyleValue::Number(n) => px(*n),
        StyleValue::Text(text) => parse(text, |p| {
            if p.eat_keyword("none") {
                Ok(None)
            } else if p.eat_keyword("auto") {
                Err(ValueError::new(
                    "auto isn't possible here; use none for no limit",
                ))
            } else {
                p.length().map(Some)
            }
        })?,
    };
    limit(length)
}

/// A border width, snapped to whole pixels as CSS does: a thinner line than 1 pixel
/// becomes 1, anything else is rounded down.
fn border_width(length: LengthOrAuto) -> Result<LengthPercentage, ValueError> {
    match length {
        Some(Length::Percent(_)) => Err(ValueError::new("a border width can't be a percentage")),
        Some(Length::Px(px)) if px > 0.0 => size(Some(Length::Px(px.floor().max(1.0)))),
        length => size(length),
    }
}

fn radius(length: LengthOrAuto) -> Result<Length, ValueError> {
    match length {
        Some(length) if !is_negative(length) => Ok(length),
        _ => Err(ValueError::new("a radius must be 0 or more")),
    }
}

fn corner(p: &mut Parser<'_>) -> Result<Length, ValueError> {
    let length = p.length()?;
    radius(Some(length))
}

/// A border shorthand; a bare number is a solid black border of that width.
fn border_value(v: &StyleValue) -> Result<(LengthPercentage, Color), ValueError> {
    match v {
        StyleValue::Number(n) => Ok((border_width(px(*n))?, Color::BLACK)),
        StyleValue::Text(text) => parse(text, border),
    }
}

/// `none`, or a width, `solid` and a colour, in any order.
fn border(p: &mut Parser<'_>) -> Result<(LengthPercentage, Color), ValueError> {
    if p.eat_keyword("none") {
        return Ok((LengthPercentage::length(0.0), Color::BLACK));
    }
    let mut width = None;
    let mut color = None;
    let mut solid = false;
    while !p.is_at_end() || (width.is_none() && color.is_none() && !solid) {
        if width.is_none() && p.is_at_number() {
            width = Some(p.px()?);
        } else if !solid && p.eat_keyword("solid") {
            solid = true;
        } else if color.is_none()
            && let Some(found) = p.eat_color()
        {
            color = Some(found);
        } else {
            return Err(p.expected("a border such as 2px solid red"));
        }
    }
    // CSS draws 3 pixels when a border has no width.
    let width = border_width(Some(Length::Px(width.unwrap_or(3.0))))?;
    Ok((width, color.unwrap_or(Color::BLACK)))
}

fn flex_factor(p: &mut Parser<'_>) -> Result<f32, ValueError> {
    let factor = p.number()?;
    non_negative_factor(factor)
}

fn non_negative_factor(factor: f64) -> Result<f32, ValueError> {
    if factor < 0.0 {
        return Err(ValueError::new("a flex factor can't be negative"));
    }
    Ok(factor as f32)
}

/// A flex factor if a plain number is next. Anything else is left for the basis.
fn optional_flex_factor(p: &mut Parser<'_>) -> Result<Option<f32>, ValueError> {
    p.number().ok().map(non_negative_factor).transpose()
}

/// `none`, `auto`, or grow, shrink and basis, with the defaults CSS gives them.
fn flex(p: &mut Parser<'_>) -> Result<(f32, f32, Dimension), ValueError> {
    if p.eat_keyword("none") {
        return Ok((0.0, 0.0, auto()));
    }
    let grow = optional_flex_factor(p)?;
    let shrink = match grow {
        Some(_) => optional_flex_factor(p)?,
        None => None,
    };
    let basis = if p.is_at_end() && grow.is_some() {
        Dimension::length(0.0)
    } else {
        dimension(read(p)?)?
    };
    Ok((grow.unwrap_or(1.0), shrink.unwrap_or(1.0), basis))
}

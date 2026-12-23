//! `<Path>`: a line drawing in SVG's notation.

use std::borrow::Cow;
use std::sync::Arc;

use kurbo::{BezPath, Cap, Join, Stroke};
use oxmotion_core::{Color, DisplayItem, FillRule, Paint, Path, Rect, Shape, Transform};
use taffy::Size;

use super::dashes::{Dashed, dashed};
use super::{Content, Fit, Picture, Props};
use crate::cache::StringCache;
use crate::css::{Parser, ValueError};
use crate::outline::Outline;
use crate::style::Style;

#[derive(Debug)]
pub(super) struct PathPicture {
    path: Path,
    /// The top left corner of the `viewBox`.
    origin: (f64, f64),
    fill: Option<Color>,
    stroke: Option<(Stroke, Color)>,
}

/// Remembers paths. Their strings can be long, and most stay the same for the whole video.
#[derive(Default)]
pub(super) struct PathCache(StringCache<Arc<Outline>>);

impl PathCache {
    pub(super) fn picture(&mut self, props: &mut Props<'_>, style: &Style) -> Picture {
        let text = props.text("d").unwrap_or_else(|| {
            props.warn("d", "it is missing, so there is nothing to draw");
            Cow::Borrowed("")
        });
        let outline = self.0.get(&text, |text| Arc::new(Outline::read(text)));
        if let Some(problem) = &outline.problem {
            let drawn = if outline.path.elements().is_empty() {
                "nothing is drawn"
            } else {
                "only what comes before that is drawn"
            };
            let message = format!("{problem}, so {drawn}");
            props.warn("d", &message);
        }
        let view_box = props.read("viewBox", view_box);
        if view_box.is_none() && style.fit.is_some() {
            props.warn(
                "viewBox",
                "without one, a unit is always a pixel, so style.objectFit has no effect",
            );
        }
        let size = view_box.map_or_else(
            || {
                let bounds = outline.bounds();
                (bounds.x1.max(0.0), bounds.y1.max(0.0))
            },
            |v| (v.width, v.height),
        );
        let fill = props.read("fill", color_or_none);
        let rule = props.read("fillRule", |p| {
            p.keyword(&[
                ("nonzero", FillRule::NonZero),
                ("evenodd", FillRule::EvenOdd),
            ])
        });
        let content = PathPicture {
            path: Path {
                outline: Arc::clone(&outline.path),
                rule: rule.unwrap_or_default(),
            },
            origin: view_box.map_or((0.0, 0.0), |v| (v.x, v.y)),
            fill: visible(fill.unwrap_or(Some(Color::BLACK))),
            stroke: stroke(props, &outline),
        };
        Picture {
            size: Size {
                width: size.0 as f32,
                height: size.1 as f32,
            },
            fit: view_box.map(|_| Fit::Contain),
            content: Content::Path(content),
        }
    }
}

impl PathPicture {
    pub(super) fn draw(&self, transform: &Transform, items: &mut Vec<DisplayItem>) {
        let (x, y) = self.origin;
        let transform = transform.then_inner(&Transform::translate(-x, -y));
        // A path without a line has no inside and nothing to draw along.
        if self.path.outline.segments().next().is_none() {
            return;
        }
        if let Some(color) = self.fill {
            items.push(DisplayItem::Fill {
                shape: Shape::Path(self.path.clone()),
                paint: Paint::Solid(color),
                transform,
            });
        }
        if let Some((stroke, color)) = &self.stroke {
            items.push(DisplayItem::Stroke {
                outline: Arc::<BezPath>::clone(&self.path.outline),
                stroke: stroke.clone(),
                paint: Paint::Solid(*color),
                transform,
            });
        }
    }
}

fn visible(color: Option<Color>) -> Option<Color> {
    color.filter(|c| c.a > 0)
}

/// The line along the outline, or `None` if there is none to see. Every prop is read in any
/// case, so that a mistake is found before the line shows up.
fn stroke(props: &mut Props<'_>, outline: &Outline) -> Option<(Stroke, Color)> {
    let color = props.read("stroke", color_or_none).flatten();
    let width = props.read("strokeWidth", |p| not_negative(p, "a width"));
    let cap = props.read("strokeLinecap", |p| {
        p.keyword(&[
            ("butt", Cap::Butt),
            ("round", Cap::Round),
            ("square", Cap::Square),
        ])
    });
    let join = props.read("strokeLinejoin", |p| {
        p.keyword(&[
            ("miter", Join::Miter),
            ("round", Join::Round),
            ("bevel", Join::Bevel),
        ])
    });
    let miter_limit = props.read("strokeMiterlimit", |p| {
        let limit = p.number()?;
        if limit < 1.0 {
            return Err(ValueError::new("a miter limit must be 1 or more"));
        }
        Ok(limit)
    });
    let pattern = props.read("strokeDasharray", dash_pattern);
    let offset = props.read("strokeDashoffset", user_length);
    let path_length = props.read("pathLength", |p| {
        let length = p.number()?;
        if length <= 0.0 {
            return Err(ValueError::new("a length must be greater than 0"));
        }
        Ok(length)
    });

    let stroke = Stroke {
        width: width.unwrap_or(1.0),
        join: join.unwrap_or(Join::Miter),
        miter_limit: miter_limit.unwrap_or(4.0),
        start_cap: cap.unwrap_or(Cap::Butt),
        end_cap: cap.unwrap_or(Cap::Butt),
        ..Stroke::default()
    };
    let color = visible(color)?;
    let mut pattern = pattern.unwrap_or_default();
    if stroke.width <= 0.0 {
        return None;
    }
    if pattern.is_empty() {
        return Some((stroke, color));
    }
    let lengths = outline.lengths();
    let mut offset = offset.unwrap_or(0.0);
    if let Some(path_length) = path_length {
        let scale = lengths.total / path_length;
        offset *= scale;
        pattern.iter_mut().for_each(|length| *length *= scale);
    }
    let solid = stroke.clone();
    match dashed(stroke, &pattern, offset, lengths) {
        Dashed::Solid => Some((solid, color)),
        Dashed::Nothing => None,
        Dashed::Pieces(stroke) => Some((stroke, color)),
        Dashed::TooMany(count) => {
            let problem = format!(
                "the path would have {count:.0} dashes, which is too many, so the line is solid"
            );
            props.warn("strokeDasharray", &problem);
            Some((solid, color))
        }
    }
}

fn color_or_none(p: &mut Parser<'_>) -> Result<Option<Color>, ValueError> {
    if p.eat_keyword("none") {
        return Ok(None);
    }
    p.eat_color()
        .map(Some)
        .ok_or_else(|| p.expected("a colour such as #7c5cff, or none"))
}

/// A length in the units of the path. SVG also allows `px` for them.
fn user_length(p: &mut Parser<'_>) -> Result<f64, ValueError> {
    p.number().or_else(|error| match p.px() {
        Ok(px) => Ok(px.into()),
        Err(_) => Err(error),
    })
}

fn not_negative(p: &mut Parser<'_>, what: &str) -> Result<f64, ValueError> {
    let length = user_length(p)?;
    if length < 0.0 {
        return Err(ValueError::new(format!("{what} can't be negative")));
    }
    Ok(length)
}

/// `none`, or lengths separated by spaces or commas.
fn dash_pattern(p: &mut Parser<'_>) -> Result<Vec<f64>, ValueError> {
    let mut lengths = Vec::new();
    if p.eat_keyword("none") {
        return Ok(lengths);
    }
    while !p.is_at_end() {
        lengths.push(not_negative(p, "a dash")?);
        p.eat(',');
    }
    Ok(lengths)
}

/// `0 0 24 24`: left, top, width and height of the part that is shown.
fn view_box(p: &mut Parser<'_>) -> Result<Rect, ValueError> {
    let mut numbers = [0.0; 4];
    for (index, number) in numbers.iter_mut().enumerate() {
        if index > 0 {
            p.eat(',');
        }
        if p.is_at_end() {
            return Err(p.expected("four numbers such as 0 0 24 24"));
        }
        *number = p.number()?;
    }
    let [x, y, width, height] = numbers;
    if width <= 0.0 || height <= 0.0 {
        return Err(ValueError::new(
            "the width and height must be greater than 0",
        ));
    }
    Ok(Rect::new(x, y, width, height))
}

use std::sync::Arc;

use kurbo::{Affine, BezPath};
use oxmotion_core::{FillRule, Path, Point, Radius, Rect, RoundedRect, Shape};

use super::parser::{Length, Parser, Position, ValueError};
use crate::outline::Outline;

/// A CSS `clip-path`: the part of an element that can be seen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClipPath {
    /// How far each edge moves inwards, `[top, right, bottom, left]`, and the corners.
    Inset([Length; 4], [[Length; 2]; 4]),
    Circle(ClipRadius, Position),
    /// With the horizontal and the vertical radius.
    Ellipse([ClipRadius; 2], Position),
    Polygon(FillRule, Vec<[Length; 2]>),
    /// In pixels from the top left corner of the element.
    Path(Path),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ClipRadius {
    ClosestSide,
    FarthestSide,
    Fixed(Length),
}

impl ClipPath {
    /// The shape for an element whose border box is `rect`, or `None` if it has no inside.
    pub(crate) fn shape(&self, rect: Rect) -> Option<Shape> {
        match self {
            ClipPath::Inset(sides, radii) => {
                let [top, right, bottom, left] = *sides;
                let inner = rect.inset([
                    top.resolve(rect.height),
                    right.resolve(rect.width),
                    bottom.resolve(rect.height),
                    left.resolve(rect.width),
                ]);
                let radii = radii.map(|[x, y]| Radius {
                    x: x.resolve(rect.width),
                    y: y.resolve(rect.height),
                });
                rounded(inner, radii)
            }
            ClipPath::Circle(radius, center) => {
                let center = center.in_rect(rect);
                let [x, y] = distances(center, rect);
                let radius = match radius {
                    ClipRadius::ClosestSide => x.0.min(y.0),
                    ClipRadius::FarthestSide => x.1.max(y.1),
                    // CSS takes a percentage of the length of the diagonal, divided by √2.
                    ClipRadius::Fixed(length) => {
                        length.resolve(rect.width.hypot(rect.height) / std::f64::consts::SQRT_2)
                    }
                };
                ellipse(center, radius, radius)
            }
            ClipPath::Ellipse([rx, ry], center) => {
                let center = center.in_rect(rect);
                let [x, y] = distances(center, rect);
                let radius = |radius: &ClipRadius, (closest, farthest), size| match radius {
                    ClipRadius::ClosestSide => closest,
                    ClipRadius::FarthestSide => farthest,
                    ClipRadius::Fixed(length) => length.resolve(size),
                };
                let across = radius(rx, x, rect.width);
                ellipse(center, across, radius(ry, y, rect.height))
            }
            ClipPath::Polygon(rule, points) => {
                let points: Vec<Point> = points
                    .iter()
                    .map(|[x, y]| Position { x: *x, y: *y }.in_rect(rect))
                    .collect();
                if points.len() < 3 {
                    return None;
                }
                Some(match rule {
                    FillRule::NonZero => Shape::Polygon(points),
                    FillRule::EvenOdd => {
                        let mut outline = BezPath::new();
                        outline.move_to((points[0].x, points[0].y));
                        for p in &points[1..] {
                            outline.line_to((p.x, p.y));
                        }
                        outline.close_path();
                        Shape::Path(Path {
                            outline: Arc::new(outline),
                            rule: *rule,
                        })
                    }
                })
            }
            ClipPath::Path(path) => {
                // Without a line, there is no inside.
                path.outline.segments().next()?;
                let place = Affine::translate((rect.x, rect.y));
                Some(Shape::Path(Path {
                    outline: Arc::new(place * &*path.outline),
                    rule: path.rule,
                }))
            }
        }
    }
}

fn rounded(rect: Rect, radii: [Radius; 4]) -> Option<Shape> {
    (!rect.is_empty()).then(|| Shape::Rounded(RoundedRect::fitted(rect, radii)))
}

fn ellipse(center: Point, x: f64, y: f64) -> Option<Shape> {
    let rect = Rect::new(center.x - x, center.y - y, 2.0 * x, 2.0 * y);
    rounded(rect, [Radius { x, y }; 4])
}

/// How far the closest and the farthest side are from a point, on each axis.
fn distances(from: Point, rect: Rect) -> [(f64, f64); 2] {
    [
        (from.x - rect.x, from.x - rect.right()),
        (from.y - rect.y, from.y - rect.bottom()),
    ]
    .map(|(a, b)| (a.abs().min(b.abs()), a.abs().max(b.abs())))
}

/// `none`, or one of the shapes, such as `inset(0 50% 0 0 round 12px)`.
pub(crate) fn clip_path(p: &mut Parser<'_>) -> Result<Option<ClipPath>, ValueError> {
    if p.eat_keyword("none") {
        return Ok(None);
    }
    let name = p
        .function()
        .ok_or_else(|| p.expected("a shape such as circle(50%)"))?;
    let clip = match name.to_ascii_lowercase().as_str() {
        "inset" => {
            let sides = p.four(Parser::length)?;
            let radii = if p.eat_keyword("round") {
                p.corner_radii()?
            } else {
                [[Length::ZERO; 2]; 4]
            };
            ClipPath::Inset(sides, radii)
        }
        "circle" => {
            let radius = clip_radius(p)?.unwrap_or(ClipRadius::ClosestSide);
            ClipPath::Circle(radius, center(p)?)
        }
        "ellipse" => {
            let radii = match clip_radius(p)? {
                Some(x) => {
                    let y = clip_radius(p)?;
                    [x, y.ok_or_else(|| p.expected("a second radius"))?]
                }
                None => [ClipRadius::ClosestSide; 2],
            };
            ClipPath::Ellipse(radii, center(p)?)
        }
        "polygon" => {
            let rule = fill_rule(p)?;
            let points = p.comma_separated(|p| Ok([p.length()?, p.length()?]))?;
            ClipPath::Polygon(rule, points)
        }
        "path" => {
            let rule = fill_rule(p)?;
            let outline = Outline::read(p.quoted()?);
            if let Some(problem) = outline.problem {
                return Err(ValueError::new(problem));
            }
            ClipPath::Path(Path {
                outline: outline.path,
                rule,
            })
        }
        _ => {
            return Err(ValueError::new(format!(
                "{name}() isn't supported; use inset(), circle(), ellipse(), polygon() or path()"
            )));
        }
    };
    p.expect(')')?;
    Ok(Some(clip))
}

fn clip_radius(p: &mut Parser<'_>) -> Result<Option<ClipRadius>, ValueError> {
    if p.eat_keyword("closest-side") {
        return Ok(Some(ClipRadius::ClosestSide));
    }
    if p.eat_keyword("farthest-side") {
        return Ok(Some(ClipRadius::FarthestSide));
    }
    if !p.is_at_number() {
        return Ok(None);
    }
    p.radius().map(|length| Some(ClipRadius::Fixed(length)))
}

/// `at <position>`, or the middle.
fn center(p: &mut Parser<'_>) -> Result<Position, ValueError> {
    if p.eat_keyword("at") {
        p.position()
    } else {
        Ok(Position::CENTER)
    }
}

/// `nonzero,` or `evenodd,`, which can be left out.
fn fill_rule(p: &mut Parser<'_>) -> Result<FillRule, ValueError> {
    let rule = if p.eat_keyword("evenodd") {
        FillRule::EvenOdd
    } else if p.eat_keyword("nonzero") {
        FillRule::NonZero
    } else {
        return Ok(FillRule::NonZero);
    };
    p.expect(',')?;
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    /// The shape in a box of 200×100 pixels at (10, 20).
    fn shape(text: &str) -> String {
        let clip = parse(text, clip_path).unwrap().unwrap();
        let shape = clip.shape(Rect::new(10.0, 20.0, 200.0, 100.0));
        shape.map_or("nothing".to_string(), |shape| shape.to_string())
    }

    #[test]
    fn insets_move_the_edges_inwards() {
        for (text, expected) in [
            ("inset(10px)", "20 30 180x80"),
            ("inset(10% 50% 0 0)", "10 30 100x90"),
            // Outwards, for an element with a shadow.
            ("inset(-5px)", "5 15 210x110"),
            ("inset(0 round 10px)", "10 20 200x100 r=10"),
            ("inset(0 round 999px)", "10 20 200x100 r=50"),
            // Percentages of the box, not of what is left of it.
            (
                "inset(0 100px 0 0 round 10%)",
                "10 20 100x100 r=[20/10 20/10 20/10 20/10]",
            ),
            ("inset(0 0 0 100%)", "nothing"),
            ("inset(60%)", "nothing"),
        ] {
            assert_eq!(shape(text), expected, "{text}");
        }
    }

    #[test]
    fn circles_and_ellipses_have_a_radius_and_a_middle() {
        for (text, expected) in [
            ("circle()", "60 20 100x100 r=50"),
            ("circle(30px)", "80 40 60x60 r=30"),
            ("circle(farthest-side at left)", "-190 -130 400x400 r=200"),
            // The closest side goes through the middle.
            ("circle(closest-side at 20px 100%)", "nothing"),
            ("circle(30px at 0 0)", "-20 -10 60x60 r=30"),
            ("circle(100%)", "-48.11 -88.11 316.23x316.23 r=158.11"),
            ("circle(0)", "nothing"),
            ("ellipse()", "10 20 200x100 r=[100/50 100/50 100/50 100/50]"),
            (
                "ellipse(25% farthest-side at 50% 0)",
                "60 -80 100x200 r=[50/100 50/100 50/100 50/100]",
            ),
            ("ellipse(50% 0)", "nothing"),
        ] {
            assert_eq!(shape(text), expected, "{text}");
        }
    }

    #[test]
    fn polygons_and_paths_start_at_the_top_left_corner_of_the_box() {
        for (text, expected) in [
            (
                "polygon(0 0, 50% 100%, 100% 0)",
                "polygon(10 20, 110 120, 210 20)",
            ),
            (
                "polygon(evenodd, 0 0, 5px 5px, 9px 0)",
                "evenodd path(M10 20 L15 25 L19 20 Z)",
            ),
            ("polygon(0 0, 5px 5px)", "nothing"),
            ("path(\"M0 0H9V9z\")", "path(M10 20 L19 20 L19 29 Z)"),
            (
                "path(evenodd, 'M0 0H9V9z')",
                "evenodd path(M10 20 L19 20 L19 29 Z)",
            ),
            ("path(\"\")", "nothing"),
        ] {
            assert_eq!(shape(text), expected, "{text}");
        }
    }

    #[test]
    fn explains_what_is_wrong() {
        assert_eq!(parse("none", clip_path), Ok(None));
        for (text, expected) in [
            (
                "url(#a)",
                "url() isn't supported; use inset(), circle(), ellipse(), polygon() or path()",
            ),
            (
                "circle",
                "expected a shape such as circle(50%), found \"circle\" (character 1)",
            ),
            ("circle(-1px)", "a radius must be 0 or more"),
            (
                "ellipse(1px)",
                "expected a second radius, found \")\" (character 12)",
            ),
            (
                "polygon(0 0, 1px)",
                "expected a length such as 12px or 50%, found \")\" (character 17)",
            ),
            (
                "path(M0 0)",
                "expected text in quotes, found \"M0\" (character 6)",
            ),
            (
                "path(\"M0 0",
                "expected text in quotes, found \"\\\"M0\" (character 6)",
            ),
            ("path(\"M0 0 X\")", "can't read \"X\" (character 6)"),
        ] {
            let error = parse(text, clip_path).unwrap_err().to_string();
            assert_eq!(error, expected, "{text}");
        }
    }
}

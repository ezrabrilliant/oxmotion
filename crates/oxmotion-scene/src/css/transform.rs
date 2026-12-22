use oxmotion_core::{Point, Rect, Transform};

use super::parser::{Length, Parser, Position, ValueError};

#[derive(Debug, Clone, Copy, PartialEq)]
enum TransformOp {
    /// Kept apart because percentages refer to the element's own size.
    Translate(Length, Length),
    Fixed(Transform),
}

/// A CSS `transform` value.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TransformList(Vec<TransformOp>);

impl TransformList {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The transform of an element whose border box is `rect`, around `origin`.
    pub(crate) fn resolve(&self, rect: Rect, origin: Position) -> Transform {
        if self.is_empty() {
            return Transform::IDENTITY;
        }
        let pivot = Point::new(
            rect.x + origin.x.resolve(rect.width),
            rect.y + origin.y.resolve(rect.height),
        );
        self.0
            .iter()
            .fold(Transform::translate(pivot.x, pivot.y), |result, op| {
                result.then_inner(&match *op {
                    TransformOp::Translate(x, y) => {
                        Transform::translate(x.resolve(rect.width), y.resolve(rect.height))
                    }
                    TransformOp::Fixed(transform) => transform,
                })
            })
            .then_inner(&Transform::translate(-pivot.x, -pivot.y))
    }
}

/// `none`, or functions such as `translate(10px, 50%) rotate(45deg) scale(1.2)`.
pub(crate) fn transform_list(p: &mut Parser<'_>) -> Result<TransformList, ValueError> {
    if p.eat_keyword("none") {
        return Ok(TransformList::default());
    }
    let mut ops = Vec::new();
    while !p.is_at_end() || ops.is_empty() {
        ops.push(transform_function(p)?);
    }
    Ok(TransformList(ops))
}

fn transform_function(p: &mut Parser<'_>) -> Result<TransformOp, ValueError> {
    let name = p
        .function()
        .ok_or_else(|| p.expected("a transform function such as scale(1.5)"))?;
    let zero = Length::ZERO;
    let op = match name.to_ascii_lowercase().as_str() {
        "translate" => {
            let x = p.length()?;
            TransformOp::Translate(x, second(p, Parser::length)?.unwrap_or(zero))
        }
        "translatex" => TransformOp::Translate(p.length()?, zero),
        "translatey" => TransformOp::Translate(zero, p.length()?),
        "scale" => {
            let x = p.number_or_percent()?;
            let y = second(p, Parser::number_or_percent)?.unwrap_or(x);
            TransformOp::Fixed(Transform::scale(x, y))
        }
        "scalex" => TransformOp::Fixed(Transform::scale(p.number_or_percent()?, 1.0)),
        "scaley" => TransformOp::Fixed(Transform::scale(1.0, p.number_or_percent()?)),
        "rotate" | "rotatez" => TransformOp::Fixed(Transform::rotate(p.angle()?)),
        "skew" => {
            let x = p.angle()?;
            let y = second(p, Parser::angle)?.unwrap_or(0.0);
            TransformOp::Fixed(Transform::skew(x, y))
        }
        "skewx" => TransformOp::Fixed(Transform::skew(p.angle()?, 0.0)),
        "skewy" => TransformOp::Fixed(Transform::skew(0.0, p.angle()?)),
        "matrix" => {
            let mut values = [0.0; 6];
            for (i, value) in values.iter_mut().enumerate() {
                if i > 0 {
                    p.expect(',')?;
                }
                *value = p.number()?;
            }
            TransformOp::Fixed(Transform(values))
        }
        _ => {
            return Err(ValueError::new(format!(
                "{name}() isn't supported; use translate, scale, rotate, skew or matrix (2D only)"
            )));
        }
    };
    p.expect(')')?;
    Ok(op)
}

/// The optional second argument of a function.
fn second<'a, T>(
    p: &mut Parser<'a>,
    value: impl FnOnce(&mut Parser<'a>) -> Result<T, ValueError>,
) -> Result<Option<T>, ValueError> {
    if p.eat(',') {
        value(p).map(Some)
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    const BOX: Rect = Rect::new(100.0, 100.0, 200.0, 50.0);

    /// Where `transform` moves a point of `BOX`.
    fn moved(transform: &str, origin: Position, point: (f64, f64)) -> (f64, f64) {
        let list = parse(transform, transform_list).unwrap();
        let p = list
            .resolve(BOX, origin)
            .apply(Point::new(point.0, point.1));
        // Whole numbers are enough here, and hide rounding in sin and cos.
        ((p.x * 1e6).round() / 1e6, (p.y * 1e6).round() / 1e6)
    }

    #[test]
    fn transforms_turn_around_the_centre_by_default() {
        let center = Position::CENTER;
        assert_eq!(moved("scale(2)", center, (200.0, 125.0)), (200.0, 125.0));
        assert_eq!(moved("scale(2)", center, (300.0, 150.0)), (400.0, 175.0));
        assert_eq!(
            moved("rotate(90deg)", center, (300.0, 125.0)),
            (200.0, 225.0)
        );
    }

    #[test]
    fn transform_origin_moves_the_fixed_point() {
        let top_left = parse("top left", Parser::position).unwrap();
        assert_eq!(moved("scale(2)", top_left, (100.0, 100.0)), (100.0, 100.0));
        assert_eq!(moved("scale(2)", top_left, (300.0, 150.0)), (500.0, 200.0));
    }

    #[test]
    fn functions_apply_from_right_to_left() {
        let top_left = parse("0 0", Parser::position).unwrap();
        // The point is scaled first, then moved.
        assert_eq!(
            moved("translateX(10px) scale(2)", top_left, (101.0, 100.0)),
            (112.0, 100.0)
        );
        assert_eq!(
            moved("scale(2) translateX(10px)", top_left, (101.0, 100.0)),
            (122.0, 100.0)
        );
    }

    #[test]
    fn percentages_refer_to_the_element_itself() {
        assert_eq!(
            moved("translate(-50%, 100%)", Position::CENTER, (0.0, 0.0)),
            (-100.0, 50.0)
        );
    }

    #[test]
    fn matrix_uses_the_css_order() {
        let top_left = parse("0 0", Parser::position).unwrap();
        assert_eq!(
            moved("matrix(1, 0, 0, 1, 30, 40)", top_left, (100.0, 100.0)),
            (130.0, 140.0)
        );
    }

    #[test]
    fn function_names_match_in_any_case() {
        assert_eq!(
            parse("TRANSLATEX(10px)", transform_list),
            parse("translateX(10px)", transform_list)
        );
    }

    #[test]
    fn rejects_3d_and_unknown_functions() {
        let error = |text| parse(text, transform_list).unwrap_err().to_string();
        assert_eq!(
            error("rotateX(45deg)"),
            "rotateX() isn't supported; use translate, scale, rotate, skew or matrix (2D only)"
        );
        assert_eq!(
            error("scale(2"),
            "expected \")\", found the end (character 8)"
        );
        assert_eq!(
            error("2px"),
            "expected a transform function such as scale(1.5), found \"2px\" (character 1)"
        );
    }
}

use oxmotion_core::Color;

use super::parser::{Parser, ValueError};

/// One outer `box-shadow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BoxShadow {
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// CSS blur radius: twice the standard deviation of the blur.
    pub(crate) blur: f32,
    pub(crate) spread: f32,
    pub(crate) color: Color,
}

/// `none`, or one or more shadows such as `0 8px 24px #7c5cff80`.
pub(crate) fn box_shadows(p: &mut Parser<'_>) -> Result<Vec<BoxShadow>, ValueError> {
    if p.eat_keyword("none") {
        return Ok(Vec::new());
    }
    p.comma_separated(box_shadow)
}

fn box_shadow(p: &mut Parser<'_>) -> Result<BoxShadow, ValueError> {
    let (lengths, color) = lengths_and_color(p, 4)?;
    Ok(BoxShadow {
        x: lengths[0],
        y: lengths[1],
        blur: lengths[2],
        spread: lengths[3],
        color,
    })
}

/// 2 to `max` lengths with a colour before or after them. Missing lengths are 0, and a
/// missing colour is black. The third length, a blur, can't be negative.
pub(super) fn lengths_and_color(
    p: &mut Parser<'_>,
    max: usize,
) -> Result<([f32; 4], Color), ValueError> {
    if p.eat_keyword("inset") {
        return Err(ValueError::new("inset shadows aren't supported"));
    }
    let mut color = p.eat_color();
    let mut lengths = [0.0; 4];
    for (i, length) in lengths.iter_mut().enumerate().take(max) {
        if i >= 2 && !p.is_at_number() {
            break;
        }
        let value = p.px()?;
        if i == 2 && value < 0.0 {
            return Err(ValueError::new("a blur radius can't be negative"));
        }
        *length = value;
    }
    if color.is_none() {
        color = p.eat_color();
    }
    if p.eat_keyword("inset") {
        return Err(ValueError::new("inset shadows aren't supported"));
    }
    Ok((lengths, color.unwrap_or(Color::BLACK)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    #[test]
    fn reads_one_shadow() {
        assert_eq!(
            parse("0 8px 24px #7c5cff80", box_shadows),
            Ok(vec![BoxShadow {
                x: 0.0,
                y: 8.0,
                blur: 24.0,
                spread: 0.0,
                color: Color::rgba(124, 92, 255, 128),
            }])
        );
    }

    #[test]
    fn reads_a_list_with_colours_on_either_side() {
        let shadows = parse("rgba(0, 0, 0, 0.5) 1px 2px 3px -4px, 5px 6px", box_shadows).unwrap();
        assert_eq!(shadows.len(), 2);
        assert_eq!(shadows[0].spread, -4.0);
        assert_eq!(shadows[0].color, Color::rgba(0, 0, 0, 128));
        assert_eq!((shadows[1].x, shadows[1].blur), (5.0, 0.0));
        assert_eq!(shadows[1].color, Color::BLACK);
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |text| parse(text, box_shadows).unwrap_err().to_string();
        assert_eq!(error("inset 0 0 4px red"), "inset shadows aren't supported");
        assert_eq!(error("0 8px -1px"), "a blur radius can't be negative");
        assert_eq!(
            error("0 8 24px"),
            "expected a length such as 12px, found \"8\" (character 3)"
        );
        assert_eq!(
            error("0 8px, "),
            "expected a length such as 12px, found the end (character 8)"
        );
    }
}

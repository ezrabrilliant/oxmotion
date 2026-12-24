use oxmotion_core::Filter;

use super::parser::{Parser, ValueError};
use super::shadow::lengths_and_color;

/// `none`, or functions such as `blur(4px) drop-shadow(0 2px 8px black)`.
///
/// Both blur lengths are standard deviations. That differs from `box-shadow`, whose blur
/// radius is twice the standard deviation.
pub(crate) fn filters(p: &mut Parser<'_>) -> Result<Vec<Filter>, ValueError> {
    if p.eat_keyword("none") {
        return Ok(Vec::new());
    }
    let mut filters = Vec::new();
    while !p.is_at_end() || filters.is_empty() {
        filters.push(filter(p)?);
    }
    Ok(filters)
}

/// The standard deviation of the blur in a `backdrop-filter`: `none`, or `blur(12px)`. 0 is no
/// blur.
pub(crate) fn backdrop_blur(p: &mut Parser<'_>) -> Result<f32, ValueError> {
    if p.eat_keyword("none") {
        return Ok(0.0);
    }
    let mut std_dev = 0.0_f32;
    let mut is_first = true;
    while !p.is_at_end() || is_first {
        let name = function(p)?;
        if !name.eq_ignore_ascii_case("blur") {
            return Err(ValueError::new(format!(
                "{name}() isn't supported here yet; a backdropFilter can only blur()"
            )));
        }
        // One blur after the other is the same as a single one with the sum of their variances.
        std_dev = std_dev.hypot(blur_radius(p)?);
        p.expect(')')?;
        is_first = false;
    }
    Ok(std_dev)
}

/// The name of the function that starts here.
fn function<'a>(p: &mut Parser<'a>) -> Result<&'a str, ValueError> {
    p.function()
        .ok_or_else(|| p.expected("a filter function such as blur(4px)"))
}

fn blur_radius(p: &mut Parser<'_>) -> Result<f32, ValueError> {
    let std_dev = p.px()?;
    if std_dev < 0.0 {
        return Err(ValueError::new("a blur radius can't be negative"));
    }
    Ok(std_dev)
}

fn filter(p: &mut Parser<'_>) -> Result<Filter, ValueError> {
    let name = function(p)?;
    let filter = match name.to_ascii_lowercase().as_str() {
        "blur" => Filter::Blur {
            std_dev: blur_radius(p)?,
        },
        "drop-shadow" => {
            let ([x, y, std_dev, _], color) = lengths_and_color(p, 3)?;
            Filter::DropShadow {
                x,
                y,
                std_dev,
                color,
            }
        }
        _ => {
            return Err(ValueError::new(format!(
                "{name}() isn't supported yet; use blur() or drop-shadow()"
            )));
        }
    };
    p.expect(')')?;
    Ok(filter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;
    use oxmotion_core::Color;

    #[test]
    fn reads_blur_and_drop_shadow_in_order() {
        assert_eq!(
            parse("blur(4px) drop-shadow(1px 2px 6px red)", filters),
            Ok(vec![
                Filter::Blur { std_dev: 4.0 },
                Filter::DropShadow {
                    x: 1.0,
                    y: 2.0,
                    std_dev: 6.0,
                    color: Color::rgba(255, 0, 0, 255),
                },
            ])
        );
        assert_eq!(parse("none", filters), Ok(vec![]));
    }

    #[test]
    fn a_backdrop_can_only_be_blurred() {
        assert_eq!(parse("none", backdrop_blur), Ok(0.0));
        assert_eq!(parse("blur(12px)", backdrop_blur), Ok(12.0));
        assert_eq!(parse("BLUR(3px) blur(4px)", backdrop_blur), Ok(5.0));
        let error = |text| parse(text, backdrop_blur).unwrap_err().to_string();
        assert_eq!(
            error("blur(20px) saturate(180%)"),
            "saturate() isn't supported here yet; a backdropFilter can only blur()"
        );
        assert_eq!(error("blur(-1px)"), "a blur radius can't be negative");
        assert_eq!(
            error("12px"),
            "expected a filter function such as blur(4px), found \"12px\" (character 1)"
        );
        assert_eq!(
            error(""),
            "expected a filter function such as blur(4px), found the end (character 1)"
        );
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |text| parse(text, filters).unwrap_err().to_string();
        assert_eq!(
            error("hueRotate(1.2)"),
            "hueRotate() isn't supported yet; use blur() or drop-shadow()"
        );
        assert_eq!(error("blur(-1px)"), "a blur radius can't be negative");
        // drop-shadow has no spread.
        assert_eq!(
            error("drop-shadow(1px 2px 3px 4px)"),
            "expected \")\", found \"4px\" (character 25)"
        );
    }
}

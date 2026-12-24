use oxmotion_core::{
    Color, Gradient, GradientKind, GradientStop, Mixing, Paint, Point, Rect, Spread,
};

use super::parser::{Length, Parser, Position, ValueError};

/// A CSS `background`: gradients on top of a colour.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Background {
    /// First on top, as in CSS.
    pub(crate) images: Vec<GradientImage>,
    pub(crate) color: Option<Color>,
}

/// A gradient whose geometry depends on the box it fills.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GradientImage {
    line: GradientLine,
    stops: Vec<ColorStop>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum GradientLine {
    /// Radians; 0 points up, and angles grow clockwise.
    Angle(f64),
    /// Towards a corner: -1 is left or top, 1 is right or bottom.
    Corner(f64, f64),
    Radial {
        circle: bool,
        size: RadialSize,
        center: Position,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RadialSize {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
    Fixed(Length, Length),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ColorStop {
    color: Color,
    at: Option<Length>,
}

/// `none`, a colour, or gradients separated by commas with an optional colour last.
pub(crate) fn background(p: &mut Parser<'_>) -> Result<Background, ValueError> {
    let mut background = Background::default();
    if p.eat_keyword("none") {
        return Ok(background);
    }
    loop {
        if let Some(color) = p.eat_color() {
            background.color = Some(color);
            return Ok(background);
        }
        background
            .images
            .push(gradient_image(p, "a colour or a gradient")?);
        // A colour may also share the last layer: `linear-gradient(…) red`.
        if !p.eat(',') {
            background.color = p.eat_color();
            return Ok(background);
        }
    }
}

/// `linear-gradient(…)` or `radial-gradient(…)`. `expected` names all that could be here.
pub(crate) fn gradient_image(
    p: &mut Parser<'_>,
    expected: &str,
) -> Result<GradientImage, ValueError> {
    let name = p.function().ok_or_else(|| p.expected(expected))?;
    let image = match name.to_ascii_lowercase().as_str() {
        "linear-gradient" => linear_gradient(p)?,
        "radial-gradient" => radial_gradient(p)?,
        _ => {
            return Err(ValueError::new(format!(
                "{name}() isn't supported; use a colour, linear-gradient() or radial-gradient()"
            )));
        }
    };
    p.expect(')')?;
    Ok(image)
}

fn linear_gradient(p: &mut Parser<'_>) -> Result<GradientImage, ValueError> {
    use std::f64::consts::{FRAC_PI_2, PI};
    let line = if p.is_at_number() {
        let angle = p.angle()?;
        p.expect(',')?;
        GradientLine::Angle(angle)
    } else if p.eat_keyword("to") {
        let position = p.position()?;
        p.expect(',')?;
        let side = |length| match length {
            Length::Percent(0.0) => Some(-1.0),
            Length::Percent(1.0) => Some(1.0),
            Length::Percent(0.5) => Some(0.0),
            _ => None,
        };
        match (side(position.x), side(position.y)) {
            (Some(0.0), Some(-1.0)) => GradientLine::Angle(0.0),
            (Some(1.0), Some(0.0)) => GradientLine::Angle(FRAC_PI_2),
            (Some(0.0), Some(1.0)) => GradientLine::Angle(PI),
            (Some(-1.0), Some(0.0)) => GradientLine::Angle(3.0 * FRAC_PI_2),
            (Some(x), Some(y)) if x != 0.0 && y != 0.0 => GradientLine::Corner(x, y),
            _ => {
                return Err(ValueError::new(
                    "a gradient direction is written like \"to right\" or \"to bottom left\"",
                ));
            }
        }
    } else {
        GradientLine::Angle(PI)
    };
    Ok(GradientImage {
        line,
        stops: color_stops(p)?,
    })
}

fn radial_gradient(p: &mut Parser<'_>) -> Result<GradientImage, ValueError> {
    let mut circle = None;
    let mut size = None;
    // How many lengths the size was written with; 0 for a keyword or no size.
    let mut lengths = 0;
    // At most one shape and one size, in either order.
    loop {
        let shape = if p.eat_keyword("circle") {
            Some(true)
        } else if p.eat_keyword("ellipse") {
            Some(false)
        } else {
            None
        };
        if let Some(shape) = shape {
            if circle.replace(shape).is_some() {
                return Err(ValueError::new("a radial gradient takes only one shape"));
            }
            continue;
        }
        let next = if p.is_at_number() {
            let x = radius(p)?;
            let y = p.is_at_number().then(|| radius(p)).transpose()?;
            lengths = 1 + usize::from(y.is_some());
            RadialSize::Fixed(x, y.unwrap_or(x))
        } else if let Ok(keyword) = p.keyword(&[
            ("closest-side", RadialSize::ClosestSide),
            ("closest-corner", RadialSize::ClosestCorner),
            ("farthest-side", RadialSize::FarthestSide),
            ("farthest-corner", RadialSize::FarthestCorner),
        ]) {
            keyword
        } else {
            break;
        };
        if size.replace(next).is_some() {
            return Err(ValueError::new("a radial gradient takes only one size"));
        }
    }
    // One length is the radius of a circle, two are the radii of an ellipse.
    match (lengths, circle, size) {
        (1, Some(false), _) => {
            return Err(ValueError::new("an ellipse needs two sizes, or none"));
        }
        (1, _, Some(RadialSize::Fixed(Length::Percent(_), _))) => {
            return Err(ValueError::new(
                "a circle's radius must be a length such as 50px, not a percentage",
            ));
        }
        (1, _, _) => circle = Some(true),
        (2, Some(true), _) => {
            return Err(ValueError::new("a circle takes only one size"));
        }
        _ => {}
    }
    let center = if p.eat_keyword("at") {
        Some(p.position()?)
    } else {
        None
    };
    if circle.is_some() || size.is_some() || center.is_some() {
        p.expect(',')?;
    }
    Ok(GradientImage {
        line: GradientLine::Radial {
            circle: circle.unwrap_or(false),
            size: size.unwrap_or(RadialSize::FarthestCorner),
            center: center.unwrap_or(Position::CENTER),
        },
        stops: color_stops(p)?,
    })
}

fn radius(p: &mut Parser<'_>) -> Result<Length, ValueError> {
    let radius = p.length()?;
    match radius {
        Length::Px(value) | Length::Percent(value) if value < 0.0 => Err(ValueError::new(
            "a radial gradient's radius can't be negative",
        )),
        _ => Ok(radius),
    }
}

/// Two or more stops. `red 10% 30%` counts as two.
fn color_stops(p: &mut Parser<'_>) -> Result<Vec<ColorStop>, ValueError> {
    let mut stops = Vec::new();
    for (color, first, second) in p.comma_separated(|p| {
        let color = p.color()?;
        let first = p.is_at_number().then(|| p.length()).transpose()?;
        let second = p.is_at_number().then(|| p.length()).transpose()?;
        Ok((color, first, second))
    })? {
        stops.push(ColorStop { color, at: first });
        if second.is_some() {
            stops.push(ColorStop { color, at: second });
        }
    }
    if stops.len() < 2 {
        return Err(ValueError::new("a gradient needs at least two colours"));
    }
    Ok(stops)
}

impl GradientImage {
    /// The gradient's geometry when it fills `rect`.
    pub(crate) fn resolve(&self, rect: Rect) -> Paint {
        let center = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        match self.line {
            GradientLine::Angle(angle) => {
                let (sin, cos) = angle.sin_cos();
                self.linear(rect, center, sin, -cos)
            }
            GradientLine::Corner(x, y) => {
                // The middle colour passes through the two other corners.
                let (dx, dy) = (x * rect.height, y * rect.width);
                let length = dx.hypot(dy).max(f64::MIN_POSITIVE);
                self.linear(rect, center, dx / length, dy / length)
            }
            GradientLine::Radial {
                circle,
                size,
                center,
            } => self.radial(rect, circle, size, center),
        }
    }

    /// `(dx, dy)` is the unit vector the gradient follows.
    fn linear(&self, rect: Rect, center: Point, dx: f64, dy: f64) -> Paint {
        let length = (rect.width * dx).abs() + (rect.height * dy).abs();
        // Only a path can have no room for it, such as a horizontal line for a gradient from top
        // to bottom. Then the last colour counts, as in SVG.
        if length < 1e-6 {
            return Paint::Solid(self.stops[self.stops.len() - 1].color);
        }
        let at = |offset: f64| {
            let distance = (offset - 0.5) * length;
            Point::new(center.x + dx * distance, center.y + dy * distance)
        };
        let offsets = self.offsets(length);
        // Stops may lie outside 0–100%, but display lists only allow 0 to 1. Moving the
        // ends to the outermost stops keeps every colour where it was.
        let low = offsets[0].min(0.0);
        let high = offsets[offsets.len() - 1].max(1.0);
        gradient(
            GradientKind::Linear {
                start: at(low),
                end: at(high),
            },
            offsets
                .iter()
                .map(|o| (o - low) / (high - low))
                .zip(self.stops.iter().map(|stop| stop.color)),
        )
    }

    fn radial(&self, rect: Rect, circle: bool, size: RadialSize, center: Position) -> Paint {
        let center_x = center.x.resolve(rect.width);
        let center_y = center.y.resolve(rect.height);
        let to_sides_x = [center_x.abs(), (rect.width - center_x).abs()];
        let to_sides_y = [center_y.abs(), (rect.height - center_y).abs()];
        let near = |d: [f64; 2]| d[0].min(d[1]);
        let far = |d: [f64; 2]| d[0].max(d[1]);
        // An ellipse through a corner keeps the proportions of the ellipse that touches
        // the matching sides.
        let through_corner = |x: f64, y: f64| {
            if circle {
                let radius = x.hypot(y);
                (radius, radius)
            } else {
                (x * std::f64::consts::SQRT_2, y * std::f64::consts::SQRT_2)
            }
        };
        let (radius_x, radius_y) = match size {
            RadialSize::ClosestSide if circle => {
                let radius = near(to_sides_x).min(near(to_sides_y));
                (radius, radius)
            }
            RadialSize::FarthestSide if circle => {
                let radius = far(to_sides_x).max(far(to_sides_y));
                (radius, radius)
            }
            RadialSize::ClosestSide => (near(to_sides_x), near(to_sides_y)),
            RadialSize::FarthestSide => (far(to_sides_x), far(to_sides_y)),
            RadialSize::ClosestCorner => through_corner(near(to_sides_x), near(to_sides_y)),
            RadialSize::FarthestCorner => through_corner(far(to_sides_x), far(to_sides_y)),
            RadialSize::Fixed(x, y) => (x.resolve(rect.width), y.resolve(rect.height)),
        };
        // A radius of 0 would divide by 0; this one paints only the last colour.
        let [radius_x, radius_y] = [radius_x, radius_y].map(|r| r.max(1e-3));
        let mut stops: Vec<(f64, Color)> = self
            .offsets(radius_x)
            .into_iter()
            .zip(self.stops.iter().map(|stop| stop.color))
            .collect();
        // Nothing is nearer than the centre, so the part of the ramp before 0 is cut off
        // there, leaving the colour the ramp has at 0.
        let below = stops.partition_point(|&(offset, _)| offset < 0.0);
        if below == stops.len() {
            return Paint::Solid(stops[below - 1].1);
        }
        if below > 0 {
            let ((from, inner), (to, outer)) = (stops[below - 1], stops[below]);
            let at_center = mix(inner, outer, -from / (to - from));
            stops.splice(..below, [(0.0, at_center)]);
        }
        let high = stops[stops.len() - 1].0.max(1.0);
        gradient(
            GradientKind::Radial {
                center: Point::new(rect.x + center_x, rect.y + center_y),
                radius_x: radius_x * high,
                radius_y: radius_y * high,
            },
            stops
                .into_iter()
                .map(|(offset, color)| (offset / high, color)),
        )
    }

    /// Each stop's position as a fraction of `length` pixels, in ascending order.
    fn offsets(&self, length: f64) -> Vec<f64> {
        let last = self.stops.len() - 1;
        let mut known: Vec<Option<f64>> = self
            .stops
            .iter()
            .map(|stop| {
                stop.at.map(|at| match at {
                    Length::Percent(fraction) => f64::from(fraction),
                    Length::Px(px) => f64::from(px) / length.max(1e-3),
                })
            })
            .collect();
        known[0].get_or_insert(0.0);
        known[last].get_or_insert(1.0);
        // A stop can't come before an earlier one.
        let mut highest = f64::NEG_INFINITY;
        for offset in known.iter_mut().flatten() {
            highest = highest.max(*offset);
            *offset = highest;
        }
        // Stops without a position are spread evenly between their neighbours.
        let mut offsets = Vec::with_capacity(known.len());
        let mut previous = (0, 0.0);
        for (index, offset) in known.iter().enumerate() {
            let Some(offset) = *offset else { continue };
            let (start, from) = previous;
            for missing in start + 1..index {
                let share = (missing - start) as f64 / (index - start) as f64;
                offsets.push(from + (offset - from) * share);
            }
            offsets.push(offset);
            previous = (index, offset);
        }
        offsets
    }
}

fn gradient(kind: GradientKind, stops: impl Iterator<Item = (f64, Color)>) -> Paint {
    let stops = stops
        .map(|(offset, color)| GradientStop {
            offset: offset as f32,
            color,
        })
        .collect();
    Paint::Gradient(Gradient {
        kind,
        stops,
        spread: Spread::Pad,
        mixing: Mixing::Premultiplied,
    })
}

/// The colour `share` of the way from `from` to `to`, mixed in premultiplied sRGB as
/// the renderer does between stops.
fn mix(from: Color, to: Color, share: f64) -> Color {
    let lerp = |a: f64, b: f64| a + (b - a) * share;
    let (from_alpha, to_alpha) = (f64::from(from.a), f64::from(to.a));
    let alpha = lerp(from_alpha, to_alpha);
    let channel = |a: u8, b: u8| {
        let premultiplied = lerp(f64::from(a) * from_alpha, f64::from(b) * to_alpha);
        // Fully transparent has no colour; the cast turns 0 / 0 into 0.
        (premultiplied / alpha).round() as u8
    };
    Color::rgba(
        channel(from.r, to.r),
        channel(from.g, to.g),
        channel(from.b, to.b),
        alpha.round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    /// The paints of `text` on `rect`, top layer first, as a display list prints them.
    fn paints(text: &str, rect: Rect) -> Vec<String> {
        let background = parse(text, background).unwrap();
        let images = background.images.iter().map(|i| i.resolve(rect));
        let color = background.color.map(Paint::Solid);
        images.chain(color).map(|p| p.to_string()).collect()
    }

    fn paint(text: &str) -> String {
        let paints = paints(text, Rect::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(paints.len(), 1, "{text}");
        paints.into_iter().next().unwrap()
    }

    #[test]
    fn linear_gradients_follow_the_css_gradient_line() {
        for (text, expected) in [
            (
                "linear-gradient(red, blue)",
                "linear(100 0 to 100 100, #ff0000 0, #0000ff 1)",
            ),
            (
                "linear-gradient(90deg, red, blue)",
                "linear(0 50 to 200 50, #ff0000 0, #0000ff 1)",
            ),
            (
                "linear-gradient(to left, red, blue)",
                "linear(200 50 to 0 50, #ff0000 0, #0000ff 1)",
            ),
            // 45deg reaches the corners: the line is (200 + 100) · sin 45° long.
            (
                "linear-gradient(45deg, red, blue)",
                "linear(25 125 to 175 -25, #ff0000 0, #0000ff 1)",
            ),
            // The middle colour runs from the top-left to the bottom-right corner.
            (
                "linear-gradient(to top right, red, blue)",
                "linear(60 130 to 140 -30, #ff0000 0, #0000ff 1)",
            ),
        ] {
            assert_eq!(paint(text), expected, "{text}");
        }
    }

    #[test]
    fn stops_are_placed_the_css_way() {
        for (stops, expected) in [
            ("red, lime, blue", "#ff0000 0, #00ff00 0.5, #0000ff 1"),
            (
                "red 20%, lime, blue 60%",
                "#ff0000 0.2, #00ff00 0.4, #0000ff 0.6",
            ),
            ("red 50px, blue 100px", "#ff0000 0.25, #0000ff 0.5"),
            (
                "red 0% 50%, blue 50% 100%",
                "#ff0000 0, #ff0000 0.5, #0000ff 0.5, #0000ff 1",
            ),
            // blue can't come before red.
            ("red 60%, blue 20%", "#ff0000 0.6, #0000ff 0.6"),
        ] {
            assert_eq!(
                paint(&format!("linear-gradient(90deg, {stops})")),
                format!("linear(0 50 to 200 50, {expected})"),
                "{stops}"
            );
        }
    }

    #[test]
    fn stops_outside_the_box_move_the_ends_instead() {
        assert_eq!(
            paint("linear-gradient(90deg, red -50%, blue 150%)"),
            "linear(-100 50 to 300 50, #ff0000 0, #0000ff 1)"
        );
        assert_eq!(
            paint("radial-gradient(circle 10px, red, blue 200%)"),
            "radial(20x20 at 100 50, #ff0000 0, #0000ff 1)"
        );
    }

    #[test]
    fn radial_gradients_support_every_size() {
        for (shape, expected) in [
            ("", "141.42x70.71 at 100 50"),
            ("circle, ", "111.8x111.8 at 100 50"),
            ("closest-side, ", "100x50 at 100 50"),
            ("circle closest-side, ", "50x50 at 100 50"),
            ("circle farthest-side at left, ", "200x200 at 0 50"),
            ("closest-corner circle at 30px 40px, ", "50x50 at 30 40"),
            ("30px, ", "30x30 at 100 50"),
            ("50% 20px at top left, ", "100x20 at 0 0"),
        ] {
            assert_eq!(
                paint(&format!("radial-gradient({shape}red, blue)")),
                format!("radial({expected}, #ff0000 0, #0000ff 1)"),
                "{shape}"
            );
        }
    }

    #[test]
    fn radial_stops_before_the_centre_keep_the_ramp() {
        for (stops, expected) in [
            ("red -50%, blue 50%", "#800080 0, #0000ff 0.5"),
            (
                "lime -100%, red -50%, blue 50%, lime",
                "#800080 0, #0000ff 0.5, #00ff00 1",
            ),
            // Premultiplied: the transparent red adds no red.
            (
                "rgba(255, 0, 0, 0) -50%, blue 50%",
                "#0000ff80 0, #0000ff 0.5",
            ),
        ] {
            assert_eq!(
                paint(&format!("radial-gradient(circle 10px, {stops})")),
                format!("radial(10x10 at 100 50, {expected})"),
                "{stops}"
            );
        }
        assert_eq!(paint("radial-gradient(red -50%, blue -10%)"), "#0000ff");
    }

    #[test]
    fn rejects_the_shapes_and_sizes_css_rejects() {
        for (shape, expected) in [
            ("circle ellipse", "a radial gradient takes only one shape"),
            ("circle circle", "a radial gradient takes only one shape"),
            (
                "closest-side farthest-side",
                "a radial gradient takes only one size",
            ),
            ("10px circle 20px", "a radial gradient takes only one size"),
            (
                "circle closest-side 10px",
                "a radial gradient takes only one size",
            ),
            ("-10px", "a radial gradient's radius can't be negative"),
            ("10px -5%", "a radial gradient's radius can't be negative"),
            (
                "50%",
                "a circle's radius must be a length such as 50px, not a percentage",
            ),
            (
                "circle 50%",
                "a circle's radius must be a length such as 50px, not a percentage",
            ),
            ("ellipse 10px", "an ellipse needs two sizes, or none"),
            ("10px ellipse", "an ellipse needs two sizes, or none"),
            ("circle 10px 20px", "a circle takes only one size"),
            ("10px 20px circle", "a circle takes only one size"),
        ] {
            let text = format!("radial-gradient({shape}, red, blue)");
            assert_eq!(
                parse(&text, background).unwrap_err().to_string(),
                expected,
                "{shape}"
            );
        }
    }

    #[test]
    fn gradients_stack_on_a_colour() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let layers = paints(
            "radial-gradient(red, transparent), linear-gradient(red, blue), #123456",
            rect,
        );
        assert_eq!(layers.len(), 3);
        assert!(layers[0].starts_with("radial("));
        assert_eq!(layers[2], "#123456");
        assert_eq!(paints("none", rect), Vec::<String>::new());
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |text| parse(text, background).unwrap_err().to_string();
        assert_eq!(
            error("url(a.png)"),
            "url() isn't supported; use a colour, linear-gradient() or radial-gradient()"
        );
        assert_eq!(
            error("Conic-Gradient(red, blue)"),
            "Conic-Gradient() isn't supported; use a colour, linear-gradient() or radial-gradient()"
        );
        assert_eq!(
            error("linear-gradient(135deg, #0f172a)"),
            "a gradient needs at least two colours"
        );
        assert_eq!(
            error("linear-gradient(135, red, blue)"),
            "expected an angle such as 45deg, found \"135\" (character 17)"
        );
        assert_eq!(
            error("linear-gradient(red, blu)"),
            "expected a colour such as #7c5cff or white, found \"blu\" (character 22)"
        );
        assert_eq!(
            error("whte"),
            "expected a colour or a gradient, found \"whte\" (character 1)"
        );
    }
}

//! Colours and gradients of SVG files.

use oxmotion_core::kurbo::{Affine, Point as Position, Vec2};
use oxmotion_core::{Color, Gradient, GradientKind, GradientStop, Mixing, Paint, Point, Spread};

use super::reader::transform;

/// A gradient, or `None` if there is nothing to see of it.
pub(super) fn gradient(paint: &usvg::Paint) -> Option<Paint> {
    let (kind, base): (_, &usvg::BaseGradient) = match paint {
        usvg::Paint::LinearGradient(linear) => {
            let from = Position::new(linear.x1().into(), linear.y1().into());
            let to = Position::new(linear.x2().into(), linear.y2().into());
            if from == to {
                // As in browsers, everything is after its end.
                let last = linear.stops().last()?;
                return Some(Paint::Solid(color(last)));
            }
            let place = Affine::new(transform(linear.transform()).0);
            (distorted(from, to, place)?, linear)
        }
        usvg::Paint::RadialGradient(radial) => {
            let circle = |x: f32, y: f32, r: f32| (Point::new(x.into(), y.into()), r.into());
            let kind = GradientKind::Circles {
                from: circle(radial.fx(), radial.fy(), radial.fr().get()),
                to: circle(radial.cx(), radial.cy(), radial.r().get()),
                place: transform(radial.transform()),
            };
            (kind, radial)
        }
        _ => return None,
    };
    let stops = base.stops().iter().map(|stop| GradientStop {
        offset: stop.offset().get(),
        color: color(stop),
    });
    Some(Paint::Gradient(Gradient {
        kind,
        stops: stops.collect(),
        spread: match base.spread_method() {
            usvg::SpreadMethod::Pad => Spread::Pad,
            usvg::SpreadMethod::Reflect => Spread::Reflect,
            usvg::SpreadMethod::Repeat => Spread::Repeat,
        },
        mixing: Mixing::Separate,
    }))
}

fn color(stop: &usvg::Stop) -> Color {
    let c = stop.color();
    let opaque = Color::rgba(c.red, c.green, c.blue, 255);
    faded(opaque, stop.opacity().get())
}

/// The linear gradient that looks like the one between these points with a transform.
///
/// The lines of one colour are at a right angle to the line between the points, but not any more
/// once the gradient is distorted. So moving both points isn't enough.
fn distorted(from: Position, to: Position, place: Affine) -> Option<GradientKind> {
    let line = to - from;
    let [a, b, c, d, ..] = place.as_coeffs();
    let determinant = a * d - b * c;
    // How fast the offset grows along x and y, after the transform.
    let slope = line / line.hypot2();
    let slope = Vec2::new(d * slope.x - b * slope.y, a * slope.y - c * slope.x) / determinant;
    let start = place * from;
    let end = start + slope / slope.hypot2();
    (start.is_finite() && end.is_finite()).then_some(GradientKind::Linear {
        start: Point::new(start.x, start.y),
        end: Point::new(end.x, end.y),
    })
}

/// Makes a paint more transparent. Images stay as they are, which returns `false`.
pub(super) fn with_opacity(paint: &mut Paint, opacity: f32) -> bool {
    match paint {
        Paint::Solid(color) => *color = faded(*color, opacity),
        Paint::Gradient(gradient) => {
            for stop in &mut gradient.stops {
                stop.color = faded(stop.color, opacity);
            }
        }
        Paint::Image(_) => return false,
    }
    true
}

/// The colour with its opacity multiplied by `opacity`.
pub(super) fn faded(color: Color, opacity: f32) -> Color {
    Color {
        a: (f32::from(color.a) * opacity).round() as u8,
        ..color
    }
}

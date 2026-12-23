//! Display-list types in vello's vocabulary.

use std::borrow::Cow;
use std::sync::Arc;

use oxmotion_core::{
    BlendMode, Color, FillRule, Filter, FontData, Gradient, GradientKind, Mixing, RoundedRect,
    Shape, Spread, Transform,
};
use vello_common::color::{AlphaColor, Srgb};
use vello_common::filter_effects::{self, EdgeMode, FilterGraph, FilterPrimitive};
use vello_common::kurbo::{Affine, BezPath, Point, Rect, Vec2};
use vello_common::peniko::{self, Blob, ColorStop, Extend, Fill, InterpolationAlphaSpace, Mix};

/// How far a Bézier curve's control points lie along the tangents when it stands in for
/// a quarter of an ellipse: 4/3 · (√2 − 1).
const KAPPA: f64 = 0.552_284_749_830_793_4;

pub(crate) fn affine(transform: &Transform) -> Affine {
    Affine::new(transform.0)
}

pub(crate) fn color(c: Color) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

pub(crate) fn rect(rounded: &RoundedRect) -> Rect {
    let r = &rounded.rect;
    Rect::new(r.x, r.y, r.right(), r.bottom())
}

/// The outline of a shape. It must be filled with the shape's `fill_rule`.
pub(crate) fn outline(shape: &Shape) -> Cow<'_, BezPath> {
    Cow::Owned(match shape {
        Shape::Path(path) => return Cow::Borrowed(&path.outline),
        Shape::Rounded(outer) => rounded(outer),
        Shape::Ring { outer, inner } => without(rounded(outer), inner),
        Shape::Polygon(points) => {
            let mut path = BezPath::new();
            for (i, p) in points.iter().enumerate() {
                if i == 0 {
                    path.move_to((p.x, p.y));
                } else {
                    path.line_to((p.x, p.y));
                }
            }
            path.close_path();
            path
        }
    })
}

pub(crate) fn fill_rule(shape: &Shape) -> Fill {
    match shape {
        Shape::Path(path) if path.rule == FillRule::EvenOdd => Fill::EvenOdd,
        _ => Fill::NonZero,
    }
}

/// A clockwise path with a hole in it.
///
/// The hole runs the other way round, so where its edge lies on the path's edge the two
/// cancel out exactly. The even-odd rule would leave a faint line there, because it sees
/// a half-covered pixel twice.
pub(crate) fn without(mut path: BezPath, hole: &RoundedRect) -> BezPath {
    if !hole.rect.is_empty() {
        path.extend(rounded(hole).reverse_subpaths());
    }
    path
}

/// A rounded rectangle, clockwise.
pub(crate) fn rounded(shape: &RoundedRect) -> BezPath {
    let r = &shape.rect;
    let (left, top, right, bottom) = (r.x, r.y, r.right(), r.bottom());
    let [tl, tr, br, bl] = shape.radii;
    // Where each curve starts, the corner it cuts off, and where it ends.
    let corners = [
        ((left, top + tl.y), (left, top), (left + tl.x, top)),
        ((right - tr.x, top), (right, top), (right, top + tr.y)),
        (
            (right, bottom - br.y),
            (right, bottom),
            (right - br.x, bottom),
        ),
        ((left + bl.x, bottom), (left, bottom), (left, bottom - bl.y)),
    ];
    let mut path = BezPath::new();
    for (i, (from, corner, to)) in corners.into_iter().enumerate() {
        if i == 0 {
            path.move_to(from);
        } else {
            path.line_to(from);
        }
        if from != to {
            let control = |p: (f64, f64)| {
                (
                    p.0 + (corner.0 - p.0) * KAPPA,
                    p.1 + (corner.1 - p.1) * KAPPA,
                )
            };
            path.curve_to(control(from), control(to), to);
        }
    }
    path.close_path();
    path
}

/// The gradient, and the transform that turns its circle into the right ellipse.
pub(crate) fn gradient(gradient: &Gradient) -> (peniko::Gradient, Affine) {
    let stops: Vec<ColorStop> = gradient
        .stops
        .iter()
        .map(|stop| ColorStop::from((stop.offset, color(stop.color))))
        .collect();
    let (geometry, transform) = match gradient.kind {
        GradientKind::Linear { start, end } => (
            peniko::Gradient::new_linear((start.x, start.y), (end.x, end.y)),
            Affine::IDENTITY,
        ),
        GradientKind::Radial {
            center,
            radius_x,
            radius_y,
        } => (
            peniko::Gradient::new_radial((0.0, 0.0), radius_x as f32),
            Affine::translate((center.x, center.y))
                * Affine::scale_non_uniform(1.0, radius_y / radius_x),
        ),
        GradientKind::Circles { from, to, place } => {
            let ((c0, r0), (c1, r1)) = (from, to);
            let circles = peniko::Gradient::new_two_point_radial(
                (c0.x, c0.y),
                r0 as f32,
                (c1.x, c1.y),
                r1 as f32,
            );
            (circles, affine(&place))
        }
    };
    let extend = match gradient.spread {
        Spread::Pad => Extend::Pad,
        Spread::Reflect => Extend::Reflect,
        Spread::Repeat => Extend::Repeat,
    };
    let alpha = match gradient.mixing {
        Mixing::Premultiplied => InterpolationAlphaSpace::Premultiplied,
        Mixing::Separate => InterpolationAlphaSpace::Unpremultiplied,
    };
    let gradient = geometry
        .with_stops(stops.as_slice())
        .with_extend(extend)
        .with_interpolation_alpha_space(alpha);
    (gradient, transform)
}

pub(crate) fn font(font: &FontData) -> peniko::FontData {
    // Keeping the id lets vello find the glyphs it already prepared.
    let blob = Blob::from_raw_parts(font.bytes.clone(), font.id);
    peniko::FontData::new(blob, font.index)
}

/// The filter for a layer with this transform.
///
/// vello blurs a drop shadow by the same deviation on both axes. If the transform scales
/// them differently, that is the average of the two.
pub(crate) fn filter(filter: Filter, transform: Affine) -> filter_effects::Filter {
    // Only deviations above 0 blur. If the square of one is infinite, vello hangs or doesn't
    // blur.
    let deviation = |std_dev: f32| if std_dev > 0.0 { std_dev.min(1e9) } else { 0.0 };
    let mut graph = FilterGraph::new();
    match filter {
        Filter::Blur { std_dev } => {
            let blur = FilterPrimitive::gaussian_blur(deviation(std_dev), EdgeMode::None);
            graph.add(blur, None);
        }
        Filter::DropShadow {
            x,
            y,
            std_dev,
            color: c,
        } => {
            // vello moves the shadow first and blurs it second, in a bitmap that ends too
            // early on the side the shadow moves to: what is moved out of it is missing in
            // the blur. vello also leaves a shadow where it was if it should move left or up
            // by more than the size of the bitmap. Moving everything the other way and back
            // again doesn't change the picture, but makes vello's bitmap large enough.
            //
            // Sharp shadows that move right or down are fine without. They don't get it,
            // because it makes the filter reach three times as far as the shadow moves, and
            // `push_filter` limits that.
            let (x, y, offset) = whole_pixels(x, y, transform);
            if std_dev > 0.0 || offset.x < 0.0 || offset.y < 0.0 {
                graph.add(FilterPrimitive::Offset { dx: -x, dy: -y }, None);
                graph.add(FilterPrimitive::Offset { dx: x, dy: y }, None);
            }
            let shadow = FilterPrimitive::DropShadow {
                dx: x,
                dy: y,
                std_deviation: deviation(std_dev),
                color: color(c),
                edge_mode: EdgeMode::None,
            };
            graph.add(shadow, None);
        }
    }
    filter_effects::Filter {
        graph: Arc::new(graph),
    }
}

/// An offset that moves by whole pixels under this transform, and what it is in pixels.
///
/// vello moves by whole pixels anyway, but halves go up on the GPU and away from zero on the
/// CPU. An offset and its opposite would then not cancel out on the GPU. This rounds like the
/// CPU for both.
fn whole_pixels(x: f32, y: f32, transform: Affine) -> (f32, f32, Point) {
    let transform = transform.with_translation(Vec2::ZERO);
    let round = |pixels: f64| f64::from((pixels as f32).round());
    let offset = transform * Point::new(x.into(), y.into());
    let offset = Point::new(round(offset.x), round(offset.y));
    let back = transform.inverse() * offset;
    if back.is_finite() {
        (back.x as f32, back.y as f32, offset)
    } else {
        // The transform makes everything flat, so nothing is drawn.
        (x, y, offset)
    }
}

pub(crate) fn blend(mode: BlendMode) -> peniko::BlendMode {
    let mix = match mode {
        BlendMode::Normal => Mix::Normal,
        BlendMode::Multiply => Mix::Multiply,
        BlendMode::Screen => Mix::Screen,
        BlendMode::Overlay => Mix::Overlay,
        BlendMode::Darken => Mix::Darken,
        BlendMode::Lighten => Mix::Lighten,
        BlendMode::ColorDodge => Mix::ColorDodge,
        BlendMode::ColorBurn => Mix::ColorBurn,
        BlendMode::HardLight => Mix::HardLight,
        BlendMode::SoftLight => Mix::SoftLight,
        BlendMode::Difference => Mix::Difference,
        BlendMode::Exclusion => Mix::Exclusion,
        BlendMode::Hue => Mix::Hue,
        BlendMode::Saturation => Mix::Saturation,
        BlendMode::Color => Mix::Color,
        BlendMode::Luminosity => Mix::Luminosity,
    };
    mix.into()
}

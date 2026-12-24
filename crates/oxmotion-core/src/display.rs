use std::fmt::{self, Write as _};
use std::sync::Arc;

use kurbo::{BezPath, Stroke};

use crate::geometry::short;
use crate::path::{outline_text, stroke_text};
use crate::{FontData, Image, Path, Point, RoundedRect, Transform};

/// An sRGB colour, not premultiplied, 8 bits per channel as in CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgba(0, 0, 0, 255);
    pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color { r, g, b, a }
    }

    /// The CSS colour at the start of `text`, and how many bytes long it is. It can be hex,
    /// a function such as `rgb()` or `hsl()`, or a name.
    pub fn parse_prefix(text: &str) -> Option<(Self, usize)> {
        let (length, color) = color::parse_color_prefix(text).ok()?;
        let c = color.to_alpha_color::<color::Srgb>().to_rgba8();
        Some((Color::rgba(c.r, c.g, c.b, c.a), length))
    }

    /// The CSS colour that `text` consists of.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (color, length) = Self::parse_prefix(text)?;
        (length == text.len()).then_some(color)
    }
}

/// `#rrggbb`, or `#rrggbbaa` when it isn't opaque.
impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)?;
        if self.a != 255 {
            write!(f, "{:02x}", self.a)?;
        }
        Ok(())
    }
}

/// A colour at a position along a gradient. Offsets are between 0 and 1, ascending.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientKind {
    /// Offset 0 is at `start` and offset 1 at `end`.
    Linear { start: Point, end: Point },
    /// Offset 0 is at `center` and offset 1 on the ellipse with these radii.
    Radial {
        center: Point,
        radius_x: f64,
        radius_y: f64,
    },
    /// Offset 0 is on the first circle and offset 1 on the second one, as in SVG. `place` then
    /// moves, turns or distorts the whole gradient.
    Circles {
        from: (Point, f64),
        to: (Point, f64),
        place: Transform,
    },
}

/// What a gradient looks like before its first and after its last stop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Spread {
    /// The first and last colours continue.
    #[default]
    Pad,
    /// It runs back and forth.
    Reflect,
    /// It starts again.
    Repeat,
}

/// How a gradient mixes colours that differ in their opacity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mixing {
    /// The more opaque one counts more, as in CSS.
    #[default]
    Premultiplied,
    /// Colour and opacity change independently, as in SVG.
    Separate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
    pub spread: Spread,
    pub mixing: Mixing,
}

/// A picture. Outside of it, its outermost pixels continue.
#[derive(Debug, Clone)]
pub struct ImagePaint {
    pub image: Arc<Image>,
    /// Where it is: from its pixels to the coordinates of what it paints.
    pub place: Transform,
}

impl PartialEq for ImagePaint {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image) && self.place == other.place
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Gradient(Gradient),
    Image(ImagePaint),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Rounded(RoundedRect),
    /// What is inside `outer` but not inside `inner`.
    Ring {
        outer: RoundedRect,
        inner: RoundedRect,
    },
    Polygon(Vec<Point>),
    Path(Path),
}

/// A glyph of a font, at the position of its origin on the baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// Glyphs that share a font, a size and a colour.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub font: FontData,
    pub size: f32,
    /// A variable font's settings: one normalised F2Dot14 value per axis.
    pub variations: Arc<[i16]>,
    /// Draw thicker strokes, because the family has no bold font.
    pub synthetic_bold: bool,
    /// Slant the glyphs by this many degrees, because the family has no italic font.
    pub synthetic_slant: Option<f32>,
    pub color: Color,
    pub glyphs: Vec<Glyph>,
    /// The text the glyphs came from, for snapshots and debugging.
    pub text: String,
}

/// CSS `mix-blend-mode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

/// Lengths are in the units of the layer's own transform: `scale(2)` doubles a blur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filter {
    Blur {
        std_dev: f32,
    },
    DropShadow {
        x: f32,
        y: f32,
        std_dev: f32,
        color: Color,
    },
}

/// What happens to everything drawn between a `Push` and its `Pop`.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    /// Draws the content as one group, then blends the group with what is below it.
    Group { opacity: f32, blend: BlendMode },
    /// Draws the content as one group, then filters the group.
    Filter(Filter),
    /// Hides what is outside the shape. It doesn't make a group: blend modes inside
    /// still see what is below.
    Clip(Shape),
    /// Draws the content as one group, but only to see where it is: in the group around it,
    /// what was drawn so far stays visible there, and vanishes everywhere else. Where the
    /// content is half transparent, half of it stays.
    Mask,
    /// The opposite of `Mask`: what was drawn so far vanishes where the content is.
    Erase,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisplayItem {
    Fill {
        shape: Shape,
        paint: Paint,
        transform: Transform,
    },
    /// Draws along an outline. The transform scales the width of the line, too.
    Stroke {
        outline: Arc<BezPath>,
        stroke: Stroke,
        paint: Paint,
        transform: Transform,
    },
    /// A blurred `shape`, drawn only outside `cutout` (the box that casts the shadow).
    Shadow {
        shape: RoundedRect,
        std_dev: f32,
        color: Color,
        cutout: RoundedRect,
        transform: Transform,
    },
    Glyphs {
        run: GlyphRun,
        transform: Transform,
    },
    /// What is behind `shape`, blurred, as through frosted glass: CSS `backdrop-filter`. The blur
    /// looks only at what is inside the shape's rectangle, which continues as in a mirror.
    ///
    /// What is behind is everything drawn so far, as if the layers around it were fully visible.
    /// It starts at the nearest layer that blends or masks, if there is one.
    Backdrop {
        shape: RoundedRect,
        std_dev: f32,
        /// How many of the innermost open layers belong to the element itself. They change how
        /// the glass looks, but not what is behind it. Nothing else was drawn in them yet.
        own_layers: usize,
        transform: Transform,
    },
    Push {
        layer: Layer,
        transform: Transform,
    },
    Pop,
}

impl DisplayItem {
    /// The same item in the coordinates outside of `outer`.
    pub fn inside(&self, outer: &Transform) -> Self {
        let mut item = self.clone();
        match &mut item {
            DisplayItem::Fill { transform, .. }
            | DisplayItem::Stroke { transform, .. }
            | DisplayItem::Shadow { transform, .. }
            | DisplayItem::Glyphs { transform, .. }
            | DisplayItem::Backdrop { transform, .. }
            | DisplayItem::Push { transform, .. } => *transform = outer.then_inner(transform),
            DisplayItem::Pop => {}
        }
        item
    }
}

/// Everything one frame draws, in paint order. It doesn't depend on a rendering
/// backend, and it knows nothing about time. Positions are in frame pixels, before each
/// item's own `transform`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayList {
    pub width: u32,
    pub height: u32,
    pub items: Vec<DisplayItem>,
}

impl DisplayList {
    /// A readable, stable text form used by snapshot tests and debugging. Numbers are
    /// rounded to 2 decimals, and identity transforms aren't printed:
    ///
    /// ```text
    /// frame 200x100
    /// fill 0 0 200x100  #0f172a
    /// push group opacity=0.5
    ///   text "Hello"  x=12 y=48.5  size=32  #ffffff
    /// pop
    /// ```
    pub fn to_text(&self) -> String {
        let mut out = format!("frame {}x{}\n", self.width, self.height);
        let mut depth = 0usize;
        for item in &self.items {
            if matches!(item, DisplayItem::Pop) {
                depth = depth.saturating_sub(1);
            }
            let indent = "  ".repeat(depth);
            let transform = match item {
                DisplayItem::Fill {
                    shape,
                    paint,
                    transform,
                } => {
                    let _ = write!(out, "{indent}fill {shape}  {paint}");
                    transform
                }
                DisplayItem::Stroke {
                    outline,
                    stroke,
                    paint,
                    transform,
                } => {
                    let (outline, stroke) = (outline_text(outline), stroke_text(stroke));
                    let _ = write!(out, "{indent}stroke path({outline})  {stroke}  {paint}");
                    transform
                }
                DisplayItem::Shadow {
                    shape,
                    std_dev,
                    color,
                    cutout,
                    transform,
                } => {
                    let blur = short(f64::from(*std_dev));
                    let _ = write!(
                        out,
                        "{indent}shadow {shape}  blur={blur}  {color}  outside {cutout}"
                    );
                    transform
                }
                DisplayItem::Glyphs { run, transform } => {
                    let _ = write!(out, "{indent}{run}");
                    transform
                }
                DisplayItem::Backdrop {
                    shape,
                    std_dev,
                    own_layers,
                    transform,
                } => {
                    let blur = short(f64::from(*std_dev));
                    let _ = write!(out, "{indent}backdrop {shape}  blur={blur}");
                    if *own_layers > 0 {
                        let _ = write!(out, "  own-layers={own_layers}");
                    }
                    transform
                }
                DisplayItem::Push { layer, transform } => {
                    let _ = write!(out, "{indent}push {layer}");
                    depth += 1;
                    transform
                }
                DisplayItem::Pop => {
                    let _ = write!(out, "{indent}pop");
                    &Transform::IDENTITY
                }
            };
            if *transform != Transform::IDENTITY {
                let _ = write!(out, "  {transform}");
            }
            out.push('\n');
        }
        out
    }
}

impl Shape {
    /// About how many lines and curves it has.
    pub(crate) fn elements(&self) -> usize {
        match self {
            Shape::Rounded(_) => 0,
            Shape::Ring { .. } => 0,
            Shape::Polygon(points) => points.len(),
            Shape::Path(path) => path.outline.elements().len(),
        }
    }
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Shape::Rounded(rect) => write!(f, "{rect}"),
            Shape::Ring { outer, inner } => write!(f, "ring({outer} minus {inner})"),
            Shape::Path(path) => write!(f, "{path}"),
            Shape::Polygon(points) => {
                let points: Vec<String> = points
                    .iter()
                    .map(|p| format!("{} {}", short(p.x), short(p.y)))
                    .collect();
                write!(f, "polygon({})", points.join(", "))
            }
        }
    }
}

impl fmt::Display for Paint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gradient = match self {
            Paint::Solid(color) => return write!(f, "{color}"),
            Paint::Gradient(gradient) => gradient,
            Paint::Image(ImagePaint { image, place }) => {
                return write!(f, "image({image} {place})");
            }
        };
        match gradient.kind {
            GradientKind::Linear { start, end } => write!(
                f,
                "linear({} {} to {} {}",
                short(start.x),
                short(start.y),
                short(end.x),
                short(end.y)
            )?,
            GradientKind::Radial {
                center,
                radius_x,
                radius_y,
            } => write!(
                f,
                "radial({}x{} at {} {}",
                short(radius_x),
                short(radius_y),
                short(center.x),
                short(center.y)
            )?,
            GradientKind::Circles { from, to, place } => {
                let circle = |(center, radius): (Point, f64)| {
                    let [x, y, r] = [center.x, center.y, radius].map(short);
                    format!("{r} at {x} {y}")
                };
                write!(f, "circles({} to {}", circle(from), circle(to))?;
                if place != Transform::IDENTITY {
                    write!(f, " {place}")?;
                }
            }
        }
        match gradient.spread {
            Spread::Pad => {}
            Spread::Reflect => write!(f, ", reflect")?,
            Spread::Repeat => write!(f, ", repeat")?,
        }
        for stop in &gradient.stops {
            write!(f, ", {} {}", stop.color, short(f64::from(stop.offset)))?;
        }
        write!(f, ")")
    }
}

impl fmt::Display for GlyphRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "text {:?}", self.text)?;
        if let Some(first) = self.glyphs.first() {
            let [x, y] = [first.x, first.y].map(|v| short(f64::from(v)));
            write!(f, "  x={x} y={y}")?;
        }
        write!(f, "  size={}  {}", short(f64::from(self.size)), self.color)?;
        if self.synthetic_bold {
            write!(f, "  synthetic-bold")?;
        }
        if let Some(degrees) = self.synthetic_slant {
            write!(f, "  synthetic-slant={}", short(f64::from(degrees)))?;
        }
        Ok(())
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Layer::Group { opacity, blend } => {
                write!(f, "group")?;
                if *opacity != 1.0 {
                    write!(f, " opacity={}", short(f64::from(*opacity)))?;
                }
                if *blend != BlendMode::Normal {
                    write!(f, " blend={blend:?}")?;
                }
                Ok(())
            }
            Layer::Filter(Filter::Blur { std_dev }) => {
                write!(f, "blur {}", short(f64::from(*std_dev)))
            }
            Layer::Filter(Filter::DropShadow {
                x,
                y,
                std_dev,
                color,
            }) => {
                let [x, y, blur] = [*x, *y, *std_dev].map(|v| short(f64::from(v)));
                write!(f, "drop-shadow {x} {y}  blur={blur}  {color}")
            }
            Layer::Clip(shape) => write!(f, "clip {shape}"),
            Layer::Mask => write!(f, "mask"),
            Layer::Erase => write!(f, "erase"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Radius, Rect};

    #[test]
    fn to_text_indents_layers_and_hides_identity_transforms() {
        let rect = RoundedRect::sharp(Rect::new(0.0, 0.0, 200.0, 100.0));
        let round = RoundedRect {
            rect: Rect::new(10.0, 10.0, 50.0, 20.0),
            radii: [Radius { x: 4.0, y: 4.0 }; 4],
        };
        let list = DisplayList {
            width: 200,
            height: 100,
            items: vec![
                DisplayItem::Fill {
                    shape: Shape::Rounded(rect),
                    paint: Paint::Gradient(Gradient {
                        spread: Spread::Pad,
                        mixing: Mixing::Premultiplied,
                        kind: GradientKind::Linear {
                            start: Point::new(0.0, 50.0),
                            end: Point::new(200.0, 50.0),
                        },
                        stops: vec![
                            GradientStop {
                                offset: 0.0,
                                color: Color::BLACK,
                            },
                            GradientStop {
                                offset: 1.0,
                                color: Color::rgba(255, 0, 0, 128),
                            },
                        ],
                    }),
                    transform: Transform::IDENTITY,
                },
                DisplayItem::Push {
                    layer: Layer::Group {
                        opacity: 0.5,
                        blend: BlendMode::Multiply,
                    },
                    transform: Transform::IDENTITY,
                },
                DisplayItem::Backdrop {
                    shape: round,
                    std_dev: 6.5,
                    own_layers: 1,
                    transform: Transform::IDENTITY,
                },
                DisplayItem::Shadow {
                    shape: round,
                    std_dev: 12.0,
                    color: Color::BLACK,
                    cutout: round,
                    transform: Transform::translate(5.0, 0.0),
                },
                DisplayItem::Pop,
            ],
        };
        assert_eq!(
            list.to_text(),
            "\
frame 200x100
fill 0 0 200x100  linear(0 50 to 200 50, #000000 0, #ff000080 1)
push group opacity=0.5 blend=Multiply
  backdrop 10 10 50x20 r=4  blur=6.5  own-layers=1
  shadow 10 10 50x20 r=4  blur=12  #000000  outside 10 10 50x20 r=4  matrix(1 0 0 1 5 0)
pop
"
        );
    }
}

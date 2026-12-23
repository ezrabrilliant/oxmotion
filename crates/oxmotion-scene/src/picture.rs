//! Elements that draw a picture instead of having children, and how large they are.

mod dashes;
mod path;

use oxmotion_core::{DisplayItem, ElementKind, ElementTree, Node, Point, Rect, Transform, Warning};
use taffy::{MaybeMath, MaybeResolve, ResolveOrZero, Size};

use crate::css::{Parser, Position, ValueError, parse};
use crate::style::Style;
use path::{PathCache, PathPicture};

/// CSS `object-fit`: how a picture is scaled to its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    /// Fills the box, also if that changes the picture's shape.
    Fill,
    /// As large as possible with all of it inside the box.
    Contain,
    /// As small as possible without empty space in the box.
    Cover,
    /// Not scaled.
    None,
    /// Like `Contain`, but never larger than it is by itself.
    ScaleDown,
}

/// What one picture element draws.
#[derive(Debug)]
pub(crate) struct Picture {
    /// Its size without any style, in pixels.
    size: Size<f32>,
    /// Whether it is scaled to its box. If not, one unit is always a pixel.
    scales: bool,
    content: PathPicture,
}

/// Reads picture elements. It keeps parsed paths between frames.
#[derive(Default)]
pub(crate) struct PictureReader {
    paths: PathCache,
}

impl PictureReader {
    /// The pictures of the tree: one entry per node, which is `None` for other elements.
    pub(crate) fn pictures(
        &mut self,
        tree: &ElementTree,
        styles: &[Style],
        warnings: &mut Vec<Warning>,
    ) -> Vec<Option<Picture>> {
        let nodes = tree.nodes.iter().zip(styles);
        let mut read = |(node, style): (&Node, &Style)| match node.kind {
            ElementKind::Path => {
                let mut props = Props { node, warnings };
                Some(self.paths.picture(&mut props, style))
            }
            _ => None,
        };
        nodes.map(&mut read).collect()
    }
}

impl Picture {
    /// The size of the content for layout, as browsers size a picture (CSS 2.1, sections 10.3.2,
    /// 10.4 and 10.6.2): what isn't set follows from what is, so that the picture keeps its
    /// shape.
    pub(crate) fn measure(&self, inputs: &taffy::LayoutInput, style: &taffy::Style) -> Size<f32> {
        let no_calc = |_, _| 0.0;
        let width = inputs.parent_size.width;
        let edges = style.padding.resolve_or_zero(width, no_calc).sum_axes()
            + style.border.resolve_or_zero(width, no_calc).sum_axes();
        // Sizes are those of the border box; the picture has what is left inside of it.
        let content = |size: Size<Option<f32>>| Size {
            width: size.width.map(|w| (w - edges.width).max(0.0)),
            height: size.height.map(|h| (h - edges.height).max(0.0)),
        };
        let limit = |size: Size<taffy::LengthPercentageAuto>| {
            content(size.maybe_resolve(inputs.parent_size, no_calc))
        };
        let (min, max) = (limit(style.min_size), limit(style.max_size));
        let own = content(style.size.maybe_resolve(inputs.parent_size, no_calc));
        let own = own.maybe_clamp(min, max);
        let known = content(inputs.known_dimensions).or(own);

        let natural = self.size;
        let has_shape = self.scales && natural.width > 0.0 && natural.height > 0.0;
        let ratio = has_shape.then(|| natural.width / natural.height);
        let Some(ratio) = style.aspect_ratio.or(ratio) else {
            return known.unwrap_or(natural);
        };
        match (known.width, known.height) {
            (Some(width), Some(height)) => Size { width, height },
            (Some(width), None) => Size {
                width,
                height: width / ratio,
            },
            (None, Some(height)) => Size {
                width: height * ratio,
                height,
            },
            (None, None) => limited(natural.width, ratio, min, max),
        }
    }

    /// Draws the picture in `area`, the content box of its element.
    pub(crate) fn draw(
        &self,
        area: Rect,
        transform: &Transform,
        style: &Style,
        items: &mut Vec<DisplayItem>,
    ) {
        let place = if self.scales {
            let fit = style.fit.unwrap_or(Fit::Contain);
            let Some(place) = placed(self.size, area, fit, style.fit_position) else {
                return;
            };
            place
        } else {
            Transform::translate(area.x, area.y)
        };
        self.content.draw(&transform.then_inner(&place), items);
    }
}

/// A picture that is `width` wide, as large as the limits allow without changing its shape. If
/// they contradict the shape, the limits win.
fn limited(width: f32, ratio: f32, min: Size<Option<f32>>, max: Size<Option<f32>>) -> Size<f32> {
    let height = width / ratio;
    let at_most = |limit: Option<f32>, size: f32| limit.map_or(1.0, |limit| limit / size);
    let mut scale = at_most(max.width, width)
        .min(at_most(max.height, height))
        .min(1.0);
    let at_least = |limit: Option<f32>, size: f32| limit.map_or(0.0, |limit| limit / size);
    scale = scale
        .max(at_least(min.width, width))
        .max(at_least(min.height, height));
    let limit = |size: f32, min: Option<f32>, max: Option<f32>| {
        size.min(max.unwrap_or(f32::INFINITY))
            .max(min.unwrap_or(0.0))
    };
    Size {
        width: limit(width * scale, min.width, max.width),
        height: limit(height * scale, min.height, max.height),
    }
}

/// The transform that puts a picture of `size` at (0, 0) into `area`, or `None` if nothing of it
/// would be left.
fn placed(size: Size<f32>, area: Rect, fit: Fit, position: Position) -> Option<Transform> {
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    if width <= 0.0 || height <= 0.0 || area.is_empty() {
        return None;
    }
    let (x, y) = (area.width / width, area.height / height);
    let (x, y) = match fit {
        Fit::Fill => (x, y),
        Fit::Contain => (x.min(y), x.min(y)),
        Fit::Cover => (x.max(y), x.max(y)),
        Fit::None => (1.0, 1.0),
        Fit::ScaleDown => (x.min(y).min(1.0), x.min(y).min(1.0)),
    };
    // Like `background-position`: 100% means that the right edges meet.
    let Point { x: left, y: top } = position.in_rect(Rect {
        width: area.width - width * x,
        height: area.height - height * y,
        ..area
    });
    Some(Transform::translate(left, top).then_inner(&Transform::scale(x, y)))
}

/// The props of a picture. What can't be used becomes a warning.
struct Props<'a> {
    node: &'a Node,
    warnings: &'a mut Vec<Warning>,
}

impl<'a> Props<'a> {
    fn warn(&mut self, name: &str, problem: &str) {
        self.warnings.push(Warning {
            group: Some(format!("prop.{name}")),
            hint: false,
            message: format!("<{:?}> {name}: {problem}", self.node.kind),
            source: self.node.source.clone(),
        });
    }

    /// The prop as text; a number is written out.
    fn text(&self, name: &str) -> Option<std::borrow::Cow<'a, str>> {
        Some(self.node.props.get(name)?.css_text())
    }

    /// The prop that `value` reads, or `None` if it isn't set or can't be read.
    fn read<T>(
        &mut self,
        name: &str,
        value: impl for<'p> FnOnce(&mut Parser<'p>) -> Result<T, ValueError>,
    ) -> Option<T> {
        match parse(&self.text(name)?, value) {
            Ok(value) => Some(value),
            Err(error) => {
                self.warn(name, &error.to_string());
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::SceneBuilder;
    use crate::testing::{test_fonts, tree};

    /// The display list and the warnings of one `<Path>`, with this JSON inside of its node, in
    /// the corner of a 200×100 frame.
    fn path(node: &str) -> (String, Vec<String>) {
        let nodes = format!(
            r#"[
                {{"kind":"Box","parent":null,"style":{{"alignItems":"flex-start"}}}},
                {{"kind":"Path","parent":0,{node}}}
            ]"#
        );
        let mut warnings = Vec::new();
        let scene = SceneBuilder::new(test_fonts())
            .build(&tree(&nodes), 200, 100, &mut warnings)
            .unwrap();
        let messages = warnings.into_iter().map(|w| w.message).collect();
        let text = scene.to_text();
        let items = text.strip_prefix("frame 200x100\n").unwrap();
        (items.to_string(), messages)
    }

    /// Like `path`, for a node that causes no warnings.
    fn drawn(node: &str) -> String {
        let (text, warnings) = path(node);
        assert_eq!(warnings, [""; 0], "{node}");
        text
    }

    fn warnings(props: &str) -> Vec<String> {
        path(&format!(r#""props":{{{props}}}"#)).1
    }

    #[test]
    fn a_path_is_black_and_has_no_stroke() {
        assert_eq!(
            drawn(r#""props":{"d":"M10 10h20v10z"}"#),
            "fill path(M10 10 L30 10 L30 20 Z)  #000000\n"
        );
        assert_eq!(
            drawn(
                r#""props":{"d":"M10 10h20v10z","fill":"none","stroke":"red","strokeWidth":"2px",
                    "strokeLinecap":"round","strokeLinejoin":"bevel"}"#
            ),
            "stroke path(M10 10 L30 10 L30 20 Z)  width=2 cap=round join=bevel  #ff0000\n"
        );
    }

    #[test]
    fn without_a_view_box_a_unit_is_a_pixel() {
        assert_eq!(
            drawn(
                r#""props":{"d":"M0 0H9V9"},"style":{"width":90,"height":90,"padding":5,"border":"1px solid transparent"}"#
            ),
            "fill path(M0 0 L9 0 L9 9)  #000000  matrix(1 0 0 1 6 6)\n"
        );
    }

    #[test]
    fn a_view_box_fills_the_content_box() {
        let matrix = |style: &str| {
            let text = drawn(&format!(
                r#""props":{{"d":"M0 0H9V9","viewBox":"10 20 40 20"}},"style":{{"width":80,"height":80{style}}}"#
            ));
            text.split_once("matrix").map(|(_, m)| m.trim().to_string())
        };
        let some = |text: &str| Some(text.to_string());
        // 80×40 in the middle of 80×80.
        assert_eq!(matrix(""), some("(2 0 0 2 -20 -20)"));
        assert_eq!(
            matrix(r#","objectPosition":"left top""#),
            some("(2 0 0 2 -20 -40)")
        );
        assert_eq!(matrix(r#","objectFit":"fill""#), some("(2 0 0 4 -20 -80)"));
        assert_eq!(matrix(r#","objectFit":"cover""#), some("(4 0 0 4 -80 -80)"));
        assert_eq!(
            matrix(r#","objectFit":"cover","objectPosition":"100% 0""#),
            some("(4 0 0 4 -120 -80)")
        );
        assert_eq!(matrix(r#","objectFit":"none""#), some("(1 0 0 1 10 10)"));
        assert_eq!(
            matrix(r#","objectFit":"scale-down""#),
            some("(1 0 0 1 10 10)")
        );
        assert_eq!(
            matrix(r#","padding":30,"objectFit":"scale-down""#),
            some("(0.5 0 0 0.5 25 25)")
        );
        // Nothing of the content box is left.
        assert_eq!(matrix(r#","padding":40"#), None);
    }

    #[test]
    fn dashes_are_measured_along_the_path() {
        let dashes = |props: &str| {
            let text = drawn(&format!(
                r#""props":{{"d":"M0 0H100","fill":"none","stroke":"red",{props}}}"#
            ));
            let line = text.split_once("  ").map_or("", |(_, rest)| rest);
            line.trim().trim_end_matches("  #ff0000").to_string()
        };
        assert_eq!(dashes(r#""strokeDasharray":"none""#), "width=1");
        assert_eq!(
            dashes(r#""strokeDasharray":"8, 4","strokeDashoffset":-2"#),
            "width=1 dashes=[8 4] from 10"
        );
        assert_eq!(
            dashes(r#""strokeDasharray":1,"strokeDashoffset":0.25,"pathLength":1"#),
            "width=1 dashes=[100] from 25"
        );
        assert_eq!(
            dashes(r#""strokeDasharray":1,"strokeDashoffset":1,"pathLength":1"#),
            ""
        );
    }

    #[test]
    fn mistakes_are_warnings_that_say_what_is_expected() {
        for (props, expected) in [
            (
                r#""fill":"red""#,
                "<Path> d: it is missing, so there is nothing to draw",
            ),
            (
                r#""d":"M0 0H9","fill":"rde""#,
                "<Path> fill: expected a colour such as #7c5cff, or none, found \"rde\" (character 1)",
            ),
            (
                r#""d":"M0 0H9","strokeWidth":-1"#,
                "<Path> strokeWidth: a width can't be negative",
            ),
            (
                r#""d":"M0 0H9","strokeWidth":"2em""#,
                "<Path> strokeWidth: expected a number, found \"2em\" (character 1)",
            ),
            (
                r#""d":"M0 0H9","strokeMiterlimit":0.5"#,
                "<Path> strokeMiterlimit: a miter limit must be 1 or more",
            ),
            (
                r#""d":"M0 0H9","viewBox":"0 0 24""#,
                "<Path> viewBox: expected four numbers such as 0 0 24 24, found the end (character 7)",
            ),
            (
                r#""d":"M0 0H9","viewBox":"0 0 24 0""#,
                "<Path> viewBox: the width and height must be greater than 0",
            ),
            (
                r#""d":"M0 0H9","pathLength":0"#,
                "<Path> pathLength: a length must be greater than 0",
            ),
            (
                r#""d":"M0 0H9","fillRule":"odd""#,
                "<Path> fillRule: expected nonzero or evenodd, found \"odd\" (character 1)",
            ),
            (
                r#""d":"M0 0H9000","stroke":"red","strokeDasharray":0.1"#,
                "<Path> strokeDasharray: the path would have 45000 dashes, which is too many, so the line is solid",
            ),
        ] {
            assert_eq!(warnings(props), [expected], "{props}");
        }
    }

    #[test]
    fn a_path_is_drawn_up_to_its_first_mistake() {
        let (text, warnings) = path(r#""props":{"d":"M0 0H9V9 oops"}"#);
        assert_eq!(text, "fill path(M0 0 L9 0 L9 9)  #000000\n");
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].starts_with("<Path> d: ")
                && warnings[0].ends_with(", so only what comes before that is drawn"),
            "{}",
            warnings[0]
        );
        let (text, warnings) = path(r#""props":{"d":"0 0H9"}"#);
        assert_eq!(text, "");
        assert!(
            warnings[0].ends_with(", so nothing is drawn"),
            "{}",
            warnings[0]
        );
    }

    #[test]
    fn a_fit_needs_a_view_box() {
        let (_, warnings) =
            path(r#""props":{"d":"M0 0H9"},"style":{"objectFit":"cover","width":90}"#);
        assert_eq!(
            warnings,
            [
                "<Path> viewBox: without one, a unit is always a pixel, so style.objectFit has no effect"
            ]
        );
    }
}

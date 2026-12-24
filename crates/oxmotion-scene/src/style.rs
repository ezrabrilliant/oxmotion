//! The typed style of one element, resolved from the raw values JS produced.

mod declarations;
mod properties;

use std::sync::Arc;

use oxmotion_core::{
    BlendMode, Color, ElementKind, ElementTree, Filter, FontSlant, Node, StyleValue, Warning,
};
use taffy::prelude::{auto, length, percent};

use crate::cache::StringCache;
use crate::css::{
    Background, BoxShadow, ClipPath, Length, MAX_NUMBER, Parser, Position, TransformList,
    ValueError, parse,
};
use crate::fonts::DEFAULT_FAMILY;
use crate::picture::Fit;
pub use declarations::style_declarations;
use properties::{AppliesTo, PROPERTIES};

/// Everything layout and painting need to know about one element.
#[derive(Debug, Clone)]
pub(crate) struct Style {
    pub(crate) layout: taffy::Style,
    pub(crate) background: Arc<Background>,
    pub(crate) background_color: Option<Color>,
    /// `[top, right, bottom, left]`. The widths are in `layout.border`.
    pub(crate) border_colors: [Color; 4],
    /// `[top-left, top-right, bottom-right, bottom-left]`, each horizontal and vertical.
    pub(crate) radii: [[Length; 2]; 4],
    pub(crate) shadows: Arc<Vec<BoxShadow>>,
    pub(crate) opacity: f32,
    pub(crate) transform: Arc<TransformList>,
    pub(crate) transform_origin: Position,
    pub(crate) filters: Arc<Vec<Filter>>,
    /// The standard deviation of the blur behind the element. 0 is none.
    pub(crate) backdrop_blur: f32,
    pub(crate) blend: BlendMode,
    pub(crate) clip: Arc<Option<ClipPath>>,
    /// How a picture is scaled to its box, if that is set.
    pub(crate) fit: Option<Fit>,
    /// Where it goes, if it doesn't fill the box exactly.
    pub(crate) fit_position: Position,
    pub(crate) text: TextStyle,
}

/// The text properties, which `<Span>` inherits from its parent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextStyle {
    /// The CSS `font-family` list as written.
    pub(crate) family: Arc<str>,
    pub(crate) size: f32,
    pub(crate) weight: f32,
    pub(crate) slant: FontSlant,
    pub(crate) color: Color,
    pub(crate) letter_spacing: f32,
    pub(crate) line_height: LineHeight,
    pub(crate) align: TextAlign,
    pub(crate) white_space: WhiteSpace,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LineHeight {
    /// What the font asks for.
    Normal,
    /// A multiple of the font size.
    Factor(f32),
    Px(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextAlign {
    Start,
    End,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            family: Arc::from(DEFAULT_FAMILY),
            size: 16.0,
            weight: 400.0,
            slant: FontSlant::Normal,
            color: Color::BLACK,
            letter_spacing: 0.0,
            line_height: LineHeight::Normal,
            align: TextAlign::Start,
            white_space: WhiteSpace::Normal,
        }
    }
}

impl Style {
    /// The style of an element that sets nothing. `text` is what it inherits.
    fn initial(kind: ElementKind, text: TextStyle) -> Self {
        let mut layout = taffy::Style {
            // There is no `static`, so absolute children always refer to their parent.
            position: taffy::Position::Relative,
            // A picture with an `inset` keeps its size, as in browsers.
            item_is_replaced: kind.is_picture(),
            ..taffy::Style::default()
        };
        if kind == ElementKind::Fill {
            layout.position = taffy::Position::Absolute;
            layout.inset = taffy::Rect {
                left: length(0.0),
                right: auto(),
                top: length(0.0),
                bottom: auto(),
            };
            layout.size = taffy::Size {
                width: percent(1.0),
                height: percent(1.0),
            };
            layout.flex_direction = taffy::FlexDirection::Column;
        }
        Style {
            layout,
            background: Arc::default(),
            background_color: None,
            border_colors: [Color::BLACK; 4],
            radii: [[Length::ZERO; 2]; 4],
            shadows: Arc::default(),
            opacity: 1.0,
            transform: Arc::default(),
            transform_origin: Position::CENTER,
            filters: Arc::default(),
            backdrop_blur: 0.0,
            blend: BlendMode::Normal,
            clip: Arc::default(),
            fit: None,
            fit_position: Position::CENTER,
            text,
        }
    }
}

/// Remembers the parsed form of the strings one property was given.
type ValueCache<T> = StringCache<Result<Arc<T>, ValueError>>;

impl<T> ValueCache<T> {
    fn parse(
        &mut self,
        text: &str,
        value: for<'a> fn(&mut Parser<'a>) -> Result<T, ValueError>,
    ) -> Result<Arc<T>, ValueError> {
        self.get(text, |text| parse(text, value).map(Arc::new))
    }
}

/// Parsed values of the properties whose strings can be long. Short values such as
/// `12px` or `center` are parsed every time.
#[derive(Default)]
struct Caches {
    backgrounds: ValueCache<Background>,
    shadows: ValueCache<Vec<BoxShadow>>,
    transforms: ValueCache<TransformList>,
    filters: ValueCache<Vec<Filter>>,
    clips: ValueCache<Option<ClipPath>>,
}

/// Turns raw styles into typed ones.
#[derive(Default)]
pub(crate) struct StyleResolver {
    caches: Caches,
}

impl StyleResolver {
    /// Resolves the style of every node, in order. Anything that can't be used becomes a
    /// warning.
    pub(crate) fn resolve_tree(
        &mut self,
        tree: &ElementTree,
        warnings: &mut Vec<Warning>,
    ) -> Vec<Style> {
        let mut styles: Vec<Style> = Vec::with_capacity(tree.nodes.len());
        for node in &tree.nodes {
            let inherited = node.parent.filter(|_| node.kind.is_inline());
            let text = inherited.map(|parent| styles[parent as usize].text.clone());
            styles.push(self.resolve(node, text.unwrap_or_default(), warnings));
        }
        styles
    }

    /// Resolves the style of `node`, starting from the text style it inherits.
    fn resolve(&mut self, node: &Node, text: TextStyle, warnings: &mut Vec<Warning>) -> Style {
        let mut style = Style::initial(node.kind, text);
        let mut warn = |name: &str, problem: String| {
            warnings.push(Warning {
                group: Some(format!("style.{name}")),
                hint: false,
                message: format!("<{:?}> style.{name}{problem}", node.kind),
                source: node.source.clone(),
            });
        };
        // `node.style` is sorted by name, but shorthands have to come first: the table
        // lists `padding` before `paddingTop`, so the longhand always wins.
        let mut known = Vec::with_capacity(node.style.len());
        for (name, value) in &node.style {
            match properties::find(name) {
                Some(index) => known.push((index, value)),
                None => warn(name, unknown_property(name)),
            }
        }
        known.sort_unstable_by_key(|(index, _)| *index);
        for (index, value) in known {
            let property = &PROPERTIES[index];
            if let Some(problem) = misplaced(property.applies_to, node.kind) {
                warn(property.name, format!(" has no effect: {problem}"));
            } else if let Some(number) = too_large(value) {
                warn(property.name, format!(": {number} is too large"));
            } else if let Err(error) = (property.set)(&mut style, value, &mut self.caches) {
                warn(property.name, format!(": {error}"));
            }
        }
        style
    }
}

/// A bare number beyond [`MAX_NUMBER`].
fn too_large(value: &StyleValue) -> Option<f64> {
    match value {
        StyleValue::Number(n) if n.abs() > MAX_NUMBER => Some(*n),
        _ => None,
    }
}

fn unknown_property(name: &str) -> String {
    if !name.contains('-') {
        return " isn't supported, so it has no effect".to_string();
    }
    // `font-size` → `fontSize`
    let mut camel = String::new();
    let mut upper = false;
    for c in name.chars() {
        match c {
            '-' => upper = !camel.is_empty(),
            c if upper => {
                camel.extend(c.to_uppercase());
                upper = false;
            }
            c => camel.push(c),
        }
    }
    if properties::find(&camel).is_some() {
        format!(" isn't supported; write it as {camel}")
    } else {
        " isn't supported, so it has no effect".to_string()
    }
}

/// Why a property does nothing on this kind of element, if so.
fn misplaced(applies_to: AppliesTo, kind: ElementKind) -> Option<&'static str> {
    use ElementKind::{Box, Fill, Img, Path, Span, Svg, Text, Video};
    match (applies_to, kind) {
        (AppliesTo::Boxes, Fill | Box | Text | Path | Img | Svg | Video)
        | (AppliesTo::Containers, Fill | Box)
        | (AppliesTo::Pictures, Path | Img | Svg | Video)
        | (AppliesTo::Paragraphs, Text)
        | (AppliesTo::Characters, Text | Span)
        | (AppliesTo::Colored, Text | Span | Svg) => None,
        (AppliesTo::Boxes | AppliesTo::Containers | AppliesTo::Pictures, Span) => {
            Some("a <Span> only takes text properties")
        }
        (AppliesTo::Paragraphs, Span) => Some("set it on the <Text> around the <Span>"),
        (AppliesTo::Containers, Text) => Some("a <Text> has no child boxes to arrange"),
        (AppliesTo::Containers, Path | Img | Svg | Video) => {
            Some("a picture has no children to arrange")
        }
        (AppliesTo::Paragraphs | AppliesTo::Characters | AppliesTo::Colored, Path) => {
            Some("a <Path> has no text, and its colours are the props fill and stroke")
        }
        (AppliesTo::Paragraphs | AppliesTo::Characters | AppliesTo::Colored, Img) => {
            Some("an <Img> has no text")
        }
        (AppliesTo::Paragraphs | AppliesTo::Characters | AppliesTo::Colored, Video) => {
            Some("a <Video> has no text")
        }
        (AppliesTo::Paragraphs | AppliesTo::Characters, Svg) => Some("an <Svg> has no text"),
        (AppliesTo::Pictures, Fill | Box | Text) => {
            Some("only <Img>, <Svg>, <Video> and <Path> have one")
        }
        (AppliesTo::Colored, _) => {
            Some("set it on the <Text> or <Svg>; it isn't inherited from boxes")
        }
        _ => Some("set it on the <Text>; text properties aren't inherited from boxes"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use taffy::prelude::{LengthPercentage, LengthPercentageAuto};

    fn node(kind: ElementKind, style: &[(&str, StyleValue)]) -> Node {
        Node {
            kind,
            parent: None,
            style: style
                .iter()
                .map(|(name, value)| ((*name).to_string(), value.clone()))
                .collect(),
            props: BTreeMap::new(),
            text: None,
            source: None,
        }
    }

    fn text(value: &str) -> StyleValue {
        StyleValue::Text(value.into())
    }

    fn number(value: f64) -> StyleValue {
        StyleValue::Number(value)
    }

    /// Resolves a style that must not cause warnings.
    fn resolve(kind: ElementKind, style: &[(&str, StyleValue)]) -> Style {
        let mut warnings = Vec::new();
        let style = StyleResolver::default().resolve(
            &node(kind, style),
            TextStyle::default(),
            &mut warnings,
        );
        assert_eq!(warnings, []);
        style
    }

    fn warnings(kind: ElementKind, style: &[(&str, StyleValue)]) -> Vec<String> {
        let mut warnings = Vec::new();
        StyleResolver::default().resolve(&node(kind, style), TextStyle::default(), &mut warnings);
        warnings.into_iter().map(|w| w.message).collect()
    }

    #[test]
    fn numbers_are_pixels_and_strings_are_css() {
        let style = resolve(
            ElementKind::Box,
            &[
                ("padding", text("12px 5%")),
                ("marginTop", text("auto")),
                ("width", number(200.0)),
                ("height", text("50%")),
                ("gap", number(8.0)),
            ],
        );
        let layout = &style.layout;
        assert_eq!(layout.padding.top, LengthPercentage::length(12.0));
        assert_eq!(layout.padding.left, LengthPercentage::percent(0.05));
        assert_eq!(layout.margin.top, LengthPercentageAuto::auto());
        assert_eq!(layout.margin.left, LengthPercentageAuto::length(0.0));
        assert_eq!(layout.size.width, length(200.0));
        assert_eq!(layout.size.height, percent(0.5));
        assert_eq!(layout.gap.height, LengthPercentage::length(8.0));
    }

    #[test]
    fn border_widths_snap_to_whole_pixels_as_in_css() {
        let style = resolve(
            ElementKind::Box,
            &[
                ("borderTop", text("0.5px solid red")),
                ("borderRightWidth", number(1.9)),
                ("borderBottomWidth", number(0.01)),
                ("borderLeftWidth", number(0.0)),
            ],
        );
        let border = style.layout.border;
        assert_eq!(border.top, LengthPercentage::length(1.0));
        assert_eq!(border.right, LengthPercentage::length(1.0));
        assert_eq!(border.bottom, LengthPercentage::length(1.0));
        assert_eq!(border.left, LengthPercentage::length(0.0));
        let style = resolve(ElementKind::Box, &[("borderWidth", text("2.5px 7px"))]);
        assert_eq!(style.layout.border.top, LengthPercentage::length(2.0));
        assert_eq!(style.layout.border.left, LengthPercentage::length(7.0));
    }

    #[test]
    fn longhands_win_over_shorthands() {
        // Alphabetical order would apply `borderTopWidth` and `bottom` first.
        let style = resolve(
            ElementKind::Box,
            &[
                ("borderWidth", number(1.0)),
                ("borderTopWidth", number(5.0)),
                ("inset", number(0.0)),
                ("bottom", number(7.0)),
                ("background", text("red")),
                ("backgroundColor", text("blue")),
            ],
        );
        assert_eq!(style.layout.border.top, LengthPercentage::length(5.0));
        assert_eq!(style.layout.border.left, LengthPercentage::length(1.0));
        assert_eq!(style.layout.inset.bottom, LengthPercentageAuto::length(7.0));
        assert_eq!(style.layout.inset.top, LengthPercentageAuto::length(0.0));
        assert_eq!(style.background_color, Some(Color::rgba(0, 0, 255, 255)));
    }

    #[test]
    fn reads_the_flex_shorthand() {
        let flex = |value: StyleValue| {
            let layout = resolve(ElementKind::Box, &[("flex", value)]).layout;
            (layout.flex_grow, layout.flex_shrink, layout.flex_basis)
        };
        assert_eq!(flex(number(2.0)), (2.0, 1.0, length(0.0)));
        assert_eq!(flex(text("none")), (0.0, 0.0, auto()));
        assert_eq!(flex(text("auto")), (1.0, 1.0, auto()));
        assert_eq!(flex(text("1 0 200px")), (1.0, 0.0, length(200.0)));
        assert_eq!(flex(text("3 50%")), (3.0, 1.0, percent(0.5)));
    }

    #[test]
    fn reads_borders_in_any_order() {
        let red = Color::rgba(255, 0, 0, 255);
        let style = resolve(
            ElementKind::Box,
            &[
                ("border", text("solid red 2px")),
                ("borderLeft", text("none")),
                ("borderBottomColor", text("blue")),
            ],
        );
        let border = style.layout.border;
        assert_eq!(border.top, LengthPercentage::length(2.0));
        assert_eq!(border.left, LengthPercentage::length(0.0));
        assert_eq!(style.border_colors[0], red);
        assert_eq!(style.border_colors[2], Color::rgba(0, 0, 255, 255));
    }

    #[test]
    fn reads_corner_radii() {
        let px = |x, y| [Length::Px(x), Length::Px(y)];
        let radii = |value: StyleValue| resolve(ElementKind::Box, &[("borderRadius", value)]).radii;
        assert_eq!(radii(number(8.0)), [px(8.0, 8.0); 4]);
        assert_eq!(
            radii(text("1px 2px 3px")),
            [px(1.0, 1.0), px(2.0, 2.0), px(3.0, 3.0), px(2.0, 2.0)]
        );
        assert_eq!(radii(text("4px / 6px")), [px(4.0, 6.0); 4]);
    }

    #[test]
    fn spans_inherit_text_properties_only() {
        let parent = node(
            ElementKind::Text,
            &[
                ("fontSize", number(32.0)),
                ("color", text("red")),
                ("opacity", number(0.5)),
            ],
        );
        let mut span = node(ElementKind::Span, &[("fontWeight", text("bold"))]);
        span.parent = Some(0);
        let tree = ElementTree {
            nodes: vec![parent, span],
        };
        let mut warnings = Vec::new();
        let styles = StyleResolver::default().resolve_tree(&tree, &mut warnings);
        let span = &styles[1];
        assert_eq!(span.text.size, 32.0);
        assert_eq!(span.text.color, Color::rgba(255, 0, 0, 255));
        assert_eq!(span.text.weight, 700.0);
        assert_eq!(span.opacity, 1.0);
        assert_eq!(warnings, []);
    }

    #[test]
    fn unsupported_properties_are_warnings() {
        assert_eq!(
            warnings(
                ElementKind::Text,
                &[
                    ("textDecoration", text("underline")),
                    ("font-size", number(12.0))
                ]
            ),
            [
                "<Text> style.font-size isn't supported; write it as fontSize",
                "<Text> style.textDecoration isn't supported, so it has no effect",
            ]
        );
    }

    #[test]
    fn properties_on_the_wrong_element_are_warnings() {
        assert_eq!(
            warnings(ElementKind::Fill, &[("fontSize", number(12.0))]),
            [
                "<Fill> style.fontSize has no effect: set it on the <Text>; text properties aren't inherited from boxes"
            ]
        );
        assert_eq!(
            warnings(ElementKind::Text, &[("gap", number(12.0))]),
            ["<Text> style.gap has no effect: a <Text> has no child boxes to arrange"]
        );
        assert_eq!(
            warnings(
                ElementKind::Span,
                &[("padding", number(1.0)), ("textAlign", text("center"))]
            ),
            [
                "<Span> style.padding has no effect: a <Span> only takes text properties",
                "<Span> style.textAlign has no effect: set it on the <Text> around the <Span>",
            ]
        );
    }

    #[test]
    fn invalid_values_are_warnings_and_change_nothing() {
        for (name, value, problem) in [
            (
                "padding",
                text("12px 2x"),
                "expected a length such as 12px or 50%, found \"2x\" (character 6)",
            ),
            ("width", number(-5.0), "a size can't be negative"),
            (
                "display",
                text("grid"),
                "expected flex or none, found \"grid\" (character 1)",
            ),
            (
                "position",
                text("fixed"),
                "expected relative or absolute, found \"fixed\" (character 1)",
            ),
            (
                "borderStyle",
                text("dashed"),
                "expected solid or none, found \"dashed\" (character 1)",
            ),
            (
                "background",
                number(5.0),
                "expected a colour or a gradient, found \"5\" (character 1)",
            ),
            (
                "opacity",
                text("half"),
                "expected a number, found \"half\" (character 1)",
            ),
        ] {
            assert_eq!(
                warnings(ElementKind::Box, &[(name, value)]),
                [format!("<Box> style.{name}: {problem}")]
            );
        }
        let mut ignored = Vec::new();
        let style = StyleResolver::default().resolve(
            &node(ElementKind::Box, &[("padding", text("12px 2x"))]),
            TextStyle::default(),
            &mut ignored,
        );
        assert_eq!(style.layout.padding.top, LengthPercentage::length(0.0));
    }

    #[test]
    fn negative_flex_factors_are_warnings() {
        for value in [
            number(-1.0),
            text("-1"),
            text("-1 200px"),
            text("1 -1 200px"),
            text("1 -2"),
        ] {
            assert_eq!(
                warnings(ElementKind::Box, &[("flex", value.clone())]),
                ["<Box> style.flex: a flex factor can't be negative"],
                "{value:?}"
            );
        }
        let flex = |value: &str| {
            let layout = resolve(ElementKind::Box, &[("flex", text(value))]).layout;
            (layout.flex_grow, layout.flex_shrink, layout.flex_basis)
        };
        assert_eq!(flex("200px"), (1.0, 1.0, length(200.0)));
        assert_eq!(flex("1 1 0"), (1.0, 1.0, length(0.0)));
    }

    #[test]
    fn bare_numbers_are_pixels_in_borders() {
        for name in [
            "border",
            "borderTop",
            "borderRight",
            "borderBottom",
            "borderLeft",
        ] {
            let number_style = resolve(ElementKind::Box, &[(name, number(5.0))]);
            let text_style = resolve(ElementKind::Box, &[(name, text("5px solid black"))]);
            assert_eq!(
                format!("{number_style:?}"),
                format!("{text_style:?}"),
                "{name}"
            );
            assert_eq!(
                warnings(ElementKind::Box, &[(name, number(-5.0))]),
                [format!("<Box> style.{name}: a size can't be negative")]
            );
        }
    }

    #[test]
    fn a_bare_number_is_pixels_in_transform_origin() {
        let style = resolve(ElementKind::Box, &[("transformOrigin", number(10.0))]);
        assert_eq!(
            style.transform_origin,
            Position {
                x: Length::Px(10.0),
                y: Length::Percent(0.5),
            }
        );
    }

    #[test]
    fn maximum_sizes_take_none_and_minimum_sizes_take_auto() {
        for name in ["maxWidth", "maxHeight"] {
            let style = resolve(ElementKind::Box, &[(name, text("none"))]);
            assert_eq!(style.layout.max_size.width, auto(), "{name}");
            assert_eq!(style.layout.max_size.height, auto(), "{name}");
            assert_eq!(
                warnings(ElementKind::Box, &[(name, text("auto"))]),
                [format!(
                    "<Box> style.{name}: auto isn't possible here; use none for no limit"
                )]
            );
        }
        for name in ["minWidth", "minHeight"] {
            resolve(ElementKind::Box, &[(name, text("auto"))]);
            assert_eq!(
                warnings(ElementKind::Box, &[(name, text("none"))]),
                [format!(
                    "<Box> style.{name}: expected a length such as 12px or 50%, found \"none\" (character 1)"
                )]
            );
        }
    }

    #[test]
    fn aspect_ratio_terms_must_be_positive() {
        for value in ["-16 / -9", "-1", "0", "0 / 1", "1 / 0", "16 / -9"] {
            assert_eq!(
                warnings(ElementKind::Box, &[("aspectRatio", text(value))]),
                ["<Box> style.aspectRatio: an aspect ratio must be greater than 0"],
                "{value}"
            );
        }
        let style = resolve(ElementKind::Box, &[("aspectRatio", text("16 / 8"))]);
        assert_eq!(style.layout.aspect_ratio, Some(2.0));
    }

    #[test]
    fn a_border_longhand_wins_over_border_style_none() {
        let style = resolve(
            ElementKind::Box,
            &[
                ("borderStyle", text("none")),
                ("borderTop", text("2px solid red")),
            ],
        );
        assert_eq!(style.layout.border.top, LengthPercentage::length(2.0));
        assert_eq!(style.layout.border.left, LengthPercentage::length(0.0));
    }

    #[test]
    fn longhands_write_to_their_own_field() {
        type Expect = fn(&mut Style);
        const RED: Color = Color::rgba(255, 0, 0, 255);
        fn px(n: f32) -> LengthPercentage {
            LengthPercentage::length(n)
        }
        fn auto_px(n: f32) -> LengthPercentageAuto {
            LengthPercentageAuto::length(n)
        }
        fn corner() -> [Length; 2] {
            [Length::Px(3.0), Length::Px(4.0)]
        }
        let cases: &[(&str, &str, Expect)] = &[
            ("paddingTop", "3px", |s| s.layout.padding.top = px(3.0)),
            ("paddingRight", "3px", |s| s.layout.padding.right = px(3.0)),
            ("paddingBottom", "3px", |s| {
                s.layout.padding.bottom = px(3.0)
            }),
            ("paddingLeft", "3px", |s| s.layout.padding.left = px(3.0)),
            ("marginTop", "3px", |s| s.layout.margin.top = auto_px(3.0)),
            ("marginRight", "3px", |s| {
                s.layout.margin.right = auto_px(3.0)
            }),
            ("marginBottom", "3px", |s| {
                s.layout.margin.bottom = auto_px(3.0)
            }),
            ("marginLeft", "3px", |s| s.layout.margin.left = auto_px(3.0)),
            ("top", "3px", |s| s.layout.inset.top = auto_px(3.0)),
            ("right", "3px", |s| s.layout.inset.right = auto_px(3.0)),
            ("bottom", "3px", |s| s.layout.inset.bottom = auto_px(3.0)),
            ("left", "3px", |s| s.layout.inset.left = auto_px(3.0)),
            ("borderTopWidth", "3px", |s| s.layout.border.top = px(3.0)),
            ("borderRightWidth", "3px", |s| {
                s.layout.border.right = px(3.0)
            }),
            ("borderBottomWidth", "3px", |s| {
                s.layout.border.bottom = px(3.0)
            }),
            ("borderLeftWidth", "3px", |s| s.layout.border.left = px(3.0)),
            ("borderTopColor", "red", |s| s.border_colors[0] = RED),
            ("borderRightColor", "red", |s| s.border_colors[1] = RED),
            ("borderBottomColor", "red", |s| s.border_colors[2] = RED),
            ("borderLeftColor", "red", |s| s.border_colors[3] = RED),
            ("borderTopLeftRadius", "3px 4px", |s| s.radii[0] = corner()),
            ("borderTopRightRadius", "3px 4px", |s| s.radii[1] = corner()),
            ("borderBottomRightRadius", "3px 4px", |s| {
                s.radii[2] = corner()
            }),
            ("borderBottomLeftRadius", "3px 4px", |s| {
                s.radii[3] = corner()
            }),
            // Row, then column; taffy's height is the gap between rows.
            ("gap", "3px 4px", |s| {
                s.layout.gap.height = px(3.0);
                s.layout.gap.width = px(4.0);
            }),
            ("rowGap", "3px", |s| s.layout.gap.height = px(3.0)),
            ("columnGap", "3px", |s| s.layout.gap.width = px(3.0)),
        ];
        for (name, value, expect) in cases {
            let style = resolve(ElementKind::Box, &[(name, text(value))]);
            let mut expected = Style::initial(ElementKind::Box, TextStyle::default());
            expect(&mut expected);
            assert_eq!(format!("{style:?}"), format!("{expected:?}"), "{name}");
        }
    }

    #[test]
    fn an_invalid_part_leaves_the_whole_style_as_it_was() {
        let mut caches = Caches::default();
        let mut set = |style: &mut Style, name: &str, value: &str| {
            let index = properties::find(name).unwrap();
            (PROPERTIES[index].set)(style, &text(value), &mut caches)
        };
        let mut style = Style::initial(ElementKind::Box, TextStyle::default());
        set(&mut style, "padding", "9px").unwrap();
        set(&mut style, "border", "4px solid blue").unwrap();
        let before = format!("{style:?}");
        for (name, value) in [("padding", "1px 2px -3px"), ("border", "2px solid nope")] {
            assert!(set(&mut style, name, value).is_err(), "{name}");
            assert_eq!(format!("{style:?}"), before, "{name}");
        }
    }

    #[test]
    fn numbers_beyond_a_billion_are_warnings_and_change_nothing() {
        resolve(ElementKind::Box, &[("width", number(1e9))]);
        for (kind, name, value) in [
            (ElementKind::Box, "padding", 2e9),
            (ElementKind::Text, "fontSize", -1e39),
        ] {
            let mut warnings = Vec::new();
            let style = StyleResolver::default().resolve(
                &node(kind, &[(name, number(value))]),
                TextStyle::default(),
                &mut warnings,
            );
            let messages: Vec<String> = warnings.into_iter().map(|w| w.message).collect();
            assert_eq!(
                messages,
                [format!("<{kind:?}> style.{name}: {value} is too large")]
            );
            let initial = Style::initial(kind, TextStyle::default());
            assert_eq!(format!("{style:?}"), format!("{initial:?}"), "{name}");
        }
    }

    #[test]
    fn a_full_cache_is_emptied() {
        let mut cache = StringCache::default();
        for i in 0..crate::cache::CAPACITY + 1 {
            cache
                .parse(&format!("scale({i})"), crate::css::transform_list)
                .unwrap();
        }
        assert_eq!(cache.len(), 1);
        assert!(cache.parse("nope", crate::css::transform_list).is_err());
        assert_eq!(cache.len(), 2);
    }
}

mod boxes;

use oxmotion_core::{ElementTree, Rect};
use taffy::prelude::{TaffyMaxContent, auto, length, zero};
use taffy::{AvailableSpace, NodeId, Size};

use crate::picture::Picture;
use crate::style::Style;
use crate::text::Paragraph;
use boxes::{Boxes, Content};

/// Where layout put one element, in frame pixels before any transform.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct LayoutBox {
    /// The border box: everything but the margin. Its edges are whole pixels, so
    /// straight edges stay sharp.
    pub(crate) rect: Rect,
    /// Border widths: `[top, right, bottom, left]`.
    pub(crate) border: [f64; 4],
    /// Padding widths, in the same order.
    pub(crate) padding: [f64; 4],
}

impl LayoutBox {
    /// Inside the border.
    pub(crate) fn padding_box(&self) -> Rect {
        self.rect.inset(self.border)
    }

    /// Inside the border and the padding.
    pub(crate) fn content_box(&self) -> Rect {
        self.padding_box().inset(self.padding)
    }
}

/// Lays out the tree in a frame of `width` × `height` pixels. `styles`, `paragraphs` and
/// `pictures` have one entry per node; a `<Text>` has a paragraph. The result has one box per
/// node.
/// `<Span>` and text nodes, which have no box of their own, keep an empty one.
pub(crate) fn layout(
    tree: &ElementTree,
    styles: &[Style],
    paragraphs: &mut [Option<Paragraph>],
    pictures: &[Option<Picture>],
    width: u32,
    height: u32,
) -> Vec<LayoutBox> {
    let frame_style = taffy::Style {
        size: Size {
            width: length(width as f32),
            height: length(height as f32),
        },
        flex_direction: taffy::FlexDirection::Column,
        position: taffy::Position::Relative,
        ..taffy::Style::default()
    };
    let mut boxes = Boxes::with_capacity(tree.nodes.len() + 1);
    let frame = boxes.add(None, &frame_style, Content::Boxes);
    let mut ids: Vec<Option<NodeId>> = Vec::with_capacity(tree.nodes.len());
    let contents = paragraphs.iter_mut().zip(pictures);
    for ((node, style), content) in tree.nodes.iter().zip(styles).zip(contents) {
        if node.kind.is_inline() {
            ids.push(None);
            continue;
        }
        let content = match content {
            (Some(paragraph), _) => Content::Text(paragraph),
            (None, Some(picture)) => Content::Picture(picture),
            (None, None) => Content::Boxes,
        };
        let parent = node.parent.and_then(|p| ids[p as usize]).unwrap_or(frame);
        ids.push(Some(boxes.add(Some(parent), &style.layout, content)));
    }
    boxes.compute(Size {
        width: AvailableSpace::Definite(width as f32),
        height: AvailableSpace::Definite(height as f32),
    });
    boxes.break_lines();

    let sides = |r: taffy::Rect<f32>| [r.top, r.right, r.bottom, r.left].map(f64::from);
    let mut placed: Vec<LayoutBox> = Vec::with_capacity(tree.nodes.len());
    for (node, id) in tree.nodes.iter().zip(ids) {
        let Some(id) = id else {
            placed.push(LayoutBox::default());
            continue;
        };
        let origin = node
            .parent
            .map_or(Rect::default(), |parent| placed[parent as usize].rect);
        let layout = boxes.rounded(id);
        placed.push(LayoutBox {
            rect: Rect::new(
                origin.x + f64::from(layout.location.x),
                origin.y + f64::from(layout.location.y),
                f64::from(layout.size.width),
                f64::from(layout.size.height),
            ),
            border: sides(layout.border),
            padding: sides(layout.padding),
        });
    }
    placed
}

/// The size of a `<Text>` that nothing around it limits: only its own style does.
pub(crate) fn text_size(style: &taffy::Style, paragraph: &mut Paragraph) -> Size<f32> {
    let around = taffy::Style {
        flex_direction: taffy::FlexDirection::Column,
        align_items: taffy::AlignItems::FLEX_START,
        ..taffy::Style::default()
    };
    // Where it is doesn't matter.
    let style = taffy::Style {
        position: taffy::Position::Relative,
        inset: auto(),
        margin: zero(),
        ..style.clone()
    };
    let mut boxes = Boxes::with_capacity(2);
    let frame = boxes.add(None, &around, Content::Boxes);
    let text = boxes.add(Some(frame), &style, Content::Text(paragraph));
    boxes.compute(Size::MAX_CONTENT);
    boxes.exact(text).size
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use oxmotion_core::Point;
    use taffy::prelude::TaffyMaxContent;

    use super::*;
    use crate::picture::PictureReader;
    use crate::testing::{styles, test_fonts, tree};
    use crate::text::TextEngine;

    /// Lays out JSON nodes in a 200×100 frame.
    fn boxes(nodes: &str) -> Vec<LayoutBox> {
        laid_out(nodes).0
    }

    /// Like `boxes`, with the paragraphs as layout left them.
    fn laid_out(nodes: &str) -> (Vec<LayoutBox>, Vec<Option<Paragraph>>) {
        let tree = tree(nodes);
        let styles = styles(&tree);
        let mut paragraphs = TextEngine::new(test_fonts())
            .paragraphs(&tree, &styles)
            .unwrap();
        let mut warnings = Vec::new();
        let pictures = PictureReader::default()
            .pictures(&tree, &styles, &mut warnings)
            .unwrap();
        assert_eq!(warnings, []);
        let boxes = layout(&tree, &styles, &mut paragraphs, &pictures, 200, 100);
        (boxes, paragraphs)
    }

    /// How many lines the text of a paragraph is on: one per baseline.
    fn line_count(paragraph: &Paragraph) -> usize {
        let runs = paragraph.glyph_runs(Point::default());
        let baselines: BTreeSet<u32> = runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| glyph.y.to_bits())
            .collect();
        baselines.len()
    }

    fn rects(nodes: &str) -> Vec<String> {
        boxes(nodes).iter().map(|b| b.rect.to_string()).collect()
    }

    #[test]
    fn a_fill_covers_the_frame_and_stacks_its_children() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Fill","parent":null,"style":{"alignItems":"center","justifyContent":"center","gap":10}},
                    {"kind":"Box","parent":0,"style":{"width":50,"height":20}},
                    {"kind":"Box","parent":0,"style":{"width":100,"height":30}},
                    {"kind":"Fill","parent":null}
                ]"#
            ),
            ["0 0 200x100", "75 20 50x20", "50 50 100x30", "0 0 200x100"]
        );
    }

    #[test]
    fn a_box_places_its_children_in_a_row() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"padding":"10px 5%","gap":"0 8px"}},
                    {"kind":"Box","parent":0,"style":{"flex":1,"height":20}},
                    {"kind":"Box","parent":0,"style":{"width":32}}
                ]"#
            ),
            ["0 0 200x40", "10 10 140x20", "158 10 32x20"]
        );
    }

    #[test]
    fn absolute_children_refer_to_their_parent() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"margin":20,"height":50,"border":"2px solid red"}},
                    {"kind":"Box","parent":0,"style":{"position":"absolute","right":0,"bottom":"10%","width":10,"height":10}}
                ]"#
            ),
            ["20 20 160x50", "168 53 10x10"]
        );
    }

    #[test]
    fn boxes_end_on_whole_pixels() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"width":100,"height":10}},
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":0,"style":{"flex":1}}
                ]"#
            ),
            ["0 0 100x10", "0 0 33x10", "33 0 34x10", "67 0 33x10"]
        );
    }

    #[test]
    fn edges_are_rounded_where_they_are_in_the_frame() {
        // The second third starts at x = 33.33, so its child ends at 33.33 + 10.4 =
        // 43.73. Rounding the edges gives 33 to 44: 11 pixels, though 10.4 rounds to 10.
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"width":100,"height":10}},
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":2,"style":{"width":10.4}},
                    {"kind":"Box","parent":0,"style":{"flex":1}}
                ]"#
            )[3],
            "33 0 11x10"
        );
    }

    #[test]
    fn hidden_boxes_are_empty_and_take_no_space() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"gap":10,"height":20}},
                    {"kind":"Box","parent":0,"style":{"display":"none","width":50,"padding":5}},
                    {"kind":"Text","parent":1,"style":{"fontFamily":"Test","padding":5}},
                    {"kind":"Run","parent":2,"text":"hidden"},
                    {"kind":"Box","parent":0,"style":{"flex":1}}
                ]"#
            ),
            ["0 0 200x20", "0 0 0x0", "0 0 0x0", "0 0 0x0", "0 0 200x20"]
        );
    }

    /// The sizes are those that Chrome gives an `<img>` with the same styles.
    #[test]
    fn pictures_are_sized_as_in_a_browser() {
        // The style of the parent, and for each style of the picture, which is 40×20 by itself,
        // where it ends up.
        type Cases = &'static [(&'static str, &'static str)];
        let cases: &[(&str, Cases)] = &[
            (
                r#"{"height":100,"alignItems":"flex-start"}"#,
                &[
                    (r#"{}"#, "0 0 40x20"),
                    (r#"{"width":80}"#, "0 0 80x40"),
                    (r#"{"height":50}"#, "0 0 100x50"),
                    (r#"{"width":80,"height":80}"#, "0 0 80x80"),
                    (r#"{"maxWidth":20}"#, "0 0 20x10"),
                    (r#"{"maxHeight":15}"#, "0 0 30x15"),
                    (r#"{"minWidth":60}"#, "0 0 60x30"),
                    (r#"{"minHeight":60}"#, "0 0 120x60"),
                    (r#"{"minWidth":60,"maxHeight":10}"#, "0 0 60x10"),
                    (r#"{"maxWidth":10,"minHeight":60}"#, "0 0 10x60"),
                    (r#"{"width":80,"maxWidth":50}"#, "0 0 50x25"),
                    (r#"{"width":80,"maxHeight":10}"#, "0 0 80x10"),
                    (r#"{"height":50,"maxWidth":50}"#, "0 0 50x50"),
                    (r#"{"padding":5}"#, "0 0 50x30"),
                    (r#"{"padding":5,"width":80}"#, "0 0 80x45"),
                    (r#"{"padding":"5px 10px","height":50}"#, "0 0 100x50"),
                    (r#"{"padding":5,"maxWidth":30}"#, "0 0 30x20"),
                    (r#"{"border":"2px solid red","width":"50%"}"#, "0 0 100x52"),
                    (r#"{"height":"50%"}"#, "0 0 100x50"),
                    (r#"{"flex":1}"#, "0 0 200x100"),
                    (r#"{"flexGrow":1}"#, "0 0 200x100"),
                    (r#"{"position":"absolute","inset":0}"#, "0 0 40x20"),
                    (
                        r#"{"position":"absolute","inset":0,"width":"100%"}"#,
                        "0 0 200x100",
                    ),
                    (
                        r#"{"position":"absolute","inset":0,"width":"100%","height":"100%"}"#,
                        "0 0 200x100",
                    ),
                    (
                        r#"{"position":"absolute","top":0,"bottom":0,"height":"100%"}"#,
                        "0 0 200x100",
                    ),
                    (
                        r#"{"position":"absolute","top":10,"left":10}"#,
                        "10 10 40x20",
                    ),
                    (
                        r#"{"position":"absolute","right":10,"bottom":10,"width":80}"#,
                        "110 50 80x40",
                    ),
                    (r#"{"position":"absolute","left":0,"right":0}"#, "0 0 40x20"),
                    (r#"{"aspectRatio":1}"#, "0 0 40x40"),
                    (r#"{"aspectRatio":1,"width":50}"#, "0 0 50x50"),
                    (r#"{"aspectRatio":"1 / 1","height":50}"#, "0 0 50x50"),
                    (r#"{"width":0}"#, "0 0 0x0"),
                    (r#"{"margin":10}"#, "10 10 40x20"),
                    (
                        r#"{"position":"absolute","inset":0,"margin":"auto"}"#,
                        "80 40 40x20",
                    ),
                    (
                        r#"{"position":"absolute","inset":10,"margin":"auto","height":"100%"}"#,
                        "10 0 200x100",
                    ),
                    (
                        r#"{"position":"absolute","inset":0,"maxWidth":20}"#,
                        "0 0 20x10",
                    ),
                    (
                        r#"{"position":"absolute","inset":0,"height":50,"padding":5}"#,
                        "0 0 90x50",
                    ),
                    (
                        r#"{"position":"absolute","inset":0,"padding":5,"border":"1px solid red"}"#,
                        "0 0 52x32",
                    ),
                    (r#"{"width":"100%","height":"100%"}"#, "0 0 200x100"),
                    (r#"{"height":30,"minWidth":80}"#, "0 0 80x30"),
                    (r#"{"width":30,"minHeight":80}"#, "0 0 30x80"),
                ],
            ),
            (
                r#"{"height":100}"#,
                &[
                    (r#"{}"#, "0 0 200x100"),
                    (r#"{"width":80}"#, "0 0 80x100"),
                    (r#"{"height":50}"#, "0 0 100x50"),
                    (r#"{"flex":1}"#, "0 0 200x100"),
                ],
            ),
            (
                r#"{"height":100,"flexDirection":"column"}"#,
                &[
                    (r#"{}"#, "0 0 200x100"),
                    (r#"{"height":50}"#, "0 0 200x50"),
                    (r#"{"flex":1}"#, "0 0 200x100"),
                ],
            ),
            (
                r#"{"height":100,"flexDirection":"column","alignItems":"center"}"#,
                &[
                    (r#"{"maxWidth":"10%"}"#, "90 0 20x10"),
                    (r#"{"flex":1}"#, "0 0 200x100"),
                ],
            ),
            (
                r#"{"height":100,"width":30,"alignItems":"flex-start"}"#,
                &[(r#"{}"#, "0 0 40x20"), (r#"{"minWidth":0}"#, "0 0 30x15")],
            ),
            (
                r#"{"height":100,"width":30,"flexDirection":"column","alignItems":"flex-start"}"#,
                &[
                    (r#"{}"#, "0 0 40x20"),
                    (r#"{"maxWidth":"100%"}"#, "0 0 30x15"),
                ],
            ),
            (
                r#"{"height":10,"flexDirection":"column","alignItems":"flex-start"}"#,
                &[(r#"{}"#, "0 0 40x20"), (r#"{"minHeight":0}"#, "0 0 20x10")],
            ),
            (
                r#"{"height":100,"padding":10}"#,
                &[(r#"{"width":"100%"}"#, "10 10 180x80")],
            ),
            (
                r#"{"height":100,"alignItems":"center","justifyContent":"center"}"#,
                &[(r#"{"height":"50%"}"#, "50 25 100x50")],
            ),
            (
                r#"{"height":100,"alignItems":"center","gap":10}"#,
                &[(r#"{"flex":"1","minWidth":0,"maxWidth":60}"#, "0 35 60x30")],
            ),
        ];
        for (parent, pictures) in cases {
            for (style, expected) in *pictures {
                let nodes = format!(
                    r#"[
                        {{"kind":"Fill","parent":null}},
                        {{"kind":"Box","parent":0,"style":{parent}}},
                        {{"kind":"Path","parent":1,"style":{style},
                          "props":{{"d":"M0 0H1","viewBox":"0 0 40 20"}}}}
                    ]"#
                );
                assert_eq!(rects(&nodes)[2], *expected, "{style} in {parent}");
            }
        }
    }

    /// Rows and columns whose size follows from what is in them, checked with Chrome. A picture
    /// is 40×20 by itself.
    #[test]
    fn boxes_are_as_large_as_their_pictures() {
        let cases: &[(&str, &[Nested], &str)] = &[
            (
                "a row with several lines",
                &[
                    (
                        "Fill",
                        0,
                        r#""flexDirection":"row","flexWrap":"wrap","alignContent":"flex-start""#,
                    ),
                    ("Path", 0, ""),
                    ("Path", 0, r#""width":60"#),
                    ("Path", 0, r#""width":150"#),
                ],
                "0 0 200x100, 0 0 40x30, 40 0 60x30, 0 30 150x75",
            ),
            (
                "a row that is as high as its content",
                &[
                    ("Fill", 0, ""),
                    ("Box", 0, ""),
                    ("Path", 1, ""),
                    ("Path", 1, r#""width":60"#),
                    ("Box", 1, r#""width":10,"height":50"#),
                ],
                "0 0 200x100, 0 0 200x50, 0 0 100x50, 100 0 60x50, 160 0 10x50",
            ),
            (
                "the same, in a row with several lines",
                &[
                    (
                        "Fill",
                        0,
                        r#""flexDirection":"row","flexWrap":"wrap","alignContent":"flex-start""#,
                    ),
                    ("Box", 0, r#""width":120"#),
                    ("Path", 1, r#""padding":5"#),
                ],
                "0 0 200x100, 0 0 120x30, 0 0 50x30",
            ),
            (
                "a card that is as wide as the caption below its picture",
                &[
                    ("Fill", 0, r#""alignItems":"center""#),
                    ("Box", 0, r#""flexDirection":"column","padding":5"#),
                    ("Path", 1, ""),
                    ("Box", 1, r#""width":80,"height":10"#),
                ],
                "0 0 200x100, 55 0 90x60, 60 5 80x40, 60 45 80x10",
            ),
            (
                "two columns of the same width",
                &[
                    ("Fill", 0, ""),
                    ("Box", 0, r#""gap":20"#),
                    ("Box", 1, r#""flexDirection":"column","flex":1"#),
                    ("Path", 2, ""),
                    ("Box", 1, r#""flexDirection":"column","flex":1"#),
                    ("Path", 4, ""),
                ],
                "0 0 200x100, 0 0 200x45, 0 0 90x45, 0 0 90x45, 110 0 90x45, 110 0 90x45",
            ),
            (
                "pictures that may not be wider than their column",
                &[
                    ("Fill", 0, ""),
                    (
                        "Box",
                        0,
                        r#""flexDirection":"column","width":30,"alignItems":"flex-start""#,
                    ),
                    ("Path", 1, r#""maxWidth":"100%""#),
                    ("Path", 1, r#""width":"100%""#),
                ],
                "0 0 200x100, 0 0 30x30, 0 0 30x15, 0 15 30x15",
            ),
            (
                "a row whose height is known only in the end",
                &[
                    ("Fill", 0, ""),
                    ("Box", 0, r#""flexGrow":1"#),
                    ("Path", 1, r#""maxHeight":50"#),
                ],
                "0 0 200x100, 0 0 200x100, 0 0 100x50",
            ),
            (
                "a row that is narrower than its picture",
                &[
                    ("Fill", 0, r#""alignItems":"flex-start""#),
                    ("Box", 0, r#""alignSelf":"center""#),
                    ("Box", 1, r#""maxWidth":60,"minHeight":40"#),
                    ("Path", 2, ""),
                ],
                "0 0 200x100, 70 0 60x40, 70 0 60x40, 70 0 80x40",
            ),
            (
                "a row of equal parts that is as wide as its content",
                &[
                    ("Fill", 0, r#""alignItems":"center""#),
                    ("Box", 0, r#""gap":10"#),
                    ("Path", 1, r#""flex":1"#),
                    ("Path", 1, r#""flex":1"#),
                    ("Path", 1, r#""flex":1"#),
                ],
                "0 0 200x100, 30 0 140x20, 30 0 40x20, 80 0 40x20, 130 0 40x20",
            ),
            (
                "the same with parts that may be narrower than their pictures",
                &[
                    ("Fill", 0, r#""alignItems":"center""#),
                    ("Box", 0, r#""gap":10"#),
                    ("Path", 1, r#""flex":1,"minWidth":0"#),
                    ("Path", 1, r#""flex":1,"minWidth":0"#),
                    ("Path", 1, r#""flex":1,"minWidth":0"#),
                ],
                "0 0 200x100, 30 0 140x20, 30 0 40x20, 80 0 40x20, 130 0 40x20",
            ),
            (
                "a column with several lines, whose width isn't that of its pictures",
                &[
                    (
                        "Fill",
                        0,
                        r#""flexWrap":"wrap","alignContent":"flex-start""#,
                    ),
                    ("Path", 0, ""),
                    ("Path", 0, r#""height":60"#),
                    ("Path", 0, r#""height":50"#),
                ],
                "0 0 200x100, 0 0 120x20, 0 20 120x60, 120 0 100x50",
            ),
        ];
        for (name, nodes, expected) in cases {
            assert_eq!(nested(nodes), *expected, "{name}");
        }
    }

    /// The cache only knows a part of what the size of a box depends on, so it could give a size
    /// that was right for something else.
    #[test]
    fn the_cache_does_not_change_anything() {
        const BOXES: [&str; 14] = [
            "",
            r#""flexDirection":"column""#,
            r#""flexWrap":"wrap""#,
            r#""flexGrow":1"#,
            r#""flex":1,"minWidth":0"#,
            r#""alignSelf":"center""#,
            r#""alignItems":"flex-start""#,
            r#""alignItems":"center","flexDirection":"column""#,
            r#""maxWidth":60,"minHeight":40"#,
            r#""height":50"#,
            r#""width":70,"padding":5"#,
            r#""width":"50%","gap":7"#,
            r#""position":"absolute","right":5"#,
            r#""maxHeight":30"#,
        ];
        const PICTURES: [&str; 8] = [
            "",
            r#""maxHeight":50"#,
            r#""minWidth":60"#,
            r#""flex":1"#,
            r#""width":"100%""#,
            r#""height":30,"alignSelf":"flex-end""#,
            r#""maxWidth":"100%","minWidth":0"#,
            r#""flexGrow":1,"padding":3"#,
        ];
        let mut state = 1_u64;
        let mut random = |below: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % below
        };
        for _ in 0..3000 {
            let mut nodes: Vec<Nested> = vec![("Fill", 0, BOXES[random(BOXES.len())])];
            // The box that was added last, if it can have children, and those around it.
            let mut open = vec![0];
            for id in 1..=2 + random(6) as u32 {
                open.truncate(1 + random(open.len()));
                let parent = open[open.len() - 1];
                nodes.push(if random(2) == 0 {
                    open.push(id);
                    ("Box", parent, BOXES[random(BOXES.len())])
                } else {
                    ("Path", parent, PICTURES[random(PICTURES.len())])
                });
            }
            let with_cache = nested(&nodes);
            boxes::WITHOUT_CACHE.set(true);
            let without = nested(&nodes);
            boxes::WITHOUT_CACHE.set(false);
            assert_eq!(with_cache, without, "{nodes:?}");
        }
    }

    #[test]
    fn a_column_without_a_height_does_not_wrap() {
        let column = |style: &str| {
            nested(&[
                ("Fill", 0, r#""alignItems":"flex-start""#),
                (
                    "Box",
                    0,
                    &format!(r#""flexDirection":"column","flexWrap":"wrap"{style}"#),
                ),
                ("Box", 1, r#""width":20,"height":70"#),
                ("Box", 1, r#""width":20,"height":70"#),
            ])
        };
        assert_eq!(column(""), "0 0 200x100, 0 0 20x140, 0 0 20x70, 0 70 20x70");
        assert_eq!(
            column(r#","height":80"#),
            "0 0 200x100, 0 0 40x80, 0 0 20x70, 20 0 20x70"
        );
    }

    /// The kind of an element, its parent and its style.
    type Nested<'a> = (&'a str, u32, &'a str);

    /// The boxes of these elements.
    fn nested(nodes: &[Nested]) -> String {
        let node = |(index, (kind, parent, style)): (usize, &Nested)| {
            let parent = match index {
                0 => "null".to_string(),
                _ => parent.to_string(),
            };
            format!(
                r#"{{"kind":"{kind}","parent":{parent},"style":{{{style}}},
                    "props":{{"d":"M0 0H1","viewBox":"0 0 40 20"}}}}"#
            )
        };
        let nodes: Vec<_> = nodes.iter().enumerate().map(node).collect();
        rects(&format!("[{}]", nodes.join(","))).join(", ")
    }

    #[test]
    fn a_path_without_a_view_box_is_as_large_as_its_outline() {
        let path = |style: &str| {
            let nodes = format!(
                r#"[
                    {{"kind":"Box","parent":null,"style":{{"alignItems":"flex-start"}}}},
                    {{"kind":"Path","parent":0,"style":{style},"props":{{"d":"M10 5H40V20"}}}}
                ]"#
            );
            rects(&nodes).swap_remove(1)
        };
        assert_eq!(path("{}"), "0 0 40x20");
        // It has no shape to keep, because a unit stays a pixel.
        assert_eq!(path(r#"{"width":80}"#), "0 0 80x20");
        assert_eq!(path(r#"{"height":10,"padding":5}"#), "0 0 50x10");
    }

    #[test]
    fn text_sizes_its_box_and_wraps_at_the_width_it_gets() {
        let text = |style: &str| {
            let (boxes, paragraphs) = laid_out(&format!(
                r#"[
                    {{"kind":"Fill","parent":null,"style":{{"alignItems":"flex-start"}}}},
                    {{"kind":"Text","parent":0,"style":{{"fontFamily":"Test","fontSize":20,"padding":5{style}}}}},
                    {{"kind":"Run","parent":1,"text":"one two three"}}
                ]"#
            ));
            (boxes[1], line_count(paragraphs[1].as_ref().unwrap()))
        };
        let (free, lines) = text("");
        assert_eq!(lines, 1);
        assert_eq!(free.rect.height, 35.0);
        assert_eq!(free.content_box().height, 25.0);
        let (wrapped, lines) = text(r#","width":80"#);
        // The 70 pixels inside the padding are too narrow for "one two".
        assert_eq!(lines, 3);
        assert_eq!(wrapped.rect.width, 80.0);
        assert_eq!(wrapped.rect.height, 85.0);
    }

    #[test]
    fn text_keeps_its_line_when_its_box_is_rounded_down() {
        let nodes = r#"[
            {"kind":"Fill","parent":null,"style":{"alignItems":"flex-start"}},
            {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":19}},
            {"kind":"Run","parent":1,"text":"one two three"}
        ]"#;
        let (boxes, paragraphs) = laid_out(nodes);
        let paragraph = paragraphs[1].as_ref().unwrap();
        assert_eq!(line_count(paragraph), 1);

        // The case is only tested if the whole pixels are too narrow for the text.
        let tree = tree(nodes);
        let mut unbroken = TextEngine::new(test_fonts())
            .paragraphs(&tree, &styles(&tree))
            .unwrap();
        let text = unbroken[1].as_mut().unwrap();
        let natural = text.measure(Size::MAX_CONTENT);
        assert!(boxes[1].content_box().width < f64::from(natural.width) - 0.02);
    }

    #[test]
    fn text_of_different_sizes_can_share_a_baseline() {
        let boxes = boxes(
            r#"[
                {"kind":"Box","parent":null,"style":{"alignItems":"baseline"}},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":40}},
                {"kind":"Run","parent":1,"text":"A"},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":20,"paddingTop":3}},
                {"kind":"Run","parent":3,"text":"b"}
            ]"#,
        );
        // Quicksand's baseline is 1 font size below the top: 40 = y + 3 + 20.
        assert_eq!(boxes[1].rect.y, 0.0);
        assert_eq!(boxes[3].rect.y, 17.0);
    }

    #[test]
    fn empty_text_has_no_baseline_to_align() {
        let boxes = boxes(
            r#"[
                {"kind":"Box","parent":null,"style":{"alignItems":"baseline"}},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":40}},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":20}},
                {"kind":"Run","parent":2,"text":"b"}
            ]"#,
        );
        assert_eq!(boxes[1].rect.height, 0.0);
        assert_eq!(boxes[2].rect.y, 0.0);
    }
}

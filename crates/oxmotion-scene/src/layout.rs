use oxmotion_core::{ElementTree, Rect};
use taffy::prelude::length;
use taffy::{AvailableSpace, Baselines, NodeId, ResolveOrZero, Size, TaffyTree};

use crate::picture::Picture;
use crate::style::Style;
use crate::text::Paragraph;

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
    let mut taffy: TaffyTree<usize> = TaffyTree::with_capacity(tree.nodes.len() + 1);
    let node_added = "a new taffy tree accepts every node";
    let frame = taffy
        .new_leaf(taffy::Style {
            size: Size {
                width: length(width as f32),
                height: length(height as f32),
            },
            flex_direction: taffy::FlexDirection::Column,
            position: taffy::Position::Relative,
            ..taffy::Style::default()
        })
        .expect(node_added);
    let mut ids: Vec<Option<NodeId>> = Vec::with_capacity(tree.nodes.len());
    for (index, (node, style)) in tree.nodes.iter().zip(styles).enumerate() {
        if node.kind.is_inline() {
            ids.push(None);
            continue;
        }
        let id = taffy
            .new_leaf_with_context(style.layout.clone(), index)
            .expect(node_added);
        let parent = node.parent.and_then(|p| ids[p as usize]).unwrap_or(frame);
        taffy.add_child(parent, id).expect(node_added);
        ids.push(Some(id));
    }

    taffy
        .compute_layout_with_measure(
            frame,
            Size {
                width: AvailableSpace::Definite(width as f32),
                height: AvailableSpace::Definite(height as f32),
            },
            |inputs, _, index, style| {
                let no_calc = |_, _| 0.0;
                let index = index.map(|index| *index);
                if let Some(picture) = index.and_then(|index| pictures[index].as_ref()) {
                    let size = picture.measure(&inputs, style);
                    return taffy::compute_leaf_layout(inputs, style, no_calc, |_, _| size);
                }
                let mut paragraph = index.and_then(|index| paragraphs[index].as_mut());
                let mut output =
                    taffy::compute_leaf_layout(inputs, style, no_calc, |_, available| {
                        // The known size taffy passes here still has the border and
                        // padding in it. `available` is what is left inside them.
                        paragraph
                            .as_mut()
                            .map_or(Size::ZERO, |p| p.measure(available))
                    });
                // For `alignItems: baseline`.
                if let Some(baseline) = paragraph.and_then(|p| p.first_baseline()) {
                    let above = |side: taffy::LengthPercentage| {
                        side.resolve_or_zero(inputs.parent_size.width, no_calc)
                    };
                    let top = above(style.border.top) + above(style.padding.top);
                    output.baselines = Baselines::from_first(Some(top + baseline));
                }
                output
            },
        )
        .expect("the frame is part of the taffy tree");

    let sides = |r: taffy::Rect<f32>| [r.top, r.right, r.bottom, r.left].map(f64::from);
    let mut boxes: Vec<LayoutBox> = Vec::with_capacity(tree.nodes.len());
    for (index, id) in ids.iter().enumerate() {
        let Some(id) = *id else {
            boxes.push(LayoutBox::default());
            continue;
        };
        let origin = tree.nodes[index]
            .parent
            .map_or(Rect::default(), |parent| boxes[parent as usize].rect);
        let placed = taffy.layout(id).expect("the node is part of the tree");
        boxes.push(LayoutBox {
            rect: Rect::new(
                origin.x + f64::from(placed.location.x),
                origin.y + f64::from(placed.location.y),
                f64::from(placed.size.width),
                f64::from(placed.size.height),
            ),
            border: sides(placed.border),
            padding: sides(placed.padding),
        });
        if let Some(paragraph) = &mut paragraphs[index] {
            // The rounded width could be too narrow for the last word.
            let exact = taffy.unrounded_layout(id);
            let edges = [exact.border, exact.padding].map(|r| r.left + r.right);
            paragraph.break_lines(exact.size.width - edges[0] - edges[1]);
        }
    }
    boxes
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
        let pictures = PictureReader::default().pictures(&tree, &styles, &mut warnings);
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

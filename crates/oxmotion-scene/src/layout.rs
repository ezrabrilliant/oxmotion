use oxmotion_core::{ElementTree, Rect};
use taffy::prelude::length;
use taffy::{AvailableSpace, Baselines, NodeId, ResolveOrZero, Size, TaffyTree};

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

/// Lays out the tree in a frame of `width` × `height` pixels. `styles` and `paragraphs`
/// have one entry per node; a `<Text>` has a paragraph. The result has one box per node.
/// `<Span>` and text nodes, which have no box of their own, keep an empty one.
pub(crate) fn layout(
    tree: &ElementTree,
    styles: &[Style],
    paragraphs: &mut [Option<Paragraph>],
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
                let mut paragraph = index.and_then(|index| paragraphs[*index].as_mut());
                let mut output =
                    taffy::compute_leaf_layout(inputs, style, no_calc, |_, available| {
                        // The known size taffy passes here still has the border and
                        // padding in it. `available` is what is left inside them.
                        paragraph
                            .as_mut()
                            .map_or(Size::ZERO, |p| p.measure(Size::NONE, available))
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
        let boxes = layout(&tree, &styles, &mut paragraphs, 200, 100);
        (boxes, paragraphs)
    }

    /// How many lines the text of a paragraph is on: one per baseline.
    fn line_count(paragraph: &Paragraph) -> usize {
        let (runs, _) = paragraph.glyph_runs(Point::default());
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
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":2,"style":{"width":10.4}}
                ]"#
            )[4],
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
        let natural = text.measure(
            Size {
                width: None,
                height: None,
            },
            Size::MAX_CONTENT,
        );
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

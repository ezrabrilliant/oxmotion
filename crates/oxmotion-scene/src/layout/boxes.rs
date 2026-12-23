//! The boxes of a frame, in the form in which taffy works on them.

use taffy::{
    AvailableSpace, Baselines, Cache, CacheTree, CalcHandle, Display, FlexWrap, Layout,
    LayoutInput, LayoutOutput, NodeId, RequestedAxis, ResolveOrZero, RunMode, Size, Style,
};

use crate::picture::Picture;
use crate::text::Paragraph;

/// What a box contains.
pub(super) enum Content<'a> {
    /// Other boxes, or nothing.
    Boxes,
    Text(&'a mut Paragraph),
    Picture(&'a Picture),
}

struct Node<'a> {
    style: &'a Style,
    content: Content<'a>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    /// Whether it is as high as its content, in the layout that is being worked on. In CSS,
    /// nothing in it can depend on such a height.
    is_height_open: bool,
    /// The absolutely positioned boxes that are placed relative to this one.
    absolute: Vec<NodeId>,
    cache: Cache,
    exact: Layout,
    rounded: Layout,
}

/// The first box that is added is the frame.
pub(super) struct Boxes<'a> {
    nodes: Vec<Node<'a>>,
}

impl<'a> Boxes<'a> {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(capacity),
        }
    }

    /// Adds a box as the last child of `parent`.
    pub(super) fn add(
        &mut self,
        parent: Option<NodeId>,
        style: &'a Style,
        content: Content<'a>,
    ) -> NodeId {
        let id = NodeId::from(self.nodes.len());
        self.nodes.push(Node {
            style,
            content,
            parent,
            children: Vec::new(),
            is_height_open: false,
            absolute: Vec::new(),
            cache: Cache::new(),
            exact: Layout::new(),
            rounded: Layout::new(),
        });
        if let Some(parent) = parent {
            self.node_mut(parent).children.push(id);
        }
        id
    }

    /// Finds the place of every box, with this much space for the frame.
    pub(super) fn compute(&mut self, space: Size<AvailableSpace>) {
        let frame = NodeId::from(0_usize);
        taffy::compute_root_layout(self, frame, space);
        taffy::round_layout(self, frame);
    }

    /// Where a box is in its parent, before its edges are moved to whole pixels.
    pub(super) fn exact(&self, id: NodeId) -> &Layout {
        &self.node(id).exact
    }

    /// Where a box is in its parent, with its edges at whole pixels of the frame.
    pub(super) fn rounded(&self, id: NodeId) -> &Layout {
        &self.node(id).rounded
    }

    /// Breaks the lines of every paragraph for the width that it got.
    pub(super) fn break_lines(&mut self) {
        for node in &mut self.nodes {
            if let Content::Text(paragraph) = &mut node.content {
                // The rounded width could be too narrow for the last word.
                let edges = [node.exact.border, node.exact.padding].map(|r| r.left + r.right);
                paragraph.break_lines(node.exact.size.width - edges[0] - edges[1]);
            }
        }
    }

    fn node(&self, id: NodeId) -> &Node<'a> {
        &self.nodes[usize::from(id)]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node<'a> {
        &mut self.nodes[usize::from(id)]
    }

    /// CSS makes a row without a width of its own as wide as its content likes to be, if there is
    /// space for it. In a known space, taffy adds up where the boxes in it start to grow instead,
    /// which is 0 for `flex: 1`.
    fn prepare_row(&mut self, id: NodeId, inputs: &mut LayoutInput) {
        let (None, AvailableSpace::Definite(space)) =
            (inputs.known_dimensions.width, inputs.available_space.width)
        else {
            return;
        };
        let mut width = |space| {
            let only_width = LayoutInput {
                run_mode: RunMode::ComputeSize,
                axis: RequestedAxis::Horizontal,
                available_space: Size {
                    width: space,
                    ..inputs.available_space
                },
                ..*inputs
            };
            let output = taffy::LayoutPartialTree::compute_child_layout(self, id, only_width);
            output.size.width
        };
        let widest = width(AvailableSpace::MaxContent);
        inputs.known_dimensions.width = Some(if widest <= space {
            widest
        } else {
            let narrowest = width(AvailableSpace::MinContent);
            space.max(narrowest).min(widest)
        });
    }

    /// Two things that CSS does differently from taffy in a column.
    fn prepare_column(&mut self, id: NodeId, inputs: &mut LayoutInput) {
        // CSS decides on the width of a box before its height. taffy finds both at once, which
        // goes wrong in a column that is as wide as its content: the height of a picture or a
        // text depends on the width, which only the widest child decides.
        let is_open = inputs.known_dimensions.width.is_none();
        if is_open && inputs.axis != RequestedAxis::Horizontal {
            let only_width = LayoutInput {
                run_mode: RunMode::ComputeSize,
                axis: RequestedAxis::Horizontal,
                ..*inputs
            };
            let output = taffy::LayoutPartialTree::compute_child_layout(self, id, only_width);
            inputs.known_dimensions.width = Some(output.size.width);
        }
        // A column without a height of its own is as high as it needs to be. It doesn't wrap
        // where its parent ends.
        inputs.available_space.height = AvailableSpace::MaxContent;
    }

    /// What is known about the size of a box while the rest of it is worked out.
    ///
    /// To find out how wide the boxes in a row are, taffy first gives them the height that they
    /// would be stretched to. That is right if the row has a height. If it is as high as its
    /// content, or if it has several lines, each line is as high as what is in it, so this
    /// height is only a guess. In CSS, the boxes then have their own size, and are stretched
    /// later. It matters for pictures, whose width follows from the height. The same goes for
    /// the width in a column.
    fn known_size(&self, id: NodeId, inputs: &LayoutInput) -> Size<Option<f32>> {
        let node = self.node(id);
        let mut known = inputs.known_dimensions;
        let Some(parent) = node.parent.map(|parent| self.node(parent)) else {
            return known;
        };
        if node.style.position.is_out_of_flow() {
            return known;
        }
        let has_one_line = parent.style.flex_wrap == FlexWrap::NoWrap;
        if is_row(parent.style) {
            let is_sure =
                has_one_line && inputs.parent_size.height.is_some() && !parent.is_height_open;
            if known.width.is_none() && node.style.size.height.is_auto() && !is_sure {
                known.height = None;
            }
        } else {
            let is_sure = has_one_line && inputs.parent_size.width.is_some();
            if known.height.is_none() && node.style.size.width.is_auto() && !is_sure {
                known.width = None;
            }
        }
        known
    }

    fn lay_out(&mut self, id: NodeId, mut inputs: LayoutInput) -> LayoutOutput {
        let node = self.node(id);
        let style = node.style;
        if style.display == Display::None {
            return taffy::compute_hidden_layout(self, id);
        }
        if !node.children.is_empty() {
            if is_row(style) {
                self.prepare_row(id, &mut inputs);
            } else {
                self.prepare_column(id, &mut inputs);
            }
            self.node_mut(id).is_height_open = inputs.known_dimensions.height.is_some()
                && !inputs.known_dimensions_are_definite.height;
            return taffy::compute_flexbox_layout(self, id, inputs);
        }
        match &mut self.node_mut(id).content {
            Content::Boxes => taffy::compute_leaf_layout(inputs, style, no_calc, |_, _| Size::ZERO),
            Content::Picture(picture) => {
                let size = picture.measure(&inputs, style);
                taffy::compute_leaf_layout(inputs, style, no_calc, |_, _| size)
            }
            Content::Text(paragraph) => {
                let mut output =
                    taffy::compute_leaf_layout(inputs, style, no_calc, |_, available| {
                        // The known size taffy passes here still has the border and padding in
                        // it. `available` is what is left inside them.
                        paragraph.measure(available)
                    });
                // For `alignItems: baseline`.
                if let Some(baseline) = paragraph.first_baseline() {
                    let above = |side: taffy::LengthPercentage| {
                        side.resolve_or_zero(inputs.parent_size.width, no_calc)
                    };
                    let top = above(style.border.top) + above(style.padding.top);
                    output.baselines = Baselines::from_first(Some(top + baseline));
                }
                output
            }
        }
    }
}

/// There are no `calc()` values in our styles.
fn no_calc(_: CalcHandle, _: f32) -> f32 {
    0.0
}

fn is_row(style: &Style) -> bool {
    use taffy::FlexDirection::{Row, RowReverse};
    matches!(style.flex_direction, Row | RowReverse)
}

impl taffy::TraversePartialTree for Boxes<'_> {
    type ChildIter<'b>
        = std::iter::Copied<std::slice::Iter<'b, NodeId>>
    where
        Self: 'b;

    fn child_ids(&self, id: NodeId) -> Self::ChildIter<'_> {
        self.node(id).children.iter().copied()
    }

    fn child_count(&self, id: NodeId) -> usize {
        self.node(id).children.len()
    }

    fn get_child_id(&self, id: NodeId, index: usize) -> NodeId {
        self.node(id).children[index]
    }
}

impl taffy::TraverseTree for Boxes<'_> {}

impl taffy::LayoutPartialTree for Boxes<'_> {
    type CoreContainerStyle<'b>
        = &'b Style
    where
        Self: 'b;

    type CustomIdent = String;

    fn get_core_container_style(&self, id: NodeId) -> &Style {
        self.node(id).style
    }

    fn set_unrounded_layout(&mut self, id: NodeId, layout: &Layout) {
        self.node_mut(id).exact = *layout;
    }

    fn compute_child_layout(&mut self, id: NodeId, inputs: LayoutInput) -> LayoutOutput {
        // Something around it is hidden.
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return taffy::compute_hidden_layout(self, id);
        }
        let mut inputs = inputs;
        if self.node(id).style.display != Display::None {
            // The cache has to see this: it doesn't know what this depends on.
            inputs.known_dimensions = self.known_size(id, &inputs);
        }
        taffy::compute_cached_layout(self, id, inputs, |boxes, id, inputs| {
            let mut output = boxes.lay_out(id, inputs);
            if inputs.run_mode == RunMode::PerformLayout {
                taffy::compute_oof_layout(boxes, id, &mut output);
            }
            output
        })
    }
}

impl taffy::LayoutContainingBlock for Boxes<'_> {
    type OofItemStyle<'b>
        = &'b Style
    where
        Self: 'b;

    fn get_oof_item_style(&self, id: NodeId) -> &Style {
        self.node(id).style
    }

    fn clear_hoisted_children(&mut self, id: NodeId) {
        self.node_mut(id).absolute.clear();
    }

    fn add_hoisted_children(&mut self, id: NodeId, hoisted: &[NodeId]) {
        self.node_mut(id).absolute.extend_from_slice(hoisted);
    }
}

#[cfg(test)]
thread_local! {
    /// Whether everything is worked out again each time.
    pub(super) static WITHOUT_CACHE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl CacheTree for Boxes<'_> {
    fn cache_get(&self, id: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        #[cfg(test)]
        if WITHOUT_CACHE.get() {
            return None;
        }
        self.node(id).cache.get(input)
    }

    fn cache_store(&mut self, id: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.node_mut(id).cache.store(input, output);
    }

    fn cache_clear(&mut self, id: NodeId) {
        self.node_mut(id).cache.clear();
    }
}

impl taffy::LayoutFlexboxContainer for Boxes<'_> {
    type FlexboxContainerStyle<'b>
        = &'b Style
    where
        Self: 'b;

    type FlexboxItemStyle<'b>
        = &'b Style
    where
        Self: 'b;

    fn get_flexbox_container_style(&self, id: NodeId) -> &Style {
        self.node(id).style
    }

    fn get_flexbox_child_style(&self, id: NodeId) -> &Style {
        self.node(id).style
    }
}

impl taffy::RoundTree for Boxes<'_> {
    fn get_unrounded_layout(&self, id: NodeId) -> Layout {
        self.node(id).exact
    }

    fn set_final_layout(&mut self, id: NodeId, layout: &Layout) {
        self.node_mut(id).rounded = *layout;
    }

    fn is_out_of_flow(&self, id: NodeId) -> bool {
        let style = self.node(id).style;
        style.position.is_out_of_flow() && style.display != Display::None
    }

    fn hoisted_child_count(&self, id: NodeId) -> usize {
        self.node(id).absolute.len()
    }

    fn get_hoisted_child_id(&self, id: NodeId, index: usize) -> NodeId {
        self.node(id).absolute[index]
    }
}

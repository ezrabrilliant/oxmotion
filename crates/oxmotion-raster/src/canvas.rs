use glifo::{GlyphRunBackend, GlyphRunBuilder};
use vello_common::filter_effects::Filter;
use vello_common::kurbo::{Affine, BezPath};
use vello_common::paint::PaintType;
use vello_common::peniko::{BlendMode, FontData};
use vello_cpu::{CpuGlyphRunBackend, RenderContext, Resources};

/// What the painter draws on. vello's backends have the same functions for this, but no
/// trait in common.
pub(crate) trait Canvas {
    type Glyphs<'a>: GlyphRunBackend<'a>
    where
        Self: 'a;

    fn set_transform(&mut self, transform: Affine);
    fn set_paint(&mut self, paint: impl Into<PaintType>);
    fn set_paint_transform(&mut self, transform: Affine);
    fn reset_paint_transform(&mut self);
    fn fill_path(&mut self, path: &BezPath);
    fn push_clip_path(&mut self, path: &BezPath);
    /// Undoes `push_clip_path`.
    fn pop_clip(&mut self);
    fn push_clip_layer(&mut self, path: &BezPath);
    fn push_filter_layer(&mut self, filter: Filter);
    fn push_group(&mut self, blend: BlendMode, opacity: f32);
    /// Undoes the last `push_clip_layer`, `push_filter_layer` or `push_group`.
    fn pop_layer(&mut self);
    /// Starts drawing glyphs. `transform` is the one that is set.
    fn glyph_run(
        &mut self,
        font: &FontData,
        transform: Affine,
    ) -> GlyphRunBuilder<'_, Self::Glyphs<'_>>;
}

/// The functions that are the same for every backend, called on `self.context`.
macro_rules! same_for_every_backend {
    () => {
        fn set_transform(&mut self, transform: Affine) {
            self.context.set_transform(transform);
        }

        fn set_paint(&mut self, paint: impl Into<PaintType>) {
            self.context.set_paint(paint);
        }

        fn set_paint_transform(&mut self, transform: Affine) {
            self.context.set_paint_transform(transform);
        }

        fn reset_paint_transform(&mut self) {
            self.context.reset_paint_transform();
        }

        fn fill_path(&mut self, path: &BezPath) {
            self.context.fill_path(path);
        }

        fn push_clip_path(&mut self, path: &BezPath) {
            self.context.push_clip_path(path);
        }

        fn pop_clip(&mut self) {
            self.context.pop_clip();
        }

        fn push_clip_layer(&mut self, path: &BezPath) {
            self.context.push_clip_layer(path);
        }

        fn push_filter_layer(&mut self, filter: Filter) {
            self.context.push_filter_layer(filter);
        }

        fn push_group(&mut self, blend: BlendMode, opacity: f32) {
            self.context
                .push_layer(None, Some(blend), Some(opacity), None, None);
        }

        fn pop_layer(&mut self) {
            self.context.pop_layer();
        }
    };
}

/// Draws with vello_cpu.
pub(crate) struct CpuCanvas<'c> {
    pub context: &'c mut RenderContext,
    pub resources: &'c mut Resources,
}

impl Canvas for CpuCanvas<'_> {
    type Glyphs<'a>
        = CpuGlyphRunBackend<'a>
    where
        Self: 'a;

    same_for_every_backend!();

    fn glyph_run(
        &mut self,
        font: &FontData,
        _: Affine,
    ) -> GlyphRunBuilder<'_, CpuGlyphRunBackend<'_>> {
        self.context.glyph_run(self.resources, font)
    }
}

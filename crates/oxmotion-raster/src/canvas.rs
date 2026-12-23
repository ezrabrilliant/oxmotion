use std::sync::Arc;

use glifo::{GlyphPrepCache, GlyphRunBackend, GlyphRunBuilder};
use vello_common::filter_effects::Filter;
use vello_common::kurbo::{Affine, BezPath};
use vello_common::paint::{ImageSource, PaintType};
use vello_common::peniko::{BlendMode, Fill, FontData};
use vello_common::pixmap::Pixmap;
use vello_cpu::{CpuGlyphRunBackend, RenderContext, Resources};
use vello_gpu::Scene;

use crate::gpu::{Pictures, PicturesBackend};

/// What the painter draws on. vello's backends have the same functions for this, but no
/// trait in common.
pub(crate) trait Canvas {
    type Glyphs<'a>: GlyphRunBackend<'a>
    where
        Self: 'a;

    /// The most pixels that a picture of a shadow can have before a blur filter is faster.
    const MAX_SHADOW_PIXELS: usize;

    /// Whether a picture that is turned by less than 1/4096 is drawn as if it weren't turned,
    /// unless its quality is `High`.
    const IGNORES_SMALL_TURNS: bool;

    /// Makes a premultiplied picture ready to paint with. It is used in this frame only.
    fn add_picture(&mut self, picture: Pixmap) -> ImageSource;
    /// Like `add_picture`, for one that other frames use, too.
    fn add_shared_picture(&mut self, picture: Arc<Pixmap>) -> ImageSource;
    fn set_transform(&mut self, transform: Affine);
    fn set_paint(&mut self, paint: impl Into<PaintType>);
    fn set_paint_transform(&mut self, transform: Affine);
    fn reset_paint_transform(&mut self);
    /// How the paths that follow are mixed with what is below them.
    fn set_blend_mode(&mut self, blend: BlendMode);
    /// How to tell the inside of the paths that follow, also of clips.
    fn set_fill_rule(&mut self, rule: Fill);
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

        fn set_blend_mode(&mut self, blend: BlendMode) {
            self.context.set_blend_mode(blend);
        }

        fn set_fill_rule(&mut self, rule: Fill) {
            self.context.set_fill_rule(rule);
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

    const MAX_SHADOW_PIXELS: usize = usize::MAX;
    const IGNORES_SMALL_TURNS: bool = true;

    same_for_every_backend!();

    fn add_picture(&mut self, picture: Pixmap) -> ImageSource {
        ImageSource::Pixmap(Arc::new(picture))
    }

    fn add_shared_picture(&mut self, picture: Arc<Pixmap>) -> ImageSource {
        ImageSource::Pixmap(picture)
    }

    fn glyph_run(
        &mut self,
        font: &FontData,
        _: Affine,
    ) -> GlyphRunBuilder<'_, CpuGlyphRunBackend<'_>> {
        self.context.glyph_run(self.resources, font)
    }
}

/// Draws with vello_gpu.
pub(crate) struct GpuCanvas<'c> {
    pub context: &'c mut Scene,
    pub outlines: &'c mut GlyphPrepCache,
    pub pictures: &'c mut Pictures,
}

impl Canvas for GpuCanvas<'_> {
    type Glyphs<'a>
        = PicturesBackend<'a>
    where
        Self: 'a;

    /// Measured on an RTX 4070 SUPER. The processor makes the picture, and it has to be copied
    /// to the GPU.
    const MAX_SHADOW_PIXELS: usize = 200_000;
    /// It couldn't draw `High` either, without a feature that oxmotion doesn't enable.
    const IGNORES_SMALL_TURNS: bool = false;

    same_for_every_backend!();

    fn add_picture(&mut self, picture: Pixmap) -> ImageSource {
        self.pictures.add(Arc::new(picture))
    }

    fn add_shared_picture(&mut self, picture: Arc<Pixmap>) -> ImageSource {
        self.pictures.add_shared(picture)
    }

    fn glyph_run(
        &mut self,
        font: &FontData,
        transform: Affine,
    ) -> GlyphRunBuilder<'_, PicturesBackend<'_>> {
        let backend = PicturesBackend {
            scene: self.context,
            outlines: self.outlines,
            pictures: self.pictures,
        };
        // Text has a plain colour, so the transform of gradients doesn't matter.
        GlyphRunBuilder::new(font.clone(), transform, Affine::IDENTITY, backend)
    }
}

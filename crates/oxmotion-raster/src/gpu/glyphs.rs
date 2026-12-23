//! Glyphs for vello_gpu.
//!
//! It draws outlines and layers of colour itself. Some emoji fonts, such as Apple's, contain
//! pictures instead, and vello_gpu 0.5 panics when it gets one from its own glyph renderer.
//! This passes the drawing on to it, but replaces each picture with a texture.

use std::ops::RangeInclusive;
use std::sync::Arc;

use glifo::{
    AtlasCacher, AtlasPaint, AtlasSlot, DrawSink, Glyph, GlyphPrepCache, GlyphRenderError,
    GlyphRenderer, GlyphRun, GlyphRunBackend,
};
use vello_common::TextureId;
use vello_common::color::{AlphaColor, Srgb};
use vello_common::kurbo::{Affine, BezPath, Rect};
use vello_common::paint::{Image, ImageSource, PaintType, TextureRegion, Tint};
use vello_common::peniko::BlendMode;
use vello_common::pixmap::Pixmap;
use vello_common::render_state::RenderState;
use vello_gpu::Scene;

/// The pictures of one frame, which become textures.
#[derive(Default)]
pub(crate) struct Pictures(Vec<Picture>);

pub(super) struct Picture {
    pub pixels: Arc<Pixmap>,
    /// Whether other frames use it, too.
    pub is_shared: bool,
}

impl Pictures {
    /// Adds a picture that only this frame has.
    pub fn add(&mut self, pixels: Arc<Pixmap>) -> ImageSource {
        self.push(Picture {
            pixels,
            is_shared: false,
        })
    }

    /// Adds a picture that other frames use, too.
    pub fn add_shared(&mut self, pixels: Arc<Pixmap>) -> ImageSource {
        self.push(Picture {
            pixels,
            is_shared: true,
        })
    }

    fn push(&mut self, picture: Picture) -> ImageSource {
        let transparent = picture.pixels.may_have_transparency();
        self.0.push(picture);
        let id = TextureId(self.0.len() as u64 - 1);
        ImageSource::external_texture(id, TextureRegion::Full, transparent)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (TextureId, &Picture)> {
        (0..).map(TextureId).zip(&self.0)
    }
}

pub(crate) struct PicturesBackend<'a> {
    pub scene: &'a mut Scene,
    pub outlines: &'a mut GlyphPrepCache,
    pub pictures: &'a mut Pictures,
}

impl<'a> GlyphRunBackend<'a> for PicturesBackend<'a> {
    fn atlas_cache(self, _: bool) -> Self {
        self
    }

    fn fill_glyphs<Glyphs>(self, run: GlyphRun<'a>, glyphs: Glyphs) -> Result<(), GlyphRenderError>
    where
        Glyphs: Iterator<Item = Glyph> + Clone,
    {
        let mut sink = Sink {
            scene: self.scene,
            pictures: self.pictures,
        };
        run.build(glyphs, self.outlines.as_mut(), AtlasCacher::Disabled)
            .fill_glyphs(&mut sink)
    }

    fn stroke_glyphs<Glyphs>(self, _: GlyphRun<'a>, _: Glyphs) -> Result<(), GlyphRenderError>
    where
        Glyphs: Iterator<Item = Glyph> + Clone,
    {
        unreachable!("the painter only fills glyphs")
    }

    fn render_decoration<Glyphs>(
        self,
        _: GlyphRun<'a>,
        _: Glyphs,
        _: RangeInclusive<f32>,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
    ) where
        Glyphs: Iterator<Item = Glyph> + Clone,
    {
        unreachable!("the painter only fills glyphs")
    }
}

/// Passes everything on to the scene, except pictures.
struct Sink<'a> {
    scene: &'a mut Scene,
    pictures: &'a mut Pictures,
}

impl DrawSink for Sink<'_> {
    fn set_transform(&mut self, transform: Affine) {
        self.scene.set_transform(transform);
    }

    fn set_paint(&mut self, paint: AtlasPaint) {
        self.scene.set_paint(paint);
    }

    fn set_paint_transform(&mut self, transform: Affine) {
        self.scene.set_paint_transform(transform);
    }

    fn fill_path(&mut self, path: &BezPath) {
        self.scene.fill_path(path);
    }

    fn fill_rect(&mut self, rect: &Rect) {
        self.scene.fill_rect(rect);
    }

    fn push_clip_layer(&mut self, clip: &BezPath) {
        self.scene.push_clip_layer(clip);
    }

    fn push_clip_path(&mut self, clip: &BezPath) {
        self.scene.push_clip_path(clip);
    }

    fn push_clip_rect(&mut self, clip: &Rect) {
        self.scene.push_clip_rect(clip);
    }

    fn push_blend_layer(&mut self, blend: BlendMode) {
        self.scene.push_blend_layer(blend);
    }

    fn pop_layer(&mut self) {
        self.scene.pop_layer();
    }

    fn pop_clip_path(&mut self) {
        self.scene.pop_clip();
    }

    fn width(&self) -> u16 {
        self.scene.width()
    }

    fn height(&self) -> u16 {
        self.scene.height()
    }
}

impl GlyphRenderer for Sink<'_> {
    type SavedState = RenderState;

    fn save_state(&mut self) -> RenderState {
        self.scene.save_current_state()
    }

    fn restore_state(&mut self, state: RenderState) {
        self.scene.restore_state(state);
    }

    fn stroke_path(&mut self, path: &BezPath) {
        self.scene.stroke_path(path);
    }

    fn set_paint_image(&mut self, mut image: Image) {
        if let ImageSource::Pixmap(picture) = image.image {
            image.image = self.pictures.add(picture);
        }
        self.scene.set_paint(image);
    }

    fn set_tint(&mut self, tint: Option<Tint>) {
        self.scene.set_tint(tint);
    }

    fn get_context_color(&self) -> AlphaColor<Srgb> {
        self.scene.get_context_color()
    }

    fn current_paint(&self) -> &PaintType {
        self.scene.paint()
    }

    fn atlas_image_source(&self, slot: &AtlasSlot) -> ImageSource {
        self.scene.atlas_image_source(slot)
    }

    fn atlas_paint_transform(&self, slot: &AtlasSlot) -> Affine {
        self.scene.atlas_paint_transform(slot)
    }
}

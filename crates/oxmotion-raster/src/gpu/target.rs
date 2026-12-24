use std::sync::mpsc;

use glifo::GlyphPrepCache;
use oxmotion_core::{DisplayItem, DisplayList, FrameBuffer, Layer};
use vello_common::geometry::SizeU16;
use vello_common::pixmap::Pixmap;
use vello_gpu::{
    LayersConfig, MemorySettings, RenderOptions, RenderSettings, RenderSize, RenderTarget,
    RenderTargetConfig, Renderer, Resources, Scene, TextureBindings,
};
use wgpu::{BufferUsages, Extent3d, TextureUsages};

use super::{Gpu, PATIENCE, Pictures};
use crate::RasterError;
use crate::canvas::GpuCanvas;
use crate::painter::{Limits, paint};

/// Premultiplied RGBA, like a `FrameBuffer`.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// How much smaller than the largest texture a filter's bitmap stays. vello_gpu adds up to
/// 12 pixels to what the painter asks for.
const TEXTURE_MARGIN: u32 = 32;

/// What it takes to draw frames of one size.
pub(super) struct Target {
    size: RenderSize,
    renderer: Renderer,
    /// Belongs to `renderer`, and can't be used with another one.
    resources: Resources,
    scene: Scene,
    outlines: GlyphPrepCache,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// Where the frame is copied to, for the processor to read.
    buffer: wgpu::Buffer,
}

impl Target {
    pub fn new(gpu: &Gpu, width: u16, height: u16) -> Self {
        let size = RenderSize { width, height };
        let max_side = u16::try_from(gpu.max_texture_side()).unwrap_or(u16::MAX);
        let settings = RenderSettings::default().with_memory_settings(MemorySettings {
            layers_config: LayersConfig {
                max_texture_size: SizeU16::new(max_side),
                ..LayersConfig::default()
            },
            ..MemorySettings::default()
        });
        let config = RenderTargetConfig {
            format: FORMAT,
            width,
            height,
        };
        // vello_gpu compiles all of its shaders here, and none while it draws.
        let turn = gpu.turn_to_create();
        let (renderer, resources) = Renderer::new_with(&gpu.device, &gpu.queue, &config, settings);
        drop(turn);
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
        let texture = texture(gpu, width, height, usage);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = renderer.create_depth_texture_view(&size);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: u64::from(padded_row(width)) * u64::from(height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Target {
            size,
            renderer,
            resources,
            scene: Scene::new(width, height),
            outlines: GlyphPrepCache::default(),
            texture,
            view,
            depth,
            buffer,
        }
    }

    pub fn size(&self) -> (u16, u16) {
        (self.size.width, self.size.height)
    }

    /// vello_gpu keeps the largest temporary layer textures it has needed. Their
    /// size affects rounding when a filter samples them. Start filtered frames
    /// with the same sizes as a still, whichever frames this worker drew before.
    /// A box shadow can also use a blur filter, depending on its size and scale.
    pub fn prepare_for_reuse(&mut self, list: &DisplayList) {
        if list.items.iter().any(|item| match item {
            DisplayItem::Push {
                layer: Layer::Filter(_),
                ..
            } => true,
            DisplayItem::Shadow { std_dev, .. } => *std_dev > 0.0,
            _ => false,
        }) {
            self.renderer.reset_and_shrink(&mut self.resources);
        }
    }

    /// Draws a list and waits for its pixels.
    pub fn draw(&mut self, gpu: &Gpu, list: &DisplayList) -> Result<FrameBuffer, RasterError> {
        self.scene.reset();
        let mut pictures = Pictures::default();
        let mut canvas = GpuCanvas {
            context: &mut self.scene,
            outlines: &mut self.outlines,
            pictures: &mut pictures,
        };
        let max_side = gpu.max_texture_side();
        let limits = Limits {
            layer: (max_side - TEXTURE_MARGIN).into(),
            image: max_side.into(),
        };
        paint(list, &mut canvas, limits)?;
        self.outlines.maintain();

        let mut textures = TextureBindings::new();
        for (id, picture) in pictures.iter() {
            let (width, height) = (picture.pixels.width(), picture.pixels.height());
            if u32::from(width.max(height)) > gpu.max_texture_side() {
                let reason = format!("a font's picture of {width}x{height} pixels is too large");
                return Err(gpu.failed(reason));
            }
            let texture = if picture.is_shared {
                gpu.shared_texture(&picture.pixels, upload)
            } else {
                upload(gpu, &picture.pixels)
            };
            textures.insert(id, texture);
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.renderer
            .render(
                &self.scene,
                &mut self.resources,
                &mut encoder,
                RenderTarget {
                    view: &self.view,
                    depth_view: Some(&self.depth),
                },
                &textures,
                RenderOptions::default(),
            )
            .map_err(|error| gpu.failed(error.to_string()))?;
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row(self.size.width)),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        let submitted = gpu.queue.submit([encoder.finish()]);
        self.read(gpu, submitted)
    }

    /// Waits for the frame, and copies it out of the buffer.
    fn read(
        &self,
        gpu: &Gpu,
        submitted: wgpu::SubmissionIndex,
    ) -> Result<FrameBuffer, RasterError> {
        let (sender, mapped) = mpsc::channel();
        let all = self.buffer.slice(..);
        all.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submitted),
                timeout: Some(PATIENCE),
            })
            .map_err(|error| match error {
                wgpu::PollError::Timeout => gpu.give_up(),
                _ => gpu.failed(error.to_string()),
            })?;
        mapped
            .recv()
            .map_err(|error| gpu.failed(error.to_string()))?
            .map_err(|error| gpu.failed(error.to_string()))?;

        let pixels = {
            let bytes = all
                .get_mapped_range()
                .map_err(|error| gpu.failed(error.to_string()))?;
            copy_pixels(&bytes, self.size.width)
        };
        self.buffer.unmap();
        Ok(FrameBuffer {
            width: self.size.width.into(),
            height: self.size.height.into(),
            pixels,
        })
    }
}

fn texture(gpu: &Gpu, width: u16, height: u16, usage: TextureUsages) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("oxmotion"),
        size: Extent3d {
            width: width.into(),
            height: height.into(),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage,
        view_formats: &[],
    })
}

/// Makes a texture of a picture, which must be premultiplied.
fn upload(gpu: &Gpu, picture: &Pixmap) -> wgpu::TextureView {
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let texture = texture(gpu, picture.width(), picture.height(), usage);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        picture.data_as_u8_slice(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(u32::from(picture.width()) * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The bytes that a row of a frame takes in a buffer. GPUs copy rows in multiples of 256.
fn padded_row(width: u16) -> u32 {
    (u32::from(width) * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Copy only the visible pixels, without clearing a frame that will be overwritten.
/// At common widths such as 1920 and 3840 the rows are already contiguous.
fn copy_pixels(bytes: &[u8], width: u16) -> Vec<u8> {
    let row = usize::from(width) * 4;
    let stride = padded_row(width) as usize;
    if stride == row {
        return bytes.to_vec();
    }
    let rows = bytes.chunks_exact(stride);
    let mut pixels = Vec::with_capacity(rows.len() * row);
    for line in rows {
        pixels.extend_from_slice(&line[..row]);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_keeps_every_pixel_and_skips_row_padding() {
        for width in [1, 63, 64, 65, 1920] {
            let row = usize::from(width) * 4;
            let stride = padded_row(width) as usize;
            let mut bytes = vec![255; stride * 3];
            for (i, line) in bytes.chunks_exact_mut(stride).enumerate() {
                line[..row].fill(i as u8);
            }
            let expected = [vec![0; row], vec![1; row], vec![2; row]].concat();
            assert_eq!(copy_pixels(&bytes, width), expected);
        }
    }

    #[test]
    fn rows_are_padded_to_multiples_of_256_bytes() {
        let rows = [1, 7, 64, 65, 1080, 1920, 3840, u16::MAX].map(padded_row);
        assert_eq!(rows, [256, 256, 256, 512, 4352, 7680, 15360, 262_144]);
    }
}

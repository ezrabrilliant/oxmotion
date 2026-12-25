//! What is behind frosted glass: CSS `backdrop-filter`.
//!
//! Before a list is drawn, each backdrop in it is replaced with a picture. The picture shows what
//! was drawn so far, blurred. As in `shadow`, it can be small, because a blurred picture has no
//! fine detail. So it is drawn small, too, which takes little time even if a lot is behind the
//! glass.
//!
//! The picture lies in the element's own coordinates and ends exactly at the element's edges. That
//! is where the blur has to turn around: colours from outside of the glass must not get into it.

use std::borrow::Cow;
use std::sync::Arc;

use oxmotion_core::{
    BlendMode, DisplayItem, DisplayList, Image, ImagePaint, Layer, Paint, RoundedRect, Shape,
    Transform,
};
use vello_common::fearless_simd::{Level, dispatch, f32x16, prelude::*, u8x16, u32x16};
use vello_common::kurbo::{self, Affine, Rect, Size};
use vello_common::util::narrow;

use crate::convert::{affine, rect};
use crate::{CpuRasterizer, RasterError, Rasterizer};

/// The picture's pixels for each standard deviation, as for shadows. It never has more pixels than
/// the frame has in the same place.
const DETAIL: f64 = 4.0;

/// How far the blur looks, in standard deviations.
const REACH: f64 = 3.0;

/// The most pixels a picture has, and the longest side. Only a glass that fills a frame of 4K or
/// more, with a small blur, would need more. It gets less detail.
const MAX_AREA: f64 = 4096.0 * 4096.0;
const MAX_SIDE: f64 = 16_384.0;

/// Draws what is behind glass. It keeps its memory between frames.
#[derive(Default)]
pub(crate) struct Backdrops {
    rasterizer: Option<Box<CpuRasterizer>>,
}

impl Backdrops {
    /// The list with a picture in place of each backdrop.
    pub fn resolve<'l>(
        &mut self,
        list: &'l DisplayList,
    ) -> Result<Cow<'l, DisplayList>, RasterError> {
        let is_backdrop = |item: &DisplayItem| matches!(item, DisplayItem::Backdrop { .. });
        if !list.items.iter().any(is_backdrop) {
            return Ok(Cow::Borrowed(list));
        }
        let frame = Size::new(list.width.into(), list.height.into());
        let mut items: Vec<DisplayItem> = Vec::with_capacity(list.items.len());
        // Where the open layers start.
        let mut open = Vec::new();
        for item in &list.items {
            match item {
                DisplayItem::Backdrop {
                    shape,
                    std_dev,
                    own_layers,
                    transform,
                } => {
                    // What is behind the glass has no backdrops any more, so that glass behind
                    // glass takes no extra time.
                    let around = &open[..open.len().saturating_sub(*own_layers)];
                    let end = open.get(around.len()).copied().unwrap_or(items.len());
                    let behind = Behind::new(&items[..end], around);
                    let view = View::new(shape, *std_dev, transform, frame);
                    if let Some(view) = view
                        && let Some(image) = self.picture(&view, &behind, frame)?
                    {
                        items.push(DisplayItem::Fill {
                            shape: Shape::Rounded(*shape),
                            paint: Paint::Image(ImagePaint {
                                image: Arc::new(image),
                                place: core(view.place()),
                            }),
                            transform: *transform,
                        });
                    }
                    continue;
                }
                DisplayItem::Push { .. } => open.push(items.len()),
                DisplayItem::Pop => {
                    open.pop();
                }
                _ => {}
            }
            items.push(item.clone());
        }
        Ok(Cow::Owned(DisplayList { items, ..*list }))
    }

    /// `None` if nothing is there.
    fn picture(
        &mut self,
        view: &View,
        behind: &Behind,
        frame: Size,
    ) -> Result<Option<Image>, RasterError> {
        let to_picture = core((affine(&view.transform) * view.place()).inverse());
        let list = DisplayList {
            width: view.columns,
            height: view.rows,
            items: behind.items(&to_picture),
        };
        let rasterizer = self
            .rasterizer
            .get_or_insert_with(|| Box::new(CpuRasterizer::new(0)));
        let mut pixels = rasterizer.render(&list)?.pixels;
        if pixels.iter().skip(3).step_by(4).all(|alpha| *alpha == 0) {
            return Ok(None);
        }
        if behind.is_whole_frame {
            view.extend_edges(&mut pixels, frame);
            // Where a frame is transparent, its video is black. Without this, what is behind the
            // glass would be visible through the blurred picture, and still be sharp.
            for alpha in pixels.iter_mut().skip(3).step_by(4) {
                *alpha = 255;
            }
        }
        let columns = view.columns as usize;
        blur(&mut pixels, columns, view.deviation());
        let (width, height) = (view.columns as u16, view.rows as u16);
        Ok(Some(Image::premultiplied(
            "backdrop", width, height, pixels,
        )))
    }
}

/// The items behind a glass.
struct Behind<'l> {
    items: &'l [DisplayItem],
    /// Which of them are layers that are still open.
    open: Vec<usize>,
    /// Whether nothing limits what is behind.
    is_whole_frame: bool,
}

impl<'l> Behind<'l> {
    /// `open` says where the layers around the glass start.
    fn new(items: &'l [DisplayItem], open: &[usize]) -> Self {
        // What a layer blends with must not be in the layer already.
        let is_limit = |index: &usize| match &items[*index] {
            DisplayItem::Push { layer, .. } => match layer {
                Layer::Group { blend, .. } => *blend != BlendMode::Normal,
                Layer::Mask | Layer::Erase => true,
                Layer::Clip(_) | Layer::Filter(_) => false,
            },
            _ => false,
        };
        let limit = open.iter().rposition(is_limit);
        let start = limit.map_or(0, |limit| open[limit] + 1);
        let open = &open[limit.map_or(0, |limit| limit + 1)..];
        Behind {
            items: &items[start..],
            open: open.iter().map(|index| index - start).collect(),
            is_whole_frame: limit.is_none(),
        }
    }

    /// Everything that is behind, moved by `transform`.
    fn items(&self, transform: &Transform) -> Vec<DisplayItem> {
        let mut items: Vec<DisplayItem> = self
            .items
            .iter()
            .map(|item| item.inside(transform))
            .collect();
        for index in &self.open {
            // The layers around a glass fade and filter it later, together with its backdrop. In
            // it, they are fully visible, so that a glass which fades in doesn't change its look.
            if let DisplayItem::Push { layer, .. } = &mut items[*index]
                && let Layer::Group { .. } | Layer::Filter(_) = layer
            {
                *layer = Layer::Group {
                    opacity: 1.0,
                    blend: BlendMode::Normal,
                };
            }
        }
        items.extend(self.open.iter().map(|_| DisplayItem::Pop));
        items
    }
}

/// Which part of a glass its picture shows, and in how many pixels.
#[derive(Debug, Clone, PartialEq)]
struct View {
    /// In the coordinates of the element.
    area: Rect,
    columns: u32,
    rows: u32,
    std_dev: f64,
    /// That of the element.
    transform: Transform,
}

impl View {
    /// `None` if the glass can't be seen, or doesn't blur.
    fn new(shape: &RoundedRect, std_dev: f32, transform: &Transform, frame: Size) -> Option<Self> {
        let to_frame = affine(transform);
        let to_element = to_frame.inverse();
        let std_dev = f64::from(std_dev);
        let is_normal = to_frame.is_finite() && to_element.is_finite() && std_dev.is_finite();
        let whole = rect(shape);
        if !is_normal || !whole.is_finite() || std_dev <= 0.0 {
            return None;
        }
        let visible = to_element.transform_rect_bbox(frame.to_rect());
        if whole.intersect(visible).is_zero_area() {
            return None;
        }
        // Around what is visible, the blur has to see as much as it can reach.
        let area = whole.intersect(visible.inflate(std_dev * REACH, std_dev * REACH));

        // How long a unit of the element's coordinates is in the frame, on both axes.
        let [a, b, c, d, ..] = to_frame.as_coeffs();
        let pixels = |length: f64, scale: f64| {
            let detail = (DETAIL / std_dev).min(scale);
            (length * detail).ceil().clamp(1.0, MAX_SIDE)
        };
        let columns = pixels(area.width(), a.hypot(b));
        let rows = pixels(area.height(), c.hypot(d));
        let less = (MAX_AREA / (columns * rows)).sqrt().min(1.0);
        Some(View {
            area,
            columns: (columns * less).max(1.0) as u32,
            rows: (rows * less).max(1.0) as u32,
            std_dev,
            transform: *transform,
        })
    }

    /// How large a pixel is in the coordinates of the element.
    fn step(&self) -> (f64, f64) {
        let (columns, rows) = (f64::from(self.columns), f64::from(self.rows));
        (self.area.width() / columns, self.area.height() / rows)
    }

    /// From the picture's pixels to the coordinates of the element.
    fn place(&self) -> Affine {
        let (x, y) = self.step();
        Affine::translate(self.area.origin().to_vec2()) * Affine::scale_non_uniform(x, y)
    }

    /// A background that stops at the frame has no pixels beyond it. Extend
    /// the nearest inside colour into that missing area before blurring, but
    /// preserve anything actually drawn outside (including antialiased edges).
    fn extend_edges(&self, pixels: &mut [u8], frame: Size) {
        let to_frame = affine(&self.transform) * self.place();
        let to_picture = to_frame.inverse();
        let width = self.columns as usize;
        let height = self.rows as usize;
        let bounds = to_frame.transform_rect_bbox(Rect::new(0.0, 0.0, width as f64, height as f64));
        if !to_picture.is_finite() || bounds.intersect(frame.to_rect()) == bounds {
            return;
        }
        // Half the footprint of a sample, including rotation. The source
        // sample must lie inside even after rounding to its pixel centre.
        let [a, b, c, d, ..] = to_frame.as_coeffs();
        let dx = (a.abs() + c.abs()) / 2.0;
        let dy = (b.abs() + d.abs()) / 2.0;
        let inside = |p: f64, length: f64, half: f64| {
            let margin = (2.0 * half).min(length / 2.0);
            p.clamp(margin, length - margin)
        };
        let pixels = pixels.as_chunks_mut::<4>().0;
        for i in 0..pixels.len() {
            let alpha = pixels[i][3];
            if alpha == 255 {
                continue;
            }
            let point =
                to_frame * kurbo::Point::new((i % width) as f64 + 0.5, (i / width) as f64 + 0.5);
            if point.x >= dx
                && point.x <= frame.width - dx
                && point.y >= dy
                && point.y <= frame.height - dy
            {
                continue;
            }
            let source = to_picture
                * kurbo::Point::new(
                    inside(point.x, frame.width, dx),
                    inside(point.y, frame.height, dy),
                );
            let x = (source.x as usize).min(width - 1);
            let y = (source.y as usize).min(height - 1);
            let background = pixels[y * width + x];
            if background[3] == 255 {
                for (channel, value) in pixels[i][..3].iter_mut().zip(background) {
                    let extra = (u16::from(value) * u16::from(255 - alpha) + 127) / 255;
                    *channel = channel.saturating_add(extra as u8);
                }
            }
        }
    }

    /// The standard deviation in the picture's pixels, sideways and downwards.
    fn deviation(&self) -> (f64, f64) {
        let (x, y) = self.step();
        (self.std_dev / x, self.std_dev / y)
    }
}

fn core(transform: Affine) -> Transform {
    Transform(transform.as_coeffs())
}

/// Half of a Gaussian: the weight of the pixel itself, and then those of its neighbours. All of
/// them together, with the other half, are 1.
fn weights(deviation: f64) -> Vec<f32> {
    let reach = (deviation * REACH).ceil().min(4096.0) as i32;
    let weight = |i: i32| (-0.5 * (f64::from(i) / deviation).powi(2)).exp();
    let sum: f64 = (-reach..=reach).map(weight).sum();
    (0..=reach).map(|i| (weight(i) / sum) as f32).collect()
}

/// Where a mirror at both ends of a row shows the pixel `index`.
fn mirrored(index: isize, count: usize) -> usize {
    let place = index.rem_euclid(2 * count as isize) as usize;
    place.min(2 * count - 1 - place)
}

/// Convert the row in order. Only the margins need mirrored addresses, even
/// when the blur reaches across a narrow picture several times.
fn widen(source: &[u8], margin: usize, wide: &mut [f32]) {
    let (before, rest) = wide.split_at_mut(margin * 4);
    let (middle, after) = rest.split_at_mut(source.len());
    for (value, &byte) in middle.iter_mut().zip(source) {
        *value = f32::from(byte);
    }
    let pixels = middle.as_chunks::<4>().0;
    let left = before.as_chunks_mut::<4>().0;
    let right = after.as_chunks_mut::<4>().0;
    for (i, (left, right)) in left.iter_mut().rev().zip(right).enumerate() {
        let from = mirrored(i as isize, pixels.len());
        *left = pixels[from];
        *right = pixels[pixels.len() - 1 - from];
    }
}

/// Blurs premultiplied pixels, sideways and downwards. The picture continues as in a mirror.
fn blur(pixels: &mut [u8], columns: usize, sigma: (f64, f64)) {
    // The AVX2 path packs four pixels at a time. On Apple silicon, keep
    // the original rounding loop so the compiler can vectorize it for NEON.
    #[cfg(target_arch = "x86_64")]
    if let Some(simd) = Level::new().as_avx2() {
        return simd.vectorize(|| blur_rows(simd, pixels, columns, sigma, true));
    }
    dispatch!(Level::baseline(), simd => blur_rows(simd, pixels, columns, sigma, false));
}

#[inline(always)]
fn blur_rows<S: Simd>(
    simd: S,
    pixels: &mut [u8],
    columns: usize,
    (sideways, downwards): (f64, f64),
    pack: bool,
) {
    let row_bytes = columns * 4;
    let rows = pixels.len() / row_bytes;
    let (across, down) = (weights(sideways), weights(downwards));

    // A row with the pixels that a mirror shows before and after it.
    let margin = across.len() - 1;
    let mut wide = vec![0.0_f32; (columns + 2 * margin) * 4];
    // The rows that are blurred sideways. Only those that the blur downwards still needs are kept.
    let kept = rows.min(2 * down.len());
    let mut lines = vec![0.0_f32; kept * row_bytes];
    let mut next = 0;
    let mut sum = vec![0.0_f32; row_bytes];
    for row in 0..rows {
        while next < rows.min(row + down.len()) {
            let source = &pixels[next * row_bytes..][..row_bytes];
            widen(source, margin, &mut wide);
            let line = &mut lines[(next % kept) * row_bytes..][..row_bytes];
            blur_row(&wide, &across, line);
            next += 1;
        }
        let line = |offset: isize| {
            let row = mirrored(row as isize + offset, rows);
            &lines[(row % kept) * row_bytes..][..row_bytes]
        };
        weigh(&mut sum, down[0], line(0));
        for (offset, weight) in (1..).zip(&down[1..]) {
            add(&mut sum, *weight, line(-offset), line(offset));
        }
        if !pack {
            for (byte, value) in pixels[row * row_bytes..].iter_mut().zip(&sum) {
                *byte = (value + 0.5) as u8;
            }
            continue;
        }
        // Four RGBA pixels at a time. The normalized weights keep each value
        // in 0..=255, so truncating after adding 0.5 fits in a byte.
        let (dst, rest) = pixels[row * row_bytes..][..row_bytes].as_chunks_mut::<16>();
        let (values, tail) = sum.as_chunks::<16>();
        for (block, bytes) in values.iter().zip(dst) {
            let ints: u32x16<S> = (f32x16::from_slice(simd, block) + 0.5).to_int();
            let packed: u8x16<S> = narrow(narrow(ints));
            packed.store_slice(bytes);
        }
        for (byte, value) in rest.iter_mut().zip(tail) {
            *byte = (value + 0.5) as u8;
        }
    }
}

/// `row` has as many pixels before and after those of `out` as the weights reach.
#[cfg_attr(target_arch = "x86_64", inline(always))]
fn blur_row(row: &[f32], weights: &[f32], out: &mut [f32]) {
    let start = (weights.len() - 1) * 4;
    weigh(out, weights[0], &row[start..]);
    for (offset, weight) in (1..).zip(&weights[1..]) {
        let distance = offset * 4;
        add(
            out,
            *weight,
            &row[start - distance..],
            &row[start + distance..],
        );
    }
}

#[cfg_attr(target_arch = "x86_64", inline(always))]
fn weigh(out: &mut [f32], weight: f32, values: &[f32]) {
    for (out, value) in out.iter_mut().zip(values) {
        *out = value * weight;
    }
}

#[cfg_attr(target_arch = "x86_64", inline(always))]
fn add(out: &mut [f32], weight: f32, left: &[f32], right: &[f32]) {
    for ((out, left), right) in out.iter_mut().zip(left).zip(right) {
        *out += (left + right) * weight;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Straightforward two-pass convolution with no row reuse or SIMD.
    fn reference(input: &[u8], columns: usize, (x, y): (f64, f64)) -> Vec<u8> {
        let rows = input.len() / (4 * columns);
        let (across, down) = (weights(x), weights(y));
        let sum = |weights: &[f32], get: &dyn Fn(isize) -> f32| {
            let mut total = get(0) * weights[0];
            for (d, &w) in (1..).zip(&weights[1..]) {
                total += (get(-d) + get(d)) * w;
            }
            total
        };
        let mut lines = vec![0.0; input.len()];
        for (i, value) in lines.iter_mut().enumerate() {
            let row = i / 4 / columns;
            let column = i / 4 % columns;
            *value = sum(&across, &|d| {
                let x = mirrored(column as isize + d, columns);
                f32::from(input[(row * columns + x) * 4 + i % 4])
            });
        }
        (0..input.len())
            .map(|i| {
                let row = i / 4 / columns;
                let value = sum(&down, &|d| {
                    let y = mirrored(row as isize + d, rows);
                    lines[y * columns * 4 + i % (columns * 4)]
                });
                (value + 0.5) as u8
            })
            .collect()
    }

    #[test]
    fn blur_matches_scalar_rounding_at_edges_and_in_partial_blocks() {
        for columns in [1, 2, 3, 4, 5, 7, 16, 17, 34] {
            for rows in [1, 3, 31] {
                let input: Vec<u8> = (0..columns * rows * 4)
                    .map(|i| (i * 137 + i / 3) as u8)
                    .collect();
                for sigma in [(0.1, 1.5), (2.0, 2.1), (3.5, 4.0), (4.01, 7.0)] {
                    let expected = reference(&input, columns, sigma);
                    for (level, pack) in [(Level::baseline(), false), (Level::new(), true)] {
                        let mut actual = input.clone();
                        dispatch!(level, simd => blur_rows(simd, &mut actual, columns, sigma, pack));
                        assert_eq!(actual, expected, "{columns}x{rows}, {sigma:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn margins_reflect_whole_pixels_even_for_a_single_column() {
        for columns in [1, 2, 3, 8, 33] {
            let source: Vec<u8> = (0..columns * 4).map(|i| i as u8).collect();
            for margin in [0, 1, 4, 12, 35] {
                let mut wide = vec![0.0; (columns + 2 * margin) * 4];
                widen(&source, margin, &mut wide);
                for (i, pixel) in wide.as_chunks::<4>().0.iter().enumerate() {
                    let from = mirrored(i as isize - margin as isize, columns);
                    assert_eq!(*pixel, source.as_chunks::<4>().0[from].map(f32::from));
                }
            }
        }
    }
}

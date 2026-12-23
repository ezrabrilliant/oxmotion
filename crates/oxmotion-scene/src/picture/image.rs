//! `<Img>`: an image file, and `<Video>`: a picture of a video file.

use std::sync::Arc;

use oxmotion_core::{
    DisplayItem, Image, ImagePaint, Layer, Paint, Rect, RoundedRect, Shape, Transform, VideoPicture,
};
use taffy::Size;

use super::{Content, Fit, Picture, Props};

/// How far apart edges can be that belong together, in pixels.
const ROUNDING: f64 = 1e-6;

pub(super) fn picture(image: Arc<Image>) -> Picture {
    Picture {
        size: Size {
            width: image.width().into(),
            height: image.height().into(),
        },
        fit: Some(Fit::Fill),
        content: Content::Image(image),
    }
}

pub(super) fn video(video: VideoPicture, props: &mut Props<'_>) -> Picture {
    if let Some(problem) = &video.problem {
        props.warn("src", problem);
    }
    Picture {
        size: Size {
            width: video.width as f32,
            height: video.height as f32,
        },
        // As in browsers, where only an image is stretched.
        fit: Some(Fit::Contain),
        content: Content::Image(video.image),
    }
}

/// Draws the part of an image that is inside of `area`. `place` says where the image is, in the
/// coordinates of `area`; it doesn't turn it.
pub(super) fn draw(
    image: &Arc<Image>,
    place: Transform,
    area: RoundedRect,
    transform: Transform,
    items: &mut Vec<DisplayItem>,
) {
    let [scale_x, _, _, scale_y, x, y] = place.0;
    let (width, height) = (f64::from(image.width()), f64::from(image.height()));
    let whole = Rect::new(x, y, width * scale_x, height * scale_y);
    let visible = whole.intersection(&area.rect);
    if visible.is_empty() {
        return;
    }
    let is_filled = visible.is_close(&area.rect, ROUNDING);
    let is_rounded = area.radii.iter().any(|r| r.x > 0.0 && r.y > 0.0);
    // Only empty space is cut off by the corners of an image that doesn't fill the area.
    let is_clipped = is_rounded && !is_filled;
    if is_clipped {
        items.push(DisplayItem::Push {
            layer: Layer::Clip(Shape::Rounded(area)),
            transform,
        });
    }
    items.push(DisplayItem::Fill {
        shape: Shape::Rounded(if is_filled {
            area
        } else {
            RoundedRect::sharp(visible)
        }),
        paint: Paint::Image(ImagePaint {
            image: Arc::clone(image),
            place,
        }),
        transform,
    });
    if is_clipped {
        items.push(DisplayItem::Pop);
    }
}

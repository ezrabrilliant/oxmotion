//! Elements that draw a picture instead of having children, and how large they are.

mod drawing;
mod image;
mod path;

use std::sync::Arc;

use oxmotion_core::{
    Color, DisplayItem, Drawing, ElementKind, ElementTree, Image, Moment, Node, Point, Rect,
    RoundedRect, StyleValue, Transform, VideoPicture, Warning,
};
use taffy::{MaybeMath, MaybeResolve, ResolveOrZero, Size, SizingMode};

use crate::SceneError;
use crate::css::{Parser, Position, ValueError, parse};
use crate::style::Style;
use path::{PathCache, PathPicture};

/// CSS `object-fit`: how a picture is scaled to its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    /// Fills the box, also if that changes the picture's shape.
    Fill,
    /// As large as possible with all of it inside the box.
    Contain,
    /// As small as possible without empty space in the box.
    Cover,
    /// Not scaled.
    None,
    /// Like `Contain`, but never larger than it is by itself.
    ScaleDown,
}

/// Gives a scene the files that its pictures name.
pub trait PictureFiles {
    /// The image in the file `src`. The error says what is wrong with it, and names the file.
    fn image(&self, src: &str) -> Result<Arc<Image>, String>;

    /// The drawing in the SVG file `src`, with this `currentColor`.
    fn drawing(&self, src: &str, color: Color) -> Result<Arc<Drawing>, String>;

    /// What the video file `src` shows at a moment.
    fn video(&self, src: &str, moment: &Moment) -> Result<VideoPicture, String>;

    /// Is called once for each frame with all of its videos, before `video` with each of them.
    /// They can be decoded at the same time.
    fn prepare_videos(&self, videos: &[(&str, Moment)]) {
        let _ = videos;
    }
}

/// What one picture element draws.
#[derive(Debug)]
pub(crate) struct Picture {
    /// Its size without any style, in pixels.
    size: Size<f32>,
    /// How it is scaled to its box, unless its style says so. `None` if one unit is always a
    /// pixel, whatever the style says.
    fit: Option<Fit>,
    content: Content,
}

#[derive(Debug)]
enum Content {
    Path(Box<PathPicture>),
    Image(Arc<Image>),
    Drawing(Arc<Drawing>),
}

/// Reads picture elements. It keeps parsed paths between frames.
#[derive(Default)]
pub(crate) struct PictureReader {
    paths: PathCache,
    files: Option<Box<dyn PictureFiles>>,
}

impl PictureReader {
    pub(crate) fn set_files(&mut self, files: impl PictureFiles + 'static) {
        self.files = Some(Box::new(files));
    }

    /// The pictures of the tree: one entry per node, which is `None` for other elements.
    pub(crate) fn pictures(
        &mut self,
        tree: &ElementTree,
        styles: &[Style],
        warnings: &mut Vec<Warning>,
    ) -> Result<Vec<Option<Picture>>, SceneError> {
        if let Some(files) = &self.files {
            let nodes = tree.nodes.iter();
            let videos = nodes.filter(|node| node.kind == ElementKind::Video);
            let videos = videos.filter_map(|node| match node.props.get("src")? {
                StyleValue::Text(src) => Some((src.as_str(), moment(node))),
                _ => None,
            });
            files.prepare_videos(&videos.collect::<Vec<_>>());
        }
        let nodes = tree.nodes.iter().zip(styles);
        let mut read = |(node, style): (&Node, &Style)| {
            let mut props = Props { node, warnings };
            Ok(match node.kind {
                ElementKind::Path => Some(self.paths.picture(&mut props, style)),
                ElementKind::Img => {
                    let image = self.file(&props, |files, src| files.image(src))?;
                    Some(image::picture(image))
                }
                ElementKind::Svg => {
                    let color = style.text.color;
                    let drawing = self.file(&props, |files, src| files.drawing(src, color))?;
                    Some(drawing::picture(drawing, &mut props))
                }
                ElementKind::Video => {
                    let moment = moment(node);
                    let video = self.file(&props, |files, src| files.video(src, &moment))?;
                    Some(image::video(video, &mut props))
                }
                _ => None,
            })
        };
        nodes.map(&mut read).collect()
    }

    /// What `read` makes of the file that `src` names.
    fn file<T>(
        &self,
        props: &Props<'_>,
        read: impl FnOnce(&dyn PictureFiles, &str) -> Result<T, String>,
    ) -> Result<T, SceneError> {
        let src = props.text("src").filter(|src| !src.is_empty());
        let content = match (src, &self.files) {
            (Some(src), Some(files)) => read(files.as_ref(), &src),
            (Some(src), None) => Err(format!("{src} can't be read here")),
            (None, _) => {
                let example = match props.node.kind {
                    ElementKind::Svg => "name.svg",
                    ElementKind::Video => "name.mp4",
                    _ => "name.png",
                };
                Err(format!(
                    "src is missing; put the file in public/ and write src={{staticFile(\"{example}\")}}"
                ))
            }
        };
        content.map_err(|problem| SceneError::Picture {
            element: props.node.kind,
            problem,
            source_location: props.node.source.clone(),
        })
    }
}

impl Picture {
    /// The size of the content for layout, as browsers size a picture (CSS 2.1, sections 10.3.2,
    /// 10.4 and 10.6.2): what isn't set follows from what is, so that the picture keeps its
    /// shape.
    pub(crate) fn measure(&self, inputs: &taffy::LayoutInput, style: &taffy::Style) -> Size<f32> {
        let no_calc = |_, _| 0.0;
        let parent = inputs.parent_size;
        let width = parent.width;
        let edges = style.padding.resolve_or_zero(width, no_calc).sum_axes()
            + style.border.resolve_or_zero(width, no_calc).sum_axes();
        // Sizes are those of the border box; the picture has what is left inside of it.
        let content = |size: Size<Option<f32>>| Size {
            width: size.width.map(|w| (w - edges.width).max(0.0)),
            height: size.height.map(|h| (h - edges.height).max(0.0)),
        };
        let limit =
            |size: Size<taffy::LengthPercentageAuto>| content(size.maybe_resolve(parent, no_calc));
        let (min, max) = (limit(style.min_size), limit(style.max_size));
        // taffy also asks how large the content would be without the size in the style.
        let own = match inputs.sizing_mode {
            SizingMode::InherentSize => content(style.size.maybe_resolve(parent, no_calc)),
            SizingMode::ContentSize => Size::NONE,
        };
        let own = own.maybe_clamp(min, max);
        let known = content(inputs.known_dimensions).or(own);

        let natural = self.size;
        let has_shape = self.fit.is_some() && natural.width > 0.0 && natural.height > 0.0;
        let ratio = has_shape.then(|| natural.width / natural.height);
        let Some(ratio) = style.aspect_ratio.or(ratio) else {
            return known.unwrap_or(natural);
        };
        match (known.width, known.height) {
            (Some(width), Some(height)) => Size { width, height },
            (Some(width), None) => Size {
                width,
                height: width / ratio,
            },
            (None, Some(height)) => Size {
                width: height * ratio,
                height,
            },
            (None, None) => limited(natural.width, ratio, min, max),
        }
    }

    /// Draws the picture in `area`, the content box of its element.
    pub(crate) fn draw(
        &self,
        area: RoundedRect,
        transform: &Transform,
        style: &Style,
        items: &mut Vec<DisplayItem>,
    ) {
        let place = match self.fit {
            Some(fit) => {
                let fit = style.fit.unwrap_or(fit);
                placed(self.size, area.rect, fit, style.fit_position)
            }
            None => Some(Transform::translate(area.rect.x, area.rect.y)),
        };
        let Some(place) = place else {
            return;
        };
        match &self.content {
            Content::Path(path) => path.draw(&transform.then_inner(&place), items),
            Content::Image(image) => {
                // From the pixels of the image, which are wider than high in some videos.
                let pixel = Transform::scale(
                    f64::from(self.size.width) / f64::from(image.width()),
                    f64::from(self.size.height) / f64::from(image.height()),
                );
                image::draw(image, place.then_inner(&pixel), area, *transform, items);
            }
            Content::Drawing(drawing) => drawing::draw(drawing, place, area, transform, items),
        }
    }
}

/// A picture that is `width` wide, as large as the limits allow without changing its shape. If
/// they contradict the shape, the limits win.
fn limited(width: f32, ratio: f32, min: Size<Option<f32>>, max: Size<Option<f32>>) -> Size<f32> {
    let height = width / ratio;
    let at_most = |limit: Option<f32>, size: f32| limit.map_or(1.0, |limit| limit / size);
    let mut scale = at_most(max.width, width)
        .min(at_most(max.height, height))
        .min(1.0);
    let at_least = |limit: Option<f32>, size: f32| limit.map_or(0.0, |limit| limit / size);
    scale = scale
        .max(at_least(min.width, width))
        .max(at_least(min.height, height));
    let limit = |size: f32, min: Option<f32>, max: Option<f32>| {
        size.min(max.unwrap_or(f32::INFINITY))
            .max(min.unwrap_or(0.0))
    };
    Size {
        width: limit(width * scale, min.width, max.width),
        height: limit(height * scale, min.height, max.height),
    }
}

/// The transform that puts a picture of `size` at (0, 0) into `area`, or `None` if nothing of it
/// would be left.
fn placed(size: Size<f32>, area: Rect, fit: Fit, position: Position) -> Option<Transform> {
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    if width <= 0.0 || height <= 0.0 || area.is_empty() {
        return None;
    }
    let (x, y) = (area.width / width, area.height / height);
    let (x, y) = match fit {
        Fit::Fill => (x, y),
        Fit::Contain => (x.min(y), x.min(y)),
        Fit::Cover => (x.max(y), x.max(y)),
        Fit::None => (1.0, 1.0),
        Fit::ScaleDown => (x.min(y).min(1.0), x.min(y).min(1.0)),
    };
    // Like `background-position`: 100% means that the right edges meet.
    let Point { x: left, y: top } = position.in_rect(Rect {
        width: area.width - width * x,
        height: area.height - height * y,
        ..area
    });
    Some(Transform::translate(left, top).then_inner(&Transform::scale(x, y)))
}

/// The props of a picture. What can't be used becomes a warning.
struct Props<'a> {
    node: &'a Node,
    warnings: &'a mut Vec<Warning>,
}

impl<'a> Props<'a> {
    fn warn(&mut self, name: &str, problem: &str) {
        self.note(name, problem);
        // Only the first message is shown if an animated value causes several.
        if let Some(warning) = self.warnings.last_mut() {
            warning.group = Some(format!("prop.{name}"));
        }
    }

    /// A warning of which there can be several at the same prop.
    fn note(&mut self, name: &str, problem: &str) {
        self.warnings.push(Warning {
            group: None,
            hint: false,
            message: format!("<{:?}> {name}: {problem}", self.node.kind),
            source: self.node.source.clone(),
        });
    }

    /// The prop as text; a number is written out.
    fn text(&self, name: &str) -> Option<std::borrow::Cow<'a, str>> {
        Some(self.node.props.get(name)?.css_text())
    }

    /// The prop that `value` reads, or `None` if it isn't set or can't be read.
    fn read<T>(
        &mut self,
        name: &str,
        value: impl for<'p> FnOnce(&mut Parser<'p>) -> Result<T, ValueError>,
    ) -> Option<T> {
        match parse(&self.text(name)?, value) {
            Ok(value) => Some(value),
            Err(error) => {
                self.warn(name, &error.to_string());
                None
            }
        }
    }
}

/// Which moment of its file a `<Video>` shows.
fn moment(node: &Node) -> Moment {
    let number = |name| match node.props.get(name) {
        Some(StyleValue::Number(number)) => Some(*number),
        _ => None,
    };
    Moment {
        start: number("start").unwrap_or(0.0),
        end: number("end"),
        elapsed: number("elapsed").unwrap_or(0.0),
        is_loop: number("loop").is_some(),
    }
}

#[cfg(test)]
mod tests {
    use oxmotion_core::{Paint, Shape};

    use super::*;
    use crate::SceneBuilder;
    use crate::testing::{test_fonts, tree};

    /// The display list and the warnings of one `<Path>`, with this JSON inside of its node, in
    /// the corner of a 200×100 frame.
    fn path(node: &str) -> (String, Vec<String>) {
        let nodes = format!(
            r#"[
                {{"kind":"Box","parent":null,"style":{{"alignItems":"flex-start"}}}},
                {{"kind":"Path","parent":0,{node}}}
            ]"#
        );
        let mut warnings = Vec::new();
        let scene = SceneBuilder::new(test_fonts())
            .build(&tree(&nodes), 200, 100, &mut warnings)
            .unwrap();
        let messages = warnings.into_iter().map(|w| w.message).collect();
        let text = scene.to_text();
        let items = text.strip_prefix("frame 200x100\n").unwrap();
        (items.to_string(), messages)
    }

    /// Has one image, of 40×20 pixels.
    struct Files;

    impl PictureFiles for Files {
        fn image(&self, src: &str) -> Result<Arc<Image>, String> {
            if src != "a.png" {
                return Err(format!("{src} doesn't exist"));
            }
            Ok(Arc::new(Image::new(src, 40, 20, vec![255; 40 * 20 * 4])))
        }

        /// A square of 10×10 in the middle of 20×20.
        fn drawing(&self, src: &str, color: Color) -> Result<Arc<Drawing>, String> {
            if src != "a.svg" {
                return Err(format!("{src} doesn't exist"));
            }
            let square = RoundedRect::sharp(Rect::new(5.0, 5.0, 10.0, 10.0));
            Ok(Arc::new(Drawing {
                width: 20.0,
                height: 20.0,
                items: vec![DisplayItem::Fill {
                    shape: Shape::Rounded(square),
                    paint: Paint::Solid(color),
                    transform: Transform::IDENTITY,
                }],
                problems: vec!["contains text, which isn't drawn".to_string()],
            }))
        }

        /// A picture of 20×20 pixels that are twice as wide as high.
        fn video(&self, src: &str, moment: &Moment) -> Result<VideoPicture, String> {
            if src != "a.mp4" {
                return Err(format!("{src} doesn't exist"));
            }
            Ok(VideoPicture {
                image: Arc::new(Image::new(src, 20, 20, vec![255; 20 * 20 * 4])),
                width: 40,
                height: 20,
                problem: (moment.start > 0.0).then(|| format!("shows {moment:?}")),
            })
        }
    }

    /// The display list of an `<Img>` with this JSON inside of its node, in the corner of a
    /// 200×100 frame.
    fn image(node: &str) -> Result<String, String> {
        let nodes = format!(
            r#"[
                {{"kind":"Box","parent":null,"style":{{"alignItems":"flex-start"}}}},
                {{"kind":"Img","parent":0,{node}}}
            ]"#
        );
        let mut warnings = Vec::new();
        let scene = SceneBuilder::new(test_fonts())
            .with_files(Files)
            .build(&tree(&nodes), 200, 100, &mut warnings)
            .map_err(|error| error.to_string())?;
        assert_eq!(warnings, [], "{node}");
        let text = scene.to_text();
        Ok(text.strip_prefix("frame 200x100\n").unwrap().to_string())
    }

    /// Like `image`, for the image that exists and a style without its braces.
    fn styled(style: &str) -> String {
        image(&format!(r#""props":{{"src":"a.png"}},"style":{{{style}}}"#)).unwrap()
    }

    /// The display list and the warnings of a `<Video>`, as `image` does it.
    fn video(node: &str) -> Result<(String, Vec<String>), String> {
        let nodes = format!(
            r#"[
                {{"kind":"Box","parent":null,"style":{{"alignItems":"flex-start"}}}},
                {{"kind":"Video","parent":0,{node}}}
            ]"#
        );
        let mut warnings = Vec::new();
        let scene = SceneBuilder::new(test_fonts())
            .with_files(Files)
            .build(&tree(&nodes), 200, 100, &mut warnings)
            .map_err(|error| error.to_string())?;
        let text = scene.to_text();
        let items = text.strip_prefix("frame 200x100\n").unwrap().to_string();
        Ok((items, warnings.into_iter().map(|w| w.message).collect()))
    }

    #[test]
    fn a_video_shows_its_whole_picture_with_the_right_shape() {
        let styled = |style: &str| {
            let node = format!(r#""props":{{"src":"a.mp4"}},"style":{{{style}}}"#);
            let (items, warnings) = video(&node).unwrap();
            assert_eq!(warnings, [""; 0], "{style}");
            items
        };
        assert_eq!(
            styled(""),
            "fill 0 0 40x20  image(\"a.mp4\" 20x20 matrix(2 0 0 1 0 0))\n"
        );
        // Bars at the top and the bottom, unlike an image, which is stretched.
        assert_eq!(
            styled(r#""width":80,"height":80"#),
            "fill 0 20 80x40  image(\"a.mp4\" 20x20 matrix(4 0 0 2 0 20))\n"
        );
        assert_eq!(
            styled(r#""width":80,"height":80,"objectFit":"cover""#),
            "fill 0 0 80x80  image(\"a.mp4\" 20x20 matrix(8 0 0 4 -40 0))\n"
        );
        assert_eq!(
            styled(r#""width":80,"height":80,"objectFit":"fill","borderRadius":8"#),
            "fill 0 0 80x80 r=8  image(\"a.mp4\" 20x20 matrix(4 0 0 4 0 0))\n"
        );
    }

    #[test]
    fn all_videos_are_prepared_before_the_first_one_is_needed() {
        /// What it was asked for.
        #[derive(Clone, Default)]
        struct Asked(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

        impl PictureFiles for Asked {
            fn image(&self, src: &str) -> Result<Arc<Image>, String> {
                Files.image(src)
            }

            fn drawing(&self, src: &str, color: Color) -> Result<Arc<Drawing>, String> {
                Files.drawing(src, color)
            }

            fn video(&self, src: &str, moment: &Moment) -> Result<VideoPicture, String> {
                self.0
                    .borrow_mut()
                    .push(format!("{src} {}", moment.elapsed));
                Files.video("a.mp4", moment)
            }

            fn prepare_videos(&self, videos: &[(&str, Moment)]) {
                let videos = videos.iter();
                let videos = videos.map(|(src, moment)| format!("{src} {}", moment.elapsed));
                let videos: Vec<String> = videos.collect();
                self.0.borrow_mut().push(videos.join(", "));
            }
        }

        let asked = Asked::default();
        let mut scenes = SceneBuilder::new(test_fonts()).with_files(asked.clone());
        let mut build = |nodes: &str| {
            let built = scenes.build(&tree(nodes), 200, 100, &mut Vec::new());
            built.unwrap();
            std::mem::take(&mut *asked.0.borrow_mut())
        };
        let nodes = r#"[
            {"kind":"Box","parent":null},
            {"kind":"Video","parent":0,"props":{"src":"b.mp4","elapsed":1.5}},
            {"kind":"Img","parent":0,"props":{"src":"a.png"}},
            {"kind":"Video","parent":0,"props":{"src":"c.mp4","elapsed":2}}
        ]"#;
        assert_eq!(build(nodes), ["b.mp4 1.5, c.mp4 2", "b.mp4 1.5", "c.mp4 2"]);
        // So that those of the frame before can be forgotten.
        assert_eq!(build(r#"[{"kind":"Box","parent":null}]"#), [""]);
    }

    #[test]
    fn a_video_gets_its_moment_and_says_what_is_wrong() {
        let (_, warnings) =
            video(r#""props":{"src":"a.mp4","start":1.5,"end":4,"elapsed":2.25,"loop":1}"#)
                .unwrap();
        let moment = "Moment { start: 1.5, end: Some(4.0), elapsed: 2.25, is_loop: true }";
        assert_eq!(warnings, [format!("<Video> src: shows {moment}")]);
        let (_, warnings) = video(r#""props":{"src":"a.mp4","start":1}"#).unwrap();
        let moment = "Moment { start: 1.0, end: None, elapsed: 0.0, is_loop: false }";
        assert_eq!(warnings, [format!("<Video> src: shows {moment}")]);
        let error = |node| video(node).unwrap_err();
        assert_eq!(
            error(r#""props":{"src":"b.mp4"}"#),
            "<Video>: b.mp4 doesn't exist"
        );
        assert!(error(r#""props":{}"#).contains("name.mp4"));
    }

    #[test]
    fn an_image_has_its_own_size_and_fills_its_box() {
        assert_eq!(
            styled(""),
            "fill 0 0 40x20  image(\"a.png\" 40x20 matrix(1 0 0 1 0 0))\n"
        );
        assert_eq!(
            styled(r#""width":80"#),
            "fill 0 0 80x40  image(\"a.png\" 40x20 matrix(2 0 0 2 0 0))\n"
        );
        assert_eq!(
            styled(r#""width":80,"height":80,"padding":10,"borderRadius":15"#),
            "fill 10 10 60x60 r=5  image(\"a.png\" 40x20 matrix(1.5 0 0 3 10 10))\n"
        );
    }

    #[test]
    fn an_image_that_is_too_large_is_cut_off() {
        assert_eq!(
            styled(r#""width":60,"height":60,"objectFit":"cover""#),
            "fill 0 0 60x60  image(\"a.png\" 40x20 matrix(3 0 0 3 -30 0))\n"
        );
        assert_eq!(
            styled(
                r#""width":60,"height":60,"objectFit":"cover","objectPosition":"right","borderRadius":8"#
            ),
            "fill 0 0 60x60 r=8  image(\"a.png\" 40x20 matrix(3 0 0 3 -60 0))\n"
        );
        assert_eq!(
            styled(r#""width":30,"height":50,"objectFit":"none""#),
            "fill 0 15 30x20  image(\"a.png\" 40x20 matrix(1 0 0 1 -5 15))\n"
        );
    }

    #[test]
    fn empty_space_around_an_image_stays_empty() {
        assert_eq!(
            styled(r#""width":60,"height":60,"objectFit":"contain""#),
            "fill 0 15 60x30  image(\"a.png\" 40x20 matrix(1.5 0 0 1.5 0 15))\n"
        );
        // The corners still belong to the box, as in a browser.
        assert_eq!(
            styled(r#""width":60,"height":60,"objectFit":"contain","borderRadius":30"#),
            "push clip 0 0 60x60 r=30\n  \
             fill 0 15 60x30  image(\"a.png\" 40x20 matrix(1.5 0 0 1.5 0 15))\npop\n"
        );
        assert_eq!(
            styled(r#""width":60,"height":60,"objectFit":"none","objectPosition":"100px 0""#),
            ""
        );
    }

    #[test]
    fn an_image_without_a_file_is_an_error() {
        let source = r#""source":{"file":"src/Intro.tsx","line":12,"column":7}"#;
        assert_eq!(
            image(&format!(r#""props":{{"src":"b.png"}},{source}"#)),
            Err("src/Intro.tsx:12:7: <Img>: b.png doesn't exist".to_string())
        );
        for props in ["", r#""src":"""#] {
            assert_eq!(
                image(&format!(r#""props":{{{props}}}"#)),
                Err(
                    "<Img>: src is missing; put the file in public/ and write src={staticFile(\"name.png\")}"
                        .to_string()
                )
            );
        }
    }

    /// The display list and the warnings of an `<Svg>` with this style.
    fn svg(style: &str) -> (String, Vec<String>) {
        let nodes = format!(
            r#"[
                {{"kind":"Box","parent":null,"style":{{"alignItems":"flex-start"}}}},
                {{"kind":"Svg","parent":0,"props":{{"src":"a.svg"}},"style":{{{style}}}}}
            ]"#
        );
        let mut warnings = Vec::new();
        let scene = SceneBuilder::new(test_fonts())
            .with_files(Files)
            .build(&tree(&nodes), 200, 100, &mut warnings)
            .unwrap();
        let messages = warnings.into_iter().map(|w| w.message).collect();
        let text = scene.to_text();
        let items = text.strip_prefix("frame 200x100\n").unwrap();
        (items.to_string(), messages)
    }

    #[test]
    fn a_drawing_fits_into_its_box() {
        assert_eq!(svg("").0, "fill 5 5 10x10  #000000\n");
        assert_eq!(
            svg(r##""height":60,"color":"#7c5cff""##).0,
            "fill 5 5 10x10  #7c5cff  matrix(3 0 0 3 0 0)\n"
        );
        assert_eq!(
            svg(r#""width":60,"height":20,"padding":5"#).0,
            "fill 5 5 10x10  #000000  matrix(0.5 0 0 0.5 25 5)\n"
        );
        assert_eq!(
            svg(r#""width":60,"height":20,"objectFit":"fill""#).0,
            "fill 5 5 10x10  #000000  matrix(3 0 0 1 0 0)\n"
        );
    }

    #[test]
    fn a_drawing_is_cut_off_where_its_box_ends() {
        assert_eq!(
            svg(r#""width":60,"height":20,"objectFit":"cover""#).0,
            "push clip 0 0 60x20\n  fill 5 5 10x10  #000000  matrix(3 0 0 3 0 -20)\npop\n"
        );
        assert_eq!(
            svg(r#""borderRadius":10"#).0,
            "push clip 0 0 20x20 r=10\n  fill 5 5 10x10  #000000\npop\n"
        );
        let outside = r#""width":60,"height":20,"objectFit":"none","objectPosition":"100px 0""#;
        assert_eq!(svg(outside).0, "");
    }

    #[test]
    fn what_a_drawing_misses_is_a_warning() {
        assert_eq!(
            svg("").1,
            ["<Svg> src: a.svg contains text, which isn't drawn"]
        );
    }

    /// Like `path`, for a node that causes no warnings.
    fn drawn(node: &str) -> String {
        let (text, warnings) = path(node);
        assert_eq!(warnings, [""; 0], "{node}");
        text
    }

    fn warnings(props: &str) -> Vec<String> {
        path(&format!(r#""props":{{{props}}}"#)).1
    }

    #[test]
    fn a_path_is_black_and_has_no_stroke() {
        assert_eq!(
            drawn(r#""props":{"d":"M10 10h20v10z"}"#),
            "fill path(M10 10 L30 10 L30 20 Z)  #000000\n"
        );
        assert_eq!(
            drawn(
                r#""props":{"d":"M10 10h20v10z","fill":"none","stroke":"red","strokeWidth":"2px",
                    "strokeLinecap":"round","strokeLinejoin":"bevel"}"#
            ),
            "stroke path(M10 10 L30 10 L30 20 Z)  width=2 cap=round join=bevel  #ff0000\n"
        );
    }

    /// As in SVG, a gradient covers the smallest rectangle around the outline: here from 10 to
    /// 30 across and from 10 to 20 down. The line's width doesn't make it larger.
    #[test]
    fn a_gradient_covers_the_outline() {
        let paint = |props: &str, d: &str| {
            let text = drawn(&format!(r#""props":{{"d":"{d}",{props}}}"#));
            let (_, paint) = text.split_once(")  ").unwrap();
            paint.trim_end().to_string()
        };
        let shape = "M10 10h20v10z";
        assert_eq!(
            paint(r#""fill":"linear-gradient(90deg, red, blue)""#, shape),
            "linear(10 15 to 30 15, #ff0000 0, #0000ff 1)"
        );
        assert_eq!(
            paint(
                r#""fill":"none","strokeWidth":8,"stroke":"linear-gradient(red 2px, blue)""#,
                shape
            ),
            "width=8  linear(20 10 to 20 20, #ff0000 0.2, #0000ff 1)"
        );
        assert_eq!(
            paint(
                r#""fill":"radial-gradient(circle closest-side at 5px 5px, red, blue)""#,
                shape
            ),
            "radial(5x5 at 15 15, #ff0000 0, #0000ff 1)"
        );
        // It is part of the drawing, so it moves and grows with it.
        assert!(
            drawn(
                r#""props":{"d":"M10 10h20v10z","fill":"linear-gradient(90deg, red, blue)","viewBox":"10 10 20 10"},"style":{"width":40}"#
            )
            .ends_with("linear(10 15 to 30 15, #ff0000 0, #0000ff 1)  matrix(2 0 0 2 -20 -20)\n")
        );
        // Along a line, it works as for a box. Across it there is no room, and then the last
        // colour counts, as in SVG.
        let line = |gradient: &str| {
            let props = format!(r#""fill":"none","stroke":"linear-gradient({gradient})""#);
            paint(&props, "M10 10H30")
        };
        assert_eq!(
            line("90deg, red, blue"),
            "width=1  linear(10 10 to 30 10, #ff0000 0, #0000ff 1)"
        );
        assert_eq!(line("red, lime 5px, blue"), "width=1  #0000ff");
    }

    #[test]
    fn without_a_view_box_a_unit_is_a_pixel() {
        assert_eq!(
            drawn(
                r#""props":{"d":"M0 0H9V9"},"style":{"width":90,"height":90,"padding":5,"border":"1px solid transparent"}"#
            ),
            "fill path(M0 0 L9 0 L9 9)  #000000  matrix(1 0 0 1 6 6)\n"
        );
    }

    #[test]
    fn a_view_box_fills_the_content_box() {
        let matrix = |style: &str| {
            let text = drawn(&format!(
                r#""props":{{"d":"M0 0H9V9","viewBox":"10 20 40 20"}},"style":{{"width":80,"height":80{style}}}"#
            ));
            text.split_once("matrix").map(|(_, m)| m.trim().to_string())
        };
        let some = |text: &str| Some(text.to_string());
        // 80×40 in the middle of 80×80.
        assert_eq!(matrix(""), some("(2 0 0 2 -20 -20)"));
        assert_eq!(
            matrix(r#","objectPosition":"left top""#),
            some("(2 0 0 2 -20 -40)")
        );
        assert_eq!(matrix(r#","objectFit":"fill""#), some("(2 0 0 4 -20 -80)"));
        assert_eq!(matrix(r#","objectFit":"cover""#), some("(4 0 0 4 -80 -80)"));
        assert_eq!(
            matrix(r#","objectFit":"cover","objectPosition":"100% 0""#),
            some("(4 0 0 4 -120 -80)")
        );
        assert_eq!(matrix(r#","objectFit":"none""#), some("(1 0 0 1 10 10)"));
        assert_eq!(
            matrix(r#","objectFit":"scale-down""#),
            some("(1 0 0 1 10 10)")
        );
        assert_eq!(
            matrix(r#","padding":30,"objectFit":"scale-down""#),
            some("(0.5 0 0 0.5 25 25)")
        );
        // Nothing of the content box is left.
        assert_eq!(matrix(r#","padding":40"#), None);
    }

    #[test]
    fn dashes_are_measured_along_the_path() {
        let dashes = |props: &str| {
            let text = drawn(&format!(
                r#""props":{{"d":"M0 0H100","fill":"none","stroke":"red",{props}}}"#
            ));
            let line = text.split_once("  ").map_or("", |(_, rest)| rest);
            line.trim().trim_end_matches("  #ff0000").to_string()
        };
        assert_eq!(dashes(r#""strokeDasharray":"none""#), "width=1");
        assert_eq!(
            dashes(r#""strokeDasharray":"8, 4","strokeDashoffset":-2"#),
            "width=1 dashes=[8 4] from 10"
        );
        assert_eq!(
            dashes(r#""strokeDasharray":1,"strokeDashoffset":0.25,"pathLength":1"#),
            "width=1 dashes=[100] from 25"
        );
        // All parts of a path together have this length.
        let two = drawn(
            r#""props":{"d":"M0 0H100M0 9H100","fill":"none","stroke":"red","strokeDasharray":0.25,"pathLength":1}"#,
        );
        assert!(two.contains("dashes=[50]"), "{two}");
        assert_eq!(
            dashes(r#""strokeDasharray":1,"strokeDashoffset":1,"pathLength":1"#),
            ""
        );
    }

    #[test]
    fn mistakes_are_warnings_that_say_what_is_expected() {
        for (props, expected) in [
            (
                r#""fill":"red""#,
                "<Path> d: it is missing, so there is nothing to draw",
            ),
            (
                r#""d":"M0 0H9","fill":"rde""#,
                "<Path> fill: expected a colour, a gradient or none, found \"rde\" (character 1)",
            ),
            (
                r#""d":"M0 0H9","fill":"url(#g)""#,
                "<Path> fill: url() isn't supported; use a colour, linear-gradient() or radial-gradient()",
            ),
            (
                r#""d":"M0 0H9","stroke":"linear-gradient(red)""#,
                "<Path> stroke: a gradient needs at least two colours",
            ),
            (
                r#""d":"M0 0H9","strokeWidth":-1"#,
                "<Path> strokeWidth: a width can't be negative",
            ),
            (
                r#""d":"M0 0H9","strokeWidth":"2em""#,
                "<Path> strokeWidth: expected a number, found \"2em\" (character 1)",
            ),
            (
                r#""d":"M0 0H9","strokeMiterlimit":0.5"#,
                "<Path> strokeMiterlimit: a miter limit must be 1 or more",
            ),
            (
                r#""d":"M0 0H9","viewBox":"0 0 24""#,
                "<Path> viewBox: expected four numbers such as 0 0 24 24, found the end (character 7)",
            ),
            (
                r#""d":"M0 0H9","viewBox":"0 0 24 0""#,
                "<Path> viewBox: the width and height must be greater than 0",
            ),
            (
                r#""d":"M0 0H9","pathLength":0"#,
                "<Path> pathLength: a length must be greater than 0",
            ),
            (
                r#""d":"M0 0H9","fillRule":"odd""#,
                "<Path> fillRule: expected nonzero or evenodd, found \"odd\" (character 1)",
            ),
            (
                r#""d":"M0 0H9000","stroke":"red","strokeDasharray":0.1"#,
                "<Path> strokeDasharray: the path would have 45000 dashes, which is too many, so the line is solid",
            ),
        ] {
            assert_eq!(warnings(props), [expected], "{props}");
        }
    }

    #[test]
    fn a_path_is_drawn_up_to_its_first_mistake() {
        let (text, warnings) = path(r#""props":{"d":"M0 0H9V9 oops"}"#);
        assert_eq!(text, "fill path(M0 0 L9 0 L9 9)  #000000\n");
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].starts_with("<Path> d: ")
                && warnings[0].ends_with(", so only what comes before that is drawn"),
            "{}",
            warnings[0]
        );
        let (text, warnings) = path(r#""props":{"d":"0 0H9"}"#);
        assert_eq!(text, "");
        assert!(
            warnings[0].ends_with(", so nothing is drawn"),
            "{}",
            warnings[0]
        );
    }

    #[test]
    fn a_fit_needs_a_view_box() {
        let (_, warnings) =
            path(r#""props":{"d":"M0 0H9"},"style":{"objectFit":"cover","width":90}"#);
        assert_eq!(
            warnings,
            [
                "<Path> viewBox: without one, a unit is always a pixel, so style.objectFit has no effect"
            ]
        );
    }
}

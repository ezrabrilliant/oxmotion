//! The images inside of an SVG file.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, PoisonError};

use oxmotion_core::Image;
use usvg::{ImageHrefResolver, ImageKind, Options, Resolvers, Tree};

use super::{parse, prepared};
use crate::decode::{decode, is_svg};

/// How much memory the images of a file can take, as many as the largest that `<Img>` can show.
const MAX_BYTES: usize = 1 << 30;

/// What the text for usvg starts with that stands for an image: a PNG without pixels.
const START: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

/// The images of a file by the hash of what they were read from. All drawings of the file
/// share them.
#[derive(Default)]
pub(super) struct Images(Mutex<HashMap<u64, Arc<Image>>>);

impl Images {
    pub(super) fn bytes(&self) -> usize {
        let images = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        images.values().map(|image| image.bytes()).sum()
    }

    /// The image that a file stands for that `Embedded` gave to usvg.
    pub(super) fn get(&self, file: &[u8]) -> Option<Arc<Image>> {
        let key = file.strip_prefix(START)?.get(8..16)?;
        let key = u64::from_be_bytes(key.try_into().ok()?);
        let images = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        images.get(&key).cloned()
    }

    /// Decodes an image, unless that was done before. Returns a file that stands for it.
    ///
    /// usvg works out the place of an image from its size. It doesn't know that photos can be
    /// turned, so it must not see the original file.
    fn add(&self, name: &str, file: &[u8]) -> Result<Vec<u8>, String> {
        let mut hasher = DefaultHasher::new();
        file.hash(&mut hasher);
        let key = hasher.finish();
        let known = {
            let images = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            images.get(&key).cloned()
        };
        let image = match known {
            Some(image) => image,
            None => {
                let image = decode(name, file).map_err(|error| error.to_string())?;
                if self.bytes() + image.bytes() > MAX_BYTES {
                    return Err("its images are too large together".to_string());
                }
                let image = Arc::new(image);
                let mut images = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                Arc::clone(images.entry(key).or_insert(image))
            }
        };
        let mut out = START.to_vec();
        out.extend(u32::from(image.width()).to_be_bytes());
        out.extend(u32::from(image.height()).to_be_bytes());
        out.extend(key.to_be_bytes());
        Ok(out)
    }
}

/// Gives usvg the files that a drawing contains or refers to.
pub(super) struct Embedded<'a> {
    /// Of the drawing, for messages.
    path: &'a str,
    images: &'a Images,
    /// The files that aren't in the drawing.
    missing: Mutex<BTreeSet<String>>,
    problems: Mutex<BTreeSet<String>>,
}

impl<'a> Embedded<'a> {
    pub(super) fn new(path: &'a str, images: &'a Images) -> Self {
        Embedded {
            path,
            images,
            missing: Mutex::default(),
            problems: Mutex::default(),
        }
    }

    pub(super) fn problems(self) -> Vec<String> {
        let missing = self.missing.into_inner();
        let missing = missing.unwrap_or_else(PoisonError::into_inner);
        let problems = self.problems.into_inner();
        let mut problems = problems.unwrap_or_else(PoisonError::into_inner);
        problems.extend(missing.iter().map(|file| {
            format!("refers to another file ({file}), which isn't drawn; embed it instead")
        }));
        problems.into_iter().collect()
    }

    /// `level` is in how many drawings the one is that gets these.
    pub(super) fn resolvers(&self, level: u32) -> Resolvers<'_> {
        Resolvers {
            image_href: ImageHrefResolver {
                resolve_data: Box::new(move |kind, file, options, _| {
                    let result = if kind == "image/svg+xml" || is_svg(&file) {
                        self.drawing(&file, options, level)
                    } else {
                        let name = format!("an image in {}", self.path);
                        let file = self.images.add(&name, &file);
                        file.map(|file| ImageKind::PNG(Arc::new(file)))
                    };
                    let add = |error| {
                        let problems = self.problems.lock();
                        let mut problems = problems.unwrap_or_else(PoisonError::into_inner);
                        problems.insert(format!("can't be drawn completely: {error}"));
                    };
                    result.map_err(add).ok()
                }),
                // As in browsers, an SVG file that is used as a picture is a file on its own.
                resolve_string: Box::new(|href, _, _| {
                    let missing = self.missing.lock();
                    let mut missing = missing.unwrap_or_else(PoisonError::into_inner);
                    missing.insert(super::css::shortened(href));
                    None
                }),
            },
        }
    }

    /// Reads a drawing inside of the drawing.
    fn drawing(&self, file: &[u8], options: &Options, level: u32) -> Result<ImageKind, String> {
        let name = format!("a drawing in {}", self.path);
        if level > 0 {
            return Err(format!("{name} contains another drawing"));
        }
        let text = std::str::from_utf8(file).map_err(|_| format!("{name} isn't UTF-8 text"))?;
        let broken = |error: String| format!("can't decode {name}: {error}");
        let prepared = prepared(text.to_string()).map_err(broken)?;
        let document = parse(&prepared.text).map_err(broken)?;
        let tree = Tree::from_xmltree(&document, options, &self.resolvers(level + 1));
        let tree = tree.map_err(|error| broken(error.to_string()))?;
        let problems = self.problems.lock();
        let mut problems = problems.unwrap_or_else(PoisonError::into_inner);
        problems.extend(prepared.problems);
        Ok(ImageKind::SVG(tree))
    }
}

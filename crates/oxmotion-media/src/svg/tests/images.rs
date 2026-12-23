//! Images inside of a drawing.

use oxmotion_core::Image;

use super::*;

fn data(kind: &str, file: &[u8]) -> String {
    let bytes: String = file.iter().map(|byte| format!("%{byte:02x}")).collect();
    format!("data:{kind},{bytes}")
}

fn image(kind: &str, file: &[u8]) -> String {
    let href = data(kind, file);
    format!("<image href=\"{href}\" width=\"20\" height=\"20\"/>")
}

fn png() -> Vec<u8> {
    let mut png = Vec::new();
    let image = image::RgbImage::from_pixel(2, 1, image::Rgb([9, 9, 9]));
    let mut target = std::io::Cursor::new(&mut png);
    let result = image.write_to(&mut target, image::ImageFormat::Png);
    result.unwrap();
    png
}

/// The images that are drawn.
fn images(drawing: &Drawing) -> Vec<Arc<Image>> {
    let items = drawing.items.iter();
    let images = items.filter_map(|item| match item {
        DisplayItem::Fill {
            paint: Paint::Image(fill),
            ..
        } => Some(Arc::clone(&fill.image)),
        _ => None,
    });
    images.collect()
}

#[test]
fn an_image_fits_into_its_box() {
    check(
        &image("image/png", &png()),
        "
        fill 0 0 2x1  image(\"an image in a.svg\" 2x1 matrix(1 0 0 1 0 0))  matrix(10 0 0 10 0 5)",
    );
}

#[test]
fn photos_are_turned_first() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/images/turned.jpg");
    let file = std::fs::read(path).unwrap();
    // Its pixels are 64x96.
    check(
        &image("image/jpeg", &file),
        "
        fill 0 0 96x64  image(\"an image in a.svg\" 96x64 matrix(1 0 0 1 0 0))  matrix(0.21 0 0 0.21 0 3.33)",
    );
}

#[test]
fn each_image_is_decoded_once() {
    let image = image("image/png", &png());
    let shape = "<rect width=\"9\" height=\"9\" fill=\"currentColor\"/>";
    let svg = read(&format!(
        "{START}{image}<g opacity=\".5\">{image}</g>{shape}</svg>"
    ));
    let svg = svg.unwrap();
    let (black, red) = (
        svg.colored(Color::BLACK),
        svg.colored(Color::rgba(255, 0, 0, 255)),
    );
    let all = [images(&black), images(&red)].concat();
    assert_eq!(all.len(), 4);
    assert!(all.iter().all(|image| Arc::ptr_eq(image, &all[0])));
    // And its memory counts once.
    let drawings = svg.text.len() + black.bytes() + red.bytes();
    assert_eq!(svg.bytes(), drawings + all[0].bytes());
}

#[test]
fn drawings_inside_of_drawings() {
    let inner = |content: &str| {
        let file = format!(
            "<svg xmlns=\"{NAMESPACE}\" viewBox=\"0 0 10 10\" style=\"--a: red\">{content}</svg>"
        );
        image("image/svg+xml", file.as_bytes())
    };
    let shape = "<path d=\"M0 0H9V9Z\" fill=\"var(--a)\"/>";
    check(
        &inner(shape),
        "
        fill path(M0 0 L9 0 L9 9 Z)  #ff0000  matrix(2 0 0 2 0 0)",
    );
    check_problems(
        &inner(&format!("{shape}<text>Hi</text>")),
        &["contains text, which isn't drawn; turn it into paths in the program that made it"],
    );
    check_problems(
        &inner(&format!("{shape}{}", inner(shape))),
        &["can't be drawn completely: a drawing in a.svg contains another drawing"],
    );
}

#[test]
fn broken_images_are_problems() {
    check_problems(
        &image("image/png", b"GIF89a"),
        &[
            "can't be drawn completely: an image in a.svg is a GIF file; only PNG, JPEG and WebP images can be used",
        ],
    );
    check_problems(
        "<image href=\"photo.png\" width=\"9\" height=\"9\"/>",
        &["refers to another file (photo.png), which isn't drawn; embed it instead"],
    );
}

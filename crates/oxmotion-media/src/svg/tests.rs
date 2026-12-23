use oxmotion_core::DisplayList;

use super::*;

const START: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\">";

fn read(text: &str) -> Result<Svg, String> {
    let svg = Svg::read("a.svg", text.as_bytes().to_vec());
    svg.map_err(|error| error.to_string())
}

/// A drawing of 100x100 with this content.
fn drawing(content: &str) -> Arc<Drawing> {
    let svg = read(&format!("{START}{content}</svg>")).unwrap();
    svg.colored(Color::rgba(1, 2, 3, 255))
}

fn text(drawing: &Drawing) -> String {
    let list = DisplayList {
        width: 100,
        height: 100,
        items: drawing.items.clone(),
    };
    let text = list.to_text();
    text.split_once('\n').unwrap().1.to_string()
}

#[track_caller]
fn check(content: &str, expected: &str) {
    let drawing = drawing(content);
    assert_eq!(drawing.problems, [""; 0]);
    // The expected text is indented like the code around it.
    let lines = expected.trim_matches('\n').lines();
    let indent = expected.trim_start_matches('\n');
    let indent = indent.len() - indent.trim_start().len();
    let expected: Vec<&str> = lines.filter_map(|line| line.get(indent..)).collect();
    let actual = text(&drawing);
    assert_eq!(actual.lines().collect::<Vec<_>>(), expected, "\n{actual}");
}

#[track_caller]
fn check_problems(content: &str, expected: &[&str]) {
    assert_eq!(drawing(content).problems, expected);
}

#[test]
fn shapes_become_paths() {
    check(
        r##"<rect width="10" height="20"/>
        <path d="M0 0H9V9Z" fill="red" fill-opacity=".5" fill-rule="evenodd" transform="translate(5 6)"/>
        <path d="M0 5H50" stroke="blue" stroke-width="4" stroke-dasharray="20 10" fill="none"/>"##,
        "
        fill path(M0 0 L10 0 L10 20 L0 20 Z)  #000000
        fill evenodd path(M0 0 L9 0 L9 9 Z)  #ff000080  matrix(1 0 0 1 5 6)
        stroke path(M0 5 L50 5)  width=4 dashes=[20 10]  #0000ff",
    );
    // Hidden ones take no time.
    check(
        r##"<g display="none"><rect width="5" height="5"/></g>
        <rect width="5" height="5" visibility="hidden"/>
        <rect width="5" height="5" fill="none"/>
        <rect width="5" height="5" fill="none" stroke="red" stroke-width="0"/>"##,
        "",
    );
}

#[test]
fn nothing_is_drawn_outside_of_the_drawing() {
    check(
        r##"<rect x="90" width="20" height="5"/>"##,
        "
        push clip 0 0 100x100
          fill path(M90 0 L110 0 L110 5 L90 5 Z)  #000000
        pop",
    );
    check(
        r##"<svg x="10" y="10" width="20" height="20" viewBox="0 0 10 10"><rect width="20" height="5"/></svg>"##,
        "
        push clip path(M10 10 L30 10 L30 30 L10 30 Z)
          fill path(M0 0 L20 0 L20 5 L0 5 Z)  #000000  matrix(2 0 0 2 10 10)
        pop",
    );
}

#[test]
fn groups_are_layers_only_where_that_matters() {
    check(
        r##"<g opacity=".5"><rect width="10" height="10"/></g>
        <g opacity=".5"><rect width="10" height="10"/><rect width="5" height="5" fill="red"/></g>"##,
        "
        fill path(M0 0 L10 0 L10 10 L0 10 Z)  #00000080
        push group opacity=0.5
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          fill path(M0 0 L5 0 L5 5 L0 5 Z)  #ff0000
        pop",
    );
    // It blends with the drawing, and not with what is behind it.
    check(
        r##"<g style="mix-blend-mode:multiply"><rect width="10" height="10"/></g>"##,
        "
        push group
          push group blend=Multiply
            fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          pop
        pop",
    );
}

#[test]
fn gradients() {
    check(
        r##"<linearGradient id="a"><stop stop-color="red"/><stop offset="1" stop-color="blue" stop-opacity="0"/></linearGradient>
        <radialGradient id="b" gradientUnits="userSpaceOnUse" cx="50" cy="50" r="20" fx="45" fy="50" spreadMethod="reflect"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></radialGradient>
        <rect width="10" height="20" fill="url(#a)"/>
        <rect width="100" height="100" fill="url(#b)" fill-opacity=".5"/>"##,
        "
        fill path(M0 0 L10 0 L10 20 L0 20 Z)  linear(0 0 to 10 0, #ff0000 0, #0000ff00 1)
        fill path(M0 0 L100 0 L100 100 L0 100 Z)  circles(0 at 45 50 to 20 at 50 50, reflect, #ff000080 0, #0000ff80 1)",
    );
}

#[test]
fn patterns_repeat_from_their_corner() {
    check(
        r##"<pattern id="a" width="10" height="10" x="5" patternUnits="userSpaceOnUse"><rect width="5" height="5"/></pattern>
        <rect width="20" height="10" fill="url(#a)"/>"##,
        "
        push clip path(M0 0 L20 0 L20 10 L0 10 Z)
          fill path(M0 0 L5 0 L5 5 L0 5 Z)  #000000  matrix(1 0 0 1 -5 0)
          fill path(M0 0 L5 0 L5 5 L0 5 Z)  #000000  matrix(1 0 0 1 5 0)
          fill path(M0 0 L5 0 L5 5 L0 5 Z)  #000000  matrix(1 0 0 1 15 0)
        pop",
    );
    check_problems(
        r##"<pattern id="a" width=".01" height=".01" patternUnits="userSpaceOnUse"><rect width="5" height="5"/></pattern>
        <rect width="20" height="10" fill="url(#a)"/>"##,
        &["contains a pattern with too many repeats, which isn't drawn"],
    );
}

#[test]
fn clips() {
    check(
        r##"<clipPath id="a"><path d="M0 0H5V5Z"/></clipPath>
        <clipPath id="all"><rect width="100" height="100"/></clipPath>
        <clipPath id="elsewhere"><rect x="50" width="50" height="50"/></clipPath>
        <rect width="10" height="10" clip-path="url(#a)"/>
        <rect width="20" height="10" clip-path="url(#all)"/>
        <rect width="30" height="10" clip-path="url(#elsewhere)"/>"##,
        "
        push clip path(M0 0 L5 0 L5 5 Z)
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
        pop
        fill path(M0 0 L20 0 L20 10 L0 10 Z)  #000000",
    );
}

#[test]
fn a_mask_with_one_white_shape_is_a_clip() {
    check(
        r##"<mask id="a"><rect width="5" height="5" fill="#fff"/></mask>
        <rect width="10" height="10" mask="url(#a)"/>"##,
        "
        push clip path(M0 0 L5 0 L5 5 L0 5 Z)
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
        pop",
    );
}

#[test]
fn the_brightness_of_a_mask_counts() {
    // Black hides, and what is as bright as #808080 lets half through.
    check(
        r##"<mask id="a"><path d="M0 0H9V9Z" fill="#fff"/><path d="M0 0H4V4Z"/><path d="M0 0H2V2Z" fill="#808080"/></mask>
        <rect width="10" height="10" mask="url(#a)"/>"##,
        "
        push group
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          push mask
            fill path(M0 0 L9 0 L9 9 Z)  #ffffff
            push erase
              fill path(M0 0 L4 0 L4 4 Z)  #000000
            pop
            push erase
              fill path(M0 0 L2 0 L2 2 Z)  #808080
            pop
            fill path(M0 0 L2 0 L2 2 Z)  #ffffff80
          pop
        pop",
    );
    check(
        r##"<linearGradient id="g"><stop stop-color="#fff"/><stop offset="1"/></linearGradient>
        <mask id="a"><rect width="10" height="10" fill="url(#g)"/></mask>
        <rect width="10" height="10" mask="url(#a)"/>"##,
        "
        push group
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          push mask
            fill path(M0 0 L10 0 L10 10 L0 10 Z)  linear(0 0 to 10 0, #ffffff 0, #ffffff00 1)
          pop
        pop",
    );
    // A black mask hides everything.
    check(
        r##"<mask id="a"><rect width="10" height="10"/></mask><rect width="10" height="10" mask="url(#a)"/>"##,
        "",
    );
}

#[test]
fn the_opacity_of_an_alpha_mask_counts() {
    check(
        r##"<mask id="a" style="mask-type:alpha"><rect width="10" height="10" opacity=".5"/></mask>
        <g mask="url(#a)" opacity=".25"><rect width="10" height="10"/></g>"##,
        "
        push group opacity=0.25
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          push mask
            fill path(M0 0 L10 0 L10 10 L0 10 Z)  #00000080
          pop
        pop",
    );
}

#[test]
fn blurs_and_shadows() {
    // Outside of its region, which is a bit larger than the element, a filter draws nothing.
    check(
        r##"<filter id="a"><feGaussianBlur stdDeviation="2"/></filter>
        <path d="M20 20H30V30Z" filter="url(#a)"/>"##,
        "
        push clip 19 19 12x12
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #000000
          pop
        pop",
    );
    check(
        r##"<filter id="a" x="-1" y="-1" width="3" height="3"><feDropShadow dx="1" dy="2" stdDeviation="2" flood-color="#f00" flood-opacity=".5"/></filter>
        <path d="M20 20H30V30Z" filter="url(#a)"/>"##,
        "
        push drop-shadow 1 2  blur=2  #ff000080
          fill path(M20 20 L30 20 L30 30 Z)  #000000
        pop",
    );
}

/// Shadows as Figma writes them. Each is 4 px lower than the one before.
fn figma(shadows: &[&str], content: &str) -> String {
    let hard = "<feColorMatrix in=\"SourceAlpha\" values=\"0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 127 0\" result=\"hard\"/>";
    let mut filter = String::from("<feFlood flood-opacity=\"0\" result=\"below\"/>");
    for (index, color) in shadows.iter().enumerate() {
        let y = 4 * (index + 1);
        filter += &format!(
            "{hard}<feOffset dy=\"{y}\"/><feGaussianBlur stdDeviation=\"2\"/>
            <feComposite in2=\"hard\" operator=\"out\"/><feColorMatrix values=\"{color}\"/>
            <feBlend in2=\"below\" result=\"below\"/>"
        );
    }
    format!(
        "<filter id=\"a\" x=\"0\" y=\"0\" width=\"100\" height=\"100\" filterUnits=\"userSpaceOnUse\"
        color-interpolation-filters=\"sRGB\">{filter}<feBlend in=\"SourceGraphic\" in2=\"below\"/></filter>
        <g filter=\"url(#a)\">{content}</g>"
    )
}

const RED: &str = "0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0.25 0";
const BLUE: &str = "0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0.5 0";

#[test]
fn shadows_from_figma() {
    check(
        &figma(&[RED], "<path d=\"M20 20H30V30Z\"/>"),
        "
        push drop-shadow 0 4  blur=2  #ff000040
          fill path(M20 20 L30 20 L30 30 Z)  #000000
        pop",
    );
    check(
        &figma(&[RED, BLUE], "<path d=\"M20 20H30V30Z\" fill=\"lime\"/>"),
        "
        push group opacity=0.25
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #ff0000  matrix(1 0 0 1 0 4)
          pop
        pop
        push group opacity=0.5
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #0000ff  matrix(1 0 0 1 0 8)
          pop
        pop
        fill path(M20 20 L30 20 L30 30 Z)  #00ff00",
    );
    // Glass throws the same shadow, but it can't be seen through the glass.
    check(
        &figma(
            &[RED],
            "<path d=\"M20 20H30V30Z\" fill=\"#fff\" fill-opacity=\".2\"/>",
        ),
        "
        push group opacity=0.25
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #ff0000  matrix(1 0 0 1 0 4)
          pop
          push erase
            fill path(M20 20 L30 20 L30 30 Z)  #ffffff
          pop
        pop
        fill path(M20 20 L30 20 L30 30 Z)  #ffffff33",
    );
}

#[test]
fn images_inside_of_the_file() {
    let mut png = Vec::new();
    let image = image::RgbImage::from_pixel(2, 1, image::Rgb([9, 9, 9]));
    let mut target = std::io::Cursor::new(&mut png);
    image
        .write_to(&mut target, image::ImageFormat::Png)
        .unwrap();
    let href: String = png.iter().map(|byte| format!("%{byte:02x}")).collect();
    check(
        &format!("<image href=\"data:image/png,{href}\" width=\"20\" height=\"20\"/>"),
        "
        fill 0 0 2x1  image(\"an image in a.svg\" 2x1 matrix(1 0 0 1 0 0))  matrix(10 0 0 10 0 5)",
    );
}

#[test]
fn what_is_missing_is_a_problem() {
    let box_ = "<rect width=\"9\" height=\"9\"";
    for (content, expected) in [
        (
            "<text>Hi</text>".to_string(),
            "contains text, which isn't drawn; turn it into paths in the program that made it",
        ),
        (
            format!("{box_}><animate attributeName=\"x\" to=\"9\" dur=\"1s\"/></rect>"),
            "contains animations, which aren't played",
        ),
        (
            "<image href=\"photo.png\" width=\"9\" height=\"9\"/>".into(),
            "refers to another file (photo.png), which isn't drawn; embed it instead",
        ),
        (
            format!("<filter id=\"a\"><feTurbulence/></filter>{box_} filter=\"url(#a)\"/>"),
            "contains a filter that isn't a blur or shadow, which has no effect",
        ),
    ] {
        check_problems(&content, &[expected]);
    }
}

#[test]
fn the_color_replaces_current_color() {
    let colors = |content: &str| {
        let svg = read(&format!("{START}{content}</svg>")).unwrap();
        [Color::BLACK, Color::rgba(255, 0, 0, 128), Color::BLACK].map(|color| svg.colored(color))
    };
    let [black, red, again] = colors("<path d=\"M0 0H9V9Z\" fill=\"currentColor\"/>");
    assert_eq!(text(&black), "fill path(M0 0 L9 0 L9 9 Z)  #000000\n");
    assert_eq!(text(&red), "fill path(M0 0 L9 0 L9 9 Z)  #ff000080\n");
    assert!(Arc::ptr_eq(&black, &again));
    // Other files are only read once.
    let [black, red, _] = colors("<path d=\"M0 0H9V9Z\"/>");
    assert!(Arc::ptr_eq(&black, &red));
}

#[test]
fn only_some_colors_are_kept() {
    let svg = read(&format!(
        "{START}<rect width=\"9\" height=\"9\" fill=\"currentColor\"/></svg>"
    ));
    let svg = svg.unwrap();
    for n in 0..=255 {
        svg.colored(Color::rgba(n, 0, 0, 255));
    }
    assert_eq!(svg.drawings.lock().unwrap().len(), COLORS);
}

#[test]
fn sizes() {
    let size = |attributes: &str| {
        let text = format!(
            "<svg xmlns=\"{NAMESPACE}\" {attributes}><rect width=\"30\" height=\"40\"/></svg>"
        );
        let drawing = read(&text).unwrap().colored(Color::BLACK);
        (drawing.width, drawing.height)
    };
    assert_eq!(size("width=\"20\" height=\"10\""), (20.0, 10.0));
    assert_eq!(size("viewBox=\"0 0 24 12\""), (24.0, 12.0));
    assert_eq!(size("width=\"48\" viewBox=\"0 0 24 12\""), (48.0, 24.0));
    assert_eq!(size(""), (30.0, 40.0));
}

#[test]
fn errors_say_what_to_do() {
    let error = |text: &str| read(text).err().expect("it isn't a drawing");
    for (text, expected) in [
        (
            "<svg><path/></svg>",
            "write <svg xmlns=\"http://www.w3.org/2000/svg\"> at its start",
        ),
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\">\n  <g></svg>",
            "expected 'g' tag, not 'svg' at 2:6",
        ),
        ("<html></html>", "its first element is <html>, not <svg>"),
        ("", "the document does not have a root node"),
    ] {
        assert_eq!(error(text), format!("can't decode a.svg: {expected}"));
    }
}

#[test]
fn deep_groups_dont_crash() {
    let groups = |depth| {
        let content = format!(
            "{}<rect width=\"9\" height=\"9\"/><rect width=\"8\" height=\"9\"/>{}",
            "<g opacity=\".99\">".repeat(depth),
            "</g>".repeat(depth)
        );
        read(&format!("{START}{content}</svg>"))
    };
    let drawing = groups(1000).unwrap().colored(Color::BLACK);
    assert_eq!(drawing.items.len(), 2002);
    let error = groups(100_000).err().expect("usvg has a limit");
    let expected = "it has too many elements, or too many inside of each other";
    assert_eq!(error, format!("can't decode a.svg: {expected}"));
}

#[test]
fn shadows_in_shadows_cannot_fill_the_memory() {
    let mut content = String::from("<rect width=\"9\" height=\"9\"/>");
    for _ in 0..20 {
        content = figma(&[RED, BLUE], &content);
    }
    let drawing = drawing(&content);
    assert!(drawing.items.len() < 300_000, "{}", drawing.items.len());
}

use oxmotion_core::{DisplayItem, DisplayList, Paint};

use super::*;

mod css;
mod filters;
mod images;
mod limits;
mod masks;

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
          fill path(M-5 0 L0 0 L0 5 L-5 5 Z M5 0 L10 0 L10 5 L5 5 Z M15 0 L20 0 L20 5 L15 5 Z)  #000000
        pop",
    );
    check_problems(
        r##"<pattern id="a" width=".001" height=".001" patternUnits="userSpaceOnUse"><rect width="5" height="5"/></pattern>
        <rect width="20" height="10" fill="url(#a)"/>"##,
        &["contains a pattern with too many repeats, which isn't drawn"],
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
            format!(
                "{box_}><animate attributeName=\"x\" to=\"9\" dur=\"1s\" fill=\"freeze\"/></rect>"
            ),
            "contains animations, which aren't played",
        ),
        (
            format!("<filter id=\"a\"><feTurbulence/></filter>{box_} filter=\"url(#a)\"/>"),
            "contains a filter that isn't a usual blur or shadow, which has no effect",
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

/// Drawing with a colour, and exchanging the colour in a drawing.
#[test]
fn many_colors_look_like_few() {
    const COLOR: &str = "currentColor";
    let shape = "<path d=\"M0 0H9V9Z\"";
    for (content, is_exchanged) in [
        (format!("{shape} fill=\"{COLOR}\" stroke=\"{COLOR}\"/>"), true),
        (format!("{shape} fill=\"{COLOR}\" fill-opacity=\".5\"/>"), true),
        (
            format!(
                "<linearGradient id=\"a\"><stop stop-color=\"{COLOR}\"/><stop offset=\"1\" stop-color=\"red\"/></linearGradient>
                {shape} fill=\"url(#a)\"/>"
            ),
            true,
        ),
        (
            format!("{shape} style=\"filter:drop-shadow(1px 2px 3px {COLOR})\"/>"),
            true,
        ),
        // The shadow of something transparent is another one.
        (
            filters::figma(&[filters::RED], &format!("{shape} fill=\"{COLOR}\"/>")),
            true,
        ),
        // Here, the colour becomes a brightness.
        (
            format!("<mask id=\"a\">{shape} fill=\"{COLOR}\"/></mask>{shape} mask=\"url(#a)\"/>"),
            false,
        ),
    ] {
        let svg = read(&format!("{START}{content}</svg>")).unwrap();
        for color in [[250, 0, 0, 255], [0, 250, 0, 128], [9, 9, 9, 255], [0, 0, 250, 3]] {
            let [r, g, b, a] = color;
            for n in 0..3 {
                let color = Color::rgba(r, g, b.max(n), a);
                assert_eq!(*svg.colored(color), svg.draw(color).unwrap(), "{content}");
            }
        }
        let template = svg.template.get().expect("there were many colours");
        assert_eq!(template.is_some(), is_exchanged, "{content}");
    }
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
    let first = |n| svg.kept(Color::rgba(n, 0, 0, 255)).0;
    assert_eq!(svg.kept(Color::BLACK).1, COLORS);
    assert!(first(100).is_none());
    // One that is used stays longer.
    let old = first(224).unwrap();
    svg.colored(Color::rgba(0, 1, 0, 255));
    assert!(Arc::ptr_eq(&old, &first(224).unwrap()));
    assert!(first(225).is_none());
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
    assert_eq!(size("width=\"1em\" height=\"2rem\""), (16.0, 32.0));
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
        ("", "it is empty"),
        ("GIF89a", "it is a GIF file"),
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
    assert_eq!(error, format!("can't decode a.svg: {TOO_DEEP}"));
}

#[test]
fn a_shape_under_its_outline() {
    check(
        r##"<path d="M10 10H19V19Z" stroke="red" paint-order="stroke"/>"##,
        "
        stroke path(M10 10 L19 10 L19 19 Z)  width=1  #ff0000
        fill path(M10 10 L19 10 L19 19 Z)  #000000",
    );
}

#[test]
fn a_pattern_with_opacity() {
    // The shapes of a tile can be on top of each other, so each can't have it on its own.
    let drawing = drawing(
        "<pattern id=\"a\" width=\"10\" height=\"10\" patternUnits=\"userSpaceOnUse\">
        <path d=\"M0 0H9V9Z\"/><path d=\"M0 0H5V9Z\" fill=\"red\"/></pattern>
        <path d=\"M0 0H10V10Z\" fill=\"url(#a)\" fill-opacity=\".5\"/>",
    );
    let list = text(&drawing);
    assert!(list.contains("push group opacity=0.5"), "\n{list}");
}

#[test]
fn inner_drawings_blend_with_what_is_below() {
    let blended = "<path d=\"M0 0H9V9Z\" style=\"mix-blend-mode:multiply\"/>";
    let groups = |content: &str| {
        let list = text(&drawing(&format!("<path d=\"M0 0H9V9Z\"/>{content}")));
        let groups = list.lines().filter(|line| line.trim() == "push group");
        groups.count()
    };
    // The drawing itself is always one.
    assert_eq!(groups(blended), 1);
    assert_eq!(groups(&format!("<g>{blended}</g>")), 1);
    assert_eq!(
        groups(&format!("<svg width=\"5\" height=\"5\">{blended}</svg>")),
        1
    );
    let clip = "<clipPath id=\"a\"><path d=\"M0 0H5V5Z\"/></clipPath>";
    for group in ["style=\"isolation:isolate\"", "clip-path=\"url(#a)\""] {
        assert_eq!(groups(&format!("{clip}<g {group}>{blended}</g>")), 2);
    }
}

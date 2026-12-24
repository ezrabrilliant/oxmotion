//! Elements that are pictures: how their props get to Rust.

mod common;

use common::{ENTRY, load, project};
use oxmotion_core::FrameOutput;
use oxmotion_js::{JsEngine, JsError};

fn render(element: &str) -> Result<FrameOutput, JsError> {
    let main = format!(
        "import {{ Box, Img, Path, Span, Svg, Text }} from \"oxmotion\";\n\
         export const Main = () => {element};\n"
    );
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    load(dir.path())?.render_frame("Main", 0)
}

fn messages(output: &FrameOutput) -> Vec<&str> {
    output.warnings.iter().map(|w| w.message.as_str()).collect()
}

#[test]
fn props_of_a_path_are_strings_and_numbers() {
    let output = render(
        r#"<Path d="M0 0H9" strokeWidth={2} strokeDasharray={[4, 1.5]} viewBox={[0, 0, 9, 9]}
              fill={undefined} stroke={null} style={{ width: 90 }} />"#,
    )
    .unwrap();
    assert_eq!(messages(&output), [""; 0]);
    assert_eq!(
        output.tree.to_text(),
        "Path d=\"M0 0H9\" strokeDasharray=\"4 1.5\" strokeWidth=2 viewBox=\"0 0 9 9\" {width: 90}  \
         @src/Main.tsx:2:27\n"
    );
}

#[test]
fn props_that_cannot_be_used_are_warnings() {
    let output = render(
        r#"<Path d={["M", 0]} strokeWidth={NaN} strokeDasharray={[1, NaN]} stroke-width={3} style="red">
          <Box />
        </Path>"#,
    )
    .unwrap();
    assert_eq!(
        messages(&output),
        [
            "<Path> style must be an object, got \"red\"",
            "<Path> doesn't support the prop \"stroke-width\", so it has no effect",
            "<Path> doesn't support the prop \"children\", so it has no effect",
            "<Path> d: must be a string or a number, got an array",
            "<Path> strokeWidth: the value is NaN, so it was skipped",
            "<Path> strokeDasharray: must be a string or a number, got an array",
        ]
    );
    let groups: Vec<Option<&str>> = output.warnings.iter().map(|w| w.group.as_deref()).collect();
    assert_eq!(groups[4], Some("prop.strokeWidth"));
    assert_eq!(output.tree.to_text(), "Path  @src/Main.tsx:2:27\n");
}

#[test]
fn mixed_picture_props_keep_valid_lists_and_read_each_value_once() {
    let output = render(
        r#"{
            const path = <Path d="M0 0H9" strokeWidth={Infinity} fill={null} />;
            let reads = 0;
            Object.defineProperty(path.props, "strokeDasharray", {
                enumerable: true,
                get() { return [++reads, 2]; },
            });
            return path;
        }"#,
    )
    .unwrap();
    assert_eq!(
        messages(&output),
        ["<Path> strokeWidth: the value is Infinity, so it was skipped"]
    );
    assert!(
        output
            .tree
            .to_text()
            .contains(r#"Path d="M0 0H9" strokeDasharray="1 2""#)
    );
}

#[test]
fn an_image_needs_only_its_file() {
    let output =
        render(r#"<Img src="a.png" alt="A cat" style={{ objectFit: "cover" }} />"#).unwrap();
    assert_eq!(
        messages(&output),
        ["<Img> doesn't support the prop \"alt\", so it has no effect"]
    );
    assert_eq!(
        output.tree.to_text(),
        "Img src=\"a.png\" {objectFit: \"cover\"}  @src/Main.tsx:2:27\n"
    );
}

#[test]
fn a_drawing_needs_only_its_file() {
    let output = render(r#"<Svg src="a.svg" fill="red" style={{ color: "blue" }} />"#).unwrap();
    assert_eq!(
        messages(&output),
        ["<Svg> doesn't support the prop \"fill\", so it has no effect"]
    );
    assert_eq!(
        output.tree.to_text(),
        "Svg src=\"a.svg\" {color: \"blue\"}  @src/Main.tsx:2:27\n"
    );
}

#[test]
fn names_from_html_point_to_the_element() {
    for (element, hint) in [
        (r#"<img src="a.png" />"#, "Use <Img>."),
        (
            r#"<svg viewBox="0 0 9 9"><path d="M0 0H9" /></svg>"#,
            "Use <Path> for a shape and <Svg> for a file.",
        ),
    ] {
        let error = render(element).unwrap_err().to_string();
        assert!(error.contains(hint), "{error}");
    }
}

#[test]
fn a_path_cannot_be_inside_text() {
    let error = render(r#"<Text>a <Path d="M0 0H9" /></Text>"#).unwrap_err();
    assert!(
        error.to_string().contains(
            "<Path> can't be inside <Text> (src/Main.tsx:2:35). Only text and <Span> can."
        ),
        "{error}"
    );
}

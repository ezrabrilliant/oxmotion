use std::path::Path;

use oxmotion_core::CompositionInfo;
use oxmotion_render::{FrameRenderer, RenderError, RenderOptions, on_render_thread};

const ENTRY: &str = r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={40} height={30} fps={30} durationInFrames={30} />;
"#;

/// Writes a project whose `src/Main.tsx` is `main`, with a font in `public/`.
fn project(main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, contents: &[u8]| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write("src/index.tsx", ENTRY.as_bytes());
    write("src/Main.tsx", main.as_bytes());
    write(
        "public/Quicksand.ttf",
        include_bytes!("../../../tests/fonts/Quicksand.ttf"),
    );
    write("public/broken.ttf", b"not a font");
    dir
}

fn load(root: &Path) -> Result<FrameRenderer, RenderError> {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    FrameRenderer::load(root, "src/index.tsx", options)
}

/// The error of rendering frame 3 of a project.
fn error(main: &str) -> String {
    let dir = project(main);
    on_render_thread(|| {
        load(dir.path())
            .and_then(|mut renderer| renderer.render("Main", 3, &mut Vec::new()))
            .unwrap_err()
            .to_string()
    })
}

#[test]
fn renders_a_frame_from_tsx_to_pixels() {
    let dir = project(
        "import { Fill, Box, useCurrentFrame } from \"oxmotion\";\n\
         export const Main = () => (\n\
           <Fill style={{ background: \"white\" }}>\n\
             <Box style={{ width: useCurrentFrame() * 10, height: 10, background: \"#f00\", zIndex: 1 }} />\n\
           </Fill>\n\
         );\n",
    );
    on_render_thread(|| {
        let mut renderer = load(dir.path()).unwrap();
        let ids: Vec<&CompositionInfo> = renderer.compositions().iter().collect();
        assert_eq!(ids[0].id, "Main");
        // Any order works.
        let mut warnings = Vec::new();
        let frame = renderer.render("Main", 2, &mut warnings).unwrap();
        assert_eq!((frame.width, frame.height), (40, 30));
        assert_eq!(frame.pixel(19, 5), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(20, 5), [255; 4]);
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            warnings[0].message,
            "<Box> style.zIndex isn't supported, so it has no effect"
        );
        let first = renderer.render("Main", 0, &mut warnings).unwrap();
        assert_eq!(first.pixel(0, 5), [255; 4]);
        assert_eq!(warnings.len(), 2);
    });
}

#[test]
fn loaded_fonts_can_be_used_by_their_family_name() {
    let dir = project(
        "import { Text, loadFont, staticFile } from \"oxmotion\";\n\
         loadFont({ family: \"Brand\", src: staticFile(\"Quicksand.ttf\") });\n\
         export const Main = () => <Text style={{ fontFamily: \"Brand\", fontSize: 30 }}>H</Text>;\n",
    );
    on_render_thread(|| {
        let mut warnings = Vec::new();
        let mut renderer = load(dir.path()).unwrap();
        let frame = renderer.render("Main", 0, &mut warnings).unwrap();
        assert!(frame.pixels.iter().any(|byte| *byte > 0));
        assert!(warnings.is_empty());
    });
}

#[test]
fn font_problems_point_at_the_load_font_call() {
    let with_src = |src: &str| {
        error(&format!(
            "import {{ loadFont, staticFile }} from \"oxmotion\";\n\
             loadFont({{ family: \"Brand\", src: staticFile(\"{src}\") }});\n\
             export const Main = () => null;\n"
        ))
    };
    for (src, expected) in [
        (
            "quicksand.ttf",
            "can't load the font \"Brand\": public/quicksand.ttf doesn't exist, but public/Quicksand.ttf does; upper and lower case must match",
        ),
        (
            "missing.ttf",
            "can't load the font \"Brand\": public/missing.ttf doesn't exist",
        ),
        (
            "broken.ttf",
            "can't load the font \"Brand\": public/broken.ttf isn't a TrueType or OpenType font (WOFF and WOFF2 files aren't supported)",
        ),
    ] {
        let error = with_src(src);
        assert!(error.starts_with("src/Main.tsx:2:"), "{error}");
        assert!(error.ends_with(&format!(": {expected}")), "{error}");
    }
}

#[test]
fn an_unknown_family_names_the_frame_and_the_element() {
    assert_eq!(
        error(
            "import { Text } from \"oxmotion\";\n\
             export const Main = () => (\n  <Text style={{ fontFamily: \"Intre\" }}>Hi</Text>\n);\n"
        ),
        "frame 3: src/Main.tsx:3:3: <Text>: there is no font family \"Intre\"; available: Inter"
    );
}

#[test]
fn js_errors_pass_through() {
    let error = error("export const Main = () => { throw new Error(\"boom\"); };\n");
    assert!(
        error.starts_with("frame 3 · <Main>\nError: boom"),
        "{error}"
    );
}

#[test]
fn the_types_the_api_returns_can_be_named() {
    let _: Option<(
        oxmotion_render::CompositionInfo,
        oxmotion_render::ElementTree,
        oxmotion_render::FrameBuffer,
        oxmotion_render::Warning,
        oxmotion_render::SourceLocation,
    )> = None;
    let _: Option<(
        oxmotion_render::DisplayList,
        oxmotion_render::SceneError,
        oxmotion_render::RasterError,
        oxmotion_render::AssetError,
    )> = None;
}

#[test]
fn an_unknown_composition_prop_is_a_load_warning() {
    let dir = project("export const Main = () => null;\n");
    std::fs::write(
        dir.path().join("src/index.tsx"),
        "import { Composition } from \"oxmotion\";\n\
         import { Main } from \"./Main\";\n\
         export default <Composition id=\"Main\" component={Main} width={40} height={30} fps={30} durationInFrames={30} bogus={1} />;\n",
    )
    .unwrap();
    on_render_thread(|| {
        let renderer = load(dir.path()).unwrap();
        let warnings: &[oxmotion_render::Warning] = renderer.load_warnings();
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            warnings[0].message,
            "<Composition id=\"Main\"> doesn't support the prop \"bogus\", so it has no effect"
        );
        let source = warnings[0].source.as_ref().unwrap();
        assert!(
            source.to_string().starts_with("src/index.tsx:3:"),
            "{source}"
        );
    });
}

#[test]
fn scene_returns_the_element_tree_and_the_display_list() {
    let dir = project(
        "import { Fill, Box } from \"oxmotion\";\n\
         export const Main = () => (\n\
           <Fill style={{ background: \"white\" }}>\n\
             <Box style={{ width: 10, height: 10, background: \"#f00\" }} />\n\
           </Fill>\n\
         );\n",
    );
    on_render_thread(|| {
        let mut renderer = load(dir.path()).unwrap();
        let (tree, list) = renderer.scene("Main", 0, &mut Vec::new()).unwrap();
        let tree_text = tree.to_text();
        assert!(
            tree_text
                .lines()
                .any(|line| line.trim_start().starts_with("Box {") && line.contains("width: 10")),
            "{tree_text}"
        );
        let list_text = list.to_text();
        assert!(list_text.starts_with("frame 40x30\n"), "{list_text}");
        assert!(
            list_text
                .lines()
                .any(|line| line == "fill 0 0 10x10  #ff0000"),
            "{list_text}"
        );
    });
}

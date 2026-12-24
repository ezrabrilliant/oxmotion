//! The code examples of the documentation, as a project. `cargo xtask types` checks their
//! types, and `crates/oxmotion/tests/docs.rs`, which has this file as a module too, renders them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Where the skills for coding agents are, one in each folder.
pub const SKILLS: &str = "plugin/skills";
/// The copy of the reference in one of the skills, because each skill is installed on its own.
pub const REFERENCE_COPY: &str = "make-video/reference.md";

/// The pages with examples, and what the names of their examples start with.
fn pages(repo: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let mut pages = vec![
        (repo.join("README.md"), "readme".to_string()),
        (repo.join("crates/oxmotion/README.md"), "crate".to_string()),
        (repo.join("docs/reference.md"), "reference".to_string()),
    ];
    for skill in skills(repo)? {
        let name = skill.file_name().unwrap_or_default().to_string_lossy();
        pages.push((skill.join("SKILL.md"), name.replace('-', "_")));
    }
    Ok(pages)
}

/// The folders of the skills.
pub fn skills(repo: &Path) -> io::Result<Vec<PathBuf>> {
    let mut skills = fs::read_dir(repo.join(SKILLS))?
        .map(|entry| Ok(entry?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    skills.sort();
    Ok(skills)
}

/// What stands in for the files that the examples import.
const FILES: [(&str, &str); 6] = [
    (
        "src/Intro.tsx",
        "import { Text } from \"oxmotion\";\n\
         export const Intro = (props: { title: string }) => <Text>{props.title}</Text>;\n",
    ),
    ("src/Outro.tsx", "export const Outro = () => null;\n"),
    ("src/prices.json", "[3, 1, 2]\n"),
    (
        "src/words.json",
        "[{ \"text\": \"Hello\", \"start\": 0.5, \"end\": 2 }]\n",
    ),
    (
        "node_modules/d3-scale/index.js",
        "export const scaleLinear = () => ({ domain: () => ({ range: () => (x) => x * 40 }) });\n",
    ),
    (
        "node_modules/d3-scale/index.d.ts",
        "type Scale = { (x: number): number; domain(d: number[]): Scale; range(r: number[]): Scale };\n\
         export function scaleLinear(): Scale;\n",
    ),
];

/// The size of the part of the picture that an example draws into.
pub const CELL: (usize, usize) = (400, 300);

/// The size of the video that an example of a skill draws.
pub const VIDEO: (usize, usize) = (540, 960);

/// What [`write`] makes of the examples.
pub struct Compositions {
    /// Those in the composition "Pictures", from left to right. They're drawn without FFmpeg.
    pub pictures: Vec<Example>,
    /// Those in "Media", with sounds and videos.
    pub media: Vec<Example>,
    /// The examples in the skills that draw a whole video. Each is a composition with its name.
    pub videos: Vec<Example>,
    /// The compositions that the examples themselves have.
    pub own: Vec<String>,
}

pub struct Example {
    /// The page and the line, such as `reference-45`.
    pub name: String,
    /// Whether there is something to see.
    pub visible: bool,
}

/// Writes a project with every example into `folder`, but not the pictures and sounds that they
/// name.
pub fn write(repo: &Path, folder: &Path) -> io::Result<Compositions> {
    for (path, text) in FILES {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap_or(folder))?;
        fs::write(path, text)?;
    }
    let names = exports(repo)?.join(", ");
    let mut imports = String::new();
    let mut lists = Vec::new();
    let mut compositions = Compositions {
        pictures: Vec::new(),
        media: Vec::new(),
        videos: Vec::new(),
        own: Vec::new(),
    };
    // Which component of its module draws an example.
    let mut components = [Vec::new(), Vec::new()];
    let skills = repo.join(SKILLS);
    for (page, short) in pages(repo)? {
        let is_skill = page.starts_with(&skills);
        for (line, code) in examples(&fs::read_to_string(page)?) {
            let name = format!("{short}-{line}");
            let variable = format!("{short}{line}");
            let is_media = code.contains("<Video") || code.contains("<Audio");
            let mut visible = !is_media || code.contains("<Video");
            let mut component = Some("Example");
            // The code starts in line 2 of its file.
            let module = if code.contains("export default") {
                lists.push(format!("{{{variable}.default}}"));
                let ids = code.split(" id=\"").skip(1);
                let ids = ids.filter_map(|rest| rest.split('"').next());
                compositions.own.extend(ids.map(str::to_string));
                component = None;
                format!("\n{code}")
            } else if code.starts_with("import ") {
                component = code
                    .split_once("export function ")
                    .and_then(|(_, rest)| rest.split_once('('))
                    .map(|(name, _)| name);
                format!("\n{code}")
            } else {
                let (before, after) = if code.starts_with('<') {
                    ("return <>", "</>;")
                } else {
                    visible = false;
                    ("", "return null;")
                };
                format!(
                    "import {{ {names} }} from \"oxmotion\"; export function Example() {{ \
                     const frame = useCurrentFrame(); \
                     const {{ width, height, fps }} = useVideoConfig(); \
                     {before}\n{code}{after} }}\n"
                )
            };
            fs::write(folder.join(format!("src/{name}.tsx")), module)?;
            imports += &format!("import * as {variable} from \"./{name}\";\n");
            if let Some(component) = component
                && is_skill
                && code.starts_with("import ")
            {
                let (width, height) = VIDEO;
                lists.push(format!(
                    "<Composition id=\"{name}\" component={{{variable}.{component}}} \
                     width={{{width}}} height={{{height}}} fps={{30}} durationInFrames={{90}} />"
                ));
                compositions.videos.push(Example { name, visible });
            } else if let Some(component) = component {
                let (examples, components) = if is_media {
                    (&mut compositions.media, &mut components[1])
                } else {
                    (&mut compositions.pictures, &mut components[0])
                };
                examples.push(Example { name, visible });
                components.push(format!("{variable}.{component}"));
            }
        }
    }
    let [pictures, media] = components.map(|names| names.join(", "));
    let lists = lists.concat();
    let (width, height) = CELL;
    let index = format!(
        r##"// @ts-nocheck: the examples need no props to be drawn.
import {{ Box, Composition, Fill }} from "oxmotion";
{imports}
const draw = (examples) => () => (
  <Fill style={{{{ background: "#101010" }}}}>
    {{examples.map((Example, i) => (
      <Box style={{{{ position: "absolute", left: i * {width}, width: {width}, height: {height}, overflow: "hidden" }}}}>
        <Example />
      </Box>
    ))}}
  </Fill>
);
const composition = (id, examples) => (
  <Composition id={{id}} component={{draw(examples)}} width={{{width} * examples.length}} height={{{height}}} fps={{30}} durationInFrames={{90}} />
);

export default (
  <>
    {{composition("Pictures", [{pictures}])}}
    {{composition("Media", [{media}])}}
    {lists}
  </>
);
"##
    );
    fs::write(folder.join("src/index.tsx"), index)?;
    Ok(compositions)
}

/// The names of the values that a video can import from "oxmotion".
pub fn exports(repo: &Path) -> io::Result<Vec<String>> {
    exported(repo, &["export {", "export const "])
}

fn exported(repo: &Path, starts: &[&str]) -> io::Result<Vec<String>> {
    let text = fs::read_to_string(repo.join("crates/oxmotion-js/js/index.ts"))?;
    let names = text.lines().filter_map(|line| {
        let rest = starts.iter().find_map(|start| line.strip_prefix(start))?;
        rest.split(['}', ':']).next()
    });
    Ok(names
        .flat_map(|names| names.split(','))
        .map(|name| name.trim().to_string())
        .collect())
}

/// The names of the types that a video can import from "oxmotion".
pub fn exported_types(repo: &Path) -> io::Result<Vec<String>> {
    exported(repo, &["export type {"])
}

/// The TSX in a page, with the line where each example starts.
fn examples(page: &str) -> Vec<(usize, String)> {
    let mut examples = Vec::new();
    let mut code: Option<(usize, String)> = None;
    for (number, line) in page.lines().enumerate() {
        match &mut code {
            None if line == "```tsx" => code = Some((number + 2, String::new())),
            None => {}
            Some(_) if line == "```" => examples.extend(code.take()),
            Some((_, text)) => {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    examples
}

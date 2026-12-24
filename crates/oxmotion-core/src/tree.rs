use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::{Sound, SourceLocation};

/// The native elements a frame is made of. `Run` is a piece of text inside a
/// `Text` or `Span`; users never write it, the JSX runtime creates it from strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ElementKind {
    Fill,
    Box,
    Text,
    Span,
    Run,
    Path,
    Img,
    Svg,
    Video,
}

impl ElementKind {
    /// Whether the element is part of a `Text` instead of having a box of its own.
    pub fn is_inline(self) -> bool {
        matches!(self, ElementKind::Span | ElementKind::Run)
    }

    /// Whether the element is a picture, which has a size of its own and no children.
    pub fn is_picture(self) -> bool {
        matches!(
            self,
            ElementKind::Path | ElementKind::Img | ElementKind::Svg | ElementKind::Video
        )
    }
}

/// The raw value of a style or prop, exactly as JS produced it. CSS strings are parsed later, in
/// `oxmotion-scene`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StyleValue {
    Number(f64),
    Text(String),
}

// A frame can have thousands of string values. Trying the number variant of an
// untagged enum first would allocate a discarded error for every one of them.
impl<'de> Deserialize<'de> for StyleValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Value;

        impl serde::de::Visitor<'_> for Value {
            type Value = StyleValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a number or a string")
            }

            fn visit_f64<E>(self, value: f64) -> Result<StyleValue, E> {
                Ok(StyleValue::Number(value))
            }

            fn visit_i64<E>(self, value: i64) -> Result<StyleValue, E> {
                Ok(StyleValue::Number(value as f64))
            }

            fn visit_u64<E>(self, value: u64) -> Result<StyleValue, E> {
                Ok(StyleValue::Number(value as f64))
            }

            fn visit_str<E>(self, value: &str) -> Result<StyleValue, E> {
                Ok(StyleValue::Text(value.to_owned()))
            }

            fn visit_string<E>(self, value: String) -> Result<StyleValue, E> {
                Ok(StyleValue::Text(value))
            }
        }

        deserializer.deserialize_any(Value)
    }
}

impl StyleValue {
    /// The value as CSS text; a number is written out.
    pub fn css_text(&self) -> Cow<'_, str> {
        match self {
            StyleValue::Number(n) => n.to_string().into(),
            StyleValue::Text(text) => text.as_str().into(),
        }
    }
}

/// One element of a frame. Nodes are stored in pre-order: a parent always comes
/// before its children, and siblings keep their JSX order (later siblings paint on top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub kind: ElementKind,
    /// Index of the parent node; `None` for top-level nodes.
    pub parent: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, StyleValue>,
    /// What else is set on a picture, such as the `d` of a `<Path>`. Empty for every other
    /// kind.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, StyleValue>,
    /// The text of a `Run`; `None` for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Where the element was written, when the JSX runtime knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
}

/// All elements of one frame, as a flat pre-order list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementTree {
    pub nodes: Vec<Node>,
}

/// Something worth telling the user that doesn't stop the render.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Warning {
    pub message: String,
    /// Warnings of the same group and source count as one, even if their messages quote
    /// different values, as with an animated style. Without a group the message decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Good to know, but nothing is wrong: `--strict` ignores it.
    #[serde(default)]
    pub hint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
}

/// What running the JS for one frame produces.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "FlatFrame")]
pub struct FrameOutput {
    #[serde(flatten)]
    pub tree: ElementTree,
    /// What the frame plays.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub warnings: Vec<Warning>,
}

// Deserializing with `flatten` would buffer the entire node list in a temporary
// tree before decoding it. Read the three fields directly from the JS output.
#[derive(Deserialize)]
struct FlatFrame {
    nodes: Vec<Node>,
    #[serde(default)]
    sounds: Vec<Sound>,
    #[serde(default)]
    warnings: Vec<Warning>,
}

impl From<FlatFrame> for FrameOutput {
    fn from(frame: FlatFrame) -> Self {
        Self {
            tree: ElementTree { nodes: frame.nodes },
            sounds: frame.sounds,
            warnings: frame.warnings,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TreeError {
    #[error("node {index}: parent {parent} must come before the node")]
    ParentAfterChild { index: usize, parent: u32 },
    #[error("node {index}: a {child:?} can't be inside a {parent:?}")]
    InvalidNesting {
        index: usize,
        parent: ElementKind,
        child: ElementKind,
    },
    #[error("node {index}: a {kind:?} must be inside a Text or Span")]
    MissingTextParent { index: usize, kind: ElementKind },
    #[error("node {index}: only Run nodes carry text, and every Run needs text")]
    TextMismatch { index: usize },
    #[error("node {index}: the parent must be the previous node or one of its ancestors")]
    NotPreOrder { index: usize },
}

impl ElementTree {
    /// Checks the structural rules the renderer relies on.
    pub fn validate(&self) -> Result<(), TreeError> {
        for (index, node) in self.nodes.iter().enumerate() {
            if (node.kind == ElementKind::Run) != node.text.is_some() {
                return Err(TreeError::TextMismatch { index });
            }
            let parent_kind = match node.parent {
                None => None,
                Some(parent) if parent as usize >= index => {
                    return Err(TreeError::ParentAfterChild { index, parent });
                }
                Some(parent) => Some(self.nodes[parent as usize].kind),
            };
            let in_text = matches!(parent_kind, Some(ElementKind::Text | ElementKind::Span));
            match node.kind {
                ElementKind::Span | ElementKind::Run if !in_text => {
                    return Err(TreeError::MissingTextParent {
                        index,
                        kind: node.kind,
                    });
                }
                kind if in_text && !kind.is_inline() => {
                    return Err(TreeError::InvalidNesting {
                        index,
                        parent: parent_kind.unwrap_or(ElementKind::Text),
                        child: node.kind,
                    });
                }
                _ => {}
            }
            if let Some(parent) = parent_kind
                && (parent == ElementKind::Run || parent.is_picture())
            {
                return Err(TreeError::InvalidNesting {
                    index,
                    parent,
                    child: node.kind,
                });
            }
        }
        self.validate_order()
    }

    /// Checks that the content of every node follows it without a gap. Parents must
    /// already be known to come before their children.
    fn validate_order(&self) -> Result<(), TreeError> {
        // The previous node and its ancestors.
        let mut open = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let parent = node.parent.map(|parent| parent as usize);
            while open.last().is_some_and(|last| Some(*last) != parent) {
                open.pop();
            }
            if parent.is_some() && open.is_empty() {
                return Err(TreeError::NotPreOrder { index });
            }
            open.push(index);
        }
        Ok(())
    }

    /// A readable, stable text form used by snapshot tests and debugging:
    ///
    /// ```text
    /// Fill {background: "#000"}  @src/Intro.tsx:9:5
    ///   Path d="M0 0H9" strokeWidth=2 {width: 24}  @src/Intro.tsx:8:7
    ///   Text {fontSize: 96}  @src/Intro.tsx:10:7
    ///     "Hello"
    /// ```
    pub fn to_text(&self) -> String {
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        let mut roots = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            match node.parent {
                Some(parent) => children[parent as usize].push(index),
                None => roots.push(index),
            }
        }
        let mut out = String::new();
        let mut stack: Vec<(usize, usize)> = roots.into_iter().rev().map(|i| (i, 0)).collect();
        while let Some((index, depth)) = stack.pop() {
            let node = &self.nodes[index];
            let indent = "  ".repeat(depth);
            if let Some(text) = &node.text {
                let _ = writeln!(out, "{indent}{text:?}");
            } else {
                let _ = write!(out, "{indent}{:?}", node.kind);
                for (name, value) in &node.props {
                    let _ = match value {
                        StyleValue::Number(n) => write!(out, " {name}={n}"),
                        StyleValue::Text(s) => write!(out, " {name}={s:?}"),
                    };
                }
                if !node.style.is_empty() {
                    let props: Vec<String> = node
                        .style
                        .iter()
                        .map(|(key, value)| match value {
                            StyleValue::Number(n) => format!("{key}: {n}"),
                            StyleValue::Text(s) => format!("{key}: {s:?}"),
                        })
                        .collect();
                    let _ = write!(out, " {{{}}}", props.join(", "));
                }
                if let Some(source) = &node.source {
                    let _ = write!(out, "  @{source}");
                }
                out.push('\n');
            }
            for &child in children[index].iter().rev() {
                stack.push((child, depth + 1));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(kind: ElementKind, parent: Option<u32>) -> Node {
        Node {
            kind,
            parent,
            style: BTreeMap::new(),
            props: BTreeMap::new(),
            text: None,
            source: None,
        }
    }

    fn run(parent: u32, text: &str) -> Node {
        Node {
            text: Some(text.into()),
            ..node(ElementKind::Run, Some(parent))
        }
    }

    #[test]
    fn frame_values_round_trip_without_changing_the_flat_format() {
        let json = serde_json::json!({
            "nodes": [{
                "kind": "Path", "parent": null,
                "style": {"top": -7, "left": 0.25, "width": 80, "color": "red"},
                "props": {"d": "M0 0L1 1", "strokeWidth": 1.5}
            }]
        });
        let frame: FrameOutput = serde_json::from_value(json).unwrap();
        assert!(frame.sounds.is_empty() && frame.warnings.is_empty());
        let node = &frame.tree.nodes[0];
        assert_eq!(node.style["top"], StyleValue::Number(-7.0));
        assert_eq!(node.style["width"], StyleValue::Number(80.0));
        assert_eq!(node.style["left"], StyleValue::Number(0.25));
        assert_eq!(node.style["color"], StyleValue::Text("red".into()));
        let serialized = serde_json::to_value(&frame).unwrap();
        assert!(serialized.get("tree").is_none());
        assert_eq!(serialized["nodes"][0]["props"]["d"], "M0 0L1 1");
        assert_eq!(
            serde_json::from_value::<FrameOutput>(serialized).unwrap(),
            frame
        );
    }

    #[test]
    fn invalid_style_values_are_rejected() {
        for invalid in ["null", "true", "[]", "{}"] {
            assert!(serde_json::from_str::<StyleValue>(invalid).is_err());
        }
    }

    #[test]
    fn deserializes_the_js_handoff_format() {
        let json = r##"{
            "nodes": [
                {"kind": "Fill", "parent": null, "style": {"background": "#000", "gap": 32}},
                {"kind": "Text", "parent": 0, "source": {"file": "src/A.tsx", "line": 3, "column": 7}},
                {"kind": "Run", "parent": 1, "text": "Hi"}
            ],
            "sounds": [{"src": "sound.wav", "start": 0, "elapsed": 1.25, "rate": 1, "volume": 0.5}],
            "warnings": [{"message": "careful"}]
        }"##;
        let output: FrameOutput = serde_json::from_str(json).unwrap();
        assert_eq!(output.tree.nodes.len(), 3);
        assert_eq!(output.tree.nodes[0].style["gap"], StyleValue::Number(32.0));
        assert_eq!(output.tree.nodes[2].text.as_deref(), Some("Hi"));
        assert_eq!(output.sounds[0].src, "sound.wav");
        assert_eq!(output.sounds[0].elapsed, 1.25);
        assert_eq!(output.warnings[0].message, "careful");
        output.tree.validate().unwrap();
    }

    #[test]
    fn validate_rejects_a_parent_after_its_child() {
        let tree = ElementTree {
            nodes: vec![
                node(ElementKind::Box, Some(1)),
                node(ElementKind::Box, None),
            ],
        };
        assert_eq!(
            tree.validate(),
            Err(TreeError::ParentAfterChild {
                index: 0,
                parent: 1
            })
        );
    }

    #[test]
    fn validate_rejects_text_outside_text() {
        let tree = ElementTree {
            nodes: vec![node(ElementKind::Box, None), run(0, "loose")],
        };
        assert_eq!(
            tree.validate(),
            Err(TreeError::MissingTextParent {
                index: 1,
                kind: ElementKind::Run
            })
        );
    }

    #[test]
    fn validate_rejects_a_box_inside_text() {
        let tree = ElementTree {
            nodes: vec![
                node(ElementKind::Text, None),
                node(ElementKind::Box, Some(0)),
            ],
        };
        assert!(matches!(
            tree.validate(),
            Err(TreeError::InvalidNesting { index: 1, .. })
        ));
    }

    #[test]
    fn validate_rejects_a_child_listed_after_its_parents_sibling() {
        let tree = ElementTree {
            nodes: vec![
                node(ElementKind::Box, None),
                node(ElementKind::Box, None),
                node(ElementKind::Box, Some(0)),
            ],
        };
        assert_eq!(tree.validate(), Err(TreeError::NotPreOrder { index: 2 }));
    }

    #[test]
    fn validate_accepts_a_return_to_any_ancestor() {
        let tree = ElementTree {
            nodes: vec![
                node(ElementKind::Box, None),
                node(ElementKind::Box, Some(0)),
                node(ElementKind::Box, Some(1)),
                node(ElementKind::Box, Some(0)),
                node(ElementKind::Box, None),
                node(ElementKind::Box, Some(4)),
            ],
        };
        assert_eq!(tree.validate(), Ok(()));
    }

    #[test]
    fn warnings_can_be_deduplicated() {
        let warning = |line| Warning {
            message: "careful".into(),
            group: None,
            hint: false,
            source: Some(SourceLocation {
                file: "src/A.tsx".into(),
                line,
                column: 7,
            }),
        };
        let unique: std::collections::HashSet<Warning> =
            [warning(3), warning(3), warning(4)].into_iter().collect();
        assert_eq!(unique.len(), 2);
    }

    #[test]
    fn to_text_prints_an_indented_tree() {
        let mut fill = node(ElementKind::Fill, None);
        fill.style
            .insert("background".into(), StyleValue::Text("#000".into()));
        let mut text = node(ElementKind::Text, Some(0));
        text.style
            .insert("fontSize".into(), StyleValue::Number(96.0));
        text.source = Some(SourceLocation {
            file: "src/A.tsx".into(),
            line: 3,
            column: 7,
        });
        let tree = ElementTree {
            nodes: vec![
                fill,
                text,
                run(1, "Hello "),
                node(ElementKind::Span, Some(1)),
                run(3, "world"),
                node(ElementKind::Box, None),
            ],
        };
        assert_eq!(
            tree.to_text(),
            "Fill {background: \"#000\"}\n  Text {fontSize: 96}  @src/A.tsx:3:7\n    \"Hello \"\n    Span\n      \"world\"\nBox\n"
        );
    }
}

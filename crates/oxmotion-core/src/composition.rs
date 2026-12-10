use serde::{Deserialize, Serialize};

/// A registered `<Composition>`: one video the project can render.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionInfo {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_in_frames: u32,
    /// The `defaultProps` object, as JSON. Functions inside it are dropped.
    #[serde(default)]
    pub default_props: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_camel_case_fields() {
        let info: CompositionInfo = serde_json::from_str(
            r#"{"id":"Intro","width":1920,"height":1080,"fps":30,"durationInFrames":150,"defaultProps":{"title":"Hello"}}"#,
        )
        .unwrap();
        assert_eq!(info.id, "Intro");
        assert_eq!(info.duration_in_frames, 150);
        assert_eq!(info.default_props["title"], "Hello");
    }
}

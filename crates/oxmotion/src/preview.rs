use std::sync::Arc;

use clap::Args;
use oxmotion_preview::{PreviewError, ReadProps, Source};
use oxmotion_render::Driver;

use crate::project::{ENTRY, find_project, read_props};
use crate::{CliError, types};

#[derive(Args)]
pub struct PreviewArgs {
    /// The file that registers the compositions
    #[arg(default_value = ENTRY)]
    entry: String,

    /// Props that override defaultProps: a JSON object, or a file that contains one
    #[arg(long, value_name = "JSON|FILE")]
    props: Option<String>,
}

pub fn run(args: PreviewArgs) -> Result<(), CliError> {
    let entry = module_path(&args.entry);
    let root = find_project(&entry)?;
    // The other commands end with these errors too, but the window would stay open.
    if let Some(props) = &args.props
        && !read_props(props).map_err(CliError::Usage)?.is_object()
    {
        return Err(CliError::Usage("--props must be a JSON object".to_string()));
    }
    let read = |props: String| -> Arc<ReadProps> { Arc::new(move || read_props(&props)) };
    types::update(&root);
    let driver = Driver::from_env().map_err(|error| CliError::Usage(error.to_string()))?;
    let source = Source {
        root,
        entry,
        props: args.props.map(read),
        driver: Some(driver.unwrap_or_default()),
    };
    oxmotion_preview::run(source).map_err(|error: PreviewError| CliError::Usage(error.to_string()))
}

/// The path as an import writes it: with `/`, and without `./` at the start.
fn module_path(entry: &str) -> String {
    let path = if cfg!(windows) {
        entry.replace('\\', "/")
    } else {
        entry.to_string()
    };
    path.trim_start_matches("./").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_written_like_imports() {
        assert_eq!(module_path("src/index.tsx"), "src/index.tsx");
        assert_eq!(module_path("./src/index.tsx"), "src/index.tsx");
        if cfg!(windows) {
            assert_eq!(module_path(r".\src\other.tsx"), "src/other.tsx");
        }
    }
}

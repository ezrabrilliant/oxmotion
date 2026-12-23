use clap::Args;
use oxmotion_preview::{PreviewError, Source};
use oxmotion_render::Driver;

use crate::project::{ENTRY, find_project, read_props};
use crate::{CliError, print_error, types};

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
    let props = args.props.as_deref().map(read_props).transpose()?;
    // The other commands end with this error too, but the window would stay open.
    if props.as_ref().is_some_and(|props| !props.is_object()) {
        return Err(CliError::Usage("--props must be a JSON object".to_string()));
    }
    // For the editor. A project without a tsconfig.json has no use for them.
    if root.join("tsconfig.json").is_file()
        && let Err(error) = types::write(&root)
    {
        print_error(format_args!(
            "warning: can't write the types for your editor to .oxmotion/types: {error}\n"
        ));
    }
    let driver = Driver::from_env().map_err(|error| CliError::Usage(error.to_string()))?;
    let source = Source {
        root,
        entry,
        props,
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

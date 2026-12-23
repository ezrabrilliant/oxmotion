//! The types that editors use for `import ... from "oxmotion"`.

use std::io;
use std::path::Path;

use crate::print_error;

/// Brings the types in a project up to date, or adds them to a fresh clone. A project without
/// a tsconfig.json has no use for them.
pub fn update(root: &Path) {
    if root.join("tsconfig.json").is_file()
        && let Err(error) = write(root)
    {
        print_error(format_args!(
            "warning: can't write the types for your editor to .oxmotion/types: {error}\n"
        ));
    }
}

/// Writes the types of this version of oxmotion to `.oxmotion/types` in the project, where the
/// tsconfig.json of a new project looks for them. Files that are up to date aren't touched.
pub fn write(root: &Path) -> io::Result<()> {
    let folder = root.join(".oxmotion");
    std::fs::create_dir_all(folder.join("types"))?;
    // The folder ignores itself, so git leaves it out of any project.
    write_new(&folder.join(".gitignore"), "*\n")?;
    for (name, text) in oxmotion_render::type_declarations() {
        write_new(&folder.join("types").join(name), &text)?;
    }
    Ok(())
}

fn write_new(path: &Path, text: &str) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    std::fs::write(path, text)
}

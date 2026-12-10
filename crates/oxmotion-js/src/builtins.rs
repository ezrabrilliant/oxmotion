//! The built-in `oxmotion` modules, written in TypeScript in `js/` and embedded in
//! the binary. They are compiled with the same oxc transform as user files.

/// Whether `module_id` names a built-in module.
pub(crate) fn is_builtin(module_id: &str) -> bool {
    module_id == "oxmotion" || module_id.starts_with("oxmotion/")
}

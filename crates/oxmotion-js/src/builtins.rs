//! The built-in `oxmotion` modules, written in TypeScript in `js/` and embedded in
//! the binary. They are compiled with the same oxc transform as user files.

const BUILTINS: &[(&str, &str)] = &[
    ("oxmotion", include_str!("../js/index.ts")),
    ("oxmotion/jsx-runtime", include_str!("../js/jsx-runtime.ts")),
    (
        "oxmotion/jsx-dev-runtime",
        include_str!("../js/jsx-dev-runtime.ts"),
    ),
    (
        "oxmotion/internal/element.ts",
        include_str!("../js/element.ts"),
    ),
    (
        "oxmotion/internal/registry.ts",
        include_str!("../js/registry.ts"),
    ),
    (
        "oxmotion/internal/expand.ts",
        include_str!("../js/expand.ts"),
    ),
    (
        "oxmotion/internal/console.ts",
        include_str!("../js/console.ts"),
    ),
    (
        "oxmotion/internal/pictures.ts",
        include_str!("../js/pictures.ts"),
    ),
    (
        "oxmotion/internal/timing.ts",
        include_str!("../js/timing.ts"),
    ),
    (
        "oxmotion/internal/native.ts",
        include_str!("../js/native.ts"),
    ),
    (
        "oxmotion/internal/colors.ts",
        include_str!("../js/colors.ts"),
    ),
    ("oxmotion/internal/noise.ts", include_str!("../js/noise.ts")),
    ("oxmotion/internal/fonts.ts", include_str!("../js/fonts.ts")),
    ("oxmotion/internal/text.ts", include_str!("../js/text.ts")),
    ("oxmotion/internal/audio.ts", include_str!("../js/audio.ts")),
    ("oxmotion/internal/clip.ts", include_str!("../js/clip.ts")),
    (
        "oxmotion/internal/numbers.ts",
        include_str!("../js/numbers.ts"),
    ),
    (
        "oxmotion/internal/random.ts",
        include_str!("../js/random.ts"),
    ),
    ("oxmotion/internal/clock.ts", include_str!("../js/clock.ts")),
    (
        "oxmotion/internal/timers.ts",
        include_str!("../js/timers.ts"),
    ),
    (
        "oxmotion/internal/interpolate.ts",
        include_str!("../js/interpolate.ts"),
    ),
    (
        "oxmotion/internal/easing.ts",
        include_str!("../js/easing.ts"),
    ),
    (
        "oxmotion/internal/spring.ts",
        include_str!("../js/spring.ts"),
    ),
];

/// Whether `module_id` names a built-in module. Only ids in the table count, so a
/// project folder named `oxmotion/` still holds project files.
pub(crate) fn is_builtin(module_id: &str) -> bool {
    source(module_id).is_some()
}

/// Every built-in module and its TypeScript source.
pub(crate) fn sources() -> impl Iterator<Item = (&'static str, &'static str)> {
    BUILTINS.iter().copied()
}

/// The TypeScript source of a built-in module.
pub(crate) fn source(module_id: &str) -> Option<&'static str> {
    BUILTINS
        .iter()
        .find(|(id, _)| *id == module_id)
        .map(|(_, source)| *source)
}

/// The file name a built-in module should be compiled as (it needs a `.ts` extension).
pub(crate) fn file_name(module_id: &str) -> String {
    if module_id.ends_with(".ts") {
        module_id.to_string()
    } else {
        format!("{module_id}.ts")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_compiles() {
        for (id, source) in BUILTINS {
            crate::transform::transform(&file_name(id), source)
                .unwrap_or_else(|e| panic!("{id} doesn't compile: {e}"));
        }
    }

    #[test]
    fn finds_public_and_internal_modules() {
        assert!(source("oxmotion").is_some());
        assert!(source("oxmotion/jsx-dev-runtime").is_some());
        assert!(source("oxmotion/internal/expand.ts").is_some());
        assert!(source("oxmotion/internal/nope.ts").is_none());
        assert!(is_builtin("oxmotion/internal/expand.ts"));
        assert!(!is_builtin("src/oxmotion.ts"));
        // A project folder named oxmotion/ holds project files, not built-ins.
        assert!(!is_builtin("oxmotion/helper.ts"));
        assert!(!is_builtin("oxmotion/internal/nope.ts"));
    }
}

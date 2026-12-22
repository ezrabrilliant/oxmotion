use std::sync::Arc;

use oxmotion_core::{ElementKind, FontRegistration, FontSlant, SourceLocation};
use parley::fontique::{
    Blob, Collection, CollectionOptions, FontInfoOverride, GenericFamily, SourceCache,
};
use parley::{FontContext, FontFamilyName, FontStyle, FontWeight};

use crate::SceneError;

/// The family of text that doesn't set `fontFamily`. It is part of oxmotion, so such text
/// looks the same on every machine.
pub(crate) const DEFAULT_FAMILY: &str = "Inter";

/// Inter: a variable font with weights from 100 to 900 and an optical size axis.
static INTER: &[u8] = include_bytes!("../assets/Inter.ttf");

/// The fonts a project can use: the built-in Inter, files registered with `loadFont()`
/// and, if wanted, the fonts installed on this machine. Clones share the font files'
/// bytes, so each render thread can have its own.
#[derive(Clone)]
pub struct FontLibrary {
    pub(crate) context: FontContext,
    /// Names from `loadFont()`, in call order.
    loaded: Vec<String>,
}

impl FontLibrary {
    /// Inter, and the fonts added with `register`. Tests use this, so their output doesn't
    /// depend on the machine.
    pub fn without_system_fonts() -> Self {
        Self::new(false)
    }

    /// Installed fonts too.
    pub fn with_system_fonts() -> Self {
        Self::new(true)
    }

    fn new(system_fonts: bool) -> Self {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts,
        });
        let inter = FontInfoOverride {
            family_name: Some(DEFAULT_FAMILY),
            ..FontInfoOverride::default()
        };
        let added = collection.register_fonts(Blob::new(Arc::new(INTER)), Some(inter));
        // A server often has no fonts at all. `sans-serif` is Inter there, so that a list
        // such as "Brand, sans-serif" works on it.
        for generic in [GenericFamily::SansSerif, GenericFamily::SystemUi] {
            if collection.generic_families(generic).next().is_none() {
                collection.set_generic_families(generic, added.iter().map(|(id, _)| *id));
            }
        }
        FontLibrary {
            context: FontContext {
                collection,
                source_cache: SourceCache::new_shared(),
            },
            loaded: Vec::new(),
        }
    }

    /// Adds a font file under the family name the user chose. `bytes` is the content of
    /// `font.src`.
    pub fn register(&mut self, font: &FontRegistration, bytes: Vec<u8>) -> Result<(), SceneError> {
        let overrides = FontInfoOverride {
            family_name: Some(&font.family),
            weight: font.weight.map(FontWeight::new),
            style: font.style.map(font_style),
            ..FontInfoOverride::default()
        };
        let added = self
            .context
            .collection
            .register_fonts(Blob::from(bytes), Some(overrides));
        if added.is_empty() {
            return Err(SceneError::InvalidFont {
                family: font.family.clone(),
                src: font.src.clone(),
                source_location: font.source.clone(),
            });
        }
        if !self.loaded.iter().any(|l| same_family(l, &font.family)) {
            self.loaded.push(font.family.clone());
        }
        Ok(())
    }

    /// Checks a `fontFamily` list. Every family in it must exist, even the ones after
    /// the first: falling back silently would make the video look different on a
    /// machine with other fonts.
    pub(crate) fn check(
        &mut self,
        list: &str,
        element: ElementKind,
        source: Option<&SourceLocation>,
    ) -> Result<(), SceneError> {
        let names: Result<Vec<_>, _> = FontFamilyName::parse_css_list(list).collect();
        let names = names
            .ok()
            .filter(|names| !names.is_empty())
            .ok_or_else(|| SceneError::InvalidFontFamily {
                list: list.to_string(),
                element,
                source_location: source.cloned(),
            })?;
        for name in names {
            let (found, family) = match &name {
                FontFamilyName::Named(family) => (
                    self.context.collection.family_id(family).is_some(),
                    family.to_string(),
                ),
                FontFamilyName::Generic(generic) => {
                    let mut families = self.context.collection.generic_families(*generic);
                    (families.next().is_some(), generic.to_string())
                }
            };
            if !found {
                return Err(SceneError::FontNotFound {
                    family,
                    element,
                    available: self.available(),
                    source_location: source.cloned(),
                });
            }
        }
        Ok(())
    }

    /// Every family, the ones a project is most likely to mean first.
    fn available(&mut self) -> Vec<String> {
        let mut names = self.loaded.clone();
        if !names.iter().any(|name| same_family(name, DEFAULT_FAMILY)) {
            names.push(DEFAULT_FAMILY.to_string());
        }
        let mut installed: Vec<String> = self
            .context
            .collection
            .family_names()
            .map(str::to_string)
            .filter(|name| !names.iter().any(|n| same_family(n, name)))
            .collect();
        installed.sort_unstable();
        installed.dedup();
        names.extend(installed);
        names
    }
}

/// Family names match whatever their case, as when they are looked up.
fn same_family(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub(crate) fn font_style(slant: FontSlant) -> FontStyle {
    match slant {
        FontSlant::Normal => FontStyle::Normal,
        FontSlant::Italic => FontStyle::Italic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{test_font, test_font_bytes, test_fonts};

    fn check(list: &str) -> Result<(), String> {
        let mut fonts = test_fonts();
        fonts
            .register(&test_font("Other Font"), test_font_bytes())
            .unwrap();
        fonts
            .check(list, ElementKind::Text, None)
            .map_err(|e| e.to_string())
    }

    #[test]
    fn families_use_the_registered_name() {
        assert_eq!(check("Test"), Ok(()));
        assert_eq!(check("test, 'Other Font'"), Ok(()));
        assert_eq!(check("Other Font"), Ok(()));
        // The name inside the file doesn't count.
        assert_eq!(
            check("Quicksand"),
            Err(
                "<Text>: there is no font family \"Quicksand\"; available: Test, Other Font, Inter"
                    .into()
            )
        );
    }

    #[test]
    fn every_family_in_a_list_must_exist() {
        assert_eq!(
            check("Test, Missing"),
            Err(
                "<Text>: there is no font family \"Missing\"; available: Test, Other Font, Inter"
                    .into()
            )
        );
        assert_eq!(
            check("Test, serif"),
            Err(
                "<Text>: there is no font family \"serif\"; available: Test, Other Font, Inter"
                    .into()
            )
        );
        assert_eq!(
            check("Test,,"),
            Err("<Text>: \"Test,,\" isn't a valid fontFamily; write names like \"Inter\" or \"Inter, sans-serif\"".into())
        );
    }

    #[test]
    fn a_family_is_listed_once_whatever_its_case() {
        let mut fonts = test_fonts();
        fonts
            .register(&test_font("test"), test_font_bytes())
            .unwrap();
        assert_eq!(
            fonts
                .check("Missing", ElementKind::Text, None)
                .map_err(|e| e.to_string()),
            Err("<Text>: there is no font family \"Missing\"; available: Test, Inter".into())
        );
    }

    #[test]
    fn inter_is_always_there_and_stands_in_for_sans_serif() {
        for list in ["Inter", "sans-serif", "Test, sans-serif", "system-ui"] {
            assert_eq!(check(list), Ok(()), "{list}");
        }
    }

    #[test]
    fn files_that_are_not_fonts_are_errors() {
        let error = FontLibrary::without_system_fonts()
            .register(&test_font("Test"), b"wOF2 not a font".to_vec())
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "can't load the font \"Test\": fonts/Quicksand.ttf isn't a TrueType or OpenType font (WOFF and WOFF2 files aren't supported)"
        );
    }
}

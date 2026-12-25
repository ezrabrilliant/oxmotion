use std::sync::Arc;

use oxmotion_core::{ElementKind, FontRegistration, FontSlant, SourceLocation};
use parley::fontique::{
    Blob, Collection, CollectionOptions, FamilyId, FontInfoOverride, FontWidth, GenericFamily,
    SourceCache,
};
use parley::{FontContext, FontFamilyName, FontStyle, FontWeight};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::SceneError;

/// The family of text that doesn't set `fontFamily`. It is part of oxmotion, so such text
/// looks the same on every machine.
pub(crate) const DEFAULT_FAMILY: &str = "Inter";

/// The built-in font Inter: a variable font with weights from 100 to 900 and an optical size
/// axis.
pub static INTER: &[u8] = include_bytes!("../assets/Inter.ttf");

/// The licence of the built-in font Inter, the SIL Open Font License. It has to come with
/// every program that contains the font.
pub const INTER_LICENSE: &str = include_str!("../assets/Inter-OFL.txt");

/// The fonts a project can use: the built-in Inter, files registered with `loadFont()`
/// and, if wanted, the fonts installed on this machine. A project's own font named
/// "Inter" replaces the built-in one, as `@font-face` does in CSS. Clones share the font
/// files' bytes, so each render thread can have its own.
#[derive(Clone)]
pub struct FontLibrary {
    pub(crate) context: FontContext,
    /// Names from `loadFont()`, in call order.
    loaded: Vec<String>,
    /// The built-in faces, until a project registers its own "Inter".
    builtin: Option<Vec<BuiltinFace>>,
}

/// One face of the built-in Inter, as the collection stores it.
#[derive(Clone)]
struct BuiltinFace {
    family: FamilyId,
    width: FontWidth,
    style: FontStyle,
    weight: FontWeight,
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
        let builtin = register_builtin(&mut collection);
        // A server often has no fonts at all. `sans-serif` is Inter there, so that a list
        // such as "Brand, sans-serif" works on it.
        for generic in [GenericFamily::SansSerif, GenericFamily::SystemUi] {
            if collection.generic_families(generic).next().is_none() {
                collection.set_generic_families(generic, builtin.iter().map(|face| face.family));
            }
        }
        FontLibrary {
            context: FontContext {
                collection,
                source_cache: SourceCache::new_shared(),
            },
            loaded: Vec::new(),
            builtin: Some(builtin),
        }
    }

    /// Adds a font file under the family name the user chose. `bytes` is the content of
    /// `font.src`. A first font named "Inter" replaces the built-in faces. If `bytes`
    /// isn't a font, the built-in faces stay.
    pub fn register(&mut self, font: &FontRegistration, bytes: Vec<u8>) -> Result<(), SceneError> {
        let overrides = FontInfoOverride {
            family_name: Some(&font.family),
            weight: font.weight.map(FontWeight::new),
            style: font.style.map(font_style),
            ..FontInfoOverride::default()
        };
        // The built-in faces must go before the new ones are added: removal matches faces
        // by their attributes, and the new font may have the same ones.
        let replaced = if same_family(&font.family, DEFAULT_FAMILY) {
            self.builtin.take()
        } else {
            None
        };
        if let Some(faces) = &replaced {
            remove_faces(&mut self.context.collection, faces);
        }
        let added = self
            .context
            .collection
            .register_fonts(Blob::from(bytes), Some(overrides));
        if added.is_empty() {
            if replaced.is_some() {
                self.builtin = Some(register_builtin(&mut self.context.collection));
            }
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

    pub(crate) fn uses_builtin_inter(&self) -> bool {
        self.builtin.is_some()
    }

    /// Prefer a platform colour font only for emoji presentation in the
    /// built-in Inter. Never replace a project's custom Inter face.
    pub(crate) fn emoji_family(&mut self) -> Option<&'static str> {
        ["Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji"]
            .into_iter()
            .find(|name| self.context.collection.family_id(name).is_some())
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

    /// Whether `font` belongs to a family of the `fontFamily` list.
    pub(crate) fn contains(&mut self, list: &str, font: &parley::FontData) -> bool {
        let FontContext {
            collection,
            source_cache,
        } = &mut self.context;
        FontFamilyName::parse_css_list(list).flatten().any(|name| {
            let ids: Vec<_> = match name {
                FontFamilyName::Named(name) => collection.family_id(&name).into_iter().collect(),
                FontFamilyName::Generic(generic) => collection.generic_families(generic).collect(),
            };
            ids.into_iter()
                .any(|id| family_has_font(collection, source_cache, id, font))
        })
    }

    /// The family name under which the collection finds `font`, so that a `fontFamily`
    /// list can name it. Names this library knows come first, then the names in the file.
    /// Name ID 1 isn't tried first: Windows' "Segoe UI Semibold" is found as "Segoe UI".
    pub(crate) fn family_name_of(&mut self, font: &parley::FontData) -> String {
        let file_names = file_family_names(font);
        let known = self
            .loaded
            .iter()
            .cloned()
            .chain([DEFAULT_FAMILY.to_string()]);
        let FontContext {
            collection,
            source_cache,
        } = &mut self.context;
        for name in known.chain(file_names.iter().cloned()) {
            let Some(id) = collection.family_id(&name) else {
                continue;
            };
            if family_has_font(collection, source_cache, id, font)
                && let Some(found) = collection.family_name(id)
            {
                return found.to_string();
            }
        }
        file_names
            .into_iter()
            .next()
            .unwrap_or_else(|| "unknown font".to_string())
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
            .filter(|name| !name.starts_with('.'))
            .map(str::to_string)
            .filter(|name| !names.iter().any(|n| same_family(n, name)))
            .collect();
        installed.sort_unstable();
        installed.dedup();
        names.extend(installed);
        names
    }
}

/// Adds the built-in Inter and returns its faces.
fn register_builtin(collection: &mut Collection) -> Vec<BuiltinFace> {
    let inter = FontInfoOverride {
        family_name: Some(DEFAULT_FAMILY),
        ..FontInfoOverride::default()
    };
    collection
        .register_fonts(Blob::new(Arc::new(INTER)), Some(inter))
        .into_iter()
        .flat_map(|(family, fonts)| {
            fonts.into_iter().map(move |font| BuiltinFace {
                family,
                width: font.width(),
                style: font.style(),
                weight: font.weight(),
            })
        })
        .collect()
}

/// Whether family `id` has `font`: the same file (blob id) and face index.
fn family_has_font(
    collection: &mut Collection,
    source_cache: &mut SourceCache,
    id: FamilyId,
    font: &parley::FontData,
) -> bool {
    collection.family(id).is_some_and(|family| {
        family.fonts().iter().any(|info| {
            info.index() == font.index
                && info
                    .load(Some(source_cache))
                    .is_some_and(|bytes| bytes.id() == font.data.id())
        })
    })
}

/// The family names a font file gives itself, in the order they are tried: typographic
/// (ID 16), WWS (ID 21), then the legacy family (ID 1), each in every language.
fn file_family_names(font: &parley::FontData) -> Vec<String> {
    let Ok(file) = FontRef::from_index(font.data.data(), font.index) else {
        return Vec::new();
    };
    [
        StringId::TYPOGRAPHIC_FAMILY_NAME,
        StringId::WWS_FAMILY_NAME,
        StringId::FAMILY_NAME,
    ]
    .into_iter()
    .flat_map(|id| file.localized_strings(id))
    .map(|name| name.to_string())
    .collect()
}

fn remove_faces(collection: &mut Collection, faces: &[BuiltinFace]) {
    for face in faces {
        collection.unregister_font(face.family, face.width, face.style, face.weight);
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
    fn a_project_font_named_inter_still_leaves_sans_serif_working() {
        let mut fonts = FontLibrary::without_system_fonts();
        let inter = FontRegistration {
            weight: Some(700.0),
            ..test_font("inter")
        };
        fonts.register(&inter, test_font_bytes()).unwrap();
        for list in ["inter", "sans-serif", "system-ui"] {
            assert_eq!(fonts.check(list, ElementKind::Text, None), Ok(()), "{list}");
        }
    }

    #[test]
    fn a_failed_font_named_inter_keeps_the_built_in_one() {
        let mut fonts = FontLibrary::without_system_fonts();
        assert!(
            fonts
                .register(&test_font("Inter"), b"not a font".to_vec())
                .is_err()
        );
        for list in ["Inter", "sans-serif"] {
            assert_eq!(fonts.check(list, ElementKind::Text, None), Ok(()), "{list}");
        }
    }

    /// The face of `family`'s first font, as text layout gets it.
    fn font_of(fonts: &mut FontLibrary, family: &str) -> parley::FontData {
        let FontContext {
            collection,
            source_cache,
        } = &mut fonts.context;
        let id = collection.family_id(family).unwrap();
        let family = collection.family(id).unwrap();
        let info = &family.fonts()[0];
        parley::FontData::new(info.load(Some(source_cache)).unwrap(), info.index())
    }

    #[test]
    fn a_font_is_named_by_the_name_the_project_registered_it_under() {
        let mut fonts = FontLibrary::without_system_fonts();
        fonts
            .register(&test_font("Brand"), test_font_bytes())
            .unwrap();
        let font = font_of(&mut fonts, "Brand");
        assert_eq!(fonts.family_name_of(&font), "Brand");
    }

    #[test]
    fn a_font_without_a_registered_name_is_named_by_its_file() {
        // The file says "Quicksand Light" (name ID 1) and "Quicksand" (ID 16). Only the
        // second is a name that fontFamily finds.
        let mut fonts = FontLibrary::without_system_fonts();
        let _ = fonts
            .context
            .collection
            .register_fonts(Blob::from(test_font_bytes()), None);
        let font = font_of(&mut fonts, "Quicksand");
        assert_eq!(fonts.family_name_of(&font), "Quicksand");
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

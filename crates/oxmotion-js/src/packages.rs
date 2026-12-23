use std::path::{Path, PathBuf};

use oxc_resolver::{ResolveError, ResolveOptions, Resolver};

/// The versions of a package that are asked for, next to `default`. Many packages offer
/// bundlers a `module` that is an ES module throughout, while their `import` is one that
/// loads CommonJS. `browser` and `node` aren't here, because oxmotion is neither.
const CONDITIONS: [&str; 2] = ["module", "import"];

/// What packages offer that oxmotion can't use, and how to say so.
const OTHERS: [(&[&str], &str); 3] = [
    (&["require", "node"], ONLY_COMMONJS),
    (&["browser"], "only works in a browser"),
    (&["types"], "only has types; write `import type`"),
];

/// Tried in this order for imports without one, as bundlers do.
const EXTENSIONS: [&str; 6] = [".mjs", ".js", ".ts", ".jsx", ".tsx", ".json"];

pub(crate) const NODE_BUILTIN: &str = "Node.js built-in modules aren't available in oxmotion";

/// Finds npm packages in the `node_modules` of the project and of the folders above it, and
/// the files that they import.
///
/// Files get ids like those of the project's own ones: the path from the project's folder,
/// with `/`. A package in a folder above it has `../` in front, and one on another drive its
/// whole path. No other id looks like these two, and other files of the project can't import
/// them.
pub(crate) struct Packages {
    /// The project's folder without links, because the files of packages are found that way.
    root: PathBuf,
    resolver: Resolver,
}

impl Packages {
    pub(crate) fn new(root: &Path) -> Self {
        let strings = |items: &[&str]| items.iter().map(ToString::to_string).collect();
        Packages {
            root: real_path(root),
            resolver: Resolver::new(ResolveOptions {
                condition_names: strings(&CONDITIONS),
                main_fields: strings(&["module", "main"]),
                extensions: strings(&EXTENSIONS),
                // TypeScript in linked packages, as in the project itself.
                extension_alias: vec![(".js".to_string(), strings(&[".js", ".ts", ".tsx"]))],
                builtin_modules: true,
                node_path: false,
                ..ResolveOptions::default()
            }),
        }
    }

    /// The id of the file that `specifier` means in the module `importer`.
    pub(crate) fn resolve(&self, importer: &str, specifier: &str) -> Result<String, String> {
        let mut folder = self.path(importer);
        folder.pop();
        let found = self
            .resolver
            .resolve(&folder, specifier)
            .map_err(|error| self.explain(&folder, specifier, error))?;
        if let Some(extra) = found.query().or(found.fragment()) {
            return Err(format!("\"{extra}\" isn't supported in an import"));
        }
        self.id(found.path())
            .ok_or_else(|| format!("{} isn't valid Unicode", found.path().display()))
    }

    /// The file with an id of this kind.
    pub(crate) fn path(&self, id: &str) -> PathBuf {
        let (mut folder, mut rest) = (self.root.as_path(), id);
        while let Some(above) = rest.strip_prefix("../") {
            folder = folder.parent().unwrap_or(folder);
            rest = above;
        }
        folder.join(rest)
    }

    fn id(&self, path: &Path) -> Option<String> {
        let inside = self
            .root
            .ancestors()
            .enumerate()
            .find_map(|(steps, folder)| Some((steps, path.strip_prefix(folder).ok()?)));
        let Some((steps, rest)) = inside else {
            return Some(path.to_str()?.replace('\\', "/"));
        };
        let names: Option<Vec<&str>> = rest.iter().map(|name| name.to_str()).collect();
        Some("../".repeat(steps) + &names?.join("/"))
    }

    fn explain(&self, folder: &Path, specifier: &str, error: ResolveError) -> String {
        let name = package_name(specifier);
        let is_package = !specifier.starts_with(['.', '#']);
        match error {
            ResolveError::Builtin { .. } => NODE_BUILTIN.to_string(),
            ResolveError::NotFound(_) if !is_package => "file not found".to_string(),
            ResolveError::ExtensionAlias(..) if !is_package => "file not found".to_string(),
            ResolveError::NotFound(_) | ResolveError::ExtensionAlias(..) => {
                let is_installed = folder
                    .ancestors()
                    .any(|folder| folder.join("node_modules").join(name).is_dir());
                let uses_pnp = || folder.ancestors().any(|f| f.join(".pnp.cjs").is_file());
                if !is_installed && uses_pnp() {
                    "Yarn's Plug'n'Play isn't supported; write `nodeLinker: node-modules` into .yarnrc.yml, and run `yarn install`".to_string()
                } else if !is_installed {
                    format!(
                        "the package {name} isn't installed; run `npm install {name}` in the project's folder"
                    )
                } else if name == specifier {
                    format!("the package {name} has no JavaScript for this import")
                } else {
                    format!("the package {name} has no such file")
                }
            }
            ResolveError::PackagePathNotExported { subpath, .. } => {
                let offers = |conditions: &[&str]| {
                    let options = self.resolver.options().clone();
                    let options = options.with_condition_names(conditions);
                    let resolver = self.resolver.clone_with_options(options);
                    resolver.resolve(folder, specifier).is_ok()
                };
                let other = OTHERS.iter().find(|(conditions, _)| offers(conditions));
                match other {
                    Some((_, what)) => format!("the package {name} {what}"),
                    None if subpath == "." => {
                        format!("the package {name} only has parts, such as \"{name}/…\"")
                    }
                    None => format!("the package {name} doesn't export \"{subpath}\""),
                }
            }
            other => other.to_string(),
        }
    }
}

pub(crate) const ONLY_COMMONJS: &str = "is a CommonJS module, and oxmotion only loads ES modules";

/// Whether a module id names a file of a package, and not one of the project's own.
pub(crate) fn is_package_file(id: &str) -> bool {
    id.starts_with("../")
        || id.starts_with('/')
        || id.get(1..2) == Some(":")
        || id.split('/').any(|folder| folder == "node_modules")
}

/// `d3-scale` of `d3-scale/src/linear.js`, and `@visx/shape` of `@visx/shape/lib/index.js`.
pub(crate) fn package_name(specifier: &str) -> &str {
    let names = if specifier.starts_with('@') { 2 } else { 1 };
    match specifier.match_indices('/').nth(names - 1) {
        Some((end, _)) => &specifier[..end],
        None => specifier,
    }
}

/// The name of the package that a file belongs to, if it is in a `node_modules`.
pub(crate) fn package_of(id: &str) -> Option<&str> {
    let (_, inside) = id.rsplit_once("node_modules/")?;
    Some(package_name(inside))
}

/// The folder of that package, or an empty text.
pub(crate) fn package_folder(id: &str) -> &str {
    let name = package_of(id).unwrap_or_default();
    let before = id.rfind("node_modules/").unwrap_or_default();
    match name {
        "" => "",
        _ => &id[..before + "node_modules/".len() + name.len()],
    }
}

/// The path without links. Windows gives it as `\\?\C:\project`, which is left out, because
/// the resolver does the same.
fn real_path(path: &Path) -> PathBuf {
    let real = path
        .canonicalize()
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    match real.to_str() {
        Some(text) if cfg!(windows) => match text.strip_prefix(r"\\?\UNC\") {
            Some(share) => PathBuf::from(format!(r"\\{share}")),
            None => PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text)),
        },
        _ => real,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_lead_back_to_their_files() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("videos/one");
        std::fs::create_dir_all(&root).unwrap();
        let packages = Packages::new(&root);
        let real = real_path(folder.path());
        for (file, id) in [
            ("videos/one/node_modules/a/b.js", "node_modules/a/b.js"),
            ("videos/node_modules/@a/b/c.js", "../node_modules/@a/b/c.js"),
            ("ui/src/index.ts", "../../ui/src/index.ts"),
        ] {
            let path = real.join(file);
            assert_eq!(packages.id(&path).as_deref(), Some(id));
            assert_eq!(packages.path(id), path);
            assert!(is_package_file(id), "{id}");
        }
        assert!(!is_package_file("src/index.tsx"));
        assert!(!is_package_file("src/node_modules.ts"));
    }

    #[test]
    #[cfg(windows)]
    fn packages_can_be_on_another_drive() {
        let mut packages = Packages::new(Path::new("."));
        packages.root = PathBuf::from(r"C:\videos\one");
        for (file, id) in [
            (r"D:\node_modules\a\b.js", "D:/node_modules/a/b.js"),
            (r"\\server\share\a.js", "//server/share/a.js"),
        ] {
            let path = Path::new(file);
            assert_eq!(packages.id(path).as_deref(), Some(id));
            assert_eq!(packages.path(id), path);
            assert!(is_package_file(id), "{id}");
        }
    }

    #[test]
    fn names_of_packages() {
        assert_eq!(package_name("d3-scale"), "d3-scale");
        assert_eq!(package_name("d3-scale/src/linear.js"), "d3-scale");
        assert_eq!(package_name("@visx/shape/lib/a.js"), "@visx/shape");
        assert_eq!(package_name("@visx/shape"), "@visx/shape");
        let nested = "node_modules/.pnpm/a@1.0.0/node_modules/@b/c/index.js";
        assert_eq!(package_of(nested), Some("@b/c"));
        assert_eq!(package_of("../ui/src/index.ts"), None);
        assert_eq!(
            package_folder(nested),
            "node_modules/.pnpm/a@1.0.0/node_modules/@b/c"
        );
        assert_eq!(package_folder("../ui/src/index.ts"), "");
    }
}

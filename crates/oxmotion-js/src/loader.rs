use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::rc::Rc;

use oxc_sourcemap::SourceMap;
use oxmotion_core::SourceLocation;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Exception, Module};

use crate::packages::{ONLY_COMMONJS, Packages, is_package_file, package_folder, package_of};
use crate::resolve::{project_path, resolve};
use crate::transform::{
    NO_SCRIPT, code_frame, exports, import_location, named_imports, source_type, top_level_awaits,
    transform,
};
use crate::{JsError, StackFrame, builtins};

/// State shared by the QuickJS resolver and loader of one engine.
pub(crate) struct ModuleRegistry {
    pub(crate) root: PathBuf,
    packages: Packages,
    /// The import that QuickJS works on, for errors in loading its module.
    current: Option<Import>,
    /// The first import of each module, by the module's id. Its importer was imported before it,
    /// so these always lead back to the entry file.
    first_imports: HashMap<String, Import>,
    /// Source maps of every compiled module, by module id, for mapping stack traces.
    pub(crate) maps: HashMap<String, SourceMap<'static>>,
    /// A failed import throws a JS `Error`; the detailed `JsError` (with file, line and
    /// reason) waits here for the engine, under the id stored in the thrown error's
    /// `IMPORT_ERROR_KEY` property. JS code may catch that error
    /// (`try { await import(...) } catch {}`), so the engine uses an entry only when
    /// the exception it sees is that very error.
    pending_errors: HashMap<u32, JsError>,
    next_error_id: u32,
}

/// QuickJS shows this many bytes of a name in its messages, or a few less if a character is
/// longer.
const MAX_NAME: usize = 60;

#[derive(Clone)]
struct Import {
    specifier: String,
    importer: String,
    module_id: String,
}

/// What is wrong with an export that an import asks for.
#[derive(Clone, Copy, PartialEq)]
enum ExportProblem {
    Missing,
    Circular,
    Ambiguous,
}

impl ExportProblem {
    /// Reads the problem, the name of the export and that of the module from QuickJS's message.
    fn parse(message: &str) -> Option<(Self, &str, &str)> {
        let forms = [
            (Self::Missing, "Could not find export '", "'"),
            (
                Self::Circular,
                "circular reference when looking for export '",
                "'",
            ),
            (Self::Ambiguous, "export '", "' is ambiguous"),
        ];
        forms.into_iter().find_map(|(problem, before, after)| {
            let names = message.strip_prefix(before)?.strip_suffix(after)?;
            let (name, module) = names.split_once("' in module '")?;
            Some((problem, name, module))
        })
    }

    fn message(self, module: &str, name: &str, is_typescript: bool) -> String {
        if self == Self::Missing
            && module == "oxmotion"
            && let Some(hint) = instead_of(name)
        {
            return format!("\"{module}\" has no export \"{name}\"; {hint}");
        }
        match (self, name) {
            (Self::Missing, "default") => format!("\"{module}\" has no default export"),
            (Self::Missing, _) if is_typescript => format!(
                "\"{module}\" has no export \"{name}\"; if it is a type, write `type` in front of it"
            ),
            (Self::Missing, _) => format!("\"{module}\" has no export \"{name}\""),
            (Self::Circular, _) => {
                format!("the export \"{name}\" of \"{module}\" only leads back to itself")
            }
            (Self::Ambiguous, _) => {
                format!("\"{module}\" has more than one export \"{name}\", from different files")
            }
        }
    }
}

/// What to use for something that people know from React or Remotion.
fn instead_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "useState" | "useReducer" | "useRef" | "useEffect" | "useLayoutEffect" => {
            "each frame is drawn on its own, without state or effects, so use useCurrentFrame() and calculate from it"
        }
        "useMemo" | "useCallback" | "memo" => {
            "a component runs once for each frame, so calculate the value directly, or outside of the component if it never changes"
        }
        "AbsoluteFill" => "here, it is called Fill",
        "OffthreadVideo" | "Html5Video" => "here, it is called Video",
        "Html5Audio" => "here, it is called Audio",
        "registerRoot" => {
            "the entry file exports its <Composition> elements instead: `export default <Composition … />`"
        }
        "Still" => "use a <Composition>, and `oxmotion still` makes an image of it",
        "delayRender" | "continueRender" => {
            "nothing loads while a frame is drawn: import JSON files, and use staticFile() for others"
        }
        _ => return None,
    })
}

/// The property that ties a thrown import error to its entry in `pending_errors`.
pub(crate) const IMPORT_ERROR_KEY: &str = "__oxmotionImportError";

pub(crate) type SharedRegistry = Rc<RefCell<ModuleRegistry>>;

impl ModuleRegistry {
    pub(crate) fn new(root: PathBuf) -> SharedRegistry {
        Rc::new(RefCell::new(ModuleRegistry {
            packages: Packages::new(&root),
            current: None,
            first_imports: HashMap::new(),
            root,
            maps: HashMap::new(),
            pending_errors: HashMap::new(),
            next_error_id: 0,
        }))
    }

    fn keep(&mut self, error: JsError) -> u32 {
        let id = self.next_error_id;
        self.next_error_id = id.wrapping_add(1);
        self.pending_errors.insert(id, error);
        id
    }

    /// Forgets the errors of earlier imports. Called whenever the engine starts running JS.
    pub(crate) fn clear_pending_errors(&mut self) {
        self.pending_errors.clear();
    }

    /// The detailed error behind a JS error that a failed import threw.
    pub(crate) fn take_pending_error(&mut self, id: u32) -> Option<JsError> {
        self.pending_errors.remove(&id)
    }

    fn resolve(&mut self, importer: &str, specifier: &str) -> Result<String, JsError> {
        let module_id = resolve(&self.root, &self.packages, importer, specifier)?;
        let import = Import {
            specifier: specifier.to_string(),
            importer: importer.to_string(),
            module_id: module_id.clone(),
        };
        let first = self.first_imports.entry(module_id.clone());
        first.or_insert_with(|| import.clone());
        self.current = Some(import);
        Ok(module_id)
    }

    /// The imports that led from the project's own files to this one in a package, from the
    /// last to the first. Those from one file of a package to another one of it aren't listed.
    pub(crate) fn way_to(&self, module_id: &str) -> Vec<StackFrame> {
        let mut way = Vec::new();
        let mut id = module_id;
        while is_package_file(id)
            && let Some(import) = self.first_imports.get(id)
        {
            let importer = import.importer.as_str();
            let is_inside =
                is_package_file(importer) && package_folder(importer) == package_folder(id);
            if !is_inside && let Ok(source) = self.read(importer) {
                way.push(StackFrame {
                    function: "import".to_string(),
                    location: import_location(importer, &source, &import.specifier),
                });
            }
            id = importer;
        }
        way
    }

    /// Adds to the error of a package's file how the project came to it.
    fn with_way(&self, mut error: JsError) -> JsError {
        match &mut error {
            JsError::Syntax {
                location,
                imported_by,
                ..
            } => *imported_by = self.way_to(&location.file),
            JsError::Import {
                specifier,
                importer,
                reason,
                imported_by,
            } => {
                *imported_by = self.way_to(importer);
                if reason.contains(ONLY_COMMONJS)
                    && let Some(package) = self.imported_package(specifier, importer)
                {
                    let name = package.trim_end_matches(".js").rsplit('/').next();
                    let name = name.unwrap_or(package);
                    reason.push_str(&format!(
                        ". To convert it, run `npx esbuild {package} --bundle --format=esm --outfile=src/{name}.js`, and import that file"
                    ));
                }
            }
            _ => {}
        }
        error
    }

    /// The import in the project's own code that led to this one, if it is one of a package.
    fn imported_package<'a>(&'a self, specifier: &'a str, importer: &'a str) -> Option<&'a str> {
        let (mut specifier, mut importer) = (specifier, importer);
        while is_package_file(importer) {
            let import = self.first_imports.get(importer)?;
            (specifier, importer) = (&import.specifier, &import.importer);
        }
        (!specifier.starts_with(['.', '#'])).then_some(specifier)
    }

    /// The places where loading the project waits for a promise.
    pub(crate) fn top_level_awaits(&self) -> Vec<StackFrame> {
        let mut modules: Vec<&String> = self.maps.keys().collect();
        modules.sort();
        let awaits = modules.into_iter().flat_map(|id| {
            let source = self.read(id).unwrap_or_default();
            top_level_awaits(id, &source)
        });
        let frames = awaits.map(|location| StackFrame {
            function: "await".to_string(),
            location,
        });
        frames.collect()
    }

    /// The error of a module that can't be loaded, with the place that imports it.
    fn not_loadable(&self, module_id: &str, reason: String) -> JsError {
        let import = self.current.as_ref();
        let import = import.filter(|import| {
            // Rust imports the entry file.
            import.module_id == module_id && !import.importer.is_empty()
        });
        let (specifier, importer) = match import {
            Some(import) => (import.specifier.as_str(), import.importer.as_str()),
            None => (module_id, module_id),
        };
        JsError::Import {
            specifier: specifier.to_string(),
            importer: importer.to_string(),
            reason,
            imported_by: Vec::new(),
        }
    }

    /// The text of a module's file.
    fn read(&self, module_id: &str) -> Result<String, JsError> {
        let path = if is_package_file(module_id) {
            self.packages.path(module_id)
        } else {
            // Ids from the resolver are already checked; ids from Rust (the entry file,
            // evaluate_module) and from code QuickJS evaluates are checked here.
            project_path(&self.root, module_id).map_err(|reason| JsError::Io {
                path: self.root.join(module_id),
                message: reason,
            })?
        };
        std::fs::read_to_string(&path).map_err(|error| match error.kind() {
            ErrorKind::InvalidData => {
                self.not_loadable(module_id, format!("{module_id} isn't text in UTF-8"))
            }
            _ => JsError::Io {
                path,
                message: error.to_string(),
            },
        })
    }

    /// The error behind what QuickJS says about an export that an import asks for. It doesn't
    /// say who imports it.
    pub(crate) fn export_error(&self, message: &str) -> Option<JsError> {
        let (problem, name, module) = ExportProblem::parse(message)?;
        // Long names are cut.
        let is_it = |id: &str, shown: &str| {
            id == shown || (shown.len() >= MAX_NAME && id.starts_with(shown))
        };
        let mut importers: Vec<&String> = self.maps.keys().collect();
        // The project's own files come first, in case that more than one fits.
        importers.sort_by_key(|id| (is_package_file(id), *id));
        importers.into_iter().find_map(|importer| {
            if builtins::is_builtin(importer) {
                return None;
            }
            let source = self.read(importer).ok()?;
            let import = named_imports(importer, &source)
                .into_iter()
                .find(|import| {
                    let id = resolve(&self.root, &self.packages, importer, &import.specifier);
                    is_it(&import.name, name)
                        && id.is_ok_and(|id| {
                            is_it(&id, module)
                                && (problem != ExportProblem::Missing
                                    || !self.exports(&id, &import.name, &mut HashSet::new()))
                        })
                })?;
            let is_typescript = source_type(importer).is_some_and(|t| t.is_typescript());
            let location = import.location;
            Some(self.with_way(JsError::Syntax {
                code_frame: code_frame(&source, location.line, location.column),
                message: problem.message(&import.specifier, &import.name, is_typescript),
                location,
                imported_by: Vec::new(),
            }))
        })
    }

    /// Whether a module exports `name`, also if it comes from another one.
    fn exports(&self, module_id: &str, name: &str, seen: &mut HashSet<String>) -> bool {
        if module_id.ends_with(".json") {
            return name == "default";
        }
        if !seen.insert(module_id.to_string()) {
            return false;
        }
        let exports = match builtins::source(module_id) {
            Some(source) => exports(&builtins::file_name(module_id), source),
            None => exports(module_id, &self.read(module_id).unwrap_or_default()),
        };
        exports.names.iter().any(|export| export == name)
            || name != "default"
                && exports.all_of.iter().any(|specifier| {
                    let id = resolve(&self.root, &self.packages, module_id, specifier);
                    id.is_ok_and(|id| self.exports(&id, name, seen))
                })
    }

    /// Reads and compiles a module to plain JS.
    fn compile(&mut self, module_id: &str) -> Result<String, JsError> {
        if let Some(source) = builtins::source(module_id) {
            let compiled = transform(&builtins::file_name(module_id), source)?;
            self.maps.insert(module_id.to_string(), compiled.map);
            return Ok(compiled.code);
        }
        let text = self.read(module_id)?;
        if module_id.ends_with(".json") {
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            if let Err(e) = serde_json::from_str::<JsonCheck>(text) {
                let (line, column) = (e.line() as u32, e.column() as u32);
                return Err(JsError::Syntax {
                    code_frame: code_frame(text, line, column),
                    message: format!("invalid JSON: {e}"),
                    location: SourceLocation {
                        file: module_id.to_string(),
                        line,
                        column,
                    },
                    imported_by: Vec::new(),
                });
            }
            let mut code = Vec::with_capacity(text.len() + 32);
            code.extend_from_slice(b"export default JSON.parse(");
            serde_json::to_writer(&mut code, text).expect("a string always serializes to a vector");
            code.extend_from_slice(b");");
            return Ok(String::from_utf8(code).expect("JSON strings are UTF-8"));
        }
        if source_type(module_id).is_none() {
            return Err(self.not_loadable(module_id, NO_SCRIPT.to_string()));
        }
        let compiled = transform(module_id, &text)?;
        if compiled.is_commonjs {
            let reason = match package_of(module_id) {
                Some(package) => format!("the package {package} {ONLY_COMMONJS} ({module_id})"),
                None => format!("{module_id} {ONLY_COMMONJS}"),
            };
            return Err(self.not_loadable(module_id, reason));
        }
        self.maps.insert(module_id.to_string(), compiled.map);
        Ok(compiled.code)
    }
}

pub(crate) struct OxResolver(pub(crate) SharedRegistry);

impl Resolver for OxResolver {
    fn resolve<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        let resolved = self.0.borrow_mut().resolve(base, name);
        resolved.map_err(|error| throw(ctx, &self.0, error))
    }
}

/// Throws `error` into JS as an `Error` with the full message, tagged so the engine
/// can find the `JsError` again if the exception reaches it.
///
/// rquickjs's own `Error::new_resolving_message` / `new_loading_message` aren't used:
/// QuickJS cuts the messages they throw at 255 bytes, and the module name in such a
/// message can't tell two failures of the same import apart.
fn throw(ctx: &Ctx<'_>, registry: &SharedRegistry, error: JsError) -> rquickjs::Error {
    let error = registry.borrow().with_way(error);
    let exception = match Exception::from_message(ctx.clone(), &error.to_string()) {
        Ok(exception) => exception,
        Err(e) => return e,
    };
    let id = registry.borrow_mut().keep(error);
    match exception.set(IMPORT_ERROR_KEY, id) {
        Ok(()) => exception.throw(),
        Err(e) => e,
    }
}

// Validate syntax, strings, numbers and nesting with the regular JSON parser.
// QuickJS builds the actual tree, so do not allocate another one here. IgnoredAny
// would skip some checks, such as whether a surrogate has its other half.
struct JsonCheck;

impl<'de> serde::Deserialize<'de> for JsonCheck {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonCheck)
    }
}

impl<'de> serde::de::Visitor<'de> for JsonCheck {
    type Value = Self;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        while map.next_entry::<Self, Self>()?.is_some() {}
        Ok(self)
    }
}

pub(crate) struct OxLoader(pub(crate) SharedRegistry);

impl Loader for OxLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let compiled = self.0.borrow_mut().compile(name);
        match compiled {
            Ok(code) => Module::declare(ctx.clone(), name, code),
            Err(error) => Err(throw(ctx, &self.0, error)),
        }
    }
}

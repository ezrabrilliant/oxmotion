use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use oxc_sourcemap::SourceMap;
use oxmotion_core::SourceLocation;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Exception, Module};

use crate::resolve::{project_path, resolve};
use crate::transform::{code_frame, transform};
use crate::{JsError, builtins};

/// State shared by the QuickJS resolver and loader of one engine.
pub(crate) struct ModuleRegistry {
    pub(crate) root: PathBuf,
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

/// The property that ties a thrown import error to its entry in `pending_errors`.
pub(crate) const IMPORT_ERROR_KEY: &str = "__oxmotionImportError";

pub(crate) type SharedRegistry = Rc<RefCell<ModuleRegistry>>;

impl ModuleRegistry {
    pub(crate) fn new(root: PathBuf) -> SharedRegistry {
        Rc::new(RefCell::new(ModuleRegistry {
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

    /// Reads and compiles a module to plain JS.
    fn compile(&mut self, module_id: &str) -> Result<String, JsError> {
        if let Some(source) = builtins::source(module_id) {
            let compiled = transform(&builtins::file_name(module_id), source)?;
            self.maps.insert(module_id.to_string(), compiled.map);
            return Ok(compiled.code);
        }
        // Ids from the resolver are already checked; ids from Rust (the entry file,
        // evaluate_module) and from code QuickJS evaluates are checked here.
        let path = project_path(&self.root, module_id).map_err(|reason| JsError::Io {
            path: self.root.join(module_id),
            message: reason,
        })?;
        let text = std::fs::read_to_string(&path).map_err(|e| JsError::Io {
            path: path.clone(),
            message: e.to_string(),
        })?;
        if module_id.ends_with(".json") {
            if let Err(e) = serde_json::from_str::<serde_json::Value>(&text) {
                let (line, column) = (e.line() as u32, e.column() as u32);
                return Err(JsError::Syntax {
                    code_frame: code_frame(&text, line, column),
                    message: format!("invalid JSON: {e}"),
                    location: SourceLocation {
                        file: module_id.to_string(),
                        line,
                        column,
                    },
                });
            }
            return Ok(format!("export default {text};"));
        }
        let compiled = transform(module_id, &text)?;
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
        let resolved = resolve(&self.0.borrow().root, base, name);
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

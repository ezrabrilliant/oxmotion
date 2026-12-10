use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use oxc_sourcemap::SourceMap;
use oxmotion_core::SourceLocation;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Module};

use crate::resolve::{project_path, resolve};
use crate::transform::{code_frame, transform};
use crate::{JsError, builtins};

/// State shared by the QuickJS resolver and loader of one engine.
pub(crate) struct ModuleRegistry {
    root: PathBuf,
    /// Source maps of every compiled module, by module id, for mapping stack traces.
    pub(crate) maps: HashMap<String, SourceMap<'static>>,
    /// QuickJS only lets a loader return a generic error, so the detailed error
    /// (with file, line and reason) waits here for the engine to pick it up.
    pub(crate) pending_error: Option<JsError>,
}

pub(crate) type SharedRegistry = Rc<RefCell<ModuleRegistry>>;

impl ModuleRegistry {
    pub(crate) fn new(root: PathBuf) -> SharedRegistry {
        Rc::new(RefCell::new(ModuleRegistry {
            root,
            maps: HashMap::new(),
            pending_error: None,
        }))
    }

    fn fail(&mut self, error: JsError) {
        if self.pending_error.is_none() {
            self.pending_error = Some(error);
        }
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
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        let mut registry = self.0.borrow_mut();
        match resolve(&registry.root, base, name) {
            Ok(id) => Ok(id),
            Err(error) => {
                registry.fail(error);
                Err(rquickjs::Error::new_resolving(base, name))
            }
        }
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
            Err(error) => {
                self.0.borrow_mut().fail(error);
                Err(rquickjs::Error::new_loading(name))
            }
        }
    }
}

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxmotion_core::{CompositionInfo, FrameOutput};
use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Persistent, Runtime, Value,
};

use crate::JsError;
use crate::loader::{IMPORT_ERROR_KEY, ModuleRegistry, OxLoader, OxResolver, SharedRegistry};
use crate::stack::map_stack;

/// Runs a project's JS and returns one element tree per frame.
///
/// QuickJS is the only implementation today; the trait keeps the door open for V8.
pub trait JsEngine {
    /// The compositions registered in the entry file.
    fn compositions(&self) -> &[CompositionInfo];

    /// Runs the composition's component for `frame` and returns its element tree.
    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError>;
}

#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// Merged over each composition's `defaultProps` (the CLI's `--props`).
    pub input_props: Option<serde_json::Value>,
    /// How long the JS of one frame (or of loading the project) may run.
    pub time_budget: Duration,
    /// The most memory one engine's JS heap may use.
    pub memory_limit_bytes: usize,
}

impl Default for LoadOptions {
    fn default() -> Self {
        LoadOptions {
            input_props: None,
            time_budget: Duration::from_secs(10),
            memory_limit_bytes: 512 * 1024 * 1024,
        }
    }
}

/// A QuickJS runtime with a loaded project. It is not `Send`: create one inside
/// each thread that renders frames.
pub struct QuickJsEngine {
    context: Context,
    registry: SharedRegistry,
    budget: Budget,
    render: Persistent<Function<'static>>,
    compositions: Vec<CompositionInfo>,
    options: LoadOptions,
    // Declared last so the runtime outlives the context and function above.
    _runtime: Runtime,
}

/// Stops JS that runs past its deadline, through QuickJS's interrupt handler.
#[derive(Clone, Default)]
struct Budget {
    deadline: Rc<Cell<Option<Instant>>>,
    expired: Rc<Cell<bool>>,
}

impl Budget {
    fn handler(&self) -> Box<dyn FnMut() -> bool> {
        let budget = self.clone();
        Box::new(move || {
            let expired = budget.deadline.get().is_some_and(|d| Instant::now() > d);
            if expired {
                budget.expired.set(true);
            }
            expired
        })
    }

    fn arm(&self, limit: Duration) {
        self.expired.set(false);
        self.deadline.set(Some(Instant::now() + limit));
    }

    fn disarm(&self) {
        self.deadline.set(None);
    }
}

impl QuickJsEngine {
    /// Loads the project at `root`, starting from `entry` (a project-relative path such
    /// as `src/index.tsx`), and reads its compositions.
    pub fn load(root: &Path, entry: &str, options: LoadOptions) -> Result<Self, JsError> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(options.memory_limit_bytes);
        let registry = ModuleRegistry::new(root.to_path_buf());
        runtime.set_loader(OxResolver(registry.clone()), OxLoader(registry.clone()));
        let budget = Budget::default();
        runtime.set_interrupt_handler(Some(budget.handler()));
        let context = Context::full(&runtime)?;

        budget.arm(options.time_budget);
        let loaded = context.with(|ctx| -> Result<_, JsError> {
            let fail = |caught| convert(&registry, &budget, &options, caught, None);
            // Seeds Math.random before any project module runs. The entry's own imports
            // may run modules that never import "oxmotion".
            import(&ctx, "oxmotion/internal/random.ts").map_err(fail)?;
            let entry_module = import(&ctx, entry).map_err(fail)?;
            let root_value: Value = entry_module.get("default")?;
            if root_value.is_undefined() {
                return Err(JsError::Runtime {
                    message: format!("{entry} must `export default` its <Composition> elements"),
                    frame: None,
                    component_path: Vec::new(),
                    stack: Vec::new(),
                });
            }
            let registry_module = import(&ctx, "oxmotion/internal/registry.ts").map_err(fail)?;
            let register: Function = registry_module.get("registerCompositions")?;
            let props_json = options.input_props.as_ref().map(|props| props.to_string());
            let json: String = register
                .call((root_value, props_json))
                .catch(&ctx)
                .map_err(fail)?;
            let compositions: Vec<CompositionInfo> = serde_json::from_str(&json)
                .map_err(|e| JsError::Internal(format!("invalid composition list: {e}")))?;
            let expand_module = import(&ctx, "oxmotion/internal/expand.ts").map_err(fail)?;
            let render: Function = expand_module.get("renderFrame")?;
            Ok((compositions, Persistent::save(&ctx, render)))
        });
        budget.disarm();
        let (compositions, render) = loaded?;
        Ok(QuickJsEngine {
            context,
            registry,
            budget,
            render,
            compositions,
            options,
            _runtime: runtime,
        })
    }

    /// Imports a project module and returns its default export as JSON. Used by tools
    /// and tests to evaluate helpers inside the engine.
    pub fn evaluate_module(&mut self, module_id: &str) -> Result<serde_json::Value, JsError> {
        self.registry.borrow_mut().clear_pending_errors();
        self.budget.arm(self.options.time_budget);
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let fail = |caught| convert(&self.registry, &self.budget, &self.options, caught, None);
            let module = import(&ctx, module_id).map_err(fail)?;
            let value: Value = module.get("default")?;
            ctx.json_stringify(value)?
                .map(|s| s.to_string())
                .transpose()?
                .ok_or_else(|| JsError::Internal(format!("{module_id} has no JSON default export")))
        });
        self.budget.disarm();
        serde_json::from_str(&result?).map_err(|e| JsError::Internal(e.to_string()))
    }
}

impl JsEngine for QuickJsEngine {
    fn compositions(&self) -> &[CompositionInfo] {
        &self.compositions
    }

    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError> {
        let (index, composition) = self
            .compositions
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == composition_id)
            .ok_or_else(|| JsError::UnknownComposition {
                id: composition_id.to_string(),
                available: self.compositions.iter().map(|c| c.id.clone()).collect(),
            })?;
        if frame >= composition.duration_in_frames {
            return Err(JsError::FrameOutOfRange {
                id: composition.id.clone(),
                frame,
                duration: composition.duration_in_frames,
            });
        }
        self.registry.borrow_mut().clear_pending_errors();
        self.budget.arm(self.options.time_budget);
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let render = self.render.clone().restore(&ctx)?;
            render
                .call((index as u32, frame))
                .catch(&ctx)
                .map_err(|caught| {
                    convert(
                        &self.registry,
                        &self.budget,
                        &self.options,
                        caught,
                        Some(frame),
                    )
                })
        });
        self.budget.disarm();
        serde_json::from_str(&result?)
            .map_err(|e| JsError::Internal(format!("invalid frame output: {e}")))
    }
}

/// Imports a module and waits for it (and any top-level await) to finish.
fn import<'js>(ctx: &Ctx<'js>, module_id: &str) -> Result<Object<'js>, CaughtError<'js>> {
    Module::import(ctx, module_id)
        .catch(ctx)?
        .finish::<Object>()
        .catch(ctx)
}

/// Turns whatever QuickJS threw into the most specific `JsError`.
fn convert(
    registry: &SharedRegistry,
    budget: &Budget,
    options: &LoadOptions,
    caught: CaughtError<'_>,
    frame: Option<u32>,
) -> JsError {
    if let CaughtError::Exception(exception) = &caught {
        let id: Option<u32> = exception.get(IMPORT_ERROR_KEY).ok().flatten();
        if let Some(error) = id.and_then(|id| registry.borrow_mut().take_pending_error(id)) {
            return error;
        }
    }
    if budget.expired.get() {
        return JsError::Timeout {
            frame,
            budget: options.time_budget,
        };
    }
    match caught {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            if message == "out of memory" {
                return JsError::OutOfMemory {
                    frame,
                    limit_bytes: options.memory_limit_bytes,
                };
            }
            let name: Option<String> = exception.get("name").ok();
            let component_path: Vec<String> = exception.get("__oxmotionPath").unwrap_or_default();
            let stack = exception
                .stack()
                .map(|stack| map_stack(&registry.borrow(), &stack))
                .unwrap_or_default();
            JsError::Runtime {
                message: match name {
                    Some(name) if !name.is_empty() => format!("{name}: {message}"),
                    _ => message,
                },
                frame,
                component_path,
                stack,
            }
        }
        CaughtError::Value(value) => JsError::Runtime {
            message: format!("a non-Error value was thrown: {value:?}"),
            frame,
            component_path: Vec::new(),
            stack: Vec::new(),
        },
        CaughtError::Error(error) => JsError::Internal(error.to_string()),
    }
}

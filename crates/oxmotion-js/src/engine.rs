use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oxmotion_core::{
    Color, CompositionInfo, FontRegistration, FrameOutput, LogLevel, LogMessage, SourceLocation,
    Warning,
};
use rquickjs::{
    CatchResultExt, CaughtError, Coerced, Context, Ctx, Function, Module, Object, Persistent,
    Runtime, Value,
};
use serde::Deserialize;

use crate::loader::{IMPORT_ERROR_KEY, ModuleRegistry, OxLoader, OxResolver, SharedRegistry};
use crate::packages::is_package_file;
use crate::resolve::project_module_id;
use crate::stack::map_stack;
use crate::text::{self, SharedMeasurer};
use crate::{Console, JsError, StackFrame, TextMeasurer};

/// Runs a project's JS and returns one element tree per frame.
///
/// QuickJS is the only implementation today; the trait keeps the door open for V8.
pub trait JsEngine {
    /// The compositions registered in the entry file.
    fn compositions(&self) -> &[CompositionInfo];

    /// The fonts the project's modules registered with `loadFont()`, in call order.
    fn fonts(&self) -> &[FontRegistration];

    /// Problems found while loading that didn't stop it, such as unknown
    /// `<Composition>` props.
    fn load_warnings(&self) -> &[Warning];

    /// Sets who answers `measureText()` and `fitText()`. Without anyone, they are errors.
    fn set_text_measurer(&mut self, measurer: Box<dyn TextMeasurer>);

    /// Runs the composition's component for `frame` and returns its element tree.
    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError>;
}

#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// Merged over each composition's `defaultProps` (the CLI's `--props`). It must be
    /// a JSON object.
    pub input_props: Option<serde_json::Value>,
    /// What `new Date()` is while the project loads and in every frame. Frames only look the
    /// same in all engines that have the same time, so clone the options for each one.
    pub now: SystemTime,
    /// How long the JS of one frame (or of loading the project) may run.
    pub time_budget: Duration,
    /// The most memory one engine's JS heap may use.
    pub memory_limit_bytes: usize,
    /// The most native stack the engine's JS may use. Deeper recursion fails with a
    /// `RangeError`. The engine uses less when its thread has less stack to spare (see
    /// `QuickJsEngine`), and never more than 16 MiB, the most QuickJS can check; 0
    /// means as much as the thread allows.
    pub max_stack_bytes: usize,
    /// Once this is true, all JS ends soon, with `JsError::Stopped`. Another thread can set
    /// it when nobody needs the result any more.
    pub stop: Arc<AtomicBool>,
    /// Where `console.log` goes. Keep a clone to read the messages, also when the loading
    /// fails.
    pub console: Console,
}

/// The most `LoadOptions::max_stack_bytes` can be: rquickjs turns larger values into
/// "no limit".
const MAX_STACK_LIMIT: usize = 16 << 20;

/// Stack left free below QuickJS's limit, for the C and Rust frames that run between
/// QuickJS's stack checks (it checks on each JS call, not on every C frame).
const STACK_MARGIN: usize = 256 << 10;

/// The limit to use when the thread's stack can't be measured.
const UNMEASURED_STACK_LIMIT: usize = 1 << 20;

/// The QuickJS stack limit for a runtime created at this point of this thread.
///
/// QuickJS counts its limit down from where the runtime is created: rquickjs moves that
/// point to each call into JS only with its `parallel` feature, which oxmotion leaves
/// off. An engine never leaves its thread, so a limit that fits in the stack left here
/// keeps every later call into JS inside the thread's stack too.
fn stack_limit(max_stack_bytes: usize) -> usize {
    let fits = match stacker::remaining_stack() {
        Some(remaining) => remaining.saturating_sub(STACK_MARGIN),
        None => UNMEASURED_STACK_LIMIT,
    };
    let wanted = match max_stack_bytes {
        0 => MAX_STACK_LIMIT,
        bytes => bytes.min(MAX_STACK_LIMIT),
    };
    // QuickJS reads 0 as "no limit"; 1 byte instead makes every JS call fail cleanly.
    wanted.min(fits).max(1)
}

impl Default for LoadOptions {
    fn default() -> Self {
        LoadOptions {
            input_props: None,
            now: SystemTime::now(),
            time_budget: Duration::from_secs(10),
            memory_limit_bytes: 512 * 1024 * 1024,
            // About 800 nested components, and 8 MiB to spare on a 16 MiB thread.
            max_stack_bytes: 8 << 20,
            stop: Arc::default(),
            console: Console::default(),
        }
    }
}

/// A QuickJS runtime with a loaded project. It is not `Send`: create one inside
/// each thread that renders frames.
///
/// QuickJS stops deep recursion with a `RangeError` instead of overflowing the thread's
/// stack. Its limit is `LoadOptions::max_stack_bytes` (8 MiB by default), shrunk when
/// `load` runs on a thread with less stack to spare, so any thread size is safe; a
/// bigger thread just allows deeper trees. A thread of `max_stack_bytes` plus 1 MiB,
/// e.g. `std::thread::Builder::new().stack_size(16 << 20)`, gets the full limit; a
/// default spawned thread (2 MiB) gets about 1.7 MiB.
///
/// The limit is fixed in `load` and assumes every later call runs on that thread's own
/// stack, so calls from a stackful coroutine, a fiber or a `stacker::grow` segment
/// aren't covered. Where the stack can't be measured (stacker supports Windows, Linux,
/// macOS and the BSDs), the limit falls back to 1 MiB.
///
/// Each nested component costs about 10 KiB of that stack, and plain JS recursion
/// about 5 KiB per call, when QuickJS is compiled with optimisations (release builds,
/// and debug builds of this workspace, which optimise `rquickjs-sys`); an
/// unoptimised QuickJS needs about three times as much.
pub struct QuickJsEngine {
    context: Context,
    registry: SharedRegistry,
    budget: Budget,
    /// The frame being rendered, for `console.log`.
    current_frame: Rc<Cell<Option<u32>>>,
    text_measurer: SharedMeasurer,
    render: Persistent<Function<'static>>,
    /// expand.ts's `failureSite`: where a failed frame's error passed through.
    failure_site: Persistent<Function<'static>>,
    compositions: Vec<CompositionInfo>,
    fonts: Vec<FontRegistration>,
    load_warnings: Vec<Warning>,
    options: LoadOptions,
    // Declared last so the runtime outlives the context and functions above.
    _runtime: Runtime,
}

/// What registry.ts's `registerCompositions` returns.
#[derive(Deserialize)]
struct Registration {
    compositions: Vec<CompositionInfo>,
    fonts: Vec<LoadedFont>,
    warnings: Vec<Warning>,
}

/// A `loadFont()` call as fonts.ts records it: its options and the JS stack of the call.
#[derive(Deserialize)]
struct LoadedFont {
    #[serde(flatten)]
    font: FontRegistration,
    stack: String,
}

impl LoadedFont {
    /// Fills in where in the user's source the font was loaded.
    fn locate(self, registry: &ModuleRegistry) -> FontRegistration {
        let call = map_stack(registry, &self.stack).next();
        FontRegistration {
            source: call.map(|frame| frame.location),
            ..self.font
        }
    }
}

/// The component path and innermost component element of a frame's error, as
/// expand.ts recorded them.
#[derive(Debug, Default, Deserialize)]
struct FailureSite {
    path: Vec<String>,
    source: Option<SourceLocation>,
}

impl FailureSite {
    /// The innermost component's element as a stack line, for errors whose own stack
    /// has no user code in it.
    fn frame(&self) -> Option<StackFrame> {
        Some(StackFrame {
            function: self.path.last()?.clone(),
            location: self.source.clone()?,
        })
    }
}

/// Stops JS that runs past its deadline, through QuickJS's interrupt handler.
#[derive(Clone, Default)]
struct Budget {
    deadline: Rc<Cell<Option<Instant>>>,
    expired: Rc<Cell<bool>>,
    stop: Arc<AtomicBool>,
}

impl Budget {
    fn handler(&self) -> Box<dyn FnMut() -> bool> {
        let budget = self.clone();
        Box::new(move || {
            let expired = budget.deadline.get().is_some_and(|d| Instant::now() > d);
            if expired {
                budget.expired.set(true);
            }
            expired || budget.stop.load(Ordering::Relaxed)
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
    /// as `src/index.tsx`; `/` and `\` both work), and reads its compositions.
    pub fn load(root: &Path, entry: &str, options: LoadOptions) -> Result<Self, JsError> {
        if let Some(props) = &options.input_props
            && !props.is_object()
        {
            return Err(JsError::InvalidInputProps {
                found: describe_json(props),
            });
        }
        let entry_id = project_module_id(root, entry)?;
        let entry = entry_id.as_str();
        // Measured right before the runtime exists: QuickJS's limit counts from here.
        let max_stack = stack_limit(options.max_stack_bytes);
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(options.memory_limit_bytes);
        runtime.set_max_stack_size(max_stack);
        let registry = ModuleRegistry::new(root.to_path_buf());
        runtime.set_loader(OxResolver(registry.clone()), OxLoader(registry.clone()));
        let budget = Budget {
            stop: Arc::clone(&options.stop),
            ..Budget::default()
        };
        runtime.set_interrupt_handler(Some(budget.handler()));
        let context = Context::full(&runtime)?;

        let current_frame = Rc::new(Cell::new(None));
        let text_measurer = SharedMeasurer::default();

        budget.arm(options.time_budget);
        let loaded = context.with(|ctx| -> Result<_, JsError> {
            let fail = |caught| convert(&registry, &budget, &options, caught, None, None);
            // The first ones change globals, so they run before any project module. The entry's
            // own imports may run modules that never import "oxmotion".
            let console_module = import(&ctx, "oxmotion/internal/console.ts").map_err(fail)?;
            let install: Function = console_module.get("installConsole")?;
            let print = print_function(&registry, &options.console, &current_frame);
            install.call::<_, ()>((Function::new(ctx.clone(), print)?,))?;
            let clock_module = import(&ctx, "oxmotion/internal/clock.ts").map_err(fail)?;
            let install: Function = clock_module.get("installClock")?;
            install.call::<_, ()>((milliseconds(options.now),))?;
            import(&ctx, "oxmotion/internal/random.ts").map_err(fail)?;
            import(&ctx, "oxmotion/internal/numbers.ts").map_err(fail)?;
            let native_module = import(&ctx, "oxmotion/internal/native.ts").map_err(fail)?;
            let install: Function = native_module.get("installNative")?;
            let functions = native_functions(&ctx, &registry)?;
            text::add_functions(&ctx, &functions, &text_measurer, &registry)?;
            install.call::<_, ()>((functions,))?;
            import(&ctx, "oxmotion/internal/timers.ts").map_err(fail)?;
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
                .call((root_value, props_json, entry))
                .catch(&ctx)
                .map_err(fail)?;
            let registration: Registration = serde_json::from_str(&json)
                .map_err(|e| JsError::Internal(format!("invalid composition list: {e}")))?;
            let expand_module = import(&ctx, "oxmotion/internal/expand.ts").map_err(fail)?;
            let render: Function = expand_module.get("renderFrame")?;
            let failure_site: Function = expand_module.get("failureSite")?;
            Ok((
                registration,
                Persistent::save(&ctx, render),
                Persistent::save(&ctx, failure_site),
            ))
        });
        budget.disarm();
        let (registration, render, failure_site) = loaded?;
        let fonts = registration
            .fonts
            .into_iter()
            .map(|font| font.locate(&registry.borrow()))
            .collect();
        Ok(QuickJsEngine {
            context,
            registry,
            budget,
            current_frame,
            text_measurer,
            render,
            failure_site,
            compositions: registration.compositions,
            fonts,
            load_warnings: registration.warnings,
            options,
            _runtime: runtime,
        })
    }

    /// Imports a project module and returns its default export as JSON. Used by tools
    /// and tests to evaluate helpers inside the engine.
    pub fn evaluate_module(&mut self, path: &str) -> Result<serde_json::Value, JsError> {
        let module_id = project_module_id(&self.registry.borrow().root, path)?;
        let module_id = module_id.as_str();
        self.registry.borrow_mut().clear_pending_errors();
        self.budget.arm(self.options.time_budget);
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let fail = |caught| {
                convert(
                    &self.registry,
                    &self.budget,
                    &self.options,
                    caught,
                    None,
                    None,
                )
            };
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

    fn fonts(&self) -> &[FontRegistration] {
        &self.fonts
    }

    fn load_warnings(&self) -> &[Warning] {
        &self.load_warnings
    }

    fn set_text_measurer(&mut self, measurer: Box<dyn TextMeasurer>) {
        *self.text_measurer.borrow_mut() = Some(measurer);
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
        self.current_frame.set(Some(frame));
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let render = self.render.clone().restore(&ctx)?;
            render
                .call((index as u32, frame))
                .catch(&ctx)
                .map_err(|caught| {
                    let site = failure_site(&ctx, &self.failure_site, &caught);
                    convert(
                        &self.registry,
                        &self.budget,
                        &self.options,
                        caught,
                        Some(frame),
                        site,
                    )
                })
        });
        self.current_frame.set(None);
        self.budget.disarm();
        serde_json::from_str(&result?)
            .map_err(|e| JsError::Internal(format!("invalid frame output: {e}")))
    }
}

/// The time as JS counts it.
fn milliseconds(time: SystemTime) -> f64 {
    let since = |from, to: SystemTime| to.duration_since(from).unwrap_or_default().as_millis();
    since(UNIX_EPOCH, time) as f64 - since(time, UNIX_EPOCH) as f64
}

/// What native.ts needs from Rust, but for the functions of `text::add_functions`.
fn native_functions<'js>(
    ctx: &Ctx<'js>,
    registry: &SharedRegistry,
) -> rquickjs::Result<Object<'js>> {
    let functions = Object::new(ctx.clone())?;
    let parse_color = |text: String| Color::parse(&text).map(|c| vec![c.r, c.g, c.b, c.a]);
    functions.set("parseColor", Function::new(ctx.clone(), parse_color)?)?;
    let registry = registry.clone();
    let is_package = move |stack: String| {
        let call = map_stack(&registry.borrow(), &stack).next();
        call.is_some_and(|frame| is_package_file(&frame.location.file))
    };
    functions.set("isPackage", Function::new(ctx.clone(), is_package)?)?;
    Ok(functions)
}

/// What console.ts calls for every message: it takes the level, the text and the JS stack
/// of the call.
fn print_function(
    registry: &SharedRegistry,
    console: &Console,
    current_frame: &Rc<Cell<Option<u32>>>,
) -> impl Fn(String, String, String) + 'static {
    let (registry, console) = (registry.clone(), console.clone());
    let current_frame = current_frame.clone();
    move |level, text, stack| {
        let call = map_stack(&registry.borrow(), &stack).next();
        console.add(LogMessage {
            level: match level.as_str() {
                "warn" => LogLevel::Warn,
                "error" => LogLevel::Error,
                _ => LogLevel::Log,
            },
            frame: current_frame.get(),
            source: call.map(|frame| frame.location),
            text,
        });
    }
}

/// "an array", "the number 5", ... for messages about JSON values.
fn describe_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => format!("the boolean {b}"),
        serde_json::Value::Number(n) => format!("the number {n}"),
        serde_json::Value::String(s) => format!("the string {s:?}"),
        serde_json::Value::Array(_) => "an array".to_string(),
        serde_json::Value::Object(_) => "an object".to_string(),
    }
}

/// Imports a module and waits for it (and any top-level await) to finish.
fn import<'js>(ctx: &Ctx<'js>, module_id: &str) -> Result<Object<'js>, CaughtError<'js>> {
    Module::import(ctx, module_id)
        .catch(ctx)?
        .finish::<Object>()
        .catch(ctx)
}

/// Asks expand.ts where the error of a failed frame passed through. `None` when the
/// error isn't a JS value or the question itself fails (after a timeout, say).
fn failure_site<'js>(
    ctx: &Ctx<'js>,
    function: &Persistent<Function<'static>>,
    caught: &CaughtError<'js>,
) -> Option<FailureSite> {
    let error: Value<'js> = match caught {
        CaughtError::Exception(exception) => exception.clone().into_value(),
        CaughtError::Value(value) => value.clone(),
        CaughtError::Error(_) => return None,
    };
    let json: String = function.clone().restore(ctx).ok()?.call((error,)).ok()?;
    serde_json::from_str(&json).ok()
}

/// The most characters of a thrown value that an error message shows.
const MAX_THROWN_TEXT: usize = 200;

/// The text of a JS string, for error messages. A valid string is read as it is. Invalid
/// UTF-16, such as half an emoji, is repaired with `toWellFormed`, which makes one U+FFFD
/// per lone surrogate. Only when JS can't repair it (near the memory limit, say) is it
/// read lossily.
fn well_formed_text<'js>(ctx: Ctx<'js>, string: rquickjs::String<'js>) -> String {
    if let Ok(text) = string.to_string() {
        return text;
    }
    let repaired = ctx
        .eval::<Function, _>("(text) => text.toWellFormed()")
        .ok()
        .and_then(|to_well_formed| {
            to_well_formed
                .call::<_, rquickjs::String>((string.clone(),))
                .ok()
        })
        .and_then(|text| text.to_string().ok());
    repaired.unwrap_or_else(|| string.to_string_lossy().unwrap_or_default())
}

/// What JS prints for a thrown value that isn't an Error: `String(value)`, or the JSON
/// of a plain object, cut to `MAX_THROWN_TEXT` characters.
fn thrown_text(value: &Value<'_>) -> String {
    let ctx = value.ctx();
    let json = || {
        let json = ctx.json_stringify(value.clone()).ok()??;
        json.to_string().ok()
    };
    let string = || {
        let string: Function = ctx.globals().get("String").ok()?;
        let string: rquickjs::String = string.call((value.clone(),)).ok()?;
        Some(well_formed_text(ctx.clone(), string))
    };
    let text = value
        .is_object()
        .then(json)
        .flatten()
        .or_else(string)
        .unwrap_or_else(|| {
            let name = value.type_name();
            let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            format!("{article} {name}")
        });
    match text.char_indices().nth(MAX_THROWN_TEXT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// Turns whatever QuickJS threw into the most specific `JsError`. `site` says where a
/// frame's error passed through; it is `None` while loading.
fn convert(
    registry: &SharedRegistry,
    budget: &Budget,
    options: &LoadOptions,
    caught: CaughtError<'_>,
    frame: Option<u32>,
    site: Option<FailureSite>,
) -> JsError {
    if let CaughtError::Exception(exception) = &caught {
        let id: Option<u32> = exception.get(IMPORT_ERROR_KEY).ok().flatten();
        if let Some(error) = id.and_then(|id| registry.borrow_mut().take_pending_error(id)) {
            return error;
        }
    }
    if budget.stop.load(Ordering::Relaxed) {
        return JsError::Stopped;
    }
    if budget.expired.get() {
        return JsError::Timeout {
            frame,
            budget: options.time_budget,
        };
    }
    let site = site.unwrap_or_default();
    let (message, mut stack) = match caught {
        CaughtError::Exception(exception) => {
            // A message with half an emoji must not vanish, so it is read well-formed.
            let message = exception
                .get::<_, Option<Coerced<rquickjs::String>>>("message")
                .ok()
                .flatten()
                .map(|message| well_formed_text(exception.ctx().clone(), message.0))
                .unwrap_or_default();
            if message == "out of memory" {
                return JsError::OutOfMemory {
                    frame,
                    limit_bytes: options.memory_limit_bytes,
                };
            }
            if let Some(error) = registry.borrow().export_error(&message) {
                return error;
            }
            let name = exception
                .get::<_, Option<rquickjs::String>>("name")
                .ok()
                .flatten()
                .map(|name| well_formed_text(exception.ctx().clone(), name));
            let stack = exception
                .get::<_, Option<Coerced<rquickjs::String>>>("stack")
                .ok()
                .flatten()
                .map(|stack| well_formed_text(exception.ctx().clone(), stack.0))
                .map(|stack| map_stack(&registry.borrow(), &stack).collect())
                .unwrap_or_default();
            let message = match name {
                Some(name) if !name.is_empty() => format!("{name}: {message}"),
                _ => message,
            };
            (message, stack)
        }
        // QuickJS throws `null` when it has no memory left for an error object
        // (quickjs.c, JS_ThrowError2), which is how most memory exhaustion ends. A
        // literal `throw null` is reported as running out of memory too.
        CaughtError::Value(value) if value.is_null() => {
            return JsError::OutOfMemory {
                frame,
                limit_bytes: options.memory_limit_bytes,
            };
        }
        CaughtError::Value(value) => (
            format!("a non-Error value was thrown: {}", thrown_text(&value)),
            Vec::new(),
        ),
        CaughtError::Error(rquickjs::Error::WouldBlock) => {
            let stack = registry.borrow().top_level_awaits();
            let message = match stack.len() {
                1 => {
                    "this `await` waits for something that never happens, such as the end of a timer"
                }
                _ => {
                    "one of these `await`s waits for something that never happens, such as the end of a timer"
                }
            };
            (message.to_string(), stack)
        }
        CaughtError::Error(error) => return JsError::Internal(error.to_string()),
    };
    // While a package loads, the stack ends where the package begins.
    if frame.is_none()
        && let Some(first) = stack.last()
    {
        let way = registry.borrow().way_to(&first.location.file);
        stack.extend(way);
    }
    // With no user code on the stack (a thrown string, or an error raised by
    // oxmotion's own modules), the innermost component's element is the location,
    // unless the message already names it.
    if stack.is_empty()
        && let Some(frame) = site.frame()
        && !message.contains(&format!("({})", frame.location))
    {
        stack.push(frame);
    }
    JsError::Runtime {
        message,
        frame,
        component_path: site.path,
        stack,
    }
}

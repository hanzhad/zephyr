use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;

use rquickjs::function::{Opt, Rest};
use rquickjs::object::Filter;
use rquickjs::{
    Array, CatchResultExt, CaughtError, Context, Ctx, Function, Object, Persistent, Runtime, Value,
};
use tvos_protocol::{
    ClientCommand, DimensionValue, TextStyle, TvOsHostEvent, ViewStyle, parse_client_command,
    redact_secret_patterns,
};

use crate::error::SceneError;
use crate::style::{PatchField, SceneOp, StylePatch, is_non_layout_style_key};

struct TimerEntry {
    due_ms: i64,
    interval_ms: Option<i64>,
    callback: Persistent<Function<'static>>,
    args: Vec<Persistent<Value<'static>>>,
}

struct HostState {
    pending_ops: Vec<SceneOp>,
    command_tx: Option<mpsc::Sender<ClientCommand>>,
    emitted_commands: Vec<ClientCommand>,
    listeners: Vec<(u64, Persistent<Function<'static>>)>,
    next_listener_id: u64,
    timers: BTreeMap<u32, TimerEntry>,
    next_timer_id: u32,
    now_ms: i64,
}

impl HostState {
    fn new(command_tx: Option<mpsc::Sender<ClientCommand>>) -> Self {
        Self {
            pending_ops: Vec::new(),
            command_tx,
            emitted_commands: Vec::new(),
            listeners: Vec::new(),
            next_listener_id: 1,
            timers: BTreeMap::new(),
            next_timer_id: 1,
            now_ms: 0,
        }
    }

    fn alloc_timer_id(&mut self) -> u32 {
        let id = self.next_timer_id;
        self.next_timer_id = self.next_timer_id.wrapping_add(1).max(1);
        id
    }

    fn clear_persistents(&mut self) {
        self.listeners.clear();
        self.timers.clear();
    }
}

/// QuickJS runtime hosting `tv-shell.js` with `globalThis.__TVOS_HOST__`,
/// React 18 timer globals, `console`, and deterministic microtask/timer draining.
///
/// Field drop order is significant: `state` drops its `Persistent` JS handles
/// before `context` and `runtime`.
pub struct QuickJsHost {
    state: Rc<RefCell<HostState>>,
    context: Context,
    runtime: Runtime,
}

impl QuickJsHost {
    pub fn new(command_tx: Option<mpsc::Sender<ClientCommand>>) -> Result<Self, SceneError> {
        let runtime =
            Runtime::new().map_err(|e| SceneError::QuickJs(format!("Runtime::new: {e}")))?;
        let context = Context::full(&runtime)
            .map_err(|e| SceneError::QuickJs(format!("Context::full: {e}")))?;
        let state = Rc::new(RefCell::new(HostState::new(command_tx)));

        install_globals(&context, &state)?;

        Ok(Self {
            state,
            context,
            runtime,
        })
    }

    pub fn set_now_ms(&mut self, now_ms: i64) {
        self.state.borrow_mut().now_ms = now_ms;
    }

    pub fn now_ms(&self) -> i64 {
        self.state.borrow().now_ms
    }

    pub fn listener_count(&self) -> usize {
        self.state.borrow().listeners.len()
    }

    pub fn pending_timer_count(&self) -> usize {
        self.state.borrow().timers.len()
    }

    pub fn next_timer_due_ms(&self) -> Option<i64> {
        self.state
            .borrow()
            .timers
            .values()
            .map(|t| t.due_ms)
            .min()
    }

    /// Evaluates a JavaScript source string and drains pending microtasks.
    pub fn eval(&mut self, script: &str) -> Result<(), SceneError> {
        self.context.with(|ctx| -> Result<(), SceneError> {
            ctx.eval::<(), _>(script)
                .catch(&ctx)
                .map_err(|e| SceneError::QuickJs(format_caught_error(&e)))?;
            drain_jobs_ctx(&ctx)?;
            Ok(())
        })?;
        self.drain_microtasks()
    }

    /// Evaluates a JavaScript bundle file (such as `tv-shell.js`) and drains pending microtasks.
    pub fn eval_file(&mut self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        let source = std::fs::read_to_string(path.as_ref()).map_err(|e| {
            SceneError::QuickJs(format!("failed to read {}: {e}", path.as_ref().display()))
        })?;
        let filename = path.as_ref().to_string_lossy().into_owned();
        self.context.with(|ctx| -> Result<(), SceneError> {
            let mut opts = rquickjs::context::EvalOptions::default();
            opts.filename = Some(filename);
            ctx.eval_with_options::<(), _>(source, opts)
                .catch(&ctx)
                .map_err(|e| SceneError::QuickJs(format_caught_error(&e)))?;
            drain_jobs_ctx(&ctx)?;
            Ok(())
        })?;
        self.drain_microtasks()
    }

    /// Dispatches a `TvOsHostEvent` (`CoreEvent` or `KEY_INPUT`) into all registered JS
    /// `onEvent` listeners, then deterministically drains microtasks and due timers.
    pub fn dispatch_event(&mut self, event: &TvOsHostEvent) -> Result<(), SceneError> {
        let json = serde_json::to_string(event)
            .map_err(|e| SceneError::QuickJs(format!("serialize event: {e}")))?;
        let listeners: Vec<(u64, Persistent<Function<'static>>)> =
            self.state.borrow().listeners.clone();

        self.context.with(|ctx| -> Result<(), SceneError> {
            let event_val = ctx
                .json_parse(json)
                .catch(&ctx)
                .map_err(|e| SceneError::QuickJs(format_caught_error(&e)))?;

            for (_, listener) in listeners {
                let func = listener
                    .restore(&ctx)
                    .map_err(|e| SceneError::QuickJs(format!("restore listener: {e}")))?;
                func.call::<_, ()>((event_val.clone(),))
                    .catch(&ctx)
                    .map_err(|e| SceneError::QuickJs(format_caught_error(&e)))?;
                drain_jobs_ctx(&ctx)?;
            }
            Ok(())
        })?;

        self.drain_microtasks()?;
        let now_ms = self.state.borrow().now_ms;
        self.pump_timers(now_ms)?;
        Ok(())
    }

    /// Advances host time to `now_ms`, executes all due timers (`due_ms <= now_ms`),
    /// and drains `execute_pending_job()` microtasks after every timer callback.
    /// Returns the number of timer callbacks invoked.
    pub fn pump_timers(&mut self, now_ms: i64) -> Result<usize, SceneError> {
        {
            let mut st = self.state.borrow_mut();
            if now_ms > st.now_ms {
                st.now_ms = now_ms;
            }
        }

        let mut fired = 0usize;
        const MAX_ROUNDS_AT_TIMESTAMP: usize = 64;

        for _ in 0..MAX_ROUNDS_AT_TIMESTAMP {
            let due_ids: Vec<u32> = {
                let st = self.state.borrow();
                st.timers
                    .iter()
                    .filter(|(_, entry)| entry.due_ms <= now_ms)
                    .map(|(&id, _)| id)
                    .collect()
            };

            if due_ids.is_empty() {
                break;
            }

            for id in due_ids {
                let timer_opt = {
                    let mut st = self.state.borrow_mut();
                    match st.timers.get_mut(&id) {
                        Some(entry) if entry.due_ms <= now_ms => {
                            if let Some(interval) = entry.interval_ms {
                                let step = interval.max(1);
                                entry.due_ms = now_ms.saturating_add(step);
                                Some((entry.callback.clone(), entry.args.clone()))
                            } else {
                                let removed = st.timers.remove(&id).expect("entry checked above");
                                Some((removed.callback, removed.args))
                            }
                        }
                        _ => None,
                    }
                };

                if let Some((cb, args)) = timer_opt {
                    fired += 1;
                    self.context.with(|ctx| -> Result<(), SceneError> {
                        let func = cb
                            .restore(&ctx)
                            .map_err(|e| SceneError::QuickJs(format!("restore timer cb: {e}")))?;
                        if args.is_empty() {
                            func.call::<_, ()>(())
                                .catch(&ctx)
                                .map_err(|e| SceneError::QuickJs(format_caught_error(&e)))?;
                        } else {
                            let mut restored_args = Vec::with_capacity(args.len());
                            for arg in args {
                                restored_args.push(arg.restore(&ctx).map_err(|e| {
                                    SceneError::QuickJs(format!("restore timer arg: {e}"))
                                })?);
                            }
                            let mut call_args =
                                rquickjs::function::Args::new(ctx.clone(), restored_args.len());
                            call_args.push_args(restored_args).map_err(|e| {
                                SceneError::QuickJs(format!("push timer args: {e}"))
                            })?;
                            func.call_arg::<()>(call_args)
                                .catch(&ctx)
                                .map_err(|e| SceneError::QuickJs(format_caught_error(&e)))?;
                        }
                        drain_jobs_ctx(&ctx)?;
                        Ok(())
                    })?;
                    self.drain_microtasks()?;
                }
            }
        }

        Ok(fired)
    }

    /// Drains all pending QuickJS microtasks (`execute_pending_job()` loop until empty).
    pub fn drain_microtasks(&mut self) -> Result<(), SceneError> {
        while self.runtime.is_job_pending() {
            self.context.with(|ctx| drain_jobs_ctx(&ctx))?;
        }
        Ok(())
    }

    /// Takes all buffered `SceneOp` batches flushed by `globalThis.__TVOS_HOST__.flushOps`.
    pub fn drain_ops(&mut self) -> Vec<SceneOp> {
        std::mem::take(&mut self.state.borrow_mut().pending_ops)
    }

    /// Takes buffered `ClientCommand`s emitted via `globalThis.__TVOS_HOST__.sendCommand`.
    pub fn drain_commands(&mut self) -> Vec<ClientCommand> {
        std::mem::take(&mut self.state.borrow_mut().emitted_commands)
    }
}

impl Drop for QuickJsHost {
    fn drop(&mut self) {
        self.state.borrow_mut().clear_persistents();
        self.runtime.run_gc();
    }
}

fn drain_jobs_ctx(ctx: &Ctx<'_>) -> Result<(), SceneError> {
    ctx.drain_jobs().map_err(|job_err| {
        let msg = match job_err.into_value(ctx) {
            Ok(val) => {
                let raw = format_js_value(ctx, &val);
                redact_secret_patterns(&raw, None)
            }
            Err(err) => format!("pending job failed: {err}"),
        };
        SceneError::QuickJs(msg)
    })
}

fn install_globals(context: &Context, state: &Rc<RefCell<HostState>>) -> Result<(), SceneError> {
    context.with(|ctx| install_globals_in_ctx(&ctx, state))
}

fn install_globals_in_ctx<'js>(
    ctx: &Ctx<'js>,
    state: &Rc<RefCell<HostState>>,
) -> Result<(), SceneError> {
    let globals = ctx.globals();

    // Explicit globalThis self-reference without window/document
    globals
        .set("globalThis", globals.clone())
        .map_err(|e| SceneError::QuickJs(format!("set globalThis: {e}")))?;

    let _ = globals.remove("window");
    let _ = globals.remove("document");

    // __TVOS_HOST__
    let host = Object::new(ctx.clone())
        .map_err(|e| SceneError::QuickJs(format!("new __TVOS_HOST__: {e}")))?;

    let st_flush = Rc::clone(state);
    let flush_ops = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, ops: Array<'js>| -> rquickjs::Result<()> {
            let parsed = parse_scene_ops_array(&ctx, &ops)?;
            st_flush.borrow_mut().pending_ops.extend(parsed);
            Ok(())
        },
    )
    .map_err(|e| SceneError::QuickJs(format!("new flushOps: {e}")))?;
    host.set("flushOps", flush_ops)
        .map_err(|e| SceneError::QuickJs(format!("set flushOps: {e}")))?;

    let st_cmd = Rc::clone(state);
    let send_cmd = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, cmd_val: Value<'js>| -> rquickjs::Result<()> {
            let json_opt = ctx.json_stringify(cmd_val)?;
            let Some(json_js) = json_opt else {
                return Err(rquickjs::Exception::throw_type(
                    &ctx,
                    "sendCommand requires a JSON-serializable command object",
                ));
            };
            let json_str = json_js.to_string()?;
            let cmd = parse_client_command(&json_str).map_err(|err| {
                rquickjs::Exception::throw_type(&ctx, &format!("invalid ClientCommand: {err}"))
            })?;
            let mut guard = st_cmd.borrow_mut();
            if let Some(tx) = &guard.command_tx {
                let _ = tx.send(cmd);
            } else {
                guard.emitted_commands.push(cmd);
            }
            Ok(())
        },
    )
    .map_err(|e| SceneError::QuickJs(format!("new sendCommand: {e}")))?;
    host.set("sendCommand", send_cmd)
        .map_err(|e| SceneError::QuickJs(format!("set sendCommand: {e}")))?;

    let st_on_event = Rc::clone(state);
    let on_event = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, cb: Function<'js>| -> rquickjs::Result<Function<'js>> {
            let persistent = Persistent::save(&ctx, cb);
            let listener_id = {
                let mut guard = st_on_event.borrow_mut();
                let id = guard.next_listener_id;
                guard.next_listener_id = guard.next_listener_id.wrapping_add(1).max(1);
                guard.listeners.push((id, persistent));
                id
            };
            let st_unsub = Rc::clone(&st_on_event);
            Function::new(ctx, move || {
                st_unsub
                    .borrow_mut()
                    .listeners
                    .retain(|(id, _)| *id != listener_id);
            })
        },
    )
    .map_err(|e| SceneError::QuickJs(format!("new onEvent: {e}")))?;
    host.set("onEvent", on_event)
        .map_err(|e| SceneError::QuickJs(format!("set onEvent: {e}")))?;

    globals
        .set("__TVOS_HOST__", host)
        .map_err(|e| SceneError::QuickJs(format!("set __TVOS_HOST__: {e}")))?;

    // Timers: setTimeout, clearTimeout, setInterval, clearInterval, queueMicrotask
    let st_timeout = Rc::clone(state);
    let set_timeout = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>,
              cb: Function<'js>,
              delay: Opt<Value<'js>>,
              args: Rest<Value<'js>>|
              -> rquickjs::Result<u32> {
            let delay_ms = parse_delay_ms(delay.0);
            let persistent_cb = Persistent::save(&ctx, cb);
            let persistent_args: Vec<Persistent<Value<'static>>> =
                args.0.into_iter().map(|v| Persistent::save(&ctx, v)).collect();
            let mut guard = st_timeout.borrow_mut();
            let id = guard.alloc_timer_id();
            let due_ms = guard.now_ms.saturating_add(delay_ms);
            guard.timers.insert(
                id,
                TimerEntry {
                    due_ms,
                    interval_ms: None,
                    callback: persistent_cb,
                    args: persistent_args,
                },
            );
            Ok(id)
        },
    )
    .map_err(|e| SceneError::QuickJs(format!("new setTimeout: {e}")))?;
    globals
        .set("setTimeout", set_timeout)
        .map_err(|e| SceneError::QuickJs(format!("set setTimeout: {e}")))?;

    let st_clear_timeout = Rc::clone(state);
    let clear_timeout = Function::new(ctx.clone(), move |id_val: Opt<Value<'js>>| {
        if let Some(id) = parse_timer_id(id_val.0) {
            st_clear_timeout.borrow_mut().timers.remove(&id);
        }
    })
    .map_err(|e| SceneError::QuickJs(format!("new clearTimeout: {e}")))?;
    globals
        .set("clearTimeout", clear_timeout)
        .map_err(|e| SceneError::QuickJs(format!("set clearTimeout: {e}")))?;

    let st_interval = Rc::clone(state);
    let set_interval = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>,
              cb: Function<'js>,
              interval: Opt<Value<'js>>,
              args: Rest<Value<'js>>|
              -> rquickjs::Result<u32> {
            let interval_ms = parse_delay_ms(interval.0).max(1);
            let persistent_cb = Persistent::save(&ctx, cb);
            let persistent_args: Vec<Persistent<Value<'static>>> =
                args.0.into_iter().map(|v| Persistent::save(&ctx, v)).collect();
            let mut guard = st_interval.borrow_mut();
            let id = guard.alloc_timer_id();
            let due_ms = guard.now_ms.saturating_add(interval_ms);
            guard.timers.insert(
                id,
                TimerEntry {
                    due_ms,
                    interval_ms: Some(interval_ms),
                    callback: persistent_cb,
                    args: persistent_args,
                },
            );
            Ok(id)
        },
    )
    .map_err(|e| SceneError::QuickJs(format!("new setInterval: {e}")))?;
    globals
        .set("setInterval", set_interval)
        .map_err(|e| SceneError::QuickJs(format!("set setInterval: {e}")))?;

    let st_clear_interval = Rc::clone(state);
    let clear_interval = Function::new(ctx.clone(), move |id_val: Opt<Value<'js>>| {
        if let Some(id) = parse_timer_id(id_val.0) {
            st_clear_interval.borrow_mut().timers.remove(&id);
        }
    })
    .map_err(|e| SceneError::QuickJs(format!("new clearInterval: {e}")))?;
    globals
        .set("clearInterval", clear_interval)
        .map_err(|e| SceneError::QuickJs(format!("set clearInterval: {e}")))?;

    ctx.eval::<(), _>(
        r#"
        globalThis.queueMicrotask = function queueMicrotask(fn) {
            if (typeof fn !== 'function') {
                throw new TypeError('queueMicrotask requires a function');
            }
            Promise.resolve().then(function () { fn(); });
        };
        "#,
    )
    .map_err(|e| SceneError::QuickJs(format!("install queueMicrotask: {e}")))?;

    // performance.now() backed by host monotonic clock
    let perf = Object::new(ctx.clone())
        .map_err(|e| SceneError::QuickJs(format!("new performance: {e}")))?;
    let st_perf = Rc::clone(state);
    let perf_now = Function::new(ctx.clone(), move || -> f64 {
        st_perf.borrow().now_ms as f64
    })
    .map_err(|e| SceneError::QuickJs(format!("new performance.now: {e}")))?;
    perf.set("now", perf_now)
        .map_err(|e| SceneError::QuickJs(format!("set performance.now: {e}")))?;
    globals
        .set("performance", perf)
        .map_err(|e| SceneError::QuickJs(format!("set performance: {e}")))?;

    // console.log / warn / error with secret redaction
    let console = Object::new(ctx.clone())
        .map_err(|e| SceneError::QuickJs(format!("new console: {e}")))?;
    let log_fn = Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
        let msg = format_console_args(&ctx, &args.0);
        tracing::debug!(target: "tvos_scene::js", "{msg}");
    })
    .map_err(|e| SceneError::QuickJs(format!("new console.log: {e}")))?;
    let warn_fn = Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
        let msg = format_console_args(&ctx, &args.0);
        tracing::warn!(target: "tvos_scene::js", "{msg}");
    })
    .map_err(|e| SceneError::QuickJs(format!("new console.warn: {e}")))?;
    let error_fn = Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
        let msg = format_console_args(&ctx, &args.0);
        tracing::error!(target: "tvos_scene::js", "{msg}");
    })
    .map_err(|e| SceneError::QuickJs(format!("new console.error: {e}")))?;

    console
        .set("log", log_fn)
        .map_err(|e| SceneError::QuickJs(format!("set console.log: {e}")))?;
    console
        .set("warn", warn_fn)
        .map_err(|e| SceneError::QuickJs(format!("set console.warn: {e}")))?;
    console
        .set("error", error_fn)
        .map_err(|e| SceneError::QuickJs(format!("set console.error: {e}")))?;
    globals
        .set("console", console)
        .map_err(|e| SceneError::QuickJs(format!("set console: {e}")))?;

    Ok(())
}

fn parse_delay_ms(val: Option<Value<'_>>) -> i64 {
    let Some(v) = val else {
        return 0;
    };
    if let Some(i) = v.as_int() {
        return i64::from(i.max(0));
    }
    if let Some(f) = v.as_float()
        && f.is_finite()
        && f > 0.0
    {
        return f.ceil().min(i64::MAX as f64) as i64;
    }
    0
}

fn parse_timer_id(val: Option<Value<'_>>) -> Option<u32> {
    let v = val?;
    if let Some(i) = v.as_int()
        && i >= 0
    {
        return Some(i as u32);
    }
    if let Some(f) = v.as_float()
        && f.is_finite()
        && f >= 0.0
        && f <= f64::from(u32::MAX)
    {
        return Some(f as u32);
    }
    None
}

fn format_console_args<'js>(ctx: &Ctx<'js>, args: &[Value<'js>]) -> String {
    let parts: Vec<String> = args.iter().map(|v| format_js_value(ctx, v)).collect();
    redact_secret_patterns(&parts.join(" "), None)
}

fn format_js_value<'js>(ctx: &Ctx<'js>, val: &Value<'js>) -> String {
    if val.is_undefined() {
        return "undefined".to_owned();
    }
    if val.is_null() {
        return "null".to_owned();
    }
    if let Some(s) = val.as_string()
        && let Ok(rs) = s.to_string()
    {
        return rs;
    }
    if let Some(b) = val.as_bool() {
        return b.to_string();
    }
    if let Some(i) = val.as_int() {
        return i.to_string();
    }
    if let Some(f) = val.as_float() {
        return f.to_string();
    }
    if let Some(obj) = val.as_object()
        && let Ok(msg) = obj.get::<_, String>("message")
    {
        if let Ok(stack) = obj.get::<_, String>("stack") {
            return format!("{msg}\n{stack}");
        }
        return msg;
    }
    if let Ok(Some(json)) = ctx.json_stringify(val.clone())
        && let Ok(s) = json.to_string()
    {
        return s;
    }
    format!("[{:?}]", val.type_of())
}

fn format_caught_error(err: &CaughtError<'_>) -> String {
    let raw = match err {
        CaughtError::Exception(ex) => {
            let msg = ex.message().unwrap_or_default();
            let stack = ex.stack().unwrap_or_default();
            if stack.is_empty() {
                msg
            } else {
                format!("{msg}\n{stack}")
            }
        }
        CaughtError::Value(v) => format!("{v:?}"),
        CaughtError::Error(e) => e.to_string(),
    };
    redact_secret_patterns(&raw, None)
}

fn js_to_u64(ctx: &Ctx<'_>, val: &Value<'_>, field: &str) -> rquickjs::Result<u64> {
    if let Some(i) = val.as_int()
        && i >= 0
    {
        return Ok(i as u64);
    }
    if let Some(f) = val.as_float()
        && f.is_finite()
        && f >= 0.0
    {
        return Ok(f as u64);
    }
    Err(rquickjs::Exception::throw_type(
        ctx,
        &format!("expected unsigned integer for {field}"),
    ))
}

fn js_to_u32_color(val: &Value<'_>) -> Option<u32> {
    if let Some(i) = val.as_int() {
        return Some(i as i64 as u32);
    }
    if let Some(f) = val.as_float()
        && f.is_finite()
    {
        return Some(f as i64 as u32);
    }
    None
}

fn js_to_f32(val: &Value<'_>) -> Option<f32> {
    if let Some(i) = val.as_int() {
        return Some(i as f32);
    }
    if let Some(f) = val.as_float()
        && f.is_finite()
    {
        return Some(f as f32);
    }
    None
}

fn js_to_dimension(val: &Value<'_>) -> Option<DimensionValue> {
    if let Some(f) = js_to_f32(val) {
        return Some(DimensionValue::Px(f));
    }
    if let Some(s) = val.as_string()
        && let Ok(rs) = s.to_string()
    {
        return Some(DimensionValue::Percent(rs));
    }
    None
}

fn js_to_string(val: &Value<'_>) -> Option<String> {
    val.as_string().and_then(|s| s.to_string().ok())
}

fn parse_scene_ops_array(ctx: &Ctx<'_>, ops: &Array<'_>) -> rquickjs::Result<Vec<SceneOp>> {
    let mut out = Vec::with_capacity(ops.len());
    for idx in 0..ops.len() {
        let item: Array<'_> = ops.get(idx)?;
        if item.is_empty() {
            return Err(rquickjs::Exception::throw_type(
                ctx,
                "SceneOp tuple must not be empty",
            ));
        }
        let code_val: Value<'_> = item.get(0)?;
        let code = js_to_u64(ctx, &code_val, "op")?;
        let op = match code {
            1 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                let style_val: Value<'_> = item.get(2)?;
                let style = parse_text_style_from_val(ctx, &style_val)?.view;
                SceneOp::CreateView { id, style }
            }
            2 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                let text = item.get::<String>(2).unwrap_or_default();
                let style_val: Value<'_> = item.get(3)?;
                let style = parse_text_style_from_val(ctx, &style_val)?;
                let max_lines = item
                    .get::<Value<'_>>(4)
                    .ok()
                    .and_then(|v| js_to_f32(&v))
                    .map(|v| v.max(0.0) as u32)
                    .unwrap_or(0);
                SceneOp::CreateText {
                    id,
                    text,
                    style,
                    max_lines,
                }
            }
            3 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                let src = item.get::<String>(2).unwrap_or_default();
                let style_val: Value<'_> = item.get(3)?;
                let style = parse_text_style_from_val(ctx, &style_val)?.view;
                SceneOp::CreateImage { id, src, style }
            }
            4 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                let patch_val: Value<'_> = item.get(2)?;
                let patch = parse_style_patch_from_val(ctx, &patch_val)?;
                SceneOp::UpdateStyle { id, patch }
            }
            5 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                let text = item.get::<String>(2).unwrap_or_default();
                SceneOp::UpdateText { id, text }
            }
            6 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                let src = item.get::<String>(2).unwrap_or_default();
                SceneOp::UpdateImage { id, src }
            }
            7 => {
                let parent_id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "parentId")?;
                let child_id = js_to_u64(ctx, &item.get::<Value<'_>>(2)?, "childId")?;
                SceneOp::AppendChild {
                    parent_id,
                    child_id,
                }
            }
            8 => {
                let parent_id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "parentId")?;
                let child_id = js_to_u64(ctx, &item.get::<Value<'_>>(2)?, "childId")?;
                let before_id = js_to_u64(ctx, &item.get::<Value<'_>>(3)?, "beforeId")?;
                SceneOp::InsertBefore {
                    parent_id,
                    child_id,
                    before_id,
                }
            }
            9 => {
                let parent_id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "parentId")?;
                let child_id = js_to_u64(ctx, &item.get::<Value<'_>>(2)?, "childId")?;
                SceneOp::RemoveChild {
                    parent_id,
                    child_id,
                }
            }
            10 => {
                let id = js_to_u64(ctx, &item.get::<Value<'_>>(1)?, "id")?;
                SceneOp::DestroyNode { id }
            }
            other => {
                return Err(rquickjs::Exception::throw_type(
                    ctx,
                    &format!("unknown SceneOp code {other}"),
                ));
            }
        };
        out.push(op);
    }
    Ok(out)
}

fn parse_text_style_from_val(ctx: &Ctx<'_>, val: &Value<'_>) -> rquickjs::Result<TextStyle> {
    if val.is_undefined() || val.is_null() {
        return Ok(TextStyle::default());
    }
    let patch = parse_style_patch_from_val(ctx, val)?;
    let mut style = TextStyle::default();
    patch.apply_to(&mut style);
    Ok(style)
}

fn parse_style_patch_from_val(ctx: &Ctx<'_>, val: &Value<'_>) -> rquickjs::Result<StylePatch> {
    let mut patch = StylePatch::default();
    let Some(obj) = val.as_object() else {
        if val.is_undefined() || val.is_null() {
            return Ok(patch);
        }
        return Err(rquickjs::Exception::throw_type(
            ctx,
            "style must be an object",
        ));
    };

    let filter = Filter::new().string().enum_only();
    for entry in obj.own_props::<String, Value<'_>>(filter) {
        let (key, prop_val) = entry?;
        if !is_non_layout_style_key(&key) {
            patch.affects_layout = true;
        }
        let is_reset = prop_val.is_undefined() || prop_val.is_null();

        match key.as_str() {
            "display" => {
                patch.display = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "position" => {
                patch.position = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "flexDirection" => {
                patch.flex_direction = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "justifyContent" => {
                patch.justify_content = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "alignItems" => {
                patch.align_items = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "flexGrow" => {
                patch.flex_grow = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "flexShrink" => {
                patch.flex_shrink = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "width" => {
                patch.width = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_dimension(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "height" => {
                patch.height = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_dimension(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "top" => {
                patch.top = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "left" => {
                patch.left = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "right" => {
                patch.right = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "bottom" => {
                patch.bottom = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "padding" => {
                patch.padding = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "paddingHorizontal" => {
                patch.padding_horizontal = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "paddingVertical" => {
                patch.padding_vertical = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "gap" => {
                patch.gap = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "backgroundColor" => {
                patch.background_color = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_u32_color(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "borderRadius" => {
                patch.border_radius = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "borderWidth" => {
                patch.border_width = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "borderColor" => {
                patch.border_color = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_u32_color(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "overflow" => {
                patch.overflow = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "opacity" => {
                patch.opacity = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "scale" => {
                patch.scale = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "translateX" => {
                patch.translate_x = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "translateY" => {
                patch.translate_y = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "transitionMs" => {
                patch.transition_ms = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val)
                        .map(|v| v.max(0.0) as u32)
                        .map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "color" => {
                patch.color = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_u32_color(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "fontSize" => {
                patch.font_size = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "fontWeight" => {
                patch.font_weight = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_f32(&prop_val)
                        .map(|v| v.max(0.0) as u16)
                        .map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            "textAlign" => {
                patch.text_align = if is_reset {
                    PatchField::Reset
                } else {
                    js_to_string(&prop_val).map_or(PatchField::Unchanged, PatchField::Set)
                };
            }
            _ => {}
        }
    }

    Ok(patch)
}

#[allow(dead_code)]
fn _assert_view_style_fields(_: ViewStyle) {}

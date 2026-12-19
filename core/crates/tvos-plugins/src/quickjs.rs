use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use rquickjs::function::Rest;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Object, Runtime, Value};
use tvos_protocol::{guard_no_secrets, redact_secret_patterns};

use crate::error::PluginError;
use crate::types::{
    DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES, DEFAULT_PLUGIN_STACK_LIMIT_BYTES,
    DEFAULT_QUICKJS_TIMEOUT_MS, PluginFactBatch, PluginQuery,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickJsSandboxConfig {
    pub memory_limit_bytes: usize,
    pub stack_limit_bytes: usize,
    pub timeout_ms: u64,
}

impl Default for QuickJsSandboxConfig {
    fn default() -> Self {
        Self {
            memory_limit_bytes: DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES,
            stack_limit_bytes: DEFAULT_PLUGIN_STACK_LIMIT_BYTES,
            timeout_ms: DEFAULT_QUICKJS_TIMEOUT_MS,
        }
    }
}

struct DeadlineState {
    deadline: Mutex<Option<Instant>>,
    timed_out: AtomicBool,
}

impl DeadlineState {
    fn new() -> Self {
        Self {
            deadline: Mutex::new(None),
            timed_out: AtomicBool::new(false),
        }
    }

    fn arm(&self, timeout_ms: u64) {
        self.timed_out.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.deadline.lock() {
            *guard = Some(Instant::now() + Duration::from_millis(timeout_ms.max(1)));
        }
    }

    fn disarm(&self) {
        if let Ok(mut guard) = self.deadline.lock() {
            *guard = None;
        }
    }

    fn check_expired(&self) -> bool {
        if let Ok(guard) = self.deadline.lock()
            && let Some(dl) = *guard
            && Instant::now() >= dl
        {
            self.timed_out.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }
}

/// Isolated QuickJS Zero-UI plugin runtime (`16 MiB` RAM cap, stack limit, `500 ms` interrupt
/// timeout, frozen `globalThis.tvos` API without filesystem or process access).
pub struct QuickJsPluginSandbox {
    config: QuickJsSandboxConfig,
    deadline: Arc<DeadlineState>,
    logs: Arc<Mutex<Vec<String>>>,
    context: Context,
    runtime: Runtime,
}

impl QuickJsPluginSandbox {
    pub fn new(config: QuickJsSandboxConfig) -> Result<Self, PluginError> {
        let runtime =
            Runtime::new().map_err(|e| PluginError::QuickJs(format!("Runtime::new: {e}")))?;
        runtime.set_memory_limit(config.memory_limit_bytes);
        runtime.set_max_stack_size(config.stack_limit_bytes);

        let deadline = Arc::new(DeadlineState::new());
        let dl_cb = Arc::clone(&deadline);
        runtime.set_interrupt_handler(Some(Box::new(move || dl_cb.check_expired())));

        let context = Context::full(&runtime)
            .map_err(|e| PluginError::QuickJs(format!("Context::full: {e}")))?;

        let logs = Arc::new(Mutex::new(Vec::new()));
        install_plugin_api(&context, &config, &logs)?;

        Ok(Self {
            config,
            deadline,
            logs,
            context,
            runtime,
        })
    }

    pub fn config(&self) -> QuickJsSandboxConfig {
        self.config
    }

    pub fn logs(&self) -> Vec<String> {
        self.logs.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Loads and evaluates a plugin script inside the sandbox.
    pub fn load_script(&mut self, source: &str) -> Result<(), PluginError> {
        self.deadline.arm(self.config.timeout_ms);
        let res = self.context.with(|ctx| -> Result<(), PluginError> {
            ctx.eval::<(), _>(source)
                .catch(&ctx)
                .map_err(|e| self.classify_caught(&e))?;
            drain_jobs(&ctx, &self.deadline, self.config.timeout_ms)?;
            Ok(())
        });
        self.deadline.disarm();
        res
    }

    /// Evaluates a plugin script and queries its Zero-UI handler (`tvos.register` / `tvosHandle`).
    pub fn execute_query(&mut self, query: &PluginQuery) -> Result<PluginFactBatch, PluginError> {
        let query_json = serde_json::to_string(query)
            .map_err(|e| PluginError::QuickJs(format!("serialize PluginQuery: {e}")))?;

        self.deadline.arm(self.config.timeout_ms);
        let json_out = self.context.with(|ctx| -> Result<String, PluginError> {
            let query_val = ctx
                .json_parse(query_json)
                .catch(&ctx)
                .map_err(|e| self.classify_caught(&e))?;

            let globals = ctx.globals();
            let handler: Function<'_> = globals
                .get("__tvos_registered_handler")
                .ok()
                .filter(|v: &Value<'_>| v.is_function())
                .and_then(|v| v.into_function())
                .or_else(|| {
                    globals
                        .get::<_, Value<'_>>("tvosHandle")
                        .ok()
                        .and_then(|v| v.into_function())
                })
                .ok_or_else(|| {
                    PluginError::ProbeFailed(
                        "QuickJS plugin must call tvos.register(fn) or define globalThis.tvosHandle(query)"
                            .to_owned(),
                    )
                })?;

            let result_val: Value<'_> = handler
                .call((query_val,))
                .catch(&ctx)
                .map_err(|e| self.classify_caught(&e))?;

            drain_jobs(&ctx, &self.deadline, self.config.timeout_ms)?;

            let stringified = ctx
                .json_stringify(result_val)
                .catch(&ctx)
                .map_err(|e| self.classify_caught(&e))?
                .ok_or_else(|| {
                    PluginError::ProbeFailed(
                        "QuickJS plugin handler returned non-JSON value".to_owned(),
                    )
                })?;

            stringified
                .to_string()
                .map_err(|e| PluginError::QuickJs(format!("to_string: {e}")))
        });
        self.deadline.disarm();

        let raw_json = json_out?;
        let val: serde_json::Value = serde_json::from_str(&raw_json)
            .map_err(|e| PluginError::ProbeFailed(format!("invalid plugin JSON output: {e}")))?;
        guard_no_secrets(&val, "plugin.output")?;
        let batch: PluginFactBatch = serde_json::from_value(val).map_err(|e| {
            PluginError::ProbeFailed(format!("plugin output does not match PluginFactBatch: {e}"))
        })?;
        Ok(batch)
    }

    pub fn memory_usage_bytes(&self) -> usize {
        self.runtime.memory_usage().malloc_size.max(0) as usize
    }

    fn classify_caught(&self, err: &CaughtError<'_>) -> PluginError {
        if self.deadline.timed_out.load(Ordering::SeqCst) {
            return PluginError::Timeout {
                timeout_ms: self.config.timeout_ms,
            };
        }
        let msg = format_caught(err);
        let lower = msg.to_ascii_lowercase();
        if lower.contains("interrupted") {
            return PluginError::Timeout {
                timeout_ms: self.config.timeout_ms,
            };
        }
        if lower.contains("out of memory") || lower.contains("memory limit") {
            return PluginError::MemoryLimitExceeded;
        }
        PluginError::QuickJs(msg)
    }
}

fn drain_jobs(
    ctx: &Ctx<'_>,
    deadline: &DeadlineState,
    timeout_ms: u64,
) -> Result<(), PluginError> {
    ctx.drain_jobs().map_err(|job_err| {
        if deadline.timed_out.load(Ordering::SeqCst) {
            return PluginError::Timeout { timeout_ms };
        }
        let raw = match job_err.into_value(ctx) {
            Ok(v) => format!("{v:?}"),
            Err(e) => e.to_string(),
        };
        let lower = raw.to_ascii_lowercase();
        if lower.contains("interrupted") {
            PluginError::Timeout { timeout_ms }
        } else if lower.contains("out of memory") {
            PluginError::MemoryLimitExceeded
        } else {
            PluginError::QuickJs(redact_secret_patterns(&raw, None))
        }
    })
}

fn install_plugin_api(
    context: &Context,
    config: &QuickJsSandboxConfig,
    logs: &Arc<Mutex<Vec<String>>>,
) -> Result<(), PluginError> {
    context.with(|ctx| install_plugin_api_in_ctx(&ctx, config, logs))
}

fn install_plugin_api_in_ctx<'js>(
    ctx: &Ctx<'js>,
    config: &QuickJsSandboxConfig,
    logs: &Arc<Mutex<Vec<String>>>,
) -> Result<(), PluginError> {
    let globals = ctx.globals();
        globals
            .set("globalThis", globals.clone())
            .map_err(|e| PluginError::QuickJs(format!("set globalThis: {e}")))?;

        // Strip any non-sandbox host objects if present
        for name in [
            "window",
            "document",
            "process",
            "require",
            "fs",
            "os",
            "std",
            "fetch",
            "XMLHttpRequest",
            "__TVOS_HOST__",
        ] {
            let _ = globals.remove(name);
        }

        let tvos = Object::new(ctx.clone())
            .map_err(|e| PluginError::QuickJs(format!("new tvos: {e}")))?;
        tvos.set("pluginVersion", 1)
            .map_err(|e| PluginError::QuickJs(format!("set pluginVersion: {e}")))?;

        let modes = Object::new(ctx.clone())
            .map_err(|e| PluginError::QuickJs(format!("new modes: {e}")))?;
        modes
            .set("TV_ARCHIVE", "tv_archive")
            .map_err(|e| PluginError::QuickJs(format!("set mode: {e}")))?;
        modes
            .set("VOD_CINEMA", "vod_cinema")
            .map_err(|e| PluginError::QuickJs(format!("set mode: {e}")))?;
        modes
            .set("STREAMS_FEED", "streams_feed")
            .map_err(|e| PluginError::QuickJs(format!("set mode: {e}")))?;
        tvos.set("modes", modes)
            .map_err(|e| PluginError::QuickJs(format!("set modes: {e}")))?;

        let caps = Object::new(ctx.clone())
            .map_err(|e| PluginError::QuickJs(format!("new caps: {e}")))?;
        caps.set("maxMemoryBytes", config.memory_limit_bytes as f64)
            .map_err(|e| PluginError::QuickJs(format!("set maxMemoryBytes: {e}")))?;
        caps.set("timeoutMs", config.timeout_ms as f64)
            .map_err(|e| PluginError::QuickJs(format!("set timeoutMs: {e}")))?;
        tvos.set("caps", caps)
            .map_err(|e| PluginError::QuickJs(format!("set caps: {e}")))?;

        let log_sink = Arc::clone(logs);
        let log_fn = Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
                let mut parts = Vec::with_capacity(args.0.len());
                for val in &args.0 {
                    if let Some(s) = val.as_string().and_then(|js| js.to_string().ok()) {
                        parts.push(s);
                    } else if let Ok(Some(json)) = ctx.json_stringify(val.clone())
                        && let Ok(s) = json.to_string()
                    {
                        parts.push(s);
                    }
                }
                let safe = redact_secret_patterns(&parts.join(" "), None);
                tracing::debug!(target: "tvos_plugins::js", "{safe}");
                if let Ok(mut guard) = log_sink.lock()
                    && guard.len() < 128
                {
                    guard.push(safe);
                }
            },
        )
        .map_err(|e| PluginError::QuickJs(format!("new tvos.log: {e}")))?;
        tvos.set("log", log_fn)
            .map_err(|e| PluginError::QuickJs(format!("set tvos.log: {e}")))?;

        let register_fn = Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, handler: Function<'js>| -> rquickjs::Result<()> {
                ctx.globals().set("__tvos_registered_handler", handler)?;
                Ok(())
            },
        )
        .map_err(|e| PluginError::QuickJs(format!("new tvos.register: {e}")))?;
        tvos.set("register", register_fn)
            .map_err(|e| PluginError::QuickJs(format!("set tvos.register: {e}")))?;

        globals
            .set("tvos", tvos)
            .map_err(|e| PluginError::QuickJs(format!("set global tvos: {e}")))?;

        // Deep-freeze globalThis.tvos so plugin code cannot mutate host bindings
        ctx.eval::<(), _>(
            r#"
            (function() {
                Object.freeze(globalThis.tvos.modes);
                Object.freeze(globalThis.tvos.caps);
                Object.freeze(globalThis.tvos);
                Object.defineProperty(globalThis, 'tvos', {
                    value: globalThis.tvos,
                    writable: false,
                    configurable: false,
                    enumerable: true
                });
            })();
            "#,
        )
        .catch(ctx)
        .map_err(|e| PluginError::QuickJs(format_caught(&e)))?;

        Ok(())
}

fn format_caught(err: &CaughtError<'_>) -> String {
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

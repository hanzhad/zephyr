use std::sync::Arc;

use tvos_protocol::{guard_no_secrets, redact_secret_patterns};
use wasmi::{
    Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode,
};

use crate::error::PluginError;
use crate::host_fetch::{
    HostFetchBridge, HostFetchPolicy, HostFetchRequest, execute_guarded_fetch,
};
use crate::types::{
    DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES, DEFAULT_WASM_FUEL_CAP, PluginFactBatch, PluginQuery,
};

const MAX_OUTPUT_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_FETCH_REQ_JSON_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasmSandboxConfig {
    pub max_fuel: u64,
    pub memory_limit_bytes: usize,
}

impl Default for WasmSandboxConfig {
    fn default() -> Self {
        Self {
            max_fuel: DEFAULT_WASM_FUEL_CAP,
            memory_limit_bytes: DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES,
        }
    }
}

struct WasmHostState {
    limits: StoreLimits,
    query_json: Vec<u8>,
    output_json: Option<Vec<u8>>,
    logs: Vec<String>,
    fetch_bridge: Option<Arc<dyn HostFetchBridge>>,
    fetch_policy: HostFetchPolicy,
    fetch_count: usize,
}

/// Isolated `wasmi` WASM/WAT Zero-UI plugin sandbox (`1_000_000` fuel cap, `16 MiB` linear memory
/// limit, no WASI/filesystem/process imports).
pub struct WasmPluginSandbox {
    config: WasmSandboxConfig,
    engine: Engine,
}

impl WasmPluginSandbox {
    pub fn new(config: WasmSandboxConfig) -> Result<Self, PluginError> {
        let mut wasmi_cfg = Config::default();
        wasmi_cfg.consume_fuel(true);
        let engine = Engine::new(&wasmi_cfg);
        Ok(Self { config, engine })
    }

    pub fn config(&self) -> WasmSandboxConfig {
        self.config
    }

    /// Executes a `.wasm` binary or `.wat` text module against a `PluginQuery` and returns
    /// validated raw domain facts plus `(batch, fuel_consumed)`.
    pub fn execute_module(
        &self,
        module_bytes: &[u8],
        query: &PluginQuery,
    ) -> Result<(PluginFactBatch, u64), PluginError> {
        self.execute_module_with_fetch(module_bytes, query, None, None)
    }

    /// Executes a `.wasm`/`.wat` module with an optional `HostFetchBridge` and `HostFetchPolicy`.
    pub fn execute_module_with_fetch(
        &self,
        module_bytes: &[u8],
        query: &PluginQuery,
        fetch_bridge: Option<Arc<dyn HostFetchBridge>>,
        fetch_policy: Option<HostFetchPolicy>,
    ) -> Result<(PluginFactBatch, u64), PluginError> {
        let module = Module::new(&self.engine, module_bytes)
            .map_err(|e| PluginError::Wasm(format!("invalid WASM/WAT module: {e}")))?;

        let query_json = serde_json::to_vec(query)
            .map_err(|e| PluginError::Wasm(format!("serialize PluginQuery: {e}")))?;

        let limits = StoreLimitsBuilder::new()
            .memory_size(self.config.memory_limit_bytes)
            .instances(1)
            .memories(1)
            .tables(1)
            .trap_on_grow_failure(true)
            .build();

        let state = WasmHostState {
            limits,
            query_json,
            output_json: None,
            logs: Vec::new(),
            fetch_bridge,
            fetch_policy: fetch_policy.unwrap_or_default(),
            fetch_count: 0,
        };

        let mut store = Store::new(&self.engine, state);
        store.limiter(|st| &mut st.limits);
        store
            .set_fuel(self.config.max_fuel)
            .map_err(|e| PluginError::Wasm(format!("set_fuel: {e}")))?;

        let mut linker: Linker<WasmHostState> = Linker::new(&self.engine);
        link_tvos_host_fns(&mut linker)?;

        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| classify_wasmi_error(&e.to_string(), self.config.max_fuel))?;

        let run_fn = instance
            .get_typed_func::<(), i32>(&store, "tvos_run")
            .map_err(|e| {
                PluginError::Wasm(format!("missing required export `tvos_run() -> i32`: {e}"))
            })?;

        let rc = match run_fn.call(&mut store, ()) {
            Ok(code) => code,
            Err(err) => {
                if let Some(trap) = err.as_trap_code() {
                    if trap == TrapCode::OutOfFuel {
                        return Err(PluginError::FuelExhausted {
                            limit: self.config.max_fuel,
                        });
                    }
                    if trap == TrapCode::MemoryOutOfBounds {
                        return Err(PluginError::MemoryLimitExceeded);
                    }
                }
                return Err(classify_wasmi_error(&err.to_string(), self.config.max_fuel));
            }
        };

        if rc != 0 {
            return Err(PluginError::ProbeFailed(format!(
                "WASM plugin tvos_run returned non-zero status {rc}"
            )));
        }

        let remaining = store.get_fuel().unwrap_or(0);
        let consumed = self.config.max_fuel.saturating_sub(remaining);

        let raw_out = store.data().output_json.as_ref().ok_or_else(|| {
            PluginError::ProbeFailed("WASM plugin did not call tvos.emit_result".to_owned())
        })?;

        let val: serde_json::Value = serde_json::from_slice(raw_out).map_err(|e| {
            PluginError::ProbeFailed(format!("WASM plugin emitted invalid JSON: {e}"))
        })?;
        guard_no_secrets(&val, "plugin.output")?;
        let batch: PluginFactBatch = serde_json::from_value(val).map_err(|e| {
            PluginError::ProbeFailed(format!(
                "WASM plugin output does not match PluginFactBatch: {e}"
            ))
        })?;
        Ok((batch, consumed))
    }
}

fn link_tvos_host_fns(linker: &mut Linker<WasmHostState>) -> Result<(), PluginError> {
    linker
        .func_wrap(
            "tvos",
            "read_query",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, max_len: i32| -> i32 {
                if ptr < 0 || max_len < 0 {
                    return -1;
                }
                let q = caller.data().query_json.clone();
                if q.len() > max_len as usize {
                    return -2;
                }
                let Some(wasmi::Extern::Memory(mem)) = caller.get_export("memory") else {
                    return -3;
                };
                if mem.write(&mut caller, ptr as usize, &q).is_err() {
                    return -4;
                }
                q.len() as i32
            },
        )
        .map_err(|e| PluginError::Wasm(format!("link read_query: {e}")))?;

    linker
        .func_wrap(
            "tvos",
            "emit_result",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| -> i32 {
                if ptr < 0 || len <= 0 || (len as usize) > MAX_OUTPUT_JSON_BYTES {
                    return -1;
                }
                let Some(wasmi::Extern::Memory(mem)) = caller.get_export("memory") else {
                    return -2;
                };
                let mut buf = vec![0u8; len as usize];
                if mem.read(&caller, ptr as usize, &mut buf).is_err() {
                    return -3;
                }
                caller.data_mut().output_json = Some(buf);
                0
            },
        )
        .map_err(|e| PluginError::Wasm(format!("link emit_result: {e}")))?;

    linker
        .func_wrap(
            "tvos",
            "log",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| {
                if ptr < 0 || len <= 0 || (len as usize) > 4096 {
                    return;
                }
                let Some(wasmi::Extern::Memory(mem)) = caller.get_export("memory") else {
                    return;
                };
                let mut buf = vec![0u8; len as usize];
                if mem.read(&caller, ptr as usize, &mut buf).is_ok() {
                    let msg = String::from_utf8_lossy(&buf);
                    let safe = redact_secret_patterns(&msg, None);
                    let logs = &mut caller.data_mut().logs;
                    if logs.len() < 128 {
                        logs.push(safe);
                    }
                }
            },
        )
        .map_err(|e| PluginError::Wasm(format!("link log: {e}")))?;

    linker
        .func_wrap(
            "tvos",
            "host_fetch",
            |mut caller: Caller<'_, WasmHostState>, rp: i32, rl: i32, wp: i32, wl: i32| -> i32 {
                if rp < 0 || rl <= 0 || (rl as usize) > MAX_FETCH_REQ_JSON_BYTES || wp < 0 || wl < 0 {
                    return -1;
                }
                let Some(wasmi::Extern::Memory(mem)) = caller.get_export("memory") else { return -2; };
                let mut buf = vec![0u8; rl as usize];
                if mem.read(&caller, rp as usize, &mut buf).is_err() { return -3; }
                let Ok(req) = serde_json::from_slice::<HostFetchRequest>(&buf) else { return -4; };
                let (bridge, policy) = {
                    let st = caller.data_mut();
                    let Some(b) = st.fetch_bridge.clone() else { return -5; };
                    if st.fetch_count >= st.fetch_policy.max_requests { return -6; }
                    st.fetch_count += 1;
                    (b, st.fetch_policy.clone())
                };
                let Ok(resp) = execute_guarded_fetch(bridge.as_ref(), &req, &policy) else { return -7; };
                let Ok(out) = serde_json::to_vec(&resp) else { return -7; };
                if out.len() > wl as usize { return -8; }
                if mem.write(&mut caller, wp as usize, &out).is_err() { return -9; }
                out.len() as i32
            },
        )
        .map_err(|e| PluginError::Wasm(format!("link host_fetch: {e}")))?;

    Ok(())
}

fn classify_wasmi_error(msg: &str, max_fuel: u64) -> PluginError {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("fuel") {
        PluginError::FuelExhausted { limit: max_fuel }
    } else if lower.contains("resource limiter")
        || lower.contains("growth operation limited")
        || (lower.contains("memory")
            && (lower.contains("exceed") || lower.contains("grow") || lower.contains("limit")))
    {
        PluginError::MemoryLimitExceeded
    } else {
        PluginError::Wasm(redact_secret_patterns(msg, None))
    }
}

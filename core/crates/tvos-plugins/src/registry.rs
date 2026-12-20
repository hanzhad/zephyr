use std::collections::BTreeMap;
use std::sync::Arc;

use crate::check::validate_manifest_struct;
use crate::error::PluginError;
use crate::host_fetch::{HostFetchBridge, HostFetchPolicy};
use crate::quickjs::{QuickJsPluginSandbox, QuickJsSandboxConfig};
use crate::types::*;
use crate::wasm::{WasmPluginSandbox, WasmSandboxConfig};

struct Entry {
    manifest: PluginManifest,
    artifact: Vec<u8>,
    policy: HostFetchPolicy,
}

pub struct PluginRegistry {
    plugins: BTreeMap<String, Entry>,
    bridge: Option<Arc<dyn HostFetchBridge>>,
}

impl PluginRegistry {
    pub fn new(fetch_bridge: Option<Arc<dyn HostFetchBridge>>) -> Self {
        Self { plugins: BTreeMap::new(), bridge: fetch_bridge }
    }

    pub fn register(&mut self, manifest: PluginManifest, artifact: Vec<u8>) -> Result<(), PluginError> {
        validate_manifest_struct(&manifest)?;
        if self.plugins.contains_key(&manifest.id) {
            return Err(PluginError::InvalidManifest(format!("duplicate id `{}`", manifest.id)));
        }
        let policy = HostFetchPolicy::for_hosts(manifest.allowed_hosts.iter().cloned());
        self.plugins.insert(manifest.id.clone(), Entry { manifest, artifact, policy });
        Ok(())
    }

    pub fn unregister(&mut self, id: &str) -> bool { self.plugins.remove(id).is_some() }
    pub fn list(&self) -> Vec<&PluginManifest> { self.plugins.values().map(|p| &p.manifest).collect() }
    pub fn get(&self, id: &str) -> Option<&PluginManifest> { self.plugins.get(id).map(|p| &p.manifest) }
    pub fn policy_for(&self, id: &str) -> Option<&HostFetchPolicy> { self.plugins.get(id).map(|p| &p.policy) }

    pub fn invoke(&self, id: &str, query: &PluginQuery) -> Result<(PluginFactBatch, Option<u64>), PluginError> {
        let e = self.plugins.get(id).ok_or_else(|| PluginError::PluginNotFound(id.into()))?;
        if !e.manifest.modes.contains(&query.mode) {
            return Err(PluginError::InvalidZeroUiMode(format!("`{id}` lacks `{}`", query.mode.as_str())));
        }
        let mem = e.manifest.max_memory_bytes.unwrap_or(DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES);
        match e.manifest.runtime {
            PluginRuntimeKind::Wasm => {
                let cfg = WasmSandboxConfig { max_fuel: e.manifest.max_fuel.unwrap_or(DEFAULT_WASM_FUEL_CAP), memory_limit_bytes: mem };
                let (b, f) = WasmPluginSandbox::new(cfg)?
                    .execute_module_with_fetch(&e.artifact, query, self.bridge.clone(), Some(e.policy.clone()))?;
                Ok((b, Some(f)))
            }
            PluginRuntimeKind::Quickjs => {
                let script = std::str::from_utf8(&e.artifact).map_err(|err| PluginError::QuickJs(err.to_string()))?;
                let cfg = QuickJsSandboxConfig {
                    memory_limit_bytes: mem,
                    stack_limit_bytes: e.manifest.max_stack_bytes.unwrap_or(DEFAULT_PLUGIN_STACK_LIMIT_BYTES),
                    timeout_ms: e.manifest.timeout_ms.unwrap_or(DEFAULT_QUICKJS_TIMEOUT_MS),
                };
                let mut sb = QuickJsPluginSandbox::new(cfg)?;
                sb.load_script(script)?;
                Ok((sb.execute_query(query)?, None))
            }
        }
    }
}

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::error::PluginError;

pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 512 * 1024;
pub const DEFAULT_FETCH_TIMEOUT_MS: u64 = 5_000;
pub const MAX_HOST_FETCH_REQUESTS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFetchPolicy {
    pub allowed_hosts: Vec<String>,
    pub https_only: bool,
    pub max_response_bytes: usize,
    pub timeout_ms: u64,
    pub allowed_methods: Vec<String>,
    pub max_requests: usize,
}

impl Default for HostFetchPolicy {
    fn default() -> Self {
        Self {
            allowed_hosts: Vec::new(),
            https_only: true,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            timeout_ms: DEFAULT_FETCH_TIMEOUT_MS,
            allowed_methods: vec!["GET".into(), "HEAD".into()],
            max_requests: MAX_HOST_FETCH_REQUESTS,
        }
    }
}

impl HostFetchPolicy {
    pub fn for_hosts<I: IntoIterator<Item = S>, S: Into<String>>(hosts: I) -> Self {
        Self { allowed_hosts: hosts.into_iter().map(Into::into).collect(), ..Self::default() }
    }

    pub fn validate_request(&self, req: &HostFetchRequest) -> Result<Url, PluginError> {
        let m = req.method.trim();
        if m.is_empty() || !self.allowed_methods.iter().any(|a| a.eq_ignore_ascii_case(m)) {
            return Err(PluginError::HostFetchDenied(format!("method `{m}`")));
        }
        let url = Url::parse(&req.url).map_err(|e| PluginError::HostFetchDenied(e.to_string()))?;
        if (self.https_only && url.scheme() != "https") || !matches!(url.scheme(), "https" | "http") {
            return Err(PluginError::HostFetchDenied(format!("scheme `{}`", url.scheme())));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(PluginError::HostFetchDenied("userinfo".into()));
        }
        let host = url.host().ok_or_else(|| PluginError::HostFetchDenied("no host".into()))?;
        if is_ssrf_host(&host) { return Err(PluginError::HostFetchDenied(format!("SSRF `{host}`"))); }
        let norm = match &host {
            Host::Domain(d) => d.trim_end_matches('.').to_ascii_lowercase(),
            Host::Ipv4(ip) => ip.to_string(),
            Host::Ipv6(ip) => ip.to_string(),
        };
        if !self.allowed_hosts.iter().any(|p| host_matches(&norm, p)) {
            return Err(PluginError::HostFetchDenied(format!("host `{norm}`")));
        }
        for (k, v) in &req.headers {
            if k.trim().is_empty() || k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
                return Err(PluginError::InvalidHeader(k.clone()));
            }
        }
        Ok(url)
    }

    pub fn validate_response(&self, resp: &HostFetchResponse) -> Result<(), PluginError> {
        if resp.body.len() > self.max_response_bytes {
            return Err(PluginError::ResourceCapExceeded(format!("{}B > {}B", resp.body.len(), self.max_response_bytes)));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFetchRequest {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFetchResponse {
    pub status: u16,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

pub trait HostFetchBridge: Send + Sync {
    fn fetch(&self, req: &HostFetchRequest, policy: &HostFetchPolicy) -> Result<HostFetchResponse, PluginError>;
}

pub fn execute_guarded_fetch(
    bridge: &dyn HostFetchBridge,
    request: &HostFetchRequest,
    policy: &HostFetchPolicy,
) -> Result<HostFetchResponse, PluginError> {
    policy.validate_request(request)?;
    if policy.timeout_ms == 0 || request.timeout_ms == Some(0) {
        return Err(PluginError::ResourceCapExceeded("timeout_ms == 0".into()));
    }
    let mut req = request.clone();
    req.timeout_ms = Some(request.timeout_ms.map_or(policy.timeout_ms, |t| t.min(policy.timeout_ms)));
    let resp = bridge.fetch(&req, policy)?;
    policy.validate_response(&resp)?;
    Ok(resp)
}

#[derive(Default)]
struct MockState {
    responses: HashMap<String, HostFetchResponse>,
    timeouts: HashSet<String>,
    recorded: Vec<HostFetchRequest>,
}

#[derive(Default)]
pub struct MockHostFetchBridge(Mutex<MockState>);

impl MockHostFetchBridge {
    pub fn new() -> Self { Self::default() }
    pub fn insert_response(&self, url: impl Into<String>, resp: HostFetchResponse) {
        self.0.lock().expect("lock").responses.insert(url.into(), resp);
    }
    pub fn insert_timeout(&self, url: impl Into<String>) {
        self.0.lock().expect("lock").timeouts.insert(url.into());
    }
    pub fn recorded_requests(&self) -> Vec<HostFetchRequest> {
        self.0.lock().expect("lock").recorded.clone()
    }
}

impl HostFetchBridge for MockHostFetchBridge {
    fn fetch(&self, req: &HostFetchRequest, policy: &HostFetchPolicy) -> Result<HostFetchResponse, PluginError> {
        let mut st = self.0.lock().expect("lock");
        st.recorded.push(req.clone());
        if st.timeouts.contains(&req.url) {
            return Err(PluginError::Timeout { timeout_ms: req.timeout_ms.unwrap_or(policy.timeout_ms) });
        }
        st.responses.get(&req.url).cloned().ok_or_else(|| PluginError::HostFetchFailed(req.url.clone()))
    }
}

pub(crate) fn validate_allowed_host_pattern(pattern: &str) -> Result<(), PluginError> {
    let p = pattern.trim().trim_end_matches('.').to_ascii_lowercase();
    let host = p.strip_prefix("*.").unwrap_or(&p);
    if p.is_empty() || p.contains(['/', ':']) || p.chars().any(char::is_whitespace)
        || host.is_empty() || host.contains('*')
        || host.parse::<IpAddr>().is_ok_and(is_bad_ip) || is_bad_domain(host)
    {
        return Err(PluginError::InvalidManifest(format!("invalid allowed_hosts `{pattern}`")));
    }
    Ok(())
}

fn host_matches(norm: &str, pattern: &str) -> bool {
    let pat = pattern.trim().trim_end_matches('.').to_ascii_lowercase();
    match pat.strip_prefix("*.") {
        Some(s) => !s.is_empty() && norm.len() > s.len() + 1 && norm.ends_with(s) && norm.as_bytes()[norm.len() - s.len() - 1] == b'.',
        None => !pat.is_empty() && norm == pat,
    }
}

fn is_ssrf_host(host: &Host<&str>) -> bool {
    match host {
        Host::Ipv4(ip) => is_bad_v4(*ip),
        Host::Ipv6(ip) => is_bad_v6(*ip),
        Host::Domain(d) => {
            let n = d.trim_end_matches('.').to_ascii_lowercase();
            n.parse::<IpAddr>().map_or_else(|_| is_bad_domain(&n), is_bad_ip)
        }
    }
}

fn is_bad_domain(n: &str) -> bool {
    n == "localhost" || [".localhost", ".local", ".internal", ".home.arpa"].iter().any(|s| n.ends_with(s))
}

fn is_bad_ip(ip: IpAddr) -> bool {
    match ip { IpAddr::V4(v4) => is_bad_v4(v4), IpAddr::V6(v6) => is_bad_v6(v6) }
}

fn is_bad_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
        || ip.is_broadcast() || ip.is_multicast() || ip.is_documentation()
        || (o[0] == 100 && (o[1] & 0xc0) == 64) || o[0] >= 240
}

fn is_bad_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    ip.is_loopback() || ip.is_unspecified() || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
        || ip.to_ipv4_mapped().is_some_and(is_bad_v4)
}

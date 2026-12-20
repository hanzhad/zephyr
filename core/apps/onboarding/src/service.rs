use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngExt;
use regex::Regex;
use tvos_protocol::{
    ChipState, CoreEvent, ItemState, LocalizedText, OnboardingActionKind, OnboardingChip,
    OnboardingDoc, OnboardingFlow, OnboardingItem, OnboardingState, OnboardingStepDoc,
    SourceApp, YtKeyChecks, guard_no_secrets,
};

use crate::error::ServiceError;

pub const ONBOARDING_SCHEMA_VERSION: u8 = 1;
pub const YOUTUBE_SIGNIN_TTL_MS: i64 = 10 * 60 * 1000;
pub const SWEETTV_SIGNIN_TTL_MS: i64 = 6 * 60 * 60 * 1000;
pub const KEY_WIZARD_TTL_MS: i64 = 10 * 60 * 1000;
pub const RESULT_TTL_MS: i64 = 30 * 1000;

pub const YOUTUBE_ACTIVATE_BASE: &str = "https://www.youtube.com/activate?user_code=";
pub const SWEETTV_ADD_DEVICE_BASE: &str = "https://sweet.tv/addDevice?connectCode=";

pub fn is_google_api_key_valid(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let rx = RE.get_or_init(|| Regex::new(r"^AIza[0-9A-Za-z_-]{8,}$").expect("valid key regex"));
    rx.is_match(value.trim())
}

pub fn is_google_client_id_valid(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let rx = RE.get_or_init(|| {
        Regex::new(r"^[0-9]{6,}-[0-9a-zA-Z_-]+\.apps\.googleusercontent\.com$")
            .expect("valid client id regex")
    });
    rx.is_match(value.trim())
}

pub fn is_google_client_secret_valid(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let rx = RE.get_or_init(|| {
        Regex::new(r"^GOCSPX-[0-9A-Za-z_-]{6,}$").expect("valid client secret regex")
    });
    rx.is_match(value.trim())
}

/// Validates personal Google credentials locally and returns ONLY boolean flags (`YtKeyChecks`),
/// never echoing or storing any raw secret string.
pub fn validate_youtube_key_inputs(
    api_key: &str,
    client_id: &str,
    client_secret: &str,
) -> Result<YtKeyChecks, ServiceError> {
    let key = is_google_api_key_valid(api_key);
    let client_id_ok = is_google_client_id_valid(client_id);
    let secret = is_google_client_secret_valid(client_secret);

    if !key || !client_id_ok || !secret {
        return Err(ServiceError::InvalidArgument(
            "invalid Google API key, OAuth client ID, or client secret format".to_owned(),
        ));
    }

    Ok(YtKeyChecks {
        key,
        client_id: client_id_ok,
        secret,
    })
}

pub fn signin_ttl_ms(service: SourceApp) -> i64 {
    match service {
        SourceApp::Youtube => YOUTUBE_SIGNIN_TTL_MS,
        SourceApp::Sweettv => SWEETTV_SIGNIN_TTL_MS,
    }
}

pub fn service_slug(service: SourceApp) -> &'static str {
    match service {
        SourceApp::Youtube => "youtube",
        SourceApp::Sweettv => "sweettv",
    }
}

pub fn signin_link(service: SourceApp, code: &str) -> String {
    match service {
        SourceApp::Youtube => format!("{YOUTUBE_ACTIVATE_BASE}{code}"),
        SourceApp::Sweettv => format!("{SWEETTV_ADD_DEVICE_BASE}{code}"),
    }
}

pub fn guard_doc_no_secrets(doc: &OnboardingDoc) -> Result<(), ServiceError> {
    let val = serde_json::to_value(doc)
        .map_err(|e| ServiceError::Format(format!("serialize OnboardingDoc: {e}")))?;
    guard_no_secrets(&val, "onboarding_doc")?;
    Ok(())
}

pub fn onboarding_file_path(dir: &Path, service: SourceApp) -> PathBuf {
    dir.join(format!("{}.json", service_slug(service)))
}

/// Atomically writes an `OnboardingDoc` to `<dir>/<service>.json` after verifying `SecretRefused`.
pub fn write_onboarding_doc_atomic(
    dir: &Path,
    doc: &OnboardingDoc,
) -> Result<PathBuf, ServiceError> {
    guard_doc_no_secrets(doc)?;
    fs::create_dir_all(dir)?;

    let target = onboarding_file_path(dir, doc.service);
    let unique: u64 = rand::rng().random();
    let tmp = dir.join(format!(".{}.{unique:016x}.tmp", service_slug(doc.service)));
    let payload = serde_json::to_vec_pretty(doc)
        .map_err(|e| ServiceError::Format(format!("serialize OnboardingDoc: {e}")))?;

    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(&payload)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o644));
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(ServiceError::Io(err));
    }

    if let Err(err) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(ServiceError::Io(err));
    }

    Ok(target)
}

/// Reads an `OnboardingDoc` from `<dir>/<service>.json`, returning `None` if missing,
/// malformed, wrong schema version, or expired (`now_ms >= expires_ms`), and `Err(SecretRefused)`
/// if any secret pattern was injected into the file.
pub fn read_onboarding_doc(
    dir: &Path,
    service: SourceApp,
    now_ms: i64,
) -> Result<Option<OnboardingDoc>, ServiceError> {
    let path = onboarding_file_path(dir, service);
    let raw = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ServiceError::Io(e)),
    };

    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Ok(None);
    };
    guard_no_secrets(&val, "onboarding_doc")?;

    let Ok(mut doc) = serde_json::from_value::<OnboardingDoc>(val) else {
        return Ok(None);
    };
    if doc.v != ONBOARDING_SCHEMA_VERSION || doc.service != service {
        return Ok(None);
    }
    if now_ms >= doc.expires_ms {
        return Ok(None);
    }
    if !doc.steps.is_empty() && doc.step >= doc.steps.len() {
        doc.step = doc.steps.len().saturating_sub(1);
    }
    Ok(Some(doc))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingActionInput {
    pub service: SourceApp,
    pub flow: OnboardingFlow,
    pub action: OnboardingActionKind,
    pub step: Option<usize>,
    pub tick_id: Option<String>,
    pub checks: Option<YtKeyChecks>,
}

/// Manages device-code sign-in flows (`youtube` 10m TTL, `sweettv` 6h partner TTL) and the
/// YouTube 4-step Key Wizard using 0-based `step` and Unix ms `expiresMs` matching `tvos-client`.
pub struct OnboardingService {
    state_dir: Option<PathBuf>,
    inner: Mutex<OnboardingInner>,
}

struct OnboardingInner {
    docs: BTreeMap<SourceAppKey, OnboardingDoc>,
    yt_keys_configured: bool,
    code_seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SourceAppKey(u8);

impl From<SourceApp> for SourceAppKey {
    fn from(value: SourceApp) -> Self {
        match value {
            SourceApp::Sweettv => Self(0),
            SourceApp::Youtube => Self(1),
        }
    }
}

impl OnboardingService {
    pub fn new(state_dir: Option<PathBuf>) -> Self {
        Self::with_now_ms(state_dir, current_unix_ms())
    }

    pub fn with_now_ms(state_dir: Option<PathBuf>, now_ms: i64) -> Self {
        let mut docs = BTreeMap::new();
        let mut yt_keys_configured = false;

        if let Some(ref dir) = state_dir {
            for service in [SourceApp::Sweettv, SourceApp::Youtube] {
                match read_onboarding_doc(dir, service, now_ms) {
                    Ok(Some(doc)) => {
                        if doc.service == SourceApp::Youtube
                            && doc.flow == OnboardingFlow::Keys
                            && doc.state == OnboardingState::Done
                        {
                            yt_keys_configured = true;
                        }
                        docs.insert(SourceAppKey::from(service), doc);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        tracing::warn!(
                            ?service,
                            error = %err,
                            "discarding invalid or secret-bearing onboarding state file"
                        );
                    }
                }
            }
        }

        Self {
            state_dir,
            inner: Mutex::new(OnboardingInner {
                docs,
                yt_keys_configured,
                code_seq: 1,
            }),
        }
    }

    pub fn yt_keys_configured(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.yt_keys_configured)
            .unwrap_or(false)
    }

    pub fn active_docs(&self, now_ms: i64) -> Vec<OnboardingDoc> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        guard.docs.retain(|_, d| d.expires_ms > now_ms);
        guard.docs.values().cloned().collect()
    }

    pub fn onboarding_state_event(&self, now_ms: i64) -> CoreEvent {
        CoreEvent::OnboardingState {
            docs: self.active_docs(now_ms),
        }
    }

    /// Directly validates and persists an externally supplied `OnboardingDoc` (enforcing `SecretRefused`).
    pub fn publish_doc(&self, doc: OnboardingDoc) -> Result<CoreEvent, ServiceError> {
        guard_doc_no_secrets(&doc)?;
        if let Some(ref dir) = self.state_dir {
            write_onboarding_doc_atomic(dir, &doc)?;
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ServiceError::Service("onboarding lock poisoned".into()))?;
        guard.docs.insert(doc.service.into(), doc);
        Ok(CoreEvent::OnboardingState {
            docs: guard.docs.values().cloned().collect(),
        })
    }

    pub fn handle_action(
        &self,
        input: OnboardingActionInput,
        now_ms: i64,
    ) -> Result<CoreEvent, ServiceError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ServiceError::Service("onboarding lock poisoned".into()))?;

        let key = SourceAppKey::from(input.service);

        let doc = match (input.flow, input.action) {
            (OnboardingFlow::Signin, OnboardingActionKind::Start) => {
                let code = next_device_code(&mut guard.code_seq, input.service);
                build_signin_doc(input.service, &code, 0, OnboardingState::Active, now_ms)
            }
            (OnboardingFlow::Signin, OnboardingActionKind::Renew) => {
                let code = next_device_code(&mut guard.code_seq, input.service);
                let step = guard
                    .docs
                    .get(&key)
                    .filter(|d| d.flow == OnboardingFlow::Signin && d.state == OnboardingState::Active)
                    .map(|d| d.step)
                    .unwrap_or(0);
                build_signin_doc(input.service, &code, step, OnboardingState::Active, now_ms)
            }
            (OnboardingFlow::Signin, OnboardingActionKind::StepNext) => {
                let cur = guard.docs.get(&key).cloned().unwrap_or_else(|| {
                    let code = next_device_code(&mut guard.code_seq, input.service);
                    build_signin_doc(input.service, &code, 0, OnboardingState::Active, now_ms)
                });
                advance_doc_step(cur, input.step, now_ms)
            }
            (OnboardingFlow::Signin, OnboardingActionKind::Cancel) => {
                let mut cur = guard.docs.get(&key).cloned().unwrap_or_else(|| {
                    let code = next_device_code(&mut guard.code_seq, input.service);
                    build_signin_doc(input.service, &code, 0, OnboardingState::Cancelled, now_ms)
                });
                cur.state = OnboardingState::Cancelled;
                cur.expires_ms = now_ms + RESULT_TTL_MS;
                let (tv, phone) = match input.service {
                    SourceApp::Youtube => ("YouTube sign-in cancelled", "Вход в YouTube отменён"),
                    SourceApp::Sweettv => ("SWEET.TV sign-in cancelled", "Вход в SWEET.TV отменён"),
                };
                cur.title = LocalizedText {
                    tv: tv.to_owned(),
                    phone: phone.to_owned(),
                };
                cur
            }
            (OnboardingFlow::Keys, OnboardingActionKind::Start) => {
                if input.service != SourceApp::Youtube {
                    return Err(ServiceError::InvalidArgument(
                        "keys flow is only supported for youtube".to_owned(),
                    ));
                }
                build_youtube_keys_doc(
                    0,
                    OnboardingState::Active,
                    YtKeyChecks {
                        key: false,
                        client_id: false,
                        secret: false,
                    },
                    None,
                    now_ms,
                )
            }
            (OnboardingFlow::Keys, OnboardingActionKind::StepNext) => {
                let cur = guard.docs.get(&key).cloned().unwrap_or_else(|| {
                    build_youtube_keys_doc(
                        0,
                        OnboardingState::Active,
                        YtKeyChecks {
                            key: false,
                            client_id: false,
                            secret: false,
                        },
                        None,
                        now_ms,
                    )
                });
                advance_doc_step(cur, input.step, now_ms)
            }
            (OnboardingFlow::Keys, OnboardingActionKind::TickToggle) => {
                let tick_id = input.tick_id.as_deref().unwrap_or("").trim();
                let mut cur = guard.docs.get(&key).cloned().unwrap_or_else(|| {
                    build_youtube_keys_doc(
                        0,
                        OnboardingState::Active,
                        YtKeyChecks {
                            key: false,
                            client_id: false,
                            secret: false,
                        },
                        None,
                        now_ms,
                    )
                });
                if let Some(items) = cur.items.as_mut() {
                    for item in items.iter_mut() {
                        if item.id == tick_id {
                            item.s = match item.s {
                                ItemState::Ok => ItemState::Wait,
                                ItemState::Wait => ItemState::Ok,
                            };
                        }
                    }
                }
                cur.expires_ms = now_ms + KEY_WIZARD_TTL_MS;
                cur
            }
            (OnboardingFlow::Keys, OnboardingActionKind::KeysValidated) => {
                let checks = input.checks.ok_or_else(|| {
                    ServiceError::InvalidArgument("keys_validated requires boolean checks".into())
                })?;
                let all_ok = checks.key && checks.client_id && checks.secret;
                if all_ok {
                    guard.yt_keys_configured = true;
                    build_youtube_keys_doc(3, OnboardingState::Done, checks, None, now_ms)
                } else {
                    let warn = Some(LocalizedText {
                        tv: "Check API key, Client ID, and Client secret format on your phone."
                            .to_owned(),
                        phone: "Проверьте формат API key, Client ID и Client secret.".to_owned(),
                    });
                    build_youtube_keys_doc(2, OnboardingState::Active, checks, warn, now_ms)
                }
            }
            (OnboardingFlow::Keys, OnboardingActionKind::Cancel) => {
                let mut cur = guard.docs.get(&key).cloned().unwrap_or_else(|| {
                    build_youtube_keys_doc(
                        0,
                        OnboardingState::Cancelled,
                        YtKeyChecks {
                            key: false,
                            client_id: false,
                            secret: false,
                        },
                        None,
                        now_ms,
                    )
                });
                cur.state = OnboardingState::Cancelled;
                cur.expires_ms = now_ms + RESULT_TTL_MS;
                cur
            }
            (OnboardingFlow::Keys, OnboardingActionKind::Renew) => {
                let mut cur = guard.docs.get(&key).cloned().unwrap_or_else(|| {
                    build_youtube_keys_doc(
                        0,
                        OnboardingState::Active,
                        YtKeyChecks {
                            key: false,
                            client_id: false,
                            secret: false,
                        },
                        None,
                        now_ms,
                    )
                });
                cur.expires_ms = now_ms + KEY_WIZARD_TTL_MS;
                cur
            }
            (OnboardingFlow::Signin, OnboardingActionKind::TickToggle | OnboardingActionKind::KeysValidated) => {
                return Err(ServiceError::InvalidArgument(
                    "key wizard actions are not valid for signin flow".to_owned(),
                ));
            }
            (_, OnboardingActionKind::SignOut) => { guard.docs.remove(&key); return Ok(CoreEvent::OnboardingState { docs: guard.docs.values().cloned().collect() }); }
        };

        guard_doc_no_secrets(&doc)?;
        if let Some(ref dir) = self.state_dir {
            write_onboarding_doc_atomic(dir, &doc)?;
        }
        guard.docs.insert(key, doc);
        guard.docs.retain(|_, d| d.expires_ms > now_ms);

        Ok(CoreEvent::OnboardingState {
            docs: guard.docs.values().cloned().collect(),
        })
    }
}

fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn next_device_code(seq: &mut u64, service: SourceApp) -> String {
    let n = *seq;
    *seq = seq.wrapping_add(1);
    let mix = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut chars = [b'A'; 9];
    let mut x = mix;
    for ch in &mut chars {
        *ch = ALPHABET[(x as usize) % ALPHABET.len()];
        x >>= 5;
        if x == 0 {
            x = mix ^ 0x9E37_79B9_7F4A_7C15;
        }
    }
    let s = std::str::from_utf8(&chars).unwrap_or("KQX7MDP4W");
    match service {
        SourceApp::Youtube => format!("{}-{}-{}", &s[0..3], &s[3..6], &s[6..9]),
        SourceApp::Sweettv => format!("{}-{}", &s[0..4], &s[4..8]),
    }
}

fn build_chips(labels: &[&str], active_step: usize, state: OnboardingState) -> Vec<Vec<OnboardingChip>> {
    let row = labels
        .iter()
        .enumerate()
        .map(|(idx, &label)| {
            let s = if state == OnboardingState::Done || idx < active_step {
                ChipState::Done
            } else if idx == active_step {
                ChipState::Now
            } else {
                ChipState::Todo
            };
            OnboardingChip {
                t: label.to_owned(),
                s,
            }
        })
        .collect();
    vec![row]
}

fn build_signin_doc(
    service: SourceApp,
    code: &str,
    step: usize,
    state: OnboardingState,
    now_ms: i64,
) -> OnboardingDoc {
    let steps = match service {
        SourceApp::Youtube => vec![
            OnboardingStepDoc {
                id: "open".to_owned(),
                tv: "Sign-in page opened, code filled in".to_owned(),
                phone: "Страница входа открыта, код уже вписан".to_owned(),
            },
            OnboardingStepDoc {
                id: "account".to_owned(),
                tv: "Choose your Google account".to_owned(),
                phone: "Выберите аккаунт Google".to_owned(),
            },
            OnboardingStepDoc {
                id: "allow".to_owned(),
                tv: "Tap Allow — TV signs in automatically".to_owned(),
                phone: "Нажмите «Разрешить» — телевизор войдёт сам".to_owned(),
            },
        ],
        SourceApp::Sweettv => vec![
            OnboardingStepDoc {
                id: "open".to_owned(),
                tv: "Sign-in page opened, code filled in".to_owned(),
                phone: "Страница входа открыта, код уже вписан".to_owned(),
            },
            OnboardingStepDoc {
                id: "account".to_owned(),
                tv: "Sign in to your SWEET.TV account".to_owned(),
                phone: "Войдите в аккаунт SWEET.TV".to_owned(),
            },
            OnboardingStepDoc {
                id: "allow".to_owned(),
                tv: "Confirm adding this TV".to_owned(),
                phone: "Подтвердите добавление телевизора".to_owned(),
            },
        ],
    };

    let clamped_step = step.min(steps.len().saturating_sub(1));
    let (svc_name_en, svc_name_ru) = match service {
        SourceApp::Youtube => ("YouTube", "YouTube"),
        SourceApp::Sweettv => ("SWEET.TV", "SWEET.TV"),
    };
    let ttl = if state == OnboardingState::Active {
        signin_ttl_ms(service)
    } else {
        RESULT_TTL_MS
    };

    let title = match state {
        OnboardingState::Done => LocalizedText {
            tv: "Signed in".to_owned(),
            phone: "Вход выполнен".to_owned(),
        },
        OnboardingState::Cancelled => LocalizedText {
            tv: "Sign-in cancelled".to_owned(),
            phone: "Вход отменён".to_owned(),
        },
        OnboardingState::Failed => LocalizedText {
            tv: "Sign-in did not work".to_owned(),
            phone: "Войти не удалось".to_owned(),
        },
        OnboardingState::Active => LocalizedText {
            tv: "Continue on your phone".to_owned(),
            phone: format!("Войти в {svc_name_ru}"),
        },
    };

    let hint = if state == OnboardingState::Active {
        Some(LocalizedText {
            tv: "The Media Stick page on your phone already shows the next step. Nothing to type here.".to_owned(),
            phone: "ТВ попросил вход".to_owned(),
        })
    } else {
        None
    };

    let chips = build_chips(&["Open", "Account", "Allow"], clamped_step, state);

    OnboardingDoc {
        v: ONBOARDING_SCHEMA_VERSION,
        service,
        flow: OnboardingFlow::Signin,
        state,
        kicker: Some(LocalizedText {
            tv: format!("{svc_name_en} · sign in"),
            phone: format!("{svc_name_ru} · вход"),
        }),
        title,
        step: clamped_step,
        steps,
        code: (state == OnboardingState::Active).then(|| code.to_owned()),
        link: (state == OnboardingState::Active).then(|| signin_link(service, code)),
        hint,
        warn: None,
        chips: Some(chips),
        items: None,
        round: None,
        rounds: None,
        expires_ms: now_ms + ttl,
    }
}

fn build_youtube_keys_doc(
    step: usize,
    state: OnboardingState,
    checks: YtKeyChecks,
    warn: Option<LocalizedText>,
    now_ms: i64,
) -> OnboardingDoc {
    let steps = vec![
        OnboardingStepDoc {
            id: "project".to_owned(),
            tv: "Create Google Cloud project & enable YouTube Data API v3".to_owned(),
            phone: "Создайте проект Google Cloud и включите YouTube Data API v3".to_owned(),
        },
        OnboardingStepDoc {
            id: "api_key".to_owned(),
            tv: "Create personal API key".to_owned(),
            phone: "Создайте персональный API key".to_owned(),
        },
        OnboardingStepDoc {
            id: "oauth".to_owned(),
            tv: "Create OAuth Client ID and Client Secret".to_owned(),
            phone: "Создайте OAuth Client ID и Client Secret".to_owned(),
        },
        OnboardingStepDoc {
            id: "validate".to_owned(),
            tv: "Validate keys on phone (never stored in TV state)".to_owned(),
            phone: "Проверьте ключи на телефоне (не передаются в TV state)".to_owned(),
        },
    ];

    let clamped_step = step.min(steps.len().saturating_sub(1));
    let ttl = if state == OnboardingState::Active {
        KEY_WIZARD_TTL_MS
    } else {
        RESULT_TTL_MS
    };

    let items = vec![
        OnboardingItem {
            id: "key".to_owned(),
            label: "API key".to_owned(),
            s: if checks.key {
                ItemState::Ok
            } else {
                ItemState::Wait
            },
        },
        OnboardingItem {
            id: "client_id".to_owned(),
            label: "Client ID".to_owned(),
            s: if checks.client_id {
                ItemState::Ok
            } else {
                ItemState::Wait
            },
        },
        OnboardingItem {
            id: "secret".to_owned(),
            label: "Client secret".to_owned(),
            s: if checks.secret {
                ItemState::Ok
            } else {
                ItemState::Wait
            },
        },
    ];

    let chips = build_chips(
        &["Project", "API key", "OAuth", "Validate"],
        clamped_step,
        state,
    );

    OnboardingDoc {
        v: ONBOARDING_SCHEMA_VERSION,
        service: SourceApp::Youtube,
        flow: OnboardingFlow::Keys,
        state,
        kicker: Some(LocalizedText {
            tv: "YouTube · Google keys".to_owned(),
            phone: "YouTube · ключи Google".to_owned(),
        }),
        title: if state == OnboardingState::Done {
            LocalizedText {
                tv: "Google keys configured".to_owned(),
                phone: "Ключи Google настроены".to_owned(),
            }
        } else {
            LocalizedText {
                tv: "YouTube 4-step Key Wizard".to_owned(),
                phone: "Мастер ключей YouTube (4 шага)".to_owned(),
            }
        },
        step: clamped_step,
        steps,
        code: None,
        link: None,
        hint: Some(LocalizedText {
            tv: "Raw API keys and OAuth secrets are never transmitted or written to TV state."
                .to_owned(),
            phone: "Сырые ключи никогда не сохраняются в состоянии ТВ.".to_owned(),
        }),
        warn,
        chips: Some(chips),
        items: Some(items),
        round: None,
        rounds: None,
        expires_ms: now_ms + ttl,
    }
}

fn advance_doc_step(
    mut doc: OnboardingDoc,
    explicit_step: Option<usize>,
    now_ms: i64,
) -> OnboardingDoc {
    if doc.steps.is_empty() || doc.state != OnboardingState::Active {
        return doc;
    }
    let last_idx = doc.steps.len().saturating_sub(1);
    let next_step = match explicit_step {
        Some(s) => s,
        None => doc.step.saturating_add(1),
    };

    if next_step > last_idx || (explicit_step.is_none() && doc.step >= last_idx) {
        doc.step = last_idx;
        doc.state = OnboardingState::Done;
        doc.expires_ms = now_ms + RESULT_TTL_MS;
        doc.code = None;
        doc.link = None;
        doc.title = match doc.flow {
            OnboardingFlow::Signin => LocalizedText {
                tv: "Signed in".to_owned(),
                phone: "Вход выполнен".to_owned(),
            },
            OnboardingFlow::Keys => LocalizedText {
                tv: "Google keys configured".to_owned(),
                phone: "Ключи Google настроены".to_owned(),
            },
        };
    } else {
        doc.step = next_step.min(last_idx);
    }

    let labels: Vec<&str> = match doc.flow {
        OnboardingFlow::Signin => vec!["Open", "Account", "Allow"],
        OnboardingFlow::Keys => vec!["Project", "API key", "OAuth", "Validate"],
    };
    doc.chips = Some(build_chips(&labels, doc.step, doc.state));
    doc
}

#[derive(Clone, PartialEq, Eq)]
pub struct AuthTokenPair {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in_secs: i64,
}

impl fmt::Debug for AuthTokenPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AuthTokenPair {{ access_token: [REDACTED], refresh_token: [REDACTED], expires_in_secs: {} }}", self.expires_in_secs)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweetTvDeviceCode {
    pub connect_code: String,
    pub device_token: String,
    pub expires_in_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeDeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in_secs: i64,
    pub interval_secs: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct YouTubeApiCredentials {
    pub api_key: String,
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for YouTubeApiCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "YouTubeApiCredentials {{ api_key: [REDACTED], client_id: {:?}, client_secret: [REDACTED] }}", self.client_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollResult<T> {
    Pending,
    SlowDown,
    Authorized(T),
    Expired,
    Denied,
}

pub trait SweetTvAuthClient: Send + Sync {
    fn request_device_code(&self) -> Result<SweetTvDeviceCode, ServiceError>;
    fn poll_device_code(&self, device_token: &str) -> Result<PollResult<AuthTokenPair>, ServiceError>;
    fn refresh_token(&self, refresh_token: &str) -> Result<AuthTokenPair, ServiceError>;
}

pub trait YouTubeAuthClient: Send + Sync {
    fn request_device_code(&self, client_id: &str) -> Result<YouTubeDeviceCode, ServiceError>;
    fn poll_device_code(&self, client_id: &str, client_secret: &str, device_code: &str) -> Result<PollResult<AuthTokenPair>, ServiceError>;
    fn refresh_token(&self, client_id: &str, client_secret: &str, refresh_token: &str) -> Result<AuthTokenPair, ServiceError>;
}

pub trait AuthCredentialSink: Send + Sync {
    fn save_sweettv_tokens(&self, tokens: &AuthTokenPair, now_ms: i64) -> Result<(), ServiceError>;
    fn save_youtube_tokens(&self, tokens: &AuthTokenPair, now_ms: i64) -> Result<(), ServiceError>;
    fn save_youtube_credentials(&self, creds: &YouTubeApiCredentials) -> Result<(), ServiceError>;
    fn delete_service_tokens(&self, service: SourceApp) -> Result<(), ServiceError>;
}

pub struct FixtureSweetTvAuthClient {
    polls: Mutex<VecDeque<PollResult<AuthTokenPair>>>,
    refresh_seq: Mutex<u64>,
}

impl FixtureSweetTvAuthClient {
    pub fn with_polls(polls: Vec<PollResult<AuthTokenPair>>) -> Self {
        Self { polls: Mutex::new(polls.into()), refresh_seq: Mutex::new(1) }
    }

    pub fn default_fixture() -> Self {
        Self::with_polls(vec![
            PollResult::Pending,
            PollResult::Authorized(AuthTokenPair {
                access_token: "sw_fixture_access_1".into(),
                refresh_token: "sw_fixture_refresh_1".into(),
                expires_in_secs: 3600,
            }),
        ])
    }
}

impl SweetTvAuthClient for FixtureSweetTvAuthClient {
    fn request_device_code(&self) -> Result<SweetTvDeviceCode, ServiceError> {
        Ok(SweetTvDeviceCode {
            connect_code: "SWTV-4829".into(),
            device_token: "sw_dev_tok_fixture".into(),
            expires_in_secs: SWEETTV_SIGNIN_TTL_MS / 1000,
        })
    }

    fn poll_device_code(&self, device_token: &str) -> Result<PollResult<AuthTokenPair>, ServiceError> {
        if device_token.trim().is_empty() {
            return Err(ServiceError::InvalidArgument("empty device_token".into()));
        }
        let mut q = self.polls.lock().map_err(|_| ServiceError::Service("lock poisoned".into()))?;
        Ok(q.pop_front().unwrap_or(PollResult::Pending))
    }

    fn refresh_token(&self, refresh_token: &str) -> Result<AuthTokenPair, ServiceError> {
        if refresh_token.trim().is_empty() {
            return Err(ServiceError::InvalidArgument("empty refresh_token".into()));
        }
        let mut seq = self.refresh_seq.lock().map_err(|_| ServiceError::Service("lock poisoned".into()))?;
        let n = *seq;
        *seq += 1;
        Ok(AuthTokenPair {
            access_token: format!("sw_fixture_refreshed_access_{n}"),
            refresh_token: format!("sw_fixture_refreshed_refresh_{n}"),
            expires_in_secs: 3600,
        })
    }
}

pub struct FixtureYouTubeAuthClient {
    polls: Mutex<VecDeque<PollResult<AuthTokenPair>>>,
    refresh_seq: Mutex<u64>,
}

impl FixtureYouTubeAuthClient {
    pub fn with_polls(polls: Vec<PollResult<AuthTokenPair>>) -> Self {
        Self { polls: Mutex::new(polls.into()), refresh_seq: Mutex::new(1) }
    }

    pub fn default_fixture() -> Self {
        Self::with_polls(vec![
            PollResult::Pending,
            PollResult::SlowDown,
            PollResult::Authorized(AuthTokenPair {
                access_token: "yt_fixture_access_1".into(),
                refresh_token: "yt_fixture_refresh_1".into(),
                expires_in_secs: 3600,
            }),
        ])
    }
}

impl YouTubeAuthClient for FixtureYouTubeAuthClient {
    fn request_device_code(&self, client_id: &str) -> Result<YouTubeDeviceCode, ServiceError> {
        if !is_google_client_id_valid(client_id) {
            return Err(ServiceError::InvalidArgument("invalid Google client_id".into()));
        }
        Ok(YouTubeDeviceCode {
            device_code: "yt_dev_code_fixture".into(),
            user_code: "KQX-7MD-P4W".into(),
            verification_url: "https://www.youtube.com/activate".into(),
            expires_in_secs: YOUTUBE_SIGNIN_TTL_MS / 1000,
            interval_secs: 5,
        })
    }

    fn poll_device_code(&self, client_id: &str, client_secret: &str, device_code: &str) -> Result<PollResult<AuthTokenPair>, ServiceError> {
        if !is_google_client_id_valid(client_id) || !is_google_client_secret_valid(client_secret) || device_code.trim().is_empty() {
            return Err(ServiceError::InvalidArgument("invalid YouTube poll parameters".into()));
        }
        let mut q = self.polls.lock().map_err(|_| ServiceError::Service("lock poisoned".into()))?;
        Ok(q.pop_front().unwrap_or(PollResult::Pending))
    }

    fn refresh_token(&self, client_id: &str, client_secret: &str, refresh_token: &str) -> Result<AuthTokenPair, ServiceError> {
        if !is_google_client_id_valid(client_id) || !is_google_client_secret_valid(client_secret) || refresh_token.trim().is_empty() {
            return Err(ServiceError::InvalidArgument("invalid YouTube refresh parameters".into()));
        }
        let mut seq = self.refresh_seq.lock().map_err(|_| ServiceError::Service("lock poisoned".into()))?;
        let n = *seq;
        *seq += 1;
        Ok(AuthTokenPair {
            access_token: format!("yt_fixture_refreshed_access_{n}"),
            refresh_token: refresh_token.to_owned(),
            expires_in_secs: 3600,
        })
    }
}

impl OnboardingService {
    fn finish_signin_poll(
        &self,
        service: SourceApp,
        poll: PollResult<AuthTokenPair>,
        sink: &dyn AuthCredentialSink,
        now_ms: i64,
    ) -> Result<PollResult<OnboardingDoc>, ServiceError> {
        match poll {
            PollResult::Pending => Ok(PollResult::Pending),
            PollResult::SlowDown => Ok(PollResult::SlowDown),
            PollResult::Authorized(tokens) => {
                match service {
                    SourceApp::Sweettv => sink.save_sweettv_tokens(&tokens, now_ms)?,
                    SourceApp::Youtube => sink.save_youtube_tokens(&tokens, now_ms)?,
                }
                let mut doc = build_signin_doc(service, "", 2, OnboardingState::Done, now_ms);
                doc.code = None;
                doc.link = None;
                self.publish_doc(doc.clone())?;
                Ok(PollResult::Authorized(doc))
            }
            PollResult::Expired | PollResult::Denied => {
                let mut doc = build_signin_doc(service, "", 0, OnboardingState::Failed, now_ms);
                doc.code = None;
                doc.link = None;
                self.publish_doc(doc)?;
                Ok(if matches!(poll, PollResult::Expired) { PollResult::Expired } else { PollResult::Denied })
            }
        }
    }

    pub fn start_sweettv_signin(&self, client: &dyn SweetTvAuthClient, now_ms: i64) -> Result<(OnboardingDoc, String), ServiceError> {
        let dc = client.request_device_code()?;
        let mut doc = build_signin_doc(SourceApp::Sweettv, &dc.connect_code, 0, OnboardingState::Active, now_ms);
        doc.expires_ms = now_ms + dc.expires_in_secs.saturating_mul(1000);
        self.publish_doc(doc.clone())?;
        Ok((doc, dc.device_token))
    }

    pub fn poll_sweettv_signin(&self, client: &dyn SweetTvAuthClient, device_token: &str, sink: &dyn AuthCredentialSink, now_ms: i64) -> Result<PollResult<OnboardingDoc>, ServiceError> {
        let poll = client.poll_device_code(device_token)?;
        self.finish_signin_poll(SourceApp::Sweettv, poll, sink, now_ms)
    }

    pub fn refresh_sweettv_token(&self, client: &dyn SweetTvAuthClient, refresh_token: &str, sink: &dyn AuthCredentialSink, now_ms: i64) -> Result<AuthTokenPair, ServiceError> {
        let tokens = client.refresh_token(refresh_token)?;
        sink.save_sweettv_tokens(&tokens, now_ms)?;
        Ok(tokens)
    }

    pub fn start_youtube_signin(&self, client: &dyn YouTubeAuthClient, client_id: &str, now_ms: i64) -> Result<(OnboardingDoc, YouTubeDeviceCode), ServiceError> {
        let dc = client.request_device_code(client_id)?;
        let mut doc = build_signin_doc(SourceApp::Youtube, &dc.user_code, 0, OnboardingState::Active, now_ms);
        doc.link = Some(format!("{}?user_code={}", dc.verification_url, dc.user_code));
        doc.expires_ms = now_ms + dc.expires_in_secs.saturating_mul(1000);
        self.publish_doc(doc.clone())?;
        Ok((doc, dc))
    }

    pub fn poll_youtube_signin(&self, client: &dyn YouTubeAuthClient, creds: &YouTubeApiCredentials, device_code: &str, sink: &dyn AuthCredentialSink, now_ms: i64) -> Result<PollResult<OnboardingDoc>, ServiceError> {
        let poll = client.poll_device_code(&creds.client_id, &creds.client_secret, device_code)?;
        self.finish_signin_poll(SourceApp::Youtube, poll, sink, now_ms)
    }

    pub fn refresh_youtube_token(&self, client: &dyn YouTubeAuthClient, creds: &YouTubeApiCredentials, refresh_token: &str, sink: &dyn AuthCredentialSink, now_ms: i64) -> Result<AuthTokenPair, ServiceError> {
        let tokens = client.refresh_token(&creds.client_id, &creds.client_secret, refresh_token)?;
        sink.save_youtube_tokens(&tokens, now_ms)?;
        Ok(tokens)
    }

    pub fn save_youtube_credentials(&self, creds: &YouTubeApiCredentials, sink: &dyn AuthCredentialSink, now_ms: i64) -> Result<CoreEvent, ServiceError> {
        let checks = validate_youtube_key_inputs(&creds.api_key, &creds.client_id, &creds.client_secret)?;
        sink.save_youtube_credentials(creds)?;
        let doc = build_youtube_keys_doc(3, OnboardingState::Done, checks, None, now_ms);
        guard_doc_no_secrets(&doc)?;
        if let Some(ref dir) = self.state_dir {
            write_onboarding_doc_atomic(dir, &doc)?;
        }
        let mut guard = self.inner.lock().map_err(|_| ServiceError::Service("onboarding lock poisoned".into()))?;
        guard.yt_keys_configured = true;
        guard.docs.insert(SourceAppKey::from(SourceApp::Youtube), doc);
        Ok(CoreEvent::OnboardingState { docs: guard.docs.values().cloned().collect() })
    }

    pub fn sign_out(&self, service: SourceApp, sink: &dyn AuthCredentialSink, now_ms: i64) -> Result<CoreEvent, ServiceError> {
        sink.delete_service_tokens(service)?;
        if let Some(ref dir) = self.state_dir {
            let path = onboarding_file_path(dir, service);
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(ServiceError::Io(e));
            }
        }
        let mut guard = self.inner.lock().map_err(|_| ServiceError::Service("onboarding lock poisoned".into()))?;
        guard.docs.remove(&SourceAppKey::from(service));
        guard.docs.retain(|_, d| d.expires_ms > now_ms);
        Ok(CoreEvent::OnboardingState { docs: guard.docs.values().cloned().collect() })
    }
}

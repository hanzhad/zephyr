use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LocaleCode {
    #[default]
    Ru,
    Uk,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    #[default]
    Idle,
    Live,
    Archive,
    Vod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlaybackSpeed {
    #[default]
    X1,
    X1_25,
    X1_5,
    X2,
}

impl PlaybackSpeed {
    pub const fn as_f64(self) -> f64 {
        match self {
            Self::X1 => 1.0,
            Self::X1_25 => 1.25,
            Self::X1_5 => 1.5,
            Self::X2 => 2.0,
        }
    }

    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        if (value - 1.0).abs() < 1e-9 {
            Some(Self::X1)
        } else if (value - 1.25).abs() < 1e-9 {
            Some(Self::X1_25)
        } else if (value - 1.5).abs() < 1e-9 {
            Some(Self::X1_5)
        } else if (value - 2.0).abs() < 1e-9 {
            Some(Self::X2)
        } else {
            None
        }
    }
}

impl Serialize for PlaybackSpeed {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::X1 => serializer.serialize_u64(1),
            Self::X1_25 => serializer.serialize_f64(1.25),
            Self::X1_5 => serializer.serialize_f64(1.5),
            Self::X2 => serializer.serialize_u64(2),
        }
    }
}

impl<'de> Deserialize<'de> for PlaybackSpeed {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct SpeedVisitor;
        impl<'de> Visitor<'de> for SpeedVisitor {
            type Value = PlaybackSpeed;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("one of 1, 1.25, 1.5, or 2")
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                match v {
                    1 => Ok(PlaybackSpeed::X1),
                    2 => Ok(PlaybackSpeed::X2),
                    _ => Err(E::custom(format!("invalid playback speed: {v}"))),
                }
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                match v {
                    1 => Ok(PlaybackSpeed::X1),
                    2 => Ok(PlaybackSpeed::X2),
                    _ => Err(E::custom(format!("invalid playback speed: {v}"))),
                }
            }

            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                PlaybackSpeed::from_f64(v)
                    .ok_or_else(|| E::custom(format!("invalid playback speed: {v}")))
            }
        }
        deserializer.deserialize_any(SpeedVisitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AbrCap {
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    #[default]
    P1080,
    #[serde(rename = "unlimited")]
    Unlimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CastOwner {
    #[default]
    Shell,
    Airplay,
    Miracast,
    Webapp,
    Standby,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AudioOutput {
    #[default]
    Hdmi,
    Headphones,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CecPowerState {
    On,
    Standby,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceApp {
    Sweettv,
    Youtube,
}

impl SourceApp {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sweettv => "sweettv",
            Self::Youtube => "youtube",
        }
    }

    pub const fn default_tv() -> Self {
        Self::Sweettv
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TimelineWindow {
    pub min_seek_ms: i64,
    pub max_seek_ms: i64,
    pub seekable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSnapshot {
    pub server_time_ms: i64,
    pub last_ack_tx_id: u64,
    pub mode: PlaybackMode,
    pub channel_id: Option<String>,
    pub content_id: Option<String>,
    pub paused: bool,
    pub speed: f64,
    pub position_ms: i64,
    pub buffered_ahead_ms: i64,
    pub window: TimelineWindow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app: Option<SourceApp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abr_cap: Option<AbrCap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drm_protected: Option<bool>,
}

impl PlayerSnapshot {
    pub fn idle(now_ms: i64) -> Self {
        Self {
            server_time_ms: now_ms,
            last_ack_tx_id: 0,
            mode: PlaybackMode::Idle,
            channel_id: None,
            content_id: None,
            paused: false,
            speed: 1.0,
            position_ms: 0,
            buffered_ahead_ms: 0,
            window: TimelineWindow::default(),
            source_app: None,
            program_id: None,
            episode_id: None,
            title: None,
            poster_uri: None,
            volume: None,
            muted: None,
            abr_cap: None,
            drm_protected: None,
        }
    }

    /// Enforce monotonic `lastAckTxId` and `serverTimeMs` on acknowledged commands.
    pub fn ack_tx(&mut self, tx_id: u64, now_ms: i64) {
        self.last_ack_tx_id = self.last_ack_tx_id.max(tx_id);
        self.server_time_ms = self.server_time_ms.max(now_ms);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSummary {
    pub id: String,
    pub number: u32,
    pub title: String,
    pub logo_uri: String,
    pub archive_hours: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourite: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpgProgram {
    pub id: String,
    pub channel_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_archive: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VodKind {
    Movie,
    Series,
    ShowTv,
    ShowVod,
    YoutubeVideo,
    YoutubePlaylist,
    YoutubeChannel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VodEpisode {
    pub id: String,
    pub number: u32,
    pub title: String,
    pub duration_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming_soon: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VodSeason {
    pub number: u32,
    pub title: String,
    pub episodes: Vec<VodEpisode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VodCatalogItem {
    pub id: String,
    pub kind: VodKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub poster_uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_live: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourite: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seasons: Option<Vec<VodSeason>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavStackEntry {
    pub key: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaRefKind {
    Channel,
    Archive,
    Vod,
    Youtube,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRef {
    pub kind: MediaRefKind,
    pub id: String,
    pub position_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickResumeCapsule {
    pub app_id: SourceApp,
    pub section: String,
    pub filter: String,
    pub focus_key: String,
    pub scroll_index: u32,
    pub nav_stack: Vec<NavStackEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_ref: Option<MediaRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_uri: Option<String>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalizedText {
    pub tv: String,
    pub phone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingStepDoc {
    pub id: String,
    pub tv: String,
    pub phone: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnboardingFlow {
    Signin,
    Keys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnboardingState {
    Active,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChipState {
    Done,
    Now,
    Todo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingChip {
    pub t: String,
    pub s: ChipState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemState {
    Ok,
    Wait,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingItem {
    pub id: String,
    pub label: String,
    pub s: ItemState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDoc {
    pub v: u8,
    pub service: SourceApp,
    pub flow: OnboardingFlow,
    pub state: OnboardingState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kicker: Option<LocalizedText>,
    pub title: LocalizedText,
    pub step: usize,
    pub steps: Vec<OnboardingStepDoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<LocalizedText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn: Option<LocalizedText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chips: Option<Vec<Vec<OnboardingChip>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<OnboardingItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
    pub expires_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebAppName {
    Netflix,
    Disney,
    Prime,
    Max,
}

impl WebAppName {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Netflix => "netflix",
            Self::Disney => "disney",
            Self::Prime => "prime",
            Self::Max => "max",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CastStateSnapshot {
    pub owner: CastOwner,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<WebAppName>,
    pub since_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumePosition {
    pub position_ms: i64,
    pub duration_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum YtHasChannel {
    Yes,
    No,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NetworkKind {
    #[default]
    Wifi,
    Ethernet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SystemStateSnapshot {
    pub lang: LocaleCode,
    pub audio_out: AudioOutput,
    pub cec_state: CecPowerState,
    pub quality_cap: AbrCap,
    pub favourites: Vec<String>,
    pub resume_positions: BTreeMap<String, ResumePosition>,
    pub yt_keys_configured: bool,
    pub yt_signed_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yt_profiles: Option<Vec<YtProfile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_yt_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yt_has_channel: Option<YtHasChannel>,
    pub sweettv_signed_in: bool,
    pub device_ip: String,
    pub network_kind: NetworkKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CommandErrorCode {
    StreamUnavailable,
    OutOfWindow,
    DrmFailed,
    InvalidCommand,
    CecUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogMetaOption {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoreEvent {
    #[serde(rename_all = "camelCase")]
    Welcome {
        protocol_version: u8,
        player: PlayerSnapshot,
        channels: Vec<ChannelSummary>,
    },
    #[serde(rename_all = "camelCase")]
    PlayerState { player: PlayerSnapshot },
    #[serde(rename_all = "camelCase")]
    EpgSlice {
        channel_id: String,
        programs: Vec<EpgProgram>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stale: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revalidating: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fetched_at_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    CommandError {
        tx_id: u64,
        code: CommandErrorCode,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    CatalogSlice {
        source: SourceApp,
        section: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder_id: Option<String>,
        items: Vec<VodCatalogItem>,
        total: usize,
        offset: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        genres: Option<Vec<CatalogMetaOption>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sort_modes: Option<Vec<CatalogMetaOption>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        categories: Option<Vec<CatalogMetaOption>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sort: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stale: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revalidating: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fetched_at_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    QuickResumeList { capsules: Vec<QuickResumeCapsule> },
    #[serde(rename_all = "camelCase")]
    CastState { cast: CastStateSnapshot },
    #[serde(rename_all = "camelCase")]
    OnboardingState { docs: Vec<OnboardingDoc> },
    #[serde(rename_all = "camelCase")]
    SystemState { system: SystemStateSnapshot },
    #[serde(rename_all = "camelCase")]
    VodDetail {
        tx_id: u64,
        app_id: SourceApp,
        item: VodCatalogItem,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stale: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revalidating: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fetched_at_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    TextInput {
        tx_id: u64,
        text: String,
        submit: bool,
    },
}

impl CoreEvent {
    pub fn welcome(player: PlayerSnapshot, channels: Vec<ChannelSummary>) -> Self {
        Self::Welcome {
            protocol_version: 1,
            player,
            channels,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NavigationKey {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    Home,
    PlayPause,
    Mute,
    Menu,
    Info,
    Prev,
    Next,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreviewFps {
    Fps10,
    Fps15,
}

impl PreviewFps {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Fps10 => 10,
            Self::Fps15 => 15,
        }
    }
}

impl Serialize for PreviewFps {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u8(self.as_u8())
    }
}

impl<'de> Deserialize<'de> for PreviewFps {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = u64::deserialize(deserializer)?;
        match v {
            10 => Ok(Self::Fps10),
            15 => Ok(Self::Fps15),
            _ => Err(de::Error::custom(format!("invalid preview fps: {v}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentSource {
    Vod,
    Youtube,
}

impl ContentSource {
    pub const fn default_app(self) -> SourceApp {
        match self {
            Self::Vod => SourceApp::Sweettv,
            Self::Youtube => SourceApp::Youtube,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepDirection {
    Prev,
    Next,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    Video,
    Channel,
    Playlist,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CastControlAction {
    LaunchWebapp,
    ReturnShell,
    StopCast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CecControlAction {
    Standby,
    Wake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingActionKind {
    Start,
    Cancel,
    Renew,
    StepNext,
    TickToggle,
    KeysValidated,
    #[serde(rename = "sign_out")] SignOut,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingCredentials { pub api_key: String, pub client_id: String, pub client_secret: String }

impl std::fmt::Debug for OnboardingCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnboardingCredentials([REDACTED])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtKeyChecks {
    pub key: bool,
    pub client_id: bool,
    pub secret: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MockFaultKind {
    NextCommandError,
    LatencyMs,
    Clear,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ClientCommand {
    #[serde(rename_all = "camelCase")]
    PlayChannel {
        tx_id: u64,
        channel_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_timestamp_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    SeekTo { tx_id: u64, target_ms: i64 },
    #[serde(rename_all = "camelCase")]
    SetPaused { tx_id: u64, paused: bool },
    #[serde(rename_all = "camelCase")]
    SetSpeed { tx_id: u64, speed: PlaybackSpeed },
    #[serde(rename_all = "camelCase")]
    SubscribeEpg {
        channel_ids: Vec<String>,
        from_ms: i64,
        to_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    KeyInput { key: NavigationKey, repeat: bool },
    #[serde(rename_all = "camelCase")]
    SetPreviewStream {
        enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fps: Option<PreviewFps>,
    },
    #[serde(rename_all = "camelCase")]
    PlayContent {
        tx_id: u64,
        source: ContentSource,
        content_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        episode_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_offset_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    StepProgram {
        tx_id: u64,
        direction: StepDirection,
    },
    #[serde(rename_all = "camelCase")]
    StopPlayback { tx_id: u64 },
    #[serde(rename_all = "camelCase")]
    SetVolume {
        tx_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        muted: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    ToggleFavourite { tx_id: u64, fav_key: String },
    #[serde(rename_all = "camelCase")]
    SaveQuickResume { capsule: QuickResumeCapsule },
    #[serde(rename_all = "camelCase")]
    LoadCatalog {
        source: SourceApp,
        section: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sort: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        search_kind: Option<SearchKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    CastControl {
        tx_id: u64,
        action: CastControlAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_name: Option<WebAppName>,
    },
    #[serde(rename_all = "camelCase")]
    CecControl {
        tx_id: u64,
        action: CecControlAction,
    },
    #[serde(rename_all = "camelCase")]
    OnboardingAction {
        tx_id: u64,
        service: SourceApp,
        flow: OnboardingFlow,
        action: OnboardingActionKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tick_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checks: Option<YtKeyChecks>,
        #[serde(default)] credentials: Option<OnboardingCredentials>,
    },
    #[serde(rename_all = "camelCase")]
    SetSystemPref {
        tx_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lang: Option<LocaleCode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio_out: Option<AudioOutput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quality_cap: Option<AbrCap>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active_yt_profile_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    InjectMockFault {
        fault: MockFaultKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<CommandErrorCode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latency_ms: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    MockSimulateCast {
        owner: CastOwner,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_name: Option<WebAppName>,
    },
    #[serde(rename_all = "camelCase")]
    LoadVodDetail {
        tx_id: u64,
        app_id: SourceApp,
        item_id: String,
    },
    #[serde(rename_all = "camelCase")]
    SendText {
        tx_id: u64,
        text: String,
        #[serde(default)]
        submit: bool,
    },
}

impl ClientCommand {
    pub fn tx_id(&self) -> Option<u64> {
        match self {
            Self::PlayChannel { tx_id, .. }
            | Self::SeekTo { tx_id, .. }
            | Self::SetPaused { tx_id, .. }
            | Self::SetSpeed { tx_id, .. }
            | Self::PlayContent { tx_id, .. }
            | Self::StepProgram { tx_id, .. }
            | Self::StopPlayback { tx_id }
            | Self::SetVolume { tx_id, .. }
            | Self::ToggleFavourite { tx_id, .. }
            | Self::CastControl { tx_id, .. }
            | Self::CecControl { tx_id, .. }
            | Self::OnboardingAction { tx_id, .. }
            | Self::SetSystemPref { tx_id, .. }
            | Self::LoadVodDetail { tx_id, .. }
            | Self::SendText { tx_id, .. } => Some(*tx_id),
            Self::SubscribeEpg { .. }
            | Self::KeyInput { .. }
            | Self::SetPreviewStream { .. }
            | Self::SaveQuickResume { .. }
            | Self::LoadCatalog { .. }
            | Self::InjectMockFault { .. }
            | Self::MockSimulateCast { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct CommandParseError {
    pub tx_id: Option<u64>,
    pub code: CommandErrorCode,
    pub message: String,
}

impl CommandParseError {
    pub fn to_core_event(&self) -> Option<CoreEvent> {
        self.tx_id.map(|tx_id| CoreEvent::CommandError {
            tx_id,
            code: self.code,
            message: self.message.clone(),
        })
    }
}

/// Parse a `ClientCommand` JSON payload while preserving `txId` whenever the
/// JSON object contains a valid `txId` even if command fields (e.g., `SetSpeed.speed`) fail validation.
pub fn parse_client_command(json: &str) -> Result<ClientCommand, CommandParseError> {
    let val: serde_json::Value =
        serde_json::from_str(json).map_err(|err| CommandParseError {
            tx_id: None,
            code: CommandErrorCode::InvalidCommand,
            message: format!("invalid JSON: {err}"),
        })?;

    let tx_id = val.get("txId").and_then(|v| {
        v.as_u64().or_else(|| {
            v.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0 && f.fract() == 0.0 && *f <= u64::MAX as f64)
                .map(|f| f as u64)
        })
    });

    serde_json::from_value::<ClientCommand>(val).map_err(|err| CommandParseError {
        tx_id,
        code: CommandErrorCode::InvalidCommand,
        message: format!("invalid command: {err}"),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchDeltaFrame {
    pub tap: bool,
    pub phase_end: bool,
    pub right_click: bool,
    pub scroll: bool,
    pub dx: i16,
    pub dy: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewFrame {
    pub drm_masked: bool,
    pub timestamp_ms: u32,
    pub jpeg: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DimensionValue {
    Px(f32),
    Percent(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ViewStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flex_direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub justify_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align_items: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flex_grow: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flex_shrink: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<DimensionValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<DimensionValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding_horizontal: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding_vertical: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translate_x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translate_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    #[serde(flatten)]
    pub view: ViewStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_align: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TvOsHostEvent {
    Core(Box<CoreEvent>),
    KeyInput {
        #[serde(rename = "type")]
        kind: String,
        key: NavigationKey,
        repeat: bool,
    },
}

impl From<CoreEvent> for TvOsHostEvent {
    fn from(event: CoreEvent) -> Self {
        Self::Core(Box::new(event))
    }
}

impl TvOsHostEvent {
    pub fn key_input(key: NavigationKey, repeat: bool) -> Self {
        Self::KeyInput {
            kind: "KEY_INPUT".to_owned(),
            key,
            repeat,
        }
    }
}

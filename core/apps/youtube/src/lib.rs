//! `tvos-app-youtube` — Segregated YouTube app (direct YouTube API client, sections, and search chips).

pub mod error;
pub mod live_client;
pub mod service;
pub mod stream_extractor;

pub use error::ServiceError;
pub use live_client::LiveYouTubeClient;
pub use service::{
    MockYouTubeClient, StateCardMessage, YT_FRESH_TTL_SECS, YT_SEARCH_FRESH_TTL_SECS,
    YT_SEARCH_SWR_WINDOW_SECS, YT_SWR_WINDOW_SECS, YouTubeAccountContext, YouTubeApiClient,
    YouTubeApiRequest, YouTubeCacheLookup, YouTubeCatalogResponse, YouTubeClientError,
    YouTubePageResponse, YouTubeSection, YouTubeService, YouTubeStateCard,
    build_youtube_search_request, clean_youtube_text, youtube_search_chips,
};

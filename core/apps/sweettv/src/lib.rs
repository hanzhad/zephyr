//! `tvos-app-sweettv` — Segregated SWEET.TV app (catalog store, API client, and link parser).

pub mod error;
pub mod live_client;
pub mod service;
pub mod store;

pub use error::ServiceError;
pub use live_client::{LiveSweetHttpClient, parse_bearer_from_settings_xml};
pub use service::{
    ARCHIVE_EPG_FRESH_TTL_SECS, ARCHIVE_EPG_SWR_WINDOW_SECS, CHANNELS_FRESH_TTL_SECS,
    CHANNELS_SWR_WINDOW_SECS, CONFIG_TTL_SECS, CatalogCacheLookup, LIVE_EPG_FRESH_TTL_SECS,
    LIVE_EPG_SWR_WINDOW_SECS, MOVIE_INFO_CHUNK_SIZE, MockSweetClient, NextUpInfo, NextUpMode,
    ResolvedVodLink, SEARCH_FRESH_TTL_SECS, SEARCH_SWR_WINDOW_SECS, SECTION_CACHE_TTL_SECS,
    SECTION_SWR_MAX_AGE_SECS, SORT_MODE_IDS, SWEETTV_IMAGE_HOSTS, SweetClientError, SweetConfig,
    SweetHttpClient, SweetLinkProtocol, SweetTvService, UHD_CATEGORY_ID, UHD_GENRE_ID,
    VOD_DETAIL_FRESH_TTL_SECS, VOD_DETAIL_SWR_WINDOW_SECS, VodDetailCacheLookup,
    filter_and_deduplicate_channels, filter_released_episodes, is_uhd_channel,
    parse_configuration_reply, parse_get_link_json, resolve_hero_artwork, resolve_next_up,
    strip_cloudflare_image_proxy, sweettv_channel_tabs, video_quality_id,
};
pub use store::{
    DEFAULT_FUTURE_DAYS, MAX_SWR_CACHE_BYTES, MAX_SWR_CACHE_ROWS, NormalizedCategory,
    NormalizedChannel, NormalizedChannelsDoc, NormalizedProgramme, SweetStore, SwrHit,
    base_show_title, compute_can_archive, day_bounds, day_key_from_ts, guard_no_sweet_secrets,
    normalize_channels_payload, normalize_channels_payload_with_locale, normalize_id,
    normalize_timestamp, strip_programme_prefix,
};

use serde_json::Value;
use tvos_player::{ResolvedStream, ThumbnailsSpec, parse_stream_link_response, parse_thumbnails_spec_for_domains};
use tvos_protocol::PlayerControlError;

const SWEETTV_ALLOWED_THUMB_DOMAINS: &[&str] = &["sweet.tv"];

pub fn parse_get_link_response(
    doc: &Value,
    exclude_hosts: &[&str],
) -> Result<ResolvedStream, PlayerControlError> {
    parse_stream_link_response(doc, exclude_hosts, SWEETTV_ALLOWED_THUMB_DOMAINS)
}

pub fn parse_thumbnails_spec(val: &Value) -> Option<ThumbnailsSpec> {
    parse_thumbnails_spec_for_domains(val, SWEETTV_ALLOWED_THUMB_DOMAINS)
}

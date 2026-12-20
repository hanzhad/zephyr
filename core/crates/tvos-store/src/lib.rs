//! `tvos-store` — RAM-First Store, WebP LRU, `catalog.zst`, `StateStore`, and `QuickResumeStore`.

pub mod error;
pub mod ram_store;
pub mod snapshot;
pub mod state_store;
pub mod token_store;
pub mod webp;

pub use error::StoreError;
pub use ram_store::{
    DEFAULT_IMAGE_CACHE_CAP_BYTES, DEFAULT_RAM_BUDGET_BYTES, DEFAULT_TMPFS_DIR,
    DEFAULT_WEBP_QUALITY, ImageCache, MAX_RAM_BUDGET_BYTES, MIN_RAM_BUDGET_BYTES, RamStats,
    RamStore, RamStoreConfig, normalize_image_uri,
};
pub use snapshot::{CatalogSnapshot, load_catalog_snapshot_file, save_catalog_snapshot_file};
pub use state_store::{
    FavouriteRecord, MAX_SNAPSHOT_BYTES, MAX_THUMBNAIL_BYTES, QuickResumeEntry, QuickResumeStore,
    ResumeRecord, StateStore,
};
pub use token_store::{
    ApiCredentials, AuthTokens, ServiceTokens, TOKEN_STORE_SCHEMA_VERSION, TokenStore,
};
pub use tvos_protocol::ImageProvider;
pub use webp::{
    decode_webp_to_rgba, encode_rgba_to_webp, libwebp_version, normalize_to_webp, webp_info,
};

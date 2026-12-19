use tvos_protocol::SecretRefused;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    SecretRefused(#[from] SecretRefused),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),

    #[error("WebP codec error: {0}")]
    Webp(String),

    #[error("snapshot size {size} exceeds max {max} bytes")]
    SnapshotTooLarge { size: usize, max: usize },

    #[error("thumbnail size {size} exceeds max {max} bytes")]
    ThumbnailTooLarge { size: usize, max: usize },

    #[error("RAM budget exceeded: needed {needed} bytes, limit {limit} bytes")]
    BudgetExceeded { needed: usize, limit: usize },

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("corrupt store payload: {0}")]
    CorruptData(String),
}

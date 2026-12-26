//! Pure catalog application service (`CatalogService`) for Zephyr V2.
//!
//! Coordinates browse sections, search query forwarding, and EPG lookup over
//! injected [`CatalogBackend`] and [`ClockPort`] implementations with zero I/O.

use std::fmt;

use contracts::data::DataError;
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use kernel_ports::ClockPort;

/// A titled group of media items returned when browsing a catalog scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogSection {
    pub id: String,
    pub title: String,
    pub items: Vec<MediaItem>,
}

/// A single ranked search result returned by [`CatalogService::search`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub score: u32,
}

/// Error returned by [`CatalogService`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    /// Underlying data layer error propagated from the [`CatalogBackend`].
    Data(DataError),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Data(err) => write!(f, "catalog data error: {err:?}"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<DataError> for CatalogError {
    fn from(err: DataError) -> Self {
        Self::Data(err)
    }
}

/// Backend port providing catalog browsing, search, and EPG queries.
pub trait CatalogBackend: Send + Sync {
    /// Return catalog sections for the given `provider` and `scope`.
    fn browse_sections(
        &self,
        provider: &ProviderId,
        scope: &str,
    ) -> Result<Vec<CatalogSection>, DataError>;

    /// Search indexed catalog items matching `query`, capped at `limit`.
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, DataError>;

    /// List EPG schedule entries for `channel_id` on `day_utc` under `provider`.
    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError>;
}

/// Dependency-injected catalog service parameterized over backend and clock.
#[derive(Clone, Debug)]
pub struct CatalogService<B, C> {
    backend: B,
    clock: C,
}

impl<B, C> CatalogService<B, C>
where
    B: CatalogBackend,
    C: ClockPort,
{
    /// Create a new [`CatalogService`] with the given backend and clock ports.
    pub fn new(backend: B, clock: C) -> Self {
        Self { backend, clock }
    }

    /// Return the current wall-clock timestamp in milliseconds from the injected clock.
    pub fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// Browse sections for the given `provider` and `scope`.
    pub fn browse_sections(
        &self,
        provider: &ProviderId,
        scope: &str,
    ) -> Result<Vec<CatalogSection>, CatalogError> {
        self.backend
            .browse_sections(provider, scope)
            .map_err(CatalogError::from)
    }

    /// Search catalog items matching `query`, returning up to `limit` results.
    ///
    /// Empty or whitespace-only queries and zero limits return an empty list
    /// without invoking the backend.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, CatalogError> {
        if query.trim().is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut results = self
            .backend
            .search(query, limit)
            .map_err(CatalogError::from)?;
        results.truncate(limit);
        Ok(results)
    }

    /// Look up EPG entries for `channel_id` on `day_utc` under `provider`.
    pub fn lookup_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, CatalogError> {
        self.backend
            .list_epg(provider, channel_id, day_utc)
            .map_err(CatalogError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_ports::fake::FakeClock;

    struct OverreturningBackend;

    impl CatalogBackend for OverreturningBackend {
        fn browse_sections(
            &self,
            _provider: &ProviderId,
            _scope: &str,
        ) -> Result<Vec<CatalogSection>, DataError> {
            Ok(Vec::new())
        }

        fn search(&self, _query: &str, _limit: usize) -> Result<Vec<SearchResult>, DataError> {
            Ok(vec![
                SearchResult {
                    id: "1".to_string(),
                    title: "Film One".to_string(),
                    score: 100,
                },
                SearchResult {
                    id: "2".to_string(),
                    title: "Film Two".to_string(),
                    score: 90,
                },
            ])
        }

        fn list_epg(
            &self,
            _provider: &ProviderId,
            _channel_id: &str,
            _day_utc: &str,
        ) -> Result<Vec<EpgEntry>, DataError> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn search_truncates_backend_results_to_limit() {
        let service = CatalogService::new(OverreturningBackend, FakeClock::new(1_000, 1_000));
        let results = service.search("film", 1).unwrap();
        assert!(results.len() <= 1);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "1");
    }
}

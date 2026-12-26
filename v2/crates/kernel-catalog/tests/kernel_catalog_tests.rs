//! Acceptance tests for `kernel-catalog` (`CatalogService`).
//!
//! Covers dependency injection over `kernel-ports` fakes (`FakeClock`),
//! browse sections, search query forwarding (including empty and Unicode
//! Cyrillic/Ukrainian queries), EPG lookup, and `DataError` -> `CatalogError`
//! mapping. Strictly offline with zero `#[ignore]` markers.

use std::sync::{Arc, Mutex};

use contracts::data::DataError;
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use kernel_catalog::{
    CatalogBackend, CatalogError, CatalogSection, CatalogService, SearchResult,
};
use kernel_ports::fake::FakeClock;

#[derive(Default)]
struct FakeBackendState {
    sections: Vec<CatalogSection>,
    search_results: Vec<SearchResult>,
    epg_entries: Vec<EpgEntry>,
    forced_browse_error: Option<DataError>,
    forced_search_error: Option<DataError>,
    forced_epg_error: Option<DataError>,
    recorded_browse_calls: Vec<(ProviderId, String)>,
    recorded_search_calls: Vec<(String, usize)>,
    recorded_epg_calls: Vec<(ProviderId, String, String)>,
}

#[derive(Clone, Default)]
struct FakeCatalogBackend {
    state: Arc<Mutex<FakeBackendState>>,
}

impl FakeCatalogBackend {
    fn new() -> Self {
        Self::default()
    }

    fn with_sections(&self, sections: Vec<CatalogSection>) {
        self.state.lock().unwrap().sections = sections;
    }

    fn with_search_results(&self, results: Vec<SearchResult>) {
        self.state.lock().unwrap().search_results = results;
    }

    fn with_epg_entries(&self, entries: Vec<EpgEntry>) {
        self.state.lock().unwrap().epg_entries = entries;
    }

    fn fail_browse_with(&self, err: DataError) {
        self.state.lock().unwrap().forced_browse_error = Some(err);
    }

    fn fail_search_with(&self, err: DataError) {
        self.state.lock().unwrap().forced_search_error = Some(err);
    }

    fn fail_epg_with(&self, err: DataError) {
        self.state.lock().unwrap().forced_epg_error = Some(err);
    }

    fn browse_calls(&self) -> Vec<(ProviderId, String)> {
        self.state.lock().unwrap().recorded_browse_calls.clone()
    }

    fn search_calls(&self) -> Vec<(String, usize)> {
        self.state.lock().unwrap().recorded_search_calls.clone()
    }

    fn epg_calls(&self) -> Vec<(ProviderId, String, String)> {
        self.state.lock().unwrap().recorded_epg_calls.clone()
    }
}

impl CatalogBackend for FakeCatalogBackend {
    fn browse_sections(
        &self,
        provider: &ProviderId,
        scope: &str,
    ) -> Result<Vec<CatalogSection>, DataError> {
        let mut state = self.state.lock().unwrap();
        state
            .recorded_browse_calls
            .push((provider.clone(), scope.to_owned()));
        if let Some(err) = state.forced_browse_error.clone() {
            return Err(err);
        }
        Ok(state.sections.clone())
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, DataError> {
        let mut state = self.state.lock().unwrap();
        state
            .recorded_search_calls
            .push((query.to_owned(), limit));
        if let Some(err) = state.forced_search_error.clone() {
            return Err(err);
        }
        Ok(state.search_results.clone())
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        let mut state = self.state.lock().unwrap();
        state.recorded_epg_calls.push((
            provider.clone(),
            channel_id.to_owned(),
            day_utc.to_owned(),
        ));
        if let Some(err) = state.forced_epg_error.clone() {
            return Err(err);
        }
        Ok(state.epg_entries.clone())
    }
}

fn sample_item(provider: &ProviderId, id: &str, title: &str, kind: MediaKind) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: provider.clone(),
        kind,
        title: title.to_owned(),
        category: Some("General".to_owned()),
        poster_asset: None,
        duration_sec: Some(3600),
        drm_scheme: DrmScheme::None,
    }
}

#[test]
fn browse_sections_forwards_provider_and_scope() {
    let provider = ProviderId("sweettv".to_owned());
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 1_000);
    let expected = vec![
        CatalogSection {
            id: "live".to_owned(),
            title: "Live TV".to_owned(),
            items: vec![sample_item(&provider, "ch-1", "News 1", MediaKind::LiveChannel)],
        },
        CatalogSection {
            id: "vod".to_owned(),
            title: "Movies".to_owned(),
            items: vec![sample_item(&provider, "mv-1", "Tini zabutykh predkiv", MediaKind::Movie)],
        },
    ];
    backend.with_sections(expected.clone());

    let service = CatalogService::new(backend.clone(), clock);
    let actual = service
        .browse_sections(&provider, "home")
        .expect("browse_sections should succeed");

    assert_eq!(actual, expected);
    assert_eq!(
        backend.browse_calls(),
        vec![(provider, "home".to_owned())]
    );
}

#[test]
fn browse_sections_returns_empty_when_backend_has_no_sections() {
    let provider = ProviderId("mock".to_owned());
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 500);
    let service = CatalogService::new(backend, clock);

    let sections = service
        .browse_sections(&provider, "empty-scope")
        .expect("empty browse_sections should succeed");

    assert!(sections.is_empty());
}

#[test]
fn search_forwards_ascii_query_and_limit() {
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 100);
    let expected = vec![SearchResult {
        id: "mv-42".to_owned(),
        title: "Solaris".to_owned(),
        score: 1_000,
    }];
    backend.with_search_results(expected.clone());

    let service = CatalogService::new(backend.clone(), clock);
    let hits = service
        .search("Solaris", 20)
        .expect("search should succeed");

    assert_eq!(hits, expected);
    assert_eq!(backend.search_calls(), vec![("Solaris".to_owned(), 20)]);
}

#[test]
fn search_returns_empty_for_empty_and_whitespace_queries() {
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 100);
    backend.with_search_results(vec![SearchResult {
        id: "mv-1".to_owned(),
        title: "Should Not Match".to_owned(),
        score: 100,
    }]);

    let service = CatalogService::new(backend, clock);

    assert!(service.search("", 10).expect("empty search").is_empty());
    assert!(
        service
            .search("   \t\n  ", 10)
            .expect("whitespace search")
            .is_empty()
    );
}

#[test]
fn search_forwards_unicode_cyrillic_and_ukrainian_query() {
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 100);
    let query = "Українське кіно: їжак, єнот, ґудзик і світло";
    let expected = vec![SearchResult {
        id: "ua-1".to_owned(),
        title: "Українське кіно".to_owned(),
        score: 900,
    }];
    backend.with_search_results(expected.clone());

    let service = CatalogService::new(backend.clone(), clock);
    let hits = service
        .search(query, 15)
        .expect("unicode search should succeed");

    assert_eq!(hits, expected);
    assert_eq!(backend.search_calls(), vec![(query.to_owned(), 15)]);
}

#[test]
fn epg_lookup_forwards_provider_channel_and_day() {
    let provider = ProviderId("sweettv".to_owned());
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 200);
    let expected = vec![
        EpgEntry {
            channel_id: "ch-news".to_owned(),
            title: "Morning Broadcast".to_owned(),
            start_epoch_sec: 1_700_000_000,
            end_epoch_sec: 1_700_003_600,
            description: Some("Top stories".to_owned()),
        },
        EpgEntry {
            channel_id: "ch-news".to_owned(),
            title: "Noon Recap".to_owned(),
            start_epoch_sec: 1_700_003_600,
            end_epoch_sec: 1_700_007_200,
            description: None,
        },
    ];
    backend.with_epg_entries(expected.clone());

    let service = CatalogService::new(backend.clone(), clock);
    let entries = service
        .lookup_epg(&provider, "ch-news", "2026-12-26")
        .expect("lookup_epg should succeed");

    assert_eq!(entries, expected);
    assert_eq!(
        backend.epg_calls(),
        vec![(provider, "ch-news".to_owned(), "2026-12-26".to_owned())]
    );
}

#[test]
fn epg_lookup_returns_empty_for_channel_without_schedule() {
    let provider = ProviderId("sweettv".to_owned());
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 200);
    let service = CatalogService::new(backend, clock);

    let entries = service
        .lookup_epg(&provider, "ch-unknown", "2026-12-26")
        .expect("empty lookup_epg should succeed");

    assert!(entries.is_empty());
}

#[test]
fn fake_clock_di_tracks_current_timestamp() {
    let backend = FakeCatalogBackend::new();
    let clock = FakeClock::new(1_700_000_000_000, 42);
    let service = CatalogService::new(backend, clock.clone());

    assert_eq!(service.now_ms(), 1_700_000_000_000);
    clock.advance_ms(5_500);
    assert_eq!(service.now_ms(), 1_700_000_005_500);
}

#[test]
fn error_mapping_preserves_data_error_variants() {
    let provider = ProviderId("sweettv".to_owned());
    let cases = vec![
        DataError::VaultLocked,
        DataError::Storage {
            message: "sqlite busy".to_owned(),
        },
        DataError::NotFound {
            resource: "scope:movies".to_owned(),
        },
        DataError::BatchRejected {
            reason: "corrupt payload".to_owned(),
        },
    ];

    for expected_err in cases {
        let backend = FakeCatalogBackend::new();
        let clock = FakeClock::new(1_700_000_000_000, 0);
        backend.fail_browse_with(expected_err.clone());
        let service = CatalogService::new(backend, clock);

        let err = service
            .browse_sections(&provider, "home")
            .expect_err("backend error must propagate as CatalogError::Data");

        assert_eq!(err, CatalogError::Data(expected_err));
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn error_mapping_propagates_for_search_and_epg() {
    let provider = ProviderId("sweettv".to_owned());
    let search_err = DataError::Storage {
        message: "fts index unavailable".to_owned(),
    };
    let epg_err = DataError::NotFound {
        resource: "epg:ch-1:2026-12-26".to_owned(),
    };

    let backend = FakeCatalogBackend::new();
    backend.fail_search_with(search_err.clone());
    backend.fail_epg_with(epg_err.clone());
    let clock = FakeClock::new(1_700_000_000_000, 0);
    let service = CatalogService::new(backend, clock);

    assert_eq!(
        service
            .search("film", 10)
            .expect_err("search error must propagate"),
        CatalogError::Data(search_err)
    );
    assert_eq!(
        service
            .lookup_epg(&provider, "ch-1", "2026-12-26")
            .expect_err("epg error must propagate"),
        CatalogError::Data(epg_err)
    );
}

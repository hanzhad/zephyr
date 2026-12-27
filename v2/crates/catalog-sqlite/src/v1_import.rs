//! Read-only, idempotent importer for V1 `sweettv.db` catalogs and EPG entries.

use std::collections::BTreeMap;
use std::path::Path;

use contracts::data::{CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use sqlite_core::SqliteDb;

use crate::{col_i64, col_text, map_sqlite_err, SqliteCatalogStore};

const SWEETTV_PROVIDER: &str = "sweettv";
const V1_TTL_SEC: u64 = 3600;

/// Summary counts returned by [`SqliteCatalogStore::import_v1_sweettv`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct V1ImportReport {
    pub channels_imported: usize,
    pub titles_imported: usize,
    pub programmes_imported: usize,
}

impl SqliteCatalogStore {
    /// Imports channels, VOD titles, and EPG programmes from a V1 `sweettv.db` file
    /// opened strictly read-only. Re-running with the same source is idempotent.
    pub fn import_v1_sweettv(&self, path: &Path) -> Result<V1ImportReport, DataError> {
        if !path.exists() {
            return Err(DataError::NotFound {
                resource: path.display().to_string(),
            });
        }
        let src = SqliteDb::open_read_only(path).map_err(map_sqlite_err)?;
        let provider = ProviderId(SWEETTV_PROVIDER.to_owned());

        let ch_rows = src
            .query_rows("SELECT cid, name, category_json, updated_at FROM channels ORDER BY cid;", &[])
            .map_err(map_sqlite_err)?;
        let mut live_updated = 0u64;
        let mut channels = Vec::with_capacity(ch_rows.len());
        for r in &ch_rows {
            live_updated = live_updated.max(to_u64(col_i64(r, 3)?));
            channels.push(MediaItem {
                id: col_text(r, 0)?.to_owned(),
                provider: provider.clone(),
                kind: MediaKind::LiveChannel,
                title: col_text(r, 1)?.to_owned(),
                category: first_json_str(col_text(r, 2)?),
                poster_asset: None,
                duration_sec: None,
                drm_scheme: DrmScheme::None,
            });
        }

        let title_rows = src
            .query_rows(
                "SELECT title_key, kind, title, duration, genres_json, updated_at FROM titles ORDER BY title_key;",
                &[],
            )
            .map_err(map_sqlite_err)?;
        let mut vod_updated = 0u64;
        let mut titles = Vec::with_capacity(title_rows.len());
        for r in &title_rows {
            let kind = match col_text(r, 1)? {
                "series" => MediaKind::Series,
                "episode" => MediaKind::Episode,
                _ => MediaKind::Movie,
            };
            let dur = col_i64(r, 3)?;
            vod_updated = vod_updated.max(to_u64(col_i64(r, 5)?));
            titles.push(MediaItem {
                id: col_text(r, 0)?.to_owned(),
                provider: provider.clone(),
                kind,
                title: col_text(r, 2)?.to_owned(),
                category: first_json_str(col_text(r, 4)?),
                poster_asset: None,
                duration_sec: (dur > 0).then_some(dur as u64),
                drm_scheme: DrmScheme::None,
            });
        }

        let prog_rows = src
            .query_rows(
                "SELECT cid, title, description, time_start, time_stop, day_key, updated_at \
                 FROM programmes ORDER BY day_key, cid, time_start, time_stop;",
                &[],
            )
            .map_err(map_sqlite_err)?;
        let mut epg_by_day: BTreeMap<String, (u64, Vec<EpgEntry>)> = BTreeMap::new();
        for r in &prog_rows {
            let desc = col_text(r, 2)?;
            let bucket = epg_by_day.entry(col_text(r, 5)?.to_owned()).or_insert((0, Vec::new()));
            bucket.0 = bucket.0.max(to_u64(col_i64(r, 6)?));
            bucket.1.push(EpgEntry {
                channel_id: col_text(r, 0)?.to_owned(),
                title: col_text(r, 1)?.to_owned(),
                start_epoch_sec: to_u64(col_i64(r, 3)?),
                end_epoch_sec: to_u64(col_i64(r, 4)?),
                description: (!desc.is_empty()).then(|| desc.to_owned()),
            });
        }
        drop(src);

        let report = V1ImportReport {
            channels_imported: channels.len(),
            titles_imported: titles.len(),
            programmes_imported: prog_rows.len(),
        };
        if !channels.is_empty() {
            self.commit_catalog_batch(&provider, "live", channels, freshness(live_updated))?;
        }
        if !titles.is_empty() {
            self.commit_catalog_batch(&provider, "vod", titles, freshness(vod_updated))?;
        }
        for (day_key, (updated, entries)) in epg_by_day {
            self.commit_epg_batch(&provider, &day_key, entries, freshness(updated))?;
        }
        Ok(report)
    }
}

fn freshness(fetched_at_epoch_sec: u64) -> FreshnessMeta {
    FreshnessMeta { fetched_at_epoch_sec, ttl_sec: V1_TTL_SEC, etag: None }
}

fn first_json_str(raw: &str) -> Option<String> {
    serde_json::from_str::<Vec<String>>(raw)
        .ok()
        .and_then(|v| v.into_iter().find(|s| !s.is_empty()))
}

fn to_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

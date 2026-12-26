//! In-memory user state store implementing [`contracts::data::UserStatePort`].

use std::collections::HashMap;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use contracts::common::DeviceId;
use contracts::data::{DataError, UserStatePort, WatchProgress};

#[derive(Debug, Default)]
struct MemUserStateInner {
    watch_progress: HashMap<String, WatchProgress>,
    preferred_audio_device: Option<DeviceId>,
}

/// Thread-safe in-memory implementation of [`UserStatePort`].
#[derive(Debug, Default)]
pub struct MemUserState {
    inner: RwLock<MemUserStateInner>,
}

impl MemUserState {
    /// Creates an empty in-memory user state store.
    pub fn new() -> Self {
        Self::default()
    }

    fn read_inner(&self) -> Result<RwLockReadGuard<'_, MemUserStateInner>, DataError> {
        self.inner.read().map_err(|_| DataError::Storage {
            message: "userstate lock poisoned".to_owned(),
        })
    }

    fn write_inner(&self) -> Result<RwLockWriteGuard<'_, MemUserStateInner>, DataError> {
        self.inner.write().map_err(|_| DataError::Storage {
            message: "userstate lock poisoned".to_owned(),
        })
    }
}

impl UserStatePort for MemUserState {
    fn upsert_watch_progress(&self, progress: WatchProgress, _flush: bool) -> Result<(), DataError> {
        let mut inner = self.write_inner()?;
        inner
            .watch_progress
            .insert(progress.media_id.clone(), progress);
        Ok(())
    }

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        let inner = self.read_inner()?;
        Ok(inner.watch_progress.get(media_id).cloned())
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        let inner = self.read_inner()?;
        Ok(inner.preferred_audio_device.clone())
    }

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError> {
        let mut inner = self.write_inner()?;
        inner.preferred_audio_device = device_id;
        Ok(())
    }
}

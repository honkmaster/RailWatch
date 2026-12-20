use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{Config, Passage};

const CACHE: &str = "/mnt/us/extensions/Railwatch/cache.json";

#[derive(Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub(crate) version: u8,
    pub(crate) latitude: f64,
    pub(crate) longitude: f64,
    pub(crate) fetched_at: DateTime<Utc>,
    pub(crate) passages: Vec<Passage>,
}

pub(crate) fn save_snapshot(
    cfg: &Config,
    passages: Vec<Passage>,
    fetched_at: DateTime<Utc>,
) -> Snapshot {
    let snapshot = Snapshot {
        version: 1,
        latitude: cfg.latitude,
        longitude: cfg.longitude,
        fetched_at,
        passages,
    };
    if let Ok(bytes) = serde_json::to_vec(&snapshot) {
        let temporary = format!("{CACHE}.tmp");
        if std::fs::write(&temporary, bytes).is_ok() {
            let _ = std::fs::rename(temporary, CACHE);
        }
    }
    snapshot
}

pub(crate) fn load_snapshot(cfg: &Config) -> Option<Snapshot> {
    let bytes = std::fs::read(CACHE).ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
    if snapshot.version != 1
        || snapshot.latitude != cfg.latitude
        || snapshot.longitude != cfg.longitude
        || snapshot.fetched_at > Utc::now() + Duration::minutes(5)
    {
        return None;
    }
    Some(snapshot)
}

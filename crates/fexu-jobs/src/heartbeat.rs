//! Optional local evidence of a completed queue poll. The directory must be
//! private to one deployment and worker pool, with trusted writers only.

use crate::JobError;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

const DIRECTORY: &str = "FEXU_WORKER_HEARTBEAT_DIR";
const REFRESH: Duration = Duration::from_secs(5);
// Allow a 60s idle poll and a 120s handler plus scheduling and database time.
const MAX_AGE: Duration = Duration::from_secs(240);

fn unavailable() -> JobError {
    JobError::message(
        "job.heartbeat",
        "Check the absolute worker heartbeat directory and its permissions.",
    )
}

fn directory() -> Result<Option<PathBuf>, JobError> {
    let Some(value) = std::env::var_os(DIRECTORY) else {
        return Ok(None);
    };
    // A trailing separator or "/." can make lstat follow the final symlink.
    let path: PathBuf = Path::new(&value).components().collect();
    if !path.is_absolute() || !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
        return Err(unavailable());
    }
    Ok(Some(path))
}

/// Read-only pool check. None means the heartbeat directory is not configured.
/// A recent poll does not guarantee current availability or successful delivery.
pub fn worker_heartbeat_recent() -> Result<Option<bool>, JobError> {
    directory()?.as_deref().map(recent).transpose()
}

fn recent(directory: &Path) -> Result<bool, JobError> {
    for entry in fs::read_dir(directory).map_err(|_| unavailable())? {
        let entry = entry.map_err(|_| unavailable())?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("fexu-worker-"))
            .and_then(|s| s.strip_suffix(".live"))
        else {
            continue;
        };
        if !Uuid::parse_str(id)
            .is_ok_and(|uuid| uuid.get_version_num() == 4 && uuid.to_string() == id)
        {
            continue;
        }
        // A worker can stop between directory enumeration and metadata lookup.
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_file()
            && meta.len() == 0
            && meta
                .modified()
                .ok()
                .and_then(|time| SystemTime::now().duration_since(time).ok())
                .is_some_and(|age| age <= MAX_AGE)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

struct Marker {
    path: PathBuf,
    file: File,
    updated: Instant,
}

impl Drop for Marker {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) struct Heartbeat {
    directory: PathBuf,
    marker: Option<Marker>,
}

impl Heartbeat {
    pub(crate) fn configured() -> Result<Option<Self>, JobError> {
        Ok(directory()?.map(|directory| Self {
            directory,
            marker: None,
        }))
    }

    pub(crate) async fn record(&mut self) -> Result<(), JobError> {
        if self
            .marker
            .as_ref()
            .is_some_and(|marker| marker.updated.elapsed() < REFRESH)
        {
            return Ok(());
        }
        let directory = self.directory.clone();
        let previous = self.marker.take();
        let marker = tokio::task::spawn_blocking(move || {
            if let Some(mut marker) = previous {
                marker.file.set_modified(SystemTime::now())?;
                marker.updated = Instant::now();
                return Ok::<_, std::io::Error>(marker);
            }
            let path = directory.join(format!("fexu-worker-{}.live", Uuid::new_v4()));
            let file = File::create_new(&path)?;
            Ok(Marker {
                path,
                file,
                updated: Instant::now(),
            })
        })
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
        self.marker = Some(marker);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn heartbeat_tracks_each_worker_and_expires_without_a_refresh() {
        let directory = std::env::temp_dir().join(format!("fexu-heartbeat-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let worker = || Heartbeat {
            directory: directory.clone(),
            marker: None,
        };
        let mut first = worker();
        let mut second = worker();
        assert!(!recent(&directory).unwrap());
        first.record().await.unwrap();
        assert!(recent(&directory).unwrap());
        let marker = first.marker.as_mut().unwrap();
        marker.file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert!(!recent(&directory).unwrap());
        marker.updated -= REFRESH;
        first.record().await.unwrap();
        assert!(recent(&directory).unwrap());
        second.record().await.unwrap();
        drop(first);
        assert!(recent(&directory).unwrap());
        drop(second);
        fs::remove_dir(&directory).unwrap();
    }
}

//! Files reside under `{root}/{owner}/{id}`. Client filenames never become paths.

use crate::Storage;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredFile {
    pub id: Uuid,
    pub owner: Uuid,
    pub original_name: String,
    pub content_type: String,
    pub size: u64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub removed_partials: u64,
    pub removed_orphans: u64,
    pub removed_expired: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StorageError {
    #[error("file was not found")]
    NotFound,
    #[error("file type is not allowed")]
    TypeRejected,
    #[error("upload is too large")]
    TooLarge,
    #[error("upload could not be stored")]
    Failed,
    /// The header is not a bounded PNG or JPEG. This is not a full pixel decode.
    #[error("image was rejected")]
    InvalidImage,
    #[error("file access was denied")]
    Forbidden,
    #[error("storage quota was reached")]
    QuotaExceeded,
    #[error("file has expired")]
    Expired,
}

#[derive(Clone)]
pub struct LocalStorage {
    root: PathBuf,
    max_bytes: u64,
    allow: Vec<String>,
    check: Option<std::sync::Arc<dyn BeforeSave>>,
    max_files: u32,
    max_owner_bytes: u64,
    gate: std::sync::Arc<Mutex<()>>,
}

impl LocalStorage {
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    pub fn open(
        root: impl Into<PathBuf>,
        max_bytes: u64,
        allow: &[&str],
    ) -> Result<Self, StorageError> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(|_| StorageError::Failed)?;
        Ok(Self {
            root,
            max_bytes,
            allow: allow.iter().map(|value| (*value).to_owned()).collect(),
            check: None,
            max_files: 0,
            max_owner_bytes: 0,
            gate: std::sync::Arc::new(Mutex::new(())),
        })
    }

    /// Setting `max_files` or `max_owner_bytes` to 0 disables that limit; the file-size limit remains.
    pub fn with_quota(mut self, max_files: u32, max_owner_bytes: u64) -> Self {
        self.max_files = max_files;
        self.max_owner_bytes = max_owner_bytes;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Runs `check` before a file is created. A rejection leaves no file behind.
    pub fn with_check(mut self, check: std::sync::Arc<dyn BeforeSave>) -> Self {
        self.check = Some(check);
        self
    }

    /// Resolves `{root}/{owner}` and refuses a symlink or a path outside the root.
    fn rooted_owner(&self, owner: Uuid, create: bool) -> Result<PathBuf, StorageError> {
        let root = canonicalize_existing(&self.root)?;
        let directory = root.join(owner.to_string());
        match std::fs::symlink_metadata(&directory) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(if create {
                    StorageError::Failed
                } else {
                    StorageError::NotFound
                });
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(StorageError::Failed),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if !create {
                    return Err(StorageError::NotFound);
                }
                std::fs::create_dir(&directory).map_err(|_| StorageError::Failed)?;
            }
            Err(_) => return Err(StorageError::Failed),
        }
        if is_symlink(&directory) {
            return Err(if create {
                StorageError::Failed
            } else {
                StorageError::NotFound
            });
        }
        let canonical = canonicalize_existing(&directory)?;
        if canonical.starts_with(&root) {
            Ok(canonical)
        } else if create {
            Err(StorageError::Failed)
        } else {
            Err(StorageError::NotFound)
        }
    }

    fn contained(root: &Path, candidate: &Path) -> Result<PathBuf, StorageError> {
        let root = canonicalize_existing(root)?;
        let file = canonicalize_existing(candidate)?;
        if file.starts_with(&root) {
            Ok(file)
        } else {
            Err(StorageError::NotFound)
        }
    }

    pub async fn save_until(
        &self,
        owner: Uuid,
        original_name: &str,
        bytes: &[u8],
        expires_at: Option<i64>,
    ) -> Result<StoredFile, StorageError> {
        self.save_at(owner, Uuid::new_v4(), original_name, bytes, expires_at)
            .await
    }

    async fn save_at(
        &self,
        owner: Uuid,
        id: Uuid,
        original_name: &str,
        bytes: &[u8],
        expires_at: Option<i64>,
    ) -> Result<StoredFile, StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut stored = prepare_file(
            owner,
            original_name,
            bytes,
            expires_at,
            self.max_bytes,
            &self.allow,
            self.check.as_deref(),
        )?;
        let directory = self.rooted_owner(owner, true)?;
        self.enforce_quota(&directory, bytes.len() as u64)?;
        stored.id = id;
        let partial = directory.join(format!("{id}.partial"));
        let target = directory.join(id.to_string());
        let meta_path = directory.join(format!("{id}.json"));
        // Refuse an existing sidecar even when its data is missing.
        match std::fs::symlink_metadata(&meta_path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(StorageError::Failed),
        }
        // Acquire the exclusive writer slot before publishing any bytes.
        let slot = directory.join(format!("{id}.write-lock"));
        let mut admission = PendingFiles::default();
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&slot)
            .map_err(|_| StorageError::Failed)?;
        admission.track(slot);
        drop(lock);
        let mut pending = PendingFiles::default();
        // Claim the temporary name exclusively before tracking it. A losing
        // writer must never remove a path belonging to another writer.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)
            .map_err(|_| StorageError::Failed)?;
        pending.track(partial.clone());
        std::io::Write::write_all(&mut file, bytes).map_err(|_| StorageError::Failed)?;
        drop(file);
        #[cfg(test)]
        if let Some(ready) = std::env::var_os("FEXU_TEST_LOCAL_CRASH_READY") {
            std::fs::write(ready, b"ready").unwrap();
            loop {
                std::thread::park();
            }
        }
        // Hard-link publication is atomic and fails if the target exists.
        std::fs::hard_link(&partial, &target).map_err(|_| StorageError::Failed)?;
        pending.track(target.clone());
        ensure_regular_inside(&self.root, &target)?;
        let json = serde_json::to_vec(&stored).map_err(|_| StorageError::Failed)?;
        let mut meta = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&meta_path)
            .map_err(|_| StorageError::Failed)?;
        pending.track(meta_path.clone());
        std::io::Write::write_all(&mut meta, &json).map_err(|_| StorageError::Failed)?;
        drop(meta);
        std::fs::remove_file(&partial).map_err(|_| StorageError::Failed)?;
        ensure_regular_inside(&self.root, &meta_path)?;
        pending.commit();
        Ok(stored)
    }

    // A successful exclusive creation proves no cooperating writer holds the
    // slot. Leave it permanently occupied to exclude all later writers.
    // An existing slot is ambiguous (active, crashed, or already fenced).
    pub(crate) fn fence_local_writer(&self, media: crate::MediaRef) -> Result<(), StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let directory = self.rooted_owner(media.owner, true)?;
        let slot = directory.join(format!("{}.write-lock", media.id));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&slot)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // A live or crashed writer owns an empty slot. Never steal it.
                if !regular_file(&slot) {
                    return Err(StorageError::Failed);
                }
                let path = Self::contained(&directory, &slot)?;
                let mut file = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(path)
                    .map_err(|_| StorageError::Failed)?;
                let mut marker = [0; 5];
                let count = std::io::Read::read(&mut file, &mut marker)
                    .map_err(|_| StorageError::Failed)?;
                if count == 4 && &marker[..4] == b"FXL1" {
                    file.sync_all().map_err(|_| StorageError::Failed)?;
                    return Ok(());
                }
                return Err(StorageError::Failed);
            }
            Err(_) => return Err(StorageError::Failed),
        };
        std::io::Write::write_all(&mut file, b"FXL1").map_err(|_| StorageError::Failed)?;
        file.sync_all().map_err(|_| StorageError::Failed)?;
        Ok(())
    }

    // Offline maintenance only: all writers and other recovery operators
    // must be stopped. Convert an empty slot in place, never unlink it.
    pub(crate) fn recover_settled_slot(&self, media: crate::MediaRef) -> Result<(), StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let directory = self.rooted_owner(media.owner, true)?;
        let slot = directory.join(format!("{}.write-lock", media.id));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&slot)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if !regular_file(&slot) || Self::contained(&directory, &slot)? != slot {
                    return Err(StorageError::Failed);
                }
                let mut file = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&slot)
                    .map_err(|_| StorageError::Failed)?;
                let mut marker = [0; 5];
                let count = std::io::Read::read(&mut file, &mut marker)
                    .map_err(|_| StorageError::Failed)?;
                if count == 4 && &marker[..4] == b"FXL1" {
                    return file.sync_all().map_err(|_| StorageError::Failed);
                }
                // Only an empty slot can be converted. Unknown or partial
                // marker contents require separate offline investigation.
                if count != 0 {
                    return Err(StorageError::Failed);
                }
                file
            }
            Err(_) => return Err(StorageError::Failed),
        };
        std::io::Write::write_all(&mut file, b"FXL1").map_err(|_| StorageError::Failed)?;
        file.sync_all().map_err(|_| StorageError::Failed)
    }

    // Only for permanently retired, settled IDs in a trusted local root.
    // Preflight every managed path before deleting any of them.
    pub(crate) fn cleanup_retired(&self, media: crate::MediaRef) -> Result<bool, StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = canonicalize_existing(&self.root)?;
        let owner = root.join(media.owner.to_string());
        match std::fs::symlink_metadata(&owner) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Ok(_) => return Err(StorageError::Failed),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(StorageError::Failed),
        }
        let directory = self.rooted_owner(media.owner, false)?;
        let id = media.id;
        let paths = [
            directory.join(id.to_string()),
            directory.join(format!("{id}.json")),
            directory.join(format!("{id}.partial")),
            directory.join(format!("{id}.json.tmp")),
        ];
        let mut present = Vec::new();
        for path in paths {
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
                    if Self::contained(&directory, &path)? != path {
                        return Err(StorageError::Failed);
                    }
                    present.push(path);
                }
                Ok(_) => return Err(StorageError::Failed),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(StorageError::Failed),
            }
        }
        for path in &present {
            std::fs::remove_file(path).map_err(|_| StorageError::Failed)?;
        }
        Ok(!present.is_empty())
    }

    pub fn cleanup_orphans(&self, now: i64) -> Result<CleanupReport, StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut report = CleanupReport::default();
        let root = std::fs::read_dir(&self.root).map_err(|_| StorageError::Failed)?;
        for owner in root.flatten() {
            let kind = match owner.file_type() {
                Ok(kind) => kind,
                Err(_) => continue,
            };
            // Directory links are not walked. Their targets stay outside this cleanup.
            if kind.is_symlink() || !kind.is_dir() {
                continue;
            }
            let directory = owner.path();
            let entries = std::fs::read_dir(&directory).map_err(|_| StorageError::Failed)?;
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if is_symlink(&entry.path()) {
                    if let Some(id) = managed_id(name) {
                        let _ = std::fs::remove_file(entry.path());
                        if !name.ends_with(".json") && !name.ends_with(".partial") {
                            let sidecar = directory.join(format!("{id}.json"));
                            if is_symlink(&sidecar) || regular_file(&sidecar) {
                                let _ = std::fs::remove_file(sidecar);
                            }
                        }
                        report.removed_orphans += 1;
                    }
                    continue;
                }
                if !regular_file(&entry.path()) {
                    continue;
                }
                if let Some(id) = name.strip_suffix(".json.tmp") {
                    if Uuid::parse_str(id).is_ok() {
                        let dest = directory.join(format!("{id}.json"));
                        if regular_file(&dest) {
                            let _ = std::fs::remove_file(entry.path());
                        } else if std::fs::rename(entry.path(), &dest).is_err() {
                            continue;
                        }
                        report.removed_partials += 1;
                    }
                    continue;
                }
                if let Some(id) = name.strip_suffix(".partial") {
                    if Uuid::parse_str(id).is_ok() {
                        let _ = std::fs::remove_file(entry.path());
                        report.removed_partials += 1;
                    }
                    continue;
                }
                if let Some(id) = name.strip_suffix(".json") {
                    if Uuid::parse_str(id).is_err() {
                        continue;
                    }
                    let data = directory.join(id);
                    if !regular_file(&data) {
                        let _ = std::fs::remove_file(entry.path());
                        report.removed_orphans += 1;
                        continue;
                    }
                    if let Ok(meta) = read_meta(&entry.path()) {
                        if expired(&meta, now) {
                            let _ = std::fs::remove_file(&data);
                            let _ = std::fs::remove_file(entry.path());
                            report.removed_expired += 1;
                        }
                    }
                    continue;
                }
                if Uuid::parse_str(name).is_ok()
                    && !regular_file(&directory.join(format!("{name}.json")))
                {
                    let _ = std::fs::remove_file(entry.path());
                    report.removed_orphans += 1;
                }
            }
        }
        Ok(report)
    }

    pub fn purge_owner(&self, owner: Uuid) -> Result<u64, StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = canonicalize_existing(&self.root)?;
        let directory = root.join(owner.to_string());
        let meta = match std::fs::symlink_metadata(&directory) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(_) => return Err(StorageError::Failed),
        };
        if meta.file_type().is_symlink() {
            std::fs::remove_file(&directory)
                .or_else(|_| std::fs::remove_dir(&directory))
                .map_err(|_| StorageError::Failed)?;
            return Ok(1);
        }
        if !meta.is_dir() {
            return Err(StorageError::Failed);
        }
        let canonical = canonicalize_existing(&directory)?;
        if !canonical.starts_with(&root) {
            return Err(StorageError::Failed);
        }
        let mut removed = 0u64;
        let entries = std::fs::read_dir(&canonical).map_err(|_| StorageError::Failed)?;
        for entry in entries.flatten() {
            if regular_file(&entry.path()) {
                std::fs::remove_file(entry.path()).map_err(|_| StorageError::Failed)?;
                removed += 1;
            }
        }
        let _ = std::fs::remove_dir(&canonical);
        Ok(removed)
    }

    fn enforce_quota(&self, directory: &Path, incoming: u64) -> Result<(), StorageError> {
        if self.max_files == 0 && self.max_owner_bytes == 0 {
            return Ok(());
        }
        let mut files = 0u32;
        let mut bytes = 0u64;
        if directory.exists() {
            for entry in std::fs::read_dir(directory).map_err(|_| StorageError::Failed)? {
                let entry = entry.map_err(|_| StorageError::Failed)?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Some(id) = name.strip_suffix(".json") else {
                    continue;
                };
                if Uuid::parse_str(id).is_err()
                    || !regular_file(&entry.path())
                    || !regular_file(&directory.join(id))
                {
                    continue;
                }
                if let Ok(meta) = read_meta(&entry.path()) {
                    files += 1;
                    bytes = bytes.saturating_add(meta.size);
                }
            }
        }
        if self.max_files > 0 && files >= self.max_files {
            return Err(StorageError::QuotaExceeded);
        }
        if self.max_owner_bytes > 0 && bytes.saturating_add(incoming) > self.max_owner_bytes {
            return Err(StorageError::QuotaExceeded);
        }
        Ok(())
    }
}

#[async_trait]
impl Storage for LocalStorage {
    fn destination(&self) -> Result<Option<crate::StorageDestination>, StorageError> {
        let root = canonicalize_existing(&self.root)?;
        Ok(Some(crate::StorageDestination::Local(root)))
    }

    async fn save(
        &self,
        owner: Uuid,
        original_name: &str,
        bytes: &[u8],
    ) -> Result<StoredFile, StorageError> {
        self.save_until(owner, original_name, bytes, None).await
    }

    async fn save_expiring(
        &self,
        owner: Uuid,
        original_name: &str,
        bytes: &[u8],
        expires_at: Option<i64>,
    ) -> Result<StoredFile, StorageError> {
        self.save_until(owner, original_name, bytes, expires_at)
            .await
    }

    async fn save_reserved(
        &self,
        media: crate::MediaRef,
        original_name: &str,
        bytes: &[u8],
        expires_at: i64,
    ) -> Result<StoredFile, StorageError> {
        self.save_at(
            media.owner,
            media.id,
            original_name,
            bytes,
            Some(expires_at),
        )
        .await
    }

    async fn retain(&self, owner: Uuid, id: Uuid) -> Result<StoredFile, StorageError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let directory = self.rooted_owner(owner, false)?;
        let path = directory.join(format!("{id}.json"));
        if !regular_file(&path) {
            return Err(StorageError::NotFound);
        }
        let path = Self::contained(&directory, &path)?;
        let mut stored = read_meta(&path)?;
        if stored.owner != owner || stored.id != id {
            return Err(StorageError::NotFound);
        }
        stored.expires_at = None;
        let json = serde_json::to_vec(&stored).map_err(|_| StorageError::Failed)?;
        replace_sidecar(&path, &json)?;
        Ok(stored)
    }

    async fn read(&self, owner: Uuid, id: Uuid) -> Result<(StoredFile, Vec<u8>), StorageError> {
        let meta = self.metadata(owner, id).await?;
        if expired(&meta, unix_now()) {
            return Err(StorageError::Expired);
        }
        let directory = self.rooted_owner(owner, false)?;
        let path = directory.join(id.to_string());
        if !regular_file(&path) {
            return Err(StorageError::NotFound);
        }
        let path = Self::contained(&directory, &path)?;
        let bytes = std::fs::read(path).map_err(|_| StorageError::NotFound)?;
        if !bytes_match(&meta, &bytes) {
            return Err(StorageError::Failed);
        }
        Ok((meta, bytes))
    }

    async fn delete(&self, owner: Uuid, id: Uuid) -> Result<(), StorageError> {
        let directory = self.rooted_owner(owner, false)?;
        let file = directory.join(id.to_string());
        if !regular_file(&file) {
            return Err(StorageError::NotFound);
        }
        let file = Self::contained(&directory, &file)?;
        let meta = directory.join(format!("{id}.json"));
        std::fs::remove_file(file).map_err(|_| StorageError::NotFound)?;
        if regular_file(&meta) {
            if let Ok(meta) = Self::contained(&directory, &meta) {
                let _ = std::fs::remove_file(meta);
            }
        }
        Ok(())
    }

    async fn exists(&self, owner: Uuid, id: Uuid) -> Result<bool, StorageError> {
        match self.metadata(owner, id).await {
            Ok(meta) if !expired(&meta, unix_now()) => Ok(true),
            Ok(_) => Ok(false),
            Err(StorageError::NotFound) => Ok(false),
            Err(error) => Err(error),
        }
    }

    async fn metadata(&self, owner: Uuid, id: Uuid) -> Result<StoredFile, StorageError> {
        let directory = self.rooted_owner(owner, false)?;
        let path = directory.join(format!("{id}.json"));
        if !regular_file(&path) {
            return Err(StorageError::NotFound);
        }
        let path = Self::contained(&directory, &path)?;
        let bytes = std::fs::read(path).map_err(|_| StorageError::NotFound)?;
        let stored: StoredFile =
            serde_json::from_slice(&bytes).map_err(|_| StorageError::Failed)?;
        if stored.owner != owner || stored.id != id {
            return Err(StorageError::NotFound);
        }
        Ok(stored)
    }
}

fn ensure_regular_inside(root: &Path, path: &Path) -> Result<(), StorageError> {
    if !regular_file(path) {
        return Err(StorageError::Failed);
    }
    let root = canonicalize_existing(root)?;
    let canonical = canonicalize_existing(path)?;
    if canonical.starts_with(&root) {
        Ok(())
    } else {
        let _ = std::fs::remove_file(path);
        Err(StorageError::Failed)
    }
}

fn canonicalize_existing(path: &Path) -> Result<PathBuf, StorageError> {
    match std::fs::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(StorageError::NotFound),
        Err(_) => Err(StorageError::Failed),
    }
}

/// Removes every tracked path unless [`PendingFiles::commit`] ran.
#[derive(Default)]
struct PendingFiles {
    paths: Vec<PathBuf>,
    keep: bool,
}

impl PendingFiles {
    fn track(&mut self, path: PathBuf) {
        self.paths.push(path);
    }

    fn commit(mut self) {
        self.keep = true;
    }
}

impl Drop for PendingFiles {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for path in &self.paths {
            let _ = std::fs::remove_file(path);
        }
    }
}

// Shared upload validation and metadata construction for local and future
// remote storage. This function performs no I/O.
pub(crate) fn prepare_file(
    owner: Uuid,
    original_name: &str,
    bytes: &[u8],
    expires_at: Option<i64>,
    max_bytes: u64,
    allow: &[String],
    check: Option<&dyn BeforeSave>,
) -> Result<StoredFile, StorageError> {
    if bytes.len() as u64 > max_bytes {
        return Err(StorageError::TooLarge);
    }
    if let Some(check) = check {
        check.check(original_name, bytes)?;
    }
    let content_type = detect_type(bytes).ok_or(StorageError::TypeRejected)?;
    if !allow.iter().any(|allowed| allowed == content_type)
        || !extension_matches(original_name, content_type)
    {
        return Err(StorageError::TypeRejected);
    }
    Ok(StoredFile {
        id: Uuid::new_v4(),
        owner,
        original_name: sanitize_name(original_name),
        content_type: content_type.to_owned(),
        size: bytes.len() as u64,
        created_at: unix_now(),
        expires_at,
        sha256: hex(Sha256::digest(bytes)),
    })
}

pub(crate) fn bytes_match(meta: &StoredFile, bytes: &[u8]) -> bool {
    if bytes.len() as u64 != meta.size {
        return false;
    }
    meta.sha256.is_empty() || hex(Sha256::digest(bytes)) == meta.sha256
}

fn replace_sidecar(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return Err(StorageError::Failed);
    };
    let Some(parent) = path.parent() else {
        return Err(StorageError::Failed);
    };
    let temporary = parent.join(format!("{stem}.json.tmp"));
    write_new(&temporary, bytes)?;
    if std::fs::rename(&temporary, path).is_ok() {
        return Ok(());
    }
    if std::fs::remove_file(path).is_err() {
        let _ = std::fs::remove_file(&temporary);
        return Err(StorageError::Failed);
    }
    if std::fs::rename(&temporary, path).is_err() {
        Err(StorageError::Failed)
    } else {
        Ok(())
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| StorageError::Failed)?;
    std::io::Write::write_all(&mut file, bytes).map_err(|_| StorageError::Failed)?;
    Ok(())
}

/// Optional gate before [`LocalStorage`] creates a file.
pub trait BeforeSave: Send + Sync {
    fn check(&self, original_name: &str, bytes: &[u8]) -> Result<(), StorageError>;
}

/// Bounds for [`inspect_image`]. Zero width or height is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageLimits {
    pub max_bytes: u64,
    pub max_width: u32,
    pub max_height: u32,
    pub max_pixels: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    pub format: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Checks a PNG or JPEG header, its declared size and that the container ends.
///
/// PNG chunks are not inflated and JPEG scans are not decoded. A later decoder
/// can still use more memory than `max_pixels` if it ignores these numbers.
/// [`detect_type`] only looks at a signature and is a weaker check.
pub fn inspect_image(bytes: &[u8], limits: ImageLimits) -> Result<ImageInfo, StorageError> {
    if bytes.len() as u64 > limits.max_bytes {
        return Err(StorageError::TooLarge);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        inspect_png(bytes, limits)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        inspect_jpeg(bytes, limits)
    } else {
        Err(StorageError::InvalidImage)
    }
}

/// Rejects images that fail [`inspect_image`].
pub struct ImageHeaderCheck {
    pub limits: ImageLimits,
}

impl BeforeSave for ImageHeaderCheck {
    fn check(&self, _original_name: &str, bytes: &[u8]) -> Result<(), StorageError> {
        inspect_image(bytes, self.limits).map(|_| ())
    }
}

fn inspect_png(bytes: &[u8], limits: ImageLimits) -> Result<ImageInfo, StorageError> {
    if bytes.len() < 33 {
        return Err(StorageError::InvalidImage);
    }
    let mut offset = 8;
    let mut info = None;
    let mut ended = false;
    while offset + 8 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        let data_at = offset + 8;
        let Some(next) = data_at
            .checked_add(length)
            .and_then(|value| value.checked_add(4))
        else {
            return Err(StorageError::InvalidImage);
        };
        if next > bytes.len() {
            return Err(StorageError::InvalidImage);
        }
        if kind == b"IHDR" {
            if length != 13 || info.is_some() {
                return Err(StorageError::InvalidImage);
            }
            let width = u32::from_be_bytes(bytes[data_at..data_at + 4].try_into().unwrap());
            let height = u32::from_be_bytes(bytes[data_at + 4..data_at + 8].try_into().unwrap());
            check_dimensions(width, height, limits)?;
            info = Some(ImageInfo {
                format: "image/png",
                width,
                height,
            });
        } else if kind == b"IEND" {
            if length != 0 {
                return Err(StorageError::InvalidImage);
            }
            ended = true;
            break;
        }
        offset = next;
    }
    if !ended {
        return Err(StorageError::InvalidImage);
    }
    info.ok_or(StorageError::InvalidImage)
}

fn inspect_jpeg(bytes: &[u8], limits: ImageLimits) -> Result<ImageInfo, StorageError> {
    if bytes.len() < 4 {
        return Err(StorageError::InvalidImage);
    }
    let mut offset = 2;
    let mut info = None;
    let mut ended = false;
    while offset < bytes.len() {
        if bytes[offset] != 0xFF {
            return Err(StorageError::InvalidImage);
        }
        while offset < bytes.len() && bytes[offset] == 0xFF {
            offset += 1;
        }
        if offset >= bytes.len() {
            break;
        }
        let marker = bytes[offset];
        offset += 1;
        if marker == 0xD9 {
            ended = true;
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if offset + 2 > bytes.len() {
            return Err(StorageError::InvalidImage);
        }
        let length = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        if length < 2 || offset + length > bytes.len() {
            return Err(StorageError::InvalidImage);
        }
        if matches!(marker, 0xC0..=0xC2) && length >= 7 {
            let height = u16::from_be_bytes([bytes[offset + 3], bytes[offset + 4]]) as u32;
            let width = u16::from_be_bytes([bytes[offset + 5], bytes[offset + 6]]) as u32;
            check_dimensions(width, height, limits)?;
            info = Some(ImageInfo {
                format: "image/jpeg",
                width,
                height,
            });
        }
        offset += length;
    }
    if !ended {
        return Err(StorageError::InvalidImage);
    }
    info.ok_or(StorageError::InvalidImage)
}

fn check_dimensions(width: u32, height: u32, limits: ImageLimits) -> Result<(), StorageError> {
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if width == 0
        || height == 0
        || width > limits.max_width
        || height > limits.max_height
        || pixels > limits.max_pixels
    {
        Err(StorageError::InvalidImage)
    } else {
        Ok(())
    }
}

pub fn detect_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if bytes.starts_with(b"MZ") || bytes.starts_with(b"\x7fELF") {
        return None;
    }
    if looks_plain_text(bytes) {
        return Some("text/plain");
    }
    None
}

fn looks_plain_text(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes.len() <= 1_048_576
        && !contains_markup(bytes)
        && bytes
            .iter()
            .all(|byte| matches!(byte, b'\n' | b'\r' | b'\t' | 0x20..=0x7f))
}

fn contains_markup(bytes: &[u8]) -> bool {
    let lower = bytes.to_ascii_lowercase();
    lower
        .windows(5)
        .any(|window| window == b"<html" || window == b"<svg " || window == b"<script")
        || lower.windows(4).any(|window| window == b"<svg")
}

pub fn sanitize_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("file");
    let cleaned: String = base
        .chars()
        .filter(|char| char.is_ascii_alphanumeric() || matches!(char, '.' | '-' | '_'))
        .take(80)
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|char| char == '.') {
        "file".to_owned()
    } else {
        cleaned
    }
}

fn extension_matches(name: &str, content_type: &str) -> bool {
    let Some(extension) = std::path::Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
    else {
        return true;
    };
    let expected = match extension.to_ascii_lowercase().as_str() {
        "txt" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ => return false,
    };
    expected == content_type
}

fn expired(file: &StoredFile, now: i64) -> bool {
    file.expires_at.is_some_and(|expires| expires <= now)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}

fn managed_id(name: &str) -> Option<&str> {
    let stem = name
        .strip_suffix(".partial")
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name);
    Uuid::parse_str(stem).is_ok().then_some(stem)
}

fn read_meta(path: &Path) -> Result<StoredFile, StorageError> {
    let bytes = std::fs::read(path).map_err(|_| StorageError::NotFound)?;
    serde_json::from_slice(&bytes).map_err(|_| StorageError::Failed)
}

#[cfg(test)]
mod tests {
    use super::{detect_type, sanitize_name, LocalStorage};
    use crate::Storage;
    use uuid::Uuid;

    #[tokio::test]
    async fn stored_file_sha256_matches_the_fixed_digest() {
        let root = std::env::temp_dir().join(format!("fexu-sha-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&root, 64, &["text/plain"]).unwrap();
        let stored = storage
            .save(Uuid::nil(), "notes.txt", b"hello fexu")
            .await
            .unwrap();
        assert_eq!(
            stored.sha256,
            "7b9029e3d8166382a8df80877dea98730b557ad7a5f69564c1de1f6ae867b81a"
        );
        assert_eq!(stored.sha256.len(), 64);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn stores_reads_and_isolates_owners() {
        let root = std::env::temp_dir().join(format!("fexu-storage-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&root, 32, &["text/plain", "image/png"]).unwrap();
        let ada = Uuid::new_v4();
        let grace = Uuid::new_v4();
        let stored = storage
            .save(ada, "../secret.txt", b"hello fexu")
            .await
            .unwrap();
        let again = storage
            .save(ada, "../secret.txt", b"hello fexu")
            .await
            .unwrap();
        assert_ne!(stored.id, again.id);
        assert_eq!(stored.original_name, "secret.txt");
        assert_ne!(stored.id.to_string(), stored.original_name);
        let (_, bytes) = storage.read(ada, stored.id).await.unwrap();
        assert_eq!(bytes, b"hello fexu");
        assert!(storage.read(grace, stored.id).await.is_err());
        storage.delete(ada, stored.id).await.unwrap();
        assert!(storage.read(ada, stored.id).await.is_err());
        assert!(storage
            .save(ada, "big.txt", b"0123456789abcdef0123456789abcdef!!!")
            .await
            .is_err());
        assert!(storage
            .save(ada, "page.html", b"<html>nope</html>")
            .await
            .is_err());
        assert_eq!(detect_type(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(sanitize_name("../../etc/passwd"), "passwd");
        let _ = std::fs::remove_dir_all(root);
    }

    fn limits() -> super::ImageLimits {
        super::ImageLimits {
            max_bytes: 1024,
            max_width: 8,
            max_height: 8,
            max_pixels: 16,
        }
    }

    fn png(width: u32, height: u32, end: bool) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        if end {
            bytes.extend_from_slice(&0u32.to_be_bytes());
            bytes.extend_from_slice(b"IEND");
            bytes.extend_from_slice(&[0, 0, 0, 0]);
        }
        bytes
    }

    #[test]
    fn image_header_check_rejects_truncated_and_oversized_images() {
        let image = png(1, 1, true);
        let info = super::inspect_image(&image, limits()).unwrap();
        assert_eq!(info.format, "image/png");
        assert_eq!((info.width, info.height), (1, 1));
        assert!(super::inspect_image(&image[..20], limits()).is_err());
        assert!(super::inspect_image(&png(32, 1, true), limits()).is_err());
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x00,
            0x00, 0xFF, 0xD9,
        ];
        assert_eq!(
            super::inspect_image(&jpeg, limits()).unwrap().format,
            "image/jpeg"
        );
        assert!(super::inspect_image(&jpeg[..jpeg.len() - 2], limits()).is_err());
        assert!(super::inspect_image(b"%PDF-1.7", limits()).is_err());
    }

    #[tokio::test]
    async fn before_save_hook_rejects_without_writing() {
        let root = std::env::temp_dir().join(format!("fexu-image-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&root, 1024, &["image/png"])
            .unwrap()
            .with_check(std::sync::Arc::new(super::ImageHeaderCheck {
                limits: limits(),
            }));
        let owner = Uuid::new_v4();
        let rejected = storage
            .save(owner, "broken.png", b"\x89PNG\r\n\x1a\nnope")
            .await;
        assert!(matches!(rejected, Err(super::StorageError::InvalidImage)));
        let entries = std::fs::read_dir(&root).unwrap().count();
        assert_eq!(entries, 0);
        storage
            .save(owner, "ok.png", &png(1, 1, true))
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn lifecycle_quota_names_and_reopen_stay_inside_the_root() {
        let root = std::env::temp_dir().join(format!("fexu-life-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&root, 64, &["text/plain", "image/png", "image/jpeg"])
            .unwrap()
            .with_quota(1, 0);
        let owner = Uuid::new_v4();
        let other = Uuid::new_v4();
        let stored = storage
            .save_until(owner, "..\\notes.txt", b"hello", Some(50))
            .await
            .unwrap();
        assert_eq!(stored.original_name, "notes.txt");
        assert!(!stored.sha256.is_empty());
        assert!(storage.save(owner, "second.txt", b"more").await.is_err());
        assert!(storage
            .save(owner, "photo.png", &[0xFF, 0xD8, 0xFF, b'x'])
            .await
            .is_err());
        assert_eq!(sanitize_name(".."), "file");
        assert_eq!(sanitize_name("a\0b.txt"), "ab.txt");
        assert!(storage.read(owner, stored.id).await.is_err());
        let outside = root
            .join("..")
            .join(format!("fexu-outside-{}", Uuid::new_v4()));
        std::fs::write(&outside, b"secret").unwrap();
        assert!(LocalStorage::contained(&root, &outside).is_err());
        let _ = std::fs::remove_file(&outside);
        let directory = root.join(owner.to_string());
        std::fs::write(
            directory.join(format!("{}.partial", Uuid::new_v4())),
            b"partial",
        )
        .unwrap();
        std::fs::write(directory.join(format!("{}.json", Uuid::new_v4())), b"{}").unwrap();
        let report = storage.cleanup_orphans(60).unwrap();
        assert!(report.removed_partials >= 1);
        assert!(report.removed_orphans >= 1);
        assert!(report.removed_expired >= 1);
        assert!(storage.read(owner, stored.id).await.is_err());
        let kept = LocalStorage::open(&root, 64, &["text/plain"])
            .unwrap()
            .save(owner, "again.txt", b"kept")
            .await
            .unwrap();
        drop(storage);
        let reopened = LocalStorage::open(&root, 64, &["text/plain"]).unwrap();
        let (_, bytes) = reopened.read(owner, kept.id).await.unwrap();
        assert_eq!(bytes, b"kept");
        assert!(matches!(
            reopened.read_for(other, owner, kept.id).await,
            Err(super::StorageError::Forbidden)
        ));
        assert!(reopened.purge_owner(owner).unwrap() >= 2);
        let old = serde_json::from_str::<super::StoredFile>(
            &format!(
                "{{\"id\":\"{}\",\"owner\":\"{}\",\"original_name\":\"old.txt\",\"content_type\":\"text/plain\",\"size\":1}}",
                Uuid::nil(),
                owner
            ),
        )
        .unwrap();
        assert_eq!(old.sha256, "");
        assert!(old.expires_at.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn concurrent_uploads_keep_distinct_ids() {
        let root = std::env::temp_dir().join(format!("fexu-race-{}", Uuid::new_v4()));
        let storage = std::sync::Arc::new(
            LocalStorage::open(&root, 64, &["text/plain"])
                .unwrap()
                .with_quota(8, 0),
        );
        let owner = Uuid::new_v4();
        let left = storage.clone();
        let right = storage.clone();
        let (first, second) = tokio::join!(
            left.save(owner, "a.txt", b"one"),
            right.save(owner, "b.txt", b"two"),
        );
        let first = first.expect("left");
        let second = second.expect("right");
        assert_ne!(first.id, second.id);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn parallel_uploads_stop_at_the_quota() {
        let root = std::env::temp_dir().join(format!("fexu-quota-{}", Uuid::new_v4()));
        let storage = std::sync::Arc::new(
            LocalStorage::open(&root, 64, &["text/plain"])
                .unwrap()
                .with_quota(1, 32),
        );
        let owner = Uuid::new_v4();
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let storage = storage.clone();
            tasks.push(tokio::spawn(async move {
                storage.save(owner, "notes.txt", b"hello").await
            }));
        }
        let mut stored = 0usize;
        for task in tasks {
            if task.await.expect("join").is_ok() {
                stored += 1;
            }
        }
        assert_eq!(stored, 1);
        let data_files = std::fs::read_dir(root.join(owner.to_string()))
            .expect("owner")
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| Uuid::parse_str(name).is_ok())
            })
            .count();
        assert_eq!(data_files, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn traversal_mime_partials_and_symlinks_do_not_escape() {
        let root = std::env::temp_dir().join(format!("fexu-escape-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&root, 64, &["text/plain"]).unwrap();
        let owner = Uuid::new_v4();
        let stored = storage
            .save(owner, r"C:\Windows\system32\notes.txt", b"hello")
            .await
            .unwrap();
        assert_eq!(stored.original_name, "notes.txt");
        assert!(root
            .join(owner.to_string())
            .join(stored.id.to_string())
            .is_file());
        assert!(!root.join("Windows").exists());
        assert!(storage.save(owner, "notes.png", b"hello").await.is_err());
        assert!(storage.save(owner, "notes.exe", b"hello").await.is_err());
        let orphan = Uuid::new_v4();
        std::fs::write(
            root.join(owner.to_string()).join(orphan.to_string()),
            b"cut",
        )
        .unwrap();
        let report = storage.cleanup_orphans(0).unwrap();
        assert!(report.removed_orphans >= 1);
        assert!(!root
            .join(owner.to_string())
            .join(orphan.to_string())
            .exists());
        let (_, bytes) = storage.read(owner, stored.id).await.unwrap();
        assert_eq!(bytes, b"hello");

        let outside = std::env::temp_dir().join(format!("fexu-link-target-{}", Uuid::new_v4()));
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
        let linked_owner = Uuid::new_v4();
        if link_created_or_windows_privilege_missing(link_dir(
            &outside,
            &root.join(linked_owner.to_string()),
        )) {
            assert!(storage
                .save(linked_owner, "notes.txt", b"leaked")
                .await
                .is_err());
            assert_eq!(
                std::fs::read(outside.join("secret.txt")).unwrap(),
                b"secret"
            );
            assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);

            let data = root.join(owner.to_string()).join(stored.id.to_string());
            std::fs::remove_file(&data).unwrap();
            if link_created_or_windows_privilege_missing(link_file(
                &outside.join("secret.txt"),
                &data,
            )) {
                assert!(storage.read(owner, stored.id).await.is_err());
                storage.cleanup_orphans(0).unwrap();
                assert_eq!(
                    std::fs::read(outside.join("secret.txt")).unwrap(),
                    b"secret"
                );
            }
            assert_eq!(storage.purge_owner(linked_owner).unwrap(), 1);
        }
        assert!(outside.join("secret.txt").is_file());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn an_uncommitted_write_removes_the_partial_file() {
        let root = std::env::temp_dir().join(format!("fexu-pending-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let partial = root.join("job.partial");
        let data = root.join("job");
        let sidecar = root.join("job.json");
        std::fs::write(&partial, b"cut").unwrap();
        {
            let mut pending = super::PendingFiles::default();
            pending.track(partial.clone());
            pending.track(data.clone());
            pending.track(sidecar.clone());
        }
        assert!(!partial.exists());
        std::fs::write(&data, b"kept").unwrap();
        {
            let mut pending = super::PendingFiles::default();
            pending.track(data.clone());
            pending.commit();
        }
        assert_eq!(std::fs::read(&data).unwrap(), b"kept");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn tampered_bytes_are_not_returned_and_names_cannot_spoof_a_type() {
        let root = std::env::temp_dir().join(format!("fexu-tamper-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(
            &root,
            32,
            &["text/plain", "image/png", "image/gif", "application/pdf"],
        )
        .unwrap();
        let owner = Uuid::new_v4();
        let other = Uuid::new_v4();
        for name in [
            "../notes.txt",
            "..\\notes.txt",
            "/etc/notes.txt",
            r"C:\Windows\notes.txt",
            "notes.txt\r\nX-Injected: 1",
            ".htaccess",
        ] {
            let stored = storage.save(owner, name, b"hello").await;
            match stored {
                Ok(stored) => {
                    assert!(!stored.original_name.contains(['/', '\\', '\r', '\n']));
                    assert!(root
                        .join(owner.to_string())
                        .join(stored.id.to_string())
                        .is_file());
                }
                Err(super::StorageError::TypeRejected) => {}
                Err(error) => panic!("unexpected {error:?} for {name}"),
            }
        }
        assert!(!root.join("etc").exists());
        assert!(!root.join("Windows").exists());
        assert!(matches!(
            storage.save(owner, "notes.png", b"hello").await,
            Err(super::StorageError::TypeRejected)
        ));
        assert!(matches!(
            storage.save(owner, "notes.txt.exe", b"hello").await,
            Err(super::StorageError::TypeRejected)
        ));
        assert!(matches!(
            storage.save(owner, "notes.txt.", b"hello").await,
            Err(super::StorageError::TypeRejected)
        ));
        assert!(matches!(
            storage.save(owner, "empty.txt", b"").await,
            Err(super::StorageError::TypeRejected)
        ));
        assert!(matches!(
            storage
                .save(owner, "big.txt", b"0123456789abcdef0123456789abcdef!")
                .await,
            Err(super::StorageError::TooLarge)
        ));
        assert_eq!(super::detect_type(b"GIF89a"), Some("image/gif"));
        assert!(super::inspect_image(b"\x89PNG\r\n\x1a\ncut", limits()).is_err());
        assert!(super::inspect_image(b"GIF89a", limits()).is_err());

        let stored = storage.save(owner, "notes.txt", b"hello").await.unwrap();
        let data = root.join(owner.to_string()).join(stored.id.to_string());
        std::fs::write(&data, b"hellp").unwrap();
        assert!(matches!(
            storage.read(owner, stored.id).await,
            Err(super::StorageError::Failed)
        ));
        assert!(data.is_file());
        std::fs::write(&data, b"hello").unwrap();
        let (_, bytes) = storage.read(owner, stored.id).await.unwrap();
        assert_eq!(bytes, b"hello");
        std::fs::write(&data, b"hi").unwrap();
        assert!(storage.read(owner, stored.id).await.is_err());

        let legacy = Uuid::new_v4();
        let directory = root.join(owner.to_string());
        std::fs::write(directory.join(legacy.to_string()), b"hello").unwrap();
        std::fs::write(
            directory.join(format!("{legacy}.json")),
            format!(
                "{{\"id\":\"{legacy}\",\"owner\":\"{owner}\",\"original_name\":\"old.txt\",\"content_type\":\"text/plain\",\"size\":5}}"
            ),
        )
        .unwrap();
        let (meta, bytes) = storage.read(owner, legacy).await.unwrap();
        assert_eq!(bytes, b"hello");
        assert!(meta.sha256.is_empty());
        assert!(matches!(
            storage.read_for(other, owner, legacy).await,
            Err(super::StorageError::Forbidden)
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    // Windows without Developer Mode or SeCreateSymbolicLinkPrivilege returns
    // ERROR_PRIVILEGE_NOT_HELD (1314). Only that specific environment constraint
    // may skip the symlink assertions; all other failures are test failures.
    fn link_created_or_windows_privilege_missing(result: std::io::Result<()>) -> bool {
        match result {
            Ok(()) => true,
            #[cfg(windows)]
            Err(error) if error.raw_os_error() == Some(1314) => false,
            Err(error) => panic!("unexpected symlink creation failure: {error}"),
        }
    }

    fn link_dir(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
        #[cfg(windows)]
        return std::os::windows::fs::symlink_dir(target, link);
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, link);
        #[cfg(not(any(unix, windows)))]
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks are not supported on this platform",
        ))
    }

    fn link_file(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
        #[cfg(windows)]
        return std::os::windows::fs::symlink_file(target, link);
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, link);
        #[cfg(not(any(unix, windows)))]
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks are not supported on this platform",
        ))
    }
}

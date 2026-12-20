//! Durable, capped, newest-first history of saved captures.

use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A capture identifier: the on-disk path of a saved capture. Kept as a
/// string so the Editor can reopen the image directly.
pub type CaptureId = String;

const HISTORY_FILE_VERSION: u8 = 2;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone)]
pub(crate) struct HistoryEntry {
    pub path: CaptureId,
    root: PathBuf,
    pub library: LibraryMetadata,
}

impl HistoryEntry {
    pub(crate) fn verified_path(&self) -> Option<PathBuf> {
        match check_stored_capture(
            Path::new(&self.path),
            &self.root,
            self.library.registered_save,
        ) {
            CaptureCheck::Valid(entry) => Some(PathBuf::from(entry.path)),
            CaptureCheck::Unavailable(_) | CaptureCheck::Missing | CaptureCheck::Invalid => None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LibraryMetadata {
    pub created_at: u64,
    pub source_app: Option<String>,
    pub favorite: bool,
    pub pinned: bool,
    pub collections: Vec<String>,
    pub managed_copy: bool,
    pub(crate) registered_save: bool,
    pub saved_version: Option<FileVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct FileVersion {
    pub size: u64,
    modified_nanos: u128,
    #[serde(default)]
    created_nanos: Option<u128>,
    #[cfg(unix)]
    #[serde(default)]
    inode: u64,
    #[cfg(unix)]
    #[serde(default)]
    device: u64,
}

impl FileVersion {
    pub fn read(path: &Path) -> Option<Self> {
        let metadata = fs::symlink_metadata(path).ok()?;
        if !metadata.file_type().is_file() {
            return None;
        }
        let modified_nanos = metadata
            .modified()
            .ok()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let created_nanos = metadata
            .created()
            .ok()
            .and_then(|created| created.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|created| created.as_nanos());
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            size: metadata.len(),
            modified_nanos,
            created_nanos,
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(unix)]
            device: metadata.dev(),
        })
    }

    pub fn key(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut hash);
        format!("{}-{}", self.modified_nanos, hash.finish())
    }

    fn modified_millis(&self) -> u64 {
        (self.modified_nanos / 1_000_000)
            .try_into()
            .unwrap_or(u64::MAX)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LibrarySettings {
    pub ocr_enabled: bool,
    pub remember_copies: bool,
    pub private_mode: bool,
    pub excluded_apps: Vec<String>,
    pub max_age_days: Option<u32>,
    pub max_items: usize,
    pub max_size_mib: Option<u32>,
}

impl Default for LibrarySettings {
    fn default() -> Self {
        Self {
            ocr_enabled: false,
            remember_copies: false,
            private_mode: false,
            excluded_apps: Vec::new(),
            max_age_days: None,
            max_items: 500,
            max_size_mib: None,
        }
    }
}

impl LibrarySettings {
    pub fn accepts(&self, source_app: Option<&str>) -> bool {
        !self.private_mode && !self.excludes(source_app)
    }

    pub fn excludes(&self, source_app: Option<&str>) -> bool {
        source_app.is_some_and(|app| {
            let app = app.trim().to_lowercase();
            self.excluded_apps
                .iter()
                .any(|excluded| excluded.to_lowercase() == app)
        })
    }
}

#[derive(Serialize, Deserialize)]
struct PersistedHistory {
    version: u8,
    entries: Vec<PersistedEntry>,
    #[serde(default)]
    settings: LibrarySettings,
    #[serde(default)]
    collections: Vec<String>,
    #[serde(default)]
    clipboard_generation: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct PersistedEntry {
    path: String,
    root: String,
    #[serde(default)]
    library: LibraryMetadata,
}

enum CaptureCheck {
    Valid(HistoryEntry),
    Unavailable(HistoryEntry),
    Missing,
    Invalid,
}

/// Capped, newest-first history. The optional persistence path is set by
/// `load_or_migrate`; a normal in-memory instance remains useful in unit tests.
#[derive(Clone)]
pub struct CaptureHistory {
    store: VecDeque<HistoryEntry>,
    cap: usize,
    persistence_path: Option<PathBuf>,
    pub(crate) library_settings: LibrarySettings,
    pub(crate) collections: Vec<String>,
    pub(crate) index_running: bool,
    pub(crate) index_epoch: u64,
    pub(crate) loaded_library_snapshot: bool,
    pub(crate) clipboard_generation: Option<String>,
}

impl CaptureHistory {
    pub fn new(cap: usize) -> Self {
        CaptureHistory {
            store: VecDeque::new(),
            cap,
            persistence_path: None,
            library_settings: LibrarySettings::default(),
            collections: Vec::new(),
            index_running: false,
            index_epoch: 0,
            loaded_library_snapshot: false,
            clipboard_generation: None,
        }
    }

    pub fn with_persistence_path(cap: usize, path: PathBuf) -> Self {
        let mut history = Self::new(cap);
        history.persistence_path = Some(path);
        history
    }

    /// Load the saved history, or perform the one-time migration from the
    /// configured save directory when no history file has ever been written.
    /// The history file itself is the migration marker, including when it
    /// records an empty gallery after the user removed every item.
    pub fn load_or_migrate(
        history_path: &Path,
        save_dir: &Path,
        cap: usize,
    ) -> Result<Self, String> {
        let mut history = Self::with_persistence_path(cap, history_path.to_path_buf());

        match fs::symlink_metadata(history_path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                let bytes = fs::read(history_path).map_err(|e| {
                    format!("failed to read history {}: {e}", history_path.display())
                })?;
                let snapshot = match serde_json::from_slice::<PersistedHistory>(&bytes) {
                    Ok(snapshot) => snapshot,
                    Err(_) => {
                        // Preserve a corrupt or future-format file. Its
                        // existence still suppresses the one-time migration.
                        history.persistence_path = None;
                        return Ok(history);
                    }
                };
                if !matches!(snapshot.version, 1 | HISTORY_FILE_VERSION) {
                    // An older app must not overwrite history written by a
                    // newer version it does not understand.
                    history.persistence_path = None;
                    return Ok(history);
                }
                history.loaded_library_snapshot = snapshot.version == HISTORY_FILE_VERSION;
                history.library_settings = snapshot.settings;
                history.collections = snapshot.collections;
                history.clipboard_generation = snapshot.clipboard_generation;
                if cap > 0 {
                    let mut seen = HashSet::new();
                    for entry in snapshot.entries {
                        let mut metadata = entry.library;
                        let mut entry = match check_stored_capture(
                            Path::new(&entry.path),
                            Path::new(&entry.root),
                            metadata.registered_save,
                        ) {
                            CaptureCheck::Valid(entry) => {
                                if metadata.created_at == 0 && !metadata.managed_copy {
                                    metadata = entry.library.clone();
                                }
                                entry
                            }
                            CaptureCheck::Unavailable(entry) => entry,
                            CaptureCheck::Missing | CaptureCheck::Invalid => continue,
                        };
                        entry.library = metadata;
                        if seen.insert(entry.path.clone()) {
                            history.store.push_back(entry);
                            if history.store.len() == cap {
                                break;
                            }
                        }
                    }
                }
                // Rewrite a normalized snapshot so missing files, invalid
                // entries, and any over-cap data stay removed on later runs.
                // An unavailable capture remains in memory and on disk if
                // possible; a temporary cleanup write failure must not turn a
                // successfully loaded snapshot into an empty history.
                if let Err(error) = history.persist() {
                    eprintln!("[eisen] failed to persist normalized history: {error}");
                }
            }
            Ok(_) => {
                return Err(format!(
                    "history path is not a regular file: {}",
                    history_path.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                history.store = migrate_save_directory(save_dir, cap)?;
                if let Err(error) = history.persist() {
                    eprintln!("[eisen] failed to persist migrated history: {error}");
                }
            }
            Err(error) => {
                return Err(format!(
                    "failed to inspect history {}: {error}",
                    history_path.display()
                ));
            }
        }

        Ok(history)
    }

    /// Record a capture; the newest entry sits at the front.
    pub fn push(&mut self, id: CaptureId) {
        let path = PathBuf::from(&id);
        let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let entry = normalize_capture(&path, &root).unwrap_or(HistoryEntry {
            path: id,
            root,
            library: LibraryMetadata::default(),
        });
        self.store.retain(|stored| stored.path != entry.path);
        self.store.push_front(entry);
        while self.store.len() > self.cap {
            self.store.pop_back();
        }
    }

    /// The most recent captures, newest first.
    pub fn recent(&self) -> Vec<&CaptureId> {
        self.store.iter().map(|entry| &entry.path).collect()
    }

    /// Return a cached capture path only while a fresh filesystem check
    /// validates the file. Unavailable history rows remain visible in the
    /// gallery, but cannot authorize renderer path access during an outage.
    pub fn validated_capture_path(&self, requested: &Path) -> Option<PathBuf> {
        let entry = self
            .store
            .iter()
            .find(|entry| Path::new(&entry.path) == requested)?;
        entry.verified_path()
    }

    /// Return gallery paths after pruning removed or invalid files. The
    /// pruned list is persisted so external file removal cannot make an item
    /// reappear on the next launch.
    pub fn recent_paths(&mut self) -> Vec<CaptureId> {
        let mut pruned = false;
        self.store.retain_mut(|entry| {
            match check_stored_capture(
                Path::new(&entry.path),
                &entry.root,
                entry.library.registered_save,
            ) {
                CaptureCheck::Valid(normalized) | CaptureCheck::Unavailable(normalized) => {
                    entry.path = normalized.path;
                    entry.root = normalized.root;
                    if entry.library.created_at == 0 && normalized.library.created_at != 0 {
                        entry.library = normalized.library;
                        pruned = true;
                    }
                    true
                }
                CaptureCheck::Missing | CaptureCheck::Invalid => {
                    pruned = true;
                    false
                }
            }
        });
        if pruned {
            if let Err(error) = self.persist() {
                eprintln!("[eisen] failed to persist pruned history: {error}");
            }
        }
        self.store.iter().map(|entry| entry.path.clone()).collect()
    }

    /// The most recent capture id (the front of the deque).
    pub fn last(&self) -> Option<&CaptureId> {
        self.store.front().map(|entry| &entry.path)
    }

    /// Remove the first entry equal to `id`. Returns true if it was present.
    pub fn remove(&mut self, id: &str) -> bool {
        match self.store.iter().position(|entry| entry.path == id) {
            Some(pos) => {
                self.store.remove(pos);
                true
            }
            None => false,
        }
    }

    /// Remove and persist as one logical operation. A failed write restores
    /// the in-memory gallery, so the UI can safely roll back the removal.
    pub fn remove_and_persist(&mut self, id: &str) -> Result<bool, String> {
        let previous = self.store.clone();
        if !self.remove(id) {
            return Ok(false);
        }
        if let Err(error) = self.persist() {
            self.store = previous;
            return Err(error);
        }
        Ok(true)
    }

    /// Persist the current snapshot with a same-directory atomic replacement.
    pub fn persist(&self) -> Result<(), String> {
        let Some(path) = &self.persistence_path else {
            return Ok(());
        };

        let entries = self
            .store
            .iter()
            .filter_map(|entry| {
                match check_stored_capture(
                    Path::new(&entry.path),
                    &entry.root,
                    entry.library.registered_save,
                ) {
                    CaptureCheck::Valid(normalized) | CaptureCheck::Unavailable(normalized) => {
                        Some(PersistedEntry {
                            path: normalized.path,
                            root: normalized.root.to_string_lossy().into_owned(),
                            library: entry.library.clone(),
                        })
                    }
                    CaptureCheck::Missing | CaptureCheck::Invalid => None,
                }
            })
            .collect();
        let snapshot = PersistedHistory {
            version: HISTORY_FILE_VERSION,
            entries,
            settings: self.library_settings.clone(),
            collections: self.collections.clone(),
            clipboard_generation: self.clipboard_generation.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&snapshot)
            .map_err(|e| format!("failed to encode history: {e}"))?;
        write_atomic(path, &bytes)
    }

    pub(crate) fn has_persistence(&self) -> bool {
        self.persistence_path.is_some()
    }

    pub(crate) fn library_entries(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.store.iter()
    }

    pub(crate) fn library_entry_mut(&mut self, path: &str) -> Option<&mut HistoryEntry> {
        self.store.iter_mut().find(|entry| entry.path == path)
    }

    pub(crate) fn register_saved(
        &mut self,
        path: &Path,
        source_app: Option<&str>,
        managed_copy: bool,
        created_at: u64,
    ) -> Result<(), String> {
        let mut entry = path
            .parent()
            .and_then(|root| match check_capture(path, root, true) {
                CaptureCheck::Valid(entry) => Some(entry),
                _ => None,
            })
            .ok_or_else(|| "the saved capture could not be verified".to_string())?;
        entry.library.created_at = created_at;
        entry.library.source_app = source_app
            .map(str::trim)
            .filter(|app| !app.is_empty())
            .map(|app| app.chars().take(240).collect());
        entry.library.managed_copy = managed_copy;
        entry.library.registered_save = true;
        self.store.retain(|stored| stored.path != entry.path);
        self.store.push_front(entry);
        Ok(())
    }

    /// Retention protects pinned items, then assigns the available budget
    /// newest-first. User-owned PNGs are never moved by retention.
    pub(crate) fn apply_retention(&mut self, now: u64) {
        const DAY_MS: u64 = 86_400_000;
        let settings = &self.library_settings;
        let max_items = settings.max_items.min(self.cap);
        let oldest = settings
            .max_age_days
            .map(|days| now.saturating_sub(u64::from(days) * DAY_MS));
        let max_size = settings.max_size_mib.map(|mib| u64::from(mib) * 1_048_576);
        let size = |entry: &HistoryEntry| {
            FileVersion::read(Path::new(&entry.path))
                .or_else(|| entry.library.saved_version.clone())
                .map_or(0, |version| version.size)
        };
        let mut count = self
            .store
            .iter()
            .filter(|entry| entry.library.pinned)
            .count();
        let mut total = self
            .store
            .iter()
            .filter(|entry| entry.library.pinned)
            .fold(0u64, |total, item| total.saturating_add(size(item)));
        self.store.retain(|entry| {
            if entry.library.pinned {
                return true;
            }
            if count >= max_items
                || oldest.is_some_and(|date| {
                    entry.library.created_at != 0 && entry.library.created_at < date
                })
            {
                return false;
            }
            let next_total = total.saturating_add(size(entry));
            if max_size.is_some_and(|limit| next_total > limit) {
                return false;
            }
            count += 1;
            total = next_total;
            true
        });
    }

    pub fn len(&self) -> usize {
        self.store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }
}

fn migrate_save_directory(save_dir: &Path, cap: usize) -> Result<VecDeque<HistoryEntry>, String> {
    let mut entries = Vec::new();
    let root = match fs::canonicalize(save_dir) {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(VecDeque::new());
        }
        Err(error) => {
            return Err(format!(
                "failed to resolve capture directory {}: {error}",
                save_dir.display()
            ));
        }
    };
    let directory = fs::read_dir(&root)
        .map_err(|e| format!("failed to scan capture directory {}: {e}", root.display()))?;
    for item in directory {
        let item = item.map_err(|e| format!("failed to read capture directory entry: {e}"))?;
        let path = item.path();
        let Some(entry) = normalize_capture(&path, &root) else {
            continue;
        };
        let modified = item
            .metadata()
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        entries.push((modified, entry));
    }
    entries.sort_by(|(left_time, left), (right_time, right)| {
        right_time
            .cmp(left_time)
            .then_with(|| right.path.cmp(&left.path))
    });
    Ok(entries
        .into_iter()
        .take(cap)
        .map(|(_, entry)| entry)
        .collect())
}

/// Validate persisted or migrated paths before they become renderer roots:
/// require an absolute direct child of its recorded save directory, a regular
/// non-symlink EiSen PNG, and the PNG file signature. Canonicalization ensures
/// a symlinked parent cannot escape the recorded directory. I/O failures are
/// kept distinct from a confirmed missing file or a structurally invalid
/// capture so temporary access problems do not erase recoverable history.
fn check_stored_capture(path: &Path, root: &Path, registered_save: bool) -> CaptureCheck {
    match check_capture(path, root, registered_save) {
        CaptureCheck::Valid(entry) if Path::new(&entry.path) != path => CaptureCheck::Invalid,
        result => result,
    }
}

fn check_capture(path: &Path, root: &Path, registered_save: bool) -> CaptureCheck {
    let acceptable_name = |name: &std::ffi::OsStr| {
        if registered_save {
            Path::new(name)
                .extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        } else {
            is_capture_filename(name)
        }
    };
    if !path.is_absolute()
        || !root.is_absolute()
        || path
            .components()
            .chain(root.components())
            .any(|component| component == std::path::Component::ParentDir)
        || !path.file_name().is_some_and(acceptable_name)
    {
        return CaptureCheck::Invalid;
    }

    let unavailable_without_canonical_root = || {
        if path.parent() == Some(root) {
            CaptureCheck::Unavailable(HistoryEntry {
                path: path.to_string_lossy().into_owned(),
                root: root.to_path_buf(),
                library: LibraryMetadata::default(),
            })
        } else {
            CaptureCheck::Invalid
        }
    };

    let canonical_root = match fs::canonicalize(root) {
        Ok(root) if root.is_dir() => root,
        Ok(_) => return CaptureCheck::Invalid,
        Err(_) => return unavailable_without_canonical_root(),
    };

    let unavailable_entry = || {
        let parent_is_root = path
            .parent()
            .and_then(|parent| fs::canonicalize(parent).ok())
            .is_some_and(|parent| parent == canonical_root);
        if parent_is_root {
            CaptureCheck::Unavailable(HistoryEntry {
                path: path.to_string_lossy().into_owned(),
                root: canonical_root.clone(),
                library: LibraryMetadata::default(),
            })
        } else {
            CaptureCheck::Invalid
        }
    };
    let missing_entry = || match fs::canonicalize(root) {
        Ok(current_root) if current_root == canonical_root => CaptureCheck::Missing,
        Ok(_) => CaptureCheck::Invalid,
        Err(_) => unavailable_without_canonical_root(),
    };

    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => return CaptureCheck::Invalid,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return missing_entry(),
        Err(_) => return unavailable_entry(),
    }

    let canonical_path = match fs::canonicalize(path) {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return missing_entry(),
        Err(_) => return unavailable_entry(),
    };
    if canonical_path.parent() != Some(canonical_root.as_path())
        || !canonical_path.file_name().is_some_and(acceptable_name)
    {
        return CaptureCheck::Invalid;
    }

    let mut signature = [0; PNG_SIGNATURE.len()];
    let mut file = match File::open(&canonical_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return missing_entry(),
        Err(_) => {
            return CaptureCheck::Unavailable(HistoryEntry {
                path: canonical_path.to_string_lossy().into_owned(),
                root: canonical_root.clone(),
                library: LibraryMetadata::default(),
            });
        }
    };
    match file.read_exact(&mut signature) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return CaptureCheck::Invalid;
        }
        Err(_) => {
            return CaptureCheck::Unavailable(HistoryEntry {
                path: canonical_path.to_string_lossy().into_owned(),
                root: canonical_root.clone(),
                library: LibraryMetadata::default(),
            });
        }
    }
    if &signature != PNG_SIGNATURE {
        return CaptureCheck::Invalid;
    }

    let saved_version = FileVersion::read(&canonical_path);
    CaptureCheck::Valid(HistoryEntry {
        path: canonical_path.to_string_lossy().into_owned(),
        root: canonical_root,
        library: LibraryMetadata {
            created_at: saved_version
                .as_ref()
                .map_or(0, FileVersion::modified_millis),
            saved_version,
            ..LibraryMetadata::default()
        },
    })
}

fn normalize_capture(path: &Path, root: &Path) -> Option<HistoryEntry> {
    match check_capture(path, root, false) {
        CaptureCheck::Valid(entry) => Some(entry),
        CaptureCheck::Unavailable(_) | CaptureCheck::Missing | CaptureCheck::Invalid => None,
    }
}

pub(crate) fn is_capture_filename(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let Some(stamp_and_suffix) = name
        .strip_prefix("EiSen_")
        .and_then(|s| s.strip_suffix(".png"))
    else {
        return false;
    };
    if stamp_and_suffix.len() < 15 {
        return false;
    }
    let stamp = &stamp_and_suffix.as_bytes()[..15];
    if stamp[8] != b'_'
        || !stamp
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 8 || byte.is_ascii_digit())
    {
        return false;
    }
    let Some(suffix) = stamp_and_suffix.get(15..) else {
        return false;
    };
    match suffix {
        "" => true,
        suffix => suffix.strip_prefix('_').is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        }),
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("history path has no parent: {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| {
        format!(
            "failed to create history directory {}: {e}",
            parent.display()
        )
    })?;

    let mut temporary = None;
    for attempt in 0..32u32 {
        let candidate = parent.join(format!(".history-{}-{attempt}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "failed to create history snapshot in {}: {error}",
                    parent.display()
                ));
            }
        }
    }
    let (temporary_path, mut file) = temporary
        .ok_or_else(|| format!("could not reserve history snapshot in {}", parent.display()))?;
    let result = (|| {
        file.write_all(bytes)
            .map_err(|e| format!("failed to write history snapshot: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("failed to flush history snapshot: {e}"))?;
        drop(file);
        // The temporary lives beside the destination, so rename is a single
        // same-volume replacement on both Unix and Windows.
        fs::rename(&temporary_path, path)
            .map_err(|e| format!("failed to replace history {}: {e}", path.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write_png(dir: &Path, filename: &str) -> PathBuf {
        let path = dir.join(filename);
        fs::write(&path, PNG_SIGNATURE).expect("write PNG fixture");
        fs::canonicalize(path).expect("canonicalize PNG fixture")
    }

    fn load(path: &Path, save_dir: &Path, cap: usize) -> CaptureHistory {
        CaptureHistory::load_or_migrate(path, save_dir, cap).expect("load history")
    }

    fn paths(history: &CaptureHistory) -> Vec<String> {
        history.recent().into_iter().cloned().collect()
    }

    #[test]
    fn history_caps() {
        let mut h = CaptureHistory::new(3);
        for id in ["a", "b", "c", "d"] {
            h.push(id.to_string());
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.last(), Some(&"d".to_string()));
    }

    #[test]
    fn history_recent_is_newest_first() {
        let mut h = CaptureHistory::new(5);
        for id in ["a", "b", "c"] {
            h.push(id.to_string());
        }
        let recent: Vec<&str> = h.recent().into_iter().map(|s| s.as_str()).collect();
        assert_eq!(recent, ["c", "b", "a"]);
    }

    #[test]
    fn history_empty_reporting() {
        let h = CaptureHistory::new(3);
        assert!(h.is_empty());
        assert_eq!(h.len(), 0);
        assert_eq!(h.last(), None);
    }

    #[test]
    fn history_remove_present_drops_entry_and_keeps_order() {
        let mut h = CaptureHistory::new(5);
        for id in ["a", "b", "c"] {
            h.push(id.to_string());
        }
        assert!(h.remove("b"));
        let recent: Vec<&str> = h.recent().into_iter().map(|s| s.as_str()).collect();
        assert_eq!(recent, ["c", "a"]);
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn history_remove_absent_is_noop_false() {
        let mut h = CaptureHistory::new(5);
        for id in ["a", "b"] {
            h.push(id.to_string());
        }
        assert!(!h.remove("missing"));
        let recent: Vec<&str> = h.recent().into_iter().map(|s| s.as_str()).collect();
        assert_eq!(recent, ["b", "a"]);
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn history_remove_only_element_empties() {
        let mut h = CaptureHistory::new(3);
        h.push("only".to_string());
        assert!(h.remove("only"));
        assert!(h.is_empty());
        assert_eq!(h.last(), None);
    }

    #[test]
    fn persisted_history_survives_restart_with_newest_first_and_cap() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let first = write_png(&save_dir, "EiSen_20261105_100000.png");
        let second = write_png(&save_dir, "EiSen_20261105_100001.png");
        let third = write_png(&save_dir, "EiSen_20261105_100002.png");

        let mut history = load(&history_path, &save_dir, 2);
        history.push(first.to_string_lossy().into_owned());
        history.persist().unwrap();
        history.push(second.to_string_lossy().into_owned());
        history.persist().unwrap();
        history.push(third.to_string_lossy().into_owned());
        history.persist().unwrap();

        let restarted = load(&history_path, &save_dir, 2);
        assert_eq!(
            paths(&restarted),
            [
                third.to_string_lossy().into_owned(),
                second.to_string_lossy().into_owned(),
            ]
        );
    }

    #[test]
    fn history_keeps_rows_while_the_capture_directory_is_unavailable() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let image = write_png(&save_dir, "EiSen_20261105_100000.png");
        let expected = image.to_string_lossy().into_owned();
        let mut history = load(&history_path, &save_dir, 50);
        history.push(expected.clone());
        history.persist().unwrap();
        assert_eq!(
            history.validated_capture_path(Path::new(&expected)),
            Some(image.clone())
        );

        let offline_dir = dir.path().join("captures-offline");
        fs::rename(&save_dir, &offline_dir).unwrap();
        assert_eq!(history.recent_paths(), [expected.clone()]);
        let unavailable = load(&history_path, &save_dir, 50);
        assert_eq!(paths(&unavailable), [expected.clone()]);
        assert_eq!(
            unavailable.validated_capture_path(Path::new(&expected)),
            None
        );

        fs::rename(&offline_dir, &save_dir).unwrap();
        assert_eq!(
            unavailable.validated_capture_path(Path::new(&expected)),
            Some(image.clone())
        );
        let restored = load(&history_path, &save_dir, 50);
        assert_eq!(paths(&restored), [expected.clone()]);

        fs::remove_file(&image).unwrap();
        let mut after_deletion = restored;
        assert!(after_deletion.recent_paths().is_empty());
        assert!(load(&history_path, &save_dir, 50).is_empty());
    }

    #[test]
    fn loaded_snapshot_survives_failure_to_persist_cleanup() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let image = write_png(&save_dir, "EiSen_20261105_100000.png");
        let original = serde_json::to_vec_pretty(&PersistedHistory {
            version: HISTORY_FILE_VERSION,
            entries: vec![PersistedEntry {
                path: image.to_string_lossy().into_owned(),
                root: fs::canonicalize(&save_dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                library: LibraryMetadata::default(),
            }],
            settings: LibrarySettings::default(),
            collections: Vec::new(),
            clipboard_generation: None,
        })
        .unwrap();
        fs::write(&history_path, &original).unwrap();

        // Occupy every atomic-write temporary name so cleanup persistence
        // fails deterministically after the snapshot has been read.
        for attempt in 0..32u32 {
            fs::create_dir(
                dir.path()
                    .join(format!(".history-{}-{attempt}.tmp", std::process::id())),
            )
            .unwrap();
        }

        let loaded = CaptureHistory::load_or_migrate(&history_path, &save_dir, 50)
            .expect("the valid in-memory snapshot survives a failed cleanup write");
        assert_eq!(paths(&loaded), [image.to_string_lossy().into_owned()]);
        assert_eq!(fs::read(&history_path).unwrap(), original);
    }

    #[test]
    fn gallery_removal_survives_restart_without_deleting_the_png() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let first = write_png(&save_dir, "EiSen_20261105_100000.png");
        let second = write_png(&save_dir, "EiSen_20261105_100001.png");
        let mut history = load(&history_path, &save_dir, 50);
        history.push(first.to_string_lossy().into_owned());
        history.persist().unwrap();
        history.push(second.to_string_lossy().into_owned());
        history.persist().unwrap();

        assert!(history
            .remove_and_persist(&second.to_string_lossy())
            .unwrap());
        assert!(
            second.exists(),
            "gallery removal must preserve the image file"
        );

        let restarted = load(&history_path, &save_dir, 50);
        assert_eq!(paths(&restarted), [first.to_string_lossy().into_owned()]);
    }

    #[test]
    fn migration_scans_timestamped_and_numbered_pngs_only_once() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let old = write_png(&save_dir, "EiSen_20261105_100000.png");
        let newest = write_png(&save_dir, "EiSen_20261105_100001_2.png");
        fs::write(save_dir.join("notes.png"), PNG_SIGNATURE).unwrap();

        let migrated = load(&history_path, &save_dir, 50);
        assert_eq!(migrated.len(), 2);
        assert!(paths(&migrated).contains(&old.to_string_lossy().into_owned()));
        assert!(paths(&migrated).contains(&newest.to_string_lossy().into_owned()));

        let mut after_removal = load(&history_path, &save_dir, 50);
        assert!(after_removal
            .remove_and_persist(&old.to_string_lossy())
            .unwrap());
        let later_capture = write_png(&save_dir, "EiSen_20261105_100002.png");
        let restarted = load(&history_path, &save_dir, 50);
        assert!(!paths(&restarted).contains(&old.to_string_lossy().into_owned()));
        assert!(!paths(&restarted).contains(&later_capture.to_string_lossy().into_owned()));
        assert!(paths(&restarted).contains(&newest.to_string_lossy().into_owned()));
    }

    #[test]
    fn migration_orders_by_modification_time_and_keeps_newest_cap() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let oldest = write_png(&save_dir, "EiSen_20261105_100000.png");
        std::thread::sleep(std::time::Duration::from_millis(10));
        let newest = write_png(&save_dir, "EiSen_20261105_100001.png");

        let history = load(&history_path, &save_dir, 1);
        assert_eq!(paths(&history), [newest.to_string_lossy().into_owned()]);
        assert!(oldest.exists());
    }

    #[test]
    fn migration_ignores_symlinked_pngs_and_invalid_png_bytes() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir_all(&save_dir).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        let history_path = dir.path().join("history.json");
        fs::write(save_dir.join("EiSen_20261105_100000.png"), b"not png").unwrap();
        #[cfg(unix)]
        {
            let external = write_png(&elsewhere, "EiSen_20261105_100001.png");
            std::os::unix::fs::symlink(&external, save_dir.join("EiSen_20261105_100002.png"))
                .unwrap();
        }

        let history = load(&history_path, &save_dir, 50);
        assert!(history.is_empty());
    }

    #[test]
    fn failed_gallery_persistence_restores_the_removed_entry() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let history_path = dir.path().join("history.json");
        let image = write_png(&save_dir, "EiSen_20261105_100000.png");
        let mut history = load(&history_path, &save_dir, 50);
        history.push(image.to_string_lossy().into_owned());
        history.persist().unwrap();
        history.persistence_path = Some(save_dir.clone()); // rename over directory fails

        assert!(history
            .remove_and_persist(&image.to_string_lossy())
            .is_err());
        assert_eq!(paths(&history), [image.to_string_lossy().into_owned()]);
    }

    #[test]
    fn malformed_existing_history_is_not_migrated_again() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let old = write_png(&save_dir, "EiSen_20261105_100000.png");
        let history_path = dir.path().join("history.json");
        fs::write(&history_path, b"not json").unwrap();

        assert!(load(&history_path, &save_dir, 50).is_empty());
        assert_eq!(fs::read(&history_path).unwrap(), b"not json");
        assert!(old.exists());
        assert!(load(&history_path, &save_dir, 50).is_empty());
    }

    #[test]
    fn unknown_history_version_is_preserved_without_migration() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("captures");
        fs::create_dir_all(&save_dir).unwrap();
        let old = write_png(&save_dir, "EiSen_20261105_100000.png");
        let history_path = dir.path().join("history.json");
        let future = br#"{"version":99,"entries":[]}"#;
        fs::write(&history_path, future).unwrap();

        assert!(load(&history_path, &save_dir, 50).is_empty());
        assert_eq!(fs::read(&history_path).unwrap(), future);
        assert!(old.exists());
    }

    #[test]
    fn capture_filename_accepts_numbered_suffixes() {
        assert!(is_capture_filename(std::ffi::OsStr::new(
            "EiSen_20261105_100000_12.png"
        )));
        assert!(!is_capture_filename(std::ffi::OsStr::new(
            "EiSen_notes.png"
        )));
        assert!(!is_capture_filename(std::ffi::OsStr::new(
            "EiSen_20261105_100000_x.png"
        )));
    }

    #[test]
    fn upgrade_reads_v1_without_enrolling_custom_files_from_the_directory() {
        let dir = tempdir().unwrap();
        let history_path = dir.path().join("history.json");
        let legacy = write_png(dir.path(), "EiSen_20261212_120000.png");
        let custom = write_png(dir.path(), "custom capture.png");
        fs::write(
            &history_path,
            serde_json::to_vec(&serde_json::json!({
                "version": 1,
                "entries": [{ "path": legacy, "root": legacy.parent().unwrap() }],
            }))
            .unwrap(),
        )
        .unwrap();

        let mut history = load(&history_path, dir.path(), 10);
        assert_eq!(history.len(), 1);
        assert!(
            !history
                .library_entries()
                .next()
                .unwrap()
                .library
                .registered_save
        );
        assert!(history.validated_capture_path(&custom).is_none());
        history
            .register_saved(&custom, Some("Safari"), false, 1234)
            .unwrap();
        let entry = history.library_entry_mut(custom.to_str().unwrap()).unwrap();
        entry.library.favorite = true;
        entry.library.pinned = true;
        history
            .library_settings
            .excluded_apps
            .push("com.example.Private".into());
        history.persist().unwrap();

        let restarted = load(&history_path, dir.path(), 10);
        let entry = restarted.library_entries().next().unwrap();
        assert_eq!(restarted.validated_capture_path(&custom), Some(custom));
        assert!(entry.library.registered_save && entry.library.favorite && entry.library.pinned);
        assert_eq!(entry.library.source_app.as_deref(), Some("Safari"));
        assert_eq!(
            restarted.library_settings.excluded_apps,
            ["com.example.Private"]
        );
    }

    #[test]
    fn retention_checks_age_count_and_size_and_preserves_user_files() {
        let dir = tempdir().unwrap();
        let mut history = CaptureHistory::new(10);
        let now = 86_400_000 * 100;
        let mut captures = Vec::new();
        for (offset, size, age) in [
            (0, 1, 9),
            (1, 1, 9),
            (2, 1, 3),
            (3, 700_000, 0),
            (4, 700_000, 0),
            (5, 1, 0),
        ] {
            let name = format!("EiSen_20261212_12000{offset}.png");
            let path = write_png(dir.path(), &name);
            let file = OpenOptions::new().write(true).open(&path).unwrap();
            file.set_len(PNG_SIGNATURE.len() as u64 + size).unwrap();
            let age_ms = age * 86_400_000;
            history
                .register_saved(&path, None, false, now - age_ms)
                .unwrap();
            captures.push(path);
        }
        history
            .library_entry_mut(captures[0].to_str().unwrap())
            .unwrap()
            .library
            .pinned = true;
        history.library_settings.max_age_days = Some(5);
        history.library_settings.max_items = 4;
        history.library_settings.max_size_mib = Some(1);
        history.apply_retention(now);

        assert_eq!(
            paths(&history),
            [5, 4, 2, 0].map(|i| captures[i].to_string_lossy().into_owned())
        );
        history.library_settings.max_items = 2;
        history.apply_retention(now);
        assert_eq!(
            paths(&history),
            [5, 0].map(|i| captures[i].to_string_lossy().into_owned())
        );
        assert!(captures.iter().all(|path| path.is_file()));
    }

    #[test]
    fn history_excludes_apps_case_insensitively_and_privacy_pauses_all_recording() {
        let mut settings = LibrarySettings::default();
        assert!(!settings.ocr_enabled && !settings.remember_copies);
        settings.excluded_apps = vec!["Com.Example.Private".into()];
        assert!(!settings.accepts(Some(" com.example.private ")));
        assert!(settings.accepts(Some("Com.Example.Public")));
        assert!(settings.accepts(None));
        settings.private_mode = true;
        assert!(!settings.accepts(Some("Com.Example.Public")));
        assert!(!settings.accepts(None));
    }
}

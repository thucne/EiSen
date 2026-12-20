//! The local capture library. History remains the authority for image access.
//! The derived OCR index is disposable and never authorizes file operations.

use crate::core::history::{
    is_capture_filename, CaptureHistory, FileVersion, HistoryEntry, LibrarySettings,
};
use crate::core::{capture, output};
use crate::domain::{naming, thumbnail};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tauri::{AppHandle, Emitter, Manager};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub const MAX_LIBRARY_ITEMS: usize = 5_000;
const MAX_COPY_BYTES: usize = 128 * 1024 * 1024;
const MAX_OCR_CHARS: usize = 100_000;
const COPY_DIRECTORY: &str = "clipboard-history";
const COPY_MARKER: &str = ".eisen-clipboard-v1";
const COPY_PREFIX: &str = "EiSen_Clipboard_";

type HistoryState = Arc<Mutex<CaptureHistory>>;

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis().try_into().unwrap_or(u64::MAX))
}

fn notify_library(app: &AppHandle) {
    let _ = app.emit_to("main", "library-changed", ());
}

fn notify_history(app: &AppHandle) {
    crate::emit_history(app);
    notify_library(app);
}

fn clipboard_data_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())
}

fn ensure_markable_dir(dir: &Path, create: bool) -> Result<(), String> {
    if create {
        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(dir)
        };
        #[cfg(not(unix))]
        let created = std::fs::create_dir(dir);
        if let Err(error) = created {
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(error.to_string());
            }
        }
    }
    if !std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.file_type().is_dir())
        || std::fs::canonicalize(dir).ok().as_deref() != Some(dir)
    {
        return Err("the clipboard history directory is unavailable".into());
    }
    Ok(())
}

fn managed_copy_dir(data_root: &Path, generation: &str, create: bool) -> Result<PathBuf, String> {
    let valid_generation = generation.split_once('-').is_some_and(|(time, pid)| {
        !time.is_empty()
            && !pid.is_empty()
            && time
                .bytes()
                .chain(pid.bytes())
                .all(|byte| byte.is_ascii_digit())
            && generation.len() <= 60
    });
    if !valid_generation {
        return Err("invalid clipboard history identifier".into());
    }
    if create {
        std::fs::create_dir_all(data_root).map_err(|error| error.to_string())?;
    }
    let root = std::fs::canonicalize(data_root).map_err(|error| error.to_string())?;
    let parent = root.join(COPY_DIRECTORY);
    ensure_markable_dir(&parent, create)?;
    let dir = parent.join(generation);
    ensure_markable_dir(&dir, create)?;
    let marker = dir.join(COPY_MARKER);
    if create
        && std::fs::symlink_metadata(&marker)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        && std::fs::read_dir(&dir)
            .map_err(|error| error.to_string())?
            .next()
            .is_none()
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&marker).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
    }
    if !std::fs::symlink_metadata(&marker)
        .is_ok_and(|meta| meta.file_type().is_file() && meta.len() == 0)
    {
        return Err("the clipboard history directory has no EiSen ownership marker".into());
    }
    Ok(dir)
}

fn begin_managed_storage(history: &mut CaptureHistory) -> Result<&str, String> {
    if !history.has_persistence() {
        return Err("clipboard history needs a writable library snapshot".into());
    }
    if history.clipboard_generation.is_none() {
        // Commit the directory identifier before writing any image. A fresh
        // history after loss or corruption cannot adopt an old directory.
        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        history.clipboard_generation = Some(format!("{time}-{}", std::process::id()));
        if let Err(error) = history.persist() {
            history.clipboard_generation = None;
            return Err(error);
        }
    }
    history
        .clipboard_generation
        .as_deref()
        .ok_or_else(|| "clipboard history identifier is unavailable".into())
}

fn managed_copy_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(COPY_PREFIX))
        .is_some_and(|stamp| is_capture_filename(std::ffi::OsStr::new(&format!("EiSen_{stamp}"))))
}

fn cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("thumbnails"))
}

fn index_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::app_config_path(app)?.with_file_name("library-index.sqlite3"))
}

/// Access the capture only through its exact history entry, even when its
/// saved directory happens to be covered by an older command's allowlist.
fn verified(history: &CaptureHistory, path: &str) -> Result<PathBuf, String> {
    let requested = Path::new(path);
    history
        .validated_capture_path(requested)
        .filter(|actual| actual == requested)
        .ok_or_else(|| "the library capture is unavailable".to_string())
}

fn record(
    history: &mut CaptureHistory,
    path: &Path,
    source_app: Option<&str>,
    managed_copy: bool,
) -> Result<(), String> {
    let previous = history.clone();
    let now = now_millis();
    history.register_saved(path, source_app, managed_copy, now)?;
    let inserted = history.last().cloned();
    history.apply_retention(now);
    if managed_copy
        && inserted
            .as_ref()
            .is_some_and(|path| !history.recent().contains(&path))
    {
        *history = previous;
        return Err("clipboard history retention limit reached".into());
    }
    if let Err(error) = history.persist() {
        *history = previous;
        return Err(error);
    }
    Ok(())
}

pub fn record_saved(app: &AppHandle, path: &Path, source_app: Option<&str>) {
    let state = app.state::<HistoryState>();
    let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
    if !history.library_settings.accepts(source_app) {
        return;
    }
    let previous = history.clone();
    if let Err(error) = record(&mut history, path, source_app, false) {
        eprintln!("[eisen] failed to record library capture: {error}");
        return;
    }
    clean_removed_copies(app, &previous, &history);
    reconcile(app, &history);
    drop(history);
    notify_history(app);
    schedule_indexing(app);
}

/// Copy-only images live in an app-owned directory and are never OCR-indexed.
/// The preference and privacy decision are checked under the history lock
/// before any bytes are written.
pub fn record_copy(app: &AppHandle, bytes: &[u8], source_app: Option<&str>) {
    if bytes.len() > MAX_COPY_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return;
    }
    let state = app.state::<HistoryState>();
    let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
    if !history.library_settings.remember_copies || !history.library_settings.accepts(source_app) {
        return;
    }
    let previous = history.clone();
    let result = (|| {
        let generation = begin_managed_storage(&mut history)?;
        let dir = managed_copy_dir(&clipboard_data_root(app)?, generation, true)?;
        let timestamped_name = naming::default_filename();
        let suffix = timestamped_name
            .strip_prefix("EiSen_")
            .ok_or_else(|| "invalid clipboard capture filename".to_string())?;
        let path = output::save_image(&dir, &format!("{COPY_PREFIX}{suffix}"), bytes)
            .map_err(|error| error.to_string())?;
        capture::restrict_permissions(&path);
        let persisted = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.sync_all())
            .map_err(|error| error.to_string())
            .and_then(|()| record(&mut history, &path, source_app, true));
        if let Err(error) = persisted {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("[eisen] failed to record clipboard history: {error}");
        return;
    }
    clean_removed_copies(app, &previous, &history);
    reconcile(app, &history);
    drop(history);
    notify_history(app);
    schedule_indexing(app);
}

fn normalize(text: &str) -> String {
    text.nfd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .map(|character| if character == 'đ' { 'd' } else { character })
        .collect()
}

fn terms(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .take(32)
}

fn open_index(path: &Path) -> Result<Connection, String> {
    let mut create = std::fs::OpenOptions::new();
    create.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        create.mode(0o600);
    }
    match create.open(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
                return Err("the OCR index is unavailable".to_string());
            }
        }
        Err(error) => return Err(error.to_string()),
    }
    let database = Connection::open(path).map_err(index_error)?;
    database
        .execute_batch("PRAGMA secure_delete=ON;")
        .map_err(index_error)?;
    let schema_version: u32 = database
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(index_error)?;
    if schema_version == 0 {
        database
            .execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS capture_ocr USING fts5(
               path UNINDEXED, version UNINDEXED, text, tokenize='unicode61 remove_diacritics 2'
             );
             INSERT INTO capture_ocr(capture_ocr, rank) VALUES ('secure-delete', 1);
             PRAGMA user_version=1;",
            )
            .map_err(index_error)?;
    }
    Ok(database)
}

fn index_error(error: rusqlite::Error) -> String {
    format!("local OCR index error: {error}")
}

fn indexed_versions(database: &Connection) -> Result<HashMap<String, String>, String> {
    let mut statement = database
        .prepare("SELECT path, version FROM capture_ocr")
        .map_err(index_error)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(index_error)?;
    rows.collect::<Result<_, _>>().map_err(index_error)
}

fn text_matches(database: &Connection, words: &[&str]) -> Result<HashMap<String, String>, String> {
    if words.is_empty() {
        return Ok(HashMap::new());
    }
    // Terms have already been split on every non-alphanumeric character.
    // Quoting terms also keeps FTS operators such as AND literal.
    let query = words
        .iter()
        .map(|word| format!("\"{word}\"*"))
        .collect::<Vec<_>>()
        .join(" AND ");
    let mut statement = database
        .prepare("SELECT path, version FROM capture_ocr WHERE capture_ocr MATCH ?1")
        .map_err(index_error)?;
    let rows = statement
        .query_map([query], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(index_error)?;
    rows.collect::<Result<_, _>>().map_err(index_error)
}

fn eligible(settings: &LibrarySettings, entry: &HistoryEntry) -> Option<String> {
    if entry.library.managed_copy || settings.excludes(entry.library.source_app.as_deref()) {
        return None;
    }
    let path = entry.verified_path()?;
    let version = FileVersion::read(&path)?;
    (entry.library.saved_version.as_ref() == Some(&version)).then(|| version.key())
}

fn prune_index(database: &mut Connection, history: &CaptureHistory) -> Result<(), String> {
    if !history.library_settings.ocr_enabled {
        database
            .execute("DELETE FROM capture_ocr", [])
            .map_err(index_error)?;
        return Ok(());
    }
    let stored = indexed_versions(database)?;
    let wanted = history
        .library_entries()
        .filter(|entry| stored.contains_key(&entry.path))
        .filter_map(|entry| {
            eligible(&history.library_settings, entry).map(|version| (entry.path.as_str(), version))
        })
        .collect::<HashMap<_, _>>();
    let transaction = database.transaction().map_err(index_error)?;
    for (path, version) in stored {
        if wanted.get(path.as_str()) != Some(&version) {
            transaction
                .execute("DELETE FROM capture_ocr WHERE path = ?1", [path])
                .map_err(index_error)?;
        }
    }
    transaction.commit().map_err(index_error)
}

fn reconcile(app: &AppHandle, history: &CaptureHistory) {
    if !history.has_persistence() {
        return;
    }
    if let Err(error) = clean_index(app, history) {
        eprintln!("[eisen] {error}");
    }
    if let Ok(dir) = cache_root(app) {
        let paths = history
            .library_entries()
            .map(|entry| Path::new(&entry.path));
        thumbnail::prune(&dir, paths);
    }
}

fn clean_index(app: &AppHandle, history: &CaptureHistory) -> Result<(), String> {
    let path = index_path(app)?;
    if !history.library_settings.ocr_enabled {
        // The index is derived from saved PNGs. Remove its known files
        // directly even if SQLite cannot read or repair a damaged index.
        for name in [
            "library-index.sqlite3",
            "library-index.sqlite3-journal",
            "library-index.sqlite3-wal",
            "library-index.sqlite3-shm",
        ] {
            match std::fs::remove_file(path.with_file_name(name)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        return Ok(());
    }
    if path.exists() {
        prune_index(&mut open_index(&path)?, history)?;
    }
    Ok(())
}

fn clean_removed_copies(app: &AppHandle, previous: &CaptureHistory, current: &CaptureHistory) {
    let Some(generation) = previous.clipboard_generation.as_deref() else {
        return;
    };
    let Ok(dir) =
        clipboard_data_root(app).and_then(|path| managed_copy_dir(&path, generation, false))
    else {
        return;
    };
    let kept: HashSet<_> = current
        .library_entries()
        .map(|entry| entry.path.as_str())
        .collect();
    for entry in previous
        .library_entries()
        .filter(|entry| entry.library.managed_copy)
    {
        if kept.contains(entry.path.as_str()) {
            continue;
        }
        if let Some(path) = entry.verified_path() {
            if path.parent() == Some(dir.as_path())
                && path.file_name().is_some_and(managed_copy_name)
                && FileVersion::read(&path) == entry.library.saved_version
            {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Sweep only the marked, canonical app-owned directory and only entries
/// with generated names. A pre-v2, missing or unreadable snapshot is not
/// enough evidence to delete an unreferenced file.
fn sweep_orphaned_copies(data_root: &Path, history: &CaptureHistory) {
    if !history.loaded_library_snapshot {
        return;
    }
    let Some(generation) = history.clipboard_generation.as_deref() else {
        return;
    };
    let Ok(dir) = managed_copy_dir(data_root, generation, false) else {
        return;
    };
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    let referenced = history
        .library_entries()
        .map(|entry| Path::new(&entry.path))
        .collect::<HashSet<_>>();
    for file in files.flatten() {
        let path = file.path();
        if !referenced.contains(path.as_path())
            && managed_copy_name(&file.file_name())
            && file.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Called by the legacy removal path as well as at startup.
pub fn reconcile_library(app: &AppHandle) {
    let state = app.state::<HistoryState>();
    let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
    let previous = history.clone();
    history.apply_retention(now_millis());
    if let Err(error) = history.persist() {
        *history = previous;
        eprintln!("[eisen] failed to persist library retention: {error}");
        return;
    }
    clean_removed_copies(app, &previous, &history);
    if let Ok(data_root) = clipboard_data_root(app) {
        sweep_orphaned_copies(&data_root, &history);
    }
    reconcile(app, &history);
    drop(history);
    notify_library(app);
}

pub fn schedule_indexing(app: &AppHandle) {
    let state = app.state::<HistoryState>();
    let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
    if history.index_running
        || !history.has_persistence()
        || !history.library_settings.ocr_enabled
        || history.library_settings.private_mode
    {
        return;
    }
    history.index_running = true;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut attempted = HashSet::new();
        loop {
            let job = {
                let state = app.state::<HistoryState>();
                let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
                let job = next_job(&app, &history, &attempted);
                if job.as_ref().is_err() || job.as_ref().is_ok_and(Option::is_none) {
                    history.index_running = false;
                }
                job
            };
            let (path, version, epoch) = match job {
                Ok(Some(job)) => job,
                Ok(None) => break,
                Err(error) => {
                    eprintln!("[eisen] {error}");
                    break;
                }
            };
            attempted.insert((path.clone(), epoch));
            let Ok(text) = crate::extract_text_from_path(PathBuf::from(&path)).await else {
                continue;
            };
            let text = normalize(&text.chars().take(MAX_OCR_CHARS).collect::<String>());
            let result = save_index_result(&app, &path, &version, epoch, &text);
            match result {
                Ok(true) => notify_library(&app),
                Ok(false) => {}
                Err(error) => eprintln!("[eisen] {error}"),
            }
        }
    });
}

fn next_job(
    app: &AppHandle,
    history: &CaptureHistory,
    attempted: &HashSet<(String, u64)>,
) -> Result<Option<(String, String, u64)>, String> {
    if !history.library_settings.ocr_enabled || history.library_settings.private_mode {
        return Ok(None);
    }
    let database = open_index(&index_path(app)?)?;
    let stored = indexed_versions(&database)?;
    let epoch = history.index_epoch;
    Ok(history.library_entries().find_map(|entry| {
        if attempted.contains(&(entry.path.clone(), epoch))
            || entry
                .library
                .saved_version
                .as_ref()
                .is_some_and(|version| stored.get(&entry.path) == Some(&version.key()))
        {
            return None;
        }
        eligible(&history.library_settings, entry)
            .map(|version| (entry.path.clone(), version, epoch))
    }))
}

fn save_index_result(
    app: &AppHandle,
    path: &str,
    version: &str,
    epoch: u64,
    text: &str,
) -> Result<bool, String> {
    let state = app.state::<HistoryState>();
    let history = state.lock().unwrap_or_else(|error| error.into_inner());
    if !history.library_settings.ocr_enabled
        || history.library_settings.private_mode
        || history.index_epoch != epoch
        || history
            .library_entries()
            .find(|entry| entry.path == path)
            .and_then(|entry| eligible(&history.library_settings, entry))
            .as_deref()
            != Some(version)
    {
        return Ok(false);
    }
    let mut database = open_index(&index_path(app)?)?;
    let transaction = database.transaction().map_err(index_error)?;
    transaction
        .execute("DELETE FROM capture_ocr WHERE path = ?1", [path])
        .map_err(index_error)?;
    transaction
        .execute(
            "INSERT INTO capture_ocr(path, version, text) VALUES (?1, ?2, ?3)",
            params![path, version, text],
        )
        .map_err(index_error)?;
    transaction.commit().map_err(index_error)?;
    Ok(true)
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LibraryQuery {
    text: String,
    source_app: Option<String>,
    after: Option<u64>,
    before: Option<u64>,
    favorite: bool,
    pinned: bool,
    collection: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    path: String,
    filename: String,
    version: Option<String>,
    created_at: u64,
    source_app: Option<String>,
    favorite: bool,
    pinned: bool,
    collections: Vec<String>,
    managed_copy: bool,
    can_trash: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    items: Vec<LibraryItem>,
    apps: BTreeSet<String>,
    collections: Vec<String>,
    settings: LibrarySettings,
}

#[tauri::command]
pub async fn cmd_library_list(
    app: AppHandle,
    query: LibraryQuery,
) -> Result<LibrarySnapshot, String> {
    blocking(move || {
        let state = app.state::<HistoryState>();
        let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
        let before = history.len();
        history.recent_paths();
        let previous = history.clone();
        if history.library_settings.max_age_days.is_some()
            || history.library_settings.max_size_mib.is_some()
        {
            history.apply_retention(now_millis());
            if previous.len() != history.len() {
                if let Err(error) = history.persist() {
                    *history = previous;
                    return Err(error);
                }
                clean_removed_copies(&app, &previous, &history);
            }
        }
        if before != history.len() {
            reconcile(&app, &history);
        }
        let normalized = normalize(&query.text.chars().take(512).collect::<String>());
        let words = terms(&normalized).collect::<Vec<_>>();
        let text_hits = if !words.is_empty() && history.library_settings.ocr_enabled {
            let path = index_path(&app)?;
            if path.is_file() {
                open_index(&path)
                    .and_then(|database| text_matches(&database, &words))
                    .unwrap_or_else(|error| {
                        eprintln!("[eisen] {error}");
                        HashMap::new()
                    })
            } else {
                HashMap::new()
            }
        } else {
            HashMap::new()
        };
        Ok(snapshot(&history, &query, &words, &text_hits))
    })
    .await
}

fn snapshot(
    history: &CaptureHistory,
    query: &LibraryQuery,
    words: &[&str],
    text_hits: &HashMap<String, String>,
) -> LibrarySnapshot {
    let mut apps = BTreeSet::new();
    let mut items = Vec::new();
    for entry in history.library_entries() {
        let metadata = &entry.library;
        if let Some(app) = &metadata.source_app {
            apps.insert(app.clone());
        }
        if query.favorite && !metadata.favorite
            || query.pinned && !metadata.pinned
            || query
                .source_app
                .as_ref()
                .is_some_and(|app| metadata.source_app.as_ref() != Some(app))
            || query.after.is_some_and(|after| metadata.created_at < after)
            || query
                .before
                .is_some_and(|before| metadata.created_at >= before)
            || query
                .collection
                .as_ref()
                .is_some_and(|name| !metadata.collections.contains(name))
        {
            continue;
        }
        let path = Path::new(&entry.path);
        let filename = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let current = FileVersion::read(path);
        let version = current.as_ref().map(FileVersion::key);
        let matches_metadata = words.is_empty() || {
            let searchable = normalize(&format!(
                "{filename} {}",
                metadata.source_app.as_deref().unwrap_or("")
            ));
            words.iter().all(|word| searchable.contains(word))
        };
        let matches_ocr = !history
            .library_settings
            .excludes(metadata.source_app.as_deref())
            && version
                .as_ref()
                .is_some_and(|version| text_hits.get(&entry.path) == Some(version))
            && current == metadata.saved_version
            && entry.verified_path().is_some();
        if !matches_metadata && !matches_ocr {
            continue;
        }
        items.push(LibraryItem {
            path: entry.path.clone(),
            filename,
            version,
            created_at: metadata.created_at,
            source_app: metadata.source_app.clone(),
            favorite: metadata.favorite,
            pinned: metadata.pinned,
            collections: metadata.collections.clone(),
            managed_copy: metadata.managed_copy,
            can_trash: metadata.registered_save
                && current.is_some()
                && current == metadata.saved_version,
        });
    }
    items.sort_by_key(|item| !item.pinned);
    LibrarySnapshot {
        items,
        apps,
        collections: history.collections.clone(),
        settings: history.library_settings.clone(),
    }
}

#[tauri::command]
pub async fn cmd_library_update_settings(
    app: AppHandle,
    mut settings: LibrarySettings,
) -> Result<(), String> {
    blocking(move || {
        if settings.max_items == 0
            || settings.max_items > MAX_LIBRARY_ITEMS
            || settings.max_age_days == Some(0)
            || settings.max_size_mib == Some(0)
        {
            return Err("invalid library retention limits".into());
        }
        settings.excluded_apps = settings
            .excluded_apps
            .iter()
            .map(|name| name.trim().chars().take(240).collect::<String>())
            .filter(|name| !name.is_empty())
            .take(200)
            .collect();
        settings.excluded_apps.sort_unstable();
        settings.excluded_apps.dedup();
        mutation(&app, |history| {
            if history.library_settings != settings {
                history.index_epoch = history.index_epoch.wrapping_add(1);
            }
            history.library_settings = settings;
            Ok(())
        })?;
        schedule_indexing(&app);
        Ok(())
    })
    .await
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ItemAction {
    Favorite { enabled: bool },
    Pin { enabled: bool },
    AddToCollection { name: String },
    RemoveFromCollection { name: String },
    Remove,
}

#[tauri::command]
pub async fn cmd_library_update_item(
    app: AppHandle,
    path: String,
    action: ItemAction,
) -> Result<(), String> {
    blocking(move || {
        mutation(&app, |history| {
            if let ItemAction::Remove = action {
                return history
                    .remove(&path)
                    .then_some(())
                    .ok_or_else(|| "unknown library item".into());
            }
            let known_collection = match &action {
                ItemAction::AddToCollection { name } => history.collections.contains(name),
                _ => true,
            };
            if !known_collection {
                return Err("unknown collection".into());
            }
            let item = history
                .library_entry_mut(&path)
                .ok_or_else(|| "unknown library item".to_string())?;
            match action {
                ItemAction::Favorite { enabled } => item.library.favorite = enabled,
                ItemAction::Pin { enabled } => item.library.pinned = enabled,
                ItemAction::AddToCollection { name } => {
                    if !item.library.collections.contains(&name) {
                        item.library.collections.push(name);
                    }
                }
                ItemAction::RemoveFromCollection { name } => item
                    .library
                    .collections
                    .retain(|collection| collection != &name),
                ItemAction::Remove => unreachable!(),
            }
            Ok(())
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CollectionAction {
    Create { name: String },
    Rename { name: String, replacement: String },
    Remove { name: String },
}

#[tauri::command]
pub async fn cmd_library_update_collection(
    app: AppHandle,
    action: CollectionAction,
) -> Result<(), String> {
    blocking(move || {
        mutation(&app, |history| {
            let (previous, replacement) = match action {
                CollectionAction::Create { name } => (None, Some(name)),
                CollectionAction::Rename { name, replacement } => (Some(name), Some(replacement)),
                CollectionAction::Remove { name } => (Some(name), None),
            };
            let replacement = replacement.as_deref().map(str::trim);
            if let Some(name) = replacement {
                if name.is_empty()
                    || name.chars().count() > 80
                    || name.chars().any(char::is_control)
                {
                    return Err("invalid collection name".into());
                }
                if history.collections.iter().any(|existing| {
                    Some(existing) != previous.as_ref() && normalize(existing) == normalize(name)
                }) {
                    return Err("a collection with that name already exists".into());
                }
            }
            if let Some(previous) = previous.as_ref() {
                if !history.collections.contains(previous) {
                    return Err("unknown collection".into());
                }
                history.collections.retain(|name| name != previous);
                let paths = history.recent().into_iter().cloned().collect::<Vec<_>>();
                for path in paths {
                    if let Some(entry) = history.library_entry_mut(&path) {
                        if let Some(index) = entry
                            .library
                            .collections
                            .iter()
                            .position(|name| name == previous)
                        {
                            if let Some(replacement) = replacement {
                                entry.library.collections[index] = replacement.to_string();
                            } else {
                                entry.library.collections.remove(index);
                            }
                        }
                    }
                }
            }
            if let Some(replacement) = replacement {
                if history.collections.len() >= 200 {
                    return Err("collection limit reached".into());
                }
                history.collections.push(replacement.to_string());
                history.collections.sort_by_key(|name| normalize(name));
            }
            Ok(())
        })
    })
    .await
}

fn mutation(
    app: &AppHandle,
    apply: impl FnOnce(&mut CaptureHistory) -> Result<(), String>,
) -> Result<(), String> {
    let state = app.state::<HistoryState>();
    let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
    let previous = history.clone();
    let result = apply(&mut history).and_then(|()| {
        history.apply_retention(now_millis());
        history.persist()
    });
    if let Err(error) = result {
        *history = previous;
        return Err(error);
    }
    clean_removed_copies(app, &previous, &history);
    reconcile(app, &history);
    drop(history);
    notify_history(app);
    Ok(())
}

fn trash_target(history: &CaptureHistory, path: &str, version: &str) -> Result<PathBuf, String> {
    let source = verified(history, path)?;
    let entry = history
        .library_entries()
        .find(|entry| entry.path == path)
        .ok_or_else(|| "unknown library item".to_string())?;
    let current =
        FileVersion::read(&source).ok_or_else(|| "the capture is unavailable".to_string())?;
    if !entry.library.registered_save {
        return Err("only verified saved captures can be moved to Trash".into());
    }
    if entry.library.saved_version.as_ref() != Some(&current) || current.key() != version {
        return Err("the capture changed before it could be moved to Trash".into());
    }
    Ok(source)
}

#[tauri::command]
pub async fn cmd_library_trash(
    app: AppHandle,
    path: String,
    version: String,
) -> Result<(), String> {
    blocking(move || {
        let state = app.state::<HistoryState>();
        let mut history = state.lock().unwrap_or_else(|error| error.into_inner());
        let source = trash_target(&history, &path, &version)?;
        // Perform the OS operation first. On failure the library row remains.
        // If persistence fails after a successful move, the stale row is
        // pruned again when the snapshot next loads.
        trash::delete(&source)
            .map_err(|error| format!("could not move capture to Trash: {error}"))?;
        history.remove(&path);
        let result = history.persist();
        reconcile(&app, &history);
        drop(history);
        notify_history(&app);
        result
    })
    .await
}

#[tauri::command]
pub async fn cmd_library_thumbnail(
    app: AppHandle,
    path: String,
    version: String,
) -> Result<String, String> {
    library_render(app, path, version, thumbnail::THUMB_MAX_WIDTH).await
}

#[tauri::command]
pub async fn cmd_library_preview(
    app: AppHandle,
    path: String,
    version: String,
) -> Result<String, String> {
    library_render(app, path, version, 1600).await
}

async fn library_render(
    app: AppHandle,
    path: String,
    version: String,
    limit: u32,
) -> Result<String, String> {
    blocking(move || {
        let state = app.state::<HistoryState>();
        let source = {
            let history = state.lock().unwrap_or_else(|error| error.into_inner());
            verified(&history, &path)?
        };
        let current =
            FileVersion::read(&source).ok_or_else(|| "the capture is unavailable".to_string())?;
        if current.key() != version {
            return Err("the capture has changed".into());
        }
        let result = thumbnail::generate_limited(&source, &cache_root(&app)?, limit)?;
        let history = state.lock().unwrap_or_else(|error| error.into_inner());
        if verified(&history, &path).is_err()
            || FileVersion::read(&source).as_ref() != Some(&current)
        {
            let _ = std::fs::remove_file(result);
            return Err("the capture has changed".into());
        }
        Ok(result.to_string_lossy().into_owned())
    })
    .await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("library task failed: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn fts_search_is_accent_insensitive_and_treats_operators_as_words() {
        let dir = tempdir().unwrap();
        let database = open_index(&dir.path().join("index.sqlite3")).unwrap();
        database
            .execute(
                "INSERT INTO capture_ocr(path, version, text) VALUES (?1, ?2, ?3)",
                params!["capture", "v1", normalize("Đường dẫn Résumé Cảm ơn AND")],
            )
            .unwrap();

        let query = normalize("duong RESUME cam AnD");
        let words = terms(&query).collect::<Vec<_>>();
        assert_eq!(
            text_matches(&database, &words).unwrap().get("capture"),
            Some(&"v1".into())
        );
        let words = terms("duong or missing").collect::<Vec<_>>();
        assert!(text_matches(&database, &words).unwrap().is_empty());
    }

    #[test]
    fn clipboard_copies_and_replaced_files_cannot_enter_the_ocr_index() {
        let dir = tempdir().unwrap();
        let raw = dir.path().join("EiSen_20261212_120000.png");
        let copy = dir.path().join("EiSen_20261212_120001.png");
        for path in [&raw, &copy] {
            std::fs::write(path, b"\x89PNG\r\n\x1a\n").unwrap();
        }
        let mut history = CaptureHistory::new(10);
        history
            .register_saved(&raw, Some("Safari"), false, 1)
            .unwrap();
        history.register_saved(&copy, None, true, 2).unwrap();
        let mut entries = history.library_entries();
        assert_eq!(
            eligible(&history.library_settings, entries.next().unwrap()),
            None
        );
        let saved = entries.next().unwrap();
        assert!(eligible(&history.library_settings, saved).is_some());

        let mut excluded = history.library_settings.clone();
        excluded.excluded_apps.push("safari".into());
        assert_eq!(eligible(&excluded, saved), None);

        std::fs::write(raw, b"\x89PNG\r\n\x1a\nchanged").unwrap();
        assert_eq!(eligible(&history.library_settings, saved), None);
    }

    #[test]
    fn reconciles_ocr_rows_when_history_or_consent_disappears() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("my custom capture.png");
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        let mut database = open_index(&dir.path().join("index.sqlite3")).unwrap();
        let mut history = CaptureHistory::new(10);
        history.library_settings.ocr_enabled = true;
        history.register_saved(&path, None, false, 1).unwrap();
        let id = std::fs::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let version = eligible(
            &history.library_settings,
            history.library_entries().next().unwrap(),
        )
        .unwrap();
        database
            .execute(
                "INSERT INTO capture_ocr VALUES (?1, ?2, ?3)",
                params![id, version, "text"],
            )
            .unwrap();
        prune_index(&mut database, &history).unwrap();
        assert_eq!(indexed_versions(&database).unwrap().len(), 1);
        history.remove(&id);
        prune_index(&mut database, &history).unwrap();
        assert!(indexed_versions(&database).unwrap().is_empty());

        database
            .execute(
                "INSERT INTO capture_ocr VALUES (?1, ?2, ?3)",
                params![id, version, "text"],
            )
            .unwrap();
        history.library_settings.ocr_enabled = false;
        prune_index(&mut database, &history).unwrap();
        assert!(indexed_versions(&database).unwrap().is_empty());
    }

    #[test]
    fn trash_targets_require_verified_save_provenance_and_reject_stale_versions() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("EiSen_20261212_120000.png");
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        let path = std::fs::canonicalize(path).unwrap();
        let id = path.to_str().unwrap();
        let version = FileVersion::read(&path).unwrap().key();
        let mut history = CaptureHistory::new(10);

        assert!(trash_target(&history, id, &version).is_err());
        history.push(id.to_string());
        assert!(trash_target(&history, id, &version).is_err());
        history.register_saved(&path, None, false, 1).unwrap();
        assert_eq!(trash_target(&history, id, &version).unwrap(), path);
        assert!(trash_target(&history, id, "wrong").is_err());

        std::fs::write(&path, b"\x89PNG\r\n\x1a\nchanged").unwrap();
        let replacement = FileVersion::read(&path).unwrap().key();
        assert!(trash_target(&history, id, &replacement).is_err());

        #[cfg(unix)]
        {
            let symlink_target = dir.path().join("separate.png");
            std::fs::rename(&path, &symlink_target).unwrap();
            std::os::unix::fs::symlink(symlink_target, &path).unwrap();
            assert!(trash_target(&history, id, &version).is_err());
        }
    }

    #[test]
    fn sweeps_only_generated_regular_files_in_the_loaded_clipboard_generation() {
        let data = tempdir().unwrap();
        let history_path = data.path().join("history.json");
        let mut history = CaptureHistory::with_persistence_path(10, history_path.clone());
        let generation = begin_managed_storage(&mut history).unwrap().to_string();
        let directory = managed_copy_dir(data.path(), &generation, true).unwrap();
        let current = directory.join("EiSen_Clipboard_20261212_120000.png");
        let orphan = directory.join("EiSen_Clipboard_20261212_120000_1.png");
        let ordinary = directory.join("EiSen_20261212_120001.png");
        let old_generation = managed_copy_dir(data.path(), "987654321-1", true).unwrap();
        let older = old_generation.join("EiSen_Clipboard_20261212_120001.png");
        for file in [&current, &orphan, &ordinary, &older] {
            std::fs::write(file, b"\x89PNG\r\n\x1a\n").unwrap();
        }
        history.register_saved(&current, None, true, 1).unwrap();
        history.persist().unwrap();
        sweep_orphaned_copies(data.path(), &history);
        assert!(
            orphan.is_file(),
            "only an existing, validated snapshot authorizes sweeping"
        );

        #[cfg(unix)]
        let alias = {
            let alias = directory.join("EiSen_Clipboard_20261212_120002.png");
            std::os::unix::fs::symlink(&ordinary, &alias).unwrap();
            alias
        };
        let restarted = CaptureHistory::load_or_migrate(&history_path, &directory, 10).unwrap();
        sweep_orphaned_copies(data.path(), &restarted);
        assert!(!orphan.exists());
        assert!(current.is_file() && ordinary.is_file() && older.is_file());
        #[cfg(unix)]
        assert!(std::fs::symlink_metadata(alias)
            .unwrap()
            .file_type()
            .is_symlink());

        std::fs::remove_file(directory.join(COPY_MARKER)).unwrap();
        std::fs::write(&orphan, b"incomplete copy").unwrap();
        sweep_orphaned_copies(data.path(), &restarted);
        assert!(orphan.is_file());
    }
}

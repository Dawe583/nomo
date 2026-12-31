//! Per-session composer draft persistence, ported from the TypeScript
//! interactive frontend (`packages/cli/src/tui/workspace-runner.ts`).
//!
//! # TS semantics being ported
//!
//! - Drafts live in a `drafts` map keyed by `sessionId ?? "new"`
//!   (workspace-runner.ts:1558-1560, 1869-1870, 2689): the pre-session
//!   composer uses the literal key `"new"`, every real session uses its id.
//! - Submission clears the draft to the empty string rather than deleting the
//!   key (workspace-runner.ts:1869 `drafts[oldSession] = ""`), unless the
//!   submitted text was a `/` command. Empty-string entries stay in the map.
//! - Values starting with `/` are never written as drafts
//!   (workspace-runner.ts:1559 `if (!input.value.startsWith("/"))`); that rule
//!   is composer logic, not store logic, so it is NOT enforced here - the
//!   integration layer decides what to pass to `set`.
//! - Drafts are restored with `drafts[ui.sessionId ?? "new"] ?? ""` on boot
//!   (line 1499) and on every session switch (lines 1870, 1882, 1981).
//! - There are NO size or count limits and no eviction in the TS store; the
//!   map grows unbounded and this port matches that exactly.
//!
//! # Storage location (same resolution as TS)
//!
//! ```text
//! dataDir   = $NOMO_DATA_DIR
//!             ?? join($NOMO_LEDGER_DIR ?? productDataDir($HOME), "workbench")
//! store dir = join(dataDir, "tui")
//! ```
//!
//! `productDataDir(home)` is `~/.nomo` when it exists, else `~/.void` when
//! only the legacy tree exists, else `~/.nomo` (packages/ledger/src/paths.ts).
//!
//! # Divergences from TS (explicit)
//!
//! 1. FORMAT: TS keeps drafts inside the AES-256-GCM encrypted single-file
//!    `workspace.enc` snapshot shared with other settings
//!    (packages/workbench/src/storage.ts). This crate carries no AEAD crate
//!    and adding one was ruled out, so drafts are stored as plaintext JSON in
//!    a dedicated `drafts.json` file inside the same `tui` directory. The two
//!    frontends therefore do NOT share drafts; the TS store is never read or
//!    written here. File permissions are 0600 (dir 0700) like the TS store.
//! 2. CORRUPTION: TS `store.read()` throws on undecryptable/corrupt JSON and
//!    the runner does not catch it at boot. This port treats a corrupt or
//!    unreadable `drafts.json` as an empty map - a draft is a convenience,
//!    never worth losing the composer over (the assignment's failure-
//!    tolerance requirement). Save errors are reported to the caller.
//! 3. CONCURRENCY: TS uses a pid lock file plus a revision hash that refuses
//!    writes after another runtime changed the file. Rust windows serialize
//!    saves and merge only their own edits. Last save wins for the SAME
//!    session; another window's draft becomes visible on restart, not live.
//!
//! Atomicity IS preserved and strengthened where TS was already strong:
//! writes go to a unique temp file in the same directory, are fsynced, then
//! renamed over `drafts.json`, and the directory is fsynced on unix - a crash
//! mid-write can never corrupt the previously saved draft.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// File the drafts map is persisted to inside the store directory.
pub const DRAFTS_FILE_NAME: &str = "drafts.json";
const LOCK_FILE_NAME: &str = ".drafts.lock";

/// Key used for the composer before any session exists, mirroring the TS
/// `ui.sessionId ?? "new"` fallback (workspace-runner.ts:1560).
pub const NEW_SESSION_KEY: &str = "new";

/// On-disk format: a flat JSON object `{"drafts": {"new": "...", "<id>": ...}}`.
/// `BTreeMap` keeps keys sorted so the file diff is stable across saves.
#[derive(Default, Serialize, Deserialize)]
struct DraftsFile {
    #[serde(default)]
    drafts: BTreeMap<String, String>,
}

impl DraftsFile {
    fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }
}

/// Lock a stable, empty sibling: the atomic rename replaces drafts.json's
/// inode. Never unlink the lock file; closing the handle releases the lock,
/// even if a writer crashes. A suspended writer must not freeze the terminal.
fn lock_drafts(dir: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(dir.join(LOCK_FILE_NAME))?;
    let deadline = Instant::now() + Duration::from_millis(50);
    loop {
        // Use the trait explicitly: the std namesake needs Rust 1.89.
        match fs4::FileExt::try_lock(&file) {
            Ok(()) => return Ok(file),
            Err(fs4::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "busy; edit again",
                    ));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(fs4::TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Per-session composer draft store. Load once at boot, mutate in memory,
/// persist with [`DraftStore::save`]. All methods are infallible except
/// `save`, whose `io::Error` the caller may surface as a notice exactly like
/// the TS runner does (`ui.notice = message(e)`, workspace-runner.ts:1580).
pub struct DraftStore {
    path: PathBuf,
    drafts: BTreeMap<String, String>,
    dirty: BTreeSet<String>,
}

impl DraftStore {
    /// The map key for a session id, applying the TS `"new"` fallback.
    pub fn key_for(session_id: Option<&str>) -> &str {
        session_id.unwrap_or(NEW_SESSION_KEY)
    }

    /// Resolve the store directory from the environment, mirroring the TS
    /// chain `NOMO_DATA_DIR ?? (NOMO_LEDGER_DIR ?? productDataDir(home)) +
    /// "workbench"` + `"tui"` (workspace-runner.ts:1432-1438).
    pub fn resolve_dir() -> PathBuf {
        let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        Self::resolve_dir_with(
            env::var_os("NOMO_DATA_DIR").as_deref(),
            env::var_os("NOMO_LEDGER_DIR").as_deref(),
            &home,
        )
    }

    /// Env-explicit variant of [`DraftStore::resolve_dir`], separated so tests
    /// never touch the real environment or HOME.
    pub fn resolve_dir_with(
        nomo_data_dir: Option<&std::ffi::OsStr>,
        nomo_ledger_dir: Option<&std::ffi::OsStr>,
        home: &Path,
    ) -> PathBuf {
        let data_dir = match nomo_data_dir {
            Some(dir) => PathBuf::from(dir),
            None => {
                let base = match nomo_ledger_dir {
                    Some(dir) => PathBuf::from(dir),
                    None => product_data_dir(home),
                };
                base.join("workbench")
            }
        };
        data_dir.join("tui")
    }

    /// Load drafts from `dir`. A missing, unreadable, or corrupt file yields
    /// an empty store - never an error, never a panic (divergence 2 above).
    /// The store remembers its target path regardless, so a later `save`
    /// still writes to the right place.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(DRAFTS_FILE_NAME);
        let drafts = DraftsFile::read(&path).unwrap_or_default().drafts;
        DraftStore {
            path,
            drafts,
            dirty: BTreeSet::new(),
        }
    }

    /// Load from the environment-resolved default directory.
    pub fn load_default() -> Self {
        Self::load(&Self::resolve_dir())
    }

    /// The stored draft for a session, or `None` when none was ever typed.
    /// Note an empty string is a real value here: it is what submission
    /// leaves behind, and callers restore it verbatim like the TS runner.
    pub fn get(&self, session_id: Option<&str>) -> Option<&str> {
        self.drafts
            .get(Self::key_for(session_id))
            .map(String::as_str)
    }

    /// The stored draft or the empty string, matching the TS restore
    /// expression `drafts[ui.sessionId ?? "new"] ?? ""`.
    pub fn get_or_empty(&self, session_id: Option<&str>) -> &str {
        self.get(session_id).unwrap_or("")
    }

    /// Stage a draft in memory. Does not persist; call [`DraftStore::save`].
    /// The TS `/`-prefix exclusion is deliberately not enforced here - it is
    /// composer logic (workspace-runner.ts:1559) owned by the integration.
    pub fn set(&mut self, session_id: Option<&str>, value: impl Into<String>) {
        let key = Self::key_for(session_id);
        self.dirty.insert(key.to_string());
        self.drafts.insert(key.to_string(), value.into());
    }

    /// Clear a draft the way submission does in TS: the key stays, the value
    /// becomes the empty string (workspace-runner.ts:1869).
    pub fn clear(&mut self, session_id: Option<&str>) {
        self.set(session_id, String::new());
    }

    /// Read-only view of the raw map, for future eviction or debugging UI.
    pub fn drafts(&self) -> &BTreeMap<String, String> {
        &self.drafts
    }

    /// Persist atomically: unique temp file in the same directory, fsync,
    /// rename over the target, fsync the directory on unix. A crash at any
    /// point leaves either the old file or nothing - never a torn file.
    /// The temp file is unlinked on every failure path.
    pub fn save(&mut self) -> io::Result<()> {
        let dir = self
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }

        // A window can stay open across many saves by another client.
        // Never replay its entire boot snapshot over a newer file.
        let _lock = lock_drafts(&dir)?;
        let mut latest = DraftsFile::read(&self.path)?;
        for key in &self.dirty {
            latest.drafts.insert(key.clone(), self.drafts[key].clone());
        }
        let body = serde_json::to_vec(&latest).map_err(io::Error::other)?;

        static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let tmp = dir.join(format!(
            ".drafts.json.tmp.{}.{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));

        let write_result = (|| -> io::Result<()> {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp)?;
            file.write_all(&body)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &self.path)?;
            #[cfg(unix)]
            {
                // Flush the directory entry so the rename itself is durable,
                // mirroring storage.ts's dir fsync (non-Windows only there).
                if let Ok(dir_fd) = fs::File::open(&dir) {
                    let _ = dir_fd.sync_all();
                }
            }
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&tmp);
        } else {
            self.dirty.clear();
        }
        write_result
    }

    /// Path this store persists to.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// `~/.nomo` when it exists, else `~/.void` when only the legacy tree exists,
/// else `~/.nomo` - a direct port of `dataDir` in packages/ledger/src/paths.ts.
fn product_data_dir(home: &Path) -> PathBuf {
    let current = home.join(".nomo");
    if current.exists() {
        return current;
    }
    let legacy = home.join(".void");
    if legacy.exists() {
        return legacy;
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// Unique temp dir per test; removed on drop. Never touches real HOME.
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = env::temp_dir().join(format!(
                "nomo-draft-store-test-{}-{}-{}",
                tag,
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn round_trip_save_load() {
        let tmp = TempDir::new("round-trip");
        let mut store = DraftStore::load(&tmp.0);
        store.set(Some("sess-1"), "hello world");
        store.set(None, "unsent new-session prompt");
        store.save().unwrap();

        let reloaded = DraftStore::load(&tmp.0);
        assert_eq!(reloaded.get(Some("sess-1")), Some("hello world"));
        assert_eq!(reloaded.get(None), Some("unsent new-session prompt"));
    }

    #[test]
    fn missing_file_loads_empty() {
        let tmp = TempDir::new("missing");
        let store = DraftStore::load(&tmp.0.join("never-written"));
        assert_eq!(store.get(Some("anything")), None);
        assert_eq!(store.get_or_empty(None), "");
        // Saving after a missing load still lands in the right place.
        assert!(store.path().ends_with(DRAFTS_FILE_NAME));
    }

    #[test]
    fn corrupt_file_tolerated_as_empty() {
        let tmp = TempDir::new("corrupt");
        fs::write(tmp.0.join(DRAFTS_FILE_NAME), b"{not json at all\x00\x01").unwrap();
        let store = DraftStore::load(&tmp.0);
        assert_eq!(store.get(None), None);
        // Truncated valid-prefix JSON is also corrupt, also tolerated.
        fs::write(tmp.0.join(DRAFTS_FILE_NAME), b"{\"drafts\": {\"new\":").unwrap();
        assert_eq!(DraftStore::load(&tmp.0).get(None), None);
    }

    #[test]
    fn wrong_shape_json_tolerated_as_empty() {
        let tmp = TempDir::new("wrong-shape");
        // Valid JSON, wrong schema - drafts values must be strings.
        fs::write(tmp.0.join(DRAFTS_FILE_NAME), br#"{"drafts": {"new": 42}}"#).unwrap();
        assert_eq!(DraftStore::load(&tmp.0).get(None), None);
    }

    #[test]
    fn corrupt_file_is_replaced_on_save() {
        let tmp = TempDir::new("corrupt-replace");
        fs::write(tmp.0.join(DRAFTS_FILE_NAME), b"garbage").unwrap();
        let mut store = DraftStore::load(&tmp.0);
        store.set(None, "recovered");
        store.save().unwrap();
        assert_eq!(DraftStore::load(&tmp.0).get(None), Some("recovered"));
    }

    #[test]
    fn per_session_key_isolation() {
        let tmp = TempDir::new("isolation");
        let mut store = DraftStore::load(&tmp.0);
        store.set(None, "new-session draft");
        store.set(Some("a"), "draft for a");
        store.set(Some("b"), "draft for b");
        // Mutating one session must not disturb the others, and the
        // literal id "new" collides with the fallback key exactly like TS
        // (both are the pre-session composer bucket).
        store.set(Some("new"), "overlaps fallback");
        assert_eq!(store.get(None), Some("overlaps fallback"));
        assert_eq!(store.get(Some("a")), Some("draft for a"));
        assert_eq!(store.get(Some("b")), Some("draft for b"));
        store.save().unwrap();
        let reloaded = DraftStore::load(&tmp.0);
        assert_eq!(reloaded.get(Some("a")), Some("draft for a"));
        assert_eq!(reloaded.get(Some("b")), Some("draft for b"));
    }

    #[test]
    fn stale_window_saves_only_its_own_edits() {
        let tmp = TempDir::new("two-windows");
        let mut a = DraftStore::load(&tmp.0);
        let mut b = DraftStore::load(&tmp.0);
        a.set(Some("a"), "žluťoučký kůň\n📝");
        a.save().unwrap();
        b.set(Some("b"), "other window");
        b.save().unwrap();
        let saved = DraftStore::load(&tmp.0);
        assert_eq!(saved.get(Some("a")), Some("žluťoučký kůň\n📝"));
        assert_eq!(saved.get(Some("b")), Some("other window"));

        // A later edit must not replay a previously saved key or undo a clear.
        b.clear(Some("a"));
        b.save().unwrap();
        a.set(None, "next prompt");
        a.save().unwrap();
        let saved = DraftStore::load(&tmp.0);
        assert_eq!(saved.get(Some("a")), Some(""));
        assert_eq!(saved.get(Some("b")), Some("other window"));
        assert_eq!(saved.get(None), Some("next prompt"));
    }

    #[test]
    fn concurrent_windows_keep_both_drafts() {
        let tmp = TempDir::new("parallel");
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for key in ["a", "b"] {
                let mut store = DraftStore::load(&tmp.0);
                let ready = &barrier;
                scope.spawn(move || {
                    store.set(Some(key), key);
                    ready.wait();
                    // A loaded runner can exhaust the 50 ms UI lock budget.
                    // Retry only contention, once both first attempts finished.
                    let result = store.save();
                    ready.wait();
                    if let Err(error) = result {
                        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
                        store.save().unwrap();
                    }
                });
            }
        });
        let saved = DraftStore::load(&tmp.0);
        assert_eq!(saved.get(Some("a")), Some("a"));
        assert_eq!(saved.get(Some("b")), Some("b"));
    }

    #[test]
    fn busy_save_preserves_the_file_and_pending_edits_for_retry() {
        let tmp = TempDir::new("busy");
        let mut store = DraftStore::load(&tmp.0);
        store.set(Some("a"), "original");
        store.save().unwrap();
        let lock = lock_drafts(&tmp.0).unwrap();
        store.set(Some("b"), "pending");
        let error = store.save().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "busy; edit again");
        assert_eq!(DraftStore::load(&tmp.0).get(Some("b")), None);
        drop(lock);

        let mut other = DraftStore::load(&tmp.0);
        other.set(Some("a"), "newer");
        other.save().unwrap();
        store.save().unwrap();
        let saved = DraftStore::load(&tmp.0);
        assert_eq!(saved.get(Some("a")), Some("newer"));
        assert_eq!(saved.get(Some("b")), Some("pending"));
    }

    #[test]
    fn submission_clears_to_empty_string_not_absent() {
        let tmp = TempDir::new("clear");
        let mut store = DraftStore::load(&tmp.0);
        store.set(Some("s"), "typed");
        store.clear(Some("s"));
        // TS keeps the key with an empty value (workspace-runner.ts:1869);
        // callers restore "" verbatim and the key remains in the map.
        assert_eq!(store.get(Some("s")), Some(""));
        assert!(store.drafts().contains_key("s"));
        store.save().unwrap();
        let reloaded = DraftStore::load(&tmp.0);
        assert_eq!(reloaded.get_or_empty(Some("s")), "");
        assert!(reloaded.drafts().contains_key("s"));
    }

    #[test]
    fn no_eviction_at_scale() {
        // TS has no size/count limits: many sessions and large drafts all
        // round-trip untouched. This pins the absence of eviction.
        let tmp = TempDir::new("scale");
        let mut store = DraftStore::load(&tmp.0);
        let large = "x".repeat(256 * 1024);
        for i in 0..200 {
            let key = format!("session-{i}");
            store.set(Some(key.as_str()), format!("draft {i}"));
        }
        store.set(Some("big"), large.clone());
        store.save().unwrap();
        let reloaded = DraftStore::load(&tmp.0);
        assert_eq!(reloaded.drafts().len(), 201);
        assert_eq!(reloaded.get(Some("session-199")), Some("draft 199"));
        assert_eq!(reloaded.get(Some("big")), Some(large.as_str()));
    }

    #[test]
    fn unicode_and_multiline_round_trip() {
        let tmp = TempDir::new("unicode");
        let mut store = DraftStore::load(&tmp.0);
        let text = "příliš žluťoučký kůň\nsecond line\t🚀 \"quoted\"";
        store.set(None, text);
        store.save().unwrap();
        assert_eq!(DraftStore::load(&tmp.0).get(None), Some(text));
    }

    #[test]
    fn save_is_atomic_no_leftover_temp_files() {
        let tmp = TempDir::new("atomic");
        let mut store = DraftStore::load(&tmp.0);
        store.set(None, "one");
        store.save().unwrap();
        store.set(None, "two");
        store.save().unwrap();
        let mut entries: Vec<_> = fs::read_dir(&tmp.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        assert_eq!(entries, [LOCK_FILE_NAME, DRAFTS_FILE_NAME]);
        assert_eq!(fs::metadata(tmp.0.join(LOCK_FILE_NAME)).unwrap().len(), 0);
        assert_eq!(DraftStore::load(&tmp.0).get(None), Some("two"));
    }

    #[test]
    fn resolve_dir_env_chain() {
        let home = Path::new("/nonexistent-home");
        // NOMO_DATA_DIR wins outright.
        assert_eq!(
            DraftStore::resolve_dir_with(
                Some(OsStr::new("/data")),
                Some(OsStr::new("/ledger")),
                home
            ),
            PathBuf::from("/data/tui")
        );
        // NOMO_LEDGER_DIR gets "workbench" appended.
        assert_eq!(
            DraftStore::resolve_dir_with(None, Some(OsStr::new("/ledger")), home),
            PathBuf::from("/ledger/workbench/tui")
        );
        // Bare home falls back to product_data_dir + workbench.
        assert_eq!(
            DraftStore::resolve_dir_with(None, None, home),
            PathBuf::from("/nonexistent-home/.nomo/workbench/tui")
        );
    }

    #[test]
    fn product_data_dir_legacy_resolution() {
        let tmp = TempDir::new("legacy");
        // Neither exists: current default.
        assert_eq!(product_data_dir(&tmp.0), tmp.0.join(".nomo"));
        // Only legacy exists: legacy wins.
        fs::create_dir_all(tmp.0.join(".void")).unwrap();
        assert_eq!(product_data_dir(&tmp.0), tmp.0.join(".void"));
        // Both exist: current wins.
        fs::create_dir_all(tmp.0.join(".nomo")).unwrap();
        assert_eq!(product_data_dir(&tmp.0), tmp.0.join(".nomo"));
    }

    #[cfg(unix)]
    #[test]
    fn file_permissions_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("perms");
        let mut store = DraftStore::load(&tmp.0);
        store.set(None, "secret draft");
        store.save().unwrap();
        for name in [DRAFTS_FILE_NAME, LOCK_FILE_NAME] {
            let mode = fs::metadata(tmp.0.join(name)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}

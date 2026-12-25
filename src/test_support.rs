//! Shared test-only helpers.

use std::path::{Path, PathBuf};

/// Creates a directory at `data_dir.join(name)` and returns that path for use as
/// `data_path` when the vault must become unusable *after* it already exists.
/// A plain file at that location reads differently on Windows than on Unix (often
/// “vault vanished”), so use a directory when save/load should fail consistently.
pub(crate) fn directory_as_vault_path(data_dir: &Path, name: &str) -> PathBuf {
    let path = data_dir.join(name);
    std::fs::create_dir(&path).unwrap();
    path
}

/// Returns a vault path whose parent path is a plain file, so the first write fails
/// when creating the parent directory. For write-time failures only — not when the
/// vault file already exists and must become unreadable; use [`directory_as_vault_path`].
pub(crate) fn unwritable_vault_path(data_dir: &Path, blocked_parent_name: &str) -> PathBuf {
    let blocked = data_dir.join(blocked_parent_name);
    std::fs::write(&blocked, b"not a directory").unwrap();
    blocked.join(crate::DATA_FILE_NAME)
}

/// Serializes every reader/writer of `COFFERLY_DATA_DIR` so parallel tests
/// cannot overwrite each other's data dir.
static COFFERLY_DATA_DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Holds `COFFERLY_DATA_DIR_LOCK` without changing the variable, for tests
/// that must not overlap `CofferlyApp::new` (it sweeps `cofferly-*` temp files).
pub(crate) fn data_dir_lock() -> std::sync::MutexGuard<'static, ()> {
    COFFERLY_DATA_DIR_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Points `COFFERLY_DATA_DIR` at a temp dir for the life of the guard and
/// restores the previous value on drop, so this test cannot leak state to
/// others even if an assertion panics.
///
/// Construction holds `COFFERLY_DATA_DIR_LOCK` for the guard lifetime.
pub(crate) struct ScopedDataDir {
    previous: Option<std::ffi::OsString>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl ScopedDataDir {
    pub(crate) fn set(path: &std::path::Path) -> Self {
        let lock = data_dir_lock();
        let previous = std::env::var_os("COFFERLY_DATA_DIR");
        // SAFETY: the mutex serializes every reader/writer of this env var.
        unsafe { std::env::set_var("COFFERLY_DATA_DIR", path) };
        Self {
            previous,
            _lock: lock,
        }
    }
}

impl Drop for ScopedDataDir {
    fn drop(&mut self) {
        // SAFETY: see `set` above.
        unsafe {
            match &self.previous {
                Some(previous) => std::env::set_var("COFFERLY_DATA_DIR", previous),
                None => std::env::remove_var("COFFERLY_DATA_DIR"),
            }
        }
    }
}

/// Seeded xorshift64 generator, so tests over random inputs repeat exactly.
pub(crate) struct XorShift64(u64);

impl XorShift64 {
    /// `seed` must not be zero: xorshift never leaves the all-zero state.
    pub(crate) fn new(seed: u64) -> Self {
        assert_ne!(seed, 0);
        Self(seed)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Uniform in `0.0..1.0`, from the top 16 bits.
    pub(crate) fn next_unit(&mut self) -> f32 {
        let [.., low, high] = self.next_u64().to_le_bytes();
        f32::from(u16::from_le_bytes([low, high])) / 65_536.0
    }
}

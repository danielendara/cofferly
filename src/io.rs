use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use crate::crypto::{SessionCrypto, VaultSession};
use crate::data::AppData;
use crate::envelope_v4::{SlotKind, V4Session, VaultError};
use crate::{APP_NAME, DATA_FILE_NAME, PREVIOUS_DATA_FILE_NAME};
use chrono::NaiveDate;

#[derive(Debug, Default)]
pub struct DataVaultPreparation {
    /// The previous encrypted file is deliberately retained until the user has
    /// unlocked and verified the new vault on their own machine.
    pub preserved_previous_file: Option<PathBuf>,
}

pub fn data_path() -> PathBuf {
    app_data_base().join(APP_NAME).join(DATA_FILE_NAME)
}

fn previous_data_path() -> PathBuf {
    app_data_base().join(APP_NAME).join(PREVIOUS_DATA_FILE_NAME)
}

fn app_data_base() -> PathBuf {
    // Maintainer / screenshot isolation — not used in normal family installs.
    if let Ok(dir) = std::env::var("COFFERLY_DATA_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::data_local_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The single-writer lock next to the vault, as found at startup.
#[derive(Debug)]
pub enum VaultLock {
    /// This process may write the vault for as long as it keeps the file open. `None` when
    /// the file system has no locks; the check before every write still applies.
    Held(Option<File>),
    /// Another running copy of Cofferly holds it.
    HeldElsewhere,
}

/// Takes the lock at `vault.cofferly.lock`. The system releases it when the process ends,
/// however it ends, so the file is left in place.
pub fn lock_vault(vault_path: &Path) -> Result<VaultLock, String> {
    let path = vault_path.with_file_name(format!("{DATA_FILE_NAME}.lock"));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Could not create {}: {err}", parent.display()))?;
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| format!("Could not open {}: {err}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(VaultLock::Held(Some(file))),
        Err(TryLockError::WouldBlock) => Ok(VaultLock::HeldElsewhere),
        Err(TryLockError::Error(err)) if err.kind() == ErrorKind::Unsupported => {
            Ok(VaultLock::Held(None))
        }
        Err(TryLockError::Error(err)) => Err(format!("Could not lock {}: {err}", path.display())),
    }
}

/// Deletes temp files that a write left behind when the process or computer stopped. They
/// hold only encrypted bytes. Call it only while holding the lock: another copy of Cofferly
/// could be writing one.
pub fn sweep_orphaned_temp_files(vault_path: &Path) {
    let Some(entries) = vault_path.parent().and_then(|dir| fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let is_temp = entry.file_name().to_string_lossy().starts_with(".tmp");
        if is_temp && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Write vault bytes atomically (also used by the screenshot capture helper).
pub fn save_encrypted_bytes(path: &Path, contents: &[u8]) -> Result<(), String> {
    write_atomically(path, contents)
}

/// Prepare the current vault path without risking the previous encrypted file.
///
/// When only `data.json` exists, its encrypted bytes are copied atomically to
/// `vault.cofferly` and verified byte-for-byte. The source is never deleted. If
/// both files exist, the current vault always wins and neither file is changed.
pub fn prepare_data_vault() -> Result<DataVaultPreparation, String> {
    prepare_data_vault_at(&data_path(), &previous_data_path())
}

fn prepare_data_vault_at(
    current_path: &Path,
    previous_path: &Path,
) -> Result<DataVaultPreparation, String> {
    if current_path.exists() {
        return Ok(DataVaultPreparation::default());
    }

    let Some(previous_bytes) = load_raw(previous_path)? else {
        return Ok(DataVaultPreparation::default());
    };

    if !crate::crypto::is_current_format(&previous_bytes) {
        return Err(format!(
            "{} is not a supported encrypted Cofferly file. It was left untouched and no new vault was created",
            previous_path.display()
        ));
    }

    write_new_atomically(current_path, &previous_bytes).map_err(|err| {
        format!(
            "Could not copy {} to {}: {err}. The original file was left untouched",
            previous_path.display(),
            current_path.display()
        )
    })?;

    let copied_bytes = load_raw(current_path)?
        .ok_or_else(|| format!("Copied vault is missing at {}", current_path.display()))?;
    if copied_bytes != previous_bytes {
        return Err(format!(
            "Copied vault verification failed at {}. The original file remains untouched",
            current_path.display()
        ));
    }

    Ok(DataVaultPreparation {
        preserved_previous_file: Some(previous_path.to_path_buf()),
    })
}

/// Suggested file name for a vault backup made on `date`.
pub fn backup_file_name(date: NaiveDate) -> String {
    format!("Cofferly-backup-{}.cofferly", date.format("%Y-%m-%d"))
}

/// Copy the encrypted vault byte-for-byte to `dest`, then read it back and
/// compare before reporting success. An existing file at `dest` is only
/// replaced when `replace_existing` is set (the parent confirmed it).
pub fn write_backup(dest: &Path, vault_bytes: &[u8], replace_existing: bool) -> Result<(), String> {
    if !crate::crypto::is_current_format(vault_bytes) {
        return Err(
            "The current vault is not a supported encrypted Cofferly file, so it was not backed up"
                .to_owned(),
        );
    }

    let written = if replace_existing {
        write_atomically(dest, vault_bytes)
    } else if dest.exists() {
        Err(format!("{} already exists", dest.display()))
    } else {
        write_new_atomically(dest, vault_bytes)
    };
    written.map_err(|err| format!("Could not write the backup to {}: {err}", dest.display()))?;

    match load_raw(dest)? {
        Some(copied) if copied == vault_bytes => Ok(()),
        _ => Err(format!(
            "Backup verification failed at {}. Try another folder",
            dest.display()
        )),
    }
}

/// Read a chosen backup and check it is an encrypted vault from Coffer Story or later.
/// Nothing is written.
pub fn read_backup(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = load_raw(path)?.ok_or_else(|| format!("{} was not found", path.display()))?;
    if !crate::crypto::is_current_format(&bytes) {
        return Err(format!(
            "{} is not a Cofferly backup. Nothing on this PC was changed",
            path.display()
        ));
    }
    if !matches!(
        bytes.first().copied(),
        Some(crate::crypto::STORY_VERSION | crate::crypto::VAULT_V4_VERSION)
    ) {
        return Err(
            "This backup is from before Coffer Story. Unlock it with its legacy PIN on the PC it came from, then make a new backup. Nothing on this PC was changed"
                .to_owned(),
        );
    }
    Ok(bytes)
}

/// Why `decrypt_app_data` failed, so each unlock call site can keep its exact
/// user-facing strings while sharing one decrypt -> parse -> normalize chain.
#[derive(Debug, PartialEq, Eq)]
pub enum DecryptAppDataError {
    /// Key unwrap or payload decryption failed (wrong secret or tampered data).
    Decrypt(String),
    /// Decrypted bytes are not valid JSON; carries the parser message.
    Parse(String),
    /// Valid JSON that does not normalize into usable app data.
    Invalid,
}

/// Shared decrypt -> JSON parse -> `normalize_app_data` chain used by every
/// unlock path. The plaintext stays inside this helper (zeroized on drop by
/// `crypto::decrypt`); only the normalized `AppData` and the `SessionCrypto`
/// leave it, so callers keep the same zeroization as inlining the chain.
pub fn decrypt_app_data(
    bytes: &[u8],
    secret: &str,
) -> Result<(AppData, SessionCrypto), DecryptAppDataError> {
    let (plain, session) =
        crate::crypto::decrypt(bytes, secret).map_err(DecryptAppDataError::Decrypt)?;
    let loaded = serde_json::from_slice::<AppData>(&plain)
        .map_err(|err| DecryptAppDataError::Parse(err.to_string()))?;
    crate::data::normalize_app_data(loaded)
        .ok_or(DecryptAppDataError::Invalid)
        .map(|data| (data, session))
}

/// Opens a version 4 vault through one key slot. Contents that decrypt but are not usable
/// app data are `Damaged`, like contents that do not decrypt.
pub fn open_v4(
    bytes: &[u8],
    kind: SlotKind,
    canonical: &str,
) -> Result<(AppData, V4Session), VaultError> {
    let (plain, session) = V4Session::open(bytes, kind, canonical)?;
    let data = serde_json::from_slice::<AppData>(&plain)
        .ok()
        .and_then(crate::data::normalize_app_data)
        .ok_or(VaultError::Damaged)?;
    Ok((data, session))
}

/// Decrypt a backup with the Coffer Story entered for it.
pub fn open_backup(bytes: &[u8], secret: &str) -> Result<(AppData, SessionCrypto), String> {
    decrypt_app_data(bytes, secret).map_err(|err| match err {
        DecryptAppDataError::Decrypt(_) => {
            "Wrong Coffer Story for this backup, or the file is damaged.".to_owned()
        }
        DecryptAppDataError::Parse(_) | DecryptAppDataError::Invalid => {
            "The backup is invalid after decryption.".to_owned()
        }
    })
}

/// Replace the vault at `current_path` with `backup_bytes`, but only while it still holds
/// `expected` (`None`: there is no vault yet).
///
/// The current vault (if any) is first kept next to it as
/// `vault.pre-restore-<stamp>.cofferly` and verified; the replace itself is
/// atomic. Any failure before the replace leaves the current vault untouched,
/// and a failure after it puts the original bytes back. Returns the
/// pre-restore copy's path.
pub fn restore_vault(
    current_path: &Path,
    expected: Option<&[u8]>,
    backup_bytes: &[u8],
    stamp: &str,
) -> Result<Option<PathBuf>, VaultWriteError> {
    if !crate::crypto::is_current_format(backup_bytes) {
        return Err("The backup is not a supported encrypted Cofferly file"
            .to_owned()
            .into());
    }

    require_unchanged(current_path, expected)?;
    let kept = expected
        .map(|current| keep_copy(current_path, "pre-restore", stamp, current))
        .transpose()?;
    replace_verified(current_path, expected, backup_bytes)?;
    Ok(kept)
}

const PRE_V4_PREFIX: &str = "vault.pre-v4-";
const VAULT_SUFFIX: &str = ".cofferly";

pub struct MigratedVault {
    pub bytes: Vec<u8>,
    /// The copy of the vault as it was before.
    pub kept: PathBuf,
}

/// Replaces the version 2 or 3 vault at `path` with a version 4 one holding `data`.
///
/// `session` must be new: its data key and vault id belong to this vault alone. In order:
/// 1. the file must still hold `expected`;
/// 2. it is copied to `vault.pre-v4-<stamp>.cofferly` and the copy is read back;
/// 3. the new vault is built and checked in memory;
/// 4. it replaces the file atomically, the folder is synced, and the file is read back.
///
/// On an error the file holds `expected` again, except after `NotRestored`. A process that
/// is stopped at any point leaves either the old or the new vault, complete.
pub fn migrate_to_v4(
    path: &Path,
    expected: &[u8],
    data: &AppData,
    session: &V4Session,
    stamp: &str,
) -> Result<MigratedVault, VaultWriteError> {
    require_unchanged(path, Some(expected))?;
    let kept = keep_copy(path, "pre-v4", stamp, expected)?;

    let json = to_json(data)?;
    let bytes = session.seal(&json).map_err(|err| err.to_string())?;
    check_sealed(session, &bytes, &json)?;

    require_unchanged(path, Some(expected))?;
    replace_verified(path, Some(expected), &bytes).map_err(|err| match err {
        VaultWriteError::NotRestored(err) => VaultWriteError::NotRestored(format!(
            "{err}. The vault from before is kept at {}",
            kept.display()
        )),
        other => other,
    })?;
    Ok(MigratedVault { bytes, kept })
}

/// Opens `sealed` with the key it was made with, without a key derivation, and compares what
/// is inside with `json`. It must also be something the next unlock accepts.
fn check_sealed(session: &V4Session, sealed: &[u8], json: &[u8]) -> Result<(), String> {
    let same = session
        .reopen(sealed)
        .ok()
        .and_then(|plain| serde_json::from_slice::<AppData>(&plain).ok())
        .filter(|data| crate::data::normalize_app_data(data.clone()).is_some())
        .and_then(|data| to_json(&data).ok())
        .is_some_and(|reopened| reopened.as_slice() == json);
    if same {
        Ok(())
    } else {
        Err("The new vault did not match the wallets it was made from".to_owned())
    }
}

/// The copies `migrate_to_v4` kept next to the vault, oldest first.
pub fn pre_v4_copies(vault_path: &Path) -> Vec<PathBuf> {
    let Some(entries) = vault_path.parent().and_then(|dir| fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    let mut copies: Vec<_> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(PRE_V4_PREFIX)
                && name.ends_with(VAULT_SUFFIX)
                && entry.file_type().is_ok_and(|kind| kind.is_file())
        })
        .map(|entry| entry.path())
        .collect();
    copies.sort();
    copies
}

/// Writes `bytes`, the current vault, to `vault.<label>-<stamp>.cofferly` next to it and
/// reads the copy back. Never replaces an existing file.
fn keep_copy(vault_path: &Path, label: &str, stamp: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = vault_path.with_file_name(format!("vault.{label}-{stamp}{VAULT_SUFFIX}"));
    persist_new(&path, bytes)
        .and_then(|()| sync_parent_dir(&path))
        .map_err(|err| {
            format!(
                "Could not keep a copy of the current vault at {}: {err}",
                path.display()
            )
        })?;
    read_back(&path, bytes)
        .map_err(|err| format!("Could not verify the copy of the current vault: {err}"))?;
    Ok(path)
}

pub fn load_raw(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("Could not read {}: {err}", path.display())),
    }
}

fn to_json(data: &AppData) -> Result<Zeroizing<Vec<u8>>, String> {
    serde_json::to_vec(data)
        .map(Zeroizing::new)
        .map_err(|err| format!("Failed to serialize data: {err}"))
}

/// Encrypt and write `data`, returning the ciphertext so callers can cache it
/// without a redundant disk read. `expected` is as for [`replace_if_unchanged`].
pub fn save_encrypted(
    path: &Path,
    expected: Option<&[u8]>,
    data: &AppData,
    pin: &str,
    session: &mut Option<SessionCrypto>,
) -> Result<Vec<u8>, VaultWriteError> {
    let json = to_json(data)?;
    let encrypted = crate::crypto::encrypt(&json, pin, session)?;

    replace_if_unchanged(path, expected, &encrypted)?;
    Ok(encrypted)
}

/// Saves `data` in the open vault's own format. Without a session this creates a Coffer
/// Story vault for `pin` and keeps its session. `expected` is as for
/// [`replace_if_unchanged`].
pub fn save_vault(
    path: &Path,
    expected: Option<&[u8]>,
    data: &AppData,
    pin: &str,
    session: &mut Option<VaultSession>,
) -> Result<Vec<u8>, VaultWriteError> {
    let json = to_json(data)?;
    let encrypted = match session {
        Some(VaultSession::V4(session)) => session.seal(&json).map_err(|err| err.to_string())?,
        Some(VaultSession::Story(session)) => session.encrypt_payload(&json)?,
        None => {
            let mut story = None;
            let encrypted = crate::crypto::encrypt(&json, pin, &mut story)?;
            *session = story.map(VaultSession::Story);
            encrypted
        }
    };
    replace_if_unchanged(path, expected, &encrypted)?;
    Ok(encrypted)
}

/// Why a vault was not written.
#[derive(Debug, PartialEq, Eq)]
pub enum VaultWriteError {
    /// The file is not the one this app read, so it was not replaced.
    Changed,
    /// The file is as it was.
    Failed(String),
    /// The write could not be verified, and neither could putting the original back.
    NotRestored(String),
}

impl fmt::Display for VaultWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Changed => {
                "the vault file changed on disk, so it was not replaced. Close and reopen Cofferly to load it"
            }
            Self::Failed(err) | Self::NotRestored(err) => err,
        })
    }
}

impl From<String> for VaultWriteError {
    fn from(err: String) -> Self {
        Self::Failed(err)
    }
}

/// Seals `data` with `session` and writes it. `expected` is as for [`replace_if_unchanged`].
/// Returns the bytes written.
pub fn write_v4_if_unchanged(
    path: &Path,
    expected: Option<&[u8]>,
    data: &AppData,
    session: &V4Session,
) -> Result<Vec<u8>, VaultWriteError> {
    let sealed = session
        .seal(&to_json(data)?)
        .map_err(|err| err.to_string())?;
    replace_if_unchanged(path, expected, &sealed)?;
    Ok(sealed)
}

fn require_unchanged(path: &Path, expected: Option<&[u8]>) -> Result<(), VaultWriteError> {
    if load_raw(path)?.as_deref() == expected {
        Ok(())
    } else {
        Err(VaultWriteError::Changed)
    }
}

/// Writes `contents` atomically, but only while the file at `path` still holds `expected`
/// (`None`: there is no file).
fn replace_if_unchanged(
    path: &Path,
    expected: Option<&[u8]>,
    contents: &[u8],
) -> Result<(), VaultWriteError> {
    require_unchanged(path, expected)?;
    if expected.is_some() {
        write_atomically(path, contents)?;
    } else {
        write_new_atomically(path, contents)?;
    }
    Ok(())
}

/// Replaces the file at `path`, syncs its folder and reads the file back. If either of the
/// last two fails, `original` is written back.
fn replace_verified(
    path: &Path,
    original: Option<&[u8]>,
    contents: &[u8],
) -> Result<(), VaultWriteError> {
    persist_replacing(path, contents)
        .map_err(|err| format!("Could not replace {}: {err}", path.display()))?;

    let synced = match sync_parent_dir(path) {
        // There is no older vault to protect, and the new one is in place.
        Err(_) if original.is_none() => Ok(()),
        synced => synced,
    };
    let Err(err) = synced.and_then(|()| read_back(path, contents)) else {
        return Ok(());
    };
    let Some(original) = original else {
        return Err(VaultWriteError::Failed(err));
    };
    match write_atomically(path, original).and_then(|()| read_back(path, original)) {
        Ok(()) => Err(VaultWriteError::Failed(err)),
        Err(restore_err) => Err(VaultWriteError::NotRestored(format!(
            "{err}. The original could not be put back: {restore_err}"
        ))),
    }
}

/// Places in a file write where tests make it fail, change the file or stop the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteStep {
    TempWrite,
    TempSync,
    Rename,
    DirSync,
    ReadBack,
}

#[cfg(test)]
type StepHook = Box<dyn FnMut(WriteStep, &Path) -> Result<(), String>>;

#[cfg(test)]
thread_local! {
    /// Called on this thread just before each step of writing the file at the given path. An
    /// error takes the place of that step.
    pub(crate) static STEP_HOOK: std::cell::RefCell<Option<StepHook>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn before(step: WriteStep, path: &Path) -> Result<(), String> {
    STEP_HOOK.with_borrow_mut(|hook| hook.as_mut().map_or(Ok(()), |hook| hook(step, path)))
}

#[cfg(not(test))]
fn before(_step: WriteStep, _path: &Path) -> Result<(), String> {
    Ok(())
}

fn write_atomically(path: &Path, contents: &[u8]) -> Result<(), String> {
    persist_replacing(path, contents)?;
    // The file is already replaced, so an error here must not read as "not saved".
    let _ = sync_parent_dir(path);
    Ok(())
}

/// Create a new file atomically without replacing a file another process may
/// have created after our existence check.
fn write_new_atomically(path: &Path, contents: &[u8]) -> Result<(), String> {
    persist_new(path, contents)?;
    let _ = sync_parent_dir(path);
    Ok(())
}

fn persist_replacing(path: &Path, contents: &[u8]) -> Result<(), String> {
    synced_temp_file(path, contents)?
        .persist(path)
        .map_err(|err| err.error.to_string())?;
    Ok(())
}

fn persist_new(path: &Path, contents: &[u8]) -> Result<(), String> {
    synced_temp_file(path, contents)?
        .persist_noclobber(path)
        .map_err(|err| err.error.to_string())?;
    Ok(())
}

/// A complete, synced file next to `path`. Only the rename is left to do.
fn synced_temp_file(path: &Path, contents: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Could not find parent folder for {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let mut temp_file = tempfile::NamedTempFile::new_in(parent).map_err(|err| err.to_string())?;
    before(WriteStep::TempWrite, path)?;
    temp_file
        .write_all(contents)
        .map_err(|err| err.to_string())?;
    before(WriteStep::TempSync, path)?;
    temp_file
        .as_file_mut()
        .sync_all()
        .map_err(|err| err.to_string())?;
    before(WriteStep::Rename, path)?;
    Ok(temp_file)
}

/// Makes a rename in the folder of `path` survive a power cut. On Windows the file system
/// journals renames and a folder cannot be synced this way, so there is nothing to do.
fn sync_parent_dir(path: &Path) -> Result<(), String> {
    before(WriteStep::DirSync, path)?;
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        match File::open(parent).and_then(|dir| dir.sync_all()) {
            Ok(()) => {}
            // Some file systems have no such operation.
            Err(err) if matches!(err.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => {}
            Err(err) => return Err(format!("Could not sync {}: {err}", parent.display())),
        }
    }
    Ok(())
}

fn read_back(path: &Path, expected: &[u8]) -> Result<(), String> {
    before(WriteStep::ReadBack, path)?;
    if load_raw(path)?.as_deref() == Some(expected) {
        Ok(())
    } else {
        Err(format!("Verification failed at {}", path.display()))
    }
}

/// Reserves a fresh, unpredictably-named temp file for family data (ledger
/// exports, the recovery card). Created with owner-only permissions (0600 on
/// Unix by default via `tempfile`) and a random suffix so a shared `/tmp`
/// cannot expose the contents to other local users or a pre-planted symlink.
/// Returns the persisted path; the caller writes its content and is
/// responsible for deleting it promptly (e.g. on lock/exit) rather than
/// leaving it for the next launch's best-effort cleanup.
pub fn reserve_private_temp_path(stem: &str, ext: &str) -> Result<PathBuf, String> {
    let temp_file = tempfile::Builder::new()
        .prefix(&format!("cofferly-{stem}-"))
        .suffix(&format!(".{ext}"))
        .rand_bytes(12)
        .tempfile_in(std::env::temp_dir())
        .map_err(|err| err.to_string())?;

    let (_file, path) = temp_file.keep().map_err(|err| err.error.to_string())?;
    Ok(path)
}

/// Best-effort cleanup of previous print artifacts under the OS temp directory.
pub fn cleanup_temp_print_artifacts() {
    cleanup_print_artifacts_in(&std::env::temp_dir());
}

fn is_print_artifact_name(name: &str) -> bool {
    name.starts_with("cofferly-") && (name.ends_with(".html") || name.ends_with(".csv"))
}

fn cleanup_print_artifacts_in(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_print_artifact_name(name) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::default_app_data;
    use tempfile::tempdir;

    fn encrypted_fixture(pin: &str) -> Vec<u8> {
        let serialized = serde_json::to_vec(&default_app_data()).unwrap();
        let mut session = None;
        crate::crypto::encrypt(&serialized, pin, &mut session).unwrap()
    }

    fn story_fixture(secret: &str, child_name: &str) -> Vec<u8> {
        let mut data = default_app_data();
        data.wallets[0].child_name = child_name.to_owned();
        let serialized = serde_json::to_vec(&data).unwrap();
        let mut session = Some(crate::crypto::SessionCrypto::establish(secret).unwrap());
        crate::crypto::encrypt(&serialized, secret, &mut session).unwrap()
    }

    #[test]
    fn backup_file_name_uses_the_date() {
        let date = NaiveDate::from_ymd_opt(2026, 9, 3).unwrap();
        assert_eq!(
            backup_file_name(date),
            "Cofferly-backup-2026-09-03.cofferly"
        );
    }

    #[test]
    fn print_artifact_sweep_removes_only_matching_files() {
        let dir = tempdir().unwrap();
        let swept = [
            "cofferly-a-ledger-XXXX.html",
            "cofferly-ledgers-XXXX.csv",
            "cofferly-recovery-card-XXXX.html",
        ];
        let kept = [
            "Cofferly-backup-2026-09-03.cofferly",
            "vault.cofferly",
            "cofferly-notes.txt",
            "other.html",
        ];
        for name in swept.iter().chain(kept.iter()) {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        fs::create_dir(dir.path().join("cofferly-dir.html")).unwrap();

        cleanup_print_artifacts_in(dir.path());

        for name in swept {
            assert!(!dir.path().join(name).exists(), "{name} should be swept");
        }
        for name in kept {
            assert!(dir.path().join(name).exists(), "{name} should be kept");
        }
        assert!(dir.path().join("cofferly-dir.html").is_dir());
    }

    #[test]
    fn reserved_temp_paths_match_the_sweep_pattern() {
        for ext in ["html", "csv"] {
            let path = reserve_private_temp_path("stem", ext).unwrap();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap();
            let matches = is_print_artifact_name(name);
            fs::remove_file(&path).unwrap();
            assert!(matches, "{name} should match the sweep pattern");
        }
    }

    #[test]
    fn backup_is_a_verified_byte_for_byte_copy() {
        let dir = tempdir().unwrap();
        let vault = story_fixture("story-secret", "Child A");
        let dest = dir
            .path()
            .join("backups")
            .join("Cofferly-backup-2026-09-03.cofferly");

        write_backup(&dest, &vault, false).unwrap();

        assert_eq!(fs::read(&dest).unwrap(), vault);
    }

    #[test]
    fn backup_never_overwrites_without_confirmation() {
        let dir = tempdir().unwrap();
        let vault = story_fixture("story-secret", "Child A");
        let dest = dir.path().join("existing.cofferly");
        fs::write(&dest, b"keep me").unwrap();

        let error = write_backup(&dest, &vault, false).unwrap_err();
        assert!(error.contains("already exists"));
        assert_eq!(fs::read(&dest).unwrap(), b"keep me");

        write_backup(&dest, &vault, true).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), vault);
    }

    #[test]
    fn backup_refuses_bytes_that_are_not_a_vault() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("backup.cofferly");

        assert!(write_backup(&dest, b"{}", false).is_err());
        assert!(!dest.exists());
    }

    #[test]
    fn restore_rejects_a_file_that_is_not_a_cofferly_backup() {
        let dir = tempdir().unwrap();
        let not_a_backup = dir.path().join("notes.cofferly");
        fs::write(&not_a_backup, br#"{"wallets":[]}"#).unwrap();

        let error = read_backup(&not_a_backup).unwrap_err();

        assert!(error.contains("not a Cofferly backup"));
        assert!(read_backup(&dir.path().join("missing.cofferly")).is_err());
    }

    #[test]
    fn restore_rejects_a_legacy_pin_backup() {
        let dir = tempdir().unwrap();
        let legacy = dir.path().join("legacy.cofferly");
        let mut bytes = encrypted_fixture("2468");
        bytes[0] = crate::crypto::LEGACY_PIN_VERSION;
        fs::write(&legacy, bytes).unwrap();

        assert!(read_backup(&legacy).unwrap_err().contains("legacy PIN"));
    }

    #[test]
    fn br_03_legacy_backup_rejection_message_is_unchanged() {
        let dir = tempdir().unwrap();
        let legacy = dir.path().join("legacy.cofferly");
        fs::write(&legacy, [crate::crypto::LEGACY_PIN_VERSION; 300]).unwrap();

        assert_eq!(
            read_backup(&legacy).unwrap_err(),
            "This backup is from before Coffer Story. Unlock it with its legacy PIN on the PC it came from, then make a new backup. Nothing on this PC was changed"
        );
    }

    #[test]
    fn br_04_v4_vault_backs_up_reads_back_and_restores_byte_for_byte() {
        use crate::envelope_v4::tests::{TEST_KDF, TEST_RECOVERY, TEST_ROTUNDA};
        use crate::envelope_v4::V4Session;
        use crate::recovery_code::RecoveryCode;

        let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
        let vault = V4Session::create(TEST_ROTUNDA, &code, TEST_KDF)
            .unwrap()
            .seal(&serde_json::to_vec(&default_app_data()).unwrap())
            .unwrap();
        assert!(crate::crypto::is_current_format(&vault));

        let dir = tempdir().unwrap();
        let backup = dir.path().join("backup.cofferly");
        write_backup(&backup, &vault, false).unwrap();
        let bytes = read_backup(&backup).unwrap();
        assert_eq!(bytes, vault);

        let current_path = dir.path().join(DATA_FILE_NAME);
        assert_eq!(
            restore_vault(&current_path, None, &bytes, "test").unwrap(),
            None
        );
        let restored = load_raw(&current_path).unwrap().unwrap();
        let (plain, _) = V4Session::open_with_recovery_code(&restored, TEST_RECOVERY).unwrap();
        assert!(serde_json::from_slice::<AppData>(&plain).is_ok());

        // The story unlock path has no way to open it, and says so instead of misreading it.
        assert!(matches!(
            decrypt_app_data(&restored, TEST_ROTUNDA),
            Err(DecryptAppDataError::Decrypt(_))
        ));
    }

    #[test]
    fn restore_rejects_the_wrong_story_and_accepts_the_right_one() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("backup.cofferly");
        fs::write(&path, story_fixture("right-story", "Child A")).unwrap();
        let bytes = read_backup(&path).unwrap();

        let error = open_backup(&bytes, "wrong-story").unwrap_err();
        assert!(error.contains("Wrong Coffer Story"));

        let (data, _session) = open_backup(&bytes, "right-story").unwrap();
        assert_eq!(data.wallets[0].child_name, "Child A");
    }

    #[test]
    fn restore_keeps_a_pre_restore_copy_and_replaces_the_vault() {
        let dir = tempdir().unwrap();
        let current_path = dir.path().join(DATA_FILE_NAME);
        let current = story_fixture("current-story", "Current child");
        let backup = story_fixture("backup-story", "Backup child");
        fs::write(&current_path, &current).unwrap();

        let kept = restore_vault(&current_path, Some(&current), &backup, "20260903-101500")
            .unwrap()
            .unwrap();

        assert_eq!(
            kept,
            dir.path()
                .join("vault.pre-restore-20260903-101500.cofferly")
        );
        assert_eq!(fs::read(&kept).unwrap(), current);
        assert_eq!(fs::read(&current_path).unwrap(), backup);
    }

    #[test]
    fn restore_onto_a_fresh_install_needs_no_pre_restore_copy() {
        let dir = tempdir().unwrap();
        let current_path = dir.path().join(DATA_FILE_NAME);
        let backup = story_fixture("backup-story", "Backup child");

        assert_eq!(
            restore_vault(&current_path, None, &backup, "stamp").unwrap(),
            None
        );
        assert_eq!(fs::read(&current_path).unwrap(), backup);
    }

    #[test]
    fn restore_failure_leaves_the_current_vault_untouched() {
        let dir = tempdir().unwrap();
        let current_path = dir.path().join(DATA_FILE_NAME);
        let current = story_fixture("current-story", "Current child");
        fs::write(&current_path, &current).unwrap();

        // Not a vault: rejected before anything is written.
        assert!(restore_vault(&current_path, Some(&current), b"not a vault", "a").is_err());
        assert_eq!(fs::read(&current_path).unwrap(), current);

        // The pre-restore copy cannot be created (name already taken): no replace.
        let taken = dir.path().join("vault.pre-restore-b.cofferly");
        fs::write(&taken, b"occupied").unwrap();
        let backup = story_fixture("backup-story", "Backup child");
        assert!(restore_vault(&current_path, Some(&current), &backup, "b").is_err());
        assert_eq!(fs::read(&current_path).unwrap(), current);
        assert_eq!(fs::read(&taken).unwrap(), b"occupied");
    }

    #[test]
    fn stores_current_data_in_vault_file() {
        assert_eq!(DATA_FILE_NAME, "vault.cofferly");
        assert_eq!(PREVIOUS_DATA_FILE_NAME, "data.json");
    }

    #[test]
    fn copies_previous_encrypted_file_and_preserves_the_backup() {
        let test_dir = tempdir().unwrap();
        let previous_path = test_dir.path().join(PREVIOUS_DATA_FILE_NAME);
        let current_path = test_dir.path().join(DATA_FILE_NAME);
        let previous_bytes = encrypted_fixture("2468");
        fs::write(&previous_path, &previous_bytes).unwrap();

        let preparation = prepare_data_vault_at(&current_path, &previous_path).unwrap();

        assert_eq!(
            preparation.preserved_previous_file.as_deref(),
            Some(previous_path.as_path())
        );
        assert_eq!(fs::read(&current_path).unwrap(), previous_bytes);
        assert_eq!(fs::read(&previous_path).unwrap(), previous_bytes);
        let (plaintext, _) = crate::crypto::decrypt(&previous_bytes, "2468").unwrap();
        let copied_data: AppData = serde_json::from_slice(&plaintext).unwrap();
        assert_eq!(copied_data.wallets.len(), default_app_data().wallets.len());
        assert_eq!(copied_data.wallets[0].child_name, "Child 1");
    }

    #[test]
    fn existing_current_vault_takes_precedence_without_touching_either_file() {
        let test_dir = tempdir().unwrap();
        let previous_path = test_dir.path().join(PREVIOUS_DATA_FILE_NAME);
        let current_path = test_dir.path().join(DATA_FILE_NAME);
        let previous_bytes = encrypted_fixture("1111");
        let current_bytes = encrypted_fixture("2222");
        fs::write(&previous_path, &previous_bytes).unwrap();
        fs::write(&current_path, &current_bytes).unwrap();

        let preparation = prepare_data_vault_at(&current_path, &previous_path).unwrap();

        assert!(preparation.preserved_previous_file.is_none());
        assert_eq!(fs::read(&current_path).unwrap(), current_bytes);
        assert_eq!(fs::read(&previous_path).unwrap(), previous_bytes);
    }

    #[test]
    fn unsupported_previous_file_is_left_untouched_without_creating_a_vault() {
        let test_dir = tempdir().unwrap();
        let previous_path = test_dir.path().join(PREVIOUS_DATA_FILE_NAME);
        let current_path = test_dir.path().join(DATA_FILE_NAME);
        let unsupported = br#"{"wallets":[]}"#;
        fs::write(&previous_path, unsupported).unwrap();

        let error = prepare_data_vault_at(&current_path, &previous_path).unwrap_err();

        assert!(error.contains("not a supported encrypted Cofferly file"));
        assert!(!current_path.exists());
        assert_eq!(fs::read(&previous_path).unwrap(), unsupported);
    }

    #[test]
    fn no_existing_files_is_a_clean_first_run() {
        let test_dir = tempdir().unwrap();
        let previous_path = test_dir.path().join(PREVIOUS_DATA_FILE_NAME);
        let current_path = test_dir.path().join(DATA_FILE_NAME);

        let preparation = prepare_data_vault_at(&current_path, &previous_path).unwrap();

        assert!(preparation.preserved_previous_file.is_none());
        assert!(!current_path.exists());
    }

    #[test]
    fn load_raw_returns_none_for_a_missing_file() {
        let test_dir = tempdir().unwrap();
        let path = test_dir.path().join(APP_NAME).join(DATA_FILE_NAME);

        assert_eq!(load_raw(&path).unwrap(), None);
    }

    #[test]
    fn save_encrypted_replaces_existing_file() {
        let test_dir = tempdir().unwrap();
        let path = test_dir.path().join(APP_NAME).join(DATA_FILE_NAME);
        let mut data = default_app_data();
        let pin = "1234";
        let mut session = None;

        save_encrypted(&path, None, &data, pin, &mut session).unwrap();
        let first_raw = load_raw(&path).unwrap().unwrap();

        data.wallets[0].child_name = "Encrypted Child".to_owned();
        save_encrypted(&path, Some(&first_raw), &data, pin, &mut session).unwrap();
        let second_raw = load_raw(&path).unwrap().unwrap();
        let (decrypted, _) = crate::crypto::decrypt(&second_raw, pin).unwrap();
        let loaded = serde_json::from_slice::<AppData>(&decrypted).unwrap();

        assert_ne!(first_raw, second_raw);
        assert_eq!(loaded.wallets[0].child_name, "Encrypted Child");
        // Second save should not need a new Argon2 wrap of a different key — same session.
        let header_len = 1 + 16 + 24 + 48;
        assert_eq!(&first_raw[..header_len], &second_raw[..header_len]);
    }

    #[test]
    fn write_atomically_replaces_existing_bytes() {
        let test_dir = tempdir().unwrap();
        let path = test_dir.path().join("nested").join("data.bin");

        write_atomically(&path, b"first").unwrap();
        write_atomically(&path, b"second").unwrap();

        assert_eq!(load_raw(&path).unwrap().unwrap(), b"second");
    }

    #[test]
    fn write_new_atomically_refuses_to_clobber_existing_file() {
        let test_dir = tempdir().unwrap();
        let path = test_dir.path().join("data.bin");
        fs::write(&path, b"original").unwrap();

        let error = write_new_atomically(&path, b"replacement").unwrap_err();

        assert!(!error.is_empty());
        assert_eq!(fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn write_atomically_fails_when_parent_is_not_a_directory() {
        let test_dir = tempdir().unwrap();
        let blocked = test_dir.path().join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        let path = blocked.join("data.bin");

        let error = write_atomically(&path, b"payload").unwrap_err();

        assert!(!error.is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn save_encrypted_write_failure_does_not_create_a_vault() {
        let test_dir = tempdir().unwrap();
        let blocked = test_dir.path().join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        let path = blocked.join(APP_NAME).join(DATA_FILE_NAME);
        let data = default_app_data();
        let mut session = None;

        let error = save_encrypted(&path, None, &data, "1234", &mut session).unwrap_err();

        assert!(matches!(error, VaultWriteError::Failed(_)));
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn save_encrypted_write_failure_leaves_existing_bytes_untouched() {
        use std::os::unix::fs::PermissionsExt;

        let test_dir = tempdir().unwrap();
        let path = test_dir.path().join(APP_NAME).join(DATA_FILE_NAME);
        let data = default_app_data();
        let pin = "1234";
        let mut session = None;
        save_encrypted(&path, None, &data, pin, &mut session).unwrap();
        let original = fs::read(&path).unwrap();

        let parent = path.parent().unwrap();
        let original_permissions = fs::metadata(parent).unwrap().permissions();
        let mut readonly = original_permissions.clone();
        readonly.set_mode(0o500);
        fs::set_permissions(parent, readonly).unwrap();
        let mut mutated = data;
        mutated.wallets[0].child_name = "Unsaved wallet".to_owned();
        let error =
            save_encrypted(&path, Some(&original), &mutated, pin, &mut session).unwrap_err();
        fs::set_permissions(parent, original_permissions).unwrap();

        assert!(matches!(error, VaultWriteError::Failed(_)));
        assert_eq!(fs::read(&path).unwrap(), original);
        let (plaintext, _) = crate::crypto::decrypt(&original, pin).unwrap();
        let loaded = serde_json::from_slice::<AppData>(&plaintext).unwrap();
        assert_eq!(
            loaded.wallets[0].child_name,
            default_app_data().wallets[0].child_name
        );
    }

    #[test]
    fn decrypt_app_data_roundtrips_with_the_right_secret() {
        let vault = story_fixture("right-story", "Child A");

        let (data, session) = decrypt_app_data(&vault, "right-story").unwrap();

        assert_eq!(data.wallets[0].child_name, "Child A");
        assert_eq!(session.version(), crate::crypto::STORY_VERSION);
    }

    #[test]
    fn decrypt_app_data_reports_a_wrong_secret_as_decrypt() {
        let vault = story_fixture("right-story", "Child A");

        let error = decrypt_app_data(&vault, "wrong-story").unwrap_err();

        assert!(matches!(error, DecryptAppDataError::Decrypt(_)));
    }

    #[test]
    fn decrypt_app_data_reports_garbage_plaintext_as_parse() {
        let mut session = None;
        let encrypted = crate::crypto::encrypt(b"not json", "1234", &mut session).unwrap();

        let error = decrypt_app_data(&encrypted, "1234").unwrap_err();

        assert!(matches!(error, DecryptAppDataError::Parse(_)));
    }

    #[test]
    fn decrypt_app_data_reports_unnormalizable_data_as_invalid() {
        let mut data = default_app_data();
        data.wallets.clear();
        let serialized = serde_json::to_vec(&data).unwrap();
        let mut session = None;
        let encrypted = crate::crypto::encrypt(&serialized, "1234", &mut session).unwrap();

        let error = decrypt_app_data(&encrypted, "1234").unwrap_err();

        assert_eq!(error, DecryptAppDataError::Invalid);
    }

    use crate::envelope_v4::tests::{TEST_KDF, TEST_RECOVERY, TEST_ROTUNDA};
    use crate::recovery_code::RecoveryCode;
    use std::time::{Duration, Instant};

    const STAMP: &str = "20261222-101500";

    fn new_v4_session() -> V4Session {
        let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
        V4Session::create(TEST_ROTUNDA, &code, TEST_KDF).unwrap()
    }

    /// A folder holding only a Coffer Story vault, and that vault's bytes.
    fn story_vault_dir() -> (tempfile::TempDir, PathBuf, Vec<u8>) {
        let dir = tempdir().unwrap();
        let path = dir.path().join(DATA_FILE_NAME);
        let old = story_fixture("old-story", "Child A");
        fs::write(&path, &old).unwrap();
        (dir, path, old)
    }

    fn temp_files(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"))
            .count()
    }

    #[test]
    fn mg_02_mg_07_migration_keeps_the_old_bytes_and_writes_a_vault_with_its_own_key() {
        let (dir, path, old) = story_vault_dir();
        let (data, old_session) = decrypt_app_data(&old, "old-story").unwrap();

        let migrated = migrate_to_v4(&path, &old, &data, &new_v4_session(), STAMP).unwrap();

        let kept = dir.path().join("vault.pre-v4-20261222-101500.cofferly");
        assert_eq!(migrated.kept, kept);
        assert_eq!(fs::read(&kept).unwrap(), old);
        assert!(decrypt_app_data(&fs::read(&kept).unwrap(), "old-story").is_ok());
        assert_eq!(pre_v4_copies(&path), [kept]);
        let new = fs::read(&path).unwrap();
        assert_eq!(new, migrated.bytes);
        assert_eq!(new[0], crate::crypto::VAULT_V4_VERSION);
        let (by_layout, _) = open_v4(&new, SlotKind::Rotunda, TEST_ROTUNDA).unwrap();
        assert_eq!(by_layout.wallets[0].child_name, "Child A");
        let code = RecoveryCode::parse(TEST_RECOVERY).unwrap().canonical();
        assert!(open_v4(&new, SlotKind::RecoveryCode, &code).is_ok());
        assert_eq!(temp_files(dir.path()), 0);

        // MG-07: the old data key does not open the new contents.
        assert!(!old_session.opens_v4_payload(&new));
        let (_, new_session) = open_v4(&new, SlotKind::Rotunda, TEST_ROTUNDA).unwrap();
        assert!(new_session.reopen(&new).is_ok());
    }

    /// What an injected fault does at its step.
    #[derive(Clone, Copy, Debug)]
    enum Fault {
        Fail,
        /// The file at the step's path holds something else from then on.
        Corrupt,
    }

    /// Arms one fault, for the pre-upgrade copy or for the vault itself.
    fn inject(fault: Fault, at: WriteStep, on_copy: bool) -> std::rc::Rc<std::cell::Cell<bool>> {
        let fired = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = fired.clone();
        STEP_HOOK.set(Some(Box::new(move |step, path| {
            let is_copy = path.to_string_lossy().contains("pre-v4");
            if seen.get() || step != at || is_copy != on_copy {
                return Ok(());
            }
            seen.set(true);
            match fault {
                Fault::Fail => Err("injected failure".to_owned()),
                Fault::Corrupt => fs::write(path, b"damaged").map_err(|err| err.to_string()),
            }
        })));
        fired
    }

    #[test]
    fn mg_03_a_failure_at_any_step_leaves_the_vault_byte_identical() {
        use WriteStep::{DirSync, ReadBack, Rename, TempSync, TempWrite};
        let session = new_v4_session();
        let mut cases = Vec::new();
        for on_copy in [true, false] {
            for step in [TempWrite, TempSync, Rename, DirSync, ReadBack] {
                cases.push((Fault::Fail, step, on_copy));
            }
            cases.push((Fault::Corrupt, ReadBack, on_copy));
        }
        let (dir, path, old) = story_vault_dir();
        let (data, _) = decrypt_app_data(&old, "old-story").unwrap();
        for (index, (fault, step, on_copy)) in cases.into_iter().enumerate() {
            let target = if on_copy { "copy" } else { "vault" };
            let fired = inject(fault, step, on_copy);
            let outcome = migrate_to_v4(&path, &old, &data, &session, &format!("fault-{index}"));
            STEP_HOOK.set(None);

            let error = outcome.err().expect("the fault is reported");
            println!("MG-03 {fault:?} at {step:?} of the {target}: {error:?}");
            assert!(fired.get(), "{fault:?} {step:?} {target} was not reached");
            assert!(matches!(error, VaultWriteError::Failed(_)));
            assert_eq!(fs::read(&path).unwrap(), old, "{fault:?} {step:?} {target}");
            assert_eq!(temp_files(dir.path()), 0);
        }
        // The same vault still migrates once nothing fails.
        assert!(migrate_to_v4(&path, &old, &data, &session, "clean").is_ok());
    }

    #[test]
    fn a_vault_that_cannot_be_put_back_is_reported_with_the_name_of_the_copy() {
        let (_dir, path, old) = story_vault_dir();
        let (data, _) = decrypt_app_data(&old, "old-story").unwrap();
        STEP_HOOK.set(Some(Box::new(|step, path| {
            if step == WriteStep::ReadBack && path.ends_with(DATA_FILE_NAME) {
                return Err("injected failure".to_owned());
            }
            Ok(())
        })));
        let outcome = migrate_to_v4(&path, &old, &data, &new_v4_session(), STAMP);
        STEP_HOOK.set(None);
        let Err(VaultWriteError::NotRestored(message)) = outcome else {
            panic!("expected NotRestored");
        };
        assert!(message.contains("vault.pre-v4-20261222-101500.cofferly"));
    }

    #[test]
    fn cc_07_every_vault_write_refuses_a_file_it_did_not_read() {
        let (dir, path, old) = story_vault_dir();
        let (data, session) = decrypt_app_data(&old, "old-story").unwrap();
        let newer = story_fixture("old-story", "From a sync tool");
        fs::write(&path, &newer).unwrap();

        let mut story = Some(VaultSession::Story(session));
        let expected = Some(old.as_slice());
        let v4 = new_v4_session();
        let outcomes = [
            save_vault(&path, expected, &data, "", &mut story).err(),
            write_v4_if_unchanged(&path, expected, &data, &v4).err(),
            migrate_to_v4(&path, &old, &data, &v4, STAMP).err(),
            restore_vault(&path, expected, &old, STAMP).err(),
        ];
        for outcome in outcomes {
            assert_eq!(outcome, Some(VaultWriteError::Changed));
        }
        assert_eq!(fs::read(&path).unwrap(), newer);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no copies");
    }

    #[test]
    fn cc_07_a_change_while_the_copy_is_made_is_noticed_too() {
        let (_dir, path, old) = story_vault_dir();
        let (data, _) = decrypt_app_data(&old, "old-story").unwrap();
        let vault = path.clone();
        STEP_HOOK.set(Some(Box::new(move |step, path| {
            if step == WriteStep::ReadBack && path != vault {
                fs::write(&vault, b"newer").unwrap();
            }
            Ok(())
        })));
        let outcome = migrate_to_v4(&path, &old, &data, &new_v4_session(), STAMP);
        STEP_HOOK.set(None);
        assert_eq!(outcome.err(), Some(VaultWriteError::Changed));
        assert_eq!(fs::read(&path).unwrap(), b"newer");
    }

    #[test]
    fn cc_06_the_lock_has_one_holder_and_ends_with_it() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(APP_NAME).join(DATA_FILE_NAME);
        let first = lock_vault(&path).unwrap();
        assert!(matches!(first, VaultLock::Held(Some(_))));
        assert!(matches!(
            lock_vault(&path).unwrap(),
            VaultLock::HeldElsewhere
        ));
        drop(first);
        assert!(matches!(lock_vault(&path).unwrap(), VaultLock::Held(_)));
        assert!(!path.exists());
    }

    #[test]
    fn a_lock_file_that_cannot_be_opened_is_an_error() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("vault.cofferly.lock")).unwrap();
        assert!(lock_vault(&dir.path().join(DATA_FILE_NAME)).is_err());
    }

    #[test]
    fn the_sweep_removes_only_temp_files() {
        let (dir, path, old) = story_vault_dir();
        fs::write(dir.path().join(".tmpAb12Cd"), b"partial").unwrap();
        fs::write(dir.path().join("notes.tmp"), b"keep").unwrap();
        fs::create_dir(dir.path().join(".tmpdir")).unwrap();
        sweep_orphaned_temp_files(&path);
        assert!(!dir.path().join(".tmpAb12Cd").exists());
        assert!(dir.path().join("notes.tmp").exists());
        assert!(dir.path().join(".tmpdir").is_dir());
        assert_eq!(fs::read(&path).unwrap(), old);
    }

    const KILL_DIR: &str = "COFFERLY_TEST_KILL_DIR";
    const KILL_AT: &str = "COFFERLY_TEST_KILL_AT";
    /// (name, on the copy, step). The process stops just before the step.
    const KILL_POINTS: [(&str, bool, WriteStep); 6] = [
        ("copy-write", true, WriteStep::TempWrite),
        ("copy-rename", true, WriteStep::Rename),
        ("vault-write", false, WriteStep::TempWrite),
        ("vault-rename", false, WriteStep::Rename),
        ("vault-dir-sync", false, WriteStep::DirSync),
        ("vault-read-back", false, WriteStep::ReadBack),
    ];

    /// The process that `mg_06_...` kills. Does nothing in a normal test run.
    #[test]
    fn mg_06_child_migrates_and_waits_to_be_killed() {
        let (Some(dir), Ok(kill_at)) = (std::env::var_os(KILL_DIR), std::env::var(KILL_AT)) else {
            return;
        };
        let dir = PathBuf::from(dir);
        let path = dir.join(DATA_FILE_NAME);
        let (_, on_copy, at) = KILL_POINTS
            .into_iter()
            .find(|(name, ..)| *name == kill_at)
            .unwrap();
        let reached = dir.join("reached");
        STEP_HOOK.set(Some(Box::new(move |step, path| {
            let is_copy = path.to_string_lossy().contains("pre-v4");
            if step == at && is_copy == on_copy {
                fs::write(&reached, b"").unwrap();
                // Killed here. The limit only matters if the parent is gone.
                std::thread::sleep(Duration::from_secs(120));
                std::process::abort();
            }
            Ok(())
        })));
        let old = fs::read(&path).unwrap();
        let (data, _) = decrypt_app_data(&old, "old-story").unwrap();
        let _ = migrate_to_v4(&path, &old, &data, &new_v4_session(), STAMP);
        unreachable!("the kill point was not reached");
    }

    #[test]
    fn mg_06_killing_the_process_leaves_a_complete_old_or_new_vault() {
        struct KillOnDrop(std::process::Child);
        impl Drop for KillOnDrop {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let children = KILL_POINTS.map(|(name, on_copy, step)| {
            let (dir, path, old) = story_vault_dir();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "io::tests::mg_06_child_migrates_and_waits_to_be_killed",
                ])
                .env(KILL_DIR, dir.path())
                .env(KILL_AT, name)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            (name, on_copy, step, dir, path, old, KillOnDrop(child))
        });
        for (name, on_copy, step, dir, path, old, mut child) in children {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !dir.path().join("reached").exists() {
                assert!(Instant::now() < deadline, "{name} was not reached");
                assert!(child.0.try_wait().unwrap().is_none(), "{name} ended early");
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(child);

            let after = fs::read(&path).unwrap();
            let orphans = temp_files(dir.path());
            let replaced = !on_copy && matches!(step, WriteStep::DirSync | WriteStep::ReadBack);
            println!("MG-06 killed at {name}: new vault={replaced}, temp files={orphans}");
            if replaced {
                assert!(open_v4(&after, SlotKind::Rotunda, TEST_ROTUNDA).is_ok());
                assert_eq!(fs::read(&pre_v4_copies(&path)[0]).unwrap(), old);
                assert_eq!(orphans, 0);
            } else {
                assert_eq!(after, old);
                assert_eq!(orphans, 1);
            }

            // The next start gets the dead process's lock and sweeps.
            assert!(matches!(lock_vault(&path).unwrap(), VaultLock::Held(_)));
            sweep_orphaned_temp_files(&path);
            assert_eq!(temp_files(dir.path()), 0, "{name}");
            assert_eq!(fs::read(&path).unwrap(), after);
        }
    }
}

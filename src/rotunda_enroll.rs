//! Setting up a Rotunda layout and a Recovery Code: first-run enrollment, moving an older
//! vault to the Rotunda, a new layout after a Recovery Code unlock, and a replacement
//! Recovery Code. `views.rs` draws the steps.
//!
//! Nothing is written to the vault until every step has been confirmed. The layout is only
//! ever shown on screen; the printed card carries the Recovery Code and nothing else.

use chrono::Local;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zeroize::Zeroizing;

use crate::crypto::{VaultSession, LEGACY_PIN_VERSION};
use crate::data::AppData;
use crate::envelope_v4::V4Session;
use crate::io::{self, VaultWriteError};
use crate::kdf::{self, Calibration, KdfError, KdfParams};
use crate::recovery_code::RecoveryCode;
use crate::rotunda::{self, Layout, K_DEFAULT, MAX_ENROLLMENT_CANDIDATES};
use crate::rotunda_unlock::{FocusTarget, RotundaUnlock};
use crate::{BackgroundCryptoResult, CofferlyApp, LockMode, AUTO_LOCK_AFTER};

const NO_LAYOUTS_LEFT: &str =
    "You have seen every layout on offer. Close and reopen Cofferly to start again.";

/// Counts the layouts shown since the last completed enrollment. The app owns it, so leaving
/// an enrollment does not start the count again.
#[derive(Debug, Default)]
pub(crate) struct LayoutBudget {
    shown: u128,
}

impl LayoutBudget {
    pub(crate) fn left(&self) -> u128 {
        MAX_ENROLLMENT_CANDIDATES.saturating_sub(self.shown)
    }

    pub(crate) fn is_used(&self) -> bool {
        self.shown > 0
    }

    fn next(&mut self, k: u8) -> Result<Layout, String> {
        if self.left() == 0 {
            return Err(NO_LAYOUTS_LEFT.to_owned());
        }
        let layout = rotunda::generate(k)?;
        self.shown += 1;
        Ok(layout)
    }
}

/// What is being set up, with everything it needs held in memory until the write.
enum Purpose {
    /// First run: a new vault.
    Create {
        layout: Layout,
        code: RecoveryCode,
        kdf: KdfParams,
    },
    /// Moving the open version 2 or 3 vault to the Rotunda. That vault stays in the app, and
    /// on disk, until the new one has been written.
    Migrate {
        layout: Layout,
        code: RecoveryCode,
        kdf: KdfParams,
    },
    /// Opened with the Recovery Code: the vault stays locked until a new layout is saved.
    Rewrap {
        layout: Layout,
        data: AppData,
        session: Box<V4Session>,
    },
    /// Asked for in Settings. The open vault stays in the app.
    Reissue { code: RecoveryCode },
}

/// An enrollment in progress. Dropping it wipes the layout, the code and any held key.
pub(crate) struct Enrollment {
    purpose: Purpose,
    /// The parent has printed the code or says it is written down.
    pub(crate) acknowledged: bool,
    /// Recovery cards printed so far.
    cards: Vec<PathBuf>,
    /// The unlock screen this enrollment replaced; `None` unless the vault is version 4.
    previous_screen: Option<RotundaUnlock>,
}

impl Enrollment {
    pub(crate) fn layout(&self) -> Option<&Layout> {
        match &self.purpose {
            Purpose::Create { layout, .. }
            | Purpose::Migrate { layout, .. }
            | Purpose::Rewrap { layout, .. } => Some(layout),
            Purpose::Reissue { .. } => None,
        }
    }

    fn layout_mut(&mut self) -> Option<&mut Layout> {
        match &mut self.purpose {
            Purpose::Create { layout, .. }
            | Purpose::Migrate { layout, .. }
            | Purpose::Rewrap { layout, .. } => Some(layout),
            Purpose::Reissue { .. } => None,
        }
    }

    pub(crate) fn code(&self) -> Option<&RecoveryCode> {
        match &self.purpose {
            Purpose::Create { code, .. }
            | Purpose::Migrate { code, .. }
            | Purpose::Reissue { code } => Some(code),
            Purpose::Rewrap { .. } => None,
        }
    }

    /// Whether the vault was opened with the Recovery Code and needs a new layout.
    pub(crate) fn is_rewrap(&self) -> bool {
        matches!(self.purpose, Purpose::Rewrap { .. })
    }

    fn holds_open_vault(&self) -> bool {
        !matches!(self.purpose, Purpose::Create { .. })
    }
}

/// The key work and vault write that finish an enrollment. Runs off the UI thread.
pub(crate) enum EnrollmentWrite {
    Create {
        layout: Zeroizing<String>,
        code: RecoveryCode,
        kdf: KdfParams,
    },
    Migrate {
        layout: Zeroizing<String>,
        code: RecoveryCode,
        kdf: KdfParams,
        /// Local time, for the name of the copy that is kept.
        stamp: String,
    },
    Rewrap {
        layout: Zeroizing<String>,
        session: Box<V4Session>,
    },
    Reissue {
        code: RecoveryCode,
        session: Box<V4Session>,
    },
}

impl EnrollmentWrite {
    /// Writes the vault only if the file still holds `expected`.
    pub(crate) fn run(
        self,
        path: &Path,
        expected: Option<&[u8]>,
        data: &AppData,
    ) -> Result<WrittenVault, VaultWriteError> {
        // The slow key work comes first, so little time passes between looking at the file
        // and replacing it.
        let mut stamp = None;
        let session = match self {
            Self::Create { layout, code, kdf } => V4Session::create(&layout, &code, kdf),
            Self::Migrate {
                layout,
                code,
                kdf,
                stamp: local_time,
            } => {
                stamp = Some(local_time);
                V4Session::create(&layout, &code, kdf)
            }
            Self::Rewrap { layout, session } => session.rewrap_rotunda(&layout),
            Self::Reissue { code, session } => session.rewrap_recovery(&code),
        }
        .map_err(|err| err.to_string())?;

        let (bytes, kept) = match stamp {
            Some(stamp) => {
                let old = expected.ok_or_else(|| "there is no vault to upgrade".to_owned())?;
                let migrated = io::migrate_to_v4(path, old, data, &session, &stamp)?;
                (migrated.bytes, Some(migrated.kept))
            }
            None => {
                let bytes = io::write_v4_if_unchanged(path, expected, data, &session)?;
                (bytes, None)
            }
        };
        Ok(WrittenVault {
            session: Box::new(session),
            bytes,
            kept,
        })
    }
}

pub(crate) struct WrittenVault {
    pub(crate) session: Box<V4Session>,
    pub(crate) bytes: Vec<u8>,
    /// The copy of the older vault, after a migration.
    pub(crate) kept: Option<PathBuf>,
}

/// The printed card. It names no part of the layout, which has no way in: the only input is
/// the code.
fn recovery_code_card_html(code: &RecoveryCode) -> Zeroizing<String> {
    let text = code.display_text();
    Zeroizing::new(format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Cofferly recovery card</title><h1>Cofferly recovery card</h1><p>This Recovery Code opens your encrypted ledger if you forget your layout. Store this card away from the computer and children.</p><p style=\"font:bold 1.4em monospace\">{}</p>",
        text.as_str()
    ))
}

impl CofferlyApp {
    /// Whether parent mode is open on a vault that can move to the Rotunda.
    pub(crate) fn can_upgrade(&self) -> bool {
        self.save_enabled
            && self.parent_unlocked
            && matches!(self.session, Some(VaultSession::Story(_)))
    }

    /// "Upgrade now" and Settings → "Upgrade…". Only opens the first screen: the vault file
    /// does not change before both new keys have been confirmed.
    pub(crate) fn begin_upgrade(&mut self) {
        if !self.can_change("Unlock parent mode before upgrading.") {
            return;
        }
        if !self.can_upgrade() {
            self.set_status_err("This vault cannot be upgraded.");
            return;
        }
        self.parent_unlocked = false;
        self.show_settings = false;
        self.lock_mode = LockMode::UpgradeIntro;
        self.set_status_info("Nothing changes until you confirm your new layout and code.");
    }

    /// First run or an upgrade: measures this computer once, then shows the first layout.
    pub(crate) fn start_rotunda_setup(&mut self) {
        if self.unlocking
            || !self.save_enabled
            || !matches!(
                self.lock_mode,
                LockMode::RotundaSetup | LockMode::UpgradeIntro
            )
        {
            return;
        }
        if self.layout_budget.left() == 0 {
            self.set_status_err(NO_LAYOUTS_LEFT);
            return;
        }
        if let Some(calibration) = self.calibration {
            self.begin_creation(calibration);
            return;
        }
        self.unlocking = true;
        self.set_status_info("Checking the speed of this PC…");
        let (tx, rx) = std::sync::mpsc::channel();
        self.unlock_rx = Some(rx);
        std::thread::spawn(move || {
            let outcome = kdf::calibrate_this_computer();
            let _ = tx.send(BackgroundCryptoResult::Calibrated(outcome));
        });
    }

    pub(crate) fn apply_calibration(&mut self, outcome: Result<Calibration, KdfError>) {
        match outcome {
            Ok(calibration) => {
                self.calibration = Some(calibration);
                self.begin_creation(calibration);
            }
            Err(err) => self.set_status_err(format!("Could not set up a vault: {err}.")),
        }
    }

    fn begin_creation(&mut self, calibration: Calibration) {
        let kdf = calibration.params;
        let migrating = self.lock_mode == LockMode::UpgradeIntro;
        let started = RecoveryCode::generate().and_then(|code| {
            self.open_enrollment(K_DEFAULT, LockMode::RotundaReveal, |layout| {
                if migrating {
                    Purpose::Migrate { layout, code, kdf }
                } else {
                    Purpose::Create { layout, code, kdf }
                }
            })
        });
        match started {
            Ok(()) if calibration.is_slow() => {
                self.set_status_info("Unlocking takes a few seconds on this PC.");
            }
            Ok(()) => self.set_status_info("Cofferly created a Rotunda layout for you."),
            Err(err) => self.set_status_err(err),
        }
    }

    /// The Recovery Code opened the vault. Parent mode stays locked until a new layout has
    /// been confirmed and saved; if that cannot start, the open vault is dropped here.
    pub(crate) fn begin_layout_replacement(&mut self, data: AppData, session: V4Session) {
        self.reset_pin_failures();
        self.touch_interaction();
        let k = self
            .rotunda
            .as_ref()
            .map_or(K_DEFAULT, |screen| screen.k().max(K_DEFAULT));
        let started = self.open_enrollment(k, LockMode::RotundaReveal, |layout| Purpose::Rewrap {
            layout,
            data,
            session: Box::new(session),
        });
        match started {
            Ok(()) => self.set_status_info(
                "Recovery Code accepted. Learn your new Rotunda layout to finish unlocking.",
            ),
            Err(err) => self.set_status_err(err),
        }
    }

    fn open_enrollment(
        &mut self,
        k: u8,
        first_step: LockMode,
        purpose: impl FnOnce(Layout) -> Purpose,
    ) -> Result<(), String> {
        let screen = RotundaUnlock::new(k)?;
        let layout = self.layout_budget.next(k)?;
        self.enter_enrollment(screen, first_step, purpose(layout));
        Ok(())
    }

    fn enter_enrollment(&mut self, screen: RotundaUnlock, first_step: LockMode, purpose: Purpose) {
        self.enrollment = Some(Enrollment {
            purpose,
            acknowledged: false,
            cards: Vec::new(),
            previous_screen: self.rotunda.replace(screen),
        });
        self.lock_mode = first_step;
    }

    /// Settings → "Issue a new Recovery Code". The current code keeps working until the new
    /// one has been confirmed and saved.
    pub(crate) fn begin_recovery_reissue(&mut self) {
        if !self.can_change("Unlock parent mode before issuing a new Recovery Code.") {
            return;
        }
        let Some(k) = self
            .rotunda
            .as_ref()
            .filter(|_| self.session.as_ref().is_some_and(VaultSession::is_v4))
            .map(RotundaUnlock::k)
        else {
            self.set_status_err("This vault does not use a Recovery Code.");
            return;
        };
        let started = RecoveryCode::generate().and_then(|code| Ok((code, RotundaUnlock::new(k)?)));
        match started {
            Ok((code, screen)) => {
                self.enter_enrollment(screen, LockMode::RecoveryShow, Purpose::Reissue { code });
                self.parent_unlocked = false;
                self.show_settings = false;
                self.set_status_info("Cofferly created a new Recovery Code.");
            }
            Err(err) => self.set_status_err(err),
        }
    }

    /// Replaces the layout on screen with another one, while any are left.
    pub(crate) fn show_another_layout(&mut self) -> Result<(), String> {
        if self.lock_mode != LockMode::RotundaReveal {
            return Err("No layout is on screen.".to_owned());
        }
        let Some(layout) = self.enrollment.as_mut().and_then(Enrollment::layout_mut) else {
            return Err("No layout is on screen.".to_owned());
        };
        let k = u8::try_from(layout.placements().len()).map_err(|err| err.to_string())?;
        *layout = self.layout_budget.next(k)?;
        self.set_status_info("Here is a different layout.");
        Ok(())
    }

    /// Moves to another step with nothing entered and nothing shown.
    fn enter_enrollment_step(&mut self, step: LockMode) {
        if let Some(screen) = self.rotunda.as_mut() {
            screen.reset();
            if step == LockMode::RecoveryConfirm {
                screen.focus_next = Some(FocusTarget::RecoveryCode);
            }
        }
        self.lock_mode = step;
    }

    pub(crate) fn continue_from_layout(&mut self) {
        if self.lock_mode == LockMode::RotundaReveal {
            self.enter_enrollment_step(LockMode::RotundaConfirm);
            self.set_status_info("Place the same objects from memory, in any order.");
        }
    }

    pub(crate) fn back_to_layout(&mut self) {
        if !self.unlocking && self.lock_mode == LockMode::RotundaConfirm {
            self.enter_enrollment_step(LockMode::RotundaReveal);
            self.set_status_info("Here is your layout again.");
        }
    }

    /// Compares a sealed entry with the layout that was shown. Both are canonical, so the
    /// order of placing does not matter. A mismatch is not a failed unlock.
    pub(crate) fn confirm_layout(&mut self, sealed: &str) {
        let Some(enrollment) = &self.enrollment else {
            return;
        };
        let Some(expected) = enrollment.layout().map(Layout::canonical) else {
            return;
        };
        let has_code = enrollment.code().is_some();
        match expected {
            Ok(expected) if *expected == sealed => {
                if has_code {
                    self.enter_enrollment_step(LockMode::RecoveryShow);
                    self.set_status_info("Layout confirmed. Now keep a Recovery Code.");
                } else {
                    self.start_enrollment_write();
                }
            }
            Ok(_) => {
                self.leave_entry_empty();
                self.set_status_err("That didn't match. Try again, or go back to look at it.");
            }
            Err(err) => self.set_status_err(err),
        }
    }

    pub(crate) fn print_recovery_code_card(&mut self) {
        let Some(html) = self
            .enrollment
            .as_ref()
            .and_then(Enrollment::code)
            .map(recovery_code_card_html)
        else {
            self.set_status_err("No Recovery Code is available to print.");
            return;
        };
        if let Some(card) = self.open_recovery_card(&html) {
            if let Some(enrollment) = self.enrollment.as_mut() {
                enrollment.cards.push(card);
                enrollment.acknowledged = true;
            }
        }
    }

    pub(crate) fn continue_from_recovery_code(&mut self) {
        if self.lock_mode != LockMode::RecoveryShow {
            return;
        }
        if !self.enrollment.as_ref().is_some_and(|e| e.acknowledged) {
            self.set_status_err("Print the Recovery Code or write it down first.");
            return;
        }
        self.enter_enrollment_step(LockMode::RecoveryConfirm);
        self.set_status_info("Type the Recovery Code from your card.");
    }

    pub(crate) fn back_to_recovery_code(&mut self) {
        if !self.unlocking && self.lock_mode == LockMode::RecoveryConfirm {
            self.enter_enrollment_step(LockMode::RecoveryShow);
            self.set_status_info("Here is your Recovery Code again.");
        }
    }

    /// Compares a well-formed typed code with the one that was shown.
    pub(crate) fn confirm_recovery_code(&mut self, typed: &RecoveryCode) {
        let expected = self.enrollment.as_ref().and_then(Enrollment::code);
        if expected == Some(typed) {
            self.start_enrollment_write();
        } else {
            self.enter_enrollment_step(LockMode::RecoveryConfirm);
            self.set_status_err("That didn't match the Recovery Code you were shown. Try again.");
        }
    }

    /// The write for the current enrollment and the ledger that goes into it.
    fn enrollment_write(&self) -> Result<(EnrollmentWrite, AppData), String> {
        let enrollment = self.enrollment.as_ref().ok_or("nothing to save")?;
        Ok(match &enrollment.purpose {
            Purpose::Create { layout, code, kdf } => (
                EnrollmentWrite::Create {
                    layout: layout.canonical()?,
                    code: code.clone(),
                    kdf: *kdf,
                },
                self.data.clone(),
            ),
            Purpose::Migrate { layout, code, kdf } => (
                EnrollmentWrite::Migrate {
                    layout: layout.canonical()?,
                    code: code.clone(),
                    kdf: *kdf,
                    stamp: Local::now().format("%Y%m%d-%H%M%S").to_string(),
                },
                self.data.clone(),
            ),
            Purpose::Rewrap {
                layout,
                data,
                session,
            } => (
                EnrollmentWrite::Rewrap {
                    layout: layout.canonical()?,
                    session: session.clone(),
                },
                data.clone(),
            ),
            Purpose::Reissue { code } => {
                let Some(VaultSession::V4(session)) = &self.session else {
                    return Err("the vault is locked".to_owned());
                };
                (
                    EnrollmentWrite::Reissue {
                        code: code.clone(),
                        session: session.clone(),
                    },
                    self.data.clone(),
                )
            }
        })
    }

    fn start_enrollment_write(&mut self) {
        if self.unlocking {
            return;
        }
        let (write, data) = match self.enrollment_write() {
            Ok(write) => write,
            Err(err) => {
                self.set_status_err(format!("Could not save: {err}."));
                return;
            }
        };
        let path = self.data_path.clone();
        let expected = self.raw_bytes.clone();
        self.unlocking = true;
        self.set_status_info("Saving…");
        let (tx, rx) = std::sync::mpsc::channel();
        self.unlock_rx = Some(rx);
        std::thread::spawn(move || {
            let outcome = write.run(&path, expected.as_deref(), &data);
            let _ = tx.send(BackgroundCryptoResult::EnrollmentWrite(outcome));
        });
    }

    pub(crate) fn apply_enrollment_write(
        &mut self,
        outcome: Result<WrittenVault, VaultWriteError>,
    ) {
        let written = match outcome {
            Ok(written) => written,
            Err(VaultWriteError::Changed) => {
                self.lock_parent();
                self.set_status_err(
                    "The vault file changed on disk, so nothing was saved. Close and reopen Cofferly, then try again.",
                );
                return;
            }
            Err(VaultWriteError::NotRestored(err)) => {
                self.lock_parent();
                self.set_status_err(format!(
                    "Could not save: {err}. Close Cofferly before doing anything else with the vault file."
                ));
                return;
            }
            Err(VaultWriteError::Failed(err)) => {
                // Everything confirmed so far is kept, so the last step can be repeated.
                self.enter_enrollment_step(self.lock_mode);
                self.set_status_err(format!(
                    "Could not save: {err}. The vault file was not changed. Confirm again to retry."
                ));
                return;
            }
        };
        let Some(enrollment) = self.enrollment.take() else {
            return;
        };
        let idle_for = self.last_interaction.elapsed();
        self.raw_bytes = Some(written.bytes);
        self.enter_enrollment_step(LockMode::RotundaUnlock);
        match enrollment.purpose {
            Purpose::Create { .. } => {
                self.layout_budget = LayoutBudget::default();
                let allowance = self.apply_unlock(self.data.clone(), *written.session);
                self.set_status_with_allowance(
                    "Cofferly is set up. Parent mode unlocked.",
                    allowance.as_ref(),
                );
            }
            Purpose::Migrate { .. } => {
                self.layout_budget = LayoutBudget::default();
                self.data.parent_pin.clear();
                self.last_backup_predates_credential = self.last_backup.is_some();
                self.last_backup_predates_story = false;
                self.removable_pre_v4_copies.clear();
                let allowance = self.apply_unlock(self.data.clone(), *written.session);
                let kept = written
                    .kept
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|name| {
                        format!(
                            " The vault from before is kept as {}.",
                            name.to_string_lossy()
                        )
                    })
                    .unwrap_or_default();
                self.set_status_with_allowance(
                    &format!(
                        "Upgraded to the Coffer Rotunda.{kept} Make a fresh backup in Settings → Backup."
                    ),
                    allowance.as_ref(),
                );
            }
            Purpose::Rewrap { data, .. } => {
                self.layout_budget = LayoutBudget::default();
                self.last_backup_predates_story = self.last_backup.is_some();
                let allowance = self.apply_unlock(data, *written.session);
                self.set_status_with_allowance(
                    "New Rotunda layout saved. Your Recovery Code still works; you can issue a new one in Settings. Make a fresh backup in Settings → Backup.",
                    allowance.as_ref(),
                );
            }
            Purpose::Reissue { .. } => {
                self.session = Some(VaultSession::V4(written.session));
                self.last_backup_predates_story = self.last_backup.is_some();
                self.parent_unlocked = true;
                self.touch_interaction();
                self.set_status_ok(
                    "New Recovery Code saved. The old code no longer opens this vault. Make a fresh backup in Settings → Backup.",
                );
            }
        }
        self.lock_if_save_outlasted_auto_lock(idle_for);
    }

    /// Auto-lock waits for a save. If its time came meanwhile, it applies now, although
    /// opening the saved vault counted as activity.
    fn lock_if_save_outlasted_auto_lock(&mut self, idle_for: Duration) {
        if idle_for >= AUTO_LOCK_AFTER {
            self.lock_parent();
            self.set_status_info("Your new key was saved. Locked automatically after inactivity.");
        }
    }

    /// Whether leaving the upgrade goes back to the PIN screen: a version 2 vault is only
    /// opened to be moved.
    pub(crate) fn upgrading_from_pin(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(VaultSession::is_legacy_pin)
    }

    /// Leaves the enrollment with the vault as it was. After a Recovery Code unlock or a PIN
    /// that means locked; from Settings or an upgrade it means back to parent mode.
    pub(crate) fn cancel_enrollment(&mut self) {
        if self.unlocking {
            return;
        }
        let upgrade = self.lock_mode == LockMode::UpgradeIntro
            || self
                .enrollment
                .as_ref()
                .is_some_and(|e| matches!(e.purpose, Purpose::Migrate { .. }));
        let reissue = self
            .enrollment
            .as_ref()
            .is_some_and(|e| matches!(e.purpose, Purpose::Reissue { .. }));
        self.end_enrollment();
        if upgrade && self.upgrading_from_pin() {
            self.session = None;
            self.clear_pin_digits();
            self.lock_mode = LockMode::LegacyPin;
            self.set_status_info("Migration cancelled. Enter the legacy PIN to unlock.");
        } else if upgrade || reissue {
            if upgrade {
                self.lock_mode = LockMode::Story;
            }
            self.parent_unlocked = true;
            self.touch_interaction();
            self.set_status_info(if upgrade {
                "Upgrade cancelled. Your Coffer Story still opens this vault."
            } else {
                "Recovery Code unchanged."
            });
        } else {
            self.set_status_info("Cancelled. Nothing was saved.");
        }
    }

    /// Wipes the enrollment, deletes its cards and restores the screen it replaced.
    pub(crate) fn end_enrollment(&mut self) {
        let Some(enrollment) = self.enrollment.take() else {
            return;
        };
        for card in &enrollment.cards {
            // A card that cannot be deleted now stays tracked for the next lock or exit.
            if std::fs::remove_file(card).is_ok() {
                self.temp_artifact_paths.retain(|path| path != card);
            }
        }
        self.rotunda = enrollment.previous_screen;
        self.lock_mode = self.locked_screen();
    }

    /// The first screen for the vault as it is now.
    pub(crate) fn locked_screen(&self) -> LockMode {
        if self.rotunda.is_some() {
            return LockMode::RotundaUnlock;
        }
        match self.raw_bytes.as_deref().and_then(<[u8]>::first) {
            Some(&LEGACY_PIN_VERSION) => LockMode::LegacyPin,
            Some(_) => LockMode::Story,
            None => LockMode::RotundaSetup,
        }
    }

    /// An enrollment or upgrade that keeps the vault's key in memory while no work is running.
    pub(crate) fn idle_enrollment_holds_open_vault(&self) -> bool {
        !self.unlocking
            && (self.lock_mode == LockMode::UpgradeIntro
                || self
                    .enrollment
                    .as_ref()
                    .is_some_and(Enrollment::holds_open_vault))
    }

    /// Settings → "Remove the pre-upgrade copy", after its confirmation.
    pub(crate) fn remove_pre_v4_copies(&mut self) {
        self.prompts.dismiss_remove_pre_v4();
        if !self.can_change("Unlock parent mode before removing the pre-upgrade copy.") {
            return;
        }
        let mut failure = None;
        self.removable_pre_v4_copies
            .retain(|path| match std::fs::remove_file(path) {
                Ok(()) => false,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                Err(err) => {
                    failure = Some(format!("Could not remove {}: {err}", path.display()));
                    true
                }
            });
        match failure {
            Some(err) => self.set_status_err(err),
            None => self.set_status_ok("Removed the pre-upgrade copy."),
        }
    }

    /// Keeps the window open while an enrollment is being saved, then closes it.
    pub(crate) fn defer_close_while_saving(&mut self, ctx: &egui::Context) {
        // Once an enrollment exists, its write is the only background work.
        let saving = self.unlocking && self.enrollment.is_some();
        if saving && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_deferred = true;
        }
        if self.close_deferred {
            // A hidden window draws nothing, so the result is collected here as well.
            self.poll_unlock(ctx);
            if !self.unlocking {
                self.close_deferred = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope_v4::tests::TEST_RECOVERY;
    use crate::story;

    #[test]
    fn en_01_the_budget_allows_three_layouts_and_then_refuses() {
        let mut budget = LayoutBudget::default();
        for left in [2, 1, 0] {
            assert!(budget.next(K_DEFAULT).is_ok());
            assert_eq!(budget.left(), left);
        }
        assert_eq!(
            budget.next(K_DEFAULT).err().as_deref(),
            Some(NO_LAYOUTS_LEFT)
        );
        assert_eq!(budget.left(), 0);
    }

    #[test]
    fn a_layout_that_could_not_be_made_does_not_use_up_the_budget() {
        let mut budget = LayoutBudget::default();
        assert!(budget.next(0).is_err());
        assert_eq!(budget.left(), 3);
    }

    #[test]
    fn en_06_the_card_carries_the_code_and_no_word_of_any_layout() {
        let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
        let html = recovery_code_card_html(&code);
        assert!(html.contains(TEST_RECOVERY));

        let words: Vec<String> = html
            .split(|c: char| !c.is_ascii_alphanumeric())
            .map(str::to_ascii_lowercase)
            .collect();
        let alcoves = rotunda::ALCOVES.iter().flat_map(|name| name.split(' '));
        let objects = story::CATALOG.iter().flat_map(|&(id, label)| [id, label]);
        for word in alcoves.chain(rotunda::TIERS).chain(objects) {
            assert!(!words.contains(&word.to_ascii_lowercase()), "{word}");
        }
    }
}

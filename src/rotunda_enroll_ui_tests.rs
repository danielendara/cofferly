//! Journeys for setting up a layout and a Recovery Code, and for the vault writes behind
//! them. Test names start with the id of the behaviour they cover.
use super::*;
use crate::envelope_v4::tests::{recovery_slot_of, rotunda_slot_of, HEADER_LEN};
use crate::io::{VaultWriteError, WriteStep, STEP_HOOK};
use crate::kdf::{Calibration, KDF_FLOOR};
use crate::rotunda_enroll::EnrollmentWrite;
use egui::ViewportCommand;

type LayoutLabels = Vec<(String, &'static str)>;

const NEW_ROTUNDA: &str = "coffer-rotunda-v1:4:00=key;07=sun;12=hat;21=cat";
const RETRY_HINT: &str = "The vault file was not changed. Confirm again to retry.";

impl Journey {
    /// An empty data dir. The cost is preset to the lowest one,
    /// so that only the test about measuring it waits for that.
    fn first_run(name: &str) -> Self {
        let mut j = Self::first_run_unmeasured(name);
        j.h.state_mut().calibration = Some(Calibration {
            params: TEST_KDF,
            run_time: Duration::ZERO,
        });
        j
    }

    fn first_run_unmeasured(name: &str) -> Self {
        println!("journey {name}");
        let dir = TempDir::new().unwrap();
        let data_dir = ScopedDataDir::set(dir.path());
        let mut h = harness();
        h.set_size(egui::vec2(1080.0, 900.0));
        h.run_steps(3);
        assert_eq!(h.state().lock_mode, LockMode::RotundaSetup);
        assert!(has_label(&h, "Set up the Coffer Rotunda"));
        Self {
            h,
            dir,
            _data_dir: data_dir,
        }
    }

    fn mode(&self) -> LockMode {
        self.h.state().lock_mode
    }

    fn status(&self) -> &str {
        &self.h.state().status.text
    }

    fn vault(&self) -> Option<Vec<u8>> {
        io::load_raw(&vault_path(&self.dir)).unwrap()
    }

    fn canonical(&self) -> String {
        let enrollment = self.h.state().enrollment.as_ref().expect("enrollment");
        let layout = enrollment.layout().expect("a layout is being set up");
        layout.canonical().unwrap().to_string()
    }

    /// The layout on the reveal screen, as the labels used to enter it.
    fn shown_layout(&self) -> LayoutLabels {
        assert_eq!(self.mode(), LockMode::RotundaReveal);
        let enrollment = self.h.state().enrollment.as_ref().expect("enrollment");
        let layout = enrollment.layout().expect("a layout is being set up");
        layout
            .placements()
            .iter()
            .map(|(pedestal, object)| {
                assert!(has_label(&self.h, &pedestal.name()));
                assert!(has_label(&self.h, object.label()));
                (format!("{} pedestal", pedestal.name()), object.label())
            })
            .collect()
    }

    fn shown_code(&self) -> String {
        assert_eq!(self.mode(), LockMode::RecoveryShow);
        let enrollment = self.h.state().enrollment.as_ref().expect("enrollment");
        let text = enrollment
            .code()
            .expect("a code")
            .display_text()
            .to_string();
        assert!(has_label(&self.h, &text));
        text
    }

    fn enter(&mut self, layout: &LayoutLabels) {
        for (pedestal, object) in layout {
            self.place(pedestal, object);
        }
        self.click("Seal");
    }

    /// From the reveal screen: continues and enters the layout that was shown.
    fn confirm_shown_layout(&mut self) -> LayoutLabels {
        let layout = self.shown_layout();
        self.click("I know it — continue");
        self.enter(&layout);
        layout
    }

    fn acknowledge_code(&mut self) -> String {
        let code = self.shown_code();
        self.h.get_by_label("I printed it or wrote it down").click();
        self.h.run_steps(3);
        self.click("Continue");
        assert_eq!(self.mode(), LockMode::RecoveryConfirm);
        code
    }

    fn at_recovery_confirm(name: &str) -> (Self, String, String) {
        let mut j = Self::first_run(name);
        j.click("Show my layout");
        let canonical = j.canonical();
        j.confirm_shown_layout();
        let code = j.acknowledge_code();
        (j, canonical, code)
    }

    /// Opens the fixture vault with its Recovery Code.
    fn after_recovery_unlock(name: &str) -> Self {
        let mut j = Self::open(name, fixture_vault());
        j.click("Use Recovery Code");
        type_recovery_code(&mut j, TEST_RECOVERY);
        j.finish();
        j
    }

    fn close_requested(&mut self, on: bool) {
        self.set_viewport(|info| {
            info.events.clear();
            if on {
                info.events.push(egui::ViewportEvent::Close);
            }
        });
        self.h.step();
    }

    fn sent(&self, command: &ViewportCommand) -> bool {
        self.h.output().viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(command)
    }

    /// Takes over the running job, so a test decides when its result arrives.
    fn hold_job(&mut self) -> HeldJob {
        let app = self.h.state_mut();
        assert!(app.unlocking);
        let (tx, rx) = std::sync::mpsc::channel();
        let job = app.unlock_rx.replace(rx).expect("a running job");
        HeldJob { job, tx }
    }
}

struct HeldJob {
    job: std::sync::mpsc::Receiver<BackgroundCryptoResult>,
    tx: std::sync::mpsc::Sender<BackgroundCryptoResult>,
}

impl HeldJob {
    fn release(self) {
        let result = self.job.recv_timeout(Duration::from_secs(60)).unwrap();
        self.tx.send(result).unwrap();
    }
}

fn other_object(layout: &LayoutLabels) -> &'static str {
    let used: Vec<_> = layout.iter().map(|(_, object)| *object).collect();
    let mut labels = story::CATALOG.iter().map(|(_, label)| *label);
    labels.find(|label| !used.contains(label)).unwrap()
}

#[test]
fn en_01_two_rerolls_and_then_the_button_is_disabled() {
    let mut j = Journey::first_run("EN-01");
    j.click("Show my layout");
    let mut seen = HashSet::from([j.canonical()]);
    for left in ["1 left", "0 left"] {
        assert!(j.enabled("Show a different layout"));
        j.click("Show a different layout");
        assert!(has_label(&j.h, left));
        seen.insert(j.canonical());
    }
    assert_eq!(seen.len(), 3);
    assert!(!j.enabled("Show a different layout"));

    let third = j.canonical();
    assert!(j.h.state_mut().show_another_layout().is_err());
    assert_eq!(j.canonical(), third);
}

#[test]
fn en_02_cancel_and_back_do_not_reset_the_count() {
    let mut j = Journey::first_run("EN-02");
    j.click("Show my layout");
    let first = j.canonical();
    j.click("I know it — continue");
    j.click("Back");
    assert_eq!(j.canonical(), first, "Back shows the same layout");
    assert!(has_label(&j.h, "2 left"));

    // Starting again shows another layout, so it uses up one of the three.
    for left in ["1 left", "0 left"] {
        j.click("Cancel");
        assert!(j.h.state().enrollment.is_none());
        j.click("Show my layout");
        assert!(has_label(&j.h, left));
    }
    j.click("Cancel");
    assert!(has_label(&j.h, "0 left"));
    assert!(!j.enabled("Show my layout"));
    j.h.state_mut().start_rotunda_setup();
    assert!(j.h.state().enrollment.is_none());
    assert!(j.status().contains("seen every layout"));
}

#[test]
fn en_03_a_wrong_object_is_a_plain_mismatch_without_a_cooldown() {
    let mut j = Journey::first_run("EN-03");
    j.click("Show my layout");
    let right = j.shown_layout();
    j.click("I know it — continue");
    let mut wrong = right.clone();
    wrong[2].1 = other_object(&right);
    // More often than an unlock screen would allow.
    for _ in 0..4 {
        j.enter(&wrong);
        assert_eq!(
            j.status(),
            "That didn't match. Try again, or go back to look at it."
        );
        assert_eq!(j.mode(), LockMode::RotundaConfirm);
        assert_eq!(j.screen().placed(), 0);
        assert_eq!(j.h.state().failed_unlock_attempts, 0);
        assert!(j.h.state().unlock_cooldown_until.is_none());
    }
    assert!(j.vault().is_none());
    j.enter(&right);
    assert_eq!(j.mode(), LockMode::RecoveryShow);
}

#[test]
fn en_04_the_layout_is_accepted_in_any_placement_order() {
    let mut j = Journey::first_run("EN-04");
    j.click("Show my layout");
    let mut layout = j.shown_layout();
    j.click("I know it — continue");
    layout.reverse();
    layout.swap(0, 2);
    j.enter(&layout);
    assert_eq!(j.mode(), LockMode::RecoveryShow);
}

#[test]
fn pk_08_the_reveal_names_objects_and_the_confirm_step_is_cloaked() {
    let mut j = Journey::first_run("PK-08 (enrollment)");
    j.click("Show my layout");
    let layout = j.shown_layout();
    j.click("I know it — continue");
    let (pedestal, object) = &layout[0];
    j.place(pedestal, object);
    assert_eq!(j.value(pedestal), "filled");
    j.space(true);
    assert_eq!(j.value(pedestal), *object);
    j.space(false);
    assert_eq!(j.value(pedestal), "filled");
}

#[test]
fn en_05_the_recovery_gate_blocks_until_the_shown_code_is_typed_back() {
    let mut j = Journey::first_run("EN-05");
    j.click("Show my layout");
    let canonical = j.canonical();
    j.confirm_shown_layout();
    assert!(!j.enabled("Continue"));
    j.h.state_mut().continue_from_recovery_code();
    assert_eq!(j.mode(), LockMode::RecoveryShow);
    let code = j.acknowledge_code();

    type_recovery_code(&mut j, "00000-00000-00000-00000-00000-01");
    assert!(j.status().contains("has a typo"));
    j.click("Back");
    assert_eq!(j.shown_code(), code, "the same code is shown again");
    j.click("Continue");
    type_recovery_code(&mut j, OTHER_RECOVERY);
    assert!(j.status().contains("didn't match"));
    assert_eq!(j.mode(), LockMode::RecoveryConfirm);
    assert!(!j.h.state().unlocking && !j.h.state().parent_unlocked);
    assert_eq!(j.h.state().failed_unlock_attempts, 0);
    assert!(j.vault().is_none(), "nothing written before the gate");

    type_recovery_code(&mut j, &code);
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status());
    assert_eq!(j.h.state().layout_budget.left(), 3, "reset on success");
    let vault = j.vault().expect("vault written");
    assert_eq!(vault[0], crypto::VAULT_V4_VERSION);
    let (by_layout, _) = io::open_v4(&vault, SlotKind::Rotunda, &canonical).unwrap();
    assert_eq!(by_layout.wallets.len(), default_app_data().wallets.len());
    assert!(V4Session::open_with_recovery_code(&vault, &code).is_ok());

    // The new vault locks and saves like any other.
    record_snack_spend(&mut j.h);
    let saved = j.vault().unwrap();
    assert_eq!(saved[..HEADER_LEN], vault[..HEADER_LEN]);
    click(&mut j.h, "Lock");
    assert_eq!(j.mode(), LockMode::RotundaUnlock);
}

#[test]
fn a_first_run_measures_this_computer_and_stores_the_cost_in_both_slots() {
    let mut j = Journey::first_run_unmeasured("calibration");
    j.click("Show my layout");
    j.finish();
    let chosen = j.h.state().calibration.expect("measured").params;
    j.confirm_shown_layout();
    let code = j.acknowledge_code();
    type_recovery_code(&mut j, &code);
    j.finish();
    let vault = j.vault().expect("vault written");
    for slot in [rotunda_slot_of(&vault), recovery_slot_of(&vault)] {
        assert_eq!(slot[4..8], chosen.m_kib.to_le_bytes());
    }
    assert!(chosen.m_kib >= KDF_FLOOR.m_kib);
}

#[test]
fn en_05_a_replacement_code_changes_nothing_until_it_is_typed_back() {
    let mut j = Journey::open("EN-05, RC-06", fixture_vault());
    j.place_all(&LAYOUT);
    j.seal();
    for confirm in [false, true] {
        click(&mut j.h, "Settings");
        click(&mut j.h, "Issue a new Recovery Code");
        assert!(!j.h.state().parent_unlocked);
        let code = j.acknowledge_code();
        type_recovery_code(&mut j, TEST_RECOVERY);
        assert!(j.status().contains("didn't match"), "the old code");
        assert_eq!(j.vault().unwrap(), fixture_vault());
        if !confirm {
            j.click("Cancel");
            assert!(j.h.state().parent_unlocked);
            assert_eq!(j.vault().unwrap(), fixture_vault());
            continue;
        }
        type_recovery_code(&mut j, &code);
        j.finish();
        assert!(j.h.state().parent_unlocked, "{}", j.status());
        let vault = j.vault().unwrap();
        assert_eq!(rotunda_slot_of(&vault), rotunda_slot_of(fixture_vault()));
        assert!(V4Session::open_with_recovery_code(&vault, TEST_RECOVERY).is_err());
        assert!(V4Session::open_with_recovery_code(&vault, &code).is_ok());
    }
}

#[test]
fn en_06_the_card_file_holds_only_the_code_and_goes_away_on_lock_exit_and_cancel() {
    type Leave = fn(&mut Journey);
    let ways: [(&str, Leave); 3] = [
        ("cancel", |j| j.click("Cancel")),
        ("lock", |j| j.h.state_mut().lock_parent()),
        ("exit", |j| {
            eframe::App::on_exit(j.h.state_mut());
        }),
    ];
    let mut j = Journey::first_run("EN-06");
    for (name, leave) in ways {
        j.click("Show my layout");
        let canonical = j.canonical();
        let layout = j.confirm_shown_layout();
        let code = j.shown_code();
        j.click("Print recovery card");
        assert!(j.enabled("Continue"), "printing acknowledges the code");
        let [card] = j.h.state().temp_artifact_paths.as_slice() else {
            panic!("one tracked card");
        };
        let card = card.clone();
        let html = std::fs::read_to_string(&card).unwrap();
        assert!(html.contains(&code));
        assert!(!html.contains(&canonical));
        for (pedestal, _) in &layout {
            assert!(!html.contains(pedestal.trim_end_matches(" pedestal")));
        }
        leave(&mut j);
        assert!(!card.exists(), "{name}");
        assert!(j.h.state().temp_artifact_paths.is_empty(), "{name}");
        j.h.run_steps(2);
    }
}

#[test]
fn en_07_cancelling_at_the_last_step_leaves_no_key_and_no_file() {
    let (mut j, _, code) = Journey::at_recovery_confirm("EN-07");
    j.h.get_by_role(Role::PasswordInput).type_text(&code);
    j.h.run_steps(2);
    j.click("Cancel");
    let app = j.h.state();
    // Dropping these wipes them: every secret they hold is `Zeroizing`.
    assert!(app.enrollment.is_none());
    assert!(app.rotunda.is_none());
    assert!(app.session.is_none() && !app.parent_unlocked);
    assert_eq!(j.mode(), LockMode::RotundaSetup);
    assert!(j.vault().is_none());
}

#[test]
fn en_08_a_failed_first_write_leaves_no_vault_and_can_be_repeated() {
    let (mut j, canonical, code) = Journey::at_recovery_confirm("EN-08");
    let blocked = j.dir.path().join("not-a-directory");
    std::fs::write(&blocked, b"").unwrap();
    let real_path = std::mem::replace(&mut j.h.state_mut().data_path, blocked.join(DATA_FILE_NAME));
    type_recovery_code(&mut j, &code);
    j.finish();
    assert!(j.status().ends_with(RETRY_HINT), "{}", j.status());
    assert!(!j.h.state().parent_unlocked && j.h.state().session.is_none());
    assert_eq!(j.mode(), LockMode::RecoveryConfirm);
    assert!(j.vault().is_none());

    j.h.state_mut().data_path = real_path;
    type_recovery_code(&mut j, &code);
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status());
    assert!(io::open_v4(&j.vault().unwrap(), SlotKind::Rotunda, &canonical).is_ok());
}

/// The next vault write on this thread stops with its temp file complete.
fn fail_next_rename() {
    let mut armed = true;
    STEP_HOOK.set(Some(Box::new(move |step, _| {
        if step == WriteStep::Rename && std::mem::take(&mut armed) {
            return Err("injected rename failure".to_owned());
        }
        Ok(())
    })));
}

fn create_write() -> EnrollmentWrite {
    EnrollmentWrite::Create {
        layout: zeroize::Zeroizing::new(TEST_ROTUNDA.to_owned()),
        code: RecoveryCode::parse(TEST_RECOVERY).unwrap(),
        kdf: TEST_KDF,
    }
}

#[test]
fn en_08_a_failed_rename_leaves_an_empty_folder() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(DATA_FILE_NAME);
    fail_next_rename();
    let outcome = create_write().run(&path, None, &default_app_data());
    assert!(matches!(outcome, Err(VaultWriteError::Failed(_))));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn en_10_closing_during_the_save_waits_for_a_complete_file() {
    let (mut j, canonical, code) = Journey::at_recovery_confirm("EN-10");
    j.close_requested(true);
    assert!(
        !j.sent(&ViewportCommand::CancelClose),
        "nothing to wait for"
    );
    j.close_requested(false);

    type_recovery_code(&mut j, &code);
    let job = j.hold_job();
    j.close_requested(true);
    assert!(j.sent(&ViewportCommand::CancelClose));
    j.close_requested(false);
    assert!(!j.sent(&ViewportCommand::Close), "still saving");
    job.release();
    j.h.step();
    assert!(j.sent(&ViewportCommand::Close));
    let vault = j.vault().expect("vault written");
    assert!(io::open_v4(&vault, SlotKind::Rotunda, &canonical).is_ok());
}

#[test]
fn rc_01_a_recovery_unlock_stays_locked_until_a_new_layout_is_confirmed() {
    let mut j = Journey::after_recovery_unlock("RC-01");
    let locked = |j: &Journey| {
        assert!(!j.h.state().parent_unlocked);
        assert!(j.h.state().session.is_none());
        assert!(!has_label(&j.h, "Record money in or money out"));
        assert_eq!(j.vault().unwrap(), fixture_vault());
    };
    assert_eq!(j.mode(), LockMode::RotundaReveal);
    locked(&j);
    j.click("I know it — continue");
    locked(&j);
    j.click("Cancel");
    assert_eq!(j.mode(), LockMode::RotundaUnlock);
    assert!(j.h.state().enrollment.is_none(), "the held key is dropped");
    locked(&j);

    j.click("Use Recovery Code");
    type_recovery_code(&mut j, TEST_RECOVERY);
    j.finish();
    let canonical = j.canonical();
    j.confirm_shown_layout();
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status());
    assert!(has_label(&j.h, "Record money in or money out"));

    let vault = j.vault().unwrap();
    assert!(io::open_v4(&vault, SlotKind::Rotunda, &canonical).is_ok());
    assert!(io::open_v4(&vault, SlotKind::Rotunda, TEST_ROTUNDA).is_err());
}

#[test]
fn rc_02_the_recovery_slot_is_byte_identical_after_a_new_layout_is_saved() {
    let mut j = Journey::after_recovery_unlock("RC-02");
    j.confirm_shown_layout();
    j.finish();
    let vault = j.vault().unwrap();
    assert_eq!(recovery_slot_of(&vault), recovery_slot_of(fixture_vault()));
    assert_ne!(rotunda_slot_of(&vault), rotunda_slot_of(fixture_vault()));
    assert!(V4Session::open_with_recovery_code(&vault, TEST_RECOVERY).is_ok());
}

#[test]
fn an_idle_recovery_unlock_drops_the_open_vault() {
    let mut j = Journey::after_recovery_unlock("idle after a Recovery Code unlock");
    j.h.state_mut().last_interaction = Instant::now()
        .checked_sub(AUTO_LOCK_AFTER)
        .expect("uptime over ten minutes");
    j.h.step();
    assert!(j.h.state().enrollment.is_none());
    assert_eq!(j.mode(), LockMode::RotundaUnlock);
}

/// A folder with the fixture vault, and the write that would give it a new layout.
fn rewrap_fixture() -> (TempDir, PathBuf, EnrollmentWrite) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(DATA_FILE_NAME);
    std::fs::write(&path, fixture_vault()).unwrap();
    let (_, session) = V4Session::open_with_recovery_code(fixture_vault(), TEST_RECOVERY).unwrap();
    let write = EnrollmentWrite::Rewrap {
        layout: zeroize::Zeroizing::new(NEW_ROTUNDA.to_owned()),
        session: Box::new(session),
    };
    (dir, path, write)
}

#[test]
fn rc_03_a_failed_rename_leaves_the_file_and_both_old_keys_working() {
    let (dir, path, write) = rewrap_fixture();
    fail_next_rename();
    let outcome = write.run(&path, Some(fixture_vault()), &default_app_data());
    assert!(matches!(outcome, Err(VaultWriteError::Failed(_))));
    let after = std::fs::read(&path).unwrap();
    assert_eq!(after, fixture_vault());
    assert!(io::open_v4(&after, SlotKind::Rotunda, TEST_ROTUNDA).is_ok());
    assert!(V4Session::open_with_recovery_code(&after, TEST_RECOVERY).is_ok());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn rc_03_after_a_failed_save_the_layout_can_be_confirmed_again() {
    let mut j = Journey::after_recovery_unlock("RC-03");
    let layout = j.shown_layout();
    j.click("I know it — continue");
    // A directory where the vault file should be: reading it fails the same way on every
    // platform, unlike a path under a plain file (not found on Windows, which reads as
    // "the vault vanished").
    let unreadable = j.dir.path().join("a-directory");
    std::fs::create_dir(&unreadable).unwrap();
    let real_path = std::mem::replace(&mut j.h.state_mut().data_path, unreadable);
    j.enter(&layout);
    j.finish();
    assert!(j.status().ends_with(RETRY_HINT), "{}", j.status());
    assert_eq!(j.mode(), LockMode::RotundaConfirm);
    assert!(!j.h.state().parent_unlocked);
    j.h.state_mut().data_path = real_path;
    j.enter(&layout);
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status());
}

#[test]
fn rc_04_a_vault_changed_on_disk_is_not_replaced() {
    let mut j = Journey::after_recovery_unlock("RC-04");
    let newer = b"written by a sync tool";
    std::fs::write(vault_path(&j.dir), newer).unwrap();
    j.confirm_shown_layout();
    j.finish();
    assert!(j.status().contains("changed on disk"), "{}", j.status());
    assert_eq!(j.vault().unwrap(), newer);
    assert!(!j.h.state().parent_unlocked);
    assert!(j.h.state().enrollment.is_none());
}

#[test]
fn rc_04_a_vault_that_appeared_or_vanished_counts_as_changed() {
    let (_dir, path, write) = rewrap_fixture();
    let outcome = create_write().run(&path, None, &default_app_data());
    assert!(matches!(outcome, Err(VaultWriteError::Changed)));
    assert_eq!(std::fs::read(&path).unwrap(), fixture_vault());

    std::fs::remove_file(&path).unwrap();
    let outcome = write.run(&path, Some(fixture_vault()), &default_app_data());
    assert!(matches!(outcome, Err(VaultWriteError::Changed)));
    assert!(!path.exists());
}

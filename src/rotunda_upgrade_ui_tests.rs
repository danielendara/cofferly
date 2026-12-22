//! Journeys for moving a version 2 or 3 vault to the Rotunda, restoring version 4 backups,
//! and what happens when another program or a second Cofferly has the vault. Test names start
//! with the id of the behaviour they cover.
use super::*;
use crate::kdf::Calibration;

const PIN: &str = "2468";
const STORY: [&str; story::STORY_LENGTH] =
    ["acorn", "anchor", "apple", "balloon", "book", "bridge"];
const CARD: &str = "Upgrade to the Coffer Rotunda (stronger key, printed Recovery Code)";
const REMOVE_COPY: &str = "Remove the pre-upgrade copy";

fn encrypted(secret: &str, child_name: &str) -> Vec<u8> {
    let mut data = default_app_data();
    data.wallets[0].child_name = child_name.to_owned();
    crypto::encrypt(&serde_json::to_vec(&data).unwrap(), secret, &mut None).unwrap()
}

fn v3_vault() -> Vec<u8> {
    encrypted(&story::encode(&STORY).unwrap(), "Kept child")
}

fn v2_vault() -> Vec<u8> {
    let mut vault = encrypted(PIN, "Kept child");
    vault[0] = crypto::LEGACY_PIN_VERSION;
    vault
}

/// The keys an upgrade ended with.
struct NewKeys {
    canonical: String,
    layout: Vec<(String, &'static str)>,
    code: String,
}

impl Journey {
    /// Launches on `vault`, or on an empty folder.
    fn launch(name: &str, vault: Option<&[u8]>) -> Self {
        println!("journey {name}");
        let dir = TempDir::new().unwrap();
        let data_dir = ScopedDataDir::set(dir.path());
        if let Some(vault) = vault {
            std::fs::create_dir_all(vault_path(&dir).parent().unwrap()).unwrap();
            std::fs::write(vault_path(&dir), vault).unwrap();
        }
        let mut j = Self {
            h: harness(),
            dir,
            _data_dir: data_dir,
        };
        j.settle_in();
        j
    }

    fn settle_in(&mut self) {
        self.h.state_mut().calibration = Some(Calibration {
            params: TEST_KDF,
            run_time: Duration::ZERO,
        });
        self.h.set_size(egui::vec2(1080.0, 900.0));
        self.h.run_steps(3);
    }

    fn unlocked_v3(name: &str) -> Self {
        let mut j = Self::launch(name, Some(&v3_vault()));
        j.unlock_story();
        j
    }

    fn unlock_story(&mut self) {
        click_story(&mut self.h, STORY);
        self.finish();
    }

    fn enter_pin(&mut self) {
        let app = self.h.state_mut();
        app.pin_digits = [2, 4, 6, 8].map(|digit: u8| digit.to_string());
        app.start_unlock();
        self.finish();
    }

    fn on_disk(&self) -> Vec<u8> {
        std::fs::read(vault_path(&self.dir)).unwrap()
    }

    /// Everything in the data folder except the lock file.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(vault_path(&self.dir).parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != "vault.cofferly.lock")
            .collect();
        names.sort();
        names
    }

    fn app_mode(&self) -> LockMode {
        self.h.state().lock_mode
    }

    fn status_text(&self) -> String {
        self.h.state().status.text.clone()
    }

    fn start_setup(&mut self) -> (String, Vec<(String, &'static str)>) {
        assert_eq!(self.app_mode(), LockMode::UpgradeIntro);
        self.click("Show my layout");
        let enrollment = self.h.state().enrollment.as_ref().expect("enrollment");
        let layout = enrollment.layout().expect("a layout");
        let placements = layout
            .placements()
            .iter()
            .map(|(at, object)| (format!("{} pedestal", at.name()), object.label()))
            .collect();
        (layout.canonical().unwrap().to_string(), placements)
    }

    fn enter_layout(&mut self, layout: &[(String, &'static str)]) {
        for (pedestal, object) in layout {
            self.place(pedestal, object);
        }
        self.click("Seal");
    }

    /// From the upgrade's first screen to the last confirmation, which is typed but whose
    /// save is not waited for.
    fn set_up_new_keys(&mut self) -> NewKeys {
        let (canonical, layout) = self.start_setup();
        self.click("I know it — continue");
        self.enter_layout(&layout);
        assert_eq!(self.app_mode(), LockMode::RecoveryShow);
        let enrollment = self.h.state().enrollment.as_ref().unwrap();
        let code = enrollment.code().unwrap().display_text().to_string();
        self.h.get_by_label("I printed it or wrote it down").click();
        self.h.run_steps(3);
        self.click("Continue");
        type_recovery_code(self, &code);
        NewKeys {
            canonical,
            layout,
            code,
        }
    }

    fn upgraded_v3(name: &str) -> (Self, NewKeys) {
        let mut j = Self::unlocked_v3(name);
        j.click("Upgrade now");
        let keys = j.set_up_new_keys();
        j.finish();
        assert!(j.h.state().parent_unlocked, "{}", j.status_text());
        (j, keys)
    }

    fn lock(&mut self) {
        click(&mut self.h, "Lock");
        assert!(!self.h.state().parent_unlocked);
    }

    fn relaunch(&mut self) {
        // Exiting is what releases the lock.
        self.h.state_mut()._vault_lock = None;
        self.h = harness();
        self.settle_in();
    }

    fn back_up(&mut self, name: &str) -> PathBuf {
        let dest = self.dir.path().join(name);
        self.h.state_mut().back_up_vault_to(dest.clone(), false);
        self.h.run_steps(2);
        assert_eq!(std::fs::read(&dest).unwrap(), self.on_disk());
        dest
    }

    fn begin_restore(&mut self, backup: &Path) {
        self.h.state_mut().begin_restore_from(backup);
        self.h.run_steps(3);
        assert!(self.h.state().restore.is_some(), "{}", self.status_text());
        assert!(has_label(&self.h, "Unlock the backup") || has_label(&self.h, "Use Recovery Code"));
    }
}

#[test]
fn mg_01_not_now_changes_nothing_and_lasts_until_the_next_launch() {
    let mut j = Journey::unlocked_v3("MG-01");
    let before = j.on_disk();
    assert!(has_label(&j.h, CARD));
    j.click("Not now");
    assert!(!has_label(&j.h, CARD));
    assert!(j.h.state().parent_unlocked);
    j.lock();
    j.unlock_story();
    assert!(j.h.state().parent_unlocked);
    assert!(!has_label(&j.h, CARD), "gone for this process");
    assert_eq!(j.on_disk(), before);
    assert_eq!(j.files(), ["vault.cofferly"]);

    // Settings keeps the way in.
    click(&mut j.h, "Settings");
    click(&mut j.h, "Upgrade…");
    assert_eq!(j.app_mode(), LockMode::UpgradeIntro);
    j.click("Cancel");
    assert!(j.h.state().parent_unlocked);

    j.relaunch();
    j.unlock_story();
    assert!(has_label(&j.h, CARD));
    assert_eq!(j.on_disk(), before);
}

#[test]
fn the_upgrade_card_fits_the_smallest_window() {
    let mut j = Journey::unlocked_v3("smallest window");
    let window = egui::vec2(820.0, 560.0);
    j.h.set_size(window);
    j.h.run_steps(3);
    for label in [CARD, "Upgrade now", "Not now"] {
        let rect = j.h.get_by_label(label).rect();
        assert!(rect.left() >= WALLET_PICKER_WIDTH, "{label}: {rect:?}");
        assert!(rect.right() <= window.x && rect.bottom() <= window.y);
    }
}

#[test]
fn mg_02_an_upgraded_vault_opens_with_the_new_keys_only() {
    let (mut j, keys) = Journey::upgraded_v3("MG-02");
    let vault = j.on_disk();
    assert_eq!(vault[0], crypto::VAULT_V4_VERSION);
    let (data, _) = io::open_v4(&vault, SlotKind::Rotunda, &keys.canonical).unwrap();
    assert_eq!(data.wallets[0].child_name, "Kept child");
    assert!(V4Session::open_with_recovery_code(&vault, &keys.code).is_ok());

    let [kept] = &io::pre_v4_copies(&vault_path(&j.dir))[..] else {
        panic!("one copy");
    };
    let kept_bytes = std::fs::read(kept).unwrap();
    let secret = story::encode(&STORY).unwrap();
    assert!(io::decrypt_app_data(&kept_bytes, &secret).is_ok());
    let name = kept.file_name().unwrap().to_string_lossy().into_owned();
    let stamp = name.trim_start_matches("vault.pre-v4-");
    let stamp = stamp.trim_end_matches(".cofferly");
    assert!(chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%d-%H%M%S").is_ok());
    assert!(j.status_text().contains(&name));
    assert!(j
        .status_text()
        .contains("Make a fresh backup in Settings → Backup."));

    assert!(!has_label(&j.h, CARD));
    record_snack_spend(&mut j.h);
    assert_eq!(j.on_disk()[0], crypto::VAULT_V4_VERSION);
    j.lock();
    assert_eq!(j.app_mode(), LockMode::RotundaUnlock);
    assert!(!label_containing(&j.h, "Coffer Story"));
    j.enter_layout(&keys.layout);
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
}

#[test]
fn mg_02_the_kept_copy_is_the_old_vault_byte_for_byte() {
    let mut j = Journey::unlocked_v3("MG-02 (copy)");
    let before = j.on_disk();
    j.click("Upgrade now");
    j.set_up_new_keys();
    j.finish();
    let copies = io::pre_v4_copies(&vault_path(&j.dir));
    assert_eq!(std::fs::read(&copies[0]).unwrap(), before);
}

#[test]
fn mg_04_cancelling_at_any_step_changes_nothing_on_disk() {
    let mut j = Journey::unlocked_v3("MG-04");
    let before = j.on_disk();
    let check = |j: &Journey, step: &str| {
        assert!(j.h.state().parent_unlocked, "{step}");
        assert!(j.h.state().enrollment.is_none(), "{step}");
        assert_eq!(j.app_mode(), LockMode::Story, "{step}");
        assert_eq!(j.on_disk(), before, "{step}");
        assert_eq!(j.files(), ["vault.cofferly"], "{step}");
    };
    j.click("Upgrade now");
    j.click("Cancel");
    check(&j, "intro");
    j.click("Upgrade now");
    j.start_setup();
    j.click("Cancel");
    check(&j, "layout shown");
    j.click("Upgrade now");
    j.start_setup();
    j.click("I know it — continue");
    j.click("Cancel");
    check(&j, "layout confirm");

    j.click("Upgrade now");
    let (_, layout) = j.start_setup();
    j.click("I know it — continue");
    j.enter_layout(&layout);
    j.click("Cancel");
    check(&j, "code shown");

    // The three layouts of one run are used up, so the last step needs another launch.
    drop(j);
    let mut j = Journey::unlocked_v3("MG-04 (code confirm)");
    let before = j.on_disk();
    j.click("Upgrade now");
    let (_, layout) = j.start_setup();
    j.click("I know it — continue");
    j.enter_layout(&layout);
    j.h.get_by_label("I printed it or wrote it down").click();
    j.h.run_steps(3);
    j.click("Continue");
    assert_eq!(j.app_mode(), LockMode::RecoveryConfirm);
    j.click("Cancel");
    assert!(j.h.state().parent_unlocked);
    assert_eq!(j.on_disk(), before);
    assert_eq!(j.files(), ["vault.cofferly"]);
    // The story session is still good for saving.
    record_snack_spend(&mut j.h);
    assert_eq!(j.on_disk()[0], crypto::STORY_VERSION);
}

#[test]
fn mg_05_cancelling_a_pin_migration_returns_to_the_pin_and_keeps_the_file() {
    let vault = v2_vault();
    let mut j = Journey::launch("MG-05", Some(&vault));
    assert_eq!(j.app_mode(), LockMode::LegacyPin);
    for deeper in [false, true] {
        j.enter_pin();
        assert_eq!(j.app_mode(), LockMode::UpgradeIntro);
        assert!(!j.h.state().parent_unlocked);
        if deeper {
            j.start_setup();
        }
        j.click("Cancel migration");
        assert_eq!(j.app_mode(), LockMode::LegacyPin);
        assert!(j.h.state().session.is_none());
        assert_eq!(j.on_disk(), vault);
        assert_eq!(j.files(), ["vault.cofferly"]);
    }

    // Going through with it ends at version 4, and the PIN only opens the copy.
    j.enter_pin();
    let keys = j.set_up_new_keys();
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
    let (data, _) = io::open_v4(&j.on_disk(), SlotKind::Rotunda, &keys.canonical).unwrap();
    assert_eq!(data.wallets[0].child_name, "Kept child");
    let copies = io::pre_v4_copies(&vault_path(&j.dir));
    assert_eq!(std::fs::read(&copies[0]).unwrap(), vault);
}

#[test]
fn a_failed_upgrade_keeps_the_vault_and_the_last_step_can_be_repeated() {
    let mut j = Journey::unlocked_v3("failed upgrade");
    let before = j.on_disk();
    j.click("Upgrade now");
    // A directory where the vault should be: unreadable on every platform.
    let unreadable = j.dir.path().join("a-directory");
    std::fs::create_dir(&unreadable).unwrap();
    let real = std::mem::replace(&mut j.h.state_mut().data_path, unreadable);
    let keys = j.set_up_new_keys();
    j.finish();
    assert!(j.status_text().contains("The vault file was not changed."));
    assert_eq!(j.app_mode(), LockMode::RecoveryConfirm);
    assert_eq!(j.on_disk(), before);

    j.h.state_mut().data_path = real;
    type_recovery_code(&mut j, &keys.code);
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
    assert_eq!(j.on_disk()[0], crypto::VAULT_V4_VERSION);
}

#[test]
fn mg_08_settings_warns_until_a_fresh_backup_is_made() {
    let mut j = Journey::unlocked_v3("MG-08");
    j.back_up("before.cofferly");
    j.click("Upgrade now");
    j.set_up_new_keys();
    j.finish();
    assert!(j.h.state().last_backup_predates_credential);
    click(&mut j.h, "Settings");
    assert!(label_containing(
        &j.h,
        "uses your key from before the upgrade"
    ));

    j.back_up("after.cofferly");
    assert!(!j.h.state().last_backup_predates_credential);
    assert!(!label_containing(&j.h, "from before the upgrade). Back up"));
}

#[test]
fn mg_09_the_copy_is_offered_for_removal_after_a_later_unlock_and_only_removed_when_asked() {
    let (mut j, keys) = Journey::upgraded_v3("MG-09");
    let kept = io::pre_v4_copies(&vault_path(&j.dir));
    assert_eq!(kept.len(), 1);
    click(&mut j.h, "Settings");
    assert!(
        !has_label(&j.h, REMOVE_COPY),
        "not in the upgrade's session"
    );
    click(&mut j.h, "Done");
    j.lock();
    j.enter_layout(&keys.layout);
    j.finish();
    assert!(kept[0].exists(), "an unlock removes nothing");

    for confirm in ["Keep it", "Remove copy"] {
        click(&mut j.h, "Settings");
        click(&mut j.h, REMOVE_COPY);
        assert!(kept[0].exists(), "one click is not enough");
        click(&mut j.h, confirm);
        assert_eq!(kept[0].exists(), confirm == "Keep it");
        click(&mut j.h, "Done");
    }
    click(&mut j.h, "Settings");
    assert!(!has_label(&j.h, REMOVE_COPY));
    assert_eq!(j.files(), ["vault.cofferly"]);
}

#[test]
fn br_01_a_v4_backup_restores_on_a_fresh_install_with_either_key() {
    let source = TempDir::new().unwrap();
    let backup = source.path().join("backup.cofferly");
    std::fs::write(&backup, fixture_vault()).unwrap();

    let mut j = Journey::launch("BR-01 (layout)", None);
    j.begin_restore(&backup);
    j.click("Cancel restore");
    assert_eq!(j.app_mode(), LockMode::RotundaSetup);
    assert!(j.h.state().rotunda.is_none());
    j.begin_restore(&backup);
    j.place_all(&LAYOUT);
    j.seal();
    assert!(j.files().is_empty(), "nothing before the confirmation");
    j.click("Replace and open backup");
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
    assert_eq!(j.on_disk(), fixture_vault());
    assert_eq!(j.files(), ["vault.cofferly"], "nothing to keep a copy of");
    drop(j);

    let mut j = Journey::launch("BR-01 (Recovery Code)", None);
    j.begin_restore(&backup);
    j.click("Use Recovery Code");
    type_recovery_code(&mut j, OTHER_RECOVERY);
    j.finish();
    assert_eq!(j.status_text(), E_CRED);
    // Entering the screen again puts the focus back in the field.
    j.click("Back to the Rotunda");
    j.click("Use Recovery Code");
    type_recovery_code(&mut j, TEST_RECOVERY);
    j.finish();
    j.click("Replace and open backup");
    assert_eq!(j.on_disk(), fixture_vault());
    // As after every Recovery Code unlock, a new layout comes first.
    assert_eq!(j.app_mode(), LockMode::RotundaReveal);
    assert!(!j.h.state().parent_unlocked);
    j.click("Cancel");
    assert_eq!(j.app_mode(), LockMode::RotundaUnlock);
    j.place_all(&LAYOUT);
    j.seal();
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
}

#[test]
fn br_01_restoring_a_v4_backup_over_a_v3_vault_keeps_a_copy() {
    let mut j = Journey::unlocked_v3("BR-01 (over v3)");
    let before = j.on_disk();
    let backup = j.dir.path().join("backup.cofferly");
    std::fs::write(&backup, fixture_vault()).unwrap();
    j.begin_restore(&backup);
    j.click("Cancel restore");
    assert_eq!(j.app_mode(), LockMode::Story);
    assert_eq!(j.on_disk(), before);

    j.unlock_story();
    j.begin_restore(&backup);
    j.place_all(&LAYOUT);
    j.seal();
    j.click("Replace and open backup");
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
    assert_eq!(j.on_disk(), fixture_vault());
    let files = j.files();
    assert_eq!(files.len(), 2);
    let kept = files.iter().find(|name| name.contains("pre-restore"));
    let kept = vault_path(&j.dir).with_file_name(kept.expect("a copy"));
    assert_eq!(std::fs::read(kept).unwrap(), before);
}

#[test]
fn br_02_a_v3_backup_restores_onto_a_v4_vault_and_offers_the_upgrade() {
    let mut j = Journey::open("BR-02", fixture_vault());
    j.place_all(&LAYOUT);
    j.seal();
    let backup = j.dir.path().join("backup.cofferly");
    let old = v3_vault();
    std::fs::write(&backup, &old).unwrap();
    j.begin_restore(&backup);
    j.click("Cancel restore");
    assert_eq!(j.app_mode(), LockMode::RotundaUnlock);
    assert!(j.h.state().rotunda.is_some());

    j.place_all(&LAYOUT);
    j.seal();
    j.begin_restore(&backup);
    j.unlock_story();
    j.click("Replace and open backup");
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
    assert_eq!(j.on_disk(), old);
    assert!(has_label(&j.h, CARD));
    j.lock();
    assert_eq!(j.app_mode(), LockMode::Story);
}

#[test]
fn br_06_csv_and_print_exports_do_not_depend_on_the_vault_format() {
    let story_data = io::decrypt_app_data(&v3_vault(), &story::encode(&STORY).unwrap())
        .unwrap()
        .0;
    let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
    let vault = V4Session::create(TEST_ROTUNDA, &code, TEST_KDF)
        .unwrap()
        .seal(&serde_json::to_vec(&story_data).unwrap())
        .unwrap();
    let (v4_data, _) = io::open_v4(&vault, SlotKind::Rotunda, TEST_ROTUNDA).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    let dir = TempDir::new().unwrap();
    let [from_v4, from_story] = [("v4", v4_data), ("story", story_data)].map(|(name, data)| {
        let csv = dir.path().join(format!("{name}.csv"));
        let html = dir.path().join(format!("{name}.html"));
        crate::export_csv::write_csv_ledger(&csv, &data.wallets).unwrap();
        crate::print_html::write_printable_ledger(&html, &data.wallets, today).unwrap();
        [csv, html].map(|path| std::fs::read_to_string(path).unwrap())
    });
    assert!(from_v4[0].contains("Kept child"));
    assert_eq!(from_v4, from_story);
}

#[test]
fn cc_03_auto_lock_waits_for_the_migration_and_then_locks() {
    let mut j = Journey::unlocked_v3("CC-03");
    j.click("Upgrade now");
    let keys = j.set_up_new_keys();
    let epoch = j.h.state().unlock_epoch;
    // Hold the finished job back until the deadline has passed.
    let (tx, rx) = std::sync::mpsc::channel();
    let job =
        j.h.state_mut()
            .unlock_rx
            .replace(rx)
            .expect("a running job");
    j.h.state_mut().last_interaction = Instant::now()
        .checked_sub(AUTO_LOCK_AFTER)
        .expect("uptime over ten minutes");
    j.h.step();
    assert!(j.h.state().unlocking, "auto-lock does not interrupt a save");
    tx.send(job.recv_timeout(Duration::from_secs(60)).unwrap())
        .unwrap();
    j.h.run_steps(2);

    let app = j.h.state();
    assert!(!app.parent_unlocked && app.session.is_none() && app.enrollment.is_none());
    assert_ne!(app.unlock_epoch, epoch);
    assert_eq!(j.app_mode(), LockMode::RotundaUnlock);
    assert!(j.status_text().contains("Locked automatically"));
    assert_eq!(j.h.state().raw_bytes.as_deref(), Some(&*j.on_disk()));
    j.enter_layout(&keys.layout);
    j.finish();
    assert!(j.h.state().parent_unlocked, "{}", j.status_text());
}

#[test]
fn an_idle_upgrade_locks_to_the_screen_of_the_vault_on_disk() {
    for (vault, screen) in [
        (v3_vault(), LockMode::Story),
        (v2_vault(), LockMode::LegacyPin),
    ] {
        for deeper in [false, true] {
            let mut j = Journey::launch("idle upgrade", Some(&vault));
            if screen == LockMode::Story {
                j.unlock_story();
                j.click("Upgrade now");
            } else {
                j.enter_pin();
            }
            if deeper {
                j.start_setup();
            }
            j.h.state_mut().last_interaction = Instant::now()
                .checked_sub(AUTO_LOCK_AFTER)
                .expect("uptime over ten minutes");
            j.h.step();
            let app = j.h.state();
            assert!(app.session.is_none() && app.enrollment.is_none());
            assert_eq!(app.lock_mode, screen);
            assert_eq!(j.on_disk(), vault);
        }
    }
}

#[test]
fn cc_06_a_second_copy_cannot_unlock_or_write() {
    let vaults = [
        None,
        Some(v2_vault()),
        Some(v3_vault()),
        Some(fixture_vault().to_vec()),
    ];
    for vault in vaults {
        let first = Journey::launch("CC-06", vault.as_deref());
        let folder = vault_path(&first.dir);
        // The first copy may be in the middle of a write.
        let temp = folder.with_file_name(".tmpInUse");
        std::fs::write(&temp, b"being written").unwrap();
        let mut second = harness();
        let app = second.state_mut();
        assert!(!app.save_enabled && app.open_elsewhere);
        assert!(app.status.text.contains("already open in another window"));
        assert!(!app.can_start_restore());
        app.start_rotunda_setup();
        app.start_unlock();
        for id in STORY {
            app.select_story_object(id);
        }
        app.show_recovery_code_entry();
        assert!(!app.unlocking && !app.parent_unlocked && app.enrollment.is_none());
        assert!(!app.rotunda_input_enabled());
        second.run_steps(2);
        assert!(label_containing(&second, "already open in another window"));
        assert!(temp.exists(), "only the lock's holder sweeps");
        assert_eq!(io::load_raw(&folder).unwrap(), vault);
        assert!(first.h.state().save_enabled);
    }
}

#[test]
fn a_start_with_the_lock_sweeps_what_a_crash_left() {
    let mut j = Journey::launch("orphan sweep", Some(&v3_vault()));
    let orphan = vault_path(&j.dir).with_file_name(".tmpOrphan");
    std::fs::write(&orphan, b"partial").unwrap();
    j.relaunch();
    assert!(!orphan.exists());
    assert_eq!(j.files(), ["vault.cofferly"]);
}

#[test]
fn cc_07_a_save_over_a_changed_file_is_refused_and_memory_is_rolled_back() {
    for (vault, v4) in [(v3_vault(), false), (fixture_vault().to_vec(), true)] {
        let mut j = Journey::launch("CC-07 (save)", Some(&vault));
        if v4 {
            j.place_all(&LAYOUT);
            j.seal();
        } else {
            j.unlock_story();
        }
        let newer = encrypted("other", "From a sync tool");
        std::fs::write(vault_path(&j.dir), &newer).unwrap();
        record_snack_spend(&mut j.h);
        assert!(j.status_text().contains("changed on disk"));
        assert!(j.h.state().data.wallets[0].entries.is_empty());
        assert_eq!(j.on_disk(), newer);
        assert_eq!(j.files(), ["vault.cofferly"]);
    }
}

#[test]
fn cc_07_an_upgrade_of_a_changed_file_is_refused() {
    let mut j = Journey::unlocked_v3("CC-07 (upgrade)");
    j.click("Upgrade now");
    let newer = encrypted("other", "From a sync tool");
    std::fs::write(vault_path(&j.dir), &newer).unwrap();
    j.set_up_new_keys();
    j.finish();
    assert!(j.status_text().contains("changed on disk"));
    assert!(!j.h.state().parent_unlocked && j.h.state().session.is_none());
    assert_eq!(j.app_mode(), LockMode::Story);
    assert_eq!(j.on_disk(), newer);
    assert_eq!(j.files(), ["vault.cofferly"], "no copy of the wrong vault");
}

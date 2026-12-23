//! Headless UI journeys: drive the real `eframe::App::update` through
//! AccessKit with `egui_kittest`, finding widgets only by role and accessible
//! label (or key events). The app is built by the same constructor `main` uses,
//! against an empty temp data dir (the first-run path); fixtures only.
use super::*;
use crate::test_support::ScopedDataDir;
use crate::theme::WALLET_PICKER_WIDTH;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::Harness;
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[path = "rotunda_ui_tests.rs"]
mod rotunda_unlock_journeys;

/// Accessible name of the empty description field (it embeds the length).
const DESCRIPTION_EMPTY: &str = "What was it for? 0 of 100 characters";

type AppHarness = Harness<'static, CofferlyApp>;

/// Builds the app via `CofferlyApp::new` (as `main` does). `COFFERLY_DATA_DIR`
/// must already point at a temp dir (hold a `ScopedDataDir` for the journey).
fn harness() -> AppHarness {
    let mut harness = chamber_harness();
    // Most Rotunda journeys drive every pedestal's row, so they start on the list.
    harness.state_mut().list_view = true;
    harness
}

/// `harness` with the views left as the app chooses them.
fn chamber_harness() -> AppHarness {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1080.0, 720.0))
        .build_eframe(|cc| CofferlyApp::new(cc));
    harness.run();
    harness
}

/// Steps frames until `done` holds. `Harness::run` panics while background
/// key derivation keeps requesting repaints, so poll with a timeout instead.
fn step_until(harness: &mut AppHarness, what: &str, done: impl Fn(&AppHarness) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(harness) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        harness.step();
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn has_label(harness: &AppHarness, label: &str) -> bool {
    harness.query_by_label(label).is_some()
}

fn click(harness: &mut AppHarness, label: &str) {
    if let Some(node) = harness.query_by_label(label) {
        node.scroll_to_me();
        for _ in 0..4 {
            harness.step();
        }
    }
    harness.get_by_label(label).click();
    // Let the click land and the resulting screen lay out before the next query.
    for _ in 0..4 {
        harness.step();
    }
}

/// Activates a button from the keyboard: focus it, then press Enter.
fn press_enter_on(harness: &mut AppHarness, label: &str) {
    println!("  key    Enter on {label:?}");
    harness.get_by_label(label).focus();
    harness.step();
    harness.key_press(egui::Key::Enter);
    for _ in 0..4 {
        harness.step();
    }
}

fn click_story(harness: &mut AppHarness, story: [&'static str; story::STORY_LENGTH]) {
    for id in story {
        let name = story::label(id).unwrap();
        click(harness, &format!("Coffer Story object: {name}"));
    }
}

fn type_into(harness: &mut AppHarness, role: Role, label: &str, text: &str) {
    println!("  type   {label:?} <- {text:?}");
    let field = harness.get_by_role_and_label(role, label);
    field.focus();
    field.type_text(text);
    harness.step();
    harness.step();
}

/// Creates a Coffer Story vault through the app's own screens; returns the generated story.
/// A first run sets up a Rotunda vault, so this starts at the story screen by hand.
fn first_run_setup(harness: &mut AppHarness) -> [&'static str; story::STORY_LENGTH] {
    harness.state_mut().lock_mode = LockMode::SetupReveal;
    harness.run();
    assert!(has_label(harness, "Your new Coffer Story"));
    let story = harness.state().pending_story.expect("generated story");
    click(harness, "I wrote it down — continue");
    assert!(has_label(harness, "Confirm your Coffer Story"));
    click_story(harness, story);
    step_until(harness, "setup to unlock the app", |h| {
        has_label(h, "Record money in or money out")
    });
    story
}

fn vault_path(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("Cofferly").join("vault.cofferly")
}

/// Records one $5.00 spend through the entry form (confirming the overdraft
/// prompt, since the fixture wallet starts empty).
fn record_snack_spend(harness: &mut AppHarness) {
    type_into(harness, Role::TextInput, DESCRIPTION_EMPTY, "Snack");
    type_into(harness, Role::TextInput, "Amount", "5.00");
    click(harness, "Record spending");
    click(harness, "Record spending anyway");
}

fn unlock_with(harness: &mut AppHarness, story: [&'static str; story::STORY_LENGTH]) {
    assert!(has_label(harness, "Welcome back"));
    click_story(harness, story);
    step_until(harness, "unlock", |h| has_label(h, "Lock"));
}

fn label_containing(harness: &AppHarness, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

/// The first button whose accessible label starts with `prefix` (labels such
/// as "Edit entry <date>: <description>" embed values the test does not pin).
fn button_with_prefix(harness: &AppHarness, prefix: &str) -> Option<String> {
    harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .find(|label| label.starts_with(prefix))
}

fn change_story_from_settings(harness: &mut AppHarness) {
    harness.get_by_label("Change Coffer Story").scroll_to_me();
    harness.run();
    click(harness, "Change Coffer Story");
    click(harness, "I wrote it down — continue");
    let replacement = harness
        .state()
        .pending_story
        .expect("generated replacement");
    click_story(harness, replacement);
    step_until(harness, "story change to finish", |h| {
        has_label(h, "Settings")
    });
    click(harness, "Settings");
    assert!(label_containing(
        harness,
        "Make a fresh backup in Settings → Backup."
    ));
}

#[test]
fn journey_settings_warns_about_the_last_backup_until_a_fresh_copy_is_saved() {
    let dir = TempDir::new().unwrap();
    let _data_dir = ScopedDataDir::set(dir.path());
    let mut h = harness();
    first_run_setup(&mut h);

    click(&mut h, "Settings");
    change_story_from_settings(&mut h);
    assert!(has_label(&h, "Never backed up"));
    assert!(!label_containing(&h, "uses your previous Coffer Story"));

    h.state_mut()
        .back_up_vault_to(dir.path().join("first-copy.cofferly"), false);
    h.run();
    let date = h.state().last_backup.clone().expect("backup date");
    assert!(has_label(&h, &format!("Last backup: {date}")));

    change_story_from_settings(&mut h);
    assert!(has_label(
        &h,
        &format!("Last backup: {date} (uses your previous Coffer Story). Back up again.")
    ));

    h.state_mut()
        .back_up_vault_to(dir.path().join("fresh-copy.cofferly"), false);
    h.run();
    let date = h.state().last_backup.as_deref().expect("fresh backup date");
    assert!(has_label(&h, &format!("Last backup: {date}")));
    assert!(!label_containing(&h, "uses your previous Coffer Story"));
}

/// Default viewport from [`harness`]: 1080×720 logical pixels.
const HARNESS_HEIGHT: f32 = 720.0;

fn status_fully_visible_in_viewport(harness: &AppHarness, message: &str) {
    let status = harness.get_by_role_and_label(Role::Status, message);
    let rect = status.rect();
    assert!(
        rect.top() >= 0.0 && rect.bottom() <= HARNESS_HEIGHT,
        "status {message:?} rect {rect:?} should lie inside [0, {HARNESS_HEIGHT}]"
    );
    // When the toast lived below the entry form inside the column scroll area,
    // egui 0.38 pushed it to ~718px (see mutation proof in the PR).
    assert!(
        rect.bottom() <= HARNESS_HEIGHT - 5.0,
        "status {message:?} rect {rect:?} should keep a bottom margin at the default size"
    );
    assert!(
        rect.left() >= 0.0,
        "status {message:?} rect {rect:?} should sit in the wallet column (left edge)"
    );
    assert!(
        rect.right() <= WALLET_PICKER_WIDTH,
        "status {message:?} rect {rect:?} should stay within wallet column width {WALLET_PICKER_WIDTH}"
    );
}

#[test]
fn status_toast_visible_after_recording_spend_at_default_window_size() {
    let dir = TempDir::new().unwrap();
    let _data_dir = ScopedDataDir::set(dir.path());
    let mut h = harness();
    first_run_setup(&mut h);
    record_snack_spend(&mut h);
    status_fully_visible_in_viewport(&h, "Deducted $5.00 for Child 1: Snack.");
}

#[test]
fn journey_first_run_setup_then_record_a_spend() {
    let dir = TempDir::new().unwrap();
    let _data_dir = ScopedDataDir::set(dir.path());
    let mut h = harness();
    assert!(
        !vault_path(&dir).exists(),
        "first run starts without a vault"
    );

    first_run_setup(&mut h);
    assert!(
        vault_path(&dir).exists(),
        "setup writes the vault in the temp dir"
    );

    record_snack_spend(&mut h);
    assert!(
        button_with_prefix(&h, "Edit entry").is_some_and(|label| label.ends_with(": Snack")),
        "ledger row (its Edit button) for the new entry"
    );
    assert!(label_containing(&h, "Deducted $5.00 for Child 1: Snack."));
    assert!(has_label(&h, "Child 1, balance -$5.00"));
    assert_eq!(h.state().data.wallets[0].entries.len(), 1);
    assert!(vault_path(&dir).exists());
}

fn click_edit_for_snack(harness: &mut AppHarness) {
    let label = button_with_prefix(harness, "Edit entry").expect("ledger row Edit button");
    click(harness, &label);
}

/// Replaces the amount field's text via keys only (select all, then type).
fn replace_amount(harness: &mut AppHarness, text: &str) {
    println!("  keys   Amount <- Ctrl+A, {text:?}");
    let field = harness.get_by_role_and_label(Role::TextInput, "Amount");
    field.focus();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.step();
    harness
        .get_by_role_and_label(Role::TextInput, "Amount")
        .type_text(text);
    harness.step();
    harness.step();
}

#[test]
fn journey_lock_ends_an_in_progress_correction_and_drops_the_undo() {
    let dir = TempDir::new().unwrap();
    let _data_dir = ScopedDataDir::set(dir.path());
    let mut h = harness();
    let story = first_run_setup(&mut h);
    record_snack_spend(&mut h);

    // Save one correction so an Undo really exists to be dropped.
    click_edit_for_snack(&mut h);
    replace_amount(&mut h, "6.00");
    click(&mut h, "Save correction");
    click(&mut h, "Save correction anyway"); // the wallet is still overdrawn
    assert!(!has_label(&h, "Cancel correction"));
    click(&mut h, "Settings");
    assert!(
        button_with_prefix(&h, "Undo").is_some(),
        "a saved correction offers Undo in Settings"
    );
    press_enter_on(&mut h, "Close");

    // Start another correction, then lock and unlock again.
    click_edit_for_snack(&mut h);
    assert!(has_label(&h, "Cancel correction"));
    click(&mut h, "Lock");
    unlock_with(&mut h, story);

    assert!(
        !has_label(&h, "Cancel correction"),
        "lock ended the correction"
    );
    assert!(has_label(&h, "Record money in or money out"));
    click(&mut h, "Settings");
    assert!(
        button_with_prefix(&h, "Undo").is_none(),
        "lock dropped the pending Undo"
    );
}

#[test]
fn journey_failed_save_rolls_back_the_entry_and_keeps_the_draft() {
    let dir = TempDir::new().unwrap();
    let _data_dir = ScopedDataDir::set(dir.path());
    let mut h = harness();
    first_run_setup(&mut h);

    let vault_path = vault_path(&dir);
    let vault_before = std::fs::read(&vault_path).unwrap();
    // A directory where the vault file should be: reading it fails the same way on every
    // platform, and the data dir is left alone (Windows cannot rename a folder that holds
    // the open vault lock file).
    let blocked_target = dir.path().join("blocked-vault-target");
    std::fs::create_dir(&blocked_target).unwrap();
    h.state_mut().data_path = blocked_target;

    record_snack_spend(&mut h);

    assert!(label_containing(&h, "Could not save:"));
    assert!(label_containing(&h, "The entry was not recorded."));
    assert!(
        button_with_prefix(&h, "Edit entry").is_none(),
        "no ledger row was added"
    );
    assert!(has_label(&h, "Child 1, balance $0.00"));
    assert!(
        h.query_by_role_and_label(Role::TextInput, "What was it for? 5 of 100 characters")
            .is_some(),
        "description draft is still in the form"
    );
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Amount")
            .value()
            .as_deref(),
        Some("5.00"),
        "amount draft is still in the form"
    );
    assert_eq!(std::fs::read(&vault_path).unwrap(), vault_before);
}

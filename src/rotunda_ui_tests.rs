//! Headless journeys for the version 4 unlock screen. Widgets are found by role and
//! accessible label. Run with `--nocapture` for the step log.
use super::*;
use crate::crypto::tests::{
    bytes_from_hex, GOLDEN_V4_PLAINTEXT, GOLDEN_V4_ROTUNDA, GOLDEN_V4_VAULT_HEX,
};
use crate::envelope_v4::tests::{TEST_KDF, TEST_RECOVERY, TEST_ROTUNDA};
use crate::envelope_v4::{SlotKind, V4Session};
use crate::recovery_code::RecoveryCode;
use crate::rotunda_unlock::take_last_sealed;
use egui::{Event, Key, Modifiers};
use std::collections::HashSet;
use std::sync::OnceLock;

#[path = "rotunda_chamber_ui_tests.rs"]
mod chamber;
#[path = "rotunda_enroll_ui_tests.rs"]
mod enrollment;
#[path = "rotunda_upgrade_ui_tests.rs"]
mod upgrade;

const FOX_AT: &str = "Cobalt Gate, Floor pedestal";
const LAYOUT: [(&str, &str); 4] = [
    ("Indigo Clock, Spire pedestal", "Map"),
    (FOX_AT, "Fox"),
    ("Copper Bell, Spire pedestal", "Acorn"),
    ("Crimson Door, Spire pedestal", "Lantern"),
];
const E_CRED: &str = "That didn't open the vault.";
const ROTUNDA_K5: &str = "coffer-rotunda-v1:5:00=key;07=sun;12=hat;21=cat;30=drum";
/// A well-formed Recovery Code that belongs to no fixture.
const OTHER_RECOVERY: &str = "00000-00000-00000-00000-00000-00";

fn make_vault(canonical: &str) -> Vec<u8> {
    let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
    V4Session::create(canonical, &code, TEST_KDF)
        .unwrap()
        .seal(&serde_json::to_vec(&default_app_data()).unwrap())
        .unwrap()
}

/// A vault with real app data, opened by the golden layout. Shared: creating one is slow.
fn fixture_vault() -> &'static [u8] {
    static VAULT: OnceLock<Vec<u8>> = OnceLock::new();
    VAULT.get_or_init(|| {
        assert_eq!(TEST_ROTUNDA, GOLDEN_V4_ROTUNDA);
        make_vault(TEST_ROTUNDA)
    })
}

struct Journey {
    h: AppHarness,
    dir: TempDir,
    _data_dir: ScopedDataDir,
}

impl Journey {
    fn open(name: &str, vault: &[u8]) -> Self {
        Self::open_with(name, vault, harness)
    }

    fn open_with(name: &str, vault: &[u8], app: fn() -> AppHarness) -> Self {
        println!("journey {name}");
        let dir = TempDir::new().unwrap();
        let data_dir = ScopedDataDir::set(dir.path());
        std::fs::create_dir_all(vault_path(&dir).parent().unwrap()).unwrap();
        std::fs::write(vault_path(&dir), vault).unwrap();
        let mut h = app();
        // Room for every row, so no step depends on scrolling.
        h.set_size(egui::vec2(1080.0, 900.0));
        h.run_steps(3);
        assert_eq!(h.state().lock_mode, LockMode::RotundaUnlock);
        Self {
            h,
            dir,
            _data_dir: data_dir,
        }
    }

    fn log(&self, step: &str) {
        let screen = match &self.h.state().rotunda {
            Some(screen) => format!("{} | peek={}", screen.progress_text(), screen.peeking()),
            None => "no entry screen".to_owned(),
        };
        println!("  {step:<58} {screen} | {:?}", self.h.state().status.text);
    }

    fn screen(&self) -> &RotundaUnlock {
        self.h.state().rotunda.as_ref().expect("version 4 screen")
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_role_and_label(Role::Button, label).click();
        self.h.run_steps(3);
        self.log(&format!("click {label:?}"));
    }

    fn place(&mut self, pedestal: &str, object: &str) {
        self.h.get_by_role_and_label(Role::Button, pedestal).click();
        self.h.run_steps(3);
        self.h
            .get_by_role_and_label(Role::ListBoxOption, object)
            .click();
        self.h.run_steps(3);
        self.log(&format!("place an object on {pedestal:?}"));
    }

    fn place_all(&mut self, layout: &[(&str, &str)]) {
        for (pedestal, object) in layout {
            self.place(pedestal, object);
        }
    }

    /// Seals and waits for the background unlock to finish.
    fn seal(&mut self) {
        self.click("Seal");
        self.finish();
    }

    fn finish(&mut self) {
        step_until(&mut self.h, "the unlock attempt", |h| !h.state().unlocking);
        self.h.run_steps(2);
        self.log("unlock attempt finished");
    }

    fn value(&self, pedestal: &str) -> String {
        self.h
            .get_by_role_and_label(Role::Button, pedestal)
            .value()
            .expect("rows have a value")
    }

    fn enabled(&self, label: &str) -> bool {
        !self
            .h
            .get_by_role_and_label(Role::Button, label)
            .accesskit_node()
            .is_disabled()
    }

    /// One event, one frame.
    fn event(&mut self, event: Event) {
        self.h.event(event);
        self.h.step();
    }

    fn space(&mut self, pressed: bool) {
        if pressed {
            self.h.key_down(Key::Space);
        } else {
            self.h.key_up(Key::Space);
        }
        self.h.step();
        self.log(if pressed { "Space down" } else { "Space up" });
    }

    fn set_viewport(&mut self, change: impl FnOnce(&mut egui::ViewportInfo)) {
        let input = self.h.input_mut();
        change(input.viewports.entry(egui::ViewportId::ROOT).or_default());
    }

    fn key(&mut self, key: Key) {
        self.h.key_press(key);
        self.h.run_steps(2);
    }

    /// Tabs until `label` has focus.
    fn tab_to(&mut self, label: &str) {
        for _ in 0..60 {
            if self
                .h
                .query_by_role_and_label(Role::Button, label)
                .is_some_and(|node| node.is_focused())
            {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never reached {label:?}");
    }

    fn row_labels(&self) -> Vec<String> {
        self.h
            .query_all_by_role(Role::Button)
            .filter_map(|node| node.accesskit_node().label())
            .filter(|label| label.ends_with(" pedestal"))
            .collect()
    }

    fn assert_cloaked(&self) {
        assert!(!self.screen().peeking());
        assert_eq!(self.value(FOX_AT), "filled");
    }
}

#[test]
fn ct_3_list_mode_seals_the_golden_canonical_and_unlocks() {
    let mut j = Journey::open("CT-3", fixture_vault());
    take_last_sealed();
    j.place_all(&LAYOUT);
    j.seal();
    assert!(j.h.state().parent_unlocked, "{}", j.h.state().status.text);

    let sealed = take_last_sealed().expect("sealed once");
    assert_eq!(sealed, GOLDEN_V4_ROTUNDA);
    let model = rotunda::encode(
        4,
        &[(35, "map"), (3, "fox"), (20, "acorn"), (11, "lantern")],
    );
    assert_eq!(sealed, *model.unwrap());

    // The bytes this screen produced also open the golden vault from an earlier build.
    let golden = bytes_from_hex(GOLDEN_V4_VAULT_HEX);
    let (plain, _) = V4Session::open(&golden, SlotKind::Rotunda, &sealed).unwrap();
    assert_eq!(plain.as_slice(), GOLDEN_V4_PLAINTEXT);
    println!("  sealed canonical matches the golden layout; golden vault opens");
}

#[test]
fn unlocked_v4_vault_saves_as_v4_and_locks_to_an_empty_screen() {
    let mut j = Journey::open("save after unlock", fixture_vault());
    j.place_all(&LAYOUT);
    j.seal();
    record_snack_spend(&mut j.h);
    let saved = std::fs::read(vault_path(&j.dir)).unwrap();
    assert_ne!(saved, fixture_vault());
    assert_eq!(saved[..237], fixture_vault()[..237], "same header");
    let (data, _) = io::open_v4(&saved, SlotKind::Rotunda, TEST_ROTUNDA).unwrap();
    assert_eq!(data.wallets[0].entries.len(), 1);

    j.h.state_mut().begin_story_change();
    assert!(j.h.state().parent_unlocked, "no Coffer Story for v4");
    click(&mut j.h, "Settings");
    assert!(!has_label(&j.h, "Change Coffer Story"));
    press_enter_on(&mut j.h, "Close");

    click(&mut j.h, "Lock");
    assert_eq!(j.h.state().lock_mode, LockMode::RotundaUnlock);
    assert!(j.h.state().session.is_none());
    assert_eq!(j.screen().placed(), 0);
    j.place_all(&LAYOUT);
    j.seal();
    assert_eq!(j.h.state().data.wallets[0].entries.len(), 1);
}

#[test]
fn golden_layout_on_a_vault_without_app_data_is_damaged_and_not_a_failed_attempt() {
    let golden = bytes_from_hex(GOLDEN_V4_VAULT_HEX);
    let mut j = Journey::open("E_DAMAGED", &golden);
    j.place_all(&LAYOUT);
    j.seal();
    assert!(!j.h.state().parent_unlocked);
    assert!(j.h.state().status.text.contains("contents are damaged"));
    assert_eq!(j.h.state().failed_unlock_attempts, 0);
}

#[test]
fn unreadable_v4_header_reports_e_format_without_an_entry_screen() {
    let mut j = Journey::open("E_FORMAT", &fixture_vault()[..200]);
    j.h.run_steps(2);
    assert!(has_label(
        &j.h,
        "This vault file can't be opened by this version of Cofferly."
    ));
    assert!(j.row_labels().is_empty());
    assert!(!j.h.state().save_enabled);
}

#[test]
fn pk_01_pk_08_pk_09_space_and_the_button_peek_for_as_long_as_they_are_held() {
    let mut j = Journey::open("PK-01, PK-08 (unlock entry), PK-09", fixture_vault());
    j.place(FOX_AT, "Fox");
    j.assert_cloaked();

    j.space(true);
    assert_eq!(j.value(FOX_AT), "Fox");
    j.space(false);
    j.assert_cloaked();

    let at = j.h.get_by_label("Hold to peek").rect().center();
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    j.event(Event::PointerMoved(at));
    j.event(button(true));
    j.log("hold the on-screen button");
    assert_eq!(j.value(FOX_AT), "Fox");
    j.event(button(false));
    j.log("release the on-screen button");
    j.assert_cloaked();
}

#[test]
fn a_placement_is_announced_once_and_never_shown_in_the_status_line() {
    let mut j = Journey::open("announcement", fixture_vault());
    j.h.get_by_role_and_label(Role::Button, FOX_AT).click();
    j.h.run_steps(3);
    j.h.get_by_role_and_label(Role::ListBoxOption, "Fox")
        .click();
    j.h.run_steps(2);
    let text = "Fox placed on Cobalt Gate, Floor";
    assert!(j.h.query_by_role_and_label(Role::Status, text).is_some());
    assert!(!j.h.state().status.text.contains("Fox"));
    j.h.run_steps(8);
    assert!(j.h.query_by_role_and_label(Role::Status, text).is_none());
}

#[test]
fn pk_02_refocusing_with_space_still_down_stays_cloaked() {
    let mut j = Journey::open("PK-02", fixture_vault());
    j.place(FOX_AT, "Fox");
    j.space(true);
    assert!(j.screen().peeking());

    j.h.input_mut().focused = false;
    j.event(Event::WindowFocused(false));
    j.log("window loses focus");
    j.assert_cloaked();
    j.h.input_mut().focused = true;
    j.event(Event::WindowFocused(true));
    j.log("window regains focus");
    j.assert_cloaked();
    // The key is still down, so the system keeps sending repeats.
    j.space(true);
    j.assert_cloaked();
    j.space(false);
    j.space(true);
    assert_eq!(j.value(FOX_AT), "Fox");
}

#[test]
fn pk_03_minimized_or_covered_windows_are_cloaked() {
    type Change = fn(&mut egui::ViewportInfo, bool);
    let cases: [(&str, Change); 2] = [
        ("minimized", |info, on| info.minimized = Some(on)),
        ("occluded", |info, on| info.occluded = Some(on)),
    ];
    let mut j = Journey::open("PK-03", fixture_vault());
    j.place(FOX_AT, "Fox");
    for (name, change) in cases {
        j.space(true);
        assert!(j.screen().peeking());
        j.set_viewport(|info| change(info, true));
        j.h.step();
        j.log(name);
        j.assert_cloaked();
        j.set_viewport(|info| change(info, false));
        j.h.step();
        j.log("visible again, Space still down");
        j.assert_cloaked();
        j.space(false);
    }
}

#[test]
fn pk_04_a_peek_ends_by_itself_after_five_seconds() {
    let mut j = Journey::open("PK-04", fixture_vault());
    j.place(FOX_AT, "Fox");
    j.space(true);
    let started = j.h.ctx.input(|i| i.time);
    while j.screen().peeking() {
        let delay = j.h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(delay <= Duration::from_millis(100), "repaint in {delay:?}");
        j.h.step();
        assert!(j.h.ctx.input(|i| i.time) - started < 6.0);
    }
    let lasted = j.h.ctx.input(|i| i.time) - started;
    println!("  cloaked {lasted:.2} s after Space went down");
    assert!((5.0..5.5).contains(&lasted));
    j.h.run_steps(5);
    j.assert_cloaked();
    j.space(false);
    j.space(true);
    assert!(j.screen().peeking());
}

#[test]
fn pk_05_no_peek_while_the_key_is_derived() {
    let mut j = Journey::open("PK-05", fixture_vault());
    j.place_all(&LAYOUT);
    // Hold the screen in the deriving state for as long as the test needs.
    let (tx, rx) = std::sync::mpsc::channel();
    j.h.state_mut().unlocking = true;
    j.h.state_mut().unlock_rx = Some(rx);
    j.space(true);
    j.assert_cloaked();
    assert!(!j.enabled("Seal"));
    let epoch = j.h.state().unlock_epoch;
    tx.send(BackgroundCryptoResult::V4Unlock {
        epoch,
        kind: SlotKind::Rotunda,
        outcome: Err(envelope_v4::VaultError::Credential),
    })
    .unwrap();
    j.h.run_steps(2);
    j.log("attempt failed, Space still down");
    assert!(!j.screen().peeking());
}

#[test]
fn pk_06_space_never_activates_a_focused_button_and_enter_does() {
    let mut j = Journey::open("PK-06", fixture_vault());
    j.place(FOX_AT, "Fox");
    for label in ["Clear all", FOX_AT, "Use Recovery Code"] {
        j.h.get_by_role_and_label(Role::Button, label).focus();
        j.h.step();
        // egui activates on Space with any modifiers, so every combination is tried.
        for modifiers in [Modifiers::NONE, Modifiers::CTRL, Modifiers::SHIFT] {
            j.h.key_press_modifiers(modifiers, Key::Space);
            j.h.run_steps(2);
        }
        j.log(&format!("Space on {label:?}"));
        assert!(j.h.get_by_role_and_label(Role::Button, label).is_focused());
        assert_eq!(j.screen().placed(), 1);
        assert!(j.screen().chooser.is_none());
        assert_eq!(j.h.state().lock_mode, LockMode::RotundaUnlock);
    }
    j.h.get_by_role_and_label(Role::Button, "Clear all").focus();
    j.h.step();
    j.key(Key::Enter);
    j.log("Enter on \"Clear all\"");
    assert_eq!(j.screen().placed(), 0);
}

#[test]
fn pk_07_auto_lock_while_space_is_held_starts_cloaked_and_empty() {
    let mut j = Journey::open("PK-07", fixture_vault());
    j.place_all(&LAYOUT);
    j.seal();
    j.h.key_down(Key::Space);
    j.h.step();
    j.h.state_mut().last_interaction = Instant::now()
        .checked_sub(AUTO_LOCK_AFTER)
        .expect("uptime over ten minutes");
    j.h.run_steps(2);
    j.log("auto-lock with Space down");
    assert!(!j.h.state().parent_unlocked);
    assert_eq!(j.screen().placed(), 0);
    j.place(FOX_AT, "Fox");
    j.assert_cloaked();
}

#[test]
fn pk_10_two_idle_minutes_clear_the_entry_and_turn_the_chamber() {
    let mut j = Journey::open("PK-10", fixture_vault());
    let mut first_rows = HashSet::from([j.row_labels()[0].clone()]);
    // The direction is random and may repeat, so look for a change over several clears.
    for _ in 0..6 {
        j.place(FOX_AT, "Fox");
        let started = j.h.ctx.input(|i| i.time);
        while j.screen().placed() > 0 {
            j.h.step();
        }
        let waited = j.h.ctx.input(|i| i.time) - started;
        assert!((118.0..=120.5).contains(&waited), "{waited} s");
        j.h.step();
        j.log(&format!("cleared after {waited:.1} idle seconds"));
        assert_eq!(j.value(FOX_AT), "empty");
        first_rows.insert(j.row_labels()[0].clone());
    }
    assert!(first_rows.len() > 1, "the alcove list never turned");
}

fn wrong_layouts() -> [Vec<(&'static str, &'static str)>; 3] {
    let mut wrong_object = LAYOUT.to_vec();
    wrong_object[0].1 = "Key";
    let mut wrong_pedestal = LAYOUT.to_vec();
    wrong_pedestal[0].0 = "Indigo Clock, Altar pedestal";
    let all_wrong = vec![
        ("Amber Arch, Floor pedestal", "Hat"),
        ("Jade Fountain, Altar pedestal", "Sun"),
        ("Teal Mirror, Spire pedestal", "Drum"),
        ("Golden Wheel, Floor pedestal", "Kite"),
    ];
    [wrong_object, wrong_pedestal, all_wrong]
}

#[test]
fn ul_01_ul_07_ul_09_wrong_layouts_look_alike_and_the_third_starts_a_cooldown() {
    let mut j = Journey::open("UL-01, UL-07, UL-09", fixture_vault());
    for (attempt, layout) in (1u32..).zip(wrong_layouts()) {
        j.place_all(&layout);
        j.seal();
        let app = j.h.state();
        assert_eq!(app.failed_unlock_attempts, attempt);
        assert_eq!(app.status.severity, StatusSeverity::Error);
        assert_eq!(j.screen().placed(), 0);
        if attempt < 3 {
            assert_eq!(app.status.text, E_CRED);
            assert!(app.unlock_cooldown_remaining().is_none());
        } else {
            assert_eq!(app.status.text, format!("{E_CRED} Try again in 1 minute."));
        }
    }

    // UL-07
    assert!(label_containing(&j.h, "Try again in "));
    assert!(!j.enabled("Seal"));
    assert!(!j.enabled(FOX_AT));
    j.click(FOX_AT);
    assert!(j.screen().chooser.is_none(), "no placing in a cooldown");

    // UL-09: the cooldown lives in memory only.
    let Journey { h, dir, _data_dir } = j;
    drop(h);
    let mut h = harness();
    h.run_steps(2);
    println!("  restart                     {:?}", h.state().status.text);
    assert!(h.state().unlock_cooldown_remaining().is_none());
    assert_eq!(h.state().failed_unlock_attempts, 0);
    assert_eq!(std::fs::read(vault_path(&dir)).unwrap(), fixture_vault());
}

fn type_recovery_code(j: &mut Journey, code: &str) {
    j.h.get_by_role(Role::PasswordInput).type_text(code);
    j.h.run_steps(2);
    j.key(Key::Enter);
    j.log("type a Recovery Code and press Enter");
}

#[test]
fn ul_02_a_wrong_recovery_code_shares_the_failure_count() {
    let mut j = Journey::open("UL-02", fixture_vault());
    for layout in &wrong_layouts()[..2] {
        j.place_all(layout);
        j.seal();
    }
    assert_eq!(j.h.state().failed_unlock_attempts, 2);
    j.click("Use Recovery Code");

    // A typo is answered from the text alone and does not count.
    type_recovery_code(&mut j, "00000-00000-00000-00000-00000-01");
    assert!(!j.h.state().unlocking);
    assert!(j.h.state().status.text.contains("has a typo"));
    assert_eq!(j.h.state().failed_unlock_attempts, 2);

    j.click("Back to the Rotunda");
    j.click("Use Recovery Code");
    type_recovery_code(&mut j, OTHER_RECOVERY);
    j.finish();
    assert_eq!(j.h.state().failed_unlock_attempts, 3);
    assert_eq!(
        j.h.state().status.text,
        format!("{E_CRED} Try again in 1 minute.")
    );
    j.click("Back to the Rotunda");
    assert!(!j.enabled("Seal"), "the cooldown covers both ways in");
}

#[test]
fn ul_08_a_five_object_vault_needs_five() {
    let mut j = Journey::open("UL-08", &make_vault(ROTUNDA_K5));
    let layout = [
        ("Amber Arch, Floor pedestal", "Key"),
        ("Jade Fountain, Altar pedestal", "Sun"),
        ("Silver Window, Floor pedestal", "Hat"),
        ("Ivory Column, Floor pedestal", "Cat"),
        ("Golden Wheel, Floor pedestal", "Drum"),
    ];
    j.place_all(&layout[..4]);
    assert!(has_label(&j.h, "4 of 5 placed"));
    assert!(!j.enabled("Seal"));
    j.place(layout[4].0, layout[4].1);
    assert!(j.enabled("Seal"));
    j.seal();
    assert!(j.h.state().parent_unlocked);
}

#[test]
fn fb_05_unlock_with_the_keyboard_only() {
    let mut j = Journey::open("FB-05 (unlock half)", fixture_vault());
    for (pedestal, object) in LAYOUT {
        j.tab_to(pedestal);
        j.key(Key::Enter);
        for _ in 0..30 {
            if j.h
                .get_by_role_and_label(Role::ListBoxOption, object)
                .is_focused()
            {
                break;
            }
            j.key(Key::Tab);
        }
        j.key(Key::Enter);
        j.log(&format!("Tab and Enter: {pedestal:?}"));
        assert!(
            j.h.get_by_role_and_label(Role::Button, pedestal)
                .is_focused(),
            "focus returns to the row"
        );
    }
    j.space(true);
    assert_eq!(j.value(FOX_AT), "Fox");
    j.space(false);
    j.tab_to("Seal");
    j.key(Key::Enter);
    j.finish();
    assert!(j.h.state().parent_unlocked);
}

#[test]
fn arrow_keys_stay_in_the_group_and_escape_closes_the_list() {
    let mut j = Journey::open("arrows and Escape", fixture_vault());
    let rows = ["Floor", "Altar", "Spire"].map(|tier| format!("Cobalt Gate, {tier} pedestal"));
    let focused =
        |j: &Journey, label: &str| j.h.get_by_role_and_label(Role::Button, label).is_focused();
    j.h.get_by_role_and_label(Role::Button, &rows[0]).focus();
    j.h.step();
    for (key, expected) in [
        (Key::ArrowUp, 0),
        (Key::ArrowDown, 1),
        (Key::ArrowDown, 2),
        (Key::ArrowDown, 2),
        (Key::ArrowUp, 1),
    ] {
        j.key(key);
        assert!(focused(&j, &rows[expected]), "{key:?} -> {expected}");
    }

    j.key(Key::Enter);
    let object = |j: &Journey| {
        j.h.query_all_by_role(Role::ListBoxOption)
            .position(|node| node.is_focused())
    };
    let start = object(&j).expect("an object has focus");
    j.key(Key::ArrowRight);
    assert_eq!(object(&j), Some(start + 1));
    j.key(Key::ArrowDown);
    assert_eq!(object(&j), Some(start + 7));
    j.key(Key::Escape);
    assert!(j.screen().chooser.is_none());
    assert!(focused(&j, &rows[1]), "focus returns to the row");
}

#[test]
fn fb_06_the_accesskit_tree_has_every_row_option_and_the_live_status() {
    let mut j = Journey::open("FB-06", fixture_vault());
    let rows = j.row_labels();
    assert_eq!(rows.len(), 36);
    assert_eq!(rows.iter().collect::<HashSet<_>>().len(), 36);
    for alcove in rotunda::ALCOVES {
        let group = j.h.get_by_role_and_label(Role::Group, alcove);
        let labels: Vec<_> = group
            .query_all_by_role(Role::Button)
            .filter_map(|node| node.accesskit_node().label())
            .collect();
        let expected = rotunda::TIERS.map(|tier| format!("{alcove}, {tier} pedestal"));
        assert_eq!(labels, expected);
    }
    let progress = |j: &Journey, text: &str| {
        let status = j.h.get_by_role_and_label(Role::Status, text);
        assert_eq!(
            status.accesskit_node().live(),
            egui::accesskit::Live::Polite
        );
    };
    progress(&j, "0 of 4 placed");
    j.place(FOX_AT, "Fox");
    progress(&j, "1 of 4 placed");

    let mut orders = HashSet::new();
    for _ in 0..3 {
        j.h.get_by_role_and_label(Role::Button, FOX_AT).click();
        j.h.run_steps(3);
        let list = j.h.get_by_role(Role::ListBox);
        let options: Vec<_> = list
            .query_all_by_role(Role::ListBoxOption)
            .map(|node| {
                let node = node.accesskit_node();
                (node.label().unwrap(), node.is_disabled())
            })
            .collect();
        let labels: HashSet<_> = options.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(options.len(), 30);
        assert_eq!(labels, story::CATALOG.iter().map(|(_, l)| *l).collect());
        let used: Vec<_> = options.iter().filter(|(_, disabled)| *disabled).collect();
        assert_eq!(used, [&("Fox".to_owned(), true)]);
        orders.insert(options);
        j.click("Cancel");
    }
    assert_eq!(orders.len(), 3, "reshuffled every time it opens");

    j.h.get_by_role_and_label(Role::Button, FOX_AT).click();
    j.h.run_steps(3);
    j.click("Clear this pedestal");
    progress(&j, "0 of 4 placed");
    for label in ["Seal", "Clear all"] {
        assert!(!j.enabled(label), "{label}");
    }
    assert!(j.enabled("Use Recovery Code"));
}

#[test]
fn a_result_from_a_screen_that_was_left_is_dropped() {
    let mut j = Journey::open("stale result", fixture_vault());
    j.place_all(&LAYOUT);
    j.h.get_by_role_and_label(Role::Button, "Seal").click();
    j.h.run_steps(3);
    // Whether or not the job has finished, replace its result with one from before a lock.
    let (tx, rx) = std::sync::mpsc::channel();
    let epoch = j.h.state().unlock_epoch;
    j.h.state_mut().lock_parent();
    j.h.state_mut().unlocking = true;
    j.h.state_mut().unlock_rx = Some(rx);
    let outcome = io::open_v4(fixture_vault(), SlotKind::Rotunda, TEST_ROTUNDA);
    assert!(outcome.is_ok());
    tx.send(BackgroundCryptoResult::V4Unlock {
        epoch,
        kind: SlotKind::Rotunda,
        outcome,
    })
    .unwrap();
    j.h.run_steps(2);
    j.log("result from an older epoch arrives");
    let app = j.h.state();
    assert!(!app.parent_unlocked && app.session.is_none() && !app.unlocking);
    assert_eq!(app.failed_unlock_attempts, 0);
}

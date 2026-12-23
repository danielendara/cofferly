//! Journeys through the 3D view. There is no adapter here, so nothing is drawn, but the
//! pointer, the keys and the rows beside the chamber are the real ones.
use super::*;
use crate::rotunda::{Camera, ChamberRenderer, PedestalId, Viewport};
use egui::{PointerButton, Pos2, Rect};

const TURN: [&str; 2] = ["Turn left", "Turn right"];

fn open(name: &str) -> Journey {
    let mut j = Journey::open(name, fixture_vault());
    assert!(!has_label(&j.h, "List view"), "no adapter, no choice");
    j.h.state_mut().chamber = Some(ChamberRenderer::without_adapter());
    j.h.run_steps(3);
    j
}

fn at(index: u8) -> PedestalId {
    PedestalId::new(index).unwrap()
}

fn row(at: PedestalId) -> String {
    format!("{} pedestal", at.name())
}

fn canvas(j: &Journey) -> Rect {
    j.h.get_by_role_and_label(Role::Image, "Rotunda chamber")
        .rect()
}

/// Where `target`'s top is on screen in the direction the screen looks now.
fn on_screen(j: &Journey, target: PedestalId) -> Option<Pos2> {
    let rect = canvas(j);
    let camera: Camera = j.screen().camera_for(rect.size());
    let camera = Camera::new(
        camera.yaw(),
        camera.pitch(),
        Viewport {
            min: rect.min.into(),
            size: rect.size().into(),
        },
    );
    let point = Pos2::from(camera.project(target.top_centre())?);
    rect.shrink(8.0).contains(point).then_some(point)
}

fn button(j: &mut Journey, pos: Pos2, pressed: bool) {
    j.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click_at(j: &mut Journey, pos: Pos2) {
    j.event(Event::PointerMoved(pos));
    button(j, pos, true);
    button(j, pos, false);
    j.h.run_steps(3);
}

/// Turns by keyboard until `target`'s alcove is selected, and lets the turn finish.
fn face(j: &mut Journey, target: PedestalId) {
    for _ in 0..12 {
        if j.screen().selected().alcove() == target.alcove() {
            j.h.run_steps(30);
            return;
        }
        j.key(Key::ArrowRight);
    }
    panic!("never faced {}", target.name());
}

fn choose(j: &mut Journey, object: &str) {
    j.h.get_by_role_and_label(Role::ListBoxOption, object)
        .click();
    j.h.run_steps(3);
}

#[test]
fn ct_5_clicking_in_the_chamber_seals_the_golden_canonical_and_unlocks() {
    let mut j = open("CT-5");
    take_last_sealed();
    for (index, object) in [(35, "Map"), (3, "Fox"), (20, "Acorn"), (11, "Lantern")] {
        face(&mut j, at(index));
        let pointer = on_screen(&j, at(index)).expect("a faced pedestal is in view");
        click_at(&mut j, pointer);
        assert_eq!(j.screen().chooser, Some(at(index)));
        choose(&mut j, object);
        assert_eq!(j.value(&row(at(index))), "filled");
        j.log(&format!("clicked {:?} in the chamber", at(index).name()));
    }
    j.seal();
    assert!(j.h.state().parent_unlocked, "{}", j.h.state().status.text);
    assert_eq!(take_last_sealed().as_deref(), Some(GOLDEN_V4_ROTUNDA));
}

#[test]
fn a_hidden_rear_pedestal_is_reached_by_its_row_and_by_the_list() {
    let mut j = open("rear pedestals");
    face(&mut j, at(3));
    j.place(&row(at(3)), "Fox");
    j.place(&row(at(4)), "Sun");

    // The Spire is behind the Altar's object: a click there opens the Altar.
    let pointer = on_screen(&j, at(5)).unwrap();
    click_at(&mut j, pointer);
    assert_eq!(j.screen().chooser, Some(at(4)));
    j.key(Key::Escape);
    assert_eq!(j.screen().placed(), 2);

    // Focus is back on the Altar's row; Down and Enter reach the Spire.
    j.key(Key::ArrowDown);
    j.key(Key::Enter);
    assert_eq!(j.screen().chooser, Some(at(5)));
    choose(&mut j, "Map");
    assert_eq!(j.value(&row(at(5))), "filled");

    // The list shows the same entry and every row.
    j.click("List view");
    assert_eq!(j.row_labels().len(), 36);
    assert_eq!(j.value(&row(at(5))), "filled");
    j.click("3D view");
    assert_eq!(j.row_labels().len(), 3);
}

#[test]
fn empty_space_selects_nothing_and_a_drag_turns_without_clicking() {
    let mut j = open("drag");
    face(&mut j, at(0));
    let rect = canvas(&j);
    // The ceiling.
    click_at(&mut j, rect.center_top() + egui::vec2(0.0, 6.0));
    assert_eq!(j.screen().chooser, None);

    let before = j.screen().camera_for(rect.size()).yaw();
    let from = on_screen(&j, at(0)).unwrap();
    j.event(Event::PointerMoved(from));
    button(&mut j, from, true);
    for step in [20.0, 60.0, 120.0] {
        j.event(Event::PointerMoved(from + egui::vec2(step, 0.0)));
    }
    button(&mut j, from + egui::vec2(120.0, 0.0), false);
    j.h.run_steps(3);
    let turned = j.screen().camera_for(rect.size()).yaw() - before;
    assert!((turned.to_degrees() - 30.0).abs() < 0.5, "{turned}");
    assert_eq!(j.screen().chooser, None);
    assert_eq!(j.screen().selected().alcove(), 1);
}

#[test]
fn keys_and_buttons_turn_the_chamber_and_focus_follows() {
    let mut j = open("turning");
    let start = j.screen().selected();
    let next = |from: PedestalId, by: u8| (from.alcove() + by) % 12;
    // Alcove numbers grow to the left as seen from inside.
    j.click(TURN[0]);
    assert_eq!(j.screen().selected().alcove(), next(start, 1));
    j.click(TURN[1]);
    assert_eq!(j.screen().selected(), start);

    let label = row(start);
    j.tab_to(&label);
    j.key(Key::ArrowLeft);
    let faced = j.screen().selected();
    assert_eq!(faced.alcove(), next(start, 1));
    let label = row(faced);
    let node = j.h.get_by_role_and_label(Role::Button, &label);
    assert!(node.is_focused());
    j.key(Key::Home);
    assert_eq!(j.screen().selected(), start);
}

#[test]
fn a_renderer_failure_shows_the_list_and_keeps_the_entry() {
    let mut j = open("renderer failure");
    let first = j.screen().selected();
    j.place(&row(first), "Fox");
    j.h.state().chamber.as_ref().unwrap().fail_for_test();
    j.h.run_steps(2);
    assert_eq!(j.row_labels().len(), 36);
    assert_eq!(j.value(&row(first)), "filled");
    assert!(!has_label(&j.h, "3D view"));
}

#[test]
fn the_view_button_is_first_in_tab_order() {
    let mut j = open("tab order");
    j.key(Key::Tab);
    let node = j.h.get_by_role_and_label(Role::Button, "List view");
    assert!(node.is_focused());
}

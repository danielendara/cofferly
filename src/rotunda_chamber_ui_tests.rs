//! Journeys through the chamber, in 2.5D and in 3D. There is no adapter here: the 2.5D view
//! is drawn for real, the 3D one is not, and the pointer, the keys and the rows beside the
//! chamber are the real ones in both.
use super::*;
use crate::rotunda::{Camera, ChamberRenderer, PedestalId, View, Viewport};
use eframe::egui_wgpu::wgpu::DeviceType;
use egui::{PointerButton, Pos2, Rect};

const TURN: [&str; 2] = ["Turn left", "Turn right"];

/// The app as it starts in a test: no render state, so the 2.5D view.
fn open_painter(name: &str) -> Journey {
    let mut j = Journey::open_with(name, fixture_vault(), chamber_harness);
    j.h.run_steps(3);
    j
}

/// As on a computer with a graphics adapter. egui_kittest turns animation off, which counts
/// as reduced motion, so it is turned back on.
fn open(name: &str) -> Journey {
    let mut j = open_painter(name);
    j.h.ctx.all_styles_mut(|style| style.animation_time = 0.1);
    let app = j.h.state_mut();
    app.adapter = Some(DeviceType::DiscreteGpu);
    app.chamber = Some(ChamberRenderer::without_adapter());
    j.h.run_steps(3);
    assert_eq!(shown(&j), View::Chamber);
    j
}

/// What the last frame put in the chamber: the 3D view's paint callback, or the 2.5D view's
/// shapes, or neither on the list.
fn shown(j: &Journey) -> View {
    fn walk(shape: &egui::Shape, floor: &mut bool, callback: &mut bool) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, floor, callback)),
            egui::Shape::Callback(_) => *callback = true,
            egui::Shape::Path(path) => *floor |= path.fill == crate::theme::CHAMBER_FLOOR,
            _ => {}
        }
    }
    let (mut floor, mut callback) = (false, false);
    for clipped in &j.h.output().shapes {
        walk(&clipped.shape, &mut floor, &mut callback);
    }
    match (floor, callback) {
        (false, true) => View::Chamber,
        (true, false) => View::Painter,
        (false, false) => View::List,
        (true, true) => panic!("both views were drawn"),
    }
}

/// How many times each texture was drawn as a mesh in the last frame.
fn drawn_with(j: &Journey, texture: egui::TextureId) -> usize {
    fn walk(shape: &egui::Shape, texture: egui::TextureId) -> usize {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().map(|s| walk(s, texture)).sum(),
            egui::Shape::Mesh(mesh) => usize::from(mesh.texture_id == texture),
            _ => 0,
        }
    }
    j.h.output()
        .shapes
        .iter()
        .map(|clipped| walk(&clipped.shape, texture))
        .sum()
}

fn capsules(j: &Journey) -> usize {
    drawn_with(j, j.h.state().capsule_texture.as_ref().unwrap().id())
}

/// Places one object of the golden layout by clicking its pedestal in the chamber.
fn place_by_pointer(j: &mut Journey, index: u8, object: &str) {
    face(j, at(index));
    let pointer = on_screen(j, at(index)).expect("a faced pedestal is in view");
    click_at(j, pointer);
    assert_eq!(j.screen().chooser, Some(at(index)));
    choose(j, object);
    assert_eq!(j.value(&row(at(index))), "filled");
    j.log(&format!("clicked {:?} in the chamber", at(index).name()));
}

/// The golden layout as `(pedestal index, object)`.
const BY_INDEX: [(u8, &str); 4] = [(35, "Map"), (3, "Fox"), (20, "Acorn"), (11, "Lantern")];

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
fn ct_4_painter_clicks_seal_the_golden_canonical_and_unlock() {
    let mut j = open_painter("CT-4");
    assert_eq!(shown(&j), View::Painter);
    take_last_sealed();
    for (index, object) in BY_INDEX {
        place_by_pointer(&mut j, index, object);
    }
    j.seal();
    assert!(j.h.state().parent_unlocked, "{}", j.h.state().status.text);
    assert_eq!(take_last_sealed().as_deref(), Some(GOLDEN_V4_ROTUNDA));
}

#[test]
fn ct_5_clicking_in_the_chamber_seals_the_golden_canonical_and_unlocks() {
    let mut j = open("CT-5");
    take_last_sealed();
    for (index, object) in BY_INDEX {
        place_by_pointer(&mut j, index, object);
    }
    j.seal();
    assert!(j.h.state().parent_unlocked, "{}", j.h.state().status.text);
    assert_eq!(take_last_sealed().as_deref(), Some(GOLDEN_V4_ROTUNDA));
}

#[test]
fn fb_02_without_a_render_state_the_painter_is_shown_with_a_list_toggle() {
    let mut j = open_painter("FB-02");
    assert_eq!(j.h.state().adapter, None);
    assert!(j.h.state().chamber.is_none());
    assert_eq!(shown(&j), View::Painter);
    j.key(Key::Tab);
    assert!(j
        .h
        .get_by_role_and_label(Role::Button, "List view")
        .is_focused());
    j.click("List view");
    assert_eq!(shown(&j), View::List);
    assert_eq!(j.row_labels().len(), 36);
    j.click("Chamber view");
    assert_eq!(shown(&j), View::Painter);
}

#[test]
fn fb_03_a_cpu_adapter_gets_the_painter_unless_3d_is_forced() {
    let mut j = open("FB-03");
    j.h.state_mut().adapter = Some(DeviceType::Cpu);
    j.h.run_steps(2);
    assert_eq!(shown(&j), View::Painter);
    j.h.state_mut().forced_view = Some(View::Chamber);
    j.h.run_steps(2);
    assert_eq!(shown(&j), View::Chamber);
}

#[test]
fn a_forced_painter_or_list_beats_the_adapter() {
    let mut j = open("forced");
    j.h.state_mut().forced_view = Some(View::Painter);
    j.h.run_steps(2);
    assert_eq!(shown(&j), View::Painter);
    j.h.state_mut().forced_view = Some(View::List);
    j.h.run_steps(2);
    assert_eq!(shown(&j), View::List);
    assert_eq!(j.row_labels().len(), 36);
    assert!(!has_label(&j.h, "3D view") && !has_label(&j.h, "List view"));
}

/// Places the golden layout, running `midway` after two objects, and returns what was sealed.
fn seal_golden(name: &str, midway: impl FnOnce(&mut Journey)) -> String {
    let mut j = open(name);
    take_last_sealed();
    let [first, second] = [&BY_INDEX[..2], &BY_INDEX[2..]];
    for &(index, object) in first {
        place_by_pointer(&mut j, index, object);
    }
    midway(&mut j);
    assert_eq!(j.screen().placed(), 2, "the entry is kept");
    for &(index, object) in second {
        place_by_pointer(&mut j, index, object);
    }
    j.seal();
    assert!(j.h.state().parent_unlocked, "{}", j.h.state().status.text);
    take_last_sealed().expect("sealed once")
}

#[test]
fn fb_04_forced_render_failure_switches_to_the_painter_on_the_next_frame() {
    let mut j = open("FB-04");
    place_by_pointer(&mut j, 3, "Fox");
    face(&mut j, at(3));
    j.log("3D view before the failure");
    j.h.state().chamber.as_ref().unwrap().fail_for_test();
    j.h.step();
    j.log("forced RenderHealth failure; next frame");
    assert_eq!(shown(&j), View::Painter);
    assert_eq!(j.screen().placed(), 1);
    assert_eq!(j.value(&row(at(3))), "filled");
    assert_eq!(capsules(&j), 1, "the placement is drawn, cloaked");
    assert!(!has_label(&j.h, "3D view"));
}

#[test]
fn forced_renderer_failure_mid_entry_preserves_entry_and_canonical() {
    let undisturbed = seal_golden("no failure", |_| {});
    let failed = seal_golden("forced failure mid-entry", |j| {
        assert_eq!(shown(j), View::Chamber);
        j.h.state().chamber.as_ref().unwrap().fail_for_test();
        j.h.step();
        j.log("forced RenderHealth failure; next frame");
        assert_eq!(shown(j), View::Painter);
        for &(index, _) in &BY_INDEX[..2] {
            face(j, at(index));
            assert_eq!(j.value(&row(at(index))), "filled");
        }
    });
    assert_eq!(undisturbed, GOLDEN_V4_ROTUNDA);
    assert_eq!(failed, undisturbed);
}

#[test]
fn switching_between_all_three_views_keeps_the_entry_and_canonical() {
    let sealed = seal_golden("view switching", |j| {
        j.click("List view");
        assert_eq!(shown(j), View::List);
        assert_eq!(j.screen().placed(), 2);
        j.click("3D view");
        j.h.state_mut().simple_view = true;
        j.h.run_steps(2);
        assert_eq!(shown(j), View::Painter);
    });
    assert_eq!(sealed, GOLDEN_V4_ROTUNDA);
}

#[test]
fn reduced_motion_gets_the_painter() {
    let mut j = open("reduced motion");
    j.h.ctx.all_styles_mut(|style| style.animation_time = 0.0);
    j.h.run_steps(2);
    assert_eq!(shown(&j), View::Painter);
}

#[test]
fn the_painter_draws_objects_only_while_peeking() {
    let mut j = open_painter("painter cloak");
    let first = j.screen().selected();
    j.place(&row(first), "Fox");
    let fox = j.h.state().story_icon_textures["fox"].id();
    assert_eq!((capsules(&j), drawn_with(&j, fox)), (1, 0));
    j.space(true);
    assert_eq!((capsules(&j), drawn_with(&j, fox)), (0, 1));
    j.space(false);
    assert_eq!((capsules(&j), drawn_with(&j, fox)), (1, 0));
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
fn the_view_button_is_first_in_tab_order() {
    let mut j = open("tab order");
    j.key(Key::Tab);
    let node = j.h.get_by_role_and_label(Role::Button, "List view");
    assert!(node.is_focused());
}

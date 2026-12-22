use super::*;
use crate::envelope_v4::tests::{TEST_KDF, TEST_RECOVERY, TEST_ROTUNDA};
use crate::envelope_v4::V4Session;
use std::collections::HashSet;

const IDLE: PeekInput = PeekInput {
    entry_active: true,
    space_down: false,
    space_pressed: false,
    space_released: false,
    button_down: false,
    focused: true,
    visible: true,
};
const PRESS: PeekInput = PeekInput {
    space_down: true,
    space_pressed: true,
    ..IDLE
};
const HOLD: PeekInput = PeekInput {
    space_down: true,
    ..IDLE
};
const RELEASE: PeekInput = PeekInput {
    space_released: true,
    ..IDLE
};
const BLUR: PeekInput = PeekInput {
    focused: false,
    ..IDLE
};

/// A peek that has already seen Space up.
fn ready() -> Peek {
    let mut peek = Peek::default();
    assert!(!peek.update(IDLE, 0.0));
    peek
}

fn screen_with_placements() -> RotundaUnlock {
    let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
    let vault = V4Session::create(TEST_ROTUNDA, &code, TEST_KDF)
        .unwrap()
        .seal(b"{}")
        .unwrap();
    let mut screen = RotundaUnlock::for_vault(&vault).unwrap();
    assert_eq!(screen.k(), 4);
    for (at, id) in [(3, "fox"), (11, "lantern")] {
        let (at, id) = (PedestalId::new(at).unwrap(), ObjectId::from_id(id).unwrap());
        screen.entry.place(at, id).unwrap();
    }
    screen
}

#[test]
fn pk_01_peek_follows_space_and_the_button_in_the_same_frame() {
    let mut peek = ready();
    assert!(peek.update(PRESS, 1.0));
    assert!(!peek.update(RELEASE, 1.1));
    let button = PeekInput {
        button_down: true,
        ..IDLE
    };
    assert!(peek.update(button, 1.2));
    assert!(!peek.update(IDLE, 1.3));
}

#[test]
fn pk_02_a_blur_latches_until_space_is_released_in_front_of_us() {
    let mut peek = ready();
    assert!(peek.update(PRESS, 1.0));
    assert!(!peek.update(BLUR, 1.1));
    // Back in focus: egui has forgotten the key, then a key repeat looks like a press.
    assert!(!peek.update(IDLE, 1.2));
    assert!(!peek.update(PRESS, 1.3));
    assert!(!peek.update(HOLD, 1.4));
    assert!(!peek.update(RELEASE, 1.5));
    assert!(peek.update(PRESS, 1.6));
}

#[test]
fn pk_02_a_release_reported_together_with_the_blur_does_not_unlatch() {
    let mut peek = ready();
    assert!(peek.update(PRESS, 1.0));
    let both = PeekInput {
        space_released: true,
        ..BLUR
    };
    assert!(!peek.update(both, 1.1));
    assert!(!peek.update(IDLE, 1.2));
    assert!(!peek.update(PRESS, 1.3));
}

#[test]
fn a_blur_without_space_does_not_cost_the_next_peek() {
    let mut peek = ready();
    assert!(!peek.update(BLUR, 1.0));
    assert!(!peek.update(IDLE, 1.1));
    assert!(peek.update(PRESS, 1.2));
}

#[test]
fn pk_03_pk_05_hidden_or_inactive_screens_cloak_and_latch() {
    for blocked in [
        PeekInput {
            visible: false,
            ..HOLD
        },
        PeekInput {
            entry_active: false,
            ..HOLD
        },
    ] {
        let mut peek = ready();
        assert!(peek.update(PRESS, 1.0));
        assert!(!peek.update(blocked, 1.1));
        assert!(!peek.update(HOLD, 1.2), "latched while still held");
        assert!(!peek.update(RELEASE, 1.3));
        assert!(peek.update(PRESS, 1.4));
    }
}

#[test]
fn pk_04_a_peek_ends_after_five_seconds_and_latches() {
    let mut peek = ready();
    assert!(peek.update(PRESS, 10.0));
    assert!(peek.update(HOLD, 14.9));
    assert!(!peek.update(HOLD, 15.0));
    assert!(!peek.update(HOLD, 15.1));
    assert!(!peek.update(RELEASE, 15.2));
    assert!(peek.update(PRESS, 15.3));
}

#[test]
fn pk_07_a_new_screen_does_not_peek_while_space_is_already_held() {
    let mut peek = Peek::default();
    assert!(!peek.update(HOLD, 0.0));
    assert!(!peek.update(RELEASE, 0.1));
    assert!(peek.update(PRESS, 0.2));
}

#[test]
fn pk_09_row_values_name_the_object_only_while_peeking() {
    let mut screen = screen_with_placements();
    let [filled, empty] = [3, 4].map(|at| PedestalId::new(at).unwrap());
    assert_eq!(screen.row_value(filled), "filled");
    assert_eq!(screen.row_value(empty), "empty");
    screen.peeking = true;
    assert_eq!(screen.row_value(filled), "Fox");
    assert_eq!(screen.row_value(empty), "empty");
}

#[test]
fn pk_10_idle_expiry_ignores_the_event_that_ends_the_gap() {
    let mut screen = screen_with_placements();
    assert!(!screen.idle_expired(0.0, true));
    assert!(!screen.idle_expired(119.0, true));
    assert!(!screen.idle_expired(238.9, false));
    assert!(screen.idle_expired(239.0, true));

    screen.restart();
    assert_eq!(screen.placed(), 0);
    assert!(!screen.idle_expired(1000.0, false), "nothing to clear");
}

#[test]
fn restarts_turn_the_alcove_list_without_splitting_or_losing_a_group() {
    let mut screen = screen_with_placements();
    let mut first_alcoves = HashSet::new();
    let mut turns = HashSet::new();
    for _ in 0..200 {
        screen.restart();
        turns.insert(screen.turn);
        let groups = screen.alcoves();
        let start = groups[0][0].alcove();
        first_alcoves.insert(start);
        for (offset, group) in (0u8..).zip(&groups) {
            for (tier, at) in (0u8..).zip(group) {
                assert_eq!((at.alcove(), at.tier()), ((start + offset) % 12, tier));
            }
        }
        assert_eq!(groups.len(), 12);
    }
    assert!(turns.len() > 150, "{} different turns", turns.len());
    assert_eq!(first_alcoves.len(), 12);

    screen.turn = 0;
    assert_eq!(screen.alcoves()[0][0].alcove(), 0);
    screen.turn = u16::MAX;
    assert_eq!(screen.alcoves()[0][0].alcove(), 11);
}

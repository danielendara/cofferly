//! The version 4 unlock screen's state: layout entry, hold-to-peek, presentation order and
//! the idle clear. `views.rs` draws it.
//!
//! Placements are cloaked unless the parent is peeking, and nothing here writes a layout to
//! the status line, to disk or to a log.

use eframe::egui;
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::random_bytes;
use crate::data::AppData;
use crate::envelope_v4::{rotunda_k, SlotKind, V4Session, VaultError};
use crate::recovery_code::RecoveryCode;
use crate::rotunda::{
    painter_shapes, pedestal_at, select_view, Camera, ChamberFrame, Marks, ObjectId, PedestalId,
    RotundaEntry, View, Viewport, ALCOVES,
};
use crate::{
    format_cooldown, io, story, BackgroundCryptoResult, CofferlyApp, LockMode, PendingRestore,
};

pub(crate) const RESTORE_LAYOUT_PROMPT: &str = "Place the objects for this backup.";
/// Longest single peek, in seconds.
pub(crate) const PEEK_MAX: f64 = 5.0;
/// Seconds without input after which a half-finished entry is wiped.
pub(crate) const ENTRY_IDLE_CLEAR: f64 = 120.0;
/// How long a placement announcement stays in the accessibility tree.
const ANNOUNCEMENT_SECONDS: f64 = 1.0;
/// Longer than any typed code, so typing never reallocates and leaves a copy.
pub(crate) const RECOVERY_INPUT_CHARS: usize = 64;
/// Columns of the object list; up and down move by this many.
pub(crate) const OBJECT_COLUMNS: usize = 6;

/// What must be seen before the next peek may start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Latch {
    Open,
    /// Space and the button must both be up.
    #[default]
    UntilUp,
    /// Space must be released in front of us. egui forgets held keys when the window loses
    /// focus, so after that "not down" does not mean "up", and a key repeat looks like a
    /// new press.
    UntilSpaceRelease,
}

/// One frame of input to [`Peek::update`].
#[derive(Clone, Copy, Debug)]
struct PeekInput {
    entry_active: bool,
    space_down: bool,
    /// A Space press or release event arrived this frame.
    space_pressed: bool,
    space_released: bool,
    button_down: bool,
    focused: bool,
    /// Neither minimized nor fully covered.
    visible: bool,
}

/// Hold-to-peek. A new one stays cloaked until Space and the button have been seen up.
#[derive(Debug, Default)]
struct Peek {
    since: Option<f64>,
    latch: Latch,
    space_was_down: bool,
}

impl Peek {
    /// Whether placements are shown this frame. `now` is in seconds.
    fn update(&mut self, input: PeekInput, now: f64) -> bool {
        let space_seen = self.space_was_down || input.space_down || input.space_pressed;
        let held = input.space_down || input.button_down;
        self.space_was_down = input.space_down;

        if !input.focused {
            if space_seen {
                self.interrupt(Latch::UntilSpaceRelease);
            } else {
                self.interrupt(Latch::UntilUp);
            }
            return false;
        }
        if self.latch == Latch::UntilSpaceRelease && input.space_released {
            self.latch = Latch::UntilUp;
        }
        if !held {
            self.since = None;
            if self.latch == Latch::UntilUp {
                self.latch = Latch::Open;
            }
            return false;
        }
        if !input.entry_active || !input.visible {
            self.interrupt(Latch::UntilUp);
        }
        if self.latch != Latch::Open {
            return false;
        }
        if now - *self.since.get_or_insert(now) >= PEEK_MAX {
            self.interrupt(Latch::UntilUp);
            return false;
        }
        true
    }

    fn interrupt(&mut self, latch: Latch) {
        self.since = None;
        self.latch = self.latch.max(latch);
    }
}

/// How long the chamber takes to turn by one alcove, in seconds.
const TURN_SECONDS: f32 = 0.15;

/// Which way the 3D view looks, and the pedestal its rows and keys refer to.
struct ChamberView {
    /// Where this attempt started; Home returns to it.
    start: f32,
    yaw: f32,
    pitch: f32,
    /// Whether the last change is animated. Dragging follows the pointer at once.
    eased: bool,
    selected: PedestalId,
    /// The camera of the last frame, which is the one a click was aimed with.
    drawn: Option<Camera>,
}

impl ChamberView {
    fn new(start: f32) -> Self {
        let mut view = Self {
            start,
            yaw: start,
            pitch: 0.0,
            eased: false,
            selected: PedestalId::FIRST,
            drawn: None,
        };
        view.select_faced();
        view
    }

    /// Selects the faced alcove's pedestal on the tier that is already selected.
    fn select_faced(&mut self) {
        let tier = self.selected.tier();
        let towards = |at: PedestalId| (at.azimuth() - self.yaw).cos();
        if let Some(faced) = PedestalId::all()
            .filter(|at| at.tier() == tier)
            .max_by(|a, b| towards(*a).total_cmp(&towards(*b)))
        {
            self.selected = faced;
        }
    }

    fn look(&mut self, camera: Camera, eased: bool) {
        (self.yaw, self.pitch, self.eased) = (camera.yaw(), camera.pitch(), eased);
        self.select_faced();
    }

    fn camera(&self, viewport: Viewport) -> Camera {
        Camera::new(self.yaw, self.pitch, viewport)
    }
}

/// Where keyboard focus goes when the target is next drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusTarget {
    Row(PedestalId),
    Object(&'static str),
    RecoveryCode,
}

pub(crate) struct RotundaUnlock {
    k: u8,
    entry: RotundaEntry,
    /// Where the chamber faces, as a fraction of a full turn out of 65536. Presentation
    /// only: it rotates the alcove list and never reaches the key.
    turn: u16,
    /// Object list order, reshuffled each time it opens.
    pub(crate) wheel: Vec<&'static str>,
    /// The pedestal whose object list is open.
    pub(crate) chooser: Option<PedestalId>,
    pub(crate) recovery_input: Zeroizing<String>,
    pub(crate) focus_next: Option<FocusTarget>,
    chamber: ChamberView,
    peek: Peek,
    peeking: bool,
    /// Text for screen readers, and when it was first shown.
    announcement: Option<(Zeroizing<String>, Option<f64>)>,
    last_input: Option<f64>,
}

impl RotundaUnlock {
    /// Reads the placement count from the vault's header; nothing else is trusted yet.
    pub(crate) fn for_vault(vault: &[u8]) -> Result<Self, VaultError> {
        Self::new(rotunda_k(vault)?).map_err(|_| VaultError::Format)
    }

    /// An empty entry for a layout of `k` objects.
    pub(crate) fn new(k: u8) -> Result<Self, String> {
        let mut screen = Self {
            k,
            entry: RotundaEntry::new(k)?,
            turn: 0,
            wheel: story::CATALOG.iter().map(|(id, _)| *id).collect(),
            chooser: None,
            recovery_input: Zeroizing::new(String::new()),
            focus_next: None,
            chamber: ChamberView::new(0.0),
            peek: Peek::default(),
            peeking: false,
            announcement: None,
            last_input: None,
        };
        screen.restart();
        Ok(screen)
    }

    /// Wipes everything entered and turns the chamber to a new random direction.
    fn restart(&mut self) {
        self.entry.clear_all();
        self.chooser = None;
        self.focus_next = None;
        self.announcement = None;
        self.peeking = false;
        self.recovery_input.zeroize();
        self.recovery_input.reserve(RECOVERY_INPUT_CHARS * 4);
        // Presentation only, so a failed random source keeps the previous direction.
        if let Ok(bytes) = random_bytes() {
            self.turn = u16::from_le_bytes(bytes);
        }
        self.face(self.turn);
    }

    /// Turns the chamber to a fraction of a full turn out of 65536.
    pub(crate) fn face(&mut self, turn: u16) {
        self.turn = turn;
        self.chamber = ChamberView::new(f32::from(turn) / 65_536.0 * std::f32::consts::TAU);
    }

    /// The pedestal that the 3D view's rows and keys refer to.
    pub(crate) fn selected(&self) -> PedestalId {
        self.chamber.selected
    }

    pub(crate) fn drag_chamber(&mut self, delta: egui::Vec2) {
        let camera = self.chamber.camera(NO_VIEWPORT).dragged(delta.into());
        self.chamber.look(camera, false);
    }

    /// Turns by whole alcoves: right on screen when positive.
    pub(crate) fn turn_chamber(&mut self, alcoves_right: i8) {
        // Alcove numbers grow to the left as seen from inside.
        let camera = self.chamber.camera(NO_VIEWPORT).turned(-alcoves_right);
        self.chamber.look(camera, true);
    }

    /// The camera for this frame. Remembers it, because the next click is aimed with it.
    pub(crate) fn aim_chamber(&mut self, ctx: &egui::Context, rect: egui::Rect) -> Camera {
        let view = &mut self.chamber;
        let reduced_motion = ctx.global_style().animation_time == 0.0;
        let seconds = if view.eased && !reduced_motion {
            TURN_SECONDS
        } else {
            0.0
        };
        let yaw = ctx.animate_value_with_time(egui::Id::unique("rotunda_yaw"), view.yaw, seconds);
        let viewport = Viewport {
            min: rect.min.into(),
            size: rect.size().into(),
        };
        let camera = Camera::new(yaw, view.pitch, viewport);
        view.drawn = Some(camera);
        camera
    }

    /// The current direction in a view of `size`, for measuring.
    pub(crate) fn camera_for(&self, size: egui::Vec2) -> Camera {
        self.chamber.camera(Viewport {
            min: [0.0; 2],
            size: size.into(),
        })
    }

    /// The pedestal under `pointer` as last drawn.
    pub(crate) fn pedestal_under(&self, pointer: egui::Pos2) -> Option<PedestalId> {
        pedestal_at(self.chamber.drawn.as_ref()?, pointer.into(), &self.entry)
    }

    /// The chamber as `camera` sees it, for an image of `size` pixels.
    pub(crate) fn chamber_frame(
        &self,
        camera: &Camera,
        size: egui::Vec2,
        marks: Marks,
    ) -> Option<ChamberFrame> {
        ChamberFrame::new(camera, size.into(), &self.entry, self.peeking, marks)
    }

    /// The 2.5D view of the chamber as `camera` sees it, inside `rect`.
    pub(crate) fn painter_shapes(
        &self,
        camera: &Camera,
        rect: egui::Rect,
        marks: Marks,
        icon: impl Fn(Option<ObjectId>) -> Option<egui::TextureId>,
    ) -> Vec<egui::Shape> {
        painter_shapes(camera, rect, &self.entry, self.peeking, marks, icon)
    }

    /// Back to how a new screen starts, including a peek that must see Space up first.
    pub(crate) fn reset(&mut self) {
        self.restart();
        self.peek = Peek::default();
        self.last_input = None;
    }

    pub(crate) fn k(&self) -> u8 {
        self.k
    }

    pub(crate) fn placed(&self) -> usize {
        self.entry.placed()
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.entry.is_complete()
    }

    pub(crate) fn is_filled(&self, pedestal: PedestalId) -> bool {
        self.entry.object_at(pedestal).is_some()
    }

    pub(crate) fn is_used(&self, id: &str) -> bool {
        PedestalId::all().any(|at| self.entry.object_at(at).is_some_and(|o| o.id() == id))
    }

    pub(crate) fn peeking(&self) -> bool {
        self.peeking
    }

    pub(crate) fn progress_text(&self) -> String {
        format!("{} of {} placed", self.placed(), self.k)
    }

    pub(crate) fn announcement(&self) -> &str {
        self.announcement
            .as_ref()
            .map_or("", |(text, _)| text.as_str())
    }

    /// The accessible value of a row. The object's name appears only during a peek.
    pub(crate) fn row_value(&self, pedestal: PedestalId) -> &'static str {
        match self.entry.object_at(pedestal) {
            None => "empty",
            Some(object) if self.peeking => object.label(),
            Some(_) => "filled",
        }
    }

    /// Every pedestal in groups of one alcove, starting where the chamber faces.
    pub(crate) fn alcoves(&self) -> Vec<[PedestalId; 3]> {
        let all: Vec<_> = PedestalId::all().collect();
        let mut groups = all.as_chunks::<3>().0.to_vec();
        groups.rotate_left(usize::from(self.turn) * ALCOVES.len() / (usize::from(u16::MAX) + 1));
        groups
    }

    fn has_input(&self) -> bool {
        self.placed() > 0 || self.chooser.is_some() || !self.recovery_input.is_empty()
    }

    /// Returns true once when a half-finished entry has gone without input for too long.
    /// The clock is checked before this frame's input counts, so the first event after a
    /// long gap cannot keep the entry alive.
    fn idle_expired(&mut self, now: f64, has_events: bool) -> bool {
        let last = *self.last_input.get_or_insert(now);
        let expired = now - last >= ENTRY_IDLE_CLEAR && self.has_input();
        if expired || has_events || !self.has_input() {
            self.last_input = Some(now);
        }
        expired
    }
}

/// Turning a camera does not depend on what it is drawn in.
const NO_VIEWPORT: Viewport = Viewport {
    min: [0.0; 2],
    size: [0.0; 2],
};

pub(crate) fn row_id(pedestal: PedestalId) -> egui::Id {
    egui::Id::unique(("rotunda_row", pedestal.index()))
}

pub(crate) fn object_id(id: &str) -> egui::Id {
    egui::Id::unique(("rotunda_object", id))
}

pub(crate) fn hold_button_id() -> egui::Id {
    egui::Id::unique("rotunda_hold_to_peek")
}

pub(crate) fn recovery_field_id() -> egui::Id {
    egui::Id::unique("rotunda_recovery_code")
}

/// Drops the Recovery Code field's undo history, which would otherwise keep what was typed.
pub(crate) fn forget_typed_recovery_code(ctx: &egui::Context) {
    egui::text_edit::TextEditState::default().store(ctx, recovery_field_id());
}

/// Removes Space from this frame's events before any widget sees it. egui activates the
/// focused widget on a Space press with any modifiers, while `consume_key` matches only
/// some of them, so every press is dropped here. `key_down` still reports the held key.
/// Returns whether Space was pressed and whether it was released.
fn take_space_events(ctx: &egui::Context) -> (bool, bool) {
    ctx.input_mut(|input| {
        let released = input.key_released(egui::Key::Space);
        let mut pressed = false;
        input.events.retain(|event| match event {
            egui::Event::Key {
                key: egui::Key::Space,
                pressed: true,
                ..
            } => {
                pressed = true;
                false
            }
            egui::Event::Text(text) => text != " ",
            _ => true,
        });
        (pressed, released)
    })
}

/// Moves focus between `ids` for an arrow key, skipping entries that are not enabled.
/// egui would otherwise pick the nearest widget on screen, which may be in another group.
fn move_focus_with_arrows(ctx: &egui::Context, ids: &[(egui::Id, bool)], columns: usize) {
    let Some(at) = ids
        .iter()
        .position(|(id, _)| ctx.memory(|memory| memory.has_focus(*id)))
    else {
        return;
    };
    let step = ctx.input(|input| {
        if input.key_pressed(egui::Key::ArrowDown) {
            Some((columns, true))
        } else if input.key_pressed(egui::Key::ArrowUp) {
            Some((columns, false))
        } else if columns > 1 && input.key_pressed(egui::Key::ArrowRight) {
            Some((1, true))
        } else if columns > 1 && input.key_pressed(egui::Key::ArrowLeft) {
            Some((1, false))
        } else {
            None
        }
    });
    let Some((step, forward)) = step else {
        return;
    };
    let next = if forward {
        (at + step..ids.len()).step_by(step).find(|&i| ids[i].1)
    } else {
        (0..at)
            .rev()
            .skip(step - 1)
            .step_by(step)
            .find(|&i| ids[i].1)
    };
    ctx.memory_mut(|memory| {
        memory.move_focus(egui::FocusDirection::None);
        if let Some(next) = next {
            memory.request_focus(ids[next].0);
        }
    });
}

/// Takes the keys that turn the chamber: Left and Right by one alcove, Home back to where the
/// attempt started. Focus on a row follows to the same tier of the newly faced alcove.
fn turn_with_keys(ctx: &egui::Context, screen: &mut RotundaUnlock) {
    let pressed = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
    let on_row = ctx.memory(|memory| memory.has_focus(row_id(screen.selected())));
    if pressed(egui::Key::ArrowLeft) {
        screen.turn_chamber(-1);
    } else if pressed(egui::Key::ArrowRight) {
        screen.turn_chamber(1);
    } else if pressed(egui::Key::Home) {
        let home = Camera::new(screen.chamber.start, 0.0, NO_VIEWPORT);
        screen.chamber.look(home, true);
    } else {
        return;
    }
    ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
    if on_row {
        screen.focus_next = Some(FocusTarget::Row(screen.selected()));
    }
}

#[cfg(test)]
thread_local! {
    static LAST_SEALED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The canonical bytes most recently sealed by a screen on this thread.
#[cfg(test)]
pub(crate) fn take_last_sealed() -> Option<String> {
    LAST_SEALED.take()
}

impl CofferlyApp {
    /// Runs before any widget of a Rotunda screen is drawn.
    pub(crate) fn begin_rotunda_frame(&mut self, ctx: &egui::Context) {
        let had_events = ctx.input(|input| !input.events.is_empty());
        let (space_pressed, space_released) = take_space_events(ctx);
        // Interaction is resolved at the start of the pass, so this already reflects a
        // press or release that arrived in this frame.
        let button_down = ctx
            .read_response(hold_button_id())
            .is_some_and(|button| button.is_pointer_button_down_on());
        let unlocking = self.unlocking;
        let turnable = self.chamber_visible()
            && !unlocking
            && matches!(
                self.lock_mode,
                LockMode::RotundaUnlock | LockMode::RotundaConfirm
            );
        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };

        let (now, input) = ctx.input(|input| {
            let viewport = input.viewport();
            let blurred = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(false)));
            let peek = PeekInput {
                entry_active: !unlocking && screen.chooser.is_none(),
                space_down: input.key_down(egui::Key::Space),
                space_pressed,
                space_released,
                button_down,
                focused: input.focused && viewport.focused != Some(false) && !blurred,
                visible: viewport.minimized != Some(true) && viewport.occluded != Some(true),
            };
            (input.time, peek)
        });

        let expired = screen.idle_expired(now, had_events);
        if expired {
            screen.restart();
            screen.peek.interrupt(Latch::UntilUp);
        }
        let was_peeking = screen.peeking;
        screen.peeking = screen.peek.update(input, now);
        if screen.peeking {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if was_peeking {
            ctx.request_repaint();
        }
        if screen.has_input() {
            let idle = now - screen.last_input.unwrap_or(now);
            ctx.request_repaint_after(Duration::from_secs_f64((ENTRY_IDLE_CLEAR - idle).max(0.0)));
        }
        if screen.recovery_input.is_empty() {
            forget_typed_recovery_code(ctx);
        }
        if let Some((_, shown_at)) = &mut screen.announcement {
            if now - *shown_at.get_or_insert(now) >= ANNOUNCEMENT_SECONDS {
                screen.announcement = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }

        if let Some(pedestal) = screen.chooser {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                screen.chooser = None;
                screen.focus_next = Some(FocusTarget::Row(pedestal));
            } else {
                let ids: Vec<_> = screen
                    .wheel
                    .iter()
                    .map(|id| (object_id(id), !screen.is_used(id)))
                    .collect();
                move_focus_with_arrows(ctx, &ids, OBJECT_COLUMNS);
            }
        } else {
            for group in screen.alcoves() {
                move_focus_with_arrows(ctx, &group.map(|at| (row_id(at), true)), 1);
            }
            if turnable {
                turn_with_keys(ctx, screen);
            }
        }

        if expired {
            self.set_status_info("Cleared after 2 minutes without input.");
        }
    }

    /// How the chamber is drawn when the list is not chosen on screen. A graphics error
    /// makes this the 2.5D view from the next frame on.
    pub(crate) fn scene_view(&self, ctx: &egui::Context) -> View {
        let reduced_motion = ctx.global_style().animation_time == 0.0;
        select_view(
            self.forced_view,
            self.adapter,
            self.chamber.as_ref().is_some_and(|c| c.is_ready()),
            self.simple_view || reduced_motion,
        )
    }

    /// Whether the chamber is on screen, in 3D or 2.5D, and not the list.
    pub(crate) fn chamber_visible(&self) -> bool {
        self.forced_view != Some(View::List) && !self.list_view
    }

    /// Cloaks placements when eframe stops drawing because the window is hidden.
    pub(crate) fn cloak_while_hidden(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().visible()) == Some(false) {
            if let Some(screen) = self.rotunda.as_mut() {
                screen.peeking = false;
                screen.peek.interrupt(Latch::UntilUp);
            }
        }
    }

    /// Wipes the entry and abandons any unlock still running. Its result is dropped.
    pub(crate) fn leave_rotunda_screen(&mut self) {
        self.unlock_epoch = self.unlock_epoch.wrapping_add(1);
        if let Some(screen) = self.rotunda.as_mut() {
            screen.reset();
            self.lock_mode = LockMode::RotundaUnlock;
        }
    }

    pub(crate) fn rotunda_input_enabled(&self) -> bool {
        self.save_enabled && !self.unlocking && self.rotunda_cooldown_remaining().is_none()
    }

    /// The cooldown as the Rotunda screens see it. It slows unlock attempts only, not
    /// confirming a layout or code that was just shown.
    pub(crate) fn rotunda_cooldown_remaining(&self) -> Option<Duration> {
        self.unlock_cooldown_remaining()
            .filter(|_| self.enrollment.is_none())
    }

    pub(crate) fn open_object_list(&mut self, pedestal: PedestalId) {
        if !self.rotunda_input_enabled() {
            return;
        }
        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };
        screen.chamber.selected = pedestal;
        if screen.is_complete() && !screen.is_filled(pedestal) {
            let k = screen.k;
            self.set_status_info(format!(
                "All {k} objects are placed. Clear a pedestal first to use another one."
            ));
            return;
        }
        if let Ok(wheel) = story::shuffled_catalog() {
            screen.wheel = wheel;
        }
        screen.chooser = Some(pedestal);
        screen.focus_next = screen
            .wheel
            .iter()
            .find(|id| !screen.is_used(id))
            .map(|id| FocusTarget::Object(id));
    }

    pub(crate) fn close_object_list(&mut self) {
        if let Some(screen) = self.rotunda.as_mut() {
            screen.focus_next = screen.chooser.take().map(FocusTarget::Row);
        }
    }

    pub(crate) fn place_object(&mut self, pedestal: PedestalId, id: &str) {
        if !self.rotunda_input_enabled() {
            return;
        }
        let (Some(screen), Some(object)) = (self.rotunda.as_mut(), ObjectId::from_id(id)) else {
            return;
        };
        match screen.entry.place(pedestal, object) {
            Ok(()) => {
                let text = format!("{} placed on {}", object.label(), pedestal.name());
                screen.announcement = Some((Zeroizing::new(text), None));
                self.close_object_list();
            }
            Err(err) => self.set_status_err(err),
        }
    }

    pub(crate) fn clear_pedestal(&mut self, pedestal: PedestalId) {
        if self.unlocking {
            return;
        }
        if let Some(screen) = self.rotunda.as_mut() {
            screen.entry.clear(pedestal);
        }
        self.close_object_list();
    }

    pub(crate) fn clear_rotunda_entry(&mut self) {
        if self.unlocking {
            return;
        }
        if let Some(screen) = self.rotunda.as_mut() {
            screen.entry.clear_all();
        }
    }

    pub(crate) fn show_recovery_code_entry(&mut self) {
        if self.unlocking || self.open_elsewhere {
            return;
        }
        self.leave_rotunda_screen();
        if let Some(screen) = self.rotunda.as_mut() {
            screen.focus_next = Some(FocusTarget::RecoveryCode);
            self.lock_mode = LockMode::RotundaRecovery;
            self.set_status_info(if self.restore.is_some() {
                "Type the Recovery Code for this backup."
            } else {
                "Type the Recovery Code you printed."
            });
        }
    }

    pub(crate) fn show_rotunda_entry(&mut self) {
        if self.unlocking || self.open_elsewhere {
            return;
        }
        self.leave_rotunda_screen();
        self.set_status_info(if self.restore.is_some() {
            RESTORE_LAYOUT_PROMPT
        } else {
            "Place your objects to unlock Cofferly."
        });
    }

    pub(crate) fn seal_rotunda(&mut self) {
        if !self.unlock_allowed() {
            return;
        }
        let Some(screen) = self.rotunda.as_mut().filter(|s| s.is_complete()) else {
            return;
        };
        let sealed = screen.entry.seal();
        screen.entry.clear_all();
        match sealed {
            Ok(canonical) => {
                #[cfg(test)]
                LAST_SEALED.set(Some(canonical.to_string()));
                if self.lock_mode == LockMode::RotundaConfirm {
                    self.confirm_layout(&canonical);
                } else {
                    self.start_v4_unlock(SlotKind::Rotunda, canonical);
                }
            }
            Err(err) => self.set_status_err(err),
        }
    }

    pub(crate) fn submit_recovery_code(&mut self) {
        if !self.unlock_allowed() {
            return;
        }
        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };
        // A typo depends only on the typed text, so it is not a failed attempt.
        match RecoveryCode::parse(&screen.recovery_input) {
            Ok(code) => {
                screen.recovery_input.zeroize();
                if self.lock_mode == LockMode::RecoveryConfirm {
                    self.confirm_recovery_code(&code);
                } else {
                    self.start_v4_unlock(SlotKind::RecoveryCode, code.canonical());
                }
            }
            Err(err) => self.set_status_err(err.to_string()),
        }
    }

    /// Reports an active cooldown. False while an unlock is already running.
    fn unlock_allowed(&mut self) -> bool {
        if let Some(remaining) = self.rotunda_cooldown_remaining() {
            self.leave_entry_empty();
            self.set_status_err(format!(
                "Too many wrong attempts. Try again in {}.",
                format_cooldown(remaining)
            ));
        }
        self.rotunda_input_enabled()
    }

    pub(crate) fn leave_entry_empty(&mut self) {
        if let Some(screen) = self.rotunda.as_mut() {
            screen.restart();
        }
    }

    /// Argon2id runs on a background thread; `poll_unlock` applies the result.
    fn start_v4_unlock(&mut self, kind: SlotKind, canonical: Zeroizing<String>) {
        let backup = self.restore.as_ref().map(PendingRestore::bytes);
        let Some(raw) = backup.or(self.raw_bytes.as_deref()).map(<[u8]>::to_vec) else {
            return;
        };
        let epoch = self.unlock_epoch;
        let (tx, rx) = std::sync::mpsc::channel();
        self.unlock_rx = Some(rx);
        self.unlocking = true;
        self.set_status_info(if self.restore.is_some() {
            "Checking the backup…"
        } else {
            "Unlocking…"
        });
        std::thread::spawn(move || {
            let outcome = io::open_v4(&raw, kind, &canonical);
            let _ = tx.send(BackgroundCryptoResult::V4Unlock {
                epoch,
                kind,
                outcome,
            });
        });
    }

    pub(crate) fn apply_v4_unlock(
        &mut self,
        epoch: u64,
        kind: SlotKind,
        outcome: Result<(AppData, V4Session), VaultError>,
    ) {
        if epoch != self.unlock_epoch {
            // The screen this belonged to is gone. Dropping the session wipes its key.
            return;
        }
        match outcome {
            Ok((data, session)) => {
                self.leave_rotunda_screen();
                if self.restore.is_some() {
                    self.apply_restore_decrypt(
                        Ok((data, session.into())),
                        kind == SlotKind::RecoveryCode,
                    );
                    return;
                }
                match kind {
                    SlotKind::Rotunda => {
                        self.apply_unlock(data, session);
                        // The layout has now opened the vault from the lock screen, so the
                        // copy from before the upgrade may be offered for removal.
                        self.removable_pre_v4_copies = io::pre_v4_copies(&self.data_path);
                    }
                    SlotKind::RecoveryCode => self.begin_layout_replacement(data, session),
                }
            }
            Err(err) => {
                self.leave_entry_empty();
                self.session = None;
                if err == VaultError::Credential {
                    self.register_unlock_failure(&err.to_string());
                } else {
                    self.set_status_err(err.to_string());
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "rotunda_unlock_tests.rs"]
mod tests;

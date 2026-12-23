//! Maintainer screenshot capture for README / docs.
//!
//! ```text
//! COFFERLY_CAPTURE=story-unlock,wallet,settings,story-setup,rotunda-unlock \
//! COFFERLY_CAPTURE_DIR=docs/screenshots \
//! COFFERLY_DATA_DIR=/tmp/cofferly-capture \
//! cargo run --release
//!
//! `rotunda-unlock` shows the 3D view where the renderer is in use and prints frame times.
//! Elsewhere, including on a software adapter, it shows the 2.5D view.
//! `COFFERLY_ROTUNDA_RENDERER=gpu` or `=painter` picks one of the two.
//!
//! `recovery-card` is an alias for `story-setup`. Run one target per process.
//! ```
//!
//! `COFFERLY_DATA_DIR` is required: capture overwrites the vault at the data path,
//! so the process exits with an error if `COFFERLY_CAPTURE` is set without it.
//!
//! Do not set these in normal family use.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::NaiveDate;
use eframe::egui::{self, ColorImage};

use crate::crypto::{self, SessionCrypto};
use crate::data::{AppData, Entry, EntryKind, Wallet, WeeklyAllowance};
use crate::envelope_v4::V4Session;
use crate::io;
use crate::kdf::KDF_FLOOR;
use crate::money::format_money_input;
use crate::recovery_code::RecoveryCode;
use crate::rotunda::{self, Marks, PedestalId};
use crate::rotunda_unlock::RotundaUnlock;
use crate::story::{self, STORY_LENGTH};
use crate::{CofferlyApp, LockMode, Status};

const DEMO_STORY: [&str; STORY_LENGTH] = ["apple", "lantern", "diamond", "leaf", "fox", "flower"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureTarget {
    StoryUnlock,
    Wallet,
    Settings,
    StorySetup,
    RotundaUnlock,
}

impl CaptureTarget {
    fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "story-unlock" | "story" | "unlock" => Some(Self::StoryUnlock),
            "wallet" | "ledger" => Some(Self::Wallet),
            "settings" => Some(Self::Settings),
            "story-setup" | "recovery-card" | "setup" => Some(Self::StorySetup),
            "rotunda-unlock" | "rotunda" => Some(Self::RotundaUnlock),
            _ => None,
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::StoryUnlock => "cofferly-story-unlock.png",
            Self::Wallet => "cofferly-wallet-screen.png",
            Self::Settings => "cofferly-settings-screen.png",
            Self::StorySetup => "cofferly-story-setup.png",
            Self::RotundaUnlock => "cofferly-rotunda-unlock.png",
        }
    }
}

pub struct CaptureSession {
    out_dir: PathBuf,
    queue: VecDeque<CaptureTarget>,
    current: Option<CaptureTarget>,
    frames_on_target: u32,
    waiting_for_shot: bool,
    /// Filled by the egui screenshot callback once the frame is read back.
    pending_shot: Arc<Mutex<Option<Arc<ColorImage>>>>,
    done: bool,
}

/// Capture overwrites the vault at `app.data_path`, so it needs an isolated data dir.
fn capture_env_allowed(capture: Option<&str>, data_dir: Option<&str>) -> Result<(), String> {
    let capture_on = capture.is_some_and(|c| !c.trim().is_empty());
    let data_dir_set = data_dir.is_some_and(|d| !d.trim().is_empty());
    if capture_on && !data_dir_set {
        return Err(
            "COFFERLY_CAPTURE requires COFFERLY_DATA_DIR so your real vault is not overwritten"
                .to_string(),
        );
    }
    Ok(())
}

impl CaptureSession {
    /// Returns `None` when capture mode is not requested.
    pub fn from_env() -> Option<Self> {
        let raw = std::env::var("COFFERLY_CAPTURE").ok()?;
        if raw.trim().is_empty() {
            return None;
        }
        let data_dir = std::env::var("COFFERLY_DATA_DIR").ok();
        if let Err(msg) = capture_env_allowed(Some(&raw), data_dir.as_deref()) {
            eprintln!("{msg}");
            std::process::exit(2);
        }
        let mut queue = VecDeque::new();
        for part in raw.split(',') {
            if let Some(target) = CaptureTarget::parse(part) {
                queue.push_back(target);
            } else if !part.trim().is_empty() {
                eprintln!(
                    "COFFERLY_CAPTURE: unknown target '{part}' (use story-unlock,wallet,settings,story-setup,rotunda-unlock)"
                );
            }
        }
        if queue.is_empty() {
            return None;
        }
        let out_dir = std::env::var("COFFERLY_CAPTURE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("docs/screenshots"));
        Some(Self {
            out_dir,
            queue,
            current: None,
            frames_on_target: 0,
            waiting_for_shot: false,
            pending_shot: Arc::new(Mutex::new(None)),
            done: false,
        })
    }

    pub fn tick(&mut self, app: &mut CofferlyApp, ctx: &egui::Context) {
        if self.done {
            return;
        }

        if self.current.is_none() {
            let Some(next) = self.queue.pop_front() else {
                self.done = true;
                eprintln!(
                    "COFFERLY_CAPTURE: all screenshots written to {}",
                    self.out_dir.display()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                // Ensure the maintainer script does not hang if the OS ignores Close.
                std::process::exit(0);
            };
            prepare_target(app, next);
            self.current = Some(next);
            self.frames_on_target = 0;
            self.waiting_for_shot = false;
            return;
        }

        self.frames_on_target = self.frames_on_target.saturating_add(1);
        if !self.waiting_for_shot && self.frames_on_target >= 5 {
            if self.current == Some(CaptureTarget::RotundaUnlock) {
                report_chamber(app);
            }
            let slot = Arc::clone(&self.pending_shot);
            let repaint_ctx = ctx.clone();
            ctx.request_screenshot(move |image| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(image);
                }
                repaint_ctx.request_repaint();
            });
            self.waiting_for_shot = true;
        }

        let mut saved_path: Option<PathBuf> = None;
        let shot = self
            .pending_shot
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(image) = shot {
            if let Some(target) = self.current {
                let path = self.out_dir.join(target.file_name());
                match save_color_image(&image, &path) {
                    Ok(()) => {
                        eprintln!("COFFERLY_CAPTURE: wrote {}", path.display());
                        saved_path = Some(path);
                    }
                    Err(err) => {
                        eprintln!(
                            "COFFERLY_CAPTURE: failed to write {}: {err}",
                            path.display()
                        );
                        // Advance anyway so we do not loop forever.
                        saved_path = Some(path);
                    }
                }
            }
        }

        if saved_path.is_some() {
            self.current = None;
            self.waiting_for_shot = false;
            self.frames_on_target = 0;
        }
    }
}

pub(crate) fn prepare_target(app: &mut CofferlyApp, target: CaptureTarget) {
    match target {
        CaptureTarget::StoryUnlock => prepare_story_unlock(app),
        CaptureTarget::Wallet => prepare_wallet(app, false),
        CaptureTarget::Settings => prepare_wallet(app, true),
        CaptureTarget::StorySetup => prepare_story_setup(app),
        CaptureTarget::RotundaUnlock => prepare_rotunda_unlock(app),
    }
    app.ledger_cache = None;
    app.last_interaction = std::time::Instant::now();
}

fn demo_wallets() -> Vec<Wallet> {
    let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).expect("valid demo date");
    vec![
        Wallet {
            child_name: "Child 1".to_owned(),
            starting_balance_cents: 2_500,
            entries: vec![
                Entry {
                    date: d(2026, 7, 1),
                    description: "Weekly allowance".to_owned(),
                    amount_cents: 1_000,
                },
                Entry {
                    date: d(2026, 7, 12),
                    description: "Birthday gift from Grandma".to_owned(),
                    amount_cents: 2_000,
                },
                Entry {
                    date: d(2026, 7, 18),
                    description: "Art supplies".to_owned(),
                    amount_cents: -650,
                },
            ],
            weekly_allowance: None,
            savings_goal_cents: None,
        },
        Wallet {
            child_name: "Child 2".to_owned(),
            starting_balance_cents: 1_500,
            entries: vec![
                Entry {
                    date: d(2026, 7, 1),
                    description: "Weekly allowance".to_owned(),
                    amount_cents: 1_000,
                },
                Entry {
                    date: d(2026, 7, 8),
                    description: "Chore bonus".to_owned(),
                    amount_cents: 500,
                },
                Entry {
                    date: d(2026, 7, 20),
                    description: "Book fair".to_owned(),
                    amount_cents: -875,
                },
            ],
            weekly_allowance: Some(WeeklyAllowance::starting(1_000, d(2026, 7, 1))),
            savings_goal_cents: Some(5_000),
        },
    ]
}

fn demo_app_data() -> AppData {
    AppData {
        parent_pin: String::new(),
        wallets: demo_wallets(),
    }
}

fn demo_pin() -> zeroize::Zeroizing<String> {
    story::encode(&DEMO_STORY).expect("demo story encodes")
}

/// Catalog order so the unlock grid is stable in documentation screenshots.
fn stable_display_order() -> Vec<&'static str> {
    story::CATALOG.iter().map(|(id, _)| *id).collect()
}

fn persist_demo(app: &mut CofferlyApp, data: &AppData) -> SessionCrypto {
    let pin = demo_pin();
    let mut session_slot: Option<SessionCrypto> = None;
    let plain = serde_json::to_vec(data).expect("demo data serializes");
    let encrypted = crypto::encrypt(&plain, pin.as_str(), &mut session_slot).expect("demo encrypt");
    io::save_encrypted_bytes(&app.data_path, &encrypted).expect("demo write vault");
    app.raw_bytes = Some(encrypted);
    session_slot.expect("session established during encrypt")
}

fn reset_capture_demo_shell(app: &mut CofferlyApp, data: AppData) {
    app.data = data;
    app.parent_unlocked = false;
    app.save_enabled = true;
    app.story_selections.clear();
    app.display_order = stable_display_order();
    app.show_settings = false;
    app.selected_wallet = 1;
    app.child_name_input = "Child 2".to_owned();
    app.starting_balance_input = format_money_input(1_500);
    app.draft.kind = EntryKind::Deduction;
    app.draft.description.clear();
    app.draft.amount.clear();
}

fn prepare_story_setup(app: &mut CofferlyApp) {
    let data = demo_app_data();
    let _session = persist_demo(app, &data);

    reset_capture_demo_shell(app, data);
    app.session = None;
    app.lock_mode = LockMode::SetupReveal;
    app.pending_story = Some(DEMO_STORY);
    app.status =
        Status::info("Write or print this recovery key and store it away from the computer.");
}

fn prepare_story_unlock(app: &mut CofferlyApp) {
    let data = demo_app_data();
    let _session = persist_demo(app, &data);

    reset_capture_demo_shell(app, data);
    app.session = None;
    app.lock_mode = LockMode::Story;
    app.pending_story = None;
    app.status = Status::info("Choose your Coffer Story to unlock Cofferly.");
}

/// A locked demo vault with a random key, and three objects placed that are not part of it.
fn prepare_rotunda_unlock(app: &mut CofferlyApp) {
    let data = demo_app_data();
    let layout = rotunda::generate(rotunda::K_DEFAULT).expect("demo layout");
    let code = RecoveryCode::generate().expect("demo code");
    let session = V4Session::create(
        &layout.canonical().expect("demo layout encodes"),
        &code,
        KDF_FLOOR,
    )
    .expect("demo session");
    let plain = serde_json::to_vec(&data).expect("demo data serializes");
    let vault = session.seal(&plain).expect("demo encrypt");
    io::save_encrypted_bytes(&app.data_path, &vault).expect("demo write vault");

    reset_capture_demo_shell(app, data);
    app.session = None;
    app.lock_mode = LockMode::RotundaUnlock;
    app.pending_story = None;
    app.rotunda = Some(RotundaUnlock::for_vault(&vault).expect("demo entry screen"));
    app.raw_bytes = Some(vault);
    for (pedestal, id) in [(3, "sun"), (7, "book"), (2, "hat")] {
        let pedestal = PedestalId::new(pedestal).expect("demo pedestal");
        app.place_object(pedestal, id);
    }
    if let Some(screen) = app.rotunda.as_mut() {
        // One alcove out of twelve.
        screen.face(5461);
        screen.focus_next = None;
    }
    app.status = Status::info("Place your objects to unlock Cofferly.");
}

/// Says which view is on screen and how fast the 3D one is at its size and at its largest.
fn report_chamber(app: &CofferlyApp) {
    let (Some(chamber), Some(screen)) = (&app.chamber, &app.rotunda) else {
        eprintln!("COFFERLY_CAPTURE: no 3D renderer; showing the 2.5D view");
        return;
    };
    if let Some(reason) = chamber.failure() {
        eprintln!("COFFERLY_CAPTURE: 3D renderer failed, showing the 2.5D view: {reason}");
        return;
    }
    for size in [egui::vec2(558.0, 330.0), egui::vec2(1576.0, 888.0)] {
        let camera = screen.camera_for(size);
        match chamber.measure(|| screen.chamber_frame(&camera, size, Marks::default())) {
            Ok(times) => eprintln!("COFFERLY_CAPTURE: {times}"),
            Err(err) => eprintln!("COFFERLY_CAPTURE: no frame times: {err}"),
        }
    }
}

fn prepare_wallet(app: &mut CofferlyApp, show_settings: bool) {
    let data = demo_app_data();
    let session = persist_demo(app, &data);

    reset_capture_demo_shell(app, data);
    app.session = Some(session.into());
    app.parent_unlocked = true;
    app.lock_mode = LockMode::Story;
    app.pending_story = None;
    app.show_settings = show_settings;
    app.upgrade_card_dismissed = true;
    app.prompts.dismiss_delete_wallet();
    app.status = Status::info("Parent mode unlocked.");
    app.starting_balance_input = format_money_input(app.data.wallets[1].starting_balance_cents);
    app.new_child_name_input.clear();
}

fn save_color_image(image: &Arc<ColorImage>, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let [w, h] = image.resolution();
    let mut rgba = Vec::with_capacity(w * h * 4);
    for pixel in image.pixels() {
        rgba.push(pixel.r());
        rgba.push(pixel.g());
        rgba.push(pixel.b());
        rgba.push(pixel.a());
    }
    let w = u32::try_from(w).map_err(|_| "screenshot width out of range".to_owned())?;
    let h = u32::try_from(h).map_err(|_| "screenshot height out of range".to_owned())?;
    image::RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| "invalid screenshot buffer".to_owned())?
        .save(path)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_card_and_story_setup_write_the_same_png_name() {
        assert_eq!(
            CaptureTarget::parse("recovery-card"),
            Some(CaptureTarget::StorySetup)
        );
        assert_eq!(
            CaptureTarget::parse("story-setup"),
            Some(CaptureTarget::StorySetup)
        );
        assert_eq!(
            CaptureTarget::StorySetup.file_name(),
            "cofferly-story-setup.png"
        );
        assert_eq!(
            CaptureTarget::parse("story-unlock"),
            Some(CaptureTarget::StoryUnlock)
        );
        assert_eq!(
            CaptureTarget::parse("rotunda-unlock").map(CaptureTarget::file_name),
            Some("cofferly-rotunda-unlock.png")
        );
        assert!(CaptureTarget::parse("not-a-screen").is_none());
    }

    #[test]
    fn capture_env_requires_a_data_dir_when_capture_is_on() {
        assert!(capture_env_allowed(Some("wallet"), None).is_err());
        assert!(capture_env_allowed(Some("wallet"), Some("  ")).is_err());
        assert!(capture_env_allowed(Some("wallet"), Some("/tmp/x")).is_ok());
        assert!(capture_env_allowed(None, None).is_ok());
        assert!(capture_env_allowed(Some(""), None).is_ok());
    }

    #[test]
    fn capture_script_lists_readme_screenshots_and_keeps_one_target_per_process() {
        let script = include_str!("../scripts/capture-screenshots.sh");
        assert!(script.contains("cofferly-story-unlock.png"));
        assert!(script.contains("cofferly-wallet-screen.png"));
        assert!(script.contains("cofferly-settings-screen.png"));
        assert!(!script.contains("cofferly-story-setup.png"));
        assert!(script.contains("One target per process"));
        assert!(script.lines().any(|line| {
            line.contains("for target in")
                && line.contains("story-unlock")
                && line.contains("wallet")
                && line.contains("settings")
                && !line.contains("story-setup")
        }));
    }

    #[test]
    fn save_color_image_writes_exact_rgba_png_dimensions() {
        let rgba = [
            10u8, 20, 30, 200, 40, 50, 60, 201, 70, 80, 90, 202, 100, 110, 120, 203, 130, 140, 150,
            204, 160, 170, 180, 205,
        ];
        let image = Arc::new(ColorImage::from_rgba_unmultiplied([3, 2], &rgba));
        let mut expected = Vec::with_capacity(rgba.len());
        for pixel in image.pixels() {
            expected.push(pixel.r());
            expected.push(pixel.g());
            expected.push(pixel.b());
            expected.push(pixel.a());
        }
        let path = tempfile::NamedTempFile::new()
            .expect("temp file")
            .path()
            .with_extension("png");
        save_color_image(&image, &path).expect("write png");
        let decoded = image::open(&path).expect("read png").to_rgba8();
        assert_eq!(decoded.dimensions(), (3, 2));
        assert_eq!(decoded.as_raw(), expected.as_slice());
        let _ = std::fs::remove_file(&path);
    }
}

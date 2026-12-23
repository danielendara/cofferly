//! Rendering of the app's screens: the lock / Coffer Story (and legacy PIN) flows, the wallet header,
//! the entry form, the ledger table, and the settings window.

use eframe::egui;

use crate::data::{
    child_name_taken, description_length_accessible_name, description_length_label,
    format_ledger_date, ledger_filter_summary, valid_child_name, LedgerRowDate, LedgerSort,
};
use crate::money::{format_money, format_money_input};
use crate::rotunda::View;
use crate::theme;
use crate::theme::balance_color;
use crate::{CofferlyApp, EntryFormField, LockMode};
use crate::{StatusSeverity, APP_NAME, APP_VERSION, PIN_LENGTH};

/// Fits the smallest window, 820 points wide.
const ROTUNDA_CARD_WIDTH: f32 = 750.0;
const ROTUNDA_ROW_WIDTH: f32 = 180.0;
const CHAMBER_SIZE: egui::Vec2 = egui::vec2(558.0, 330.0);

impl CofferlyApp {
    pub fn lock_screen(&mut self, ui: &mut egui::Ui) {
        match self.lock_mode {
            LockMode::LegacyPin => {}
            LockMode::RotundaUnlock
            | LockMode::RotundaRecovery
            | LockMode::RotundaSetup
            | LockMode::RotundaReveal
            | LockMode::RotundaConfirm
            | LockMode::RecoveryShow
            | LockMode::RecoveryConfirm
            | LockMode::UpgradeIntro => {
                self.rotunda_lock_screen(ui);
                return;
            }
            _ => {
                self.story_lock_screen(ui);
                return;
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(self.lock_screen_bg))
            .show(ui, |ui| {
                let viewport_height = ui.available_height();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            // Preserve enough room for the privacy and first-run guidance at
                            // common laptop window heights while retaining breathing room on
                            // larger displays.
                            let compact = viewport_height < 800.0;
                            ui.add_space(if compact {
                                12.0
                            } else {
                                (viewport_height * 0.03).clamp(18.0, 30.0)
                            });

                            if let Some(texture) = &self.lock_screen_image {
                                let art_max_width = if compact { 250.0 } else { 340.0 };
                                let max_width =
                                    (ui.available_width() * 0.5).clamp(200.0, art_max_width);
                                let aspect = 260.0 / 146.0;
                                let size = egui::vec2(max_width, max_width / aspect);
                                ui.add(egui::Image::new(texture).fit_to_exact_size(size));
                            }
                            ui.add_space(8.0);

                            ui.label(
                                egui::RichText::new(APP_NAME)
                                    .size(40.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new("A simple, private allowance wallet")
                                    .size(18.0)
                                    .color(theme::LOCK_TEXT_SECONDARY),
                            );
                            ui.add_space(22.0);

                            egui::Frame::new()
                                .fill(theme::CARD_BG)
                                .stroke(egui::Stroke::new(1.0, theme::BORDER))
                                .corner_radius(egui::CornerRadius::same(14))
                                .inner_margin(egui::Margin::symmetric(28, 22))
                                .show(ui, |ui| {
                                    ui.set_max_width(460.0);
                                    ui.set_min_width((ui.available_width() * 0.7).min(460.0));
                                    ui.label(
                                        egui::RichText::new("Welcome back")
                                            .size(19.0)
                                            .strong()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "Enter the 4-digit parent PIN to continue",
                                        )
                                        .size(13.0)
                                        .color(theme::LOCK_TEXT_SECONDARY),
                                    );
                                    ui.add_space(16.0);

                                    let cooldown_remaining = self.unlock_cooldown_remaining();
                                    if let Some(remaining) = cooldown_remaining {
                                        ui.ctx().request_repaint_after(
                                            remaining.min(std::time::Duration::from_secs(1)),
                                        );
                                    }
                                    let pin_entry_enabled =
                                        !self.unlocking && cooldown_remaining.is_none();

                                    if pin_entry_enabled {
                                        if let Some(index) = self.pending_pin_focus.take() {
                                            ui.memory_mut(|memory| {
                                                memory.request_focus(crate::pin_digit_id(index))
                                            });
                                        }
                                    } else {
                                        self.pending_pin_focus = Some(0);
                                    }

                                    let enter_pressed =
                                        ui.input(|input| input.key_pressed(egui::Key::Enter));
                                    let mut pin_changed = false;

                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 14.0;
                                        let pin_entry_width = 4.0 * 58.0 + 3.0 * 14.0;
                                        ui.add_space(
                                            ((ui.available_width() - pin_entry_width) / 2.0)
                                                .max(0.0),
                                        );

                                        for index in 0..PIN_LENGTH {
                                            let (coin_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(58.0, 58.0),
                                                egui::Sense::hover(),
                                            );
                                            let response = ui.put(
                                                coin_rect,
                                                egui::TextEdit::singleline(
                                                    &mut self.pin_digits[index],
                                                )
                                                .id(crate::pin_digit_id(index))
                                                .password(true)
                                                .frame(egui::Frame::NONE)
                                                .background_color(egui::Color32::TRANSPARENT)
                                                .text_color(egui::Color32::TRANSPARENT)
                                                .align(egui::Align2::CENTER_CENTER)
                                                .char_limit(PIN_LENGTH)
                                                .desired_width(54.0)
                                                .interactive(pin_entry_enabled),
                                            );

                                            response.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::PasswordInput,
                                                    pin_entry_enabled,
                                                    format!(
                                                        "PIN digit {} of {PIN_LENGTH}",
                                                        index + 1
                                                    ),
                                                )
                                            });
                                            if response.changed() {
                                                self.normalize_pin_digit_input(index);
                                                pin_changed = true;
                                                ui.ctx().request_repaint();
                                            }

                                            if response.has_focus()
                                                && self.pin_digits[index].is_empty()
                                                && ui.input(|input| {
                                                    input.key_pressed(egui::Key::Backspace)
                                                })
                                                && index > 0
                                            {
                                                self.pending_pin_focus = Some(index - 1);
                                                ui.ctx().request_repaint();
                                            }

                                            draw_pin_coin(
                                                ui,
                                                index,
                                                coin_rect,
                                                !self.pin_digits[index].is_empty(),
                                                response.has_focus(),
                                            );
                                        }
                                    });

                                    ui.add_space(4.0);
                                    let pin_guidance = cooldown_remaining
                                        .map(|remaining| {
                                            format!(
                                                "Try again in {}",
                                                crate::format_cooldown(remaining)
                                            )
                                        })
                                        .unwrap_or_else(|| {
                                            "Gold coins fill as you type".to_owned()
                                        });
                                    ui.label(
                                        egui::RichText::new(pin_guidance)
                                            .size(12.0)
                                            .strong()
                                            .color(theme::LOCK_TEXT_SECONDARY),
                                    );

                                    // Auto-submit as soon as the 4th digit lands (ATM / phone
                                    // lock convention). Enter and the Unlock button still work
                                    // for paste / partial flows.
                                    let should_unlock = pin_entry_enabled
                                        && self.parent_pin_complete()
                                        && (pin_changed || enter_pressed);

                                    if should_unlock {
                                        self.start_unlock();
                                    }

                                    ui.add_space(16.0);

                                    let unlock_enabled = pin_entry_enabled;
                                    let unlock_label = if self.unlocking {
                                        "Unlocking…"
                                    } else if cooldown_remaining.is_some() {
                                        "Please wait…"
                                    } else {
                                        "Unlock"
                                    };
                                    if ui
                                        .add_enabled(
                                            unlock_enabled,
                                            egui::Button::new(
                                                egui::RichText::new(unlock_label)
                                                    .size(15.0)
                                                    .color(egui::Color32::WHITE)
                                                    .strong(),
                                            )
                                            .fill(theme::ACCENT_DARK)
                                            .min_size(egui::vec2(240.0, 42.0)),
                                        )
                                        .clicked()
                                    {
                                        self.start_unlock();
                                    }
                                });

                            ui.add_space(14.0);
                            let status_color = match self.status.severity {
                                StatusSeverity::Error => theme::NEGATIVE,
                                StatusSeverity::Success => theme::POSITIVE,
                                StatusSeverity::Info => theme::LOCK_TEXT_SECONDARY,
                            };
                            let status_text = if self.status.severity == StatusSeverity::Error {
                                format!("⚠ {}", self.status.text)
                            } else {
                                self.status.text.clone()
                            };
                            crate::show_live_status(
                                ui,
                                "lock_screen_status",
                                &status_text,
                                status_color,
                                13.0,
                                false,
                                self.status.severity,
                            );
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new("Local-only  •  No account  •  No cloud sync")
                                    .size(13.0)
                                    .color(theme::LOCK_TEXT_SECONDARY),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "Legacy file? Enter its existing PIN, then set up the Coffer Rotunda.",
                                )
                                .size(12.0)
                                .color(theme::LOCK_TEXT_SECONDARY),
                            );
                        });
                    });
            });
    }

    fn story_lock_screen(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().frame(egui::Frame::default().fill(self.lock_screen_bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                if let Some(texture) = &self.lock_screen_image {
                    let art_width = 260.0_f32.min(ui.available_width());
                    // The source artwork has a blank strip below the chest. Crop it
                    // from the display so the title and chooser sit closer together.
                    let size = egui::vec2(art_width, art_width * 306.0 / 640.0);
                    ui.add(
                        egui::Image::new(texture)
                            .fit_to_exact_size(size)
                            .uv(egui::Rect::from_min_max(
                                egui::Pos2::ZERO,
                                egui::pos2(1.0, 306.0 / 360.0),
                            ))
                            .alt_text("A closed treasure coffer"),
                    );
                    ui.add_space(6.0);
                }
                ui.label(egui::RichText::new(APP_NAME).size(38.0).strong().color(theme::TEXT_PRIMARY));
                ui.label(egui::RichText::new("A simple, private allowance wallet").size(16.0).color(theme::LOCK_TEXT_SECONDARY));
                ui.add_space(14.0);
                // This is a desktop-first screen: keep the chooser on a deliberate,
                // stable column instead of letting the frame span the whole window.
                egui::Frame::new().fill(theme::CARD_BG).stroke(egui::Stroke::new(1.0, theme::BORDER)).corner_radius(egui::CornerRadius::same(14)).inner_margin(egui::Margin::same(20)).show(ui, |ui| {
                    ui.set_width(540.0);
                    if self.restore.as_ref().is_some_and(|restore| restore.decrypted.is_some()) {
                        self.restore_confirm_panel(ui);
                        return;
                    }
                    let is_reveal = matches!(
                        self.lock_mode,
                        LockMode::SetupReveal | LockMode::ChangeReveal
                    );
                    let is_change = matches!(
                        self.lock_mode,
                        LockMode::ChangeReveal | LockMode::ChangeConfirm
                    );
                    let heading = if is_reveal {
                        if is_change {
                            "Your replacement Coffer Story"
                        } else {
                            "Your new Coffer Story"
                        }
                    } else if matches!(
                        self.lock_mode,
                        LockMode::SetupConfirm | LockMode::ChangeConfirm
                    ) {
                        "Confirm your Coffer Story"
                    } else if self.restore.is_some() {
                        "Unlock the backup"
                    } else {
                        "Welcome back"
                    };
                    ui.label(egui::RichText::new(heading).size(20.0).strong().color(theme::TEXT_PRIMARY));
                    if let Some(restore) = &self.restore {
                        ui.label(egui::RichText::new(format!("Choose the Coffer Story that was used for {}. Nothing on this PC changes until you confirm.", restore.file_name)).size(13.0).color(theme::LOCK_TEXT_SECONDARY));
                    }
                    if is_reveal {
                        ui.label(egui::RichText::new("Cofferly generated this six-object key. Keep it private — it unlocks your encrypted ledger.").size(13.0).color(theme::LOCK_TEXT_SECONDARY));
                        ui.add_space(12.0);
                        if let Some(story) = self.pending_story {
                            ui.horizontal_wrapped(|ui| {
                                for (index, id) in story.iter().enumerate() {
                                    ui.group(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!("{}", index + 1))
                                                .strong()
                                                .color(theme::GOLD_TEXT),
                                        );
                                        ui.label(
                                            egui::RichText::new(crate::story::label(id).unwrap_or(id))
                                                .size(16.0)
                                                .strong()
                                                .color(theme::TEXT_PRIMARY),
                                        );
                                    });
                                }
                            });
                        }
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("Write or print this recovery key and store it away from the computer. Without it, the encrypted ledger cannot be recovered.").size(12.0).color(theme::NEGATIVE));
                        ui.horizontal(|ui| {
                            if ui.button("Generate another story").clicked() { self.regenerate_story(); }
                            if ui.button("Print recovery card").clicked() { self.print_recovery_card(); }
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("I wrote it down — continue")
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(theme::ACCENT_DARK),
                                )
                                .clicked()
                            {
                                self.lock_mode = if is_change {
                                    LockMode::ChangeConfirm
                                } else {
                                    LockMode::SetupConfirm
                                };
                                self.reset_story_entry();
                            }
                            if is_change && ui.button("Cancel").clicked() { self.cancel_story_change(); }
                        });
                        if self.lock_mode == LockMode::SetupReveal && self.can_start_restore() {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("Moving from another PC? Restore a Cofferly backup instead.").size(12.0).color(theme::LOCK_TEXT_SECONDARY));
                            if ui.button("Restore from backup…").clicked() { self.restore_from_backup(); }
                        }
                    } else {
                        let cooldown = self.unlock_cooldown_remaining();
                        if let Some(remaining) = cooldown {
                            ui.ctx().request_repaint_after(
                                remaining.min(std::time::Duration::from_secs(1)),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Try again in {}",
                                    crate::format_cooldown(remaining)
                                ))
                                .color(theme::NEGATIVE),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Choose the six objects in order. The grid reshuffles each time; Cofferly never reveals partial correctness.",
                                )
                                .size(13.0)
                                .color(theme::LOCK_TEXT_SECONDARY),
                            );
                        }
                        ui.add_space(8.0);
                        // `horizontal_centered` expands to the remaining height in egui.
                        // The desktop card is fixed-width, so center this known-width row
                        // explicitly without creating another expanding region.
                        let progress_width = 190.0;
                        let progress_inset = ((ui.available_width() - progress_width) / 2.0).max(0.0);
                        ui.horizontal(|ui| {
                            ui.add_space(progress_inset);
                            // Painted directly (not `ui.label`) so these decorative
                            // dots don't reach the accessibility tree as separate
                            // widgets — "N of 6 selected" below is the readable count.
                            let (dots_rect, _) = ui.allocate_exact_size(
                                egui::vec2(progress_width, 30.0),
                                egui::Sense::hover(),
                            );
                            let dot_width = progress_width / crate::story::STORY_LENGTH as f32;
                            for index in 0..crate::story::STORY_LENGTH {
                                let (mark, color) = if index < self.story_selections.len() {
                                    ("●", theme::GOLD_DARK)
                                } else {
                                    ("○", theme::TEXT_SECONDARY)
                                };
                                let center = egui::pos2(
                                    dots_rect.left() + dot_width * (index as f32 + 0.5),
                                    dots_rect.center().y,
                                );
                                ui.painter().text(
                                    center,
                                    egui::Align2::CENTER_CENTER,
                                    mark,
                                    egui::FontId::proportional(25.0),
                                    color,
                                );
                            }
                        });
                        ui.label(
                            egui::RichText::new(format!(
                                "{} of {} selected",
                                self.story_selections.len(),
                                crate::story::STORY_LENGTH
                            ))
                            .size(12.0)
                            .color(theme::TEXT_SECONDARY),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!self.unlocking, egui::Button::new("Clear"))
                                .clicked()
                            {
                                self.reset_story_entry();
                            }
                            if ui
                                .add_enabled(
                                    !self.unlocking && !self.story_selections.is_empty(),
                                    egui::Button::new("Remove last"),
                                )
                                .clicked()
                            {
                                self.remove_last_story_selection();
                            }
                            match self.lock_mode {
                                LockMode::SetupConfirm
                                    if ui
                                        .add_enabled(!self.unlocking, egui::Button::new("Back"))
                                        .clicked() =>
                                {
                                    self.back_to_story_reveal();
                                }
                                LockMode::ChangeConfirm => {
                                    if ui
                                        .add_enabled(!self.unlocking, egui::Button::new("Back"))
                                        .clicked()
                                    {
                                        self.back_to_story_reveal();
                                    }
                                    if ui
                                        .add_enabled(!self.unlocking, egui::Button::new("Cancel"))
                                        .clicked()
                                    {
                                        self.cancel_story_change();
                                    }
                                }
                                _ => {}
                            }
                            if self.restore.is_some()
                                && ui
                                    .add_enabled(!self.unlocking, egui::Button::new("Cancel restore"))
                                    .clicked()
                            {
                                self.cancel_restore();
                            }
                        });
                        if ui.input(|input| input.key_pressed(egui::Key::Backspace)) {
                            self.remove_last_story_selection();
                        }
                        ui.add_space(8.0);
                        egui::Grid::new("story_objects").num_columns(6).spacing([8.0, 8.0]).show(ui, |ui| {
                            // `&'static str` is Copy, so indexing here is a cheap
                            // copy per tile rather than cloning the whole Vec.
                            for index in 0..self.display_order.len() {
                                let id = self.display_order[index];
                                let already_picked = self.story_selections.contains(&id);
                                let enabled =
                                    cooldown.is_none() && !self.unlocking && !already_picked;
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(82.0, 64.0),
                                    egui::Sense::click(),
                                );
                                let label = crate::story::label(id).unwrap_or(id);
                                let (fill, stroke, text_color, focus_ring) =
                                    theme::story_tile_chrome(
                                        enabled,
                                        response.hovered(),
                                        response.has_focus(),
                                    );
                                ui.painter().rect(
                                    rect,
                                    egui::CornerRadius::same(8),
                                    fill,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                                if let Some(ring) = focus_ring {
                                    ui.painter().rect_stroke(
                                        rect,
                                        egui::CornerRadius::same(8),
                                        ring,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if let Some(texture) = self.story_icon_textures.get(id) {
                                    draw_story_icon(ui, texture, response.rect);
                                }
                                ui.painter().text(
                                    rect.center_bottom() - egui::vec2(0.0, 6.0),
                                    egui::Align2::CENTER_BOTTOM,
                                    label,
                                    egui::FontId::proportional(11.0),
                                    text_color,
                                );
                                let accessible_label = format!("Coffer Story object: {label}");
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        enabled,
                                        accessible_label.clone(),
                                    )
                                });
                                response.clone().on_hover_text(accessible_label);
                                if enabled && response.clicked() {
                                    self.select_story_object(id);
                                }
                                if index % 6 == 5 { ui.end_row(); }
                            }
                        });
                    }
                });
                ui.add_space(10.0);
                let status_color = match self.status.severity {
                    StatusSeverity::Error => theme::NEGATIVE,
                    StatusSeverity::Success => theme::POSITIVE,
                    StatusSeverity::Info => theme::LOCK_TEXT_SECONDARY,
                };
                crate::show_live_status(
                    ui,
                    "story_lock_status",
                    &self.status.text,
                    status_color,
                    13.0,
                    false,
                    self.status.severity,
                );
                ui.label(egui::RichText::new("Local-only  •  No account  •  No cloud sync").size(12.0).color(theme::LOCK_TEXT_SECONDARY));
            }));
        });
    }

    fn rotunda_lock_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let confirming_restore = self
            .restore
            .as_ref()
            .is_some_and(|restore| restore.decrypted.is_some());
        match self.lock_mode {
            _ if confirming_restore => crate::forget_typed_recovery_code(&ctx),
            LockMode::RotundaSetup
            | LockMode::RotundaReveal
            | LockMode::RecoveryShow
            | LockMode::UpgradeIntro => {
                crate::forget_typed_recovery_code(&ctx);
            }
            // Screens that take a key keep Space for peeking.
            _ => self.begin_rotunda_frame(&ctx),
        }
        // Taken before the rows run, so a list opened this frame first draws in the next one
        // and does not also react to the Enter that opened it.
        let chooser = self.rotunda.as_ref().and_then(|screen| screen.chooser);

        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(self.lock_screen_bg))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(APP_NAME)
                                .size(30.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        egui::Frame::new()
                            .fill(theme::CARD_BG)
                            .stroke(egui::Stroke::new(1.0, theme::BORDER))
                            .corner_radius(egui::CornerRadius::same(14))
                            .inner_margin(egui::Margin::same(16))
                            .show(ui, |ui| {
                                ui.set_width(ROTUNDA_CARD_WIDTH);
                                match self.lock_mode {
                                    _ if confirming_restore => self.restore_confirm_panel(ui),
                                    LockMode::UpgradeIntro => self.upgrade_intro_panel(ui),
                                    LockMode::RotundaSetup => self.rotunda_setup_panel(ui),
                                    LockMode::RotundaReveal => self.layout_reveal_panel(ui),
                                    LockMode::RecoveryShow => self.recovery_show_panel(ui),
                                    LockMode::RotundaRecovery | LockMode::RecoveryConfirm => {
                                        self.recovery_code_panel(ui);
                                    }
                                    _ => self.rotunda_panel(ui),
                                }
                            });
                        ui.add_space(6.0);
                        let status_color = match self.status.severity {
                            StatusSeverity::Error => theme::NEGATIVE,
                            StatusSeverity::Success => theme::POSITIVE,
                            StatusSeverity::Info => theme::LOCK_TEXT_SECONDARY,
                        };
                        crate::show_live_status(
                            ui,
                            "rotunda_lock_status",
                            &self.status.text,
                            status_color,
                            13.0,
                            false,
                            self.status.severity,
                        );
                        ui.label(
                            egui::RichText::new("Local-only  •  No account  •  No cloud sync")
                                .size(12.0)
                                .color(theme::LOCK_TEXT_SECONDARY),
                        );
                    });
                });
            });

        if let Some(pedestal) = chooser {
            self.object_list(&ctx, pedestal);
        }
    }

    /// The heading, and either the time left in a cooldown or `guidance`.
    fn rotunda_heading(&self, ui: &mut egui::Ui, heading: &str, guidance: &str) {
        ui.label(
            egui::RichText::new(heading)
                .size(20.0)
                .strong()
                .color(theme::TEXT_PRIMARY),
        );
        if let Some(remaining) = self.rotunda_cooldown_remaining() {
            ui.ctx()
                .request_repaint_after(remaining.min(std::time::Duration::from_secs(1)));
            ui.label(
                egui::RichText::new(format!(
                    "Try again in {}",
                    crate::format_cooldown(remaining)
                ))
                .color(theme::NEGATIVE),
            );
        } else {
            ui.label(
                egui::RichText::new(guidance)
                    .size(13.0)
                    .color(theme::LOCK_TEXT_SECONDARY),
            );
        }
    }

    /// Where a layout is entered: in the 3D chamber, or as a list of every pedestal.
    fn rotunda_panel(&mut self, ui: &mut egui::Ui) {
        let Some(screen) = &self.rotunda else {
            // The header could not be read; the status line says so.
            ui.label("Changes are disabled. Move the file aside to start fresh.");
            return;
        };
        let mut guidance = format!(
            "Choose a pedestal, then its object, until {} are placed. Hold Space to peek.",
            screen.k()
        );
        if let Some(restore) = &self.restore {
            guidance = format!("{} {guidance}", restore_guidance(&restore.file_name));
        }
        let progress = screen.progress_text();
        let announcement = screen.announcement().to_owned();
        let complete = screen.is_complete();
        let any_placed = screen.placed() > 0;
        let alcoves = screen.alcoves();
        let input_enabled = self.rotunda_input_enabled();
        let confirming = self.lock_mode == LockMode::RotundaConfirm;
        let heading = if confirming {
            "Confirm your layout"
        } else if self.restore.is_some() {
            "Unlock the backup"
        } else {
            "Welcome back"
        };
        if self.forced_view != Some(View::List) {
            // First in tab order.
            let other = match (self.list_view, self.scene_view(ui.ctx())) {
                (false, _) => "List view",
                (true, View::Chamber) => "3D view",
                (true, _) => "Chamber view",
            };
            if ui.button(other).clicked() {
                self.list_view = !self.list_view;
            }
        }
        self.rotunda_heading(ui, heading, &guidance);

        crate::show_live_status(
            ui,
            "rotunda_progress",
            &progress,
            theme::TEXT_PRIMARY,
            14.0,
            true,
            StatusSeverity::Info,
        );
        placement_announcement(ui, &announcement);

        if self.chamber_visible() {
            self.chamber_view(ui, input_enabled);
        } else {
            egui::Grid::new("rotunda_alcoves")
                .num_columns(4)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    for (index, pedestals) in alcoves.into_iter().enumerate() {
                        self.alcove_group(ui, pedestals, input_enabled);
                        if index % 4 == 3 {
                            ui.end_row();
                        }
                    }
                });
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let seal = egui::Button::new(
                egui::RichText::new("Seal")
                    .strong()
                    .color(egui::Color32::WHITE),
            )
            .fill(theme::ACCENT_DARK)
            .min_size(egui::vec2(120.0, 36.0));
            if ui.add_enabled(input_enabled && complete, seal).clicked() {
                self.seal_rotunda();
            }
            self.hold_to_peek_button(ui);
            if ui
                .add_enabled(
                    !self.unlocking && any_placed,
                    egui::Button::new("Clear all"),
                )
                .clicked()
            {
                self.clear_rotunda_entry();
            }
            if confirming {
                if ui
                    .add_enabled(!self.unlocking, egui::Button::new("Back"))
                    .clicked()
                {
                    self.back_to_layout();
                }
                self.cancel_enrollment_button(ui);
            } else if ui
                .add_enabled(!self.unlocking, egui::Button::new("Use Recovery Code"))
                .clicked()
            {
                self.show_recovery_code_entry();
            }
            self.cancel_restore_button(ui);
        });
    }

    /// The chamber, with the selected alcove's rows beside it. The rows reach every pedestal,
    /// including one that stands hidden behind an object.
    fn chamber_view(&mut self, ui: &mut egui::Ui, enabled: bool) {
        ui.horizontal_top(|ui| {
            self.chamber_canvas(ui);
            ui.vertical(|ui| {
                let Some(selected) = self.rotunda.as_ref().map(|screen| screen.selected()) else {
                    return;
                };
                let group: Vec<_> = crate::rotunda::PedestalId::all()
                    .filter(|at| at.alcove() == selected.alcove())
                    .collect();
                if let Ok(group) = group.try_into() {
                    self.alcove_group(ui, group, enabled);
                }
                ui.add_space(6.0);
                for (label, alcoves) in [("Turn left", -1), ("Turn right", 1)] {
                    let button =
                        egui::Button::new(label).min_size(egui::vec2(ROTUNDA_ROW_WIDTH, 32.0));
                    if ui.add_enabled(!self.unlocking, button).clicked() {
                        if let Some(screen) = self.rotunda.as_mut() {
                            screen.turn_chamber(alcoves);
                        }
                    }
                }
                ui.label(
                    egui::RichText::new("Drag or use the arrow keys to look around.")
                        .size(12.0)
                        .color(theme::LOCK_TEXT_SECONDARY),
                );
            });
        });
    }

    fn chamber_canvas(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (_, rect) = ui.allocate_space(CHAMBER_SIZE);
        // Not a Tab stop: the rows beside it do the same from the keyboard.
        let response = ui.interact(
            rect,
            egui::Id::unique("rotunda_chamber"),
            egui::Sense::CLICK | egui::Sense::DRAG,
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Rotunda chamber"));

        let clicked = response
            .clicked()
            .then(|| response.interact_pointer_pos())
            .flatten()
            .and_then(|pointer| self.rotunda.as_ref()?.pedestal_under(pointer));
        if let Some(pedestal) = clicked {
            self.open_object_list(pedestal);
        }
        let view = self.scene_view(&ctx);
        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };
        if response.dragged() && !self.unlocking {
            screen.drag_chamber(response.drag_delta());
        }
        let camera = screen.aim_chamber(&ctx, rect);
        let hover = response
            .hover_pos()
            .filter(|_| !response.dragged())
            .and_then(|pointer| screen.pedestal_under(pointer));
        if hover.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let selected = screen.selected();
        let focused = ctx.memory(|m| m.has_focus(crate::rotunda_unlock::row_id(selected)));
        let marks = crate::rotunda::Marks {
            hover,
            focus: focused.then_some(selected),
        };
        match (view, self.chamber.as_ref()) {
            (View::Chamber, Some(chamber)) => {
                let pixels = rect.size() * ctx.pixels_per_point();
                if let Some(frame) = screen.chamber_frame(&camera, pixels, marks) {
                    ui.painter().add(chamber.paint(&ctx, rect, frame));
                }
            }
            _ => {
                let icon = |object: Option<crate::rotunda::ObjectId>| {
                    let texture = match object {
                        Some(object) => self.story_icon_textures.get(object.id()),
                        None => self.capsule_texture.as_ref(),
                    };
                    texture.map(egui::TextureHandle::id)
                };
                ui.painter_at(rect)
                    .extend(screen.painter_shapes(&camera, rect, marks, icon));
            }
        }
        let name = hover.unwrap_or(selected).name();
        let galley = ui.painter().layout_no_wrap(
            name,
            egui::FontId::proportional(14.0),
            egui::Color32::WHITE,
        );
        let at = rect.left_bottom() + egui::vec2(12.0, -12.0 - galley.size().y);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(at, galley.size()).expand(5.0),
            egui::CornerRadius::same(6),
            egui::Color32::from_black_alpha(170),
        );
        ui.painter().galley(at, galley, egui::Color32::WHITE);
    }

    fn cancel_restore_button(&mut self, ui: &mut egui::Ui) {
        if self.restore.is_some()
            && ui
                .add_enabled(!self.unlocking, egui::Button::new("Cancel restore"))
                .clicked()
        {
            crate::forget_typed_recovery_code(ui.ctx());
            self.cancel_restore();
        }
    }

    fn cancel_enrollment_button(&mut self, ui: &mut egui::Ui) {
        let label = if self.upgrading_from_pin() {
            "Cancel migration"
        } else {
            "Cancel"
        };
        if ui
            .add_enabled(!self.unlocking, egui::Button::new(label))
            .clicked()
        {
            crate::forget_typed_recovery_code(ui.ctx());
            self.cancel_enrollment();
        }
    }

    fn show_layout_button(&mut self, ui: &mut egui::Ui) {
        let left = self.layout_budget.left();
        let enabled = self.save_enabled && !self.unlocking && left > 0;
        ui.add_space(10.0);
        if ui
            .add_enabled(enabled, primary_button("Show my layout"))
            .clicked()
        {
            self.start_rotunda_setup();
        }
        if self.layout_budget.is_used() {
            ui.label(
                egui::RichText::new(format!("{left} left"))
                    .size(12.0)
                    .color(theme::TEXT_SECONDARY),
            );
        }
        if left == 0 {
            ui.label("Close and reopen Cofferly to start again.");
        }
    }

    /// Moving an older vault: what will happen, before anything is created.
    fn upgrade_intro_panel(&mut self, ui: &mut egui::Ui) {
        let old_key = if self.upgrading_from_pin() {
            "PIN"
        } else {
            "Coffer Story"
        };
        self.rotunda_heading(
            ui,
            "Upgrade to the Coffer Rotunda",
            "Cofferly creates a layout of objects for you to remember, and a Recovery Code to print. Your wallets stay the same.",
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(format!(
                "Your {old_key} opens this vault until you have confirmed both. Cofferly then keeps a copy of the old vault, which your {old_key} still opens."
            ))
            .size(13.0)
            .color(theme::LOCK_TEXT_SECONDARY),
        );
        self.show_layout_button(ui);
        ui.add_space(8.0);
        self.cancel_enrollment_button(ui);
    }

    /// Offered beside the status line after a Coffer Story unlock.
    pub fn upgrade_card(&mut self, ui: &mut egui::Ui) {
        if self.upgrade_card_dismissed || !self.can_upgrade() {
            return;
        }
        egui::Frame::new()
            .fill(theme::CARD_BG)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Upgrade to the Coffer Rotunda (stronger key, printed Recovery Code)",
                        )
                        .size(12.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                    );
                    ui.horizontal(|ui| {
                        if ui.add(primary_button("Upgrade now")).clicked() {
                            self.begin_upgrade();
                        }
                        if ui.button("Not now").clicked() {
                            self.upgrade_card_dismissed = true;
                            self.set_status_info(
                                "You can upgrade later in Settings → Coffer Story.",
                            );
                        }
                    });
                });
            });
    }

    /// First run: nothing is created until the parent asks for it.
    fn rotunda_setup_panel(&mut self, ui: &mut egui::Ui) {
        self.rotunda_heading(
            ui,
            "Set up the Coffer Rotunda",
            "Cofferly creates a layout of objects for you to remember, and a Recovery Code to print.",
        );
        self.show_layout_button(ui);
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Moving from another PC? Restore a Cofferly backup instead.")
                .size(12.0)
                .color(theme::LOCK_TEXT_SECONDARY),
        );
        if ui
            .add_enabled(
                self.can_start_restore(),
                egui::Button::new("Restore from backup…"),
            )
            .clicked()
        {
            self.restore_from_backup();
        }
    }

    /// The one screen that shows a layout.
    fn layout_reveal_panel(&mut self, ui: &mut egui::Ui) {
        let Some(enrollment) = &self.enrollment else {
            return;
        };
        let guidance = if enrollment.is_rewrap() {
            "Remember where each object stands. Your old layout stops working once this one is confirmed. Your Recovery Code stays the same."
        } else {
            "Remember where each object stands. Order does not matter. Cofferly never prints this layout."
        };
        self.rotunda_heading(ui, "Your new Rotunda layout", guidance);
        ui.add_space(10.0);
        if let Some(layout) = enrollment.layout() {
            ui.horizontal_wrapped(|ui| {
                for (pedestal, object) in layout.placements() {
                    ui.group(|ui| {
                        ui.set_width(150.0);
                        ui.vertical_centered(|ui| {
                            if let Some(texture) = self.story_icon_textures.get(object.id()) {
                                ui.add(
                                    egui::Image::new(texture)
                                        .fit_to_exact_size(egui::vec2(48.0, 48.0)),
                                );
                            }
                            ui.label(
                                egui::RichText::new(object.label())
                                    .size(16.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new(pedestal.name())
                                    .size(13.0)
                                    .color(theme::GOLD_TEXT),
                            );
                        });
                    });
                }
            });
        }
        ui.add_space(10.0);
        let left = self.layout_budget.left();
        ui.horizontal(|ui| {
            if ui.add(primary_button("I know it — continue")).clicked() {
                self.continue_from_layout();
            }
            if ui
                .add_enabled(left > 0, egui::Button::new("Show a different layout"))
                .clicked()
            {
                if let Err(err) = self.show_another_layout() {
                    self.set_status_err(err);
                }
            }
            ui.label(format!("{left} left"));
            self.cancel_enrollment_button(ui);
        });
    }

    fn recovery_show_panel(&mut self, ui: &mut egui::Ui) {
        self.rotunda_heading(
            ui,
            "Your Recovery Code",
            "It opens your vault if you forget your layout. Print it or write it down, and store it away from the computer.",
        );
        let Some(enrollment) = self.enrollment.as_mut() else {
            return;
        };
        ui.add_space(10.0);
        if let Some(code) = enrollment.code() {
            ui.label(
                egui::RichText::new(code.display_text().as_str())
                    .size(22.0)
                    .strong()
                    .monospace()
                    .color(theme::TEXT_PRIMARY),
            );
        }
        ui.add_space(10.0);
        ui.checkbox(
            &mut enrollment.acknowledged,
            "I printed it or wrote it down",
        );
        let acknowledged = enrollment.acknowledged;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Print recovery card").clicked() {
                self.print_recovery_code_card();
            }
            if ui
                .add_enabled(acknowledged, primary_button("Continue"))
                .clicked()
            {
                self.continue_from_recovery_code();
            }
            self.cancel_enrollment_button(ui);
        });
    }

    /// Shows placements while the pointer is held on it. `begin_rotunda_frame` reads the
    /// press, so there is nothing to do with the response here.
    fn hold_to_peek_button(&self, ui: &mut egui::Ui) {
        let (_, rect) = ui.allocate_space(egui::vec2(130.0, 36.0));
        let response = ui.interact(
            rect,
            crate::rotunda_unlock::hold_button_id(),
            egui::Sense::click_and_drag(),
        );
        let (fill, stroke, text_color, ring) =
            theme::story_tile_chrome(true, response.hovered(), response.has_focus());
        paint_tile(ui, rect, fill, stroke, ring);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Hold to peek",
            egui::FontId::proportional(14.0),
            text_color,
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Hold to peek"));
    }

    fn alcove_group(
        &mut self,
        ui: &mut egui::Ui,
        pedestals: [crate::rotunda::PedestalId; 3],
        enabled: bool,
    ) {
        let alcove = crate::rotunda::ALCOVES[usize::from(pedestals[0].alcove())];
        ui.vertical(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Group);
                node.set_label(alcove);
            });
            ui.spacing_mut().item_spacing.y = 3.0;
            // Painted, not a label: the group already carries this name.
            let (_, title) = ui.allocate_space(egui::vec2(ROTUNDA_ROW_WIDTH, 18.0));
            ui.painter().text(
                title.left_center(),
                egui::Align2::LEFT_CENTER,
                alcove,
                egui::FontId::proportional(13.0),
                theme::GOLD_TEXT,
            );
            for pedestal in pedestals {
                self.pedestal_row(ui, pedestal, enabled);
            }
        });
    }

    fn pedestal_row(
        &mut self,
        ui: &mut egui::Ui,
        pedestal: crate::rotunda::PedestalId,
        enabled: bool,
    ) {
        use crate::rotunda_unlock::{row_id, FocusTarget};

        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };
        let value = screen.row_value(pedestal);
        let mark = match (screen.is_filled(pedestal), screen.peeking()) {
            (false, _) => "○",
            (true, false) => "●",
            (true, true) => value,
        };
        let take_focus = screen.focus_next == Some(FocusTarget::Row(pedestal));
        if take_focus {
            screen.focus_next = None;
        }

        let response = ui
            .add_enabled_ui(enabled, |ui| {
                let (_, rect) = ui.allocate_space(egui::vec2(ROTUNDA_ROW_WIDTH, 30.0));
                ui.interact(rect, row_id(pedestal), egui::Sense::click())
            })
            .inner;
        let rect = response.rect;
        let (fill, stroke, text_color, ring) =
            theme::story_tile_chrome(enabled, response.hovered(), response.has_focus());
        paint_tile(ui, rect, fill, stroke, ring);
        let tier = crate::rotunda::TIERS[usize::from(pedestal.tier())];
        ui.painter().text(
            rect.left_center() + egui::vec2(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            tier,
            egui::FontId::proportional(13.0),
            text_color,
        );
        ui.painter().text(
            rect.right_center() - egui::vec2(10.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            mark,
            egui::FontId::proportional(14.0),
            text_color,
        );
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(
                egui::Role::Button,
                enabled,
                format!("{} pedestal", pedestal.name()),
            );
            info.current_text_value = Some(value.to_owned());
            info
        });
        if take_focus {
            response.request_focus();
            response.scroll_to_me(None);
        } else if response.gained_focus() {
            response.scroll_to_me(None);
        }
        if response.clicked() {
            self.open_object_list(pedestal);
        }
    }

    fn object_list(&mut self, ctx: &egui::Context, pedestal: crate::rotunda::PedestalId) {
        let Some(screen) = &self.rotunda else {
            return;
        };
        if screen.chooser != Some(pedestal) {
            return;
        }
        let wheel = screen.wheel.clone();
        let filled = screen.is_filled(pedestal);
        let heading = format!("Object for {}", pedestal.name());

        let modal = egui::Modal::new(egui::Id::unique("rotunda_objects")).show(ctx, |ui| {
            ui.set_width(540.0);
            ui.label(
                egui::RichText::new(&heading)
                    .size(18.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            ui.scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::ListBox);
                    node.set_label(heading.as_str());
                });
                egui::Grid::new("rotunda_object_grid")
                    .num_columns(crate::rotunda_unlock::OBJECT_COLUMNS)
                    .spacing([8.0, 8.0])
                    .show(ui, |ui| {
                        for (index, id) in wheel.into_iter().enumerate() {
                            self.object_option(ui, pedestal, id);
                            if index % crate::rotunda_unlock::OBJECT_COLUMNS
                                == crate::rotunda_unlock::OBJECT_COLUMNS - 1
                            {
                                ui.end_row();
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(filled, egui::Button::new("Clear this pedestal"))
                    .clicked()
                {
                    self.clear_pedestal(pedestal);
                }
                if ui.button("Cancel").clicked() {
                    self.close_object_list();
                }
            });
        });
        // Escape was handled before the list was drawn, so this is a click outside it.
        if modal.backdrop_response.clicked() {
            self.close_object_list();
        }
    }

    fn object_option(
        &mut self,
        ui: &mut egui::Ui,
        pedestal: crate::rotunda::PedestalId,
        id: &'static str,
    ) {
        use crate::rotunda_unlock::{object_id, FocusTarget};

        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };
        let enabled = !screen.is_used(id);
        let take_focus = screen.focus_next == Some(FocusTarget::Object(id));
        if take_focus {
            screen.focus_next = None;
        }
        let label = crate::story::label(id).unwrap_or(id);

        let response = ui
            .add_enabled_ui(enabled, |ui| {
                let (_, rect) = ui.allocate_space(egui::vec2(82.0, 56.0));
                ui.interact(rect, object_id(id), egui::Sense::click())
            })
            .inner;
        let (fill, stroke, text_color, ring) =
            theme::story_tile_chrome(enabled, response.hovered(), response.has_focus());
        paint_tile(ui, response.rect, fill, stroke, ring);
        if let Some(texture) = self.story_icon_textures.get(id) {
            draw_story_icon(ui, texture, response.rect);
        }
        ui.painter().text(
            response.rect.center_bottom() - egui::vec2(0.0, 5.0),
            egui::Align2::CENTER_BOTTOM,
            label,
            egui::FontId::proportional(11.0),
            text_color,
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, enabled, label));
        if take_focus {
            response.request_focus();
        }
        if response.clicked() {
            self.place_object(pedestal, id);
        }
    }

    fn recovery_code_panel(&mut self, ui: &mut egui::Ui) {
        use crate::rotunda_unlock::{recovery_field_id, FocusTarget, RECOVERY_INPUT_CHARS};

        let confirming = self.lock_mode == LockMode::RecoveryConfirm;
        let (heading, action) = if confirming {
            ("Confirm your Recovery Code", "Confirm")
        } else {
            ("Use Recovery Code", "Unlock")
        };
        let mut guidance = "Spaces, hyphens and letter case do not matter.".to_owned();
        if let Some(restore) = &self.restore {
            guidance = format!("{} {guidance}", restore_guidance(&restore.file_name));
        }
        self.rotunda_heading(ui, heading, &guidance);
        let enabled = self.rotunda_input_enabled();
        let Some(screen) = self.rotunda.as_mut() else {
            return;
        };
        let take_focus = screen.focus_next == Some(FocusTarget::RecoveryCode);
        if take_focus {
            screen.focus_next = None;
        }
        let cloaked = !screen.peeking();
        ui.add_space(8.0);
        let label = ui.label("Recovery Code");
        let field = ui
            .add_enabled(
                enabled,
                egui::TextEdit::singleline(&mut *screen.recovery_input)
                    .id(recovery_field_id())
                    .password(cloaked)
                    .char_limit(RECOVERY_INPUT_CHARS)
                    .desired_width(360.0),
            )
            .labelled_by(label.id);
        if take_focus {
            field.request_focus();
        }
        let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let has_text = !screen.recovery_input.is_empty();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let unlock = ui.add_enabled(enabled && has_text, egui::Button::new(action));
            if unlock.clicked() || (submitted && has_text) {
                self.submit_recovery_code();
            }
            self.hold_to_peek_button(ui);
            if confirming {
                if ui
                    .add_enabled(!self.unlocking, egui::Button::new("Back"))
                    .clicked()
                {
                    self.back_to_recovery_code();
                }
                self.cancel_enrollment_button(ui);
            } else if ui
                .add_enabled(!self.unlocking, egui::Button::new("Back to the Rotunda"))
                .clicked()
            {
                self.show_rotunda_entry();
            }
            self.cancel_restore_button(ui);
        });
    }

    /// Restore step 3: show the backup's wallets and confirm the replace.
    fn restore_confirm_panel(&mut self, ui: &mut egui::Ui) {
        let Some(restore) = &self.restore else {
            return;
        };
        let Some((data, _)) = &restore.decrypted else {
            return;
        };
        let file_name = restore.file_name.clone();
        let replaces = restore.replaces_wallets;
        let wallets: Vec<(String, i64)> = data
            .wallets
            .iter()
            .map(|wallet| (wallet.child_name.clone(), wallet.current_balance_cents()))
            .collect();

        ui.label(
            egui::RichText::new("Restore this backup?")
                .size(20.0)
                .strong()
                .color(theme::TEXT_PRIMARY),
        );
        ui.label(
            egui::RichText::new(format!(
                "{file_name} has {}:",
                crate::wallet_count_label(wallets.len())
            ))
            .size(13.0)
            .color(theme::LOCK_TEXT_SECONDARY),
        );
        ui.add_space(8.0);
        for (name, balance) in &wallets {
            ui.label(
                egui::RichText::new(format!("{name} — {}", format_money(*balance)))
                    .size(14.0)
                    .color(theme::TEXT_PRIMARY),
            );
        }
        ui.add_space(10.0);
        let warning = if replaces == 0 {
            "This PC has no wallets yet. The backup becomes this PC's vault.".to_owned()
        } else {
            format!(
                "This replaces {} on this PC. The current vault is kept as a pre-restore copy next to it.",
                crate::wallet_count_label(replaces)
            )
        };
        ui.label(
            egui::RichText::new(warning)
                .size(12.0)
                .strong()
                .color(theme::NEGATIVE),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Replace and open backup")
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(theme::ACCENT_DARK),
                )
                .clicked()
            {
                self.confirm_restore();
            }
            if ui.button("Cancel restore").clicked() {
                self.cancel_restore();
            }
        });
    }

    pub fn wallet_header(&mut self, ui: &mut egui::Ui) {
        let wallet = self.selected_wallet();
        let name = wallet.child_name.clone();
        let balance = wallet.current_balance_cents();
        let goal = wallet.savings_goal_progress();

        ui.columns(3, |columns| {
            columns[0].add_space(31.0);
            columns[0].vertical(|ui| {
                ui.label(
                    egui::RichText::new(&name)
                        .size(26.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new("Available balance")
                        .size(12.0)
                        .color(theme::TEXT_SECONDARY),
                );
            });

            columns[1].with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                if let Some(texture) = &self.open_coffer_image {
                    egui::Frame::new()
                        .fill(theme::APP_BG)
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Image::new(texture)
                                    .fit_to_exact_size(egui::vec2(142.0, 120.0))
                                    .texture_options(egui::TextureOptions::NEAREST)
                                    .alt_text("An open treasure chest overflowing with gold coins"),
                            );
                        });
                }
            });

            columns[2].add_space(27.0);
            columns[2].with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                ui.label(
                    egui::RichText::new(format_money(balance))
                        .size(32.0)
                        .strong()
                        .color(balance_color(balance)),
                );
                ui.label(
                    egui::RichText::new("Ready to save or spend")
                        .size(11.0)
                        .color(theme::TEXT_SECONDARY),
                );
            });
        });

        if let Some(progress) = goal {
            let label = progress.label();
            let accessible = progress.accessible_label(&name);
            ui.add_space(8.0);
            ui.add(
                egui::ProgressBar::new(progress.fraction)
                    .desired_height(12.0)
                    .fill(if progress.reached {
                        theme::POSITIVE
                    } else {
                        theme::ACCENT
                    })
                    // Square caps so a 0% (negative or empty) balance stays empty.
                    .corner_radius(egui::CornerRadius::ZERO),
            )
            .widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(
                    egui::Role::ProgressIndicator,
                    true,
                    accessible.clone(),
                );
                info.value = Some((progress.fraction as f64 * 100.0).floor());
                info
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(label)
                    .size(13.0)
                    .color(if progress.reached {
                        theme::POSITIVE
                    } else {
                        theme::TEXT_SECONDARY
                    }),
            );
        }
    }

    pub fn show_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }

        let selected_name = self.selected_wallet().child_name.clone();
        let starting_balance = self.selected_wallet().starting_balance_cents;
        let weekly_allowance = self.selected_wallet().weekly_allowance;
        let savings_goal = self.selected_wallet().savings_goal_cents;
        let has_entries = !self.selected_wallet().entries.is_empty();
        let can_delete_wallet = self.data.wallets.len() > 1;
        let modal_width = settings_modal_width(ctx.content_rect().width());
        let scroll_height = settings_scroll_height(ctx.content_rect().height(), self.capturing);
        let mut close_requested = false;

        let response = egui::Modal::new(egui::Id::unique("settings_modal"))
            .backdrop_color(egui::Color32::from_black_alpha(96))
            .frame(
                egui::Frame::new()
                    .fill(theme::CARD_BG)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .corner_radius(egui::CornerRadius::same(16))
                    .inner_margin(egui::Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(modal_width);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Settings")
                                .size(23.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new("Manage wallets, history, and parent access")
                                .size(12.0)
                                .color(theme::TEXT_SECONDARY),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_sized([76.0, 36.0], egui::Button::new("Close"))
                            .clicked()
                        {
                            close_requested = true;
                        }
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .id_salt("settings_content")
                    .auto_shrink([false, false])
                    .max_height(scroll_height)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        settings_section(
                            ui,
                            &format!("{selected_name}'s wallet"),
                            "Update this wallet without changing its transaction history.",
                            theme::CARD_BG,
                            egui::Stroke::new(1.0, theme::BORDER),
                            theme::TEXT_PRIMARY,
                            |ui| {
                                settings_field_label(ui, "Wallet name");
                                let rename_ready = valid_child_name(self.child_name_input.trim())
                                    && self.child_name_input.trim() != selected_name
                                    && !child_name_taken(
                                        &self.data.wallets,
                                        self.child_name_input.trim(),
                                        Some(self.selected_wallet),
                                    );
                                settings_input_action_row(ui, 112.0, |ui, input_width| {
                                    ui.add_sized(
                                        [input_width, 38.0],
                                        egui::TextEdit::singleline(&mut self.child_name_input)
                                            .hint_text(&selected_name)
                                            .char_limit(40),
                                    )
                                    .widget_info(|| text_edit_info(WALLET_NAME_LABEL));
                                    if ui
                                        .add_enabled(
                                            rename_ready,
                                            egui::Button::new("Save name")
                                                .min_size(egui::vec2(112.0, 38.0)),
                                        )
                                        .clicked()
                                    {
                                        self.rename_selected_child();
                                    }
                                });

                                ui.add_space(12.0);
                                settings_field_label(ui, "Starting balance");
                                ui.label(
                                    egui::RichText::new(
                                        "Changes the opening balance; existing entries stay intact.",
                                    )
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                                );
                                ui.add_space(4.0);
                                let balance_ready = self.starting_balance_save_ready();
                                settings_input_action_row(ui, 112.0, |ui, input_width| {
                                    ui.add_sized(
                                        [input_width, 38.0],
                                        egui::TextEdit::singleline(
                                            &mut self.starting_balance_input,
                                        )
                                        .hint_text(format_money_input(starting_balance)),
                                    )
                                    .widget_info(|| text_edit_info(STARTING_BALANCE_LABEL));
                                    if ui
                                        .add_enabled(
                                            balance_ready,
                                            egui::Button::new("Save balance")
                                                .min_size(egui::vec2(112.0, 38.0)),
                                        )
                                        .clicked()
                                    {
                                        self.update_starting_balance();
                                    }
                                });

                                ui.add_space(12.0);
                                settings_field_label(ui, "Weekly allowance");
                                let allowance_hint = match weekly_allowance {
                                    Some(allowance) => format!(
                                        "Posts {} every {} at unlock (turned on {}). Leave blank to turn it off.",
                                        format_money(allowance.amount_cents),
                                        allowance.weekday_name(),
                                        format_ledger_date(allowance.enabled_on)
                                    ),
                                    None => "Blank = off. Saving an amount makes today the posting weekday; the first entry is added one week from today.".to_owned(),
                                };
                                ui.label(
                                    egui::RichText::new(allowance_hint)
                                        .size(11.0)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                ui.add_space(4.0);
                                let allowance_ready = self.weekly_allowance_save_ready();
                                settings_input_action_row(ui, 112.0, |ui, input_width| {
                                    ui.add_sized(
                                        [input_width, 38.0],
                                        egui::TextEdit::singleline(
                                            &mut self.weekly_allowance_input,
                                        )
                                        .hint_text("Off"),
                                    )
                                    .widget_info(|| text_edit_info(WEEKLY_ALLOWANCE_LABEL));
                                    if ui
                                        .add_enabled(
                                            allowance_ready,
                                            egui::Button::new("Save allowance")
                                                .min_size(egui::vec2(112.0, 38.0)),
                                        )
                                        .clicked()
                                    {
                                        self.save_weekly_allowance();
                                    }
                                });

                                ui.add_space(12.0);
                                settings_field_label(ui, "Savings goal");
                                let goal_hint = match savings_goal {
                                    Some(cents) => format!(
                                        "Saving toward {}. Leave blank to clear the goal.",
                                        format_money(cents)
                                    ),
                                    None => "Optional. Leave blank for no goal.".to_owned(),
                                };
                                ui.label(
                                    egui::RichText::new(goal_hint)
                                        .size(11.0)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                ui.add_space(4.0);
                                let goal_ready = self.savings_goal_save_ready();
                                settings_input_action_row(ui, 112.0, |ui, input_width| {
                                    ui.add_sized(
                                        [input_width, 38.0],
                                        egui::TextEdit::singleline(&mut self.savings_goal_input)
                                            .hint_text("No goal"),
                                    )
                                    .widget_info(|| text_edit_info(SAVINGS_GOAL_LABEL));
                                    if ui
                                        .add_enabled(
                                            goal_ready,
                                            egui::Button::new("Save goal")
                                                .min_size(egui::vec2(112.0, 38.0)),
                                        )
                                        .clicked()
                                    {
                                        self.save_savings_goal();
                                    }
                                });

                                ui.add_space(14.0);
                                ui.separator();
                                ui.add_space(10.0);
                                settings_field_label(ui, "Latest transaction");
                                ui.label(
                                    egui::RichText::new(
                                        "Remove the newest entry. Undo remains available until the next wallet change.",
                                    )
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                                );
                                let preview = self.latest_entry_preview();
                                if let Some(p) = &preview {
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(format!("Next to remove: {p}"))
                                            .size(12.0)
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let remove_response = ui.add_enabled(
                                        has_entries,
                                        egui::Button::new("Remove latest entry")
                                            .min_size(egui::vec2(152.0, 36.0)),
                                    );
                                    if let Some(p) = &preview {
                                        let label = format!("Remove latest entry: {p}");
                                        remove_response.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::Button,
                                                has_entries,
                                                label.clone(),
                                            )
                                        });
                                        remove_response.clone().on_hover_text(label.clone());
                                    }
                                    if remove_response.clicked() {
                                        self.remove_latest_entry();
                                    }
                                    if let Some((wallet_index, amount_cents)) = self.pending_undo_summary() {
                                        let enabled =
                                            self.data.wallets.get(wallet_index).is_some();
                                        if ui
                                            .add_enabled(
                                                enabled,
                                                egui::Button::new(format!(
                                                    "Undo {}",
                                                    format_money(amount_cents)
                                                ))
                                                .min_size(egui::vec2(116.0, 36.0)),
                                            )
                                            .clicked()
                                        {
                                            self.undo_remove_entry();
                                        }
                                    }
                                });
                            },
                        );

                        ui.add_space(12.0);
                        settings_section(
                            ui,
                            "Add another child",
                            "Each child gets a separate wallet stored only on this device.",
                            theme::FAINT_BG,
                            egui::Stroke::new(1.0, theme::BORDER),
                            theme::TEXT_PRIMARY,
                            |ui| {
                                settings_field_label(ui, "Child name");
                                let add_ready = valid_child_name(self.new_child_name_input.trim())
                                    && !child_name_taken(
                                        &self.data.wallets,
                                        self.new_child_name_input.trim(),
                                        None,
                                    );
                                settings_input_action_row(ui, 112.0, |ui, input_width| {
                                    ui.add_sized(
                                        [input_width, 38.0],
                                        egui::TextEdit::singleline(&mut self.new_child_name_input)
                                            .hint_text("New child")
                                            .char_limit(40),
                                    )
                                    .widget_info(|| text_edit_info(CHILD_NAME_LABEL));
                                    if ui
                                        .add_enabled(
                                            add_ready,
                                            egui::Button::new(
                                                egui::RichText::new("Add wallet")
                                                    .strong()
                                                    .color(egui::Color32::WHITE),
                                            )
                                            .fill(theme::ACCENT_DARK)
                                            .min_size(egui::vec2(112.0, 38.0)),
                                        )
                                        .clicked()
                                    {
                                        self.add_child_wallet();
                                    }
                                });
                            },
                        );

                        ui.add_space(12.0);
                        settings_section(
                            ui,
                            "Backup",
                            "Save an encrypted copy of every wallet to a folder you choose, or restore one on this PC.",
                            theme::FAINT_BG,
                            egui::Stroke::new(1.0, theme::BORDER),
                            theme::TEXT_PRIMARY,
                            |ui| {
                                let v4 = self.session.as_ref().is_some_and(crate::VaultSession::is_v4);
                                let (key, previous_key) = if v4 {
                                    ("Rotunda layout or Recovery Code", "previous layout or Recovery Code")
                                } else {
                                    ("Coffer Story", "previous Coffer Story")
                                };
                                let (last_backup, color) = match &self.last_backup {
                                    Some(date) if self.last_backup_predates_credential => (
                                        format!("Last backup: {date} (uses your key from before the upgrade). Back up again."),
                                        theme::NEGATIVE,
                                    ),
                                    Some(date) if self.last_backup_predates_story => (
                                        format!("Last backup: {date} (uses your {previous_key}). Back up again."),
                                        theme::NEGATIVE,
                                    ),
                                    Some(date) => (format!("Last backup: {date}"), theme::TEXT_PRIMARY),
                                    None => ("Never backed up".to_owned(), theme::TEXT_PRIMARY),
                                };
                                ui.label(
                                    egui::RichText::new(last_backup)
                                        .size(12.0)
                                        .strong()
                                        .color(color),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "The backup stays encrypted. Restoring it needs the {key} that was in use when it was made.",
                                    ))
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                                );
                                ui.add_space(8.0);
                                if let Some(dest) = self.prompts.backup_overwrite().cloned() {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} already exists. Replace it with a new backup?",
                                            dest.display()
                                        ))
                                        .size(12.0)
                                        .strong()
                                        .color(theme::NEGATIVE),
                                    );
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_sized([120.0, 36.0], egui::Button::new("Replace"))
                                            .clicked()
                                        {
                                            self.back_up_vault_to(dest.clone(), true);
                                        }
                                        if ui
                                            .add_sized([82.0, 36.0], egui::Button::new("Cancel"))
                                            .clicked()
                                        {
                                            self.cancel_backup_overwrite();
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_sized([150.0, 36.0], egui::Button::new("Back up vault…"))
                                            .clicked()
                                        {
                                            self.back_up_vault();
                                        }
                                        if ui
                                            .add_sized(
                                                [178.0, 36.0],
                                                egui::Button::new("Restore from backup…"),
                                            )
                                            .clicked()
                                        {
                                            self.restore_from_backup();
                                        }
                                    });
                                }
                            },
                        );

                        ui.add_space(12.0);
                        if self.session.as_ref().is_some_and(crate::VaultSession::is_v4) {
                            settings_section(
                                ui,
                                "Coffer Rotunda",
                                "Your Rotunda layout and your Recovery Code each open this vault.",
                                theme::FAINT_BG,
                                egui::Stroke::new(1.0, theme::BORDER),
                                theme::TEXT_PRIMARY,
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(
                                            "A new Recovery Code replaces the old one. To set a new layout, lock Cofferly and unlock it with your Recovery Code.",
                                        )
                                        .size(12.0)
                                        .color(theme::TEXT_SECONDARY),
                                    );
                                    ui.add_space(8.0);
                                    if ui
                                        .add_sized(
                                            [210.0, 38.0],
                                            primary_button("Issue a new Recovery Code"),
                                        )
                                        .clicked()
                                    {
                                        self.begin_recovery_reissue();
                                    }
                                    ui.add_space(8.0);
                                    ui.checkbox(&mut self.simple_view, "Simple view")
                                        .on_hover_text(
                                            "Draw the Rotunda as a flat chamber instead of in 3D",
                                        );
                                    self.pre_v4_copy_controls(ui);
                                },
                            );
                        } else {
                            settings_section(
                                ui,
                                "Coffer Story",
                                "Your generated six-object story encrypts the local wallet file. Keep its recovery copy away from this computer.",
                                theme::FAINT_BG,
                                egui::Stroke::new(1.0, theme::BORDER),
                                theme::TEXT_PRIMARY,
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(
                                            "Cofferly does not keep a local bypass. If you lose the story and its recovery card, the encrypted ledger cannot be recovered.",
                                        )
                                        .size(12.0)
                                        .color(theme::TEXT_SECONDARY),
                                    );
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_sized(
                                                [178.0, 38.0],
                                                primary_button("Change Coffer Story"),
                                            )
                                            .clicked()
                                        {
                                            self.begin_story_change();
                                        }
                                        if ui
                                            .add_enabled(
                                                self.can_upgrade(),
                                                egui::Button::new("Upgrade…")
                                                    .min_size(egui::vec2(110.0, 38.0)),
                                            )
                                            .on_hover_text("Move this vault to the Coffer Rotunda")
                                            .clicked()
                                        {
                                            self.begin_upgrade();
                                        }
                                    });
                                },
                            );
                        }

                        ui.add_space(12.0);
                        settings_section(
                            ui,
                            "Danger zone",
                            "Deleting a wallet permanently removes its balance and transaction history.",
                            theme::ERROR_LIGHT,
                            egui::Stroke::new(1.0, theme::NEGATIVE),
                            theme::NEGATIVE,
                            |ui| {
                                if !can_delete_wallet {
                                    ui.label(
                                        egui::RichText::new(
                                            "Cofferly always keeps at least one wallet.",
                                        )
                                        .size(12.0)
                                        .color(theme::TEXT_SECONDARY),
                                    );
                                } else if self.prompts.delete_wallet_pending() {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Delete {selected_name} and every entry? This cannot be undone."
                                        ))
                                        .size(12.0)
                                        .strong()
                                        .color(theme::NEGATIVE),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_sized(
                                                [154.0, 38.0],
                                                egui::Button::new(
                                                    egui::RichText::new("Delete permanently")
                                                        .strong()
                                                        .color(egui::Color32::WHITE),
                                                )
                                                .fill(theme::NEGATIVE),
                                            )
                                            .clicked()
                                        {
                                            self.delete_selected_wallet();
                                        }
                                        if ui
                                            .add_sized(
                                                [82.0, 38.0],
                                                egui::Button::new("Cancel"),
                                            )
                                            .clicked()
                                        {
                                            self.prompts.dismiss_delete_wallet();
                                            self.set_status_info("Wallet deletion cancelled.");
                                        }
                                    });
                                } else if ui
                                    .add_sized(
                                        [142.0, 38.0],
                                        egui::Button::new(
                                            egui::RichText::new("Delete this wallet")
                                                .strong()
                                                .color(theme::NEGATIVE),
                                        )
                                        .fill(theme::ERROR_LIGHT)
                                        .stroke(egui::Stroke::new(1.0, theme::NEGATIVE)),
                                    )
                                    .clicked()
                                {
                                    self.prompts.arm_delete_wallet();
                                    self.set_status_info(format!(
                                        "Confirm deletion of {selected_name} and all its entries."
                                    ));
                                }
                            },
                        );
                    });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    let (prefix, status_color) = match self.status.severity {
                        StatusSeverity::Info => ("", theme::TEXT_SECONDARY),
                        StatusSeverity::Success => ("", theme::POSITIVE),
                        StatusSeverity::Error => ("Check: ", theme::NEGATIVE),
                    };
                    ui.vertical(|ui| {
                        ui.set_max_width((modal_width - 150.0).max(220.0));
                        ui.label(
                            egui::RichText::new(format!(
                                "Cofferly {APP_VERSION} · Changes save automatically on this device"
                            ))
                            .size(11.0)
                            .color(theme::TEXT_SECONDARY),
                        );
                        ui.label(
                            egui::RichText::new(format!("{prefix}{}", self.status.text))
                                .size(11.0)
                                .color(status_color),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_sized(
                                [104.0, 40.0],
                                egui::Button::new(
                                    egui::RichText::new("Done")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(theme::ACCENT_DARK),
                            )
                            .clicked()
                        {
                            close_requested = true;
                        }
                    });
                });
            });

        if close_requested || response.should_close() {
            self.show_settings = false;
            self.prompts.dismiss_delete_wallet();
        }
    }

    /// Removing the vault kept by an upgrade. Takes two clicks and is never done unasked.
    fn pre_v4_copy_controls(&mut self, ui: &mut egui::Ui) {
        let names: Vec<_> = self
            .removable_pre_v4_copies
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        if names.is_empty() {
            return;
        }
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(format!(
                "Kept from before the upgrade: {}. It opens with the key you used then.",
                names.join(", ")
            ))
            .size(12.0)
            .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(6.0);
        if !self.prompts.remove_pre_v4_pending() {
            if ui.button("Remove the pre-upgrade copy").clicked() {
                self.prompts.arm_remove_pre_v4();
            }
            return;
        }
        ui.label(
            egui::RichText::new("Remove it from this PC? This cannot be undone.")
                .size(12.0)
                .strong()
                .color(theme::NEGATIVE),
        );
        ui.horizontal(|ui| {
            if ui.button("Remove copy").clicked() {
                self.remove_pre_v4_copies();
            }
            if ui.button("Keep it").clicked() {
                self.prompts.dismiss_remove_pre_v4();
            }
        });
    }

    pub fn entry_form(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(theme::CARD_BG)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                if let Some(field) = self.pending_entry_focus.take() {
                    ui.memory_mut(|memory| memory.request_focus(crate::entry_field_id(field)));
                }

                let editing = self.entry_edit.is_some();
                let kind_before = self.draft.kind;

                ui.label(
                    egui::RichText::new(if editing {
                        "Correct an entry"
                    } else {
                        "Add a transaction"
                    })
                    .strong()
                    .size(15.0)
                    .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(if editing {
                        "Fix the amount, description, or date — the ledger updates in place"
                    } else {
                        "Record money in or money out"
                    })
                    .size(12.0)
                    .color(theme::TEXT_SECONDARY),
                );

                if let Some(deposit) = self.selected_wallet().latest_deposit().filter(|_| !editing) {
                    let label = format!(
                        "Repeat last deposit ({})",
                        format_money(deposit.amount_cents)
                    );
                    ui.add_space(6.0);
                    if ui
                        .add_sized([ui.available_width(), 28.0], egui::Button::new(label))
                        .on_hover_text("Prefill Money in with the newest deposit's amount and description; today's date is used")
                        .clicked()
                    {
                        self.repeat_last_deposit();
                    }
                }

                ui.add_space(6.0);

                ui.label(
                    egui::RichText::new("Transaction type")
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
                let mut kind_has_focus = false;
                ui.scope(|ui| {
                    ui.spacing_mut().button_padding.x = 4.0;
                    ui.columns(2, |columns| {
                        kind_has_focus |= paint_money_kind_button(
                            &mut columns[0],
                            crate::data::EntryKind::Deposit,
                            &mut self.draft.kind,
                            enter_pressed,
                        );
                        kind_has_focus |= paint_money_kind_button(
                            &mut columns[1],
                            crate::data::EntryKind::Deduction,
                            &mut self.draft.kind,
                            enter_pressed,
                        );
                    });
                });

                let desc_label = ui
                    .horizontal(|ui| {
                        let label = ui.label(
                            egui::RichText::new("What was it for?")
                                .size(11.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(description_length_label(
                                    &self.draft.description,
                                ))
                                .size(11.0)
                                .color(theme::TEXT_SECONDARY),
                            );
                        });
                        label
                    })
                    .inner;
                let desc_response = ui
                    .add_sized(
                        [ui.available_width(), 32.0],
                        egui::TextEdit::singleline(&mut self.draft.description)
                            .id(crate::entry_field_id(EntryFormField::Description))
                            .char_limit(100)
                            .hint_text("e.g. Weekly allowance"),
                    )
                    .labelled_by(desc_label.id);
                desc_response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        true,
                        description_length_accessible_name(&self.draft.description),
                    )
                });

                let amount_label = ui.label(
                    egui::RichText::new("Amount")
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                let amount_response = ui
                    .add_sized(
                        [ui.available_width(), 32.0],
                        egui::TextEdit::singleline(&mut self.draft.amount)
                            .id(crate::entry_field_id(EntryFormField::Amount))
                            .hint_text("$0.00"),
                    )
                    .labelled_by(amount_label.id);

                let date_label = ui.label(
                    egui::RichText::new("Date")
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                let date_response = ui
                    .horizontal(|ui| {
                        let today_width = 72.0;
                        let date_width =
                            (ui.available_width() - today_width - ui.spacing().item_spacing.x)
                                .max(80.0);
                        let response = ui.add_sized(
                            [date_width, 32.0],
                            egui::TextEdit::singleline(&mut self.draft.date_input)
                                .id(crate::entry_field_id(EntryFormField::Date))
                                .hint_text("MM/DD/YYYY or YYYY-MM-DD"),
                        )
                        .labelled_by(date_label.id);
                        if ui
                            .add_sized([today_width, 32.0], egui::Button::new("Today"))
                            .on_hover_text("Fill today's local date")
                            .clicked()
                        {
                            self.fill_entry_date_today();
                        }
                        response
                    })
                    .inner;

                if desc_response.changed()
                    || amount_response.changed()
                    || date_response.changed()
                    || self.draft.kind != kind_before
                {
                    self.prompts.dismiss_remove_edited();
                }

                let enter_submit = enter_pressed
                    && (desc_response.lost_focus()
                        || amount_response.lost_focus()
                        || date_response.lost_focus()
                        || desc_response.has_focus()
                        || amount_response.has_focus()
                        || date_response.has_focus()
                        || kind_has_focus);

                let awaiting_negative_confirm = self.prompts.spend_anyway_pending()
                    && matches!(self.draft.kind, crate::data::EntryKind::Deduction);

                if awaiting_negative_confirm {
                    ui.label(
                        egui::RichText::new(&self.status.text)
                            .size(11.0)
                            .color(theme::NEGATIVE),
                    );
                }
                let action = if editing {
                    if awaiting_negative_confirm {
                        "Save correction anyway"
                    } else {
                        "Save correction"
                    }
                } else if awaiting_negative_confirm {
                    "Record spending anyway"
                } else {
                    match self.draft.kind {
                        crate::data::EntryKind::Deposit => "Add money",
                        crate::data::EntryKind::Deduction => "Record spending",
                    }
                };
                let clicked = ui
                    .add_sized(
                        [ui.available_width(), 34.0],
                        egui::Button::new(
                            egui::RichText::new(action)
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(theme::ACCENT_DARK),
                    )
                    .clicked();

                let cancel_clicked = (editing || awaiting_negative_confirm)
                    && ui
                        .add_sized(
                            [ui.available_width(), 32.0],
                            egui::Button::new(if editing {
                                "Cancel correction"
                            } else {
                                "Cancel"
                            }),
                        )
                        .on_hover_text("Esc")
                        .clicked();

                let remove_clicked = if editing {
                    let (date, description) = self
                        .entry_edit
                        .as_ref()
                        .map(|session| {
                            (
                                format_ledger_date(session.original.date),
                                session.original.description.clone(),
                            )
                        })
                        .unwrap_or_default();
                    let confirming = self.prompts.remove_edited_pending();
                    let response = ui.add_sized(
                        [ui.available_width(), 32.0],
                        egui::Button::new(
                            egui::RichText::new(if confirming {
                                "Remove this entry — confirm"
                            } else {
                                "Remove this entry"
                            })
                            .color(theme::NEGATIVE),
                        ),
                    );
                    let name = format!("Remove entry {date}: {description}");
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone())
                    });
                    response.clicked()
                } else {
                    false
                };

                if remove_clicked {
                    self.remove_edited_entry();
                } else if cancel_clicked {
                    if editing {
                        self.cancel_entry_edit();
                    } else {
                        self.cancel_negative_spend_confirm();
                    }
                } else if clicked || enter_submit {
                    if editing {
                        self.commit_entry_edit();
                    } else {
                        self.add_entry();
                    }
                }
            });
    }

    pub fn ledger_table(&mut self, ui: &mut egui::Ui) {
        let ledger_sort = self.ledger_sort;
        // Rebuild cache if needed, then take an Arc clone (a pointer bump, not a
        // deep copy) so we do not hold a borrow across the TableBuilder, which
        // may need &mut self.
        let rows = self.cached_ledger_rows();
        let parent_unlocked = self.parent_unlocked;
        let editing_entry = self
            .entry_edit
            .as_ref()
            .filter(|session| session.wallet_index == self.selected_wallet)
            .map(|session| session.entry_index);
        // Focus goes back to the row a correction came from once it is saved or
        // cancelled, rather than being dropped wherever the form left it.
        let focus_edit_row = self.pending_ledger_edit_focus.take();
        let mut edit_request: Option<usize> = None;
        let mut toggle_sort = false;
        const ROW_HEIGHT: f32 = 42.0;
        let summary = ledger_filter_summary(&rows, &self.ledger_filter);
        let filtered_rows = summary.rows;
        let matching_entry_count = summary.matching_entry_count;
        let matching_net_cents = summary.matching_net_cents;
        let no_matches = !self.ledger_filter.trim().is_empty() && matching_entry_count == 0;

        ui.horizontal(|ui| {
            if self.pending_ledger_filter_focus {
                self.pending_ledger_filter_focus = false;
                ui.memory_mut(|memory| memory.request_focus(crate::ledger_filter_id()));
            }

            let filter_response = ui.add(
                egui::TextEdit::singleline(&mut self.ledger_filter)
                    .id(crate::ledger_filter_id())
                    .hint_text("Filter by description")
                    .desired_width(260.0),
            );
            filter_response.widget_info(|| text_edit_info(LEDGER_FILTER_LABEL));
            // Esc while the filter is focused clears it AND blurs (rather than just
            // clearing) — leaving it focused-but-empty would make a second Esc a
            // no-op with no visible feedback, and blurring lets `/` cleanly refocus
            // for a fresh search. egui drops TextEdit focus on Esc before this runs,
            // so use `had_focus_last_frame`, not `has_focus`.
            if ui.memory(|m| m.had_focus_last_frame(crate::ledger_filter_id()))
                && ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.ledger_filter.clear();
                filter_response.surrender_focus();
            }

            if !self.ledger_filter.is_empty() {
                ui.label(
                    egui::RichText::new(format_ledger_filter_match_count(matching_entry_count))
                        .size(12.0)
                        .color(theme::TEXT_SECONDARY),
                );
                ui.label(
                    egui::RichText::new(format_ledger_filter_net(matching_net_cents))
                        .size(12.0)
                        .color(theme::TEXT_SECONDARY),
                );
                if ui.button("Clear").clicked() {
                    self.ledger_filter.clear();
                }
            }
        });
        ui.add_space(8.0);

        egui_extras::TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(egui_extras::Column::initial(100.0).at_least(84.0))
            .column(egui_extras::Column::remainder().at_least(160.0))
            .column(egui_extras::Column::initial(100.0).at_least(82.0))
            .column(egui_extras::Column::initial(110.0).at_least(90.0))
            .column(egui_extras::Column::initial(64.0).at_least(56.0))
            .header(34.0, |mut header| {
                header.col(|ui| {
                    let tooltip = match ledger_sort {
                        LedgerSort::NewestFirst => "Newest first — click to sort oldest first",
                        LedgerSort::OldestFirst => "Oldest first — click to sort newest first",
                    };
                    let order_label = match ledger_sort {
                        LedgerSort::NewestFirst => "Newest",
                        LedgerSort::OldestFirst => "Oldest",
                    };
                    // Space/Enter activate this button only while it is focused.
                    let response = ui
                        .add_sized(
                            ui.available_size(),
                            egui::Button::new(
                                egui::RichText::new("Date")
                                    .strong()
                                    .size(12.0)
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .right_text(
                                egui::RichText::new(order_label)
                                    .size(10.0)
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .frame(false),
                        )
                        .on_hover_text(tooltip);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            ledger_date_sort_accessible_name(ledger_sort),
                        )
                    });
                    if response.has_focus() {
                        ui.painter().rect_stroke(
                            response.rect,
                            egui::CornerRadius::same(4),
                            egui::Stroke::new(1.5, theme::ACCENT_DARK),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.clicked() {
                        toggle_sort = true;
                    }
                });
                header.col(|ui| {
                    ui.label(
                        egui::RichText::new("Description")
                            .strong()
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                });
                header.col(|ui| {
                    ui.label(
                        egui::RichText::new("Amount")
                            .strong()
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                });
                header.col(|ui| {
                    ui.label(
                        egui::RichText::new("Balance")
                            .strong()
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                });
                header.col(|ui| {
                    ui.label(
                        egui::RichText::new("Fix")
                            .strong()
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                });
            })
            .body(|body| {
                // Virtualized rows: only visible rows are laid out each frame.
                body.rows(ROW_HEIGHT, filtered_rows.len(), |mut row| {
                    let index = row.index();
                    let ledger_row = filtered_rows[index];
                    let is_start = matches!(ledger_row.date, LedgerRowDate::Start);

                    row.col(|ui| {
                        let date_text = egui::RichText::new(ledger_row.date.label())
                            .size(if is_start { 10.0 } else { 11.0 })
                            .color(theme::TEXT_SECONDARY);
                        ui.label(date_text);
                    });
                    row.col(|ui| {
                        let desc = if is_start {
                            egui::RichText::new(&ledger_row.description)
                                .size(11.0)
                                .italics()
                                .color(theme::TEXT_SECONDARY)
                        } else {
                            egui::RichText::new(&ledger_row.description)
                                .size(12.0)
                                .color(theme::TEXT_PRIMARY)
                        };
                        ui.add(egui::Label::new(desc).truncate());
                    });
                    row.col(|ui| {
                        let amount_text =
                            format_ledger_amount_cell(ledger_row.amount_cents, is_start);
                        let accessible =
                            ledger_amount_accessible_name(ledger_row.amount_cents, is_start);
                        let amt = egui::RichText::new(amount_text)
                            .size(if is_start { 10.0 } else { 11.0 })
                            .color(balance_color(ledger_row.amount_cents));
                        ui.label(amt).widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Label, true, accessible.clone())
                        });
                    });
                    row.col(|ui| {
                        ui.label(
                            egui::RichText::new(format_money(ledger_row.balance_cents))
                                .size(11.0)
                                .strong()
                                .color(balance_color(ledger_row.balance_cents)),
                        );
                    });
                    row.col(|ui| {
                        // The starting balance is set in Settings, not here, so
                        // that row has nothing to correct.
                        let Some(entry_index) = ledger_row.entry_index else {
                            return;
                        };
                        let being_edited = editing_entry == Some(entry_index);
                        let response = ui.add_enabled(
                            parent_unlocked && !being_edited,
                            egui::Button::new(egui::RichText::new("Edit").size(11.0))
                                .min_size(egui::vec2(48.0, 22.0)),
                        );
                        let response = response.on_hover_text(if parent_unlocked {
                            "Correct this entry's amount, description, or date"
                        } else {
                            "Unlock parent mode to correct entries"
                        });
                        let response = response.on_disabled_hover_text(if being_edited {
                            "This entry is open in the form below"
                        } else {
                            "Unlock parent mode to correct entries"
                        });
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                parent_unlocked && !being_edited,
                                format!(
                                    "Edit entry {}: {}",
                                    ledger_row.date.label(),
                                    ledger_row.description
                                ),
                            )
                        });
                        if focus_edit_row == Some(entry_index) {
                            response.request_focus();
                        }
                        if response.clicked() {
                            edit_request = Some(entry_index);
                        }
                    });
                });
            });

        if no_matches {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!(
                    "No entries match \"{}\"",
                    self.ledger_filter.trim()
                ))
                .size(12.0)
                .italics()
                .color(theme::TEXT_SECONDARY),
            );
        }

        if toggle_sort {
            self.ledger_sort.toggle();
            self.invalidate_ledger_cache();
        }

        if let Some(entry_index) = edit_request {
            self.begin_entry_edit(entry_index);
        }
    }
}

fn restore_guidance(file_name: &str) -> String {
    format!("Use the key that opened {file_name} when it was made. Nothing on this PC changes until you confirm.")
}

fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text)
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(theme::ACCENT_DARK)
}

fn paint_tile(
    ui: &egui::Ui,
    rect: egui::Rect,
    fill: egui::Color32,
    stroke: egui::Stroke,
    focus_ring: Option<egui::Stroke>,
) {
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(8),
        fill,
        focus_ring.unwrap_or(stroke),
        egui::StrokeKind::Inside,
    );
}

/// Tells screen readers about a placement once, without showing it on screen: the visible
/// rows stay cloaked, and the text leaves the tree again after a moment.
fn placement_announcement(ui: &mut egui::Ui, text: &str) {
    let (_, rect) = ui.allocate_space(egui::vec2(1.0, 1.0));
    let id = egui::Id::unique("rotunda_announcement");
    ui.interact(rect, id, egui::Sense::hover());
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_label(text);
        node.set_value(text);
    });
}

fn draw_story_icon(ui: &egui::Ui, texture: &egui::TextureHandle, rect: egui::Rect) {
    let icon_rect = egui::Rect::from_center_size(
        rect.center_top() + egui::vec2(0.0, 17.0),
        egui::vec2(26.0, 26.0),
    );
    ui.painter().image(
        texture.id(),
        icon_rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

fn ledger_date_sort_accessible_name(sort: LedgerSort) -> String {
    match sort {
        LedgerSort::NewestFirst => "Date, newest first. Activate to sort oldest first.".to_owned(),
        LedgerSort::OldestFirst => "Date, oldest first. Activate to sort newest first.".to_owned(),
    }
}

fn format_ledger_filter_match_count(count: usize) -> String {
    format!("{count} matching")
}

fn format_ledger_filter_net(amount_cents: i64) -> String {
    if amount_cents > 0 {
        format!("net +{}", format_money(amount_cents))
    } else if amount_cents < 0 {
        let money = format_money(amount_cents);
        let unsigned = money.trim_start_matches('-');
        format!("net −{unsigned}")
    } else {
        format!("net {}", format_money(0))
    }
}

fn format_ledger_amount_cell(amount_cents: i64, is_start: bool) -> String {
    let money = format_money(amount_cents);
    if is_start || amount_cents <= 0 {
        money
    } else {
        format!("+{money}")
    }
}

fn ledger_amount_accessible_name(amount_cents: i64, is_start: bool) -> String {
    let money = format_money(amount_cents);
    if is_start {
        format!("Starting balance {money}")
    } else if amount_cents > 0 {
        format!("Money in {money}")
    } else if amount_cents < 0 {
        let unsigned = money.trim_start_matches('-');
        format!("Money out {unsigned}")
    } else {
        money
    }
}

fn money_kind_label(kind: crate::data::EntryKind) -> &'static str {
    match kind {
        crate::data::EntryKind::Deposit => "Money in",
        crate::data::EntryKind::Deduction => "Money out",
    }
}

fn money_kind_access_name(kind: crate::data::EntryKind, selected: bool) -> String {
    let label = money_kind_label(kind);
    if selected {
        format!("{label}, selected")
    } else {
        label.to_owned()
    }
}

fn money_kind_visuals(selected: bool) -> (egui::Color32, egui::Stroke, egui::Color32) {
    if selected {
        (
            theme::ACCENT,
            egui::Stroke::new(2.0, theme::ACCENT_DARK),
            egui::Color32::WHITE,
        )
    } else {
        (
            theme::CARD_BG,
            egui::Stroke::new(1.0, theme::BORDER),
            theme::TEXT_PRIMARY,
        )
    }
}

fn paint_money_kind_button(
    ui: &mut egui::Ui,
    kind: crate::data::EntryKind,
    current: &mut crate::data::EntryKind,
    enter_pressed: bool,
) -> bool {
    let selected = *current == kind;
    let (fill, stroke, text_color) = money_kind_visuals(selected);
    let label = money_kind_label(kind);
    let access = money_kind_access_name(kind, selected);
    let response = ui.add_sized(
        [ui.available_width(), 32.0],
        egui::Button::selectable(
            selected,
            egui::RichText::new(label)
                .size(13.0)
                .strong()
                .color(text_color),
        )
        .fill(fill)
        .stroke(stroke),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, access.clone())
    });
    if response.clicked() {
        *current = apply_money_kind_click(*current, kind, enter_pressed);
    }
    response.has_focus()
}

fn apply_money_kind_click(
    current: crate::data::EntryKind,
    clicked: crate::data::EntryKind,
    enter_pressed: bool,
) -> crate::data::EntryKind {
    if enter_pressed {
        current
    } else {
        clicked
    }
}

fn settings_modal_width(viewport_width: f32) -> f32 {
    (viewport_width - 48.0).clamp(360.0, 640.0)
}

fn settings_scroll_height(viewport_height: f32, capturing: bool) -> f32 {
    let max_height = if capturing { 1000.0 } else { 520.0 };
    (viewport_height - 210.0).clamp(260.0, max_height)
}

fn settings_section<R>(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    fill: egui::Color32,
    stroke: egui::Stroke,
    title_color: egui::Color32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                egui::RichText::new(title)
                    .size(16.0)
                    .strong()
                    .color(title_color),
            );
            ui.label(
                egui::RichText::new(subtitle)
                    .size(11.0)
                    .color(theme::TEXT_SECONDARY),
            );
            ui.add_space(12.0);
            add_contents(ui)
        })
        .inner
}

const WALLET_NAME_LABEL: &str = "Wallet name";
const STARTING_BALANCE_LABEL: &str = "Starting balance";
const WEEKLY_ALLOWANCE_LABEL: &str = "Weekly allowance";
const SAVINGS_GOAL_LABEL: &str = "Savings goal";
const CHILD_NAME_LABEL: &str = "Child name";
const LEDGER_FILTER_LABEL: &str = "Filter ledger by description";

fn text_edit_info(name: &str) -> egui::WidgetInfo {
    egui::WidgetInfo::labeled(egui::Role::TextInput, true, name)
}

fn settings_field_label(ui: &mut egui::Ui, label: &str) {
    ui.label(
        egui::RichText::new(label)
            .size(12.0)
            .strong()
            .color(theme::TEXT_PRIMARY),
    );
    ui.add_space(4.0);
}

fn settings_input_action_row<R>(
    ui: &mut egui::Ui,
    action_width: f32,
    add_contents: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> R {
    let input_width =
        (ui.available_width() - action_width - ui.spacing().item_spacing.x).max(160.0);
    ui.horizontal(|ui| add_contents(ui, input_width)).inner
}

fn draw_pin_coin(ui: &egui::Ui, index: usize, rect: egui::Rect, filled: bool, active: bool) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique(("pin_coin", index)),
    ));
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.35;

    if active {
        painter.circle_filled(center, radius + 8.0, theme::GOLD_LIGHT);
    }

    painter.circle_filled(
        center,
        radius,
        if filled { theme::GOLD } else { theme::CARD_BG },
    );
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(if active { 2.5 } else { 1.5 }, theme::GOLD_DARK),
    );

    if filled {
        let check_color = theme::ACCENT_DARK;
        painter.line_segment(
            [
                center + egui::vec2(-9.0, 0.0),
                center + egui::vec2(-2.0, 7.0),
            ],
            egui::Stroke::new(2.5, check_color),
        );
        painter.line_segment(
            [
                center + egui::vec2(-2.0, 7.0),
                center + egui::vec2(11.0, -8.0),
            ],
            egui::Stroke::new(2.5, check_color),
        );
    } else if active {
        painter.circle_filled(center, 3.5, theme::GOLD_DARK);
    }
}

#[cfg(test)]
mod settings_layout_tests {
    use super::*;

    #[test]
    fn settings_modal_width_adapts_to_the_viewport() {
        assert_eq!(settings_modal_width(320.0), 360.0);
        assert_eq!(settings_modal_width(520.0), 472.0);
        assert_eq!(settings_modal_width(1080.0), 640.0);
    }

    #[test]
    fn settings_content_scroll_height_is_bounded() {
        assert_eq!(settings_scroll_height(420.0, false), 260.0);
        assert_eq!(settings_scroll_height(720.0, false), 510.0);
        assert_eq!(settings_scroll_height(1200.0, false), 520.0);
    }

    #[test]
    fn settings_content_scroll_height_expands_for_documentation_captures() {
        assert_eq!(settings_scroll_height(1200.0, true), 990.0);
    }
}

#[cfg(test)]
mod ledger_amount_a11y_tests {
    use super::*;

    #[test]
    fn date_sort_button_name_states_the_order_and_that_it_toggles() {
        let newest = ledger_date_sort_accessible_name(LedgerSort::NewestFirst);
        let oldest = ledger_date_sort_accessible_name(LedgerSort::OldestFirst);
        assert!(newest.contains("Date"));
        assert!(newest.contains("newest first"));
        assert!(newest.contains("sort oldest first"));
        assert!(oldest.contains("Date"));
        assert!(oldest.contains("oldest first"));
        assert!(oldest.contains("sort newest first"));
        assert_ne!(newest, oldest);
    }

    #[test]
    fn ledger_filter_net_labels_positive_and_negative_amounts() {
        assert_eq!(format_ledger_filter_net(1_200), "net +$12.00");
        assert_eq!(format_ledger_filter_net(-500), "net −$5.00");
        assert_eq!(format_ledger_filter_net(0), "net $0.00");
    }

    #[test]
    fn ledger_table_filter_chrome_matches_summary_for_the_same_input() {
        use crate::data::{Entry, Wallet};
        use chrono::NaiveDate;

        let wallet = Wallet {
            child_name: "Child 1".to_owned(),
            starting_balance_cents: 1000,
            entries: vec![
                Entry {
                    date: NaiveDate::from_ymd_opt(2026, 6, 8).unwrap(),
                    description: "Weekly allowance".to_owned(),
                    amount_cents: 500,
                },
                Entry {
                    date: NaiveDate::from_ymd_opt(2026, 6, 9).unwrap(),
                    description: "Snack".to_owned(),
                    amount_cents: -200,
                },
                Entry {
                    date: NaiveDate::from_ymd_opt(2026, 6, 10).unwrap(),
                    description: "Birthday gift".to_owned(),
                    amount_cents: 2500,
                },
            ],
            weekly_allowance: None,
            savings_goal_cents: None,
        };
        let rows = wallet.ledger_rows_sorted_owned(LedgerSort::OldestFirst);

        let cases: &[(&str, &str, &str)] = &[
            ("", "3 matching", "net +$28.00"),
            ("ALLOW", "1 matching", "net +$5.00"),
            ("nonexistent", "0 matching", "net $0.00"),
            ("snack", "1 matching", "net −$2.00"),
        ];

        for &(query, expected_count, expected_net) in cases {
            let summary = ledger_filter_summary(&rows, query);
            assert_eq!(
                format_ledger_filter_match_count(summary.matching_entry_count),
                expected_count,
                "count for {query:?}"
            );
            assert_eq!(
                format_ledger_filter_net(summary.matching_net_cents),
                expected_net,
                "net for {query:?}"
            );
        }
    }

    #[test]
    fn ledger_amount_cell_uses_a_sign_not_color_alone() {
        assert_eq!(format_ledger_amount_cell(500, false), "+$5.00");
        assert_eq!(format_ledger_amount_cell(-500, false), "-$5.00");
        assert_eq!(format_ledger_amount_cell(0, false), "$0.00");
        assert_eq!(format_ledger_amount_cell(1_000, true), "$10.00");
        assert!(format_ledger_amount_cell(500, false).starts_with('+'));
        assert!(format_ledger_amount_cell(-500, false).starts_with('-'));
    }

    #[test]
    fn ledger_amount_accessible_name_says_in_or_out() {
        assert_eq!(ledger_amount_accessible_name(500, false), "Money in $5.00");
        assert_eq!(
            ledger_amount_accessible_name(-500, false),
            "Money out $5.00"
        );
        assert_eq!(
            ledger_amount_accessible_name(1_000, true),
            "Starting balance $10.00"
        );
        assert!(!ledger_amount_accessible_name(-500, false).contains("-$"));
    }

    #[test]
    fn ledger_filter_accessible_name_mentions_filter() {
        assert!(!LEDGER_FILTER_LABEL.is_empty());
        assert!(LEDGER_FILTER_LABEL.to_lowercase().contains("filter"));
    }
}

#[cfg(test)]
mod entry_form_money_kind_tests {
    use super::*;
    use crate::data::EntryKind;

    #[test]
    fn selected_money_kind_has_a_stronger_visual_than_unselected() {
        let (selected_fill, selected_stroke, selected_text) = money_kind_visuals(true);
        let (idle_fill, idle_stroke, idle_text) = money_kind_visuals(false);

        assert_eq!(selected_fill, theme::ACCENT);
        assert_eq!(idle_fill, theme::CARD_BG);
        assert!(selected_stroke.width > idle_stroke.width);
        assert_eq!(selected_text, egui::Color32::WHITE);
        assert_eq!(idle_text, theme::TEXT_PRIMARY);
        assert_ne!(selected_fill, idle_fill);
    }

    #[test]
    fn money_kind_accesskit_name_marks_the_selected_value() {
        assert_eq!(
            money_kind_access_name(EntryKind::Deposit, true),
            "Money in, selected"
        );
        assert_eq!(
            money_kind_access_name(EntryKind::Deduction, false),
            "Money out"
        );
        assert_eq!(
            money_kind_access_name(EntryKind::Deduction, true),
            "Money out, selected"
        );
    }

    #[test]
    fn enter_does_not_change_money_kind_so_the_form_can_still_submit() {
        assert_eq!(
            apply_money_kind_click(EntryKind::Deduction, EntryKind::Deposit, true),
            EntryKind::Deduction
        );
        assert_eq!(
            apply_money_kind_click(EntryKind::Deduction, EntryKind::Deposit, false),
            EntryKind::Deposit
        );
    }
}

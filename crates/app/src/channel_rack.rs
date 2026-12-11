//! FL Studio + Ableton inspired Channel Rack:
//! - Two-tone 4-beat tactile step buttons with cream lit cap & channel LED slit
//! - Automatic FL-style inline Mini Piano-Roll preview when a channel contains notes
//! - Right-click channel quick-menu (Fill each 2/4/8 steps, Rotate, Convert to Piano Roll, Clone, Delete)
//! - Per-channel live audio signal meter, Mute/Solo boxes, and Pan/Volume dials.

use std::collections::HashSet;

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use engine::{Channel, Pattern, PianoNote, StepCell};

use crate::{theme, widgets};

pub enum ChannelRackAction {
    SelectChannel(u32),
    PatternEdited,
    UpdateMix {
        channel_id: u32,
        volume: f32,
        pan: f32,
        muted: bool,
        solo: bool,
    },
    PreviewChannel(u32),
    CloneChannel(u32),
    RemoveChannel(u32),
    AddChannel(String),
    SetPatternSteps(usize),
}

const LEFT_STRIP_WIDTH: f32 = 278.0;

#[derive(Default)]
pub struct ChannelRackState {
    /// Channels forced into step-pad view even when they also hold Piano Roll notes.
    force_steps_view: HashSet<u32>,
}

impl ChannelRackState {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        channels: &mut [Channel],
        pattern: &mut Pattern,
        next_note_id: &mut u64,
        selected_channel_id: u32,
        playhead_step: f32,
        is_playing: bool,
        channel_peaks: &[f32],
        available_plugins: &[(String, String, bool)],
    ) -> Vec<ChannelRackAction> {
        let mut actions = Vec::new();
        let num_steps = pattern.num_steps;
        let current_step = if is_playing {
            Some((playhead_step.floor() as usize) % num_steps.max(1))
        } else {
            None
        };

        // Flat Docked Header Strip
        egui::Frame::new()
            .fill(theme::BG_HEADER)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0_f32, theme::BORDER_DARK))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "CHANNEL RACK  //  {}",
                            pattern.name.to_uppercase()
                        ))
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(theme::TEXT_MAIN),
                    );

                    ui.add_space(8.0);
                    for len in [16usize, 32usize] {
                        if widgets::flat_button(
                            ui,
                            &format!("{len} ST"),
                            num_steps == len,
                            theme::AMBER,
                            theme::GROUT,
                            vec2(44.0, 18.0),
                        )
                        .on_hover_text(format!("Set pattern length to {len} steps"))
                        .clicked()
                            && num_steps != len
                        {
                            actions.push(ChannelRackAction::SetPatternSteps(len));
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button(
                            egui::RichText::new("+ ADD CHANNEL")
                                .monospace()
                                .size(10.5)
                                .color(theme::CREAM),
                            |ui| {
                                ui.set_min_width(210.0);
                                ui.label(
                                    egui::RichText::new("INSTRUMENTS")
                                        .monospace()
                                        .size(9.5)
                                        .color(theme::TEXT_DIM),
                                );
                                for (id, name, _) in
                                    available_plugins.iter().filter(|(_, _, e)| !*e)
                                {
                                    if ui.button(name).clicked() {
                                        actions.push(ChannelRackAction::AddChannel(id.clone()));
                                        ui.close_menu();
                                    }
                                }
                                let externals: Vec<_> =
                                    available_plugins.iter().filter(|(_, _, e)| *e).collect();
                                if !externals.is_empty() {
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new("DSPF EXTERNAL")
                                            .monospace()
                                            .size(9.5)
                                            .color(theme::AMBER),
                                    );
                                    for (id, name, _) in externals {
                                        if ui.button(format!("{name} [DSPF]")).clicked() {
                                            actions.push(ChannelRackAction::AddChannel(id.clone()));
                                            ui.close_menu();
                                        }
                                    }
                                }
                            },
                        );

                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("R-click channel for Fill / Clone menu")
                                .size(10.0)
                                .color(theme::TEXT_DIM),
                        );
                    });
                });
            });

        // Responsive Step Geometry
        let avail_w = ui.available_width();
        let grid_avail = (avail_w - LEFT_STRIP_WIDTH - 24.0).max(240.0);
        let gap = if num_steps <= 16 { 3.0 } else { 2.0 };
        let group_gap = if num_steps <= 16 { 7.0 } else { 4.0 };
        let num_group_gaps = ((num_steps.saturating_sub(1)) / 4) as f32;
        let total_gaps = (num_steps.saturating_sub(1)) as f32 * gap + num_group_gaps * group_gap;
        let pad_w = ((grid_avail - total_gaps) / num_steps as f32).clamp(13.0, 48.0);
        let total_grid_w = num_steps as f32 * pad_w + total_gaps;

        // Beat Number & Playhead LED Strip
        egui::Frame::new()
            .fill(theme::BG_PANEL)
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(LEFT_STRIP_WIDTH);
                    let (ruler_rect, _) =
                        ui.allocate_exact_size(vec2(total_grid_w, 14.0), Sense::hover());
                    let p = ui.painter();

                    let mut x = ruler_rect.left();
                    for s in 0..num_steps {
                        if s > 0 && s % 4 == 0 {
                            x += group_gap;
                        }
                        let cell = Rect::from_min_size(pos2(x, ruler_rect.top()), vec2(pad_w, 14.0));
                        if current_step == Some(s) {
                            p.rect_filled(
                                Rect::from_min_size(
                                    pos2(cell.left(), cell.bottom() - 3.0),
                                    vec2(pad_w, 3.0),
                                ),
                                CornerRadius::ZERO,
                                theme::AMBER,
                            );
                            p.text(
                                pos2(cell.center().x, cell.top() + 5.0),
                                egui::Align2::CENTER_CENTER,
                                format!("{}", s + 1),
                                egui::FontId::monospace(9.0),
                                theme::AMBER,
                            );
                        } else if s % 4 == 0 {
                            p.text(
                                cell.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("{}", s / 4 + 1),
                                egui::FontId::monospace(9.5),
                                theme::TEXT_SUB,
                            );
                        } else {
                            p.rect_filled(
                                Rect::from_center_size(cell.center(), vec2(2.0, 2.0)),
                                CornerRadius::ZERO,
                                theme::TEXT_DIM,
                            );
                        }
                        x += pad_w + gap;
                    }
                });

                // Channel Rows
                let can_remove = channels.len() > 1;
                egui::ScrollArea::vertical()
                    .id_salt("rack_rows_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;

                        for (ch_idx, ch) in channels.iter_mut().enumerate() {
                            let is_selected = ch.id == selected_channel_id;
                            let ch_color = Color32::from_rgb(ch.color[0], ch.color[1], ch.color[2]);
                            let track = pattern.ensure_track(ch.id);
                            let has_notes = !track.notes.is_empty();
                            let show_mini_pr =
                                has_notes && !self.force_steps_view.contains(&ch.id);
                            let meter_lvl = channel_peaks.get(ch_idx).copied().unwrap_or(0.0);

                            let row_fill = if is_selected {
                                Color32::from_rgb(48, 48, 48)
                            } else {
                                Color32::from_rgb(33, 33, 33)
                            };

                            egui::Frame::new()
                                .fill(row_fill)
                                .inner_margin(egui::Margin::symmetric(4, 3))
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_DARK))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;

                                        // 1. Live Per-Channel Signal Meter
                                        widgets::channel_signal_meter(ui, meter_lvl, 24.0);

                                        // 2. Mute & Solo sharp square toggles
                                        if widgets::flat_button(
                                            ui,
                                            "M",
                                            ch.muted,
                                            theme::MUTE_RED,
                                            theme::CREAM,
                                            vec2(19.0, 22.0),
                                        )
                                        .on_hover_text("Mute")
                                        .clicked()
                                        {
                                            ch.muted = !ch.muted;
                                            actions.push(ChannelRackAction::UpdateMix {
                                                channel_id: ch.id,
                                                volume: ch.volume,
                                                pan: ch.pan,
                                                muted: ch.muted,
                                                solo: ch.solo,
                                            });
                                        }

                                        if widgets::flat_button(
                                            ui,
                                            "S",
                                            ch.solo,
                                            theme::AMBER,
                                            theme::GROUT,
                                            vec2(19.0, 22.0),
                                        )
                                        .on_hover_text("Solo")
                                        .clicked()
                                        {
                                            ch.solo = !ch.solo;
                                            actions.push(ChannelRackAction::UpdateMix {
                                                channel_id: ch.id,
                                                volume: ch.volume,
                                                pan: ch.pan,
                                                muted: ch.muted,
                                                solo: ch.solo,
                                            });
                                        }

                                        // 3. Pan & Volume macro dials
                                        let pan_tip = format!(
                                            "Pan: {:+.0}% (double-click to center)",
                                            ch.pan * 100.0
                                        );
                                        if widgets::macro_knob(
                                            ui,
                                            &mut ch.pan,
                                            -1.0,
                                            1.0,
                                            0.0,
                                            22.0,
                                            theme::CYAN_ACCENT,
                                            true,
                                            &pan_tip,
                                        )
                                        .changed()
                                        {
                                            actions.push(ChannelRackAction::UpdateMix {
                                                channel_id: ch.id,
                                                volume: ch.volume,
                                                pan: ch.pan,
                                                muted: ch.muted,
                                                solo: ch.solo,
                                            });
                                        }

                                        let vol_tip = format!(
                                            "Volume: {:.0}% (double-click to reset)",
                                            ch.volume * 100.0
                                        );
                                        if widgets::macro_knob(
                                            ui,
                                            &mut ch.volume,
                                            0.0,
                                            1.4,
                                            0.85,
                                            22.0,
                                            ch_color,
                                            false,
                                            &vol_tip,
                                        )
                                        .changed()
                                        {
                                            actions.push(ChannelRackAction::UpdateMix {
                                                channel_id: ch.id,
                                                volume: ch.volume,
                                                pan: ch.pan,
                                                muted: ch.muted,
                                                solo: ch.solo,
                                            });
                                        }

                                        // 4. Channel Name Plate (with FL selection LED & right-click quick menu)
                                        let (plate_rect, plate_resp) = ui
                                            .allocate_exact_size(vec2(138.0, 24.0), Sense::click());
                                        let p = ui.painter();
                                        let plate_bg = if is_selected {
                                            theme::BG_HOVER
                                        } else if plate_resp.hovered() {
                                            theme::BG_CONTROL
                                        } else {
                                            Color32::from_rgb(44, 44, 44)
                                        };
                                        p.rect(
                                            plate_rect,
                                            CornerRadius::same(2),
                                            plate_bg,
                                            Stroke::new(1.0_f32, theme::BORDER_DARK),
                                            StrokeKind::Inside,
                                        );

                                        // Left flat Ableton track color swatch
                                        p.rect_filled(
                                            Rect::from_min_size(
                                                pos2(plate_rect.left() + 1.0, plate_rect.top() + 1.0),
                                                vec2(5.0, plate_rect.height() - 2.0),
                                            ),
                                            CornerRadius::ZERO,
                                            ch_color,
                                        );

                                        p.text(
                                            pos2(plate_rect.left() + 11.0, plate_rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &ch.name,
                                            egui::FontId::proportional(11.5),
                                            if is_selected {
                                                theme::CREAM
                                            } else {
                                                theme::TEXT_MAIN
                                            },
                                        );

                                        // Right FL-style vertical green/amber selection slit LED
                                        let led_rect = Rect::from_min_size(
                                            pos2(plate_rect.right() - 6.0, plate_rect.top() + 4.0),
                                            vec2(3.0, plate_rect.height() - 8.0),
                                        );
                                        p.rect_filled(
                                            led_rect,
                                            CornerRadius::ZERO,
                                            if is_selected {
                                                theme::PLAY_GREEN
                                            } else {
                                                theme::BG_WELL
                                            },
                                        );

                                        if plate_resp.clicked() {
                                            actions.push(ChannelRackAction::SelectChannel(ch.id));
                                            actions.push(ChannelRackAction::PreviewChannel(ch.id));
                                        }

                                        // FL Studio right-click Channel Quick Menu
                                        plate_resp.context_menu(|ui| {
                                            ui.set_min_width(175.0);
                                            ui.label(
                                                egui::RichText::new(ch.name.to_uppercase())
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(ch_color),
                                            );
                                            ui.separator();
                                            if ui.button("Fill each 2 steps").clicked() {
                                                for (i, s) in track.steps.iter_mut().enumerate() {
                                                    s.active = i % 2 == 0;
                                                }
                                                self.force_steps_view.insert(ch.id);
                                                actions.push(ChannelRackAction::PatternEdited);
                                                ui.close_menu();
                                            }
                                            if ui.button("Fill each 4 steps").clicked() {
                                                for (i, s) in track.steps.iter_mut().enumerate() {
                                                    s.active = i % 4 == 0;
                                                }
                                                self.force_steps_view.insert(ch.id);
                                                actions.push(ChannelRackAction::PatternEdited);
                                                ui.close_menu();
                                            }
                                            if ui.button("Fill each 8 steps").clicked() {
                                                for (i, s) in track.steps.iter_mut().enumerate() {
                                                    s.active = i % 8 == 4;
                                                }
                                                self.force_steps_view.insert(ch.id);
                                                actions.push(ChannelRackAction::PatternEdited);
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button("Shift steps left").clicked() {
                                                if !track.steps.is_empty() {
                                                    track.steps.rotate_left(1);
                                                    actions.push(ChannelRackAction::PatternEdited);
                                                }
                                                ui.close_menu();
                                            }
                                            if ui.button("Shift steps right").clicked() {
                                                if !track.steps.is_empty() {
                                                    track.steps.rotate_right(1);
                                                    actions.push(ChannelRackAction::PatternEdited);
                                                }
                                                ui.close_menu();
                                            }
                                            if ui.button("Convert steps → Piano Roll").clicked() {
                                                for (i, cell) in
                                                    track.steps.iter_mut().enumerate()
                                                {
                                                    if cell.active {
                                                        track.notes.push(PianoNote {
                                                            id: *next_note_id,
                                                            pitch: cell.note,
                                                            start_step: i as f32,
                                                            duration_steps: 1.0,
                                                            velocity: cell.velocity,
                                                        });
                                                        *next_note_id += 1;
                                                        cell.active = false;
                                                    }
                                                }
                                                self.force_steps_view.remove(&ch.id);
                                                actions.push(ChannelRackAction::SelectChannel(ch.id));
                                                actions.push(ChannelRackAction::PatternEdited);
                                                ui.close_menu();
                                            }
                                            if ui.button("Clear steps").clicked() {
                                                for s in &mut track.steps {
                                                    *s = StepCell::default();
                                                }
                                                actions.push(ChannelRackAction::PatternEdited);
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button("Clone channel").clicked() {
                                                actions.push(ChannelRackAction::CloneChannel(ch.id));
                                                ui.close_menu();
                                            }
                                            if can_remove && ui.button("Delete channel").clicked() {
                                                actions
                                                    .push(ChannelRackAction::RemoveChannel(ch.id));
                                                ui.close_menu();
                                            }
                                        });

                                        // 5. Mode toggle button: Step Grid vs Mini Piano Roll
                                        let mode_label = if show_mini_pr { "PR" } else { "ST" };
                                        if widgets::flat_button(
                                            ui,
                                            mode_label,
                                            show_mini_pr,
                                            ch_color,
                                            theme::GROUT,
                                            vec2(22.0, 24.0),
                                        )
                                        .on_hover_text(
                                            "Toggle between Step Sequencer pads and Mini Piano-Roll overview",
                                        )
                                        .clicked()
                                        {
                                            if show_mini_pr {
                                                self.force_steps_view.insert(ch.id);
                                            } else if has_notes {
                                                self.force_steps_view.remove(&ch.id);
                                            } else {
                                                // Select channel to start drawing in Piano Roll
                                                actions.push(ChannelRackAction::SelectChannel(ch.id));
                                            }
                                        }

                                        ui.add_space(3.0);

                                        // 6. Either FL-style Inline Mini Piano-Roll Preview OR Tactile Step Pads
                                        let pad_h = 24.0;
                                        if show_mini_pr {
                                            let (pr_rect, pr_resp) = ui.allocate_exact_size(
                                                Vec2::new(total_grid_w, pad_h),
                                                Sense::click(),
                                            );
                                            draw_mini_piano_preview(
                                                ui.painter(),
                                                pr_rect,
                                                &track.notes,
                                                num_steps,
                                                ch_color,
                                                playhead_step,
                                                is_playing,
                                                pr_resp.hovered(),
                                            );
                                            if pr_resp
                                                .on_hover_text("Click to edit in Piano Roll below")
                                                .clicked()
                                            {
                                                actions.push(ChannelRackAction::SelectChannel(ch.id));
                                            }
                                        } else {
                                            let (grid_rect, grid_resp) = ui.allocate_exact_size(
                                                Vec2::new(total_grid_w, pad_h),
                                                Sense::click_and_drag(),
                                            );
                                            let painter = ui.painter();
                                            let primary_paint =
                                                grid_resp.dragged_by(egui::PointerButton::Primary);
                                            let secondary_erase = grid_resp.secondary_clicked()
                                                || grid_resp
                                                    .dragged_by(egui::PointerButton::Secondary);

                                            let mut x = grid_rect.left();
                                            for s in 0..num_steps {
                                                if s > 0 && s % 4 == 0 {
                                                    x += group_gap;
                                                }
                                                let pad = Rect::from_min_size(
                                                    pos2(x, grid_rect.top()),
                                                    vec2(pad_w, pad_h),
                                                );
                                                let cell = &mut track.steps[s];
                                                let hovered = grid_resp
                                                    .hover_pos()
                                                    .map(|pos| pad.contains(pos))
                                                    .unwrap_or(false);

                                                let base_col = if (s / 4) % 2 == 0 {
                                                    theme::STEP_GROUP_A
                                                } else {
                                                    theme::STEP_GROUP_B
                                                };

                                                // Classic FL tactile step cap: cream-lit body + colored LED slit when active
                                                let body_fill = if cell.active {
                                                    theme::CREAM
                                                } else if hovered {
                                                    base_col.gamma_multiply(1.2)
                                                } else {
                                                    base_col
                                                };

                                                painter.rect_filled(
                                                    pad,
                                                    CornerRadius::same(2),
                                                    body_fill,
                                                );

                                                // Bottom 3D shadow edge when unpressed, or channel-colored LED bar when active
                                                let indicator_rect = Rect::from_min_size(
                                                    pos2(pad.left() + 3.0, pad.bottom() - 5.0),
                                                    vec2((pad_w - 6.0).max(2.0), 3.0),
                                                );
                                                painter.rect_filled(
                                                    indicator_rect,
                                                    CornerRadius::same(1),
                                                    if cell.active {
                                                        ch_color
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(0, 0, 0, 75)
                                                    },
                                                );

                                                let stroke = if current_step == Some(s) {
                                                    Stroke::new(1.5_f32, theme::AMBER)
                                                } else {
                                                    Stroke::new(1.0_f32, theme::BORDER_DARK)
                                                };
                                                painter.rect_stroke(
                                                    pad,
                                                    CornerRadius::same(2),
                                                    stroke,
                                                    StrokeKind::Inside,
                                                );

                                                if let Some(pos) = grid_resp.interact_pointer_pos()
                                                {
                                                    if pad.contains(pos) {
                                                        if grid_resp.clicked() {
                                                            cell.active = !cell.active;
                                                            actions.push(
                                                                ChannelRackAction::SelectChannel(
                                                                    ch.id,
                                                                ),
                                                            );
                                                            actions.push(
                                                                ChannelRackAction::PatternEdited,
                                                            );
                                                        } else if primary_paint && !cell.active {
                                                            cell.active = true;
                                                            actions.push(
                                                                ChannelRackAction::PatternEdited,
                                                            );
                                                        } else if secondary_erase && cell.active {
                                                            cell.active = false;
                                                            actions.push(
                                                                ChannelRackAction::PatternEdited,
                                                            );
                                                        }
                                                    }
                                                }

                                                x += pad_w + gap;
                                            }
                                        }
                                    });
                                });
                        }
                    });
            });

        actions
    }
}

fn draw_mini_piano_preview(
    painter: &egui::Painter,
    rect: Rect,
    notes: &[PianoNote],
    num_steps: usize,
    color: Color32,
    playhead_step: f32,
    is_playing: bool,
    hovered: bool,
) {
    let bg = if hovered {
        Color32::from_rgb(28, 28, 28)
    } else {
        theme::BG_WELL
    };
    painter.rect(
        rect,
        CornerRadius::same(2),
        bg,
        Stroke::new(
            1.0_f32,
            if hovered {
                color
            } else {
                theme::BORDER_DARK
            },
        ),
        StrokeKind::Inside,
    );

    // Beat divider ticks
    let step_w = rect.width() / num_steps.max(1) as f32;
    for b in (4..num_steps).step_by(4) {
        let bx = rect.left() + b as f32 * step_w;
        painter.line_segment(
            [pos2(bx, rect.top() + 1.0), pos2(bx, rect.bottom() - 1.0)],
            Stroke::new(1.0_f32, Color32::from_rgb(38, 38, 38)),
        );
    }

    if !notes.is_empty() {
        let min_p = notes.iter().map(|n| n.pitch).min().unwrap_or(48).saturating_sub(2);
        let max_p = (notes.iter().map(|n| n.pitch).max().unwrap_or(72) + 2).max(min_p + 6);
        let span = (max_p - min_p) as f32;

        for n in notes {
            let x0 = rect.left() + n.start_step * step_w;
            let w = (n.duration_steps * step_w).max(3.0);
            let norm_y = 1.0 - ((n.pitch.saturating_sub(min_p)) as f32 / span).clamp(0.0, 1.0);
            let y = rect.top() + 3.0 + norm_y * (rect.height() - 8.0);
            let bar = Rect::from_min_size(pos2(x0, y), vec2(w - 0.5, 3.0));
            painter.rect_filled(bar, CornerRadius::ZERO, color);
        }
    }

    if is_playing || playhead_step > 0.0 {
        let px = rect.left() + (playhead_step % num_steps.max(1) as f32) * step_w;
        painter.line_segment(
            [pos2(px, rect.top() + 1.0), pos2(px, rect.bottom() - 1.0)],
            Stroke::new(1.2_f32, theme::AMBER),
        );
    }
}

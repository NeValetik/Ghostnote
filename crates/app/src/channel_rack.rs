//! FL Studio-style Channel Rack (Beat Step Sequencer).

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use engine::{Channel, Pattern};

use crate::theme;

pub enum ChannelRackAction {
    SelectChannel(u32),
    ToggleStep {
        channel_id: u32,
        step: usize,
        active: bool,
    },
    UpdateMix {
        channel_id: u32,
        volume: f32,
        pan: f32,
        muted: bool,
        solo: bool,
    },
    PreviewChannel(u32),
    RemoveChannel(u32),
    AddChannel(String),
}

pub fn show_channel_rack(
    ui: &mut Ui,
    channels: &mut [Channel],
    pattern: &mut Pattern,
    selected_channel_id: u32,
    playhead_step: f32,
    is_playing: bool,
    available_plugins: &[(String, String, bool)], // (id, name, is_external)
) -> Vec<ChannelRackAction> {
    let mut actions = Vec::new();
    let num_steps = pattern.num_steps;
    let current_step = if is_playing {
        Some((playhead_step.floor() as usize) % num_steps.max(1))
    } else {
        None
    };

    // Header bar
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("CHANNEL RACK")
                .size(11.5)
                .strong()
                .color(theme::TEXT_MUTED),
        );
        ui.separator();
        ui.label(
            egui::RichText::new("L-click: toggle step  |  R-click: clear  |  Click channel name to open in Piano Roll")
                .size(11.0)
                .color(theme::TEXT_MUTED),
        );
    });
    ui.add_space(4.0);

    // Step index ruler
    ui.horizontal(|ui| {
        // Reserve left controls width
        ui.add_space(258.0);
        let pad_w = if num_steps <= 16 { 28.0 } else { 19.0 };
        let gap = 3.0;
        let group_gap = 7.0;

        let total_w = num_steps as f32 * (pad_w + gap)
            + ((num_steps.saturating_sub(1)) / 4) as f32 * group_gap;
        let (ruler_rect, _) = ui.allocate_exact_size(vec2(total_w, 14.0), Sense::hover());
        let painter = ui.painter();

        let mut x = ruler_rect.left();
        for s in 0..num_steps {
            if s > 0 && s % 4 == 0 {
                x += group_gap;
            }
            let cell = Rect::from_min_size(pos2(x, ruler_rect.top()), vec2(pad_w, 14.0));
            if current_step == Some(s) {
                painter.rect_filled(cell, CornerRadius::same(2), theme::ACCENT_AMBER);
                painter.text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", s + 1),
                    egui::FontId::monospace(9.5),
                    Color32::BLACK,
                );
            } else if s % 4 == 0 {
                painter.text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", s / 4 + 1),
                    egui::FontId::monospace(10.0),
                    theme::TEXT_PRIMARY,
                );
            } else {
                painter.circle_filled(cell.center(), 1.2, theme::BORDER_STRONG);
            }
            x += pad_w + gap;
        }
    });

    ui.add_space(2.0);

    // Channel rows
    let can_remove = channels.len() > 1;
    egui::ScrollArea::vertical()
        .id_salt("channel_rack_scroll")
        .max_height(260.0)
        .show(ui, |ui| {
            for ch in channels.iter_mut() {
                let is_selected = ch.id == selected_channel_id;
                let ch_color = Color32::from_rgb(ch.color[0], ch.color[1], ch.color[2]);
                let track = pattern.ensure_track(ch.id);
                let has_piano_notes = !track.notes.is_empty();

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    // Mute button
                    let mute_btn = egui::Button::new(
                        egui::RichText::new("M").size(10.5).strong().color(
                            if ch.muted {
                                Color32::WHITE
                            } else {
                                theme::TEXT_MUTED
                            },
                        ),
                    )
                    .min_size(vec2(20.0, 24.0))
                    .fill(if ch.muted {
                        theme::ACCENT_MUTE
                    } else {
                        theme::BG_RAISED
                    });
                    if ui.add(mute_btn).on_hover_text("Mute channel").clicked() {
                        ch.muted = !ch.muted;
                        actions.push(ChannelRackAction::UpdateMix {
                            channel_id: ch.id,
                            volume: ch.volume,
                            pan: ch.pan,
                            muted: ch.muted,
                            solo: ch.solo,
                        });
                    }

                    // Solo button
                    let solo_btn = egui::Button::new(
                        egui::RichText::new("S").size(10.5).strong().color(
                            if ch.solo {
                                Color32::BLACK
                            } else {
                                theme::TEXT_MUTED
                            },
                        ),
                    )
                    .min_size(vec2(20.0, 24.0))
                    .fill(if ch.solo {
                        theme::ACCENT_SOLO
                    } else {
                        theme::BG_RAISED
                    });
                    if ui.add(solo_btn).on_hover_text("Solo channel").clicked() {
                        ch.solo = !ch.solo;
                        actions.push(ChannelRackAction::UpdateMix {
                            channel_id: ch.id,
                            volume: ch.volume,
                            pan: ch.pan,
                            muted: ch.muted,
                            solo: ch.solo,
                        });
                    }

                    // Compact Volume drag
                    let mut vol_pct = ch.volume * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut vol_pct)
                                .range(0.0..=140.0)
                                .speed(0.8)
                                .fixed_decimals(0)
                                .suffix("%"),
                        )
                        .on_hover_text("Channel Volume")
                        .changed()
                    {
                        ch.volume = (vol_pct / 100.0).clamp(0.0, 1.4);
                        actions.push(ChannelRackAction::UpdateMix {
                            channel_id: ch.id,
                            volume: ch.volume,
                            pan: ch.pan,
                            muted: ch.muted,
                            solo: ch.solo,
                        });
                    }

                    // Audition trigger button
                    let (aud_rect, aud_resp) =
                        ui.allocate_exact_size(vec2(14.0, 24.0), Sense::click());
                    ui.painter().rect_filled(
                        aud_rect,
                        CornerRadius::same(2),
                        if aud_resp.hovered() {
                            ch_color
                        } else {
                            ch_color.linear_multiply(0.75)
                        },
                    );
                    if aud_resp.on_hover_text("Audition sound").clicked() {
                        actions.push(ChannelRackAction::PreviewChannel(ch.id));
                    }

                    // Channel selector plate
                    let (name_rect, name_resp) =
                        ui.allocate_exact_size(vec2(126.0, 24.0), Sense::click());
                    let bg = if is_selected {
                        Color32::from_rgb(52, 56, 64)
                    } else if name_resp.hovered() {
                        Color32::from_rgb(44, 47, 54)
                    } else {
                        theme::BG_RAISED
                    };
                    let stroke = if is_selected {
                        Stroke::new(1.0, ch_color)
                    } else {
                        Stroke::new(1.0, theme::BORDER_SUBTLE)
                    };
                    ui.painter()
                        .rect(name_rect, CornerRadius::same(2), bg, stroke, StrokeKind::Inside);
                    ui.painter().text(
                        pos2(name_rect.left() + 7.0, name_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &ch.name,
                        egui::FontId::proportional(12.0),
                        if is_selected {
                            Color32::WHITE
                        } else {
                            theme::TEXT_PRIMARY
                        },
                    );
                    if has_piano_notes {
                        let badge = Rect::from_min_size(
                            pos2(name_rect.right() - 24.0, name_rect.top() + 5.0),
                            vec2(19.0, 14.0),
                        );
                        ui.painter()
                            .rect_filled(badge, CornerRadius::same(2), theme::BG_WELL);
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            "PR",
                            egui::FontId::monospace(8.5),
                            ch_color,
                        );
                    }
                    if name_resp.clicked() {
                        actions.push(ChannelRackAction::SelectChannel(ch.id));
                    }

                    ui.add_space(6.0);

                    // Step sequencer pads
                    let pad_w = if num_steps <= 16 { 28.0 } else { 19.0 };
                    let pad_h = 24.0;
                    let gap = 3.0;
                    let group_gap = 7.0;
                    let total_w = num_steps as f32 * (pad_w + gap)
                        + ((num_steps.saturating_sub(1)) / 4) as f32 * group_gap;

                    let (grid_rect, grid_resp) =
                        ui.allocate_exact_size(Vec2::new(total_w, pad_h), Sense::click());
                    let painter = ui.painter();

                    let mut x = grid_rect.left();
                    for s in 0..num_steps {
                        if s > 0 && s % 4 == 0 {
                            x += group_gap;
                        }
                        let pad = Rect::from_min_size(pos2(x, grid_rect.top()), vec2(pad_w, pad_h));
                        let cell = &mut track.steps[s];

                        let base_off = if (s / 4) % 2 == 0 {
                            theme::STEP_GROUP_A
                        } else {
                            theme::STEP_GROUP_B
                        };

                        let fill = if cell.active {
                            ch_color
                        } else {
                            base_off
                        };

                        painter.rect_filled(pad, CornerRadius::same(2), fill);

                        // Subtle inner highlight when active
                        if cell.active {
                            let led = Rect::from_min_size(
                                pos2(pad.left() + 3.0, pad.top() + 3.0),
                                vec2(pad_w - 6.0, 3.0),
                            );
                            painter.rect_filled(
                                led,
                                CornerRadius::same(1),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 110),
                            );
                        }

                        // Playhead highlight outline
                        let border = if current_step == Some(s) {
                            Stroke::new(1.5, theme::ACCENT_AMBER)
                        } else {
                            Stroke::new(1.0, theme::BORDER_SUBTLE)
                        };
                        painter.rect_stroke(
                            pad,
                            CornerRadius::same(2),
                            border,
                            StrokeKind::Inside,
                        );

                        // Hit-test click
                        if let Some(pointer_pos) = grid_resp.interact_pointer_pos() {
                            if pad.contains(pointer_pos) {
                                if grid_resp.clicked() {
                                    cell.active = !cell.active;
                                    actions.push(ChannelRackAction::ToggleStep {
                                        channel_id: ch.id,
                                        step: s,
                                        active: cell.active,
                                    });
                                } else if grid_resp.secondary_clicked() && cell.active {
                                    cell.active = false;
                                    actions.push(ChannelRackAction::ToggleStep {
                                        channel_id: ch.id,
                                        step: s,
                                        active: false,
                                    });
                                }
                            }
                        }

                        x += pad_w + gap;
                    }

                    // Remove channel button
                    if can_remove {
                        let del_btn = egui::Button::new(
                            egui::RichText::new("x").size(11.0).color(theme::TEXT_MUTED),
                        )
                        .min_size(vec2(20.0, 24.0))
                        .fill(theme::BG_MAIN);
                        if ui.add(del_btn).on_hover_text("Remove channel").clicked() {
                            actions.push(ChannelRackAction::RemoveChannel(ch.id));
                        }
                    }
                });
            }
        });

    ui.add_space(4.0);

    // Add Channel dropdown (built-in + external DSPF plugins)
    ui.horizontal(|ui| {
        ui.menu_button("+ Add Instrument Channel", |ui| {
            ui.set_min_width(210.0);
            ui.label(
                egui::RichText::new("Built-in Instruments")
                    .size(10.5)
                    .color(theme::TEXT_MUTED),
            );
            for (id, name, is_ext) in available_plugins.iter().filter(|(_, _, e)| !*e) {
                if ui.button(name).clicked() {
                    actions.push(ChannelRackAction::AddChannel(id.clone()));
                    ui.close_menu();
                }
            }

            let externals: Vec<_> = available_plugins.iter().filter(|(_, _, e)| *e).collect();
            if !externals.is_empty() {
                ui.separator();
                ui.label(
                    egui::RichText::new("External DSPF Plugins")
                        .size(10.5)
                        .color(theme::ACCENT_AMBER),
                );
                for (id, name, _) in externals {
                    if ui.button(format!("{name} [DSPF]")).clicked() {
                        actions.push(ChannelRackAction::AddChannel(id.clone()));
                        ui.close_menu();
                    }
                }
            }
        });
    });

    actions
}

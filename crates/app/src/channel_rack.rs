//! Modern Channel Rack (Step Sequencer) with rotary volume/pan knobs,
//! responsive step grid, and drag-to-paint step entry.

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use engine::{Channel, Pattern};

use crate::{theme, widgets};

pub enum ChannelRackAction {
    SelectChannel(u32),
    ToggleStep,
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
    SetPatternSteps(usize),
}

const LEFT_CONTROLS_WIDTH: f32 = 286.0;
const RIGHT_REMOVE_WIDTH: f32 = 26.0;

pub fn show_channel_rack(
    ui: &mut Ui,
    channels: &mut [Channel],
    pattern: &mut Pattern,
    selected_channel_id: u32,
    playhead_step: f32,
    is_playing: bool,
    available_plugins: &[(String, String, bool)],
) -> Vec<ChannelRackAction> {
    let mut actions = Vec::new();
    let num_steps = pattern.num_steps;
    let current_step = if is_playing {
        Some((playhead_step.floor() as usize) % num_steps.max(1))
    } else {
        None
    };

    egui::Frame::new()
        .fill(theme::BG_SURFACE)
        .corner_radius(CornerRadius::same(6))
        .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            // Card Header
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("CHANNEL RACK")
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(6.0);

                // 16 / 32 step length pills
                for len in [16usize, 32usize] {
                    if widgets::pill_button(
                        ui,
                        &format!("{len} STEPS"),
                        num_steps == len,
                        theme::ACCENT_CORAL,
                        Color32::from_rgb(16, 18, 22),
                        vec2(58.0, 20.0),
                    )
                    .clicked()
                        && num_steps != len
                    {
                        actions.push(ChannelRackAction::SetPatternSteps(len));
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Add Instrument dropdown
                    ui.menu_button(
                        egui::RichText::new("+ Add Instrument")
                            .size(11.5)
                            .color(theme::TEXT_PRIMARY),
                        |ui| {
                            ui.set_min_width(220.0);
                            ui.label(
                                egui::RichText::new("BUILT-IN INSTRUMENTS")
                                    .size(10.0)
                                    .strong()
                                    .color(theme::TEXT_DIM),
                            );
                            ui.add_space(2.0);
                            for (id, name, _) in available_plugins.iter().filter(|(_, _, e)| !*e) {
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
                                    egui::RichText::new("EXTERNAL DSPF PLUGINS")
                                        .size(10.0)
                                        .strong()
                                        .color(theme::ACCENT_AMBER),
                                );
                                ui.add_space(2.0);
                                for (id, name, _) in externals {
                                    if ui.button(format!("{name}  [DSPF]")).clicked() {
                                        actions.push(ChannelRackAction::AddChannel(id.clone()));
                                        ui.close_menu();
                                    }
                                }
                            }
                        },
                    );
                });
            });

            ui.add_space(6.0);

            // Compute responsive step pad geometry
            let avail_w = ui.available_width();
            let grid_avail = (avail_w - LEFT_CONTROLS_WIDTH - RIGHT_REMOVE_WIDTH - 24.0).max(260.0);
            let gap = if num_steps <= 16 { 4.0 } else { 2.5 };
            let group_gap = if num_steps <= 16 { 10.0 } else { 6.0 };
            let num_group_gaps = ((num_steps.saturating_sub(1)) / 4) as f32;
            let total_gaps = (num_steps.saturating_sub(1)) as f32 * gap + num_group_gaps * group_gap;
            let pad_w = ((grid_avail - total_gaps) / num_steps as f32).clamp(14.0, 44.0);
            let total_grid_w = num_steps as f32 * pad_w + total_gaps;

            // Step Beat Ruler
            ui.horizontal(|ui| {
                ui.add_space(LEFT_CONTROLS_WIDTH + 4.0);
                let (ruler_rect, _) =
                    ui.allocate_exact_size(vec2(total_grid_w, 16.0), Sense::hover());
                let painter = ui.painter();

                let mut x = ruler_rect.left();
                for s in 0..num_steps {
                    if s > 0 && s % 4 == 0 {
                        x += group_gap;
                    }
                    let cell = Rect::from_min_size(pos2(x, ruler_rect.top()), vec2(pad_w, 16.0));
                    if current_step == Some(s) {
                        let led = Rect::from_min_size(
                            pos2(cell.left() + 2.0, cell.bottom() - 4.0),
                            vec2((pad_w - 4.0).max(4.0), 3.0),
                        );
                        painter.rect_filled(led, CornerRadius::same(1), theme::ACCENT_CORAL);
                        painter.text(
                            pos2(cell.center().x, cell.top() + 5.0),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", s + 1),
                            egui::FontId::monospace(9.5),
                            theme::ACCENT_CORAL,
                        );
                    } else if s % 4 == 0 {
                        painter.text(
                            pos2(cell.center().x, cell.center().y),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", s / 4 + 1),
                            egui::FontId::monospace(10.0),
                            theme::TEXT_SECONDARY,
                        );
                    } else {
                        painter.circle_filled(cell.center(), 1.3, theme::BORDER_SUBTLE);
                    }
                    x += pad_w + gap;
                }
            });

            ui.add_space(2.0);

            // Channel rows
            let can_remove = channels.len() > 1;
            egui::ScrollArea::vertical()
                .id_salt("channel_rack_scroll")
                .max_height(248.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;

                    for ch in channels.iter_mut() {
                        let is_selected = ch.id == selected_channel_id;
                        let ch_color = Color32::from_rgb(ch.color[0], ch.color[1], ch.color[2]);
                        let track = pattern.ensure_track(ch.id);
                        let has_piano_notes = !track.notes.is_empty();

                        let row_bg = if is_selected {
                            Color32::from_rgb(31, 35, 43)
                        } else {
                            Color32::from_rgb(22, 25, 30)
                        };

                        egui::Frame::new()
                            .fill(row_bg)
                            .corner_radius(CornerRadius::same(5))
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_selected {
                                    Color32::from_rgba_unmultiplied(
                                        ch.color[0],
                                        ch.color[1],
                                        ch.color[2],
                                        120,
                                    )
                                } else {
                                    theme::BORDER_HAIRLINE
                                },
                            ))
                            .inner_margin(egui::Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;

                                    // Mute & Solo pills
                                    if widgets::pill_button(
                                        ui,
                                        "M",
                                        ch.muted,
                                        theme::ACCENT_MUTE,
                                        Color32::WHITE,
                                        vec2(21.0, 22.0),
                                    )
                                    .on_hover_text("Mute channel")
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

                                    if widgets::pill_button(
                                        ui,
                                        "S",
                                        ch.solo,
                                        theme::ACCENT_AMBER,
                                        Color32::from_rgb(16, 18, 22),
                                        vec2(21.0, 22.0),
                                    )
                                    .on_hover_text("Solo channel")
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

                                    // Rotary Volume & Pan knobs
                                    let vol_tip = format!(
                                        "Volume: {:.0}% (double-click to reset)",
                                        ch.volume * 100.0
                                    );
                                    if widgets::rotary_knob(
                                        ui,
                                        &mut ch.volume,
                                        0.0,
                                        1.4,
                                        0.85,
                                        24.0,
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

                                    let pan_tip = format!(
                                        "Pan: {:+.0}% (double-click to center)",
                                        ch.pan * 100.0
                                    );
                                    if widgets::rotary_knob(
                                        ui,
                                        &mut ch.pan,
                                        -1.0,
                                        1.0,
                                        0.0,
                                        24.0,
                                        theme::ACCENT_SKY,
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

                                    // Channel plate (left color stripe + name + PR badge + audition)
                                    let (plate_rect, plate_resp) =
                                        ui.allocate_exact_size(vec2(158.0, 26.0), Sense::click());
                                    let p = ui.painter();
                                    let plate_fill = if is_selected {
                                        Color32::from_rgb(42, 47, 58)
                                    } else if plate_resp.hovered() {
                                        theme::BG_HOVER
                                    } else {
                                        theme::BG_ELEVATED
                                    };
                                    p.rect(
                                        plate_rect,
                                        CornerRadius::same(4),
                                        plate_fill,
                                        Stroke::new(1.0_f32, theme::BORDER_HAIRLINE),
                                        StrokeKind::Inside,
                                    );

                                    // Left color bar
                                    let stripe = Rect::from_min_size(
                                        plate_rect.min + vec2(1.0, 1.0),
                                        vec2(4.0, plate_rect.height() - 2.0),
                                    );
                                    p.rect_filled(stripe, CornerRadius::same(2), ch_color);

                                    // Channel name
                                    p.text(
                                        pos2(plate_rect.left() + 12.0, plate_rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        &ch.name,
                                        egui::FontId::proportional(12.0),
                                        if is_selected {
                                            Color32::WHITE
                                        } else {
                                            theme::TEXT_PRIMARY
                                        },
                                    );

                                    // Piano Roll badge if track has notes
                                    if has_piano_notes {
                                        let badge = Rect::from_min_size(
                                            pos2(plate_rect.right() - 26.0, plate_rect.top() + 6.0),
                                            vec2(20.0, 14.0),
                                        );
                                        p.rect_filled(badge, CornerRadius::same(3), theme::BG_WELL);
                                        p.text(
                                            badge.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "PR",
                                            egui::FontId::monospace(8.5),
                                            ch_color,
                                        );
                                    }

                                    if plate_resp.clicked() {
                                        actions.push(ChannelRackAction::SelectChannel(ch.id));
                                        actions.push(ChannelRackAction::PreviewChannel(ch.id));
                                    }

                                    ui.add_space(4.0);

                                    // Step Sequencer Pads (click or drag to toggle/paint)
                                    let pad_h = 26.0;
                                    let (grid_rect, grid_resp) = ui.allocate_exact_size(
                                        Vec2::new(total_grid_w, pad_h),
                                        Sense::click_and_drag(),
                                    );
                                    let painter = ui.painter();

                                    let primary_down =
                                        grid_resp.clicked() || grid_resp.dragged_by(egui::PointerButton::Primary);
                                    let secondary_down = grid_resp.secondary_clicked()
                                        || grid_resp.dragged_by(egui::PointerButton::Secondary);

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

                                        let off_fill = if (s / 4) % 2 == 0 {
                                            theme::STEP_GROUP_A
                                        } else {
                                            theme::STEP_GROUP_B
                                        };

                                        let fill = if cell.active {
                                            ch_color
                                        } else if hovered {
                                            theme::BG_HOVER
                                        } else {
                                            off_fill
                                        };

                                        painter.rect_filled(pad, CornerRadius::same(4), fill);

                                        // Subtle inner top bevel sheen when active
                                        if cell.active {
                                            let sheen = Rect::from_min_size(
                                                pos2(pad.left() + 3.0, pad.top() + 2.5),
                                                vec2((pad_w - 6.0).max(2.0), 2.5),
                                            );
                                            painter.rect_filled(
                                                sheen,
                                                CornerRadius::same(1),
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 115),
                                            );
                                        }

                                        let border = if current_step == Some(s) {
                                            Stroke::new(1.5_f32, Color32::WHITE)
                                        } else if hovered {
                                            Stroke::new(1.0_f32, theme::BORDER_STRONG)
                                        } else {
                                            Stroke::new(1.0_f32, Color32::from_rgb(24, 27, 33))
                                        };
                                        painter.rect_stroke(
                                            pad,
                                            CornerRadius::same(4),
                                            border,
                                            StrokeKind::Inside,
                                        );

                                        // Handle click or drag-paint
                                        if let Some(pos) = grid_resp.interact_pointer_pos() {
                                            if pad.contains(pos) {
                                                if grid_resp.clicked() {
                                                    cell.active = !cell.active;
                                                    actions.push(ChannelRackAction::ToggleStep);
                                                } else if primary_down && !cell.active {
                                                    cell.active = true;
                                                    actions.push(ChannelRackAction::ToggleStep);
                                                } else if secondary_down && cell.active {
                                                    cell.active = false;
                                                    actions.push(ChannelRackAction::ToggleStep);
                                                }
                                            }
                                        }

                                        x += pad_w + gap;
                                    }

                                    // Subtle remove button
                                    if can_remove {
                                        let (del_rect, del_resp) =
                                            ui.allocate_exact_size(vec2(20.0, 22.0), Sense::click());
                                        ui.painter().text(
                                            del_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "×",
                                            egui::FontId::proportional(14.0),
                                            if del_resp.hovered() {
                                                theme::ACCENT_MUTE
                                            } else {
                                                theme::TEXT_DIM
                                            },
                                        );
                                        if del_resp.on_hover_text("Remove channel").clicked() {
                                            actions.push(ChannelRackAction::RemoveChannel(ch.id));
                                        }
                                    }
                                });
                            });
                    }
                });
        });

    actions
}

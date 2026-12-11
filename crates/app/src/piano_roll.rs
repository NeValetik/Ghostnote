//! Modern interactive Piano Roll with top beat ruler, realistic piano keyboard,
//! auto-centered octave scroll, note draw/move/resize, and velocity lane.

use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use engine::{Channel, Pattern, PianoNote};

use crate::{theme, widgets};

const MIN_PITCH: u8 = 36; // C2
const MAX_PITCH: u8 = 84; // C6
const ROW_HEIGHT: f32 = 17.0;
const KEYBOARD_WIDTH: f32 = 60.0;
const RULER_HEIGHT: f32 = 20.0;
const VELOCITY_LANE_HEIGHT: f32 = 52.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SnapGrid {
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

impl SnapGrid {
    pub fn step_size(self) -> f32 {
        match self {
            SnapGrid::Quarter => 4.0,
            SnapGrid::Eighth => 2.0,
            SnapGrid::Sixteenth => 1.0,
            SnapGrid::ThirtySecond => 0.5,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SnapGrid::Quarter => "1/4",
            SnapGrid::Eighth => "1/8",
            SnapGrid::Sixteenth => "1/16",
            SnapGrid::ThirtySecond => "1/32",
        }
    }
}

enum DragMode {
    Move {
        note_id: u64,
        grab_step_offset: f32,
        orig_pitch: u8,
    },
    Resize {
        note_id: u64,
    },
    Draw {
        note_id: u64,
        anchor_step: f32,
    },
}

pub enum PianoRollAction {
    PatternChanged,
    PreviewNoteOn(u8),
    PreviewNoteOff(u8),
}

pub struct PianoRollState {
    pub snap: SnapGrid,
    drag: Option<DragMode>,
    previewing_key: Option<u8>,
    last_note_len: f32,
    initialized_scroll: bool,
}

impl Default for PianoRollState {
    fn default() -> Self {
        Self {
            snap: SnapGrid::Sixteenth,
            drag: None,
            previewing_key: None,
            last_note_len: 1.0,
            initialized_scroll: false,
        }
    }
}

impl PianoRollState {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        channel: &Channel,
        pattern: &mut Pattern,
        next_note_id: &mut u64,
        playhead_step: f32,
        is_playing: bool,
    ) -> Vec<PianoRollAction> {
        let mut actions = Vec::new();
        let ch_color = Color32::from_rgb(channel.color[0], channel.color[1], channel.color[2]);
        let num_steps = pattern.num_steps;

        egui::Frame::new()
            .fill(theme::BG_SURFACE)
            .corner_radius(CornerRadius::same(6))
            .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                // Header bar
                ui.horizontal(|ui| {
                    let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 4.5, ch_color);

                    ui.label(
                        egui::RichText::new("PIANO ROLL")
                            .size(11.0)
                            .strong()
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.label(
                        egui::RichText::new(format!("·  {}", channel.name))
                            .size(12.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );

                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("SNAP")
                            .size(10.0)
                            .strong()
                            .color(theme::TEXT_DIM),
                    );
                    for snap in [
                        SnapGrid::Quarter,
                        SnapGrid::Eighth,
                        SnapGrid::Sixteenth,
                        SnapGrid::ThirtySecond,
                    ] {
                        if widgets::pill_button(
                            ui,
                            snap.label(),
                            self.snap == snap,
                            theme::ACCENT_CORAL,
                            Color32::from_rgb(16, 18, 22),
                            vec2(34.0, 20.0),
                        )
                        .clicked()
                        {
                            self.snap = snap;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new("Clear")
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .on_hover_text("Clear all notes in this pattern for this channel")
                            .clicked()
                        {
                            let track = pattern.ensure_track(channel.id);
                            if !track.notes.is_empty() {
                                track.notes.clear();
                                actions.push(PianoRollAction::PatternChanged);
                            }
                        }

                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("L-drag: draw/move  ·  Right edge: resize  ·  R-click: erase")
                                .size(10.5)
                                .color(theme::TEXT_DIM),
                        );
                    });
                });

                ui.add_space(6.0);

                let track = pattern.ensure_track(channel.id);
                let avail_w = (ui.available_width() - KEYBOARD_WIDTH - 12.0).max(280.0);
                let step_width = (avail_w / num_steps as f32).max(20.0);
                let grid_w = step_width * num_steps as f32;
                let num_rows = (MAX_PITCH - MIN_PITCH + 1) as usize;
                let grid_h = num_rows as f32 * ROW_HEIGHT;

                // Sticky Top Bar/Beat Ruler
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (corner_rect, _) =
                        ui.allocate_exact_size(vec2(KEYBOARD_WIDTH, RULER_HEIGHT), Sense::hover());
                    ui.painter().rect_filled(
                        corner_rect,
                        CornerRadius {
                            nw: 4,
                            ne: 0,
                            sw: 0,
                            se: 0,
                        },
                        theme::BG_WELL,
                    );
                    ui.painter().text(
                        corner_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "KEYS",
                        egui::FontId::monospace(9.0),
                        theme::TEXT_DIM,
                    );

                    let (ruler_rect, _) =
                        ui.allocate_exact_size(vec2(grid_w, RULER_HEIGHT), Sense::hover());
                    let rp = ui.painter();
                    rp.rect_filled(
                        ruler_rect,
                        CornerRadius {
                            nw: 0,
                            ne: 4,
                            sw: 0,
                            se: 0,
                        },
                        theme::BG_WELL,
                    );

                    for s in 0..num_steps {
                        let x = ruler_rect.left() + s as f32 * step_width;
                        if s % 4 == 0 {
                            let bar = s / 16 + 1;
                            let beat = (s % 16) / 4 + 1;
                            let label = if beat == 1 {
                                format!("{bar}")
                            } else {
                                format!("{bar}.{beat}")
                            };
                            rp.line_segment(
                                [pos2(x, ruler_rect.top() + 3.0), pos2(x, ruler_rect.bottom())],
                                Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                            );
                            rp.text(
                                pos2(x + 4.0, ruler_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                egui::FontId::monospace(10.0),
                                if beat == 1 {
                                    theme::TEXT_PRIMARY
                                } else {
                                    theme::TEXT_DIM
                                },
                            );
                        } else {
                            rp.line_segment(
                                [pos2(x, ruler_rect.bottom() - 4.0), pos2(x, ruler_rect.bottom())],
                                Stroke::new(0.8_f32, theme::BORDER_HAIRLINE),
                            );
                        }
                    }

                    // Playhead marker triangle in ruler
                    if is_playing || playhead_step > 0.0 {
                        let px = ruler_rect.left() + (playhead_step % num_steps as f32) * step_width;
                        let tri = vec![
                            pos2(px - 5.0, ruler_rect.top() + 2.0),
                            pos2(px + 5.0, ruler_rect.top() + 2.0),
                            pos2(px, ruler_rect.bottom()),
                        ];
                        rp.add(egui::Shape::convex_polygon(
                            tri,
                            theme::ACCENT_CORAL,
                            Stroke::NONE,
                        ));
                    }
                });

                // Scrollable Piano Grid
                let roll_max_h = (ui.available_height() - VELOCITY_LANE_HEIGHT - 12.0).max(160.0);

                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("piano_roll_scroll")
                    .max_height(roll_max_h)
                    .auto_shrink([false, false]);

                // Default scroll centered around C4 / A3 so starter melodies & bass are visible immediately
                if !self.initialized_scroll {
                    scroll = scroll.vertical_scroll_offset(18.0 * ROW_HEIGHT);
                    self.initialized_scroll = true;
                }

                scroll.show(ui, |ui| {
                    let (full_rect, _) = ui.allocate_exact_size(
                        vec2(KEYBOARD_WIDTH + grid_w, grid_h),
                        Sense::hover(),
                    );

                    let kb_rect = Rect::from_min_size(full_rect.min, vec2(KEYBOARD_WIDTH, grid_h));
                    let grid_rect = Rect::from_min_size(
                        pos2(full_rect.left() + KEYBOARD_WIDTH, full_rect.top()),
                        vec2(grid_w, grid_h),
                    );

                    let kb_resp =
                        ui.interact(kb_rect, ui.id().with("pr_kb"), Sense::click_and_drag());
                    let grid_resp =
                        ui.interact(grid_rect, ui.id().with("pr_grid"), Sense::click_and_drag());

                    let painter = ui.painter();

                    // 1. Piano Keyboard & Horizontal Grid Rows
                    for row in 0..num_rows {
                        let pitch = MAX_PITCH - row as u8;
                        let y = full_rect.top() + row as f32 * ROW_HEIGHT;
                        let is_black = is_black_key(pitch);

                        // Keyboard key
                        let key_rect = Rect::from_min_size(
                            pos2(kb_rect.left(), y),
                            vec2(KEYBOARD_WIDTH, ROW_HEIGHT),
                        );
                        let is_pressed = self.previewing_key == Some(pitch);

                        // Base white key surface
                        let white_fill = if is_pressed {
                            theme::ACCENT_CORAL
                        } else {
                            Color32::from_rgb(212, 216, 224)
                        };
                        painter.rect_filled(key_rect, CornerRadius::ZERO, white_fill);

                        // Inset realistic black key on the left 62%
                        if is_black {
                            let bk = Rect::from_min_size(
                                pos2(key_rect.left(), y + 0.5),
                                vec2(KEYBOARD_WIDTH * 0.62, ROW_HEIGHT - 1.0),
                            );
                            painter.rect_filled(
                                bk,
                                CornerRadius {
                                    nw: 0,
                                    ne: 2,
                                    sw: 0,
                                    se: 2,
                                },
                                if is_pressed {
                                    theme::ACCENT_CORAL
                                } else {
                                    Color32::from_rgb(26, 29, 35)
                                },
                            );
                        }

                        // Subtle key divider
                        painter.line_segment(
                            [
                                pos2(key_rect.left(), key_rect.bottom()),
                                pos2(key_rect.right(), key_rect.bottom()),
                            ],
                            Stroke::new(0.6_f32, Color32::from_rgb(160, 166, 176)),
                        );

                        // Octave C labels
                        if pitch % 12 == 0 {
                            let octave = (pitch as i32 / 12) - 1;
                            painter.text(
                                pos2(key_rect.right() - 5.0, key_rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format!("C{octave}"),
                                egui::FontId::monospace(9.5),
                                if is_pressed {
                                    Color32::WHITE
                                } else {
                                    Color32::from_rgb(56, 62, 74)
                                },
                            );
                        }

                        // Grid row background
                        let row_rect = Rect::from_min_size(
                            pos2(grid_rect.left(), y),
                            vec2(grid_w, ROW_HEIGHT),
                        );
                        let row_fill = if is_black {
                            Color32::from_rgb(18, 20, 25)
                        } else {
                            Color32::from_rgb(24, 27, 33)
                        };
                        painter.rect_filled(row_rect, CornerRadius::ZERO, row_fill);

                        let line_color = if pitch % 12 == 0 {
                            Color32::from_rgb(48, 54, 66)
                        } else {
                            Color32::from_rgb(31, 35, 43)
                        };
                        painter.line_segment(
                            [
                                pos2(grid_rect.left(), y + ROW_HEIGHT),
                                pos2(grid_rect.right(), y + ROW_HEIGHT),
                            ],
                            Stroke::new(1.0_f32, line_color),
                        );
                    }

                    // Keyboard live preview
                    if kb_resp.is_pointer_button_down_on() {
                        if let Some(pos) = kb_resp.interact_pointer_pos() {
                            let pitch = y_to_pitch(pos.y, grid_rect.top());
                            if self.previewing_key != Some(pitch) {
                                if let Some(prev) = self.previewing_key {
                                    actions.push(PianoRollAction::PreviewNoteOff(prev));
                                }
                                self.previewing_key = Some(pitch);
                                actions.push(PianoRollAction::PreviewNoteOn(pitch));
                            }
                        }
                    } else if let Some(prev) = self.previewing_key.take() {
                        actions.push(PianoRollAction::PreviewNoteOff(prev));
                    }

                    // 2. Vertical bar / beat / step lines
                    for s in 0..=num_steps {
                        let x = grid_rect.left() + s as f32 * step_width;
                        let stroke = if s % 16 == 0 {
                            Stroke::new(1.2_f32, theme::BORDER_STRONG)
                        } else if s % 4 == 0 {
                            Stroke::new(1.0_f32, Color32::from_rgb(48, 54, 66))
                        } else {
                            Stroke::new(0.7_f32, Color32::from_rgb(31, 35, 43))
                        };
                        painter.line_segment(
                            [pos2(x, grid_rect.top()), pos2(x, grid_rect.bottom())],
                            stroke,
                        );
                    }

                    // 3. Note editing interaction
                    let snap = self.snap.step_size();
                    if let Some(pos) = grid_resp.interact_pointer_pos() {
                        let step_f =
                            ((pos.x - grid_rect.left()) / step_width).clamp(0.0, num_steps as f32);
                        let pitch = y_to_pitch(pos.y, grid_rect.top());

                        if grid_resp.secondary_clicked() {
                            if let Some(idx) = find_note_at(&track.notes, pos, grid_rect, step_width)
                            {
                                track.notes.remove(idx);
                                actions.push(PianoRollAction::PatternChanged);
                            }
                        }

                        if grid_resp.drag_started_by(egui::PointerButton::Primary)
                            || grid_resp.clicked_by(egui::PointerButton::Primary)
                        {
                            if let Some(idx) = find_note_at(&track.notes, pos, grid_rect, step_width)
                            {
                                let note = &track.notes[idx];
                                let nrect = note_rect(note, grid_rect, step_width);
                                if pos.x >= nrect.right() - 8.0 && nrect.width() >= 14.0 {
                                    self.drag = Some(DragMode::Resize { note_id: note.id });
                                } else {
                                    self.drag = Some(DragMode::Move {
                                        note_id: note.id,
                                        grab_step_offset: step_f - note.start_step,
                                        orig_pitch: note.pitch,
                                    });
                                }
                            } else {
                                let snapped_start = (step_f / snap).floor() * snap;
                                let start =
                                    snapped_start.clamp(0.0, (num_steps as f32 - snap).max(0.0));
                                let id = *next_note_id;
                                *next_note_id += 1;
                                let dur = self.last_note_len.max(snap).min(num_steps as f32 - start);
                                track.notes.push(PianoNote {
                                    id,
                                    pitch,
                                    start_step: start,
                                    duration_steps: dur.max(0.25),
                                    velocity: 0.85,
                                });
                                self.drag = Some(DragMode::Draw {
                                    note_id: id,
                                    anchor_step: start,
                                });
                                actions.push(PianoRollAction::PreviewNoteOn(pitch));
                                actions.push(PianoRollAction::PatternChanged);
                            }
                        }

                        if grid_resp.dragged_by(egui::PointerButton::Primary) {
                            if let Some(mode) = &mut self.drag {
                                let mut changed = false;
                                match mode {
                                    DragMode::Move {
                                        note_id,
                                        grab_step_offset,
                                        orig_pitch,
                                    } => {
                                        if let Some(note) =
                                            track.notes.iter_mut().find(|n| n.id == *note_id)
                                        {
                                            let raw_start = (step_f - *grab_step_offset).max(0.0);
                                            let new_start = ((raw_start / snap).round() * snap)
                                                .clamp(
                                                    0.0,
                                                    (num_steps as f32 - note.duration_steps)
                                                        .max(0.0),
                                                );
                                            if (note.start_step - new_start).abs() > 0.001
                                                || note.pitch != pitch
                                            {
                                                note.start_step = new_start;
                                                if note.pitch != pitch {
                                                    note.pitch = pitch;
                                                    if *orig_pitch != pitch {
                                                        *orig_pitch = pitch;
                                                        actions.push(
                                                            PianoRollAction::PreviewNoteOn(pitch),
                                                        );
                                                    }
                                                }
                                                changed = true;
                                            }
                                        }
                                    }
                                    DragMode::Resize { note_id } => {
                                        if let Some(note) =
                                            track.notes.iter_mut().find(|n| n.id == *note_id)
                                        {
                                            let raw_end = ((step_f / snap).round() * snap)
                                                .clamp(note.start_step + snap, num_steps as f32);
                                            let new_dur = (raw_end - note.start_step).max(snap);
                                            if (note.duration_steps - new_dur).abs() > 0.001 {
                                                note.duration_steps = new_dur;
                                                self.last_note_len = new_dur;
                                                changed = true;
                                            }
                                        }
                                    }
                                    DragMode::Draw {
                                        note_id,
                                        anchor_step,
                                    } => {
                                        if let Some(note) =
                                            track.notes.iter_mut().find(|n| n.id == *note_id)
                                        {
                                            let raw_end = ((step_f / snap).ceil() * snap)
                                                .clamp(*anchor_step + snap, num_steps as f32);
                                            let new_dur = (raw_end - *anchor_step).max(snap);
                                            if (note.duration_steps - new_dur).abs() > 0.001 {
                                                note.duration_steps = new_dur;
                                                self.last_note_len = new_dur;
                                                changed = true;
                                            }
                                        }
                                    }
                                }
                                if changed {
                                    actions.push(PianoRollAction::PatternChanged);
                                }
                            }
                        }
                    }

                    if grid_resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                        if let Some(DragMode::Draw { note_id, .. }) = self.drag.take() {
                            if let Some(note) = track.notes.iter().find(|n| n.id == note_id) {
                                actions.push(PianoRollAction::PreviewNoteOff(note.pitch));
                            }
                        } else {
                            self.drag = None;
                        }
                    }

                    // 4. Draw Notes
                    for note in &track.notes {
                        if note.pitch < MIN_PITCH || note.pitch > MAX_PITCH {
                            continue;
                        }
                        let rect = note_rect(note, grid_rect, step_width).shrink2(vec2(1.0, 1.5));
                        let brightness = 0.55 + 0.45 * note.velocity;
                        let fill = Color32::from_rgb(
                            (ch_color.r() as f32 * brightness).min(255.0) as u8,
                            (ch_color.g() as f32 * brightness).min(255.0) as u8,
                            (ch_color.b() as f32 * brightness).min(255.0) as u8,
                        );
                        painter.rect_filled(rect, CornerRadius::same(3), fill);

                        // Subtle top highlight
                        let hl = Rect::from_min_size(
                            pos2(rect.left() + 2.0, rect.top() + 1.0),
                            vec2((rect.width() - 4.0).max(1.0), 2.0),
                        );
                        painter.rect_filled(
                            hl,
                            CornerRadius::same(1),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 75),
                        );

                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, Color32::from_rgb(16, 18, 22)),
                            StrokeKind::Inside,
                        );

                        if rect.width() > 16.0 {
                            painter.line_segment(
                                [
                                    pos2(rect.right() - 4.0, rect.top() + 3.0),
                                    pos2(rect.right() - 4.0, rect.bottom() - 3.0),
                                ],
                                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 85)),
                            );
                        }
                        if rect.width() > 28.0 {
                            painter.text(
                                pos2(rect.left() + 5.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                midi_note_name(note.pitch),
                                egui::FontId::monospace(9.5),
                                Color32::from_rgb(16, 18, 22),
                            );
                        }
                    }

                    // 5. Playhead vertical sweep line
                    if is_playing || playhead_step > 0.0 {
                        let px = grid_rect.left() + (playhead_step % num_steps as f32) * step_width;
                        painter.line_segment(
                            [pos2(px, grid_rect.top()), pos2(px, grid_rect.bottom())],
                            Stroke::new(1.5_f32, theme::ACCENT_CORAL),
                        );
                    }
                });

                // 6. Velocity Lane
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (label_rect, _) = ui.allocate_exact_size(
                        vec2(KEYBOARD_WIDTH, VELOCITY_LANE_HEIGHT),
                        Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        label_rect,
                        CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: 4,
                            se: 0,
                        },
                        theme::BG_WELL,
                    );
                    ui.painter().text(
                        label_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "VEL",
                        egui::FontId::monospace(9.5),
                        theme::TEXT_DIM,
                    );

                    let (vel_rect, vel_resp) = ui.allocate_exact_size(
                        vec2(grid_w, VELOCITY_LANE_HEIGHT),
                        Sense::click_and_drag(),
                    );
                    let painter = ui.painter();
                    painter.rect_filled(
                        vel_rect,
                        CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: 0,
                            se: 4,
                        },
                        theme::BG_WELL,
                    );
                    painter.rect_stroke(
                        vel_rect,
                        CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: 0,
                            se: 4,
                        },
                        Stroke::new(1.0_f32, theme::BORDER_HAIRLINE),
                        StrokeKind::Inside,
                    );

                    for s in (0..=num_steps).step_by(4) {
                        let x = vel_rect.left() + s as f32 * step_width;
                        painter.line_segment(
                            [pos2(x, vel_rect.top()), pos2(x, vel_rect.bottom())],
                            Stroke::new(0.8_f32, Color32::from_rgb(31, 35, 43)),
                        );
                    }

                    if vel_resp.clicked() || vel_resp.dragged() {
                        if let Some(pos) = vel_resp.interact_pointer_pos() {
                            let step_pos = (pos.x - vel_rect.left()) / step_width;
                            let new_vel = (1.0 - (pos.y - vel_rect.top()) / vel_rect.height())
                                .clamp(0.08, 1.0);
                            if let Some(note) = track
                                .notes
                                .iter_mut()
                                .min_by(|a, b| {
                                    (a.start_step - step_pos)
                                        .abs()
                                        .partial_cmp(&(b.start_step - step_pos).abs())
                                        .unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .filter(|n| (n.start_step - step_pos).abs() < 0.75)
                            {
                                note.velocity = new_vel;
                                actions.push(PianoRollAction::PatternChanged);
                            }
                        }
                    }

                    for note in &track.notes {
                        let x = vel_rect.left() + note.start_step * step_width + 5.0;
                        let h = note.velocity * (vel_rect.height() - 8.0);
                        let top_y = vel_rect.bottom() - 4.0 - h;
                        painter.line_segment(
                            [pos2(x, vel_rect.bottom() - 4.0), pos2(x, top_y)],
                            Stroke::new(3.0_f32, ch_color),
                        );
                        painter.circle_filled(pos2(x, top_y), 3.2, Color32::WHITE);
                    }
                });
            });

        actions
    }
}

fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

fn midi_note_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let octave = (pitch as i32 / 12) - 1;
    format!("{}{octave}", NAMES[(pitch % 12) as usize])
}

fn y_to_pitch(y: f32, grid_top: f32) -> u8 {
    let row = ((y - grid_top) / ROW_HEIGHT).floor() as i32;
    let max_row = (MAX_PITCH - MIN_PITCH) as i32;
    (MAX_PITCH as i32 - row.clamp(0, max_row)) as u8
}

fn note_rect(note: &PianoNote, grid_rect: Rect, step_width: f32) -> Rect {
    let row = (MAX_PITCH - note.pitch.clamp(MIN_PITCH, MAX_PITCH)) as f32;
    let x = grid_rect.left() + note.start_step * step_width;
    let y = grid_rect.top() + row * ROW_HEIGHT;
    let w = (note.duration_steps * step_width).max(6.0);
    Rect::from_min_size(pos2(x, y), vec2(w, ROW_HEIGHT))
}

fn find_note_at(notes: &[PianoNote], pos: Pos2, grid_rect: Rect, step_width: f32) -> Option<usize> {
    notes
        .iter()
        .enumerate()
        .rev()
        .find(|(_, n)| note_rect(n, grid_rect, step_width).contains(pos))
        .map(|(i, _)| i)
}

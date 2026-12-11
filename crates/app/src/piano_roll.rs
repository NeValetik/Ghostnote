//! Interactive Piano Roll with vertical keyboard, note draw/move/resize,
//! snap quantization, live playhead, and velocity lane.

use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use engine::{Channel, Pattern, PianoNote};

use crate::theme;

/// Visible pitch range: C2 (36) to C6 (84) -> 49 semitones.
const MIN_PITCH: u8 = 36;
const MAX_PITCH: u8 = 84;
const ROW_HEIGHT: f32 = 16.0;
const KEYBOARD_WIDTH: f32 = 54.0;
const VELOCITY_LANE_HEIGHT: f32 = 54.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SnapGrid {
    Quarter,     // 4 steps
    Eighth,      // 2 steps
    Sixteenth,   // 1 step
    ThirtySecond, // 0.5 step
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
}

impl Default for PianoRollState {
    fn default() -> Self {
        Self {
            snap: SnapGrid::Sixteenth,
            drag: None,
            previewing_key: None,
            last_note_len: 1.0,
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

        // Header toolbar
        ui.horizontal(|ui| {
            let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
            ui.painter()
                .rect_filled(swatch, CornerRadius::same(2), ch_color);

            ui.label(
                egui::RichText::new(format!("PIANO ROLL  —  {}", channel.name))
                    .size(11.5)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            ui.separator();

            ui.label(
                egui::RichText::new("Snap:")
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
            );
            for snap in [
                SnapGrid::Quarter,
                SnapGrid::Eighth,
                SnapGrid::Sixteenth,
                SnapGrid::ThirtySecond,
            ] {
                if ui
                    .selectable_label(self.snap == snap, snap.label())
                    .clicked()
                {
                    self.snap = snap;
                }
            }

            ui.separator();
            if ui
                .button("Clear Notes")
                .on_hover_text("Remove all piano roll notes for this channel in the active pattern")
                .clicked()
            {
                let track = pattern.ensure_track(channel.id);
                if !track.notes.is_empty() {
                    track.notes.clear();
                    actions.push(PianoRollAction::PatternChanged);
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new("L-click: draw / move  |  Drag right edge: resize  |  R-click: delete")
                        .size(10.5)
                        .color(theme::TEXT_MUTED),
                );
            });
        });

        ui.add_space(4.0);

        let track = pattern.ensure_track(channel.id);
        let avail_w = (ui.available_width() - KEYBOARD_WIDTH - 16.0).max(320.0);
        let step_width = (avail_w / num_steps as f32).max(20.0);
        let grid_w = step_width * num_steps as f32;
        let num_rows = (MAX_PITCH - MIN_PITCH + 1) as usize;
        let grid_h = num_rows as f32 * ROW_HEIGHT;

        // Reserve space for the velocity lane at the bottom
        let roll_max_h = (ui.available_height() - VELOCITY_LANE_HEIGHT - 16.0).max(160.0);

        egui::ScrollArea::vertical()
            .id_salt("piano_roll_scroll")
            .max_height(roll_max_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (full_rect, _) = ui.allocate_exact_size(
                    vec2(KEYBOARD_WIDTH + grid_w, grid_h),
                    Sense::hover(),
                );

                let kb_rect = Rect::from_min_size(full_rect.min, vec2(KEYBOARD_WIDTH, grid_h));
                let grid_rect = Rect::from_min_size(
                    pos2(full_rect.left() + KEYBOARD_WIDTH, full_rect.top()),
                    vec2(grid_w, grid_h),
                );

                let kb_resp = ui.interact(kb_rect, ui.id().with("pr_kb"), Sense::click_and_drag());
                let grid_resp =
                    ui.interact(grid_rect, ui.id().with("pr_grid"), Sense::click_and_drag());

                let painter = ui.painter();

                // 1. Draw vertical piano keyboard & horizontal grid rows
                for row in 0..num_rows {
                    let pitch = MAX_PITCH - row as u8;
                    let y = full_rect.top() + row as f32 * ROW_HEIGHT;
                    let is_black = is_black_key(pitch);

                    // Keyboard key
                    let key_rect = Rect::from_min_size(pos2(kb_rect.left(), y), vec2(KEYBOARD_WIDTH, ROW_HEIGHT));
                    let is_pressed = self.previewing_key == Some(pitch);
                    let key_fill = if is_pressed {
                        theme::ACCENT_AMBER
                    } else if is_black {
                        Color32::from_rgb(26, 28, 32)
                    } else {
                        Color32::from_rgb(206, 209, 214)
                    };
                    painter.rect_filled(key_rect, CornerRadius::ZERO, key_fill);
                    painter.line_segment(
                        [pos2(key_rect.left(), key_rect.bottom()), pos2(key_rect.right(), key_rect.bottom())],
                        Stroke::new(0.5_f32, Color32::from_rgb(40, 42, 46)),
                    );

                    // Label C notes
                    if pitch % 12 == 0 {
                        let octave = (pitch as i32 / 12) - 1;
                        painter.text(
                            pos2(key_rect.right() - 4.0, key_rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!("C{octave}"),
                            egui::FontId::monospace(9.5),
                            if is_pressed {
                                Color32::BLACK
                            } else {
                                Color32::from_rgb(45, 48, 54)
                            },
                        );
                    }

                    // Grid row background
                    let row_rect = Rect::from_min_size(pos2(grid_rect.left(), y), vec2(grid_w, ROW_HEIGHT));
                    let row_fill = if is_black {
                        Color32::from_rgb(22, 24, 28)
                    } else {
                        Color32::from_rgb(29, 31, 36)
                    };
                    painter.rect_filled(row_rect, CornerRadius::ZERO, row_fill);

                    // Horizontal divider (brighter below C notes)
                    let line_color = if pitch % 12 == 0 {
                        Color32::from_rgb(56, 61, 70)
                    } else {
                        Color32::from_rgb(36, 39, 45)
                    };
                    painter.line_segment(
                        [pos2(grid_rect.left(), y + ROW_HEIGHT), pos2(grid_rect.right(), y + ROW_HEIGHT)],
                        Stroke::new(1.0_f32, line_color),
                    );
                }

                // Keyboard preview interaction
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

                // 2. Vertical beat & step grid lines
                for s in 0..=num_steps {
                    let x = grid_rect.left() + s as f32 * step_width;
                    let stroke = if s % 16 == 0 {
                        Stroke::new(1.2_f32, theme::BORDER_STRONG)
                    } else if s % 4 == 0 {
                        Stroke::new(1.0_f32, Color32::from_rgb(58, 62, 70))
                    } else {
                        Stroke::new(0.7_f32, Color32::from_rgb(37, 40, 46))
                    };
                    painter.line_segment(
                        [pos2(x, grid_rect.top()), pos2(x, grid_rect.bottom())],
                        stroke,
                    );
                }

                // 3. Pointer interaction on notes / grid
                let snap = self.snap.step_size();
                if let Some(pos) = grid_resp.interact_pointer_pos() {
                    let step_f = ((pos.x - grid_rect.left()) / step_width).clamp(0.0, num_steps as f32);
                    let pitch = y_to_pitch(pos.y, grid_rect.top());

                    // Right-click deletes note under cursor
                    if grid_resp.secondary_clicked() {
                        if let Some(idx) = find_note_at(&track.notes, pos, grid_rect, step_width) {
                            track.notes.remove(idx);
                            actions.push(PianoRollAction::PatternChanged);
                        }
                    }

                    // Primary drag start
                    if grid_resp.drag_started_by(egui::PointerButton::Primary)
                        || grid_resp.clicked_by(egui::PointerButton::Primary)
                    {
                        if let Some(idx) = find_note_at(&track.notes, pos, grid_rect, step_width) {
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
                            // Create a new note snapped to grid
                            let snapped_start = (step_f / snap).floor() * snap;
                            let start = snapped_start.clamp(0.0, (num_steps as f32 - snap).max(0.0));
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

                    // Active drag update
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
                                            .clamp(0.0, (num_steps as f32 - note.duration_steps).max(0.0));
                                        if (note.start_step - new_start).abs() > 0.001
                                            || note.pitch != pitch
                                        {
                                            note.start_step = new_start;
                                            if note.pitch != pitch {
                                                note.pitch = pitch;
                                                if *orig_pitch != pitch {
                                                    *orig_pitch = pitch;
                                                    actions.push(PianoRollAction::PreviewNoteOn(pitch));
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

                // 4. Draw notes
                for note in &track.notes {
                    if note.pitch < MIN_PITCH || note.pitch > MAX_PITCH {
                        continue;
                    }
                    let rect = note_rect(note, grid_rect, step_width).shrink2(vec2(0.5, 1.0));
                    let brightness = 0.55 + 0.45 * note.velocity;
                    let fill = Color32::from_rgb(
                        (ch_color.r() as f32 * brightness).min(255.0) as u8,
                        (ch_color.g() as f32 * brightness).min(255.0) as u8,
                        (ch_color.b() as f32 * brightness).min(255.0) as u8,
                    );
                    painter.rect_filled(rect, CornerRadius::same(2), fill);
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(2),
                        Stroke::new(1.0_f32, Color32::from_rgb(18, 20, 22)),
                        StrokeKind::Inside,
                    );

                    // Subtle right-edge resize indicator
                    if rect.width() > 14.0 {
                        painter.line_segment(
                            [
                                pos2(rect.right() - 4.0, rect.top() + 3.0),
                                pos2(rect.right() - 4.0, rect.bottom() - 3.0),
                            ],
                            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 90)),
                        );
                    }
                    // Note name inside wide notes
                    if rect.width() > 26.0 {
                        painter.text(
                            pos2(rect.left() + 4.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            midi_note_name(note.pitch),
                            egui::FontId::monospace(9.0),
                            Color32::from_rgb(16, 17, 19),
                        );
                    }
                }

                // 5. Playhead vertical line
                if is_playing || playhead_step > 0.0 {
                    let px = grid_rect.left() + (playhead_step % num_steps as f32) * step_width;
                    painter.line_segment(
                        [pos2(px, grid_rect.top()), pos2(px, grid_rect.bottom())],
                        Stroke::new(1.5_f32, theme::ACCENT_AMBER),
                    );
                }
            });

        // 6. Velocity Lane at the bottom
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            let (label_rect, _) =
                ui.allocate_exact_size(vec2(KEYBOARD_WIDTH, VELOCITY_LANE_HEIGHT), Sense::hover());
            ui.painter()
                .rect_filled(label_rect, CornerRadius::same(2), theme::BG_WELL);
            ui.painter().text(
                label_rect.center(),
                egui::Align2::CENTER_CENTER,
                "VEL",
                egui::FontId::monospace(10.0),
                theme::TEXT_MUTED,
            );

            let (vel_rect, vel_resp) =
                ui.allocate_exact_size(vec2(grid_w, VELOCITY_LANE_HEIGHT), Sense::click_and_drag());
            let painter = ui.painter();
            painter.rect_filled(vel_rect, CornerRadius::same(2), theme::BG_WELL);
            painter.rect_stroke(
                vel_rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );

            // Beat lines in velocity lane
            for s in (0..=num_steps).step_by(4) {
                let x = vel_rect.left() + s as f32 * step_width;
                painter.line_segment(
                    [pos2(x, vel_rect.top()), pos2(x, vel_rect.bottom())],
                    Stroke::new(0.8_f32, Color32::from_rgb(38, 41, 47)),
                );
            }

            // Edit velocity on click/drag
            if vel_resp.clicked() || vel_resp.dragged() {
                if let Some(pos) = vel_resp.interact_pointer_pos() {
                    let step_pos = (pos.x - vel_rect.left()) / step_width;
                    let new_vel = (1.0 - (pos.y - vel_rect.top()) / vel_rect.height())
                        .clamp(0.08, 1.0);
                    // Find closest note start within 0.6 steps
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

            // Draw velocity stalks
            for note in &track.notes {
                let x = vel_rect.left() + note.start_step * step_width + 4.0;
                let h = note.velocity * (vel_rect.height() - 6.0);
                let top_y = vel_rect.bottom() - 3.0 - h;
                painter.line_segment(
                    [pos2(x, vel_rect.bottom() - 3.0), pos2(x, top_y)],
                    Stroke::new(3.0_f32, ch_color),
                );
                painter.circle_filled(pos2(x, top_y), 3.0, Color32::WHITE);
            }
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

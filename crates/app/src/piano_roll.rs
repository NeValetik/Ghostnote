//! Ableton + FL Studio inspired Piano Roll:
//! - Target Channel switcher right in the header
//! - Ghost Notes (view notes from sibling channels in the pattern)
//! - Scale Highlighting (Minor, Major, Pentatonic)
//! - Right-drag sweep eraser, cursor icons for resize/move, Ctrl+Wheel horizontal zoom
//! - Auto-scroll to the selected channel's octave range on channel switch
//! - Velocity lane docked cleanly at the bottom.

use egui::{
    Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use engine::{Channel, Pattern, PianoNote};

use crate::{theme, widgets};

const MIN_PITCH: u8 = 24; // C1
const MAX_PITCH: u8 = 96; // C7
const ROW_HEIGHT: f32 = 16.0;
const KEYBOARD_WIDTH: f32 = 56.0;
const RULER_HEIGHT: f32 = 19.0;
const VELOCITY_LANE_HEIGHT: f32 = 48.0;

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScaleKind {
    Off,
    Minor,
    Major,
    PentatonicMinor,
}

impl ScaleKind {
    pub fn label(self) -> &'static str {
        match self {
            ScaleKind::Off => "OFF",
            ScaleKind::Minor => "MIN",
            ScaleKind::Major => "MAJ",
            ScaleKind::PentatonicMinor => "PENT",
        }
    }

    pub fn contains(self, pitch: u8, root_pc: u8) -> bool {
        let rel = (pitch + 12 - (root_pc % 12)) % 12;
        match self {
            ScaleKind::Off => !is_black_key(pitch),
            ScaleKind::Minor => matches!(rel, 0 | 2 | 3 | 5 | 7 | 8 | 10),
            ScaleKind::Major => matches!(rel, 0 | 2 | 4 | 5 | 7 | 9 | 11),
            ScaleKind::PentatonicMinor => matches!(rel, 0 | 3 | 5 | 7 | 10),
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
    SelectChannel(u32),
    PreviewNoteOn(u8),
    PreviewNoteOff(u8),
}

pub struct PianoRollState {
    pub snap: SnapGrid,
    pub ghost_notes: bool,
    pub scale_kind: ScaleKind,
    pub scale_root: u8, // 0=C .. 9=A
    pub zoom_x: f32,
    drag: Option<DragMode>,
    previewing_key: Option<u8>,
    last_note_len: f32,
    last_focused_channel: Option<u32>,
}

impl Default for PianoRollState {
    fn default() -> Self {
        Self {
            snap: SnapGrid::Sixteenth,
            ghost_notes: true,
            scale_kind: ScaleKind::Minor,
            scale_root: 9, // A minor (matches starter groove)
            zoom_x: 1.0,
            drag: None,
            previewing_key: None,
            last_note_len: 1.0,
            last_focused_channel: None,
        }
    }
}

impl PianoRollState {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        all_channels: &[Channel],
        selected_channel: &Channel,
        pattern: &mut Pattern,
        next_note_id: &mut u64,
        playhead_step: f32,
        is_playing: bool,
        held_qwerty_notes: &[u8],
    ) -> Vec<PianoRollAction> {
        let mut actions = Vec::new();
        let ch_color = Color32::from_rgb(
            selected_channel.color[0],
            selected_channel.color[1],
            selected_channel.color[2],
        );
        let num_steps = pattern.num_steps;

        // Flat Docked Toolbar Header
        egui::Frame::new()
            .fill(theme::BG_HEADER)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0_f32, theme::BORDER_DARK))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    ui.label(
                        egui::RichText::new("PIANO ROLL //")
                            .monospace()
                            .size(10.5)
                            .strong()
                            .color(theme::TEXT_MAIN),
                    );

                    // FL-style Target Channel Switcher Menu
                    ui.menu_button(
                        egui::RichText::new(format!("▾ {}", selected_channel.name))
                            .monospace()
                            .size(10.5)
                            .color(ch_color),
                        |ui| {
                            ui.set_min_width(150.0);
                            for c in all_channels {
                                let col = Color32::from_rgb(c.color[0], c.color[1], c.color[2]);
                                if ui
                                    .selectable_label(
                                        c.id == selected_channel.id,
                                        egui::RichText::new(&c.name).color(col),
                                    )
                                    .clicked()
                                {
                                    actions.push(PianoRollAction::SelectChannel(c.id));
                                    ui.close_menu();
                                }
                            }
                        },
                    );

                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("GRID")
                            .monospace()
                            .size(9.5)
                            .color(theme::TEXT_DIM),
                    );
                    for snap in [
                        SnapGrid::Quarter,
                        SnapGrid::Eighth,
                        SnapGrid::Sixteenth,
                        SnapGrid::ThirtySecond,
                    ] {
                        if widgets::flat_button(
                            ui,
                            snap.label(),
                            self.snap == snap,
                            theme::AMBER,
                            theme::GROUT,
                            vec2(32.0, 18.0),
                        )
                        .clicked()
                        {
                            self.snap = snap;
                        }
                    }

                    ui.add_space(6.0);
                    // Ghost notes toggle
                    if widgets::flat_button(
                        ui,
                        "GHOST",
                        self.ghost_notes,
                        theme::BG_HOVER,
                        theme::AMBER,
                        vec2(44.0, 18.0),
                    )
                    .on_hover_text("Show ghost notes from other channels in this pattern")
                    .clicked()
                    {
                        self.ghost_notes = !self.ghost_notes;
                    }

                    // Scale guide selector
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("SCALE")
                            .monospace()
                            .size(9.5)
                            .color(theme::TEXT_DIM),
                    );
                    const ROOTS: [(u8, &str); 12] = [
                        (0, "C"),
                        (1, "C#"),
                        (2, "D"),
                        (3, "D#"),
                        (4, "E"),
                        (5, "F"),
                        (6, "F#"),
                        (7, "G"),
                        (8, "G#"),
                        (9, "A"),
                        (10, "A#"),
                        (11, "B"),
                    ];
                    let root_name = ROOTS
                        .iter()
                        .find(|(r, _)| *r == self.scale_root)
                        .map(|(_, n)| *n)
                        .unwrap_or("A");
                    ui.menu_button(
                        egui::RichText::new(root_name).monospace().size(10.0),
                        |ui| {
                            for (pc, label) in ROOTS {
                                if ui
                                    .selectable_label(self.scale_root == pc, label)
                                    .clicked()
                                {
                                    self.scale_root = pc;
                                    ui.close_menu();
                                }
                            }
                        },
                    );
                    for sk in [
                        ScaleKind::Off,
                        ScaleKind::Minor,
                        ScaleKind::Major,
                        ScaleKind::PentatonicMinor,
                    ] {
                        if widgets::flat_button(
                            ui,
                            sk.label(),
                            self.scale_kind == sk,
                            theme::AMBER,
                            theme::GROUT,
                            vec2(34.0, 18.0),
                        )
                        .clicked()
                        {
                            self.scale_kind = sk;
                        }
                    }

                    // Right-side tools: Quantize, Clear, Zoom
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::flat_button(
                            ui,
                            "CLEAR",
                            false,
                            theme::MUTE_RED,
                            theme::CREAM,
                            vec2(44.0, 18.0),
                        )
                        .on_hover_text("Clear all notes in this channel's pattern")
                        .clicked()
                        {
                            let track = pattern.ensure_track(selected_channel.id);
                            if !track.notes.is_empty() {
                                track.notes.clear();
                                actions.push(PianoRollAction::PatternChanged);
                            }
                        }

                        if widgets::flat_button(
                            ui,
                            "QUANT",
                            false,
                            theme::AMBER,
                            theme::GROUT,
                            vec2(44.0, 18.0),
                        )
                        .on_hover_text("Quantize notes to active snap grid")
                        .clicked()
                        {
                            let snap = self.snap.step_size();
                            let track = pattern.ensure_track(selected_channel.id);
                            for n in &mut track.notes {
                                n.start_step = ((n.start_step / snap).round() * snap)
                                    .clamp(0.0, (num_steps as f32 - snap).max(0.0));
                                n.duration_steps =
                                    ((n.duration_steps / snap).round() * snap).max(snap);
                            }
                            actions.push(PianoRollAction::PatternChanged);
                        }

                        let zoom_fmt = format!("{:.1}x", self.zoom_x);
                        widgets::value_box(
                            ui,
                            &mut self.zoom_x,
                            1.0,
                            3.0,
                            1.0,
                            0.02,
                            &zoom_fmt,
                            vec2(40.0, 18.0),
                            "Horizontal Zoom (or Ctrl + Mouse Wheel, double-click for 1.0x fit)",
                        );
                        ui.label(
                            egui::RichText::new("ZOOM")
                                .monospace()
                                .size(9.5)
                                .color(theme::TEXT_DIM),
                        );
                    });
                });
            });

        // Ctrl + Mouse Wheel horizontal zoom
        if ui.rect_contains_pointer(ui.max_rect()) {
            let ctrl_scroll = ui.input(|i| {
                if i.modifiers.ctrl {
                    i.smooth_scroll_delta.y
                } else {
                    0.0
                }
            });
            if ctrl_scroll.abs() > 0.1 {
                self.zoom_x = (self.zoom_x + ctrl_scroll * 0.004).clamp(1.0, 3.0);
            }
        }

        // Collect ghost notes from sibling channels BEFORE mutably borrowing target track
        let mut ghost_list: Vec<(PianoNote, Color32)> = Vec::new();
        if self.ghost_notes {
            for tr in &pattern.tracks {
                if tr.channel_id == selected_channel.id {
                    continue;
                }
                let col = all_channels
                    .iter()
                    .find(|c| c.id == tr.channel_id)
                    .map(|c| {
                        Color32::from_rgba_unmultiplied(c.color[0], c.color[1], c.color[2], 38)
                    })
                    .unwrap_or(Color32::from_rgba_unmultiplied(150, 150, 150, 34));
                for n in &tr.notes {
                    ghost_list.push((n.clone(), col));
                }
            }
        }

        let track = pattern.ensure_track(selected_channel.id);

        // Compute target scroll offset whenever focused channel changes
        let mut target_scroll_y: Option<f32> = None;
        if self.last_focused_channel != Some(selected_channel.id) {
            self.last_focused_channel = Some(selected_channel.id);
            let center_pitch = if !track.notes.is_empty() {
                let sum: u32 = track.notes.iter().map(|n| n.pitch as u32).sum();
                (sum / track.notes.len() as u32) as u8
            } else {
                60 // C4
            };
            let center_row = (MAX_PITCH.saturating_sub(center_pitch)) as f32;
            target_scroll_y = Some((center_row * ROW_HEIGHT - 110.0).max(0.0));
        }

        let base_avail_w = (ui.available_width() - KEYBOARD_WIDTH - 10.0).max(260.0);
        let step_width = ((base_avail_w / num_steps as f32) * self.zoom_x).max(16.0);
        let grid_w = step_width * num_steps as f32;
        let num_rows = (MAX_PITCH - MIN_PITCH + 1) as usize;
        let grid_h = num_rows as f32 * ROW_HEIGHT;

        let avail_h = ui.available_height();

        egui::ScrollArea::horizontal()
            .id_salt("pr_hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // 1. Sticky Top Timeline Bar/Beat Ruler
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let (corner_rect, _) = ui.allocate_exact_size(
                            vec2(KEYBOARD_WIDTH, RULER_HEIGHT),
                            Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(corner_rect, CornerRadius::ZERO, theme::BG_WELL);
                        ui.painter().text(
                            corner_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "PITCH",
                            egui::FontId::monospace(9.0),
                            theme::TEXT_DIM,
                        );

                        let (ruler_rect, _) =
                            ui.allocate_exact_size(vec2(grid_w, RULER_HEIGHT), Sense::hover());
                        let rp = ui.painter();
                        rp.rect_filled(ruler_rect, CornerRadius::ZERO, theme::BG_WELL);
                        rp.line_segment(
                            [ruler_rect.left_bottom(), ruler_rect.right_bottom()],
                            Stroke::new(1.0_f32, theme::BORDER_DARK),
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
                                    [pos2(x, ruler_rect.top() + 2.0), pos2(x, ruler_rect.bottom())],
                                    Stroke::new(1.0_f32, theme::BORDER_MID),
                                );
                                rp.text(
                                    pos2(x + 4.0, ruler_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::monospace(9.5),
                                    if beat == 1 {
                                        theme::CREAM
                                    } else {
                                        theme::TEXT_DIM
                                    },
                                );
                            } else {
                                rp.line_segment(
                                    [
                                        pos2(x, ruler_rect.bottom() - 4.0),
                                        pos2(x, ruler_rect.bottom()),
                                    ],
                                    Stroke::new(0.8_f32, Color32::from_rgb(42, 42, 42)),
                                );
                            }
                        }

                        if is_playing || playhead_step > 0.0 {
                            let px =
                                ruler_rect.left() + (playhead_step % num_steps as f32) * step_width;
                            let tri = vec![
                                pos2(px - 4.5, ruler_rect.top() + 2.0),
                                pos2(px + 4.5, ruler_rect.top() + 2.0),
                                pos2(px, ruler_rect.bottom()),
                            ];
                            rp.add(egui::Shape::convex_polygon(tri, theme::AMBER, Stroke::NONE));
                        }
                    });

                    // 2. Vertical Scrollable Piano Roll Canvas
                    let roll_h =
                        (avail_h - RULER_HEIGHT - VELOCITY_LANE_HEIGHT - 6.0).max(120.0);
                    let mut vscroll = egui::ScrollArea::vertical()
                        .id_salt("pr_vscroll")
                        .max_height(roll_h)
                        .auto_shrink([false, false]);

                    if let Some(sy) = target_scroll_y {
                        vscroll = vscroll.vertical_scroll_offset(sy);
                    }

                    vscroll.show(ui, |ui| {
                        let (full_rect, _) = ui.allocate_exact_size(
                            vec2(KEYBOARD_WIDTH + grid_w, grid_h),
                            Sense::hover(),
                        );

                        let kb_rect =
                            Rect::from_min_size(full_rect.min, vec2(KEYBOARD_WIDTH, grid_h));
                        let grid_rect = Rect::from_min_size(
                            pos2(full_rect.left() + KEYBOARD_WIDTH, full_rect.top()),
                            vec2(grid_w, grid_h),
                        );

                        let kb_resp = ui.interact(
                            kb_rect,
                            ui.id().with("pr_kb"),
                            Sense::click_and_drag(),
                        );
                        let grid_resp = ui.interact(
                            grid_rect,
                            ui.id().with("pr_grid"),
                            Sense::click_and_drag(),
                        );

                        let painter = ui.painter();

                        // Keyboard + Horizontal Pitch Rows (with Scale Highlighting)
                        for row in 0..num_rows {
                            let pitch = MAX_PITCH - row as u8;
                            let y = full_rect.top() + row as f32 * ROW_HEIGHT;
                            let is_black = is_black_key(pitch);
                            let is_root = self.scale_kind != ScaleKind::Off
                                && (pitch % 12) == (self.scale_root % 12);
                            let in_scale = self.scale_kind.contains(pitch, self.scale_root);

                            let key_rect = Rect::from_min_size(
                                pos2(kb_rect.left(), y),
                                vec2(KEYBOARD_WIDTH, ROW_HEIGHT),
                            );
                            let is_active_key = self.previewing_key == Some(pitch)
                                || held_qwerty_notes.contains(&pitch);

                            // White piano key base
                            painter.rect_filled(
                                key_rect,
                                CornerRadius::ZERO,
                                if is_active_key && !is_black {
                                    theme::AMBER
                                } else {
                                    Color32::from_rgb(218, 215, 208)
                                },
                            );

                            // Black key overlay
                            if is_black {
                                let bk = Rect::from_min_size(
                                    pos2(key_rect.left(), y + 0.5),
                                    vec2(KEYBOARD_WIDTH * 0.60, ROW_HEIGHT - 1.0),
                                );
                                painter.rect_filled(
                                    bk,
                                    CornerRadius::ZERO,
                                    if is_active_key {
                                        theme::AMBER
                                    } else {
                                        Color32::from_rgb(24, 24, 24)
                                    },
                                );
                            }

                            painter.line_segment(
                                [key_rect.left_bottom(), key_rect.right_bottom()],
                                Stroke::new(0.6_f32, Color32::from_rgb(145, 143, 138)),
                            );

                            if pitch % 12 == 0 {
                                let octave = (pitch as i32 / 12) - 1;
                                painter.text(
                                    pos2(key_rect.right() - 4.0, key_rect.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    format!("C{octave}"),
                                    egui::FontId::monospace(9.0),
                                    Color32::from_rgb(38, 38, 38),
                                );
                            }

                            // Grid Row Fill (Ableton-style flat contrast + subtle root/scale tint)
                            let row_rect = Rect::from_min_size(
                                pos2(grid_rect.left(), y),
                                vec2(grid_w, ROW_HEIGHT),
                            );
                            let row_fill = if is_root {
                                Color32::from_rgb(40, 38, 34)
                            } else if in_scale {
                                Color32::from_rgb(33, 33, 33)
                            } else {
                                Color32::from_rgb(25, 25, 25)
                            };
                            painter.rect_filled(row_rect, CornerRadius::ZERO, row_fill);

                            let div_col = if pitch % 12 == 0 {
                                Color32::from_rgb(56, 56, 56)
                            } else {
                                Color32::from_rgb(20, 20, 20)
                            };
                            painter.line_segment(
                                [
                                    pos2(grid_rect.left(), y + ROW_HEIGHT),
                                    pos2(grid_rect.right(), y + ROW_HEIGHT),
                                ],
                                Stroke::new(1.0_f32, div_col),
                            );
                        }

                        // Keyboard right border
                        painter.line_segment(
                            [kb_rect.right_top(), kb_rect.right_bottom()],
                            Stroke::new(1.0_f32, theme::GROUT),
                        );

                        // Live Keyboard Audition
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

                        // Vertical Bar / Beat / Step Grid Lines
                        for s in 0..=num_steps {
                            let x = grid_rect.left() + s as f32 * step_width;
                            let stroke = if s % 16 == 0 {
                                Stroke::new(1.3_f32, Color32::from_rgb(76, 76, 76))
                            } else if s % 4 == 0 {
                                Stroke::new(1.0_f32, Color32::from_rgb(52, 52, 52))
                            } else {
                                Stroke::new(0.7_f32, Color32::from_rgb(29, 29, 29))
                            };
                            painter.line_segment(
                                [pos2(x, grid_rect.top()), pos2(x, grid_rect.bottom())],
                                stroke,
                            );
                        }

                        // Draw Ghost Notes behind active channel notes
                        for (gn, gcol) in &ghost_list {
                            if gn.pitch < MIN_PITCH || gn.pitch > MAX_PITCH {
                                continue;
                            }
                            let grect =
                                note_rect(gn, grid_rect, step_width).shrink2(vec2(0.5, 1.5));
                            painter.rect_filled(grect, CornerRadius::same(1), *gcol);
                        }

                        // Cursor icon hover feedback
                        if let Some(hpos) = grid_resp.hover_pos() {
                            if let Some(idx) =
                                find_note_at(&track.notes, hpos, grid_rect, step_width)
                            {
                                let nrect = note_rect(&track.notes[idx], grid_rect, step_width);
                                if hpos.x >= nrect.right() - 8.0 && nrect.width() >= 14.0 {
                                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                                } else {
                                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                                }
                            }
                        }

                        // Note Editing Interaction (Draw, Move, Resize, Right-Drag Sweep Erase)
                        let snap = self.snap.step_size();
                        if let Some(pos) = grid_resp.interact_pointer_pos() {
                            let step_f = ((pos.x - grid_rect.left()) / step_width)
                                .clamp(0.0, num_steps as f32);
                            let pitch = y_to_pitch(pos.y, grid_rect.top());

                            // FL-style Right-click OR Right-drag sweep eraser
                            if grid_resp.secondary_clicked()
                                || grid_resp.dragged_by(egui::PointerButton::Secondary)
                            {
                                if let Some(idx) =
                                    find_note_at(&track.notes, pos, grid_rect, step_width)
                                {
                                    track.notes.remove(idx);
                                    actions.push(PianoRollAction::PatternChanged);
                                }
                            }

                            if grid_resp.drag_started_by(egui::PointerButton::Primary)
                                || grid_resp.clicked_by(egui::PointerButton::Primary)
                            {
                                if let Some(idx) =
                                    find_note_at(&track.notes, pos, grid_rect, step_width)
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
                                    let start = snapped_start
                                        .clamp(0.0, (num_steps as f32 - snap).max(0.0));
                                    let id = *next_note_id;
                                    *next_note_id += 1;
                                    let dur = self
                                        .last_note_len
                                        .max(snap)
                                        .min(num_steps as f32 - start);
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
                                            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                                            if let Some(note) =
                                                track.notes.iter_mut().find(|n| n.id == *note_id)
                                            {
                                                let raw_start =
                                                    (step_f - *grab_step_offset).max(0.0);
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
                                                                PianoRollAction::PreviewNoteOn(
                                                                    pitch,
                                                                ),
                                                            );
                                                        }
                                                    }
                                                    changed = true;
                                                }
                                            }
                                        }
                                        DragMode::Resize { note_id } => {
                                            ui.ctx()
                                                .set_cursor_icon(CursorIcon::ResizeHorizontal);
                                            if let Some(note) =
                                                track.notes.iter_mut().find(|n| n.id == *note_id)
                                            {
                                                let raw_end = ((step_f / snap).round() * snap)
                                                    .clamp(
                                                        note.start_step + snap,
                                                        num_steps as f32,
                                                    );
                                                let new_dur =
                                                    (raw_end - note.start_step).max(snap);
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

                        // Active Notes (crisp flat Ableton/FL blocks with dark 1px border & label)
                        for note in &track.notes {
                            if note.pitch < MIN_PITCH || note.pitch > MAX_PITCH {
                                continue;
                            }
                            let rect =
                                note_rect(note, grid_rect, step_width).shrink2(vec2(0.5, 0.8));
                            let gain = 0.55 + 0.45 * note.velocity;
                            let fill = Color32::from_rgb(
                                (ch_color.r() as f32 * gain).min(255.0) as u8,
                                (ch_color.g() as f32 * gain).min(255.0) as u8,
                                (ch_color.b() as f32 * gain).min(255.0) as u8,
                            );
                            painter.rect(
                                rect,
                                CornerRadius::same(2),
                                fill,
                                Stroke::new(1.0_f32, theme::GROUT),
                                StrokeKind::Inside,
                            );

                            if rect.width() > 14.0 {
                                painter.line_segment(
                                    [
                                        pos2(rect.right() - 3.5, rect.top() + 3.0),
                                        pos2(rect.right() - 3.5, rect.bottom() - 3.0),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(0, 0, 0, 110),
                                    ),
                                );
                            }
                            if rect.width() > 24.0 {
                                painter.text(
                                    pos2(rect.left() + 4.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    midi_note_name(note.pitch),
                                    egui::FontId::monospace(9.0),
                                    theme::GROUT,
                                );
                            }
                        }

                        // Live Playhead Line
                        if is_playing || playhead_step > 0.0 {
                            let px =
                                grid_rect.left() + (playhead_step % num_steps as f32) * step_width;
                            painter.line_segment(
                                [pos2(px, grid_rect.top()), pos2(px, grid_rect.bottom())],
                                Stroke::new(1.4_f32, theme::AMBER),
                            );
                        }
                    });

                    // 3. Docked Velocity Lane
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let (label_rect, _) = ui.allocate_exact_size(
                            vec2(KEYBOARD_WIDTH, VELOCITY_LANE_HEIGHT),
                            Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(label_rect, CornerRadius::ZERO, theme::BG_HEADER);
                        ui.painter().line_segment(
                            [label_rect.left_top(), label_rect.right_top()],
                            Stroke::new(1.0_f32, theme::GROUT),
                        );
                        ui.painter().text(
                            label_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "VEL",
                            egui::FontId::monospace(9.5),
                            theme::TEXT_SUB,
                        );

                        let (vel_rect, vel_resp) = ui.allocate_exact_size(
                            vec2(grid_w, VELOCITY_LANE_HEIGHT),
                            Sense::click_and_drag(),
                        );
                        let vp = ui.painter();
                        vp.rect_filled(vel_rect, CornerRadius::ZERO, theme::BG_WELL);
                        vp.line_segment(
                            [vel_rect.left_top(), vel_rect.right_top()],
                            Stroke::new(1.0_f32, theme::GROUT),
                        );

                        for s in (0..=num_steps).step_by(4) {
                            let x = vel_rect.left() + s as f32 * step_width;
                            vp.line_segment(
                                [pos2(x, vel_rect.top()), pos2(x, vel_rect.bottom())],
                                Stroke::new(0.8_f32, Color32::from_rgb(38, 38, 38)),
                            );
                        }

                        if vel_resp.clicked() || vel_resp.dragged() {
                            if let Some(pos) = vel_resp.interact_pointer_pos() {
                                let step_pos = (pos.x - vel_rect.left()) / step_width;
                                let new_vel = (1.0
                                    - (pos.y - vel_rect.top()) / vel_rect.height())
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
                            let x = vel_rect.left() + note.start_step * step_width + 4.0;
                            let h = note.velocity * (vel_rect.height() - 8.0);
                            let top_y = vel_rect.bottom() - 3.0 - h;
                            vp.line_segment(
                                [pos2(x, vel_rect.bottom() - 3.0), pos2(x, top_y)],
                                Stroke::new(2.5_f32, ch_color),
                            );
                            vp.rect_filled(
                                Rect::from_center_size(pos2(x, top_y), vec2(5.0, 3.0)),
                                CornerRadius::ZERO,
                                theme::CREAM,
                            );
                        }
                    });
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
    let w = (note.duration_steps * step_width).max(5.0);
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

//! Ableton + FL inspired flat studio widgets: precision macro dials, rectangular
//! value boxes, sharp hardware toggles, channel signal meters, and live oscilloscope.

use std::f32::consts::PI;

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme;

/// Ableton-style precision vector macro dial (clean arc + minimal radial needle,
/// Shift for fine adjustment, double-click to reset).
pub fn macro_knob(
    ui: &mut Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    default_val: f32,
    diameter: f32,
    accent: Color32,
    bipolar: bool,
    tooltip: &str,
) -> Response {
    let (rect, mut resp) =
        ui.allocate_exact_size(vec2(diameter, diameter), Sense::click_and_drag());

    if resp.double_clicked() {
        *value = default_val.clamp(min, max);
        resp.mark_changed();
    } else if resp.dragged() {
        let delta = -resp.drag_delta().y + resp.drag_delta().x * 0.35;
        let speed = if ui.input(|i| i.modifiers.shift) {
            0.0012
        } else {
            0.0055
        };
        let norm = ((*value - min) / (max - min).max(1e-6) + delta * speed).clamp(0.0, 1.0);
        let new_val = min + norm * (max - min);
        if (new_val - *value).abs() > 1e-5 {
            *value = new_val;
            resp.mark_changed();
        }
    }

    let p = ui.painter();
    let center = rect.center();
    let r = (diameter * 0.5) - 2.0;

    let start_angle = 0.75 * PI;
    let sweep = 1.5 * PI;
    let norm = ((*value - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
    let val_angle = start_angle + norm * sweep;

    // Subtle dark circular well inside the arc
    p.circle_filled(
        center,
        (r - 2.0).max(2.0),
        if resp.dragged() || resp.hovered() {
            Color32::from_rgb(31, 31, 31)
        } else {
            theme::BG_WELL
        },
    );

    // Full 270° background ring
    draw_arc(
        p,
        center,
        r,
        start_angle,
        start_angle + sweep,
        Stroke::new(2.2_f32, Color32::from_rgb(18, 18, 18)),
    );

    // Active value arc
    let (arc_a, arc_b) = if bipolar {
        let mid = start_angle + sweep * 0.5;
        if val_angle >= mid {
            (mid, val_angle)
        } else {
            (val_angle, mid)
        }
    } else {
        (start_angle, val_angle)
    };
    if (arc_b - arc_a).abs() > 0.015 {
        draw_arc(p, center, r, arc_a, arc_b, Stroke::new(2.4_f32, accent));
    }

    // Crisp radial indicator needle from center to arc
    let tip = pos2(
        center.x + val_angle.cos() * (r - 1.0),
        center.y + val_angle.sin() * (r - 1.0),
    );
    p.line_segment(
        [center, tip],
        Stroke::new(
            1.5_f32,
            if resp.dragged() {
                theme::CREAM
            } else {
                theme::TEXT_MAIN
            },
        ),
    );
    p.circle_filled(center, 1.6, theme::TEXT_SUB);

    resp.on_hover_text(tooltip)
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
) {
    let steps = 22;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_angle + t * (end_angle - start_angle);
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(egui::Shape::line(pts, stroke));
}

/// Ableton-style sharp rectangular draggable numeric box (e.g. `122.0 BPM`, `0%`).
pub fn value_box(
    ui: &mut Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    default_val: f32,
    speed: f32,
    formatted: &str,
    size: egui::Vec2,
    tooltip: &str,
) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if resp.double_clicked() {
        *value = default_val.clamp(min, max);
        resp.mark_changed();
    } else if resp.dragged() {
        let mult = if ui.input(|i| i.modifiers.shift) {
            0.15
        } else {
            1.0
        };
        let delta = (-resp.drag_delta().y + resp.drag_delta().x * 0.5) * speed * mult;
        let new_val = (*value + delta).clamp(min, max);
        if (new_val - *value).abs() > 1e-5 {
            *value = new_val;
            resp.mark_changed();
        }
    }

    let p = ui.painter();
    let fill = if resp.dragged() {
        Color32::from_rgb(32, 32, 32)
    } else if resp.hovered() {
        Color32::from_rgb(28, 28, 28)
    } else {
        theme::BG_WELL
    };
    let border = if resp.dragged() {
        theme::AMBER
    } else if resp.hovered() {
        theme::BORDER_LIGHT
    } else {
        theme::BORDER_DARK
    };

    p.rect(
        rect,
        CornerRadius::same(2),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        formatted,
        egui::FontId::monospace(11.5),
        if resp.dragged() {
            theme::AMBER
        } else {
            theme::CREAM
        },
    );

    resp.on_hover_text(tooltip)
}

/// Sharp flat rectangular toggle/action button matching Ableton Live's toolbar & track buttons.
pub fn flat_button(
    ui: &mut Ui,
    label: &str,
    active: bool,
    active_bg: Color32,
    active_fg: Color32,
    size: egui::Vec2,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();

    let fill = if active {
        active_bg
    } else if resp.hovered() {
        theme::BG_HOVER
    } else {
        theme::BG_CONTROL
    };
    let border = if active {
        theme::BORDER_DARK
    } else if resp.hovered() {
        theme::BORDER_LIGHT
    } else {
        theme::BORDER_DARK
    };

    p.rect(
        rect,
        CornerRadius::same(2),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(10.5),
        if active {
            active_fg
        } else if resp.hovered() {
            theme::CREAM
        } else {
            theme::TEXT_MAIN
        },
    );
    resp
}

#[derive(Clone, Copy)]
pub enum TransportGlyph {
    Play,
    Stop,
    Metronome,
}

/// Crisp geometric transport button (Play triangle, Stop square, Loop arrows, Metronome dots).
pub fn transport_button(
    ui: &mut Ui,
    glyph: TransportGlyph,
    active: bool,
    active_bg: Color32,
    size: egui::Vec2,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();

    let fill = if active {
        active_bg
    } else if resp.hovered() {
        theme::BG_HOVER
    } else {
        theme::BG_CONTROL
    };

    p.rect(
        rect,
        CornerRadius::same(2),
        fill,
        Stroke::new(1.0_f32, theme::BORDER_DARK),
        StrokeKind::Inside,
    );

    let fg = if active {
        theme::GROUT
    } else if resp.hovered() {
        theme::CREAM
    } else {
        theme::TEXT_MAIN
    };

    let c = rect.center();
    match glyph {
        TransportGlyph::Play => {
            let pts = vec![
                pos2(c.x - 3.8, c.y - 5.0),
                pos2(c.x + 5.5, c.y),
                pos2(c.x - 3.8, c.y + 5.0),
            ];
            p.add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
        }
        TransportGlyph::Stop => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(8.5, 8.5)),
                CornerRadius::ZERO,
                fg,
            );
        }
        TransportGlyph::Metronome => {
            // Ableton-style two-dot metronome indicator: [ ● ○ ]
            p.circle_filled(pos2(c.x - 3.8, c.y), 2.5, fg);
            p.circle_stroke(pos2(c.x + 3.8, c.y), 2.3, Stroke::new(1.3_f32, fg));
        }
    }

    resp.on_hover_text(tooltip)
}

/// Vertical mini signal meter placed on each Channel Rack row.
pub fn channel_signal_meter(ui: &mut Ui, level: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(5.0, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(1), theme::BG_WELL);

    let clamped = level.clamp(0.0, 1.0);
    if clamped > 0.01 {
        let fill_h = (rect.height() - 2.0) * clamped;
        let fill_rect = Rect::from_min_size(
            pos2(rect.left() + 1.0, rect.bottom() - 1.0 - fill_h),
            vec2(rect.width() - 2.0, fill_h),
        );
        let col = if clamped > 0.9 {
            theme::MUTE_RED
        } else if clamped > 0.7 {
            theme::AMBER
        } else {
            theme::PLAY_GREEN
        };
        p.rect_filled(fill_rect, CornerRadius::ZERO, col);
    }
}

/// Clean dual-bar stereo master meter.
pub fn master_meter(ui: &mut Ui, peak_l: f32, peak_r: f32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter();

    p.rect(
        rect,
        CornerRadius::same(2),
        theme::BG_WELL,
        Stroke::new(1.0_f32, theme::BORDER_DARK),
        StrokeKind::Inside,
    );

    let bar_h = ((rect.height() - 5.0) * 0.5).max(3.0);
    let inner_w = rect.width() - 4.0;

    for (idx, &lvl) in [peak_l, peak_r].iter().enumerate() {
        let y = rect.top() + 2.0 + idx as f32 * (bar_h + 1.0);
        let clamped = lvl.clamp(0.0, 1.0);

        // Green nominal zone (0..72%)
        let green_w = inner_w * clamped.min(0.72);
        if green_w > 0.5 {
            p.rect_filled(
                Rect::from_min_size(pos2(rect.left() + 2.0, y), vec2(green_w, bar_h)),
                CornerRadius::ZERO,
                theme::PLAY_GREEN,
            );
        }
        // Amber hot zone (72..92%)
        if clamped > 0.72 {
            let amb_w = inner_w * (clamped.min(0.92) - 0.72);
            p.rect_filled(
                Rect::from_min_size(
                    pos2(rect.left() + 2.0 + inner_w * 0.72, y),
                    vec2(amb_w, bar_h),
                ),
                CornerRadius::ZERO,
                theme::AMBER,
            );
        }
        // Red clip zone (92..100%)
        if clamped > 0.92 {
            let red_w = inner_w * (clamped - 0.92);
            p.rect_filled(
                Rect::from_min_size(
                    pos2(rect.left() + 2.0 + inner_w * 0.92, y),
                    vec2(red_w, bar_h),
                ),
                CornerRadius::ZERO,
                theme::MUTE_RED,
            );
        }
    }
}

/// Live monochrome cream audio waveform oscilloscope for the bottom Device Chain bar.
pub fn waveform_scope(ui: &mut Ui, samples: &[f32], size: egui::Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();

    p.rect(
        rect,
        CornerRadius::same(2),
        theme::BG_WELL,
        Stroke::new(1.0_f32, theme::BORDER_DARK),
        StrokeKind::Inside,
    );

    let mid_y = rect.center().y;
    p.line_segment(
        [pos2(rect.left() + 2.0, mid_y), pos2(rect.right() - 2.0, mid_y)],
        Stroke::new(1.0_f32, Color32::from_rgb(35, 35, 35)),
    );

    if samples.len() < 2 {
        return;
    }

    let usable_w = rect.width() - 6.0;
    let amp_h = (rect.height() * 0.44).max(4.0);
    let mut pts = Vec::with_capacity(samples.len());
    for (i, &s) in samples.iter().enumerate() {
        let x = rect.left() + 3.0 + (i as f32 / (samples.len() - 1) as f32) * usable_w;
        let y = mid_y - s.clamp(-1.0, 1.0) * amp_h;
        pts.push(pos2(x, y));
    }
    p.add(egui::Shape::line(pts, Stroke::new(1.3_f32, theme::CREAM)));
}

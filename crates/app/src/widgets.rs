//! Custom-painted modern DAW widgets: rotary knobs, vector transport buttons,
//! segmented stereo VU meter, and tactile pills.

use std::f32::consts::PI;

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme;

/// Tactile circular rotary knob with value arc, pointer tick, vertical drag,
/// and double-click reset to `default_val`.
pub fn rotary_knob(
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
    let (rect, mut resp) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::click_and_drag());

    if resp.double_clicked() {
        *value = default_val.clamp(min, max);
        resp.mark_changed();
    } else if resp.dragged() {
        let delta_y = -resp.drag_delta().y;
        let speed = if ui.input(|i| i.modifiers.shift) {
            0.0015
        } else {
            0.006
        };
        let norm = ((*value - min) / (max - min).max(1e-6) + delta_y * speed).clamp(0.0, 1.0);
        let new_val = min + norm * (max - min);
        if (new_val - *value).abs() > 1e-5 {
            *value = new_val;
            resp.mark_changed();
        }
    }

    let painter = ui.painter();
    let center = rect.center();
    let r = diameter * 0.5;
    let track_r = r - 2.0;
    let body_r = (r - 5.0).max(4.0);

    // Angle sweep: 135 deg (bottom-left) clockwise to 405 deg (bottom-right) = 270 deg
    let start_angle = 0.75 * PI;
    let sweep = 1.5 * PI;
    let norm = ((*value - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
    let val_angle = start_angle + norm * sweep;

    // Background arc track
    draw_arc(
        painter,
        center,
        track_r,
        start_angle,
        start_angle + sweep,
        Stroke::new(2.2_f32, theme::BG_WELL),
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
    if (arc_b - arc_a).abs() > 0.02 {
        draw_arc(painter, center, track_r, arc_a, arc_b, Stroke::new(2.4_f32, accent));
    }

    // Knob cap body
    let body_fill = if resp.dragged() {
        Color32::from_rgb(54, 60, 72)
    } else if resp.hovered() {
        Color32::from_rgb(46, 52, 63)
    } else {
        Color32::from_rgb(38, 43, 52)
    };
    painter.circle_filled(center, body_r, body_fill);
    painter.circle_stroke(
        center,
        body_r,
        Stroke::new(
            1.0_f32,
            if resp.hovered() || resp.dragged() {
                theme::BORDER_STRONG
            } else {
                theme::BORDER_SUBTLE
            },
        ),
    );

    // Pointer indicator line
    let p_inner = pos2(
        center.x + val_angle.cos() * (body_r * 0.25),
        center.y + val_angle.sin() * (body_r * 0.25),
    );
    let p_outer = pos2(
        center.x + val_angle.cos() * (body_r * 0.85),
        center.y + val_angle.sin() * (body_r * 0.85),
    );
    painter.line_segment([p_inner, p_outer], Stroke::new(1.8_f32, Color32::WHITE));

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
    let steps = 20;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_angle + t * (end_angle - start_angle);
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(egui::Shape::line(pts, stroke));
}

#[derive(Clone, Copy)]
pub enum TransportIcon {
    Play,
    Pause,
    Stop,
    Metronome,
}

/// Crisp custom-drawn vector icon button for the Transport Bar.
pub fn transport_icon_button(
    ui: &mut Ui,
    icon: TransportIcon,
    active: bool,
    active_color: Color32,
    size: egui::Vec2,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();

    let fill = if active {
        active_color
    } else if resp.hovered() {
        theme::BG_HOVER
    } else {
        theme::BG_ELEVATED
    };
    let border = if active {
        active_color
    } else if resp.hovered() {
        theme::BORDER_STRONG
    } else {
        theme::BORDER_HAIRLINE
    };
    painter.rect(
        rect,
        CornerRadius::same(5),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let fg = if active {
        Color32::from_rgb(16, 18, 22)
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        theme::TEXT_PRIMARY
    };

    let c = rect.center();
    match icon {
        TransportIcon::Play => {
            let pts = vec![
                pos2(c.x - 4.0, c.y - 5.5),
                pos2(c.x + 6.0, c.y),
                pos2(c.x - 4.0, c.y + 5.5),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
        }
        TransportIcon::Pause => {
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x - 3.2, c.y), vec2(3.2, 10.5)),
                CornerRadius::same(1),
                fg,
            );
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x + 3.2, c.y), vec2(3.2, 10.5)),
                CornerRadius::same(1),
                fg,
            );
        }
        TransportIcon::Stop => {
            painter.rect_filled(
                Rect::from_center_size(c, vec2(9.5, 9.5)),
                CornerRadius::same(1),
                fg,
            );
        }
        TransportIcon::Metronome => {
            // Minimal geometric metronome trapezoid + pendulum
            let pts = vec![
                pos2(c.x - 2.5, c.y - 5.5),
                pos2(c.x + 2.5, c.y - 5.5),
                pos2(c.x + 5.5, c.y + 5.5),
                pos2(c.x - 5.5, c.y + 5.5),
            ];
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.4_f32, fg)));
            painter.line_segment(
                [pos2(c.x, c.y + 3.5), pos2(c.x + 4.5, c.y - 4.5)],
                Stroke::new(1.5_f32, fg),
            );
        }
    }

    resp.on_hover_text(tooltip)
}

/// Recessed segmented stereo LED VU meter.
pub fn segmented_vu_meter(ui: &mut Ui, peak_l: f32, peak_r: f32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter();

    p.rect(
        rect,
        CornerRadius::same(4),
        theme::BG_WELL,
        Stroke::new(1.0_f32, theme::BORDER_HAIRLINE),
        StrokeKind::Inside,
    );

    let segments = 18usize;
    let pad = 3.0;
    let inner_w = rect.width() - pad * 2.0;
    let seg_gap = 1.5;
    let seg_w = (inner_w - seg_gap * (segments - 1) as f32) / segments as f32;
    let row_h = ((rect.height() - pad * 2.0 - 2.0) * 0.5).max(3.0);

    for (row, &level) in [peak_l, peak_r].iter().enumerate() {
        let y = rect.top() + pad + row as f32 * (row_h + 2.0);
        let lit_count = (level.clamp(0.0, 1.0) * segments as f32).ceil() as usize;

        for s in 0..segments {
            let x = rect.left() + pad + s as f32 * (seg_w + seg_gap);
            let seg_rect = Rect::from_min_size(pos2(x, y), vec2(seg_w, row_h));
            let frac = s as f32 / segments as f32;
            let base_col = if frac > 0.85 {
                theme::ACCENT_MUTE
            } else if frac > 0.65 {
                theme::ACCENT_AMBER
            } else {
                theme::ACCENT_MINT
            };
            let col = if s < lit_count {
                base_col
            } else {
                Color32::from_rgb(28, 31, 38)
            };
            p.rect_filled(seg_rect, CornerRadius::same(1), col);
        }
    }
}

/// Sleek small pill toggle button (for Mute, Solo, Snap, Pattern selector).
pub fn pill_button(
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
        theme::BG_ELEVATED
    };
    let border = if active {
        active_bg
    } else if resp.hovered() {
        theme::BORDER_STRONG
    } else {
        theme::BORDER_HAIRLINE
    };
    p.rect(
        rect,
        CornerRadius::same(4),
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
            Color32::WHITE
        } else {
            theme::TEXT_SECONDARY
        },
    );
    resp
}

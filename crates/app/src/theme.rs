//! Grounded, hardware-inspired studio dark theme (matte charcoal, crisp 1px lines,
//! warm functional accents).

use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

pub const BG_MAIN: Color32 = Color32::from_rgb(24, 25, 28);
pub const BG_PANEL: Color32 = Color32::from_rgb(31, 33, 37);
pub const BG_RAISED: Color32 = Color32::from_rgb(40, 43, 48);
pub const BG_WELL: Color32 = Color32::from_rgb(19, 20, 23);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(49, 53, 60);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(72, 77, 86);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(224, 227, 231);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(138, 144, 154);

pub const ACCENT_AMBER: Color32 = Color32::from_rgb(217, 155, 56);
pub const ACCENT_PLAY: Color32 = Color32::from_rgb(104, 171, 112);
pub const ACCENT_MUTE: Color32 = Color32::from_rgb(194, 84, 74);
pub const ACCENT_SOLO: Color32 = Color32::from_rgb(206, 165, 68);

pub const STEP_GROUP_A: Color32 = Color32::from_rgb(42, 45, 51);
pub const STEP_GROUP_B: Color32 = Color32::from_rgb(53, 49, 46);

pub const CHANNEL_PALETTE: [[u8; 3]; 8] = [
    [198, 93, 71],  // terracotta
    [204, 152, 68], // ochre
    [122, 162, 142], // sage
    [176, 126, 152], // mauve
    [98, 144, 186], // steel blue
    [145, 168, 92], // olive
    [186, 118, 84], // rust
    [134, 142, 178], // slate indigo
];

pub fn apply_studio_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut v = Visuals::dark();

    v.panel_fill = BG_MAIN;
    v.window_fill = BG_PANEL;
    v.extreme_bg_color = BG_WELL;
    v.faint_bg_color = BG_RAISED;
    v.code_bg_color = BG_WELL;

    v.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.window_corner_radius = CornerRadius::same(3);

    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(2);

    v.widgets.inactive.bg_fill = BG_RAISED;
    v.widgets.inactive.weak_bg_fill = BG_RAISED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(2);

    v.widgets.hovered.bg_fill = Color32::from_rgb(52, 56, 63);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 56, 63);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(2);

    v.widgets.active.bg_fill = Color32::from_rgb(62, 67, 76);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(62, 67, 76);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_AMBER);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(2);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(217, 155, 56, 70);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_AMBER);

    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(7.0, 3.0);
    style.spacing.slider_width = 110.0;

    ctx.set_style(style);
}

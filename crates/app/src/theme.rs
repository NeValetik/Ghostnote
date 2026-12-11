//! Modern studio-grade dark theme for Depeche Studio.
//! Deep graphite surfaces, crisp hairline borders, restrained high-contrast accents.

use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

pub const BG_CANVAS: Color32 = Color32::from_rgb(18, 20, 24);
pub const BG_SURFACE: Color32 = Color32::from_rgb(25, 28, 34);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(33, 37, 45);
pub const BG_HOVER: Color32 = Color32::from_rgb(42, 47, 57);
pub const BG_WELL: Color32 = Color32::from_rgb(14, 16, 19);

pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(41, 46, 56);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(52, 58, 70);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(74, 82, 98);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(232, 236, 242);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(154, 162, 176);
pub const TEXT_DIM: Color32 = Color32::from_rgb(102, 110, 124);

pub const ACCENT_CORAL: Color32 = Color32::from_rgb(232, 106, 74);
pub const ACCENT_MINT: Color32 = Color32::from_rgb(76, 195, 138);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(228, 168, 68);
pub const ACCENT_SKY: Color32 = Color32::from_rgb(92, 164, 224);
pub const ACCENT_MUTE: Color32 = Color32::from_rgb(214, 78, 78);

pub const STEP_GROUP_A: Color32 = Color32::from_rgb(34, 38, 46);
pub const STEP_GROUP_B: Color32 = Color32::from_rgb(44, 42, 46);

pub const CHANNEL_PALETTE: [[u8; 3]; 8] = [
    [224, 98, 76],  // coral red
    [228, 164, 68], // warm amber
    [76, 184, 152], // studio teal
    [186, 118, 172], // muted plum
    [92, 160, 222], // sky steel
    [138, 186, 86], // fresh moss
    [214, 128, 78], // burnt sienna
    [126, 140, 212], // periwinkle slate
];

pub fn apply_studio_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut v = Visuals::dark();

    v.panel_fill = BG_CANVAS;
    v.window_fill = BG_SURFACE;
    v.extreme_bg_color = BG_WELL;
    v.faint_bg_color = BG_ELEVATED;
    v.code_bg_color = BG_WELL;

    v.window_stroke = Stroke::new(1.0_f32, BORDER_HAIRLINE);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(6);

    v.widgets.noninteractive.bg_fill = BG_SURFACE;
    v.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_HAIRLINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    v.widgets.inactive.bg_fill = BG_ELEVATED;
    v.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_HAIRLINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);

    v.widgets.active.bg_fill = Color32::from_rgb(50, 56, 68);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(50, 56, 68);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_CORAL);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(4);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(232, 106, 74, 55);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_CORAL);

    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.0);
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.floating = true;

    ctx.set_style(style);
}

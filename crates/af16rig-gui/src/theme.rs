//! Studio dark visual theme inspired by Arturia AudioFuse Control Center.

use egui::{Color32, CornerRadius, Margin, Stroke, Style, Visuals};

pub const BG_ROOT: Color32 = Color32::from_rgb(0x18, 0x18, 0x1B);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x21, 0x21, 0x25);
pub const BG_STRIP: Color32 = Color32::from_rgb(0x27, 0x27, 0x2C);
pub const BG_STRIP_ALT: Color32 = Color32::from_rgb(0x2B, 0x2B, 0x31);
pub const BG_WIDGET: Color32 = Color32::from_rgb(0x30, 0x30, 0x37);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x3B, 0x3B, 0x44);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x52, 0x52, 0x5E);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xF2);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9C, 0x9C, 0xA8);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x6C, 0x6C, 0x78);

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x24, 0xAE, 0xE6);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const ACCENT_RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(0xA8, 0x55, 0xF7);

pub fn apply_theme(ctx: &egui::Context) {
    // Ubuntu-Light has no arrows or dots; Hack does.
    let mut fonts = egui::FontDefinitions::default();
    fonts.families.entry(egui::FontFamily::Proportional).or_default().push("Hack".into());
    ctx.set_fonts(fonts);

    let mut style: Style = (*ctx.style()).clone();
    let mut visuals = Visuals::dark();

    visuals.window_fill = BG_ROOT;
    visuals.panel_fill = BG_ROOT;
    visuals.faint_bg_color = BG_PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(0x12, 0x12, 0x15);
    visuals.code_bg_color = BG_PANEL;

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = BG_WIDGET;
    visuals.widgets.inactive.weak_bg_fill = BG_WIDGET;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x3A, 0x3A, 0x44);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x3A, 0x3A, 0x44);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_BLUE);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    visuals.widgets.active.bg_fill = Color32::from_rgb(0x1E, 0x4B, 0x63);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x1E, 0x4B, 0x63);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0x24, 0xAE, 0xE6, 0x55);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.window_margin = Margin::same(10);

    ctx.set_style(style);
}

pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
}

/// Fixed-width top-down block. Inside a row, a bare frame or `vertical_centered` would inherit the
/// row's direction or take all of its width.
pub fn column<R>(
    frame: egui::Frame,
    ui: &mut egui::Ui,
    width: f32,
    align: egui::Align,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    frame
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(align), |ui| {
                ui.set_width(width);
                add(ui)
            })
            .inner
        })
        .inner
}

pub fn strip_frame(alt: bool) -> egui::Frame {
    egui::Frame::NONE
        .fill(if alt { BG_STRIP_ALT } else { BG_STRIP })
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 8))
}

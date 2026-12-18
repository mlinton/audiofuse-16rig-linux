//! Console theme: warm dark panels, cream controls, one colour per instrument.

use egui::{Color32, CornerRadius, FontData, FontFamily, FontId, Margin, Stroke, Style, TextStyle, Visuals};

pub const BG_ROOT: Color32 = Color32::from_rgb(0x1C, 0x1B, 0x19);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x2B, 0x29, 0x26);
pub const BG_WIDGET: Color32 = Color32::from_rgb(0x3F, 0x3C, 0x37);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x45, 0x42, 0x3C);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x77, 0x72, 0x6A);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE9, 0xE4, 0xD8);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xB9, 0xB3, 0xA5);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x95, 0x8F, 0x82);

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x5F, 0xB3, 0xB3);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x8F, 0xA3, 0xD9);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0x7F, 0xB0, 0x69);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(0xE8, 0xA3, 0x3D);
pub const ACCENT_RED: Color32 = Color32::from_rgb(0xE2, 0x57, 0x4C);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(0xC4, 0x8B, 0xB8);

/// Wells, tracks and text on coloured buttons.
pub const INK: Color32 = Color32::from_rgb(0x15, 0x14, 0x12);
pub const CREAM: Color32 = Color32::from_rgb(0xD9, 0xD3, 0xC5);
/// Strips nobody has named.
pub const NEUTRAL: Color32 = Color32::from_rgb(0xA8, 0xA2, 0x97);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn apply_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("medium", include_bytes!("../assets/BarlowSemiCondensed-Medium.ttf").as_slice()),
        ("bold", include_bytes!("../assets/BarlowSemiCondensed-Bold.ttf").as_slice()),
    ] {
        fonts.font_data.insert(name.into(), FontData::from_static(bytes).into());
    }
    // Barlow has no arrows or dots; Hack does.
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "medium".into());
    proportional.push("Hack".into());
    let mut with_bold = proportional.clone();
    with_bold.insert(0, "bold".into());
    fonts.families.insert(FontFamily::Name("bold".into()), with_bold);
    ctx.set_fonts(fonts);

    let mut style: Style = (*ctx.style()).clone();
    let mut visuals = Visuals::dark();

    visuals.window_fill = BG_PANEL;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.panel_fill = BG_ROOT;
    visuals.faint_bg_color = BG_PANEL;
    visuals.extreme_bg_color = INK;
    visuals.code_bg_color = BG_PANEL;

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = BG_WIDGET;
    visuals.widgets.inactive.weak_bg_fill = BG_WIDGET;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x4C, 0x48, 0x42);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x4C, 0x48, 0x42);
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    visuals.widgets.active.bg_fill = Color32::from_rgb(0x5A, 0x55, 0x4D);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x5A, 0x55, 0x4D);
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    visuals.widgets.open = visuals.widgets.hovered;
    visuals.selection.bg_fill = Color32::from_rgb(0x5A, 0x55, 0x4D);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    for (style_name, size) in [
        (TextStyle::Body, 15.0),
        (TextStyle::Button, 15.0),
        (TextStyle::Small, 13.0),
        (TextStyle::Monospace, 13.0),
    ] {
        style.text_styles.insert(style_name, FontId::proportional(size));
    }
    style.text_styles.insert(TextStyle::Heading, bold(17.0));
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.window_margin = Margin::same(14);
    style.spacing.interact_size.y = 28.0;

    ctx.set_style(style);
}

pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(BG_PANEL)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
}

/// Fixed-width top-down block. Inside a row, a bare frame would inherit the row's direction.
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

pub fn heading(text: &str) -> egui::RichText {
    egui::RichText::new(text).font(bold(17.0)).color(TEXT_PRIMARY)
}

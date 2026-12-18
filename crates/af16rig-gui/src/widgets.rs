//! Custom studio hardware widgets: VU meters, console faders, rotary knobs, and backlit buttons.

use std::f32::consts::PI;

use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
};

use crate::theme::{
    ACCENT_AMBER, ACCENT_BLUE, ACCENT_GREEN, ACCENT_RED, BG_WIDGET, BORDER_STRONG, BORDER_SUBTLE,
    TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};

/// Convert linear peak amplitude (0.0..=1.0) to normalized meter height (0.0..=1.0) over -60..0 dBFS.
pub fn linear_to_meter_norm(linear: f32) -> f32 {
    if linear <= 1e-4 {
        return 0.0;
    }
    let db = 20.0 * linear.log10();
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Convert dBFS (-60..0) to normalized height (0.0..=1.0).
pub fn db_to_meter_norm(db: f32) -> f32 {
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Draw a vertical LED-style VU meter bar with orange threshold and clipping LED.
pub fn vu_meter(
    ui: &mut Ui,
    size: Vec2,
    linear: f32,
    orange_threshold_db: f32,
    clipped: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();

    // Clipping LED cap at top
    let clip_h = 5.0_f32.min(rect.height() * 0.12);
    let clip_rect = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + clip_h));
    let bar_rect = Rect::from_min_max(
        Pos2::new(rect.min.x, clip_rect.max.y + 2.0),
        rect.max,
    );

    painter.rect_filled(
        clip_rect,
        CornerRadius::same(1),
        if clipped || linear >= 0.995 {
            ACCENT_RED
        } else {
            Color32::from_rgb(0x34, 0x1C, 0x1C)
        },
    );

    // Background well
    painter.rect_filled(bar_rect, CornerRadius::same(1), Color32::from_rgb(0x14, 0x14, 0x18));

    let norm = linear_to_meter_norm(linear);
    if norm > 0.001 && bar_rect.height() > 2.0 {
        let orange_norm = db_to_meter_norm(orange_threshold_db);
        let red_norm = db_to_meter_norm(-0.5);

        let segments = ((bar_rect.height() / 3.5).round() as usize).clamp(8, 36);
        let seg_step = bar_rect.height() / segments as f32;

        for i in 0..segments {
            let seg_frac = (i as f32 + 0.5) / segments as f32;
            if seg_frac > norm {
                break;
            }
            let y_bot = bar_rect.max.y - i as f32 * seg_step;
            let y_top = (y_bot - seg_step + 1.0).max(bar_rect.min.y);
            let seg_rect = Rect::from_min_max(
                Pos2::new(bar_rect.min.x + 0.5, y_top),
                Pos2::new(bar_rect.max.x - 0.5, y_bot - 0.5),
            );
            let color = if seg_frac >= red_norm {
                ACCENT_RED
            } else if seg_frac >= orange_norm {
                ACCENT_AMBER
            } else {
                ACCENT_GREEN
            };
            painter.rect_filled(seg_rect, CornerRadius::ZERO, color);
        }
    }

    response
}

/// Stereo dual-bar VU meter.
pub fn vu_meter_stereo(
    ui: &mut Ui,
    size: Vec2,
    left: f32,
    right: f32,
    orange_threshold_db: f32,
    clip_l: bool,
    clip_r: bool,
) {
    let half_w = ((size.x - 2.0) * 0.5).max(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        vu_meter(ui, Vec2::new(half_w, size.y), left, orange_threshold_db, clip_l);
        vu_meter(ui, Vec2::new(half_w, size.y), right, orange_threshold_db, clip_r);
    });
}

/// Hardware-style backlit toggle pill button.
pub fn toggle_pill(
    ui: &mut Ui,
    label: &str,
    active: bool,
    active_color: Color32,
    size: Vec2,
    enabled: bool,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        // An active control must look active even when locked: 48V on is still on.
        let (bg, border, text_col) = if active {
            (
                Color32::from_rgba_unmultiplied(
                    active_color.r(),
                    active_color.g(),
                    active_color.b(),
                    0x38,
                ),
                active_color,
                Color32::WHITE,
            )
        } else if !enabled {
            (
                Color32::from_rgb(0x23, 0x23, 0x28),
                BORDER_SUBTLE,
                TEXT_DIM,
            )
        } else if response.hovered() {
            (
                Color32::from_rgb(0x38, 0x38, 0x42),
                BORDER_STRONG,
                TEXT_PRIMARY,
            )
        } else {
            (BG_WIDGET, BORDER_SUBTLE, TEXT_SECONDARY)
        };

        painter.rect(
            rect,
            CornerRadius::same(4),
            bg,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            text_col,
        );
    }
    response
}

/// Vertical console fader operating in dB (with `-inf` at the very bottom if `allow_neg_inf`).
/// Returns `true` when the value changed.
pub fn vertical_fader(
    ui: &mut Ui,
    value_db: &mut f32,
    min_db: f32,
    max_db: f32,
    default_db: f32,
    allow_neg_inf: bool,
    height: f32,
    enabled: bool,
) -> bool {
    let size = Vec2::new(28.0, height);
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let db_to_t = |db: f32| -> f32 {
        if db.is_infinite() && db.is_sign_negative() {
            0.0
        } else {
            ((db - min_db) / (max_db - min_db)).clamp(0.0, 1.0)
        }
    };
    let t_to_db = |t: f32| -> f32 {
        if allow_neg_inf && t <= 0.005 {
            f32::NEG_INFINITY
        } else {
            let raw = min_db + t.clamp(0.0, 1.0) * (max_db - min_db);
            (raw * 10.0).round() / 10.0
        }
    };

    let mut changed = false;
    let cap_h = 20.0;
    let travel_top = rect.min.y + cap_h * 0.5 + 2.0;
    let travel_bot = rect.max.y - cap_h * 0.5 - 2.0;
    let travel_h = (travel_bot - travel_top).max(1.0);

    if enabled {
        let held = held_pos(ui, &response);
        let old = held.unwrap_or_else(|| db_to_t(*value_db));
        if response.double_clicked() {
            hold_pos(ui, &response, db_to_t(default_db));
            *value_db = default_db;
            changed = true;
        } else if response.dragged() && response.drag_delta().y != 0.0 {
            let fine = ui.input(|i| i.modifiers.shift);
            let delta = -response.drag_delta().y / travel_h * if fine { 0.2 } else { 1.0 };
            let t = (old + delta).clamp(0.0, 1.0);
            hold_pos(ui, &response, t);
            *value_db = t_to_db(t);
            changed = *value_db != t_to_db(old);
        } else if held.is_some() {
            *value_db = t_to_db(old);
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cx = rect.center().x;

        // Tick marks on sides
        for tick_db in [12.0_f32, 6.0, 0.0, -6.0, -12.0, -24.0, -48.0] {
            if tick_db >= min_db && tick_db <= max_db {
                let tt = db_to_t(tick_db);
                let y = travel_bot - tt * travel_h;
                let col = if tick_db == 0.0 {
                    ACCENT_BLUE
                } else {
                    BORDER_STRONG
                };
                painter.line_segment([Pos2::new(rect.min.x + 1.0, y), Pos2::new(cx - 5.0, y)], Stroke::new(1.0_f32, col));
                painter.line_segment([Pos2::new(cx + 5.0, y), Pos2::new(rect.max.x - 1.0, y)], Stroke::new(1.0_f32, col));
            }
        }

        // Recessed track slot
        let track = Rect::from_min_max(
            Pos2::new(cx - 2.5, travel_top),
            Pos2::new(cx + 2.5, travel_bot),
        );
        painter.rect_filled(track, CornerRadius::same(2), Color32::from_rgb(0x10, 0x10, 0x13));

        // Active fill below cap
        let t = db_to_t(*value_db);
        let cap_y = travel_bot - t * travel_h;
        if t > 0.005 {
            let fill = Rect::from_min_max(Pos2::new(cx - 1.5, cap_y), Pos2::new(cx + 1.5, travel_bot));
            painter.rect_filled(
                fill,
                CornerRadius::same(1),
                if enabled { ACCENT_BLUE } else { TEXT_DIM },
            );
        }

        // Fader cap
        let cap_rect = Rect::from_center_size(Pos2::new(cx, cap_y), Vec2::new(22.0, cap_h));
        let cap_fill = if !enabled {
            Color32::from_rgb(0x36, 0x36, 0x3E)
        } else if response.dragged() || response.hovered() {
            Color32::from_rgb(0x5A, 0x5A, 0x66)
        } else {
            Color32::from_rgb(0x46, 0x46, 0x52)
        };
        painter.rect(
            cap_rect,
            CornerRadius::same(3),
            cap_fill,
            Stroke::new(1.0_f32, if response.dragged() { ACCENT_BLUE } else { BORDER_STRONG }),
            egui::StrokeKind::Inside,
        );
        // Center indicator line
        painter.line_segment(
            [Pos2::new(cap_rect.min.x + 3.0, cap_y), Pos2::new(cap_rect.max.x - 3.0, cap_y)],
            Stroke::new(1.5_f32, if enabled { Color32::WHITE } else { TEXT_DIM }),
        );
    }

    changed
}

/// Knob or fader position (0..=1) the user last set. Snapshots lag behind writes, so without this a
/// drag would keep restarting from an old value. Expires after a second, showing the device again.
fn held_pos(ui: &Ui, response: &Response) -> Option<f32> {
    let (pos, until) = ui.data(|d| d.get_temp::<(f32, f64)>(response.id.with("held")))?;
    (ui.input(|i| i.time) < until).then_some(pos)
}

fn hold_pos(ui: &Ui, response: &Response, pos: f32) {
    let until = ui.input(|i| i.time) + 1.0;
    ui.data_mut(|d| d.insert_temp(response.id.with("held"), (pos, until)));
}

/// Compact studio rotary knob. Returns `true` when the value changed.
#[allow(clippy::too_many_arguments)]
pub fn rotary_knob(
    ui: &mut Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    diameter: f32,
    bipolar: bool,
    accent: Color32,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), sense);
    let mut changed = false;

    let to_norm = |v: f32| ((v - min) / (max - min)).clamp(0.0, 1.0);

    if enabled {
        let held = held_pos(ui, &response);
        let old = held.unwrap_or_else(|| to_norm(*value));
        if response.double_clicked() {
            hold_pos(ui, &response, to_norm(default));
            *value = default;
            changed = true;
        } else if response.dragged() && response.drag_delta().y != 0.0 {
            let fine = ui.input(|i| i.modifiers.shift);
            let sens = if fine { 0.0015 } else { 0.006 };
            let new = (old - response.drag_delta().y * sens).clamp(0.0, 1.0);
            hold_pos(ui, &response, new);
            *value = min + new * (max - min);
            changed = new != old;
        } else if held.is_some() {
            *value = min + old * (max - min);
        }
    }
    let norm = to_norm(*value);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let r = diameter * 0.44;
        let arc_r = diameter * 0.48;

        // Sweep from 135 deg (bottom-left) to 405 deg (bottom-right) = 270 deg total
        let start_ang = 0.75 * PI;
        let sweep = 1.5 * PI;

        // Background track arc
        draw_arc(
            painter,
            center,
            arc_r,
            start_ang,
            start_ang + sweep,
            Stroke::new(2.5_f32, Color32::from_rgb(0x36, 0x36, 0x40)),
        );

        // Active value arc
        let cur_ang = start_ang + norm * sweep;
        let active_col = if enabled { accent } else { TEXT_DIM };
        if bipolar {
            let mid_ang = start_ang + 0.5 * sweep;
            let (a0, a1) = if cur_ang >= mid_ang {
                (mid_ang, cur_ang)
            } else {
                (cur_ang, mid_ang)
            };
            if (a1 - a0).abs() > 0.02 {
                draw_arc(painter, center, arc_r, a0, a1, Stroke::new(2.5_f32, active_col));
            }
        } else if norm > 0.005 {
            draw_arc(painter, center, arc_r, start_ang, cur_ang, Stroke::new(2.5_f32, active_col));
        }

        // Knob cap
        let body_col = if response.dragged() || response.hovered() {
            Color32::from_rgb(0x3E, 0x3E, 0x48)
        } else {
            Color32::from_rgb(0x2F, 0x2F, 0x37)
        };
        painter.circle(
            center,
            r * 0.82,
            body_col,
            Stroke::new(1.0_f32, if response.dragged() { active_col } else { BORDER_STRONG }),
        );

        // Pointer tick
        let dir = Vec2::new(cur_ang.cos(), cur_ang.sin());
        painter.line_segment(
            [center + dir * (r * 0.25), center + dir * (r * 0.76)],
            Stroke::new(2.0_f32, if enabled { Color32::WHITE } else { TEXT_DIM }),
        );
    }

    changed
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
) {
    let steps = 24;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start_angle + (end_angle - start_angle) * (i as f32 / steps as f32);
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));
}

pub fn format_db(db: f32) -> String {
    if db.is_infinite() && db.is_sign_negative() || db <= -90.0 {
        "-∞ dB".to_string()
    } else if db >= 0.05 {
        format!("+{:.1} dB", db)
    } else {
        format!("{:.1} dB", db)
    }
}

pub fn format_pan(pan: f32) -> String {
    let p = pan.round() as i32 - 127;
    if p.abs() <= 1 {
        "C".to_string()
    } else if p < 0 {
        format!("L{}", (-p * 100 / 127).clamp(1, 100))
    } else {
        format!("R{}", (p * 100 / 127).clamp(1, 100))
    }
}

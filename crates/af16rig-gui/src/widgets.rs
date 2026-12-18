//! Custom studio hardware widgets: VU meters, console faders, rotary knobs, and backlit buttons.

use std::f32::consts::PI;

use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
};

use crate::theme::{
    bold, ACCENT_AMBER, ACCENT_GREEN, ACCENT_RED, BG_ROOT, BG_WIDGET, BORDER_STRONG,
    CREAM, INK, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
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

/// Meter movement between readings: up fast, down steadily, with a peak that holds and then fades.
#[derive(Clone, Copy, Default)]
struct Ballistics {
    level: f32,
    peak: f32,
    peak_at: f64,
    last: f64,
}

impl Ballistics {
    const FALL: f32 = 0.6; // of the scale per second, 36 dB
    const HOLD: f64 = 1.2;
    const FADE: f64 = 0.8;

    /// Returns how visible the peak line is, 0 to 1.
    fn step(&mut self, target: f32, now: f64) -> f32 {
        let dt = (now - self.last).clamp(0.0, 0.25) as f32;
        self.last = now;
        self.level = if target > self.level {
            target - (target - self.level) * (-dt / 0.015).exp()
        } else {
            target.max(self.level - Self::FALL * dt)
        };
        let age = now - self.peak_at;
        if target >= self.peak || age >= Self::HOLD + Self::FADE {
            (self.peak, self.peak_at) = (target, now);
            return 1.0;
        }
        (1.0 - (age - Self::HOLD) / Self::FADE).clamp(0.0, 1.0) as f32
    }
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
            Color32::from_rgb(0x46, 0x24, 0x20)
        },
    );

    // Background well
    painter.rect_filled(bar_rect, CornerRadius::same(1), INK);

    let now = ui.input(|i| i.time);
    let mut meter = ui.data(|d| d.get_temp::<Ballistics>(response.id)).unwrap_or_default();
    let peak_alpha = meter.step(linear_to_meter_norm(linear), now);
    ui.data_mut(|d| d.insert_temp(response.id, meter));

    let orange_norm = db_to_meter_norm(orange_threshold_db);
    let red_norm = db_to_meter_norm(-0.5);
    let color_at = |norm: f32| {
        if norm >= red_norm {
            ACCENT_RED
        } else if norm >= orange_norm {
            ACCENT_AMBER
        } else {
            ACCENT_GREEN
        }
    };
    let h = bar_rect.height();
    if h > 2.0 {
        let y_of = |norm: f32| bar_rect.max.y - norm * h;
        let segments = ((h / 3.5).round() as usize).clamp(8, 60);
        let seg_step = h / segments as f32;
        for i in 0..segments {
            // The top segment is only as tall as the level, so the bar moves smoothly.
            let y_bot = bar_rect.max.y - i as f32 * seg_step;
            let y_top = (y_bot - seg_step + 1.0).max(y_of(meter.level));
            if y_top >= y_bot - 0.2 {
                break;
            }
            let seg = Rect::from_min_max(Pos2::new(bar_rect.min.x, y_top), Pos2::new(bar_rect.max.x, y_bot));
            painter.rect_filled(seg, CornerRadius::ZERO, color_at((i as f32 + 0.5) / segments as f32));
        }
        if meter.peak > 0.01 && peak_alpha > 0.0 {
            let y = y_of(meter.peak).max(bar_rect.min.y);
            let line = Rect::from_min_max(Pos2::new(bar_rect.min.x, y), Pos2::new(bar_rect.max.x, y + 2.0));
            let color = if meter.peak >= orange_norm { color_at(meter.peak) } else { TEXT_PRIMARY };
            painter.rect_filled(line, CornerRadius::ZERO, color.gamma_multiply(peak_alpha));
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

/// Coloured name plate across the top of a strip. `margin` is the strip's own, which the plate fills.
pub fn name_plate(ui: &mut Ui, width: f32, margin: f32, title: &str, below: &str, color: Color32, stereo: bool) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::hover());
    let plate = Rect::from_min_max(rect.min - Vec2::splat(margin), rect.max + Vec2::new(margin, 0.0));
    let response = ui.interact(plate, ui.id().with("plate"), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(plate, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, color);
    let text = painter.with_clip_rect(plate.intersect(ui.clip_rect()));
    let at = plate.min + Vec2::new(8.0, 5.0);
    if below.is_empty() {
        text.text(plate.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, title, bold(17.0), INK);
        return response;
    }
    text.text(at, Align2::LEFT_TOP, title, bold(17.0), INK);
    text.text(at + Vec2::new(0.0, 20.0), Align2::LEFT_TOP, below, bold(13.0), INK);
    if stereo {
        // Two joined rings
        for dx in [0.0, 6.0] {
            painter.circle_stroke(plate.right_bottom() - Vec2::new(16.0 - dx, 12.0), 4.5, Stroke::new(1.8_f32, INK));
        }
    }
    response
}

/// Patch cable from a jack on the left to one on the right.
pub fn cable(painter: &egui::Painter, a: egui::Pos2, b: egui::Pos2, stroke: Stroke) {
    let bend = ((b.x - a.x) * 0.45).abs().max(30.0);
    let points = [a, a + Vec2::new(bend, 0.0), b - Vec2::new(bend, 0.0), b];
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke));
}

/// Fader with its meters beside it, centred in `width`. Two meters are marked L and R.
#[allow(clippy::too_many_arguments)]
pub fn metered_fader(
    ui: &mut Ui,
    width: f32,
    height: f32,
    levels: &[(f32, bool)],
    orange_db: f32,
    value: &mut f32,
    (min, max, default): (f32, f32, f32),
    allow_neg_inf: bool,
    stripe: Color32,
    enabled: bool,
) -> bool {
    let stereo = levels.len() > 1;
    let bar = if stereo { 14.0 } else { 16.0 };
    let meters_w = levels.len() as f32 * (bar + 3.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(((width - 34.0 - meters_w - 3.0) / 2.0).max(0.0));
        for (i, &(linear, clipped)) in levels.iter().enumerate() {
            let h = if stereo { height - 15.0 } else { height };
            let r = vu_meter(ui, Vec2::new(bar, h), linear, orange_db, clipped);
            if stereo {
                let at = r.rect.center_bottom() + Vec2::new(0.0, 8.0);
                ui.painter().text(at, Align2::CENTER_CENTER, ["L", "R"][i % 2], bold(12.0), TEXT_SECONDARY);
            }
            ui.add_space(3.0);
        }
        ui.add_space(3.0);
        vertical_fader(ui, value, min, max, default, allow_neg_inf, height, stripe, enabled)
    })
    .inner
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
        let (bg, text_col) = if active {
            (active_color, INK)
        } else if !enabled {
            (Color32::from_rgb(0x36, 0x33, 0x2F), TEXT_DIM)
        } else if response.hovered() {
            (Color32::from_rgb(0x4C, 0x48, 0x42), TEXT_PRIMARY)
        } else {
            (BG_WIDGET, TEXT_PRIMARY)
        };
        painter.rect_filled(rect, CornerRadius::same(4), bg);
        let size = (rect.height() * 0.62).clamp(12.0, 15.0);
        let font = if active { bold(size) } else { FontId::proportional(size) };
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font, text_col);
    }
    response
}

/// Vertical console fader operating in dB (with `-inf` at the very bottom if `allow_neg_inf`).
/// Returns `true` when the value changed.
#[allow(clippy::too_many_arguments)]
pub fn vertical_fader(
    ui: &mut Ui,
    value_db: &mut f32,
    min_db: f32,
    max_db: f32,
    default_db: f32,
    allow_neg_inf: bool,
    height: f32,
    stripe: Color32,
    enabled: bool,
) -> bool {
    let size = Vec2::new(34.0, height);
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
    let cap_h = (height * 0.13).clamp(24.0, 44.0);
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

        for tick_db in [48.0_f32, 36.0, 24.0, 12.0, 6.0, 0.0, -6.0, -12.0, -24.0, -48.0] {
            if tick_db >= min_db && tick_db <= max_db {
                let y = travel_bot - db_to_t(tick_db) * travel_h;
                let (half, col) = if tick_db == 0.0 { (17.0, TEXT_SECONDARY) } else { (9.0, BORDER_STRONG) };
                painter.line_segment([Pos2::new(cx - half, y), Pos2::new(cx + half, y)], Stroke::new(1.0_f32, col));
            }
        }

        let track = Rect::from_min_max(Pos2::new(cx - 2.0, travel_top), Pos2::new(cx + 2.0, travel_bot));
        painter.rect_filled(track, CornerRadius::same(2), INK);

        let cap_y = travel_bot - glide(ui, &response, db_to_t(*value_db)) * travel_h;
        let cap = Rect::from_center_size(Pos2::new(cx, cap_y), Vec2::new(32.0, cap_h));
        let lit = enabled && (response.dragged() || response.hovered());
        painter.rect_filled(cap.translate(Vec2::new(0.0, 3.0)), CornerRadius::same(4), Color32::from_black_alpha(110));
        painter.rect_filled(cap, CornerRadius::same(4), if lit { CREAM } else { Color32::from_rgb(0xB5, 0xAE, 0x9F) });
        let upper = Rect::from_min_max(cap.min, Pos2::new(cap.max.x, cap_y));
        painter.rect_filled(upper, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, if lit { Color32::WHITE } else { CREAM });
        painter.rect_filled(Rect::from_center_size(cap.center(), Vec2::new(32.0, 4.0)), CornerRadius::ZERO, stripe);
    }

    changed
}

/// Knob or fader position (0..=1) the user last set. Snapshots lag behind writes, so without this a
/// drag would keep restarting from an old value. Expires after a second, showing the device again.
fn held_pos(ui: &Ui, response: &Response) -> Option<f32> {
    let (pos, until) = ui.data(|d| d.get_temp::<(f32, f64)>(response.id.with("held")))?;
    (ui.input(|i| i.time) < until).then_some(pos)
}

/// Where to draw a control: exactly where the user holds it, or gliding to what the rig reports.
fn glide(ui: &Ui, response: &Response, norm: f32) -> f32 {
    let held = held_pos(ui, response).is_some();
    ui.ctx().animate_value_with_time(response.id.with("glide"), norm, if held { 0.0 } else { 0.08 })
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
    let norm = glide(ui, &response, to_norm(*value));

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
            Stroke::new((diameter * 0.065).max(2.5), INK),
        );

        // Active value arc
        let cur_ang = start_ang + norm * sweep;
        let active_col = accent;
        if bipolar {
            let mid_ang = start_ang + 0.5 * sweep;
            let (a0, a1) = if cur_ang >= mid_ang {
                (mid_ang, cur_ang)
            } else {
                (cur_ang, mid_ang)
            };
            if (a1 - a0).abs() > 0.02 {
                draw_arc(painter, center, arc_r, a0, a1, Stroke::new((diameter * 0.065).max(2.5), active_col));
            }
        } else if norm > 0.005 {
            draw_arc(painter, center, arc_r, start_ang, cur_ang, Stroke::new((diameter * 0.065).max(2.5), active_col));
        }

        let lit = enabled && (response.dragged() || response.hovered());
        painter.circle_filled(center + Vec2::new(0.0, r * 0.1), r * 0.8, INK);
        painter.circle_filled(center, r * 0.78, if lit { Color32::WHITE } else { CREAM });

        let dir = Vec2::new(cur_ang.cos(), cur_ang.sin());
        painter.line_segment(
            [center + dir * (r * 0.3), center + dir * (r * 0.7)],
            Stroke::new((diameter * 0.045).max(2.0), BG_ROOT),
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

/// A row of buttons of which one is on. Returns the one clicked.
pub fn segmented(ui: &mut Ui, options: &[&str], current: usize, width: f32, enabled: bool) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = (width - 4.0 * (options.len() - 1) as f32) / options.len() as f32;
        for (i, label) in options.iter().enumerate() {
            if toggle_pill(ui, label, i == current, CREAM, Vec2::new(w, 28.0), enabled).clicked() && i != current {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// Slim horizontal slider for sends and pan. Returns `true` when the value changed.
#[allow(clippy::too_many_arguments)]
pub fn bar_slider(
    ui: &mut Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    width: f32,
    bipolar: bool,
    color: Color32,
    enabled: bool,
) -> bool {
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 18.0), sense);
    let to_norm = |v: f32| ((v - min) / (max - min)).clamp(0.0, 1.0);
    let mut changed = false;
    if enabled {
        let held = held_pos(ui, &response);
        let old = held.unwrap_or_else(|| to_norm(*value));
        if response.double_clicked() {
            hold_pos(ui, &response, to_norm(default));
            *value = default;
            changed = true;
        } else if response.dragged() && response.drag_delta().x != 0.0 {
            let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
            let new = (old + response.drag_delta().x / width * fine).clamp(0.0, 1.0);
            hold_pos(ui, &response, new);
            *value = min + new * (max - min);
            changed = new != old;
        } else if held.is_some() {
            *value = min + old * (max - min);
        }
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let track = Rect::from_center_size(rect.center(), Vec2::new(width, 6.0));
        painter.rect_filled(track, CornerRadius::same(3), INK);
        let x = track.min.x + to_norm(*value) * width;
        if bipolar {
            let x = x.clamp(track.min.x + 2.0, track.max.x - 2.0);
            painter.rect_filled(Rect::from_center_size(Pos2::new(x, track.center().y), Vec2::new(4.0, 13.0)), CornerRadius::same(1), color);
        } else if x > track.min.x + 0.5 {
            painter.rect_filled(Rect::from_min_max(track.min, Pos2::new(x, track.max.y)), CornerRadius::same(3), color);
        }
    }
    changed
}

/// Level without its unit, for places where dB is obvious.
pub fn db_number(db: f32) -> String {
    format_db(db).trim_end_matches(" dB").replace('-', "−")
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

#[cfg(test)]
mod tests {
    use super::Ballistics;

    #[test]
    fn meters_fall_smoothly_and_the_peak_fades() {
        let mut m = Ballistics::default();
        let mut now = 10.0;
        let mut run = |m: &mut Ballistics, level: f32, seconds: f64| {
            let mut alpha = 0.0;
            for _ in 0..(seconds * 60.0) as usize {
                now += 1.0 / 60.0;
                alpha = m.step(level, now);
            }
            alpha
        };
        assert_eq!(run(&mut m, 0.9, 0.2), 1.0);
        assert!(m.level > 0.89);
        assert_eq!(run(&mut m, 0.1, 1.0), 1.0);
        assert!((m.level - 0.3).abs() < 0.03 && m.peak == 0.9);
        let fading = run(&mut m, 0.1, 0.6);
        assert!(fading > 0.2 && fading < 0.8, "{fading}");
        run(&mut m, 0.1, 0.6);
        assert_eq!(m.peak, 0.1);
    }
}

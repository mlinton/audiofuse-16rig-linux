//! Audio routing as a patch bay: sources on the left, outputs on the right, a cable for every connection.

use std::fs;

use af16rig_proto::DeviceSnapshot;
use af16rig_sys::routing::{self, RoutePlan};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui};

use crate::backend::{BackendCmd, BackendHandle};
use crate::names::{self, Rename};
use crate::theme::{
    bold, ACCENT_AMBER, ACCENT_CYAN, ACCENT_GREEN, ACCENT_RED, BG_PANEL, BG_WIDGET, BORDER_STRONG, CREAM, INK, NEUTRAL,
    TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::mixer::strip_color;
use crate::views::PendingConfirm;
use crate::widgets::cable;

pub struct MatrixViewState {
    pub plan_path: String,
    pub status_note: Option<String>,
    /// What was picked up, by a click or a drag, to connect to the other side.
    pick: Option<Spot>,
    /// Output whose menu is open.
    menu: usize,
}

impl Default for MatrixViewState {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        Self { plan_path: format!("{home}/af16rig-routes.json"), status_note: None, pick: None, menu: 0 }
    }
}

/// A place to connect. Rows are stereo pairs; `half` is one side of it, or None for both.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot {
    output: bool,
    pair: usize,
    half: Option<usize>,
}

/// The (output, source) positions that joining two spots connects. None if both are on the same side.
fn patch(a: Spot, b: Spot) -> Option<Vec<(usize, usize)>> {
    if a.output == b.output {
        return None;
    }
    let (src, out) = if a.output { (b, a) } else { (a, b) };
    let (s, o) = (src.pair * 2, out.pair * 2);
    Some(match (src.half, out.half) {
        (None, None) => vec![(o, s), (o + 1, s + 1)],
        (None, Some(h)) => vec![(o + h, s + h)],
        (Some(h), Some(to)) => vec![(o + to, s + h)],
        // One channel dropped on a whole output feeds both its sides.
        (Some(h), None) => vec![(o, s + h), (o + 1, s + h)],
    })
}

/// Asks before changing several routes at once. Returns the number of changes.
fn confirm_routes(
    pending: &mut Option<PendingConfirm>,
    current: &RoutePlan,
    desired: &RoutePlan,
) -> usize {
    const SHOWN: usize = 12;
    let changes: Vec<(String, String)> = current.diff(desired).0.into_iter().collect();
    if changes.is_empty() {
        return 0;
    }
    let mut body = String::from("This changes live audio routing:\n");
    for (dest, source) in changes.iter().take(SHOWN) {
        let old = current.0.get(dest).map_or("Unknown", String::as_str);
        body += &format!("\n{}: {old} → {source}", routing::display_label(dest));
    }
    if changes.len() > SHOWN {
        body += &format!("\n… and {} more", changes.len() - SHOWN);
    }
    let n = changes.len();
    *pending = Some(PendingConfirm {
        title: format!("Change {n} route{}?", if n == 1 { "" } else { "s" }),
        body,
        command: BackendCmd::Routes(changes),
    });
    n
}

fn read_current_routes(snap: &DeviceSnapshot) -> RoutePlan {
    let mut plan = RoutePlan::default();
    let mut cue_l = 0u64;
    let mut cue_r = 0u64;
    if snap.get("CueModeEnabled", 0).unwrap_or(0.0) != 0.0 {
        for i in 0..60u16 {
            if snap.get("CueSelectionL", i).unwrap_or(0.0) != 0.0 {
                cue_l |= 1u64 << i;
            }
            if snap.get("CueSelectionR", i).unwrap_or(0.0) != 0.0 {
                cue_r |= 1u64 << i;
            }
        }
    }
    for &dest in &routing::DESTS {
        let Some(idx) = routing::dest_index(dest) else {
            continue;
        };
        let raw = snap.get("OutputSourceSelection", idx).unwrap_or(0.0) as u16;
        if let Ok(src) = routing::decode_route(idx, raw, cue_l, cue_r) {
            plan.0.insert(dest.to_string(), src.to_string());
        }
    }
    plan
}

fn source_position(name: &str) -> Option<usize> {
    routing::SOURCES.iter().position(|&s| s == name)
}

fn source_name(snap: &DeviceSnapshot, i: usize) -> String {
    match i {
        0..32 => names::input_label(snap, i as u16),
        32..64 => format!("USB {}", i - 31),
        64 | 65 => format!("Main mix {}", ["L", "R"][i - 64]),
        66..70 => format!("Aux {}", i - 65),
        _ => format!("Cue mix {}", ["L", "R"][i % 2]),
    }
}

fn source_pair_name(snap: &DeviceSnapshot, pair: usize) -> String {
    let ch = pair as u16 * 2;
    let custom = |c| names::input_custom(snap, c);
    match pair {
        0..8 => names::pair_label(custom(ch), custom(ch + 1), "Input", ch + 1),
        8..16 => names::pair_label(custom(ch), custom(ch + 1), "ADAT", ch - 15),
        16..32 => format!("USB {}–{}", ch - 31, ch - 30),
        32 => "Main mix".into(),
        33 | 34 => format!("Aux {}–{}", ch - 65, ch - 64),
        _ => "Cue mix".into(),
    }
}

fn source_color(snap: &DeviceSnapshot, i: usize) -> Color32 {
    match i {
        0..32 => strip_color(snap, i as u16),
        32..64 => ACCENT_CYAN,
        64 | 65 => ACCENT_RED,
        66..70 => ACCENT_GREEN,
        _ => ACCENT_AMBER,
    }
}

fn output_index(i: usize) -> u16 {
    routing::dest_index(routing::DESTS[i]).unwrap_or(0)
}

fn output_pair_name(snap: &DeviceSnapshot, pair: usize) -> String {
    let i = pair * 2;
    let custom = |i| names::custom(snap, names::output_param(output_index(i)));
    let n = i as u16;
    match pair {
        0 | 1 => custom(i).unwrap_or_else(|| ["Monitor", "Phones"][pair].into()),
        2..6 => names::pair_label(custom(i), custom(i + 1), "Line", n - 1),
        6..14 => names::pair_label(custom(i), custom(i + 1), "ADAT", n - 11),
        _ => format!("USB {}–{}", n - 27, n - 26),
    }
}

/// Row centres for groups of pairs spread over `height`, with even space between the groups.
fn rows(groups: &[(&str, usize, usize)], top: f32, height: f32, row: f32) -> Vec<f32> {
    let count: usize = groups.iter().map(|g| g.2 / 2).sum();
    let gap = (height - count as f32 * row) / (groups.len() - 1) as f32;
    groups
        .iter()
        .enumerate()
        .flat_map(|(g, group)| {
            let before = group.1 / 2;
            (0..group.2 / 2).map(move |i| top + (before + i) as f32 * row + g as f32 * gap + row / 2.0)
        })
        .collect()
}

pub fn show(
    ui: &mut Ui,
    view: &mut MatrixViewState,
    snap: &DeviceSnapshot,
    backend: &BackendHandle,
    writes: bool,
    pending_confirm: &mut Option<PendingConfirm>,
    rename: &mut Option<Rename>,
) {
    let current = read_current_routes(snap);
    if !writes || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        view.pick = None;
    }

    ui.horizontal(|ui| {
        let hint = match (&view.status_note, view.pick) {
            (_, Some(Spot { output: false, .. })) => "Now click or drop on an output. Esc cancels.".to_string(),
            (_, Some(_)) => "Now click or drop on a source. Esc cancels.".into(),
            (Some(note), None) => note.clone(),
            _ if writes => "Drag a name across to connect both sides, or a dot for one side. Right-click an output to disconnect it.".into(),
            _ => "Read-only. Click Read-only at the top right to change connections.".into(),
        };
        ui.label(RichText::new(hint).color(if view.pick.is_some() { ACCENT_AMBER } else { TEXT_SECONDARY }));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(writes, egui::Button::new("Load")).on_hover_text("Apply the routing in this file").clicked() {
                match fs::read_to_string(&view.plan_path).map_err(|e| e.to_string()).and_then(|s| RoutePlan::from_json(&s)) {
                    Ok(desired) => {
                        let n = confirm_routes(pending_confirm, &current, &desired);
                        view.status_note = (n == 0).then(|| "The file matches the current routing".into());
                    }
                    Err(e) => {
                        crate::applog::error(format!("Loading routing from {}: {e}", view.plan_path));
                        view.status_note = Some(format!("Could not load: {e}"));
                    }
                }
            }
            if ui.button("Save").on_hover_text("Save the current routing to this file").clicked() {
                let saved = current.to_json().and_then(|j| fs::write(&view.plan_path, format!("{j}\n")).map_err(|e| e.to_string()));
                view.status_note = Some(match saved {
                    Ok(()) => format!("Saved {} connections", current.0.len()),
                    Err(e) => {
                        crate::applog::error(format!("Saving routing to {}: {e}", view.plan_path));
                        format!("Could not save: {e}")
                    }
                });
            }
            if ui.available_width() > 320.0 {
                ui.add(egui::TextEdit::singleline(&mut view.plan_path).desired_width(250.0));
                ui.label(RichText::new("File").color(TEXT_SECONDARY));
            }
        });
    });
    ui.add_space(4.0);

    let routes: Vec<Option<usize>> = routing::DESTS.iter().map(|d| current.0.get(*d).and_then(|s| source_position(s))).collect();

    ScrollArea::vertical().id_salt("patch_bay").show(ui, |ui| {
        const HEAD: f32 = 24.0;
        let group_space = 36.0;
        let row = ((ui.available_height() - HEAD - group_space) / 36.0).clamp(18.0, 30.0);
        let body = 36.0 * row + group_space;
        let (canvas, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD + body), Sense::click_and_drag());
        let top = canvas.min.y + HEAD;
        let source_y = rows(&routing::SOURCE_GROUPS, top, body, row);
        let output_y = rows(&routing::DEST_GROUPS, top, body, row);
        let source_w = (canvas.width() * 0.2).clamp(190.0, 280.0);
        let output_w = (canvas.width() * 0.3).clamp(280.0, 420.0);
        let (left, right) = (canvas.min.x + source_w, canvas.max.x - output_w);
        let rect_of = |output: bool, pair: usize| {
            let (x0, x1, y) = if output { (right, canvas.max.x, output_y[pair]) } else { (canvas.min.x, left, source_y[pair]) };
            Rect::from_min_max(pos2(x0, y - row / 2.0), pos2(x1, y + row / 2.0))
        };
        // Jacks sit on the inner edges: left channel above, right channel below.
        let jack = |output: bool, i: usize| {
            let r = rect_of(output, i / 2);
            let x = if output { r.min.x + 10.0 } else { r.max.x - 10.0 };
            pos2(x, r.center().y + if i % 2 == 0 { -row / 4.0 } else { row / 4.0 })
        };
        let hit = |p: Pos2| -> Option<Spot> {
            let output = p.x >= right - 8.0;
            if !output && p.x > left + 8.0 {
                return None;
            }
            let ys = if output { &output_y } else { &source_y };
            let pair = ys.iter().position(|y| (p.y - y).abs() <= row / 2.0)?;
            let near_jack = if output { p.x < right + 22.0 } else { p.x > left - 22.0 };
            Some(Spot { output, pair, half: near_jack.then_some(usize::from(p.y > ys[pair])) })
        };
        let pointer = ui.ctx().pointer_latest_pos().filter(|p| canvas.contains(*p) && ui.clip_rect().contains(*p));
        let hot = pointer.and_then(hit);

        let connect = |a: Spot, b: Spot| {
            if let Some(joined) = patch(a, b) {
                let name = |(o, s): (usize, usize)| (routing::DESTS[o].to_string(), routing::SOURCES[s].to_string());
                backend.send(BackendCmd::Routes(joined.into_iter().map(name).collect()));
            }
        };
        if writes {
            if response.drag_started_by(egui::PointerButton::Primary) {
                view.pick = ui.input(|i| i.pointer.press_origin()).and_then(hit);
            }
            if response.drag_stopped() {
                if let (Some(a), Some(b)) = (view.pick.take(), hot) {
                    connect(a, b);
                }
            }
            if response.clicked() {
                match (view.pick.take(), hot) {
                    (Some(a), Some(b)) => connect(a, b),
                    (None, spot) => view.pick = spot,
                    _ => {}
                }
                view.status_note = None;
            }
        }
        if let Some(spot) = hot.filter(|_| response.double_clicked()) {
            view.pick = None;
            let i = spot.pair * 2 + spot.half.unwrap_or(0);
            let param = if spot.output { names::output_param(output_index(i)) } else { names::input_param(i as u16) };
            if let Some(param) = param {
                let what = if spot.output { routing::display_label(routing::DESTS[i]) + " output" } else { routing::SOURCES[i].into() };
                *rename = Some(Rename::new(snap, param, what));
            }
        }
        if let Some(Spot { output: true, pair, .. }) = hot.filter(|_| response.secondary_clicked()) {
            view.menu = pair;
        }
        if hot.is_some_and(|h| h.output) || response.context_menu_opened() {
            response.context_menu(|ui| {
                let i = view.menu * 2;
                ui.label(RichText::new(output_pair_name(snap, view.menu)).font(bold(15.0)));
                if ui.add_enabled(writes, egui::Button::new("Disconnect")).clicked() {
                    backend.send(BackendCmd::Routes((i..i + 2).map(|o| (routing::DESTS[o].into(), "Off".into())).collect()));
                    ui.close_menu();
                }
                // Continue in order from this output's source to the end of its group
                let end = routing::DEST_GROUPS.iter().map(|g| g.1 + g.2).find(|&end| i < end).unwrap_or(i);
                let source = routes[i].filter(|s| s + (end - i) <= routing::SOURCES.len() && end > i + 2);
                if ui.add_enabled(writes && source.is_some(), egui::Button::new("Fill the outputs below in order")).clicked() {
                    let mut plan = RoutePlan::default();
                    if source.is_some_and(|s| plan.fill_sequential(routing::DESTS[i], routing::SOURCES[s], end - i).is_ok()) {
                        confirm_routes(pending_confirm, &current, &plan);
                    }
                    ui.close_menu();
                }
                if let Some(param) = names::output_param(output_index(i)) {
                    if ui.button("Rename").clicked() {
                        *rename = Some(Rename::new(snap, param, routing::display_label(routing::DESTS[i]) + " output"));
                        ui.close_menu();
                    }
                }
            });
        }

        let painter = ui.painter_at(canvas);
        for (x, text) in [(canvas.min.x + 8.0, "Sources"), (right + 22.0, "Outputs")] {
            painter.text(pos2(x, canvas.min.y + 10.0), Align2::LEFT_CENTER, text, bold(15.0), TEXT_SECONDARY);
        }

        // Pointing at a row brings out its cables.
        let touches = |spot: Spot, o: usize, s: usize| {
            let i = if spot.output { o } else { s };
            i / 2 == spot.pair && spot.half.is_none_or(|h| i % 2 == h)
        };
        let any_hot = hot.is_some_and(|spot| routes.iter().enumerate().any(|(o, s)| s.is_some_and(|s| touches(spot, o, s))));
        let font = FontId::proportional((row * 0.72).min(15.0));
        for output in [false, true] {
            for pair in 0..if output { output_y.len() } else { source_y.len() } {
                let r = rect_of(output, pair).shrink2(vec2(0.0, 0.75));
                let spot = |s: Option<Spot>| s.is_some_and(|s| s.output == output && s.pair == pair);
                let picked = spot(view.pick);
                painter.rect_filled(r, CornerRadius::same(3), if picked { CREAM } else if spot(hot) { BG_WIDGET } else { BG_PANEL });
                let ink = if picked { INK } else { TEXT_PRIMARY };
                let text = painter.with_clip_rect(r.intersect(painter.clip_rect()));
                if output {
                    let feeds = [routes[pair * 2], routes[pair * 2 + 1]];
                    let from = match feeds {
                        [None, None] => "Off".to_string(),
                        [Some(a), Some(b)] if a % 2 == 0 && b == a + 1 => source_pair_name(snap, a / 2),
                        both => both.map(|s| s.map_or("Off".into(), |s| source_name(snap, s))).join(" / "),
                    };
                    text.text(pos2(r.min.x + 24.0, r.center().y), Align2::LEFT_CENTER, output_pair_name(snap, pair), font.clone(), ink);
                    let dim = if picked { INK } else if feeds == [None, None] { TEXT_DIM } else { TEXT_SECONDARY };
                    text.text(pos2(r.max.x - 8.0, r.center().y), Align2::RIGHT_CENTER, from, font.clone(), dim);
                } else {
                    let color = source_color(snap, pair * 2);
                    if color != NEUTRAL {
                        painter.rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())), CornerRadius::same(2), color);
                    }
                    let name = source_pair_name(snap, pair);
                    let at = text.text(pos2(r.min.x + 10.0, r.center().y), Align2::LEFT_CENTER, &name, font.clone(), ink);
                    if pair < 16 && !name.contains('–') {
                        let first = pair * 2 % 16 + 1;
                        let numbers = format!("{}{first}–{}", if pair < 8 { "" } else { "ADAT " }, first + 1);
                        text.text(pos2(at.max.x + 8.0, r.center().y), Align2::LEFT_CENTER, numbers, font.clone(), if picked { INK } else { TEXT_DIM });
                    }
                }
                for half in 0..2 {
                    let i = pair * 2 + half;
                    let source = if output { routes[i] } else { routes.contains(&Some(i)).then_some(i) };
                    let hovered = hot.is_some_and(|h| h.output == output && h.pair == pair && h.half == Some(half));
                    let radius = if hovered { 5.0 } else { 3.5 };
                    let at = jack(output, i);
                    match source {
                        Some(s) => painter.circle_filled(at, radius, source_color(snap, s)),
                        None => painter.circle(at, radius, INK, Stroke::new(1.0_f32, BORDER_STRONG)),
                    };
                }
            }
        }
        for lit in [false, true] {
            for (o, s) in routes.iter().enumerate().filter_map(|(o, s)| Some((o, (*s)?))) {
                if lit == hot.is_some_and(|spot| touches(spot, o, s)) {
                    let alpha = if lit { 1.0 } else if any_hot { 0.22 } else { 0.8 };
                    let stroke = Stroke::new(if lit { 3.0_f32 } else { 2.0 }, source_color(snap, s).gamma_multiply(alpha));
                    cable(&painter, jack(false, s), jack(true, o), stroke);
                }
            }
        }
        if let (Some(pick), Some(p)) = (view.pick, pointer) {
            for h in (0..2).filter(|h| pick.half.is_none_or(|only| only == *h)) {
                let i = pick.pair * 2 + h;
                let stroke = Stroke::new(3.0_f32, if pick.output { CREAM } else { source_color(snap, i) });
                let end = p + vec2(0.0, if pick.half.is_some() { 0.0 } else { (h as f32 - 0.5) * row / 2.0 });
                if pick.output {
                    cable(&painter, end, jack(true, i), stroke);
                } else {
                    cable(&painter, jack(false, i), end, stroke);
                }
            }
        }

        if hot.is_some() && writes {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cables_join_the_right_channels() {
        let spot = |output, pair, half| Spot { output, pair, half };
        // Main mix to the monitors, dragged either way
        let (main, monitor) = (spot(false, 32, None), spot(true, 0, None));
        assert_eq!(patch(main, monitor), Some(vec![(0, 64), (1, 65)]));
        assert_eq!(patch(monitor, main), patch(main, monitor));
        assert_eq!(patch(spot(false, 5, Some(1)), spot(true, 2, Some(0))), Some(vec![(4, 11)]));
        assert_eq!(patch(spot(false, 5, Some(0)), monitor), Some(vec![(0, 10), (1, 10)]));
        assert_eq!(patch(main, spot(true, 0, Some(1))), Some(vec![(1, 65)]));
        assert_eq!(patch(main, main), None);
        let y = rows(&routing::SOURCE_GROUPS, 0.0, 36.0 * 20.0 + 36.0, 20.0);
        assert_eq!((y.len(), y[0], y[35]), (36, 10.0, 746.0));
        assert_eq!(rows(&routing::DEST_GROUPS, 0.0, 756.0, 20.0).last(), Some(&746.0));
    }
}

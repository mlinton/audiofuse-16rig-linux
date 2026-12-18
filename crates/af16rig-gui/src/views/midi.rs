//! MIDI routing with cables, MIDI settings and the message monitor.

use af16rig_proto::DeviceSnapshot;
use af16rig_sys::midi_routing;
use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use crate::backend::{BackendCmd, BackendHandle};
use crate::monitor::Monitor;
use crate::theme::{
    bold, heading, panel_frame, ACCENT_AMBER, ACCENT_CYAN, ACCENT_GREEN, ACCENT_RED, BG_WIDGET, BORDER_STRONG, CREAM, INK, TEXT_DIM,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::mixer::panel;
use crate::widgets::{cable, segmented, toggle_pill};

pub fn show(
    ui: &mut Ui,
    view: &mut MidiViewState,
    snap: &DeviceSnapshot,
    backend: &BackendHandle,
    writes: bool,
    monitor: &Monitor,
    seen: &[Option<Instant>; 16],
) {
    const ROUTING_W: f32 = 700.0;
    if ui.available_width() > ROUTING_W + 560.0 {
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(ROUTING_W, height), Layout::top_down(Align::Min), |ui| {
                routing(ui, view, snap, backend, writes);
            });
            monitor_panel(ui, height, monitor, seen);
        });
    } else {
        let height = (ui.available_height() * 0.45).max(220.0);
        let width = ui.available_width();
        ui.allocate_ui(Vec2::new(width, ui.available_height() - height - 8.0), |ui| routing(ui, view, snap, backend, writes));
        monitor_panel(ui, height, monitor, seen);
    }
}

/// Lights for each jack, then every message that passed through the computer.
fn monitor_panel(ui: &mut Ui, height: f32, monitor: &Monitor, seen: &[Option<Instant>; 16]) {
    let width = ui.available_width();
    panel(ui, width, height, 10, |ui| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.horizontal(|ui| {
                ui.label(heading("MIDI monitor"));
                let status = monitor.status.lock().unwrap().clone();
                ui.label(RichText::new(status).size(13.0).color(TEXT_DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_pill(ui, "Clear", false, CREAM, Vec2::new(56.0, 26.0), true).clicked() {
                        monitor.events.lock().unwrap().clear();
                    }
                    for (label, hint, flag, w) in [
                        ("Pause", "Stop adding messages", &monitor.paused, 60.0),
                        ("Clock", "Also show clock and active sensing messages", &monitor.show_clock, 60.0),
                    ] {
                        let on = flag.load(Relaxed);
                        if toggle_pill(ui, label, on, ACCENT_AMBER, Vec2::new(w, 26.0), true).on_hover_text(hint).clicked() {
                            flag.store(!on, Relaxed);
                        }
                    }
                });
            });

            // Bits of the rig's own activity flags, from its firmware
            for (title, jacks) in [
                ("In", &[(10, "DIN 1"), (9, "USB host"), (8, "Computer")][..]),
                ("Out", &[(2, "DIN 1"), (3, "DIN 2"), (1, "USB host"), (0, "Computer"), (4, "Clock")][..]),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized([28.0, 20.0], egui::Label::new(RichText::new(title).size(13.0).color(TEXT_SECONDARY)));
                    for &(bit, name) in jacks {
                        let age = seen[bit as usize].map_or(1.0, |t| t.elapsed().as_secs_f32());
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 5.0, BG_WIDGET);
                        ui.painter().circle_filled(r.center(), 5.0, ACCENT_GREEN.gamma_multiply(1.0 - (age / 0.5).min(1.0)));
                        ui.label(RichText::new(name).size(13.0));
                        ui.add_space(8.0);
                    }
                });
            }
            ui.add_space(4.0);

            const COLUMNS: [(&str, f32); 6] =
                [("Time", 0.0), ("From", 92.0), ("To", 200.0), ("Channel", 320.0), ("Message", 382.0), ("Data", 510.0)];
            let row = |ui: &mut Ui, cells: [&str; 6], color: [Color32; 6]| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
                for (i, (_, x)) in COLUMNS.iter().enumerate() {
                    let end = COLUMNS.get(i + 1).map_or(rect.max.x, |next| rect.min.x + next.1 - 8.0);
                    let cell = Rect::from_min_max(rect.min + Vec2::new(*x, 0.0), pos2(end, rect.max.y));
                    ui.painter().with_clip_rect(cell.intersect(ui.clip_rect())).text(
                        cell.left_center(), Align2::LEFT_CENTER, cells[i], FontId::proportional(14.0), color[i],
                    );
                }
            };
            row(ui, COLUMNS.map(|c| c.0), [TEXT_SECONDARY; 6]);
            let events = monitor.events.lock().unwrap();
            if events.is_empty() {
                ui.label(RichText::new("No messages yet. MIDI routed only inside the 16Rig lights the jacks above but never reaches the computer.").size(13.0).color(TEXT_DIM));
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt("midi_events").auto_shrink(false).stick_to_bottom(true).show_rows(ui, 20.0, events.len(), |ui, range| {
                for e in events.range(range) {
                    let channel = e.channel.map_or(String::new(), |c| c.to_string());
                    let colors = [TEXT_DIM, TEXT_PRIMARY, TEXT_PRIMARY, ACCENT_AMBER, TEXT_PRIMARY, TEXT_SECONDARY];
                    row(ui, [&e.time, &e.from, &e.to, &channel, &e.kind, &e.data], colors);
                }
            });
        });
    });
}

fn routing(ui: &mut Ui, view: &mut MidiViewState, snap: &DeviceSnapshot, backend: &BackendHandle, writes: bool) {
    ScrollArea::vertical().id_salt("midi_scroll").show(ui, |ui| {
        panel_frame().show(ui, |ui| {
            ui.label(heading("MIDI settings"));
            ui.add_space(4.0);
            for (label, param, options) in [
                ("Mode", "MidiPreferredMode", &["Standalone", "Hosted"][..]),
                ("DIN clock", "MidiDinClockMode", &["4 PPQN", "24 PPQN", "48 PPQN", "Korg"][..]),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized([70.0, 28.0], egui::Label::new(RichText::new(label).color(TEXT_SECONDARY)));
                    let current = snap.get(param, 0).unwrap_or(0.0).round() as usize;
                    if let Some(i) = segmented(ui, options, current, 90.0 * options.len() as f32, writes) {
                        backend.send(BackendCmd::SetParam { name: param.into(), index: 0, value: i as f32 });
                    }
                });
            }
            ui.horizontal(|ui| {
                let host_status = snap.get("MidiUsbHostStatus", 0).unwrap_or(0.0).round() as u32;
                let host_status_str = match host_status {
                    1 => "connected,",
                    2 => "not supported",
                    _ => "nothing connected",
                };
                let host_name = snap.string("MidiUsbHostName").unwrap_or_default();
                let host_mfr = snap.string("MidiUsbHostManufacturer").unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "USB host port: {host_status_str} {}{}",
                        host_mfr,
                        if host_name.is_empty() {
                            String::new()
                        } else {
                            format!(" {host_name}")
                        }
                    ))
                    .color(if host_status == 1 { ACCENT_GREEN } else { TEXT_DIM }),
                );
            });

        });

        ui.add_space(6.0);

        panel_frame().show(ui, |ui| {
            ui.label(heading("MIDI routing"));
            patch_bay(ui, view, snap, backend, writes);
            ui.add_space(6.0);
            let mix_ctl = snap.get("MidiSourceAfssMixerCtrl", 0).unwrap_or(0.0).round() as u16;
            ui.label(
                RichText::new(format!("Mixer control source: {mix_ctl}"))
                    .size(13.5)
                    .color(TEXT_SECONDARY),
            );
        });
    });
}

/// Inputs on the left, outputs on the right, a cable for every connection. An output can merge several inputs.
fn patch_bay(ui: &mut Ui, view: &mut MidiViewState, snap: &DeviceSnapshot, backend: &BackendHandle, writes: bool) {
    const ROW: f32 = 30.0;
    const HEAD: f32 = 24.0;
    const NAME_W: f32 = 170.0;
    if !writes || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        view.pick = None;
    }
    let hint = match view.pick {
        Some(Jack { output: false, .. }) => "Now click or drop on an output. Esc cancels.",
        Some(_) => "Now click or drop on an input. Esc cancels.",
        None if writes => "Drag a name across to connect. Do the same again to disconnect, or right-click a name.",
        None => "Read-only. Click Read-only at the top right to change connections.",
    };
    ui.label(RichText::new(hint).size(13.0).color(if view.pick.is_some() { ACCENT_AMBER } else { TEXT_SECONDARY }));

    let count = |output: bool| if output { 8 } else { midi_routing::INPUTS.len() };
    let on = |(o, i): (usize, usize)| snap.get(midi_routing::PARAMS[3 + o], i as u16).unwrap_or(0.0) != 0.0;
    let set = |(o, i): (usize, usize), on: bool| {
        backend.send(BackendCmd::SetParam { name: midi_routing::PARAMS[3 + o].into(), index: i as u16, value: f32::from(on) });
    };
    let cables: Vec<(usize, usize)> = (0..count(true)).flat_map(|o| (0..count(false)).map(move |i| (o, i))).filter(|&c| on(c)).collect();

    let body = count(false) as f32 * ROW;
    let (canvas, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD + body), Sense::click_and_drag());
    let rect_of = |j: Jack| {
        let x = if j.output { canvas.max.x - NAME_W } else { canvas.min.x };
        let y = canvas.min.y + HEAD + body * (j.index as f32 + 0.5) / count(j.output) as f32;
        Rect::from_min_size(pos2(x, y - ROW / 2.0 + 1.0), vec2(NAME_W, ROW - 2.0))
    };
    let dot = |j: Jack| {
        let r = rect_of(j);
        pos2(if j.output { r.min.x + 11.0 } else { r.max.x - 11.0 }, r.center().y)
    };
    let jacks = || [false, true].into_iter().flat_map(|output| (0..count(output)).map(move |index| Jack { output, index }));
    let hit = |p: Pos2| jacks().find(|&j| rect_of(j).expand(1.0).contains(p));
    let pointer = ui.ctx().pointer_latest_pos().filter(|p| canvas.contains(*p) && ui.clip_rect().contains(*p));
    let hot = pointer.and_then(hit);

    if writes {
        let toggle = |a: Jack, b: Jack| {
            if let Some(cable) = join(a, b) {
                set(cable, !on(cable));
            }
        };
        if response.drag_started_by(egui::PointerButton::Primary) {
            view.pick = ui.input(|i| i.pointer.press_origin()).and_then(hit);
        }
        if response.drag_stopped() {
            if let (Some(a), Some(b)) = (view.pick.take(), hot) {
                toggle(a, b);
            }
        }
        if response.clicked() {
            match (view.pick.take(), hot) {
                (Some(a), Some(b)) => toggle(a, b),
                (None, spot) => view.pick = spot,
                _ => {}
            }
        }
    }
    let touches = |j: Jack, (o, i): (usize, usize)| j.index == if j.output { o } else { i };
    if let Some(j) = hot.filter(|_| response.secondary_clicked()) {
        view.menu = Some(j);
    }
    if hot.is_some() || response.context_menu_opened() {
        response.context_menu(|ui| {
            let Some(j) = view.menu else { return };
            ui.label(RichText::new(jack_name(j)).font(bold(15.0)));
            let mine: Vec<_> = cables.iter().copied().filter(|&c| touches(j, c)).collect();
            if ui.add_enabled(writes && !mine.is_empty(), egui::Button::new("Disconnect")).clicked() {
                for cable in mine {
                    set(cable, false);
                }
                ui.close_menu();
            }
        });
    }

    let painter = ui.painter_at(canvas);
    for (x, text) in [(canvas.min.x + 10.0, "Inputs"), (canvas.max.x - NAME_W + 24.0, "Outputs")] {
        painter.text(pos2(x, canvas.min.y + 10.0), Align2::LEFT_CENTER, text, bold(15.0), TEXT_SECONDARY);
    }
    for j in jacks() {
        let r = rect_of(j);
        let picked = view.pick == Some(j);
        painter.rect_filled(r, CornerRadius::same(3), if picked { CREAM } else if hot == Some(j) { BORDER_STRONG } else { BG_WIDGET });
        let at = pos2(r.min.x + if j.output { 24.0 } else { 10.0 }, r.center().y);
        painter.text(at, Align2::LEFT_CENTER, jack_name(j), FontId::proportional(15.0), if picked { INK } else { TEXT_PRIMARY });
        let radius = if hot == Some(j) { 5.5 } else { 4.5 };
        match cables.iter().find(|&&c| touches(j, c)) {
            Some(c) => painter.circle_filled(dot(j), radius, input_color(c.1)),
            None => painter.circle(dot(j), radius, INK, Stroke::new(1.0_f32, BORDER_STRONG)),
        };
    }
    let any_hot = hot.is_some_and(|j| cables.iter().any(|&c| touches(j, c)));
    for lit in [false, true] {
        for &c in cables.iter().filter(|&&c| lit == hot.is_some_and(|j| touches(j, c))) {
            let alpha = if lit { 1.0 } else if any_hot { 0.22 } else { 0.8 };
            let stroke = Stroke::new(if lit { 3.0_f32 } else { 2.0 }, input_color(c.1).gamma_multiply(alpha));
            cable(&painter, dot(Jack { output: false, index: c.1 }), dot(Jack { output: true, index: c.0 }), stroke);
        }
    }
    if let (Some(pick), Some(p)) = (view.pick, pointer) {
        let (a, b) = if pick.output { (p, dot(pick)) } else { (dot(pick), p) };
        cable(&painter, a, b, Stroke::new(3.0_f32, if pick.output { CREAM } else { input_color(pick.index) }));
    }
    if hot.is_some() && writes {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

#[derive(Default)]
pub struct MidiViewState {
    /// What was picked up, by a click or a drag, to connect to the other side.
    pick: Option<Jack>,
    /// What the open menu is about.
    menu: Option<Jack>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Jack {
    output: bool,
    index: usize,
}

/// The (output, input) that joining two jacks connects. None if both are on the same side.
fn join(a: Jack, b: Jack) -> Option<(usize, usize)> {
    match (a.output, b.output) {
        (true, false) => Some((a.index, b.index)),
        (false, true) => Some((b.index, a.index)),
        _ => None,
    }
}

fn jack_name(j: Jack) -> String {
    let name = if j.output { midi_routing::OUTPUTS[j.index] } else { midi_routing::INPUTS[j.index] };
    let name = name.replace("USB Device Jack", "Computer").replace("USB Computer", "Computer");
    name.replace("USB Host Jack", "USB host").replace("USB Host", "USB host").replace("DIN Clock", "DIN clock").replace("Mixer Control", "Mixer control")
}

fn input_color(i: usize) -> Color32 {
    match i {
        0 => ACCENT_AMBER,
        1..=4 => ACCENT_CYAN,
        5..=9 => ACCENT_GREEN,
        _ => ACCENT_RED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cables_join_an_input_and_an_output() {
        let (din_in, din_out) = (Jack { output: false, index: 0 }, Jack { output: true, index: 5 });
        assert_eq!(join(din_in, din_out), Some((5, 0)));
        assert_eq!(join(din_out, din_in), Some((5, 0)));
        assert_eq!(join(din_in, din_in), None);
        assert_eq!((jack_name(din_in), jack_name(din_out)), ("DIN 1".into(), "DIN 1".into()));
        // What the app calls an output is what it writes
        assert_eq!(midi_routing::PARAMS[3 + 5], "MidiSourceDinJack1");
    }
}

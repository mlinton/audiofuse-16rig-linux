//! Inputs & Outputs console: Front Preamps (with 48V confirmation), Rear Line Ins, Line/ADAT Outs.

use af16rig_proto::{meters, DeviceSnapshot, VuMeters};
use egui::{Align, Frame, ComboBox, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::theme::{
    column, panel_frame, strip_frame, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_RED, TEXT_DIM,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::mixer::orange_threshold_db;
use crate::views::PendingConfirm;
use crate::widgets::{format_db, rotary_knob, toggle_pill, vu_meter};

pub struct IoViewState {
    pub show_adat_outs: bool,
}

impl Default for IoViewState {
    fn default() -> Self {
        Self {
            show_adat_outs: false,
        }
    }
}

pub fn show(
    ui: &mut Ui,
    view: &mut IoViewState,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
    pending_confirm: &mut Option<PendingConfirm>,
) {
    let orange_db = orange_threshold_db(snap);
    ui.skip_ahead_auto_ids(200000);

    ScrollArea::vertical().id_salt("io_scroll").show(ui, |ui| {
        // 1. Front Panel Inputs (Combo 1-2 Mic/Line + Mini Jack 3-4)
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("FRONT PANEL INPUTS (COMBO 1–2 & MINI 3–4)").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            ui.horizontal_top(|ui| {
                for ch in 0..2u16 {
                    column(strip_frame(ch % 2 == 1), ui, 156.0, Align::Min, |ui| {
                        ui.label(RichText::new(format!("Front Combo {}", ch + 1)).strong());
                        let mut mic_gain = snap.get("InputGainFrontMic", ch).unwrap_or(0.0);
                        let mut line_gain = snap.get("InputGainComboFrontLine", ch).unwrap_or(0.0);
                        let p48 = snap.get("Act48VFrontMic", ch).unwrap_or(0.0) != 0.0;
                        let inst = snap.get("InstLineMode", ch).unwrap_or(0.0) != 0.0;
                        let pad = snap.get("ConsumerModeFrontMic", ch).unwrap_or(0.0) != 0.0;
                        let phase = snap.get("PhaseFrontMic", ch).unwrap_or(0.0) != 0.0;
                        let hpf = snap.get("HpfFrontMic", ch).unwrap_or(0.0) != 0.0;
                        let force_rear = snap.get("ForceRearInput", ch).unwrap_or(0.0) != 0.0;

                        ui.horizontal_top(|ui| {
                            column(Frame::NONE, ui, 60.0, Align::Center, |ui| {
                                if rotary_knob(ui, &mut mic_gain, 0.0, 55.0, 0.0, 34.0, false, ACCENT_BLUE, writes) {
                                    backend.send(BackendCmd::SetParam {
                                        name: "InputGainFrontMic".into(),
                                        index: ch,
                                        value: mic_gain.round(),
                                    });
                                }
                                ui.label(RichText::new(format!("Mic {} dB", mic_gain.round() as i32)).size(9.5).monospace());
                            });
                            column(Frame::NONE, ui, 60.0, Align::Center, |ui| {
                                if rotary_knob(ui, &mut line_gain, 0.0, 55.0, 0.0, 34.0, false, ACCENT_CYAN, writes) {
                                    backend.send(BackendCmd::SetParam {
                                        name: "InputGainComboFrontLine".into(),
                                        index: ch,
                                        value: line_gain.round(),
                                    });
                                }
                                ui.label(RichText::new(format!("Line {} dB", line_gain.round() as i32)).size(9.5).monospace());
                            });
                            let lin = vu.map(|m| meters::linear(m.analog_in()[ch as usize])).unwrap_or(0.0);
                            vu_meter(ui, Vec2::new(10.0, 48.0), lin, orange_db, false);
                        });

                        ui.horizontal(|ui| {
                            if toggle_pill(ui, "+48V", p48, ACCENT_RED, Vec2::new(42.0, 20.0), writes).clicked() {
                                let next = !p48;
                                if next {
                                    *pending_confirm = Some(PendingConfirm {
                                        title: format!("Enable +48V Phantom Power on Combo {}?", ch + 1),
                                        body: "Confirm that a condenser mic or +48V-safe device is connected before enabling phantom power.".into(),
                                        command: BackendCmd::SetParam {
                                            name: "Act48VFrontMic".into(),
                                            index: ch,
                                            value: 1.0,
                                        },
                                    });
                                } else {
                                    backend.send(BackendCmd::SetParam {
                                        name: "Act48VFrontMic".into(),
                                        index: ch,
                                        value: 0.0,
                                    });
                                }
                            }
                            if toggle_pill(ui, "INST", inst, ACCENT_AMBER, Vec2::new(42.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "InstLineMode".into(),
                                    index: ch,
                                    value: if inst { 0.0 } else { 1.0 },
                                });
                            }
                            if toggle_pill(ui, "PAD", pad, ACCENT_BLUE, Vec2::new(42.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "ConsumerModeFrontMic".into(),
                                    index: ch,
                                    value: if pad { 0.0 } else { 1.0 },
                                });
                            }
                        });
                        ui.horizontal(|ui| {
                            if toggle_pill(ui, "Ø", phase, ACCENT_BLUE, Vec2::new(34.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "PhaseFrontMic".into(),
                                    index: ch,
                                    value: if phase { 0.0 } else { 1.0 },
                                });
                            }
                            if toggle_pill(ui, "HPF", hpf, ACCENT_BLUE, Vec2::new(38.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "HpfFrontMic".into(),
                                    index: ch,
                                    value: if hpf { 0.0 } else { 1.0 },
                                });
                            }
                            if toggle_pill(ui, "REAR", force_rear, ACCENT_AMBER, Vec2::new(50.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "ForceRearInput".into(),
                                    index: ch,
                                    value: if force_rear { 0.0 } else { 1.0 },
                                });
                            }
                        });
                    });
                }

                // Mini-Jack Front Inputs 3-4
                for ch in 0..2u16 {
                    column(strip_frame(ch % 2 == 1), ui, 136.0, Align::Min, |ui| {
                        ui.label(RichText::new(format!("Front Mini {}", ch + 3)).strong());
                        let mut gain = snap.get("InputGainMiniFrontLine", ch).unwrap_or(0.0);
                        let pad = snap.get("ConsumerModeFrontLine", ch + 2).unwrap_or(0.0) != 0.0;
                        let phase = snap.get("PhaseFrontLine", ch + 2).unwrap_or(0.0) != 0.0;
                        let hpf = snap.get("HpfFrontLine", ch + 2).unwrap_or(0.0) != 0.0;
                        let force_rear = snap.get("ForceRearInput", ch + 2).unwrap_or(0.0) != 0.0;

                        ui.horizontal_top(|ui| {
                            column(Frame::NONE, ui, 60.0, Align::Center, |ui| {
                                if rotary_knob(ui, &mut gain, 0.0, 12.0, 0.0, 34.0, false, ACCENT_CYAN, writes) {
                                    backend.send(BackendCmd::SetParam {
                                        name: "InputGainMiniFrontLine".into(),
                                        index: ch,
                                        value: (gain * 10.0).round() / 10.0,
                                    });
                                }
                                ui.label(RichText::new(format_db(gain)).size(9.5).monospace());
                            });
                            let lin = vu.map(|m| meters::linear(m.analog_in()[(ch + 2) as usize])).unwrap_or(0.0);
                            vu_meter(ui, Vec2::new(10.0, 48.0), lin, orange_db, false);
                        });
                        ui.horizontal(|ui| {
                            if toggle_pill(ui, "PAD", pad, ACCENT_BLUE, Vec2::new(36.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "ConsumerModeFrontLine".into(),
                                    index: ch + 2,
                                    value: if pad { 0.0 } else { 1.0 },
                                });
                            }
                            if toggle_pill(ui, "Ø", phase, ACCENT_BLUE, Vec2::new(26.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "PhaseFrontLine".into(),
                                    index: ch + 2,
                                    value: if phase { 0.0 } else { 1.0 },
                                });
                            }
                            if toggle_pill(ui, "HPF", hpf, ACCENT_BLUE, Vec2::new(34.0, 20.0), writes).clicked() {
                                backend.send(BackendCmd::SetParam {
                                    name: "HpfFrontLine".into(),
                                    index: ch + 2,
                                    value: if hpf { 0.0 } else { 1.0 },
                                });
                            }
                        });
                        if toggle_pill(ui, "FORCE REAR", force_rear, ACCENT_AMBER, Vec2::new(104.0, 20.0), writes).clicked() {
                            backend.send(BackendCmd::SetParam {
                                name: "ForceRearInput".into(),
                                index: ch + 2,
                                value: if force_rear { 0.0 } else { 1.0 },
                            });
                        }
                    });
                }

                // Front Output & Ground Lift
                column(strip_frame(false), ui, 170.0, Align::Min, |ui| {
                    ui.label(RichText::new("Front Out 3–4 & Phones").strong());
                    let front_mode = snap.get("FrontOutputMode", 0).unwrap_or(0.0).round() as u32;
                    let front_labels = ["LINE", "REAMP", "DIRECT THRU", "ALT PHONES"];
                    let mut cur_mode = front_mode.min(3);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Mode:").size(10.5).color(TEXT_SECONDARY));
                        ComboBox::from_id_salt("front_out_mode")
                            .width(96.0)
                            .selected_text(front_labels[cur_mode as usize])
                            .show_ui(ui, |ui| {
                                for (i, lbl) in front_labels.iter().enumerate() {
                                    if ui.add_enabled(writes, egui::SelectableLabel::new(cur_mode == i as u32, *lbl)).clicked() {
                                        cur_mode = i as u32;
                                        backend.send(BackendCmd::SetParam {
                                            name: "FrontOutputMode".into(),
                                            index: 0,
                                            value: i as f32,
                                        });
                                    }
                                }
                            });
                    });
                    let gl = snap.get("GroundLiftOutputs", 0).unwrap_or(0.0) != 0.0;
                    if toggle_pill(ui, if gl { "GROUND LIFT: ON" } else { "GROUND LIFT: OFF" }, gl, ACCENT_AMBER, Vec2::new(152.0, 22.0), writes).clicked() {
                        backend.send(BackendCmd::SetParam {
                            name: "GroundLiftOutputs".into(),
                            index: 0,
                            value: if gl { 0.0 } else { 1.0 },
                        });
                    }
                    let ph_imp = snap.get("DimValPhones", 0).unwrap_or(0.0).round() as u32;
                    let imp_labels = ["> 150 Ω", "50–150 Ω", "< 50 Ω"];
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Phones:").size(10.5).color(TEXT_SECONDARY));
                        ComboBox::from_id_salt("phones_imp")
                            .width(86.0)
                            .selected_text(imp_labels[(ph_imp as usize).min(2)])
                            .show_ui(ui, |ui| {
                                for (i, lbl) in imp_labels.iter().enumerate() {
                                    if ui.add_enabled(writes, egui::SelectableLabel::new(ph_imp == i as u32, *lbl)).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: "DimValPhones".into(),
                                            index: 0,
                                            value: i as f32,
                                        });
                                    }
                                }
                            });
                    });
                    // TrimPhones is read-only / unproven per af16rig-proto
                    let trim_ph = snap.get("TrimPhones", 0).unwrap_or(0.0);
                    ui.label(
                        RichText::new(format!("Phones Trim (ro): {}", format_db(trim_ph)))
                            .size(9.5)
                            .color(TEXT_DIM),
                    );
                });
            });
        });

        ui.add_space(6.0);

        // 2. Rear Analog Inputs 1-16
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("REAR ANALOG INPUTS 1–16").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            ScrollArea::horizontal().id_salt("rear_in_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for ch in 0..16u16 {
                        strip_frame(ch % 2 == 1).show(ui, |ui| {
                            ui.set_width(72.0);
                            ui.vertical_centered(|ui| {
                                let name = snap.string(&format!("AnalogInName{}", ch + 1)).unwrap_or_default();
                                let title = if name.trim().is_empty() {
                                    format!("In {}", ch + 1)
                                } else {
                                    name
                                };
                                ui.label(RichText::new(title).size(10.5).strong().color(TEXT_PRIMARY));
                                let mut gain = snap.get("InputGainBackLine", ch).unwrap_or(0.0);
                                if rotary_knob(ui, &mut gain, 0.0, 12.0, 0.0, 30.0, false, ACCENT_BLUE, writes) {
                                    backend.send(BackendCmd::SetParam {
                                        name: "InputGainBackLine".into(),
                                        index: ch,
                                        value: (gain * 10.0).round() / 10.0,
                                    });
                                }
                                ui.label(RichText::new(format_db(gain)).monospace().size(9.5));

                                let pad = snap.get("ConsumerModeBackLine", ch).unwrap_or(0.0) != 0.0;
                                let phase = snap.get("PhaseBackLine", ch).unwrap_or(0.0) != 0.0;
                                let hpf = snap.get("HpfBackLine", ch).unwrap_or(0.0) != 0.0;
                                if toggle_pill(ui, "PAD", pad, ACCENT_BLUE, Vec2::new(56.0, 18.0), writes).clicked() {
                                    backend.send(BackendCmd::SetParam {
                                        name: "ConsumerModeBackLine".into(),
                                        index: ch,
                                        value: if pad { 0.0 } else { 1.0 },
                                    });
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    if toggle_pill(ui, "Ø", phase, ACCENT_BLUE, Vec2::new(27.0, 18.0), writes).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: "PhaseBackLine".into(),
                                            index: ch,
                                            value: if phase { 0.0 } else { 1.0 },
                                        });
                                    }
                                    if toggle_pill(ui, "HPF", hpf, ACCENT_BLUE, Vec2::new(27.0, 18.0), writes).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: "HpfBackLine".into(),
                                            index: ch,
                                            value: if hpf { 0.0 } else { 1.0 },
                                        });
                                    }
                                });
                                if ch % 2 == 0 {
                                    let pair = ch / 2;
                                    let linked = snap.get("InputLinkBack", ch).unwrap_or(0.0) != 0.0;
                                    if toggle_pill(ui, "LINK", linked, ACCENT_CYAN, Vec2::new(56.0, 17.0), writes).clicked() {
                                        backend.send(BackendCmd::SetLink {
                                            name: "InputLinkBack".into(),
                                            pair,
                                            on: !linked,
                                        });
                                    }
                                } else {
                                    ui.add_space(19.0);
                                }
                            });
                        });
                    }
                });
            });
        });

        ui.add_space(6.0);

        // 3. Rear Analog Outputs (Line 3-10) & ADAT Outputs 1-16
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("OUTPUT GAINS").strong().color(ACCENT_BLUE));
                ui.separator();
                ui.selectable_value(&mut view.show_adat_outs, false, "Analog Line 3–10");
                ui.selectable_value(&mut view.show_adat_outs, true, "ADAT Outputs 1–16");
            });
            ui.add_space(4.0);

            ScrollArea::horizontal().id_salt("outs_scroll").show(ui, |ui| {
                ui.skip_ahead_auto_ids(1000 * usize::from(view.show_adat_outs));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if !view.show_adat_outs {
                        for out in 0..8u16 {
                            strip_frame(out % 2 == 1).show(ui, |ui| {
                                ui.set_width(78.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new(format!("Line {}", out + 3)).strong().size(10.5));
                                    let mut gain = snap.get("OutputGain", out).unwrap_or(-30.0);
                                    let mut v = if gain.is_infinite() { -60.0 } else { gain };
                                    if rotary_knob(ui, &mut v, -60.0, 0.0, -30.0, 32.0, false, ACCENT_CYAN, writes) {
                                        gain = if v <= -59.5 { f32::NEG_INFINITY } else { (v * 10.0).round() / 10.0 };
                                        backend.send(BackendCmd::SetParam {
                                            name: "OutputGain".into(),
                                            index: out,
                                            value: gain,
                                        });
                                    }
                                    ui.label(RichText::new(format_db(gain)).monospace().size(9.5));
                                    let lin = vu.map(|m| meters::linear(m.analog_out()[out as usize])).unwrap_or(0.0);
                                    vu_meter(ui, Vec2::new(10.0, 44.0), lin, orange_db, false);
                                    if out % 2 == 0 {
                                        let pair = out / 2;
                                        let linked = snap.get("OutputLink", out).unwrap_or(0.0) != 0.0;
                                        if toggle_pill(ui, "LINK", linked, ACCENT_CYAN, Vec2::new(56.0, 17.0), writes).clicked() {
                                            backend.send(BackendCmd::SetLink {
                                                name: "OutputLink".into(),
                                                pair,
                                                on: !linked,
                                            });
                                        }
                                    }
                                });
                            });
                        }
                    } else {
                        for out in 0..16u16 {
                            strip_frame(out % 2 == 1).show(ui, |ui| {
                                ui.set_width(68.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new(format!("ADAT {}", out + 1)).strong().size(10.0));
                                    let mut gain = snap.get("AdatOutputGain", out).unwrap_or(-30.0);
                                    let mut v = if gain.is_infinite() { -60.0 } else { gain };
                                    if rotary_knob(ui, &mut v, -60.0, 0.0, -30.0, 28.0, false, ACCENT_CYAN, writes) {
                                        gain = if v <= -59.5 { f32::NEG_INFINITY } else { (v * 10.0).round() / 10.0 };
                                        backend.send(BackendCmd::SetParam {
                                            name: "AdatOutputGain".into(),
                                            index: out,
                                            value: gain,
                                        });
                                    }
                                    ui.label(RichText::new(format_db(gain)).monospace().size(9.0));
                                    let lin = vu.map(|m| meters::linear(m.adat_out()[out as usize])).unwrap_or(0.0);
                                    vu_meter(ui, Vec2::new(10.0, 40.0), lin, orange_db, false);
                                });
                            });
                        }
                    }
                });
            });
        });
    });
}

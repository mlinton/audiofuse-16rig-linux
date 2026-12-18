//! MIDI Routing Matrix, DIN Clock mode, USB Host status, and activity bits.

use af16rig_proto::DeviceSnapshot;
use af16rig_sys::midi_routing;
use egui::{ComboBox, Grid, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::theme::{
    panel_frame, ACCENT_BLUE, ACCENT_GREEN, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::widgets::toggle_pill;

pub fn show(
    ui: &mut Ui,
    snap: &DeviceSnapshot,
    backend: &BackendHandle,
    writes: bool,
) {
    ScrollArea::vertical().id_salt("midi_scroll").show(ui, |ui| {
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("MIDI SETTINGS & USB HOST").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let pref = snap.get("MidiPreferredMode", 0).unwrap_or(0.0).round() as u32;
                let pref_labels = ["Standalone", "Hosted"];
                ui.label(RichText::new("Preferred Mode:").color(TEXT_SECONDARY));
                ComboBox::from_id_salt("midi_pref_mode")
                    .selected_text(pref_labels[(pref as usize).min(1)])
                    .show_ui(ui, |ui| {
                        for (i, lbl) in pref_labels.iter().enumerate() {
                            if ui
                                .add_enabled(writes, egui::SelectableLabel::new(pref == i as u32, *lbl))
                                .clicked()
                            {
                                backend.send(BackendCmd::SetParam {
                                    name: "MidiPreferredMode".into(),
                                    index: 0,
                                    value: i as f32,
                                });
                            }
                        }
                    });

                ui.separator();

                let din_clk = snap.get("MidiDinClockMode", 0).unwrap_or(0.0).round() as u32;
                let din_labels = ["4 PPQN", "24 PPQN", "48 PPQN", "Korg"];
                ui.label(RichText::new("DIN Clock:").color(TEXT_SECONDARY));
                ComboBox::from_id_salt("midi_din_clock")
                    .selected_text(din_labels[(din_clk as usize).min(3)])
                    .show_ui(ui, |ui| {
                        for (i, lbl) in din_labels.iter().enumerate() {
                            if ui
                                .add_enabled(writes, egui::SelectableLabel::new(din_clk == i as u32, *lbl))
                                .clicked()
                            {
                                backend.send(BackendCmd::SetParam {
                                    name: "MidiDinClockMode".into(),
                                    index: 0,
                                    value: i as f32,
                                });
                            }
                        }
                    });

                ui.separator();

                let host_status = snap.get("MidiUsbHostStatus", 0).unwrap_or(0.0).round() as u32;
                let host_status_str = match host_status {
                    1 => "Connected",
                    2 => "Not Supported",
                    _ => "Disconnected",
                };
                let host_name = snap.string("MidiUsbHostName").unwrap_or_default();
                let host_mfr = snap.string("MidiUsbHostManufacturer").unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "USB Host: {host_status_str} {}{}",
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

            let act_raw = snap.get("MidiActivity", 0).unwrap_or(0.0).round() as u16;
            let active_bits = midi_routing::decode_activity(act_raw);
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Raw MIDI Activity bits: {:#06x} (active indices: {:?})",
                    act_raw, active_bits
                ))
                .size(10.5)
                .monospace()
                .color(TEXT_DIM),
            );
        });

        ui.add_space(6.0);

        panel_frame().show(ui, |ui| {
            ui.label(
                RichText::new("MIDI ROUTING MATRIX (Outputs ← Inputs)")
                    .strong()
                    .color(ACCENT_BLUE),
            );
            ui.add_space(4.0);

            ScrollArea::horizontal().id_salt("midi_matrix_h").show(ui, |ui| {
                Grid::new("midi_grid")
                    .striped(true)
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Output \\ Input").strong().color(TEXT_SECONDARY));
                        for inp in midi_routing::INPUTS {
                            ui.label(RichText::new(inp).size(10.0).strong().color(TEXT_PRIMARY));
                        }
                        ui.end_row();

                        // Outputs 0..8 correspond to bitfield params 8..15 (midi_routing::PARAMS[3..11])
                        for out_idx in 0..8usize {
                            let param_name = midi_routing::PARAMS[3 + out_idx];
                            ui.label(
                                RichText::new(midi_routing::OUTPUTS[out_idx])
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            for inp_idx in 0..midi_routing::INPUTS.len() {
                                let on = snap.get(param_name, inp_idx as u16).unwrap_or(0.0) != 0.0;
                                if toggle_pill(
                                    ui,
                                    if on { "●" } else { "·" },
                                    on,
                                    ACCENT_BLUE,
                                    Vec2::new(36.0, 22.0),
                                    writes,
                                )
                                .clicked()
                                {
                                    backend.send(BackendCmd::SetParam {
                                        name: param_name.into(),
                                        index: inp_idx as u16,
                                        value: if on { 0.0 } else { 1.0 },
                                    });
                                }
                            }
                            ui.end_row();
                        }
                    });
            });

            ui.add_space(6.0);
            let mix_ctl = snap.get("MidiSourceAfssMixerCtrl", 0).unwrap_or(0.0).round() as u16;
            ui.label(
                RichText::new(format!("AFSS Mixer Control source (raw): {mix_ctl}"))
                    .size(11.0)
                    .color(TEXT_SECONDARY),
            );
        });
    });
}

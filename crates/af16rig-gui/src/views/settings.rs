//! ALSA Clock & Streams, Hardware Clock/SMUX, Presets 1-8 Manager (with Load/Save confirmations), and Globals.

use af16rig_proto::DeviceSnapshot;
use af16rig_sys::alsa::{AlsaSnapshot, ClockSource};
use egui::{ComboBox, Grid, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::theme::{
    panel_frame, ACCENT_AMBER, ACCENT_BLUE, ACCENT_GREEN, ACCENT_RED, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::PendingConfirm;
use crate::widgets::toggle_pill;

pub struct SettingsViewState {
    pub device_name_draft: String,
    pub preset_drafts: [String; 8],
    pub initialized_from_snap: bool,
}

impl Default for SettingsViewState {
    fn default() -> Self {
        Self {
            device_name_draft: String::new(),
            preset_drafts: std::array::from_fn(|i| format!("Preset {}", i + 1)),
            initialized_from_snap: false,
        }
    }
}

pub fn show(
    ui: &mut Ui,
    view: &mut SettingsViewState,
    snap: Option<&DeviceSnapshot>,
    alsa: Option<&AlsaSnapshot>,
    alsa_err: Option<&str>,
    backend: &BackendHandle,
    writes: bool,
    pending_confirm: &mut Option<PendingConfirm>,
) {
    if let Some(s) = snap {
        if !view.initialized_from_snap {
            view.device_name_draft = s.string("DeviceName").unwrap_or_default();
            for slot in 1..=8usize {
                view.preset_drafts[slot - 1] =
                    s.string(&format!("PresetName{slot}")).unwrap_or_default();
            }
            view.initialized_from_snap = true;
        }
    }

    ScrollArea::vertical().id_salt("settings_scroll").show(ui, |ui| {
        // 1. ALSA UAC2 Clock & Streams
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("LINUX ALSA UAC2 CLOCK & AUDIO STREAMS").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            if let Some(a) = alsa {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("ALSA Audio Card: {}", a.card)).strong());
                    ui.label(RichText::new(format!("MIDI Cards: {:?}", a.midi_cards)).color(TEXT_SECONDARY));
                    ui.separator();
                    ui.label(RichText::new("Active Clock:").color(TEXT_SECONDARY));
                    for src in [ClockSource::Internal, ClockSource::Adat, ClockSource::Word] {
                        // ALSA reports every clock as valid; only the rig knows.
                        let valid = snap.is_some_and(|s| s.get("ClockSrcValidity", src.validity_index()).is_ok_and(|v| v == 1.0));
                        let is_cur = a.clock == src;
                        let lbl = format!(
                            "{}{}",
                            src.to_string().to_uppercase(),
                            if valid { "" } else { " (NO LOCK)" }
                        );
                        if toggle_pill(
                            ui,
                            &lbl,
                            is_cur,
                            if valid { ACCENT_GREEN } else { ACCENT_RED },
                            Vec2::new(112.0, 24.0),
                            is_cur || (writes && valid),
                        )
                        .clicked()
                            && !is_cur
                        {
                            *pending_confirm = Some(PendingConfirm {
                                title: format!("Switch ALSA Clock to {}?", src.to_string().to_uppercase()),
                                body: "Switching the hardware clock source may momentarily interrupt active audio streams.".into(),
                                command: BackendCmd::SetClock(src),
                            });
                        }
                    }
                });
                ui.add_space(4.0);
                for (dir, st) in &a.streams {
                    let hz = st.hz.map(|h| format!("{h} Hz")).unwrap_or_else(|| "—".into());
                    let ch = st
                        .hz
                        .and_then(|h| st.channels_by_hz.get(&h))
                        .map(|c| format!("{c} ch"))
                        .unwrap_or_else(|| "—".into());
                    ui.label(
                        RichText::new(format!("  {dir:<10} {:<10} {hz:<10} {ch}", st.status))
                            .monospace()
                            .color(TEXT_PRIMARY),
                    );
                }
            } else {
                ui.label(
                    RichText::new(alsa_err.unwrap_or("ALSA device not detected"))
                        .color(ACCENT_AMBER),
                );
            }
        });

        ui.add_space(6.0);

        let Some(snap) = snap else {
            panel_frame().show(ui, |ui| {
                ui.label(RichText::new("Connect to AF16Rig USB (or switch to Mock mode) to view hardware settings and presets.").color(TEXT_SECONDARY));
            });
            return;
        };

        // 2. Presets 1-8 Manager
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("HARDWARE PRESETS (SLOTS 1–8)").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            let cur_slot = snap.get("CurrentPreset", 0).unwrap_or(0.0).round() as u16;
            Grid::new("presets_grid")
                .num_columns(5)
                .striped(true)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    for slot in 1..=8u16 {
                        let is_cur = slot == cur_slot;
                        ui.label(
                            RichText::new(if is_cur {
                                format!("● Slot {slot}")
                            } else {
                                format!("  Slot {slot}")
                            })
                            .strong()
                            .color(if is_cur { ACCENT_GREEN } else { TEXT_PRIMARY }),
                        );

                        let draft = &mut view.preset_drafts[(slot - 1) as usize];
                        ui.add_enabled_ui(writes, |ui| {
                            let edit = egui::TextEdit::singleline(draft).char_limit(11);
                            ui.add_sized([110.0, 20.0], edit);
                        });

                        if ui.add_enabled(writes, egui::Button::new("Rename")).clicked() {
                            backend.send(BackendCmd::SetString {
                                name: format!("PresetName{slot}"),
                                value: draft.clone(),
                            });
                        }

                        if ui.add_enabled(writes, egui::Button::new("Load")).clicked() {
                            *pending_confirm = Some(PendingConfirm {
                                title: format!("Load Preset {slot} ({})?", draft),
                                body: "Loading a preset replaces the live mixer, routing, and I/O state on the AudioFuse 16Rig.".into(),
                                command: BackendCmd::LoadPreset(slot),
                            });
                        }

                        if ui.add_enabled(writes, egui::Button::new("Save")).clicked() {
                            *pending_confirm = Some(PendingConfirm {
                                title: format!("Overwrite Preset Slot {slot} ({})?", draft),
                                body: "This will overwrite the stored preset on the AudioFuse 16Rig with the current live state.".into(),
                                command: BackendCmd::SavePreset(slot),
                            });
                        }
                        ui.end_row();
                    }
                });
        });

        ui.add_space(6.0);

        // 3. Hardware Clock, Word Clock, Monitoring & Global Preferences
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("DIGITAL I/O, METERS & GLOBAL PREFERENCES").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            Grid::new("globals_grid")
                .num_columns(2)
                .spacing([16.0, 8.0])
                .show(ui, |ui| {
                    // Word Clock Impedance
                    ui.label("Word Clock Termination:");
                    let wimp = snap.get("ImpedanceWordClock", 0).unwrap_or(0.0).round() as u32;
                    let wimp_lbls = ["75 Ohm", "Hi-Z"];
                    ComboBox::from_id_salt("wclk_imp")
                        .selected_text(wimp_lbls[(wimp as usize).min(1)])
                        .show_ui(ui, |ui| {
                            for (i, l) in wimp_lbls.iter().enumerate() {
                                if ui.add_enabled(writes, egui::SelectableLabel::new(wimp == i as u32, *l)).clicked() {
                                    backend.send(BackendCmd::SetParam { name: "ImpedanceWordClock".into(), index: 0, value: i as f32 });
                                }
                            }
                        });
                    ui.end_row();

                    // Word Clock Pass-Thru
                    ui.label("Word Clock Pass-Thru:");
                    let wpt = snap.get("PassThruWordClock", 0).unwrap_or(0.0) != 0.0;
                    if toggle_pill(ui, if wpt { "Pass-Thru" } else { "Disabled" }, wpt, ACCENT_BLUE, Vec2::new(96.0, 22.0), writes).clicked() {
                        backend.send(BackendCmd::SetParam { name: "PassThruWordClock".into(), index: 0, value: if wpt { 0.0 } else { 1.0 } });
                    }
                    ui.end_row();

                    // Force Double SMUX
                    ui.label("ADAT SMUX Mode:");
                    let smux = snap.get("ForceDoubleSmux", 0).unwrap_or(0.0) != 0.0;
                    if toggle_pill(ui, if smux { "Force SMUX" } else { "Normal" }, smux, ACCENT_AMBER, Vec2::new(96.0, 22.0), writes).clicked() {
                        backend.send(BackendCmd::SetParam { name: "ForceDoubleSmux".into(), index: 0, value: if smux { 0.0 } else { 1.0 } });
                    }
                    ui.end_row();

                    // Peakmeter Orange Threshold
                    ui.label("Peak Meter Orange Threshold:");
                    let orange = snap.get("PeakmeterOrangeThreshold", 0).unwrap_or(1.0).round() as u32;
                    let orange_lbls = ["-1 dBFS", "-3 dBFS", "-6 dBFS", "-9 dBFS", "-12 dBFS"];
                    ComboBox::from_id_salt("orange_thresh")
                        .selected_text(orange_lbls[(orange as usize).min(4)])
                        .show_ui(ui, |ui| {
                            for (i, l) in orange_lbls.iter().enumerate() {
                                if ui.add_enabled(writes, egui::SelectableLabel::new(orange == i as u32, *l)).clicked() {
                                    backend.send(BackendCmd::SetParam { name: "PeakmeterOrangeThreshold".into(), index: 0, value: i as f32 });
                                }
                            }
                        });
                    ui.end_row();

                    // Clipping Reset
                    ui.label("Clipping Indicator Reset:");
                    let clip_rst = snap.get("ClippingReset", 0).unwrap_or(0.0).round() as u32;
                    let clip_lbls = ["1.5 sec", "3 sec", "Infinite"];
                    ComboBox::from_id_salt("clip_reset")
                        .selected_text(clip_lbls[(clip_rst as usize).min(2)])
                        .show_ui(ui, |ui| {
                            for (i, l) in clip_lbls.iter().enumerate() {
                                if ui.add_enabled(writes, egui::SelectableLabel::new(clip_rst == i as u32, *l)).clicked() {
                                    backend.send(BackendCmd::SetParam { name: "ClippingReset".into(), index: 0, value: i as f32 });
                                }
                            }
                        });
                    ui.end_row();

                    // Dim Value Speakers
                    ui.label("Speaker Dim Attenuation:");
                    let dim_v = snap.get("DimValSpeakers", 0).unwrap_or(0.0).round() as u32;
                    let dim_lbls = ["-10 dB", "-20 dB"];
                    ComboBox::from_id_salt("dim_val")
                        .selected_text(dim_lbls[(dim_v as usize).min(1)])
                        .show_ui(ui, |ui| {
                            for (i, l) in dim_lbls.iter().enumerate() {
                                if ui.add_enabled(writes, egui::SelectableLabel::new(dim_v == i as u32, *l)).clicked() {
                                    backend.send(BackendCmd::SetParam { name: "DimValSpeakers".into(), index: 0, value: i as f32 });
                                }
                            }
                        });
                    ui.end_row();

                    // Mute Button Mode
                    ui.label("Mute Button Mode:");
                    let mbm = snap.get("MuteButtonMode", 0).unwrap_or(0.0).round() as u32;
                    let mbm_lbls = ["Monitoring Only", "All Outputs"];
                    ComboBox::from_id_salt("mute_btn_mode")
                        .selected_text(mbm_lbls[(mbm as usize).min(1)])
                        .show_ui(ui, |ui| {
                            for (i, l) in mbm_lbls.iter().enumerate() {
                                if ui.add_enabled(writes, egui::SelectableLabel::new(mbm == i as u32, *l)).clicked() {
                                    backend.send(BackendCmd::SetParam { name: "MuteButtonMode".into(), index: 0, value: i as f32 });
                                }
                            }
                        });
                    ui.end_row();

                    // After Power Cut
                    ui.label("After Power Cut:");
                    let apc = snap.get("AfterPowerCut", 0).unwrap_or(0.0).round() as u32;
                    let apc_lbls = ["Stay Off", "Auto-Restart"];
                    ComboBox::from_id_salt("after_power")
                        .selected_text(apc_lbls[(apc as usize).min(1)])
                        .show_ui(ui, |ui| {
                            for (i, l) in apc_lbls.iter().enumerate() {
                                if ui.add_enabled(writes, egui::SelectableLabel::new(apc == i as u32, *l)).clicked() {
                                    backend.send(BackendCmd::SetParam { name: "AfterPowerCut".into(), index: 0, value: i as f32 });
                                }
                            }
                        });
                    ui.end_row();

                    // Device Name
                    ui.label("Device Name (max 11 ASCII):");
                    ui.horizontal(|ui| {
                        ui.add_enabled(
                            writes,
                            egui::TextEdit::singleline(&mut view.device_name_draft)
                                .char_limit(11)
                                .desired_width(140.0),
                        );
                        if ui.add_enabled(writes, egui::Button::new("Save Name")).clicked() {
                            backend.send(BackendCmd::SetString {
                                name: "DeviceName".into(),
                                value: view.device_name_draft.clone(),
                            });
                        }
                    });
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.separator();
            let fw0 = snap.get("FwVersion", 0).unwrap_or(0.0) as u16;
            let fw1 = snap.get("FwVersion", 1).unwrap_or(0.0) as u16;
            let fw2 = snap.get("FwVersion", 2).unwrap_or(0.0) as u16;
            let afw = snap.get("AudioFwVersion", 0).unwrap_or(0.0) as u16;
            let hw = snap.get("HwVersion", 0).unwrap_or(0.0) as u16;
            let sn = snap.string("SerialNumber").unwrap_or_default();
            ui.label(
                RichText::new(format!(
                    "Device Info: S/N {sn} | STM32 FW {fw0}.{fw1}.{fw2} | XMOS Audio FW {afw} | HW Rev {hw}"
                ))
                .monospace()
                .size(11.0)
                .color(TEXT_DIM),
            );
        });
    });
}

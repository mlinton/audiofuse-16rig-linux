//! 16-Channel Immersive Monitoring view.
//! Channel destinations are shown read-only: their numbering is unproven, except 240 = none.

use af16rig_proto::{meters, DeviceSnapshot, VuMeters};
use egui::{Align, Frame, ComboBox, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::theme::{
    column, panel_frame, strip_frame, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_RED, TEXT_DIM,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::mixer::orange_threshold_db;
use crate::widgets::{format_db, rotary_knob, toggle_pill, vu_meter};

const SPEAKER_TYPES: [&str; 9] = [
    "Off",
    "Left",
    "Left (Wide)",
    "Right",
    "Right (Wide)",
    "Center",
    "LFE / Sub",
    "Surround",
    "Height",
];

const BM_MODES: [&str; 3] = ["Off", "-12 dB/Oct", "-24 dB/Oct"];
const LFE_CUTOFFS: [&str; 7] = [
    "Off (bypass)",
    "80 Hz",
    "90 Hz",
    "100 Hz",
    "110 Hz",
    "120 Hz",
    "130 Hz",
];

pub fn show(
    ui: &mut Ui,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
) {
    let orange_db = orange_threshold_db(snap);
    ui.skip_ahead_auto_ids(300000);

    ScrollArea::vertical().id_salt("immersive_scroll").show(ui, |ui| {
        // Master Immersive Controls
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("IMMERSIVE MONITORING MASTER").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            ui.horizontal_top(|ui| {
                let mut imm_lvl = snap.get("ImmersiveSpeakersLevel", 0).unwrap_or(-30.0);
                let mut v = if imm_lvl.is_infinite() { -90.0 } else { imm_lvl };
                column(Frame::NONE, ui, 100.0, Align::Center, |ui| {
                    if rotary_knob(ui, &mut v, -90.0, 0.0, -30.0, 44.0, false, ACCENT_BLUE, writes) {
                        imm_lvl = (v * 10.0).round() / 10.0;
                        backend.send(BackendCmd::SetParam {
                            name: "ImmersiveSpeakersLevel".into(),
                            index: 0,
                            value: imm_lvl,
                        });
                    }
                    ui.label(RichText::new(format!("Level {}", format_db(imm_lvl))).size(10.0).monospace());
                });

                let mut bm_lvl = snap.get("BassManagementMixLevel", 0).unwrap_or(0.0);
                let mut bv = if bm_lvl.is_infinite() { -20.0 } else { bm_lvl };
                column(Frame::NONE, ui, 100.0, Align::Center, |ui| {
                    if rotary_knob(ui, &mut bv, -20.0, 0.0, 0.0, 44.0, false, ACCENT_CYAN, writes) {
                        bm_lvl = (bv * 10.0).round() / 10.0;
                        backend.send(BackendCmd::SetParam {
                            name: "BassManagementMixLevel".into(),
                            index: 0,
                            value: bm_lvl,
                        });
                    }
                    ui.label(RichText::new(format!("BM Mix {}", format_db(bm_lvl))).size(10.0).monospace());
                });

                ui.add_space(12.0);

                ui.vertical(|ui| {
                    let muted = snap.get("ImmersiveMuteSpeakers", 0).unwrap_or(0.0) != 0.0;
                    if toggle_pill(ui, if muted { "IMMERSIVE MUTE: ON" } else { "IMMERSIVE MUTE" }, muted, ACCENT_RED, Vec2::new(140.0, 22.0), writes).clicked() {
                        backend.send(BackendCmd::SetParam {
                            name: "ImmersiveMuteSpeakers".into(),
                            index: 0,
                            value: if muted { 0.0 } else { 1.0 },
                        });
                    }

                    let lfe = snap.get("ImmersiveLfeCutoffFrequency", 0).unwrap_or(0.0).round() as u32;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("LFE Cutoff:").color(TEXT_SECONDARY));
                        ComboBox::from_id_salt("imm_lfe_cutoff")
                            .selected_text(LFE_CUTOFFS[(lfe as usize).min(6)])
                            .show_ui(ui, |ui| {
                                for (i, lbl) in LFE_CUTOFFS.iter().enumerate() {
                                    if ui.add_enabled(writes, egui::SelectableLabel::new(lfe == i as u32, *lbl)).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: "ImmersiveLfeCutoffFrequency".into(),
                                            index: 0,
                                            value: i as f32,
                                        });
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("A/V Sync:").size(11.0).color(TEXT_SECONDARY));
                        // Bit 4 of ImmersiveControls switches the A/V delay in.
                        let on = snap.get("ImmersiveControls", 4).unwrap_or(0.0) != 0.0;
                        if toggle_pill(ui, "ON", on, ACCENT_CYAN, Vec2::new(34.0, 18.0), writes).clicked() {
                            backend.send(BackendCmd::SetParam {
                                name: "ImmersiveControls".into(),
                                index: 4,
                                value: f32::from(!on),
                            });
                        }
                        drag_param(ui, snap, backend, writes, ("ImmersiveAvDelay", 0), 0.0..=20.0, " ms", 1);
                    });
                });
            });
        });

        ui.add_space(6.0);

        // 16 Immersive Channels
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new("IMMERSIVE CHANNELS 1–16").strong().color(ACCENT_BLUE));
            ui.add_space(4.0);
            ScrollArea::horizontal().id_salt("imm_ch_scroll").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    for ch in 0..16u16 {
                        strip_frame(ch % 2 == 1).show(ui, |ui| {
                            ui.set_width(110.0);
                            ui.vertical_centered(|ui| {
                                let name = snap.string(&format!("ImmersiveChannelName{}", ch + 1)).unwrap_or_default();
                                let title = if name.trim().is_empty() {
                                    format!("Ch {}", ch + 1)
                                } else {
                                    name
                                };
                                ui.label(RichText::new(title).strong().color(TEXT_PRIMARY));

                                let spk_type = snap.get("ImmersiveChannelType", ch).unwrap_or(0.0).round() as u32;
                                ComboBox::from_id_salt(("imm_type", ch))
                                    .width(98.0)
                                    .selected_text(SPEAKER_TYPES[(spk_type as usize).min(8)])
                                    .show_ui(ui, |ui| {
                                        for (i, lbl) in SPEAKER_TYPES.iter().enumerate() {
                                            if ui.add_enabled(writes, egui::SelectableLabel::new(spk_type == i as u32, *lbl)).clicked() {
                                                backend.send(BackendCmd::SetParam {
                                                    name: "ImmersiveChannelType".into(),
                                                    index: ch,
                                                    value: i as f32,
                                                });
                                            }
                                        }
                                    });

                                let mut trim = snap.get("ImmersiveChannelTrim", ch).unwrap_or(0.0);
                                ui.horizontal(|ui| {
                                    if rotary_knob(ui, &mut trim, -6.0, 6.0, 0.0, 32.0, true, ACCENT_AMBER, writes) {
                                        backend.send(BackendCmd::SetParam {
                                            name: "ImmersiveChannelTrim".into(),
                                            index: ch,
                                            value: (trim * 10.0).round() / 10.0,
                                        });
                                    }
                                    let lin = vu.map(|m| meters::linear(m.immersive()[ch as usize])).unwrap_or(0.0);
                                    let clip = snap.get("ImmersiveClippingStates", ch).unwrap_or(0.0) != 0.0;
                                    vu_meter(ui, Vec2::new(10.0, 44.0), lin, orange_db, clip);
                                });
                                ui.label(RichText::new(format!("Trim {}", format_db(trim))).size(9.5).monospace());

                                let bm = snap.get("ImmersiveBassManagementMode", ch).unwrap_or(0.0).round() as u32;
                                ComboBox::from_id_salt(("imm_bm", ch))
                                    .width(98.0)
                                    .selected_text(BM_MODES[(bm as usize).min(2)])
                                    .show_ui(ui, |ui| {
                                        for (i, lbl) in BM_MODES.iter().enumerate() {
                                            if ui.add_enabled(writes, egui::SelectableLabel::new(bm == i as u32, *lbl)).clicked() {
                                                backend.send(BackendCmd::SetParam {
                                                    name: "ImmersiveBassManagementMode".into(),
                                                    index: ch,
                                                    value: i as f32,
                                                });
                                            }
                                        }
                                    });

                                drag_param(ui, snap, backend, writes, ("ImmersiveBassManagementFrequency", ch), 20.0..=200.0, " Hz", 0);
                                drag_param(ui, snap, backend, writes, ("ImmersiveChannelDelay", ch), 0.0..=20.0, " ms", 1);
                                let dst = match snap.get("ImmersiveChannelDestination", ch) {
                                    Ok(240.0) => "Dest: none".into(),
                                    Ok(d) => format!("Dest (ro): {d:.0}"),
                                    Err(_) => "Dest: ?".into(),
                                };
                                ui.label(RichText::new(dst).size(9.0).color(TEXT_DIM));
                            });
                        });
                    }
                });
            });
        });
    });
}

/// Numeric field that sends once, when the edit ends, so a late read-back cannot fight the drag.
#[allow(clippy::too_many_arguments)]
fn drag_param(
    ui: &mut Ui,
    snap: &DeviceSnapshot,
    backend: &BackendHandle,
    writes: bool,
    (name, index): (&str, u16),
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
) {
    let id = ui.id().with((name, index));
    let current = snap.get(name, index).unwrap_or(*range.start());
    let draft = ui.data(|d| d.get_temp::<f32>(id));
    let mut value = draft.unwrap_or(current);
    let speed = (range.end() - range.start()) / 200.0;
    // Never clamp what the rig reports: that would count as an edit and write it back.
    let drag = egui::DragValue::new(&mut value).range(range).clamp_existing_to_range(false).speed(speed).suffix(suffix).fixed_decimals(decimals);
    let r = ui.add_enabled(writes, drag);
    if r.changed() {
        ui.data_mut(|d| d.insert_temp(id, value));
    }
    if draft.is_some() && !r.dragged() && !r.has_focus() {
        ui.data_mut(|d| d.remove::<f32>(id));
        backend.send(BackendCmd::SetParam { name: name.into(), index, value });
    }
}

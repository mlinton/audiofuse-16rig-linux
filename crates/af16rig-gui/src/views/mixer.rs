//! Main Mix & Cue Mix console with Aux 1-4 sends, live VU meters, and Master/Monitor section.

use af16rig_proto::{meters, DeviceSnapshot, VuMeters};
use egui::{Align, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::theme::{
    column, panel_frame, strip_frame, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GREEN, ACCENT_PURPLE,
    ACCENT_RED, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::widgets::{format_db, format_pan, rotary_knob, toggle_pill, vertical_fader, vu_meter, vu_meter_stereo};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MixerBank {
    Analog,
    Adat,
    Usb1_16,
    Usb17_32,
}

pub struct MixerViewState {
    pub cue_mode: bool,
    pub bank: MixerBank,
    pub show_aux_sends: bool,
}

impl Default for MixerViewState {
    fn default() -> Self {
        Self {
            cue_mode: false,
            bank: MixerBank::Analog,
            show_aux_sends: true,
        }
    }
}

pub fn orange_threshold_db(snap: &DeviceSnapshot) -> f32 {
    match snap.get("PeakmeterOrangeThreshold", 0).unwrap_or(1.0).round() as u32 {
        0 => -1.0,
        1 => -3.0,
        2 => -6.0,
        3 => -9.0,
        _ => -12.0,
    }
}

fn channel_label(snap: &DeviceSnapshot, ch: u16) -> String {
    let custom = if ch < 16 {
        snap.string(&format!("AnalogInName{}", ch + 1)).unwrap_or_default()
    } else if ch < 32 {
        snap.string(&format!("ADATInName{}", ch - 15)).unwrap_or_default()
    } else {
        String::new()
    };
    if !custom.trim().is_empty() {
        custom
    } else if ch < 16 {
        format!("In {}", ch + 1)
    } else if ch < 32 {
        format!("ADAT {}", ch - 15)
    } else {
        format!("USB {}", ch - 31)
    }
}

fn input_meter_linear(vu: Option<&VuMeters>, ch: usize) -> f32 {
    let Some(m) = vu else { return 0.0 };
    let raw = if ch < 16 {
        m.analog_in().get(ch).copied().unwrap_or(0)
    } else if ch < 32 {
        m.adat_in().get(ch - 16).copied().unwrap_or(0)
    } else {
        m.usb_playback().get(ch - 32).copied().unwrap_or(0)
    };
    meters::linear(raw)
}

pub fn show(
    ui: &mut Ui,
    view: &mut MixerViewState,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
) {
    let orange_db = orange_threshold_db(snap);
    ui.skip_ahead_auto_ids(100000);

    // Sub-toolbar
    ui.horizontal(|ui| {
        ui.selectable_value(&mut view.cue_mode, false, RichText::new("MAIN MIX").strong());
        ui.selectable_value(&mut view.cue_mode, true, RichText::new("CUE MIX").strong());
        ui.separator();
        ui.selectable_value(&mut view.bank, MixerBank::Analog, "Analog 1–16");
        ui.selectable_value(&mut view.bank, MixerBank::Adat, "ADAT 1–16");
        ui.selectable_value(&mut view.bank, MixerBank::Usb1_16, "USB 1–16");
        ui.selectable_value(&mut view.bank, MixerBank::Usb17_32, "USB 17–32");
        ui.separator();
        if !view.cue_mode {
            ui.checkbox(&mut view.show_aux_sends, "Show Aux 1–4 Sends");
        }
    });

    ui.add_space(4.0);

    let (start_ch, end_ch) = match view.bank {
        MixerBank::Analog => (0u16, 16u16),
        MixerBank::Adat => (16, 32),
        MixerBank::Usb1_16 => (32, 48),
        MixerBank::Usb17_32 => (48, 64),
    };

    let level_param = if view.cue_mode {
        "CueMixLevelChannel"
    } else {
        "MainMixLevelChannel"
    };
    let pan_param = if view.cue_mode {
        "CueMixPanChannel"
    } else {
        "MainMixPanChannel"
    };
    let mute_param = if view.cue_mode {
        "CueMixMuteChannel"
    } else {
        "MainMixMuteChannel"
    };
    let solo_param = if view.cue_mode {
        "CueMixSoloChannel"
    } else {
        "MainMixSoloChannel"
    };

    ui.horizontal_top(|ui| {
        // Channel strips (scrollable horizontally)
        let master_w = 340.0;
        let avail_w = (ui.available_width() - master_w - 10.0).max(260.0);

        ui.allocate_ui(Vec2::new(avail_w, ui.available_height()), |ui| {
            // Separate widget ids per mix and bank, so a held drag value never shows on another channel.
            ui.skip_ahead_auto_ids(1000 * (1 + start_ch as usize + usize::from(view.cue_mode)));
            ScrollArea::horizontal().id_salt("mixer_strips").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for ch in start_ch..end_ch {
                        strip_frame((ch % 2) == 1).show(ui, |ui| {
                            ui.set_width(74.0);
                            ui.vertical_centered(|ui| {
                                let name = channel_label(snap, ch);
                                ui.label(
                                    RichText::new(name)
                                        .size(11.0)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(format!("#{}", ch + 1))
                                        .size(9.5)
                                        .color(TEXT_DIM),
                                );
                                ui.add_space(4.0);

                                // Aux 1-4 sends (Main Mix only)
                                if !view.cue_mode && view.show_aux_sends {
                                    for aux in 1..=4u16 {
                                        let sp = format!("SendChannelAux{aux}");
                                        let mp = format!("MuteChannelAux{aux}");
                                        let mut send_db = snap.get(&sp, ch).unwrap_or(f32::NEG_INFINITY);
                                        let send_finite = if send_db.is_infinite() { -60.0 } else { send_db };
                                        let muted = snap.get(&mp, ch).unwrap_or(0.0) != 0.0;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            let mut v = send_finite;
                                            let color = match aux {
                                                1 => ACCENT_CYAN,
                                                2 => ACCENT_GREEN,
                                                3 => ACCENT_AMBER,
                                                _ => ACCENT_PURPLE,
                                            };
                                            if rotary_knob(ui, &mut v, -60.0, 12.0, -60.0, 22.0, false, color, writes) {
                                                send_db = if v <= -59.5 { f32::NEG_INFINITY } else { (v * 10.0).round() / 10.0 };
                                                backend.send(BackendCmd::SetParam {
                                                    name: sp,
                                                    index: ch,
                                                    value: send_db,
                                                });
                                            }
                                            if toggle_pill(
                                                ui,
                                                &format!("A{aux}"),
                                                !muted && !send_db.is_infinite(),
                                                color,
                                                Vec2::new(26.0, 18.0),
                                                writes,
                                            )
                                            .clicked()
                                            {
                                                backend.send(BackendCmd::SetParam {
                                                    name: mp,
                                                    index: ch,
                                                    value: if muted { 0.0 } else { 1.0 },
                                                });
                                            }
                                        });
                                    }
                                    ui.add_space(4.0);
                                }

                                // Pan knob
                                let mut pan = snap.get(pan_param, ch).unwrap_or(127.0);
                                if rotary_knob(ui, &mut pan, 0.0, 254.0, 127.0, 28.0, true, ACCENT_BLUE, writes) {
                                    backend.send(BackendCmd::SetParam {
                                        name: pan_param.into(),
                                        index: ch,
                                        value: pan.round(),
                                    });
                                }
                                ui.label(RichText::new(format_pan(pan)).size(9.5).color(TEXT_SECONDARY));
                                ui.add_space(3.0);

                                // Mute / Solo
                                let muted = snap.get(mute_param, ch).unwrap_or(0.0) != 0.0;
                                let solo = snap.get(solo_param, ch).unwrap_or(0.0) != 0.0;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if toggle_pill(ui, "M", muted, ACCENT_RED, Vec2::new(28.0, 20.0), writes).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: mute_param.into(),
                                            index: ch,
                                            value: if muted { 0.0 } else { 1.0 },
                                        });
                                    }
                                    if toggle_pill(ui, "S", solo, ACCENT_AMBER, Vec2::new(28.0, 20.0), writes).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: solo_param.into(),
                                            index: ch,
                                            value: if solo { 0.0 } else { 1.0 },
                                        });
                                    }
                                });
                                ui.add_space(4.0);

                                // Fader + Live VU Meter
                                let mut lvl = snap.get(level_param, ch).unwrap_or(0.0);
                                let lin = input_meter_linear(vu, ch as usize);
                                let clipped = snap.get("ClippingStates", ch).unwrap_or(0.0) != 0.0;

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    vu_meter(ui, Vec2::new(10.0, 150.0), lin, orange_db, clipped);
                                    if vertical_fader(ui, &mut lvl, -60.0, 12.0, 0.0, true, 150.0, writes) {
                                        backend.send(BackendCmd::SetParam {
                                            name: level_param.into(),
                                            index: ch,
                                            value: lvl,
                                        });
                                    }
                                });
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(format_db(lvl))
                                        .monospace()
                                        .size(10.0)
                                        .color(TEXT_PRIMARY),
                                );
                            });
                        });
                    }
                });
            });
        });

        // Master & Monitor Section
        column(panel_frame(), ui, master_w - 20.0, Align::Min, |ui| {
            ui.label(RichText::new("MASTERS & MONITOR").strong().color(ACCENT_BLUE));
            ui.separator();

            // Master Faders (Main, Cue, Aux 1-4)
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // Main Master
                let mut main_lvl = snap.get("MasterLevelMainMix", 0).unwrap_or(0.0);
                let (ml, mr) = vu
                    .map(|m| (meters::linear(m.main_mix()[0]), meters::linear(m.main_mix()[1])))
                    .unwrap_or((0.0, 0.0));
                strip_frame(false).show(ui, |ui| {
                    ui.set_width(58.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("MAIN").size(10.5).strong());
                        ui.horizontal(|ui| {
                            vu_meter_stereo(ui, Vec2::new(14.0, 140.0), ml, mr, orange_db, false, false);
                            if vertical_fader(ui, &mut main_lvl, -60.0, 0.0, 0.0, true, 140.0, writes) {
                                backend.send(BackendCmd::SetParam {
                                    name: "MasterLevelMainMix".into(),
                                    index: 0,
                                    value: main_lvl,
                                });
                            }
                        });
                        ui.label(RichText::new(format_db(main_lvl)).monospace().size(9.5));
                    });
                });

                // Cue Master
                let mut cue_lvl = snap.get("MasterLevelCueMix", 0).unwrap_or(0.0);
                let (cl, cr) = vu
                    .map(|m| (meters::linear(m.cue_mix()[0]), meters::linear(m.cue_mix()[1])))
                    .unwrap_or((0.0, 0.0));
                strip_frame(true).show(ui, |ui| {
                    ui.set_width(58.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("CUE").size(10.5).strong());
                        ui.horizontal(|ui| {
                            vu_meter_stereo(ui, Vec2::new(14.0, 140.0), cl, cr, orange_db, false, false);
                            if vertical_fader(ui, &mut cue_lvl, -60.0, 0.0, 0.0, true, 140.0, writes) {
                                backend.send(BackendCmd::SetParam {
                                    name: "MasterLevelCueMix".into(),
                                    index: 0,
                                    value: cue_lvl,
                                });
                            }
                        });
                        ui.label(RichText::new(format_db(cue_lvl)).monospace().size(9.5));
                    });
                });

                // Aux 1-4 compact master column
                ui.vertical(|ui| {
                    ui.label(RichText::new("AUX BUSES").size(10.0).color(TEXT_SECONDARY));
                    for aux in 0..4u16 {
                        let pname = format!("MasterLevelAux{}", aux + 1);
                        let mut lvl = snap.get(&pname, 0).unwrap_or(0.0);
                        let muted = snap.get("AuxBusMute", aux).unwrap_or(0.0) != 0.0;
                        let pre = snap.get("PrePostChannelAux", aux).unwrap_or(0.0) != 0.0;
                        let lin = vu.map(|m| meters::linear(m.aux()[aux as usize])).unwrap_or(0.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let mut v = if lvl.is_infinite() { -60.0 } else { lvl };
                            if rotary_knob(ui, &mut v, -60.0, 0.0, 0.0, 26.0, false, ACCENT_CYAN, writes) {
                                lvl = if v <= -59.5 { f32::NEG_INFINITY } else { (v * 10.0).round() / 10.0 };
                                backend.send(BackendCmd::SetParam { name: pname, index: 0, value: lvl });
                            }
                            vu_meter(ui, Vec2::new(6.0, 26.0), lin, orange_db, false);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(format!("Aux {} {}", aux + 1, format_db(lvl))).size(9.5).monospace());
                                ui.horizontal(|ui| {
                                    if toggle_pill(ui, "M", muted, ACCENT_RED, Vec2::new(22.0, 15.0), writes).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: "AuxBusMute".into(),
                                            index: aux,
                                            value: if muted { 0.0 } else { 1.0 },
                                        });
                                    }
                                    if toggle_pill(ui, if pre { "PRE" } else { "PST" }, pre, ACCENT_BLUE, Vec2::new(28.0, 15.0), writes).clicked() {
                                        backend.send(BackendCmd::SetParam {
                                            name: "PrePostChannelAux".into(),
                                            index: aux,
                                            value: if pre { 0.0 } else { 1.0 },
                                        });
                                    }
                                });
                            });
                        });
                    }
                });
            });

            ui.add_space(8.0);
            ui.separator();
            ui.label(RichText::new("STUDIO MONITORS").size(10.5).strong().color(TEXT_SECONDARY));

            let mut spk_lvl = snap.get("LevelSpeakers", 0).unwrap_or(-30.0);
            let mute_spk = snap.get("MuteSpeakers", 0).unwrap_or(0.0).round() as u16;
            let dim = snap.get("DimSpeakers", 0).unwrap_or(0.0) != 0.0;
            let mono = snap.get("MonoSpeakers", 0).unwrap_or(0.0) != 0.0;
            let alt = snap.get("AltSpkEnable", 0).unwrap_or(0.0) != 0.0;
            let (sl, sr) = vu
                .map(|m| (meters::linear(m.speakers()[0]), meters::linear(m.speakers()[1])))
                .unwrap_or((0.0, 0.0));

            ui.horizontal(|ui| {
                let mut v = if spk_lvl.is_infinite() { -90.0 } else { spk_lvl };
                if rotary_knob(ui, &mut v, -90.0, 0.0, -30.0, 56.0, false, ACCENT_BLUE, writes) {
                    spk_lvl = (v * 10.0).round() / 10.0;
                    backend.send(BackendCmd::SetParam {
                        name: "LevelSpeakers".into(),
                        index: 0,
                        value: spk_lvl,
                    });
                }
                vu_meter_stereo(ui, Vec2::new(14.0, 56.0), sl, sr, orange_db, false, false);
                ui.vertical(|ui| {
                    ui.label(RichText::new(format_db(spk_lvl)).monospace().size(14.0).strong());
                    ui.horizontal(|ui| {
                        if toggle_pill(ui, "MUTE", mute_spk != 0, ACCENT_RED, Vec2::new(46.0, 22.0), writes).clicked() {
                            backend.send(BackendCmd::SetParam {
                                name: "MuteSpeakers".into(),
                                index: 0,
                                value: if mute_spk == 0 { 1.0 } else { 0.0 },
                            });
                        }
                        if toggle_pill(ui, "DIM", dim, ACCENT_AMBER, Vec2::new(40.0, 22.0), writes).clicked() {
                            backend.send(BackendCmd::SetParam {
                                name: "DimSpeakers".into(),
                                index: 0,
                                value: if dim { 0.0 } else { 1.0 },
                            });
                        }
                    });
                    ui.horizontal(|ui| {
                        if toggle_pill(ui, "MONO", mono, ACCENT_BLUE, Vec2::new(46.0, 22.0), writes).clicked() {
                            backend.send(BackendCmd::SetParam {
                                name: "MonoSpeakers".into(),
                                index: 0,
                                value: if mono { 0.0 } else { 1.0 },
                            });
                        }
                        if toggle_pill(ui, "ALT", alt, ACCENT_CYAN, Vec2::new(40.0, 22.0), writes).clicked() {
                            backend.send(BackendCmd::SetParam {
                                name: "AltSpkEnable".into(),
                                index: 0,
                                value: if alt { 0.0 } else { 1.0 },
                            });
                        }
                    });
                });
            });
        });
    });
}

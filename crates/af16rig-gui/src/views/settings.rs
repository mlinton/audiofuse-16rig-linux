//! Clock and app settings, presets 1 to 8, and the 16Rig's preferences.

use af16rig_proto::DeviceSnapshot;
use af16rig_sys::alsa::{AlsaSnapshot, ClockSource};
use egui::{Align, Grid, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::names::Rename;
use crate::theme::{bold, column, heading, panel_frame, ACCENT_AMBER, CREAM, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::tray::Tray;
use crate::views::PendingConfirm;
use crate::widgets::{name_plate, segmented, toggle_pill};

const PREFERENCES: [(&str, &str, &[&str]); 8] = [
    ("Meters turn orange at", "PeakmeterOrangeThreshold", &["−1", "−3", "−6", "−9", "−12 dB"]),
    ("Clip light stays on for", "ClippingReset", &["1.5 s", "3 s", "Until reset"]),
    ("Dim lowers the speakers by", "DimValSpeakers", &["10 dB", "20 dB"]),
    ("Mute button mutes", "MuteButtonMode", &["Monitoring only", "All outputs"]),
    ("After a power cut", "AfterPowerCut", &["Stay off", "Turn on again"]),
    ("Word clock termination", "ImpedanceWordClock", &["75 Ω", "Hi-Z"]),
    ("Word clock pass-through", "PassThruWordClock", &["Off", "On"]),
    ("ADAT SMUX", "ForceDoubleSmux", &["Normal", "Forced"]),
];

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    snap: Option<&DeviceSnapshot>,
    alsa: Option<&AlsaSnapshot>,
    alsa_err: Option<&str>,
    backend: &BackendHandle,
    writes: bool,
    pending: &mut Option<PendingConfirm>,
    rename: &mut Option<Rename>,
    tray: &mut Tray,
) {
    ScrollArea::both().id_salt("settings").auto_shrink(false).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if let Some(snap) = snap {
                column(panel_frame(), ui, 470.0, Align::Min, |ui| presets(ui, snap, writes, pending, rename));
                column(panel_frame(), ui, 520.0, Align::Min, |ui| {
                    ui.label(heading("Preferences"));
                    ui.add_space(6.0);
                    for (label, param, options) in PREFERENCES {
                        let current = snap.get(param, 0).unwrap_or(0.0).round() as usize;
                        ui.label(RichText::new(label).color(TEXT_SECONDARY));
                        if let Some(i) = segmented(ui, options, current, 520.0, writes) {
                            backend.send(BackendCmd::SetParam { name: param.into(), index: 0, value: i as f32 });
                        }
                        ui.add_space(6.0);
                    }
                });
            }
            ui.vertical(|ui| {
                column(panel_frame(), ui, 440.0, Align::Min, |ui| clock(ui, snap, alsa, alsa_err, writes, pending));
                ui.add_space(6.0);
                column(panel_frame(), ui, 440.0, Align::Min, |ui| {
                    ui.label(heading("This app"));
                    ui.add_space(6.0);
                    let on = tray.shown();
                    ui.label(RichText::new("Icon in the system tray").color(TEXT_SECONDARY));
                    if segmented(ui, &["Off", "On"], usize::from(on), 200.0, true).is_some() {
                        tray.set(!on);
                    }
                    let hint = "Click the icon to open or close the window. Closing the window then leaves the app running; right-click the icon to quit.";
                    ui.label(RichText::new(hint).size(13.0).color(TEXT_DIM));
                });
                if let Some(snap) = snap {
                    ui.add_space(6.0);
                    column(panel_frame(), ui, 440.0, Align::Min, |ui| device(ui, snap, rename));
                }
            });
        });
    });
}

fn presets(ui: &mut Ui, snap: &DeviceSnapshot, writes: bool, pending: &mut Option<PendingConfirm>, rename: &mut Option<Rename>) {
    ui.label(heading("Presets on the 16Rig"));
    ui.add_space(6.0);
    let current = snap.get("CurrentPreset", 0).unwrap_or(0.0).round() as u16;
    for slot in 1..=8u16 {
        let param = format!("PresetName{slot}");
        let name = snap.string(&param).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let title = format!("{slot}   {name}{}", if slot == current { " (in use)" } else { "" });
            let color = if slot == current { ACCENT_AMBER } else { CREAM.gamma_multiply(0.6) };
            let plate = ui.push_id(slot, |ui| name_plate(ui, 290.0, 0.0, &title, "", color, false)).inner;
            if plate.on_hover_text("Double-click to rename").double_clicked() {
                *rename = Some(Rename { param, what: format!("Preset {slot}"), text: name.clone() });
            }
            if toggle_pill(ui, "Load", false, CREAM, Vec2::new(78.0, 38.0), writes).clicked() {
                *pending = Some(PendingConfirm {
                    title: format!("Load preset {slot} ({name})?"),
                    body: "This replaces the mixer, routing and input settings now in use on the 16Rig.".into(),
                    command: BackendCmd::LoadPreset(slot),
                });
            }
            if toggle_pill(ui, "Save", false, CREAM, Vec2::new(78.0, 38.0), writes).clicked() {
                *pending = Some(PendingConfirm {
                    title: format!("Save over preset {slot} ({name})?"),
                    body: "The settings now in use replace what is stored in this preset.".into(),
                    command: BackendCmd::SavePreset(slot),
                });
            }
        });
    }
}

fn clock(ui: &mut Ui, snap: Option<&DeviceSnapshot>, alsa: Option<&AlsaSnapshot>, alsa_err: Option<&str>, writes: bool, pending: &mut Option<PendingConfirm>) {
    ui.label(heading("Clock and audio"));
    ui.add_space(6.0);
    let Some(a) = alsa else {
        ui.label(RichText::new(alsa_err.unwrap_or("The 16Rig's sound card was not found")).color(ACCENT_AMBER));
        return;
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for src in [ClockSource::Internal, ClockSource::Adat, ClockSource::Word] {
            // ALSA reports every clock as valid; only the rig knows.
            let valid = snap.is_some_and(|s| s.get("ClockSrcValidity", src.validity_index()).is_ok_and(|v| v == 1.0));
            let name = match src {
                ClockSource::Internal => "Internal",
                ClockSource::Adat => "ADAT",
                ClockSource::Word => "Word clock",
            };
            let label = if valid { name.to_string() } else { format!("{name}: no signal") };
            let on = a.clock == src;
            if toggle_pill(ui, &label, on, CREAM, Vec2::new(144.0, 28.0), writes && valid).clicked() && !on {
                *pending = Some(PendingConfirm {
                    title: format!("Switch the clock to {name}?"),
                    body: "Audio may drop out for a moment.".into(),
                    command: BackendCmd::SetClock(src),
                });
            }
        }
    });
    ui.add_space(4.0);
    Grid::new("streams").num_columns(4).spacing([24.0, 4.0]).show(ui, |ui| {
        for (dir, st) in &a.streams {
            let rate = st.hz.map_or("No audio".into(), |h| format!("{} kHz", h as f32 / 1000.0));
            let channels = st.hz.and_then(|h| st.channels_by_hz.get(&h)).map_or(String::new(), |c| format!("{c} channels"));
            ui.label(RichText::new(if dir == "capture" { "Recording" } else { "Playback" }).color(TEXT_SECONDARY));
            ui.label(st.status.to_string());
            ui.label(rate);
            ui.label(channels);
            ui.end_row();
        }
    });
    ui.label(RichText::new(format!("Sound card {}, MIDI card {:?}", a.card, a.midi_cards)).size(13.0).color(TEXT_DIM));
}

fn device(ui: &mut Ui, snap: &DeviceSnapshot, rename: &mut Option<Rename>) {
    let get = |name: &str, i: u16| snap.get(name, i).unwrap_or(0.0) as u16;
    ui.label(heading("This 16Rig"));
    ui.add_space(6.0);
    let name = snap.string("DeviceName").unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(if name.is_empty() { "No name" } else { &name }).font(bold(15.0)).color(TEXT_PRIMARY));
        if toggle_pill(ui, "Rename", false, CREAM, Vec2::new(70.0, 26.0), true).clicked() {
            *rename = Some(Rename { param: "DeviceName".into(), what: "this 16Rig".into(), text: name });
        }
    });
    for line in [
        format!("Serial number {}", snap.string("SerialNumber").unwrap_or_default()),
        format!("Firmware {}.{}.{}, audio firmware {}", get("FwVersion", 0), get("FwVersion", 1), get("FwVersion", 2), get("AudioFwVersion", 0)),
        format!("Hardware revision {}", get("HwVersion", 0)),
    ] {
        ui.label(RichText::new(line).size(13.0).color(TEXT_SECONDARY));
    }
}

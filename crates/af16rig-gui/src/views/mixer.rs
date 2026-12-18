//! Main Mix & Cue Mix console with Aux 1-4 sends, live VU meters, and Master/Monitor section.

use af16rig_proto::{meters, DeviceSnapshot, VuMeters};
use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::names::{self, Rename};
use crate::noise::{self, Noise};
use crate::theme::{
    bold, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GREEN, ACCENT_PURPLE, ACCENT_RED, BG_PANEL, CREAM,
    NEUTRAL, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::widgets::{
    bar_slider, db_number, format_pan, metered_fader, name_plate, rotary_knob, segmented, toggle_pill, vertical_fader, vu_meter,
    vu_meter_stereo,
};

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

/// Named strips get a colour each, in order; the rest stay neutral.
pub fn strip_color(snap: &DeviceSnapshot, ch: u16) -> Color32 {
    const COLORS: [Color32; 6] = [ACCENT_AMBER, ACCENT_RED, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GREEN, ACCENT_PURPLE];
    let Some(owner) = names::named_by(snap, ch) else {
        return NEUTRAL;
    };
    let nth = (0..owner).filter(|&c| names::input_custom(snap, c).is_some()).count();
    COLORS[nth % COLORS.len()]
}

pub const GAP: f32 = 5.0;

/// Width of a mono strip when `strips` share `available`. A stereo strip is half as wide again.
pub fn strip_width(available: f32, strips: &[(u16, bool)]) -> f32 {
    let units: f32 = strips.iter().map(|s| if s.1 { 1.5 } else { 1.0 }).sum();
    ((available - GAP * (strips.len() - 1) as f32) / units).floor().clamp(74.0, 130.0)
}

/// Strips for one bank. A pair shares a strip when the rig itself shows it as stereo.
fn strips(snap: &DeviceSnapshot, start: u16, cue: bool) -> Vec<(u16, bool)> {
    let param = if cue { "CueMixChanStereoShow" } else { "MainMixChanStereoShow" };
    (start..start + 16)
        .step_by(2)
        .flat_map(|ch| {
            if snap.get(param, ch / 2).unwrap_or(0.0) != 0.0 {
                vec![(ch, true)]
            } else {
                vec![(ch, false), (ch + 1, false)]
            }
        })
        .collect()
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

pub const MASTER_W: f32 = 328.0;

pub fn show(
    ui: &mut Ui,
    view: &mut MixerViewState,
    noise: Option<&Noise>,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
    rename: &mut Option<Rename>,
) {
    let orange_db = orange_threshold_db(snap);

    ui.horizontal(|ui| {
        for (cue, label) in [(false, "Main mix"), (true, "Cue mix")] {
            if toggle_pill(ui, label, view.cue_mode == cue, CREAM, Vec2::new(78.0, 28.0), true).clicked() {
                view.cue_mode = cue;
            }
        }
        ui.add_space(14.0);
        for (bank, label) in [
            (MixerBank::Analog, "Analog"),
            (MixerBank::Adat, "ADAT"),
            (MixerBank::Usb1_16, "USB 1–16"),
            (MixerBank::Usb17_32, "USB 17–32"),
        ] {
            if toggle_pill(ui, label, view.bank == bank, CREAM, Vec2::new(78.0, 28.0), true).clicked() {
                view.bank = bank;
            }
        }
        if !view.cue_mode {
            ui.add_space(14.0);
            if toggle_pill(ui, "Aux sends", view.show_aux_sends, CREAM, Vec2::new(82.0, 28.0), true).clicked() {
                view.show_aux_sends ^= true;
            }
        }
    });
    ui.add_space(4.0);

    let start = match view.bank {
        MixerBank::Analog => 0,
        MixerBank::Adat => 16,
        MixerBank::Usb1_16 => 32,
        MixerBank::Usb17_32 => 48,
    };
    let strips = strips(snap, start, view.cue_mode);
    let height = ui.available_height();

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let strips_w = (ui.available_width() - MASTER_W - 12.0).max(260.0);
        ui.allocate_ui(Vec2::new(strips_w, height), |ui| {
            ScrollArea::horizontal().id_salt("mixer_strips").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    let width = strip_width(strips_w, &strips);
                    for &(ch, stereo) in &strips {
                        // Ids follow the channel, so a held drag value never shows on another one.
                        ui.push_id((view.cue_mode, ch), |ui| {
                            let width = if stereo { width * 1.5 } else { width };
                            panel(ui, width, height, 8, |ui| {
                                channel_strip(ui, view, snap, vu, backend, writes, orange_db, ch, stereo, rename);
                            });
                        });
                    }
                });
            });
        });
        panel(ui, MASTER_W, height, 14, |ui| masters(ui, snap, vu, backend, writes, orange_db, noise));
    });
}

/// Fixed-size, top-down block.
pub fn panel(ui: &mut Ui, width: f32, height: f32, margin: i8, add: impl FnOnce(&mut Ui)) {
    Frame::NONE.fill(BG_PANEL).corner_radius(CornerRadius::same(6)).show(ui, |ui| {
        ui.allocate_ui_with_layout(Vec2::new(width, height), Layout::top_down(Align::Center), |ui| {
            ui.set_min_size(Vec2::new(width, height));
            Frame::NONE.inner_margin(Margin::same(margin)).show(ui, |ui| {
                ui.set_width(width - 2.0 * f32::from(margin));
                ui.spacing_mut().interact_size.y = 18.0;
                add(ui);
            });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn channel_strip(
    ui: &mut Ui,
    view: &MixerViewState,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
    orange_db: f32,
    ch: u16,
    stereo: bool,
    rename: &mut Option<Rename>,
) {
    let mix = if view.cue_mode { "CueMix" } else { "MainMix" };
    let channels = if stereo { vec![ch, ch + 1] } else { vec![ch] };
    let get = |name: &str, c: u16, default: f32| snap.get(name, c).unwrap_or(default);
    let set = |name: &str, value: f32| {
        for &index in &channels {
            backend.send(BackendCmd::SetParam { name: name.into(), index, value });
        }
    };
    let color = strip_color(snap, ch);
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 6.0;

    let first = ch % 16 + 1 + if ch >= 48 { 16 } else { 0 };
    let word = ["Input", "ADAT", "USB", "USB"][usize::from(ch / 16)];
    let (title, below) = if stereo {
        let custom = |c| names::input_custom(snap, c);
        (names::pair_label(custom(ch), custom(ch + 1), word, first), format!("{first}–{} stereo", first + 1))
    } else if names::linked(snap, ch) {
        (names::input_label(snap, ch), format!("{first} linked"))
    } else {
        (names::input_label(snap, ch), first.to_string())
    };
    let plate = name_plate(ui, width, 8.0, &title, &below, color, stereo);
    if !stereo && names::linked(snap, ch) && ch % 2 == 1 {
        // Linked at the preamps but separate in this mix: join the two plates.
        let y = plate.rect.max.y - 5.0;
        let x = plate.rect.min.x - GAP / 2.0;
        let bar = egui::Rect::from_center_size(egui::pos2(x, y), Vec2::new(44.0, 4.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), CREAM);
    }
    names::rename_on_double_click(plate, rename, snap, names::input_param(ch), format!("{word} {first}"));

    if !view.cue_mode && view.show_aux_sends {
        for aux in 1..=4u16 {
            let (level, mute) = (format!("SendChannelAux{aux}"), format!("MuteChannelAux{aux}"));
            let muted = get(&mute, ch, 0.0) != 0.0;
            let mut v = get(&level, ch, f32::NEG_INFINITY).max(-60.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let on = if muted { ACCENT_RED } else { CREAM };
                if toggle_pill(ui, &aux.to_string(), muted, ACCENT_RED, Vec2::splat(18.0), writes)
                    .on_hover_text(format!("Aux {aux} send: {} dB. Click to {}.", db_number(v), if muted { "unmute" } else { "mute" }))
                    .clicked()
                {
                    set(&mute, f32::from(!muted));
                }
                if bar_slider(ui, &mut v, -60.0, 12.0, -60.0, width - 23.0, false, on, writes) {
                    set(&level, if v <= -59.5 { f32::NEG_INFINITY } else { (v * 10.0).round() / 10.0 });
                }
            });
        }
    }

    // Each side of a stereo pair keeps its own pan
    let pan_param = format!("{mix}PanChannel");
    let pans: Vec<f32> = channels.iter().map(|&c| get(&pan_param, c, 127.0)).collect();
    let text = pans.iter().map(|&p| format_pan(p)).collect::<Vec<_>>().join(" / ");
    ui.label(RichText::new(if stereo { text } else { format!("Pan {text}") }).size(13.0).color(TEXT_SECONDARY));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let w = (width - 6.0 * (pans.len() - 1) as f32) / pans.len() as f32;
        for (&index, mut pan) in channels.iter().zip(pans) {
            if bar_slider(ui, &mut pan, 0.0, 254.0, 127.0, w, true, TEXT_PRIMARY, writes) {
                backend.send(BackendCmd::SetParam { name: pan_param.clone(), index, value: pan.round() });
            }
        }
    });

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (label, what, on) in [("M", "Mute", ACCENT_RED), ("S", "Solo", ACCENT_AMBER)] {
            let param = format!("{mix}{what}Channel");
            let active = channels.iter().any(|&c| get(&param, c, 0.0) != 0.0);
            let r = toggle_pill(ui, label, active, on, Vec2::new((width - 5.0) / 2.0, 34.0), writes);
            if r.on_hover_text(what).clicked() {
                set(&param, f32::from(!active));
            }
        }
    });

    let level_param = format!("{mix}LevelChannel");
    let mut level = get(&level_param, ch, 0.0);
    let other = channels.last().map(|&c| get(&level_param, c, 0.0)).filter(|&o| o != level);
    let fader_h = (ui.available_height() - 24.0).max(90.0);
    let levels: Vec<_> = channels.iter().map(|&c| (input_meter_linear(vu, c as usize), get("ClippingStates", c, 0.0) != 0.0)).collect();
    if metered_fader(ui, width, fader_h, &levels, orange_db, &mut level, (-60.0, 12.0, 0.0), true, color, writes) {
        set(&level_param, level);
    }
    let text = match other {
        Some(o) => format!("{} / {}", db_number(level), db_number(o)),
        None => db_number(level),
    };
    ui.label(RichText::new(text).size(16.0).color(TEXT_PRIMARY));
}

fn masters(
    ui: &mut Ui,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
    orange_db: f32,
    noise: Option<&Noise>,
) {
    let get = |name: &str, index: u16| snap.get(name, index).unwrap_or(0.0);
    let set = |name: &str, index: u16, value: f32| {
        backend.send(BackendCmd::SetParam { name: name.into(), index, value });
    };
    let pair = |m: &[u16]| (meters::linear(m[0]), meters::linear(m[1]));
    let width = ui.available_width();

    let muted = get("MuteSpeakers", 0) != 0.0;
    let dim = get("DimSpeakers", 0) != 0.0;
    let mut level = snap.get("LevelSpeakers", 0).unwrap_or(-90.0).max(-90.0);
    let (sl, sr) = vu.map(|m| pair(m.speakers())).unwrap_or_default();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let arc = if muted { ACCENT_RED } else { ACCENT_AMBER };
        if rotary_knob(ui, &mut level, -90.0, 0.0, -30.0, 120.0, false, arc, writes) {
            set("LevelSpeakers", 0, (level * 10.0).round() / 10.0);
        }
        vu_meter_stereo(ui, Vec2::new(28.0, 112.0), sl, sr, orange_db, false, false);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(22.0);
            ui.label(RichText::new("Speakers").color(TEXT_SECONDARY));
            ui.label(RichText::new(db_number(level)).font(bold(34.0)));
            let (state, color) = match (muted, dim) {
                (true, _) => ("Muted", ACCENT_RED),
                (_, true) => ("Dimmed", ACCENT_AMBER),
                _ => ("dB", TEXT_SECONDARY),
            };
            ui.label(RichText::new(state).font(bold(15.0)).color(color));
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (label, param, color) in [
            ("Mute", "MuteSpeakers", ACCENT_RED),
            ("Dim", "DimSpeakers", ACCENT_AMBER),
            ("Mono", "MonoSpeakers", CREAM),
            ("Alt", "AltSpkEnable", CREAM),
        ] {
            let on = get(param, 0) != 0.0;
            if toggle_pill(ui, label, on, color, Vec2::new((width - 18.0) / 4.0, 40.0), writes).clicked() {
                set(param, 0, f32::from(!on));
            }
        }
    });
    ui.horizontal(|ui| {
        let playing = noise.map_or(0, Noise::side);
        ui.add_sized([74.0, 28.0], egui::Label::new(RichText::new("Pink noise").color(TEXT_SECONDARY))).on_hover_text(format!(
            "Plays pink noise at {} dBFS RMS on USB 1 and 2, to match the speakers with a sound level meter.\n\
             Turn the speakers down first. They must be getting the main mix or USB 1 and 2.",
            noise::LEVEL_DB
        ));
        if let Some(side) = segmented(ui, &noise::SIDES, playing, width - 82.0, noise.is_some()) {
            if let Some(noise) = noise {
                noise.set(side);
            }
        }
    });
    ui.add_space(6.0);

    let (ml, mr) = vu.map(|m| pair(m.main_mix())).unwrap_or_default();
    let (cl, cr) = vu.map(|m| pair(m.cue_mix())).unwrap_or_default();
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = (width - 20.0) / 6.0;
        for i in 0..6u16 {
            let (title, param, color, levels) = match i {
                0 => ("Main".into(), "MasterLevelMainMix".into(), ACCENT_RED, vec![ml, mr]),
                1 => ("Cue".into(), "MasterLevelCueMix".into(), ACCENT_AMBER, vec![cl, cr]),
                _ => {
                    let m = vu.map(|m| meters::linear(m.aux()[i as usize - 2])).unwrap_or(0.0);
                    (format!("Aux {}", i - 1), format!("MasterLevelAux{}", i - 1), NEUTRAL, vec![m])
                }
            };
            ui.allocate_ui_with_layout(Vec2::new(w, height), Layout::top_down(Align::Center), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.label(RichText::new(title).size(14.0));
                if i >= 2 {
                    let aux = i - 2;
                    let muted = get("AuxBusMute", aux) != 0.0;
                    if toggle_pill(ui, "M", muted, ACCENT_RED, Vec2::new(w, 24.0), writes).on_hover_text("Mute").clicked() {
                        set("AuxBusMute", aux, f32::from(!muted));
                    }
                    let pre = get("PrePostChannelAux", aux) != 0.0;
                    if toggle_pill(ui, if pre { "Pre" } else { "Post" }, pre, ACCENT_BLUE, Vec2::new(w, 24.0), writes)
                        .on_hover_text("Sends taken before or after the channel fader")
                        .clicked()
                    {
                        set("PrePostChannelAux", aux, f32::from(!pre));
                    }
                }
                let mut v = snap.get(&param, 0).unwrap_or(f32::NEG_INFINITY);
                let h = (ui.available_height() - 24.0).max(80.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    for l in &levels {
                        vu_meter(ui, Vec2::new(if levels.len() == 2 { 6.0 } else { 10.0 }, h), *l, orange_db, false);
                    }
                    if vertical_fader(ui, &mut v, -60.0, 0.0, 0.0, true, h, color, writes) {
                        set(&param, 0, v);
                    }
                });
                ui.label(RichText::new(db_number(v)).size(14.0));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use af16rig_proto::{FakeTransport, Rig};

    #[test]
    fn pairs_follow_the_rigs_stereo_setting() {
        let mut rig = Rig::new(FakeTransport::default());
        rig.set_allow_writes(true);
        rig.set("MainMixChanStereoShow", 3, 1.0).unwrap();
        rig.set("InputLinkBack", 0, 1.0).unwrap();
        let snap = rig.snapshot().unwrap();
        let main = strips(&snap, 0, false);
        assert_eq!(main.len(), 15);
        assert_eq!(main[5..8], [(5, false), (6, true), (8, false)]);
        assert_eq!(strips(&snap, 0, true).len(), 16);
        assert_eq!(strips(&snap, 48, false)[0], (48, false));
    }
}

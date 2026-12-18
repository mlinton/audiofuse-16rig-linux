//! Immersive monitoring: one strip per channel with its trim as a fader, and the master section.
//! Channel destinations are shown read-only: their numbering is unproven, except 240 = none.

use af16rig_proto::{meters, DeviceSnapshot, VuMeters};
use egui::{Align, Layout, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::names::{self, Rename};
use crate::theme::{bold, ACCENT_AMBER, ACCENT_CYAN, ACCENT_RED, CREAM, NEUTRAL, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::mixer::{orange_threshold_db, panel, strip_width, GAP, MASTER_W};
use crate::widgets::{db_number, metered_fader, name_plate, rotary_knob, toggle_pill};

const SPEAKER_TYPES: [&str; 9] =
    ["Off", "Left", "L wide", "Right", "R wide", "Center", "LFE", "Surr.", "Height"];
const BM_MODES: [&str; 3] = ["Off", "−12 dB", "−24 dB"];
const LFE_CUTOFFS: [&str; 7] = ["Off (bypass)", "80 Hz", "90 Hz", "100 Hz", "110 Hz", "120 Hz", "130 Hz"];

pub fn show(
    ui: &mut Ui,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
    rename: &mut Option<Rename>,
) {
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let strips_w = (ui.available_width() - MASTER_W - 12.0).max(260.0);
        ui.allocate_ui(Vec2::new(strips_w, height), |ui| {
            ScrollArea::horizontal().id_salt("immersive_strips").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    let width = strip_width(strips_w, &[(0, false); 16]);
                    for ch in 0..16 {
                        ui.push_id(("immersive", ch), |ui| {
                            panel(ui, width, height, 8, |ui| channel(ui, snap, vu, backend, writes, rename, ch));
                        });
                    }
                });
            });
        });
        panel(ui, MASTER_W, height, 14, |ui| masters(ui, snap, backend, writes));
    });
}

fn channel(ui: &mut Ui, snap: &DeviceSnapshot, vu: Option<&VuMeters>, backend: &BackendHandle, writes: bool, rename: &mut Option<Rename>, ch: u16) {
    let width = ui.available_width();
    let kind = snap.get("ImmersiveChannelType", ch).unwrap_or(0.0);
    let color = if kind > 0.0 { ACCENT_CYAN } else { NEUTRAL };
    let param = format!("ImmersiveChannelName{}", ch + 1);
    let name = names::custom(snap, Some(param.clone())).unwrap_or_else(|| format!("Ch {}", ch + 1));
    let plate = name_plate(ui, width, 8.0, &name, &(ch + 1).to_string(), color, false);
    names::rename_on_double_click(plate, rename, snap, Some(param), format!("Immersive channel {}", ch + 1));

    let caption = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).size(13.0).color(TEXT_SECONDARY));
    caption(ui, "Speaker");
    choice(ui, snap, backend, writes, "ImmersiveChannelType", ch, &SPEAKER_TYPES, width);
    caption(ui, "Bass filter").on_hover_text("Slope per octave, and the crossover frequency below");
    choice(ui, snap, backend, writes, "ImmersiveBassManagementMode", ch, &BM_MODES, width);
    drag_param(ui, snap, backend, writes, ("ImmersiveBassManagementFrequency", ch), 20.0..=200.0, " Hz", 0);
    caption(ui, "Delay");
    drag_param(ui, snap, backend, writes, ("ImmersiveChannelDelay", ch), 0.0..=20.0, " ms", 1);
    let output = match snap.get("ImmersiveChannelDestination", ch) {
        Ok(240.0) => "No output".into(),
        Ok(d) => format!("Output {d:.0}"),
        Err(_) => "Output ?".into(),
    };
    ui.label(RichText::new(output).size(13.0).color(TEXT_DIM)).on_hover_text("Set on the 16Rig");

    let mut trim = snap.get("ImmersiveChannelTrim", ch).unwrap_or(0.0);
    let level = vu.map_or(0.0, |m| meters::linear(m.immersive()[ch as usize]));
    let clipped = snap.get("ImmersiveClippingStates", ch).unwrap_or(0.0) != 0.0;
    let h = (ui.available_height() - 24.0).max(90.0);
    if metered_fader(ui, width, h, &[(level, clipped)], orange_threshold_db(snap), &mut trim, (-6.0, 6.0, 0.0), false, color, writes) {
        backend.send(BackendCmd::SetParam { name: "ImmersiveChannelTrim".into(), index: ch, value: trim });
    }
    ui.label(RichText::new(db_number(trim)).size(16.0).color(TEXT_PRIMARY));
}

fn masters(ui: &mut Ui, snap: &DeviceSnapshot, backend: &BackendHandle, writes: bool) {
    let get = |name: &str, index: u16| snap.get(name, index).unwrap_or(0.0);
    let set = |name: &str, index: u16, value: f32| {
        backend.send(BackendCmd::SetParam { name: name.into(), index, value });
    };
    let width = ui.available_width();
    let muted = get("ImmersiveMuteSpeakers", 0) != 0.0;
    let mut level = get("ImmersiveSpeakersLevel", 0).max(-90.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let arc = if muted { ACCENT_RED } else { ACCENT_AMBER };
        if rotary_knob(ui, &mut level, -90.0, 0.0, -30.0, 120.0, false, arc, writes) {
            set("ImmersiveSpeakersLevel", 0, (level * 10.0).round() / 10.0);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(22.0);
            ui.label(RichText::new("Immersive").color(TEXT_SECONDARY));
            ui.label(RichText::new(db_number(level)).font(bold(34.0)));
            let (state, color) = if muted { ("Muted", ACCENT_RED) } else { ("dB", TEXT_SECONDARY) };
            ui.label(RichText::new(state).font(bold(15.0)).color(color));
        });
    });
    ui.add_space(6.0);
    if toggle_pill(ui, "Mute", muted, ACCENT_RED, Vec2::new(width, 40.0), writes).clicked() {
        set("ImmersiveMuteSpeakers", 0, f32::from(!muted));
    }
    ui.add_space(14.0);
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        let mut bass = get("BassManagementMixLevel", 0).max(-20.0);
        ui.horizontal(|ui| {
            if rotary_knob(ui, &mut bass, -20.0, 0.0, 0.0, 56.0, false, ACCENT_CYAN, writes) {
                set("BassManagementMixLevel", 0, (bass * 10.0).round() / 10.0);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(6.0);
                ui.label(RichText::new("Bass management mix").color(TEXT_SECONDARY));
                ui.label(RichText::new(format!("{} dB", db_number(bass))).font(bold(17.0)));
            });
        });
        ui.add_space(8.0);
        ui.label(RichText::new("LFE cutoff").size(13.0).color(TEXT_SECONDARY));
        choice(ui, snap, backend, writes, "ImmersiveLfeCutoffFrequency", 0, &LFE_CUTOFFS, width);
        ui.add_space(8.0);
        ui.label(RichText::new("Delay to match video").size(13.0).color(TEXT_SECONDARY));
        ui.horizontal(|ui| {
            // Bit 4 of ImmersiveControls switches the A/V delay in.
            let on = get("ImmersiveControls", 4) != 0.0;
            if toggle_pill(ui, if on { "On" } else { "Off" }, on, CREAM, Vec2::new(60.0, 28.0), writes).clicked() {
                set("ImmersiveControls", 4, f32::from(!on));
            }
            drag_param(ui, snap, backend, writes, ("ImmersiveAvDelay", 0), 0.0..=20.0, " ms", 1);
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn choice(ui: &mut Ui, snap: &DeviceSnapshot, backend: &BackendHandle, writes: bool, param: &str, index: u16, options: &[&str], width: f32) {
    let current = (snap.get(param, index).unwrap_or(0.0).round() as usize).min(options.len() - 1);
    let button = egui::Button::new(options[current]).min_size(Vec2::new(width, 26.0));
    egui::menu::menu_custom_button(ui, button, |ui| {
        for (i, option) in options.iter().enumerate() {
            if ui.add_enabled(writes, egui::SelectableLabel::new(current == i, *option)).clicked() {
                backend.send(BackendCmd::SetParam { name: param.into(), index, value: i as f32 });
                ui.close_menu();
            }
        }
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

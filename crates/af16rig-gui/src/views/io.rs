//! Inputs and outputs as mixer-style strips: gain faders with live meters, for the rear inputs, the
//! front panel (48V asks first) and the line and ADAT outputs.

use af16rig_proto::{meters, DeviceSnapshot, VuMeters};
use egui::{Align, Color32, ComboBox, Layout, RichText, ScrollArea, Ui, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::names::{self, Rename};
use crate::theme::{bold, ACCENT_AMBER, ACCENT_BLUE, ACCENT_RED, BORDER_STRONG, CREAM, NEUTRAL, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::mixer::{orange_threshold_db, panel, strip_color, strip_width, GAP};
use crate::views::PendingConfirm;
use crate::widgets::{db_number, format_db, metered_fader, name_plate, toggle_pill};

#[derive(Default)]
pub struct IoViewState {
    /// Line 3 to 10, ADAT 1 to 8 or ADAT 9 to 16
    outputs: usize,
}

/// Meter position that always reads as silence.
const NO_SIGNAL: usize = usize::MAX;

struct Page<'a> {
    snap: &'a DeviceSnapshot,
    vu: Option<&'a VuMeters>,
    backend: &'a BackendHandle,
    writes: bool,
    orange_db: f32,
}

impl Page<'_> {
    fn get(&self, name: &str, index: u16) -> f32 {
        self.snap.get(name, index).unwrap_or(0.0)
    }

    fn set(&self, name: &str, indexes: &[u16], value: f32) {
        for &index in indexes {
            self.backend.send(BackendCmd::SetParam { name: name.into(), index, value });
        }
    }

    /// A row of on/off buttons sharing `width`: label, hint, parameter, channels, colour.
    fn flags(&self, ui: &mut Ui, width: f32, flags: &[(&str, &str, &str, &[u16], Color32)]) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (width - 4.0 * (flags.len() - 1) as f32) / flags.len() as f32;
            for &(label, hint, param, indexes, color) in flags {
                let on: Vec<bool> = indexes.iter().map(|&i| self.get(param, i) != 0.0).collect();
                // Sides of a pair can differ: say so, and let a click turn both on.
                let label = match on[..] {
                    [true, false] => format!("{label} L only"),
                    [false, true] => format!("{label} R only"),
                    _ => label.to_string(),
                };
                let any = on.contains(&true);
                if toggle_pill(ui, &label, any, color, Vec2::new(w, 24.0), self.writes).on_hover_text(hint).clicked() {
                    self.set(param, indexes, f32::from(on.contains(&false)));
                }
            }
        });
    }

    /// Gain fader with the meters of `inputs` (positions in the rig's meter list) and the level below.
    #[allow(clippy::too_many_arguments)]
    fn gain(&self, ui: &mut Ui, width: f32, param: &str, indexes: &[u16], meter: &[usize], range: (f32, f32, f32), step: f32, color: Color32) {
        let mut v = self.get(param, indexes[0]);
        let other = indexes.last().map(|&i| self.get(param, i)).filter(|&o| o != v);
        let levels: Vec<_> = meter
            .iter()
            .map(|&m| (self.vu.and_then(|vu| vu.raw().get(m)).map_or(0.0, |&raw| meters::linear(raw)), m < 16 && self.get("ClippingStates", m as u16) != 0.0))
            .collect();
        let h = (ui.available_height() - 24.0).max(90.0);
        let silent_at_bottom = range.0 < 0.0;
        if metered_fader(ui, width, h, &levels, self.orange_db, &mut v, range, silent_at_bottom, color, self.writes) {
            self.set(param, indexes, (v / step).round() * step);
        }
        let text = match other {
            Some(o) => format!("{} / {}", db_number(v), db_number(o)),
            None => db_number(v),
        };
        ui.label(RichText::new(text).size(16.0).color(TEXT_PRIMARY));
    }

    /// Stereo link button of a pair; the second strip of an unlinked pair keeps the space free.
    fn link(&self, ui: &mut Ui, width: f32, param: &str, ch: u16, first_number: u16, linked: bool) {
        if ch % 2 == 1 {
            ui.add_space(24.0 + ui.spacing().item_spacing.y);
            return;
        }
        let label = if linked { "Stereo".into() } else { format!("Link {}+{}", first_number, first_number + 1) };
        // The rig drops the link at once when only one of the two uses its front jack.
        let split = param == "InputLinkBack" && names::front_in_use(self.snap, ch) != names::front_in_use(self.snap, ch + 1);
        let hint = match (linked, split) {
            (true, _) => "Linked as a stereo pair. Click to separate.",
            (_, true) => "The 16Rig cannot link these while one uses its front jack and the other its rear jack",
            _ => "Link these two as a stereo pair",
        };
        if toggle_pill(ui, &label, linked, CREAM, Vec2::new(width, 24.0), self.writes && (linked || !split)).on_hover_text(hint).clicked() {
            self.backend.send(BackendCmd::SetLink { name: param.into(), pair: ch / 2, on: !linked });
        }
    }

    fn rear_input(&self, ui: &mut Ui, ch: u16, linked: bool, rename: &mut Option<Rename>) {
        let width = ui.available_width();
        let color = strip_color(self.snap, ch);
        let pair = [ch, ch + 1];
        let channels = if linked { &pair[..] } else { &pair[..1] };
        let custom = |c| names::input_custom(self.snap, c);
        let (title, below) = if linked {
            (names::pair_label(custom(ch), custom(ch + 1), "Input", ch + 1), format!("{}–{} stereo", ch + 1, ch + 2))
        } else {
            (names::input_label(self.snap, ch), (ch + 1).to_string())
        };
        // Inputs 1 to 4 are shared with the front: dim the strip whose jack is not the one in use.
        let front = names::front_in_use(self.snap, ch);
        let (below, color) = if front { (format!("{below}, front in use"), BORDER_STRONG) } else { (below, color) };
        let plate = name_plate(ui, width, 8.0, &title, &below, color, linked);
        names::rename_on_double_click(plate, rename, self.snap, names::input_param(ch), format!("Input {}", ch + 1));

        let pad = ("Pad", "Pad: for consumer-level gear", "ConsumerModeBackLine", channels, ACCENT_BLUE);
        let hpf = ("HPF", "High-pass filter", "HpfBackLine", channels, ACCENT_BLUE);
        self.flags(ui, width, &[pad, hpf]);
        if linked {
            // The rig has one switch for a linked pair: it always inverts the left side.
            self.flags(ui, width, &[("Ø left", "Invert the phase of the left side", "PhaseBackLine", &pair[..1], ACCENT_BLUE)]);
        } else {
            self.flags(ui, width, &[("Ø", "Invert the phase", "PhaseBackLine", &pair[..1], ACCENT_BLUE)]);
        }
        self.link(ui, width, "InputLinkBack", ch, ch + 1, linked);
        // The meter reads whichever jack is in use
        let meter: Vec<usize> = channels.iter().map(|&c| if front { NO_SIGNAL } else { c as usize }).collect();
        self.gain(ui, width, "InputGainBackLine", channels, &meter, (0.0, 12.0, 0.0), 0.1, color);
    }

    fn front_plate(&self, ui: &mut Ui, ch: u16, jack: &str, rename: &mut Option<Rename>) -> (Color32, usize) {
        let used = names::front_in_use(self.snap, ch);
        let color = if used { strip_color(self.snap, ch) } else { BORDER_STRONG };
        let title = names::input_custom(self.snap, ch).unwrap_or_else(|| format!("Front {}", ch + 1));
        let width = ui.available_width();
        let plate = name_plate(ui, width, 8.0, &title, &format!("{} {jack}{}", ch + 1, if used { ", in use" } else { "" }), color, false);
        names::rename_on_double_click(plate, rename, self.snap, names::input_param(ch), format!("Input {}", ch + 1));
        (color, if used { ch as usize } else { NO_SIGNAL })
    }

    fn front_combo(&self, ui: &mut Ui, ch: u16, rename: &mut Option<Rename>, pending: &mut Option<PendingConfirm>) {
        let width = ui.available_width();
        let (color, meter) = self.front_plate(ui, ch, "combo", rename);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (width - 4.0) / 2.0;
            let on = self.get("Act48VFrontMic", ch) != 0.0;
            if toggle_pill(ui, "48V", on, ACCENT_RED, Vec2::new(w, 24.0), self.writes).on_hover_text("Phantom power").clicked() {
                if on {
                    self.set("Act48VFrontMic", &[ch], 0.0);
                } else {
                    *pending = Some(PendingConfirm {
                        title: format!("Turn on 48V for front input {}?", ch + 1),
                        body: "Check first that a condenser mic or other gear that accepts 48V is connected.".into(),
                        command: BackendCmd::SetParam { name: "Act48VFrontMic".into(), index: ch, value: 1.0 },
                    });
                }
            }
            self.flags(ui, w, &[("Inst", "Instrument input", "InstLineMode", &[ch], ACCENT_AMBER)]);
        });
        self.flags(ui, width, &[
            ("Pad", "Pad", "ConsumerModeFrontMic", &[ch], ACCENT_BLUE),
            ("HPF", "High-pass filter", "HpfFrontMic", &[ch], ACCENT_BLUE),
            ("Ø", "Invert the phase", "PhaseFrontMic", &[ch], ACCENT_BLUE),
        ]);
        self.flags(ui, width, &[("Use rear", "Use the rear jack for this input", "ForceRearInput", &[ch], ACCENT_AMBER)]);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let w = width / 2.0;
            for (label, param, meter) in [("Mic", "InputGainFrontMic", &[][..]), ("Line", "InputGainComboFrontLine", &[meter][..])] {
                ui.allocate_ui_with_layout(Vec2::new(w, height), Layout::top_down(Align::Center), |ui| {
                    ui.set_width(w);
                    ui.label(RichText::new(label).size(13.0).color(TEXT_SECONDARY));
                    self.gain(ui, w, param, &[ch], meter, (0.0, 55.0, 0.0), 1.0, color);
                });
            }
        });
    }

    fn front_mini(&self, ui: &mut Ui, ch: u16, rename: &mut Option<Rename>) {
        let width = ui.available_width();
        let (color, meter) = self.front_plate(ui, ch, "mini", rename);
        self.flags(ui, width, &[
            ("Pad", "Pad", "ConsumerModeFrontLine", &[ch], ACCENT_BLUE),
            ("HPF", "High-pass filter", "HpfFrontLine", &[ch], ACCENT_BLUE),
        ]);
        self.flags(ui, width, &[("Ø", "Invert the phase", "PhaseFrontLine", &[ch], ACCENT_BLUE)]);
        self.flags(ui, width, &[("Use rear", "Use the rear jack for this input", "ForceRearInput", &[ch], ACCENT_AMBER)]);
        self.gain(ui, width, "InputGainMiniFrontLine", &[ch - 2], &[meter], (0.0, 12.0, 0.0), 0.1, color);
    }

    fn choice(&self, ui: &mut Ui, label: &str, param: &str, options: &[&str]) {
        let current = (self.get(param, 0).round() as usize).min(options.len() - 1);
        ui.label(RichText::new(label).size(13.0).color(TEXT_SECONDARY));
        ComboBox::from_id_salt(param).width(130.0).selected_text(options[current]).show_ui(ui, |ui| {
            for (i, option) in options.iter().enumerate() {
                if ui.add_enabled(self.writes, egui::SelectableLabel::new(current == i, *option)).clicked() {
                    self.set(param, &[0], i as f32);
                }
            }
        });
        ui.add_space(6.0);
    }

    fn front_outputs(&self, ui: &mut Ui) {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.label(RichText::new("Front outputs").font(bold(17.0)));
            ui.add_space(4.0);
            self.choice(ui, "Outputs 3–4", "FrontOutputMode", &["Line", "Reamp", "Direct thru", "Alt phones"]);
            self.choice(ui, "Headphone type", "DimValPhones", &["> 150 Ω", "50–150 Ω", "< 50 Ω"]);
            let width = ui.available_width();
            self.flags(ui, width, &[("Ground lift", "Lift the ground of the front outputs", "GroundLiftOutputs", &[0], ACCENT_AMBER)]);
            let trim = format_db(self.get("TrimPhones", 0));
            ui.label(RichText::new(format!("Phones trim {trim}")).size(13.0).color(TEXT_DIM)).on_hover_text("Set on the 16Rig");
        });
    }

    /// `first` counts from line output 3 or from ADAT output 1.
    fn output(&self, ui: &mut Ui, adat: bool, ch: u16, linked: bool, rename: &mut Option<Rename>) {
        let width = ui.available_width();
        let (word, number, param, firmware, meter) = if adat {
            ("ADAT", ch + 1, "AdatOutputGain", 12 + ch, 44 + ch as usize)
        } else {
            ("Line", ch + 3, "OutputGain", 2 + ch, 32 + ch as usize)
        };
        let custom = |i| names::custom(self.snap, names::output_param(i));
        let (title, below) = if linked {
            (names::pair_label(custom(firmware), custom(firmware + 1), word, number), format!("{number}–{} stereo", number + 1))
        } else {
            (custom(firmware).unwrap_or_else(|| format!("{word} {number}")), number.to_string())
        };
        let color = if custom(firmware).is_some() { ACCENT_AMBER } else { NEUTRAL };
        let plate = name_plate(ui, width, 8.0, &title, &below, color, linked);
        names::rename_on_double_click(plate, rename, self.snap, names::output_param(firmware), format!("{word} output {number}"));
        if !adat {
            self.link(ui, width, "OutputLink", ch, number, linked);
        }
        let (indexes, meters) = ([ch, ch + 1], [meter, meter + 1]);
        let n = if linked { 2 } else { 1 };
        self.gain(ui, width, param, &indexes[..n], &meters[..n], (-60.0, 0.0, -30.0), 0.1, color);
    }
}

/// Groups channels into strips: linked pairs share one.
fn pairs(range: std::ops::Range<u16>, linked: impl Fn(u16) -> bool) -> Vec<(u16, bool)> {
    range.filter(|&ch| ch % 2 == 0 || !linked(ch - 1)).map(|ch| (ch, ch % 2 == 0 && linked(ch))).collect()
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    view: &mut IoViewState,
    snap: &DeviceSnapshot,
    vu: Option<&VuMeters>,
    backend: &BackendHandle,
    writes: bool,
    pending: &mut Option<PendingConfirm>,
    rename: &mut Option<Rename>,
) {
    let page = Page { snap, vu, backend, writes, orange_db: orange_threshold_db(snap) };
    let title = |text: &str| RichText::new(text).font(bold(15.0)).color(TEXT_SECONDARY);
    // Two rows of strips, each with a 28 px heading
    let height = ((ui.available_height() - 2.0 * 34.0 - 14.0) / 2.0).max(310.0);
    ScrollArea::vertical().id_salt("io_rows").show(ui, |ui| {
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.label(title("Rear inputs"));
        });
        ScrollArea::horizontal().id_salt("rear").show(ui, |ui| {
            let strips = pairs(0..16, |ch| names::linked(snap, ch));
            let width = strip_width(ui.available_width(), &strips);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for (ch, linked) in strips {
                    ui.push_id(("rear", ch), |ui| {
                        panel(ui, if linked { width * 1.5 } else { width }, height, 8, |ui| page.rear_input(ui, ch, linked, rename));
                    });
                }
            });
        });
        ui.add_space(8.0);

        const FRONT_W: f32 = 4.0 * 90.0 + 2.0 * 46.0 + 150.0 + 4.0 * GAP;
        ScrollArea::horizontal().id_salt("front").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(FRONT_W + 24.0, 28.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(FRONT_W + 24.0);
                    ui.label(title("Front panel"));
                });
                ui.label(title("Outputs"));
                for (i, label) in ["Line 3–10", "ADAT 1–8", "ADAT 9–16"].iter().enumerate() {
                    if toggle_pill(ui, label, view.outputs == i, CREAM, Vec2::new(84.0, 26.0), true).clicked() {
                        view.outputs = i;
                    }
                }
            });
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for ch in 0..4u16 {
                    ui.push_id(("front", ch), |ui| {
                        if ch < 2 {
                            panel(ui, 136.0, height, 8, |ui| page.front_combo(ui, ch, rename, pending));
                        } else {
                            panel(ui, 90.0, height, 8, |ui| page.front_mini(ui, ch, rename));
                        }
                    });
                }
                panel(ui, 150.0, height, 10, |ui| page.front_outputs(ui));
                ui.add_space(24.0);
                let adat = view.outputs > 0;
                let range = if view.outputs == 2 { 8..16 } else { 0..8 };
                let strips = pairs(range, |ch| !adat && snap.get("OutputLink", ch & !1).unwrap_or(0.0) != 0.0);
                let width = strip_width(ui.available_width(), &strips);
                for (ch, linked) in strips {
                    ui.push_id(("out", adat, ch), |ui| {
                        panel(ui, if linked { width * 1.5 } else { width }, height, 8, |ui| page.output(ui, adat, ch, linked, rename));
                    });
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn linked_pairs_share_a_strip() {
        assert_eq!(super::pairs(0..6, |ch| ch / 2 == 1), [(0, false), (1, false), (2, true), (4, false), (5, false)]);
    }
}

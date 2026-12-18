//! What inputs and outputs are called, and which of them belong together.

use af16rig_proto::DeviceSnapshot;

/// The rename dialog, while it is open.
pub struct Rename {
    pub param: String,
    pub what: String,
    pub text: String,
}

impl Rename {
    pub fn new(snap: &DeviceSnapshot, param: String, what: String) -> Self {
        let text = custom(snap, Some(param.clone())).unwrap_or_default();
        Self { param, what, text }
    }
}

/// Opens the dialog when a name is double-clicked.
pub fn rename_on_double_click(r: egui::Response, rename: &mut Option<Rename>, snap: &DeviceSnapshot, param: Option<String>, what: String) {
    let Some(param) = param else {
        r.on_hover_text("The 16Rig keeps no names for USB channels");
        return;
    };
    if r.on_hover_text("Double-click to rename").double_clicked() {
        *rename = Some(Rename::new(snap, param, what));
    }
}

/// Mixer channels 0..32 have names on the rig; USB channels do not.
pub fn input_param(ch: u16) -> Option<String> {
    match ch {
        0..16 => Some(format!("AnalogInName{}", ch + 1)),
        16..32 => Some(format!("ADATInName{}", ch - 15)),
        _ => None,
    }
}

/// By the firmware's output index: monitor, line 3 to 10, phones, ADAT, then USB without names.
pub fn output_param(index: u16) -> Option<String> {
    match index {
        0..12 => Some(format!("AnalogOutName{}", index + 1)),
        12..28 => Some(format!("ADATOutName{}", index - 11)),
        _ => None,
    }
}

/// The name given on the rig, or None while it still has its default.
pub fn custom(snap: &DeviceSnapshot, param: Option<String>) -> Option<String> {
    let name = snap.string(&param?).ok()?.trim().to_string();
    // Names are cut at 11 characters, so the default arrives as "ANALOG IN" without its number.
    let upper = name.to_uppercase();
    let default = ["ANALOG IN", "ADAT IN", "ANALOG OUT", "ADAT OUT", "CHANNEL"].iter().any(|d| upper.starts_with(d))
        || ["MONITOR", "PHONES"].contains(&upper.as_str());
    (!name.is_empty() && !default).then_some(name)
}

pub fn input_custom(snap: &DeviceSnapshot, ch: u16) -> Option<String> {
    custom(snap, input_param(ch))
}

/// Stereo link of the rear inputs, set on the preamps.
pub fn linked(snap: &DeviceSnapshot, ch: u16) -> bool {
    ch < 16 && snap.get("InputLinkBack", ch & !1).unwrap_or(0.0) != 0.0
}

/// Whether inputs 1 to 4 (`ch` 0..4) take their signal from the front jacks. The rig switches over when it
/// detects a plug, unless told to use the rear. Bits as read by its firmware (0x08097ee0).
pub fn front_in_use(snap: &DeviceSnapshot, ch: u16) -> bool {
    ch < 4 && front_detected(snap.get("DetectsStatus", 0).unwrap_or(0.0) as u16, ch) && snap.get("ForceRearInput", ch).unwrap_or(0.0) == 0.0
}

/// Two bits for each combo jack (mic, line) and one shared by the mini jack pair.
fn front_detected(detects: u16, ch: u16) -> bool {
    detects & [0b11, 0b110_0000, 0b1_0000, 0b1_0000][usize::from(ch)] != 0
}

/// Linked at the preamps or shown as stereo in the main mix.
fn paired(snap: &DeviceSnapshot, ch: u16) -> bool {
    linked(snap, ch) || snap.get("MainMixChanStereoShow", ch / 2).unwrap_or(0.0) != 0.0
}

/// The channel whose name covers this one: a pair is usually named on its first channel only.
pub fn named_by(snap: &DeviceSnapshot, ch: u16) -> Option<u16> {
    if input_custom(snap, ch).is_some() {
        Some(ch)
    } else {
        (ch % 2 == 1 && paired(snap, ch) && input_custom(snap, ch - 1).is_some()).then(|| ch - 1)
    }
}

pub fn input_label(snap: &DeviceSnapshot, ch: u16) -> String {
    let shared = paired(snap, ch) && input_custom(snap, ch | 1).is_none();
    match named_by(snap, ch).and_then(|c| input_custom(snap, c)) {
        Some(name) if shared => format!("{name} {}", if ch % 2 == 0 { "L" } else { "R" }),
        Some(name) => name,
        None => match ch {
            0..16 => format!("Input {}", ch + 1),
            16..32 => format!("ADAT {}", ch - 15),
            _ => format!("USB {}", ch - 31),
        },
    }
}

/// One label for two neighbours: "TX-6", "Kick / Snare" or "Line 3–4".
pub fn pair_label(left: Option<String>, right: Option<String>, word: &str, first: u16) -> String {
    match (left, right) {
        (Some(l), Some(r)) if l != r => format!("{l} / {r}"),
        (Some(name), _) | (None, Some(name)) => name,
        _ => format!("{word} {first}–{}", first + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use af16rig_proto::{Block, FakeTransport, Rig};

    #[test]
    fn a_linked_pair_shares_its_name() {
        let mut rig = Rig::new(FakeTransport::default());
        rig.set_allow_writes(true);
        rig.write_string(Block::Names, 10, "TX-6").unwrap();
        rig.write_string(Block::Names, 12, "ANALOG IN").unwrap();
        let labels = |rig: &Rig<FakeTransport>| {
            let snap = rig.snapshot().unwrap();
            [10, 11, 12].map(|ch| input_label(&snap, ch))
        };
        assert_eq!(labels(&rig), ["TX-6", "Input 12", "Input 13"]);
        rig.set_link("InputLinkBack", 5, true).unwrap();
        assert_eq!(labels(&rig), ["TX-6 L", "TX-6 R", "Input 13"]);
        rig.write_string(Block::Names, 11, "Synth").unwrap();
        assert_eq!(labels(&rig), ["TX-6", "Synth", "Input 13"]);
        assert_eq!(output_param(2).unwrap(), "AnalogOutName3");
        assert_eq!(output_param(27).unwrap(), "ADATOutName16");
        assert_eq!(output_param(28), None);
        // 2 is what the rig reports with one plug in the front of input 1
        assert_eq!([0, 1, 2, 3].map(|ch| front_detected(2, ch)), [true, false, false, false]);
        assert_eq!([0, 1, 2, 3].map(|ch| front_detected(16, ch)), [false, false, true, true]);
    }
}

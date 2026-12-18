//! Bank 1 snapshot words for parameters 5..=16. Bitfield reads use a word
//! index and return 16 packed bits. Writes use a bit index and 0/1
//! according to static analysis. Use Rig helpers for individual reads.
use serde::{Deserialize, Serialize};
pub const INPUTS: [&str; 11] = [
    "DIN 1",
    "USB Computer 1",
    "USB Computer 2",
    "USB Computer 3",
    "USB Computer 4",
    "USB Host 1",
    "USB Host 2",
    "USB Host 3",
    "USB Host 4",
    "USB Host 5",
    "Mixer Control",
];
pub const OUTPUTS: [&str; 9] = [
    "USB Device Jack 1",
    "USB Device Jack 2",
    "USB Device Jack 3",
    "USB Device Jack 4",
    "USB Host Jack 1",
    "DIN 1",
    "DIN 2",
    "DIN Clock",
    "AFSS Mixer Ctrl",
];
pub const PARAMS: [&str; 12] = [
    "MidiPreferredMode",
    "MidiUsbHostCableNumber",
    "MidiDinClockMode",
    "MidiSourceUsbDeviceJack1",
    "MidiSourceUsbDeviceJack2",
    "MidiSourceUsbDeviceJack3",
    "MidiSourceUsbDeviceJack4",
    "MidiSourceUsbHostJack1",
    "MidiSourceDinJack1",
    "MidiSourceDinJack2",
    "MidiSourceDinClock",
    "MidiSourceAfssMixerCtrl",
];
pub const ACTIVITY_PARAM_NAME: &str = "MidiActivity"; // Resolve through the Bank 0 protocol table.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u16)]
pub enum DinClockMode {
    #[default]
    Ppqn4,
    Ppqn24,
    Ppqn48,
    Korg,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u16)]
pub enum MidiPreferredMode {
    #[default]
    Standalone,
    Hosted,
}
pub fn encode_mask(inputs: &[usize]) -> Result<u16, String> {
    let mut mask = 0;
    for &i in inputs {
        if i >= INPUTS.len() {
            return Err(format!("Unknown MIDI input {i}"));
        }
        mask |= 1 << i;
    }
    Ok(mask)
}
pub fn decode_mask(mask: u16) -> Vec<usize> {
    (0..INPUTS.len()).filter(|i| mask & (1 << i) != 0).collect()
}
/// Raw active bit indices, including unknown bits. See activity_label.
pub fn decode_activity(raw: u16) -> Vec<usize> {
    (0..16).filter(|i| raw & (1 << i) != 0).collect()
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiRouting {
    pub preferred_mode: MidiPreferredMode,
    pub usb_host_cable_number: u16,
    pub din_clock_mode: DinClockMode,
    pub masks: [u16; 8],
    /// XML value field, not a 16-element bitfield like parameters 8..15.
    pub mixer_ctrl: u16,
}
/// One Bank 1 parameter change for an individual transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiChange {
    pub param_id: u16,
    pub sub_index: u16,
    pub value: u16,
}

/// 16Rig manual 2.0.3 §8.7.2. Sync cannot merge DIN and USB Host clocks.
/// Check proposed settings without preventing inspection of raw device snapshots.
pub fn validate_standalone_sync(mask: u16) -> Result<(), String> {
    const DIN: u16 = 1;
    const HOSTS: u16 = 0b11111 << 5;
    if mask & DIN != 0 && mask & HOSTS != 0 {
        return Err("Standalone Sync cannot combine DIN and USB Host timing".into());
    }
    Ok(())
}

impl MidiRouting {
    /// Compare packed snapshots without performing any I/O. All 16 bits are
    /// represented, including bits beyond the 11 named UI inputs.
    pub fn changes_to(&self, desired: &Self) -> Vec<MidiChange> {
        let mut changes = Vec::new();
        for (i, (old, new)) in self
            .to_words()
            .into_iter()
            .zip(desired.to_words())
            .enumerate()
        {
            let param_id = 5 + i as u16;
            if old == new {
                continue;
            }
            if (8..=15).contains(&param_id) {
                for sub_index in 0..16 {
                    if (old ^ new) & (1 << sub_index) != 0 {
                        changes.push(MidiChange {
                            param_id,
                            sub_index,
                            value: (new >> sub_index) & 1,
                        });
                    }
                }
            } else {
                changes.push(MidiChange {
                    param_id,
                    sub_index: 0,
                    value: new,
                });
            }
        }
        changes
    }

    pub fn from_words(w: [u16; 12]) -> Result<Self, String> {
        let preferred_mode = match w[0] {
            0 => MidiPreferredMode::Standalone,
            1 => MidiPreferredMode::Hosted,
            _ => return Err("Invalid MIDI mode".into()),
        };
        let din_clock_mode = match w[2] {
            0 => DinClockMode::Ppqn4,
            1 => DinClockMode::Ppqn24,
            2 => DinClockMode::Ppqn48,
            3 => DinClockMode::Korg,
            _ => return Err("Invalid DIN clock".into()),
        };
        Ok(Self {
            preferred_mode,
            usb_host_cable_number: w[1],
            din_clock_mode,
            masks: w[3..11].try_into().unwrap(),
            mixer_ctrl: w[11],
        })
    }
    pub fn to_words(&self) -> [u16; 12] {
        let mut w = [0; 12];
        w[0] = self.preferred_mode as u16;
        w[1] = self.usb_host_cable_number;
        w[2] = self.din_clock_mode as u16;
        w[3..11].copy_from_slice(&self.masks);
        w[11] = self.mixer_ctrl;
        w
    }
    pub fn set_route(&mut self, output: usize, input: usize, on: bool) -> Result<(), String> {
        let mask = self
            .masks
            .get_mut(output)
            .ok_or("Expected a mask output (0..7)")?;
        let bit = encode_mask(&[input])?;
        if on {
            if output == 7 && self.preferred_mode == MidiPreferredMode::Standalone {
                validate_standalone_sync(*mask | bit)?;
            }
            *mask |= bit
        } else {
            *mask &= !bit
        }
        Ok(())
    }
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn individual_changes() {
        let mut old = MidiRouting::default();
        old.masks[0] = 0x8001;
        let mut new = old.clone();
        new.masks[0] = 0x8004;
        new.masks[7] = 0x8000;
        new.mixer_ctrl = 0x1234;
        assert!(old.changes_to(&old).is_empty());
        let changes: Vec<_> = old
            .changes_to(&new)
            .into_iter()
            .map(|c| (c.param_id, c.sub_index, c.value))
            .collect();
        assert_eq!(
            changes,
            [(8, 0, 0), (8, 2, 1), (15, 15, 1), (16, 0, 0x1234)]
        );
    }
    #[test]
    fn snapshot() {
        let w = [1, 3, 2, 0, 1, 2, 3, 4, 5, 6, 0x8000, 5];
        let mut m = MidiRouting::from_words(w).unwrap();
        assert_eq!(m.to_words(), w);
        assert_eq!(m.din_clock_mode, DinClockMode::Ppqn48);
        m.set_route(7, 10, true).unwrap();
        assert_eq!(m.to_words()[10], 0x8400);
        assert!(m.set_route(8, 0, true).is_err());
        assert!(m.set_route(0, 11, true).is_err());
        m.set_route(7, 10, false).unwrap();
        assert_eq!(m.to_words(), w);
        assert_eq!(MidiRouting::from_json(&m.to_json().unwrap()).unwrap(), m);
        assert!(MidiRouting::from_words([4; 12]).is_err());
    }
    #[test]
    fn standalone_sync() {
        for host in 5..=9 {
            let mut m = MidiRouting::default();
            m.set_route(7, host, true).unwrap();
            assert!(m.set_route(7, 0, true).is_err());
            assert_eq!(m.masks[7], 1 << host);
            m.set_route(7, host, false).unwrap();
            m.set_route(7, 0, true).unwrap();
            assert!(m.set_route(7, host, true).is_err());
            m.set_route(5, 0, true).unwrap();
            m.set_route(5, host, true).unwrap();
        }
    }
    #[test]
    fn masks() {
        for m in 0..2048 {
            assert_eq!(encode_mask(&decode_mask(m)).unwrap(), m)
        }
        assert_eq!(decode_activity(0x8101), [0, 8, 15]);
    }
}

/// Static 2.0.1.90 port assignments, relative to the rig. Output labels
/// are inferred. See FIRMWARE.md. Keep raw indices for unassigned bits.
pub fn activity_label(bit: usize) -> Option<&'static str> {
    match bit {
        0 => Some("USB Device out"),
        1 => Some("USB Host out"),
        2 => Some("DIN 1 out"),
        3 => Some("DIN 2 out"),
        4 => Some("Sync out"),
        8 => Some("USB Device in"),
        9 => Some("USB Host in"),
        10 => Some("DIN 1 in"),
        _ => None,
    }
}

#[test]
fn activity_directions() {
    let bits = decode_activity(0x8412);
    let labels: Vec<_> = bits.into_iter().map(activity_label).collect();
    assert_eq!(
        labels,
        [
            Some("USB Host out"),
            Some("Sync out"),
            Some("DIN 1 in"),
            None
        ]
    );
    assert_eq!(activity_label(5), None);
}

//! UI order from manual §8.6. Device indices differ for line and phone outputs.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DESTS: [&str; 60] = [
    "SpeakersL",
    "SpeakersR",
    "PhonesL",
    "PhonesR",
    "Analog1",
    "Analog2",
    "Analog3",
    "Analog4",
    "Analog5",
    "Analog6",
    "Analog7",
    "Analog8",
    "ADAT1",
    "ADAT2",
    "ADAT3",
    "ADAT4",
    "ADAT5",
    "ADAT6",
    "ADAT7",
    "ADAT8",
    "ADAT9",
    "ADAT10",
    "ADAT11",
    "ADAT12",
    "ADAT13",
    "ADAT14",
    "ADAT15",
    "ADAT16",
    "USB1",
    "USB2",
    "USB3",
    "USB4",
    "USB5",
    "USB6",
    "USB7",
    "USB8",
    "USB9",
    "USB10",
    "USB11",
    "USB12",
    "USB13",
    "USB14",
    "USB15",
    "USB16",
    "USB17",
    "USB18",
    "USB19",
    "USB20",
    "USB21",
    "USB22",
    "USB23",
    "USB24",
    "USB25",
    "USB26",
    "USB27",
    "USB28",
    "USB29",
    "USB30",
    "USB31",
    "USB32",
];
pub const SOURCES: [&str; 72] = [
    "Analog1", "Analog2", "Analog3", "Analog4", "Analog5", "Analog6", "Analog7", "Analog8",
    "Analog9", "Analog10", "Analog11", "Analog12", "Analog13", "Analog14", "Analog15", "Analog16",
    "ADAT1", "ADAT2", "ADAT3", "ADAT4", "ADAT5", "ADAT6", "ADAT7", "ADAT8", "ADAT9", "ADAT10",
    "ADAT11", "ADAT12", "ADAT13", "ADAT14", "ADAT15", "ADAT16", "USB1", "USB2", "USB3", "USB4",
    "USB5", "USB6", "USB7", "USB8", "USB9", "USB10", "USB11", "USB12", "USB13", "USB14", "USB15",
    "USB16", "USB17", "USB18", "USB19", "USB20", "USB21", "USB22", "USB23", "USB24", "USB25",
    "USB26", "USB27", "USB28", "USB29", "USB30", "USB31", "USB32", "MainMixL", "MainMixR",
    "AuxSend1", "AuxSend2", "AuxSend3", "AuxSend4", "CueL", "CueR",
];

/// Group label, first UI index, number of entries.
pub const DEST_GROUPS: [(&str, usize, usize); 6] = [
    ("Monitor", 0, 2),
    ("Phones", 2, 2),
    ("Line", 4, 8),
    ("ADAT 1", 12, 8),
    ("ADAT 2", 20, 8),
    ("USB", 28, 32),
];
pub const SOURCE_GROUPS: [(&str, usize, usize); 7] = [
    ("Analog", 0, 16),
    ("ADAT 1", 16, 8),
    ("ADAT 2", 24, 8),
    ("USB", 32, 32),
    ("Main", 64, 2),
    ("Aux", 66, 4),
    ("Cue", 70, 2),
];

pub fn dest_index(name: &str) -> Option<u16> {
    let i = DESTS.iter().position(|&d| d == name)? as u16;
    Some(match i {
        2..=3 => i + 8,
        4..=11 => i - 2,
        _ => i,
    })
}
pub fn dest_name(index: u16) -> Option<&'static str> {
    let i = match index {
        2..=9 => index + 2,
        10..=11 => index - 8,
        _ => index,
    };
    DESTS.get(i as usize).copied()
}
pub const SOURCE_OFF: u16 = 0xf0;
pub fn source_id(name: &str) -> Option<u16> {
    if name == "Off" {
        return Some(SOURCE_OFF);
    }
    let i = SOURCES.iter().position(|&s| s == name)? as u16;
    match i {
        0..=31 => Some(0x40 + i),
        32..=63 => Some(0x80 + i - 32),
        64..=69 => Some(0xc0 + i - 64),
        _ => None,
    }
}
pub fn source_name(id: u16) -> Option<&'static str> {
    if id == SOURCE_OFF {
        return Some("Off");
    }
    SOURCES.into_iter().find(|s| source_id(s) == Some(id))
}
pub fn display_label(d: &str) -> String {
    match dest_index(d) {
        Some(i @ 2..=9) => format!("Line {}", i + 1),
        _ => d
            .replace("Speakers", "Monitor ")
            .replace("Phones", "Phones "),
    }
}
/// Bank 1 CueSelectionL/R use a bit per firmware destination, separate from
/// OutputSourceSelection. Do not overwrite the underlying source for a Cue.
pub fn cue_bit(dest: &str, source: &str) -> Option<(u16, u16)> {
    let param = match source {
        "CueL" => 93,
        "CueR" => 94,
        _ => return None,
    };
    Some((param, dest_index(dest)?))
}
pub fn decode_route(
    index: u16,
    source: u16,
    left: u64,
    right: u64,
) -> Result<&'static str, String> {
    dest_name(index).ok_or("Invalid destination")?;
    let bit = 1u64 << index;
    match (left & bit != 0, right & bit != 0) {
        (true, true) => Err(format!("Conflicting Cue bits at {index}")),
        (true, false) => Ok("CueL"),
        (false, true) => Ok("CueR"),
        _ => source_name(source).ok_or_else(|| format!("Unknown source {source:#x}")),
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RoutePlan(pub BTreeMap<String, String>);
impl RoutePlan {
    pub fn validate(&self) -> Result<(), String> {
        for (d, s) in &self.0 {
            if dest_index(d).is_none() || (s != "Off" && !SOURCES.contains(&s.as_str())) {
                return Err(format!("Unknown route {d} from {s}"));
            }
        }
        Ok(())
    }
    /// Sparse plans leave all omitted destinations alone.
    pub fn diff(&self, desired: &Self) -> Self {
        Self(
            desired
                .0
                .iter()
                .filter(|(d, s)| self.0.get(*d) != Some(*s))
                .map(|(d, s)| (d.clone(), s.clone()))
                .collect(),
        )
    }
    pub fn fill_sequential(&mut self, dest: &str, src: &str, count: usize) -> Result<(), String> {
        let d = DESTS
            .iter()
            .position(|&v| v == dest)
            .ok_or("Invalid destination")?;
        let s = SOURCES
            .iter()
            .position(|&v| v == src)
            .ok_or("Invalid source")?;
        if count > DESTS.len() - d || count > SOURCES.len() - s {
            return Err("Fill exceeds matrix".into());
        }
        for i in 0..count {
            self.0.insert(DESTS[d + i].into(), SOURCES[s + i].into());
        }
        Ok(())
    }
    pub fn from_json(json: &str) -> Result<Self, String> {
        let plan: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        plan.validate()?;
        Ok(plan)
    }
    pub fn to_json(&self) -> Result<String, String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }
    pub fn xml_cell_names(&self) -> Vec<String> {
        self.0
            .iter()
            .filter(|(_, s)| s.as_str() != "Off")
            .map(|(d, s)| format!("Matrix_{d}_{s}"))
            .collect()
    }
    pub fn display_label(d: &str) -> String {
        display_label(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping() {
        for d in DESTS {
            assert_eq!(dest_name(dest_index(d).unwrap()), Some(d));
        }
        for s in &SOURCES[..70] {
            assert_eq!(source_name(source_id(s).unwrap()), Some(*s));
        }
        assert_eq!(dest_index("Analog8"), Some(9));
        assert_eq!(display_label("Analog8"), "Line 10");
        assert_eq!(source_id("ADAT16"), Some(0x5f));
        assert_eq!(source_id("USB32"), Some(0x9f));
        assert_eq!(source_id("AuxSend4"), Some(0xc5));
        assert_eq!(source_id("CueL"), None);
        assert_eq!(cue_bit("PhonesL", "CueR"), Some((94, 10)));
        assert_eq!(decode_route(59, 0, 1 << 59, 0).unwrap(), "CueL");
        assert!(decode_route(0, 0, 1, 1).is_err());
    }
    #[test]
    fn plan() {
        let mut a = RoutePlan::from_json(r#"{"Analog1":"USB1","PhonesL":"CueL"}"#).unwrap();
        let mut b = RoutePlan::default();
        b.fill_sequential("Analog1", "USB1", 8).unwrap();
        assert_eq!(a.diff(&b).0.len(), 7);
        assert!(a.fill_sequential("USB32", "USB1", usize::MAX).is_err());
        assert_eq!(
            a.xml_cell_names(),
            ["Matrix_Analog1_USB1", "Matrix_PhonesL_CueL"]
        );
        assert_eq!(RoutePlan::from_json(&a.to_json().unwrap()).unwrap(), a);
        assert!(RoutePlan::from_json(r#"{"Analog9":"USB1"}"#).is_err());
    }
}

/// Packed routing state from Bank 1. Bits 60..63 are preserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteState {
    pub selections: [u16; 60],
    pub cue_left: u64,
    pub cue_right: u64,
}
impl RouteState {
    pub fn plan(&self) -> Result<RoutePlan, String> {
        let mut plan = RoutePlan::default();
        for dest in DESTS {
            let i = dest_index(dest).unwrap();
            let source = decode_route(
                i,
                self.selections[i as usize],
                self.cue_left,
                self.cue_right,
            )?;
            plan.0.insert(dest.to_owned(), source.to_owned());
        }
        Ok(plan)
    }
    /// Apply a sparse plan in memory. A cue overrides the underlying selection.
    pub fn with_plan(&self, plan: &RoutePlan) -> Result<Self, String> {
        plan.validate()?;
        let mut next = self.clone();
        for (d, s) in &plan.0 {
            let index = dest_index(d).ok_or("Unknown destination")?;
            let bit = 1u64 << index;
            next.cue_left &= !bit;
            next.cue_right &= !bit;
            match s.as_str() {
                "CueL" => next.cue_left |= bit,
                "CueR" => next.cue_right |= bit,
                _ => next.selections[index as usize] = source_id(s).ok_or("Unknown source")?,
            }
        }
        Ok(next)
    }
}
#[test]
fn cue_override() {
    let start = RouteState {
        selections: [0x40; 60],
        cue_left: 1 << 63,
        cue_right: 1 << 10,
    };
    let next = start
        .with_plan(&RoutePlan::from_json(r#"{"PhonesL":"CueL","Analog1":"USB32"}"#).unwrap())
        .unwrap();
    assert_eq!(next.cue_left, (1 << 63) | (1 << 10));
    assert_eq!(next.cue_right, 0);
    assert_eq!(next.selections[2], 0x9f);
    assert_eq!(next.selections[10], 0x40);
    assert_eq!(next.plan().unwrap().0["PhonesL"], "CueL");
    let final_state = next
        .with_plan(&RoutePlan::from_json(r#"{"PhonesL":"MainMixR"}"#).unwrap())
        .unwrap();
    assert_eq!(final_state.cue_left, 1 << 63);
    assert_eq!(final_state.plan().unwrap().0["PhonesL"], "MainMixR");
}

#[test]
fn disconnected_routes() {
    let state = RouteState {
        selections: [0xf0; 60],
        cue_left: 0,
        cue_right: 0,
    };
    let plan = state.plan().unwrap();
    assert_eq!(plan.0.len(), 60);
    assert_eq!(plan.0["PhonesL"], "Off");
    assert!(plan.xml_cell_names().is_empty());
    assert_eq!(
        state
            .with_plan(&RoutePlan::from_json(&plan.to_json().unwrap()).unwrap())
            .unwrap(),
        state
    );
    assert!(decode_route(60, 0xa0, 0, 0).is_err());
    assert!(decode_route(61, 0xa1, 0, 0).is_err());
}

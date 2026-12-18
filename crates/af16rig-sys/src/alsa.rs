//! ALSA discovery and UAC2 clock controls. No vendor transfers.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Error, ErrorKind, Result},
    path::Path,
    process::Command,
    str::FromStr,
    sync::Mutex,
};

const SELECTOR: &str = "ARTURIA Clock Selector Clock Source";
fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, message.to_owned())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClockSource {
    Internal,
    Adat,
    Word,
}
impl FromStr for ClockSource {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "internal" => Ok(Self::Internal),
            "adat" => Ok(Self::Adat),
            "word" => Ok(Self::Word),
            _ => Err(format!("Unknown clock {s}")),
        }
    }
}
impl std::fmt::Display for ClockSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Internal => "internal",
            Self::Adat => "adat",
            Self::Word => "word",
        })
    }
}
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamInfo {
    pub status: String,
    pub hz: Option<u32>,
    pub channels_by_hz: BTreeMap<u32, u32>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlsaSnapshot {
    pub card: u32,
    pub midi_cards: Vec<u32>,
    pub clock: ClockSource,
    pub options: BTreeMap<ClockSource, u32>,
    pub validity: BTreeMap<ClockSource, bool>,
    pub streams: BTreeMap<String, StreamInfo>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cards {
    pub audio: Vec<u32>,
    pub midi: Vec<u32>,
}
pub fn discover_at(root: &Path) -> Result<Cards> {
    let mut cards = Cards::default();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let Some(n) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_prefix("card"))
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let id = match fs::read_to_string(entry.path().join("usbid")) {
            Ok(s) => s,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        match id.trim() {
            "1c75:af20" => cards.audio.push(n),
            "1c75:af21" => cards.midi.push(n),
            _ => {}
        }
    }
    cards.audio.sort_unstable();
    cards.midi.sort_unstable();
    Ok(cards)
}
pub fn discover_cards() -> Result<Cards> {
    discover_at(Path::new("/proc/asound"))
}
pub fn parse_streams(text: &str) -> BTreeMap<String, StreamInfo> {
    let mut streams = BTreeMap::new();
    let mut section = None;
    let mut channels = None;
    for line in text.lines().map(str::trim) {
        if matches!(line, "Playback:" | "Capture:") {
            let key = line.trim_end_matches(':').to_lowercase();
            streams.insert(
                key.clone(),
                StreamInfo {
                    status: "Unknown".into(),
                    ..Default::default()
                },
            );
            section = Some(key);
            channels = None;
            continue;
        }
        let Some(info) = section.as_ref().and_then(|k| streams.get_mut(k)) else {
            continue;
        };
        if let Some(s) = line.strip_prefix("Status:") {
            info.status = s.trim().into()
        }
        if let Some(s) = line.strip_prefix("Momentary freq =") {
            info.hz = s.split_whitespace().next().and_then(|v| v.parse().ok())
        }
        if let Some(s) = line.strip_prefix("Channels:") {
            channels = s.trim().parse().ok()
        }
        if let Some(s) = line.strip_prefix("Rates:") {
            if let Some(count) = channels.take() {
                for hz in s.split(',').filter_map(|v| v.trim().parse::<u32>().ok()) {
                    info.channels_by_hz.insert(hz, count);
                }
            }
        }
    }
    streams
}
fn clock_label(s: &str) -> Option<ClockSource> {
    s.strip_prefix("ARTURIA ")?
        .strip_suffix(" Clock")?
        .parse()
        .ok()
}
pub fn parse_mixer(text: &str, card: u32) -> Result<AlsaSnapshot> {
    let mut options = BTreeMap::new();
    let mut validity = BTreeMap::new();
    let mut selected = None;
    for block in text.split("numid=") {
        let Some(name) = block
            .lines()
            .next()
            .and_then(|s| s.split_once("name='"))
            .and_then(|(_, s)| s.split_once('\''))
            .map(|(s, _)| s)
        else {
            continue;
        };
        let Some(value) = block
            .lines()
            .find_map(|l| l.trim().strip_prefix(": values="))
        else {
            continue;
        };
        if name == SELECTOR {
            selected = value.parse::<u32>().ok();
            for line in block.lines() {
                if let Some((index, label)) = line
                    .trim()
                    .strip_prefix("; Item #")
                    .and_then(|s| s.split_once(" '"))
                {
                    if let (Ok(i), Some(c)) =
                        (index.parse(), clock_label(label.trim_end_matches('\'')))
                    {
                        options.insert(c, i);
                    }
                }
            }
        } else if let Some(c) = name.strip_suffix(" Validity").and_then(clock_label) {
            match value {
                "on" | "off" => {
                    validity.insert(c, value == "on");
                }
                _ => return Err(invalid("Invalid clock validity")),
            }
        }
    }
    let clock = options
        .iter()
        .find_map(|(&c, &i)| (Some(i) == selected).then_some(c))
        .ok_or_else(|| invalid("ALSA clock selector missing or unknown"))?;
    Ok(AlsaSnapshot {
        card,
        clock,
        options,
        validity,
        midi_cards: vec![],
        streams: BTreeMap::new(),
    })
}

impl ClockSource {
    /// ClockSrcValidity sub-index on the matching STM32, independent of amixer order.
    pub fn validity_index(self) -> u16 {
        match self {
            Self::Internal => 0,
            Self::Adat => 1,
            Self::Word => 2,
        }
    }
}
pub trait AlsaBackend: Send + Sync {
    fn snapshot(&self, card: Option<u32>) -> Result<AlsaSnapshot>;
    fn select(&self, card: u32, index: u32, device_valid: Option<bool>) -> Result<()>;
    fn set_clock(&self, source: ClockSource, card: Option<u32>) -> Result<AlsaSnapshot> {
        self.switch_clock(source, card, None)
    }
    /// Pass a fresh ClockSrcValidity reading for this source from the same unit.
    fn set_clock_checked(
        &self,
        source: ClockSource,
        card: Option<u32>,
        device_valid: bool,
    ) -> Result<AlsaSnapshot> {
        self.switch_clock(source, card, Some(device_valid))
    }
    fn switch_clock(
        &self,
        source: ClockSource,
        card: Option<u32>,
        device_valid: Option<bool>,
    ) -> Result<AlsaSnapshot> {
        let before = self.snapshot(card)?;
        if source == before.clock {
            return Ok(before);
        }
        let index = before
            .options
            .get(&source)
            .ok_or_else(|| invalid("Unsupported clock"))?;
        if device_valid == Some(false) || before.validity.get(&source) == Some(&false) {
            return Err(invalid("Invalid clock signal"));
        }
        self.select(before.card, *index, device_valid)?;
        let after = self.snapshot(Some(before.card))?;
        if after.clock != source {
            return Err(invalid("Clock readback mismatch"));
        }
        Ok(after)
    }
}
#[derive(Debug, Default)]
pub struct LinuxAlsaBackend;
fn mixer(card: u32, args: &[&str]) -> Result<String> {
    let out = Command::new("amixer")
        .env("LC_ALL", "C")
        .arg("-c")
        .arg(card.to_string())
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn check_card(cards: &Cards, card: Option<u32>) -> Result<u32> {
    match card {
        Some(c) if cards.audio.contains(&c) => Ok(c),
        None if cards.audio.len() == 1 => Ok(cards.audio[0]),
        _ => Err(Error::new(
            ErrorKind::NotFound,
            format!("Select an AF16Rig card from {:?}", cards.audio),
        )),
    }
}
impl AlsaBackend for LinuxAlsaBackend {
    fn snapshot(&self, card: Option<u32>) -> Result<AlsaSnapshot> {
        let cards = discover_cards()?;
        let n = check_card(&cards, card)?;
        let mut s = parse_mixer(&mixer(n, &["contents"])?, n)?;
        s.midi_cards = cards.midi;
        s.streams = parse_streams(&fs::read_to_string(format!(
            "/proc/asound/card{n}/stream0"
        ))?);
        Ok(s)
    }
    fn select(&self, card: u32, index: u32, device_valid: Option<bool>) -> Result<()> {
        if device_valid != Some(true) {
            return Err(invalid(
                "Clock change requires confirmation from the matching rig ClockSrcValidity signal",
            ));
        }
        check_card(&discover_cards()?, Some(card))?;
        mixer(
            card,
            &["cset", &format!("name='{SELECTOR}'"), &index.to_string()],
        )?;
        Ok(())
    }
}
pub fn snapshot(card: Option<u32>) -> Result<AlsaSnapshot> {
    LinuxAlsaBackend.snapshot(card)
}
pub fn set_clock(source: ClockSource, card: Option<u32>) -> Result<AlsaSnapshot> {
    LinuxAlsaBackend.set_clock(source, card)
}

pub struct MockAlsaBackend {
    state: Mutex<AlsaSnapshot>,
}
impl MockAlsaBackend {
    pub fn new(state: AlsaSnapshot) -> Self {
        Self {
            state: Mutex::new(state),
        }
    }
}
impl Default for MockAlsaBackend {
    fn default() -> Self {
        use ClockSource::*;
        let stream = StreamInfo {
            status: "Running".into(),
            hz: Some(48000),
            channels_by_hz: BTreeMap::from([
                (44100, 34),
                (48000, 34),
                (88200, 18),
                (96000, 18),
                (176400, 10),
                (192000, 10),
            ]),
        };
        Self::new(AlsaSnapshot {
            card: 3,
            midi_cards: vec![4],
            clock: Internal,
            options: BTreeMap::from([(Internal, 0), (Adat, 1), (Word, 2)]),
            validity: BTreeMap::from([(Internal, true), (Adat, true), (Word, true)]),
            streams: BTreeMap::from([
                ("playback".into(), stream.clone()),
                ("capture".into(), stream),
            ]),
        })
    }
}
impl AlsaBackend for MockAlsaBackend {
    fn snapshot(&self, card: Option<u32>) -> Result<AlsaSnapshot> {
        let s = self.state.lock().unwrap();
        if card.is_some_and(|c| c != s.card) {
            return Err(invalid("Wrong mock card"));
        }
        Ok(s.clone())
    }
    fn select(&self, card: u32, index: u32, _device_valid: Option<bool>) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        if s.card != card {
            return Err(invalid("Wrong mock card"));
        }
        s.clock = s
            .options
            .iter()
            .find_map(|(&c, &i)| (i == index).then_some(c))
            .ok_or_else(|| invalid("Unknown mock clock index"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ClockSource::*;
    #[test]
    fn discovery() {
        let path = std::env::temp_dir().join(format!(
            "af16rig-sys-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        for (n, id) in [
            (12, "1c75:af20"),
            (4, "1c75:af21"),
            (3, "1c75:af20"),
            (9, "1c75:0601"),
        ] {
            let dir = path.join(format!("card{n}"));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("usbid"), format!("{id}\n")).unwrap();
        }
        let cards = discover_at(&path).unwrap();
        fs::remove_dir_all(path).unwrap();
        assert_eq!(cards.audio, [3, 12]);
        assert_eq!(cards.midi, [4]);
        assert!(check_card(&cards, None).is_err());
        assert_eq!(check_card(&cards, Some(12)).unwrap(), 12);
        assert!(check_card(&cards, Some(4)).is_err());
    }
    #[test]
    fn streams() {
        let data = parse_streams(
            "Playback:
 Status: Running
 Momentary freq = 48000 Hz (0x6.0000)
 Channels: 34
 Endpoint: 0x01
 Rates: 44100, 48000
 Channels: 18
 Rates: 88200, 96000
 Capture:
 Status: Stop
 Channels: 10
 Rates: 176400, 192000",
        );
        assert_eq!(data["playback"].hz, Some(48000));
        assert_eq!(data["playback"].channels_by_hz[&96000], 18);
        assert_eq!(data["capture"].status, "Stop");
        assert_eq!(data["capture"].hz, None);
        assert_eq!(data["capture"].channels_by_hz.len(), 2);
    }
    #[test]
    fn clocks() {
        let s = parse_mixer(
            "numid=2,iface=CARD,name='ARTURIA ADAT Clock Validity'
 : values=off
numid=4,iface=MIXER,name='ARTURIA Clock Selector Clock Source'
 ; Item #0 'ARTURIA Internal Clock'
 ; Item #1 'ARTURIA WORD Clock'
 ; Item #2 'ARTURIA ADAT Clock'
 : values=0",
            7,
        )
        .unwrap();
        assert_eq!(s.options[&Word], 1);
        assert_eq!(s.clock, Internal);
        assert_eq!(s.validity.get(&Adat), Some(&false));
        let mock = MockAlsaBackend::new(s);
        assert!(mock.set_clock(Adat, None).is_err());
        assert!(mock.set_clock(Internal, Some(4)).is_err());
        assert_eq!(mock.set_clock(Word, None).unwrap().clock, Word);
        assert!(parse_mixer("", 0).is_err());
    }
    #[test]
    fn readback() {
        struct Stuck;
        impl AlsaBackend for Stuck {
            fn snapshot(&self, card: Option<u32>) -> Result<AlsaSnapshot> {
                MockAlsaBackend::default().snapshot(card)
            }
            fn select(&self, _: u32, _: u32, _: Option<bool>) -> Result<()> {
                Ok(())
            }
        }
        assert!(Stuck
            .set_clock(Adat, None)
            .unwrap_err()
            .to_string()
            .contains("readback"));
        let s = Stuck.set_clock(Internal, None).unwrap();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<AlsaSnapshot>(&json).unwrap(), s);
    }
}

#[test]
fn device_clock_veto() {
    let mock = MockAlsaBackend::default();
    assert!(mock
        .set_clock_checked(ClockSource::Adat, None, false)
        .is_err());
    assert_eq!(mock.snapshot(None).unwrap().clock, ClockSource::Internal);
    assert_eq!(
        mock.set_clock_checked(ClockSource::Adat, None, true)
            .unwrap()
            .clock,
        ClockSource::Adat
    );
    assert_eq!(ClockSource::Word.validity_index(), 2);
}

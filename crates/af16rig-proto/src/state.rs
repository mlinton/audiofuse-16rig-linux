use crate::meters::{VuMeters, CHANNELS};
use crate::params::{param_by_id, param_by_name, ParamKind, ParamSpec, PARAMS};
use crate::wire::*;
use serde::Serialize;
use std::{thread::sleep, time::Duration};

pub const PRESET_SLOTS: u16 = 8;
/// Held by every unused output on the live device.
pub const SOURCE_OFF: u16 = 0xF0;

pub struct Rig<T: Transport> {
    transport: T,
    allow_writes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PresetInfo {
    /// 1..=8.
    pub slot: u16,
    pub name: String,
    pub current: bool,
}

/// All four banks, read once. Lookups need no further USB traffic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSnapshot {
    banks: [Vec<u8>; 4],
}

fn spec(name: &str) -> Result<&'static ParamSpec, ProtoError> {
    param_by_name(name).ok_or_else(|| ProtoError::UnknownParam(name.into()))
}

fn spec_by_id(block: Block, param_id: u16) -> Result<&'static ParamSpec, ProtoError> {
    param_by_id(block, param_id).ok_or_else(|| ProtoError::UnknownParam(format!("{block:?}/{param_id}")))
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Bits that Arturia's app writes as a pair, as (first bit, number of bits).
fn link_bits(p: &ParamSpec, pair: u16) -> Result<[u16; 2], ProtoError> {
    if !matches!(p.name, "InputLinkBack" | "OutputLink") {
        return Err(ProtoError::InvalidArgument("link parameter"));
    }
    let first = pair.saturating_mul(2);
    p.check_index(first)?;
    Ok([first, first + 1])
}

impl<T: Transport> Rig<T> {
    /// Read-only until `set_allow_writes(true)`.
    pub fn new(transport: T) -> Self {
        Self { transport, allow_writes: false }
    }

    pub fn set_allow_writes(&mut self, allow: bool) {
        self.allow_writes = allow;
    }

    pub fn allows_writes(&self) -> bool {
        self.allow_writes
    }

    fn read(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError> {
        let data = self.transport.control_in(req, value, index, len)?;
        if data.len() != len {
            return Err(ProtoError::ShortRead { req, got: data.len(), want: len });
        }
        Ok(data)
    }

    fn write(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError> {
        if !self.allow_writes {
            return Err(ProtoError::WritesDisabled);
        }
        self.transport.control_out(req, value, index, data)
    }

    /// Reads are indexed by word, unlike writes, which take a bit number for the bit kinds.
    /// The device does not check the index: past the end it returns whatever memory follows.
    pub fn read_raw(&self, block: Block, param_id: u16, index: u16) -> Result<u16, ProtoError> {
        let p = spec_by_id(block, param_id)?;
        p.check_index(index)?;
        let (word, bit) = p.locate(index);
        let data = self.read(READ_PARAM + block as u8, param_id, word as u16 - p.word_offset, 2)?;
        let raw = u16::from_le_bytes([data[0], data[1]]);
        Ok(bit.map_or(raw, |b| raw >> b & 1))
    }

    /// Checks the parameter, index and range, writes, and returns the value read back.
    /// The device applies writes late, so this waits up to 300 ms for the new value. A result that
    /// differs from `raw` means it was not applied yet (48V takes seconds) or was refused.
    pub fn write_raw(&self, block: Block, param_id: u16, index: u16, raw: u16) -> Result<u16, ProtoError> {
        let p = spec_by_id(block, param_id)?;
        if !p.writable {
            return Err(ProtoError::ReadOnlyParam(p.name));
        }
        p.check_index(index)?;
        p.check_value(match p.kind {
            ParamKind::InvertedBit => f32::from(raw),
            _ => p.decode(raw),
        })?;
        self.write(WRITE_PARAM + block as u8, param_id, index, &raw.to_le_bytes())?;
        let mut now = self.read_raw(block, param_id, index)?;
        for _ in 0..30 {
            if now == raw {
                break;
            }
            sleep(Duration::from_millis(10));
            now = self.read_raw(block, param_id, index)?;
        }
        Ok(now)
    }

    pub fn get(&self, name: &str, index: u16) -> Result<f32, ProtoError> {
        let p = spec(name)?;
        if p.kind == ParamKind::String {
            return Err(ProtoError::InvalidArgument("numeric read of a text parameter"));
        }
        p.check_index(index)?;
        Ok(p.decode(self.read_raw(p.block, p.param_id, index)?))
    }

    pub fn set(&self, name: &str, index: u16, value: f32) -> Result<f32, ProtoError> {
        let p = spec(name)?;
        Ok(p.decode(self.write_raw(p.block, p.param_id, index, p.encode(value)?)?))
    }

    pub fn read_string(&self, block: Block, param_id: u16, max_len: usize) -> Result<String, ProtoError> {
        Ok(text(&self.read(READ_STRING + block as u8, param_id, 0, max_len)?))
    }

    pub fn write_string(&self, block: Block, param_id: u16, s: &str) -> Result<(), ProtoError> {
        let p = spec_by_id(block, param_id)?;
        if !p.writable || p.kind != ParamKind::String {
            return Err(ProtoError::ReadOnlyParam(p.name));
        }
        // Arturia's app sends the terminating NUL, so it has to fit too.
        let max = p.max as usize - 1;
        if s.len() > max || !s.bytes().all(|b| (0x20..0x7F).contains(&b)) {
            return Err(ProtoError::InvalidText { name: p.name, max });
        }
        let mut data = s.as_bytes().to_vec();
        data.push(0);
        self.write(WRITE_STRING + block as u8, param_id, 0, &data)
    }

    pub fn read_bank(&self, block: Block) -> Result<Vec<u8>, ProtoError> {
        self.read(READ_BANK + block as u8, 0, 0, block.size())
    }

    pub fn snapshot(&self) -> Result<DeviceSnapshot, ProtoError> {
        let [a, b, c, d] = Block::ALL.map(|b| self.read_bank(b));
        Ok(DeviceSnapshot { banks: [a?, b?, c?, d?] })
    }

    pub fn read_meters(&self) -> Result<VuMeters, ProtoError> {
        let data = self.read(READ_METERS, 0, 0, CHANNELS * 2)?;
        VuMeters::from_bytes(&data).ok_or(ProtoError::InvalidArgument("meter data"))
    }

    /// Returns the source read back. Cue L/R are not sources here.
    pub fn route(&self, dest_idx: u16, source_id: u16) -> Result<u16, ProtoError> {
        if dest_idx >= 60 {
            return Err(ProtoError::InvalidArgument("routing destination"));
        }
        if !matches!(source_id, 0x40..=0x5F | 0x80..=0x9F | 0xC0..=0xC5 | SOURCE_OFF) {
            return Err(ProtoError::InvalidArgument("routing source"));
        }
        let p = spec("OutputSourceSelection")?;
        self.write_raw(p.block, p.param_id, dest_idx, source_id)
    }

    /// `name` is InputLinkBack or OutputLink; `pair` 0 is channels 1 and 2.
    pub fn link(&self, name: &str, pair: u16) -> Result<bool, ProtoError> {
        let [first, _] = link_bits(spec(name)?, pair)?;
        Ok(self.get(name, first)? != 0.0)
    }

    pub fn set_link(&self, name: &str, pair: u16, on: bool) -> Result<(), ProtoError> {
        for bit in link_bits(spec(name)?, pair)? {
            self.set(name, bit, f32::from(on))?;
        }
        Ok(())
    }

    /// Replaces the live state. Slot 0 is what Arturia's app calls `Load0`; its content is unconfirmed.
    pub fn load_preset(&self, slot: u16) -> Result<(), ProtoError> {
        if slot > PRESET_SLOTS {
            return Err(ProtoError::InvalidArgument("preset slot"));
        }
        self.write(PRESET, 0, slot, &[0])
    }

    /// Overwrites the stored preset.
    pub fn save_preset(&self, slot: u16) -> Result<(), ProtoError> {
        if !(1..=PRESET_SLOTS).contains(&slot) {
            return Err(ProtoError::InvalidArgument("preset slot"));
        }
        self.write(PRESET, 1, slot, &[0])
    }
}

impl DeviceSnapshot {
    /// Replaces one block with newer data from `Rig::read_bank`.
    pub fn set_bank(&mut self, block: Block, data: Vec<u8>) {
        self.banks[block as usize] = data;
    }

    pub fn bank(&self, block: Block) -> &[u8] {
        &self.banks[block as usize]
    }

    pub fn get(&self, name: &str, index: u16) -> Result<f32, ProtoError> {
        let p = spec(name)?;
        p.check_index(index)?;
        if p.kind == ParamKind::String {
            return Err(ProtoError::InvalidArgument("numeric read of a text parameter"));
        }
        let raw = p.raw_in_bank(self.bank(p.block), index).ok_or(ProtoError::InvalidArgument("bank data"))?;
        Ok(p.decode(raw))
    }

    pub fn string(&self, name: &str) -> Result<String, ProtoError> {
        let p = spec(name)?;
        if p.kind != ParamKind::String {
            return Err(ProtoError::InvalidArgument("text read of a numeric parameter"));
        }
        Ok(text(&self.bank(p.block)[p.bytes_in_bank()]))
    }

    pub fn presets(&self) -> Result<Vec<PresetInfo>, ProtoError> {
        let current = self.get("CurrentPreset", 0)? as u16;
        (1..=PRESET_SLOTS)
            .map(|slot| Ok(PresetInfo { slot, name: self.string(&format!("PresetName{slot}"))?, current: slot == current }))
            .collect()
    }

    /// Every numeric value as (parameter, index, value).
    pub fn values(&self) -> impl Iterator<Item = (&'static ParamSpec, u16, f32)> + '_ {
        PARAMS.iter().filter(|p| p.kind != ParamKind::String).flat_map(move |p| {
            (0..p.count).filter_map(move |i| Some((p, i, p.decode(p.raw_in_bank(self.bank(p.block), i)?))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dec_level, enc_level, meters};
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<(u8, u16, u16, Vec<u8>)>>>;
    struct Logged(FakeTransport, Log);
    impl Transport for Logged {
        fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError> {
            self.0.control_in(req, value, index, len)
        }
        fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError> {
            self.1.lock().unwrap().push((req, value, index, data.to_vec()));
            self.0.control_out(req, value, index, data)
        }
    }

    fn rig(writes: bool) -> (Rig<Logged>, Log) {
        let log = Log::default();
        let mut rig = Rig::new(Logged(FakeTransport::default(), log.clone()));
        rig.set_allow_writes(writes);
        (rig, log)
    }

    #[test]
    fn table_fills_each_bank_without_overlap() {
        for block in Block::ALL {
            let (mut next_id, mut next_word) = (0, 0);
            for p in PARAMS.iter().filter(|p| p.block == block) {
                assert_eq!((p.param_id, p.word_offset), (next_id, next_word), "{}", p.name);
                let words = match p.kind {
                    ParamKind::Bit | ParamKind::InvertedBit => p.count.div_ceil(16),
                    ParamKind::String => (p.max as u16).div_ceil(2),
                    _ => p.count,
                };
                assert!(words <= p.word_len, "{}", p.name);
                assert_eq!(param_by_name(p.name), Some(p));
                next_id += 1;
                next_word += p.word_len;
            }
            assert_eq!(usize::from(next_word) * 2, block.size());
        }
    }

    #[test]
    fn writes_use_the_expected_wire_format() {
        let (rig, log) = rig(true);
        assert_eq!(rig.set("OutputGain", 3, -20.5).unwrap(), -20.5);
        assert_eq!(rig.set("ConsumerModeBackLine", 5, 1.0).unwrap(), 1.0);
        assert_eq!(rig.set("Act48VFrontMic", 1, 1.0).unwrap(), 1.0);
        assert_eq!(rig.route(10, 0x80).unwrap(), 0x80);
        assert_eq!(rig.route(11, SOURCE_OFF).unwrap(), 0xF0);
        rig.set_link("OutputLink", 1, true).unwrap();
        rig.write_string(Block::Globals, 7, "Studio").unwrap();
        rig.load_preset(2).unwrap();
        rig.save_preset(3).unwrap();
        let expected: [(u8, u16, u16, &[u8]); 10] = [
            (0x11, 33, 3, &(-5248i16).to_le_bytes()),
            (0x11, 68, 5, &[0, 0]),
            (0x10, 6, 1, &[1, 0]),
            (0x11, 64, 10, &[0x80, 0]),
            (0x11, 64, 11, &[0xF0, 0]),
            (0x11, 32, 2, &[1, 0]),
            (0x11, 32, 3, &[1, 0]),
            (0x1B, 7, 0, b"Studio\0"),
            (0x48, 0, 2, &[0]),
            (0x48, 1, 3, &[0]),
        ];
        assert_eq!(*log.lock().unwrap(), expected.map(|(r, v, i, d)| (r, v, i, d.to_vec())));
        assert_eq!(rig.read_string(Block::Globals, 7, 12).unwrap(), "Studio");
        assert!(rig.link("OutputLink", 1).unwrap() && !rig.link("OutputLink", 0).unwrap());
    }

    #[test]
    fn read_back_waits_for_the_device() {
        /// Answers the first reads after a write with the old value, as the device does.
        struct Late(FakeTransport, Mutex<u32>);
        impl Transport for Late {
            fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError> {
                let mut left = self.1.lock().unwrap();
                if *left > 0 {
                    *left -= 1;
                    return Ok(vec![0; len]);
                }
                self.0.control_in(req, value, index, len)
            }
            fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError> {
                *self.1.lock().unwrap() = 3;
                self.0.control_out(req, value, index, data)
            }
        }
        let mut rig = Rig::new(Late(FakeTransport::default(), Mutex::new(0)));
        rig.set_allow_writes(true);
        assert_eq!(rig.set("OutputGain", 6, -31.0).unwrap(), -31.0);
    }

    #[test]
    fn refused_writes_never_reach_the_transport() {
        let (ro, log) = rig(false);
        assert!(matches!(ro.set("OutputGain", 0, -10.0), Err(ProtoError::WritesDisabled)));
        assert!(matches!(ro.load_preset(1), Err(ProtoError::WritesDisabled)));
        assert!(matches!(ro.write_string(Block::Globals, 7, "x"), Err(ProtoError::WritesDisabled)));
        assert!(log.lock().unwrap().is_empty());

        let (rw, log) = rig(true);
        assert!(rw.set("OutputGain", 8, -10.0).is_err());
        assert!(rw.set("OutputGain", 0, 0.5).is_err());
        assert!(rw.set("OutputGain", 0, f32::NAN).is_err());
        assert!(rw.set("InputGainFrontMic", 0, f32::NEG_INFINITY).is_err());
        assert!(rw.write_raw(Block::State, 33, 0, 0x7FFF).is_err());
        assert!(rw.write_raw(Block::State, 66, 0, 2).is_err());
        assert!(rw.write_raw(Block::State, 98, 0, 0).is_err());
        assert!(rw.write_string(Block::Globals, 5, "1").is_err());
        assert!(rw.write_string(Block::Globals, 7, "twelve chars").is_err());
        assert!(rw.route(60, 0x80).is_err() && rw.route(0, 0x60).is_err());
        assert!(rw.set_link("OutputLink", 4, true).is_err() && rw.set_link("MonoSpeakers", 0, true).is_err());
        assert!(rw.load_preset(9).is_err() && rw.save_preset(0).is_err());
        assert!(log.lock().unwrap().is_empty());
        for req in [0x14, 0x1C, 0x00, 0x90] {
            assert!(matches!(FakeTransport::default().control_out(req, 0, 0, &[0, 0]), Err(ProtoError::ForbiddenRequest(_))));
        }
    }

    #[test]
    fn snapshot_agrees_with_single_reads() {
        let (rig, _) = rig(true);
        rig.set("MainMixMuteChannel", 63, 1.0).unwrap();
        rig.set("MainMixLevelChannel", 17, f32::NEG_INFINITY).unwrap();
        rig.load_preset(4).unwrap();
        let snap = rig.snapshot().unwrap();
        for (p, i, v) in snap.values() {
            assert_eq!(v, rig.get(p.name, i).unwrap(), "{}[{i}]", p.name);
        }
        assert_eq!(snap.get("MainMixMuteChannel", 63).unwrap(), 1.0);
        assert_eq!(snap.get("MainMixMuteChannel", 62).unwrap(), 0.0);
        assert_eq!(snap.string("DeviceName").unwrap(), "16Rig mock");
        assert!(snap.get("DeviceName", 0).is_err() && snap.string("OutputGain").is_err());
        let current: Vec<_> = snap.presets().unwrap().into_iter().filter(|p| p.current).map(|p| p.slot).collect();
        assert_eq!(current, [4]);
    }

    #[test]
    fn codecs() {
        assert_eq!((enc_level(-20.5), enc_level(f32::NEG_INFINITY)), (-5248i16 as u16, 0x8000));
        assert_eq!((dec_level(0x8000), dec_level(0x0C00)), (f32::NEG_INFINITY, 12.0));
        assert_eq!((meters::dbfs(32767), meters::dbfs(0)), (0.0, f32::NEG_INFINITY));
        let m = rig(false).0.read_meters().unwrap();
        assert_eq!((m.raw().len(), m.usb_playback().len(), m.immersive().len()), (118, 32, 16));
    }
}

use crate::params::{param_by_id, ParamKind, PARAMS};
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient, TransferError};
use nusb::MaybeFuture;
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;

pub const VID: u16 = 0x1C75;
/// The STM32 controller. The audio function stalls these requests.
pub const PID_CTRL: u16 = 0xAF21;
pub const PID_AUDIO: u16 = 0xAF20;

pub const READ_BANK: u8 = 0x80;
pub const READ_PARAM: u8 = 0x90;
pub const READ_STRING: u8 = 0x98;
pub const READ_METERS: u8 = 0xC0;
pub const WRITE_PARAM: u8 = 0x10;
pub const WRITE_STRING: u8 = 0x18;
/// wValue 0 = load, 1 = save; wIndex = slot; data = one zero byte.
pub const PRESET: u8 = 0x48;

const TIMEOUT: Duration = Duration::from_secs(1);

/// The firmware's fifth block holds factory data (serial, unlock code) and is left out on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Block {
    Volatiles = 0,
    State = 1,
    Names = 2,
    Globals = 3,
}

impl Block {
    pub const ALL: [Block; 4] = [Block::Volatiles, Block::State, Block::Names, Block::Globals];

    /// Whole-bank size in bytes.
    pub const fn size(self) -> usize {
        [0x88, 0x688, 0x390, 0x138][self as usize]
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("AudioFuse 16Rig controller (1c75:af21) not found")]
    NotFound,
    #[error("no permission to open 1c75:af21; install 70-af16rig-control.rules in /etc/udev/rules.d and reload udev")]
    PermissionDenied,
    #[error("device rejected request {0:#04x}")]
    Stall(u8),
    #[error("request {0:#04x} timed out")]
    Timeout(u8),
    #[error("device disconnected")]
    Disconnected,
    #[error("USB error: {0}")]
    Usb(String),
    #[error("request {req:#04x} returned {got} bytes, expected {want}")]
    ShortRead { req: u8, got: usize, want: usize },
    #[error("unknown parameter {0}")]
    UnknownParam(String),
    #[error("{name} index {index} is out of range (count {count})")]
    IndexOutOfRange { name: &'static str, index: u16, count: u16 },
    #[error("{name} value {value} is outside {min}..{max}")]
    ValueOutOfRange { name: &'static str, value: f32, min: f32, max: f32 },
    #[error("invalid text for {name}: printable ASCII, at most {max} characters")]
    InvalidText { name: &'static str, max: usize },
    #[error("invalid {0}")]
    InvalidArgument(&'static str),
    #[error("{0} is read-only")]
    ReadOnlyParam(&'static str),
    #[error("writes are disabled")]
    WritesDisabled,
    #[error("request {0:#04x} is not an allowed write")]
    ForbiddenRequest(u8),
}

pub trait Transport: Send {
    fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError>;
    fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError>;
}

/// Parameter and string writes to blocks 0..=3, and presets. Keeps factory data and DFU out of reach.
fn check_write(req: u8) -> Result<(), ProtoError> {
    match req {
        0x10..=0x13 | 0x18..=0x1B | PRESET => Ok(()),
        _ => Err(ProtoError::ForbiddenRequest(req)),
    }
}

pub struct NusbTransport(nusb::Device);

impl NusbTransport {
    /// Opens the first 16Rig. Claims no interface, so ALSA keeps its MIDI and audio drivers.
    pub fn open() -> Result<Self, ProtoError> {
        let usb = |e: nusb::Error| match e.kind() {
            nusb::ErrorKind::PermissionDenied => ProtoError::PermissionDenied,
            nusb::ErrorKind::Disconnected => ProtoError::Disconnected,
            _ => ProtoError::Usb(e.to_string()),
        };
        let info = nusb::list_devices()
            .wait()
            .map_err(usb)?
            .find(|d| d.vendor_id() == VID && d.product_id() == PID_CTRL)
            .ok_or(ProtoError::NotFound)?;
        info.open().wait().map(Self).map_err(usb)
    }
}

fn transfer_error(req: u8, e: TransferError) -> ProtoError {
    match e {
        TransferError::Stall => ProtoError::Stall(req),
        TransferError::Cancelled => ProtoError::Timeout(req),
        TransferError::Disconnected => ProtoError::Disconnected,
        e => ProtoError::Usb(e.to_string()),
    }
}

impl Transport for NusbTransport {
    fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError> {
        let length = u16::try_from(len).map_err(|_| ProtoError::InvalidArgument("read length"))?;
        let setup = ControlIn {
            control_type: ControlType::Vendor,
            recipient: Recipient::Device,
            request: req,
            value,
            index,
            length,
        };
        self.0.control_in(setup, TIMEOUT).wait().map_err(|e| transfer_error(req, e))
    }

    fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError> {
        check_write(req)?;
        let setup = ControlOut {
            control_type: ControlType::Vendor,
            recipient: Recipient::Device,
            request: req,
            value,
            index,
            data,
        };
        self.0.control_out(setup, TIMEOUT).wait().map_err(|e| transfer_error(req, e))
    }
}

/// In-memory rig for tests and `--mock`. Meters move a little on every read.
pub struct FakeTransport(Mutex<Fake>);

struct Fake {
    banks: [Vec<u8>; 4],
    tick: u32,
}

impl Default for FakeTransport {
    fn default() -> Self {
        let mut fake = Fake { banks: Block::ALL.map(|b| vec![0; b.size()]), tick: 0 };
        for p in PARAMS {
            let raw = match p.name {
                "MainMixPanChannel" | "CueMixPanChannel" => 127,
                "CurrentPreset" | "UsbConnected" | "ClockSrcValidity" => 1,
                "PresetHasChanged" => 1,
                "ClockFreqInternal" => 2,
                n if n.starts_with("SendChannelAux") => 0x8000,
                "LevelSpeakers" | "OutputGain" | "AdatOutputGain" => crate::enc_level(-30.0),
                _ if p.kind == ParamKind::InvertedBit => 1,
                _ => 0,
            };
            for i in 0..p.count {
                // USB playback 1.. feeds every output, in order.
                let raw = if p.name == "OutputSourceSelection" { 0x80 + i % 32 } else { raw };
                fake.put(p, i, raw);
            }
            if p.kind == ParamKind::String {
                let text = match p.name {
                    "DeviceName" => "16Rig mock",
                    "SerialNumber" => "MOCK",
                    n if n.starts_with("PresetName") => n.trim_start_matches("PresetName"),
                    _ => "",
                };
                fake.banks[p.block as usize][p.bytes_in_bank()][..text.len()].copy_from_slice(text.as_bytes());
            }
        }
        Self(Mutex::new(fake))
    }
}

impl Fake {
    fn put(&mut self, p: &crate::ParamSpec, index: u16, raw: u16) {
        let (word, bit) = p.locate(index);
        let bytes = &mut self.banks[p.block as usize][word * 2..word * 2 + 2];
        let old = u16::from_le_bytes([bytes[0], bytes[1]]);
        let new = bit.map_or(raw, |b| old & !(1 << b) | (raw & 1) << b);
        bytes.copy_from_slice(&new.to_le_bytes());
    }

    fn meters(&mut self) -> Vec<u8> {
        self.tick += 1;
        (0..crate::meters::CHANNELS)
            .flat_map(|ch| {
                let phase = self.tick as f32 * 0.15 + ch as f32 * 0.6;
                let level = 0.02 + 0.5 * phase.sin().powi(2);
                ((level * 32767.0) as u16).to_le_bytes()
            })
            .collect()
    }
}

impl Transport for FakeTransport {
    fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError> {
        let mut fake = self.0.lock().unwrap();
        let stall = || ProtoError::Stall(req);
        let block = Block::ALL.get(usize::from(req & 7)).copied();
        let mut data = match (req & 0xF8, block) {
            (READ_METERS, Some(Block::Volatiles)) => fake.meters(),
            (READ_BANK, Some(b)) => fake.banks[b as usize].clone(),
            (READ_PARAM, Some(b)) => {
                // Like the device: a word index, not checked against the parameter's length.
                let p = param_by_id(b, value).ok_or_else(stall)?;
                let start = usize::from(p.word_offset + index) * 2;
                fake.banks[b as usize].get(start..start + 2).ok_or_else(stall)?.to_vec()
            }
            (READ_STRING, Some(b)) => {
                let p = param_by_id(b, value).filter(|p| p.kind == ParamKind::String).ok_or_else(stall)?;
                fake.banks[b as usize][p.bytes_in_bank()].to_vec()
            }
            _ => return Err(stall()),
        };
        data.truncate(len);
        Ok(data)
    }

    fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError> {
        check_write(req)?;
        let mut fake = self.0.lock().unwrap();
        let stall = || ProtoError::Stall(req);
        if req == PRESET {
            let current = param_by_id(Block::Globals, 8).ok_or_else(stall)?;
            fake.put(current, 0, index);
            return Ok(());
        }
        let block = Block::ALL[usize::from(req & 7)];
        let p = param_by_id(block, value).filter(|p| index < p.count).ok_or_else(stall)?;
        if req & 0xF8 == WRITE_PARAM {
            fake.put(p, index, u16::from_le_bytes(data.try_into().map_err(|_| stall())?));
        } else {
            let dest = &mut fake.banks[block as usize][p.bytes_in_bank()];
            if p.kind != ParamKind::String || data.len() > dest.len() {
                return Err(stall());
            }
            dest.fill(0);
            dest[..data.len()].copy_from_slice(data);
        }
        Ok(())
    }
}

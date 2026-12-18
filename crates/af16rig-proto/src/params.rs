use crate::wire::{Block, Block::*, ProtoError};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ParamKind {
    /// 8.8 fixed point: dB (0x8000 = -inf), or ms for the immersive delays.
    Level,
    Int,
    /// One 0/1 value per sub-index; packed 16 per word in whole-bank reads.
    Bit,
    /// As `Bit`, but 0 on the wire means on.
    InvertedBit,
    Enum,
    /// `max` is the size in bytes, including the terminating NUL.
    String,
}
use ParamKind::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ParamSpec {
    pub name: &'static str,
    pub block: Block,
    pub param_id: u16,
    pub count: u16,
    pub kind: ParamKind,
    pub min: f32,
    pub max: f32,
    /// Position in the whole-bank read, in u16 words. `word_len` can include alignment padding.
    pub word_offset: u16,
    pub word_len: u16,
    /// False for status, identity and diagnostics, and for controls whose wire scale is unproven.
    pub writable: bool,
}

impl ParamSpec {
    pub fn decode(&self, raw: u16) -> f32 {
        match self.kind {
            Level => dec_level(raw),
            InvertedBit => f32::from(raw == 0),
            _ => f32::from(raw),
        }
    }

    pub fn encode(&self, value: f32) -> Result<u16, ProtoError> {
        self.check_value(value)?;
        Ok(match self.kind {
            Level => enc_level(value),
            InvertedBit => u16::from(value < 0.5),
            _ => value.round() as u16,
        })
    }

    pub(crate) fn check_value(&self, v: f32) -> Result<(), ProtoError> {
        let ok = self.kind != String
            && ((self.min..=self.max).contains(&v) || (self.kind == Level && self.min < 0.0 && v == f32::NEG_INFINITY));
        ok.then_some(()).ok_or(ProtoError::ValueOutOfRange { name: self.name, value: v, min: self.min, max: self.max })
    }

    pub(crate) fn check_index(&self, index: u16) -> Result<(), ProtoError> {
        (index < self.count).then_some(()).ok_or(ProtoError::IndexOutOfRange { name: self.name, index, count: self.count })
    }

    /// Word within the bank, and bit within that word for the bit kinds.
    pub(crate) fn locate(&self, index: u16) -> (usize, Option<u16>) {
        match self.kind {
            Bit | InvertedBit => (usize::from(self.word_offset + index / 16), Some(index % 16)),
            _ => (usize::from(self.word_offset + index), None),
        }
    }

    pub(crate) fn raw_in_bank(&self, bank: &[u8], index: u16) -> Option<u16> {
        let (word, bit) = self.locate(index);
        let raw = u16::from_le_bytes(bank.get(word * 2..word * 2 + 2)?.try_into().ok()?);
        Some(bit.map_or(raw, |b| raw >> b & 1))
    }

    pub(crate) fn bytes_in_bank(&self) -> std::ops::Range<usize> {
        let start = usize::from(self.word_offset) * 2;
        start..start + self.max as usize
    }
}

pub fn enc_level(db: f32) -> u16 {
    if db == f32::NEG_INFINITY {
        0x8000
    } else {
        // -32768 is reserved for -inf, so finite values stop one step above it.
        (db * 256.0).round().clamp(-32767.0, 32767.0) as i16 as u16
    }
}

pub fn dec_level(raw: u16) -> f32 {
    if raw == 0x8000 { f32::NEG_INFINITY } else { f32::from(raw as i16) / 256.0 }
}

pub fn param_by_name(name: &str) -> Option<&'static ParamSpec> {
    PARAMS.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

pub fn param_by_id(block: Block, param_id: u16) -> Option<&'static ParamSpec> {
    PARAMS.iter().find(|p| p.block == block && p.param_id == param_id)
}

#[allow(clippy::too_many_arguments)]
const fn p(
    name: &'static str, block: Block, param_id: u16, count: u16, kind: ParamKind,
    min: f32, max: f32, word_offset: u16, word_len: u16, writable: bool,
) -> ParamSpec {
    ParamSpec { name, block, param_id, count, kind, min, max, word_offset, word_len, writable }
}

/// IDs and offsets come from the firmware tables in AudioFuseControlCenterAgent.exe 2.5.0.1665,
/// ranges from its parameter XML.
#[rustfmt::skip]
pub const PARAMS: &[ParamSpec] = &[
    p("FwVersion", Volatiles, 0, 3, Int, 0.0, 65535.0, 0, 3, false),
    p("DetectsStatus", Volatiles, 1, 1, Int, 0.0, 65535.0, 3, 1, false),
    p("UsbConnected", Volatiles, 2, 1, Enum, 0.0, 1.0, 4, 1, false),
    p("AButtonState", Volatiles, 3, 1, Int, 0.0, 10.0, 5, 1, false),
    p("CurrentScreen", Volatiles, 4, 1, Int, 0.0, 65535.0, 6, 1, false),
    p("MidiActivity", Volatiles, 5, 1, Int, 0.0, 65535.0, 7, 1, false),
    p("Act48VFrontMic", Volatiles, 6, 2, Bit, 0.0, 1.0, 8, 1, true),
    p("MuteSpeakers", Volatiles, 7, 1, Enum, 0.0, 2.0, 9, 1, true),
    p("TrimPhones", Volatiles, 8, 1, Level, -60.0, 0.0, 10, 1, false),
    p("ClockSrcValidity", Volatiles, 9, 3, Bit, 0.0, 1.0, 11, 1, false),
    p("ClockFreqInternal", Volatiles, 10, 1, Enum, 0.0, 6.0, 12, 1, false),
    p("ClockFreqADAT", Volatiles, 11, 1, Enum, 0.0, 6.0, 13, 1, false),
    p("ClockFreqWCLK", Volatiles, 12, 1, Enum, 0.0, 6.0, 14, 1, false),
    p("ClippingStates", Volatiles, 13, 104, Bit, 0.0, 1.0, 15, 7, false),
    p("MidiLearn", Volatiles, 14, 1, Int, 0.0, 65535.0, 22, 1, false),
    p("MidiUsbHostStatus", Volatiles, 15, 1, Enum, 0.0, 2.0, 23, 1, false),
    p("MidiUsbHostName", Volatiles, 16, 1, String, 0.0, 22.0, 24, 11, false),
    p("MidiUsbHostManufacturer", Volatiles, 17, 1, String, 0.0, 22.0, 35, 11, false),
    p("DiagnosticButtons", Volatiles, 18, 1, Bit, 0.0, 1.0, 46, 1, false),
    p("DiagnosticPot270", Volatiles, 19, 1, Int, 0.0, 65535.0, 47, 1, false),
    p("DiagnosticPot360", Volatiles, 20, 1, Int, 0.0, 65535.0, 48, 1, false),
    p("DiagnosticEncoder", Volatiles, 21, 1, Int, 0.0, 100.0, 49, 1, false),
    p("DiagnosticLed", Volatiles, 22, 1, Bit, 0.0, 1.0, 50, 1, false),
    p("DiagnosticScreen", Volatiles, 23, 1, Int, 0.0, 65535.0, 51, 1, false),
    p("DiagnosticDisableButtons", Volatiles, 24, 1, Int, 0.0, 65535.0, 52, 1, false),
    p("DiagnosticTestMute", Volatiles, 25, 1, Int, 0.0, 65535.0, 53, 1, false),
    p("DiagnosticAudioHw", Volatiles, 26, 1, Bit, 0.0, 1.0, 54, 2, false),
    p("DiagnosticAdatChannel", Volatiles, 27, 1, Int, 0.0, 65535.0, 56, 1, false),
    p("DiagnosticAdatCounter", Volatiles, 28, 1, Int, 0.0, 65535.0, 57, 1, false),
    p("DiagnosticAdatResult", Volatiles, 29, 1, Int, 0.0, 65535.0, 58, 1, false),
    p("DiagnosticTestMode", Volatiles, 30, 1, Enum, 0.0, 1.0, 59, 1, false),
    p("DiagnosticTotalBootNbr", Volatiles, 31, 1, Int, 0.0, 65535.0, 60, 1, false),
    p("DiagnosticStmOkBootNbr", Volatiles, 32, 1, Int, 0.0, 65535.0, 61, 1, false),
    p("ImmersiveSpeakersLevelLimit", Volatiles, 33, 1, Level, -90.0, 0.0, 62, 1, true),
    p("ImmersiveEnableReference", Volatiles, 34, 1, Enum, 0.0, 1.0, 63, 1, true),
    p("ImmersiveClippingStates", Volatiles, 35, 16, Bit, 0.0, 1.0, 64, 1, false),
    p("PresetLoadingMute", Volatiles, 36, 1, Enum, 0.0, 1.0, 65, 1, false),
    p("ImmersiveChannelTest", Volatiles, 37, 16, Bit, 0.0, 1.0, 66, 2, false),
    p("ImpedanceWordClock", State, 0, 1, Enum, 0.0, 1.0, 0, 1, true),
    p("PassThruWordClock", State, 1, 1, Enum, 0.0, 1.0, 1, 1, true),
    p("ClockSrcSelected", State, 2, 1, Enum, 0.0, 2.0, 2, 1, false),
    p("ClockSrcPreferred", State, 3, 1, Enum, 0.0, 2.0, 3, 1, true),
    p("ForceDoubleSmux", State, 4, 1, Enum, 0.0, 1.0, 4, 2, true),
    p("MidiPreferredMode", State, 5, 1, Enum, 0.0, 1.0, 6, 1, true),
    p("MidiUsbHostCableNumber", State, 6, 1, Int, 0.0, 65535.0, 7, 1, true),
    p("MidiDinClockMode", State, 7, 1, Enum, 0.0, 3.0, 8, 1, true),
    p("MidiSourceUsbDeviceJack1", State, 8, 16, Bit, 0.0, 1.0, 9, 1, true),
    p("MidiSourceUsbDeviceJack2", State, 9, 16, Bit, 0.0, 1.0, 10, 1, true),
    p("MidiSourceUsbDeviceJack3", State, 10, 16, Bit, 0.0, 1.0, 11, 1, true),
    p("MidiSourceUsbDeviceJack4", State, 11, 16, Bit, 0.0, 1.0, 12, 1, true),
    p("MidiSourceUsbHostJack1", State, 12, 16, Bit, 0.0, 1.0, 13, 1, true),
    p("MidiSourceDinJack1", State, 13, 16, Bit, 0.0, 1.0, 14, 1, true),
    p("MidiSourceDinJack2", State, 14, 16, Bit, 0.0, 1.0, 15, 1, true),
    p("MidiSourceDinClock", State, 15, 16, Bit, 0.0, 1.0, 16, 1, true),
    p("MidiSourceAfssMixerCtrl", State, 16, 1, Int, 0.0, 65535.0, 17, 1, true),
    p("PhaseFrontMic", State, 17, 2, Bit, 0.0, 1.0, 18, 1, true),
    p("PhaseFrontLine", State, 18, 4, Bit, 0.0, 1.0, 19, 1, true),
    p("PhaseBackLine", State, 19, 16, Bit, 0.0, 1.0, 20, 1, true),
    p("InputGainBackLine", State, 20, 16, Level, 0.0, 12.0, 21, 16, true),
    p("InputGainMiniFrontLine", State, 21, 2, Level, 0.0, 12.0, 37, 2, true),
    p("InputLinkFrontLine", State, 22, 1, Bit, 0.0, 1.0, 39, 1, true),
    p("InputLinkFrontMic", State, 23, 1, Bit, 0.0, 1.0, 40, 1, true),
    p("InputLinkBack", State, 24, 16, Bit, 0.0, 1.0, 41, 1, true),
    p("MonitoringButtonMode", State, 25, 1, Enum, 0.0, 4.0, 42, 1, true),
    p("MonoSpeakers", State, 26, 1, Enum, 0.0, 1.0, 43, 1, true),
    p("DimSpeakers", State, 27, 1, Enum, 0.0, 1.0, 44, 1, true),
    p("DimValSpeakers", State, 28, 1, Enum, 0.0, 1.0, 45, 1, true),
    p("MuteButtonModeUnused", State, 29, 1, Enum, 0.0, 0.0, 46, 1, false),
    p("DimValPhones", State, 30, 1, Enum, 0.0, 2.0, 47, 1, true),
    p("AltSpkEnable", State, 31, 1, Enum, 0.0, 1.0, 48, 1, true),
    p("OutputLink", State, 32, 8, Bit, 0.0, 1.0, 49, 1, true),
    p("OutputGain", State, 33, 8, Level, -60.0, 0.0, 50, 8, true),
    p("MainMixChanShow", State, 34, 64, Bit, 0.0, 1.0, 58, 4, true),
    p("MainMixChanStereoShow", State, 35, 32, Bit, 0.0, 1.0, 62, 2, true),
    p("MainMixLevelChannel", State, 36, 64, Level, -60.0, 12.0, 64, 64, true),
    p("MainMixPanChannel", State, 37, 64, Int, 0.0, 254.0, 128, 64, true),
    p("MainMixMuteChannel", State, 38, 64, Bit, 0.0, 1.0, 192, 4, true),
    p("MainMixSoloChannel", State, 39, 64, Bit, 0.0, 1.0, 196, 4, true),
    p("SendChannelAux1", State, 40, 64, Level, -60.0, 12.0, 200, 64, true),
    p("SendChannelAux2", State, 41, 64, Level, -60.0, 12.0, 264, 64, true),
    p("SendChannelAux3", State, 42, 64, Level, -60.0, 12.0, 328, 64, true),
    p("SendChannelAux4", State, 43, 64, Level, -60.0, 12.0, 392, 64, true),
    p("MuteChannelAux1", State, 44, 64, Bit, 0.0, 1.0, 456, 4, true),
    p("MuteChannelAux2", State, 45, 64, Bit, 0.0, 1.0, 460, 4, true),
    p("MuteChannelAux3", State, 46, 64, Bit, 0.0, 1.0, 464, 4, true),
    p("MuteChannelAux4", State, 47, 64, Bit, 0.0, 1.0, 468, 4, true),
    p("CueMixChanShow", State, 48, 64, Bit, 0.0, 1.0, 472, 4, true),
    p("CueMixChanStereoShow", State, 49, 32, Bit, 0.0, 1.0, 476, 2, true),
    p("CueMixLevelChannel", State, 50, 64, Level, -60.0, 12.0, 478, 64, true),
    p("CueMixPanChannel", State, 51, 64, Int, 0.0, 254.0, 542, 64, true),
    p("CueMixMuteChannel", State, 52, 64, Bit, 0.0, 1.0, 606, 4, true),
    p("CueMixSoloChannel", State, 53, 64, Bit, 0.0, 1.0, 610, 4, true),
    p("LinkStereoAux", State, 54, 4, Bit, 0.0, 1.0, 614, 1, true),
    p("PrePostChannelAux", State, 55, 4, Bit, 0.0, 1.0, 615, 1, true),
    p("MasterLevelMainMix", State, 56, 1, Level, -60.0, 0.0, 616, 1, true),
    p("MasterLevelCueMix", State, 57, 1, Level, -60.0, 0.0, 617, 1, true),
    p("MasterLevelAux1", State, 58, 1, Level, -60.0, 0.0, 618, 1, true),
    p("MasterLevelAux2", State, 59, 1, Level, -60.0, 0.0, 619, 1, true),
    p("MasterLevelAux3", State, 60, 1, Level, -60.0, 0.0, 620, 1, true),
    p("MasterLevelAux4", State, 61, 1, Level, -60.0, 0.0, 621, 1, true),
    p("AuxBusMute", State, 62, 4, Bit, 0.0, 1.0, 622, 1, true),
    p("CueModeEnabled", State, 63, 1, Enum, 0.0, 1.0, 623, 1, true),
    p("OutputSourceSelection", State, 64, 62, Int, 0.0, 255.0, 624, 62, true),
    p("CueDestOutput", State, 65, 2, Int, 0.0, 65535.0, 686, 2, false),
    p("ConsumerModeFrontMic", State, 66, 2, InvertedBit, 0.0, 1.0, 688, 1, true),
    p("ConsumerModeFrontLine", State, 67, 4, InvertedBit, 0.0, 1.0, 689, 1, true),
    p("ConsumerModeBackLine", State, 68, 16, InvertedBit, 0.0, 1.0, 690, 1, true),
    p("InstLineMode", State, 69, 2, Bit, 0.0, 1.0, 691, 1, true),
    p("InputGainFrontMic", State, 70, 2, Int, 0.0, 55.0, 692, 2, true),
    p("InputGainComboFrontLine", State, 71, 2, Int, 0.0, 55.0, 694, 2, true),
    p("ForceRearInput", State, 72, 4, Bit, 0.0, 1.0, 696, 2, true),
    p("FrontOutputMode", State, 73, 1, Enum, 0.0, 3.0, 698, 1, true),
    p("GroundLiftOutputs", State, 74, 1, Enum, 0.0, 1.0, 699, 1, true),
    p("AltSpkTrim", State, 75, 1, Level, -12.0, 12.0, 700, 1, true),
    p("AltSpkFeatureEnable", State, 76, 1, Enum, 0.0, 1.0, 701, 1, true),
    p("AltSpkDest", State, 77, 1, Enum, 0.0, 3.0, 702, 2, true),
    p("ImmersiveControls", State, 78, 6, Bit, 0.0, 1.0, 704, 1, true),
    p("ImmersiveGroupsControls", State, 79, 12, Bit, 0.0, 1.0, 705, 1, true),
    p("BassManagementMixLevel", State, 80, 1, Level, -20.0, 0.0, 706, 1, true),
    p("ImmersiveLfeCutoffFrequency", State, 81, 1, Enum, 0.0, 6.0, 707, 1, true),
    p("ImmersiveAvDelay", State, 82, 1, Level, 0.0, 20.0, 708, 1, true),
    p("ImmersiveChannelType", State, 83, 16, Enum, 0.0, 8.0, 709, 16, true),
    p("ImmersiveChannelDestination", State, 84, 16, Int, 0.0, 65535.0, 725, 16, false),
    p("ImmersiveChannelTrim", State, 85, 16, Level, -6.0, 6.0, 741, 16, true),
    p("ImmersiveChannelDelay", State, 86, 16, Level, 0.0, 20.0, 757, 16, true),
    p("ImmersiveChannelTest_UNUSED", State, 87, 16, Bit, 0.0, 1.0, 773, 1, false),
    p("ImmersiveBassManagementMode", State, 88, 16, Enum, 0.0, 2.0, 774, 16, true),
    p("ImmersiveBassManagementFrequency", State, 89, 16, Int, 20.0, 200.0, 790, 16, true),
    p("AdatOutputGain", State, 90, 16, Level, -60.0, 0.0, 806, 16, true),
    p("MonitorLevelLock", State, 91, 1, Enum, 0.0, 1.0, 822, 1, true),
    p("MonitorReferenceLevel", State, 92, 1, Level, -90.0, 0.0, 823, 1, true),
    p("CueSelectionL", State, 93, 60, Bit, 0.0, 1.0, 824, 4, true),
    p("CueSelectionR", State, 94, 60, Bit, 0.0, 1.0, 828, 4, true),
    p("HpfFrontMic", State, 95, 2, Bit, 0.0, 1.0, 832, 1, true),
    p("HpfFrontLine", State, 96, 4, Bit, 0.0, 1.0, 833, 1, true),
    p("HpfBackLine", State, 97, 16, Bit, 0.0, 1.0, 834, 2, true),
    p("AnalogInName1", Names, 0, 1, String, 0.0, 12.0, 0, 6, true),
    p("AnalogInName2", Names, 1, 1, String, 0.0, 12.0, 6, 6, true),
    p("AnalogInName3", Names, 2, 1, String, 0.0, 12.0, 12, 6, true),
    p("AnalogInName4", Names, 3, 1, String, 0.0, 12.0, 18, 6, true),
    p("AnalogInName5", Names, 4, 1, String, 0.0, 12.0, 24, 6, true),
    p("AnalogInName6", Names, 5, 1, String, 0.0, 12.0, 30, 6, true),
    p("AnalogInName7", Names, 6, 1, String, 0.0, 12.0, 36, 6, true),
    p("AnalogInName8", Names, 7, 1, String, 0.0, 12.0, 42, 6, true),
    p("AnalogInName9", Names, 8, 1, String, 0.0, 12.0, 48, 6, true),
    p("AnalogInName10", Names, 9, 1, String, 0.0, 12.0, 54, 6, true),
    p("AnalogInName11", Names, 10, 1, String, 0.0, 12.0, 60, 6, true),
    p("AnalogInName12", Names, 11, 1, String, 0.0, 12.0, 66, 6, true),
    p("AnalogInName13", Names, 12, 1, String, 0.0, 12.0, 72, 6, true),
    p("AnalogInName14", Names, 13, 1, String, 0.0, 12.0, 78, 6, true),
    p("AnalogInName15", Names, 14, 1, String, 0.0, 12.0, 84, 6, true),
    p("AnalogInName16", Names, 15, 1, String, 0.0, 12.0, 90, 6, true),
    p("AnalogOutName1", Names, 16, 1, String, 0.0, 12.0, 96, 6, true),
    p("AnalogOutName2", Names, 17, 1, String, 0.0, 12.0, 102, 6, true),
    p("AnalogOutName3", Names, 18, 1, String, 0.0, 12.0, 108, 6, true),
    p("AnalogOutName4", Names, 19, 1, String, 0.0, 12.0, 114, 6, true),
    p("AnalogOutName5", Names, 20, 1, String, 0.0, 12.0, 120, 6, true),
    p("AnalogOutName6", Names, 21, 1, String, 0.0, 12.0, 126, 6, true),
    p("AnalogOutName7", Names, 22, 1, String, 0.0, 12.0, 132, 6, true),
    p("AnalogOutName8", Names, 23, 1, String, 0.0, 12.0, 138, 6, true),
    p("AnalogOutName9", Names, 24, 1, String, 0.0, 12.0, 144, 6, true),
    p("AnalogOutName10", Names, 25, 1, String, 0.0, 12.0, 150, 6, true),
    p("AnalogOutName11", Names, 26, 1, String, 0.0, 12.0, 156, 6, true),
    p("AnalogOutName12", Names, 27, 1, String, 0.0, 12.0, 162, 6, true),
    p("ADATInName1", Names, 28, 1, String, 0.0, 12.0, 168, 6, true),
    p("ADATInName2", Names, 29, 1, String, 0.0, 12.0, 174, 6, true),
    p("ADATInName3", Names, 30, 1, String, 0.0, 12.0, 180, 6, true),
    p("ADATInName4", Names, 31, 1, String, 0.0, 12.0, 186, 6, true),
    p("ADATInName5", Names, 32, 1, String, 0.0, 12.0, 192, 6, true),
    p("ADATInName6", Names, 33, 1, String, 0.0, 12.0, 198, 6, true),
    p("ADATInName7", Names, 34, 1, String, 0.0, 12.0, 204, 6, true),
    p("ADATInName8", Names, 35, 1, String, 0.0, 12.0, 210, 6, true),
    p("ADATInName9", Names, 36, 1, String, 0.0, 12.0, 216, 6, true),
    p("ADATInName10", Names, 37, 1, String, 0.0, 12.0, 222, 6, true),
    p("ADATInName11", Names, 38, 1, String, 0.0, 12.0, 228, 6, true),
    p("ADATInName12", Names, 39, 1, String, 0.0, 12.0, 234, 6, true),
    p("ADATInName13", Names, 40, 1, String, 0.0, 12.0, 240, 6, true),
    p("ADATInName14", Names, 41, 1, String, 0.0, 12.0, 246, 6, true),
    p("ADATInName15", Names, 42, 1, String, 0.0, 12.0, 252, 6, true),
    p("ADATInName16", Names, 43, 1, String, 0.0, 12.0, 258, 6, true),
    p("ADATOutName1", Names, 44, 1, String, 0.0, 12.0, 264, 6, true),
    p("ADATOutName2", Names, 45, 1, String, 0.0, 12.0, 270, 6, true),
    p("ADATOutName3", Names, 46, 1, String, 0.0, 12.0, 276, 6, true),
    p("ADATOutName4", Names, 47, 1, String, 0.0, 12.0, 282, 6, true),
    p("ADATOutName5", Names, 48, 1, String, 0.0, 12.0, 288, 6, true),
    p("ADATOutName6", Names, 49, 1, String, 0.0, 12.0, 294, 6, true),
    p("ADATOutName7", Names, 50, 1, String, 0.0, 12.0, 300, 6, true),
    p("ADATOutName8", Names, 51, 1, String, 0.0, 12.0, 306, 6, true),
    p("ADATOutName9", Names, 52, 1, String, 0.0, 12.0, 312, 6, true),
    p("ADATOutName10", Names, 53, 1, String, 0.0, 12.0, 318, 6, true),
    p("ADATOutName11", Names, 54, 1, String, 0.0, 12.0, 324, 6, true),
    p("ADATOutName12", Names, 55, 1, String, 0.0, 12.0, 330, 6, true),
    p("ADATOutName13", Names, 56, 1, String, 0.0, 12.0, 336, 6, true),
    p("ADATOutName14", Names, 57, 1, String, 0.0, 12.0, 342, 6, true),
    p("ADATOutName15", Names, 58, 1, String, 0.0, 12.0, 348, 6, true),
    p("ADATOutName16", Names, 59, 1, String, 0.0, 12.0, 354, 6, true),
    p("ImmersiveChannelName1", Names, 60, 1, String, 0.0, 12.0, 360, 6, true),
    p("ImmersiveChannelName2", Names, 61, 1, String, 0.0, 12.0, 366, 6, true),
    p("ImmersiveChannelName3", Names, 62, 1, String, 0.0, 12.0, 372, 6, true),
    p("ImmersiveChannelName4", Names, 63, 1, String, 0.0, 12.0, 378, 6, true),
    p("ImmersiveChannelName5", Names, 64, 1, String, 0.0, 12.0, 384, 6, true),
    p("ImmersiveChannelName6", Names, 65, 1, String, 0.0, 12.0, 390, 6, true),
    p("ImmersiveChannelName7", Names, 66, 1, String, 0.0, 12.0, 396, 6, true),
    p("ImmersiveChannelName8", Names, 67, 1, String, 0.0, 12.0, 402, 6, true),
    p("ImmersiveChannelName9", Names, 68, 1, String, 0.0, 12.0, 408, 6, true),
    p("ImmersiveChannelName10", Names, 69, 1, String, 0.0, 12.0, 414, 6, true),
    p("ImmersiveChannelName11", Names, 70, 1, String, 0.0, 12.0, 420, 6, true),
    p("ImmersiveChannelName12", Names, 71, 1, String, 0.0, 12.0, 426, 6, true),
    p("ImmersiveChannelName13", Names, 72, 1, String, 0.0, 12.0, 432, 6, true),
    p("ImmersiveChannelName14", Names, 73, 1, String, 0.0, 12.0, 438, 6, true),
    p("ImmersiveChannelName15", Names, 74, 1, String, 0.0, 12.0, 444, 6, true),
    p("ImmersiveChannelName16", Names, 75, 1, String, 0.0, 12.0, 450, 6, true),
    p("LevelSpeakers", Globals, 0, 1, Level, -90.0, 0.0, 0, 1, true),
    p("GlobalVersion", Globals, 1, 1, Int, 0.0, 65535.0, 1, 1, false),
    p("StateVersion", Globals, 2, 1, Int, 0.0, 65535.0, 2, 1, false),
    p("HwVersion", Globals, 3, 1, Int, 0.0, 65535.0, 3, 1, false),
    p("AudioFwVersion", Globals, 4, 1, Int, 0.0, 65535.0, 4, 1, false),
    p("SerialNumber", Globals, 5, 1, String, 0.0, 16.0, 5, 8, false),
    p("UnlockCode", Globals, 6, 1, String, 0.0, 8.0, 13, 4, false),
    p("DeviceName", Globals, 7, 1, String, 0.0, 12.0, 17, 7, true),
    p("CurrentPreset", Globals, 8, 1, Int, 0.0, 65535.0, 24, 1, false),
    p("PresetHasChanged", Globals, 9, 1, Enum, 0.0, 1.0, 25, 1, false),
    p("PresetName1", Globals, 10, 1, String, 0.0, 12.0, 26, 6, true),
    p("PresetName2", Globals, 11, 1, String, 0.0, 12.0, 32, 6, true),
    p("PresetName3", Globals, 12, 1, String, 0.0, 12.0, 38, 6, true),
    p("PresetName4", Globals, 13, 1, String, 0.0, 12.0, 44, 6, true),
    p("PresetName5", Globals, 14, 1, String, 0.0, 12.0, 50, 6, true),
    p("PresetName6", Globals, 15, 1, String, 0.0, 12.0, 56, 6, true),
    p("PresetName7", Globals, 16, 1, String, 0.0, 12.0, 62, 6, true),
    p("PresetName8", Globals, 17, 1, String, 0.0, 12.0, 68, 6, true),
    p("MidiMixCtlChannelsPerBank", Globals, 18, 1, Int, 0.0, 65535.0, 74, 1, true),
    p("MidiMixCtlBankIndex", Globals, 19, 1, Int, 0.0, 65535.0, 75, 1, true),
    p("MIDIMIXCTLSTRIPFADER", Globals, 20, 8, Int, 0.0, 65535.0, 76, 8, true),
    p("MIDIMIXCTLSTRIPPAN", Globals, 21, 8, Int, 0.0, 65535.0, 84, 8, true),
    p("MIDIMIXCTLSTRIPMUTE", Globals, 22, 8, Int, 0.0, 65535.0, 92, 8, true),
    p("MIDIMIXCTLSTRIPSOLO", Globals, 23, 8, Int, 0.0, 65535.0, 100, 8, true),
    p("MIDIMIXCTLSTRIPAUX1", Globals, 24, 8, Int, 0.0, 65535.0, 108, 8, true),
    p("MIDIMIXCTLSTRIPAUX2", Globals, 25, 8, Int, 0.0, 65535.0, 116, 8, true),
    p("MIDIMIXCTLSTRIPAUX3", Globals, 26, 8, Int, 0.0, 65535.0, 124, 8, true),
    p("MIDIMIXCTLSTRIPAUX4", Globals, 27, 8, Int, 0.0, 65535.0, 132, 8, true),
    p("MIDIMIXCTLMASTERFADER", Globals, 28, 1, Int, 0.0, 65535.0, 140, 1, true),
    p("MIDIMIXCTLMASTERAUX1", Globals, 29, 1, Int, 0.0, 65535.0, 141, 1, true),
    p("MIDIMIXCTLMASTERAUX2", Globals, 30, 1, Int, 0.0, 65535.0, 142, 1, true),
    p("MIDIMIXCTLMASTERAUX3", Globals, 31, 1, Int, 0.0, 65535.0, 143, 1, true),
    p("MIDIMIXCTLMASTERAUX4", Globals, 32, 1, Int, 0.0, 65535.0, 144, 1, true),
    p("MIDIMIXCTLCONFIGINCRBANK", Globals, 33, 1, Int, 0.0, 65535.0, 145, 1, true),
    p("MIDIMIXCTLCONFIGDECRBANK", Globals, 34, 1, Int, 0.0, 65535.0, 146, 2, true),
    p("ClippingReset", Globals, 35, 1, Enum, 0.0, 2.0, 148, 1, true),
    p("PeakmeterOrangeThreshold", Globals, 36, 1, Enum, 0.0, 4.0, 149, 1, true),
    p("MuteSpeakersPreset", Globals, 37, 1, Enum, 0.0, 1.0, 150, 1, true),
    p("AfterPowerCut", Globals, 38, 1, Enum, 0.0, 1.0, 151, 1, true),
    p("ImmersiveSpeakersLevel", Globals, 39, 1, Level, -90.0, 0.0, 152, 1, true),
    p("ImmersiveMuteSpeakers", Globals, 40, 1, Enum, 0.0, 1.0, 153, 1, true),
    p("MuteButtonMode", Globals, 41, 1, Enum, 0.0, 1.0, 154, 1, true),
    p("DeviceOptions", Globals, 42, 16, Bit, 0.0, 1.0, 155, 1, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_are_fixed_point_ms() {
        let delay = param_by_name("ImmersiveChannelDelay").unwrap();
        assert_eq!(delay.encode(2.5).unwrap(), 640);
        assert_eq!(delay.decode(5120), 20.0);
        for bad in [f32::NEG_INFINITY, -1.0, 20.5] {
            assert!(delay.encode(bad).is_err(), "{bad}");
        }
        assert_eq!(param_by_name("OutputGain").unwrap().encode(f32::NEG_INFINITY).unwrap(), 0x8000);
    }
}

use serde::Serialize;

pub const CHANNELS: usize = 118;

/// Peak levels as read from the device. Linear amplitude is raw / 32767.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VuMeters(Vec<u16>);

macro_rules! channels {
    ($($name:ident $range:expr;)*) => { $(pub fn $name(&self) -> &[u16] { &self.0[$range] })* };
}

impl VuMeters {
    pub(crate) fn from_bytes(data: &[u8]) -> Option<Self> {
        (data.len() == CHANNELS * 2)
            .then(|| Self(data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()))
    }

    pub fn raw(&self) -> &[u16] {
        &self.0
    }

    channels! {
        analog_in 0..16;
        adat_in 16..32;
        analog_out 32..40;
        speakers 40..42;
        phones 42..44;
        adat_out 44..60;
        main_mix 60..62;
        aux 62..66;
        cue_mix 66..68;
        usb_playback 68..100;
        loopback 100..102;
        immersive 102..118;
    }
}

pub fn linear(raw: u16) -> f32 {
    f32::from(raw) / 32767.0
}

/// 0 dBFS at full scale, -inf for silence.
pub fn dbfs(raw: u16) -> f32 {
    20.0 * linear(raw).log10()
}

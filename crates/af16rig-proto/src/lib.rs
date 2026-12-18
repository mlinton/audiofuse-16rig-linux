//! AudioFuse 16Rig USB protocol and state (owner: t5c). Contract: `/opt/audiofuse/ARCHITECTURE.md`.
//!
//! Recovered by static analysis of Arturia's Control Center; reads and parameter writes are confirmed on hardware;
//! text writes and presets are not.

pub mod meters;
pub mod params;
pub mod state;
pub mod wire;

pub use meters::VuMeters;
pub use params::{dec_level, enc_level, param_by_id, param_by_name, ParamKind, ParamSpec, PARAMS};
pub use state::{DeviceSnapshot, PresetInfo, Rig, SOURCE_OFF};
pub use wire::{Block, FakeTransport, NusbTransport, ProtoError, Transport, PID_AUDIO, PID_CTRL, VID};

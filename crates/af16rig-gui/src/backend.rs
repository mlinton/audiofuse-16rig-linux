//! Background USB + ALSA worker thread for the AudioFuse 16Rig GUI.

use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use af16rig_proto::{
    param_by_name, Block, DeviceSnapshot, FakeTransport, NusbTransport, ProtoError, Rig, Transport,
    VuMeters,
};
use af16rig_sys::alsa::{AlsaBackend, AlsaSnapshot, ClockSource, LinuxAlsaBackend, MockAlsaBackend};
use af16rig_sys::routing;

pub enum AnyTransport {
    Live(NusbTransport),
    Mock(FakeTransport),
}

impl Transport for AnyTransport {
    fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError> {
        match self {
            Self::Live(t) => t.control_in(req, value, index, len),
            Self::Mock(t) => t.control_in(req, value, index, len),
        }
    }
    fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError> {
        match self {
            Self::Live(t) => t.control_out(req, value, index, data),
            Self::Mock(t) => t.control_out(req, value, index, data),
        }
    }
}

#[derive(Clone, Debug)]
pub enum BackendCmd {
    SetParam { name: String, index: u16, value: f32 },
    SetLink { name: String, pair: u16, on: bool },
    SetString { name: String, value: String },
    Route { dest: String, source: String },
    Routes(Vec<(String, String)>),
    LoadPreset(u16),
    SavePreset(u16),
    SetClock(ClockSource),
    SetAllowWrites(bool),
    SwitchMode { mock: bool },
    RefreshNow,
}

#[derive(Clone)]
pub struct SharedState {
    pub mock: bool,
    pub allow_writes: bool,
    pub connected: bool,
    pub usb_error: Option<String>,
    pub alsa_error: Option<String>,
    pub last_message: Option<(String, bool)>, // (text, is_error)
    pub snapshot: Option<DeviceSnapshot>,
    pub meters: Option<VuMeters>,
    pub alsa: Option<AlsaSnapshot>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            mock: false,
            allow_writes: false,
            connected: false,
            usb_error: None,
            alsa_error: None,
            last_message: None,
            snapshot: None,
            meters: None,
            alsa: None,
        }
    }
}

pub struct BackendHandle {
    pub tx: mpsc::Sender<BackendCmd>,
    pub state: Arc<Mutex<SharedState>>,
}

impl BackendHandle {
    pub fn spawn(initial_mock: bool, initial_allow_writes: bool, card: Option<u32>) -> Self {
        let (tx, rx) = mpsc::channel::<BackendCmd>();
        let state = Arc::new(Mutex::new(SharedState {
            mock: initial_mock,
            allow_writes: if initial_mock { true } else { initial_allow_writes },
            ..Default::default()
        }));
        let state_bg = Arc::clone(&state);

        thread::spawn(move || {
            let mut mock = initial_mock;
            let mut allow_writes = if initial_mock { true } else { initial_allow_writes };
            let mut rig: Option<Rig<AnyTransport>> = None;
            let mut alsa: Box<dyn AlsaBackend> = if mock {
                Box::new(MockAlsaBackend::default())
            } else {
                Box::new(LinuxAlsaBackend)
            };

            let mut last_snap = Instant::now() - Duration::from_secs(10);
            let mut last_alsa = Instant::now() - Duration::from_secs(10);
            let mut last_connect_try = Instant::now() - Duration::from_secs(10);

            loop {
                // 1. Drain and coalesce queued commands (preserving order around discrete commands)
                let mut need_snap = false;
                let mut need_alsa = false;
                let mut pending = Vec::new();
                while let Ok(cmd) = rx.try_recv() {
                    pending.push(cmd);
                }
                for cmd in coalesce_commands(pending) {
                    match cmd {
                        BackendCmd::SwitchMode { mock: new_mock } => {
                            mock = new_mock;
                            allow_writes = if mock { true } else { false };
                            rig = None;
                            alsa = if mock {
                                Box::new(MockAlsaBackend::default())
                            } else {
                                Box::new(LinuxAlsaBackend)
                            };
                            let mut s = state_bg.lock().unwrap();
                            s.mock = mock;
                            s.allow_writes = allow_writes;
                            s.connected = false;
                            s.usb_error = None;
                            s.alsa_error = None;
                            s.last_message = Some((
                                if mock {
                                    "Switched to offline Mock Demo mode".into()
                                } else {
                                    "Switched to Live USB mode (read-only)".into()
                                },
                                false,
                            ));
                            last_connect_try = Instant::now() - Duration::from_secs(10);
                            need_snap = true;
                            need_alsa = true;
                        }
                        BackendCmd::SetAllowWrites(enable) => {
                            allow_writes = enable;
                            if let Some(r) = rig.as_mut() {
                                r.set_allow_writes(enable);
                            }
                            let mut s = state_bg.lock().unwrap();
                            s.allow_writes = enable;
                            s.last_message = Some((
                                if enable {
                                    "Writes ENABLED".into()
                                } else {
                                    "Read-only lock enabled".into()
                                },
                                false,
                            ));
                        }
                        BackendCmd::RefreshNow => {
                            need_snap = true;
                            need_alsa = true;
                        }
                        BackendCmd::SetClock(src) => {
                            if !allow_writes {
                                set_msg(&state_bg, "Writes are locked (read-only)", true);
                            } else {
                                let res = if mock {
                                    alsa.set_clock(src, card)
                                } else if let Some(r) = rig.as_ref() {
                                    match r.get("ClockSrcValidity", src.validity_index()) {
                                        Ok(v) => alsa.set_clock_checked(src, card, v == 1.0),
                                        Err(e) => Err(std::io::Error::other(format!(
                                            "Failed to read ClockSrcValidity: {e}"
                                        ))),
                                    }
                                } else {
                                    Err(std::io::Error::other(
                                        "USB device not connected (cannot verify ClockSrcValidity)",
                                    ))
                                };
                                match res {
                                    Ok(after) => {
                                        let mut s = state_bg.lock().unwrap();
                                        s.alsa = Some(after);
                                        s.last_message =
                                            Some((format!("ALSA clock switched to {src}"), false));
                                    }
                                    Err(e) => set_msg(&state_bg, format!("Clock error: {e}"), true),
                                }
                            }
                        }
                        other => {
                            if let Some(r) = rig.as_ref() {
                                match apply_usb_cmd(r, other, mock) {
                                    Ok(WriteOutcome::Info(msg)) => {
                                        set_msg(&state_bg, msg, false);
                                        need_snap = true;
                                    }
                                    Ok(WriteOutcome::Warn(msg)) => {
                                        set_msg(&state_bg, msg, true);
                                        need_snap = true;
                                    }
                                    Ok(WriteOutcome::Silent) => {
                                        need_snap = true;
                                    }
                                    Err(e) => set_msg(&state_bg, e, true),
                                }
                            } else {
                                set_msg(&state_bg, "Not connected to AF16Rig", true);
                            }
                        }
                    }
                }

                // 2. Connect if needed
                if rig.is_none() && last_connect_try.elapsed() >= Duration::from_secs(2) {
                    last_connect_try = Instant::now();
                    let opened = if mock {
                        Ok(AnyTransport::Mock(FakeTransport::default()))
                    } else {
                        NusbTransport::open().map(AnyTransport::Live)
                    };
                    match opened {
                        Ok(t) => {
                            let mut r = Rig::new(t);
                            r.set_allow_writes(allow_writes);
                            rig = Some(r);
                            let mut s = state_bg.lock().unwrap();
                            s.connected = true;
                            s.usb_error = None;
                            need_snap = true;
                        }
                        Err(e) => {
                            let mut s = state_bg.lock().unwrap();
                            s.connected = false;
                            s.usb_error = Some(e.to_string());
                        }
                    }
                }

                // 3. Poll USB meters & state snapshot
                if let Some(r) = rig.as_ref() {
                    match r.read_meters() {
                        Ok(m) => {
                            state_bg.lock().unwrap().meters = Some(m);
                        }
                        Err(ProtoError::Disconnected) => {
                            rig = None;
                            let mut s = state_bg.lock().unwrap();
                            s.connected = false;
                            s.usb_error = Some("Device disconnected".into());
                        }
                        Err(_) => {}
                    }
                }
                if let Some(r) = rig.as_ref() {
                    if need_snap || last_snap.elapsed() >= Duration::from_millis(500) {
                        last_snap = Instant::now();
                        match r.snapshot() {
                            Ok(snap) => {
                                let mut s = state_bg.lock().unwrap();
                                s.snapshot = Some(snap);
                                s.usb_error = None;
                            }
                            Err(ProtoError::Disconnected) => {
                                rig = None;
                                let mut s = state_bg.lock().unwrap();
                                s.connected = false;
                                s.usb_error = Some("Device disconnected".into());
                            }
                            Err(e) => {
                                state_bg.lock().unwrap().usb_error = Some(e.to_string());
                            }
                        }
                    }
                }

                // 4. Poll ALSA
                if need_alsa || last_alsa.elapsed() >= Duration::from_secs(2) {
                    last_alsa = Instant::now();
                    match alsa.snapshot(card) {
                        Ok(a) => {
                            let mut s = state_bg.lock().unwrap();
                            s.alsa = Some(a);
                            s.alsa_error = None;
                        }
                        Err(e) => {
                            state_bg.lock().unwrap().alsa_error = Some(e.to_string());
                        }
                    }
                }

                thread::sleep(Duration::from_millis(45));
            }
        });

        Self { tx, state }
    }

    pub fn send(&self, cmd: BackendCmd) {
        let _ = self.tx.send(cmd);
    }
}

fn set_msg(state: &Arc<Mutex<SharedState>>, msg: impl Into<String>, is_err: bool) {
    state.lock().unwrap().last_message = Some((msg.into(), is_err));
}

enum WriteOutcome {
    Silent,
    Info(String),
    Warn(String),
}

/// Coalesce consecutive `SetParam` drag samples by `(name, index)` while preserving
/// exact ordering across any discrete commands (write-lock changes, routes, presets, etc.).
fn coalesce_commands(cmds: Vec<BackendCmd>) -> Vec<BackendCmd> {
    let mut out = Vec::with_capacity(cmds.len());
    let mut batch: Vec<(String, u16, f32)> = Vec::new();
    let flush = |batch: &mut Vec<(String, u16, f32)>, out: &mut Vec<BackendCmd>| {
        for (name, index, value) in batch.drain(..) {
            out.push(BackendCmd::SetParam { name, index, value });
        }
    };
    for cmd in cmds {
        match cmd {
            BackendCmd::SetParam { name, index, value } => {
                if let Some(existing) = batch
                    .iter_mut()
                    .find(|(n, i, _)| *n == name && *i == index)
                {
                    existing.2 = value;
                } else {
                    batch.push((name, index, value));
                }
            }
            discrete => {
                flush(&mut batch, &mut out);
                out.push(discrete);
            }
        }
    }
    flush(&mut batch, &mut out);
    out
}

fn validate_route_item(dest: &str, source: &str, mock: bool) -> Result<(), String> {
    if routing::dest_index(dest).is_none() {
        return Err(format!("Unknown destination {dest}"));
    }
    if routing::cue_bit(dest, source).is_some() {
        if !mock {
            return Err(
                "Cue routing (CueSelectionL/R) is disabled on live hardware (unverified)".into(),
            );
        }
    } else if routing::source_id(source).is_none() {
        return Err(format!("Unknown source {source}"));
    }
    Ok(())
}

fn apply_route_item(
    rig: &Rig<AnyTransport>,
    dest: &str,
    source: &str,
    mock: bool,
) -> Result<Option<String>, String> {
    validate_route_item(dest, source, mock)?;
    let idx = routing::dest_index(dest).ok_or_else(|| format!("Unknown destination {dest}"))?;
    if let Some((cue_param, bit_idx)) = routing::cue_bit(dest, source) {
        let other = if cue_param == 93 { 94 } else { 93 };
        let cleared = rig
            .write_raw(Block::State, other, bit_idx, 0)
            .map_err(|e| e.to_string())?;
        let set = rig
            .write_raw(Block::State, cue_param, bit_idx, 1)
            .map_err(|e| e.to_string())?;
        if cleared != 0 || set != 1 {
            return Ok(Some(format!(
                "Route {} <- {}: device readback mismatch (pending or refused)",
                routing::display_label(dest),
                source
            )));
        }
    } else {
        let src_id =
            routing::source_id(source).ok_or_else(|| format!("Unknown source {source}"))?;
        if mock {
            rig.write_raw(Block::State, 93, idx, 0)
                .map_err(|e| e.to_string())?;
            rig.write_raw(Block::State, 94, idx, 0)
                .map_err(|e| e.to_string())?;
        }
        let actual = rig.route(idx, src_id).map_err(|e| e.to_string())?;
        if actual != src_id {
            let got = routing::source_name(actual).unwrap_or("Unknown");
            return Ok(Some(format!(
                "Route {}: device returned {got} ({actual:#04x}, requested {source}) — pending or refused",
                routing::display_label(dest)
            )));
        }
    }
    Ok(None)
}

fn apply_usb_cmd(
    rig: &Rig<AnyTransport>,
    cmd: BackendCmd,
    mock: bool,
) -> Result<WriteOutcome, String> {
    match cmd {
        BackendCmd::SetParam { name, index, value } => {
            let spec = param_by_name(&name).ok_or_else(|| format!("Unknown param {name}"))?;
            if name == "MidiSourceDinClock" && value != 0.0 && index < 16 {
                let snap = rig.snapshot().map_err(|e| e.to_string())?;
                let mut mask = 0u16;
                for b in 0..af16rig_sys::midi_routing::INPUTS.len() as u16 {
                    if snap.get("MidiSourceDinClock", b).unwrap_or(0.0) != 0.0 {
                        mask |= 1 << b;
                    }
                }
                mask |= 1 << index;
                af16rig_sys::midi_routing::validate_standalone_sync(mask)?;
            }
            let want_raw = spec.encode(value).map_err(|e| e.to_string())?;
            let actual = rig.set(&name, index, value).map_err(|e| e.to_string())?;
            if spec.encode(actual).ok() != Some(want_raw) {
                return Ok(WriteOutcome::Warn(format!(
                    "{name}[{index}]: device returned {actual} (requested {value}) — pending or refused"
                )));
            }
            Ok(WriteOutcome::Silent)
        }
        BackendCmd::SetLink { name, pair, on } => {
            rig.set_link(&name, pair, on).map_err(|e| e.to_string())?;
            Ok(WriteOutcome::Silent)
        }
        BackendCmd::SetString { name, value } => {
            let spec = param_by_name(&name).ok_or_else(|| format!("Unknown param {name}"))?;
            rig.write_string(spec.block, spec.param_id, &value)
                .map_err(|e| e.to_string())?;
            Ok(WriteOutcome::Info(format!("Updated {name} = {value:?}")))
        }
        BackendCmd::Route { dest, source } => {
            if let Some(warn) = apply_route_item(rig, &dest, &source, mock)? {
                return Ok(WriteOutcome::Warn(warn));
            }
            Ok(WriteOutcome::Info(format!(
                "Routed {} <- {}",
                routing::display_label(&dest),
                source
            )))
        }
        BackendCmd::Routes(routes) => {
            for (dest, source) in &routes {
                validate_route_item(dest, source, mock)?;
            }
            let total = routes.len();
            let mut mismatches = 0usize;
            let mut last_warn = None;
            for (dest, source) in routes {
                if let Some(warn) = apply_route_item(rig, &dest, &source, mock)? {
                    mismatches += 1;
                    last_warn = Some(warn);
                }
            }
            if mismatches > 0 {
                Ok(WriteOutcome::Warn(format!(
                    "Applied {total} routes ({mismatches} readback mismatch; last: {})",
                    last_warn.unwrap_or_default()
                )))
            } else {
                Ok(WriteOutcome::Info(format!("Applied {total} routes")))
            }
        }
        BackendCmd::LoadPreset(slot) => {
            rig.load_preset(slot).map_err(|e| e.to_string())?;
            Ok(WriteOutcome::Info(format!("Loaded preset {slot}")))
        }
        BackendCmd::SavePreset(slot) => {
            rig.save_preset(slot).map_err(|e| e.to_string())?;
            Ok(WriteOutcome::Info(format!("Saved preset {slot}")))
        }
        _ => Ok(WriteOutcome::Silent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_slider_drags_between_discrete_commands() {
        let cmds = vec![
            BackendCmd::SetParam {
                name: "OutputGain".into(),
                index: 0,
                value: -10.0,
            },
            BackendCmd::SetParam {
                name: "OutputGain".into(),
                index: 1,
                value: -5.0,
            },
            BackendCmd::SetParam {
                name: "OutputGain".into(),
                index: 0,
                value: -2.0,
            },
            BackendCmd::SetAllowWrites(false),
            BackendCmd::SetParam {
                name: "OutputGain".into(),
                index: 0,
                value: 0.0,
            },
        ];
        let out = coalesce_commands(cmds);
        assert_eq!(out.len(), 4);
        match &out[0] {
            BackendCmd::SetParam { name, index, value } => {
                assert_eq!(name, "OutputGain");
                assert_eq!(*index, 0);
                assert_eq!(*value, -2.0);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(out[1], BackendCmd::SetParam { index: 1, .. }));
        assert!(matches!(out[2], BackendCmd::SetAllowWrites(false)));
        match &out[3] {
            BackendCmd::SetParam { value, .. } => assert_eq!(*value, 0.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn route_batch_prevalidation_blocks_cue_on_live() {
        assert!(validate_route_item("SpeakersL", "MainMixL", false).is_ok());
        assert!(validate_route_item("SpeakersL", "Off", false).is_ok());
        assert!(validate_route_item("SpeakersL", "CueL", false).is_err());
        assert!(validate_route_item("SpeakersL", "CueL", true).is_ok());
        assert!(validate_route_item("NoSuchDest", "MainMixL", true).is_err());
        assert!(validate_route_item("SpeakersL", "NoSuchSrc", true).is_err());
    }
}

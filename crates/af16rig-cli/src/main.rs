//! AudioFuse 16Rig Linux CLI (`af16rig-cli`).
//!
//! Read-only by default; pass `--allow-writes` to permit USB/ALSA writes.
//! Pass `--mock` to run against the in-memory mock device and ALSA backend.

mod http_api;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use af16rig_proto::{
    meters, param_by_name, Block, DeviceSnapshot, FakeTransport, NusbTransport, ParamKind,
    ProtoError, Rig, Transport, PARAMS,
};
use af16rig_sys::alsa::{AlsaBackend, ClockSource, LinuxAlsaBackend, MockAlsaBackend};
use af16rig_sys::midi_routing::MidiRouting;
use af16rig_sys::routing::{self, RoutePlan};
use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

#[derive(Parser, Debug)]
#[command(
    name = "af16rig-cli",
    version,
    about = "Linux CLI for the Arturia AudioFuse 16Rig"
)]
struct Cli {
    /// Use in-memory mock hardware and ALSA backend (safe offline testing).
    #[arg(long, global = true)]
    mock: bool,

    /// Explicitly allow hardware writes (read-only by default).
    #[arg(long, global = true)]
    allow_writes: bool,

    /// ALSA audio card index (auto-detected if omitted).
    #[arg(long, global = true)]
    card: Option<u32>,

    /// Emit JSON output.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum BlockArg {
    Volatiles,
    State,
    Names,
    Globals,
}

impl From<BlockArg> for Block {
    fn from(b: BlockArg) -> Self {
        match b {
            BlockArg::Volatiles => Block::Volatiles,
            BlockArg::State => Block::State,
            BlockArg::Names => Block::Names,
            BlockArg::Globals => Block::Globals,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Show combined ALSA + USB device status.
    Status,
    /// List firmware parameters.
    Params {
        #[arg(long)]
        writable: bool,
        #[arg(long)]
        filter: Option<String>,
    },
    /// Dump a full state snapshot (read-only).
    Dump {
        #[arg(long)]
        block: Option<BlockArg>,
    },
    /// Read a single parameter (numeric or string).
    Get {
        name: String,
        #[arg(default_value_t = 0)]
        index: u16,
    },
    /// Write a single parameter (numeric, `-inf`, or string).
    Set {
        name: String,
        index: u16,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Route one audio destination to a source (e.g. `route SpeakersL MainMixL`).
    Route { dest: String, source: String },
    /// Inspect, export, diff, or apply audio routing plans.
    Routes {
        #[command(subcommand)]
        action: Option<RoutesCmd>,
    },
    /// Inspect or switch ALSA UAC2 clock source.
    Clock {
        #[command(subcommand)]
        action: Option<ClockCmd>,
    },
    /// Read live 118-channel VU meters.
    Meters {
        /// Poll continuously until Ctrl-C.
        #[arg(long)]
        watch: bool,
    },
    /// List, load, save, or rename hardware presets.
    Presets {
        #[command(subcommand)]
        action: Option<PresetsCmd>,
    },
    /// Inspect or modify the MIDI routing matrix.
    Midi {
        #[command(subcommand)]
        action: Option<MidiCmd>,
    },
    /// Start an Arturia AFCC-compatible `/api/v1` HTTP + SSE server (read-only unless `--allow-writes`).
    Serve {
        /// Bind address (default: 127.0.0.1).
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        /// TCP port (0 = ephemeral OS-assigned port, default: 8080).
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
}

#[derive(Subcommand, Debug)]
enum RoutesCmd {
    Show,
    Export { file: PathBuf },
    Diff { file: PathBuf },
    Apply { file: PathBuf },
}

#[derive(Subcommand, Debug)]
enum ClockCmd {
    Show,
    Set { source: String },
}

#[derive(Subcommand, Debug)]
enum PresetsCmd {
    List,
    Load { slot: u16 },
    Save { slot: u16 },
    Rename { slot: u16, name: String },
}

#[derive(Subcommand, Debug)]
enum MidiCmd {
    Show,
    SetRoute {
        output: usize,
        input: usize,
        #[arg(action = clap::ArgAction::Set)]
        on: bool,
    },
}

pub(crate) enum AnyTransport {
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

fn open_rig(cli: &Cli) -> Result<Rig<AnyTransport>> {
    let transport = if cli.mock {
        AnyTransport::Mock(FakeTransport::default())
    } else {
        AnyTransport::Live(NusbTransport::open()?)
    };
    let mut rig = Rig::new(transport);
    rig.set_allow_writes(cli.allow_writes);
    Ok(rig)
}

fn alsa_backend(cli: &Cli) -> Box<dyn AlsaBackend + Send> {
    if cli.mock {
        Box::new(MockAlsaBackend::default())
    } else {
        Box::new(LinuxAlsaBackend)
    }
}

fn read_route_plan(snap: &DeviceSnapshot) -> (RoutePlan, BTreeMap<String, u16>) {
    let mut plan = RoutePlan::default();
    let mut unknown = BTreeMap::new();
    let mut cue_l = 0u64;
    let mut cue_r = 0u64;
    if snap.get("CueModeEnabled", 0).unwrap_or(0.0) != 0.0 {
        for i in 0..60u16 {
            if snap.get("CueSelectionL", i).unwrap_or(0.0) != 0.0 {
                cue_l |= 1u64 << i;
            }
            if snap.get("CueSelectionR", i).unwrap_or(0.0) != 0.0 {
                cue_r |= 1u64 << i;
            }
        }
    }
    for &dest in &routing::DESTS {
        let Some(idx) = routing::dest_index(dest) else {
            continue;
        };
        let raw = snap.get("OutputSourceSelection", idx).unwrap_or(0.0) as u16;
        match routing::decode_route(idx, raw, cue_l, cue_r) {
            Ok(src) => {
                plan.0.insert(dest.to_string(), src.to_string());
            }
            Err(_) => {
                unknown.insert(dest.to_string(), raw);
            }
        }
    }
    (plan, unknown)
}

fn read_midi_routing(snap: &DeviceSnapshot) -> Result<MidiRouting> {
    let mut words = [0u16; 12];
    for (i, &name) in af16rig_sys::midi_routing::PARAMS.iter().enumerate() {
        let spec = param_by_name(name).ok_or_else(|| anyhow!("Missing MIDI param {name}"))?;
        if spec.kind == ParamKind::Bit {
            let mut mask = 0u16;
            for bit in 0..spec.count.min(16) {
                if snap.get(name, bit)? != 0.0 {
                    mask |= 1 << bit;
                }
            }
            words[i] = mask;
        } else {
            words[i] = snap.get(name, 0)? as u16;
        }
    }
    MidiRouting::from_words(words).map_err(|e| anyhow!(e))
}

fn validate_single_route(dest: &str, source: &str, mock: bool) -> Result<()> {
    if routing::dest_index(dest).is_none() {
        bail!("Unknown destination {dest:?}");
    }
    if routing::cue_bit(dest, source).is_some() {
        if !mock {
            bail!("Cue routing (CueSelectionL/R) is disabled on live hardware (unverified)");
        }
    } else if routing::source_id(source).is_none() {
        bail!("Unknown source {source:?}");
    }
    Ok(())
}

fn apply_single_route(rig: &Rig<AnyTransport>, dest: &str, source: &str, mock: bool) -> Result<()> {
    validate_single_route(dest, source, mock)?;
    let idx = routing::dest_index(dest).ok_or_else(|| anyhow!("Unknown destination {dest:?}"))?;
    if let Some((cue_param, bit_idx)) = routing::cue_bit(dest, source) {
        let other = if cue_param == 93 { 94 } else { 93 };
        rig.write_raw(Block::State, other, bit_idx, 0)?;
        rig.write_raw(Block::State, cue_param, bit_idx, 1)?;
    } else {
        let src_id =
            routing::source_id(source).ok_or_else(|| anyhow!("Unknown source {source:?}"))?;
        if mock {
            // Clear any Cue override on this destination before setting OutputSourceSelection.
            rig.write_raw(Block::State, 93, idx, 0)?;
            rig.write_raw(Block::State, 94, idx, 0)?;
        }
        let actual = rig.route(idx, src_id)?;
        if actual != src_id {
            let got = routing::source_name(actual).unwrap_or("Unknown");
            eprintln!(
                "warning: route {} returned {got} ({actual:#04x}, requested {source}) — pending or refused",
                routing::display_label(dest)
            );
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct StatusReport {
    mock: bool,
    writes_enabled: bool,
    alsa: Option<af16rig_sys::alsa::AlsaSnapshot>,
    alsa_error: Option<String>,
    device_name: Option<String>,
    serial: Option<String>,
    fw_version: Option<[u16; 3]>,
    audio_fw_version: Option<u16>,
    hw_version: Option<u16>,
    current_preset: Option<u16>,
    level_speakers_db: Option<f32>,
    mute_speakers: Option<u16>,
    dim_speakers: Option<bool>,
    mono_speakers: Option<bool>,
    alt_speakers: Option<bool>,
    usb_error: Option<String>,
}

#[cfg(unix)]
fn reset_sigpipe() {
    // Restore default SIGPIPE behavior so piping to `head` exits cleanly instead of panicking.
    const SIGPIPE: i32 = 13;
    const SIG_DFL: usize = 0;
    unsafe extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
    }
    unsafe {
        signal(SIGPIPE, SIG_DFL);
    }
}

fn main() -> Result<()> {
    #[cfg(unix)]
    reset_sigpipe();

    let cli = Cli::parse();
    match &cli.command {
        Cmd::Status => cmd_status(&cli),
        Cmd::Params { writable, filter } => cmd_params(&cli, *writable, filter.as_deref()),
        Cmd::Dump { block } => cmd_dump(&cli, *block),
        Cmd::Get { name, index } => cmd_get(&cli, name, *index),
        Cmd::Set { name, index, value } => cmd_set(&cli, name, *index, value),
        Cmd::Route { dest, source } => {
            let rig = open_rig(&cli)?;
            apply_single_route(&rig, dest, source, cli.mock)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({"dest": dest, "source": source, "ok": true})
                );
            } else {
                println!("Routed {} <- {}", routing::display_label(dest), source);
            }
            Ok(())
        }
        Cmd::Routes { action } => cmd_routes(&cli, action.as_ref()),
        Cmd::Clock { action } => cmd_clock(&cli, action.as_ref()),
        Cmd::Meters { watch } => cmd_meters(&cli, *watch),
        Cmd::Presets { action } => cmd_presets(&cli, action.as_ref()),
        Cmd::Midi { action } => cmd_midi(&cli, action.as_ref()),
        Cmd::Serve { bind, port } => {
            let rig = open_rig(&cli)?;
            let alsa = alsa_backend(&cli);
            http_api::run_server(bind, *port, rig, alsa, cli.card, cli.mock, cli.allow_writes)
        }
    }
}

fn cmd_status(cli: &Cli) -> Result<()> {
    let alsa = alsa_backend(cli);
    let (alsa_snap, alsa_error) = match alsa.snapshot(cli.card) {
        Ok(s) => (Some(s), None),
        Err(e) => (None, Some(e.to_string())),
    };

    let mut report = StatusReport {
        mock: cli.mock,
        writes_enabled: cli.allow_writes,
        alsa: alsa_snap,
        alsa_error,
        device_name: None,
        serial: None,
        fw_version: None,
        audio_fw_version: None,
        hw_version: None,
        current_preset: None,
        level_speakers_db: None,
        mute_speakers: None,
        dim_speakers: None,
        mono_speakers: None,
        alt_speakers: None,
        usb_error: None,
    };

    match open_rig(cli).and_then(|r| r.snapshot().map_err(Into::into)) {
        Ok(snap) => {
            report.device_name = snap.string("DeviceName").ok();
            report.serial = snap.string("SerialNumber").ok();
            report.fw_version = Some([
                snap.get("FwVersion", 0).unwrap_or(0.0) as u16,
                snap.get("FwVersion", 1).unwrap_or(0.0) as u16,
                snap.get("FwVersion", 2).unwrap_or(0.0) as u16,
            ]);
            report.audio_fw_version = snap.get("AudioFwVersion", 0).ok().map(|v| v as u16);
            report.hw_version = snap.get("HwVersion", 0).ok().map(|v| v as u16);
            report.current_preset = snap.get("CurrentPreset", 0).ok().map(|v| v as u16);
            report.level_speakers_db = snap.get("LevelSpeakers", 0).ok();
            report.mute_speakers = snap.get("MuteSpeakers", 0).ok().map(|v| v as u16);
            report.dim_speakers = snap.get("DimSpeakers", 0).ok().map(|v| v != 0.0);
            report.mono_speakers = snap.get("MonoSpeakers", 0).ok().map(|v| v != 0.0);
            report.alt_speakers = snap.get("AltSpkEnable", 0).ok().map(|v| v != 0.0);
        }
        Err(e) => report.usb_error = Some(e.to_string()),
    }

    if cli.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!(
        "AudioFuse 16Rig Status ({}{})",
        if report.mock { "MOCK" } else { "LIVE" },
        if report.writes_enabled {
            ", WRITES ENABLED"
        } else {
            ", read-only"
        }
    );
    if let Some(a) = &report.alsa {
        println!(
            "  ALSA:   card {} (MIDI cards {:?}), clock = {}",
            a.card, a.midi_cards, a.clock
        );
        for (dir, st) in &a.streams {
            let hz = st
                .hz
                .map(|h| format!("{} Hz", h))
                .unwrap_or_else(|| "-".into());
            let ch = st
                .hz
                .and_then(|h| st.channels_by_hz.get(&h))
                .map(|c| format!("{} ch", c))
                .unwrap_or_else(|| "-".into());
            println!("          {dir:<8} {:<8} {hz} ({ch})", st.status);
        }
    } else if let Some(err) = &report.alsa_error {
        println!("  ALSA:   unavailable ({err})");
    }

    if let Some(name) = &report.device_name {
        let fw = report.fw_version.unwrap_or([0, 0, 0]);
        println!(
            "  USB:    {name} (S/N {}, FW {}.{}.{}, AudioFW {}, HW {})",
            report.serial.as_deref().unwrap_or("?"),
            fw[0],
            fw[1],
            fw[2],
            report.audio_fw_version.unwrap_or(0),
            report.hw_version.unwrap_or(0),
        );
        println!(
            "  Monitor: speakers {:.1} dB | mute={} dim={} mono={} alt={} | preset #{}",
            report.level_speakers_db.unwrap_or(-90.0),
            report.mute_speakers.unwrap_or(0),
            report.dim_speakers.unwrap_or(false),
            report.mono_speakers.unwrap_or(false),
            report.alt_speakers.unwrap_or(false),
            report.current_preset.unwrap_or(0),
        );
    } else if let Some(err) = &report.usb_error {
        println!("  USB:    unavailable ({err})");
    }
    Ok(())
}

fn cmd_params(cli: &Cli, writable_only: bool, filter: Option<&str>) -> Result<()> {
    let f = filter.map(|s| s.to_ascii_lowercase());
    let list: Vec<_> = PARAMS
        .iter()
        .filter(|p| !writable_only || p.writable)
        .filter(|p| {
            f.as_ref()
                .is_none_or(|q| p.name.to_ascii_lowercase().contains(q))
        })
        .collect();
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        for p in list {
            println!(
                "{:<34} {:<10?} id={:<3} x{:<3} {:<11?} {:>6}..{:<7} {}",
                p.name,
                p.block,
                p.param_id,
                p.count,
                p.kind,
                p.min,
                p.max,
                if p.writable { "rw" } else { "ro" }
            );
        }
    }
    Ok(())
}

fn cmd_dump(cli: &Cli, block_filter: Option<BlockArg>) -> Result<()> {
    let rig = open_rig(cli)?;
    let snap = rig.snapshot()?;
    let target_block = block_filter.map(Block::from);

    if cli.json {
        let mut out: BTreeMap<String, serde_json::Value> = BTreeMap::new();
        for p in PARAMS {
            if target_block.is_some_and(|b| p.block != b) {
                continue;
            }
            if p.kind == ParamKind::String {
                if let Ok(s) = snap.string(p.name) {
                    out.insert(p.name.to_string(), serde_json::Value::String(s));
                }
            } else if p.count == 1 {
                if let Ok(v) = snap.get(p.name, 0) {
                    out.insert(p.name.to_string(), json_num(v));
                }
            } else {
                let vals: Vec<_> = (0..p.count)
                    .filter_map(|i| snap.get(p.name, i).ok().map(json_num))
                    .collect();
                out.insert(p.name.to_string(), serde_json::Value::Array(vals));
            }
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        for p in PARAMS {
            if target_block.is_some_and(|b| p.block != b) {
                continue;
            }
            if p.kind == ParamKind::String {
                println!("{:<34} = {:?}", p.name, snap.string(p.name)?);
            } else if p.count == 1 {
                println!("{:<34} = {}", p.name, format_val(snap.get(p.name, 0)?));
            } else {
                let vals: Vec<String> = (0..p.count)
                    .map(|i| format_val(snap.get(p.name, i).unwrap_or(0.0)))
                    .collect();
                println!("{:<34} = [{}]", p.name, vals.join(", "));
            }
        }
    }
    Ok(())
}

fn cmd_get(cli: &Cli, name: &str, index: u16) -> Result<()> {
    let spec = param_by_name(name).ok_or_else(|| anyhow!("Unknown parameter {name:?}"))?;
    let rig = open_rig(cli)?;
    if spec.kind == ParamKind::String {
        let s = rig.read_string(spec.block, spec.param_id, spec.max as usize)?;
        if cli.json {
            println!("{}", serde_json::json!({"name": spec.name, "value": s}));
        } else {
            println!("{s}");
        }
    } else {
        let v = rig.get(spec.name, index)?;
        if cli.json {
            println!(
                "{}",
                serde_json::json!({"name": spec.name, "index": index, "value": json_num(v)})
            );
        } else {
            println!("{}", format_val(v));
        }
    }
    Ok(())
}

fn cmd_set(cli: &Cli, name: &str, index: u16, value: &str) -> Result<()> {
    let spec = param_by_name(name).ok_or_else(|| anyhow!("Unknown parameter {name:?}"))?;
    let rig = open_rig(cli)?;
    if spec.kind == ParamKind::String {
        rig.write_string(spec.block, spec.param_id, value)?;
        let readback = rig.read_string(spec.block, spec.param_id, spec.max as usize)?;
        if cli.json {
            println!(
                "{}",
                serde_json::json!({"name": spec.name, "value": readback})
            );
        } else {
            println!("{} = {:?}", spec.name, readback);
        }
    } else {
        let parsed: f32 = if value.eq_ignore_ascii_case("-inf") {
            f32::NEG_INFINITY
        } else {
            value
                .parse()
                .with_context(|| format!("Invalid numeric value {value:?}"))?
        };
        if spec.name == "MidiSourceDinClock" && parsed != 0.0 && index < 16 {
            let snap = rig.snapshot()?;
            let mut mask = 0u16;
            for b in 0..af16rig_sys::midi_routing::INPUTS.len() as u16 {
                if snap.get("MidiSourceDinClock", b).unwrap_or(0.0) != 0.0 {
                    mask |= 1 << b;
                }
            }
            mask |= 1 << index;
            af16rig_sys::midi_routing::validate_standalone_sync(mask).map_err(|e| anyhow!(e))?;
        }
        let before = rig.get(spec.name, index)?;
        let want_raw = spec.encode(parsed)?;
        let after = rig.set(spec.name, index, parsed)?;
        let matched = spec.encode(after).ok() == Some(want_raw);
        if cli.json {
            println!(
                "{}",
                serde_json::json!({
                    "name": spec.name,
                    "index": index,
                    "before": json_num(before),
                    "after": json_num(after),
                    "matched": matched,
                })
            );
        } else {
            println!(
                "{}[{}]: {} -> {}{}",
                spec.name,
                index,
                format_val(before),
                format_val(after),
                if matched {
                    ""
                } else {
                    " (warning: readback mismatch — pending or refused)"
                }
            );
        }
    }
    Ok(())
}

fn cmd_routes(cli: &Cli, action: Option<&RoutesCmd>) -> Result<()> {
    let rig = open_rig(cli)?;
    let snap = rig.snapshot()?;
    let (current, unknown) = read_route_plan(&snap);

    match action.unwrap_or(&RoutesCmd::Show) {
        RoutesCmd::Show => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "routes": current,
                        "unknown": unknown,
                    }))?
                );
            } else {
                for &d in &routing::DESTS {
                    if let Some(src) = current.0.get(d) {
                        println!("{:<12} ({:<10}) <- {}", routing::display_label(d), d, src);
                    } else if let Some(raw) = unknown.get(d) {
                        println!(
                            "{:<12} ({:<10}) <- <unknown {:#04x}>",
                            routing::display_label(d),
                            d,
                            raw
                        );
                    }
                }
            }
            Ok(())
        }
        RoutesCmd::Export { file } => {
            let json = current.to_json().map_err(|e| anyhow!(e))?;
            fs::write(file, format!("{json}\n"))?;
            println!("Exported {} routes to {}", current.0.len(), file.display());
            Ok(())
        }
        RoutesCmd::Diff { file } => {
            let desired = RoutePlan::from_json(&fs::read_to_string(file)?).map_err(|e| anyhow!(e))?;
            let changes = current.diff(&desired);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&changes)?);
            } else if changes.0.is_empty() {
                println!("No changes.");
            } else {
                for (d, s) in &changes.0 {
                    let prev = current.0.get(d).map(String::as_str).unwrap_or("?");
                    println!("{:<12} : {} -> {}", routing::display_label(d), prev, s);
                }
            }
            Ok(())
        }
        RoutesCmd::Apply { file } => {
            let desired = RoutePlan::from_json(&fs::read_to_string(file)?).map_err(|e| anyhow!(e))?;
            let changes = current.diff(&desired);
            if changes.0.is_empty() {
                println!("No route changes needed.");
                return Ok(());
            }
            for (d, s) in &changes.0 {
                validate_single_route(d, s, cli.mock)?;
            }
            for (d, s) in &changes.0 {
                apply_single_route(&rig, d, s, cli.mock)?;
            }
            println!("Applied {} route changes.", changes.0.len());
            Ok(())
        }
    }
}

fn cmd_clock(cli: &Cli, action: Option<&ClockCmd>) -> Result<()> {
    let backend = alsa_backend(cli);
    match action.unwrap_or(&ClockCmd::Show) {
        ClockCmd::Show => {
            let snap = backend.snapshot(cli.card)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&snap)?);
            } else {
                println!("Card {}: clock = {}", snap.card, snap.clock);
                for (src, valid) in &snap.validity {
                    println!("  {:<10} valid={}", src, valid);
                }
            }
            Ok(())
        }
        ClockCmd::Set { source } => {
            if !cli.allow_writes {
                bail!("Refusing to change ALSA clock without --allow-writes");
            }
            let src: ClockSource = source.parse().map_err(|e: String| anyhow!(e))?;
            let after = if cli.mock {
                backend.set_clock(src, cli.card)?
            } else {
                let rig = open_rig(cli)?;
                let valid = rig.get("ClockSrcValidity", src.validity_index())? == 1.0;
                backend.set_clock_checked(src, cli.card, valid)?
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&after)?);
            } else {
                println!("Clock switched to {} (verified)", after.clock);
            }
            Ok(())
        }
    }
}

fn cmd_meters(cli: &Cli, watch: bool) -> Result<()> {
    let rig = open_rig(cli)?;
    loop {
        let m = rig.read_meters()?;
        if cli.json {
            println!("{}", serde_json::to_string_pretty(&m)?);
        } else {
            if watch {
                print!("\x1b[2J\x1b[H");
            }
            println!("AF16Rig Live VU Meters (dBFS)");
            print_meter_group("Speakers   ", m.speakers());
            print_meter_group("Phones     ", m.phones());
            print_meter_group("Main Mix   ", m.main_mix());
            print_meter_group("Cue Mix    ", m.cue_mix());
            print_meter_group("Aux 1-4    ", m.aux());
            print_meter_group("Analog In  ", m.analog_in());
            print_meter_group("Analog Out ", m.analog_out());
        }
        if !watch {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn print_meter_group(label: &str, vals: &[u16]) {
    let items: Vec<String> = vals
        .iter()
        .map(|&raw| {
            let db = meters::dbfs(raw);
            if db.is_infinite() || db < -60.0 {
                "  -inf".to_string()
            } else {
                format!("{:+6.1}", db)
            }
        })
        .collect();
    println!("  {label}: {}", items.join(" "));
}

fn cmd_presets(cli: &Cli, action: Option<&PresetsCmd>) -> Result<()> {
    let rig = open_rig(cli)?;
    match action.unwrap_or(&PresetsCmd::List) {
        PresetsCmd::List => {
            let snap = rig.snapshot()?;
            let presets = snap.presets()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&presets)?);
            } else {
                for p in presets {
                    println!(
                        "{} Preset {}: {:?}",
                        if p.current { "*" } else { " " },
                        p.slot,
                        p.name
                    );
                }
            }
            Ok(())
        }
        PresetsCmd::Load { slot } => {
            rig.load_preset(*slot)?;
            println!("Loaded preset {slot}");
            Ok(())
        }
        PresetsCmd::Save { slot } => {
            rig.save_preset(*slot)?;
            println!("Saved preset {slot}");
            Ok(())
        }
        PresetsCmd::Rename { slot, name } => {
            if !(1..=8).contains(slot) {
                bail!("Preset slot must be 1..=8");
            }
            let pname = format!("PresetName{slot}");
            let spec = param_by_name(&pname).ok_or_else(|| anyhow!("Unknown {pname}"))?;
            rig.write_string(spec.block, spec.param_id, name)?;
            println!("Renamed preset {slot} to {name:?}");
            Ok(())
        }
    }
}

fn cmd_midi(cli: &Cli, action: Option<&MidiCmd>) -> Result<()> {
    let rig = open_rig(cli)?;
    match action.unwrap_or(&MidiCmd::Show) {
        MidiCmd::Show => {
            let snap = rig.snapshot()?;
            let midi = read_midi_routing(&snap)?;
            if cli.json {
                println!("{}", midi.to_json()?);
            } else {
                println!(
                    "MIDI Mode: {:?} | DIN Clock: {:?} | USB Host Cable: {} | Mixer Ctrl: {}",
                    midi.preferred_mode,
                    midi.din_clock_mode,
                    midi.usb_host_cable_number,
                    midi.mixer_ctrl
                );
                for (out_idx, mask) in midi.masks.iter().enumerate() {
                    let srcs: Vec<&str> = af16rig_sys::midi_routing::decode_mask(*mask)
                        .into_iter()
                        .map(|i| af16rig_sys::midi_routing::INPUTS[i])
                        .collect();
                    println!(
                        "  {:<20} <- [{}]",
                        af16rig_sys::midi_routing::OUTPUTS[out_idx],
                        srcs.join(", ")
                    );
                }
            }
            Ok(())
        }
        MidiCmd::SetRoute { output, input, on } => {
            if *output >= 8 {
                bail!("Output must be 0..=7 (mask outputs)");
            }
            if *input >= af16rig_sys::midi_routing::INPUTS.len() {
                bail!(
                    "Input must be 0..={}",
                    af16rig_sys::midi_routing::INPUTS.len() - 1
                );
            }
            let param_name = af16rig_sys::midi_routing::PARAMS[3 + *output];
            if *output == 7 && *on {
                let snap = rig.snapshot()?;
                let mut midi = read_midi_routing(&snap)?;
                midi.set_route(*output, *input, *on)
                    .map_err(|e| anyhow!(e))?;
            }
            let want = if *on { 1.0 } else { 0.0 };
            let actual = rig.set(param_name, *input as u16, want)?;
            let matched = (actual != 0.0) == *on;
            println!(
                "MIDI route {} <- {} = {}{}",
                af16rig_sys::midi_routing::OUTPUTS[*output],
                af16rig_sys::midi_routing::INPUTS[*input],
                actual != 0.0,
                if matched {
                    ""
                } else {
                    " (warning: readback mismatch — pending or refused)"
                }
            );
            Ok(())
        }
    }
}

fn json_num(v: f32) -> serde_json::Value {
    if v.is_infinite() && v.is_sign_negative() {
        serde_json::Value::String("-inf".into())
    } else if v.is_finite() {
        serde_json::json!(v)
    } else {
        serde_json::Value::Null
    }
}

fn format_val(v: f32) -> String {
    if v.is_infinite() && v.is_sign_negative() {
        "-inf".into()
    } else if (v - v.round()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        format!("{:.2}", v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_midi_set_route_bool_values() {
        let on_cli = Cli::try_parse_from([
            "af16rig-cli",
            "--mock",
            "--allow-writes",
            "midi",
            "set-route",
            "7",
            "5",
            "true",
        ])
        .unwrap();
        assert!(matches!(
            on_cli.command,
            Cmd::Midi {
                action: Some(MidiCmd::SetRoute {
                    output: 7,
                    input: 5,
                    on: true,
                })
            }
        ));

        let off_cli = Cli::try_parse_from([
            "af16rig-cli",
            "--mock",
            "--allow-writes",
            "midi",
            "set-route",
            "7",
            "5",
            "false",
        ])
        .unwrap();
        assert!(matches!(
            off_cli.command,
            Cmd::Midi {
                action: Some(MidiCmd::SetRoute {
                    output: 7,
                    input: 5,
                    on: false,
                })
            }
        ));
    }

    #[test]
    fn parses_negative_set_values() {
        let cli = Cli::try_parse_from([
            "af16rig-cli",
            "--mock",
            "--allow-writes",
            "set",
            "OutputGain",
            "0",
            "-12.5",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Cmd::Set {
                ref name,
                index: 0,
                ref value,
            } if name == "OutputGain" && value == "-12.5"
        ));
    }
}

//! Arturia AFCC-compatible `/api/v1` HTTP + SSE server (`audiofusehttpapi_v1`).
//!
//! Pure `std::net` + `serde_json` implementation (zero extra dependencies):
//! - Localhost-only safety: refuses `--allow-writes` with a non-loopback `--bind`,
//!   validates `Host` (`127.0.0.1`, `localhost`, `[::1]`) to block DNS rebinding,
//!   rejects cross-origin `PUT`/`POST` (`Origin` header present), and never emits
//!   `Access-Control-Allow-Origin: *`.
//! - Read-only by default: hardware-mutating `PUT`/`POST` return `403 Read-Only Resource`
//!   unless `--allow-writes` is passed. `POST /api/v1/update` (SSE subscriptions) works
//!   in read-only mode.
//! - Conformance: accepts both `{"value": ...}` and `{"<param>": ...}` bodies, supports
//!   additive SSE subscriptions with 50 s TTL (`POST /api/v1/update`, `GET /api/v1/update/endpoints`),
//!   and emits `event: update` with `{"payload":[{"key":"...","value":...}]}`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use af16rig_proto::{meters, param_by_name, DeviceSnapshot, ParamKind, Rig};
use af16rig_sys::alsa::{AlsaBackend, ClockSource};
use af16rig_sys::routing;

use crate::AnyTransport;

const SUBSCRIPTION_TTL: Duration = Duration::from_secs(50);

/// Every firmware parameter name referenced by this module, verified by unit test.
#[cfg(test)]
const API_PARAM_NAMES: &[&str] = &[
    "SerialNumber",
    "DeviceName",
    "FwVersion",
    "LevelSpeakers",
    "MuteSpeakers",
    "DimSpeakers",
    "MonoSpeakers",
    "AltSpkEnable",
    "MonitorReferenceLevel",
    "ImmersiveEnableReference",
    "ImmersiveControls",
    "ImmersiveAvDelay",
    "ImmersiveBassManagementFrequency",
    "CueModeEnabled",
    "CueSelectionL",
    "CueSelectionR",
    "OutputSourceSelection",
    "InputGainBackLine",
    "PhaseBackLine",
    "HpfBackLine",
    "InputLinkBack",
    "InputGainFrontMic",
    "Act48VFrontMic",
    "PhaseFrontMic",
    "InstLineMode",
    "HpfFrontMic",
    "ForceRearInput",
    "OutputGain",
    "OutputLink",
    "AdatOutputGain",
    "ClockSrcValidity",
    "CurrentPreset",
    "PresetHasChanged",
    "PresetName1",
    "PresetName2",
    "PresetName3",
    "PresetName4",
    "PresetName5",
    "PresetName6",
    "PresetName7",
    "PresetName8",
    "MidiSourceDinClock",
];

pub struct ServerState {
    pub rig: Rig<AnyTransport>,
    pub alsa: Box<dyn AlsaBackend + Send>,
    pub card: Option<u32>,
    pub mock: bool,
    pub allow_writes: bool,
    pub subscriptions: BTreeMap<String, Instant>,
}

#[derive(Debug)]
struct HttpRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
}

#[derive(Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: &'static str,
    pub body: Value,
}

impl HttpResponse {
    fn ok(body: Value) -> Self {
        Self {
            status: 200,
            reason: "OK",
            body,
        }
    }
    fn err(status: u16, reason: &'static str, msg: impl Into<String>) -> Self {
        Self {
            status,
            reason,
            body: json!({ "error": msg.into() }),
        }
    }
}

pub fn is_loopback_bind(bind: &str) -> bool {
    let trimmed = bind.trim().trim_matches(|c| c == '[' || c == ']');
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    trimmed.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_allowed_host_header(host: &str) -> bool {
    let host = host.trim();
    let bare = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((v6, _)) => v6,
            None => return false,
        }
    } else {
        host.split_once(':').map_or(host, |(h, _)| h)
    };
    bare.eq_ignore_ascii_case("localhost") || bare == "127.0.0.1" || bare == "::1"
}

pub fn run_server(
    bind: &str,
    port: u16,
    rig: Rig<AnyTransport>,
    alsa: Box<dyn AlsaBackend + Send>,
    card: Option<u32>,
    mock: bool,
    allow_writes: bool,
) -> Result<()> {
    if allow_writes && !is_loopback_bind(bind) {
        bail!(
            "Refusing --allow-writes on non-loopback bind address {bind:?}; use 127.0.0.1 or ::1"
        );
    }

    let addr = format!("{bind}:{port}");
    let listener = TcpListener::bind(&addr).with_context(|| format!("Failed to bind {addr}"))?;
    let local = listener.local_addr()?;
    eprintln!(
        "AF16Rig HTTP API (audiofusehttpapi_v1) listening on http://{local}/api/v1 ({}, {})",
        if mock { "MOCK" } else { "LIVE" },
        if allow_writes {
            "WRITES ENABLED"
        } else {
            "read-only"
        }
    );

    let shared = Arc::new(Mutex::new(ServerState {
        rig,
        alsa,
        card,
        mock,
        allow_writes,
        subscriptions: BTreeMap::new(),
    }));

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let shared = Arc::clone(&shared);
        thread::spawn(move || {
            let _ = handle_connection(stream, shared);
        });
    }
    Ok(())
}

fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<ServerState>>) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let req = match read_request(&stream) {
        Ok(Some(r)) => r,
        _ => return Ok(()),
    };

    if let Some(host) = req.headers.get("host") {
        if !is_allowed_host_header(host) {
            let resp = HttpResponse::err(403, "Forbidden", "Forbidden Host header");
            write_json_response(&mut stream, &resp)?;
            return Ok(());
        }
    }

    if req.method == "OPTIONS" {
        if req.headers.contains_key("origin") {
            let resp = HttpResponse::err(403, "Forbidden", "Cross-origin requests are forbidden");
            write_json_response(&mut stream, &resp)?;
        } else {
            let resp = "HTTP/1.1 204 No Content\r\n\
                Allow: GET, PUT, POST, OPTIONS\r\n\
                Content-Length: 0\r\n\
                Connection: close\r\n\r\n";
            stream.write_all(resp.as_bytes())?;
        }
        return Ok(());
    }

    let path = req.path.split('?').next().unwrap_or(&req.path);
    if req.method == "GET" && path == "/api/v1/events" {
        return handle_sse(stream, state);
    }

    let resp = {
        let mut guard = state.lock().unwrap();
        dispatch(&mut guard, &req)
    };
    write_json_response(&mut stream, &resp)?;
    Ok(())
}

fn read_request(stream: &TcpStream) -> Result<Option<HttpRequest>> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(None);
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_uppercase();
    let path = parts.next().unwrap_or("/").to_string();

    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut buf)?;
    }
    let body = String::from_utf8_lossy(&buf).into_owned();

    Ok(Some(HttpRequest {
        method,
        path,
        headers,
        body,
    }))
}

fn write_json_response(stream: &mut TcpStream, resp: &HttpResponse) -> Result<()> {
    let payload = serde_json::to_string(&resp.body)?;
    let header = format!(
        "HTTP/1.1 {} {}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        resp.status,
        resp.reason,
        payload.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(payload.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn prune_subscriptions(subs: &mut BTreeMap<String, Instant>) {
    let now = Instant::now();
    subs.retain(|_, exp| *exp > now);
}

fn active_subscription_keys(subs: &mut BTreeMap<String, Instant>) -> Vec<String> {
    prune_subscriptions(subs);
    subs.keys().cloned().collect()
}

fn handle_sse(mut stream: TcpStream, state: Arc<Mutex<ServerState>>) -> Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let headers = "HTTP/1.1 200 OK\r\n\
        Content-Type: text/event-stream\r\n\
        Cache-Control: no-cache\r\n\
        Connection: keep-alive\r\n\r\n";
    stream.write_all(headers.as_bytes())?;
    stream.flush()?;

    let mut prev: BTreeMap<String, Value> = BTreeMap::new();
    let mut last_heartbeat = Instant::now();
    loop {
        let cur: Option<BTreeMap<String, Value>> = {
            let mut guard = state.lock().unwrap();
            let endpoints = active_subscription_keys(&mut guard.subscriptions);
            if endpoints.is_empty() {
                Some(BTreeMap::new())
            } else {
                guard.rig.snapshot().ok().map(|snap| {
                    let mut map = BTreeMap::new();
                    for ep in &endpoints {
                        if let Some(val) = evaluate_subscription_endpoint(&guard, &snap, ep) {
                            map.insert(ep.clone(), val);
                        }
                    }
                    map
                })
            }
        };

        if let Some(cur_map) = cur {
            let mut changes = Vec::new();
            for (ep, val) in &cur_map {
                if prev.get(ep) != Some(val) {
                    changes.push(json!({ "key": ep, "value": val }));
                }
            }
            if !changes.is_empty() {
                let ev = format!(
                    "event: update\ndata: {}\n\n",
                    json!({ "payload": changes })
                );
                if stream.write_all(ev.as_bytes()).is_err() || stream.flush().is_err() {
                    return Ok(());
                }
            }
            prev = cur_map;
        }

        if last_heartbeat.elapsed() >= Duration::from_secs(5) {
            last_heartbeat = Instant::now();
            if stream.write_all(b"event: heartbeat\ndata: {}\n\n").is_err()
                || stream.flush().is_err()
            {
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn is_supported_subscription_path(endpoint: &str) -> bool {
    let normalized = endpoint.strip_prefix("/api/v1").unwrap_or(endpoint);
    let segs: Vec<&str> = normalized
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    match segs.as_slice() {
        ["monitoring", p] => matches!(
            *p,
            "volume"
                | "mute"
                | "dim"
                | "mono"
                | "ab_speaker_set"
                | "reference_level"
                | "is_at_reference_level"
                | "lip_sync"
                | "av_delay_ms"
                | "source"
        ),
        ["monitoring", "phones", "1", "source"] => true,
        ["input", "analog", idx_s, p] => idx_s.parse::<u16>().is_ok_and(|idx| {
            (1..=16).contains(&idx)
                && (matches!(*p, "gain" | "phase_invert" | "hpf" | "link")
                    || (idx <= 2 && matches!(*p, "48v" | "inst" | "rear")))
        }),
        ["input", "front_mic", idx_s, p] => idx_s.parse::<u16>().is_ok_and(|idx| {
            (1..=2).contains(&idx)
                && matches!(*p, "gain" | "48v" | "phase_invert" | "inst" | "hpf")
        }),
        ["output", "analog", idx_s, p] => idx_s
            .parse::<u16>()
            .is_ok_and(|idx| (1..=8).contains(&idx) && matches!(*p, "volume" | "link" | "source")),
        ["output", "adat", idx_s, p] => idx_s
            .parse::<u16>()
            .is_ok_and(|idx| (1..=16).contains(&idx) && matches!(*p, "volume" | "source")),
        ["clock", p] => matches!(
            *p,
            "current_source" | "preferred_source" | "sample_rate" | "sync"
        ),
        ["preset", p] => matches!(*p, "slot" | "name" | "names" | "saved"),
        _ => false,
    }
}

fn evaluate_subscription_endpoint(
    state: &ServerState,
    snap: &DeviceSnapshot,
    endpoint: &str,
) -> Option<Value> {
    let normalized = endpoint.strip_prefix("/api/v1").unwrap_or(endpoint);
    let segs: Vec<&str> = normalized
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let resp = match segs.as_slice() {
        ["monitoring", param] => handle_monitoring_param(state, snap, param, None),
        ["monitoring", "phones", idx_s, param] => idx_s
            .parse::<u16>()
            .ok()
            .map(|idx| handle_phones_param(snap, idx, param, None))?,
        ["input", "analog", idx_s, param] => idx_s
            .parse::<u16>()
            .ok()
            .map(|idx| handle_analog_input_param(state, snap, idx, param, None))?,
        ["input", "front_mic", idx_s, param] => idx_s
            .parse::<u16>()
            .ok()
            .map(|idx| handle_front_mic_param(state, snap, idx, param, None))?,
        ["output", "analog", idx_s, param] => idx_s
            .parse::<u16>()
            .ok()
            .map(|idx| handle_analog_output_param(state, snap, idx, param, None))?,
        ["output", "adat", idx_s, param] => idx_s
            .parse::<u16>()
            .ok()
            .map(|idx| handle_adat_output_param(state, snap, idx, param, None))?,
        ["clock", param] => handle_clock_param(state, param, None),
        ["preset", param] => handle_preset_param(state, snap, param, None),
        _ => return None,
    };
    if resp.status == 200 {
        resp.body.get("value").cloned().or(Some(resp.body))
    } else {
        None
    }
}

fn get_param(snap: &DeviceSnapshot, name: &str, idx: u16) -> Result<f32, HttpResponse> {
    snap.get(name, idx)
        .map_err(|e| HttpResponse::err(500, "Internal Server Error", e.to_string()))
}

fn get_string(snap: &DeviceSnapshot, name: &str) -> Result<String, HttpResponse> {
    snap.string(name)
        .map_err(|e| HttpResponse::err(500, "Internal Server Error", e.to_string()))
}

fn dispatch(state: &mut ServerState, req: &HttpRequest) -> HttpResponse {
    if let Some(host) = req.headers.get("host") {
        if !is_allowed_host_header(host) {
            return HttpResponse::err(403, "Forbidden", "Forbidden Host header");
        }
    }

    let is_write = matches!(req.method.as_str(), "PUT" | "POST");
    if is_write && req.headers.contains_key("origin") {
        return HttpResponse::err(403, "Forbidden", "Cross-origin write requests are forbidden");
    }

    let raw_path = req.path.split('?').next().unwrap_or(&req.path);
    let Some(sub) = raw_path.strip_prefix("/api/v1") else {
        return HttpResponse::err(404, "Not Found", "Expected /api/v1 prefix");
    };
    let sub = if sub.is_empty() { "/" } else { sub };
    let segs: Vec<&str> = sub
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    if req.method == "GET" && segs == ["version"] {
        return HttpResponse::ok(json!({
            "api": "audiofusehttpapi_v1",
            "version": env!("CARGO_PKG_VERSION"),
            "mock": state.mock,
            "allow_writes": state.allow_writes,
        }));
    }

    // SSE subscription management works even in read-only mode (no hardware writes).
    if segs == ["update", "endpoints"] && req.method == "GET" {
        let eps = active_subscription_keys(&mut state.subscriptions);
        return HttpResponse::ok(json!({ "endpoints": eps }));
    }
    if segs == ["update"] && req.method == "POST" {
        if req.body.trim().is_empty() {
            return HttpResponse::err(400, "Bad Request", "Empty Request Body");
        }
        let body: Value = match serde_json::from_str(&req.body) {
            Ok(v) => v,
            Err(_) => return HttpResponse::err(400, "Bad Request", "Request Body Parsing Failed"),
        };
        let Some(arr) = body.get("endpoints").and_then(|v| v.as_array()) else {
            return HttpResponse::err(400, "Bad Request", "Invalid Value Type");
        };
        prune_subscriptions(&mut state.subscriptions);
        let expires = Instant::now() + SUBSCRIPTION_TTL;
        for item in arr {
            let Some(ep) = item.as_str() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value Type");
            };
            let normalized = ep.strip_prefix("/api/v1").unwrap_or(ep);
            if is_supported_subscription_path(normalized) {
                state.subscriptions.insert(normalized.to_string(), expires);
            }
        }
        let eps = active_subscription_keys(&mut state.subscriptions);
        return HttpResponse::ok(json!({ "endpoints": eps }));
    }

    let snap = match state.rig.snapshot() {
        Ok(s) => s,
        Err(e) => return HttpResponse::err(503, "Service Unavailable", e.to_string()),
    };
    let serial = match get_string(&snap, "SerialNumber") {
        Ok(s) => s,
        Err(r) => return r,
    };
    let dev_name = match get_string(&snap, "DeviceName") {
        Ok(s) => s,
        Err(r) => return r,
    };

    if req.method == "GET" && segs == ["devices"] {
        let fw = match (
            get_param(&snap, "FwVersion", 0),
            get_param(&snap, "FwVersion", 1),
            get_param(&snap, "FwVersion", 2),
        ) {
            (Ok(a), Ok(b), Ok(c)) => [a as u16, b as u16, c as u16],
            (Err(r), _, _) | (_, Err(r), _) | (_, _, Err(r)) => return r,
        };
        return HttpResponse::ok(json!([{
            "id": serial,
            "name": dev_name,
            "pid": "0xaf21",
            "fw_version": format!("{}.{}.{}", fw[0], fw[1], fw[2]),
            "mock": state.mock,
        }]));
    }

    if let Some(target) = req.headers.get("targeted-device") {
        if !target.is_empty() && target != &serial && target != &dev_name {
            return HttpResponse::err(404, "Not Found", "Device Not Found");
        }
    }

    if !is_write && req.method != "GET" {
        return HttpResponse::err(405, "Method Not Allowed", "Invalid Request");
    }
    if is_write && !state.allow_writes {
        return HttpResponse::err(403, "Forbidden", "Read-Only Resource");
    }

    let body_json: Option<Value> = if is_write {
        if req.body.trim().is_empty() {
            return HttpResponse::err(400, "Bad Request", "Empty Request Body");
        }
        match serde_json::from_str(&req.body) {
            Ok(v) => Some(v),
            Err(_) => return HttpResponse::err(400, "Bad Request", "Request Body Parsing Failed"),
        }
    } else {
        None
    };

    match segs.as_slice() {
        ["monitoring"] if !is_write => match build_monitoring_summary(&snap) {
            Ok(v) => HttpResponse::ok(v),
            Err(r) => r,
        },
        ["monitoring", "source_options"] if !is_write => {
            HttpResponse::ok(json!({ "value": source_options() }))
        }
        ["monitoring", param] => handle_monitoring_param(state, &snap, param, body_json.as_ref()),
        ["monitoring", "phones", idx_s, param] => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            handle_phones_param(&snap, idx, param, body_json.as_ref())
        }
        ["input", "analog", idx_s] if !is_write => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            if !(1..=16).contains(&idx) {
                return HttpResponse::err(404, "Not Found", "Not Available");
            }
            match build_analog_input_summary(&snap, idx) {
                Ok(v) => HttpResponse::ok(v),
                Err(r) => r,
            }
        }
        ["input", "analog", idx_s, param] => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            handle_analog_input_param(state, &snap, idx, param, body_json.as_ref())
        }
        ["input", "front_mic", idx_s, param] => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            handle_front_mic_param(state, &snap, idx, param, body_json.as_ref())
        }
        ["output", "analog", idx_s, param] => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            handle_analog_output_param(state, &snap, idx, param, body_json.as_ref())
        }
        ["output", "adat", idx_s, param] => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            handle_adat_output_param(state, &snap, idx, param, body_json.as_ref())
        }
        ["clock"] if !is_write => match state.alsa.snapshot(state.card) {
            Ok(a) => {
                let hz = a.streams.get("playback").and_then(|s| s.hz);
                HttpResponse::ok(json!({
                    "current_source": a.clock.to_string(),
                    "source_options": ["internal", "adat", "word"],
                    "sample_rate": hz,
                    "sync": a.validity.get(&a.clock).copied().unwrap_or(true),
                }))
            }
            Err(e) => HttpResponse::err(503, "Service Unavailable", e.to_string()),
        },
        ["clock", param] => handle_clock_param(state, param, body_json.as_ref()),
        ["preset"] if !is_write => match build_preset_summary(&snap) {
            Ok(v) => HttpResponse::ok(v),
            Err(r) => r,
        },
        ["preset", param] => handle_preset_param(state, &snap, param, body_json.as_ref()),
        ["meters"] if !is_write => match state.rig.read_meters() {
            Ok(m) => {
                let to_db = |slice: &[u16]| -> Vec<f32> {
                    slice
                        .iter()
                        .map(|&raw| {
                            let db = meters::dbfs(raw);
                            if db.is_finite() { db } else { -120.0 }
                        })
                        .collect()
                };
                HttpResponse::ok(json!({
                    "speakers": to_db(m.speakers()),
                    "phones": to_db(m.phones()),
                    "main_mix": to_db(m.main_mix()),
                    "cue_mix": to_db(m.cue_mix()),
                    "aux": to_db(m.aux()),
                    "analog_in": to_db(m.analog_in()),
                    "analog_out": to_db(m.analog_out()),
                }))
            }
            Err(e) => HttpResponse::err(503, "Service Unavailable", e.to_string()),
        },
        ["raw", name, idx_s] => {
            let Ok(idx) = idx_s.parse::<u16>() else {
                return HttpResponse::err(400, "Bad Request", "Invalid Value");
            };
            handle_raw_param(state, &snap, name, idx, body_json.as_ref())
        }
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn build_monitoring_summary(snap: &DeviceSnapshot) -> Result<Value, HttpResponse> {
    Ok(json!({
        "volume": get_param(snap, "LevelSpeakers", 0)?,
        "mute": get_param(snap, "MuteSpeakers", 0)? != 0.0,
        "dim": get_param(snap, "DimSpeakers", 0)? != 0.0,
        "mono": get_param(snap, "MonoSpeakers", 0)? != 0.0,
        "ab_speaker_set": get_param(snap, "AltSpkEnable", 0)? != 0.0,
        "reference_level": get_param(snap, "MonitorReferenceLevel", 0)?,
        "is_at_reference_level": get_param(snap, "ImmersiveEnableReference", 0)? != 0.0,
        "lip_sync": get_param(snap, "ImmersiveControls", 4)? != 0.0,
        "av_delay_ms": get_param(snap, "ImmersiveAvDelay", 0)?,
        "source": [
            current_dest_source(snap, "SpeakersL")?,
            current_dest_source(snap, "SpeakersR")?,
        ],
    }))
}

fn build_analog_input_summary(snap: &DeviceSnapshot, idx: u16) -> Result<Value, HttpResponse> {
    let i = idx - 1;
    let pair = i / 2;
    let mut obj = json!({
        "index": idx,
        "gain": get_param(snap, "InputGainBackLine", i)?,
        "phase_invert": get_param(snap, "PhaseBackLine", i)? != 0.0,
        "hpf": get_param(snap, "HpfBackLine", i)? != 0.0,
        "link": get_param(snap, "InputLinkBack", pair * 2)? != 0.0,
    });
    if idx <= 2 {
        let map = obj.as_object_mut().unwrap();
        map.insert("front_mic_gain".into(), json!(get_param(snap, "InputGainFrontMic", i)?));
        map.insert("48v".into(), json!(get_param(snap, "Act48VFrontMic", i)? != 0.0));
        map.insert("inst".into(), json!(get_param(snap, "InstLineMode", i)? != 0.0));
        map.insert("rear".into(), json!(get_param(snap, "ForceRearInput", i)? != 0.0));
    }
    Ok(obj)
}

fn build_preset_summary(snap: &DeviceSnapshot) -> Result<Value, HttpResponse> {
    let slot = get_param(snap, "CurrentPreset", 0)?.round() as u16;
    let mut names = Vec::with_capacity(8);
    for i in 1..=8 {
        names.push(get_string(snap, &format!("PresetName{i}"))?);
    }
    let name = if (1..=8).contains(&slot) {
        names[(slot - 1) as usize].clone()
    } else {
        "Factory".into()
    };
    Ok(json!({
        "slot": slot,
        "name": name,
        "names": names,
        "saved": get_param(snap, "PresetHasChanged", 0)? == 0.0,
    }))
}

fn source_options() -> Vec<&'static str> {
    let mut opts = Vec::with_capacity(routing::SOURCES.len() + 1);
    opts.push("Off");
    opts.extend_from_slice(&routing::SOURCES);
    opts
}

fn current_dest_source(snap: &DeviceSnapshot, dest: &str) -> Result<String, HttpResponse> {
    let idx = routing::dest_index(dest)
        .ok_or_else(|| HttpResponse::err(500, "Internal Server Error", "Unknown destination"))?;
    let cue_en = get_param(snap, "CueModeEnabled", 0)? != 0.0;
    if cue_en {
        if get_param(snap, "CueSelectionL", idx)? != 0.0 {
            return Ok("CueL".into());
        }
        if get_param(snap, "CueSelectionR", idx)? != 0.0 {
            return Ok("CueR".into());
        }
    }
    let raw = get_param(snap, "OutputSourceSelection", idx)? as u16;
    Ok(routing::source_name(raw).unwrap_or("Off").to_string())
}

fn pick_body_value<'a>(body: &'a Value, param_key: &str) -> &'a Value {
    body.get("value")
        .or_else(|| body.get(param_key))
        .unwrap_or(body)
}

fn extract_f32(body: &Value, param_key: &str) -> Result<f32, HttpResponse> {
    let v = pick_body_value(body, param_key);
    if let Some(n) = v.as_f64() {
        Ok(n as f32)
    } else if let Some(b) = v.as_bool() {
        Ok(if b { 1.0 } else { 0.0 })
    } else {
        Err(HttpResponse::err(400, "Bad Request", "Invalid Value Type"))
    }
}

fn extract_bool(body: &Value, param_key: &str) -> Result<bool, HttpResponse> {
    let v = pick_body_value(body, param_key);
    if let Some(b) = v.as_bool() {
        Ok(b)
    } else if let Some(n) = v.as_i64() {
        Ok(n != 0)
    } else {
        Err(HttpResponse::err(400, "Bad Request", "Invalid Value Type"))
    }
}

fn extract_str(body: &Value, param_key: &str) -> Result<String, HttpResponse> {
    let v = pick_body_value(body, param_key);
    v.as_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| HttpResponse::err(400, "Bad Request", "Invalid Value Type"))
}

fn set_numeric(state: &ServerState, name: &str, idx: u16, val: f32) -> HttpResponse {
    if name == "MidiSourceDinClock" && val != 0.0 && idx < 16 {
        if let Ok(snap) = state.rig.snapshot() {
            let mut mask = 0u16;
            for b in 0..af16rig_sys::midi_routing::INPUTS.len() as u16 {
                if snap.get("MidiSourceDinClock", b).unwrap_or(0.0) != 0.0 {
                    mask |= 1 << b;
                }
            }
            mask |= 1 << idx;
            if let Err(e) = af16rig_sys::midi_routing::validate_standalone_sync(mask) {
                return HttpResponse::err(400, "Bad Request", e);
            }
        }
    }
    let want_raw = param_by_name(name).and_then(|p| p.encode(val).ok());
    match state.rig.set(name, idx, val) {
        Ok(after) => {
            let matched = want_raw
                .zip(param_by_name(name).and_then(|p| p.encode(after).ok()))
                .is_none_or(|(w, g)| w == g);
            HttpResponse::ok(json!({ "value": after, "matched": matched }))
        }
        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
    }
}

fn set_route_str(state: &ServerState, dest: &str, source: &str) -> HttpResponse {
    let Some(idx) = routing::dest_index(dest) else {
        return HttpResponse::err(404, "Not Found", "Not Available");
    };
    if routing::cue_bit(dest, source).is_some() {
        return HttpResponse::err(
            400,
            "Bad Request",
            "Cue routing writes are disabled on live hardware (unverified)",
        );
    }
    let Some(src_id) = routing::source_id(source) else {
        return HttpResponse::err(400, "Bad Request", "Invalid Value");
    };
    match state.rig.route(idx, src_id) {
        Ok(actual) => {
            let got = routing::source_name(actual).unwrap_or("Off");
            HttpResponse::ok(json!({ "value": got, "matched": actual == src_id }))
        }
        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
    }
}

fn handle_monitoring_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    if param == "source" {
        return match body {
            None => match (
                current_dest_source(snap, "SpeakersL"),
                current_dest_source(snap, "SpeakersR"),
            ) {
                (Ok(l), Ok(r)) => HttpResponse::ok(json!({ "value": [l, r] })),
                (Err(e), _) | (_, Err(e)) => e,
            },
            Some(_) => HttpResponse::err(
                400,
                "Bad Request",
                "Speakers is a stereo pair; use per-channel routing instead of a single source write",
            ),
        };
    }

    let mapping = match param {
        "volume" => Some(("LevelSpeakers", 0u16, false)),
        "mute" => Some(("MuteSpeakers", 0, true)),
        "dim" => Some(("DimSpeakers", 0, true)),
        "mono" => Some(("MonoSpeakers", 0, true)),
        "ab_speaker_set" => Some(("AltSpkEnable", 0, true)),
        "reference_level" => Some(("MonitorReferenceLevel", 0, false)),
        "is_at_reference_level" => Some(("ImmersiveEnableReference", 0, true)),
        "lip_sync" => Some(("ImmersiveControls", 4, true)),
        "av_delay_ms" => Some(("ImmersiveAvDelay", 0, false)),
        _ => None,
    };
    let Some((fw_name, fw_idx, is_bool)) = mapping else {
        return HttpResponse::err(404, "Not Found", "Not Available");
    };
    match body {
        None => match get_param(snap, fw_name, fw_idx) {
            Ok(v) if is_bool => HttpResponse::ok(json!({ "value": v != 0.0 })),
            Ok(v) => HttpResponse::ok(json!({ "value": v })),
            Err(r) => r,
        },
        Some(b) => {
            let val = if is_bool {
                match extract_bool(b, param) {
                    Ok(v) => if v { 1.0 } else { 0.0 },
                    Err(r) => return r,
                }
            } else {
                match extract_f32(b, param) {
                    Ok(v) => v,
                    Err(r) => return r,
                }
            };
            set_numeric(state, fw_name, fw_idx, val)
        }
    }
}

fn handle_phones_param(
    snap: &DeviceSnapshot,
    idx: u16,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    if idx != 1 {
        return HttpResponse::err(404, "Not Found", "Not Available");
    }
    match param {
        "source_options" if body.is_none() => HttpResponse::ok(json!({ "value": source_options() })),
        "source" => match body {
            None => match (
                current_dest_source(snap, "PhonesL"),
                current_dest_source(snap, "PhonesR"),
            ) {
                (Ok(l), Ok(r)) => HttpResponse::ok(json!({ "value": [l, r] })),
                (Err(e), _) | (_, Err(e)) => e,
            },
            Some(_) => HttpResponse::err(
                400,
                "Bad Request",
                "Phones is a stereo pair; use per-channel routing instead of a single source write",
            ),
        },
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn handle_analog_input_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    idx: u16,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    if !(1..=16).contains(&idx) {
        return HttpResponse::err(404, "Not Found", "Not Available");
    }
    let i = idx - 1;
    match param {
        "gain" => match body {
            None => match get_param(snap, "InputGainBackLine", i) {
                Ok(v) => HttpResponse::ok(json!({ "value": v })),
                Err(r) => r,
            },
            Some(b) => match extract_f32(b, param) {
                Ok(v) => set_numeric(state, "InputGainBackLine", i, v),
                Err(r) => r,
            },
        },
        "phase_invert" => match body {
            None => match get_param(snap, "PhaseBackLine", i) {
                Ok(v) => HttpResponse::ok(json!({ "value": v != 0.0 })),
                Err(r) => r,
            },
            Some(b) => match extract_bool(b, param) {
                Ok(v) => set_numeric(state, "PhaseBackLine", i, if v { 1.0 } else { 0.0 }),
                Err(r) => r,
            },
        },
        "hpf" => match body {
            None => match get_param(snap, "HpfBackLine", i) {
                Ok(v) => HttpResponse::ok(json!({ "value": v != 0.0 })),
                Err(r) => r,
            },
            Some(b) => match extract_bool(b, param) {
                Ok(v) => set_numeric(state, "HpfBackLine", i, if v { 1.0 } else { 0.0 }),
                Err(r) => r,
            },
        },
        "link" => {
            let pair = i / 2;
            match body {
                None => match get_param(snap, "InputLinkBack", pair * 2) {
                    Ok(v) => HttpResponse::ok(json!({ "value": v != 0.0 })),
                    Err(r) => r,
                },
                Some(b) => match extract_bool(b, param) {
                    Ok(v) => match state.rig.set_link("InputLinkBack", pair, v) {
                        Ok(()) => HttpResponse::ok(json!({ "value": v })),
                        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                    },
                    Err(r) => r,
                },
            }
        }
        "48v" | "inst" | "rear" if idx <= 2 => {
            let fw = match param {
                "48v" => "Act48VFrontMic",
                "inst" => "InstLineMode",
                "rear" => "ForceRearInput",
                _ => unreachable!(),
            };
            match body {
                None => match get_param(snap, fw, i) {
                    Ok(v) => HttpResponse::ok(json!({ "value": v != 0.0 })),
                    Err(r) => r,
                },
                Some(b) => match extract_bool(b, param) {
                    Ok(v) => set_numeric(state, fw, i, if v { 1.0 } else { 0.0 }),
                    Err(r) => r,
                },
            }
        }
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn handle_front_mic_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    idx: u16,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    if !(1..=2).contains(&idx) {
        return HttpResponse::err(404, "Not Found", "Not Available");
    }
    let i = idx - 1;
    let (fw, is_bool) = match param {
        "gain" => ("InputGainFrontMic", false),
        "48v" => ("Act48VFrontMic", true),
        "phase_invert" => ("PhaseFrontMic", true),
        "inst" => ("InstLineMode", true),
        "hpf" => ("HpfFrontMic", true),
        _ => return HttpResponse::err(404, "Not Found", "Not Available"),
    };
    match body {
        None => match get_param(snap, fw, i) {
            Ok(v) if is_bool => HttpResponse::ok(json!({ "value": v != 0.0 })),
            Ok(v) => HttpResponse::ok(json!({ "value": v })),
            Err(r) => r,
        },
        Some(b) => {
            let val = if is_bool {
                match extract_bool(b, param) {
                    Ok(v) => if v { 1.0 } else { 0.0 },
                    Err(r) => return r,
                }
            } else {
                match extract_f32(b, param) {
                    Ok(v) => v,
                    Err(r) => return r,
                }
            };
            set_numeric(state, fw, i, val)
        }
    }
}

fn handle_analog_output_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    idx: u16,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    if !(1..=8).contains(&idx) {
        return HttpResponse::err(404, "Not Found", "Not Available");
    }
    let dest = format!("Analog{idx}");
    match param {
        "volume" => match body {
            None => match get_param(snap, "OutputGain", idx - 1) {
                Ok(v) => HttpResponse::ok(json!({ "value": v })),
                Err(r) => r,
            },
            Some(b) => match extract_f32(b, param) {
                Ok(v) => set_numeric(state, "OutputGain", idx - 1, v),
                Err(r) => r,
            },
        },
        "link" => {
            let pair = (idx - 1) / 2;
            match body {
                None => match get_param(snap, "OutputLink", pair * 2) {
                    Ok(v) => HttpResponse::ok(json!({ "value": v != 0.0 })),
                    Err(r) => r,
                },
                Some(b) => match extract_bool(b, param) {
                    Ok(v) => match state.rig.set_link("OutputLink", pair, v) {
                        Ok(()) => HttpResponse::ok(json!({ "value": v })),
                        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                    },
                    Err(r) => r,
                },
            }
        }
        "source_options" if body.is_none() => HttpResponse::ok(json!({ "value": source_options() })),
        "source" => match body {
            None => match current_dest_source(snap, &dest) {
                Ok(s) => HttpResponse::ok(json!({ "value": s })),
                Err(r) => r,
            },
            Some(b) => match extract_str(b, param) {
                Ok(s) => set_route_str(state, &dest, &s),
                Err(r) => r,
            },
        },
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn handle_adat_output_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    idx: u16,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    if !(1..=16).contains(&idx) {
        return HttpResponse::err(404, "Not Found", "Not Available");
    }
    let dest = format!("ADAT{idx}");
    match param {
        "volume" => match body {
            None => match get_param(snap, "AdatOutputGain", idx - 1) {
                Ok(v) => HttpResponse::ok(json!({ "value": v })),
                Err(r) => r,
            },
            Some(b) => match extract_f32(b, param) {
                Ok(v) => set_numeric(state, "AdatOutputGain", idx - 1, v),
                Err(r) => r,
            },
        },
        "source_options" if body.is_none() => HttpResponse::ok(json!({ "value": source_options() })),
        "source" => match body {
            None => match current_dest_source(snap, &dest) {
                Ok(s) => HttpResponse::ok(json!({ "value": s })),
                Err(r) => r,
            },
            Some(b) => match extract_str(b, param) {
                Ok(s) => set_route_str(state, &dest, &s),
                Err(r) => r,
            },
        },
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn handle_clock_param(state: &ServerState, param: &str, body: Option<&Value>) -> HttpResponse {
    match param {
        "source_options" if body.is_none() => {
            HttpResponse::ok(json!({ "value": ["internal", "adat", "word"] }))
        }
        "sample_rate_options" if body.is_none() => {
            HttpResponse::ok(json!({ "value": [44100, 48000, 88200, 96000, 176400, 192000] }))
        }
        "current_source" | "preferred_source" => match body {
            None => match state.alsa.snapshot(state.card) {
                Ok(a) => HttpResponse::ok(json!({ "value": a.clock.to_string() })),
                Err(e) => HttpResponse::err(503, "Service Unavailable", e.to_string()),
            },
            Some(b) => {
                let s = match extract_str(b, param) {
                    Ok(s) => s,
                    Err(r) => return r,
                };
                let src: ClockSource = match s.parse() {
                    Ok(c) => c,
                    Err(e) => return HttpResponse::err(400, "Bad Request", e),
                };
                let res = if state.mock {
                    state.alsa.set_clock(src, state.card)
                } else {
                    match state.rig.get("ClockSrcValidity", src.validity_index()) {
                        Ok(v) => state.alsa.set_clock_checked(src, state.card, v == 1.0),
                        Err(e) => {
                            return HttpResponse::err(503, "Service Unavailable", e.to_string())
                        }
                    }
                };
                match res {
                    Ok(after) => HttpResponse::ok(json!({ "value": after.clock.to_string() })),
                    Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                }
            }
        },
        "sample_rate" if body.is_none() => match state.alsa.snapshot(state.card) {
            Ok(a) => HttpResponse::ok(json!({ "value": a.streams.get("playback").and_then(|s| s.hz) })),
            Err(e) => HttpResponse::err(503, "Service Unavailable", e.to_string()),
        },
        "sync" if body.is_none() => match state.alsa.snapshot(state.card) {
            Ok(a) => HttpResponse::ok(json!({ "value": a.validity.get(&a.clock).copied().unwrap_or(true) })),
            Err(e) => HttpResponse::err(503, "Service Unavailable", e.to_string()),
        },
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn handle_preset_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    param: &str,
    body: Option<&Value>,
) -> HttpResponse {
    match param {
        "names" if body.is_none() => {
            let mut names = Vec::with_capacity(8);
            for i in 1..=8 {
                match get_string(snap, &format!("PresetName{i}")) {
                    Ok(s) => names.push(s),
                    Err(r) => return r,
                }
            }
            HttpResponse::ok(json!({ "value": names }))
        }
        "saved" if body.is_none() => match get_param(snap, "PresetHasChanged", 0) {
            Ok(v) => HttpResponse::ok(json!({ "value": v == 0.0 })),
            Err(r) => r,
        },
        "slot" => match body {
            None => match get_param(snap, "CurrentPreset", 0) {
                Ok(v) => HttpResponse::ok(json!({ "value": v.round() as u16 })),
                Err(r) => r,
            },
            Some(b) => match extract_f32(b, param) {
                Ok(v) => {
                    let slot = v.round() as u16;
                    match state.rig.load_preset(slot) {
                        Ok(()) => HttpResponse::ok(json!({ "value": slot })),
                        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                    }
                }
                Err(r) => r,
            },
        },
        "save_to" => match body {
            Some(b) => match extract_f32(b, param) {
                Ok(v) => {
                    let slot = v.round() as u16;
                    match state.rig.save_preset(slot) {
                        Ok(()) => HttpResponse::ok(json!({ "value": slot })),
                        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                    }
                }
                Err(r) => r,
            },
            None => HttpResponse::err(405, "Method Not Allowed", "Invalid Request"),
        },
        "name" => {
            let slot = match get_param(snap, "CurrentPreset", 0) {
                Ok(v) => v.round() as u16,
                Err(r) => return r,
            };
            match body {
                None => {
                    if (1..=8).contains(&slot) {
                        match get_string(snap, &format!("PresetName{slot}")) {
                            Ok(n) => HttpResponse::ok(json!({ "value": n })),
                            Err(r) => r,
                        }
                    } else {
                        HttpResponse::ok(json!({ "value": "Factory" }))
                    }
                }
                Some(b) => {
                    if !(1..=8).contains(&slot) {
                        return HttpResponse::err(
                            400,
                            "Bad Request",
                            "Cannot rename Factory preset",
                        );
                    }
                    let new_name = match extract_str(b, param) {
                        Ok(s) => s,
                        Err(r) => return r,
                    };
                    let pname = format!("PresetName{slot}");
                    let Some(spec) = param_by_name(&pname) else {
                        return HttpResponse::err(500, "Internal Server Error", "Unexpected Error");
                    };
                    match state.rig.write_string(spec.block, spec.param_id, &new_name) {
                        Ok(()) => HttpResponse::ok(json!({ "value": new_name })),
                        Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                    }
                }
            }
        }
        _ => HttpResponse::err(404, "Not Found", "Not Available"),
    }
}

fn handle_raw_param(
    state: &ServerState,
    snap: &DeviceSnapshot,
    name: &str,
    idx: u16,
    body: Option<&Value>,
) -> HttpResponse {
    let Some(spec) = param_by_name(name) else {
        return HttpResponse::err(404, "Not Found", "Not Available");
    };
    match body {
        None => {
            if spec.kind == ParamKind::String {
                match get_string(snap, name) {
                    Ok(s) => HttpResponse::ok(json!({ "value": s })),
                    Err(r) => r,
                }
            } else {
                match get_param(snap, name, idx) {
                    Ok(v) => HttpResponse::ok(json!({ "value": v })),
                    Err(r) => r,
                }
            }
        }
        Some(b) => {
            if spec.kind == ParamKind::String {
                let s = match extract_str(b, name) {
                    Ok(s) => s,
                    Err(r) => return r,
                };
                match state.rig.write_string(spec.block, spec.param_id, &s) {
                    Ok(()) => HttpResponse::ok(json!({ "value": s })),
                    Err(e) => HttpResponse::err(400, "Bad Request", e.to_string()),
                }
            } else {
                match extract_f32(b, name) {
                    Ok(v) => set_numeric(state, name, idx, v),
                    Err(r) => r,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use af16rig_proto::FakeTransport;
    use af16rig_sys::alsa::MockAlsaBackend;

    fn mock_state(allow_writes: bool) -> ServerState {
        let mut rig = Rig::new(AnyTransport::Mock(FakeTransport::default()));
        rig.set_allow_writes(allow_writes);
        ServerState {
            rig,
            alsa: Box::new(MockAlsaBackend::default()),
            card: None,
            mock: true,
            allow_writes,
            subscriptions: BTreeMap::new(),
        }
    }

    fn req(method: &str, path: &str, body: &str) -> HttpRequest {
        let mut headers = BTreeMap::new();
        headers.insert("host".into(), "127.0.0.1:8080".into());
        HttpRequest {
            method: method.into(),
            path: path.into(),
            headers,
            body: body.into(),
        }
    }

    #[test]
    fn all_api_param_names_exist_in_proto_table() {
        for &name in API_PARAM_NAMES {
            assert!(
                param_by_name(name).is_some(),
                "API references unknown firmware param {name}"
            );
        }
    }

    #[test]
    fn security_rejects_origin_bad_host_and_non_loopback_writes() {
        assert!(is_loopback_bind("127.0.0.1"));
        assert!(is_loopback_bind("localhost"));
        assert!(is_loopback_bind("::1"));
        assert!(!is_loopback_bind("0.0.0.0"));
        assert!(!is_loopback_bind("192.168.1.10"));

        let mut st = mock_state(true);

        // Cross-origin PUT must be 403
        let mut r_origin = req("PUT", "/api/v1/monitoring/mute", r#"{"mute": true}"#);
        r_origin
            .headers
            .insert("origin".into(), "https://evil.example".into());
        assert_eq!(dispatch(&mut st, &r_origin).status, 403);

        // DNS rebinding Host must be 403
        let mut r_host = req("GET", "/api/v1/devices", "");
        r_host.headers.insert("host".into(), "evil.example:8080".into());
        assert_eq!(dispatch(&mut st, &r_host).status, 403);
    }

    #[test]
    fn conformance_param_key_body_subscriptions_and_404_missing_params() {
        // Read-only mode: subscriptions work, hardware writes return 403
        let mut ro = mock_state(false);
        let sub = dispatch(
            &mut ro,
            &req(
                "POST",
                "/api/v1/update",
                r#"{"endpoints":["/monitoring/mute","/nonexistent/example"]}"#,
            ),
        );
        assert_eq!(sub.status, 200);
        assert_eq!(sub.body["endpoints"], json!(["/monitoring/mute"]));

        let list = dispatch(&mut ro, &req("GET", "/api/v1/update/endpoints", ""));
        assert_eq!(list.status, 200);
        assert_eq!(list.body["endpoints"], json!(["/monitoring/mute"]));

        let denied = dispatch(
            &mut ro,
            &req("PUT", "/api/v1/monitoring/mute", r#"{"mute": true}"#),
        );
        assert_eq!(denied.status, 403);

        // Writable mode: {"mute": true} works, missing phones/volume is 404, stereo source write is 400
        let mut rw = mock_state(true);
        let mute_put = dispatch(
            &mut rw,
            &req("PUT", "/api/v1/monitoring/mute", r#"{"mute": true}"#),
        );
        assert_eq!(mute_put.status, 200);
        assert_eq!(mute_put.body["value"], 1.0);
        assert_eq!(mute_put.body["matched"], true);

        let phones_vol = dispatch(&mut rw, &req("GET", "/api/v1/monitoring/phones/1/volume", ""));
        assert_eq!(phones_vol.status, 404);

        let stereo_src = dispatch(
            &mut rw,
            &req("PUT", "/api/v1/monitoring/source", r#"{"value":"MainMixL"}"#),
        );
        assert_eq!(stereo_src.status, 400);

        // Input 7 gain writes/reads InputGainBackLine[6]
        let g7_put = dispatch(
            &mut rw,
            &req("PUT", "/api/v1/input/analog/7/gain", r#"{"gain": 6.0}"#),
        );
        assert_eq!(g7_put.status, 200);
        assert_eq!(rw.rig.get("InputGainBackLine", 6).unwrap(), 6.0);
    }

    #[test]
    fn tcp_loopback_roundtrip_has_no_wildcard_cors() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(mock_state(false)));
        let st_bg = Arc::clone(&state);
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_connection(stream, st_bg).unwrap();
        });

        let mut c1 = TcpStream::connect(addr).unwrap();
        c1.write_all(b"GET /api/v1/version HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let mut resp1 = String::new();
        c1.read_to_string(&mut resp1).unwrap();
        assert!(resp1.starts_with("HTTP/1.1 200 OK"));
        assert!(resp1.contains("audiofusehttpapi_v1"));
        assert!(!resp1.contains("Access-Control-Allow-Origin"));

        handle.join().unwrap();
    }
}

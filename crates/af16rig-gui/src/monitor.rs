//! MIDI monitor. Listens to the 16Rig's ports through ALSA's sequencer, which other programs can
//! keep using. MIDI the rig routes only inside itself never reaches the computer.
// ponytail: reads `aseqdump` (alsa-utils) instead of speaking the sequencer protocol; link alsa-lib if that goes away

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::applog;
use crate::backend::SharedState;

const KEEP: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub time: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub channel: Option<u8>,
    pub data: String,
}

/// Sequencer address, such as "32:0", to where its messages come from and go to.
type Ports = BTreeMap<String, (String, String)>;

#[derive(Clone, Default)]
pub struct Monitor {
    pub events: Arc<Mutex<VecDeque<Event>>>,
    pub status: Arc<Mutex<String>>,
    pub show_clock: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
}

impl Monitor {
    pub fn spawn(state: Arc<Mutex<SharedState>>) -> Self {
        let monitor = Self::default();
        let bg = monitor.clone();
        thread::spawn(move || bg.run(&state));
        monitor
    }

    fn run(&self, state: &Mutex<SharedState>) {
        let mut child: Option<Child> = None;
        let mut current = Ports::new();
        let mut step = 0u8;
        loop {
            let demo = state.lock().unwrap_or_else(|e| e.into_inner()).mock;
            let ports = if demo { Ports::new() } else { rig_ports(&fs::read_to_string("/proc/asound/seq/clients").unwrap_or_default()) };
            let died = child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
            if died {
                applog::error("MIDI monitor: aseqdump stopped, starting it again");
            }
            if ports != current || died {
                if let Some(mut c) = child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                current = Ports::new();
                if !ports.is_empty() {
                    match self.listen(&ports) {
                        Ok(c) => {
                            child = Some(c);
                            current = ports.clone();
                        }
                        Err(e) => applog::error(format!("MIDI monitor: cannot run aseqdump (package alsa-utils): {e}")),
                    }
                }
            }
            *self.status.lock().unwrap() = if demo {
                "Demo messages".into()
            } else if ports.is_empty() {
                "No 16Rig MIDI ports found".into()
            } else if child.is_none() {
                "Not running, see the log".into()
            } else {
                let mut from: Vec<&str> = ports.values().map(|(from, _)| from.as_str()).collect();
                from.dedup();
                format!("Listening to {}", from.join(", "))
            };
            if demo {
                step = step.wrapping_add(1);
                let on = step % 2 == 1;
                let line = match step % 5 {
                    0 => " 32:1   Control change          0, controller 74, value 64".to_string(),
                    _ => format!(" 32:0   Note {}                 2, note {}, velocity 96", if on { "on " } else { "off" }, 60 + step / 2 % 12),
                };
                let ports = Ports::from([
                    ("32:0".into(), ("DIN 1 in".into(), "Computer".into())),
                    ("32:1".into(), ("USB host in".into(), "Computer".into())),
                ]);
                self.push(parse(&line, &ports));
            }
            thread::sleep(Duration::from_millis(if demo { 400 } else { 2000 }));
        }
    }

    fn listen(&self, ports: &Ports) -> std::io::Result<Child> {
        let list = ports.keys().cloned().collect::<Vec<_>>().join(",");
        let mut cmd = Command::new("aseqdump");
        cmd.args(["-p", &list]).env("LC_ALL", "C").stdout(Stdio::piped()).stderr(Stdio::null());
        // SAFETY: prctl is async-signal-safe. It ends aseqdump when the app goes away, even in a crash.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        let out = child.stdout.take().expect("stdout is piped");
        let (monitor, ports) = (self.clone(), ports.clone());
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                monitor.push(parse(&line, &ports));
            }
        });
        Ok(child)
    }

    fn push(&self, event: Option<Event>) {
        let Some(event) = event else { return };
        let timing = matches!(event.kind.as_str(), "Clock" | "Active Sensing" | "Tick");
        if self.paused.load(Ordering::Relaxed) || timing && !self.show_clock.load(Ordering::Relaxed) {
            return;
        }
        let mut events = self.events.lock().unwrap();
        events.push_back(event);
        if events.len() > KEEP {
            events.pop_front();
        }
    }
}

/// Finds what to listen to: the rig's own inputs, and anything on the computer connected to its outputs.
fn rig_ports(clients: &str) -> Ports {
    let quoted = |l: &str| l.split('"').nth(1).unwrap_or_default().trim().to_string();
    // address -> (client name, port name, can be listened to, connected senders)
    let mut all: BTreeMap<String, (String, String, bool, Vec<String>)> = BTreeMap::new();
    let (mut client, mut name, mut address) = (String::new(), String::new(), String::new());
    for line in clients.lines() {
        let t = line.trim();
        if let Some(rest) = line.strip_prefix("Client ").filter(|_| line.contains('"')) {
            client = rest.split(':').next().unwrap_or_default().trim().into();
            name = quoted(line);
        } else if let Some(rest) = t.strip_prefix("Port ").filter(|_| t.contains('"')) {
            address = format!("{client}:{}", rest.split(':').next().unwrap_or_default().trim());
            let readable = t.rsplit('(').next().is_some_and(|flags| flags.starts_with('R'));
            all.insert(address.clone(), (name.clone(), quoted(line), readable, Vec::new()));
        } else if let Some(rest) = t.strip_prefix("Connected From: ") {
            if let Some(p) = all.get_mut(&address) {
                p.3 = rest.split(',').map(|s| s.split('[').next().unwrap_or_default().trim().to_string()).collect();
            }
        }
    }
    let mut ports = Ports::new();
    for (address, (client, port, readable, senders)) in &all {
        if !client.starts_with("AF16Rig") {
            continue;
        }
        let out = port.rsplit("AF16Rig ").next().unwrap_or(port);
        // ALSA names a two-way port after its output; inputs are DIN 1, then the USB host.
        let (input, output) = match out {
            "DIN 1 Out" => ("DIN 1 in", "DIN 1 out"),
            "DIN 2 Out" => ("USB host in", "DIN 2 out"),
            "Usb Host O" => ("USB host in", "USB host out"),
            "Clock Out" => ("Clock", "Clock out"),
            "Mixer Cont" => ("Mixer control", "Mixer control"),
            other => (other, other),
        };
        if *readable {
            ports.insert(address.clone(), (input.into(), "Computer".into()));
        }
        for sender in senders {
            if let Some((name, _, true, _)) = all.get(sender) {
                let entry = ports.entry(sender.clone()).or_insert_with(|| (name.clone(), String::new()));
                entry.1 = if entry.1.is_empty() { output.into() } else { format!("{}, {output}", entry.1) };
            }
        }
    }
    ports
}

fn parse(line: &str, ports: &Ports) -> Option<Event> {
    let (source, rest) = line.trim_start().split_once(' ')?;
    let (from, to) = ports.get(source)?.clone();
    let (kind, data) = rest.trim().split_once("  ").unwrap_or((rest.trim(), ""));
    let mut data = data.trim().to_string();
    let mut channel = None;
    let has_channel = ["Note", "Poly", "Control", "Program", "Channel", "Pitch", "Non", "RPN", "NRPN"].iter().any(|k| kind.starts_with(k));
    if has_channel {
        let (first, after) = data.split_once(',').unwrap_or((&data, ""));
        channel = first.trim().parse::<u8>().ok().map(|c| c + 1);
        data = after.trim().to_string();
    }
    if let Some(n) = data.strip_prefix("note ").and_then(|d| d.split(',').next()?.parse::<usize>().ok()) {
        let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        data = data.replacen(&format!("note {n}"), &format!("note {n} ({}{})", names[n % 12], n as i32 / 12 - 1), 1);
    }
    let time = applog::timestamp()[11..].to_string();
    Some(Event { time, from, to, kind: kind.into(), channel, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r#"Client info
  cur  clients : 10
Client  32 : "AF16Rig MIDI" [Kernel Legacy]
  Port   0 : "AF16Rig MIDI AF16Rig DIN 1 Out" (RWeX) [In/Out]
    Connected From: 48:0[real:0], 99:0
  Port   1 : "AF16Rig MIDI AF16Rig DIN 2 Out" (RWeX) [In/Out]
  Port   3 : "AF16Rig MIDI AF16Rig Clock Out" (-We-) [Out]
    Connected From: 48:0
Client  48 : "KeyStep Pro" [Kernel Legacy]
  Port   0 : "KeyStep Pro MIDI 1" (RWeX) [In/Out]
Client  99 : "Private" [User Legacy]
  Port   0 : "out" (rwe-) [In/Out]
"#;

    #[test]
    fn finds_ports_and_reads_messages() {
        let ports = rig_ports(CLIENTS);
        assert_eq!(ports.keys().collect::<Vec<_>>(), ["32:0", "32:1", "48:0"]);
        assert_eq!(ports["48:0"], ("KeyStep Pro".into(), "DIN 1 out, Clock out".into()));
        // Lines as aseqdump 1.2.16 prints them; its channels start at 0.
        let e = parse(" 32:0   Note on                 0, note 60, velocity 100", &ports).unwrap();
        assert_eq!((e.from.as_str(), e.to.as_str()), ("DIN 1 in", "Computer"));
        assert_eq!((e.kind.as_str(), e.channel, e.data.as_str()), ("Note on", Some(1), "note 60 (C4), velocity 100"));
        let e = parse(" 32:1   System exclusive           F0 7E 7F 06 01 F7", &ports).unwrap();
        assert_eq!((e.channel, e.data.as_str()), (None, "F0 7E 7F 06 01 F7"));
        assert_eq!(parse(" 32:0   Clock", &ports).unwrap().kind, "Clock");
        assert_eq!(parse("  0:1   Port subscribed            32:0 -> 128:1", &ports), None);
        assert_eq!(parse("Waiting for data. Press Ctrl+C to end.", &ports), None);
    }
}

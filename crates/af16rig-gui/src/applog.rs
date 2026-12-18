//! Error log: ~/.local/state/af16rig/af16rig.log, plus the latest lines in memory for the app's window.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 1_000_000;

#[derive(Default)]
struct Log {
    lines: VecDeque<(bool, String)>,
    last: String,
    errors: usize,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

pub fn path() -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".local/state");
    std::env::var_os("XDG_STATE_HOME").map_or_else(home, PathBuf::from).join("af16rig/af16rig.log")
}

/// Local date and time, with milliseconds.
pub fn timestamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    // SAFETY: `tm` is plain data and both pointers are valid for the call.
    let t = unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&secs, &mut tm);
        tm
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec, now.subsec_millis()
    )
}

pub fn info(msg: impl AsRef<str>) {
    write(false, msg.as_ref());
}

pub fn error(msg: impl AsRef<str>) {
    write(true, msg.as_ref());
}

/// A message repeated back to back is kept once, so a retry loop cannot fill the disk.
fn write(is_error: bool, msg: &str) {
    let mut guard = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let log = guard.get_or_insert_with(Log::default);
    if log.last == msg {
        return;
    }
    log.last = msg.to_string();
    log.errors += usize::from(is_error);
    let line = format!("{} {} {msg}", timestamp(), if is_error { "ERROR" } else { "info " });
    let path = path();
    let saved = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| {
        if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
            fs::rename(&path, path.with_extension("log.old"))?;
        }
        writeln!(OpenOptions::new().create(true).append(true).open(&path)?, "{line}")
    });
    if let Err(e) = saved {
        eprintln!("{line}\n(could not write {}: {e})", path.display());
    }
    log.lines.push_back((is_error, line));
    if log.lines.len() > 500 {
        log.lines.pop_front();
    }
}

pub fn lines() -> Vec<(bool, String)> {
    LOG.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or_else(Vec::new, |l| l.lines.iter().cloned().collect())
}

pub fn error_count() -> usize {
    LOG.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |l| l.errors)
}

/// Crashes go to the log as well as the terminal.
pub fn catch_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        error(format!("Crash: {p}"));
        default(p);
    }));
}

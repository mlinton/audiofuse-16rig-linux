//! Pink noise at a known level, for matching speakers with a sound level meter.
// ponytail: plays through `pw-cat` (pipewire-bin), so PipeWire only; use cpal if JACK or plain ALSA is wanted

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::Arc;
use std::thread;

use crate::applog;

pub const LEVEL_DB: f32 = -20.0;
pub const SIDES: [&str; 4] = ["Off", "Left", "Both", "Right"];
const RATE: usize = 48_000;

#[derive(Clone, Default)]
pub struct Noise {
    /// Position in `SIDES`.
    side: Arc<AtomicU8>,
    running: Arc<AtomicBool>,
}

impl Noise {
    pub fn side(&self) -> usize {
        self.side.load(SeqCst).into()
    }

    pub fn set(&self, side: usize) {
        self.side.store(side as u8, SeqCst);
        if side == 0 || self.running.swap(true, SeqCst) {
            return;
        }
        let noise = self.clone();
        thread::spawn(move || {
            while noise.side() != 0 {
                if let Err(e) = noise.play() {
                    applog::error(format!("Pink noise: {e}"));
                    noise.side.store(0, SeqCst);
                }
            }
            noise.running.store(false, SeqCst);
        });
    }

    /// Plays until switched off, fading in and out.
    fn play(&self) -> Result<(), String> {
        let dump = Command::new("pw-dump").output().map_err(|e| format!("cannot run pw-dump (package pipewire-bin): {e}"))?;
        let sink = rig_sink(&dump.stdout).ok_or("the 16Rig is not among PipeWire's outputs")?;
        let mut cmd = Command::new("pw-cat");
        cmd.args(["--playback", "--raw", "--format", "f32", "--rate", "48000", "--channels", "2"])
            .args(["--channel-map", "AUX0,AUX1", "--target", &sink])
            // Never on other speakers, and never at a volume remembered from another time
            .args(["--properties", "{ node.name = af16rig-noise, node.dont-fallback = true, node.dont-reconnect = true, stream.dont-remix = true, state.restore-props = false, state.restore-target = false }"])
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // SAFETY: prctl is async-signal-safe. It ends the sound when the app goes away, even in a crash.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = cmd.spawn().map_err(|e| format!("cannot run pw-cat (package pipewire-bin): {e}"))?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let mut pink = Pink::default();
        let mut gain = [0.0f32; 2];
        let mut written = Ok(());
        while written.is_ok() {
            let side = self.side();
            if side == 0 && gain == [0.0; 2] {
                break;
            }
            let target = [f32::from(side == 1 || side == 2), f32::from(side == 2 || side == 3)];
            let mut block = Vec::with_capacity(1024 * 8);
            for _ in 0..1024 {
                let sample = pink.next();
                for (g, t) in gain.iter_mut().zip(target) {
                    let step = 2.0 / RATE as f32; // half a second
                    *g += (t - *g).clamp(-step, step);
                    block.extend((sample * *g).to_le_bytes());
                }
            }
            written = stdin.write_all(&block);
        }
        drop(stdin);
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        written.map_err(|e| format!("playback stopped ({e}) {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn rig_sink(dump: &[u8]) -> Option<String> {
    let objects: serde_json::Value = serde_json::from_slice(dump).ok()?;
    objects.as_array()?.iter().find_map(|o| {
        let props = &o["info"]["props"];
        let name = props["node.name"].as_str()?;
        (props["media.class"] == "Audio/Sink" && name.contains("AF16Rig")).then(|| name.to_string())
    })
}

/// White noise through Paul Kellet's filter: 3 dB less per octave, within 0.05 dB above 9 Hz at 44.1 kHz.
struct Pink {
    seed: u32,
    b: [f32; 7],
}

impl Default for Pink {
    fn default() -> Self {
        Self { seed: 0x1234_5678, b: [0.0; 7] }
    }
}

impl Pink {
    /// The next sample, at `LEVEL_DB` RMS.
    fn next(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        let white = self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + white * 0.0555179;
        b[1] = 0.99332 * b[1] + white * 0.0750759;
        b[2] = 0.96900 * b[2] + white * 0.1538520;
        b[3] = 0.86650 * b[3] + white * 0.3104856;
        b[4] = 0.55000 * b[4] + white * 0.5329522;
        b[5] = -0.7616 * b[5] - white * 0.0168980;
        let sum = b.iter().sum::<f32>() + white * 0.5362;
        b[6] = white * 0.115926;
        const UNSCALED_RMS: f32 = 1.764; // measured
        sum / UNSCALED_RMS * 10f32.powf(LEVEL_DB / 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_has_the_stated_level() {
        let mut pink = Pink::default();
        let samples: Vec<f32> = (0..RATE * 60).map(|_| pink.next()).collect();
        let rms = (samples.iter().map(|s| f64::from(s * s)).sum::<f64>() / samples.len() as f64).sqrt();
        let db = 20.0 * rms.log10() as f32;
        assert!((db - LEVEL_DB).abs() < 0.2, "{db} dB, unscaled RMS is {}", rms * 10.0);
        assert!(samples.iter().all(|s| s.abs() < 0.9));
    }

    #[test]
    fn only_the_16rig_is_used() {
        let sink = |name: &str, class: &str| format!(r#"{{"info":{{"props":{{"node.name":"{name}","media.class":"{class}"}}}}}}"#);
        let dump = format!(r#"[{{"id":1}},{},{},{}]"#, sink("alsa_output.pci", "Audio/Sink"), sink("alsa_input.AF16Rig", "Audio/Source"), sink("alsa_output.AF16Rig", "Audio/Sink"));
        assert_eq!(rig_sink(dump.as_bytes()).as_deref(), Some("alsa_output.AF16Rig"));
        assert_eq!(rig_sink(format!("[{}]", sink("alsa_output.pci", "Audio/Sink")).as_bytes()), None);
    }
}

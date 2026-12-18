//! Changes one unrouted output level and one unrouted aux mute, then restores both.
//! Stops without further writes if any other setting moves.
use af16rig_proto::{Block, DeviceSnapshot, NusbTransport, ProtoError, Rig, SOURCE_OFF};
use std::{process::exit, thread::sleep, time::Duration};

const GAIN: (&str, u16) = ("OutputGain", 6); // Line 9, routing destination 8
const MUTE: (&str, u16) = ("MuteChannelAux4", 63);

/// Returns the settings that changed; status values are only printed.
fn changes(before: &DeviceSnapshot, after: &DeviceSnapshot) -> Vec<(&'static str, u16)> {
    let mut changed = Vec::new();
    for ((p, i, old), (_, _, new)) in before.values().zip(after.values()) {
        if old != new {
            let status = p.name == "PresetHasChanged" || (p.block == Block::Volatiles && !p.writable);
            println!("  {}[{i}] {old} -> {new}{}", p.name, if status { " (status)" } else { "" });
            if !status {
                changed.push((p.name, i));
            }
        }
    }
    if before.bank(Block::Names) != after.bank(Block::Names) {
        println!("  a channel name changed");
        changed.push(("Names", 0));
    }
    changed
}

fn main() -> Result<(), ProtoError> {
    let mut rig = Rig::new(NusbTransport::open()?);
    let start = rig.snapshot()?;
    let (gain, mute) = (start.get(GAIN.0, GAIN.1)?, start.get(MUTE.0, MUTE.1)?);
    let aux4_routed = start.values().any(|(p, _, v)| p.name == "OutputSourceSelection" && v == 197.0);
    let immersive = start.values().any(|(p, _, v)| p.name == "ImmersiveChannelDestination" && v == 8.0);
    let checks = [
        ("line 9 has no source", start.get("OutputSourceSelection", 8)? == f32::from(SOURCE_OFF)),
        ("line 9 is at -30 dB", gain == -30.0),
        ("line 9 is not linked", !rig.link("OutputLink", 3)?),
        ("no immersive channel uses line 9", !immersive),
        ("alt speakers are off", start.get("AltSpkFeatureEnable", 0)? == 0.0 && start.get("AltSpkEnable", 0)? == 0.0),
        ("aux 4 feeds no output", !aux4_routed),
    ];
    for (what, ok) in checks {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
    }
    if checks.iter().any(|c| !c.1) {
        println!("nothing written");
        exit(2);
    }

    rig.set_allow_writes(true);
    let steps = [(GAIN, -31.0, gain), (MUTE, 1.0 - mute, mute)];
    for ((name, index), test, original) in steps {
        for value in [test, original] {
            let before = rig.snapshot()?;
            println!("set {name}[{index}] = {value}: read back {}", rig.set(name, index, value)?);
            sleep(Duration::from_millis(300));
            if changes(&before, &rig.snapshot()?) != [(name, index)] {
                println!("STOP: expected exactly {name}[{index}] to change; nothing more written");
                exit(3);
            }
        }
    }
    println!("compared with the start:");
    println!("{} settings differ", changes(&start, &rig.snapshot()?).len());
    Ok(())
}

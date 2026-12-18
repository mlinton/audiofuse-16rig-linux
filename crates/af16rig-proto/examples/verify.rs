//! Read-only check of the live rig: single reads first, then the same values from whole-bank reads.
use af16rig_proto::{Block, NusbTransport, ProtoError, Rig};

fn main() -> Result<(), ProtoError> {
    let rig = Rig::new(NusbTransport::open()?);
    println!("AudioFwVersion {:#06x}", rig.read_raw(Block::Globals, 4, 0)?);
    println!("ClockFreqInternal {} (2 = 48000)", rig.get("ClockFreqInternal", 0)?);
    println!("ClockSrcSelected {} (0 = internal)", rig.get("ClockSrcSelected", 0)?);
    println!("SerialNumber {}", rig.read_string(Block::Globals, 5, 16)?);
    println!("DeviceName {}", rig.read_string(Block::Globals, 7, 12)?);

    let snap = rig.snapshot()?;
    println!("bank SerialNumber {}", snap.string("SerialNumber")?);
    for p in snap.presets()? {
        println!("preset {} {:?}{}", p.slot, p.name, if p.current { " (current)" } else { "" });
    }
    let (mut same, mut differ) = (0, 0);
    for (p, i, v) in snap.values().filter(|(p, ..)| p.block != Block::Volatiles) {
        let single = rig.get(p.name, i)?;
        if single == v {
            same += 1;
        } else {
            differ += 1;
            println!("{}[{i}] bank {v} single {single}", p.name);
        }
    }
    println!("bank and single reads: {same} agree, {differ} differ");
    for name in ["LevelSpeakers", "OutputGain", "Act48VFrontMic", "InputGainFrontMic", "ClockSrcValidity", "OutputSourceSelection"] {
        let values: Vec<f32> = snap.values().filter(|(p, ..)| p.name == name).map(|(.., v)| v).collect();
        println!("{name} {values:?}");
    }
    println!("peak of USB playback 1-2: {:?}", &rig.read_meters()?.usb_playback()[..2]);
    Ok(())
}

//! Read-only: how often the rig updates its meters, and how long each block takes to read.
use af16rig_proto::{Block, NusbTransport, Rig};
use std::time::Instant;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rig = Rig::new(NusbTransport::open()?);
    let (start, mut last, mut changes, mut reads) = (Instant::now(), Vec::new(), 0, 0);
    while start.elapsed().as_secs() < 2 {
        let m = rig.read_meters()?.raw().to_vec();
        reads += 1;
        changes += usize::from(m != last);
        last = m;
    }
    println!("{} meter reads/s, {} different", reads / 2, changes / 2);
    for b in Block::ALL {
        let t = Instant::now();
        for _ in 0..20 {
            rig.read_bank(b)?;
        }
        println!("{b:?}: {} bytes, {:?}", b.size(), t.elapsed() / 20);
    }
    Ok(())
}

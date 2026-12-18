# AudioFuse 16Rig Control Center for Linux

Native Linux **GUI**, **CLI**, and **AFCC-compatible local HTTP/SSE API** for the **Arturia AudioFuse 16Rig**, written in Rust.

> Unofficial community project — not affiliated with or endorsed by Arturia. Starts **read-only by default**; use write mode at your own risk.
>
> 📖 **Full feature guide & API reference**: see [MANUAL.md](MANUAL.md).

---

## TL;DR

```bash
# 1. Clone and build
git clone https://github.com/mlinton/audiofuse-16rig-linux.git
cd audiofuse-16rig-linux
cargo build --release --workspace

# 2. Grant non-root USB access to the 16Rig controller (1c75:af21) — does not interrupt ALSA audio
sudo install -m 644 70-af16rig-control.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=usb --attr-match=idVendor=1c75 --attr-match=idProduct=af21

# 3. Launch (starts READ-ONLY by default; add --mock to try without hardware)
./target/release/af16rig-gui
```

---

## What's Included

- **`af16rig-gui`** — Native desktop app (`egui`/`eframe`) with 6 tabs:
  - **Mixer**: 64-ch Main & Cue mixers, Aux 1–4, Master/Monitor controls, live 118-ch VU meters
  - **Inputs & Outputs**: Front Mic/Combo/Mini (`+48V`, Pad, Phase, Inst/Line, HPF), Rear Line 1–16 gains/links, Analog & ADAT outputs
  - **Audio Matrix**: 60 destinations × 72 sources + `Off`, sequential fill, JSON route-plan import/export
  - **MIDI Routing**: 8×11 MIDI matrix, DIN clock mode, Standalone Sync guard
  - **Immersive**: 16-ch speaker layout, trim, A/V sync delay (ms), bass management crossover (Hz)
  - **Clock & Presets**: ALSA UAC2 clock switching (verified against hardware `ClockSrcValidity`) and Presets 1–8
- **`af16rig-cli`** — Scriptable CLI (`status`, `get`, `set`, `route`, `routes`, `clock`, `meters`, `presets`, `midi`) with `--json` and `--mock`.
- **`af16rig-cli serve`** — Localhost-only `/api/v1` HTTP + SSE server (`audiofusehttpapi_v1`) compatible with AFCC HTTP clients (e.g. Stream Deck / Companion).

---

## Safety Defaults

- **Read-only by default** across GUI, CLI, and HTTP API. Pass `--allow-writes` (or unlock `READ-ONLY` in the GUI top bar) to send changes to the device.
- **Confirmation prompts** in the GUI before `+48V`, Preset Load/Save, bulk routing changes, and ALSA clock switches.
- **Localhost-only HTTP API**: rejects non-loopback `Host` headers, blocks cross-origin `PUT`/`POST`, and refuses `--allow-writes` on non-loopback bind addresses.
- **Never touches DFU or Production memory** (Block 4).

## Firmware Updates

**Firmware flashing is intentionally not implemented.** The AudioFuse 16Rig uses a two-MCU USB DFU update flow (XMOS DSP + STM32 UI on `1c75:af20` interface 3), where timing or handoff bugs carry a risk of bricking hardware. Please use Arturia's official AudioFuse Control Center on Windows or macOS for firmware updates.

---

## Prerequisites

- **Linux** with ALSA (`amixer` from `alsa-utils`)
- **Rust toolchain** (install via [rustup.rs](https://rustup.rs))
- Standard desktop graphics libraries for `eframe` (OpenGL / X11 or Wayland)

---

## Quick Usage

### GUI
```bash
./target/release/af16rig-gui          # Live hardware (read-only by default)
./target/release/af16rig-gui --mock   # Offline demo mode (no hardware required)
```

### CLI
```bash
./target/release/af16rig-cli status
./target/release/af16rig-cli presets
./target/release/af16rig-cli routes
./target/release/af16rig-cli meters --watch
./target/release/af16rig-cli --allow-writes set DimSpeakers 0 1
```

### Local HTTP + SSE API
```bash
# Start read-only on http://127.0.0.1:8080/api/v1 (add --allow-writes to enable PUT/POST)
./target/release/af16rig-cli serve --port 8080

curl http://127.0.0.1:8080/api/v1/devices
curl http://127.0.0.1:8080/api/v1/monitoring
curl -X POST http://127.0.0.1:8080/api/v1/update -d '{"endpoints":["/monitoring/mute"]}'
curl -N http://127.0.0.1:8080/api/v1/events
```

---

## Contributing

Contributions are very welcome — you don't even need a physical 16Rig to work on the UI, CLI, or HTTP API!

### 1. Set Up & Test Offline
```bash
git clone https://github.com/mlinton/audiofuse-16rig-linux.git
cd audiofuse-16rig-linux
cargo test --workspace
cargo run -p af16rig-gui -- --mock
```

### 2. Project Layout
| Path | Responsibility |
|---|---|
| `crates/af16rig-proto/` | USB EP0 protocol (`1c75:af21` via `nusb`), 255-param table, bank snapshots, write-readback wait, VU meters |
| `crates/af16rig-sys/` | ALSA discovery/clock (`amixer` + `/proc/asound`), 60×72 audio routing model, 8×11 MIDI routing model |
| `crates/af16rig-cli/` | CLI subcommands (`main.rs`) and `/api/v1` HTTP + SSE server (`http_api.rs`) |
| `crates/af16rig-gui/` | Native `egui`/`eframe` desktop UI (`views/`, `widgets.rs`, `backend.rs`, `theme.rs`) |
| `ARCHITECTURE.md` | Wire protocol reference and crate design |
| `crates/af16rig-sys/FIRMWARE.md` | Notes on firmware-verified routing and MIDI activity bits |

### 3. Areas Where Help Is Welcome
- **Hardware testing**: Verifying untested write paths (routing changes, preset load/save/rename, `+48V`, MIDI matrix) on firmware `2.0.1+` and reporting results in Issues.
- **Remaining read-only parameters**: Confirming `CueSelectionL`/`R` writes, `TrimPhones` scale, `ImmersiveChannelDestination` numbering, and `MidiActivity` bit labels.
- **Linux packaging**: AUR (`PKGBUILD`), Debian/Ubuntu `.deb`, Nix flake, Flatpak, and `.desktop` entry / icon.
- **UI & HTTP API polish**: Additional `/api/v1` endpoints, keyboard shortcuts, metering calibration, and HiDPI/Wayland testing.

### 4. Submitting a PR
1. Fork the repo and create a feature branch (`git checkout -b fix/my-change`).
2. Keep hardware safety rails intact: **read-only by default**, never touch Block 4 or DFU, and add unit tests (`cargo test --workspace` should pass with 0 warnings).
3. Never commit proprietary Arturia installers, firmware binaries, or extracted vendor assets.
4. Open a Pull Request describing what you changed and whether it was tested with `--mock`, read-only on hardware, or with live writes.

---

## License

MIT — see [LICENSE](LICENSE).

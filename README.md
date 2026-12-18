# AudioFuse 16Rig Control Center for Linux

Native Linux desktop GUI (`af16rig-gui`), CLI (`af16rig-cli`), and AFCC-compatible local HTTP/SSE API (`af16rig-cli serve`) for the **Arturia AudioFuse 16Rig**, written in Rust.

> **Disclaimer**: Unofficial, independent open-source project. Not affiliated with or endorsed by Arturia. Hardware control is **read-only by default**; use write mode at your own risk.

## Features

- **Native Rust GUI (`af16rig-gui`)** built with `egui`/`eframe`:
  - **Mixer**: 64-channel Main & Cue mixers, 4 Aux buses, Master/Monitor controls (Level, Mute, Dim, Mono, Alt Speakers), and live 118-channel VU meters.
  - **Inputs & Outputs**: Front Mic/Combo/Mini controls (`+48V`, Pad, Phase, Inst/Line, HPF), Rear Line 1–16 gains/links, and Analog/ADAT output controls.
  - **Audio Routing Matrix**: 60 output destinations × 72 sources + `Off` (`0xF0`), sequential fill, and JSON route-plan import/export.
  - **MIDI Routing**: 8×11 MIDI routing matrix, DIN clock mode, and Standalone Sync validation (forbids DIN + USB Host clock merge per 16Rig manual §8.7.2).
  - **Immersive Monitoring**: 16-channel immersive layout, trim, A/V sync delay (ms), and bass management crossover (Hz).
  - **Clock & Presets**: ALSA UAC2 clock selection validated against device `ClockSrcValidity`, plus Presets 1–8 management (and Factory slot 0 load).
  - **Offline Mock Demo mode (`--mock`)** to explore the full UI without hardware attached.
- **CLI (`af16rig-cli`)**:
  - `status`, `params`, `dump`, `get`, `set`, `route`, `routes` (`show`/`export`/`diff`/`apply`), `clock`, `meters` (`--watch`), `presets`, `midi`, all with `--json` and `--mock`.
- **AFCC-compatible HTTP + SSE API (`af16rig-cli serve`)**:
  - Localhost-only `/api/v1` REST + `GET /api/v1/events` SSE server (`audiofusehttpapi_v1`), with read-only default, DNS-rebinding (`Host`) protection, and cross-origin write rejection.

## Safety Defaults

- **Read-only by default** in GUI, CLI, and HTTP API (`--allow-writes` or the GUI `READ-ONLY` toggle is required before any hardware write).
- **Confirmation dialogs** in the GUI before `+48V`, Preset Load/Save, bulk routing changes, and ALSA clock switching.
- **No DFU / Production block writes**: Production/factory memory (Block 4) and DFU interfaces are never touched.
- **Unproven controls remain read-only**: `CueSelectionL`/`R` live writes, `TrimPhones`, `ImmersiveChannelDestination`, and routing destinations `60`/`61` are excluded on live hardware.

## Linux Setup (udev rule)

The AudioFuse 16Rig exposes two USB devices:
- `1c75:af20` — XMOS UAC2 34×34 Audio (handled by Linux `snd-usb-audio` / ALSA)
- `1c75:af21` — STM32 Control/MIDI interface (vendor EP0 control transfers)

Grant non-root access to `1c75:af21` without interrupting ALSA audio:

```bash
sudo install -m 644 70-af16rig-control.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=usb --attr-match=idVendor=1c75 --attr-match=idProduct=af21
```

## Build from Source

Requires Rust (2021 edition) and standard Linux desktop libraries (ALSA `amixer`, X11/Wayland OpenGL for `eframe`):

```bash
cargo test --workspace
cargo build --release --workspace
```

Binaries are built at `target/release/af16rig-gui` and `target/release/af16rig-cli`.

## Quick Start

```bash
# Launch the GUI (starts read-only by default on live hardware)
./target/release/af16rig-gui

# Launch the GUI in offline Mock Demo mode
./target/release/af16rig-gui --mock

# Inspect live hardware status, presets, routes, and meters (read-only)
./target/release/af16rig-cli status
./target/release/af16rig-cli presets
./target/release/af16rig-cli routes
./target/release/af16rig-cli meters --watch

# Start the local read-only HTTP + SSE API on 127.0.0.1:8080
./target/release/af16rig-cli serve --port 8080
curl http://127.0.0.1:8080/api/v1/devices
curl http://127.0.0.1:8080/api/v1/monitoring
```

## Workspace Layout

- `crates/af16rig-proto/` — `1c75:af21` USB EP0 protocol (`nusb`), 255-parameter table, bank snapshots, write-readback wait, and 118-channel VU meters
- `crates/af16rig-sys/` — ALSA UAC2 discovery/clock backend, 60×72 audio routing model, and 8×11 MIDI routing model
- `crates/af16rig-cli/` — CLI tool and `/api/v1` HTTP + SSE server
- `crates/af16rig-gui/` — Native `egui`/`eframe` desktop GUI
- `ARCHITECTURE.md` — Protocol specification and crate architecture
- `70-af16rig-control.rules` — udev rule for non-root USB control access

## License

MIT — see [LICENSE](LICENSE).

# AudioFuse 16Rig Control Center for Linux — User Manual

Complete reference for **`af16rig-gui`** (desktop GUI), **`af16rig-cli`** (command-line tool), and **`af16rig-cli serve`** (local AFCC-compatible HTTP + SSE API).

---

## 1. How It Works on Linux

The Arturia AudioFuse 16Rig presents two separate USB devices to Linux:

| USB ID | Interface | Handled By |
|---|---|---|
| `1c75:af20` | XMOS UAC2 Audio (34×34 at 44.1/48 kHz) | Linux kernel `snd-usb-audio` (ALSA / PipeWire / JACK) |
| `1c75:af21` | STM32 Controller & MIDI | `af16rig-gui` / `af16rig-cli` via USB EP0 control transfers (`nusb`) |

Because audio runs through standard Linux UAC2 and control transfers go to `1c75:af21` without claiming the audio interface, you can open, close, and use this app while PipeWire, JACK, or your DAW is actively streaming audio without dropouts.

---

## 2. Setup & Installation

### 2.1 Grant Non-Root USB Control Access
Install the included udev rule so your user can talk to `1c75:af21`:

```bash
sudo install -m 644 70-af16rig-control.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=usb --attr-match=idVendor=1c75 --attr-match=idProduct=af21
```

If `af16rig-gui` opens without permission, it shows an inline setup banner with a one-click **Launch Offline Mock Demo** button.

### 2.2 Build from Source
```bash
cargo test --workspace
cargo build --release --workspace
```
Release binaries are placed at `target/release/af16rig-gui` and `target/release/af16rig-cli`.

---

## 3. Safety Model

1. **Read-Only by Default**:
   - `af16rig-gui` starts in `READ-ONLY` mode on live hardware. Click the **`READ-ONLY`** pill in the top-right corner to unlock writes (`WRITES: ON`).
   - `af16rig-cli` and `af16rig-cli serve` refuse all hardware writes unless you explicitly pass `--allow-writes`.
2. **Confirmation Dialogs**:
   - The GUI always prompts before enabling **`+48V` phantom power**, **Loading** or **Saving a Preset**, applying **bulk audio routes** (`Import & Apply` / `Fill ↓`), or **switching the ALSA clock source**.
   - Switching between Live and Mock mode or re-locking to `READ-ONLY` automatically cancels any open confirmation dialog.
3. **Write Latency & Readback Verification**:
   - The 16Rig applies USB parameter changes asynchronously (typically within ~50–300 ms; `+48V` can take longer).
   - Every write waits up to 300 ms for the device to confirm the new value. If the readback still differs, the GUI status bar and CLI/HTTP responses warn you (`pending or refused`).
   - Rapid fader/knob drags are coalesced in the background worker thread and held smoothly on screen for 1 second while hardware catches up.
4. **Intentionally Locked / Excluded Controls**:
   - **Never touched**: Production/factory memory (Block 4) and DFU firmware update interfaces.
   - **Firmware updates**: Flashing firmware is intentionally not supported. The 16Rig updates two MCUs (XMOS main DSP + STM32 UI) over USB DFU (`1c75:af20` interface 3), where an imperfect flash sequence risks bricking the unit. Use Arturia's official updater on Windows or macOS for firmware updates.
   - **Read-only / disabled on live hardware**: Unproven `CueSelectionL`/`R` writes (params 93/94), `TrimPhones`, `ImmersiveChannelDestination`, and routing destinations `60`/`61`.

---

## 4. Desktop GUI (`af16rig-gui`)

Launch options:
```bash
af16rig-gui                # Live hardware, read-only by default
af16rig-gui --mock         # Offline mock demo (no hardware required)
af16rig-gui --allow-writes # Start with writes unlocked on live hardware
af16rig-gui --card 3       # Pin a specific ALSA audio card index
```

### 4.1 Top Toolbar & Status Bar
- **Connection Badge**:
  - Green dot (`USB CONNECTED`) — live `1c75:af21` connected
  - Amber dot (`MOCK DEMO`) — offline in-memory simulator
  - Red dot (`USB OFFLINE`) — device unplugged or missing udev permission
- **Clock & Rate Indicator**: Live ALSA clock source (`INTERNAL`, `ADAT`, `WORD`) and playback sample rate (e.g. `48 kHz`).
- **Active Preset**: Displays the currently loaded preset slot and name.
- **Right Controls**:
  - **`Refresh`**: Forces an immediate USB + ALSA snapshot refresh.
  - **`Mock Demo` / `Switch Live`**: Toggles between live hardware and offline simulator.
  - **`READ-ONLY` / `WRITES: ON`**: Master write safety lock.
- **Status Bar (bottom)**: Displays write confirmations, readback mismatch warnings, or interaction hints.

### 4.2 Controls & Mouse Gestures
- **Drag vertically** on any fader or rotary knob to adjust.
- **Hold `Shift`** while dragging for fine adjustment.
- **Double-click** any fader or knob to reset to its safe default (output gains safely reset to **`-30.0 dB`**, not `0 dB` full scale).

### 4.3 Tab 1: MIXER
- **Bus Selector**: Switch between **Main Mix**, **Cue Mix**, and **Aux 1–4** sends across all 64 mixer channels (Analog 1–16, ADAT 1–16, USB 1–32).
- **Channel Strips**: Level fader (`-60` to `+12 dB`, `-inf` at bottom), Pan knob, Mute, Solo, and channel visibility.
- **Masters & Monitor Section**:
  - Main Mix, Cue Mix, and Aux 1–4 master levels and mutes.
  - Monitor Speaker Level (`-90` to `0 dB`), **Mute**, **Dim**, **Mono**, and **Alt Speakers** (`A/B`).
  - Live stereo **VU meters** with peak orange threshold synced from hardware.

### 4.4 Tab 2: INPUTS & OUTPUTS
- **Front Combo Inputs 1–2**: Mic gain (`0–55 dB`), Combo Line gain, **`+48V`** phantom power (requires confirmation), **Phase invert**, **Inst/Line**, **HPF**, and **Force Rear**.
- **Front Mini Inputs 3–4**: Mini Front Line gain (`0–12 dB`).
- **Rear Line Inputs 1–16**: Gain (`0–12 dB`), stereo link pairs, phase, HPF, and consumer/pro mode.
- **Analog Outputs (Line 3–10) & ADAT Outputs 1–16**: Output gain (`-60` to `0 dB`), stereo link pairs, and live metering.

### 4.5 Tab 3: AUDIO MATRIX
Routes any of **72 sources** (Analog 1–16, ADAT 1–16, USB 1–32, MainMix L/R, AuxSend 1–4, Cue L/R) or **`Off`** (`0xF0`, disconnected) to any of **60 output destinations**:
- **Destination Groups**: Monitor (L/R), Phones (L/R), Line (3–10), ADAT 1 (1–8), ADAT 2 (9–16), USB (1–32).
- **Quick Fill (`Fill ↓`)**: Sequentially maps consecutive sources down the remaining destinations in the active group (prompts for confirmation before writing).
- **JSON Route Plans**:
  - **Export Plan**: Saves the current 60-destination routing table to a JSON file.
  - **Import & Apply**: Diffs a JSON plan against the live device and applies only changed routes after confirmation.
- **Cue Mode Behavior**: Matching the 16Rig firmware, `CueL`/`CueR` overrides are shown only when `CueModeEnabled` is active. Live `CueSelectionL`/`R` writes remain disabled until hardware-verified.

### 4.6 Tab 4: MIDI ROUTING
- **8×11 Routing Matrix**: Route any of 11 MIDI inputs (DIN 1, USB Computer 1–4, USB Host 1–5, Mixer Control) to 8 MIDI outputs (USB Device 1–4, USB Host 1, DIN 1–2, DIN Clock / Standalone Sync).
- **Standalone Sync Safeguard**: Per 16Rig Manual §8.7.2, merging DIN and USB Host clocks on **DIN Clock** (output 7) is automatically rejected.
- **Global MIDI Settings**: Preferred Mode (`Standalone` / `Hosted`), DIN Clock Mode (`4/24/48 PPQN`, `Korg`), USB Host Cable number, and live MIDI activity indicators.

### 4.7 Tab 5: IMMERSIVE
- **Master Controls**: Immersive Speaker Level, Mute, Bass Management Mix Level, LFE Cutoff frequency (`Off`, `80–130 Hz`), and **A/V Sync** toggle + delay (`0.0–20.0 ms`).
- **16 Immersive Channels**: Per-channel custom name, speaker type (`Off`, `Left`, `Right`, `Center`, `LFE`, `Surround`, `Height`, etc.), trim (`-6` to `+6 dB`), delay (`0.0–20.0 ms`), bass management slope (`Off`, `-12`, `-24 dB/Oct`), and crossover frequency (`20–200 Hz`). Channel destination IDs are shown read-only (`240` = none).

### 4.8 Tab 6: CLOCK & PRESETS
- **ALSA UAC2 Clock**: Displays active clock, stream status/rates, and hardware `ClockSrcValidity` per source (`Internal`, `ADAT`, `Word`). Switching clock requires confirmation and verifies device validity via `set_clock_checked` before invoking ALSA.
- **Presets 1–8 (plus Factory Slot 0)**:
  - View the active preset and all 8 user preset names.
  - **Load** (`0` = Factory defaults, `1–8` = user slots) and **Save** (`1–8`, cannot overwrite Factory slot `0`), both with confirmation dialogs.
  - **Rename** user presets `1–8` (up to 11 printable ASCII characters).

---

## 5. Command-Line Interface (`af16rig-cli`)

### Global Flags
| Flag | Description |
|---|---|
| `--mock` | Run against in-memory mock device and mock ALSA backend |
| `--allow-writes` | Permit hardware USB/ALSA writes (read-only by default) |
| `--card <N>` | Override auto-detected ALSA audio card index |
| `--json` | Emit machine-readable JSON output |

### Subcommands

```bash
# Combined ALSA + USB summary
af16rig-cli status
af16rig-cli --json status

# List firmware parameters (optionally filter or show writable only)
af16rig-cli params --writable --filter gain

# Dump all 4 state banks (or one bank: volatiles, state, names, globals)
af16rig-cli dump --block globals --json

# Read or write a single parameter (negative numbers work directly)
af16rig-cli get OutputGain 0
af16rig-cli --allow-writes set OutputGain 0 -12.5
af16rig-cli --allow-writes set MuteSpeakers 0 1

# Audio routing (single route or JSON plan workflow)
af16rig-cli routes
af16rig-cli routes export studio-plan.json
af16rig-cli routes diff studio-plan.json
af16rig-cli --allow-writes route Analog1 MainMixL
af16rig-cli --allow-writes route Analog1 Off
af16rig-cli --allow-writes routes apply studio-plan.json

# ALSA UAC2 clock (live changes check hardware ClockSrcValidity first)
af16rig-cli clock
af16rig-cli --allow-writes clock set adat

# Live 118-channel VU meters in dBFS
af16rig-cli meters
af16rig-cli meters --watch

# Hardware presets (slot 0 = Factory load-only; 1..=8 = user presets)
af16rig-cli presets
af16rig-cli --allow-writes presets load 1
af16rig-cli --allow-writes presets save 2
af16rig-cli --allow-writes presets rename 2 "Mastering"

# MIDI routing matrix (enforces Standalone Sync DIN + USB Host rule)
af16rig-cli midi
af16rig-cli --allow-writes midi set-route 5 1 true
```

---

## 6. Local HTTP + SSE API (`af16rig-cli serve`)

Implements Arturia's `/api/v1` HTTP + SSE protocol (`audiofusehttpapi_v1`) so existing AFCC HTTP integrations (Stream Deck, Bitfocus Companion, custom scripts) work natively on Linux.

### Starting the Server
```bash
# Read-only on localhost:8080 (default)
af16rig-cli serve --port 8080

# Allow hardware writes (requires loopback --bind)
af16rig-cli --allow-writes serve --bind 127.0.0.1 --port 8080

# Offline mock mode for developing clients
af16rig-cli --mock --allow-writes serve --port 8080
```

### Security Rules
- `--allow-writes` is rejected if `--bind` is not a loopback address (`127.0.0.1`, `localhost`, `::1`).
- Every request's `Host` header must be `127.0.0.1`, `localhost`, or `[::1]` (prevents DNS rebinding).
- Any `PUT`/`POST` with an `Origin` header is rejected with `403 Forbidden`, and no wildcard `Access-Control-Allow-Origin` header is emitted.
- Without `--allow-writes`, all hardware-mutating `PUT`/`POST` endpoints return `403 {"error": "Read-Only Resource"}`. `POST /api/v1/update` (SSE subscription) works in read-only mode.

### Request & Response Format
- `PUT` / `POST` bodies accept either `{"value": <v>}` or `{"<param>": <v>}` (for example `{"mute": true}` on `/api/v1/monitoring/mute`).
- Write responses return `{"value": <readback>, "matched": true|false}`.
- Optional `targeted-device` header matches against the device serial number or name (returns `404` if mismatched).

### Endpoints (`/api/v1/...`)

| Endpoint | Methods | Description |
|---|---|---|
| `/version` | `GET` | API version, mock flag, write-lock status |
| `/devices` | `GET` | Connected device ID (serial), name, PID, firmware version |
| `/monitoring` | `GET` | Summary of speaker level, mute, dim, mono, alt, reference, lip-sync, A/V delay, source |
| `/monitoring/{volume,mute,dim,mono,ab_speaker_set,reference_level,is_at_reference_level,lip_sync,av_delay_ms}` | `GET`, `PUT`, `POST` | Speaker & immersive monitoring controls |
| `/monitoring/source`, `/monitoring/source_options` | `GET` | Monitor stereo source pair and available source names |
| `/monitoring/phones/1/source`, `/monitoring/phones/1/source_options` | `GET` | Phones stereo source pair and available source names |
| `/input/analog/:index` (`1..=16`) | `GET` | Summary of rear line input (plus front controls on `1..=2`) |
| `/input/analog/:index/{gain,phase_invert,hpf,link}` | `GET`, `PUT`, `POST` | Rear line inputs `1..=16` (`InputGainBackLine[0..16]`) |
| `/input/analog/:index/{48v,inst,rear}` (`1..=2`) | `GET`, `PUT`, `POST` | Front combo switches on channels 1–2 |
| `/input/front_mic/:index/{gain,48v,phase_invert,inst,hpf}` (`1..=2`) | `GET`, `PUT`, `POST` | Front mic preamp controls |
| `/output/analog/:index/{volume,link,source}` (`1..=8`) | `GET`, `PUT`, `POST` | Analog Line 3–10 output controls |
| `/output/adat/:index/{volume,source}` (`1..=16`) | `GET`, `PUT`, `POST` | ADAT 1–16 output controls |
| `/clock`, `/clock/{current_source,preferred_source,source_options,sample_rate,sample_rate_options,sync}` | `GET`, `PUT` | ALSA clock status and `ClockSrcValidity`-checked switching |
| `/preset`, `/preset/{slot,name,names,saved,save_to}` | `GET`, `PUT`, `POST` | Preset inspection, load (`0..=8`), save (`1..=8`), rename |
| `/meters` | `GET` | Live 118-channel VU meter snapshot in dBFS |
| `/raw/:name/:index` | `GET`, `PUT` | Direct access to any of the 255 firmware parameters |
| `/update` | `POST` | Subscribe to SSE endpoints (`{"endpoints":[...]}`; 50 s additive TTL; works read-only; ignores unsupported paths) |
| `/update/endpoints` | `GET` | List currently active SSE subscriptions |
| `/events` | `GET` | SSE stream (`text/event-stream`): emits `event: update` with `{"payload":[{"key":"...","value":...}]}` and `event: heartbeat` every 5 s |

---

## 7. Troubleshooting

- **`Permission denied` opening `1c75:af21`**: Install `70-af16rig-control.rules` (Section 2.1) and reload/trigger udev, or unplug and replug USB.
- **ALSA clock change refused (`ClockSrcValidity`)**: Ensure an external ADAT or Word Clock signal is locked and valid on the 16Rig before switching away from `internal`.
- **Readback mismatch warning after toggling `+48V`**: Phantom power ramps slowly in hardware (seconds); refresh after a moment to confirm the settled state.
- **Taskbar icon on Wayland**: `af16rig-gui` embeds its 128×128 icon directly for X11 and sets `app_id = "af16rig-gui"` for Wayland. On Wayland compositors (KDE Plasma / GNOME), pairing it with a `~/.local/share/applications/af16rig-gui.desktop` file lets the taskbar display the icon.

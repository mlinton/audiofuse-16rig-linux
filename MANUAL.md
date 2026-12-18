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

If `af16rig-gui` opens without permission, it shows an inline setup banner with an **Open the demo** button.

### 2.2 Build from Source
```bash
cargo test --workspace
cargo build --release --workspace
```
Release binaries are placed at `target/release/af16rig-gui` and `target/release/af16rig-cli`.

---

## 3. Safety Model

1. **Read-Only by Default**:
   - `af16rig-gui` starts read-only on live hardware. Click **`Read-only`** in the top-right corner to allow changes (`Changes on`).
   - `af16rig-cli` and `af16rig-cli serve` refuse all hardware writes unless you explicitly pass `--allow-writes`.
2. **Confirmation Dialogs**:
   - The GUI always prompts before enabling **`+48V` phantom power**, **Loading** or **Saving a Preset**, applying **bulk audio routes** (loading a routing file, or filling outputs in order), or **switching the ALSA clock source**.
   - Switching between Live and Mock mode or going back to read-only automatically cancels any open confirmation dialog.
3. **Write Latency & Readback Verification**:
   - The 16Rig applies USB parameter changes asynchronously (typically within ~50–300 ms; `+48V` can take longer).
   - Every write waits up to 300 ms for the device to confirm the new value. If the readback still differs, the GUI status bar and CLI/HTTP responses warn you (for example `the 16Rig kept 0 instead of 1`).
   - Rapid fader/knob drags are coalesced in the background worker thread and held smoothly on screen for 1 second while hardware catches up.
4. **Intentionally Locked / Excluded Controls & Known Gaps**:
   - **Never touched**: Production/factory memory (Block 4) and DFU firmware update interfaces.
   - **Firmware updates**: Flashing firmware is intentionally not supported. The 16Rig updates two MCUs (XMOS main DSP + STM32 UI) over USB DFU (`1c75:af20` interface 3), where an imperfect flash sequence risks bricking the unit. Use Arturia's official updater on Windows or macOS for firmware updates.
   - **Other AudioFuse models**: Only AudioFuse 16Rig is supported (Rev1/Rev2, Studio, and 8Pre use a different control protocol).
   - **Read-only / disabled on live hardware**: Unproven `CueSelectionL`/`R` writes (params 93/94), `TrimPhones`, `ImmersiveChannelDestination`, and routing destinations `60`/`61` (suspected loopback 33/34).
   - **Not yet implemented in GUI**: MIDI Mixer CC mapping (`MidiMixCtl*` is available via CLI `get`/`set` and HTTP `/raw/`), Arturia `.afcc` preset file import/export, Bonjour/mDNS LAN advertisement for the HTTP API, and distro packaging.

---

## 4. Desktop GUI (`af16rig-gui`)

Launch options:
```bash
af16rig-gui                # Live hardware, read-only by default
af16rig-gui --mock         # Offline mock demo (no hardware required)
af16rig-gui --allow-writes # Start with writes unlocked on live hardware
af16rig-gui --card 3       # Pin a specific ALSA audio card index
```

### 4.1 Top Bar & Status Bar
- **Dot beside the name**: green when connected over USB, amber in the demo, red when the 16Rig is not answering.
- **Preset, sample rate and clock**: what the 16Rig is using now.
- **`Refresh`** reads everything again. **`Demo` / `Go live`** switches between a simulated 16Rig and the real one.
- **`Read-only` / `Changes on`**: nothing is sent to the 16Rig until you click this.
- **`Log`** (bottom left): errors and changes, for troubleshooting. It turns red when there are new errors. The file is `~/.local/state/af16rig/af16rig.log`.

### 4.2 Mouse Gestures
- **Drag** a fader, knob or slider to adjust it. Hold **`Shift`** for fine adjustment.
- **Double-click** a fader or knob to reset it. Output gains reset to **-30 dB**, not full scale.
- **Double-click a name** to change it (up to 11 characters, saved on the 16Rig).

### 4.3 Mixer
- **Main mix** or **Cue mix** for 64 channels, in four banks: Analog, ADAT, USB 1-16 and USB 17-32. `Aux sends` shows or hides the sends to Aux 1-4.
- Stereo channels share one wide strip marked with linked rings and two meters. Meters fall smoothly and hold a peak line that fades out.
- **Right side**: speaker volume, Mute, Dim, Mono, Alt, pink noise, and the Main, Cue and Aux 1-4 masters.

#### Pink noise for setting speaker levels
Plays at **-20 dBFS RMS** on USB 1 and 2 of the 16Rig, and on no other sound card. It needs PipeWire with `pw-cat` and `pw-dump` (Debian/Ubuntu: `pipewire-bin`).
1. Turn the speaker volume down. The speakers must be getting the main mix or USB 1 and 2, with the 16Rig's volume at 100% in the desktop's sound settings.
2. Put a sound level meter (C-weighted, slow) where you listen.
3. Choose **Left** and raise the speaker volume to your reference level. Choose **Right** and adjust that speaker's own trim until it reads the same.
4. **Both** plays the same signal on each side. It should seem to come from exactly between the speakers.

### 4.4 Inputs and Outputs
- **Rear inputs 1-16**: gain with its meter, Pad, HPF, phase and stereo link. If the two sides of a pair differ, the button says which side is on, such as `HPF R only`.
- **Front inputs 1-4**: mic and line gain, **48V** (asks first), instrument, Pad, HPF, phase and `Use rear`. Inputs 1-4 use either their front or their rear jack. The one not in use is dimmed.
- The 16Rig does not link two inputs when one uses its front jack and the other its rear jack. On a linked pair, phase always inverts the left side.
- **Outputs**: level, stereo link and meters for Line 3-10 and ADAT 1-16.

### 4.5 Routing
Sources are on the left, outputs on the right, with a cable for every connection.
- **Drag a name** across to connect both sides of a stereo pair, or **drag a dot** for one side. Clicking one and then the other does the same. `Esc` cancels.
- **Right-click an output** to disconnect it, rename it, or fill the outputs below it in order (asks first).
- **`Save` / `Load`** keep the whole routing in a JSON file. Loading lists the changes and asks first.
- `CueL`/`CueR` overrides show only while cue mode is on, as on the 16Rig. They cannot be changed from the app yet.

### 4.6 MIDI
- **Routing**: drag from an input to an output to connect them, and do the same again to disconnect. An output can take several inputs. **Right-click** a name to remove all its cables.
- DIN clock cannot combine DIN and USB host timing (16Rig manual, section 8.7.2), so the app refuses that.
- **Monitor**: every MIDI message that reaches the computer through the 16Rig, with time, port, channel and content. It needs `aseqdump` (`alsa-utils`). MIDI routed only inside the 16Rig never reaches the computer, but still lights the jacks above the list.
- **Settings**: Standalone or Hosted mode, and the DIN clock format.

### 4.7 Immersive
Speaker level, mute, bass management, LFE cutoff and A/V sync delay, plus name, speaker type, trim, delay and crossover for each of 16 channels. Channel destinations are shown but cannot be changed.

### 4.8 Presets and Settings
- **Clock**: internal, ADAT or word clock. Switching asks first and is refused when the 16Rig sees no valid signal.
- **Presets**: load (0 is the factory preset), save (1-8) and rename. Loading and saving ask first.
- **Tray icon**: a taskbar icon that opens and closes the window with a click. The app keeps running while the window is closed.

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

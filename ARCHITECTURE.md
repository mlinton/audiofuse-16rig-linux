# AudioFuse 16Rig Linux Control Center — Architecture & Agent Ownership

Target: **Arturia AudioFuse 16Rig** (`1c75:af20` XMOS UAC2 Audio + `1c75:af21` STM32 Control/MIDI).
Stack: **Rust workspace** — core protocol library + Linux ALSA/routing library + CLI + native `egui`/`eframe` GUI.

## Hardware Safety Rules (All Agents)
1. **No hardware writes** until live read-only verification on `1c75:af21` matches known device state and Mark explicitly approves writes.
2. **Never write Block 4 (Production)** and **never touch DFU** (interface 3 on `1c75:af20`).
3. Keep `70-af16rig-control.rules` targeting `1c75:af21` (STM32 controller) for non-root USB access.

---

## Crate Ownership (Zero Overlap)

| Crate / Path | Owner | Responsibility |
|---|---|---|
| `Cargo.toml`, `ARCHITECTURE.md` | **Lead (`t59`)** | Workspace config, dependency versions, cross-crate integration |
| `crates/af16rig-proto/` | **Claude (`t5c`)** | USB control transfer protocol (`1c75:af21`), `Transport` trait + `FakeTransport` + live `nusb` transport, complete Bank 0..3 parameter tables & word-shift offsets, value codecs, whole-bank `0x80+b` snapshot read/decode, single-param `0x90+b`/`0x10+b`, string `0x98+b`/`0x18+b`, 118-ch VU meters `0xC0`, presets, stereo-link helpers, unit tests |
| `crates/af16rig-sys/` | **Codex (`t5b`)** | Linux ALSA discovery (`/proc/asound`), UAC2 stream0 & clock selector/validity (`amixer` + mockable backend trait), Audio Routing Matrix model (60 dests × 72 sources, `CueSelectionL`/`R`, sequential fill, JSON plan I/O, diff/validation, UI↔firmware ID mapping), MIDI Routing Matrix model (DIN 1/2, DIN Clock/PPQN, USB Device 1–4, USB Host, Mixer Ctrl bitmasks), unit tests |
| `crates/af16rig-cli/` | **Lead (`t59`)** | `clap` CLI (`status`, `dump`, `get`, `set`, `route`, `routes`, `clock`, `meters`, `names`, `presets`, `midi-routes`, `--mock`, `--dry-run`, JSON output) |
| `crates/af16rig-gui/` | **Lead (`t59`)** | Native `eframe`/`egui` desktop app (Mixer + Aux/Cue, I/O & Monitoring, Audio Routing Matrix, MIDI Routing, Immersive Monitoring, Presets & ALSA Clock/Settings, live 118-ch VU meters, offline `--mock` mode) |

Legacy Python reference scripts (`af16_usb.py`, `af16_alsa.py`, `af16_routes.py`, `NOTES-claude.md`, `test_af16_*.py`) stay untouched as reference/test vectors unless their respective owners update them.

---

## Consolidated USB Control Protocol (`1c75:af21`, EP0, Recipient = Device)

All vendor control transfers target USB device **VID `0x1C75`, PID `0xAF21`** (the STM32 controller sharing `iSerial` with `1c75:af20`), timeout `1000 ms`, no interface claim required:

| Operation | `bmRequestType` | `bRequest` | `wValue` | `wIndex` | `wLength` | Notes |
|---|---|---|---|---|---|---|
| Read whole bank | `0xC0` (IN) | `0x80 + block` | `0` | `0` | `block_size` | Bank 0=`0x88` (136 B), Bank 1=`0x688` (1672 B), Bank 2=`0x390` (912 B), Bank 3=`0x138` (312 B) |
| Poll bank delta | `0xC0` (IN) | `0x88 + block` | `0` | `session_id` | `0xC2` (194 B) | Incremental device-side changes |
| Read u16 param | `0xC0` (IN) | `0x90 + block` | `param_id` | `sub_index` | `2` | Little-endian `u16` |
| Read string param | `0xC0` (IN) | `0x98 + block` | `param_id` | `0` | `byte_len` | e.g., `0x9B` wValue=7 wLength=12 -> `DeviceName` |
| Write u16 param | `0x40` (OUT) | `0x10 + block` | `param_id` | `sub_index` | `2` | Little-endian `u16` (Blocks 0..3 only; NEVER Block 4) |
| Write string param | `0x40` (OUT) | `0x18 + block` | `param_id` | `0` | `byte_len` | Channel/preset/device names (max 11 ASCII + NUL) |
| Load / Save preset | `0x40` (OUT) | `0x48` | `0`=load, `1`=save | `slot` (`0..=8` / `1..=8`) | `1` (`[0x00]`) | Verified by `t5c` |
| Read VU meters | `0xC0` (IN) | `0xC0` | `0` | `0` | `0xEC` (236 B) | 118 `u16` LE peak amplitudes (`linear = raw / 32767.0`) |
| OLED screenshot info | `0xC0` (IN) | `0xC8` | `1` | `0` | `5` | Optional read-only: `(width: u16, height: u16, format: u8)` |

### 118-Channel VU Meter Layout (`bRequest = 0xC0`, 236 bytes = 118 × `u16` LE)
- `0..31` (32 ch): Input 1..32 (Analog In 1..16, ADAT In 1..16)
- `32..39` (8 ch): Analog Output 1..8 (Rear Line Outs 3..10)
- `40..41`: Speakers L / R
- `42..43`: Phones L / R
- `44..59` (16 ch): ADAT Output 1..16
- `60..61`: Mixer Output Main L / R
- `62..65` (4 ch): Mixer Aux Bus 1..4
- `66..67`: Mixer Output Cue L / R
- `68..99` (32 ch): Input 33..64 (USB Playback 1..32)
- `100..101`: Loopback L / R
- `102..117` (16 ch): Immersive Channel 1..16

### State Bank Word-Shift Tables (verified from `Agent.exe` `.rdata`)
- Bank 0 (`afss_volatiles_state_param_shift`, 38 params, 68 words / `0x88` B) @ `0x140ca8a20`
- Bank 1 (`afss_state_param_shift`, 98 params, 836 words / `0x688` B) @ `0x140ca8930`
- Bank 2 (`afss_names_state_param_shift`, 76 params, 456 words / `0x390` B; every entry = 6 words / 12 B) @ `0x140ca8a70`
- Bank 3 (`afss_globals_state_param_shift`, 43 params, 156 words / `0x138` B) @ `0x140ca8b40`

### Value Encodings
- **Level (dB)**: signed `i16 = round(dB * 256.0)`, `0x8000` (`-32768`) = `-inf`
- **Bit**: `0` or `1` per `sub_index` on individual `0x90`/`0x10` transfers (packed into bitfield words in whole-bank `0x80+b` snapshots)
- **Inverted bit** (`ConsumerModeFrontMic`, `ConsumerModeFrontLine`, `ConsumerModeBackLine`): wire `0` = On, `1` = Off
- **Plain int / Enum**: unsigned integer (`InputGainFrontMic`/`ComboFrontLine` 0..55 dB, Pan 0..254 with 127=center, enum index)
- **Link pairs**: `InputLinkBack_i` / `OutputLink_i` write both `2*i` and `2*i+1` (or handled via helper methods in `af16rig-proto`)

---

## Crate Interface Contracts

### `af16rig-proto` (owned by `t5c`)
Key public items expected by `af16rig-cli` and `af16rig-gui`:
- `pub const VID: u16 = 0x1C75; pub const PID_CTRL: u16 = 0xAF21; pub const PID_AUDIO: u16 = 0xAF20;`
- `pub enum Block { Volatiles = 0, State = 1, Names = 2, Globals = 3 }` (Block 4 intentionally omitted from write API)
- `pub enum ParamKind { Level, Int, Bit, InvertedBit, Enum, String }`
- `pub struct ParamSpec { pub name: &'static str, pub block: Block, pub param_id: u16, pub count: u16, pub kind: ParamKind, pub min: f32, pub max: f32, pub word_offset: u16, pub word_len: u16 }`
- `pub const PARAMS: &[ParamSpec]` + `pub fn param_by_name(name: &str) -> Option<&'static ParamSpec>`
- `pub trait Transport: Send { fn control_in(&self, req: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>, ProtoError>; fn control_out(&self, req: u8, value: u16, index: u16, data: &[u8]) -> Result<(), ProtoError>; }`
- `pub struct NusbTransport` (live `nusb` transport targeting `1c75:af21`, with read-only guard / clear `PermissionDenied` error pointing to `70-af16rig-control.rules`)
- `pub struct FakeTransport` (in-memory mock backing all 4 banks + animated/configurable VU meters for offline tests, CLI `--mock`, and GUI demo mode)
- `pub struct Rig<T: Transport>`:
  - `pub fn read_raw(&self, block: Block, param_id: u16, index: u16) -> Result<u16, ProtoError>`
  - `pub fn write_raw(&self, block: Block, param_id: u16, index: u16, raw: u16) -> Result<u16, ProtoError>` (respects `allow_writes` flag, default `false` unless explicitly enabled by caller!)
  - `pub fn get(&self, name: &str, index: u16) -> Result<f32, ProtoError>`
  - `pub fn set(&self, name: &str, index: u16, value: f32) -> Result<f32, ProtoError>`
  - `pub fn read_string(&self, block: Block, param_id: u16, max_len: usize) -> Result<String, ProtoError>`
  - `pub fn write_string(&self, block: Block, param_id: u16, s: &str) -> Result<(), ProtoError>`
  - `pub fn read_bank(&self, block: Block) -> Result<Vec<u8>, ProtoError>`
  - `pub fn read_meters(&self) -> Result<VuMeters, ProtoError>`
  - `pub fn route(&self, dest_idx: u16, source_id: u16) -> Result<u16, ProtoError>`
  - Typed snapshot / helper structs (`DeviceSnapshot`, `VuMeters`, `PresetInfo`, `enc_level`, `dec_level`)

### `af16rig-sys` (owned by `t5b`)
Key public items expected by `af16rig-cli` and `af16rig-gui`:
- `pub mod alsa`:
  - `pub enum ClockSource { Internal, Adat, Word }`
  - `pub struct StreamInfo { pub status: String, pub hz: Option<u32>, pub channels_by_hz: BTreeMap<u32, u32> }`
  - `pub struct AlsaSnapshot { pub card: u32, pub midi_cards: Vec<u32>, pub clock: ClockSource, pub options: BTreeMap<ClockSource, u32>, pub validity: BTreeMap<ClockSource, bool>, pub streams: BTreeMap<String, StreamInfo> }`
  - `pub trait AlsaBackend` + `pub struct LinuxAlsaBackend` + `pub struct MockAlsaBackend`
  - `pub fn discover_cards()`, `pub fn snapshot(card: Option<u32>)`, `pub fn set_clock(source: ClockSource, card: Option<u32>)` (with validity check & readback verification)
- `pub mod routing`:
  - All 60 destinations (`SpeakersL/R`, `PhonesL/R`, `Analog1..8` / display `Line 3..10`, `ADAT1..16`, `USB1..32`) and 72 sources (`Analog1..16`, `ADAT1..16`, `USB1..32`, `MainMixL/R`, `AuxSend1..4`, `CueL/R`)
  - Firmware destination index lookup (`Speakers 0..1, Analog 2..9, Phones 10..11, ADAT 12..27, USB 28..59`) and source ID lookup (`Analog 0x40..0x4F, ADAT 0x50..0x5F, USB 0x80..0x9F, MainMixL/R 0xC0..0xC1, AuxSend1..4 0xC2..0xC5`) + `CueSelectionL/R` bit mapping
  - `pub struct RoutePlan(pub BTreeMap<String, String>)` with `validate`, `diff`, `fill_sequential`, `from_json`/`to_json`, `display_label`, `xml_cell_names`
- `pub mod midi_routing`:
  - MIDI inputs (`DIN 1`, `USB Computer 1..4`, `USB Host 1..5`, `Mixer Control`) and outputs (`USB Device Jack 1..4`, `USB Host Jack 1`, `DIN 1`, `DIN 2`, `DIN Clock`, `AFSS Mixer Ctrl`)
  - `pub enum DinClockMode { Ppqn4, Ppqn24, Ppqn48, Korg }`
  - `pub enum MidiPreferredMode { Standalone, Hosted }`
  - Bitmask encode/decode helpers mapping cleanly to Bank 1 params `5..16` (`iMIDIPREFERREDMODE`..`iMIDISOURCEAFSSMIXERCTRL`) and Bank 0 `iMIDIACTIVITY`

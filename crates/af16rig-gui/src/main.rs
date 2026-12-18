//! AudioFuse 16Rig Linux Control Center (`af16rig-gui`) — Native `egui`/`eframe` desktop app.

mod applog;
mod backend;
mod icon;
mod monitor;
mod names;
mod noise;
mod theme;
mod tray;
mod views;
mod widgets;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use egui::{RichText, TopBottomPanel, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::monitor::Monitor;
use crate::names::Rename;
use crate::noise::Noise;
use crate::theme::{
    ACCENT_AMBER, ACCENT_GREEN, ACCENT_RED, BG_ROOT, CREAM, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::io::IoViewState;
use crate::views::matrix::MatrixViewState;
use crate::views::midi::MidiViewState;
use crate::views::mixer::MixerViewState;
use crate::views::PendingConfirm;
use crate::tray::{Request, Tray};
use crate::widgets::toggle_pill;

#[derive(Parser, Debug)]
#[command(
    name = "af16rig-gui",
    version,
    about = "Native Linux Control Center for the Arturia AudioFuse 16Rig"
)]
struct Args {
    /// Start in offline Mock Demo mode (no USB/ALSA hardware required).
    #[arg(long)]
    mock: bool,

    /// Start with hardware writes enabled (read-only by default on live hardware).
    #[arg(long)]
    allow_writes: bool,

    /// ALSA audio card index (auto-detected if omitted).
    #[arg(long)]
    card: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mixer,
    Io,
    Matrix,
    Midi,
    Immersive,
    Settings,
}

struct Af16RigApp {
    backend: BackendHandle,
    tab: Tab,
    mixer_state: MixerViewState,
    io_state: IoViewState,
    matrix_state: MatrixViewState,
    midi_state: MidiViewState,
    noise: Noise,
    pending_confirm: Option<PendingConfirm>,
    rename: Option<Rename>,
    monitor: Monitor,
    show_log: bool,
    errors_seen: usize,
    tray: Tray,
}

impl Af16RigApp {
    fn new(args: &Args, tray: Tray) -> Self {
        let backend = BackendHandle::spawn(args.mock, args.allow_writes, args.card);
        Self {
            monitor: Monitor::spawn(backend.state.clone()),
            rename: None,
            show_log: false,
            errors_seen: 0,
            tray,
            backend,
            tab: Tab::Mixer,
            mixer_state: MixerViewState::default(),
            io_state: IoViewState::default(),
            matrix_state: MatrixViewState::default(),
            midi_state: MidiViewState::default(),
            noise: Noise::default(),
            pending_confirm: None,
        }
    }
}

/// The app outlives its window, which the tray icon can close and reopen.
struct Shared(Rc<RefCell<Af16RigApp>>);

impl eframe::App for Shared {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.borrow_mut().update(ctx);
    }
}

impl Af16RigApp {
    fn window_open(&mut self, ctx: Option<egui::Context>) {
        self.backend.state.lock().unwrap().window_closed = ctx.is_none();
        if ctx.is_none() {
            self.noise.set(0);
        }
        *self.tray.window.lock().unwrap() = ctx;
        self.pending_confirm = None;
        self.rename = None;
    }

    fn update(&mut self, ctx: &egui::Context) {
        let metering = matches!(self.tab, Tab::Mixer | Tab::Io | Tab::Immersive);
        ctx.request_repaint_after(Duration::from_millis(if metering { 16 } else { 50 }));

        let shared = self.backend.state.lock().unwrap().clone();
        let writes = shared.allow_writes;

        // Top Control Bar
        TopBottomPanel::top("top_toolbar")
            .frame(egui::Frame::NONE.fill(BG_ROOT).inner_margin(egui::Margin::symmetric(14, 10)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(RichText::new("16Rig").font(theme::bold(22.0)));
                    let (state, color) = if shared.mock {
                        ("Demo: a simulated 16Rig", ACCENT_AMBER)
                    } else if shared.connected {
                        ("Connected over USB", ACCENT_GREEN)
                    } else {
                        ("Not connected", ACCENT_RED)
                    };
                    let (dot, r) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 5.0, color);
                    r.on_hover_text(state);

                    for (t, label, w) in [
                        (Tab::Mixer, "Mixer", 62.0),
                        (Tab::Io, "Inputs and outputs", 136.0),
                        (Tab::Matrix, "Routing", 74.0),
                        (Tab::Midi, "MIDI", 56.0),
                        (Tab::Immersive, "Immersive", 88.0),
                        (Tab::Settings, "Presets and settings", 144.0),
                    ] {
                        if toggle_pill(ui, label, self.tab == t, CREAM, Vec2::new(w, 34.0), true).clicked() {
                            self.tab = t;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (label, hint) = if writes {
                            ("Changes on", "Changes go straight to the 16Rig. Click to lock.")
                        } else {
                            ("Read-only", "Nothing can be changed. Click to allow changes.")
                        };
                        let color = if shared.mock { ACCENT_AMBER } else { ACCENT_RED };
                        if toggle_pill(ui, label, writes, color, Vec2::new(94.0, 34.0), true).on_hover_text(hint).clicked() {
                            if writes {
                                self.pending_confirm = None;
                            }
                            self.backend.send(BackendCmd::SetAllowWrites(!writes));
                        }
                        let mode = if shared.mock { "Go live" } else { "Demo" };
                        if toggle_pill(ui, mode, false, CREAM, Vec2::new(62.0, 34.0), true).clicked() {
                            self.pending_confirm = None;
                            self.backend.send(BackendCmd::SwitchMode { mock: !shared.mock });
                        }
                        if toggle_pill(ui, "Refresh", false, CREAM, Vec2::new(66.0, 34.0), true).clicked() {
                            self.backend.send(BackendCmd::RefreshNow);
                        }
                        ui.add_space(8.0);
                        // The clock and preset go first when the window is narrow.
                        if let Some(a) = shared.alsa.as_ref().filter(|_| ui.available_width() > 230.0) {
                            let hz = a.streams.get("playback").and_then(|s| s.hz);
                            let rate = hz.map_or("No audio".into(), |h| format!("{} kHz", h as f32 / 1000.0));
                            ui.label(RichText::new(format!("{rate}, {} clock", a.clock)).color(TEXT_SECONDARY));
                            ui.add_space(8.0);
                        }
                        if let Some(snap) = shared.snapshot.as_ref().filter(|_| ui.available_width() > 80.0) {
                            let slot = snap.get("CurrentPreset", 0).unwrap_or(0.0).round() as u16;
                            let name = snap.string(&format!("PresetName{slot}")).unwrap_or_default();
                            let name = if slot == 0 { "Factory".into() } else if name.is_empty() { format!("Preset {slot}") } else { name };
                            ui.label(RichText::new(name)).on_hover_text("Current preset");
                        }
                    });
                });
            });

        // Bottom Status Bar
        TopBottomPanel::bottom("status_bar")
            .frame(egui::Frame::NONE.fill(BG_ROOT).inner_margin(egui::Margin::symmetric(14, 4)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let unseen = applog::error_count() - self.errors_seen;
                    let label = if unseen > 0 { format!("Log ({unseen} new)") } else { "Log".into() };
                    if toggle_pill(ui, &label, unseen > 0, ACCENT_RED, Vec2::new(if unseen > 0 { 90.0 } else { 44.0 }, 20.0), true)
                        .on_hover_text("Errors and changes, for troubleshooting")
                        .clicked()
                    {
                        self.show_log = !self.show_log;
                    }
                    if let Some((msg, is_err)) = &shared.last_message {
                        ui.label(
                            RichText::new(msg)
                                .size(13.0)
                                .color(if *is_err { ACCENT_RED } else { ACCENT_GREEN }),
                        );
                    } else if let Some(err) = &shared.usb_error {
                        ui.label(RichText::new(err).size(13.0).color(ACCENT_AMBER));
                    } else {
                        ui.label(
                            RichText::new("Double-click a fader to reset it, or a name to change it. Hold Shift for fine adjustment.")
                                .size(13.0)
                                .color(TEXT_DIM),
                        );
                    }
                });
            });

        // Main Central View
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(err) = &shared.usb_error {
                if !shared.connected && self.tab != Tab::Settings {
                    theme::panel_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new("The 16Rig is not answering over USB")
                                .size(15.0)
                                .strong()
                                .color(ACCENT_AMBER),
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new(err).color(TEXT_PRIMARY));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "To grant non-root USB access to 1c75:af21 without interrupting ALSA audio:\n\
                                 sudo install -m644 70-af16rig-control.rules /etc/udev/rules.d/ && sudo udevadm control --reload",
                            )
                            .monospace()
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Open the demo").clicked() {
                                self.pending_confirm = None;
                                self.backend.send(BackendCmd::SwitchMode { mock: true });
                            }
                            if ui.button("Open the settings").clicked() {
                                self.tab = Tab::Settings;
                            }
                        });
                    });
                    return;
                }
            }

            match self.tab {
                Tab::Mixer => {
                    if let Some(snap) = &shared.snapshot {
                        views::mixer::show(
                            ui,
                            &mut self.mixer_state,
                            // The demo has no speakers to test
                            (!shared.mock).then_some(&self.noise),
                            snap,
                            shared.meters.as_ref(),
                            &self.backend,
                            writes,
                            &mut self.rename,
                        );
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Io => {
                    if let Some(snap) = &shared.snapshot {
                        views::io::show(
                            ui,
                            &mut self.io_state,
                            snap,
                            shared.meters.as_ref(),
                            &self.backend,
                            writes,
                            &mut self.pending_confirm,
                            &mut self.rename,
                        );
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Matrix => {
                    if let Some(snap) = &shared.snapshot {
                        views::matrix::show(
                            ui,
                            &mut self.matrix_state,
                            snap,
                            &self.backend,
                            writes,
                            &mut self.pending_confirm,
                            &mut self.rename,
                        );
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Midi => {
                    if let Some(snap) = &shared.snapshot {
                        views::midi::show(ui, &mut self.midi_state, snap, &self.backend, writes, &self.monitor, &shared.midi_seen);
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Immersive => {
                    if let Some(snap) = &shared.snapshot {
                        views::immersive::show(
                            ui,
                            snap,
                            shared.meters.as_ref(),
                            &self.backend,
                            writes,
                            &mut self.rename,
                        );
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Settings => {
                    views::settings::show(
                        ui,
                        shared.snapshot.as_ref(),
                        shared.alsa.as_ref(),
                        shared.alsa_error.as_deref(),
                        &self.backend,
                        writes,
                        &mut self.pending_confirm,
                        &mut self.rename,
                        &mut self.tray,
                    );
                }
            }
        });

        if let Some(r) = &mut self.rename {
            let (mut save, mut close) = (false, ctx.input(|i| i.key_pressed(egui::Key::Escape)));
            egui::Modal::new("rename".into()).show(ctx, |ui| {
                    ui.set_width(300.0);
                    ui.label(theme::heading(&format!("Name for {}", r.what)));
                    ui.add_space(6.0);
                    let edit = ui.add(egui::TextEdit::singleline(&mut r.text).char_limit(11).desired_width(240.0));
                    r.text.retain(|c| (' '..='~').contains(&c));
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if !enter {
                        edit.request_focus();
                    }
                    let hint = if writes { "Up to 11 characters, saved on the 16Rig. Leave empty for the default." } else { "The app is read-only. Click Read-only at the top right first." };
                    ui.label(RichText::new(hint).size(13.0).color(if writes { TEXT_SECONDARY } else { ACCENT_AMBER }));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        save = toggle_pill(ui, "Save", writes, ACCENT_AMBER, Vec2::new(76.0, 30.0), writes).clicked() || writes && enter;
                        close |= toggle_pill(ui, "Cancel", false, CREAM, Vec2::new(76.0, 30.0), true).clicked();
                    });
                });
            if save {
                self.backend.send(BackendCmd::SetString { name: r.param.clone(), value: r.text.trim().into() });
            }
            if save || close {
                self.rename = None;
            }
        }

        if self.show_log {
            self.errors_seen = applog::error_count();
            let mut open = true;
            egui::Window::new("Log").open(&mut open).default_size([900.0, 420.0]).show(ctx, |ui| {
                let lines = applog::lines();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(applog::path().display().to_string()).size(13.0).color(TEXT_SECONDARY));
                    if ui.button("Copy all").clicked() {
                        ctx.copy_text(lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join("\n"));
                    }
                });
                egui::ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                    for (is_error, line) in &lines {
                        let color = if *is_error { ACCENT_RED } else { TEXT_PRIMARY };
                        ui.add(egui::Label::new(RichText::new(line).size(13.0).color(color)).extend());
                    }
                });
            });
            self.show_log = open;
        }

        // Confirmation Modal Dialog (48V, Preset Load/Save, ALSA Clock Switch)
        if let Some(confirm) = self.pending_confirm.clone() {
            egui::Modal::new("confirm".into()).show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(theme::heading(&confirm.title));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&confirm.body).color(TEXT_PRIMARY));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if toggle_pill(ui, "Confirm", true, ACCENT_AMBER, Vec2::new(84.0, 30.0), true).clicked() {
                            self.backend.send(confirm.command.clone());
                            self.pending_confirm = None;
                        }
                        if toggle_pill(ui, "Cancel", false, CREAM, Vec2::new(76.0, 30.0), true).clicked() {
                            self.pending_confirm = None;
                        }
                    });
                });
        }
    }
}

fn main() -> eframe::Result<()> {
    let args = Args::parse();
    applog::catch_panics();
    applog::info(format!("Started version {}{}", env!("CARGO_PKG_VERSION"), if args.mock { ", demo" } else { "" }));
    let (tray, requests) = Tray::new();
    let app = Rc::new(RefCell::new(Af16RigApp::new(&args, tray)));
    loop {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("AudioFuse 16Rig")
                .with_app_id("af16rig-gui")
                .with_icon(Arc::new(icon::app_icon()))
                .with_inner_size([1640.0, 900.0])
                .with_min_inner_size([960.0, 620.0]),
            ..Default::default()
        };
        let shared = app.clone();
        let result = eframe::run_native(
            "AudioFuse 16Rig",
            options,
            Box::new(move |cc| {
                theme::apply_theme(&cc.egui_ctx);
                applog::info("Window opened");
                shared.borrow_mut().window_open(Some(cc.egui_ctx.clone()));
                Ok(Box::new(Shared(shared)))
            }),
        );
        app.borrow_mut().window_open(None);
        if let Err(e) = result {
            applog::error(format!("Window: {e}"));
            return Err(e);
        }
        if !app.borrow().tray.shown() || requests.try_iter().any(|r| r == Request::Quit) {
            break;
        }
        applog::info("Window closed, still running in the tray");
        if requests.recv() != Ok(Request::Open) {
            break;
        }
    }
    applog::info("Closed");
    Ok(())
}

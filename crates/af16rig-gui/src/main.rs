//! AudioFuse 16Rig Linux Control Center (`af16rig-gui`) — Native `egui`/`eframe` desktop app.

mod backend;
mod icon;
mod theme;
mod views;
mod widgets;

use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use egui::{Color32, RichText, TopBottomPanel, Vec2};

use crate::backend::{BackendCmd, BackendHandle};
use crate::theme::{
    ACCENT_AMBER, ACCENT_BLUE, ACCENT_GREEN, ACCENT_RED, BG_PANEL, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::io::IoViewState;
use crate::views::matrix::MatrixViewState;
use crate::views::mixer::MixerViewState;
use crate::views::settings::SettingsViewState;
use crate::views::PendingConfirm;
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
    settings_state: SettingsViewState,
    pending_confirm: Option<PendingConfirm>,
}

impl Af16RigApp {
    fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        let backend = BackendHandle::spawn(args.mock, args.allow_writes, args.card);
        Self {
            backend,
            tab: Tab::Mixer,
            mixer_state: MixerViewState::default(),
            io_state: IoViewState::default(),
            matrix_state: MatrixViewState::default(),
            settings_state: SettingsViewState::default(),
            pending_confirm: None,
        }
    }
}

impl eframe::App for Af16RigApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Keep meters animating smoothly at ~25 FPS
        ctx.request_repaint_after(Duration::from_millis(40));

        let shared = self.backend.state.lock().unwrap().clone();
        let writes = shared.allow_writes;

        // Top Control Bar
        TopBottomPanel::top("top_toolbar")
            .frame(egui::Frame::NONE.fill(BG_PANEL).inner_margin(egui::Margin::symmetric(12, 8)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("AUDIOFUSE 16RIG")
                            .size(15.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(RichText::new("LINUX").size(11.0).strong().color(ACCENT_BLUE));
                    ui.separator();

                    // Connection badge (painted dot avoids missing-glyph boxes in default font)
                    let (badge, col) = if shared.mock {
                        ("MOCK DEMO", ACCENT_AMBER)
                    } else if shared.connected {
                        ("USB CONNECTED", ACCENT_GREEN)
                    } else {
                        ("USB OFFLINE", ACCENT_RED)
                    };
                    let (dot_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 4.0, col);
                    ui.label(RichText::new(badge).size(11.5).strong().color(col));

                    // Active ALSA clock & rate pill
                    if let Some(a) = &shared.alsa {
                        let hz = a
                            .streams
                            .get("playback")
                            .and_then(|s| s.hz)
                            .map(|h| format!("{} kHz", h as f32 / 1000.0))
                            .unwrap_or_else(|| "-".into());
                        ui.separator();
                        ui.label(
                            RichText::new(format!(
                                "CLK: {} | {}",
                                a.clock.to_string().to_uppercase(),
                                hz
                            ))
                            .monospace()
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                        );
                    }

                    // Active Preset badge
                    if let Some(snap) = &shared.snapshot {
                        let slot = snap.get("CurrentPreset", 0).unwrap_or(0.0).round() as u16;
                        let pname = if (1..=8).contains(&slot) {
                            snap.string(&format!("PresetName{slot}")).unwrap_or_default()
                        } else {
                            String::new()
                        };
                        ui.separator();
                        ui.label(
                            RichText::new(format!("PRESET {slot}: {pname}"))
                                .size(11.5)
                                .color(TEXT_PRIMARY),
                        );
                    }

                    // Right-aligned controls
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Read-only / Live-writes safety toggle
                        let rw_lbl = if writes { "WRITES: ON" } else { "READ-ONLY" };
                        if toggle_pill(
                            ui,
                            rw_lbl,
                            writes,
                            if shared.mock { ACCENT_AMBER } else { ACCENT_RED },
                            Vec2::new(88.0, 22.0),
                            true,
                        )
                        .clicked()
                        {
                            if writes {
                                self.pending_confirm = None;
                            }
                            self.backend.send(BackendCmd::SetAllowWrites(!writes));
                        }

                        // Live vs Mock switcher
                        let mode_lbl = if shared.mock { "Switch Live" } else { "Mock Demo" };
                        if ui.button(mode_lbl).clicked() {
                            self.pending_confirm = None;
                            self.settings_state.initialized_from_snap = false;
                            self.backend.send(BackendCmd::SwitchMode { mock: !shared.mock });
                        }

                        if ui.button("Refresh").on_hover_text("Refresh snapshot now").clicked() {
                            self.backend.send(BackendCmd::RefreshNow);
                        }
                    });
                });

                ui.add_space(6.0);

                // Main Navigation Tabs
                ui.horizontal(|ui| {
                    for (t, label) in [
                        (Tab::Mixer, "MIXER"),
                        (Tab::Io, "INPUTS & OUTPUTS"),
                        (Tab::Matrix, "AUDIO MATRIX"),
                        (Tab::Midi, "MIDI ROUTING"),
                        (Tab::Immersive, "IMMERSIVE"),
                        (Tab::Settings, "CLOCK & PRESETS"),
                    ] {
                        let selected = self.tab == t;
                        if toggle_pill(ui, label, selected, ACCENT_BLUE, Vec2::new(134.0, 26.0), true)
                            .clicked()
                        {
                            self.tab = t;
                        }
                    }
                });
            });

        // Bottom Status Bar
        TopBottomPanel::bottom("status_bar")
            .frame(egui::Frame::NONE.fill(BG_PANEL).inner_margin(egui::Margin::symmetric(12, 4)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some((msg, is_err)) = &shared.last_message {
                        ui.label(
                            RichText::new(msg)
                                .size(11.0)
                                .color(if *is_err { ACCENT_RED } else { ACCENT_GREEN }),
                        );
                    } else if let Some(err) = &shared.usb_error {
                        ui.label(RichText::new(err).size(11.0).color(ACCENT_AMBER));
                    } else {
                        ui.label(
                            RichText::new("Double-click any fader or knob to reset | Hold Shift for fine adjustment")
                                .size(10.5)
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
                            RichText::new("AudioFuse 16Rig USB Controller Unavailable")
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
                                 sudo install -m644 /opt/audiofuse/70-af16rig-control.rules /etc/udev/rules.d/ && sudo udevadm control --reload",
                            )
                            .monospace()
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Launch Offline Mock Demo").clicked() {
                                self.pending_confirm = None;
                                self.settings_state.initialized_from_snap = false;
                                self.backend.send(BackendCmd::SwitchMode { mock: true });
                            }
                            if ui.button("Open ALSA Clock & Settings").clicked() {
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
                            snap,
                            shared.meters.as_ref(),
                            &self.backend,
                            writes,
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
                        );
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Midi => {
                    if let Some(snap) = &shared.snapshot {
                        views::midi::show(ui, snap, &self.backend, writes);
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
                        );
                    } else {
                        ui.centered_and_justified(|ui| ui.spinner());
                    }
                }
                Tab::Settings => {
                    views::settings::show(
                        ui,
                        &mut self.settings_state,
                        shared.snapshot.as_ref(),
                        shared.alsa.as_ref(),
                        shared.alsa_error.as_deref(),
                        &self.backend,
                        writes,
                        &mut self.pending_confirm,
                    );
                }
            }
        });

        // Confirmation Modal Dialog (48V, Preset Load/Save, ALSA Clock Switch)
        if let Some(confirm) = self.pending_confirm.clone() {
            egui::Window::new(&confirm.title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(RichText::new(&confirm.body).color(TEXT_PRIMARY));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new("Confirm").strong().color(Color32::WHITE))
                            .clicked()
                        {
                            self.backend.send(confirm.command.clone());
                            self.pending_confirm = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.pending_confirm = None;
                        }
                    });
                });
        }
    }
}

fn main() -> eframe::Result<()> {
    let args = Args::parse();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AudioFuse 16Rig Control Center — Linux")
            .with_app_id("af16rig-gui")
            .with_icon(Arc::new(icon::app_icon()))
            .with_inner_size([1340.0, 820.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "AudioFuse 16Rig Control Center",
        options,
        Box::new(|cc| Ok(Box::new(Af16RigApp::new(cc, args)))),
    )
}

//! Audio Routing Matrix view: 60 destinations x 72 sources (including CueL/CueR), sequential fill, JSON plan I/O.

use std::fs;

use af16rig_proto::DeviceSnapshot;
use af16rig_sys::routing::{self, RoutePlan};
use egui::{ComboBox, Grid, RichText, ScrollArea, Ui};

use crate::backend::{BackendCmd, BackendHandle};
use crate::views::PendingConfirm;
use crate::theme::{panel_frame, ACCENT_AMBER, ACCENT_BLUE, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY};

pub struct MatrixViewState {
    pub active_group: usize,
    pub plan_path: String,
    pub status_note: Option<String>,
}

impl Default for MatrixViewState {
    fn default() -> Self {
        Self {
            active_group: 0,
            plan_path: "/opt/audiofuse/af16rig-routes.json".into(),
            status_note: None,
        }
    }
}

/// Asks before changing several routes at once. Returns the number of changes.
fn confirm_routes(
    pending: &mut Option<PendingConfirm>,
    current: &RoutePlan,
    desired: &RoutePlan,
) -> usize {
    const SHOWN: usize = 12;
    let changes: Vec<(String, String)> = current.diff(desired).0.into_iter().collect();
    if changes.is_empty() {
        return 0;
    }
    let mut body = String::from("This changes live audio routing:\n");
    for (dest, source) in changes.iter().take(SHOWN) {
        let old = current.0.get(dest).map_or("Unknown", String::as_str);
        body += &format!("\n{}: {old} → {source}", routing::display_label(dest));
    }
    if changes.len() > SHOWN {
        body += &format!("\n… and {} more", changes.len() - SHOWN);
    }
    let n = changes.len();
    *pending = Some(PendingConfirm {
        title: format!("Change {n} route{}?", if n == 1 { "" } else { "s" }),
        body,
        command: BackendCmd::Routes(changes),
    });
    n
}

fn read_current_routes(snap: &DeviceSnapshot) -> RoutePlan {
    let mut plan = RoutePlan::default();
    let mut cue_l = 0u64;
    let mut cue_r = 0u64;
    if snap.get("CueModeEnabled", 0).unwrap_or(0.0) != 0.0 {
        for i in 0..60u16 {
            if snap.get("CueSelectionL", i).unwrap_or(0.0) != 0.0 {
                cue_l |= 1u64 << i;
            }
            if snap.get("CueSelectionR", i).unwrap_or(0.0) != 0.0 {
                cue_r |= 1u64 << i;
            }
        }
    }
    for &dest in &routing::DESTS {
        let Some(idx) = routing::dest_index(dest) else {
            continue;
        };
        let raw = snap.get("OutputSourceSelection", idx).unwrap_or(0.0) as u16;
        if let Ok(src) = routing::decode_route(idx, raw, cue_l, cue_r) {
            plan.0.insert(dest.to_string(), src.to_string());
        }
    }
    plan
}

pub fn show(
    ui: &mut Ui,
    view: &mut MatrixViewState,
    snap: &DeviceSnapshot,
    backend: &BackendHandle,
    writes: bool,
    pending_confirm: &mut Option<PendingConfirm>,
) {
    let current = read_current_routes(snap);

    ui.horizontal(|ui| {
        for (i, (label, _, count)) in routing::DEST_GROUPS.iter().enumerate() {
            ui.selectable_value(
                &mut view.active_group,
                i,
                format!("{label} ({count})"),
            );
        }
    });

    ui.add_space(4.0);

    // JSON Plan Import/Export bar
    panel_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Plan JSON:").color(TEXT_SECONDARY));
            ui.add(egui::TextEdit::singleline(&mut view.plan_path).desired_width(280.0));
            if ui.button("Export Plan").clicked() {
                match current.to_json().and_then(|j| {
                    fs::write(&view.plan_path, format!("{j}\n")).map_err(|e| e.to_string())
                }) {
                    Ok(()) => {
                        view.status_note = Some(format!(
                            "Exported {} routes to {}",
                            current.0.len(),
                            view.plan_path
                        ))
                    }
                    Err(e) => view.status_note = Some(format!("Export failed: {e}")),
                }
            }
            if ui
                .add_enabled(writes, egui::Button::new("Import & Apply"))
                .clicked()
            {
                match fs::read_to_string(&view.plan_path)
                    .map_err(|e| e.to_string())
                    .and_then(|s| RoutePlan::from_json(&s))
                {
                    Ok(desired) => {
                        let n = confirm_routes(pending_confirm, &current, &desired);
                        view.status_note = (n == 0).then(|| "Plan matches the current routes".into());
                    }
                    Err(e) => view.status_note = Some(format!("Import failed: {e}")),
                }
            }
            if let Some(note) = &view.status_note {
                ui.label(RichText::new(note).size(11.0).color(ACCENT_AMBER));
            }
        });
    });

    ui.add_space(6.0);

    let (group_name, start, count) = routing::DEST_GROUPS[view.active_group];
    panel_frame().show(ui, |ui| {
        ui.label(
            RichText::new(format!("AUDIO ROUTING — {group_name} ({count} destinations)"))
                .strong()
                .color(ACCENT_BLUE),
        );
        ui.add_space(4.0);

        ScrollArea::vertical().id_salt("matrix_rows").show(ui, |ui| {
            Grid::new("routing_grid")
                .num_columns(4)
                .striped(true)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Destination").strong().color(TEXT_SECONDARY));
                    ui.label(RichText::new("Firmware Idx").strong().color(TEXT_DIM));
                    ui.label(RichText::new("Routed Source").strong().color(TEXT_SECONDARY));
                    ui.label(RichText::new("Quick Fill").strong().color(TEXT_SECONDARY));
                    ui.end_row();

                    for row in 0..count {
                        let dest = routing::DESTS[start + row];
                        let fw_idx = routing::dest_index(dest).unwrap_or(0);
                        let cur_src = current
                            .0
                            .get(dest)
                            .map(String::as_str)
                            .unwrap_or("Unknown");

                        ui.label(
                            RichText::new(routing::display_label(dest))
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(RichText::new(format!("#{fw_idx}")).monospace().color(TEXT_DIM));

                        let selected_label = if cur_src == "Off" {
                            RichText::new("Off").color(TEXT_DIM)
                        } else {
                            RichText::new(cur_src).color(TEXT_PRIMARY)
                        };
                        ComboBox::from_id_salt(("route_dest", dest))
                            .width(160.0)
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                if ui
                                    .add_enabled(
                                        writes,
                                        egui::SelectableLabel::new(
                                            cur_src == "Off",
                                            RichText::new("Off (Disconnected)").color(TEXT_DIM),
                                        ),
                                    )
                                    .clicked()
                                {
                                    backend.send(BackendCmd::Route {
                                        dest: dest.into(),
                                        source: "Off".into(),
                                    });
                                }
                                ui.separator();
                                for &(sg_name, sg_start, sg_len) in &routing::SOURCE_GROUPS {
                                    ui.label(
                                        RichText::new(sg_name)
                                            .size(10.0)
                                            .strong()
                                            .color(ACCENT_BLUE),
                                    );
                                    for &src in &routing::SOURCES[sg_start..sg_start + sg_len] {
                                        if ui
                                            .add_enabled(
                                                writes,
                                                egui::SelectableLabel::new(cur_src == src, src),
                                            )
                                            .clicked()
                                        {
                                            backend.send(BackendCmd::Route {
                                                dest: dest.into(),
                                                source: src.into(),
                                            });
                                        }
                                    }
                                }
                            });

                        let rem = count - row;
                        let can_fill = writes
                            && rem > 1
                            && routing::SOURCES
                                .iter()
                                .position(|&s| s == cur_src)
                                .is_some_and(|si| si + rem <= routing::SOURCES.len());
                        if ui
                            .add_enabled(
                                can_fill,
                                egui::Button::new(format!("Fill ↓ ({rem})")),
                            )
                            .clicked()
                        {
                            let mut tmp = RoutePlan::default();
                            if tmp.fill_sequential(dest, cur_src, rem).is_ok() {
                                confirm_routes(pending_confirm, &current, &tmp);
                            }
                        }

                        ui.end_row();
                    }
                });
        });
    });
}

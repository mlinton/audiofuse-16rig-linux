//! Optional system tray icon. A click closes or reopens the window; the app keeps running meanwhile.
//! The window is really closed and recreated, because Wayland does not let an app hide one.

use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::MenuItem;

use crate::applog;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Request {
    Open,
    Quit,
}

/// The open window, or None while the app only sits in the tray.
pub type Window = Arc<Mutex<Option<egui::Context>>>;

pub struct Icon {
    window: Window,
    requests: mpsc::Sender<Request>,
}

impl Icon {
    fn toggle(&self) {
        match &*self.window.lock().unwrap() {
            Some(ctx) => close(ctx),
            None => {
                let _ = self.requests.send(Request::Open);
            }
        }
    }
}

fn close(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    ctx.request_repaint();
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        "af16rig-gui".into()
    }
    fn title(&self) -> String {
        "16Rig".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let icon = crate::icon::app_icon();
        let data = icon.rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        vec![ksni::Icon { width: icon.width as i32, height: icon.height as i32, data }]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.toggle();
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem { label: "Open or close the window".into(), activate: Box::new(|t: &mut Self| t.toggle()), ..Default::default() }.into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.requests.send(Request::Quit);
                    if let Some(ctx) = &*t.window.lock().unwrap() {
                        close(ctx);
                    }
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct Tray {
    pub window: Window,
    requests: mpsc::Sender<Request>,
    icon: Option<Handle<Icon>>,
}

impl Tray {
    /// Also shows the icon if it was on last time.
    pub fn new() -> (Self, mpsc::Receiver<Request>) {
        let (requests, received) = mpsc::channel();
        let mut tray = Self { window: Window::default(), requests, icon: None };
        if std::fs::read_to_string(config_path()).is_ok_and(|c| c.contains("\"tray\":true")) {
            tray.show(true);
        }
        (tray, received)
    }

    pub fn shown(&self) -> bool {
        self.icon.as_ref().is_some_and(|i| !i.is_closed())
    }

    fn show(&mut self, on: bool) {
        if let Some(icon) = self.icon.take() {
            icon.shutdown().wait();
        }
        if on {
            match (Icon { window: self.window.clone(), requests: self.requests.clone() }).spawn() {
                Ok(handle) => self.icon = Some(handle),
                Err(e) => applog::error(format!("Tray icon: {e}")),
            }
        }
    }

    /// Shows or removes the icon and remembers the choice.
    pub fn set(&mut self, on: bool) {
        self.show(on);
        let path = config_path();
        let text = serde_json::json!({ "tray": self.shown() }).to_string();
        let saved = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, text));
        if let Err(e) = saved {
            applog::error(format!("Saving {}: {e}", path.display()));
        }
    }
}

fn config_path() -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".config");
    std::env::var_os("XDG_CONFIG_HOME").map_or_else(home, PathBuf::from).join("af16rig/gui.json")
}

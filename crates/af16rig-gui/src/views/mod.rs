pub mod immersive;
pub mod io;
pub mod matrix;
pub mod midi;
pub mod mixer;
pub mod settings;

use crate::backend::BackendCmd;

/// Confirmation actions that must prompt the user before firing (per safety guidelines).
#[derive(Clone, Debug)]
pub struct PendingConfirm {
    pub title: String,
    pub body: String,
    pub command: BackendCmd,
}

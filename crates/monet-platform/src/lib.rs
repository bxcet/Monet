//! Windows integration: everything Monet asks the system about, apart from drawing and media.
//!
//! Provider rules are in `docs/architecture.md`.

pub mod apps;
pub mod bluetooth;
pub mod brightness;
pub mod clipboard;
pub mod dialog;
pub mod files;
pub mod icons;
pub mod image;
pub mod network;
pub mod notifications;
pub mod session;
pub mod stats;
pub mod thumbnail;
pub mod transfer;
pub mod tray;
pub mod usage;
pub mod windows_list;

/// Called from any thread when a provider's snapshot changed.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Premultiplied BGRA pixels, top-down, `width * 4` bytes per row.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

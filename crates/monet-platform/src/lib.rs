//! Windows integration: everything Monet asks the system about, apart from drawing and media.
//!
//! Provider rules are in `docs/architecture.md`.

pub mod apps;
pub mod archive;
pub mod bluetooth;
pub mod brightness;
pub mod clipboard;
pub mod compare;
pub mod desktop;
pub mod dialog;
pub mod equaliser;
pub mod fileops;
pub mod files;
pub mod folders;
pub mod ground;
pub mod icons;
pub mod identity;
pub mod image;
pub mod listing;
pub mod lists;
pub mod network;
pub mod notifications;
pub mod places;
pub mod processes;
pub mod props;
pub mod rest;
pub mod run;
pub mod screen;
pub mod services;
pub mod session;
pub mod shellmenu;
pub mod space;
pub mod stats;
pub mod subject;
pub mod talk;
pub mod thumbnail;
pub mod transfer;
pub mod tray;
pub mod uninstall;
mod unzip;
pub mod usage;
pub mod video;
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

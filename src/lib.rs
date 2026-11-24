//! GPU Pulse: every number an NVIDIA GPU gives on Linux, live, charted
//! and explained, and the settings that change it.
pub mod archive;
pub mod boot;
pub mod cuda;
pub mod events;
pub mod helper;
pub mod live;
pub mod model;
pub mod prefs;
pub mod probe;
pub mod tune;
pub mod ui;

pub use prefs::SOURCE;
pub use ui::App;

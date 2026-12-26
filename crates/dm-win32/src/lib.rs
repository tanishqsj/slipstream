//! Windows 11 platform integration layer.
//!
//! All calls that touch the disk, registry, COM, or shell run off the GPUI UI thread
//! unless explicitly documented as UI-thread-bound (taskbar button updates, DWM attributes).

pub mod animation;
pub mod autostart;
pub mod backdrop;
pub mod drives;
pub mod file_dialog;
pub mod job;
pub mod look_watch;
pub mod protocol;
pub mod sleep_lock;
pub mod taskbar;
pub mod toast;

pub use animation::system_animations_enabled;
pub use autostart::{is_autostart_enabled, remove_autostart, set_autostart};
pub use backdrop::{ActiveMaterial, BackdropController, clear_lens, set_lens};
pub use drives::{free_space_bytes, list_drives};
pub use file_dialog::pick_torrent_file;
pub use job::JobObject;
pub use look_watch::LookWatcher;
pub use protocol::{
    are_torrent_handlers_registered, register_torrent_handlers, unregister_torrent_handlers,
};
pub use sleep_lock::SleepLock;
pub use taskbar::{TaskbarState, set_taskbar_progress};
pub use toast::show_toast;

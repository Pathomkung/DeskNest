#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod blur_effect;
mod desktop;
mod dropzone;
mod edit;
mod engine;
mod files;
mod glass;
mod groups;
mod i18n;
mod paint;
mod popup;
mod preferences;
mod prefs_ui;
mod scene;
mod session;
mod settings;
mod shortcut;
mod tiles;
mod tray;
mod update;
mod view;
mod watch;
mod window;

fn main() {
    use windows::{
        core::{w, HSTRING},
        Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
    };
    if let Err(message) = window::run() {
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(message),
                w!("DeskNest"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

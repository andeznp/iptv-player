// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod player;

use eframe::egui;

fn main() {
    // With no console window, a crash would otherwise leave no trace.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write_crash_log(&format!("panic: {info}"));
        default_hook(info);
    }));

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("IPTV Player")
            .with_app_id("IPTVPlayer")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([800.0, 480.0])
            .with_icon(std::sync::Arc::new(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")).unwrap_or_default(),
            )),
        // Window size/position live next to the settings.
        persistence_path: Some(app::settings::data_dir().join("window.ron")),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("IPTV Player", options, Box::new(|cc| Ok(Box::new(app::App::new(cc))))) {
        let msg = if cfg!(target_os = "macos") {
            format!("IPTV Player could not start: {e}")
        } else {
            format!("IPTV Player could not start: {e}\n\nIt needs OpenGL 2 or newer. Updating the graphics driver usually fixes this.")
        };
        write_crash_log(&msg);
        show_error(&msg);
        std::process::exit(1);
    }
}

fn write_crash_log(text: &str) {
    use std::io::Write;
    let dir = app::settings::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
        let _ = writeln!(f, "[{}] {text}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

#[cfg(windows)]
fn show_error(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("IPTV Player"));
    // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}

#[cfg(target_os = "macos")]
fn show_error(text: &str) {
    eprintln!("{text}");
    // Opened from Finder there is no terminal, so show a dialog.
    let quoted = text.replace('\\', "\\\\").replace('"', "\\\"");
    let _ = std::process::Command::new("osascript")
        .args(["-e", &format!("display alert \"IPTV Player\" message \"{quoted}\" as critical")])
        .status();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn show_error(text: &str) {
    eprintln!("{text}");
}

//! trio-app: a native window for a Trio room (egui on the GPU, no browser).
//!
//!   trio-app <room-dir>     the room in that folder
//!   trio-app                the current folder if it is a room; else the setup guide on a first
//!                           run, the room open last time, or the home screen (see home.rs)
//!   trio-app --home         your rooms, and any folder to open as one
//!   trio-app --welcome      the setup guide again
//!
//! It is a client of the room's local server, like the web page: it finds the port in
//! `<room>/.trio/server.json`, and starts `trio open <room> --no-browser` when nothing answers.
#![windows_subsystem = "windows"]

mod app;
mod chat;
#[cfg(test)]
mod crawl;
#[cfg(feature = "dictation")]
mod dictate;
mod effects;
mod glyph;
mod home;
mod map;
mod model;
mod net;
mod paint;
mod panel;
mod speech;
#[path = "../../src/sys.rs"]
mod sys;
// The server's own room-identity code, so both sides hash a room path alike.
#[path = "../../src/roomid.rs"]
mod roomid;
mod theme;

use eframe::egui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let prefs = home::trio_home().map(|h| home::Prefs::load(&h)).unwrap_or_default();
    let cwd = std::env::current_dir().ok();
    let launch = home::decide(&args, cwd.as_deref(), &prefs);
    // A named room attaches before the window opens, as it always has; the rest start in the shell.
    let client = match &launch {
        home::Launch::Room(room) => {
            let room = room.canonicalize().unwrap_or_else(|_| room.clone());
            match net::attach(&room) {
                Ok(c) => Some(c),
                Err(e) => {
                    fail(&e);
                    return;
                }
            }
        }
        _ => None,
    };
    let [w, h] = prefs
        .window_size
        .map(|[w, h]| [w.clamp(420.0, 2560.0), h.clamp(360.0, 1600.0)])
        .unwrap_or([1180.0, 780.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Trio")
            .with_app_id("trio")
            .with_inner_size([w, h])
            .with_min_inner_size([420.0, 360.0])
            .with_icon(glyph::icon(64)),
        ..Default::default()
    };
    // Repaints happen only on input, a change from the server, or a running animation.
    let r = eframe::run_native(
        "trio",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            net::set_ui(&cc.egui_ctx);
            Ok(match client {
                Some(client) => Box::new(app::TrioApp::new(&cc.egui_ctx, client)) as Box<dyn eframe::App>,
                None => Box::new(home::Shell::new(launch)),
            })
        }),
    );
    if let Err(e) = r {
        fail(&e.to_string());
    }
}

/// A window-subsystem app has no console: show the error in a message box.
fn fail(msg: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (text, title) = (wide(msg), wide("Trio"));
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(windows))]
    eprintln!("trio-app: {msg}");
}

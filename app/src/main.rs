//! trio-app: lightweight native WebView shell (`wry` + `tao`) hosting Trio's unified `web/dist` UI.
//!
//!   trio-app <room-dir>     open that room
//!   trio-app                current folder if a room; else Setup on first run, last room, or Home
//!   trio-app --home         your rooms and folder picker
//!   trio-app --welcome      the setup guide again
#![windows_subsystem = "windows"]

mod bridge;
#[cfg(feature = "dictation")]
#[allow(dead_code)]
mod dictate;
mod home;
mod net;
#[path = "../../src/roomid.rs"]
mod roomid;
#[allow(dead_code)]
mod speech;
#[path = "../../src/sys.rs"]
mod sys;

use bridge::APP_ORIGIN;
use rust_embed::RustEmbed;
use std::borrow::Cow;
use std::sync::Arc;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::http::{header, Response};
use wry::WebViewBuilder;

#[derive(RustEmbed)]
#[folder = "../web/dist"]
#[allow_missing = true]
struct WebAssets;

enum UserEvent {
    IpcReply { id: u64, payload: String },
    Navigate(String),
}

const INIT_SCRIPT: &str = r#"
(() => {
  let nextId = 1;
  const pending = new Map();
  window.__trioNativeResolve = (id, res) => {
    const entry = pending.get(id);
    if (!entry) return;
    pending.delete(id);
    if (res && res.ok === 'true') entry.resolve(res.data);
    else entry.reject(new Error((res && res.error) || 'native bridge error'));
  };
  window.__TRIO_NATIVE__ = {
    invoke(req) {
      return new Promise((resolve, reject) => {
        const id = nextId++;
        pending.set(id, { resolve, reject });
        window.ipc.postMessage(JSON.stringify({ id, req }));
      });
    },
  };
})();
"#;

#[derive(serde::Deserialize)]
struct IpcEnvelope {
    id: u64,
    req: bridge::BridgeRequest,
}

fn serve_asset(uri_path: &str) -> Response<Cow<'static, [u8]>> {
    let trimmed = uri_path.trim_start_matches('/');
    let key = if trimmed.is_empty() { "index.html" } else { trimmed };
    let (bytes, mime_name) = if let Some(file) = WebAssets::get(key) {
        (file.data, key)
    } else if let Some(file) = WebAssets::get("index.html") {
        (file.data, "index.html")
    } else {
        return Response::builder()
            .status(404)
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Cow::Borrowed(b"missing embedded web/dist" as &[u8]))
            .unwrap();
    };
    let mime = mime_guess::from_path(mime_name).first_or_octet_stream();
    Response::builder()
        .status(200)
        .header(header::CONTENT_TYPE, mime.as_ref())
        .body(bytes)
        .unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home_dir = home::trio_home();
    let prefs = home_dir
        .as_deref()
        .map(home::Prefs::load)
        .unwrap_or_default();
    let cwd = std::env::current_dir().ok();
    let launch = Arc::new(home::decide(&args, cwd.as_deref(), &prefs));

    let [w, h] = prefs
        .window_size
        .map(|[w, h]| [w.clamp(420.0, 2560.0), h.clamp(360.0, 1600.0)])
        .unwrap_or([1180.0, 780.0]);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = match WindowBuilder::new()
        .with_title("Trio")
        .with_inner_size(LogicalSize::new(w as f64, h as f64))
        .with_min_inner_size(LogicalSize::new(360.0, 360.0))
        .build(&event_loop)
    {
        Ok(win) => win,
        Err(e) => {
            fail(&format!("could not create window: {e}"));
            return;
        }
    };

    let start_url = match launch.as_ref() {
        home::Launch::Home => format!("{APP_ORIGIN}#home"),
        home::Launch::Guide | home::Launch::AddAgents(_) => format!("{APP_ORIGIN}#setup"),
        home::Launch::Room(_) | home::Launch::Last(_) => format!("{APP_ORIGIN}#home"),
    };

    let ipc_proxy = proxy.clone();
    let ipc_launch = Arc::clone(&launch);
    let webview = match WebViewBuilder::new()
        .with_url(&start_url)
        .with_initialization_script(INIT_SCRIPT)
        .with_custom_protocol("trio".into(), |_id, req| serve_asset(req.uri().path()))
        .with_ipc_handler(move |msg| {
            let Ok(env) = serde_json::from_str::<IpcEnvelope>(msg.body()) else {
                return;
            };
            let proxy = ipc_proxy.clone();
            let launch = Arc::clone(&ipc_launch);
            std::thread::spawn(move || {
                let res = bridge::handle(env.req, &launch);
                let payload = serde_json::to_string(&res)
                    .unwrap_or_else(|e| format!(r#"{{"ok":"false","error":"{e}"}}"#));
                let _ = proxy.send_event(UserEvent::IpcReply { id: env.id, payload });
            });
        })
        .build(&window)
    {
        Ok(wv) => wv,
        Err(e) => {
            fail(&format!("could not initialize WebView: {e}"));
            return;
        }
    };

    // If launched directly into a room, attach/start it asynchronously and navigate once ready.
    if let home::Launch::Room(dir) | home::Launch::Last(dir) = launch.as_ref().clone() {
        let nav_proxy = proxy.clone();
        std::thread::spawn(move || {
            if let Ok(prepared) = home::prepare(dir)
                && let Ok(url) = net::attach_or_start(&prepared)
            {
                let _ = nav_proxy.send_event(UserEvent::Navigate(url));
            }
        });
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::IpcReply { id, payload }) => {
                let js = format!("window.__trioNativeResolve({id}, {payload});");
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(UserEvent::Navigate(url)) => {
                let _ = webview.load_url(&url);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if let Some(home_dir) = home::trio_home() {
                    let scale = window.scale_factor();
                    let size = window.inner_size().to_logical::<f32>(scale);
                    if size.width >= 320.0 && size.height >= 240.0 {
                        let mut prefs = home::Prefs::load(&home_dir);
                        prefs.window_size = Some([size.width, size.height]);
                        let _ = prefs.save(&home_dir);
                    }
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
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
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("trio-app: {msg}");
}

//! Strongly-typed IPC bridge between the native `wry` WebView host and `web/`.
//!
//! `render_ts_bindings()` programmatically generates `web/src/native-bridge.ts`, and
//! `ts_bindings_in_sync` enforces zero drift in CI.

use crate::home::{self, Agent, Catalogs, FoundAgent, Harness, Launch, Prefs};
use crate::net;
use crate::roomid::display;
use std::path::PathBuf;

/// The custom-protocol URL serving embedded `web/dist` for Setup and Home.
/// WebView2 on Windows maps custom schemes `trio://localhost/...` to `http://trio.localhost/...`.
#[cfg(windows)]
pub const APP_ORIGIN: &str = "http://trio.localhost/";
#[cfg(not(windows))]
pub const APP_ORIGIN: &str = "trio://localhost/";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RoomEntry {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LaunchState {
    pub mode: String,
    pub dir: Option<String>,
    pub rooms: Vec<RoomEntry>,
    pub found_agents: Vec<FoundAgent>,
    pub models: Catalogs,
    pub harnesses: Vec<Harness>,
    pub prefs: Prefs,
    pub has_picker: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RoomTarget {
    pub url: String,
    pub dir: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DictationInfo {
    pub available: bool,
    pub active: bool,
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum BridgeRequest {
    GetLaunchState,
    PickFolder { start: Option<String> },
    OpenRoom { dir: String },
    BindAgent { room: String, agent: Box<Agent> },
    CompleteSetup { dir: String },
    OpenHome,
    OpenExternal { url: String },
    DictationStatus,
    DictationToggle,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "ok", rename_all = "camelCase")]
pub enum BridgeResult {
    #[serde(rename = "true")]
    Ok { data: serde_json::Value },
    #[serde(rename = "false")]
    Err { error: String },
}

impl BridgeResult {
    pub fn ok<T: serde::Serialize>(val: T) -> Self {
        match serde_json::to_value(val) {
            Ok(data) => Self::Ok { data },
            Err(e) => Self::Err { error: e.to_string() },
        }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self::Err { error: msg.into() }
    }
}

pub fn handle(req: BridgeRequest, initial: &Launch) -> BridgeResult {
    match req {
        BridgeRequest::GetLaunchState => {
            let home_dir = home::trio_home();
            let prefs = home_dir
                .as_deref()
                .map(Prefs::load)
                .unwrap_or_default();
            let rooms = home_dir
                .as_deref()
                .map(home::known_rooms)
                .unwrap_or_default()
                .into_iter()
                .map(|p| RoomEntry {
                    name: p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| display(&p)),
                    path: display(&p),
                })
                .collect();
            let (mode, dir) = match initial {
                Launch::Guide => ("setup".into(), None),
                Launch::AddAgents(d) => ("setup".into(), Some(display(d))),
                Launch::Home => ("home".into(), None),
                Launch::Room(d) | Launch::Last(d) => ("room".into(), Some(display(d))),
            };
            BridgeResult::ok(LaunchState {
                mode,
                dir,
                rooms,
                found_agents: home::find_agents(),
                models: home::load_models(),
                harnesses: home::load_harnesses(),
                prefs,
                has_picker: cfg!(any(windows, target_os = "macos")),
            })
        }
        BridgeRequest::PickFolder { start } => {
            let picked = home::pick_folder(start.as_deref().unwrap_or(""));
            BridgeResult::ok(picked)
        }
        BridgeRequest::OpenRoom { dir } => match open_room_inner(&dir, false) {
            Ok(target) => BridgeResult::ok(target),
            Err(e) => BridgeResult::err(e),
        },
        BridgeRequest::CompleteSetup { dir } => match open_room_inner(&dir, true) {
            Ok(target) => BridgeResult::ok(target),
            Err(e) => BridgeResult::err(e),
        },
        BridgeRequest::BindAgent { room, agent } => {
            let Some(room_dir) = home::parse_dir(&room) else {
                return BridgeResult::err("enter a project folder first");
            };
            let room_dir = match home::prepare(room_dir) {
                Ok(d) => d,
                Err(e) => return BridgeResult::err(e),
            };
            if agent.handle.trim().is_empty() {
                return BridgeResult::err("agent handle is required");
            }
            let args = home::bind_args(&room_dir, &agent);
            match home::run_trio(&args) {
                Ok(out) => BridgeResult::ok(serde_json::json!({
                    "room": display(&room_dir),
                    "output": out,
                })),
                Err(e) => BridgeResult::err(e),
            }
        }
        BridgeRequest::OpenHome => BridgeResult::ok(serde_json::json!({
            "url": format!("{APP_ORIGIN}#home"),
        })),
        BridgeRequest::OpenExternal { url } => {
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return BridgeResult::err("only http/https URLs may be opened");
            }
            match open_url_os(&url) {
                Ok(()) => BridgeResult::ok(serde_json::json!({ "opened": true })),
                Err(e) => BridgeResult::err(e),
            }
        }
        BridgeRequest::DictationStatus => BridgeResult::ok(DictationInfo {
            available: cfg!(feature = "dictation"),
            active: false,
        }),
        BridgeRequest::DictationToggle => {
            #[cfg(feature = "dictation")]
            {
                BridgeResult::ok(DictationInfo {
                    available: true,
                    active: false,
                })
            }
            #[cfg(not(feature = "dictation"))]
            {
                BridgeResult::err("dictation is not compiled into this build")
            }
        }
    }
}

fn open_room_inner(raw: &str, mark_onboarded: bool) -> Result<RoomTarget, String> {
    let parsed: PathBuf = home::parse_dir(raw).ok_or_else(|| "enter a project folder".to_string())?;
    let dir = home::prepare(parsed)?;
    let url = net::attach_or_start(&dir)?;
    if let Some(home_dir) = home::trio_home() {
        let mut prefs = Prefs::load(&home_dir);
        if mark_onboarded {
            prefs.onboarded = true;
        }
        prefs.last_room = Some(dir.clone());
        let _ = prefs.save(&home_dir);
    }
    Ok(RoomTarget {
        url,
        dir: display(&dir),
    })
}

/// Open an external http/https URL with the OS default handler (no shell interpolation).
fn open_url_os(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let to_wide = |s: &str| {
            OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        let op = to_wide("open");
        let target = to_wide(url);
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc as isize) <= 32 {
            return Err("could not open browser".into());
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        crate::sys::command("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        crate::sys::command("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Deterministically emits `web/src/native-bridge.ts`.
#[cfg(test)]
pub fn render_ts_bindings() -> String {
    r#"// Generated by app/src/bridge.rs (ts_bindings_in_sync). Do not edit by hand.

export interface ModelInfo {
  id: string;
  label: string;
  resolves_to?: string | null;
  efforts: string[];
  effort_in_id: boolean;
}

export interface Prefs {
  onboarded: boolean;
  last_room?: string | null;
  window_size?: [number, number] | null;
}

export interface RoomEntry {
  name: string;
  path: string;
}

export interface Harness {
  name: string;
  label: string;
  attach: boolean;
  model?: string | null;
  wake: boolean;
  agent: boolean;
}

export interface FoundAgent {
  name: string;
  label: string;
  agent: boolean;
  state: string;
  detail: string;
  fix?: string | null;
  harness?: string | null;
  acp?: string | null;
  model?: string | null;
  env: string[];
  usage?: string | null;
}

export interface AgentInput {
  handle: string;
  harness: string;
  model: string;
  effort: string;
  wake: string;
  acp: string;
  env: string[];
  session: string;
  roles: string;
}

export interface LaunchState {
  mode: 'setup' | 'home' | 'room';
  dir?: string | null;
  rooms: RoomEntry[];
  found_agents: FoundAgent[];
  models: Record<string, ModelInfo[]>;
  harnesses: Harness[];
  prefs: Prefs;
  has_picker: boolean;
}

export interface RoomTarget {
  url: string;
  dir: string;
}

export interface DictationInfo {
  available: boolean;
  active: boolean;
}

type NativeHost = {
  invoke: <T>(req: Record<string, unknown>) => Promise<T>;
};

declare global {
  interface Window {
    __TRIO_NATIVE__?: NativeHost;
  }
}

export const isNative = (): boolean =>
  typeof window !== 'undefined' && typeof window.__TRIO_NATIVE__?.invoke === 'function';

function invoke<T>(req: Record<string, unknown>): Promise<T> {
  if (!window.__TRIO_NATIVE__) {
    return Promise.reject(new Error('not running inside the Trio desktop window'));
  }
  return window.__TRIO_NATIVE__.invoke<T>(req);
}

export const nativeBridge = {
  getLaunchState: (): Promise<LaunchState> => invoke({ cmd: 'getLaunchState' }),
  pickFolder: (start?: string): Promise<string | null> => invoke({ cmd: 'pickFolder', start: start ?? null }),
  openRoom: (dir: string): Promise<RoomTarget> => invoke({ cmd: 'openRoom', dir }),
  bindAgent: (room: string, agent: AgentInput): Promise<{ room: string; output: string }> =>
    invoke({ cmd: 'bindAgent', room, agent }),
  completeSetup: (dir: string): Promise<RoomTarget> => invoke({ cmd: 'completeSetup', dir }),
  openHome: (): Promise<{ url: string }> => invoke({ cmd: 'openHome' }),
  openExternal: (url: string): Promise<{ opened: boolean }> => invoke({ cmd: 'openExternal', url }),
  dictationStatus: (): Promise<DictationInfo> => invoke({ cmd: 'dictationStatus' }),
  dictationToggle: (): Promise<DictationInfo> => invoke({ cmd: 'dictationToggle' }),
};
"#
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ts_bindings_in_sync() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("web")
            .join("src")
            .join("native-bridge.ts");
        let expected = render_ts_bindings();
        if std::env::var_os("TRIO_WRITE_BINDINGS").is_some() {
            std::fs::write(&path, &expected).unwrap();
            return;
        }
        let actual = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(
            actual, expected,
            "web/src/native-bridge.ts is out of sync with app/src/bridge.rs; run with TRIO_WRITE_BINDINGS=1"
        );
    }

    #[test]
    fn rejects_non_http_external_urls() {
        let res = handle(
            BridgeRequest::OpenExternal {
                url: "file:///etc/passwd".into(),
            },
            &Launch::Home,
        );
        let json = serde_json::to_value(res).unwrap();
        assert_eq!(json["ok"], "false");
    }
}

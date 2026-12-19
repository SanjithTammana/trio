//! The home screen and the first-run guide, for a window started without a room.
//!
//! First run walks through three short steps (welcome, a project folder, connecting agents) and
//! can be skipped at any point. `~/.trio/app.json` (under `TRIO_HOME` when set) remembers that the
//! guide was seen and which room was open last; later launches open that room again.
//! `trio-app --home` shows your rooms and `trio-app --welcome` the guide, and the room window's
//! switcher offers both.
//!
//! The guide never edits Claude Code or Codex configuration: like `trio setup`, it shows the
//! steps and copies them, because both ask you to review hooks before they run.

use crate::app::TrioApp;
use crate::net::{self, Client};
use crate::roomid::display;
use crate::theme::{self, Tokens};
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Stroke, UiBuilder};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const REPO: &str = "https://github.com/SanjithTammana/trio";

// ---------------------------------------------------------------- remembered state

/// What the window remembers between launches, in `<trio home>/app.json`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    /// The first-run guide was completed or skipped.
    #[serde(default)]
    pub onboarded: bool,
    /// The room the window last opened from the home screen or the guide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_room: Option<PathBuf>,
    /// Last logical window size `[width, height]`, restored clamped to safe bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
}

impl Prefs {
    /// Missing or unreadable means a first run.
    pub fn load(home: &Path) -> Self {
        std::fs::read(home.join("app.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(home)?;
        crate::sys::write_atomic(&home.join("app.json"), &serde_json::to_vec_pretty(self).unwrap_or_default())
    }
}

/// `~/.trio`, or `TRIO_HOME` when set (as the server and hooks resolve it).
pub fn trio_home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("TRIO_HOME") {
        return Some(PathBuf::from(h));
    }
    // Under test, never the user's own room list (see src/paths.rs default_trio_home).
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("trio-test-home-{}", std::process::id())));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".trio"))
}

pub fn is_room(dir: &Path) -> bool {
    dir.join(".trio").join("room.toml").is_file()
}

/// Rooms the server knows: `rooms.txt` plus the login list in `autostart.txt` (a trailing
/// ` @<port>` dropped), existing rooms only, each once.
pub fn known_rooms(home: &Path) -> Vec<PathBuf> {
    let key = |p: &Path| {
        let s = display(&p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for file in ["rooms.txt", "autostart.txt"] {
        let Ok(text) = std::fs::read_to_string(home.join(file)) else { continue };
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let p = PathBuf::from(line.rsplit_once(" @").map(|(d, _)| d.trim()).unwrap_or(line));
            if is_room(&p) && !seen.contains(&key(&p)) {
                seen.push(key(&p));
                out.push(p);
            }
        }
    }
    out
}

/// How a launch begins.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    /// A room named on the command line, or the current folder when it is a room (as before).
    Room(PathBuf),
    /// The room open last time, opened inside the window (the home screen if that fails).
    Last(PathBuf),
    Home,
    Guide,
    /// The guide's agents step for a room that is already open (`--agents <room>`).
    AddAgents(PathBuf),
}

/// `trio-app [<room-dir> | --home | --welcome]`. With nothing given: the current folder if it is
/// a room, else the guide on a first run, else the last room, else the home screen.
pub fn decide(args: &[String], cwd: Option<&Path>, prefs: &Prefs) -> Launch {
    match args.first().map(String::as_str) {
        Some("--home") => return Launch::Home,
        Some("--welcome") => return Launch::Guide,
        Some("--agents") => return args.get(1).map_or(Launch::Home, |d| Launch::AddAgents(PathBuf::from(d))),
        Some(dir) => return Launch::Room(PathBuf::from(dir)),
        None => {}
    }
    if let Some(cwd) = cwd.filter(|c| is_room(c)) {
        return Launch::Room(cwd.to_path_buf());
    }
    if !prefs.onboarded {
        return Launch::Guide;
    }
    match &prefs.last_room {
        Some(r) if is_room(r) => Launch::Last(r.clone()),
        _ => Launch::Home,
    }
}

/// Open another window of this app: `--home`, `--welcome` or `--agents <room>`.
pub fn spawn_window(args: &[String]) -> Result<(), String> {
    crate::effects::outside(
        &format!("window {}", args.join(" ")),
        || {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            crate::sys::command(exe).args(args).spawn().map(|_| ()).map_err(|e| e.to_string())
        },
        || Ok(()),
    )
}

/// Codex's two hook groups for this installation's `trio`, ready to merge into hooks.json.
pub fn codex_hooks(trio: &Path) -> String {
    let p = display(trio);
    let hook = |event: &str| {
        let unix = if p.contains(' ') { format!("'{}' hook codex {event}", p.replace('\'', r"'\''")) } else { format!("{p} hook codex {event}") };
        serde_json::json!([{ "hooks": [{
            "type": "command",
            "command": unix,
            "commandWindows": format!("cmd.exe /d /c call \"{p}\" hook codex {event}"),
            "timeout": 15
        }]}])
    };
    let v = serde_json::json!({ "hooks": { "UserPromptSubmit": hook("prompt"), "Stop": hook("stop") } });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// An agent as the guide's form describes it.
pub struct Agent {
    pub handle: String,
    pub harness: String,
    pub model: String,
    pub effort: String,
    /// The `command` harness: the CLI line to run.
    pub wake: String,
    /// The `acp` harness: an ACP registry id or the agent's command.
    pub acp: String,
    /// `NAME=value` the ACP agent is started with (a local model's provider file).
    pub env: Vec<String>,
    pub session: String,
    pub roles: String,
}

/// The `trio bind` arguments for an agent, run by the form and shown beside it.
pub fn bind_args(room: &Path, a: &Agent) -> Vec<String> {
    let mut v = vec!["bind".to_string(), display(room), a.handle.trim().to_ascii_lowercase(), "--harness".into(), a.harness.clone()];
    let mut opt = |flag: &str, val: &str| {
        if !val.trim().is_empty() {
            v.push(flag.into());
            v.push(val.trim().into());
        }
    };
    opt("--model", &a.model);
    opt("--effort", &a.effort);
    opt("--wake", &a.wake);
    opt("--agent", &a.acp);
    for e in &a.env {
        opt("--env", e);
    }
    opt("--session", &a.session);
    let roles: Vec<String> = a.roles.split(',').map(|r| r.trim().to_ascii_lowercase()).filter(|r| !r.is_empty()).collect();
    opt("--roles", &roles.join(","));
    v
}

fn shell_line(args: &[String]) -> String {
    let q = |s: &String| {
        if s.is_empty() || s.contains([' ', '"', '\'', '\\']) {
            let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{escaped}\"")
        } else {
            s.clone()
        }
    };
    std::iter::once("trio".to_string()).chain(args.iter().map(q)).collect::<Vec<_>>().join(" ")
}

/// Make `dir` a room the way `trio open` does: create the folder, then `trio init` if needed.
fn prepare(dir: PathBuf) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", display(&dir)))?;
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", display(&dir)))?;
    if !is_room(&dir) {
        run_trio(&["init".to_string(), display(&dir)])?;
    }
    Ok(dir)
}

fn run_trio(args: &[String]) -> Result<String, String> {
    let ran = crate::effects::outside(&format!("trio {}", args.join(" ")), || Some(net::trio_command().args(args).output()), || None);
    let Some(out) = ran else { return Err("not run while the controls are being tested".into()) };
    let out = out.map_err(|e| format!("could not run trio: {e}"))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if out.status.success() {
        Ok(text(&out.stdout))
    } else {
        let err = text(&out.stderr);
        Err(err.strip_prefix("trio: ").map(str::to_string).unwrap_or(err))
    }
}

/// A folder typed or picked: `~` expanded, surrounding quotes dropped.
fn parse_dir(text: &str) -> Option<PathBuf> {
    let t = text.trim().trim_matches('"').trim();
    if t.is_empty() {
        return None;
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    match (t.strip_prefix("~/").or_else(|| t.strip_prefix("~\\")), home) {
        (Some(rest), Some(h)) => Some(h.join(rest)),
        _ if t == "~" => std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from),
        _ => Some(PathBuf::from(t)),
    }
}

fn pick_folder(start: &str) -> Option<String> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        crate::effects::outside(
            "folder dialog",
            || {
                let mut d = rfd::FileDialog::new().set_title("Choose a project folder");
                if let Some(p) = parse_dir(start).filter(|p| p.is_dir()) {
                    d = d.set_directory(p);
                }
                d.pick_folder().map(|p| display(&p))
            },
            || None,
        )
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = start;
        None
    }
}

const HAS_PICKER: bool = cfg!(any(windows, target_os = "macos"));

// ---------------------------------------------------------------- the window

type Slot<T> = Arc<Mutex<Option<T>>>;

fn slot<T>() -> Slot<T> {
    Arc::new(Mutex::new(None))
}

fn take<T>(s: &Slot<T>) -> Option<T> {
    s.lock().expect("slot").take()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Welcome,
    Folder,
    Agents,
}

enum Stage {
    Home,
    Opening { room: PathBuf, done: Slot<Result<Client, String>> },
    Room(Box<TrioApp>),
}

struct AgentForm {
    handle: String,
    harness: String,
    model: String,
    effort: String,
    wake: String,
    acp: String,
    /// The environment a found agent needs, and the agent command it was found for: kept only
    /// while the Agent field still names that command.
    env: (String, Vec<String>),
    session: String,
    roles: String,
    harnesses: Option<Vec<Harness>>,
    loading: Option<Slot<Vec<Harness>>>,
    /// The agent CLIs on this computer (`trio doctor --json`), found with nothing to configure.
    found: Option<Vec<FoundAgent>>,
    finding: Option<Slot<Vec<FoundAgent>>>,
    /// Model catalogs (`trio models --json`) for clickable model and effort pickers.
    models: Option<crate::model::Catalogs>,
    loading_models: Option<Slot<crate::model::Catalogs>>,
    running: Option<(String, Slot<Result<String, String>>)>,
    log: Vec<(bool, String)>,
}

/// The window when it starts without a room: home, guide, then the room itself in place.
pub struct Shell {
    stage: Stage,
    store: Option<PathBuf>,
    prefs: Prefs,
    step: Option<Step>,
    rooms: Vec<PathBuf>,
    path: String,
    error: Option<String>,
    preparing: Option<Slot<Result<PathBuf, String>>>,
    /// The room made in the guide's folder step.
    room: Option<PathBuf>,
    agent: AgentForm,
    copied: Option<(String, f64)>,
    /// Why the Claude usage setup could not be copied, if it could not.
    status_line: Option<String>,
    dark: Option<bool>,
    titled: bool,
    /// Opened to add agents to a room already open elsewhere: the guide is that one step, and
    /// finishing closes this window instead of opening the room a second time.
    only_agents: bool,
    /// Last logical window size observed during rendering, saved on exit.
    last_size: Option<[f32; 2]>,
}

impl Shell {
    pub fn new(launch: Launch) -> Self {
        let store = trio_home();
        let prefs = store.as_deref().map(Prefs::load).unwrap_or_default();
        let rooms = store.as_deref().map(known_rooms).unwrap_or_default();
        let mut shell = Self {
            stage: Stage::Home,
            store,
            prefs,
            step: None,
            rooms,
            path: String::new(),
            error: None,
            preparing: None,
            room: None,
            agent: AgentForm {
                handle: String::new(),
                harness: "claude".into(),
                model: String::new(),
                effort: String::new(),
                wake: String::new(),
                acp: String::new(),
                env: (String::new(), Vec::new()),
                session: String::new(),
                roles: "build, review".into(),
                harnesses: None,
                loading: None,
                found: None,
                finding: None,
                models: None,
                loading_models: None,
                running: None,
                log: Vec::new(),
            },
            copied: None,
            status_line: None,
            dark: None,
            titled: false,
            only_agents: false,
            last_size: None,
        };
        match launch {
            Launch::Guide => shell.step = Some(Step::Welcome),
            Launch::AddAgents(room) => {
                shell.room = Some(room.canonicalize().unwrap_or(room));
                shell.step = Some(Step::Agents);
                shell.only_agents = true;
            }
            Launch::Last(room) | Launch::Room(room) => shell.open(room),
            Launch::Home => {}
        }
        shell
    }

    fn save(&mut self) {
        if let Some(home) = &self.store {
            let _ = self.prefs.save(home);
        }
    }

    /// Leave the guide (finished or skipped): it does not come back on its own.
    fn finish_guide(&mut self) {
        self.step = None;
        if !self.prefs.onboarded {
            self.prefs.onboarded = true;
            self.save();
        }
    }

    fn open(&mut self, room: PathBuf) {
        let done = slot();
        let (r, d) = (room.clone(), done.clone());
        net::background(move || prepare(r).and_then(|r| net::attach(&r)), move |res| *d.lock().expect("slot") = Some(res));
        self.error = None;
        self.stage = Stage::Opening { room, done };
    }

    fn copy(&mut self, ctx: &egui::Context, key: &str, text: String) {
        ctx.copy_text(text);
        self.copied = Some((key.to_string(), ctx.input(|i| i.time)));
    }

    fn copied(&self, ctx: &egui::Context, key: &str) -> bool {
        let now = ctx.input(|i| i.time);
        match &self.copied {
            Some((k, at)) if k == key && now - at < 1.6 => {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                true
            }
            _ => false,
        }
    }
}

impl Shell {
    /// Past loading, for the control crawler: a room it opened has its first snapshot.
    #[cfg(test)]
    pub fn loaded(&self) -> bool {
        match &self.stage {
            Stage::Room(app) => app.loaded(),
            Stage::Opening { .. } => false,
            _ => true,
        }
    }

    /// Every error the window is showing now (for the control crawler).
    #[cfg(test)]
    pub fn shown_errors(&self) -> Vec<String> {
        let mut out: Vec<String> = self.error.iter().cloned().collect();
        out.extend(self.agent.log.iter().filter(|(ok, _)| !ok).map(|(_, m)| m.clone()));
        if let Stage::Room(app) = &self.stage {
            out.extend(app.shown_errors());
        }
        out
    }
}

impl eframe::App for Shell {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !cfg!(test)
            && let Some(sz) = self.last_size
            && self.prefs.window_size != Some(sz)
        {
            self.prefs.window_size = Some(sz);
            self.save();
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Stage::Opening { room, done } = &self.stage
            && let Some(res) = take(done)
        {
            match res {
                Ok(client) => {
                    let canon = room.canonicalize().unwrap_or_else(|_| room.clone());
                    self.prefs.last_room = Some(PathBuf::from(display(&canon)));
                    self.save();
                    self.stage = Stage::Room(Box::new(TrioApp::new(ctx, client)));
                }
                Err(e) => {
                    self.error = Some(e);
                    self.stage = Stage::Home;
                    self.titled = false;
                }
            }
        }
        if let Stage::Room(app) = &mut self.stage {
            app.logic(ctx, frame);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let sz = ui.max_rect().size();
        if sz.x >= 420.0 && sz.y >= 360.0 {
            self.last_size = Some([sz.x.round(), sz.y.round()]);
        }
        if let Stage::Room(app) = &mut self.stage {
            app.ui(ui, frame);
            return;
        }
        let ctx = ui.ctx().clone();
        let dark = ctx.global_style().visuals.dark_mode;
        let t = theme::tokens(&ctx);
        if self.dark != Some(dark) {
            theme::apply(&ctx, &t);
            self.dark = Some(dark);
        }
        if !self.titled {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title("Trio".into()));
            self.titled = true;
        }
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, t.bg);
        if let Stage::Opening { room, .. } = &self.stage {
            let name = room.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| display(room));
            crate::paint::centered(ui.painter(), full, &format!("Opening {name}\u{2026}"), theme::sans(15.0), t.ink2);
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
            return;
        }
        let w = (full.width() * 0.72).clamp(320.0, 860.0).min((full.width() - 32.0).max(200.0));
        let col = Rect::from_min_max(pos2(full.center().x - w / 2.0, full.top()), pos2(full.center().x + w / 2.0, full.bottom()));
        let mut child = ui.new_child(UiBuilder::new().max_rect(col).id_salt("home"));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(w);
            ui.spacing_mut().button_padding = vec2(14.0, 7.0);
            ui.add_space(if full.height() > 760.0 { 44.0 } else { 18.0 });
            match self.step {
                Some(step) => self.guide(ui, &t, step),
                None => self.home(ui, &t),
            }
            ui.add_space(32.0);
        });
    }
}

// ---------------------------------------------------------------- pieces

fn title(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(theme::bold(26.0)).color(t.ink));
    ui.add_space(10.0);
}

fn heading(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(theme::bold(15.0)).color(t.ink));
    ui.add_space(6.0);
}

fn body(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).size(13.5).color(t.ink2));
    ui.add_space(8.0);
}

fn note(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(color));
}

fn primary(ui: &mut egui::Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).size(13.5).color(if enabled { t.bg } else { t.ink3 }))
        .fill(if enabled { t.ink } else { t.sunk })
        .corner_radius(6.0)
        .min_size(vec2(0.0, 34.0));
    ui.add_enabled(enabled, b)
}

fn secondary(ui: &mut egui::Ui, t: &Tokens, text: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).size(13.5).color(t.ink)).fill(t.surface).stroke(Stroke::new(1.0, t.line2)).corner_radius(6.0).min_size(vec2(0.0, 34.0));
    ui.add(b)
}

fn quiet(ui: &mut egui::Ui, t: &Tokens, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).size(12.5).color(t.ink3)).frame(false))
}

/// A text field named `name` for screen readers (its visible label is painted beside it).
fn field(ui: &mut egui::Ui, t: &Tokens, name: &str, text: &mut String, hint: &str, width: f32, mono: bool) -> egui::Response {
    let frame = egui::Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.line2)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 7));
    let font = if mono { theme::mono(12.5) } else { theme::sans(13.5) };
    let resp = ui.add(egui::TextEdit::singleline(text).hint_text(hint).font(font).frame(frame).desired_width(width));
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::text_edit(true, text.as_str(), text.as_str(), hint);
        info.label = Some(name.to_string());
        info
    });
    resp
}

fn row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        add(ui);
    });
}

impl Shell {
    /// The folder field with Choose…, shared by home and the guide. Returns true on Enter.
    fn folder_input(&mut self, ui: &mut egui::Ui, t: &Tokens) -> bool {
        let mut enter = false;
        row(ui, |ui| {
            if HAS_PICKER && secondary(ui, t, "Choose folder\u{2026}").clicked()
                && let Some(p) = pick_folder(&self.path)
            {
                self.path = p;
                self.error = None;
            }
            let w = ui.available_width();
            let hint = if cfg!(windows) { r"or type a path, like C:\code\my-app" } else { "or type a path, like ~/code/my-app" };
            let r = field(ui, t, "Project folder", &mut self.path, hint, w, true);
            if r.changed() {
                self.error = None;
            }
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        ui.add_space(6.0);
        if let Some(dir) = parse_dir(&self.path) {
            let (color, text) = if is_room(&dir) {
                (t.ink3, "Already a room: it opens as it is.")
            } else if dir.is_dir() {
                (t.ink3, "Trio adds a .trio folder here for the room's chat and settings.")
            } else {
                (t.ink3, "This folder does not exist yet; Trio will create it.")
            };
            note(ui, color, text);
        }
        enter
    }

    fn error_line(&self, ui: &mut egui::Ui, t: &Tokens) {
        if let Some(e) = &self.error {
            ui.add_space(6.0);
            note(ui, t.accent, e);
        }
    }

    fn room_list(&mut self, ui: &mut egui::Ui, t: &Tokens) -> Option<PathBuf> {
        let mut picked = None;
        for r in &self.rooms {
            let name = r.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| display(r));
            let text = RichText::new(format!("{name}\n{}", display(r))).size(12.5).color(t.ink);
            let b = egui::Button::new(text).fill(t.surface).stroke(Stroke::new(1.0, t.line)).corner_radius(6.0).min_size(vec2(ui.available_width(), 40.0));
            if ui.add(b).clicked() {
                picked = Some(r.clone());
            }
            ui.add_space(6.0);
        }
        picked
    }

    fn home(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        title(ui, t, "Trio");
        body(ui, t, "A group chat for you and your coding agents, kept next to your code. Each project folder is a room.");
        ui.add_space(12.0);
        if !self.rooms.is_empty() {
            heading(ui, t, "Your rooms");
            if let Some(r) = self.room_list(ui, t) {
                self.open(r);
                return;
            }
            ui.add_space(14.0);
        }
        heading(ui, t, if self.rooms.is_empty() { "Open a project folder" } else { "Open another folder" });
        body(ui, t, "Any folder works: it becomes a room the first time you open it.");
        let enter = self.folder_input(ui, t);
        ui.add_space(10.0);
        let dir = parse_dir(&self.path);
        if (primary(ui, t, "Open", dir.is_some()).clicked() || enter)
            && let Some(dir) = dir
        {
            self.open(dir);
            return;
        }
        self.error_line(ui, t);
        ui.add_space(28.0);
        row(ui, |ui| {
            if quiet(ui, t, "Setup guide").clicked() {
                self.step = Some(Step::Welcome);
            }
            ui.hyperlink_to(RichText::new("Documentation").size(12.5).color(t.ink3), REPO);
        });
    }

    fn guide(&mut self, ui: &mut egui::Ui, t: &Tokens, step: Step) {
        // Skip, top right, on every step.
        let (n, of) = match step {
            Step::Welcome => (0, 2),
            Step::Folder => (1, 2),
            Step::Agents => (2, 2),
        };
        let mut skip = false;
        ui.horizontal(|ui| {
            if n > 0 && !self.only_agents {
                ui.label(RichText::new(format!("STEP {n} OF {of}")).font(theme::mono(11.0)).color(t.ink3));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.only_agents { "Close" } else { "Skip setup" };
                skip = quiet(ui, t, label).on_hover_text("You can open this guide again from the home screen or the room menu").clicked();
            });
        });
        ui.add_space(12.0);
        if skip && self.only_agents {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if skip {
            self.finish_guide();
            // The agents step comes after a room exists: skipping it lands in that room.
            if let Some(room) = self.room.clone() {
                self.open(room);
            }
            return;
        }
        match step {
            Step::Welcome => self.welcome(ui, t),
            Step::Folder => self.folder(ui, t),
            Step::Agents => self.agents(ui, t),
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        title(ui, t, "Welcome to Trio");
        body(ui, t, "Trio is a group chat for you and your coding agents (Claude Code, Codex, Antigravity or any CLI), kept as a plain file next to your code, with a map of the work in flight.");
        body(ui, t, "Each project folder is a room. Agents join it from wherever you already run them, or Trio wakes them when you @mention them.");
        ui.add_space(4.0);
        body(ui, t, "Two short steps: pick a project folder, then connect the agents you use. Both can wait.");
        ui.add_space(16.0);
        row(ui, |ui| {
            if primary(ui, t, "Get started", true).clicked() {
                self.step = Some(Step::Folder);
            }
            if secondary(ui, t, "Skip for now").clicked() {
                self.finish_guide();
            }
        });
    }

    fn folder(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        if let Some(p) = &self.preparing
            && let Some(res) = take(p)
        {
            self.preparing = None;
            match res {
                Ok(room) => {
                    self.room = Some(room);
                    self.step = Some(Step::Agents);
                    // The app draws only on input: ask for the frame that shows the next step.
                    ui.ctx().request_repaint();
                    return;
                }
                Err(e) => self.error = Some(e),
            }
        }
        title(ui, t, "Pick a project folder");
        body(ui, t, "It becomes a room. Trio keeps the chat in a .trio folder inside it and follows the folder's git repo, its GitHub pull requests and any *-posts.md files.");
        ui.add_space(6.0);
        let enter = self.folder_input(ui, t);
        if !self.rooms.is_empty() {
            ui.add_space(16.0);
            heading(ui, t, "Or one of your rooms");
            if let Some(r) = self.room_list(ui, t) {
                self.path = display(&r);
                self.error = None;
            }
        }
        self.error_line(ui, t);
        ui.add_space(18.0);
        let busy = self.preparing.is_some();
        let dir = parse_dir(&self.path);
        row(ui, |ui| {
            if secondary(ui, t, "Back").clicked() && !busy {
                self.step = Some(Step::Welcome);
            }
            let label = if busy { "Preparing the room\u{2026}" } else { "Continue" };
            if (primary(ui, t, label, dir.is_some() && !busy).clicked() || (enter && !busy))
                && let Some(dir) = dir
            {
                let done = slot();
                let d = done.clone();
                net::background(move || prepare(dir), move |r| *d.lock().expect("slot") = Some(r));
                self.preparing = Some(done);
                self.error = None;
            }
        });
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    fn agents(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        let Some(room) = self.room.clone() else {
            self.step = Some(Step::Folder);
            return;
        };
        let a = &mut self.agent;
        if a.harnesses.is_none() && a.loading.is_none() {
            let done = slot();
            let d = done.clone();
            net::background(load_harnesses, move |h| *d.lock().expect("slot") = Some(h));
            a.loading = Some(done);
        }
        if a.found.is_none() && a.finding.is_none() {
            let done = slot();
            let d = done.clone();
            net::background(find_agents, move |f| *d.lock().expect("slot") = Some(f));
            a.finding = Some(done);
        }
        if a.models.is_none() && a.loading_models.is_none() {
            let done = slot();
            let d = done.clone();
            net::background(load_models, move |m| *d.lock().expect("slot") = Some(m));
            a.loading_models = Some(done);
        }
        if let Some(m) = &a.loading_models
            && let Some(models) = take(m)
        {
            a.models = Some(models);
            a.loading_models = None;
        }
        if let Some(f) = &a.finding
            && let Some(found) = take(f)
        {
            a.found = Some(found);
            a.finding = None;
        }
        if a.loading.is_some() || a.finding.is_some() || a.loading_models.is_some() {
            // Poll until the agent list arrives; nothing else would draw it.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        if let Some(l) = &a.loading
            && let Some(h) = take(l)
        {
            a.harnesses = Some(h);
            a.loading = None;
        }
        if let Some((handle, s)) = &a.running
            && let Some(res) = take(s)
        {
            match res {
                Ok(out) => {
                    if self.only_agents {
                        a.log.push((true, format!("Saved @{handle} to room.toml (restart room to activate in live roster).")));
                    } else {
                        a.log.push((true, format!("Added @{handle}.")));
                    }
                    // Warnings `trio bind` prints (an ACP agent with no read-only mode) are shown too.
                    for w in out.lines().filter_map(|l| l.strip_prefix("warning: ")) {
                        a.log.push((false, format!("@{handle}: {w}")));
                    }
                }
                Err(e) => a.log.push((false, format!("@{handle}: {e}"))),
            }
            a.running = None;
        }
        let harnesses = a.harnesses.clone().unwrap_or_else(fallback_harnesses);
        let current = harnesses.iter().find(|h| h.name == a.harness).cloned().unwrap_or_else(|| harnesses[0].clone());

        title(ui, t, "Add agents");
        body(ui, t, "An agent is a handle you @mention, the CLI it runs on, and the roles it takes. When it is mentioned, Trio runs it on that CLI and posts its reply. Any CLI works: pick a preset, any ACP agent (Gemini CLI, Qwen Code, OpenCode, Goose, Copilot\u{2026}), or your own command.");
        ui.add_space(10.0);

        // One click fills the form for an agent CLI already installed and signed in here.
        let mut pick: Option<FoundAgent> = None;
        match &a.found {
            None => body(ui, t, "Looking for agent CLIs on this computer\u{2026}"),
            Some(found) if found.is_empty() => {}
            Some(found) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
                    ui.label(RichText::new("On this computer:").size(13.0).color(t.ink2));
                    for f in found {
                        // Ready (signed in) or found (an ACP agent or a local model, checked when it is added).
                        let ready = f.state == "ready" || f.state == "found";
                        let usage = f.usage.as_deref().map(|u| format!(" Usage: {u}.")).unwrap_or_default();
                        let hover = if ready { format!("{}: {}.{usage} Click to fill in the form below.", f.label, f.detail) } else { format!("{}: {}", f.label, f.fix.clone().unwrap_or_else(|| f.detail.clone())) };
                        let r = ui.add_enabled(ready, egui::Button::new(RichText::new(&f.label).size(13.0)).corner_radius(13.0)).on_hover_text(&hover).on_disabled_hover_text(&hover);
                        if r.clicked() {
                            pick = Some(f.clone());
                        }
                    }
                });
                ui.add_space(10.0);
            }
        }
        if let Some(f) = pick {
            a.harness = f.harness.clone().unwrap_or_else(|| f.name.clone());
            a.handle = if f.name == "antigravity" { "agy".into() } else { f.name.clone() };
            a.acp = f.acp.clone().unwrap_or_default();
            a.env = (a.acp.clone(), f.env.clone());
            // A local model names its model; anything else starts from the harness default.
            a.model = f.model.clone().unwrap_or_default();
            a.effort.clear();
            return;
        }

        let running = a.running.is_some();
        let label_w = 92.0;
        let field_w = (ui.available_width() - label_w).max(160.0);
        let line = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(label_w, 34.0), egui::Sense::hover());
                ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, label, theme::sans(13.0), t.ink2);
                add(ui);
            });
            ui.add_space(8.0);
        };
        // Text under the fields, wrapping within their column.
        let indent = |ui: &mut egui::Ui, color: Color32, text: &str| {
            let at = ui.cursor().min + vec2(label_w, 0.0);
            let rect = Rect::from_min_size(at, vec2((ui.available_width() - label_w).max(120.0), f32::INFINITY));
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap());
            });
            ui.add_space(4.0);
        };
        let mut harness = a.harness.clone();
        line(ui, "Runs on", &mut |ui| {
            egui::ComboBox::from_id_salt("harness").selected_text(RichText::new(&current.label).size(13.5)).width(field_w.min(420.0)).show_ui(ui, |ui| {
                for h in &harnesses {
                    let label = if h.wake { "Your own command".to_string() } else { h.label.clone() };
                    ui.selectable_value(&mut harness, h.name.clone(), label);
                }
            })
            // The "Runs on" beside it is painted text: a screen reader needs the name on the box.
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Runs on"));
        });
        if harness != a.harness {
            let named_after_one = a.handle.is_empty() || harnesses.iter().any(|h| h.name == a.handle);
            if named_after_one {
                a.handle = if harnesses.iter().any(|h| h.name == harness && !h.wake && !h.agent) { harness.clone() } else { String::new() };
            }
            a.model.clear();
            a.effort.clear();
            a.harness = harness;
            return;
        }
        line(ui, "Handle", &mut |ui| {
            let hint = if current.wake {
                "a name you will @mention, like local"
            } else if current.agent {
                "the agent's id, or a name you will @mention"
            } else {
                current.name.as_str()
            };
            field(ui, t, "Handle", &mut a.handle, hint, field_w.min(420.0), false);
        });
        if current.wake {
            line(ui, "Command", &mut |ui| {
                field(ui, t, "Command", &mut a.wake, "my-agent --print {prompt}", field_w, true);
            });
            indent(ui, t.ink3, "Run as an argument list, never a shell line. {prompt} is the turn's prompt (left out, it goes in on stdin), {session} the session below, {out} a reply file. The reply is stdout or {out}.");
            ui.add_space(6.0);
            line(ui, "Session", &mut |ui| {
                field(ui, t, "Session", &mut a.session, "only if the command uses {session}", field_w.min(420.0), false);
            });
        } else {
            if current.agent {
                line(ui, "Agent", &mut |ui| {
                    field(ui, t, "Agent", &mut a.acp, "gemini, qwen-code, opencode, \u{2026}", field_w, true);
                });
                indent(ui, t.ink3, "An id from the ACP registry (agentclientprotocol.com) or the agent's own command, like opencode acp. npx agents need Node.js; downloaded ones must be installed. Sign in to the agent once in a terminal first.");
                ui.add_space(6.0);
            }
            let catalog = a
                .models
                .as_ref()
                .and_then(|c| c.get(&current.name))
                .cloned()
                .unwrap_or_default();
            if !catalog.is_empty() {
                line(ui, "Model", &mut |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        let is_default = a.model.trim().is_empty();
                        if ui
                            .selectable_label(is_default, RichText::new("Default").size(12.5))
                            .clicked()
                        {
                            a.model.clear();
                            a.effort.clear();
                        }
                        for m in catalog.iter().take(8) {
                            let label = if m.label.is_empty() { m.id.as_str() } else { m.label.as_str() };
                            let selected = a.model.trim() == m.id
                                || (m.effort_in_id && a.model.trim().starts_with(&format!("{}-", m.id)));
                            if ui
                                .selectable_label(selected, RichText::new(label).size(12.5))
                                .clicked()
                            {
                                a.model = m.id.clone();
                                if m.effort_in_id {
                                    a.effort.clear();
                                }
                            }
                        }
                    });
                });
                let hint = current.model.clone().map(|m| format!("{m} (or custom id)")).unwrap_or_else(|| "or type custom model id".into());
                line(ui, "", &mut |ui| {
                    field(ui, t, "Model", &mut a.model, &hint, field_w.min(420.0), false);
                });
            } else {
                line(ui, "Model", &mut |ui| {
                    let hint = current.model.clone().map(|m| format!("{m} (default)")).unwrap_or_else(|| "default".into());
                    field(ui, t, "Model", &mut a.model, &hint, field_w.min(420.0), false);
                });
            }

            let selected_info = if a.model.trim().is_empty() {
                current
                    .model
                    .as_deref()
                    .and_then(|d| crate::model::find_model(&catalog, d))
                    .map(|i| &catalog[i])
            } else {
                crate::model::find_model(&catalog, a.model.trim()).map(|i| &catalog[i])
            };
            let effort_in_id = selected_info.is_some_and(|m| m.effort_in_id);
            let efforts: Vec<String> = selected_info
                .filter(|m| !m.efforts.is_empty())
                .map(|m| m.efforts.clone())
                .unwrap_or_else(|| match current.name.as_str() {
                    "claude" => vec!["low".into(), "medium".into(), "high".into()],
                    "codex" => vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                    _ => Vec::new(),
                });
            if !efforts.is_empty() {
                let base_id = selected_info.map(|m| m.id.clone()).unwrap_or_else(|| a.model.trim().to_string());
                line(ui, "Effort", &mut |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        let is_default = if effort_in_id {
                            a.model.trim().is_empty() || a.model.trim() == base_id
                        } else {
                            a.effort.trim().is_empty()
                        };
                        if ui
                            .selectable_label(is_default, RichText::new("Default").size(12.5))
                            .clicked()
                        {
                            if effort_in_id && !base_id.is_empty() {
                                a.model = base_id.clone();
                            }
                            a.effort.clear();
                        }
                        for e in &efforts {
                            let with_effort = format!("{base_id}-{e}");
                            let selected = if effort_in_id {
                                !base_id.is_empty() && a.model.trim() == with_effort
                            } else {
                                a.effort.trim() == e
                            };
                            if ui
                                .selectable_label(selected, RichText::new(e).size(12.5))
                                .clicked()
                            {
                                if effort_in_id && !base_id.is_empty() {
                                    a.model = with_effort;
                                    a.effort.clear();
                                } else {
                                    a.effort = e.clone();
                                }
                            }
                        }
                    });
                });
            }
        }
        line(ui, "Roles", &mut |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let mut current_roles: Vec<String> = a
                    .roles
                    .split(',')
                    .map(|r| r.trim().to_ascii_lowercase())
                    .filter(|r| !r.is_empty())
                    .collect();
                for preset in ["build", "review", "research", "docs"] {
                    let active = current_roles.iter().any(|r| r == preset);
                    if ui
                        .selectable_label(active, RichText::new(preset).size(12.5))
                        .clicked()
                    {
                        if active {
                            current_roles.retain(|r| r != preset);
                        } else {
                            current_roles.push(preset.to_string());
                        }
                        a.roles = current_roles.join(", ");
                    }
                }
            });
        });
        line(ui, "", &mut |ui| {
            field(ui, t, "Roles", &mut a.roles, "build, review", field_w.min(420.0), false);
        });
        let acp_id = a.acp.trim();
        let acp_id = (current.agent && !acp_id.is_empty() && acp_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| acp_id.to_ascii_lowercase());
        let form = Agent {
            handle: match (a.handle.trim().is_empty(), current.wake || current.agent) {
                (false, _) => a.handle.trim().to_ascii_lowercase(),
                (true, false) => current.name.clone(),
                (true, true) => acp_id.unwrap_or_default(),
            },
            harness: current.name.clone(),
            model: a.model.trim().to_string(),
            effort: if current.wake { String::new() } else { a.effort.trim().to_string() },
            wake: if current.wake { a.wake.trim().to_string() } else { String::new() },
            acp: if current.agent { a.acp.trim().to_string() } else { String::new() },
            env: if current.agent && a.env.0 == a.acp { a.env.1.clone() } else { Vec::new() },
            session: a.session.trim().to_string(),
            roles: a.roles.clone(),
        };
        let ready = !form.handle.is_empty() && (!current.wake || !form.wake.is_empty()) && (!current.agent || !form.acp.is_empty());
        let args = bind_args(&room, &form);
        let mut add = false;
        ui.horizontal(|ui| {
            ui.add_space(label_w);
            ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
            add = primary(ui, t, if running { "Adding\u{2026}" } else { "Add agent" }, ready && !running).clicked();
            ui.hyperlink_to(RichText::new("About harnesses and roles").size(12.5).color(t.ink3), format!("{REPO}/blob/main/docs/agents.md"));
        });
        if add {
            let done = slot();
            let (d, argv) = (done.clone(), args.clone());
            net::background(move || run_trio(&argv), move |r| *d.lock().expect("slot") = Some(r));
            a.running = Some((form.handle.clone(), done));
        }
        ui.add_space(8.0);
        if running {
            indent(ui, t.ink3, "Starting the agent's session on its CLI; this can take a minute.");
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        for (ok, msg) in &a.log {
            indent(ui, if *ok { t.ink2 } else { t.accent }, msg);
        }
        indent(ui, t.ink3, &format!("Same as: {}", shell_line(&args)));

        // Sessions you already run, for the CLIs that have hooks.
        let attach: Vec<&str> = harnesses.iter().filter(|h| h.attach).map(|h| h.label.as_str()).collect();
        if !attach.is_empty() {
            ui.add_space(18.0);
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.line));
            ui.add_space(18.0);
            heading(ui, t, &format!("Already working in {}?", attach.join(" or ")));
            body(ui, t, "A session you already have can join the room instead: install Trio's hooks once, then type trio in that session. Its replies post to the room and room messages reach it.");
            let ctx = ui.ctx().clone();
            let (c1, c2, c3) = (self.copied(&ctx, "plugin"), self.copied(&ctx, "codex"), self.copied(&ctx, "status"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(16.0, 6.0);
                if harnesses.iter().any(|h| h.name == "claude" && h.attach) {
                    if quiet(ui, t, if c1 { "Copied" } else { "Copy the Claude Code plugin commands" }).on_hover_text("/plugin marketplace add SanjithTammana/trio\n/plugin install trio@trio").clicked() {
                        self.copy(&ctx, "plugin", "/plugin marketplace add SanjithTammana/trio\n/plugin install trio@trio".into());
                    }
                    // Trio never edits Claude Code's settings: Claude Code does, from this one line.
                    if quiet(ui, t, if c3 { "Copied: paste it into Claude Code" } else { "Copy the Claude usage setup" })
                        .on_hover_text("A /statusline line for Claude Code: it sets Trio as its status line, keeping yours, so rooms see your 5-hour and weekly limits.")
                        .clicked()
                    {
                        match run_trio(&["statusline".to_string(), "setup".to_string()]) {
                            Ok(text) => {
                                let line = text.lines().rev().find(|l| l.starts_with("/statusline")).unwrap_or_default().to_string();
                                self.copy(&ctx, "status", line);
                                self.status_line = None;
                            }
                            Err(e) => self.status_line = Some(e),
                        }
                    }
                }
                if harnesses.iter().any(|h| h.name == "codex" && h.attach)
                    && quiet(ui, t, if c2 { "Copied" } else { "Copy the Codex hooks" }).on_hover_text("Merge into ~/.codex/hooks.json, then review under Settings > Hooks").clicked()
                {
                    self.copy(&ctx, "codex", codex_hooks(&absolute_trio()));
                }
            });
            if let Some(e) = &self.status_line {
                indent(ui, t.accent, e);
            }
        }
        ui.add_space(26.0);
        let running = self.agent.running.is_some();
        row(ui, |ui| {
            if self.only_agents {
                // The room is open in its own window, which shows each agent as it joins.
                if primary(ui, t, "Done", !running).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                return;
            }
            if secondary(ui, t, "Back").clicked() && !running {
                self.step = Some(Step::Folder);
            }
            if primary(ui, t, "Open the room", true).clicked() {
                self.finish_guide();
                self.open(room.clone());
            }
        });
    }
}

/// A harness preset as `trio harnesses` lists it.
#[derive(Clone, Debug, serde::Deserialize)]
struct Harness {
    name: String,
    label: String,
    #[serde(default)]
    attach: bool,
    #[serde(default)]
    model: Option<String>,
    /// Takes its wake command from the form (the `command` harness).
    #[serde(default)]
    wake: bool,
    /// Takes an ACP agent from the form (the `acp` harness).
    #[serde(default)]
    agent: bool,
}

/// An agent CLI `trio doctor --json` found: a preset's own CLI, or an installed ACP agent.
#[derive(Clone, Debug, serde::Deserialize)]
struct FoundAgent {
    name: String,
    label: String,
    #[serde(default)]
    agent: bool,
    state: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    fix: Option<String>,
    /// `acp` for an ACP agent (none: `name` is the preset).
    #[serde(default)]
    harness: Option<String>,
    /// The ACP agent's command line, as `--agent` takes it.
    #[serde(default)]
    acp: Option<String>,
    /// A local model: the model to bind, the environment its agent needs, and "unmetered/local".
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    env: Vec<String>,
    #[serde(default)]
    usage: Option<String>,
}

/// Every agent CLI on this computer, ready ones first; none when `trio doctor` cannot run.
fn find_agents() -> Vec<FoundAgent> {
    // Under the control crawler `trio` is not run: known rows, so the buttons are still pressed.
    #[cfg(test)]
    if crate::effects::recording() {
        return found_in(TEST_ROWS);
    }
    run_trio(&["doctor".to_string(), "--json".to_string()]).ok().map(|s| found_in(&s)).unwrap_or_default()
}

fn load_models() -> crate::model::Catalogs {
    #[cfg(test)]
    if crate::effects::recording() {
        return crate::model::Catalogs::new();
    }
    run_trio(&["models".to_string(), "--json".to_string()])
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .map(|v| crate::model::catalogs_from(&v))
        .unwrap_or_default()
}

/// The agent rows of `trio doctor --json` worth showing, ready ones first.
fn found_in(json: &str) -> Vec<FoundAgent> {
    let mut found: Vec<FoundAgent> = serde_json::from_str(json).unwrap_or_default();
    // Not installed is not shown: this row is what is here.
    found.retain(|f| f.agent && f.state != "missing");
    found.sort_by_key(|f| match f.state.as_str() {
        "ready" => 0,
        "found" => 1,
        _ => 2,
    });
    found
}

/// `trio doctor --json` rows as it prints them, for the tests and the control crawler.
#[cfg(test)]
const TEST_ROWS: &str = r#"[
    {"name":"claude","label":"Claude Code","agent":true,"state":"ready","path":"C:/x/claude.exe","detail":"Logged in","fix":null},
    {"name":"git","label":"Git","agent":false,"state":"ready","path":"C:/x/git.exe","detail":"git version 2","fix":null},
    {"name":"codex","label":"Codex","agent":true,"state":"signed-out","path":"C:/x/codex.exe","detail":"","fix":"codex login"},
    {"name":"antigravity","label":"Antigravity","agent":true,"state":"missing","path":null,"detail":"not found","fix":"install it","usage_groups":[{"account":"antigravity:gemini","group":"Gemini Models","usage":{"state":"ok","windows":[],"spent_today":0.0}}]},
    {"name":"opencode","label":"OpenCode","agent":true,"state":"found","path":"C:/x/opencode.cmd","detail":"installed","fix":null,"harness":"acp","acp":"C:/x/opencode.cmd acp"},
    {"name":"ollama-qwen3-8b","label":"qwen3:8b (Ollama)","agent":true,"state":"found","path":null,"detail":"a local model on Ollama","fix":null,"harness":"acp","acp":"C:/x/opencode.cmd acp","model":"trio-ollama/qwen3:8b","env":["OPENCODE_CONFIG=C:/h/.trio/opencode/local.json"],"usage":"unmetered/local"}
]"#;

fn load_harnesses() -> Vec<Harness> {
    run_trio(&["harnesses".to_string()]).ok().and_then(|s| serde_json::from_str::<Vec<Harness>>(&s).ok()).filter(|h| !h.is_empty()).unwrap_or_else(fallback_harnesses)
}

/// For a `trio` too old to list its presets.
fn fallback_harnesses() -> Vec<Harness> {
    let h = |name: &str, label: &str, attach: bool, wake: bool| Harness { name: name.into(), label: label.into(), attach, model: None, wake, agent: false };
    vec![h("claude", "Claude Code", true, false), h("codex", "Codex", true, false), h("antigravity", "Antigravity", false, false), h("command", "Command", false, true)]
}

/// The `trio` path to put in hooks: absolute when it sits beside this app.
fn absolute_trio() -> PathBuf {
    let exe = net::trio_exe();
    exe.canonicalize().map(|p| PathBuf::from(display(&p))).unwrap_or(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `trio doctor --json` as it prints today: agents found here fill the form in one click.
    #[test]
    fn doctor_rows_read_as_found_agents() {
        let found = found_in(TEST_ROWS);
        let got: Vec<(&str, &str, Option<&str>)> = found.iter().map(|f| (f.name.as_str(), f.state.as_str(), f.acp.as_deref())).collect();
        assert_eq!(got, vec![("claude", "ready", None), ("opencode", "found", Some("C:/x/opencode.cmd acp")), ("ollama-qwen3-8b", "found", Some("C:/x/opencode.cmd acp")), ("codex", "signed-out", None)]);
        assert_eq!(found[1].harness.as_deref(), Some("acp"));
        // A local model comes with its model and the provider file its agent reads.
        assert_eq!((found[2].model.as_deref(), found[2].env.len(), found[2].usage.as_deref()), (Some("trio-ollama/qwen3:8b"), 1, Some("unmetered/local")));
    }

    fn temp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("trio-home-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_room(dir: &Path) {
        std::fs::create_dir_all(dir.join(".trio")).unwrap();
        std::fs::write(dir.join(".trio").join("room.toml"), "").unwrap();
    }

    #[test]
    fn prefs_round_trip_and_a_missing_file_is_a_first_run() {
        let home = temp("prefs");
        assert_eq!(Prefs::load(&home), Prefs::default());
        std::fs::write(home.join("app.json"), b"not json").unwrap();
        assert!(!Prefs::load(&home).onboarded, "unreadable means first run");
        let p = Prefs { onboarded: true, last_room: Some(home.join("r")), window_size: Some([1440.0, 900.0]) };
        p.save(&home).unwrap();
        assert_eq!(Prefs::load(&home), p);
        assert!(!home.join("app.json.tmp").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn launch_order_room_arg_then_current_room_then_guide_then_last() {
        let base = temp("launch");
        let (room, plain) = (base.join("room"), base.join("plain"));
        make_room(&room);
        std::fs::create_dir_all(&plain).unwrap();
        let fresh = Prefs::default();
        let done = Prefs { onboarded: true, last_room: Some(room.clone()), window_size: None };
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(decide(&s(&["x"]), Some(&plain), &fresh), Launch::Room(PathBuf::from("x")));
        assert_eq!(decide(&s(&["--home"]), Some(&room), &fresh), Launch::Home);
        assert_eq!(decide(&s(&["--welcome"]), None, &done), Launch::Guide);
        assert_eq!(decide(&s(&["--agents", "C:/code/app"]), None, &done), Launch::AddAgents(PathBuf::from("C:/code/app")));
        assert_eq!(decide(&s(&["--agents"]), None, &done), Launch::Home, "no room named: the home screen");
        assert_eq!(decide(&[], Some(&room), &fresh), Launch::Room(room.clone()), "a room as the current folder opens as before");
        assert_eq!(decide(&[], Some(&plain), &fresh), Launch::Guide);
        assert_eq!(decide(&[], Some(&plain), &done), Launch::Last(room.clone()));
        let gone = Prefs { onboarded: true, last_room: Some(base.join("gone")), window_size: None };
        assert_eq!(decide(&[], None, &gone), Launch::Home);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn known_rooms_reads_both_lists_once_and_skips_non_rooms() {
        let home = temp("rooms");
        let (a, b, c) = (home.join("a"), home.join("b"), home.join("not-a-room"));
        make_room(&a);
        make_room(&b);
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(home.join("rooms.txt"), format!("# mine\n{}\n{}\n\n", display(&a), display(&c))).unwrap();
        std::fs::write(home.join("autostart.txt"), format!("{} @8964\n{}\n", display(&b), display(&a))).unwrap();
        assert_eq!(known_rooms(&home), vec![a, b]);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn codex_hooks_name_this_trio_for_both_events() {
        let json = codex_hooks(Path::new(r"C:\Program Files\Trio\trio.exe"));
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let win = v["hooks"]["Stop"][0]["hooks"][0]["commandWindows"].as_str().unwrap();
        assert_eq!(win, r#"cmd.exe /d /c call "C:\Program Files\Trio\trio.exe" hook codex stop"#);
        assert_eq!(v["hooks"]["UserPromptSubmit"][0]["hooks"][0]["timeout"], 15);
        assert_eq!(v["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"], r"'C:\Program Files\Trio\trio.exe' hook codex prompt");
        let unix = codex_hooks(Path::new("/usr/local/bin/trio"));
        assert!(unix.contains(r#""command": "/usr/local/bin/trio hook codex stop""#), "{unix}");
    }

    #[test]
    fn bind_args_cover_presets_and_any_cli() {
        let agent = |handle: &str, harness: &str, model: &str, wake: &str, roles: &str| Agent {
            handle: handle.into(),
            harness: harness.into(),
            model: model.into(),
            effort: String::new(),
            wake: wake.into(),
            acp: if harness == "acp" { "qwen-code".into() } else { String::new() },
            env: Vec::new(),
            session: String::new(),
            roles: roles.into(),
        };
        let a = bind_args(Path::new("/r"), &agent(" Reviewer ", "codex", "", "", " Review, ,build "));
        assert_eq!(a, ["bind", "/r", "reviewer", "--harness", "codex", "--roles", "review,build"]);
        let a = bind_args(Path::new("/r"), &agent("oss", "antigravity", "gpt-oss-120b-medium", "", ""));
        assert_eq!(a, ["bind", "/r", "oss", "--harness", "antigravity", "--model", "gpt-oss-120b-medium"]);
        let mut with_effort = agent("claude", "claude", "opus", "", "build");
        with_effort.effort = "high".into();
        assert_eq!(bind_args(Path::new("/r"), &with_effort), ["bind", "/r", "claude", "--harness", "claude", "--model", "opus", "--effort", "high", "--roles", "build"]);
        let a = bind_args(Path::new("/r"), &agent("local", "command", "", "ollama run llama4 {prompt}", "chores"));
        assert_eq!(a, ["bind", "/r", "local", "--harness", "command", "--wake", "ollama run llama4 {prompt}", "--roles", "chores"]);
        let a = bind_args(Path::new("/r"), &agent("qwen", "acp", "qwen3-coder", "", "review"));
        assert_eq!(a, ["bind", "/r", "qwen", "--harness", "acp", "--model", "qwen3-coder", "--agent", "qwen-code", "--roles", "review"]);
        // A local model found on this machine: its provider file goes with it.
        let mut local = agent("ollama-qwen3-8b", "acp", "trio-ollama/qwen3:8b", "", "");
        local.env = vec!["OPENCODE_CONFIG=/h/.trio/opencode/local.json".into()];
        assert_eq!(bind_args(Path::new("/r"), &local)[7..], ["--agent", "qwen-code", "--env", "OPENCODE_CONFIG=/h/.trio/opencode/local.json"]);
        let line = shell_line(&bind_args(Path::new("/my room"), &agent("x", "claude", "", "", "")));
        assert_eq!(line, r#"trio bind "/my room" x --harness claude"#);
        let quoted = shell_line(&["say".into(), "he said \"hi\"".into()]);
        assert_eq!(quoted, r#"trio say "he said \"hi\"""#);
    }

    #[test]
    fn typed_folders_drop_quotes_and_expand_home() {
        assert_eq!(parse_dir("  "), None);
        assert_eq!(parse_dir(r#""C:\code\app""#), Some(PathBuf::from(r"C:\code\app")));
        let home = PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap());
        assert_eq!(parse_dir("~/code"), Some(home.join("code")));
    }
}

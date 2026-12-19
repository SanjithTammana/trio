//! The control crawler: it presses every control the window shows, on a set of rooms, the way a
//! person clicking around would, and fails on what a person would hit: a crash, an error shown
//! after a click, a window that never stops redrawing, or one that stops answering.
//!
//! It drives the real app headless (egui_kittest) against a real `trio` server on scratch rooms,
//! finds controls through the accessibility tree (the same one a screen reader reads), and walks
//! breadth-first: every control on the first screen, then every control on each new screen a
//! click opened, to a fixed depth. Outside effects (dialogs, new windows, speech, agent turns) are
//! recorded by effects.rs, never performed.
//!
//! Run: `cargo test --workspace` (builds the server too), or `cargo build --bin trio` then
//! `cargo test -p trio-app crawl -- --nocapture` for its report.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::accesskit::Action;
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;

/// How deep the walk goes from the first screen (clicks in one path), and how many paths each
/// screen kind gets: small for every check run, larger for the weekly deep crawl in CI, which
/// sets TRIO_CRAWL_DEPTH / TRIO_CRAWL_BUDGET.
fn limit(var: &str, default: usize) -> usize {
    std::env::var(var).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
/// A screen that keeps asking to redraw this long after input is never idle.
const SETTLE_LIMIT: Duration = Duration::from_secs(6);

/// A control, by what a person (or a screen reader) would call it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Ctl {
    role: String,
    label: String,
    nth: usize,
}

impl std::fmt::Display for Ctl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.nth == 0 { write!(f, "{} \"{}\"", self.role, self.label) } else { write!(f, "{} \"{}\" #{}", self.role, self.label, self.nth + 1) }
    }
}

#[derive(Debug)]
struct Finding {
    kind: &'static str,
    path: Vec<Ctl>,
    detail: String,
}

fn path_text(p: &[Ctl]) -> String {
    if p.is_empty() { "(first screen)".into() } else { p.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" > ") }
}

// ------------------------------------------------------------------ rooms and the server

fn trio_bin() -> PathBuf {
    if let Some(p) = std::env::var_os("TRIO_CRAWL_BIN") {
        return PathBuf::from(p);
    }
    // The server is built into the profile folder (<target>/<profile>, any --target) by the same
    // `cargo test --workspace`; the test binary sits somewhere below it (deps/, or build/<pkg>/..
    // in newer cargo layouts). Walk up to the first folder that has it.
    let name = format!("trio{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().unwrap();
    exe.ancestors().skip(1).take(5).map(|d| d.join(&name)).find(|p| p.is_file()).unwrap_or_else(|| exe.with_file_name(&name))
}

fn scratch(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("trio-crawl-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

struct Server(std::process::Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A room on disk: room.toml and its ledger, then its server.
/// A command that opens no console window of its own (on Windows a process started from one
/// without a console otherwise gets a new terminal window for every worker and server).
fn hidden(program: &Path) -> std::process::Command {
    crate::sys::hidden(program)
}

fn room(home: &Path, tag: &str, toml: &str, ledger: &[serde_json::Value]) -> (PathBuf, Server) {
    let root = room_files(tag, toml, ledger);
    let bin = trio_bin();
    assert!(bin.exists(), "the crawler needs the trio server: run `cargo build --bin trio` first ({})", bin.display());
    let child = hidden(&bin)
        .args(["open"])
        .arg(&root)
        .args(["--no-browser", "--port", "0"])
        .env("TRIO_HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        // TRIO_CRAWL_SERVER_LOG=<folder>: each server writes its stderr to <folder>/<room>.log.
        .stderr(match std::env::var_os("TRIO_CRAWL_SERVER_LOG") {
            Some(d) => std::fs::File::create(Path::new(&d).join(format!("{tag}.log"))).map(std::process::Stdio::from).unwrap_or_else(|_| std::process::Stdio::null()),
            None => std::process::Stdio::null(),
        })
        .spawn()
        .unwrap();
    let server = Server(child);
    let info = root.join(".trio").join("server.json");
    let start = Instant::now();
    while !info.exists() {
        assert!(start.elapsed() < Duration::from_secs(15), "the trio server for {tag} did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    (root, server)
}

/// A room's files only (no server).
fn room_files(tag: &str, toml: &str, ledger: &[serde_json::Value]) -> PathBuf {
    let root = scratch(tag);
    std::fs::create_dir_all(root.join(".trio")).unwrap();
    std::fs::write(root.join(".trio").join("room.toml"), toml).unwrap();
    let lines: String = ledger.iter().map(|v| format!("{v}\n")).collect();
    std::fs::write(root.join(".trio").join("room.jsonl"), lines).unwrap();
    root
}

fn msg(from: &str, summary: &str, detail: Option<&str>) -> serde_json::Value {
    let mut v = serde_json::json!({ "id": "", "at": "2026-12-17T09:00", "from": from, "kind": "message", "summary": summary });
    if let Some(d) = detail {
        v["detail"] = d.into();
    }
    let items: Vec<String> = summary.split_whitespace().filter(|w| w.starts_with("PRG") && w.len() > 3).map(str::to_string).collect();
    if !items.is_empty() {
        v["items"] = items.into();
    }
    v
}

/// An agent that is on, with a wake command that does nothing (this test binary running no
/// tests), so a mention the crawler sends never starts a real agent.
fn harmless_agent(name: &str) -> String {
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_string_lossy().replace('\\', "/");
    format!("[agents.{name}]\nenabled = true\nsession = \"crawl-{name}\"\nwake = [\"{exe}\", \"--exact\", \"no-such-test-trio-crawl\", \"--quiet\"]\n")
}

// ------------------------------------------------------------------ driving the window

fn controls<S>(h: &Harness<'_, S>) -> Vec<Ctl> {
    let mut count: HashMap<(String, String), usize> = HashMap::new();
    let mut out = Vec::new();
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        if a.is_hidden() || a.is_disabled() || !a.data().supports_action(Action::Click) {
            continue;
        }
        let key = (format!("{:?}", a.role()), a.label().unwrap_or_default());
        let nth = count.entry(key.clone()).or_default();
        out.push(Ctl { role: key.0, label: key.1, nth: *nth });
        *nth += 1;
    }
    out
}

/// What the screen shows, as far as the accessibility tree says: used to tell screens apart and
/// to notice a click that changed nothing.
fn signature<S>(h: &Harness<'_, S>) -> String {
    let mut s = String::new();
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        if a.is_hidden() {
            continue;
        }
        s.push_str(&format!("{:?}|{}|{}|{:?}|{}\n", a.role(), a.label().unwrap_or_default(), a.value().unwrap_or_default(), a.toggled(), a.is_disabled()));
    }
    s
}

/// How long the screen must hold still to count as settled: after a request, long enough for the
/// server's change stream to bring back what it changed; after a purely local click, a few frames.
const STILL_AFTER_REQUEST: Duration = Duration::from_millis(180);
const STILL_LOCAL: Duration = Duration::from_millis(50);

/// Step until the window stops asking to redraw, no request is in flight, the screen holds still,
/// and `ready` says it has what it needs (a room's first snapshot). `since` is the job count before
/// the click: a click that started a request waits for the server's answer to show, however fast
/// the request itself was. Returns whether a link was opened (egui's own open-URL command).
fn settle<S>(h: &mut Harness<'_, S>, since: usize, ready: &dyn Fn(&S) -> bool) -> Result<bool, String> {
    let start = Instant::now();
    let (mut still_since, mut last, mut opened) = (None::<Instant>, String::new(), false);
    while start.elapsed() < SETTLE_LIMIT {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.step())).map_err(panic_text)?;
        opened |= h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(_) | egui::OutputCommand::CopyText(_)));
        // Closing the window is what Close and Done do; the harness has no window to close.
        opened |= h.output().viewport_output.values().any(|v| v.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close)));
        let delay = h.output().viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        let sig = signature(h);
        let (flying, started) = crate::net::jobs();
        if delay >= Duration::from_millis(250) && sig == last && flying == 0 && ready(h.state()) {
            let at = *still_since.get_or_insert_with(Instant::now);
            if at.elapsed() >= if started > since { STILL_AFTER_REQUEST } else { STILL_LOCAL } {
                return Ok(opened);
            }
        } else {
            still_since = None;
        }
        last = sig;
        // Background threads (the server's replies) run in real time.
        std::thread::sleep(Duration::from_millis(15));
    }
    Err(format!("still redrawing (or never ready) {} s after the last input", SETTLE_LIMIT.as_secs()))
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into())
}

fn click<S>(h: &mut Harness<'_, S>, c: &Ctl) -> bool {
    let target = h.root().children_recursive().filter(|n| {
        let a = n.accesskit_node();
        !a.is_hidden() && !a.is_disabled() && a.data().supports_action(Action::Click) && format!("{:?}", a.role()) == c.role && a.label().unwrap_or_default() == c.label
    });
    match target.into_iter().nth(c.nth) {
        Some(n) => {
            n.click();
            true
        }
        None => false,
    }
}

/// What a crawl found: problems, clicks that changed nothing visible, and paths an earlier path
/// made impossible to replay (the room changed under them), so a gap in coverage is said.
#[derive(Default)]
struct Crawled {
    findings: Vec<Finding>,
    quiet: Vec<String>,
    unreplayed: Vec<String>,
    /// Every control pressed at least once, so coverage can be checked rather than assumed.
    pressed: std::collections::BTreeSet<String>,
}

/// Breadth-first over click paths from a fresh window each time. `open` makes the window;
/// `errors` reads what it shows as errors (checked at the start and after every click); `ready`
/// says it is past loading.
fn crawl<S: 'static>(name: &str, open: &dyn Fn() -> Harness<'static, S>, errors: &dyn Fn(&S) -> Vec<String>, ready: &dyn Fn(&S) -> bool) -> Crawled {
    let mut out = Crawled::default();
    let mut reported: HashSet<(String, String)> = HashSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut tried: HashSet<Vec<Ctl>> = HashSet::new();
    let mut queue: VecDeque<Vec<Ctl>> = VecDeque::from([Vec::new()]);
    let mut runs = 0;
    let started = Instant::now();
    let expected = |e: &String| e.contains("not run while the controls are being tested");
    while let Some(path) = queue.pop_front() {
        if runs >= limit("TRIO_CRAWL_BUDGET", 80) {
            break;
        }
        runs += 1;
        let mut h = open();
        if let Err(e) = settle(&mut h, crate::net::jobs().1, ready) {
            out.findings.push(Finding { kind: "never settles", path: Vec::new(), detail: e });
            break;
        }
        for e in errors(h.state()).into_iter().filter(|e| !expected(e)) {
            if reported.insert((e.clone(), String::new())) {
                out.findings.push(Finding { kind: "error shown", path: Vec::new(), detail: e });
            }
        }
        crate::effects::take();
        let mut ok = true;
        for (i, c) in path.iter().enumerate() {
            let before = signature(&h);
            let errs_before = errors(h.state());
            let jobs_before = crate::net::jobs().1;
            if !click(&mut h, c) {
                out.unreplayed.push(path_text(&path));
                ok = false;
                break;
            }
            out.pressed.insert(c.to_string());
            let opened = match settle(&mut h, jobs_before, ready) {
                Ok(o) => o,
                Err(e) => {
                    out.findings.push(Finding { kind: if e.contains("redrawing") { "never settles" } else { "crash" }, path: path[..=i].to_vec(), detail: e });
                    ok = false;
                    break;
                }
            };
            // Every step, not only the last: an error a replay shows is still an error.
            for e in errors(h.state()).into_iter().filter(|e| !errs_before.contains(e) && !expected(e)) {
                if reported.insert((e.clone(), path_text(&path[..=i]))) {
                    out.findings.push(Finding { kind: "error shown", path: path[..=i].to_vec(), detail: e });
                }
            }
            let effects = crate::effects::take();
            // Focusing a text field changes nothing visible, by design.
            if i + 1 == path.len() && signature(&h) == before && effects.is_empty() && !opened && !c.role.contains("TextInput") {
                out.quiet.push(path_text(&path));
            }
        }
        if !ok || path.len() >= limit("TRIO_CRAWL_DEPTH", 3) {
            continue;
        }
        let ctls = controls(&h);
        let screen: Vec<String> = ctls.iter().map(|c| format!("{}|{}", c.role, c.label)).collect();
        if !seen.insert(screen.join("\n")) && !path.is_empty() {
            continue; // a screen already walked from somewhere else
        }
        for c in ctls {
            let mut next = path.clone();
            next.push(c);
            if tried.insert(next.clone()) {
                queue.push_back(next);
            }
        }
    }
    eprintln!("crawl {name}: {runs} paths, {} screens, {} findings, {} not replayable, {:.1} s", seen.len(), out.findings.len(), out.unreplayed.len(), started.elapsed().as_secs_f32());
    out
}

fn room_window(room: PathBuf) -> impl Fn() -> Harness<'static, crate::app::TrioApp> {
    move || {
        let client = crate::net::attach(&room).expect("attach to the crawl room");
        Harness::builder().with_size(egui::vec2(1180.0, 780.0)).build_eframe(move |cc| {
            crate::theme::install(&cc.egui_ctx);
            crate::app::TrioApp::new(&cc.egui_ctx, client)
        })
    }
}

/// The screens crawled: three rooms, the two a window shows before any room, and the window that
/// adds agents to a room (with the agent CLIs found on this computer as buttons).
const SCREENS: &[&str] = &["empty", "busy", "paused", "guide", "home", "agents"];

/// A fixture room: room.toml and its ledger.
fn fixture(tag: &str) -> (String, Vec<serde_json::Value>) {
    let me = "me = \"you\"\nhop_budget = 3\n";
    let off = "[agents.claude]\nenabled = false\nsession = \"\"\nwake = []\n[agents.codex]\nenabled = false\nsession = \"\"\nwake = []\n";
    let busy = vec![
        msg("you", "PRG1 count the stalls on lot A", Some("Use the morning frames only.")),
        msg("claude", "PRG1 on it: reading the frames", None),
        msg("codex", "PRG2 the stall layout needs a review", Some("claim PRG2")),
        msg("claude", "Done with PRG1, 41 of 44 stalls matched", Some("verdict PRG1: pass")),
        msg("you", "@codex please review PRG2 when you can", None),
    ];
    match tag {
        "busy" => (format!("{me}{}{}", harmless_agent("claude"), harmless_agent("codex")), busy),
        "paused" => (format!("{me}paused = true\n{off}[attachments]\nenabled = false\n"), busy),
        _ => (format!("{me}{off}"), Vec::new()),
    }
}

/// One screen's crawl, in a process of its own: the app keeps process-wide state (the agent
/// roster, recorded effects, TRIO_HOME), so screens crawled side by side in one process would
/// disturb each other. The parent test starts it with TRIO_CRAWL_WORKER and TRIO_HOME set; it
/// prints its report lines. Run any other way, it does nothing.
#[test]
fn crawl_worker() {
    let Ok(tag) = std::env::var("TRIO_CRAWL_WORKER") else { return };
    crate::effects::record();
    // Each worker has a home of its own (set at launch), so no two share rooms.txt or prefs.
    let home = PathBuf::from(std::env::var_os("TRIO_HOME").expect("the parent sets TRIO_HOME"));
    // The screens before a room list your rooms: two running ones, so what they show and open
    // never depends on the other crawls.
    let shell = matches!(tag.as_str(), "guide" | "home" | "agents");
    let _known: Vec<(PathBuf, Server)> = if shell {
        ["empty", "busy"].iter().map(|t| { let (toml, ledger) = fixture(t); room(&home, &format!("known-{t}"), &toml, &ledger) }).collect()
    } else {
        Vec::new()
    };
    let got = match tag.as_str() {
        "guide" | "home" | "agents" => {
            let launch = match tag.as_str() {
                "guide" => crate::home::Launch::Guide,
                "home" => crate::home::Launch::Home,
                _ => crate::home::Launch::AddAgents(_known[0].0.clone()),
            };
            let open = move || {
                let launch = launch.clone();
                Harness::builder().with_size(egui::vec2(1180.0, 780.0)).build_eframe(move |cc| {
                    crate::theme::install(&cc.egui_ctx);
                    crate::home::Shell::new(launch)
                })
            };
            crawl(&tag, &open, &|s: &crate::home::Shell| s.shown_errors(), &|s: &crate::home::Shell| s.loaded())
        }
        _ => {
            let (toml, ledger) = fixture(&tag);
            let (root, _server) = room(&home, &tag, &toml, &ledger);
            crawl(&tag, &room_window(root), &|a: &crate::app::TrioApp| a.shown_errors(), &|a: &crate::app::TrioApp| a.loaded())
        }
    };
    for f in &got.findings {
        println!("CRAWL\tproblem\t[{tag}] {}: {} -> {}", f.kind, path_text(&f.path), f.detail.replace('\n', " "));
    }
    for q in &got.quiet {
        println!("CRAWL\tnote\t[{tag}] note, no visible change: {q}");
    }
    for u in &got.unreplayed {
        println!("CRAWL\tnote\t[{tag}] note, not replayable (an earlier path changed the room): {u}");
    }
    for p in &got.pressed {
        println!("CRAWL\tpressed\t[{tag}] {p}");
    }
    println!("CRAWL\tdone\t{tag}");
}

#[test]
fn every_control_on_every_screen_works() {
    if std::env::var_os("TRIO_CRAWL_WORKER").is_some() {
        return;
    }
    let home = scratch("home");
    let exe = std::env::current_exe().unwrap();
    // Every screen at once, each in its own process with its own server: the slowest sets the time.
    let workers: Vec<_> = SCREENS
        .iter()
        .map(|tag| {
            let home = home.join(tag);
            std::fs::create_dir_all(&home).unwrap();
            let child = hidden(&exe)
                .args(["crawl::crawl_worker", "--exact", "--nocapture", "--test-threads=1"])
                .env("TRIO_CRAWL_WORKER", tag)
                .env("TRIO_HOME", &home)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("start a crawl worker");
            // Each worker's output is read on its own thread, so no pipe fills while another is awaited.
            std::thread::spawn(move || (tag, child.wait_with_output()))
        })
        .collect();
    let (mut lines, mut problems, mut pressed) = (Vec::new(), Vec::new(), Vec::new());
    for w in workers {
        let (tag, out) = w.join().expect("crawl worker thread");
        let out = out.expect("crawl worker output");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let mut finished = false;
        // The test harness writes "test … ... " before the first line without a newline.
        for l in stdout.lines().filter_map(|l| l.find("CRAWL\t").map(|i| &l[i + 6..])) {
            match l.split_once('\t') {
                Some(("problem", p)) => {
                    problems.push(p.to_string());
                    lines.push(p.to_string());
                }
                Some(("note", n)) => lines.push(n.to_string()),
                Some(("pressed", p)) => pressed.push(p.to_string()),
                Some(("done", _)) => finished = true,
                _ => {}
            }
        }
        if !finished || !out.status.success() {
            let tail: Vec<&str> = stderr.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect();
            let p = format!("[{tag}] the crawl did not finish: {}", tail.join(" | "));
            problems.push(p.clone());
            lines.push(p);
        }
        eprint!("{}", stderr.lines().filter(|l| l.starts_with("crawl ")).map(|l| format!("{l}\n")).collect::<String>());
    }
    let text = format!("{}\n\npressed:\n{}", lines.join("\n"), pressed.join("\n"));
    if let Some(out) = std::env::var_os("TRIO_CRAWL_REPORT") {
        let _ = std::fs::write(out, &text);
    }
    // Coverage gaps are named, not only counted.
    for l in lines.iter().filter(|l| l.contains("not replayable")) {
        eprintln!("{l}");
    }
    eprintln!("{} controls pressed, {} notes; problems:\n{}", pressed.len(), lines.len() - problems.len(), problems.join("\n"));
    let _ = std::fs::remove_dir_all(&home);
    assert!(problems.is_empty(), "the crawler found {} problems:\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn narrow_tiled_layout_works_at_420x360() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    crate::effects::record();
    let home = std::env::temp_dir().join(format!("trio-narrow-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let (toml, ledger) = fixture("busy");
    let (room_path, _srv) = room(&home, "narrow-busy", &toml, &ledger);
    let client = crate::net::attach(&room_path).expect("attach narrow room");
    let mut h = Harness::builder()
        .with_size(egui::vec2(420.0, 360.0))
        .build_eframe(move |cc| {
            crate::theme::install(&cc.egui_ctx);
            crate::app::TrioApp::new(&cc.egui_ctx, client)
        });
    let _ = settle(&mut h, 0, &|a| a.loaded()).expect("narrow 420x360 window did not settle");
    assert!(h.state().shown_errors().is_empty(), "errors on narrow layout: {:?}", h.state().shown_errors());
    // Narrow top bar must keep the Rooms switcher reachable.
    let _ = h.get_by_role_and_label(Role::Button, "Your rooms");
    // Switching Chat -> Map -> Chat at 420x360 must stay error-free and settled.
    h.get_by_role_and_label(Role::Button, "Map").click();
    let _ = settle(&mut h, 0, &|a| a.loaded()).expect("narrow Map view did not settle");
    assert!(h.state().shown_errors().is_empty());
    h.get_by_role_and_label(Role::Button, "Chat").click();
    let _ = settle(&mut h, 0, &|a| a.loaded()).expect("narrow Chat return did not settle");
    assert!(h.state().shown_errors().is_empty());
    drop(_srv);
    let _ = std::fs::remove_dir_all(&home);
}

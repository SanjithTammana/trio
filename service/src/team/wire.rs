//! The service's socket. Loopback only; one JSON object per line; the first line must carry the
//! token from `~/.trio/team/service.json`, which only this user can read. A web page cannot speak
//! it: whatever a browser sends first is not that line, and the connection is closed.

use super::hub::Hub;
use super::{choose, door, mcp, modes, seat, setup, stand, store, teams};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// With no door open and nobody working, the service ends after this.
const UNUSED: Duration = Duration::from_secs(10 * 60);

/// Connections that have not shown a token or key yet.
const STRANGERS: usize = 32;

pub struct Service {
    port: u16,
    token: String,
    build: String,
}

/// What this program contains, so a newer Trio replaces an older service and a mere copy does not.
fn build() -> String {
    static BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUILD
        .get_or_init(|| {
            let sum = std::env::current_exe().and_then(std::fs::read).map(|b| crate::base::sha::sha256_hex(&b)).unwrap_or_default();
            format!("{} {}", env!("CARGO_PKG_VERSION"), sum.get(..12).unwrap_or(""))
        })
        .clone()
}

impl Service {
    pub fn to_json(&self) -> Value {
        json!({ "port": self.port, "token": self.token, "build": self.build })
    }

    fn saved() -> Option<Self> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(store::home().ok()?.join("service.json")).ok()?).ok()?;
        Some(Self { port: v["port"].as_u64()?.try_into().ok()?, token: v["token"].as_str()?.into(), build: v["build"].as_str()?.into() })
    }

    /// Connect and say who this is. Fails when the service is no longer there.
    fn connect(&self, kind: &str) -> Result<TcpStream, String> {
        self.hello(&json!({ "token": self.token, "as": kind }))
    }

    fn hello(&self, first: &Value) -> Result<TcpStream, String> {
        let mut s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_secs(3)).map_err(|e| e.to_string())?;
        s.set_nodelay(true).map_err(|e| e.to_string())?;
        writeln!(s, "{first}").map_err(|e| e.to_string())?;
        // Read the greeting byte by byte: nothing after it may be swallowed.
        s.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
        let (mut line, mut b) = (Vec::new(), [0u8]);
        while s.read_exact(&mut b).is_ok() && b[0] != b'\n' {
            line.push(b[0]);
        }
        s.set_read_timeout(None).map_err(|e| e.to_string())?;
        if serde_json::from_slice::<Value>(&line).is_ok_and(|v| v["trio"] == "team") { Ok(s) } else { Err("no Trio service there".into()) }
    }
}

/// The running service, started first when there is none.
pub fn ensure() -> Result<Service, String> {
    service(true)
}

/// With `replace`, an idle service of another build makes way for this one.
fn service(replace: bool) -> Result<Service, String> {
    let _one = crate::base::oslock::hold(&store::home()?.join("start.lock"), Duration::from_secs(20))?;
    if let Some(s) = Service::saved()
        && let Ok(mut c) = s.connect("panel")
    {
        if !replace || s.build == build() {
            return Ok(s);
        }
        // An older build: replace it, unless somebody is working in it.
        let _ = writeln!(c, "{}", json!({ "id": 1, "op": "quit" }));
        let mut l = String::new();
        let _ = c.set_read_timeout(Some(Duration::from_secs(10)));
        let quits = BufReader::new(c).read_line(&mut l).is_ok() && serde_json::from_str::<Value>(&l).is_ok_and(|v| v["ok"] == true);
        if !quits {
            return Ok(s);
        }
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    start(&exe)?;
    let until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < until {
        if let Some(s) = Service::saved().filter(|s| s.build == build())
            && s.connect("panel").is_ok()
        {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Err("Trio's service did not start".into())
}

/// Start the service so that it outlives whoever asked for it: closing one window must not stop
/// a team another one shows.
fn start(exe: &std::path::Path) -> Result<(), String> {
    let command = || {
        let mut c = crate::base::sys::command(exe);
        c.args(["team", "serve"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(h) = crate::base::paths::home() {
            c.current_dir(h);
        }
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        // Windows hands every inheritable handle to a child, our own pipes included. Whoever reads
        // them would wait for the service to end.
        for h in [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
            // SAFETY: changes a flag of this process's own standard handles; a missing one just fails.
            unsafe {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
        const NO_WINDOW: u32 = 0x0800_0000;
        const LEAVE_JOB: u32 = 0x0100_0000;
        // Not every job lets a process leave it; then the service lives as long as that window.
        command().creation_flags(NO_WINDOW | LEAVE_JOB).spawn().or_else(|_| command().creation_flags(NO_WINDOW).spawn()).map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command().process_group(0).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `trio acp`: carry an editor's ACP between its pipes and the service.
pub fn pipe_editor() -> Result<(), String> {
    // An editor may still start an older copy of Trio. It joins the service there is.
    let mut s = service(false)?.connect("editor")?;
    let mut up = s.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut up);
        let _ = up.shutdown(Shutdown::Both);
    });
    let (mut out, mut buf) = (std::io::stdout().lock(), [0u8; 16 * 1024]);
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => out.write_all(&buf[..n]).and_then(|()| out.flush()).map_err(|e| e.to_string())?,
        }
    }
}

/// The running service's port and token, inside the service itself.
static ME: std::sync::OnceLock<(u16, String)> = std::sync::OnceLock::new();

/// What one seat's tools ("tools") or Claude's hooks ("hook") show instead of the token. It opens
/// nothing but that seat, so an agent cannot use it to answer questions or reach another chat.
pub fn key(kind: &str, chat: &str, seat: &str) -> (u16, String) {
    let (port, token) = ME.get().cloned().unwrap_or_default();
    (port, crate::base::sha::sha256_hex(format!("{token} {kind} {chat} {seat} {token}").as_bytes()))
}

/// One request to the running service, from the seat's own tools or hooks.
pub fn once(kind: &str, chat: &str, seat: &str, (port, key): (u16, &str), request: &Value) -> Result<Value, String> {
    let mut s = Service { port, token: String::new(), build: String::new() }.hello(&json!({ "key": key, "as": kind, "chat": chat, "seat": seat }))?;
    writeln!(s, "{request}").map_err(|e| e.to_string())?;
    let mut l = String::new();
    BufReader::new(s).read_line(&mut l).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&l).map_err(|_| "Trio stopped")?;
    v["error"].as_str().map_or_else(|| Ok(v["ok"].clone()), |e| Err(e.to_string()))
}

/// The writing end of a connection, shared by the threads that answer on it.
#[derive(Clone)]
pub struct Out(Arc<Mutex<TcpStream>>);

impl Out {
    pub fn close(&self) {
        let _ = self.0.lock().unwrap_or_else(|e| e.into_inner()).shutdown(Shutdown::Both);
    }
    pub fn raw(&self, b: &[u8]) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write_all(b).is_ok()
    }
    pub fn send(&self, v: &Value) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let ok = s.write_all(format!("{v}\n").as_bytes()).is_ok();
        if !ok {
            let _ = s.shutdown(Shutdown::Both);
        }
        ok
    }
}

pub fn serve() -> Result<(), String> {
    let home = store::home()?;
    let mut lock = None;
    // The one before it may still be closing.
    for _ in 0..100 {
        lock = crate::base::oslock::try_hold(&home.join("service.lock"))?;
        if lock.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _only = lock.ok_or("Trio's service is already running")?;
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
    let me = Service { port: l.local_addr().map_err(|e| e.to_string())?.port(), token: crate::base::ids::uuid_v4() + &crate::base::ids::uuid_v4(), build: build() };
    let _ = ME.set((me.port, me.token.clone()));
    let hub = Hub::open();
    // What agents print can hold secrets: nobody else on this computer may look.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("{}: {e}", home.display()))?;
    }
    let _ = std::fs::remove_file(home.join("service.json"));
    crate::base::sys::write_atomic(&home.join("service.json"), me.to_json().to_string().as_bytes()).map_err(|e| e.to_string())?;
    let doors = Arc::new(AtomicUsize::new(0));
    let (h, d) = (hub.clone(), doors.clone());
    std::thread::spawn(move || {
        let mut used = Instant::now();
        loop {
            std::thread::sleep(Duration::from_secs(15));
            if d.load(Ordering::Relaxed) > 0 || h.busy() {
                used = Instant::now();
            } else if used.elapsed() > UNUSED {
                h.close();
                std::process::exit(0);
            }
        }
    });
    let strangers = Arc::new(AtomicUsize::new(0));
    for s in l.incoming().flatten() {
        // Those who have not said yet who they are cannot take up all there is.
        if strangers.load(Ordering::Relaxed) >= STRANGERS {
            continue;
        }
        strangers.fetch_add(1, Ordering::Relaxed);
        let (hub, doors, token, strangers) = (hub.clone(), doors.clone(), me.token.clone(), strangers.clone());
        std::thread::spawn(move || {
            let known = greet(s, &token);
            strangers.fetch_sub(1, Ordering::Relaxed);
            if let Ok((s, lines, hello)) = known {
                doors.fetch_add(1, Ordering::Relaxed);
                let _ = one(s, lines, &hello, &hub);
                doors.fetch_sub(1, Ordering::Relaxed);
            }
        });
    }
    Ok(())
}

/// The first line, which says who this is. Nobody gets further without it, or takes longer than this.
fn greet(s: TcpStream, token: &str) -> std::io::Result<(TcpStream, BufReader<TcpStream>, Value)> {
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(Duration::from_secs(20)))?;
    let mut lines = BufReader::new(s.try_clone()?);
    let (mut first, until) = (Vec::new(), Instant::now() + Duration::from_secs(5));
    while first.last() != Some(&b'\n') {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || first.len() > 4096 {
            s.shutdown(Shutdown::Both)?;
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        s.set_read_timeout(Some(left))?;
        lines.get_ref().set_read_timeout(Some(left))?;
        let mut b = [0u8];
        lines.read_exact(&mut b)?;
        first.push(b[0]);
    }
    let hello: Value = serde_json::from_slice(&first).unwrap_or_default();
    let word = |k: &str| hello[k].as_str().unwrap_or("");
    let ok = match word("as") {
        kind @ ("tools" | "hook") => word("key") == key(kind, word("chat"), word("seat")).1,
        _ => word("token") == token,
    };
    if !ok {
        s.shutdown(Shutdown::Both)?;
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    // Windows keeps the time limit with each copy of a socket: clear it on the one that is read.
    lines.get_ref().set_read_timeout(None)?;
    s.set_read_timeout(None)?;
    Ok((s, lines, hello))
}

/// A request of an agent's own, held to its chat and seat whatever it says.
fn own(line: &str, kind: &str, hello: &Value) -> Option<Value> {
    let mut m = serde_json::from_str::<Value>(line).ok().filter(Value::is_object)?;
    let may: &[&str] = if kind == "hook" { &["hook"] } else { &["team", "read", "give", "propose"] };
    if !may.contains(&m["op"].as_str().unwrap_or("")) {
        return None;
    }
    m["chat"] = hello["chat"].clone();
    m[if kind == "hook" { "seat" } else { "from" }] = hello["seat"].clone();
    Some(m)
}

fn one(s: TcpStream, lines: BufReader<TcpStream>, hello: &Value, hub: &Arc<Hub>) -> std::io::Result<()> {
    let out = Out(Arc::new(Mutex::new(s)));
    out.send(&json!({ "trio": "team" }));
    let lines = lines.lines().map_while(Result::ok);
    match hello["as"].as_str() {
        Some("editor") => door::run(lines, out.clone(), hub),
        Some("terminal") => hub.window(hello, lines, &out),
        Some(kind @ ("tools" | "hook")) => lines.for_each(|l| match own(&l, kind, hello) {
            Some(m) => answer(&m.to_string(), &out, hub),
            None => drop(out.send(&json!({ "error": "not for agents" }))),
        }),
        _ => {
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            hub.listen(tx);
            let push = out.clone();
            std::thread::spawn(move || {
                while let Ok(first) = rx.recv() {
                    // Text arrives in many small pieces; a few times a second is enough to show it.
                    std::thread::sleep(Duration::from_millis(80));
                    let ids: std::collections::BTreeSet<String> = std::iter::once(first).chain(rx.try_iter()).collect();
                    if !push.send(&json!({ "changed": ids })) {
                        return;
                    }
                }
            });
            lines.for_each(|l| {
                // Some of these take seconds or minutes. Stop, and everything else, never waits for them.
                let slow = |l: &str| serde_json::from_str::<Value>(l).is_ok_and(|m| m["text"].as_str().is_some_and(|t| t.starts_with('/')) || matches!(m["op"].as_str(), Some("attach" | "delete" | "check" | "agents" | "setup" | "clean" | "tools" | "try_tool" | "review" | "sides" | "apply" | "undo" | "undo_finish" | "new")));
                if slow(&l) {
                    let (out, hub) = (out.clone(), hub.clone());
                    std::thread::spawn(move || answer(&l, &out, &hub));
                } else {
                    answer(&l, &out, hub);
                }
            });
        }
    }
    let _ = out.0.lock().unwrap_or_else(|e| e.into_inner()).shutdown(Shutdown::Both);
    Ok(())
}

fn answer(line: &str, out: &Out, hub: &Arc<Hub>) {
    let Ok(m) = serde_json::from_str::<Value>(line) else { return };
    let quit = m["op"] == "quit";
    let r = act(&m, hub);
    let ok = r.is_ok();
    // What you started or wrote is on the disk before Trio says it has it.
    if ok && matches!(m["op"].as_str(), Some("new" | "say" | "answer" | "add" | "limit" | "next")) {
        hub.save();
    }
    out.send(&match r {
        Ok(v) => json!({ "id": m["id"], "ok": v }),
        Err(e) => json!({ "id": m["id"], "error": e }),
    });
    if quit && ok {
        hub.close();
        std::process::exit(0);
    }
}

fn act(m: &Value, hub: &Arc<Hub>) -> Result<Value, String> {
    let get = |k: &str| m[k].as_str().filter(|s| !s.is_empty());
    let need = |k: &str| get(k).ok_or_else(|| format!("{k} is missing"));
    let done = |()| json!(true);
    match m["op"].as_str().unwrap_or("") {
        "agents" => Ok(json!(choose::agents())),
        "setup" => Ok(setup::look()),
        "check" => seat::check(need("agent")?).map(done),
        "attach" => hub.attach(need("chat")?, need("path")?).map(Value::from),
        "limit" => hub.limit(need("chat")?, m["turns"].as_u64(), m["dollars"].as_f64()).map(done),
        "clean" => hub.clean(true).map(done),
        "list" => Ok(hub.list(get("cwd")).into_iter().map(|c| json!({ "id": c.id, "title": c.title, "created": c.created })).collect()),
        "new" if get("team").is_some() => hub.new_with(need("cwd")?, need("team")?, None, get("mode"), m["copy"] == true).map(Value::from),
        "teams" => Ok(json!(teams::all()?)),
        "keep_team" => hub.keep_team(need("chat")?, need("name")?).map(done),
        "drop_team" => teams::drop(need("name")?).map(done),
        "next" => hub.line_up(need("chat")?, &stand::listed(m)?).map(done),
        "tools" => {
            let (all, wrong) = mcp::look(get("cwd").unwrap_or(""))?;
            Ok(json!({ "tools": all, "wrong": wrong, "file": store::home()?.join(mcp::FILE) }))
        }
        "use_tool" => hub.use_tool(get("cwd").unwrap_or(""), need("tool")?, m["on"] == true).map(done),
        "try_tool" => mcp::try_it(get("cwd").unwrap_or(""), need("tool")?).map(Value::from),
        "accept" => hub.accept(need("chat")?, need("finish")?).map(done),
        "undo_finish" => hub.undo_finish(need("chat")?, need("finish")?).map(done),
        "new" => hub.new_chat(need("cwd")?, get("agent"), None, get("mode"), m["copy"] == true).map(Value::from),
        "modes" => Ok(modes::ALL.iter().map(|(k, n, w)| json!({ "key": k, "name": n, "what": w })).collect()),
        "get" => {
            let l = hub.look(need("chat")?, m["after"].as_u64().unwrap_or(0)).ok_or("That chat is gone")?;
            Ok(json!({ "chat": l.chat, "lines": l.lines, "rev": l.rev, "working": l.working, "settled": l.settled, "now": store::now() }))
        }
        "say" => hub.say(need("chat")?, need("text")?, get("to")).map(Value::from),
        "answer" => Ok(json!(hub.answer(need("chat")?, need("ask")?, m["allow"] == true))),
        "add" => hub.add(need("chat")?, need("role")?, get("agent"), get("under"), get("model"), get("mode")).map(Value::from),
        "remove" => hub.remove(need("chat")?, need("seat")?).map(done),
        "delete" => hub.delete(need("chat")?, m["force"] == true).map(done),
        "mode" => hub.mode(need("chat")?, get("seat"), need("mode")?).map(done),
        "undo" => {
            let paths = m["paths"].as_array().map(|p| p.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
            hub.undo(need("chat")?, need("change")?, paths, m["again"] == true).map(Value::from)
        }
        "review" => hub.review(need("chat")?).map(|(state, files)| json!({ "state": state, "files": files })),
        "apply" => hub.apply(need("chat")?, need("state")?).map(Value::from),
        "sides" => hub.sides(need("chat")?, need("change")?, need("path")?),
        "rename" => hub.rename(need("chat")?, need("title")?).map(done),
        "switch" => hub.switch(need("chat")?, need("seat")?, need("agent")?, get("model")).map(done),
        "stop" => {
            hub.stop(need("chat")?, get("seat"));
            Ok(json!(true))
        }
        "quit" if hub.busy() => Err("A team is working".into()),
        "quit" => Ok(json!(true)),
        "hook" => Ok(hub.hook(need("chat")?, need("seat")?, &m["event"])),
        // The agents' own tools (`tools`).
        "team" => hub.team(need("chat")?).map(Value::from),
        "read" => hub.read(need("chat")?, get("seat")).map(Value::from),
        "give" => hub.give(need("chat")?, need("from")?, need("to")?, need("text")?).map(Value::from),
        "propose" => {
            let (chat, from, role) = (need("chat")?, need("from")?, need("role")?);
            if get("mode").is_some_and(|m| m != super::modes::READ) {
                return Err("A teammate you propose has the usual mode, or \"read\".".into());
            }
            if !hub.ask_person(chat, from, &format!("Add a {role} to the team{}: {}", if get("mode").is_some() { " (only reads)" } else { "" }, store::short(get("why").unwrap_or("no reason given"), 200)))? {
                return Err("The person said no.".into());
            }
            let handle = hub.add(chat, role, None, (from != store::LEAD).then_some(from), None, get("mode"))?;
            Ok(format!("Added. Give {handle} work with give_task.").into())
        }
        other => Err(format!("unknown request {other:?}")),
    }
}

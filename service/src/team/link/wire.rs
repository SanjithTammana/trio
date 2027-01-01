//! The service's socket. Loopback only; one JSON object per line; the first line must carry the
//! token from `~/.trio/team/service.json`, which only this user can read. A web page cannot speak
//! it: whatever a browser sends first is not that line, and the connection is closed.

use crate::team::door;
use crate::team::hub::Hub;
use crate::team::link::news::Had;
use crate::team::link::orders::{answer, long, look, shown};
use crate::team::store;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// With no door open and nobody working, the service ends after this.
const UNUSED: Duration = Duration::from_secs(10 * 60);
/// Tests shorten it, so that one that was cut off leaves nothing running.
const UNUSED_FOR: &str = "TRIO_UNUSED_SECONDS";

/// Connections that have not shown a token or key yet.
const STRANGERS: usize = 32;

/// Windows and editors that are connected.
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// What windows asked for and takes long is under way so many times.
static LONG: AtomicUsize = AtomicUsize::new(0);
/// A newer Trio waits for this one to end.
static WANTED: AtomicBool = AtomicBool::new(false);

/// The release this is, as the plugin is called too.
pub(crate) fn version() -> &'static str {
    static IS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    // A test can have one program be several releases.
    let as_a_test_says = || std::env::var("TRIO_STRICT").and_then(|_| std::env::var("TRIO_AS")).ok();
    IS.get_or_init(|| as_a_test_says().unwrap_or_else(|| option_env!("TRIO_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")).into()))
}

/// Whether `a` is a later release than `b`. One that does not say is older than all others.
pub(crate) fn newer(a: &str, b: &str) -> bool {
    let n = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    n(a) > n(b)
}

/// Whether this service makes way for the one of version `other`. Two IDEs can have different ones: then the newer stays for both,
/// and they never take turns.
pub(crate) fn may_end(other: Option<&str>, hub: &Hub) -> Result<(), String> {
    let first = other.is_some_and(|o| newer(o, version()));
    if at_work(hub) {
        WANTED.fetch_or(first, Ordering::Relaxed);
        return Err("A team is working".into());
    }
    // One of them is who asks.
    if !first && OPEN.load(Ordering::Relaxed) > 1 { Err("Another window uses it".into()) } else { Ok(()) }
}

/// Nothing may be cut off now: a turn, or a pull request that is being made.
fn at_work(hub: &Hub) -> bool {
    hub.busy() || LONG.load(Ordering::Relaxed) > 0
}

pub(crate) fn end(hub: &Hub) -> ! {
    hub.close();
    std::process::exit(0)
}

pub struct Service {
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) build: String,
    /// Older ones do not say.
    pub(crate) version: String,
}

/// What this program contains, so a newer Trio replaces an older service and a mere copy does not.
pub(crate) fn build() -> String {
    static BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUILD
        .get_or_init(|| {
            let sum = std::env::current_exe().and_then(std::fs::read).map(|b| crate::base::sha::sha256_hex(&b)).unwrap_or_default();
            format!("{} {}", version(), sum.get(..12).unwrap_or(""))
        })
        .clone()
}

impl Service {
    pub fn to_json(&self) -> Value {
        json!({ "port": self.port, "token": self.token, "build": self.build, "version": self.version })
    }

    pub(crate) fn saved() -> Option<Self> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(store::home().ok()?.join("service.json")).ok()?).ok()?;
        Some(Self {
            port: v["port"].as_u64()?.try_into().ok()?,
            token: v["token"].as_str()?.into(),
            build: v["build"].as_str()?.into(),
            version: v["version"].as_str().unwrap_or("").into(),
        })
    }

    /// Connect and say who this is. Fails when the service is no longer there.
    pub(crate) fn connect(&self, kind: &str) -> Result<TcpStream, String> {
        self.hello(&json!({ "token": self.token, "as": kind }))
    }

    fn hello(&self, first: &Value) -> Result<TcpStream, String> {
        let mut s =
            TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_secs(3)).map_err(|e| e.to_string())?;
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
    let mut s = Service { port, token: String::new(), build: String::new(), version: String::new() }
        .hello(&json!({ "key": key, "as": kind, "chat": chat, "seat": seat }))?;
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
    let me = Service {
        port: l.local_addr().map_err(|e| e.to_string())?.port(),
        token: crate::base::ids::uuid_v4() + &crate::base::ids::uuid_v4(),
        build: build(),
        version: version().into(),
    };
    let _ = ME.set((me.port, me.token.clone()));
    let hub = Hub::open();
    // What agents print can hold secrets: nobody else on this computer may look.
    crate::base::programs::allow(&home, 0o700).map_err(|e| format!("{}: {e}", home.display()))?;
    let _ = std::fs::remove_file(home.join("service.json"));
    crate::base::sys::write_atomic(&home.join("service.json"), me.to_json().to_string().as_bytes()).map_err(|e| e.to_string())?;
    let doors = Arc::new(AtomicUsize::new(0));
    let (h, d) = (hub.clone(), doors.clone());
    std::thread::spawn(move || {
        let most = std::env::var(UNUSED_FOR).ok().and_then(|s| s.parse().ok()).map_or(UNUSED, Duration::from_secs);
        let mut used = Instant::now();
        loop {
            std::thread::sleep((most / 4).clamp(Duration::from_secs(1), Duration::from_secs(15)));
            if WANTED.load(Ordering::Relaxed) && !at_work(&h) {
                end(&h);
            }
            if d.load(Ordering::Relaxed) > 0 || h.busy() {
                used = Instant::now();
            } else if used.elapsed() > most {
                end(&h);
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
                let open = usize::from(!matches!(hello["as"].as_str(), Some("tools" | "hook")));
                doors.fetch_add(1, Ordering::Relaxed);
                OPEN.fetch_add(open, Ordering::Relaxed);
                let _ = one(s, lines, &hello, &hub);
                OPEN.fetch_sub(open, Ordering::Relaxed);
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
    let may: &[&str] = if kind == "hook" {
        &["hook"]
    } else {
        &["team", "read", "give", "propose", "what_changed", "report", "judge", "propose_plan", "open_issue"]
    };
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
            let mut had = Had::default();
            lines.for_each(|l| {
                let m = serde_json::from_str::<Value>(&l).unwrap_or_default();
                if m["op"] == "get"
                    && let Some(part) = m["part"].as_u64()
                {
                    out.send(&match look(&m, hub) {
                        Ok(l) => {
                            let (chat, part, news) = had.news(l.chat.clone(), part);
                            let mut v = shown(&l, chat, hub);
                            (v["part"], v["news"]) = (part.into(), news);
                            json!({ "id": m["id"], "ok": v })
                        }
                        Err(e) => json!({ "id": m["id"], "error": e }),
                    });
                } else if long(&m) {
                    let (out, hub) = (out.clone(), hub.clone());
                    LONG.fetch_add(1, Ordering::Relaxed);
                    std::thread::spawn(move || {
                        answer(&l, &out, &hub);
                        LONG.fetch_sub(1, Ordering::Relaxed);
                    });
                } else {
                    crate::base::slow::quick(|| answer(&l, &out, hub));
                }
            });
        }
    }
    let _ = out.0.lock().unwrap_or_else(|e| e.into_inner()).shutdown(Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn of_two_versions_exactly_one_is_newer() {
        let all = ["", "0.5.0", "0.5.3", "0.5.12", "0.6", "1.0.0"];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(newer(a, b), i > j, "{a} {b}");
            }
        }
    }
}

//! Dictation on the device: the microphone through cpal, the words through whisper.cpp.
//!
//! One worker thread per dictation: fetch the model the first time (the one download; nothing is
//! ever uploaded), record until the button is pressed again, then load the model, transcribe, and
//! drop it. An idle window holds no model and no microphone: base.en peaks near 250 MB only while
//! it transcribes.
//!
//! Integrity: the model is checked against a pinned SHA-256 before recording (a bad file is
//! fetched again) and once more on the exact bytes whisper loads, which come from memory, so a
//! file changed in between is never run.
//!
//! The microphone stays open only while the Dictate button is on screen: the window renews a
//! heartbeat each frame it draws the button, and the worker stops listening a second after the
//! last one (switching to the map, closing the window, or a room change all stop it).
//!
//! The room's own words (item ids, agent names) go in as whisper's initial prompt, which is what
//! keeps names like "lot A" or "PRG4" from turning into ordinary words.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// A whisper model as published by the whisper.cpp maintainers, pinned by hash.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    file: &'static str,
    sha256: &'static str,
    pub mb: u32,
}

/// Fast: light on CPU and RAM (57 MB download, ~250 MB peak).
pub const FAST: Model = Model { id: "base.en", label: "Fast", file: "ggml-base.en-q5_1.bin", sha256: "4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f", mb: 57 };
/// Balanced (default): more accurate on names and terms (181 MB download, ~500 MB peak).
pub const BALANCED: Model = Model { id: "small.en", label: "Balanced", file: "ggml-small.en-q5_1.bin", sha256: "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30", mb: 181 };
/// Accurate: highest accuracy (547 MB download, whisper large-v3-turbo q5_0).
pub const ACCURATE: Model = Model { id: "large-v3-turbo", label: "Accurate", file: "ggml-large-v3-turbo-q5_0.bin", sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2", mb: 547 };
pub const BASE: Model = FAST;
pub const SMALL: Model = BALANCED;

const SOURCE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";
/// Whisper hears at 16 kHz.
const RATE: u32 = 16_000;
/// A dictation stops itself after this long (a forgotten open mic).
const LONGEST: Duration = Duration::from_secs(120);
/// The worker stops listening when the button has not been drawn for this long.
const UNSEEN: Duration = Duration::from_secs(1);

static CHOSEN: Mutex<Option<&'static Model>> = Mutex::new(None);

pub fn parse_model(s: &str) -> Option<&'static Model> {
    match s.trim().to_ascii_lowercase().as_str() {
        "base.en" | "fast" => Some(&FAST),
        "small.en" | "balanced" => Some(&BALANCED),
        "large-v3-turbo" | "accurate" => Some(&ACCURATE),
        _ => None,
    }
}

pub fn model() -> &'static Model {
    if let Ok(v) = std::env::var("TRIO_DICTATION_MODEL")
        && let Some(m) = parse_model(&v)
    {
        return m;
    }
    let mut g = CHOSEN.lock().expect("dictation model");
    if let Some(m) = *g {
        return m;
    }
    let loaded = crate::home::trio_home()
        .and_then(|h| std::fs::read_to_string(h.join("dictation.txt")).ok())
        .and_then(|s| parse_model(&s))
        .unwrap_or(&BALANCED);
    *g = Some(loaded);
    loaded
}

pub fn set_model(m: &'static Model) {
    *CHOSEN.lock().expect("dictation model") = Some(m);
    if let Some(path) = crate::home::trio_home().map(|h| h.join("dictation.txt")) {
        let _ = crate::sys::write_atomic(&path, m.id.as_bytes());
    }
}

pub fn next_model(m: &'static Model) -> &'static Model {
    if m.id == FAST.id {
        &BALANCED
    } else if m.id == BALANCED.id {
        &ACCURATE
    } else {
        &FAST
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Idle = 0,
    Preparing = 1,
    Fetching = 2,
    Listening = 3,
    Working = 4,
}

impl Phase {
    fn from(n: u8) -> Phase {
        match n {
            1 => Phase::Preparing,
            2 => Phase::Fetching,
            3 => Phase::Listening,
            4 => Phase::Working,
            _ => Phase::Idle,
        }
    }
}

/// What the worker shares with the window.
#[derive(Default)]
struct Shared {
    phase: AtomicU8,
    stop: AtomicBool,
    /// Milliseconds since `EPOCH` when the window last drew the button.
    seen: AtomicU64,
    /// Microphone level 0..1 (f32 bits).
    level: AtomicU64,
}

static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The composer's dictation: at most one running at a time.
#[derive(Default)]
pub struct Dictation {
    shared: Option<Arc<Shared>>,
    done: Option<mpsc::Receiver<Result<Option<String>, String>>>,
    pub error: Option<String>,
}

impl Drop for Dictation {
    /// A window or room going away stops its microphone at once.
    fn drop(&mut self) {
        if let Some(s) = &self.shared {
            s.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Dictation {
    pub fn phase(&self) -> Phase {
        match (&self.done, &self.shared) {
            (Some(_), Some(s)) => Phase::from(s.phase.load(Ordering::Relaxed)),
            _ => Phase::Idle,
        }
    }

    /// The button was drawn this frame: keep listening.
    pub fn seen(&self) {
        if let Some(s) = &self.shared {
            s.seen.store(now_ms(), Ordering::Relaxed);
        }
    }

    /// How loud the microphone is now, 0..1, for the button to show it is hearing.
    pub fn level(&self) -> f32 {
        self.shared.as_ref().map_or(0.0, |s| f32::from_bits(s.level.load(Ordering::Relaxed) as u32))
    }

    /// Start; while preparing, fetching or listening, stop (listening: transcribe what was heard;
    /// before that: cancel). `words` primes the room's vocabulary.
    pub fn toggle(&mut self, words: String) {
        self.toggle_with(|tx, s| {
            let Some(dir) = crate::home::trio_home().map(|h| h.join("models")) else {
                let _ = tx.send(Err("No home folder to keep the speech model in".into()));
                return;
            };
            crate::effects::outside(
                "dictate",
                move || {
                    std::thread::spawn(move || {
                        let _ = tx.send(run(&dir, model(), &words, &s));
                    });
                },
                || {},
            );
        });
    }

    /// `toggle`, with what starts the worker given (tests start none).
    fn toggle_with(&mut self, start: impl FnOnce(mpsc::Sender<Result<Option<String>, String>>, Arc<Shared>)) {
        match self.phase() {
            Phase::Preparing | Phase::Fetching | Phase::Listening => {
                if let Some(s) = &self.shared {
                    s.stop.store(true, Ordering::Relaxed);
                }
            }
            Phase::Idle => {
                self.error = None;
                let (tx, rx) = mpsc::channel();
                let shared = Arc::new(Shared::default());
                // Busy before the worker exists, so a second click cannot start a second one.
                shared.phase.store(Phase::Preparing as u8, Ordering::Relaxed);
                shared.seen.store(now_ms(), Ordering::Relaxed);
                start(tx, shared.clone());
                self.shared = Some(shared);
                self.done = Some(rx);
            }
            // Transcribing: the click waits for it.
            Phase::Working => {}
        }
    }

    /// The text when a dictation has finished (once), else None; errors land in `error`.
    pub fn poll(&mut self) -> Option<String> {
        let got = self.done.as_ref()?.try_recv();
        let finished = |d: &mut Self| {
            d.done = None;
            d.shared = None;
        };
        match got {
            Ok(r) => {
                finished(self);
                match r {
                    Ok(Some(t)) if !t.is_empty() => Some(t),
                    Ok(Some(_)) => {
                        self.error = Some("No speech heard".into());
                        None
                    }
                    // Cancelled before listening.
                    Ok(None) => None,
                    Err(e) => {
                        self.error = Some(e);
                        None
                    }
                }
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                finished(self);
                None
            }
        }
    }
}

fn run(dir: &Path, m: &Model, words: &str, sh: &Shared) -> Result<Option<String>, String> {
    cpu_ok()?;
    let path = dir.join(m.file);
    if checked(&path, m).is_err() {
        let _ = std::fs::remove_file(&path);
        sh.phase.store(Phase::Fetching as u8, Ordering::Relaxed);
        if !fetch(dir, m, &sh.stop)? {
            return Ok(None);
        }
    }
    if sh.stop.load(Ordering::Relaxed) || now_ms().saturating_sub(sh.seen.load(Ordering::Relaxed)) > UNSEEN.as_millis() as u64 {
        return Ok(None);
    }
    sh.phase.store(Phase::Listening as u8, Ordering::Relaxed);
    let audio = record(sh)?;
    sh.phase.store(Phase::Working as u8, Ordering::Relaxed);
    // Under half a second is a click, not speech.
    if audio.len() < RATE as usize / 2 {
        return Ok(Some(String::new()));
    }
    let bytes = checked(&path, m)?;
    transcribe(&bytes, &audio, words).map(Some)
}

/// The model file's bytes, if they fit its expected size and match the pinned hash.
fn checked(path: &Path, m: &Model) -> Result<Vec<u8>, String> {
    let limit = u64::from(m.mb.saturating_add(4)) * 1024 * 1024;
    let mut bytes = Vec::new();
    let f = std::fs::File::open(path).map_err(|e| format!("The speech model could not be read: {e}"))?;
    f.take(limit + 1).read_to_end(&mut bytes).map_err(|e| format!("The speech model could not be read: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err("The speech model exceeded its expected size; it will be fetched again".into());
    }
    if sha256(&bytes) == m.sha256 { Ok(bytes) } else { Err("The speech model did not match its published checksum; it will be fetched again".into()) }
}

/// whisper.cpp in releases is built for x86-64 with AVX2, FMA and F16C (every Intel and AMD CPU
/// since 2013-2015): on an older one, say so instead of stopping on an illegal instruction.
fn cpu_ok() -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    if !(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c")) {
        return Err("Dictation needs a processor with AVX2 (Intel and AMD since about 2015); this one does not have it".into());
    }
    Ok(())
}

/// Download the model beside where it goes, check its hash, then move it into place. False when
/// cancelled.
fn fetch(dir: &Path, m: &Model, stop: &AtomicBool) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    let part = dir.join(format!("{}.{}.part", m.file, std::process::id()));
    let fail = |msg: String| {
        let _ = std::fs::remove_file(&part);
        Err(msg)
    };
    let mut cmd = crate::sys::hidden("curl");
    // -q: no ~/.curlrc; --fail: an HTTP error is an error, not a saved error page; HTTPS only, and
    // a transfer that stalls (under 1 KB/s for 30 s) or runs past 10 minutes gives up.
    cmd.args(["-q", "-sS", "-L", "--fail", "--proto", "=https", "--proto-redir", "=https", "--speed-limit", "1024", "--speed-time", "30", "--max-time", "600", "-o"])
        .arg(&part)
        .arg(format!("{SOURCE}{}", m.file))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("Could not run curl to fetch the speech model: {e}"))?;
    let limit = u64::from(m.mb.saturating_add(4)) * 1024 * 1024;
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&part);
            return Ok(false);
        }
        if std::fs::metadata(&part).is_ok_and(|meta| meta.len() > limit) {
            let _ = child.kill();
            let _ = child.wait();
            return fail("The speech model download exceeded its expected size".into());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return fail(format!("curl: {e}")),
        }
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        return fail(format!("Could not download the speech model ({} MB): {}", m.mb, err.trim()));
    }
    if checked(&part, m).is_err() {
        return fail("The downloaded speech model did not match its published checksum; it was deleted".into());
    }
    let dest = dir.join(m.file);
    match crate::sys::replace(&part, &dest) {
        Ok(()) => Ok(true),
        // Another window finished the same download first: theirs is as good, if it checks out.
        Err(_) if checked(&dest, m).is_ok() => {
            let _ = std::fs::remove_file(&part);
            Ok(true)
        }
        Err(e) => fail(format!("Could not keep the speech model: {e}")),
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Turns the microphone's samples (any rate, already mono) into 16 kHz as they arrive, averaging
/// each output sample's span of input (a box filter, so 48 kHz speech does not alias into the
/// band whisper hears), and stops taking samples at `cap`. Memory is the 16 kHz result only.
pub struct Downsampler {
    from: u64,
    /// Input samples taken (counted exactly: a summed f64 step drifts and drops samples).
    taken: u64,
    sum: f32,
    n: u32,
    cap: usize,
    pub out: Vec<f32>,
}

impl Downsampler {
    pub fn new(from: u32, cap: usize) -> Downsampler {
        Downsampler { from: from.max(1) as u64, taken: 0, sum: 0.0, n: 0, cap, out: Vec::with_capacity(cap) }
    }

    pub fn push(&mut self, s: f32) {
        if self.out.len() >= self.cap {
            return;
        }
        self.sum += s;
        self.n += 1;
        self.taken += 1;
        // Output sample k is due once taken * 16k >= (k + 1) * from. Upsampling (a mic under
        // 16 kHz) repeats the sample; downsampling emits once per span.
        let mut emitted = false;
        while self.taken * RATE as u64 >= (self.out.len() as u64 + 1) * self.from && self.out.len() < self.cap {
            self.out.push(self.sum / self.n as f32);
            emitted = true;
        }
        if emitted {
            self.sum = 0.0;
            self.n = 0;
        }
    }

    pub fn full(&self) -> bool {
        self.out.len() >= self.cap
    }
}

/// Record the default microphone until stopped, the button is gone, or LONGEST, as 16 kHz mono.
fn record(sh: &Shared) -> Result<Vec<f32>, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = host.default_input_device().ok_or("No microphone found")?;
    let cfg = dev.default_input_config().map_err(|e| format!("The microphone could not be opened: {e}"))?;
    let (rate, ch) = (cfg.sample_rate().max(1), cfg.channels().max(1) as usize);
    let cap = RATE as usize * LONGEST.as_secs() as usize;
    let got = Arc::new(Mutex::new(Downsampler::new(rate, cap)));
    let peak = Arc::new(AtomicU64::new(0));
    let failed: Arc<Mutex<Option<String>>> = Arc::default();
    // The callback allocates nothing: the 16 kHz buffer was reserved up front.
    let sink = |got: Arc<Mutex<Downsampler>>, peak: Arc<AtomicU64>| {
        move |mono: &mut dyn Iterator<Item = f32>| {
            let Ok(mut g) = got.try_lock() else { return };
            let mut p = 0f32;
            for s in mono {
                p = p.max(s.abs());
                g.push(s);
            }
            peak.store(p.to_bits() as u64, Ordering::Relaxed);
        }
    };
    let on_err = {
        let failed = failed.clone();
        move |e: cpal::Error| *failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string())
    };
    let conf = cfg.config();
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => {
            let put = sink(got.clone(), peak.clone());
            dev.build_input_stream::<f32, _, _>(conf, move |d, _| put(&mut d.chunks(ch).map(|f| f.iter().sum::<f32>() / f.len() as f32)), on_err, None)
        }
        cpal::SampleFormat::I16 => {
            let put = sink(got.clone(), peak.clone());
            dev.build_input_stream::<i16, _, _>(conf, move |d, _| put(&mut d.chunks(ch).map(|f| f.iter().map(|&s| s as f32 / 32768.0).sum::<f32>() / f.len() as f32)), on_err, None)
        }
        cpal::SampleFormat::I32 => {
            let put = sink(got.clone(), peak.clone());
            dev.build_input_stream::<i32, _, _>(conf, move |d, _| put(&mut d.chunks(ch).map(|f| f.iter().map(|&s| s as f32 / 2_147_483_648.0).sum::<f32>() / f.len() as f32)), on_err, None)
        }
        other => return Err(format!("The microphone's format ({other:?}) is not supported")),
    }
    .map_err(|e| format!("The microphone could not be opened: {e}"))?;
    stream.play().map_err(|e| format!("The microphone could not start: {e}"))?;
    let start = Instant::now();
    let result = loop {
        if sh.stop.load(Ordering::Relaxed) || start.elapsed() >= LONGEST {
            break Ok(());
        }
        // The button is no longer drawn (another view, a closed window): stop with what was heard.
        if now_ms().saturating_sub(sh.seen.load(Ordering::Relaxed)) > UNSEEN.as_millis() as u64 {
            break Ok(());
        }
        if let Some(e) = failed.lock().unwrap_or_else(|e| e.into_inner()).take() {
            break Err(format!("The microphone stopped: {e}"));
        }
        if got.lock().unwrap_or_else(|e| e.into_inner()).full() {
            break Ok(());
        }
        sh.level.store(peak.load(Ordering::Relaxed), Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(40));
    };
    drop(stream);
    sh.level.store(0, Ordering::Relaxed);
    result?;
    let out = std::mem::take(&mut got.lock().unwrap_or_else(|e| e.into_inner()).out);
    Ok(out)
}

fn transcribe(model: &[u8], audio: &[f32], words: &str) -> Result<String, String> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
    whisper_rs::install_logging_hooks();
    let ctx = WhisperContext::new_from_buffer_with_params(model, WhisperContextParameters::default()).map_err(|e| format!("The speech model could not load: {e}"))?;
    let mut st = ctx.create_state().map_err(|e| format!("The speech model could not start: {e}"))?;
    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    p.set_n_threads(threads as i32);
    p.set_language(Some("en"));
    p.set_no_context(true);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_special(false);
    p.set_print_timestamps(false);
    p.set_suppress_blank(true);
    if !words.is_empty() {
        p.set_initial_prompt(words);
    }
    st.full(p, audio).map_err(|e| format!("Transcription failed: {e}"))?;
    let mut text = String::new();
    for s in st.as_iter() {
        text.push_str(&s.to_string());
    }
    Ok(clean(&text))
}

/// Whisper marks silence and noise with bracketed tags ("[BLANK_AUDIO]", "(wind)"): drop them.
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The room's vocabulary for the initial prompt: item ids and agent names, short and deduplicated.
pub fn vocabulary<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let mut seen = Vec::<&str>::new();
    for w in words {
        let w = w.trim();
        if !w.is_empty() && !seen.contains(&w) && seen.len() < 40 {
            seen.push(w);
        }
    }
    if seen.is_empty() { String::new() } else { format!("Trio room. Names: {}.", seen.join(", ")) }
}

/// Where a model would be kept (for tests and the label).
#[allow(dead_code)]
pub fn path_in(dir: &Path, m: &Model) -> PathBuf {
    dir.join(m.file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(input: &[f32], from: u32, cap: usize) -> Vec<f32> {
        let mut d = Downsampler::new(from, cap);
        for &s in input {
            d.push(s);
        }
        d.out
    }

    #[test]
    fn downsampling_keeps_length_level_and_cap() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let out = down(&tone, 48_000, 1 << 20);
        assert_eq!(out.len(), 16_000);
        let peak = out.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((0.45..=0.5).contains(&peak), "a slow tone keeps its level: {peak}");
        assert_eq!(down(&[0.1, 0.2], 16_000, 10), vec![0.1, 0.2]);
        assert_eq!(down(&[1.0; 441], 44_100, 1 << 20).len(), 160);
        assert_eq!(down(&[0.5; 100], 8_000, 1 << 20).len(), 200, "a slow mic is repeated up");
        assert_eq!(down(&vec![0.0; 192_000], 192_000, 1_000).len(), 1_000, "memory stops at the cap");
    }

    #[test]
    fn a_model_that_fails_its_checksum_is_refused() {
        let dir = std::env::temp_dir().join(format!("trio-dictate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = path_in(&dir, &BASE);
        std::fs::write(&p, b"not a model").unwrap();
        assert!(checked(&p, &BASE).is_err());
        let fake = Model { id: "fake", label: "Fake", file: "x.bin", sha256: "c0535e4be2b79ffd93291305436bf889314e4a3faec05ecffcbb7df31ad9e51a", mb: 0 };
        std::fs::write(dir.join("x.bin"), b"Hello world!").unwrap();
        assert_eq!(checked(&dir.join("x.bin"), &fake).unwrap(), b"Hello world!");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stale_window_stops_listening_and_a_second_click_cannot_start_another() {
        let mut d = Dictation::default();
        // No worker starts (it would be the only thing that changes the phase): busy at once anyway.
        let mut held = None;
        d.toggle_with(|tx, _| held = Some(tx));
        assert_eq!(d.phase(), Phase::Preparing, "busy before any worker could set it");
        d.toggle_with(|_, _| panic!("a second dictation started"));
        let s = d.shared.clone().unwrap();
        assert!(s.stop.load(Ordering::Relaxed), "a second click stops, never starts a second dictation");
        // A finished worker returns the state to idle; a dropped window stops a running one.
        held.unwrap().send(Ok(None)).unwrap();
        assert_eq!(d.poll(), None);
        assert_eq!(d.phase(), Phase::Idle);
        let mut held = None;
        d.toggle_with(|tx, _| held = Some(tx));
        let s = d.shared.clone().unwrap();
        assert!(!s.stop.load(Ordering::Relaxed));
        drop(d);
        assert!(s.stop.load(Ordering::Relaxed), "closing the window stops the microphone");
    }

    #[test]
    fn tags_are_dropped_and_vocabulary_is_short() {
        assert_eq!(clean(" [BLANK_AUDIO] Rerun lot A (wind) now. "), "Rerun lot A now.");
        assert_eq!(clean("[MUSIC]"), "");
        assert_eq!(vocabulary(["PRG4", "claude", "PRG4", " "]), "Trio room. Names: PRG4, claude.");
        assert_eq!(vocabulary([]), "");
    }

    #[test]
    fn the_models_are_pinned() {
        for m in [&FAST, &BALANCED, &ACCURATE] {
            assert_eq!(m.sha256.len(), 64);
            assert!(m.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
            assert!(m.file.starts_with("ggml-") && m.file.ends_with(".bin"));
        }
        assert_eq!(model().id, BALANCED.id);
        assert_eq!(parse_model("fast").map(|m| m.id), Some(FAST.id));
        assert_eq!(parse_model("balanced").map(|m| m.id), Some(BALANCED.id));
        assert_eq!(parse_model("accurate").map(|m| m.id), Some(ACCURATE.id));
        assert_eq!(next_model(&FAST).id, BALANCED.id);
        assert_eq!(next_model(&BALANCED).id, ACCURATE.id);
        assert_eq!(next_model(&ACCURATE).id, FAST.id);
    }

    /// The real model on a real clip: `TRIO_DICTATION_MODEL_FILE` and `TRIO_DICTATION_WAV` (16 kHz
    /// mono 16-bit) name them, `TRIO_DICTATION_EXPECT` a phrase the text must hold. Run with --ignored.
    #[test]
    #[ignore]
    fn a_real_clip_is_transcribed() {
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
        let b = std::fs::read(var("TRIO_DICTATION_WAV")).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let audio: Vec<f32> = b[at..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
        let model = checked(Path::new(&var("TRIO_DICTATION_MODEL_FILE")), &BASE).expect("the pinned base.en model");
        let t = std::time::Instant::now();
        let text = transcribe(&model, &audio, &vocabulary(["lot A", "PRG4", "rerun"])).unwrap();
        eprintln!("{:.1} s of audio in {} ms: {text}", audio.len() as f32 / 16_000.0, t.elapsed().as_millis());
        assert!(text.to_lowercase().contains(&var("TRIO_DICTATION_EXPECT").to_lowercase()), "{text}");
    }
}

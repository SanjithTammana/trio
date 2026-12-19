//! SHA-256-verified self-updater for Trio (`trio update [--check|--apply] [--json]`).
//!
//! Queries GitHub Releases for `SanjithTammana/trio` via `gh` (pinned to `github.com`),
//! verifies the downloaded asset against `SHA256SUMS.txt` using pure-Rust FIPS 180-4
//! SHA-256, and fails closed if the checksum file or entry is missing or mismatched.

use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const REPO: &str = "SanjithTammana/trio";
const GH_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_JSON_BYTES: usize = 512 * 1024;
const MAX_SUMS_BYTES: u64 = 64 * 1024;
const MAX_ASSET_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub current_version: String,
    pub latest_tag: String,
    pub update_available: bool,
    pub asset: Option<String>,
    pub release_url: Option<String>,
    pub applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attestation_verified: Option<bool>,
    pub message: String,
}

/// Parse `vX.Y.Z` or `X.Y.Z` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let s = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let s = s.split('-').next()?;
    let mut parts = s.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Return `true` when `latest` is strictly newer than `current`.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

/// Expected release asset filename matching `.github/workflows/release.yml`.
pub fn target_asset_name(tag: &str, os: &str, arch: &str) -> Option<String> {
    let triple = match (os, arch) {
        ("windows", "x86_64") => return Some(format!("trio-{tag}-x86_64-pc-windows-msvc-setup.exe")),
        ("windows", "aarch64") => return Some(format!("trio-{tag}-aarch64-pc-windows-msvc-setup.exe")),
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        _ => return None,
    };
    Some(format!("trio-{tag}-{triple}.tar.gz"))
}

/// Parse `<64-hex>  <filename>` or `<64-hex> *<filename>` from `SHA256SUMS.txt`.
pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((hash, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let candidate = rest.trim().trim_start_matches('*');
        let base = candidate.rsplit(['/', '\\']).next().unwrap_or(candidate);
        if base == filename
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Pure-Rust FIPS 180-4 SHA-256 returning lowercase 64-character hex.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

fn drain_bounded<R: Read + Send + 'static>(pipe: Option<R>, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let Some(mut r) = pipe else { return Vec::new() };
        let mut kept = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = r.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if kept.len() <= cap {
                let need = (cap + 1).saturating_sub(kept.len()).min(n);
                kept.extend_from_slice(&chunk[..need]);
            }
        }
        kept
    })
}

fn run_bin(bin: &Path, args: &[&str], env_host: Option<&str>) -> Result<(bool, Vec<u8>, String), String> {
    let mut cmd = crate::sys::command(bin);
    if let Some(h) = env_host {
        cmd.env("GH_HOST", h);
    }
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    let out_h = drain_bounded(child.stdout.take(), MAX_JSON_BYTES);
    let err_h = drain_bounded(child.stderr.take(), 64 * 1024);
    let deadline = Instant::now() + GH_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} timed out after {}s", bin.display(), GH_TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => break Err(e.to_string()),
        }
    }?;
    let out = out_h.join().unwrap_or_default();
    let err = String::from_utf8_lossy(&err_h.join().unwrap_or_default()).into_owned();
    Ok((status.success(), out, err))
}

/// Check GitHub Releases for a newer version of Trio.
pub fn check_update() -> Result<UpdateStatus, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let gh = crate::tools::find_in_path("gh")
        .ok_or("`gh` CLI not found on PATH (install GitHub CLI to check/apply updates)")?;
    let (ok, out, err) = run_bin(
        &gh,
        &["release", "view", "--repo", REPO, "--json", "tagName,url,assets"],
        Some("github.com"),
    )?;
    if !ok {
        return Err(err.lines().next().unwrap_or("gh release view failed").to_string());
    }
    if out.len() > MAX_JSON_BYTES {
        return Err("release metadata exceeded 512 KiB".into());
    }
    let val: serde_json::Value = serde_json::from_slice(&out).map_err(|e| format!("parse release json: {e}"))?;
    let tag = val["tagName"].as_str().ok_or("release metadata missing tagName")?.to_string();
    let url = val["url"].as_str().map(str::to_string);
    let asset = target_asset_name(&tag, std::env::consts::OS, std::env::consts::ARCH);
    let avail = is_newer(&current, &tag);
    let msg = if avail {
        format!("update available: v{current} -> {tag}")
    } else {
        format!("already up to date (v{current}, latest {tag})")
    };
    Ok(UpdateStatus {
        current_version: current,
        latest_tag: tag,
        update_available: avail,
        asset,
        release_url: url,
        applied: false,
        sha256: None,
        attestation_verified: None,
        message: msg,
    })
}

fn read_capped(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > cap {
        return Err(format!("{} missing or exceeds {cap} bytes", path.display()));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    std::io::Read::read_to_end(&mut f.take(cap + 1), &mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > cap {
        return Err(format!("{} exceeded {cap} bytes", path.display()));
    }
    Ok(bytes)
}

struct TempStage(PathBuf);
impl Drop for TempStage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn create_private_stage() -> Result<TempStage, String> {
    use std::hash::{BuildHasher, RandomState};
    let base = std::env::temp_dir();
    for attempt in 0..8u64 {
        let rand = RandomState::new().hash_one((std::process::id(), attempt));
        let dir = base.join(format!("trio-upd-{rand:016x}"));
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Ok(TempStage(dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("create staging dir: {e}")),
        }
    }
    Err("could not create unique private staging directory".into())
}

/// Download, SHA-256 verify, and install the latest Trio release.
pub fn apply_update() -> Result<UpdateStatus, String> {
    let mut st = check_update()?;
    if !st.update_available {
        return Ok(st);
    }
    let asset = st
        .asset
        .clone()
        .ok_or_else(|| format!("no prebuilt release asset for {}/{}", std::env::consts::OS, std::env::consts::ARCH))?;
    let gh = crate::tools::find_in_path("gh").ok_or("`gh` CLI not found on PATH")?;

    let stage = create_private_stage()?;
    let tmp_dir = &stage.0;
    let tmp_str = tmp_dir.display().to_string();

    let (ok, _out, err) = run_bin(
        &gh,
        &[
            "release",
            "download",
            &st.latest_tag,
            "--repo",
            REPO,
            "--pattern",
            &asset,
            "--pattern",
            "SHA256SUMS.txt",
            "--dir",
            &tmp_str,
        ],
        Some("github.com"),
    )?;
    if !ok {
        return Err(err.lines().next().unwrap_or("gh release download failed").to_string());
    }

    let sums_bytes = read_capped(&tmp_dir.join("SHA256SUMS.txt"), MAX_SUMS_BYTES)?;
    let sums_text = String::from_utf8(sums_bytes).map_err(|_| "SHA256SUMS.txt is not valid UTF-8")?;
    let expected = parse_sha256sums(&sums_text, &asset)
        .ok_or_else(|| format!("SHA256SUMS.txt has no entry for {asset}"))?;
    let asset_path = tmp_dir.join(&asset);
    let asset_bytes = read_capped(&asset_path, MAX_ASSET_BYTES)?;
    let actual = sha256_hex(&asset_bytes);
    if actual != expected {
        return Err(format!("SHA-256 mismatch for {asset}: expected {expected}, got {actual}"));
    }

    let attested = verify_attestation(&asset_path)?;
    install_verified_asset(&asset_path, tmp_dir)?;

    st.applied = true;
    st.sha256 = Some(actual);
    st.attestation_verified = Some(attested);
    st.message = if attested {
        format!("updated to {} (SHA-256 + GitHub SLSA attestation verified)", st.latest_tag)
    } else {
        format!("updated to {} (SHA-256 verified; no attestation present)", st.latest_tag)
    };
    Ok(st)
}

fn classify_attestation_result(ok: bool, stderr: &str) -> Result<bool, String> {
    if ok {
        return Ok(true);
    }
    let low = stderr.to_ascii_lowercase();
    if low.contains("unknown command \"attestation\"")
        || low.contains("no attestations found")
        || low.contains("could not find any attestations")
        || low.contains("404")
    {
        return Ok(false);
    }
    Err(format!(
        "GitHub artifact attestation verification failed: {}",
        stderr.trim()
    ))
}

fn verify_attestation(asset_path: &Path) -> Result<bool, String> {
    let Some(gh) = crate::tools::find_in_path("gh") else {
        return Ok(false);
    };
    let (ok, _out, err) = run_bin(
        &gh,
        &[
            "attestation",
            "verify",
            &asset_path.display().to_string(),
            "-R",
            REPO,
            "--signer-workflow",
            ".github/workflows/release.yml",
        ],
        None,
    )?;
    classify_attestation_result(ok, &err)
}

#[cfg(windows)]
fn install_verified_asset(asset_path: &Path, _tmp_dir: &Path) -> Result<(), String> {
    let (ok, _out, err) = run_bin(
        asset_path,
        &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
        None,
    )?;
    if !ok {
        return Err(format!("installer failed: {}", err.trim()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn install_verified_asset(asset_path: &Path, tmp_dir: &Path) -> Result<(), String> {
    let extract_dir = tmp_dir.join("extract");
    std::fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;
    let tar = crate::tools::find_in_path("tar").ok_or("`tar` not found on PATH")?;
    let (ok, _out, err) = run_bin(
        &tar,
        &[
            "-xzf",
            &asset_path.display().to_string(),
            "-C",
            &extract_dir.display().to_string(),
        ],
        None,
    )?;
    if !ok {
        return Err(format!("tar extract failed: {}", err.trim()));
    }
    let exe_dir = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .map(PathBuf::from)
        .ok_or("cannot determine executable directory")?;
    let inner = std::fs::read_dir(&extract_dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .find(|e| e.path().is_dir())
        .map(|e| e.path())
        .ok_or("extracted archive missing inner folder")?;
    if !inner.join("trio").is_file() {
        return Err("extracted archive missing `trio` binary".into());
    }
    let _lock = crate::oslock::hold(&exe_dir.join(".trio-update.lock"), Duration::from_secs(5))?;
    for name in ["trio", "trio-start", "trio-app"] {
        let src = inner.join(name);
        if src.is_file() {
            let dst = exe_dir.join(name);
            let tmp = crate::sys::temp_beside(&dst);
            std::fs::copy(&src, &tmp).map_err(|e| e.to_string())?;
            crate::sys::replace(&tmp, &dst).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// CLI entry point for `trio update [--check|--apply] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut apply = false;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--apply" => apply = true,
            "--check" => apply = false,
            "--json" => json_out = true,
            _ => return Err("usage: trio update [--check|--apply] [--json]".into()),
        }
    }
    let st = if apply { apply_update()? } else { check_update()? };
    if json_out {
        println!("{}", serde_json::to_string_pretty(&st).map_err(|e| e.to_string())?);
    } else {
        println!("{}", st.message);
        if let Some(a) = &st.asset {
            println!("  asset: {a}");
        }
        if let Some(h) = &st.sha256 {
            println!("  sha256: {h}");
        }
        if st.update_available && !st.applied {
            println!("  run `trio update --apply` to download, verify SHA-256, and install.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn semver_asset_and_checksum_parsing() {
        assert_eq!(parse_semver("v0.3.0"), Some((0, 3, 0)));
        assert!(is_newer("0.2.0", "v0.3.0"));
        assert!(!is_newer("0.3.0", "v0.3.0"));
        assert!(!is_newer("0.4.0", "v0.3.0"));

        assert_eq!(
            target_asset_name("v0.3.0", "windows", "x86_64").as_deref(),
            Some("trio-v0.3.0-x86_64-pc-windows-msvc-setup.exe")
        );
        assert_eq!(
            target_asset_name("v0.3.0", "linux", "x86_64").as_deref(),
            Some("trio-v0.3.0-x86_64-unknown-linux-gnu.tar.gz")
        );

        let sums = "\n\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  trio-v0.3.0-x86_64-pc-windows-msvc-setup.exe\n";
        assert_eq!(
            parse_sha256sums(sums, "trio-v0.3.0-x86_64-pc-windows-msvc-setup.exe").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert!(parse_sha256sums(sums, "other.zip").is_none());
    }

    #[test]
    fn classify_attestation_handles_pass_fallback_and_mismatch() {
        assert!(classify_attestation_result(true, "").unwrap());
        assert!(!classify_attestation_result(false, "no attestations found for sha256:abc").unwrap());
        assert!(!classify_attestation_result(false, "unknown command \"attestation\" for \"gh\"").unwrap());
        assert!(classify_attestation_result(false, "failed to verify: signer workflow mismatch").is_err());
    }
}

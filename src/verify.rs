//! Reusable deterministic verification, security screening, formal-proof, and
//! empirical time/space complexity engine for Trio rooms.
//!
//! All external programs are launched via `crate::sys::command` (never `Command::new`
//! or a shell) so `tests/guards.rs` and `clippy.toml` invariants stay intact.

use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const MAX_CSV_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TOOL_OUTPUT_BYTES: usize = 64 * 1024;
const TOOL_TIMEOUT: Duration = Duration::from_secs(60);
const VALID_STAGES: [&str; 5] = ["lint", "test", "security", "prove", "complexity"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ComplexityClass {
    Constant,
    Log,
    Sublinear,
    Linear,
    Linearithmic,
    Quadratic,
    CubicOrWorse,
}

impl ComplexityClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Constant => "O(1)",
            Self::Log => "O(log n)",
            Self::Sublinear => "O(n^k)",
            Self::Linear => "O(n)",
            Self::Linearithmic => "O(n log n)",
            Self::Quadratic => "O(n^2)",
            Self::CubicOrWorse => "O(n^3+)",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "o(1)" | "constant" | "1" => Some(Self::Constant),
            "o(log n)" | "o(logn)" | "log" => Some(Self::Log),
            "o(n^k)" | "o(sqrt(n))" | "sublinear" => Some(Self::Sublinear),
            "o(n)" | "linear" | "n" => Some(Self::Linear),
            "o(n log n)" | "o(nlogn)" | "linearithmic" | "nlogn" => Some(Self::Linearithmic),
            "o(n^2)" | "o(n2)" | "quadratic" | "n2" => Some(Self::Quadratic),
            "o(n^3)" | "o(n^3+)" | "cubic" => Some(Self::CubicOrWorse),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ComplexitySample {
    pub n: f64,
    pub time_ns: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_bytes: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComplexityFit {
    pub class: String,
    pub exponent: f64,
    pub r_squared: f64,
    pub samples: usize,
    #[serde(skip)]
    pub kind: ComplexityClass,
}

#[derive(Debug, Clone, Serialize)]
pub struct CsvFitReport {
    pub passed: bool,
    pub time: ComplexityFit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<ComplexityFit>,
    pub violations: Vec<String>,
}

fn r_squared(xs: &[f64], ys: &[f64]) -> Option<(f64, f64)> {
    let count = xs.len() as f64;
    let mean_x = xs.iter().sum::<f64>() / count;
    let mean_y = ys.iter().sum::<f64>() / count;
    let mut sxx = 0.0_f64;
    let mut sxy = 0.0_f64;
    let mut syy = 0.0_f64;
    for (x, y) in xs.iter().zip(ys.iter()) {
        let dx = x - mean_x;
        let dy = y - mean_y;
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
    }
    if sxx <= 1e-12 {
        return None;
    }
    if syy <= 1e-12 {
        return Some((0.0, 1.0));
    }
    let slope = sxy / sxx;
    let r2 = ((sxy * sxy) / (sxx * syy)).clamp(0.0, 1.0);
    Some((slope, r2))
}

/// Fit an empirical scaling curve `(n, value)` using log-log regression (`y ~ c * n^k`)
/// and direct comparison against `y ~ a + b * ln(n)` to separate `O(log n)` from `O(n^k)`.
pub fn fit_complexity(samples: &[(f64, f64)]) -> Option<ComplexityFit> {
    let valid: Vec<(f64, f64)> = samples
        .iter()
        .copied()
        .filter(|(n, y)| n.is_finite() && y.is_finite() && *n > 1.0 && *y > 0.0)
        .collect();
    if valid.len() < 3 {
        return None;
    }

    let ln_n: Vec<f64> = valid.iter().map(|(n, _)| n.ln()).collect();
    let ln_y: Vec<f64> = valid.iter().map(|(_, y)| y.ln()).collect();
    let raw_y: Vec<f64> = valid.iter().map(|(_, y)| *y).collect();

    let (raw_slope, r2) = r_squared(&ln_n, &ln_y)?;
    let slope = raw_slope.max(0.0);
    if slope == 0.0 && r2 == 1.0 {
        return Some(ComplexityFit {
            class: ComplexityClass::Constant.as_str().to_string(),
            exponent: 0.0,
            r_squared: 1.0,
            samples: valid.len(),
            kind: ComplexityClass::Constant,
        });
    }

    let kind = if slope < 0.12 {
        ComplexityClass::Constant
    } else if slope < 0.45 {
        let log_r2 = r_squared(&ln_n, &raw_y).map(|(_, r)| r).unwrap_or(0.0);
        if log_r2 >= 0.90 && log_r2 + 0.02 >= r2 {
            ComplexityClass::Log
        } else {
            ComplexityClass::Sublinear
        }
    } else if slope < 0.85 {
        ComplexityClass::Sublinear
    } else if slope < 1.08 {
        ComplexityClass::Linear
    } else if slope < 1.55 {
        let nlogn_spread = normalized_spread(&valid, |(n, y)| y / (n * n.ln()));
        let linear_spread = normalized_spread(&valid, |(n, y)| y / n);
        if nlogn_spread <= linear_spread * 1.15 {
            ComplexityClass::Linearithmic
        } else {
            ComplexityClass::Quadratic
        }
    } else if slope < 2.45 {
        ComplexityClass::Quadratic
    } else {
        ComplexityClass::CubicOrWorse
    };

    Some(ComplexityFit {
        class: kind.as_str().to_string(),
        exponent: (slope * 1000.0).round() / 1000.0,
        r_squared: (r2 * 1000.0).round() / 1000.0,
        samples: valid.len(),
        kind,
    })
}

fn normalized_spread(pts: &[(f64, f64)], f: impl Fn((f64, f64)) -> f64) -> f64 {
    let vals: Vec<f64> = pts
        .iter()
        .copied()
        .map(f)
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect();
    if vals.is_empty() {
        return f64::INFINITY;
    }
    let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max = vals.iter().copied().fold(0.0_f64, f64::max);
    if min <= 0.0 {
        f64::INFINITY
    } else {
        max / min
    }
}

/// Parse `n,time_ns[,space_bytes]` CSV lines (skipping blank lines, `#` comments, and header row).
pub fn parse_scaling_csv(text: &str) -> Vec<ComplexitySample> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if parts.len() < 2 {
            continue;
        }
        let Ok(n) = parts[0].parse::<f64>() else {
            continue;
        };
        let Ok(time_ns) = parts[1].parse::<f64>() else {
            continue;
        };
        let space_bytes = parts.get(2).and_then(|s| s.parse::<f64>().ok());
        out.push(ComplexitySample { n, time_ns, space_bytes });
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct StageResult {
    pub stage: String,
    pub tool: String,
    pub status: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub root: String,
    pub ecosystem: String,
    pub passed: bool,
    pub stages: Vec<StageResult>,
}

/// Validate an optional stage selector name.
pub fn validate_stage(stage: &str) -> Result<&'static str, String> {
    VALID_STAGES
        .iter()
        .copied()
        .find(|s| s.eq_ignore_ascii_case(stage.trim()))
        .ok_or_else(|| format!("unknown stage `{stage}` (expected one of: {})", VALID_STAGES.join(", ")))
}

/// CLI entry point for `trio verify`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut stage_filter: Option<String> = None;
    let mut fit_csv: Option<String> = None;
    let mut max_time: Option<ComplexityClass> = None;
    let mut max_space: Option<ComplexityClass> = None;
    let mut do_fault_check = false;
    let mut json_out = false;
    let mut emit_bundle = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_out = true,
            "--bundle" => emit_bundle = true,
            "--fault-check" => do_fault_check = true,
            "--stage" => {
                i += 1;
                let raw = args.get(i).ok_or("--stage requires a value")?;
                stage_filter = Some(validate_stage(raw)?.to_string());
            }
            "--fit-csv" => {
                i += 1;
                fit_csv = Some(args.get(i).ok_or("--fit-csv requires a path")?.clone());
            }
            "--max-time" => {
                i += 1;
                let raw = args.get(i).ok_or("--max-time requires a complexity class")?;
                max_time = Some(
                    ComplexityClass::parse(raw)
                        .ok_or_else(|| format!("unknown complexity class: {raw}"))?,
                );
            }
            "--max-space" => {
                i += 1;
                let raw = args.get(i).ok_or("--max-space requires a complexity class")?;
                max_space = Some(
                    ComplexityClass::parse(raw)
                        .ok_or_else(|| format!("unknown complexity class: {raw}"))?,
                );
            }
            s if s.starts_with('-') => return Err(usage().into()),
            _ if room_arg.is_none() => room_arg = Some(args[i].clone()),
            _ => return Err(usage().into()),
        }
        i += 1;
    }

    if do_fault_check {
        let report = fault_check()?;
        if json_out {
            println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        } else {
            println!(
                "fault-check -> {} ({} cases)",
                if report.passed { "PASS" } else { "FAIL" },
                report.cases.len()
            );
            for c in &report.cases {
                println!("  [{}] {}: {}", if c.detected { "OK" } else { "MISS" }, c.name, c.detail);
            }
        }
        return if report.passed {
            Ok(())
        } else {
            Err("one or more planted faults were not detected".into())
        };
    }

    if let Some(csv_path) = fit_csv {
        if stage_filter.is_some() {
            return Err("--stage cannot be combined with --fit-csv".into());
        }
        let report = fit_csv_report(Path::new(&csv_path), max_time, max_space)?;
        if json_out {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        } else {
            println!(
                "time: {} (exp={}, R^2={}, n={})",
                report.time.class, report.time.exponent, report.time.r_squared, report.time.samples
            );
            if let Some(sf) = &report.space {
                println!(
                    "space: {} (exp={}, R^2={}, n={})",
                    sf.class, sf.exponent, sf.r_squared, sf.samples
                );
            }
            for v in &report.violations {
                println!("violation: {v}");
            }
        }
        return if report.passed {
            Ok(())
        } else {
            Err(report.violations.join("; "))
        };
    }

    if max_time.is_some() || max_space.is_some() {
        return Err("--max-time and --max-space require --fit-csv <path>".into());
    }

    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let report = run_stages(&root, stage_filter.as_deref())?;
    let bundle_info = if emit_bundle {
        Some(write_proof_bundle(&root, &report, None)?)
    } else {
        None
    };
    if json_out {
        let out = if let Some((ref path, ref bundle)) = bundle_info {
            serde_json::to_string_pretty(&serde_json::json!({
                "report": report,
                "bundle_path": path.display().to_string(),
                "bundle": bundle,
            }))
            .map_err(|e| e.to_string())?
        } else {
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        };
        println!("{out}");
    } else {
        println!(
            "{} ({}) -> {}",
            report.root,
            report.ecosystem,
            if report.passed { "PASS" } else { "FAIL" }
        );
        for s in &report.stages {
            println!("  [{}] {}: {} ({})", s.status, s.stage, s.tool, s.summary);
        }
        if let Some((path, bundle)) = &bundle_info {
            println!("  proof-bundle: {} (sha256: {})", path.display(), bundle.digest_sha256);
        }
    }
    if report.passed {
        Ok(())
    } else {
        Err("one or more verification stages failed".into())
    }
}

fn usage() -> &'static str {
    "usage: trio verify [room-dir] [--stage <lint|test|security|prove|complexity>] [--fit-csv <path> [--max-time <O(n)>] [--max-space <O(n)>]] [--fault-check] [--bundle] [--json]"
}

#[derive(Debug, Clone, Serialize)]
pub struct ProofBundle {
    pub schema: &'static str,
    pub generated_at: String,
    pub git_sha: String,
    pub tree_hash: String,
    pub passed: bool,
    pub stages: Vec<StageResult>,
    pub digest_sha256: String,
}

fn git_rev(root: &Path, rev: &str) -> String {
    let mut cmd = crate::sys::hidden("git");
    cmd.args(["rev-parse", rev])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if s.is_empty() { "unknown".into() } else { s }
        }
        _ => "unknown".into(),
    }
}

/// Write a tamper-evident SHA-256-digested proof bundle summarizing a verification run.
pub fn write_proof_bundle(
    room_root: &Path,
    report: &VerifyReport,
    out_path: Option<&Path>,
) -> Result<(PathBuf, ProofBundle), String> {
    let git_sha = git_rev(room_root, "HEAD");
    let tree_hash = git_rev(room_root, "HEAD^{tree}");
    let schema = "trio.proof-bundle/v1";
    let canonical = serde_json::json!({
        "schema": schema,
        "git_sha": git_sha,
        "tree_hash": tree_hash,
        "passed": report.passed,
        "stages": report.stages,
    });
    let canonical_bytes = serde_json::to_vec(&canonical).map_err(|e| e.to_string())?;
    let digest_sha256 = crate::update::sha256_hex(&canonical_bytes);
    let bundle = ProofBundle {
        schema,
        generated_at: chrono::Utc::now().to_rfc3339(),
        git_sha,
        tree_hash,
        passed: report.passed,
        stages: report.stages.clone(),
        digest_sha256,
    };

    let dest = match out_path {
        Some(p) => p.to_path_buf(),
        None => {
            let trio_dir = room_root.join(".trio");
            std::fs::create_dir_all(&trio_dir).map_err(|e| e.to_string())?;
            trio_dir.join("proof-bundle.json")
        }
    };
    let raw = serde_json::to_vec_pretty(&bundle).map_err(|e| e.to_string())?;
    crate::sys::write_atomic(&dest, &raw).map_err(|e| e.to_string())?;
    Ok((dest, bundle))
}

#[derive(Debug, Clone, Serialize)]
pub struct FaultCase {
    pub name: &'static str,
    pub detected: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FaultCheckReport {
    pub passed: bool,
    pub cases: Vec<FaultCase>,
}

/// Planted-fault self-test proving Trio's own verifiers actually fail on injected defects.
pub fn fault_check() -> Result<FaultCheckReport, String> {
    let mut cases = Vec::new();

    // 1. Quadratic scaling CSV must be rejected when max_time is O(n).
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!("trio-fault-{}-{nanos}.csv", std::process::id()));
    let csv = "n,time_ms\n10,1.0\n20,4.0\n40,16.0\n80,64.0\n160,256.0\n320,1024.0\n";
    std::fs::write(&tmp, csv).map_err(|e| format!("write temp csv: {e}"))?;
    let fit = fit_csv_report(&tmp, Some(ComplexityClass::Linear), None);
    let _ = std::fs::remove_file(&tmp);
    match fit {
        Ok(r) => {
            let detected = !r.passed && !r.violations.is_empty();
            cases.push(FaultCase {
                name: "complexity_rejects_quadratic_as_linear",
                detected,
                detail: format!("fitted {} (passed={}, violations={})", r.time.class, r.passed, r.violations.len()),
            });
        }
        Err(e) => {
            cases.push(FaultCase {
                name: "complexity_rejects_quadratic_as_linear",
                detected: false,
                detail: format!("unexpected error: {e}"),
            });
        }
    }

    // 2. Invalid stage name must be rejected.
    let stage_err = validate_stage("bogus_stage");
    cases.push(FaultCase {
        name: "validate_stage_rejects_unknown",
        detected: stage_err.is_err(),
        detail: if stage_err.is_err() {
            "rejected bogus_stage as expected".into()
        } else {
            "accepted invalid stage!".into()
        },
    });

    // 3. Reparse-point scanner must fail closed when cap is exhausted.
    let cap_dir = std::env::temp_dir().join(format!("trio-fault-cap-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&cap_dir).map_err(|e| e.to_string())?;
    for i in 0..3 {
        let _ = std::fs::write(cap_dir.join(format!("f{i}.txt")), "x");
    }
    let scan_res = crate::sys::has_reparse_points(&cap_dir, 1);
    let _ = std::fs::remove_dir_all(&cap_dir);
    cases.push(FaultCase {
        name: "reparse_scan_fails_closed_at_cap",
        detected: scan_res.is_err(),
        detail: if scan_res.is_err() {
            "refused partial scan at cap".into()
        } else {
            "returned partial scan as success!".into()
        },
    });

    let passed = cases.iter().all(|c| c.detected);
    Ok(FaultCheckReport { passed, cases })
}

/// Read a scaling CSV (capped at 4 MiB) and fit empirical time/space complexity without printing.
pub fn fit_csv_report(
    csv_path: &Path,
    max_time: Option<ComplexityClass>,
    max_space: Option<ComplexityClass>,
) -> Result<CsvFitReport, String> {
    let meta = std::fs::metadata(csv_path).map_err(|e| format!("{}: {e}", csv_path.display()))?;
    if meta.len() > MAX_CSV_BYTES {
        return Err(format!(
            "{} exceeded {MAX_CSV_BYTES} byte limit",
            csv_path.display()
        ));
    }
    let raw = std::fs::read_to_string(csv_path).map_err(|e| format!("{}: {e}", csv_path.display()))?;
    let samples = parse_scaling_csv(&raw);
    let time_pts: Vec<(f64, f64)> = samples.iter().map(|s| (s.n, s.time_ns)).collect();
    let space_pts: Vec<(f64, f64)> = samples
        .iter()
        .filter_map(|s| s.space_bytes.map(|b| (s.n, b)))
        .collect();

    let time_fit = fit_complexity(&time_pts)
        .ok_or_else(|| "need at least 3 valid (n > 1, time_ns > 0) rows to fit time complexity".to_string())?;
    let space_fit = fit_complexity(&space_pts);

    let mut passed = true;
    let mut violations = Vec::new();
    if let Some(budget) = max_time
        && time_fit.kind > budget
    {
        passed = false;
        violations.push(format!(
            "time complexity {} exceeds budget {}",
            time_fit.class,
            budget.as_str()
        ));
    }
    if let Some(budget) = max_space {
        match &space_fit {
            None => {
                passed = false;
                violations.push(format!(
                    "--max-space {} requested but CSV lacked 3 valid space_bytes rows",
                    budget.as_str()
                ));
            }
            Some(sf) if sf.kind > budget => {
                passed = false;
                violations.push(format!(
                    "space complexity {} exceeds budget {}",
                    sf.class,
                    budget.as_str()
                ));
            }
            _ => {}
        }
    }

    Ok(CsvFitReport {
        passed,
        time: time_fit,
        space: space_fit,
        violations,
    })
}

fn read_bounded<R: Read + Send + 'static>(pipe: Option<R>, cap: usize) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let Some(r) = pipe else {
            return String::new();
        };
        let mut buf = Vec::new();
        let _ = r.take(cap as u64).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

fn run_tool(
    root: &Path,
    disabled: &[String],
    stage: &str,
    bin: &str,
    args: &[&str],
    hint: &str,
) -> StageResult {
    if crate::tools::is_disabled(disabled, bin) {
        return StageResult {
            stage: stage.into(),
            tool: bin.into(),
            status: "disabled".into(),
            summary: format!("{bin} disabled in .trio/room.toml"),
            install_hint: None,
        };
    }
    let Some(resolved) = crate::tools::find_in_path(bin) else {
        return StageResult {
            stage: stage.into(),
            tool: bin.into(),
            status: "skipped".into(),
            summary: format!("{bin} not found on PATH"),
            install_hint: Some(hint.into()),
        };
    };
    let mut cmd = crate::sys::command(&resolved);
    cmd.args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return StageResult {
                stage: stage.into(),
                tool: bin.into(),
                status: "failed".into(),
                summary: e.to_string(),
                install_hint: None,
            };
        }
    };

    let out_handle = read_bounded(child.stdout.take(), MAX_TOOL_OUTPUT_BYTES);
    let err_handle = read_bounded(child.stderr.take(), MAX_TOOL_OUTPUT_BYTES);
    let deadline = Instant::now() + TOOL_TIMEOUT;

    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                // Do not block on pipe reader threads if a grandchild keeps stdout/stderr open.
                return StageResult {
                    stage: stage.into(),
                    tool: bin.into(),
                    status: "failed".into(),
                    summary: format!("timed out after {}s", TOOL_TIMEOUT.as_secs()),
                    install_hint: None,
                };
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => break Err(e.to_string()),
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();

    match status {
        Ok(st) if st.success() => StageResult {
            stage: stage.into(),
            tool: bin.into(),
            status: "passed".into(),
            summary: "ok".into(),
            install_hint: None,
        },
        Ok(_) => {
            let detail = stderr
                .lines()
                .chain(stdout.lines())
                .find(|l| !l.trim().is_empty())
                .unwrap_or("non-zero exit")
                .trim()
                .chars()
                .take(180)
                .collect();
            StageResult {
                stage: stage.into(),
                tool: bin.into(),
                status: "failed".into(),
                summary: detail,
                install_hint: None,
            }
        }
        Err(msg) => StageResult {
            stage: stage.into(),
            tool: bin.into(),
            status: "failed".into(),
            summary: msg,
            install_hint: None,
        },
    }
}

fn detect_ecosystem(root: &Path) -> &'static str {
    if root.join("Cargo.toml").is_file() {
        "rust"
    } else if root.join("package.json").is_file() {
        "node"
    } else if root.join("pyproject.toml").is_file() || root.join("requirements.txt").is_file() {
        "python"
    } else {
        "generic"
    }
}

fn include_stage(filter: Option<&str>, stage: &str) -> bool {
    filter.is_none_or(|f| f.eq_ignore_ascii_case(stage))
}

/// Run deterministic lint, test, security, formal-proof, and complexity stages in `root`.
pub fn run_stages(root: &Path, stage_filter: Option<&str>) -> Result<VerifyReport, String> {
    let validated = match stage_filter {
        Some(s) => Some(validate_stage(s)?),
        None => None,
    };
    let cfg = crate::spend::read_room_cfg(root)?;
    let disabled = &cfg.disabled_tools;
    let ecosystem = detect_ecosystem(root);
    let mut stages = Vec::new();

    if include_stage(validated, "lint") {
        match ecosystem {
            "rust" => stages.push(run_tool(
                root,
                disabled,
                "lint",
                "cargo",
                &["clippy", "--all-targets", "--", "-D", "warnings"],
                "install Rust toolchain",
            )),
            "node" => stages.push(run_tool(
                root,
                disabled,
                "lint",
                "biome",
                &["check", "."],
                "npm i -D @biomejs/biome",
            )),
            "python" => stages.push(run_tool(
                root,
                disabled,
                "lint",
                "ruff",
                &["check", "."],
                "uv tool install ruff",
            )),
            _ => stages.push(run_tool(
                root,
                disabled,
                "lint",
                "ast-grep",
                &["scan"],
                "cargo install ast-grep",
            )),
        }
    }

    if include_stage(validated, "test") {
        match ecosystem {
            "rust" => stages.push(run_tool(
                root,
                disabled,
                "test",
                "cargo",
                &["test"],
                "install Rust toolchain",
            )),
            "node" => stages.push(run_tool(
                root,
                disabled,
                "test",
                "npm",
                &["test", "--if-present"],
                "install Node.js",
            )),
            "python" => stages.push(run_tool(
                root,
                disabled,
                "test",
                "pytest",
                &["-q"],
                "uv tool install pytest",
            )),
            _ => stages.push(StageResult {
                stage: "test".into(),
                tool: "none".into(),
                status: "skipped".into(),
                summary: "no recognized test manifest".into(),
                install_hint: None,
            }),
        }
    }

    if include_stage(validated, "security") {
        stages.push(run_tool(
            root,
            disabled,
            "security",
            "gitleaks",
            &["detect", "--no-git", "--source", "."],
            "brew install gitleaks / winget install Gitleaks.Gitleaks",
        ));
        stages.push(run_tool(
            root,
            disabled,
            "security",
            "osv-scanner",
            &["scan", "--offline", "--recursive", "."],
            "install osv-scanner with a local offline vulnerability DB",
        ));
        let local_rules = [".opengrep.yml", ".semgrep.yml"]
            .into_iter()
            .find(|p| root.join(p).is_file());
        if let Some(cfg) = local_rules {
            stages.push(run_tool(
                root,
                disabled,
                "security",
                "opengrep",
                &["scan", "--error", "--quiet", "--config", cfg, "."],
                "install OpenGrep / Semgrep CE",
            ));
        } else {
            stages.push(StageResult {
                stage: "security".into(),
                tool: "opengrep".into(),
                status: "skipped".into(),
                summary: "no local .opengrep.yml or .semgrep.yml ruleset found (offline mode)".into(),
                install_hint: Some("add .opengrep.yml to enable offline SAST rules".into()),
            });
        }
    }

    if include_stage(validated, "prove") {
        if ecosystem == "rust" {
            stages.push(run_tool(
                root,
                disabled,
                "prove",
                "cargo-kani",
                &["kani"],
                "cargo install --locked kani-verifier && cargo kani setup",
            ));
            stages.push(run_tool(
                root,
                disabled,
                "prove",
                "cargo-mutants",
                &["mutants", "--no-shuffle"],
                "cargo install cargo-mutants",
            ));
        } else {
            stages.push(StageResult {
                stage: "prove".into(),
                tool: "kani/proptest".into(),
                status: "skipped".into(),
                summary: format!("no built-in formal prover configured for {ecosystem}"),
                install_hint: None,
            });
        }
    }

    if include_stage(validated, "complexity") {
        let csv = root.join(".trio").join("complexity.csv");
        if csv.is_file() {
            match fit_csv_report(&csv, None, None) {
                Ok(fit) => stages.push(StageResult {
                    stage: "complexity".into(),
                    tool: "fit_complexity".into(),
                    status: "passed".into(),
                    summary: format!(
                        "time {} (exp={}, R^2={})",
                        fit.time.class, fit.time.exponent, fit.time.r_squared
                    ),
                    install_hint: None,
                }),
                Err(e) => stages.push(StageResult {
                    stage: "complexity".into(),
                    tool: "fit_complexity".into(),
                    status: "failed".into(),
                    summary: e,
                    install_hint: None,
                }),
            }
        } else {
            stages.push(StageResult {
                stage: "complexity".into(),
                tool: "fit_complexity".into(),
                status: "skipped".into(),
                summary: "no .trio/complexity.csv scaling data found".into(),
                install_hint: Some("write n,time_ns[,space_bytes] rows or pass --fit-csv <path>".into()),
            });
        }
    }

    let passed = !stages.iter().any(|s| s.status == "failed");
    Ok(VerifyReport {
        root: root.display().to_string(),
        ecosystem: ecosystem.into(),
        passed,
        stages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_complexity_classifies_time_space_and_rejects_sqrt_for_log_budget() {
        let constant: Vec<(f64, f64)> = (1..=6).map(|i| ((100 * i) as f64, 42.0)).collect();
        assert_eq!(fit_complexity(&constant).expect("constant").kind, ComplexityClass::Constant);

        let log_curve: Vec<(f64, f64)> = [10.0, 100.0, 1000.0, 10_000.0, 100_000.0]
            .into_iter()
            .map(|n: f64| (n, 10.0 * n.ln()))
            .collect();
        assert_eq!(fit_complexity(&log_curve).expect("log").kind, ComplexityClass::Log);

        let sqrt_curve: Vec<(f64, f64)> = [100.0, 400.0, 1600.0, 6400.0, 25600.0]
            .into_iter()
            .map(|n: f64| (n, 5.0 * n.sqrt()))
            .collect();
        let sqrt_fit = fit_complexity(&sqrt_curve).expect("sqrt");
        assert_eq!(sqrt_fit.kind, ComplexityClass::Sublinear);
        assert!(sqrt_fit.kind > ComplexityClass::Log);

        let linear: Vec<(f64, f64)> = [100.0, 200.0, 400.0, 800.0, 1600.0]
            .into_iter()
            .map(|n| (n, 3.0 * n))
            .collect();
        assert_eq!(fit_complexity(&linear).expect("linear").kind, ComplexityClass::Linear);

        let nlogn: Vec<(f64, f64)> = [100.0, 500.0, 2000.0, 10000.0, 50000.0]
            .into_iter()
            .map(|n: f64| (n, 2.5 * n * n.ln()))
            .collect();
        assert_eq!(fit_complexity(&nlogn).expect("nlogn").kind, ComplexityClass::Linearithmic);

        let quad: Vec<(f64, f64)> = [50.0, 100.0, 200.0, 400.0, 800.0]
            .into_iter()
            .map(|n| (n, 0.5 * n * n))
            .collect();
        let quad_fit = fit_complexity(&quad).expect("quad");
        assert_eq!(quad_fit.kind, ComplexityClass::Quadratic);
        assert!(quad_fit.kind > ComplexityClass::Linearithmic);
    }

    #[test]
    fn parse_scaling_csv_and_validate_budgets() {
        let csv = "# benchmark\nn,time_ns\n100,1000\n200,2000\n400,4000\n";
        let rows = parse_scaling_csv(csv);
        assert_eq!(rows.len(), 3);

        let dir = std::env::temp_dir().join(format!("trio-verify-csv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let csv_path = dir.join("scaling.csv");
        std::fs::write(&csv_path, csv).expect("write csv");

        // Requesting --max-space without space_bytes column must fail.
        let report = fit_csv_report(&csv_path, Some(ComplexityClass::Linear), Some(ComplexityClass::Linear))
            .expect("fit report");
        assert!(!report.passed);
        assert!(report.violations.iter().any(|v| v.contains("--max-space")));

        // Unknown stage must be rejected.
        assert!(run_stages(&dir, Some("bogus")).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fault_check_catches_all_planted_faults() {
        let rep = fault_check().unwrap();
        assert!(rep.passed, "planted fault missed: {rep:?}");
        assert_eq!(rep.cases.len(), 3);
    }

    #[test]
    fn proof_bundle_writes_valid_sha256_digest() {
        let dir = std::env::temp_dir().join(format!("trio-bundle-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir");
        let rep = VerifyReport {
            root: dir.display().to_string(),
            ecosystem: "generic".into(),
            passed: true,
            stages: vec![StageResult {
                stage: "lint".into(),
                tool: "none".into(),
                status: "skipped".into(),
                summary: "ok".into(),
                install_hint: None,
            }],
        };
        let (path, bundle) = write_proof_bundle(&dir, &rep, None).expect("write bundle");
        assert!(path.is_file());
        assert_eq!(bundle.schema, "trio.proof-bundle/v1");
        assert_eq!(bundle.digest_sha256.len(), 64);
        assert!(bundle.digest_sha256.bytes().all(|b| b.is_ascii_hexdigit()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_stages_handles_empty_dir_and_fails_closed_on_invalid_toml() {
        let dir = std::env::temp_dir().join(format!("trio-verify-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir");
        let report = run_stages(&dir, Some("complexity")).expect("run_stages");
        assert!(report.passed);
        assert_eq!(report.stages.len(), 1);
        assert_eq!(report.stages[0].status, "skipped");

        // Disabled tool must report disabled without launching.
        std::fs::write(
            dir.join(".trio").join("room.toml"),
            "disabled_tools = [\"gitleaks\"]\n",
        )
        .expect("write room.toml");
        let sec = run_stages(&dir, Some("security")).expect("security stages");
        assert_eq!(sec.stages[0].status, "disabled");

        // Invalid room.toml must fail closed rather than clearing disabled_tools.
        std::fs::write(dir.join(".trio").join("room.toml"), "disabled_tools = [broken\n")
            .expect("write bad toml");
        assert!(run_stages(&dir, Some("security")).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Guards for mistakes that compile and pass locally but fail elsewhere or open a hole. Each one
//! below cost a review round or a red CI run before it was a rule. They run in `cargo test`, so
//! the same check runs on every machine and in CI. (Launches and file replacements outside
//! src/sys.rs are refused by clippy: see clippy.toml.)

use std::path::{Path, PathBuf};

/// Whether the step around line `i` runs only on Linux or macOS (bash is fine there).
fn step_is_unix_only(lines: &[&str], i: usize) -> bool {
    let start = (0..=i).rev().find(|&j| lines[j].trim_start().starts_with("- ")).unwrap_or(0);
    let end = (i + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with("- ")).unwrap_or(lines.len());
    lines[start..end].iter().any(|l| {
        let l = l.trim_start();
        l.starts_with("if:") && (l.contains("== 'Linux'") || l.contains("== 'macOS'")) && !l.contains("||")
    })
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every .rs file under `dir`, with only the code before its first `#[cfg(test)]` (tests may
/// start shells on purpose: they build fake agents).
fn sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap_or("").to_string();
            out.push((p, code));
        }
    }
}

#[test]
fn no_shell_reads_text_trio_assembled() {
    // A shell re-reads its command line: `&`, `|`, `%VAR%`, `$(..)` in a path, URL or prompt
    // become commands. Programs are started directly; the only shell is sys::user_shell_line,
    // for a command line the user wrote themselves.
    let allowed: &[(&str, &str)] = &[
        ("sys.rs", "the one deliberate shell, sys::user_shell_line"),
        ("setup.rs", "a fixed PowerShell script; values travel in environment variables"),
    ];
    let shells = ["command(\"cmd.exe\")", "command(\"powershell.exe\")", "hidden(\"cmd.exe\")", "hidden(\"bash\")", "hidden(\"sh\")", "command(\"cmd\")", "command(\"sh\")", "command(\"bash\")", "command(\"powershell\")", "command(\"pwsh\")", "hidden(\"cmd\")", "hidden(\"powershell\")",
        // Not a shell, but its arguments mean different things per distribution: Ubuntu 22.04's
        // reads `kill -KILL -<pid>` as every process the user owns. Signal by system call.
        "command(\"kill\")", "hidden(\"kill\")"];
    let mut files = Vec::new();
    sources(&root().join("src"), &mut files);
    sources(&root().join("app").join("src"), &mut files);
    let mut found = Vec::new();
    for (p, code) in &files {
        let name = p.file_name().unwrap().to_string_lossy();
        if allowed.iter().any(|(f, _)| *f == name) {
            continue;
        }
        for (i, line) in code.lines().enumerate() {
            if !line.trim_start().starts_with("//") && shells.iter().any(|s| line.contains(s)) {
                found.push(format!("{}:{}: {}", p.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "a shell outside src/sys.rs:\n{}", found.join("\n"));
}

#[test]
fn workflows_avoid_the_traps_that_failed_ci() {
    let dir = root().join(".github").join("workflows");
    let mut problems = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        let text = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let at = format!("{}:{}", p.file_name().unwrap().to_string_lossy(), i + 1);
            let t = line.trim_start();
            // `run: a: b` on one line is a YAML mapping, not a command: the workflow fails to load.
            if let Some(cmd) = t.strip_prefix("run: ").or_else(|| t.strip_prefix("- run: ")) {
                let cmd = cmd.trim();
                if !cmd.starts_with('|') && !cmd.starts_with('>') && !cmd.starts_with('"') && !cmd.starts_with('\'') && cmd.contains(": ") {
                    problems.push(format!("{at}: one-line run with \": \" (YAML reads a mapping): use a | block"));
                }
            }
            // Git's bash on Windows puts its own `link` ahead of the MSVC linker, and rewrites
            // arguments that start with `/` into paths: cargo steps run in the default shell.
            if t == "shell: bash" && !step_is_unix_only(&lines, i) {
                // This step only: back to its `- ` line, forward to the next one.
                let start = (0..=i).rev().find(|&j| lines[j].trim_start().starts_with("- ")).unwrap_or(0);
                let end = (i + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with("- ")).unwrap_or(lines.len());
                let step: Vec<&str> = lines[start..end].to_vec();
                if step.iter().any(|l| l.contains("cargo ")) {
                    problems.push(format!("{at}: cargo under shell: bash (Git's link.exe shadows the MSVC linker on Windows)"));
                }
            }
            // MSVC flags written /X get rewritten by Git's bash into C:/Program Files/Git/X.
            if (t.starts_with("CXXFLAGS:") || t.starts_with("CFLAGS:") || t.contains("FLAGS=/")) && (t.contains(": /") || t.contains("=/")) {
                problems.push(format!("{at}: compiler flag written with a leading / (write -EHsc, not /EHsc)"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_workflow_job_has_a_time_limit() {
    // Without one a hung job holds a runner until GitHub gives up (46 minutes, twice, on 2026-12-17).
    let dir = root().join(".github").join("workflows");
    let mut missing = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        let text = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
        let Some(jobs) = text.split("\njobs:\n").nth(1) else { continue };
        // A job is a two-space-indented key; its body runs to the next one.
        let mut current: Option<(String, bool)> = None;
        for line in jobs.lines().chain(std::iter::once("  end:")) {
            let is_job = line.starts_with("  ") && !line.starts_with("   ") && line.trim_end().ends_with(':') && !line.trim_start().starts_with('#');
            if is_job {
                if let Some((name, false)) = current.take() {
                    missing.push(format!("{}: job {name}", p.file_name().unwrap().to_string_lossy()));
                }
                current = Some((line.trim().trim_end_matches(':').to_string(), false));
            } else if line.trim_start().starts_with("timeout-minutes:")
                && line.starts_with("    ")
                && !line.starts_with("     ")
                && let Some((_, has)) = current.as_mut()
            {
                *has = true;
            }
        }
    }
    assert!(missing.is_empty(), "jobs without timeout-minutes:\n{}", missing.join("\n"));
}

/// Every `.rs` file under `src/` or `app/src/` (except entrypoints and `bin/`) must be declared
/// via `mod <name>;`, `#[path = "..."]`, or `include!`, so no file silently goes uncompiled.
#[test]
fn no_orphan_rust_modules() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root().join("src"), &mut files);
    walk(&root().join("app").join("src"), &mut files);
    let mut orphans = Vec::new();
    for p in files {
        let base = p.file_stem().unwrap().to_string_lossy().to_string();
        if matches!(base.as_str(), "lib" | "main" | "mod") {
            continue;
        }
        let dir = p.parent().unwrap();
        if dir.file_name().is_some_and(|n| n == "bin") {
            continue;
        }
        let mut candidates = vec![dir.join("lib.rs"), dir.join("main.rs"), dir.join("mod.rs")];
        if let Some(name) = dir.file_name() {
            candidates.push(dir.parent().unwrap_or(dir).join(format!("{}.rs", name.to_string_lossy())));
        }
        let mod_pat_a = format!("mod {base};");
        let mod_pat_b = format!("pub mod {base};");
        let mod_pat_c = format!("pub(crate) mod {base};");
        let inc_pat = format!("{base}.rs");
        let declared = candidates.into_iter().any(|c| {
            let Ok(text) = std::fs::read_to_string(&c) else {
                return false;
            };
            text.lines().any(|l| {
                let t = l.trim();
                !t.starts_with("//")
                    && (t.starts_with(&mod_pat_a)
                        || t.starts_with(&mod_pat_b)
                        || t.starts_with(&mod_pat_c)
                        || (t.contains("include!") && t.contains(&inc_pat))
                        || (t.contains("#[path") && t.contains(&inc_pat)))
            })
        });
        if !declared {
            orphans.push(p.display().to_string());
        }
    }
    assert!(orphans.is_empty(), "orphan .rs modules (not declared via mod/include!/path):\n{}", orphans.join("\n"));
}

/// Root `Cargo.toml` dependencies must stay inside an explicit lean allowlist.
#[test]
fn dependencies_stay_within_allowlist() {
    let allowlist: &[&str] = &[
        "axum",
        "chrono",
        "futures-util",
        "mime_guess",
        "portable-pty",
        "rust-embed",
        "serde",
        "serde_json",
        "tokio",
        "tokio-stream",
        "toml",
        "toml_edit",
        "libc",
        "windows-sys",
    ];
    let text = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
    let mut in_deps = false;
    let mut unexpected = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            in_deps = t == "[dependencies]" || t.ends_with(".dependencies]");
            continue;
        }
        if in_deps && let Some((k, _)) = t.split_once('=') {
            let name = k.trim();
            if !allowlist.contains(&name) {
                unexpected.push(name.to_string());
            }
        }
    }
    assert!(
        unexpected.is_empty(),
        "unapproved Cargo.toml dependencies (review and update tests/guards.rs allowlist): {}",
        unexpected.join(", ")
    );
}

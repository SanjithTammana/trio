//! What a review holds the work against: the project's own rules (`.trio/review.md`), yours for all of your work there, and what you said is
//! not a problem. Trio reads the project's file and never writes it; the other two are yours, beside the chats.
//!
//!   Text at the top counts for every file.
//!   ## api/**, *.sql
//!   What stands here only counts when such a file changed.

use crate::team::saved::snap;
use crate::team::store::{self, short};
use std::path::{Path, PathBuf};

/// Of one file, at most this much goes to a reviewer.
const LONGEST: usize = 6000;
/// Files that agents already know how to read.
const GUIDES: [&str; 3] = ["AGENTS.md", "CLAUDE.md", "CONTRIBUTING.md"];

/// `*` is anything within a folder, `**` anything at all. A pattern without a `/` means the name, in any folder.
pub(crate) fn fits(pattern: &str, path: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match p {
            [] => t.is_empty(),
            [b'*', b'*', b'/', rest @ ..] => go(rest, t) || (0..t.len()).any(|i| t[i] == b'/' && go(rest, &t[i + 1..])),
            [b'*', b'*', rest @ ..] => (0..=t.len()).any(|i| go(rest, &t[i..])),
            [b'*', rest @ ..] => (0..=t.len()).take_while(|i| *i == 0 || t[i - 1] != b'/').any(|i| go(rest, &t[i..])),
            [c, rest @ ..] => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    let p = pattern.trim().trim_matches('`').trim_start_matches("./").trim_start_matches('/');
    // Many stars in a row could be tried in too many ways.
    if p.is_empty() || p.len() > 200 || p.matches('*').count() > 8 {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let folder = p.strip_suffix('/').map(|f| format!("{f}/**"));
    let p = folder.as_deref().unwrap_or(p);
    go(p.as_bytes(), if p.contains('/') { path } else { name }.as_bytes())
}

/// What of a file of rules counts for these paths.
fn counting(text: &str, paths: &[String]) -> String {
    let (mut out, mut on) = (String::new(), true);
    for l in text.trim_start_matches('\u{feff}').lines() {
        if let Some(h) = l.strip_prefix("## ") {
            on = h.split(',').any(|p| paths.iter().any(|x| fits(p, x)));
        }
        if on && out.len() < LONGEST {
            out += l;
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn mine(project: &str, end: &str) -> Result<PathBuf, String> {
    Ok(store::home()?.join("review").join(format!("{}.{end}", snap::name(project))))
}

/// The rules for these files, and which guides to read, as a reviewer gets them.
pub(crate) fn rules(project: &str, place: &str, paths: &[String]) -> String {
    let read = |f: PathBuf| std::fs::read_to_string(f).map(|t| counting(&t, paths)).unwrap_or_default();
    let mut out: Vec<String> = [Ok(Path::new(place).join(".trio").join("review.md")), mine(project, "rules.md")]
        .into_iter()
        .flatten()
        .map(read)
        .filter(|t| !t.is_empty())
        .collect();
    let mut guides: Vec<String> = Vec::new();
    for p in paths {
        // The folder of the file and every one above it.
        for d in Path::new(p).ancestors().skip(1) {
            for g in GUIDES.map(|g| d.join(g)) {
                let g = g.to_string_lossy().replace('\\', "/");
                if guides.len() < 8 && !guides.contains(&g) && Path::new(place).join(&g).is_file() {
                    guides.push(g);
                }
            }
        }
    }
    if !guides.is_empty() {
        out.push(format!("Also follow: {}", guides.join(", ")));
    }
    out.join("\n\n")
}

/// Remember that this is not a problem here.
pub(crate) fn forgive(project: &str, path: &str, title: &str, why: &str) -> Result<(), String> {
    let file = mine(project, "fine.md")?;
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let line = format!("- `{path}`: {}. {}", short(title, 200).trim_end_matches('.'), short(why, 300));
    if old.lines().any(|l| l == line.trim_end()) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    let head = if old.is_empty() { "Not a problem in this project. Take a line out to hear about it again.\n\n" } else { "" };
    crate::base::sys::write_atomic(&file, format!("{head}{old}{}\n", line.trim_end()).as_bytes())
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// What was forgiven here, the latest last.
pub(crate) fn forgiven(project: &str) -> Vec<String> {
    let text = mine(project, "fine.md").and_then(|f| std::fs::read_to_string(f).map_err(|e| e.to_string())).unwrap_or_default();
    let all: Vec<String> = text.lines().filter(|l| l.starts_with("- ")).map(str::to_string).collect();
    all[all.len().saturating_sub(40)..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_fits_as_one_expects() {
        for (p, t) in [
            ("*.sql", "db/a.sql"),
            ("api/**", "api/x/y.py"),
            ("api/", "api/x/y.py"),
            ("**/test_*.py", "test_a.py"),
            ("**/test_*.py", "a/b/test_a.py"),
            ("src/*.rs", "src/a.rs"),
            ("`/src/a.rs`", "src/a.rs"),
        ] {
            assert!(fits(p, t), "{p} {t}");
        }
        for (p, t) in
            [("src/*.rs", "src/b/a.rs"), ("api/**", "apis/x"), ("*.py", "a.pyc"), ("", "a"), ("a*b*c*d*e*f*g*h*i*j", "abcdefghij")]
        {
            assert!(!fits(p, t), "{p} {t}");
        }
        assert!(!fits("**/*a*/**/*a*/*b", &"a/".repeat(200)), "and it ends soon");
    }

    #[test]
    fn only_what_counts_is_sent() {
        let t = "All: be kind\n## api/**, *.sql\nCheck the sign-in\n## web/\nCheck the colours\n";
        assert_eq!(counting(t, &["db/a.sql".into()]), "All: be kind\n## api/**, *.sql\nCheck the sign-in");
        assert_eq!(counting(t, &["x".into()]), "All: be kind");
    }
}

//! What Trio finds on this computer, for the first-run screen.

use crate::team::choose;
use serde_json::{Value, json};

/// Nothing is started and nothing is downloaded for this.
pub fn look() -> Value {
    choose::forget();
    let has = |t: &str| crate::agents::registry::which(t).is_some();
    json!({ "git": has("git"), "node": has("node"), "agents": choose::agents(), "version": env!("CARGO_PKG_VERSION") })
}

/// Your own settings and every way to sign in reach Claude Code unchanged. Only when Trio was itself
/// started from inside a Claude session does that session's own state stay behind: an agent that sees
/// it thinks it is nested, and its token is not yours to pass on. The provider you use still counts.
pub(crate) fn left_out(all: impl Iterator<Item = String>) -> Vec<String> {
    let all: Vec<String> = all.collect();
    let provider = |k: &str| ["_USE_", "_SKIP_", "_CLIENT_", "_API_KEY_HELPER"].iter().any(|p| k["CLAUDE_CODE".len()..].starts_with(p));
    if !all.iter().any(|k| k == "CLAUDECODE") {
        return Vec::new();
    }
    all.into_iter().filter(|k| k == "CLAUDECODE" || k.starts_with("CLAUDE_CODE") && !provider(k)).collect()
}

/// The names of this process's variables.
pub(crate) fn variables() -> impl Iterator<Item = String> {
    std::env::vars_os().filter_map(|(k, _)| k.into_string().ok())
}

/// Whether Claude Code says that somebody is signed in. What it prints is not kept.
pub fn signed_in() -> bool {
    let run = |p: std::path::PathBuf| {
        crate::base::sys::command(p)
            .args(["auth", "status"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
    };
    crate::team::claude::program().and_then(|p| run(p).ok()).is_some_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_way_to_sign_in_is_taken_away() {
        let of = |s: &str| left_out(s.split(' ').map(String::from));
        assert!(
            of("PATH CLAUDE_CODE_OAUTH_TOKEN CLAUDE_CODE_USE_BEDROCK CLAUDE_CODE_MAX_OUTPUT_TOKENS").is_empty(),
            "all of it is the person's own"
        );
        assert_eq!(
            of("PATH CLAUDECODE CLAUDE_CODE_SESSION_ID CLAUDE_CODE_USE_VERTEX CLAUDE_CODE_OAUTH_TOKEN ANTHROPIC_API_KEY"),
            ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_OAUTH_TOKEN"],
            "another session's"
        );
    }
}

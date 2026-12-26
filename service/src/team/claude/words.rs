//! What Claude Code reports, in the words the other agents use; and its screen, fit to be shown again.

use crate::team::store;
use serde_json::{Value, json};

/// A step as the other agents report theirs.
pub fn step(e: &Value) -> Value {
    let (tool, i) = (e["tool_name"].as_str().unwrap_or("Tool"), &e["tool_input"]);
    let path = ["file_path", "path", "notebook_path"].iter().find_map(|k| i[k].as_str());
    let kind = match tool {
        "Read" | "NotebookRead" => "read",
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => "edit",
        "Bash" | "PowerShell" | "Monitor" => "execute",
        "Grep" | "Glob" | "LS" => "search",
        "WebFetch" | "WebSearch" => "fetch",
        _ => "other",
    };
    let about = ["command", "pattern", "query", "url", "description", "prompt"].iter().find_map(|k| i[k].as_str());
    let title = match (kind, about) {
        ("execute", Some(c)) => c.to_string(),
        (_, Some(a)) => format!("{tool} {}", store::short(a, 160)),
        _ => path.map_or_else(|| tool.to_string(), |p| format!("{tool} {p}")),
    };
    let mut u = json!({ "toolCallId": e["tool_use_id"], "title": title, "kind": kind, "rawInput": i });
    if let Some(p) = path {
        u["locations"] = json!([{ "path": p }]);
    }
    if let Some(t) = tool.strip_prefix("mcp__trio__") {
        u["rawInput"] = json!({ "server": "trio", "tool": t, "arguments": i });
    } else if i.is_object() {
        // What the model fills in can look like that line, so it says that it is not.
        u["rawInput"]["claude_tool"] = json!(tool);
    }
    u
}

pub fn result(r: &Value) -> String {
    let parts: Vec<&str> = ["stdout", "stderr"].iter().filter_map(|k| r[k].as_str()).filter(|t| !t.is_empty()).collect();
    if !parts.is_empty() {
        return parts.join("\n");
    }
    r.as_str().or_else(|| r["content"].as_str()).unwrap_or("").to_string()
}

/// A prompt without the marks Claude Code puts around what was pasted.
pub fn unwrapped(prompt: &str) -> String {
    let mark = |l: &&str| !(l.trim() == "</pasted_content>" || (l.trim().starts_with("<pasted_content") && l.trim().ends_with('>')));
    prompt.lines().filter(mark).collect::<Vec<_>>().join("\n")
}

/// A recording without the questions a program puts to its terminal: a window that shows it again
/// would answer them a second time, and the answers would be typed into Claude's input.
pub fn quiet(b: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == 0x1b && b.get(i + 1) == Some(&b'[') {
            let end = b[i + 2..].iter().position(|c| (0x40..=0x7e).contains(c)).map(|n| i + 2 + n);
            if let Some(end) = end {
                let body = &b[i + 2..end];
                let asks = matches!(b[end], b'c' | b'n')
                    || (b[end] == b'q' && body.first() == Some(&b'>'))
                    || (b[end] == b'p' && body.contains(&b'$'))
                    || (b[end] == b'u' && body == b"?")
                    || (b[end] == b't' && body.len() <= 2);
                if !asks {
                    out.extend_from_slice(&b[i..=end]);
                }
                i = end + 1;
                continue;
            }
        }
        if b[i] == 0x1b && b.get(i + 1) == Some(&b']') {
            let end = (i + 2..b.len()).find(|&k| b[k] == 7 || (b[k] == b'\\' && b[k - 1] == 0x1b));
            if let Some(end) = end {
                if !b[i..end].contains(&b'?') {
                    out.extend_from_slice(&b[i..=end]);
                }
                i = end + 1;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Whether this puts anything to read on the screen, and does not only move about or erase.
pub fn visible(b: &[u8]) -> bool {
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            0x1b => {
                i += 1;
                match b.get(i) {
                    Some(b'[') => i += 1 + b[i + 1..].iter().position(|c| (0x40..=0x7e).contains(c)).unwrap_or(b.len()),
                    Some(b']') => i += b[i..].iter().position(|c| *c == 7).unwrap_or(b.len()),
                    _ => {}
                }
            }
            c if c > b' ' && c != 0x7f => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_asks_nothing() {
        assert_eq!(
            quiet(b"a\x1b[c\x1b[6n\x1b[31mred\x1b[0m\x1b]11;?\x07\x1b]0;title\x07\x1b[>0q\x1b[2 q\x1b[?u!"),
            b"a\x1b[31mred\x1b[0m\x1b]0;title\x07\x1b[2 q!"
        );
    }

    #[test]
    fn a_step_reads_like_the_other_agents() {
        let s = step(&json!({ "tool_name": "Bash", "tool_use_id": "t1", "tool_input": { "command": "pytest -q" } }));
        assert_eq!((s["title"].as_str(), s["kind"].as_str()), (Some("pytest -q"), Some("execute")));
        let s = step(&json!({ "tool_name": "mcp__trio__give_task", "tool_input": { "to": "tester" } }));
        assert_eq!(s["rawInput"]["tool"], "give_task");
        assert_eq!(result(&json!({ "stdout": "ok", "stderr": "" })), "ok");
    }

    #[test]
    fn erasing_is_not_showing() {
        assert!(!visible(b"\x1b[?25l\x1b[35;19H\x1b[K\x1b[32;3H\x1b[?25h"));
        assert!(!visible(b"\x1b]0;title\x07 \r\n\x1b["));
        assert!(visible(b"\x1b[?25lpasted\x1b[36;19H\x1b[K"));
    }
}

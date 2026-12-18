//! What a run is doing while it runs, read from its structured output one line at a time (no
//! model calls): tool calls, edits, commands, test runs and their failures, and edit→test
//! cycles (the loop Creole draws as a ring). Also keeps the lines that carry the run's outcome,
//! whatever the size of everything before them.
//!
//! Understands Claude Code's `stream-json` and Codex's `exec --json`; any other output is not
//! JSON lines and leaves the counters at zero.

use serde::Serialize;

/// A line longer than this is not read (a tool result can be a whole file).
const LINE_MAX: usize = 1 << 20;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Live {
    pub tools: u32,
    pub edits: u32,
    pub commands: u32,
    pub tests: u32,
    pub failed: u32,
    /// Test runs that came after an edit since the previous test run: one turn of a fix loop.
    pub cycles: u32,
    /// The last tool used, for "now: Edit".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(skip)]
    edited_since_test: bool,
}

impl Live {
    fn tool(&mut self, name: &str) {
        self.tools += 1;
        self.last = Some(name.to_string());
    }

    fn edit(&mut self) {
        self.edits += 1;
        self.edited_since_test = true;
    }

    fn command(&mut self, cmd: &str) {
        self.commands += 1;
        if is_test(cmd) {
            self.tests += 1;
            if self.edited_since_test {
                self.cycles += 1;
            }
            self.edited_since_test = false;
        }
    }

    /// One line for the room when the run ends, or none when it used no tools.
    pub fn summary(&self) -> Option<String> {
        if self.tools == 0 && self.commands == 0 {
            return None;
        }
        let mut parts = vec![format!("{} tool call{}", self.tools, if self.tools == 1 { "" } else { "s" })];
        if self.edits > 0 {
            parts.push(format!("{} edit{}", self.edits, if self.edits == 1 { "" } else { "s" }));
        }
        if self.tests > 0 {
            parts.push(format!("{} test run{}", self.tests, if self.tests == 1 { "" } else { "s" }));
        }
        if self.failed > 0 {
            parts.push(format!("{} failed", self.failed));
        }
        if self.cycles > 1 {
            parts.push(format!("{} edit→test cycles", self.cycles));
        }
        Some(parts.join(", "))
    }
}

/// A command that runs tests, by the usual runners' names.
fn is_test(cmd: &str) -> bool {
    let c = cmd.to_ascii_lowercase();
    ["cargo test", "cargo nextest", "pytest", "npm test", "npm run test", "pnpm test", "yarn test", "go test", "jest", "vitest", "mvn test", "gradle test", "ctest", "dotnet test", "unittest", "check.mjs"]
        .iter()
        .any(|t| c.contains(t))
}

/// Splits a byte stream into lines and reads each one. Thread-safe use is the caller's (the run's
/// reader task owns it and publishes `live` through a mutex).
#[derive(Debug, Default)]
pub struct Tap {
    pub live: Live,
    partial: Vec<u8>,
    skipping: bool,
    /// The outcome lines: Claude's last `result`, Codex's last agent message and every turn
    /// end or error. Small, and complete whatever was cut from the capture around them.
    result: Option<String>,
    message: Option<String>,
    turns: Vec<String>,
    /// Codex's `thread.started`: the session the run reports it ran in (run accounting checks
    /// it against the bound one).
    thread: Option<String>,
    /// A line was too long to read: whatever came before it may not be the outcome.
    lost: bool,
}

impl Tap {
    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if b == b'\n' {
                if !self.skipping {
                    let line = std::mem::take(&mut self.partial);
                    self.line(&String::from_utf8_lossy(&line));
                }
                self.partial.clear();
                self.skipping = false;
            } else if !self.skipping {
                self.partial.push(b);
                if self.partial.len() > LINE_MAX {
                    self.partial.clear();
                    self.skipping = true;
                    self.lost = true;
                }
            }
        }
    }

    /// The last line, if the stream did not end with a newline.
    pub fn finish(&mut self) {
        if !self.skipping && !self.partial.is_empty() {
            let line = std::mem::take(&mut self.partial);
            self.line(&String::from_utf8_lossy(&line));
        }
    }

    /// The outcome lines in order, or none when the output had none.
    pub fn outcome(&self) -> Option<String> {
        if self.lost {
            return None; // the capture's own head and tail decide, as before
        }
        if let Some(r) = &self.result {
            return Some(r.clone());
        }
        let mut lines: Vec<&str> = Vec::new();
        if let Some(m) = &self.message {
            lines.push(m);
        }
        lines.extend(self.turns.iter().map(String::as_str));
        if lines.is_empty() {
            return None;
        }
        if let Some(t) = &self.thread {
            lines.insert(0, t);
        }
        Some(lines.join("\n"))
    }

    fn line(&mut self, line: &str) {
        let line = line.trim();
        if !line.starts_with('{') {
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { return };
        let s = |p: &str| v.pointer(p).and_then(|x| x.as_str());
        match s("/type") {
            // Claude Code stream-json.
            Some("result") => self.result = Some(line.to_string()),
            Some("assistant") => {
                for c in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    if c.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
                        continue;
                    }
                    let name = c.get("name").and_then(|n| n.as_str()).unwrap_or("tool");
                    self.live.tool(name);
                    match name {
                        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => self.live.edit(),
                        "Bash" | "PowerShell" => self.live.command(c.pointer("/input/command").and_then(|x| x.as_str()).unwrap_or("")),
                        _ => {}
                    }
                }
            }
            Some("user") => {
                let failed = v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten().filter(|c| c.get("type").and_then(|t| t.as_str()) == Some("tool_result") && c.get("is_error").and_then(|e| e.as_bool()) == Some(true)).count();
                self.live.failed += failed as u32;
            }
            // Codex exec --json: count each item once, when it completes.
            Some("item.completed") => match s("/item/type") {
                Some("agent_message") => self.message = Some(line.to_string()),
                Some("command_execution") => {
                    self.live.tool("shell");
                    self.live.command(s("/item/command").unwrap_or(""));
                    if v.pointer("/item/exit_code").and_then(|x| x.as_i64()).is_some_and(|c| c != 0) {
                        self.live.failed += 1;
                    }
                }
                Some("file_change") => {
                    self.live.tool("edit");
                    self.live.edit();
                }
                Some("mcp_tool_call") | Some("web_search") => self.live.tool(s("/item/type").unwrap_or("tool")),
                _ => {}
            },
            Some("turn.completed") | Some("turn.failed") | Some("error") => self.turns.push(line.to_string()),
            Some("thread.started") => self.thread = Some(line.to_string()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(lines: &[&str]) -> Tap {
        let mut t = Tap::default();
        // Fed in odd-sized pieces: a line split across reads is still one line.
        let all = lines.join("\n");
        for chunk in all.as_bytes().chunks(7) {
            t.feed(chunk);
        }
        t.finish();
        t
    }

    #[test]
    fn claude_stream_counts_tools_edits_and_keeps_the_result() {
        let t = tap(&[
            r#"{"type":"system","subtype":"init"}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"},{"type":"tool_use","name":"Read","input":{}}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{}}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"cargo test -q"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","is_error":true}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{}}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"cargo test -q"}}]}}"#,
            r#"{"type":"result","result":"done","is_error":false,"total_cost_usd":0.1}"#,
        ]);
        assert_eq!((t.live.tools, t.live.edits, t.live.commands, t.live.tests, t.live.failed, t.live.cycles), (5, 2, 2, 2, 1, 2));
        assert_eq!(t.live.last.as_deref(), Some("Bash"));
        assert!(t.outcome().unwrap().contains(r#""result":"done""#));
        assert_eq!(t.live.summary().unwrap(), "5 tool calls, 2 edits, 2 test runs, 1 failed, 2 edit→test cycles");
    }

    #[test]
    fn codex_items_count_once_and_the_outcome_is_message_plus_turns() {
        let t = tap(&[
            r#"{"type":"thread.started","thread_id":"th-1"}"#,
            r#"{"type":"item.started","item":{"type":"command_execution","command":"pytest"}}"#,
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"pytest","exit_code":1}}"#,
            r#"{"type":"item.completed","item":{"type":"file_change","changes":[]}}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"first"}}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"final"}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":5,"output_tokens":2}}"#,
        ]);
        assert_eq!((t.live.tools, t.live.edits, t.live.tests, t.live.failed, t.live.cycles), (2, 1, 1, 1, 0));
        let o = t.outcome().unwrap();
        assert!(o.contains("final") && !o.contains("first") && o.contains("turn.completed"));
        let parsed = crate::usage::parse_output(&o, None);
        assert_eq!(parsed.reply.as_deref(), Some("final"));
        assert_eq!(parsed.session.as_deref(), Some("th-1"), "the session id survives the capture, for run accounting");
    }

    #[test]
    fn plain_text_and_huge_lines_are_ignored() {
        let big = format!(r#"{{"type":"result","result":"{}"}}"#, "x".repeat(LINE_MAX + 10));
        let t = tap(&["hello", &big, "world"]);
        assert_eq!(t.live, Live::default());
        assert!(t.outcome().is_none());
        // A final event too long to read voids the earlier message as the outcome.
        let t = tap(&[r#"{"type":"item.completed","item":{"type":"agent_message","text":"draft"}}"#, &big]);
        assert!(t.outcome().is_none());
        assert!(Live::default().summary().is_none());
    }

    #[test]
    fn a_result_line_inside_plain_output_is_not_a_claude_outcome() {
        let mixed = "log line\n{\"type\":\"result\",\"result\":\"x\"}\nmore";
        assert!(!crate::usage::parse_output(mixed, None).structured, "plain output stays the reply");
        let stream = "{\"type\":\"system\"}\n{\"type\":\"result\",\"result\":\"ok\",\"is_error\":false}\n{\"type\":\"system\"}";
        assert_eq!(crate::usage::parse_output(stream, None).reply.as_deref(), Some("ok"), "a trailing system line after the result");
    }
}

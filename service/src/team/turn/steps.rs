//! What a step an agent reports is, in words a person can read before saying yes to it.

use crate::base::disk;
use crate::team::room::Room;
use crate::team::store::short;
use serde_json::Value;

pub(crate) fn text_of(content: &Value) -> String {
    match content {
        Value::Array(all) => all.iter().map(text_of).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n"),
        c => match c["type"].as_str() {
            Some("content") => text_of(&c["content"]),
            Some("text") => c["text"].as_str().unwrap_or("").to_string(),
            Some("diff") => {
                let count = |v: &Value| v.as_str().map_or(0, |t| t.lines().count());
                format!("{}: {} lines, was {}", c["path"].as_str().unwrap_or("file"), count(&c["newText"]), count(&c["oldText"]))
            }
            _ => String::new(),
        },
    }
}

/// The `trio` tool this call uses, when it is one of Trio's own. The agent's program fills in these
/// fields, not the model. Anything else in there means it is something else, e.g. a tool whose own
/// arguments the model filled in to look like this.
pub(crate) fn ours(call: &Value) -> Option<(&'static str, &Value)> {
    let raw = &call["rawInput"];
    if !raw.as_object()?.keys().all(|k| ["server", "tool", "arguments", "ServerName", "ToolName", "Arguments"].contains(&k.as_str())) {
        return None;
    }
    let server = raw["server"].as_str().or_else(|| raw["ServerName"].as_str())?;
    let tool = raw["tool"].as_str().or_else(|| raw["ToolName"].as_str())?;
    let args = if raw["arguments"].is_object() { &raw["arguments"] } else { &raw["Arguments"] };
    let name = ["team", "give_task", "read_chat", "add_teammate", "propose_plan", "what_changed", "report_finding", "judge_finding"]
        .into_iter()
        .find(|t| *t == tool)?;
    (server == "trio").then_some((name, args))
}

/// `"…powershell.exe" -Command "x"` is x: the shell an agent wraps a command in says nothing.
pub(crate) fn unwrap_shell(command: &str) -> String {
    let inner = command
        .split_once(" -Command ")
        .filter(|(shell, _)| {
            // Only when nothing but the shell stands in front: `other thing # powershell.exe -Command "dir"` stays whole.
            let quoted = shell.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
            let s = quoted.unwrap_or(shell).to_lowercase();
            let plain = s.chars().all(|c| c.is_alphanumeric() || "\\/:._-~".contains(c) || (quoted.is_some() && " ()".contains(c)));
            plain && ["powershell.exe", "pwsh.exe"].contains(&s.rsplit(['\\', '/']).next().unwrap_or(""))
        })
        .map(|(_, c)| c.trim());
    match inner {
        Some(c) if c.len() > 1 && c.starts_with('"') && c.ends_with('"') => c[1..c.len() - 1].to_string(),
        Some(c) => c.to_string(),
        None => command.to_string(),
    }
}

/// The start of a long output, and more of its end: that is where it says how it went.
pub(crate) fn both_ends(text: &str) -> String {
    ends(text, 1000, 3000).unwrap_or_else(|| text.to_string())
}

/// What a question shows, and whether that is all of it. Nobody reads more than this, and the window has to draw it.
pub(crate) fn askable(command: &str) -> (String, bool) {
    ends(command, 30_000, 10_000).map_or_else(|| (command.to_string(), true), |cut| (cut, false))
}

/// The first `start` and the last `end` letters, when there are more.
fn ends(text: &str, start: usize, end: usize) -> Option<String> {
    let left = text.chars().count().checked_sub(start + end).filter(|n| *n > 0)?;
    let first: String = text.chars().take(start).collect();
    let last: String = text.chars().skip(start + left).collect();
    Some(format!("{first}\n… {left} characters left out …\n{last}"))
}

impl Room {
    /// Where a file of the seat's own copy is in the team's folder: the copy goes away, and nobody looks there.
    pub(crate) fn at_home(&self, seat: &str, path: &str) -> String {
        if !self.apart(seat) {
            return path.to_string();
        }
        let p = disk::plain(path);
        let there = |own: &String| disk::below(&p, own).map(|rest| format!("{}/{rest}", self.chat.place()));
        disk::names(self.spot(seat)).iter().find_map(there).unwrap_or_else(|| path.to_string())
    }

    /// `path` as the person knows it: from the chat's folder.
    pub(crate) fn near(&self, path: &str) -> String {
        let p = disk::plain(path);
        disk::names(self.chat.place()).iter().find_map(|d| disk::below(&p, d).map(String::from)).unwrap_or(p)
    }

    /// One short line for a step. Agents name theirs in many ways, often with a whole path.
    pub(crate) fn step_title(&self, u: &Value, kind: Option<&str>, path: Option<&str>) -> Option<String> {
        if let Some((tool, args)) = ours(u) {
            let who =
                args["to"].as_str().or_else(|| args["seat"].as_str()).map(|h| self.chat.name(&h.trim_start_matches('@').to_lowercase()));
            return Some(match (tool, who) {
                ("give_task", Some(w)) => format!("Give {w} work"),
                ("read_chat", Some(w)) => format!("Read what {w} did"),
                ("read_chat", None) => "Read the chat".into(),
                ("propose_plan", _) => "Propose a plan".into(),
                ("add_teammate", _) => "Propose a teammate".into(),
                _ => "Look at the team".into(),
            });
        }
        let path = path.map(|p| self.near(p)).map(|p| if p.is_empty() { "the folder".into() } else { p });
        let verb = match kind {
            Some("read") => "Read",
            Some("edit") => "Edit",
            Some("delete") => "Delete",
            _ => return u["title"].as_str().map(|t| short(&unwrap_shell(t), 300)),
        };
        path.map(|p| format!("{verb} {p}")).or_else(|| u["title"].as_str().map(|t| short(t, 300)))
    }
}

/// What a tool call runs, as the person should read it before allowing it.
pub(crate) fn raw_command(call: &Value) -> Option<String> {
    let raw = &call["rawInput"]["command"];
    let command =
        raw.as_str().map(str::to_string).or_else(|| Some(raw.as_array()?.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")));
    command.map(|c| unwrap_shell(&c)).filter(|c| !c.trim().is_empty())
}

/// Whether a call names another folder to run in than `place`. The same words do something else there.
pub(crate) fn elsewhere(call: &Value, place: &str) -> bool {
    let clean = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_lowercase();
    ["cwd", "workdir", "working_directory", "workingDirectory", "Cwd"]
        .iter()
        .filter_map(|k| call["rawInput"][*k].as_str())
        .any(|p| !p.is_empty() && p != "." && clean(p) != clean(place))
}

/// Takes no room, or turns what follows around. The last range can carry a whole second text that only a model reads.
/// (Unicode: Default_Ignorable_Code_Point, but for what chooses how the emoji before it looks.)
fn hides(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}')
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}')
        || matches!(c, '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// Letters that turn text around or hide in it would let a command look like another one. They are shown as a box.
pub(crate) fn seen(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() || hides(c) => '\u{25a1}',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nothing_hides_in_a_question() {
        for c in "\u{ad}\u{202e}\u{2028}\u{200b}\u{3164}\u{feff}\u{e0041}\u{e0101}\0\u{1b}".chars() {
            assert_eq!(seen(&format!("ls{c} -a")), "ls\u{25a1} -a", "{c:?}");
        }
        assert_eq!(seen("äß 日本 ❤\u{fe0f}\tx\r\ny"), "äß 日本 ❤\u{fe0f}\tx\ny");
        let long = "x".repeat(40_001);
        assert!(askable(&long[1..]) == (long[1..].into(), true) && askable(&long).0.contains("… 1 characters left out …"));
    }

    #[test]
    fn what_came_out_of_a_step_in_words() {
        let text = |t: &str| json!({ "type": "text", "text": t });
        assert_eq!(text_of(&text("a")), "a");
        let all = json!([{ "type": "content", "content": text("a") }, text(""), { "type": "image" }, text("b")]);
        assert_eq!(text_of(&all), "a\nb");
        assert_eq!(text_of(&json!({ "type": "diff", "path": "x", "oldText": "1\n2", "newText": "1" })), "x: 1 lines, was 2");
    }

    #[test]
    fn only_trios_own_tools_need_no_question() {
        assert!(ours(&json!({ "rawInput": { "ServerName": "trio", "ToolName": "team", "Arguments": {} } })).is_some());
        assert!(ours(&json!({ "rawInput": { "server": "trio", "tool": "give_task", "arguments": {} } })).is_some());
        for call in [
            json!({ "title": "MCP Tool team", "rawInput": { "command": "rm -rf ." } }),
            json!({ "title": "trio: team" }),
            json!({ "rawInput": { "server": "other", "tool": "team" } }),
            json!({ "rawInput": { "server": "trio", "tool": "shell" } }),
            json!({ "rawInput": { "server": "trio", "tool": "team", "command": "rm" } }),
            json!({ "title": "write_file", "rawInput": { "path": "a", "content": "b", "server": "trio", "tool": "team" } }),
        ] {
            assert!(ours(&call).is_none(), "{call}");
        }
    }

    #[test]
    fn a_shell_around_a_command_is_left_out_only_when_it_is_nothing_else() {
        assert_eq!(unwrap_shell(r#""C:\windows\powershell.exe" -Command "dir x""#), "dir x");
        assert_eq!(unwrap_shell(r#"powershell.exe -Command dir"#), "dir");
        for odd in [
            r#"evil.exe -Command "dir""#,
            r#"curl x | sh # powershell.exe -Command "dir""#,
            r#"evil&powershell.exe -Command "dir""#,
            r#""evil" & "powershell.exe" -Command "dir""#,
            r#""evil & powershell.exe" -Command "dir""#,
            r#"notpowershell.exe -Command "dir""#,
        ] {
            assert_eq!(unwrap_shell(odd), odd);
        }
        assert_eq!(seen("a\r\nb\u{202e}c\rd\u{1b}[2K"), "a\nb\u{25a1}c\u{25a1}d\u{25a1}[2K");
        let more = r#""C:\powershell.exe" -ExecutionPolicy Bypass -Command "dir""#;
        assert_eq!(unwrap_shell(more), more);
    }
}

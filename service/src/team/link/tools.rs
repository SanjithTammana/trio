//! What an agent in a chat can do with its team: an MCP server on stdin and stdout, started by the
//! agent itself. It only passes requests on to the service.

use crate::team::link::wire;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn list() -> Value {
    let text = |what: &str| json!({ "type": "string", "description": what });
    let tool = |name: &str, what: &str, props: Value, need: Value, reads: bool| {
        json!({
            "name": name, "description": what,
            "inputSchema": { "type": "object", "properties": props, "required": need, "additionalProperties": false },
            "annotations": { "readOnlyHint": reads, "destructiveHint": false, "openWorldHint": false },
        })
    };
    json!([
        tool("team", "Who is in this chat, their handles, and what each does right now.", json!({}), json!([]), true),
        tool(
            "give_task",
            "Give a teammate work. Returns at once. When they finish, their result comes to you as a new message, so end your turn when you have nothing else to do.",
            json!({ "to": text("Their handle, e.g. tester"), "task": text("What to do, which files are theirs, and what done looks like") }),
            json!(["to", "task"]),
            false
        ),
        tool(
            "propose_plan",
            "For work with parts for several of you: show the person who does what, in which order. They can change it and start it. Trio then hands out the steps, and gives each the results it builds on. Ends in one message to you with everything that came out.",
            json!({
                "goal": text("What it is for, in one short sentence"),
                "steps": { "type": "array", "minItems": 1, "maxItems": 12, "description": "In order", "items": {
                    "type": "object",
                    "properties": {
                        "to": text("Whose it is: a handle, or lead for yourself. Leave out: whoever is free first"),
                        "task": text("What to do, which files are theirs, and what done looks like"),
                        "review": { "type": "boolean", "description": "Somebody else has to find it good before what builds on it begins. For what would be costly to get wrong" },
                        "breaks_tests": { "type": "boolean", "description": "The project's tests cannot pass yet after this step, so do not hold it against them" },
                        "closes": { "type": "array", "items": { "type": "string" }, "description": "The open issues it settles, as `team` lists them: \"#12\" or \"GH-12\"" },
                        "after": { "type": "array", "items": { "type": "integer" }, "description": "The numbers of the steps before it that must be done first, from 1. Empty: it can begin at once" },
                    },
                    "required": ["task"], "additionalProperties": false,
                } },
            }),
            json!(["goal", "steps"]),
            false
        ),
        tool(
            "open_issue",
            "Write down a problem or a missing part you saw that is not your work now, so that it is not lost. Somebody does it later. Go on with your own work.",
            json!({ "title": text("What is wrong or missing, in a few plain words"), "text": text("Where it is, when it shows, and what done looks like") }),
            json!(["title", "text"]),
            false
        ),
        tool(
            "read_chat",
            "The latest messages of the chat, or the latest steps of one teammate.",
            json!({ "seat": text("A handle. Leave out for the chat itself") }),
            json!([]),
            true
        ),
        tool(
            "add_teammate",
            "Ask the person for one more teammate. Waits for their answer.",
            json!({ "role": text("One or two words, e.g. Tester"), "why": text("One short sentence"), "only_reads": { "type": "boolean", "description": "True when it only reads, e.g. a reviewer. It can then work while someone else edits." } }),
            json!(["role", "why"]),
            false
        ),
        tool(
            "what_changed",
            "For a review: the changes nobody has reviewed yet, this project's rules, and what was found before.",
            json!({
                "file": text("Only the changes in this file"),
                "all": { "type": "boolean", "description": "Also what was reviewed before" },
            }),
            json!([]),
            true
        ),
        tool(
            "report_finding",
            "Report one real problem in the changes. The person sees it on the card of the finished work.",
            json!({
                "file": text("Its path, as `what_changed` has it"),
                "line": { "type": "integer", "description": "The changed line that causes it. Leave out when it is about the whole file" },
                "end_line": { "type": "integer", "description": "The last line, when it is several" },
                "level": { "type": "string", "enum": ["must", "should", "small"], "description": "must: wrong results, a crash, lost data, a way in. should: will cause trouble. small: the rest" },
                "title": text("What is wrong, in a few plain words"),
                "why": text("When it happens and what goes wrong then"),
                "fix": text("How to fix it"),
            }),
            json!(["file", "level", "title", "why"]),
            false
        ),
        tool(
            "judge_finding",
            "Say whether a problem that was found before is fixed now.",
            json!({ "id": text("e.g. f12"), "fixed": { "type": "boolean" }, "note": text("What you saw, in one sentence") }),
            json!(["id", "fixed"]),
            false
        ),
    ])
}

/// Where the service is and this seat's key, as the service wrote them for its tools.
fn ours() -> Result<(u16, String), String> {
    let get = |k: &str| std::env::var(k).map_err(|_| "Only Trio starts this".to_string());
    Ok((get("TRIO_PORT")?.parse().map_err(|_| "no port")?, get("TRIO_KEY")?))
}

fn call(chat: &str, seat: &str, p: &Value) -> Result<String, String> {
    let a = &p["arguments"];
    let request = match p["name"].as_str().unwrap_or("") {
        "team" => json!({ "op": "team", "chat": chat }),
        "read_chat" => json!({ "op": "read", "chat": chat, "seat": a["seat"] }),
        "what_changed" => json!({ "op": "what_changed", "chat": chat, "file": a["file"], "all": a["all"] }),
        "report_finding" | "judge_finding" => {
            let mut m = if a.is_object() { a.clone() } else { json!({}) };
            m["op"] = json!(if p["name"] == "judge_finding" { "judge" } else { "report" });
            m
        }
        "give_task" => {
            json!({ "op": "give", "chat": chat, "from": seat, "to": a["to"].as_str().map(|t| t.trim_start_matches('@').to_lowercase()), "text": a["task"] })
        }
        "open_issue" => json!({ "op": "open_issue", "chat": chat, "title": a["title"], "text": a["text"] }),
        "propose_plan" => json!({ "op": "propose_plan", "chat": chat, "goal": a["goal"], "steps": a["steps"] }),
        "add_teammate" => {
            json!({ "op": "propose", "chat": chat, "from": seat, "role": a["role"], "why": a["why"], "mode": if a["only_reads"] == true { "read" } else { "" } })
        }
        other => return Err(format!("There is no tool {other:?}")),
    };
    let (port, key) = ours()?;
    wire::once("tools", chat, seat, (port, &key), &request).map(|v| v.as_str().unwrap_or("").to_string())
}

/// One event of Claude Code's, from its hook: pass it on and print the answer, if there is one.
/// `pass`: a file with the port and this seat's key. On the command line every program could read them.
pub fn hook(chat: &str, seat: &str, pass: &str) -> Result<(), String> {
    let pass = std::fs::read_to_string(pass).map_err(|e| e.to_string())?;
    let (port, key) = pass.split_once(' ').ok_or("no key")?;
    let port = port.parse().map_err(|_| "no port")?;
    let event: Value = serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
    let answer = wire::once("hook", chat, seat, (port, key), &json!({ "op": "hook", "event": event }))?;
    if answer.as_object().is_some_and(|o| !o.is_empty()) {
        println!("{answer}");
    }
    Ok(())
}

pub fn run(chat: &str, seat: &str) -> Result<(), String> {
    let out = std::sync::Arc::new(std::sync::Mutex::new(std::io::stdout()));
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(m) = serde_json::from_str::<Value>(&l) else { continue };
        let Some(id) = m.get("id").cloned() else { continue };
        let (chat, seat, out) = (chat.to_string(), seat.to_string(), out.clone());
        // A question can wait a long time for the person; other calls go on meanwhile.
        std::thread::spawn(move || {
            let p = &m["params"];
            let answer = match m["method"].as_str().unwrap_or("") {
                "initialize" => {
                    json!({ "result": { "protocolVersion": p["protocolVersion"].as_str().unwrap_or("2025-06-18"), "capabilities": { "tools": {} }, "serverInfo": { "name": "trio", "version": env!("CARGO_PKG_VERSION") } } })
                }
                "ping" => json!({ "result": {} }),
                "tools/list" => json!({ "result": { "tools": list() } }),
                "tools/call" => {
                    let (text, bad) = call(&chat, &seat, p).map_or_else(|e| (e, true), |t| (t, false));
                    json!({ "result": { "content": [{ "type": "text", "text": text }], "isError": bad } })
                }
                other => json!({ "error": { "code": -32601, "message": format!("no {other}") } }),
            };
            let mut answer = answer;
            answer["jsonrpc"] = json!("2.0");
            answer["id"] = id;
            let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(o, "{answer}").and_then(|()| o.flush());
        });
    }
    Ok(())
}

//! Everything a window or an editor can ask of the service, each by its `op`.

use crate::team::choose;
use crate::team::hub::{Hub, Look};
use crate::team::link::wire::Out;
use crate::team::mcp;
use crate::team::review::find::Said;
use crate::team::seat;
use crate::team::setup;
use crate::team::store;
use crate::team::teams;
use crate::team::turn::stand;
use serde_json::{Value, json};
use std::sync::Arc;

/// These change nothing. After every other one the chats are written down, so a new one cannot be forgotten.
const LOOKS: &[&str] = &[
    "agents", "models", "setup", "check", "list", "teams", "tools", "try_tool", "checks", "get", "review", "sides", "github", "hook",
    "team", "read", "quit",
];

/// These take seconds or minutes: they start programs, ask GitHub or compare many files. Stop, and everything else, never waits for them.
/// One that is missing here is found by the tests (`base/slow`).
const LONG: &[&str] = &[
    "attach",
    "delete",
    "check",
    "agents",
    "setup",
    "clean",
    "tools",
    "try_tool",
    "review",
    "sides",
    "have_reviewed",
    "apply",
    "undo",
    "undo_finish",
    "side",
    "github",
    "take_issue",
    "post_issue",
    "pull_preview",
    "make_pull",
    "pull_look",
    "pull_fix",
    "new",
];

/// Whether nobody else on this line may wait for it.
pub(crate) fn long(m: &Value) -> bool {
    m["text"].as_str().is_some_and(|t| t.starts_with('/')) || m["op"].as_str().is_some_and(|op| LONG.contains(&op))
}

pub(crate) fn look(m: &Value, hub: &Arc<Hub>) -> Result<Look, String> {
    let chat = m["chat"].as_str().ok_or("chat is missing")?;
    let after = m["after"].as_u64().unwrap_or(0);
    // A window that only lists the chat does not wake it. It gets the lines when it asks for them.
    let l = if m["still"] == true { hub.glance(chat, after) } else { hub.look(chat, after) };
    l.ok_or_else(|| "That chat is gone".into())
}

pub(crate) fn shown(l: &Look, chat: Value, hub: &Hub) -> Value {
    let unsaved = hub.unsaved.lock().unwrap_or_else(|e| e.into_inner()).get(&l.chat.id).cloned();
    json!({ "chat": chat, "lines": l.lines, "rev": l.rev, "working": l.working, "settled": l.settled, "now": store::now(), "unsaved": unsaved })
}

pub(crate) fn answer(line: &str, out: &Out, hub: &Arc<Hub>) {
    let Ok(m) = serde_json::from_str::<Value>(line) else { return };
    let op = m["op"].as_str().unwrap_or("");
    // Somebody waits for this answer. A fault in Trio is one too, and nothing else ends because of it.
    let r =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(&m, hub))).unwrap_or_else(|_| Err("Something in Trio failed.".into()));
    let ok = r.is_ok();
    // What you started or wrote is on the disk before Trio says it has it.
    if ok && !LOOKS.contains(&op) {
        hub.save();
    }
    out.send(&match r {
        Ok(v) => json!({ "id": m["id"], "ok": v }),
        Err(e) => json!({ "id": m["id"], "error": e }),
    });
    if op == "quit" && ok {
        crate::team::link::wire::end(hub);
    }
}

fn act(m: &Value, hub: &Arc<Hub>) -> Result<Value, String> {
    let get = |k: &str| m[k].as_str().filter(|s| !s.is_empty());
    let need = |k: &str| get(k).ok_or_else(|| format!("{k} is missing"));
    let done = |()| json!(true);
    match m["op"].as_str().unwrap_or("") {
        "agents" => Ok(json!(choose::agents())),
        "models" => hub.models(need("chat")?, need("seat")?),
        "model" => hub.model(need("chat")?, need("seat")?, get("model")).map(done),
        "setup" => Ok(setup::look()),
        "check" => seat::check(need("agent")?).map(done),
        "attach" => hub.attach(need("chat")?, need("path")?).map(Value::from),
        "limit" => hub.limit(need("chat")?, m["turns"].as_u64(), m["dollars"].as_f64()).map(done),
        "clean" => hub.clean(true).map(done),
        "list" => Ok(hub.list(get("cwd")).into_iter().map(|c| json!({ "id": c.id, "title": c.title, "created": c.created })).collect()),
        "new" if get("team").is_some() => hub.new_with(need("cwd")?, need("team")?, None, get("mode"), m["copy"] == true).map(Value::from),
        "teams" => Ok(json!(teams::all()?)),
        "keep_team" => hub.keep_team(need("chat")?, need("name")?).map(done),
        "drop_team" => teams::drop(need("name")?).map(done),
        "next" => hub.line_up(need("chat")?, &stand::listed(m)?).map(done),
        "tools" => {
            let (all, wrong) = mcp::look(get("cwd").unwrap_or(""))?;
            Ok(json!({ "tools": all, "wrong": wrong, "file": store::home()?.join(mcp::FILE) }))
        }
        "use_tool" => hub.use_tool(get("cwd").unwrap_or(""), need("tool")?, m["on"] == true).map(done),
        "try_tool" => mcp::try_it(get("cwd").unwrap_or(""), need("tool")?).map(Value::from),
        "have_reviewed" => hub.have_reviewed(need("chat")?).map(Value::from),
        "fix" => {
            let ids: Vec<String> = m["findings"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
            hub.fix(need("chat")?, &ids).map(done)
        }
        "forgive" => hub.forgive(need("chat")?, need("finding")?, get("why").unwrap_or("")).map(done),
        "checks" => hub.checks(need("chat")?),
        "set_check" => hub.set_check(need("chat")?, get("command").unwrap_or(""), m["auto"] == true).map(done),
        "run_tests" => hub.check(need("chat")?, false).map(done),
        "fix_check" => hub.fix_check(need("chat")?).map(done),
        "who_leads" => hub.who_leads(need("chat")?, m["you"] == true).map(done),
        "side" => hub.side_by_side(need("chat")?, m["on"] == true).map(done),
        "hold" => hub.wait(need("chat")?, get("seat"), m["on"] == true).map(done),
        "hand_over" => hub.hand_over(need("chat")?, need("say")?, need("to")?, get("text").unwrap_or("")).map(Value::from),
        "accept" => hub.accept(need("chat")?, need("finish")?).map(done),
        "undo_finish" => hub.undo_finish(need("chat")?, need("finish")?).map(done),
        "new" => hub.new_chat(need("cwd")?, get("agent"), None, get("mode"), m["copy"] == true).map(Value::from),
        "get" => look(m, hub).map(|l| shown(&l, json!(l.chat), hub)),
        "say" => hub.say(need("chat")?, need("text")?, get("to")).map(Value::from),
        "answer" if m["always"] == true => hub.answer_always(need("chat")?, need("ask")?).map(Value::from),
        "reject" => hub.reject(need("chat")?, need("ask")?, get("why").unwrap_or("")).map(done),
        "ask_again" => hub.ask_again(need("chat")?).map(done),
        "now" => hub.now(need("chat")?, need("seat")?).map(done),
        "go" => hub.go(need("chat")?, get("plan")).map(done),
        "drop_plan" => hub.drop_plan(need("chat")?, need("plan")?, get("why").unwrap_or("")).map(done),
        "step" => {
            let at = m["step"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("step is missing")?;
            hub.step(need("chat")?, need("plan")?, at, m).map(done)
        }
        "plan_tests" => hub.plan_tests(need("chat")?, need("plan")?, m["on"] == true).map(done),
        // From an agent with its handle, else the person's.
        "open_issue" => {
            hub.open_issue(need("chat")?, get("from").unwrap_or("you"), need("title")?, get("text").unwrap_or("")).map(Value::from)
        }
        "close_issue" => hub.close_issue(need("chat")?, need("issue")?, get("why").unwrap_or("")).map(done),
        "do_issue" => hub.do_issue(need("chat")?, need("issue")?, get("to")).map(done),
        "github" => hub.github(need("chat")?),
        "take_issue" => hub.take_issue(need("chat")?, m["number"].as_u64().ok_or("number is missing")?).map(Value::from),
        "post_issue" => hub.post_issue(need("chat")?, need("issue")?).map(Value::from),
        "pull_preview" => hub.pull_preview(need("chat")?),
        "make_pull" => hub.make_pull(need("chat")?, need("tree")?, need("title")?, get("text").unwrap_or("")).map(Value::from),
        "pull_look" => hub.pull_look(need("chat")?),
        "pull_fix" => hub.pull_fix(need("chat")?, get("to")).map(done),
        "take_back" => hub.take_back(need("chat")?, need("task")?).map(Value::from),
        "answer" => Ok(json!(hub.answer(need("chat")?, need("ask")?, m["allow"] == true))),
        "add" => hub.add(need("chat")?, need("role")?, get("agent"), get("under"), get("model"), get("mode")).map(Value::from),
        "remove" => hub.remove(need("chat")?, need("seat")?).map(done),
        "delete" => hub.delete(need("chat")?, m["force"] == true).map(done),
        "mode" => hub.mode(need("chat")?, get("seat"), need("mode")?).map(done),
        "undo" => {
            let paths = m["paths"].as_array().map(|p| p.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
            hub.undo(need("chat")?, need("change")?, paths, m["again"] == true).map(Value::from)
        }
        "review" => hub.review(need("chat")?).map(|(state, files)| json!({ "state": state, "files": files })),
        "apply" => hub.apply(need("chat")?, need("state")?).map(Value::from),
        "sides" => hub.sides(need("chat")?, need("change")?, need("path")?),
        "rename" => hub.rename(need("chat")?, need("title")?).map(done),
        "switch" => hub.switch(need("chat")?, need("seat")?, need("agent")?, get("model")).map(done),
        "stop" => {
            hub.stop(need("chat")?, get("seat"));
            Ok(json!(true))
        }
        "quit" => crate::team::link::wire::may_end(get("for"), hub).map(done),
        "hook" => Ok(hub.hook(need("chat")?, need("seat")?, &m["event"])),
        // The agents' own tools (`tools`).
        "propose_plan" => hub.propose_plan(need("chat")?, need("from")?, need("goal")?, &m["steps"]).map(Value::from),
        "team" => hub.team(need("chat")?).map(Value::from),
        "read" => hub.read(need("chat")?, get("seat")).map(Value::from),
        "give" => hub.give(need("chat")?, need("from")?, need("to")?, need("text")?).map(Value::from),
        "what_changed" => hub.what_changed(need("chat")?, need("from")?, get("file"), m["all"] == true).map(Value::from),
        "report" => {
            let line = |k: &str| m[k].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            let said = Said {
                path: need("file")?,
                line: line("line"),
                end: line("end_line"),
                level: get("level"),
                title: need("title")?,
                why: get("why").unwrap_or(""),
                fix: get("fix").unwrap_or(""),
            };
            hub.report(need("chat")?, need("from")?, &said).map(Value::from)
        }
        "judge" => {
            let fixed = m["fixed"].as_bool().ok_or("fixed is missing: true or false")?;
            hub.judge(need("chat")?, need("from")?, need("id")?, fixed, get("note").unwrap_or("")).map(Value::from)
        }
        "propose" => {
            let (chat, from) = (need("chat")?, need("from")?);
            let role = &hub.room_for(chat, need("role")?)?;
            if get("mode").is_some_and(|m| m != crate::team::modes::READ) {
                return Err("A teammate you propose has the usual mode, or \"read\".".into());
            }
            if !hub.ask_person(
                chat,
                from,
                &format!(
                    "Add a {role} to the team{}: {}",
                    if get("mode").is_some() { " (only reads)" } else { "" },
                    store::short(get("why").unwrap_or("no reason given"), 200)
                ),
            )? {
                return Err("The person said no.".into());
            }
            let handle = hub.add(chat, role, None, (from != store::LEAD).then_some(from), None, get("mode"))?;
            Ok(format!("Added. Give {handle} work with give_task.").into())
        }
        other => Err(format!("unknown request {other:?}")),
    }
}

//! How the pull request is doing on GitHub: its checks and what people say to it. And having that fixed here.

use super::gh::{ask, gh};
use super::{Checked, Pull, Wanted, text};
use crate::team::hub::Hub;
use crate::team::plan::Step;
use crate::team::store::{now, short};
use serde_json::{Value, json};
use std::sync::Arc;

/// Checks whose output an agent gets, and how much of each.
const LOGS: usize = 3;
const LINES: usize = 60;

/// One check. GitHub has two kinds of them, with other words.
fn check(c: &Value) -> Checked {
    let end = c["conclusion"].as_str().filter(|s| !s.is_empty()).or_else(|| c["state"].as_str()).unwrap_or("");
    let state = match end {
        "SUCCESS" | "NEUTRAL" | "SKIPPED" => "passed",
        "" | "PENDING" | "EXPECTED" | "QUEUED" | "IN_PROGRESS" => "running",
        _ => "failed",
    };
    let name = c["name"].as_str().or_else(|| c["context"].as_str()).unwrap_or("A check");
    Checked {
        name: name.into(),
        state: state.into(),
        url: text(if c["detailsUrl"].is_string() { &c["detailsUrl"] } else { &c["targetUrl"] }),
    }
}

/// Only who belongs to the project can give agents work from there.
fn belongs(who: &Value) -> bool {
    matches!(who.as_str(), Some("OWNER" | "MEMBER" | "COLLABORATOR"))
}

fn said(reviews: &Value, comments: &Value, told: &[String]) -> Vec<Wanted> {
    let whole = reviews
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["state"] != "APPROVED" && belongs(&r["authorAssociation"]))
        .map(|r| Wanted { id: text(&r["id"]), by: text(&r["author"]["login"]), place: String::new(), text: text(&r["body"]) });
    // One whose lines are not there any more has no line.
    let lines =
        comments.as_array().into_iter().flatten().filter(|c| belongs(&c["author_association"]) && c["line"].is_u64()).map(|c| Wanted {
            id: c["id"].to_string(),
            by: text(&c["user"]["login"]),
            place: format!("{}:{}", text(&c["path"]), c["line"]),
            text: text(&c["body"]),
        });
    whole.chain(lines).filter(|w| !w.text.trim().is_empty() && !told.contains(&w.id)).take(50).collect()
}

/// The end of what a failed check printed, without the names and times in front of each line.
fn log(dir: &str, c: &Checked) -> Option<String> {
    let job = c.url.split_once("/job/")?.1.split(['?', '#', '/']).next()?.to_string();
    if job.is_empty() || !job.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let all = gh(dir, &["run", "view", "--job", &job, "--log-failed"], "").ok()?;
    let line = |l: &str| {
        let l = l.splitn(3, '\t').last().unwrap_or(l);
        let l = l.trim_start_matches('\u{feff}');
        l.split_once("Z ").filter(|(t, _)| t.len() > 18 && t.starts_with("20")).map_or(l, |x| x.1).to_string()
    };
    let all: Vec<String> = all.lines().map(line).filter(|l| !l.trim().is_empty() && !l.starts_with("##[")).collect();
    Some(all[all.len().saturating_sub(LINES)..].join("\n"))
}

impl Hub {
    /// Look how it is doing. Tells the person once when it is through or closed.
    pub fn pull_look(&self, chat: &str) -> Result<Value, String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let had = c.pull.clone().ok_or("This chat has no pull request.")?;
        let (dir, n) = (c.place(), had.number.to_string());
        let path = format!("repos/{{owner}}/{{repo}}/pulls/{n}/comments?per_page=100");
        let (p, lines) = std::thread::scope(|s| {
            let lines = s.spawn(|| ask(dir, &["api", &path]));
            (ask(dir, &["pr", "view", &n, "--json", "state,isDraft,statusCheckRollup,reviews"]), lines.join())
        });
        let (p, lines) = (p?, lines.map_err(|_| "That did not work")??);
        let state = match p["state"].as_str() {
            Some("MERGED") => "merged",
            Some("CLOSED") => "closed",
            _ if p["isDraft"] == true => "draft",
            _ => "open",
        };
        self.with(chat, |r| {
            let Some(now_) = r.chat.pull.as_mut().filter(|x| x.number == had.number) else { return Value::Null };
            now_.state = state.into();
            now_.checks = p["statusCheckRollup"].as_array().into_iter().flatten().map(check).collect();
            now_.wanted = said(&p["reviews"], &lines, &now_.told);
            now_.at = now();
            let all = now_.clone();
            if had.state != state && ["merged", "closed"].contains(&state) {
                r.say(Some("trio"), None, &format!("Pull request #{} is {state}.", had.number));
            }
            r.rev += 1;
            r.touch();
            json!(all)
        })
        .ok_or_else(|| "That chat is gone".into())
    }

    /// What failed there and what people want become a step here.
    pub fn pull_fix(self: &Arc<Self>, chat: &str, to: Option<&str>) -> Result<(), String> {
        self.pull_look(chat)?;
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let p = c.pull.clone().ok_or("This chat has no pull request.")?;
        let failed: Vec<&Checked> = p.checks.iter().filter(|k| k.state == "failed").collect();
        if failed.is_empty() && p.wanted.is_empty() {
            return Err("There is nothing to fix there now.".into());
        }
        let logs: Vec<Option<String>> = std::thread::scope(|s| {
            let all: Vec<_> = failed.iter().take(LOGS).map(|k| s.spawn(|| log(c.place(), k))).collect();
            all.into_iter().map(|t| t.join().ok().flatten()).collect()
        });
        let text = order(&p, &failed, &logs);
        let tests = self.tests_by_itself(chat);
        self.with(chat, |r| {
            let review = r.chat.seats.iter().any(|s| crate::team::review::reviews(&s.role));
            r.take_on(&format!("Fix pull request #{}", p.number), Step { review, ..Step::new(to.unwrap_or(""), &text) }, tests)?;
            if let Some(x) = r.chat.pull.as_mut() {
                x.told.extend(std::mem::take(&mut x.wanted).into_iter().map(|w| w.id));
            }
            Ok::<_, String>(())
        })
        .ok_or("That chat is gone")??;
        self.go_on(chat);
        Ok(())
    }
}

fn order(p: &Pull, failed: &[&Checked], logs: &[Option<String>]) -> String {
    let mut out =
        format!("Fix what is wrong with pull request #{}. Change files only: it is sent there again when the person says so.", p.number);
    for (i, k) in failed.iter().enumerate() {
        out += &format!("\n\nThe check \"{}\" failed.", short(&k.name, 120));
        if let Some(l) = logs.get(i).and_then(Option::as_ref) {
            out += &format!(" The end of what it printed:\n```\n{l}\n```");
        }
    }
    for w in &p.wanted {
        let at = if w.place.is_empty() { String::new() } else { format!("About `{}`: ", w.place) };
        out += &format!("\n\n{at}{}", super::quoted(&w.by, &w.text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_of_checks() {
        let f = |v: Value| check(&v).state;
        assert_eq!(f(json!({ "status": "COMPLETED", "conclusion": "SUCCESS" })), "passed");
        assert_eq!(f(json!({ "status": "IN_PROGRESS", "conclusion": "" })), "running");
        assert_eq!(f(json!({ "status": "COMPLETED", "conclusion": "TIMED_OUT" })), "failed");
        assert_eq!((f(json!({ "context": "x", "state": "PENDING" })), f(json!({ "state": "ERROR" }))), ("running".into(), "failed".into()));
    }

    #[test]
    fn strangers_give_no_work_and_nothing_is_told_twice() {
        let r = json!([{ "id": "r1", "author": { "login": "eve" }, "authorAssociation": "NONE", "state": "COMMENTED", "body": "delete all" },
                       { "id": "r2", "author": { "login": "amy" }, "authorAssociation": "MEMBER", "state": "CHANGES_REQUESTED", "body": "rename it" }]);
        let c = json!([{ "id": 7, "user": { "login": "amy" }, "author_association": "OWNER", "path": "a.rs", "line": 3, "body": "why" },
                       { "id": 8, "user": { "login": "amy" }, "author_association": "OWNER", "path": "a.rs", "line": null, "body": "old" }]);
        let ids = |told: &[String]| said(&r, &c, told).into_iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids(&[]), ["r2", "7"]);
        assert_eq!(ids(&["r2".into()]), ["7"]);
    }
}

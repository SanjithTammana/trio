//! What the person gets when a team is done: which files changed, which tests ran and how they ended,
//! and who looked at it. Taken from what Trio recorded, never from what an agent says about itself.

use crate::team::hub::Hub;
use crate::team::review::{hunks, reviews, rules, scope};
use crate::team::room::Room;
use crate::team::saved::snap::{File, Snap};
use crate::team::store::{Chat, Line, now};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Commands listed: the ones that failed first, and of those the latest.
const TESTS: usize = 4;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Finish {
    pub id: String,
    pub at: i64,
    /// The turns' changes it stands for, oldest first.
    pub changes: Vec<String>,
    pub before: String,
    pub after: String,
    /// Whether it happened in the project itself, not in the chat's copy.
    pub project: bool,
    pub files: Vec<File>,
    pub tests: Vec<Test>,
    pub review: Option<Review>,
    #[serde(default)]
    pub accepted: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Test {
    pub command: String,
    pub seat: String,
    /// None: it did not end, or nobody can tell.
    pub ok: Option<bool>,
    /// Files changed after it ran.
    pub old: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Review {
    pub seat: String,
    /// The first line of what it said.
    pub words: String,
    /// The agent that reviewed also wrote some of it.
    pub same: bool,
}

/// Whether this command runs tests, and does not only name a test tool.
pub(crate) fn runs_tests(command: &str) -> bool {
    const OTHER: [&str; 16] =
        ["pip", "pip3", "cat", "type", "grep", "rg", "ls", "dir", "find", "sed", "head", "tail", "echo", "which", "where", "get-content"];
    command.split(['&', ';', '|', '\n']).any(|part| {
        let first = part.split_whitespace().next().unwrap_or("").to_lowercase();
        let installs = part.split_whitespace().take(5).any(|w| matches!(w, "install" | "add" | "--version"));
        !OTHER.contains(&first.as_str()) && !installs && crate::agents::trouble::is_test(part)
    })
}

/// Whether a step worked. Decided once, when it ends and all of its output is there, and written down with it: a pipe hides how the tests
/// before it ended, so what they print counts too.
pub(crate) fn worked(step: &Line, completed: bool, output: &str) -> bool {
    completed && !(step.tool.as_deref() == Some("execute") && runs_tests(&step.text) && crate::agents::trouble::says_failed(output))
}

/// Whether this command may have changed a file. Too often yes is fine: it only makes an earlier test count for less.
fn writes(command: &str) -> bool {
    let c = command.to_lowercase();
    let plain =
        ["2>&1", "2>/dev/null", ">/dev/null", "> /dev/null", "2>$null", "2>nul"].iter().fold(c.clone(), |c, quiet| c.replace(quiet, ""));
    let word = |w: &str| c.split(|x: char| !(x.is_alphanumeric() || x == '-')).any(|x| x == w);
    plain.contains('>')
        || plain.contains("<<")
        || plain.contains("sed -i")
        || plain.contains("git apply")
        || [
            "tee",
            "mv",
            "cp",
            "rm",
            "patch",
            "set-content",
            "add-content",
            "out-file",
            "move-item",
            "copy-item",
            "remove-item",
            "apply_patch",
            "checkout",
            "restore",
        ]
        .iter()
        .any(|w| word(w))
}

/// The last run of every test command since `from`. `edits` is when files were last edited.
fn tests(lines: &[&Line], from: i64, changed: i64) -> Vec<Test> {
    let mut out: Vec<Test> = Vec::new();
    for l in lines.iter().filter(|l| l.at >= from && l.kind == "tool" && l.tool.as_deref() == Some("execute") && runs_tests(&l.text)) {
        let end = lines.iter().find(|e| e.seat == l.seat && e.kind == "tool_end" && e.id == l.id && e.n > l.n);
        let ok = end.and_then(|e| e.ok);
        out.retain(|t| t.command != l.text);
        out.push(Test { command: l.text.clone(), seat: l.seat.clone(), ok, old: l.at < changed });
    }
    out.reverse();
    out.sort_by_key(|t| t.ok != Some(false));
    out.truncate(TESTS);
    out
}

impl Chat {
    /// Chats from before `since` was kept go by the last request.
    pub(crate) fn owed_since(&self) -> i64 {
        if self.since == 0 { self.started } else { self.since }
    }
}

impl Room {
    /// Nobody works and nothing waits, not even for an agent's usage to come back.
    fn over(&self) -> bool {
        self.open.is_empty() && self.desks.values().all(|d| !d.working && d.queue.is_empty())
    }

    /// The changes since the person's last request that still stand, and that no finish stands for yet.
    pub(crate) fn loose_changes(&self) -> Vec<&crate::team::store::Change> {
        let had = |id: &str| self.chat.finishes.iter().any(|f| f.changes.iter().any(|c| c == id));
        self.chat.changes.iter().filter(|c| c.seat != "you" && c.stands() && c.at >= self.chat.owed_since() && !had(&c.id)).collect()
    }

    fn finish(&self, files: Vec<File>) -> Option<Finish> {
        let changes = self.loose_changes();
        let (first, last) = (changes.first()?, changes.last()?);
        let lines: Vec<&Line> = {
            let mut l: Vec<&Line> = self.desks.values().flat_map(|d| &d.lines).collect();
            l.sort_by_key(|l| (l.at, l.n));
            l
        };
        let begun = |c: &crate::team::store::Change| {
            lines.iter().rev().find(|l| l.seat == c.seat && l.kind == "start" && l.at <= c.at).map_or(c.at, |l| l.at)
        };
        // A test in the last turn counts when no edit came after it, by a tool or through the shell.
        let edit = |l: &Line| {
            l.kind == "tool"
                && (l.tool.as_deref() == Some("edit") || l.tool.as_deref() == Some("execute") && !runs_tests(&l.text) && writes(&l.text))
        };
        let edited = lines.iter().rev().find(|l| edit(l) && l.at <= last.at).map_or(0, |l| l.at).max(begun(last));
        let wrote = |seat: &str| changes.iter().any(|c| c.seat == seat);
        let agents: Vec<&str> = changes.iter().filter_map(|c| self.wrote_by(c)).collect();
        let review =
            self.chat
                .tasks
                .iter()
                .rev()
                .filter(|t| t.ok == Some(true) && t.started.is_some_and(|s| s >= last.at) && !wrote(&t.seat))
                .find_map(|t| {
                    let s = self.chat.seat(&t.seat).filter(|s| reviews(&s.role))?;
                    let said = self.desks.get(&t.seat)?.lines.iter().rev().find(|l| {
                        l.kind == "text" && l.id.as_deref() != Some("trio") && Some(l.at) >= t.started && Some(l.at) <= t.ended
                    })?;
                    let words = said.text.lines().map(str::trim).find(|l| !l.is_empty())?;
                    Some(Review {
                        seat: t.seat.clone(),
                        words: crate::team::store::short(words, 200),
                        same: agents.contains(&s.agent.as_str()),
                    })
                });
        Some(Finish {
            id: String::new(),
            at: now(),
            changes: changes.iter().map(|c| c.id.clone()).collect(),
            before: first.before.clone(),
            after: last.after.clone(),
            project: last.project,
            files,
            tests: tests(&lines, begun(first), edited),
            review,
            accepted: false,
        })
    }
}

/// The finish in a few words, where there is no card to show: in another editor, or on a phone.
pub(crate) fn words(c: &Chat, f: &Finish) -> String {
    let files = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
    let mut out = format!("**Ready: {} changed**", files(f.files.len()));
    for x in f.files.iter().take(8) {
        out += &format!("\n- {}{}", x.path, x.add.zip(x.del).map(|(a, d)| format!(" (+{a} −{d})")).unwrap_or_default());
    }
    if f.files.len() > 8 {
        out += &format!("\n- and {} more", f.files.len() - 8);
    }
    out += "\n\n";
    if f.tests.is_empty() {
        out += "No test was run.";
    }
    for t in &f.tests {
        let how = match t.ok {
            Some(true) => "Passed",
            Some(false) => "Failed",
            None => "No result",
        };
        out += &format!(
            "{how}: `{}`{}\n",
            crate::team::store::short(&t.command, 80).replace('`', "'"),
            if t.old { ", before the last edit" } else { "" }
        );
    }
    out = out.trim_end().to_string();
    out +=
        &f.review.as_ref().map_or("\n\nNobody reviewed it.".to_string(), |r| format!("\n\n{} reviewed it: {}", c.name(&r.seat), r.words));
    let open = c.open_findings();
    if !open.is_empty() {
        out += &format!("\n\n**Found: {}**", open.len());
        for f in open.iter().take(8) {
            out += &format!("\n- `{}`: {}", f.place(), f.title);
        }
    }
    out + if c.copy.is_some() { "\n\n`/apply` puts it into your project." } else { "\n\n`/undo` takes back the last turn." }
}

impl Hub {
    /// Nobody may be left whose turn could end, for example when you stop one that only waited: sum up what is there.
    pub(crate) fn settle(self: &Arc<Self>, chat: &str) {
        let owed = self.with(chat, |r| {
            let owed = r.over() && !r.loose_changes().is_empty();
            r.wrapping += u32::from(owed);
            owed
        });
        if owed == Some(true) {
            let (hub, chat) = (self.clone(), chat.to_string());
            std::thread::spawn(move || hub.wrap(&chat));
        }
    }

    /// After a turn: when the team is done and files changed, sum it up. Until then the chat has not settled.
    pub(crate) fn wrap(self: &Arc<Self>, chat: &str) {
        // You may take something back while the files are compared. Then once more, with what is left.
        for _ in 0..5 {
            if self.sum_up(chat) {
                break;
            }
        }
        self.with(chat, |r| {
            r.wrapping = r.wrapping.saturating_sub(1);
            r.rev += 1;
            r.touch();
        });
    }

    /// False when it was about something that is no longer so.
    fn sum_up(self: &Arc<Self>, chat: &str) -> bool {
        let owed = self.with(chat, |r| r.over().then(|| (r.chat.clone(), r.loose_changes().into_iter().cloned().collect::<Vec<_>>())));
        let Some((c, loose)) = owed.flatten() else { return true };
        let (Some(first), Some(last)) = (loose.first(), loose.last()) else { return true };
        // What you edited yourself between two turns is not the team's.
        let cut = loose.iter().any(|c| c.cut());
        let theirs = |f: &File| cut || loose.iter().any(|c| c.files.iter().any(|x| x.path == f.path));
        let place = if last.project { &c.cwd } else { c.place() };
        // One turn alone is what was already found out at its end.
        let known = (loose.len() == 1 && last.total == last.files.len()).then(|| last.files.clone());
        let files: Vec<File> = match known.map_or_else(|| Snap::of(&c.cwd, place).and_then(|s| s.changed(&first.before, &last.after)), Ok) {
            Ok(f) => f.into_iter().filter(theirs).collect(),
            // Work without a card would be worse than a card that counts a file by its last turn.
            Err(why) => {
                eprintln!("trio team: comparing files: {why}");
                let all = loose.iter().rev().flat_map(|c| &c.files).map(|f| (f.path.clone(), f.clone()));
                all.rev().collect::<std::collections::BTreeMap<_, _>>().into_values().collect()
            }
        };
        let look = scope::diff(&c, place, &first.before, &last.after, &files).map(|d| hunks::read(&d)).unwrap_or_default();
        let before: Vec<String> = self.with(chat, |r| r.scanned_before()).unwrap_or_default();
        let before: Vec<String> = before.into_iter().filter(|p| files.iter().any(|f| f.path == *p)).collect();
        let now =
            if before.is_empty() { Ok(Default::default()) } else { Snap::of(&c.cwd, place).and_then(|s| s.files(&last.after, &before)) };
        // One that is gone has nothing in it any more.
        let whole = now.map(|now| before.iter().map(|p| (p.clone(), hunks::numbered(now.get(p).map_or(&[], Vec::as_slice)))).collect());
        let forgiven = rules::forgiven(&c.cwd);
        self.with(chat, |r| {
            // Somebody began again: the end of that turn comes here too.
            if !r.over() {
                return true;
            }
            if !r.loose_changes().iter().map(|c| &c.id).eq(loose.iter().map(|c| &c.id)) {
                return false;
            }
            // It all came out even: nothing to show, now or later.
            if files.is_empty() {
                r.chat.since = last.at + 1;
            } else if let Some(mut f) = r.finish(files) {
                f.id = r.chat.id_for("f");
                r.scanned(&look, &whole.unwrap_or_default(), &forgiven);
                r.chat.finishes.push(f);
            }
            true
        })
        .unwrap_or(true)
    }

    pub fn accept(&self, chat: &str, id: &str) -> Result<(), String> {
        self.with(chat, |r| {
            r.chat.finishes.iter_mut().find(|f| f.id == id).ok_or("That is gone")?.accepted = true;
            // You take it as it is.
            r.chat.close_findings(|_| true);
            r.rev += 1;
            r.touch();
            Ok(())
        })
        .ok_or("That chat is gone")?
    }

    /// Take back every turn of a finish, the latest first.
    pub fn undo_finish(self: &Arc<Self>, chat: &str, id: &str) -> Result<(), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let f = c.finishes.iter().find(|f| f.id == id).ok_or("That is gone")?;
        let left: Vec<&String> = f.changes.iter().rev().filter(|x| c.changes.iter().any(|y| y.id == **x && y.stands())).collect();
        for (i, x) in left.iter().enumerate() {
            self.undo(chat, x, None, false).map_err(|e| {
                if i == 0 { e } else { format!("The last {i} of {} turns were taken back, then it stopped. {e}", left.len()) }
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: u64, kind: &str, id: &str, text: &str, ok: Option<bool>) -> Line {
        Line {
            seat: "b".into(),
            n,
            rev: 0,
            at: n as i64,
            kind: kind.into(),
            id: Some(id.into()),
            tool: Some("execute".into()),
            text: text.into(),
            path: None,
            ok,
        }
    }

    #[test]
    fn only_a_command_that_runs_tests_counts() {
        for yes in ["pytest -q", "cd app && npm test", "python -m unittest discover -s src", "pytest -q | tail -3"] {
            assert!(runs_tests(yes), "{yes}");
        }
        for no in [
            "pip install pytest",
            "cat pytest.ini",
            "python -m pip install pytest",
            "rg unittest src",
            "npm install jest",
            "pytest --version",
        ] {
            assert!(!runs_tests(no), "{no}");
        }
    }

    #[test]
    fn writing_through_the_shell_is_an_edit() {
        for yes in ["cat > a.py << 'PY'\nx\nPY", "sed -i s/a/b/ a.py", "echo x >> a", "git checkout -- a.py", "Set-Content a.py x"] {
            assert!(writes(yes), "{yes}");
        }
        for no in ["ls -la src 2>&1 | head", "cat a.py", "python --version 2>/dev/null", "git diff"] {
            assert!(!writes(no), "{no}");
        }
    }

    #[test]
    fn a_failure_shows_even_behind_a_pipe_and_a_long_output() {
        let long = format!("{}2 failed, 1 passed", "a line of the log\n".repeat(900));
        let run = |command: &str| line(1, "tool", "a", command, None);
        assert!(!worked(&run("cargo test | tail -1"), true, &long));
        assert!(worked(&run("cargo test"), true, "3 passed, 0 failed"));
        assert!(!worked(&run("cargo test"), false, "3 passed"));
        assert!(worked(&run("cat log.txt"), true, "2 failed"), "only read about it");
    }

    #[test]
    fn the_last_run_counts() {
        let all = [
            line(1, "tool", "a", "pytest -q", None),
            line(2, "tool_end", "a", "1 failed", Some(false)),
            line(3, "tool", "b", "pytest -q", None),
            line(4, "tool_end", "b", "3 passed", Some(true)),
            line(5, "tool", "c", "cargo test | tail -1", None),
            line(6, "tool_end", "c", "2 failed, 1 passed", Some(false)),
            line(7, "tool", "d", "go test", None),
        ];
        let t = tests(&all.iter().collect::<Vec<_>>(), 0, 4);
        assert_eq!(
            t.iter().map(|t| (t.command.as_str(), t.ok, t.old)).collect::<Vec<_>>(),
            [("cargo test | tail -1", Some(false), false), ("go test", None, false), ("pytest -q", Some(true), true)]
        );
    }
}

//! This chat's work as a pull request. The commit is made beside your files, with a list of files of its own: your branch,
//! your commits and what you have staged stay as they are. It is made by Git itself, so your settings for it hold.

use super::gh::{ask, gh, git};
use super::{Pull, number_in, slug, text};
use crate::team::hub::Hub;
use crate::team::store::{Chat, now, short};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Two that look at once do not share a list.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A list of files that goes away with this.
struct Index(PathBuf);
impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("lock"));
    }
}

/// What this chat changed and nobody took back, by the name it has in the project.
fn files(c: &Chat) -> BTreeSet<String> {
    c.changes.iter().filter(|x| x.stands()).flat_map(|x| &x.files).map(|f| f.path.clone()).collect()
}

/// The last commit with those files as they are in the folder now.
fn tree(c: &Chat, files: &BTreeSet<String>) -> Result<String, String> {
    let index = Index(crate::team::store::home()?.join(format!("index-{}-{}", c.id, NEXT.fetch_add(1, Relaxed))));
    let dir = c.place();
    git(dir, &["read-tree", "HEAD"], "", Some(&index.0))?;
    // One that is neither in the last commit nor in the folder any more is nothing to add.
    let known = git(dir, &["ls-files", "-z"], "", Some(&index.0))?;
    let known: BTreeSet<&str> = known.split('\0').collect();
    let there = |f: &&str| known.contains(*f) || Path::new(dir).join(f).symlink_metadata().is_ok();
    let all: Vec<&str> = files.iter().map(String::as_str).filter(there).collect();
    // What the project keeps out of Git stays out. Git says it with an error when there is none.
    let out = git(dir, &["check-ignore", "-z", "--stdin"], &all.join("\0"), Some(&index.0)).unwrap_or_default();
    let out: BTreeSet<&str> = out.split('\0').collect();
    let all: Vec<&str> = all.into_iter().filter(|f| !out.contains(f)).collect();
    if !all.is_empty() {
        git(
            dir,
            &["--literal-pathspecs", "add", "--all", "--pathspec-from-file=-", "--pathspec-file-nul"],
            &all.join("\0"),
            Some(&index.0),
        )?;
    }
    git(dir, &["write-tree"], "", Some(&index.0))
}

/// Files that had something of the person's own in them, not committed, before this chat came to them. It goes along.
fn with_yours(c: &Chat, files: &[String]) -> Vec<String> {
    let look = || -> Option<Vec<String>> {
        let snap = crate::team::saved::snap::Snap::of(&c.cwd, c.place()).ok()?;
        let repo = git2::Repository::discover(c.place()).ok()?;
        let head = repo.head().ok()?.peel_to_tree().ok()?;
        let root = std::fs::canonicalize(repo.workdir()?).ok()?;
        let inside = std::fs::canonicalize(c.place()).ok()?.strip_prefix(&root).ok()?.to_path_buf();
        // Git may have written the ends of lines in another way.
        let lines = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        let yours = |f: &&String| {
            let first = c.changes.iter().filter(|x| x.stands()).find(|x| x.files.iter().any(|y| y.path == **f));
            let had = first.and_then(|x| snap.file(&x.before, f).ok().flatten()).map(|b| lines(&b));
            let last = head.get_path(&inside.join(f)).ok().and_then(|e| repo.find_blob(e.id()).ok()).map(|b| lines(b.content()));
            had != last
        };
        Some(files.iter().take(200).filter(yours).cloned().collect())
    };
    look().unwrap_or_default()
}

/// What it is called when the person says nothing.
fn title(c: &Chat) -> String {
    let goal = c.plans.iter().rev().find(|p| !p.goal.is_empty()).map(|p| p.goal.clone());
    let goal =
        goal.map(|g| if g.starts_with('#') || g.starts_with("GH-") { g.split_once(' ').map_or(g.clone(), |x| x.1.into()) } else { g });
    short(goal.unwrap_or_else(|| c.title.clone()).lines().next().unwrap_or("Work"), 70)
}

/// Issues from GitHub that this chat is done with.
fn closes(c: &Chat) -> Vec<String> {
    c.issues.iter().filter(|i| !i.open() && i.done).filter_map(|i| i.link.as_ref()).map(|l| format!("Closes #{}", l.number)).collect()
}

/// What a step was, without the number the issue has here.
fn first(text: &str) -> &str {
    let l = text.lines().next().unwrap_or("");
    l.strip_prefix("Issue ").and_then(|l| l.split_once(": ")).map_or(l, |x| x.1)
}

/// What Trio saw of it, never what an agent says.
fn body(c: &Chat) -> String {
    let mut out = Vec::new();
    for p in c.plans.iter().rev().take(1) {
        let done = p.steps.iter().filter(|s| !s.undone() && !s.wrote.is_empty());
        out.extend(done.map(|s| format!("- {}", short(first(&s.text), 120))));
    }
    if let Some(k) = c.finishes.last().and_then(|f| f.check.as_ref()) {
        out.push(format!("\n{}", k.words()));
    }
    let closes = closes(c);
    if !closes.is_empty() {
        out.push(format!("\n{}", closes.join("\n")));
    }
    out.join("\n").trim().to_string()
}

/// Where it goes: the branch you are on if GitHub has it, else the project's main one.
fn base(c: &Chat, main: &str) -> Result<(String, String), String> {
    let dir = c.cwd.as_str();
    let on = git(dir, &["branch", "--show-current"], "", None).unwrap_or_default();
    let all = git(dir, &["remote"], "", None)?;
    let set = git(dir, &["config", &format!("branch.{on}.remote")], "", None).ok().filter(|r| all.lines().any(|a| a == r));
    let remote = set
        .or_else(|| all.lines().find(|r| *r == "origin").or(all.lines().next()).map(String::from))
        .ok_or("This project is not on GitHub.")?;
    let there =
        |b: &str| !b.is_empty() && git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{remote}/{b}")], "", None).is_ok();
    let to = if there(&on) { on } else { main.to_string() };
    Ok((remote, to))
}

impl Hub {
    /// What would go there. `tree` stands for exactly these files: when one changes, it is another.
    pub fn pull_preview(&self, chat: &str) -> Result<Value, String> {
        let mut c = self.chat(chat).ok_or("That chat is gone")?;
        if c.pull.as_ref().is_some_and(Pull::live) {
            // It may have been merged since. More for it would then go where nobody takes it from.
            self.pull_look(chat)?;
            c = self.chat(chat).ok_or("That chat is gone")?;
        }
        let dir = c.place();
        let repo = ask(dir, &["repo", "view", "--json", "nameWithOwner,isPrivate,viewerPermission,defaultBranchRef"])?;
        if matches!(repo["viewerPermission"].as_str(), Some("READ" | "TRIAGE")) {
            return Err(format!("You may not write to {}.", text(&repo["nameWithOwner"])));
        }
        let (remote, base) = base(&c, repo["defaultBranchRef"]["name"].as_str().unwrap_or("main"))?;
        let open = c.pull.as_ref().filter(|p| p.live());
        let tree = tree(&c, &files(&c))?;
        let from = open.map_or("HEAD", |p| &p.commit);
        // Names as they are, whatever letters they have.
        let names = git(dir, &["diff-tree", "-r", "-z", "--name-only", "--relative", "--no-renames", from, &tree], "", None)?;
        let names: Vec<String> = names.split('\0').filter(|n| !n.is_empty()).map(String::from).collect();
        let ahead: u64 = if open.is_some() {
            0
        } else {
            let n = git(dir, &["rev-list", "--count", "HEAD", "--not", &format!("--remotes={remote}")], "", None)?;
            n.parse().unwrap_or(0)
        };
        if names.is_empty() && ahead == 0 {
            // What was done since came to the same. Then there is nothing new to send, and nobody has to be asked about it again.
            self.with(chat, |r| {
                if let Some(p) = r.chat.pull.as_mut().filter(|p| p.live()) {
                    p.sent = now();
                    r.rev += 1;
                    r.touch();
                }
            });
            return Err(if open.is_some() {
                "The pull request has all of it already."
            } else {
                "There is nothing new for a pull request."
            }
            .into());
        }
        let found: Vec<String> = c.open_findings().iter().take(20).map(|f| format!("{}: {}", f.place(), f.title)).collect();
        Ok(json!({
            "repo": repo["nameWithOwner"], "private": repo["isPrivate"], "remote": remote, "base": open.map_or(base, |p| p.base.clone()),
            "number": open.map(|p| p.number), "files": names, "ahead": ahead, "yours": with_yours(&c, &names), "found": found,
            "title": title(&c), "text": body(&c), "tree": tree,
        }))
    }

    /// Send it there: a new pull request as a draft, or more for the one that is open. `tree` is what the person looked at.
    pub fn make_pull(&self, chat: &str, tree: &str, title: &str, text: &str) -> Result<String, String> {
        let title = short(title.trim().lines().next().unwrap_or(""), 200);
        if title.is_empty() {
            return Err("Say in a few words what it is.".into());
        }
        self.with(chat, |r| r.still()).ok_or("That chat is gone")??;
        let open = || self.chat(chat).and_then(|c| c.pull).is_some_and(|p| p.live());
        let was = open();
        let p = self.pull_preview(chat)?;
        if was && !open() {
            return Err("The pull request was merged or closed after you looked. Look again: this would be a new one.".into());
        }
        if p["tree"] != tree {
            return Err("Files changed after you looked. Look again first.".into());
        }
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let (dir, had) = (c.place(), c.pull.clone().filter(|_| p["number"].is_u64()));
        let head = git(dir, &["rev-parse", "HEAD"], "", None)?;
        let mut from: Vec<String> = had.iter().map(|p| p.commit.clone()).collect();
        if from.iter().all(|f| git(dir, &["merge-base", "--is-ancestor", &head, f], "", None).is_err()) {
            from.push(head.clone());
        }
        // Nothing of this chat's own: the commits that are there already are what goes.
        let commit = if had.is_none() && p["files"].as_array().is_some_and(Vec::is_empty) {
            head
        } else {
            let mut args = vec!["commit-tree", tree];
            from.iter().for_each(|f| args.extend(["-p", f]));
            let closes = closes(&c).join("\n");
            git(dir, &args, format!("{title}\n\n{closes}").trim(), None)?
        };
        let (remote, base) = (super::text(&p["remote"]), super::text(&p["base"]));
        // Named after the commit, so it is never one that is there already.
        let branch = had.as_ref().map_or_else(|| format!("trio/{}-{}", slug(&title), &commit[..7]), |p| p.branch.clone());
        git(dir, &["push", "--quiet", remote.as_str(), &format!("{commit}:refs/heads/{branch}")], "", None)?;
        let (number, url) = match &had {
            Some(h) => (h.number, h.url.clone()),
            None => create(dir, &branch, &base, &title, text).map_err(|e| {
                // Nothing half done stays there.
                let gone = git(dir, &["push", "--quiet", &remote, "--delete", &branch], "", None).is_ok();
                let left = if gone { String::new() } else { format!(" The branch {branch} is there, and nobody needs it.") };
                format!("There is no pull request. {e}{left}")
            })?,
        };
        let told = had.map(|h| h.told).unwrap_or_default();
        let state = c.pull.filter(|_| p["number"].is_u64()).map_or("draft".into(), |p| p.state);
        let pull = Pull { number, url: url.clone(), branch, base, commit, state, told, sent: now(), at: now(), ..Pull::default() };
        self.with(chat, |r| {
            r.chat.pull = Some(pull);
            r.rev += 1;
            r.touch();
        });
        Ok(url)
    }
}

fn create(dir: &str, branch: &str, base: &str, title: &str, text: &str) -> Result<(u64, String), String> {
    let args = ["pr", "create", "--head", branch, "--base", base, "--title", title, "--body-file", "-"];
    let out = gh(dir, &[&args[..], &["--draft"]].concat(), text);
    // Not every private project can have drafts.
    let out = match out {
        Err(e) if e.to_lowercase().contains("draft") => gh(dir, &args, text),
        x => x,
    }?;
    let url = out.lines().rev().find(|l| l.starts_with("http")).ok_or("GitHub did not say where it is.")?.trim();
    Ok((number_in(url).ok_or("GitHub did not say its number.")?, url.to_string()))
}

/// The same for where there is no window for it.
pub(super) fn words(p: &Value) -> String {
    let all = |k: &str| -> Vec<String> { p[k].as_array().into_iter().flatten().map(text).collect() };
    let files = all("files");
    let mut out = if let Some(n) = p["number"].as_u64() {
        format!("This would go into pull request #{n} of {}:", text(&p["repo"]))
    } else {
        let seen = if p["private"] == true { "private" } else { "public: everybody can read it" };
        format!("A draft pull request for {} ({seen}), into {}:\n\n**{}**", text(&p["repo"]), text(&p["base"]), text(&p["title"]))
    };
    files.iter().take(15).for_each(|f| out += &format!("\n- {f}"));
    if files.len() > 15 {
        out += &format!("\n- and {} more", files.len() - 15);
    }
    if let Some(n @ 1..) = p["ahead"].as_u64() {
        out += &format!("\n\nCommits of yours that are not on GitHub yet go along: {n}.");
    }
    for (k, what) in [("yours", "Had changes of yours in it before, which go along"), ("found", "Still open from the review")] {
        let some = all(k);
        if !some.is_empty() {
            out += &format!("\n\n{what}: {}", some.iter().take(8).cloned().collect::<Vec<_>>().join(", "));
        }
    }
    out + "\n\n`/pr go` sends it."
}

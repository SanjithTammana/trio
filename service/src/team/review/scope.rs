//! What is there to review: what the team changed since the last review, and how it looks as a diff.

use crate::team::hub::Hub;
use crate::team::review::hunks::{self, Shown};
use crate::team::review::rules;
use crate::team::room::Room;
use crate::team::saved::snap::{File, Snap};
use crate::team::store::{Change, Chat};
use std::collections::BTreeMap;

/// The most of a diff one answer carries. The rest is asked for file by file.
const LONGEST: usize = 48_000;
/// More files than this are only listed.
const MOST: usize = 200;

/// What a reviewer was shown. Its findings are held against it.
#[derive(Clone)]
pub(crate) struct Seen {
    /// The changes it had: they need no second look.
    pub(crate) had: Vec<String>,
    /// The step it is about. None: everything that is new.
    pub(crate) about: Option<String>,
    pub(crate) files: BTreeMap<String, Shown>,
}

pub(crate) struct Scope {
    pub(crate) files: Vec<File>,
    pub(crate) seen: Seen,
    diff: String,
}

impl Room {
    /// Changes that still stand and that you have not accepted. Without `all`, only those nobody reviewed yet.
    pub(crate) fn unreviewed(&self, all: bool) -> Vec<&Change> {
        let done = |id: &str| self.chat.finishes.iter().any(|f| f.accepted && f.changes.iter().any(|c| c == id));
        let new = |c: &&Change| all || c.reviewed.is_none();
        self.chat.changes.iter().filter(|c| c.seat != "you" && c.stands() && !done(&c.id)).filter(new).collect()
    }
}

/// The diff between two states, for these files.
pub(crate) fn diff(c: &Chat, place: &str, before: &str, after: &str, files: &[File]) -> Result<String, String> {
    let named: Vec<String> = files.iter().take(MOST).map(|f| f.path.clone()).collect();
    Snap::of(&c.cwd, place)?.diff(before, after, &named)
}

pub(crate) fn scope(hub: &Hub, chat: &str, seat: &str, all: bool) -> Result<Scope, String> {
    let found = hub.with(chat, |r| {
        if let Some((s, key)) = r.chat.step_looked_at(seat) {
            let its: Vec<Change> = r.chat.wrote(s).into_iter().cloned().collect();
            let new: Vec<Change> = its.iter().filter(|c| !all && c.reviewed.is_none()).cloned().collect();
            // Asked once more about what it found: then there is nothing new.
            return (r.chat.clone(), if new.is_empty() { its } else { new }, Vec::new(), Some(key));
        }
        let loose: Vec<Change> = r.unreviewed(all).into_iter().cloned().collect();
        // Work of a turn that has not ended is not written down yet.
        let now: Vec<String> = r.desks.iter().filter(|(h, d)| *h != seat && d.working).filter_map(|(_, d)| d.mark.clone()).collect();
        (r.chat.clone(), loose, now, None)
    });
    let (c, loose, now, about) = found.ok_or("That chat is gone")?;
    if loose.iter().any(|x| x.seat == seat) {
        return Err("You wrote some of this. Somebody else has to review it.".into());
    }
    let Some(before) = loose.first().map(|x| &x.before).or(now.first()) else {
        return Err(if c.changes.is_empty() {
            "Nobody changed a file in this chat yet."
        } else {
            "Nothing changed since the last review."
        }
        .into());
    };
    let place = if loose.last().is_some_and(|x| x.project) { &c.cwd } else { c.place() };
    let snap = Snap::of(&c.cwd, place)?;
    // Others may have gone on since a step ended.
    let after = match (&about, loose.last()) {
        (Some(_), Some(x)) => x.after.clone(),
        _ => snap.save()?,
    };
    let cut = !now.is_empty() || loose.iter().any(Change::cut);
    // What you edited yourself in between is not the team's.
    let theirs = |f: &File| cut || loose.iter().any(|x| x.files.iter().any(|y| y.path == f.path));
    let files: Vec<File> = snap.changed(before, &after)?.into_iter().filter(theirs).collect();
    if files.is_empty() {
        return Err("The files are as they were before. There is nothing to review.".into());
    }
    let diff = diff(&c, place, before, &after, &files)?;
    let mut shown = hunks::read(&diff);
    // One that is gone, or is not text, has no lines to point at.
    for f in &files {
        shown.entry(f.path.clone()).or_default();
    }
    Ok(Scope { files, seen: Seen { had: loose.iter().map(|x| x.id.clone()).collect(), about, files: shown }, diff })
}

/// The part of a diff that is about one file.
fn of<'a>(diff: &'a str, path: &str) -> Option<&'a str> {
    let head = format!("diff --git a/{path} b/{path}\n");
    let at = if diff.starts_with(&head) { 0 } else { diff.find(&format!("\n{head}"))? + 1 };
    let end = diff[at + 1..].find("\ndiff --git a/").map_or(diff.len(), |n| at + 1 + n + 1);
    Some(&diff[at..end])
}

impl Scope {
    /// What a reviewer reads. With `file`, only the diff of that one.
    pub(crate) fn tell(&self, c: &Chat, file: Option<&str>) -> Result<String, String> {
        if let Some(f) = file {
            let part = of(&self.diff, f).ok_or_else(|| format!("{f} is not in this change"))?;
            return Ok(crate::base::text::prune_detail(part, LONGEST));
        }
        let paths: Vec<String> = self.files.iter().map(|f| f.path.clone()).collect();
        let mut out = String::from("## Files\n");
        let mut diffs = String::new();
        for f in &self.files {
            let how = match f.how.as_str() {
                "A" => "new",
                "D" => "gone",
                _ => "changed",
            };
            let part = of(&self.diff, &f.path).unwrap_or("");
            let fits = !part.is_empty() && diffs.len() + part.len() <= LONGEST;
            if fits {
                diffs += part;
            }
            let lines = f.add.zip(f.del).map_or(" (not text)".into(), |(a, d)| format!(" (+{a} -{d})"));
            let more = if fits || f.add.is_none() { "" } else { ", not shown below: ask for it with `file`" };
            out += &format!("- {} {how}{lines}{more}\n", f.path);
        }
        let mut part = |head: &str, text: String| {
            if !text.is_empty() {
                out += &format!("\n## {head}\n{text}\n");
            }
        };
        part("Rules of this project", rules::rules(&c.cwd, c.place(), &paths));
        let open = c
            .findings
            .iter()
            .filter(|f| f.open() && (self.seen.about.is_none() || f.about == self.seen.about))
            .map(|f| f.line_for_agents())
            .collect::<Vec<_>>()
            .join("\n");
        part("Found before: look at each again and say with `judge_finding` whether it is fixed", open);
        part("Not a problem here, the person said so: do not report it again", rules::forgiven(&c.cwd).join("\n"));
        part("Changes", diffs);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_out_of_a_diff() {
        let d = "diff --git a/a b/a\n+1\ndiff --git a/ab b/ab\n+2\n";
        assert_eq!(of(d, "a"), Some("diff --git a/a b/a\n+1\n"));
        assert_eq!(of(d, "ab"), Some("diff --git a/ab b/ab\n+2\n"));
        assert_eq!(of(d, "b"), None);
    }
}

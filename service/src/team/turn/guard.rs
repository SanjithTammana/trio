//! Read only is kept by the agent's own settings, and not every agent keeps to them. So the folder is compared after
//! such a turn too. Somebody else can have changed something meanwhile, the person above all: only what the
//! agent's own steps say it wrote is held against it.

use crate::team::hub::Hub;
use crate::team::modes;
use crate::team::place::overlap;
use crate::team::room::Room;
use crate::team::saved::changes::LISTED;
use crate::team::saved::snap::{File, Snap};
use crate::team::store::{Trouble, now};

pub(crate) struct Guard {
    snap: Snap,
    before: String,
    from: i64,
}

impl Guard {
    /// None where the files cannot be kept. That is said when somebody writes.
    pub(crate) fn before(cwd: &str, place: &str) -> Option<Self> {
        let snap = Snap::of(cwd, place).ok()?;
        let before = snap.save().ok()?;
        Some(Self { snap, before, from: now() })
    }

    pub(crate) fn after(self, hub: &Hub, chat: &str, seat: &str) {
        // Most turns only look, and then there is nothing to compare.
        let wrote = hub.with(chat, |r| r.says_it_wrote(seat)).unwrap_or_default();
        if wrote.is_empty() {
            return;
        }
        let Ok((after, files)) = self.snap.save().and_then(|t| self.snap.changed(&self.before, &t).map(|f| (t, f))) else { return };
        let same = |a: &str, b: &str| if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b };
        let files: Vec<File> = files.into_iter().filter(|f| wrote.iter().any(|w| same(w, &f.path))).collect();
        if files.is_empty() {
            return;
        }
        let alone = !hub.others_wrote(chat, seat, self.from);
        hub.with(chat, |r| r.wrote_all_the_same(seat, &self.before, after, files, alone));
    }
}

impl Room {
    /// Files that steps of this turn say they changed.
    fn says_it_wrote(&self, seat: &str) -> Vec<String> {
        let Some(d) = self.desks.get(seat) else { return Vec::new() };
        let from = d.lines.iter().rposition(|l| l.kind == "start").unwrap_or(0);
        let worked = |id: &Option<String>| d.lines[from..].iter().any(|l| l.kind == "tool_end" && l.id == *id && l.ok == Some(true));
        let steps = d.lines[from..].iter().filter(|l| l.kind == "tool" && matches!(l.tool.as_deref(), Some("edit" | "delete" | "move")));
        steps.filter(|l| worked(&l.id)).filter_map(|l| d.files.get(l.id.as_ref()?)).flatten().map(|f| self.near(f)).collect()
    }

    fn wrote_all_the_same(&mut self, seat: &str, before: &str, after: String, files: Vec<File>, alone: bool) {
        let Some(s) = self.chat.seat(seat) else { return };
        let mut names = files.iter().take(3).map(|f| f.path.clone()).collect::<Vec<_>>().join(", ");
        if files.len() > 3 {
            names += &format!(" and {} more", files.len() - 3);
        }
        let way = if alone && files.len() <= LISTED {
            "You can undo it."
        } else {
            "It cannot be undone here: others wrote at the same time, or it is too much."
        };
        let note = format!("{} changed {names}, though it may only read. {} does not keep to that setting. {way}", s.name, s.provider);
        // With others at work the same change is on theirs already.
        if alone && files.len() <= LISTED {
            let project = self.chat.copy.is_none();
            self.changed(seat, before.into(), after, files, project);
        }
        self.alarm(&note, Trouble::wrote(seat));
    }
}

impl Hub {
    /// Whether anybody but this seat changes files in the same folder, or did since `from`.
    fn others_wrote(&self, chat: &str, seat: &str, from: i64) -> bool {
        let i = self.lock();
        let Some(place) = i.rooms.get(chat).map(|r| r.chat.place().to_string()) else { return false };
        i.rooms.values().filter(|r| r.chat.id == chat || overlap(r.chat.place(), &place)).any(|r| {
            let me = |h: &str| r.chat.id == chat && h == seat;
            let writes = |h: &str| r.chat.seat(h).is_some_and(|s| s.mode != modes::READ);
            r.desks.iter().any(|(h, d)| !me(h) && d.working && !d.apart && (d.writes || writes(h)))
                || r.chat.changes.iter().any(|c| c.at >= from && !me(&c.seat))
        })
    }
}

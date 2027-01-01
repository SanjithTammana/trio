//! Every way in which handing work over (`hand`) can go, tried out: each order of what the agent, the person and Trio do, with
//! the computer failing between any two steps. Not the code itself but what it does, one step at a time, as `proofs.md` has it.
//! The parts it stands on (`merge`, `lay`) are checked with real files in `tests`.

mod explore;

/// One file. Its first line can be rewritten, which is where two can be in each other's way. Lines can be added at its end by
/// the agent and elsewhere by the person, which never is: how many there are shows whether one got lost or came in twice.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
struct File {
    line: u8,
    agent: i8,
    person: i8,
}
type Files = [File; 2];

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Owed {
    to: Files,
    files: [bool; 2],
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Step {
    folder: bool,
    from: Files,
    to: Files,
    base: Files,
    owed: Option<Owed>,
}

/// What Trio is doing it for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum For {
    /// After a start, or before a copy goes.
    Tidy,
    /// Before a turn.
    Turn,
    /// After a prompt; so many more can follow.
    Again(u8),
    /// The end of the turn.
    Last,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum At {
    Rest,
    Mend(For),
    Put(For),
    /// Written down, and now file by file.
    Lay {
        why: For,
        file: usize,
        again: bool,
        others: [bool; 2],
    },
    /// Something was in the way: back again.
    Back {
        why: For,
        file: usize,
    },
    Up,
    /// The agent works; so many more prompts can follow.
    Works {
        more: u8,
        shown: bool,
    },
    /// It put in again what it owed. That is not written down yet.
    Told(u8),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct State {
    // On the disk.
    folder: Files,
    copy: Files,
    base: Files,
    owed: Vec<Owed>,
    step: Option<Step>,
    // Only in memory: gone when the computer fails.
    at: At,
    // How much more can happen.
    agent: u8,
    person: u8,
    turns: u8,
    fails: u8,
    // Only for looking at it: what each version of a line was made from, itself too, and how much was added.
    from: Vec<u16>,
    made: [i8; 2],
    typed: [i8; 2],
    last: [u8; 2],
}

/// Faults put in on purpose. If the check does not find them, it is worth nothing.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fault {
    None,
    /// After a failure the work is merged again (as it was until 0.6).
    MergeAgain,
    /// The step is not written down before files change.
    NotWritten,
    /// A file is written without looking what is in it.
    Blind,
    /// The new base is written down apart from the end of the step.
    Twice,
}

fn merge(now: File, a: File, b: File) -> Option<File> {
    if now == a || now == b || a == b {
        return Some(if now == a { b } else { now });
    }
    let line = match () {
        () if now.line == a.line => b.line,
        () if a.line == b.line || now.line == b.line => now.line,
        () => return None,
    };
    Some(File { line, agent: now.agent + b.agent - a.agent, person: now.person + b.person - a.person })
}

impl State {
    fn first() -> Self {
        let f = Files::default();
        Self {
            folder: f,
            copy: f,
            base: f,
            owed: vec![],
            step: None,
            at: At::Rest,
            agent: 2,
            person: 2,
            turns: 2,
            fails: 2,
            from: vec![1],
            made: [0; 2],
            typed: [0; 2],
            last: [0; 2],
        }
    }

    /// A new version of a line, made from others.
    fn version(&mut self, of: &[u8]) -> u8 {
        let n = self.from.len();
        self.from.push(of.iter().fold(1 << n, |m, o| m | self.from[*o as usize]));
        n as u8
    }

    fn knows(&self, version: u8, older: u8) -> bool {
        self.from[version as usize] & (1 << older) != 0
    }

    fn put_done(&mut self, why: For) {
        self.at = match why {
            For::Tidy | For::Last => At::Rest,
            For::Turn => At::Up,
            For::Again(n) if !self.owed.is_empty() => At::Works { more: n, shown: true },
            For::Again(_) => At::Put(For::Last),
        };
    }

    fn write(&mut self, folder: bool, f: usize, t: File) {
        (if folder { &mut self.folder } else { &mut self.copy })[f] = t;
    }

    /// Everything that can happen next.
    fn next(&self, fault: Fault) -> Vec<Self> {
        let mut out = Vec::new();
        let mut then = |f: &dyn Fn(&mut Self)| {
            let mut s = self.clone();
            f(&mut s);
            out.push(s);
        };
        if self.fails > 0 && self.at != At::Rest {
            then(&|s| (s.fails, s.at) = (s.fails - 1, At::Mend(For::Tidy)));
        }
        if self.person > 0 {
            for f in 0..2 {
                then(&|s| {
                    s.person -= 1;
                    s.folder[f].person += 1;
                    s.typed[f] += 1;
                });
                then(&|s| {
                    s.person -= 1;
                    s.folder[f].line = s.version(&[s.folder[f].line]);
                    s.last[f] = s.folder[f].line;
                });
            }
        }
        match self.at.clone() {
            At::Rest => {
                if self.turns > 0 {
                    then(&|s| (s.turns, s.at) = (s.turns - 1, At::Mend(For::Turn)));
                }
            }
            At::Mend(why) => then(&|s| {
                s.at = match &s.step {
                    None => At::Put(why),
                    Some(p) if p.folder && fault == Fault::MergeAgain => {
                        s.step = None;
                        At::Put(why)
                    }
                    Some(_) => At::Lay { why, file: 0, again: true, others: [false; 2] },
                }
            }),
            At::Put(why) => then(&|s| {
                let (done, now) = (s.copy, s.folder);
                if done == s.base {
                    return s.put_done(why);
                }
                let got = [0, 1].map(|f| merge(now[f], s.base[f], done[f]));
                let stuck = got.map(|g| g.is_none());
                let to = [0, 1].map(|f| got[f].unwrap_or(now[f]));
                s.step = Some(if stuck != [false; 2] {
                    if matches!(why, For::Tidy | For::Last) {
                        s.at = At::Rest;
                        return;
                    }
                    Step { folder: false, from: done, to, base: now, owed: Some(Owed { to: done, files: stuck }) }
                } else {
                    Step { folder: true, from: now, to, base: done, owed: None }
                });
                s.at = At::Lay { why, file: 0, again: false, others: [false; 2] };
            }),
            At::Lay { why, file: 2, others, .. } => then(&|s| {
                let p = s.step.take().unwrap();
                if fault == Fault::Twice && p.folder && s.base != p.base {
                    // The step is over, but the base is as before until `Put` comes round again.
                    s.at = At::Put(why);
                    return;
                }
                s.base = p.base;
                s.owed.extend(p.owed.clone());
                if others != [false; 2] {
                    if p.folder {
                        s.owed.push(Owed { to: p.to, files: others });
                    }
                    s.at = At::Put(why);
                    return;
                }
                match (p.folder, why) {
                    // Stuck, or it was brought up to date: it works next. After a failure it is looked at once more.
                    (false, For::Turn) => s.at = At::Works { more: 2, shown: !s.owed.is_empty() },
                    (false, For::Again(n)) => s.at = At::Works { more: n, shown: true },
                    _ => s.at = At::Put(why),
                }
            }),
            At::Lay { why, file, again, others } => then(&|s| {
                let p = s.step.clone().unwrap();
                let is = if p.folder { s.folder[file] } else { s.copy[file] };
                let mut others = others;
                if is == p.to[file] {
                } else if is == p.from[file] || fault == Fault::Blind {
                    s.write(p.folder, file, p.to[file]);
                } else if again {
                    others[file] = true;
                } else {
                    s.at = At::Back { why, file };
                    return;
                }
                s.at = At::Lay { why, file: file + 1, again, others };
            }),
            At::Back { why, file: 0 } => then(&|s| {
                s.step = None;
                s.at = At::Put(why);
            }),
            At::Back { why, file } => then(&|s| {
                let p = s.step.clone().unwrap();
                let is = if p.folder { s.folder[file - 1] } else { s.copy[file - 1] };
                if is == p.to[file - 1] {
                    s.write(p.folder, file - 1, p.from[file - 1]);
                }
                // Somebody wrote there meanwhile: it stays begun, and the turn ends. The next one finishes it.
                s.at = if is == p.to[file - 1] || is == p.from[file - 1] { At::Back { why, file: file - 1 } } else { At::Rest };
            }),
            At::Up => then(&|s| {
                s.at = if s.folder == s.base {
                    At::Works { more: 2, shown: !s.owed.is_empty() }
                } else {
                    s.step = Some(Step { folder: false, from: s.base, to: s.folder, base: s.folder, owed: None });
                    At::Lay { why: For::Turn, file: 0, again: false, others: [false; 2] }
                };
            }),
            At::Works { more, shown } => {
                if self.agent > 0 {
                    for f in 0..2 {
                        then(&|s| {
                            s.agent -= 1;
                            s.copy[f].agent += 1;
                            s.made[f] += 1;
                        });
                        then(&|s| {
                            s.agent -= 1;
                            s.copy[f].line = s.version(&[s.copy[f].line]);
                        });
                    }
                }
                // It is stopped, or breaks off.
                then(&|s| s.at = At::Put(For::Last));
                if shown {
                    then(&|s| {
                        for o in s.owed.clone() {
                            for f in (0..2).filter(|f| o.files[*f]) {
                                s.copy[f].agent = s.made[f];
                                if !s.knows(s.copy[f].line, o.to[f].line) {
                                    s.copy[f].line = s.version(&[s.copy[f].line, o.to[f].line]);
                                }
                            }
                        }
                        s.at = At::Told(more);
                    });
                } else {
                    then(&|s| s.at = if more > 0 { At::Put(For::Again(more - 1)) } else { At::Put(For::Last) });
                }
            }
            At::Told(more) => then(&|s| {
                s.owed.clear();
                s.at = if more > 0 { At::Put(For::Again(more - 1)) } else { At::Put(For::Last) };
            }),
        }
        if fault == Fault::NotWritten {
            // As if the failure came before the step was on the disk.
            out.iter_mut().filter(|s| s.at == At::Mend(For::Tidy)).for_each(|s| s.step = None);
        }
        out
    }

    /// What must hold, whatever happened.
    fn wrong(&self) -> Option<&'static str> {
        let lay = self.step.as_ref();
        for f in 0..2 {
            if self.folder[f].person != self.typed[f] {
                return Some("P1 a line the person added is gone, or there twice");
            }
            if !self.knows(self.folder[f].line, self.last[f]) {
                return Some("P2 a line the person wrote was replaced by one that knows nothing of it");
            }
            if self.folder[f].agent > self.made[f] {
                return Some("P3 the agent's work is in the project twice");
            }
            let owes = self.owed.iter().chain(lay.and_then(|p| p.owed.as_ref())).any(|o| o.files[f]);
            let waiting = self.copy[f].agent - self.base[f].agent;
            let moving = lay.is_some_and(|p| p.to[f].agent >= self.made[f] || p.from[f].agent >= self.made[f]);
            if self.folder[f].agent + waiting < self.made[f] && !owes && !moving {
                return Some("P4 work of the agent is nowhere any more");
            }
        }
        if self.at == At::Rest && lay.is_none() && self.owed.is_empty() && self.copy == self.base {
            for f in 0..2 {
                if self.folder[f].agent != self.made[f] {
                    return Some("P5 it says that all is in, and it is not");
                }
            }
        }
        None
    }
}

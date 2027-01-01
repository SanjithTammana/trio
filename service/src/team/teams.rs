//! Teams the person kept, to start a chat with, and the agents that usually step in for one that
//! runs out of usage. Both in `~/.trio/team/teams.json`.

use crate::team::hub::Hub;
use crate::team::store::{self, LEAD, short};
use crate::team::turn::limits::Limit;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const MOST: usize = 30;
static ONE: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Place {
    pub handle: String,
    pub role: String,
    pub agent: String,
    pub provider: String,
    pub under: Option<String>,
    pub mode: String,
    pub model: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Team {
    pub name: String,
    /// The lead first; nobody comes before the one it works for.
    pub seats: Vec<Place>,
    #[serde(default)]
    pub next: Vec<String>,
    #[serde(default)]
    pub limit: Limit,
    /// The person leads.
    #[serde(default)]
    pub mine: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    teams: Vec<Team>,
    next: Vec<String>,
}

fn read() -> Result<Kept, String> {
    let file = store::home()?.join("teams.json");
    match std::fs::read_to_string(&file) {
        // Unreadable is not empty: writing would lose the teams.
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

fn edit(f: impl FnOnce(&mut Kept) -> Result<(), String>) -> Result<(), String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = read()?;
    f(&mut k)?;
    let dir = store::home()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::base::sys::write_atomic(&dir.join("teams.json"), serde_json::to_string_pretty(&k).map_err(|e| e.to_string())?.as_bytes())
        .map_err(|e| e.to_string())
}

pub fn all() -> Result<Vec<Team>, String> {
    read().map(|k| k.teams)
}

/// Who steps in, as last chosen in any chat.
pub(crate) fn usual() -> Vec<String> {
    read().map(|k| k.next).unwrap_or_default()
}

pub(crate) fn keep_usual(next: &[String]) -> Result<(), String> {
    edit(|k| {
        k.next = next.to_vec();
        Ok(())
    })
}

pub fn drop(name: &str) -> Result<(), String> {
    edit(|k| {
        k.teams.retain(|t| t.name != name);
        Ok(())
    })
}

impl Hub {
    /// Keep this chat's team under a name. The same name again replaces it.
    pub fn keep_team(&self, chat: &str, name: &str) -> Result<(), String> {
        let name = short(name, 40);
        if name.is_empty() {
            return Err("A team needs a name".into());
        }
        let c = self.chat(chat).ok_or("That chat is gone")?;
        // From the lead down, so that each one's giver is there before it.
        let mut order: Vec<String> = c.below(LEAD);
        for s in &c.seats {
            if !order.contains(&s.handle) {
                order.extend(c.below(&s.handle).into_iter().filter(|h| !order.contains(h)).collect::<Vec<_>>());
            }
        }
        // A seat that belongs to the chat can be listed after one that is below it.
        let seats = order
            .iter()
            .filter_map(|h| c.seat(h))
            .map(|s| Place {
                handle: s.handle.clone(),
                role: s.role.clone(),
                agent: s.agent.clone(),
                provider: s.provider.clone(),
                under: s.under.clone(),
                mode: s.mode.clone(),
                model: s.model.clone(),
            })
            .collect();
        let team = Team { name: name.clone(), seats, next: c.stand_ins.clone(), limit: c.limit.clone(), mine: c.mine };
        edit(|k| {
            match k.teams.iter().position(|t| t.name == name) {
                Some(i) => k.teams[i] = team,
                None if k.teams.len() >= MOST => return Err(format!("{MOST} teams are kept at most. Remove one first.")),
                None => k.teams.push(team),
            }
            Ok(())
        })
    }

    /// A new chat with everybody of a kept team in it, in the modes it was kept with unless `mode` says otherwise.
    pub fn new_with(self: &Arc<Self>, cwd: &str, team: &str, id: Option<String>, mode: Option<&str>, copy: bool) -> Result<String, String> {
        let t = all()?.into_iter().find(|t| t.name == team).ok_or_else(|| format!("There is no team \"{team}\" any more"))?;
        // Who only reads goes on only reading.
        let as_kept = |p: &'_ Place| -> &str {
            if p.mode == crate::team::modes::READ {
                crate::team::modes::READ
            } else {
                mode.and_then(|m| crate::team::modes::known(m).ok())
                    .or(crate::team::modes::known(&p.mode).ok())
                    .unwrap_or(crate::team::modes::ASK)
            }
        };
        let (lead, rest) = t.seats.split_first().ok_or("That team is empty")?;
        let id = self.new_chat(cwd, Some(&lead.agent), id, Some(as_kept(lead)), copy)?;
        let mut now: HashMap<&str, String> = HashMap::from([(lead.handle.as_str(), LEAD.to_string())]);
        for p in rest {
            let under = p.under.as_deref().and_then(|u| now.get(u)).cloned();
            let h = self.add(&id, &p.role, Some(&p.agent), under.as_deref(), p.model.as_deref(), Some(as_kept(p)))?;
            now.insert(&p.handle, h);
        }
        self.with(&id, |r| {
            if let Some(s) = r.chat.seat_mut(LEAD) {
                s.model = lead.model.clone();
            }
            (r.chat.stand_ins, r.chat.limit, r.chat.mine) = (t.next.clone(), t.limit.clone(), t.mine);
            r.rev += 1;
            r.touch();
        });
        Ok(id)
    }
}

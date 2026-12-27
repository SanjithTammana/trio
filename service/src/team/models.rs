//! The models each agent offers, as it said when it last opened a session (`~/.trio/team/models.json`), and picking one.

use crate::team::hub::Hub;
use crate::team::store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub struct Offer {
    pub key: String,
    pub name: String,
}

static ONE: Mutex<()> = Mutex::new(());
/// More than anybody reads. Some agents offer every model of every company.
const MOST: usize = 500;

/// Claude Code takes these names on its command line and never says which there are.
const CLAUDE: [(&str, &str); 3] = [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];

/// The choices of a select option, which can be in groups, or of an agent's list of models.
pub(crate) fn offers(list: &Value) -> Vec<Offer> {
    let one = |o: &Value| {
        let key = o["value"].as_str().or_else(|| o["modelId"].as_str())?;
        let name = o["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(key);
        Some(Offer { key: key.into(), name: store::short(name, 80) })
    };
    let all = list.as_array().into_iter().flatten();
    all.flat_map(|o| if o["options"].is_array() { offers(&o["options"]) } else { one(o).into_iter().collect() }).take(MOST).collect()
}

fn read() -> BTreeMap<String, Vec<Offer>> {
    // Only what agents said anyway: one that cannot be read is made again.
    let file = store::home().ok().map(|h| h.join("models.json"));
    file.and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn keep(agent: &str, offers: &[Offer]) {
    if offers.is_empty() {
        return;
    }
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read();
    if all.get(agent).is_some_and(|o| o == offers) {
        return;
    }
    all.insert(agent.into(), offers.to_vec());
    if let (Ok(h), Ok(t)) = (store::home(), serde_json::to_string(&all)) {
        let _ = std::fs::create_dir_all(&h).and_then(|_| crate::base::sys::write_atomic(&h.join("models.json"), t.as_bytes()));
    }
}

fn of(agent: &str) -> Vec<Offer> {
    if agent == crate::team::claude::KEY {
        return CLAUDE.iter().map(|(k, n)| Offer { key: (*k).into(), name: (*n).into() }).collect();
    }
    read().remove(agent).unwrap_or_default()
}

impl Hub {
    /// What a seat can run on. Empty until its agent ran once.
    pub fn models(&self, chat: &str, seat: &str) -> Result<Value, String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let s = c.seat(seat).ok_or_else(|| format!("There is no {seat}"))?;
        let list = of(&s.agent);
        Ok(list
            .iter()
            .map(|o| json!({ "key": o.key, "name": o.name, "metered": crate::agents::metered::family(&format!("{} {}", o.key, o.name)).is_some() }))
            .collect())
    }

    /// Give a seat another model, or with none the agent's own choice. From its next turn on; it remembers what was said.
    pub fn model(&self, chat: &str, seat: &str, model: Option<&str>) -> Result<(), String> {
        let agent = self.chat(chat).ok_or("That chat is gone")?.seat(seat).ok_or_else(|| format!("There is no {seat}"))?.agent.clone();
        let list = of(&agent);
        if let Some(m) = model
            && !list.iter().any(|o| o.key == m)
        {
            return Err(format!("{} does not offer {}.", crate::team::choose::name(&agent), store::short(m, 80)));
        }
        let ended = self
            .with(chat, |r| {
                let s = r.chat.seat_mut(seat).filter(|s| s.agent == agent).ok_or("It was changed meanwhile")?;
                if s.model.as_deref() == model {
                    return Ok(None);
                }
                s.model = model.map(str::to_string);
                // What it is on is not known until it says so.
                s.on = None;
                r.rev += 1;
                r.touch();
                Ok::<_, &str>(r.desks.get_mut(seat).and_then(|d| d.start_anew()))
            })
            .ok_or("That chat is gone")??;
        ended.iter().for_each(|a| a.stop());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_of_a_list() {
        let list = json!([{ "value": "a", "name": "A" }, { "name": "More", "options": [{ "value": "b" }] }, { "modelId": "c", "name": " " }, { "odd": 1 }, 7]);
        assert_eq!(offers(&list).iter().map(|o| format!("{}={}", o.key, o.name)).collect::<Vec<_>>(), ["a=A", "b=b", "c=c"]);
        assert!(offers(&json!(null)).is_empty() && offers(&json!("x")).is_empty());
    }
}

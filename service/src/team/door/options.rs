//! What can be chosen for a new chat in another editor.

use crate::team::choose;
use crate::team::modes;
use crate::team::store::{Chat, LEAD};
use serde_json::{Value, json};

#[derive(Clone)]
pub(crate) struct Draft {
    pub(crate) cwd: String,
    pub(crate) lead: Option<String>,
    pub(crate) mode: String,
    pub(crate) copy: bool,
    pub(crate) mine: bool,
    pub(crate) side: bool,
    pub(crate) team: Option<String>,
}

impl Draft {
    pub(crate) fn kept(&self) -> Option<crate::team::teams::Team> {
        crate::team::teams::all().ok()?.into_iter().find(|t| Some(&t.name) == self.team.as_ref() && !t.seats.is_empty())
    }

    pub(crate) fn options(&self) -> Value {
        let mut all = options(self.lead.as_deref(), &self.mode, self.mine, self.side);
        if let Some(a) = all.as_array_mut() {
            a.push(json!({ "id": "place", "name": "Works in", "description": "A copy changes nothing in your project until you say so", "type": "select", "currentValue": if self.copy { "copy" } else { "project" },
                "options": [{ "value": "project", "name": "My project" }, { "value": "copy", "name": "Its own copy" }] }));
            let teams = crate::team::teams::all().unwrap_or_default();
            if !teams.is_empty() {
                let mut of = vec![json!({ "value": "", "name": "Only the lead" })];
                of.extend(teams.iter().map(|t| json!({ "value": t.name, "name": t.name, "description": t.seats.iter().map(|s| format!("{} ({})", s.role, s.provider)).collect::<Vec<_>>().join(", ") })));
                a.push(json!({ "id": "team", "name": "Team", "description": "Start with a team you kept", "type": "select", "currentValue": self.team.as_deref().unwrap_or(""), "options": of }));
            }
        }
        all
    }
}

pub(crate) fn of_chat(c: &Chat) -> Value {
    let lead = c.seat(LEAD);
    options(lead.map(|s| s.agent.as_str()), lead.map_or(modes::ASK, |s| &s.mode), c.mine, c.side)
}

/// Which agent leads and what the team may do, as choices in the editor (and on the phone).
pub(crate) fn options(lead: Option<&str>, mode: &str, mine: bool, side: bool) -> Value {
    let Some(lead) = lead else { return json!([]) };
    let mut all: Vec<Value> =
        choose::agents().into_iter().filter(|a| a.ready && a.here).map(|a| json!({ "value": a.key, "name": a.name })).collect();
    if !all.iter().any(|a| a["value"] == lead) {
        all.push(json!({ "value": lead, "name": choose::name(lead) }));
    }
    let modes: Vec<Value> = modes::ALL.iter().map(|(k, n, w)| json!({ "value": k, "name": n, "description": w })).collect();
    json!([
        { "id": "lead", "name": "Lead", "description": "The agent that leads this chat", "category": "model", "type": "select", "currentValue": lead, "options": all },
        { "id": "mode", "name": "Mode", "description": "What the whole team may do without asking", "category": "mode", "type": "select", "currentValue": mode, "options": modes },
        { "id": "leads", "name": "Who leads", "description": "Who gives out the work", "type": "select", "currentValue": if mine { "you" } else { "lead" },
            "options": [{ "value": "lead", "name": "The lead", "description": "Hands out work and tells you the result" }, { "value": "you", "name": "You", "description": "Agents give each other no work; write @name to one of them" }] },
        { "id": "side", "name": "Teammates write", "description": "Whether one waits for the other before it changes files", "type": "select", "currentValue": if side { "all" } else { "one" },
            "options": [{ "value": "one", "name": "One at a time", "description": "All of them in the project itself" }, { "value": "all", "name": "Side by side", "description": "Each in its own copy, put into the project when its turn ends" }] },
    ])
}

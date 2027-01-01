//! A window has most of a chat already: it gets only the entries that are new or different.
//!
//! Told by what each entry looks like when it is sent, not by who changed it, so no change can be forgotten. The window
//! says which answer it has (`part`). Is that not the last one, it gets everything.

use crate::team::store::Chat;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};

/// What one window has: for each chat the number of its last answer, and a sum for every entry.
#[derive(Default)]
pub(crate) struct Had(HashMap<String, (u64, HashMap<&'static str, Vec<u64>>)>);

fn differ<T: Serialize>(items: &[T], had: &mut Vec<u64>, all: bool) -> Option<Value> {
    let (mut at, mut new) = (Vec::new(), Vec::new());
    let gone = had.len() > items.len();
    let sums = items
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let text = serde_json::to_vec(x).unwrap_or_default();
            let mut h = DefaultHasher::new();
            h.write(&text);
            let sum = h.finish();
            if all || had.get(i) != Some(&sum) {
                at.push(i);
                new.push(json!(x));
            }
            sum
        })
        .collect();
    *had = sums;
    (all || gone || !at.is_empty()).then(|| json!({ "size": items.len(), "at": at, "items": new }))
}

impl Had {
    /// The chat without its lists, the number of this answer, and what of the lists the window lacks.
    pub(crate) fn news(&mut self, mut c: Chat, part: u64) -> (Value, u64, Value) {
        let (n, had) = self.0.entry(c.id.clone()).or_default();
        let all = part == 0 || part != *n;
        *n += 1;
        let mut out = Map::new();
        let mut put = |name, v: Option<Value>| v.map(|v| out.insert(String::from(name), v));
        put("says", differ(&std::mem::take(&mut c.says), had.entry("says").or_default(), all));
        put("tasks", differ(&std::mem::take(&mut c.tasks), had.entry("tasks").or_default(), all));
        put("asks", differ(&std::mem::take(&mut c.asks), had.entry("asks").or_default(), all));
        put("changes", differ(&std::mem::take(&mut c.changes), had.entry("changes").or_default(), all));
        put("finishes", differ(&std::mem::take(&mut c.finishes), had.entry("finishes").or_default(), all));
        put("plans", differ(&std::mem::take(&mut c.plans), had.entry("plans").or_default(), all));
        put("findings", differ(&std::mem::take(&mut c.findings), had.entry("findings").or_default(), all));
        put("issues", differ(&std::mem::take(&mut c.issues), had.entry("issues").or_default(), all));
        (json!(c), *n, Value::Object(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_differs_is_sent() {
        let mut had = Vec::new();
        let mut go = |x: &[&str], all| differ(x, &mut had, all).map(|v| v.to_string());
        assert_eq!(go(&["a", "b"], true).unwrap(), r#"{"size":2,"at":[0,1],"items":["a","b"]}"#);
        assert_eq!(go(&["a", "b"], false), None);
        assert_eq!(go(&["a", "c", "d"], false).unwrap(), r#"{"size":3,"at":[1,2],"items":["c","d"]}"#);
        assert_eq!(go(&["a"], false).unwrap(), r#"{"size":1,"at":[],"items":[]}"#);
        assert_eq!(go(&["a"], true).unwrap(), r#"{"size":1,"at":[0],"items":["a"]}"#);
        assert_eq!(go(&[], true).unwrap(), r#"{"size":0,"at":[],"items":[]}"#);
    }
}

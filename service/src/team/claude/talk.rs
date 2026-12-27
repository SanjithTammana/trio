//! What Claude Code writes, piece by piece. Each piece is reported by a program of its own, several at once, so they arrive in any order
//! and the last ones even after the end of the turn. They have numbers, and at the end the whole message comes again.

use std::collections::BTreeMap;

/// Pieces of older messages than these are not waited for.
const MOST: usize = 50;

#[derive(Default)]
pub(crate) struct Talk {
    all: Vec<Message>,
}

struct Message {
    id: String,
    next: u64,
    /// Came before the one in front of it.
    early: BTreeMap<u64, String>,
    said: String,
    /// Its turn is over, and everything in it was shown.
    over: bool,
}

impl Talk {
    /// A piece came. Gives what can be shown now.
    pub(crate) fn hear(&mut self, id: &str, n: Option<u64>, text: &str) -> String {
        let at = self.all.iter().position(|m| m.id == id).unwrap_or_else(|| {
            if self.all.len() >= MOST {
                self.all.remove(0);
            }
            self.all.push(Message { id: id.into(), next: 0, early: BTreeMap::new(), said: String::new(), over: false });
            self.all.len() - 1
        });
        let m = &mut self.all[at];
        if m.over {
            return String::new();
        }
        m.early.insert(n.unwrap_or(m.next), text.into());
        let mut now = String::new();
        while let Some(t) = m.early.remove(&m.next) {
            now += &t;
            m.next += 1;
        }
        m.said += &now;
        now
    }

    /// The turn is over. `last` is its last message in full, if that is known. Gives what was not shown yet, by message.
    pub(crate) fn end(&mut self, last: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let newest = self.all.iter().rposition(|m| !m.over);
        for (i, m) in self.all.iter_mut().enumerate().filter(|(_, m)| !m.over) {
            m.over = true;
            let early: String = std::mem::take(&mut m.early).into_values().collect();
            let rest = if newest == Some(i) && !last.trim().is_empty() { rest(last, &m.said) } else { None }.unwrap_or(early);
            if !rest.trim().is_empty() {
                out.push((m.id.clone(), rest));
            }
        }
        // It was not heard at all.
        if newest.is_none() && !last.trim().is_empty() {
            out.push(("last".into(), last.into()));
        }
        out
    }
}

/// What of `whole` comes after `said`, if it begins with that. Blanks do not count.
fn rest(whole: &str, said: &str) -> Option<String> {
    let mut left = whole.chars();
    for c in said.chars().filter(|c| !c.is_whitespace()) {
        if left.by_ref().find(|x| !x.is_whitespace()) != Some(c) {
            return None;
        }
    }
    let left: String = left.collect();
    Some(if said.ends_with(char::is_whitespace) { left.trim_start().into() } else { left })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_shown_in_their_order() {
        let mut t = Talk::default();
        assert_eq!(t.hear("a", Some(1), "two "), "");
        assert_eq!(t.hear("a", Some(0), "one "), "one two ");
        assert_eq!(t.hear("b", Some(0), "other"), "other", "another message does not wait for it");
        assert_eq!(t.hear("a", Some(2), "three"), "three");
        assert_eq!(t.hear("c", None, "x"), "x", "without numbers they are taken as they come");
        assert_eq!(t.hear("c", None, "y"), "y");
    }

    #[test]
    fn the_end_brings_what_is_missing_and_nothing_twice() {
        let mut t = Talk::default();
        t.hear("a", Some(0), "one ");
        t.hear("a", Some(2), "three");
        assert_eq!(t.end("one two three"), [("a".to_string(), "two three".to_string())]);
        assert_eq!(t.hear("a", Some(1), "two "), "", "it came too late and is there already");
        t.hear("b", Some(0), "all");
        assert_eq!(t.end("all\n"), []);
        assert_eq!(t.end("never heard"), [("last".to_string(), "never heard".to_string())]);
        t.hear("c", Some(1), "late");
        assert_eq!(t.end(""), [("c".to_string(), "late".to_string())], "nobody says what the whole is");
    }
}

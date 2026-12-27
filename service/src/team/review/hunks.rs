//! Reading a diff: which lines of each file it shows, and what was added.

use std::collections::BTreeMap;

/// What a diff shows of one file as it is after the change.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    /// First and last line of every part, with the lines around it.
    pub(crate) parts: Vec<(u32, u32)>,
    /// Added lines, by number.
    pub(crate) added: Vec<(u32, String)>,
}

/// `@@ -1,2 +3,4 @@` as (2, 3, 4): how many old lines, the first new one, how many new ones.
fn head(l: &str) -> Option<(u32, u32, u32)> {
    let mut words = l.strip_prefix("@@ -")?.split(' ');
    let pair = |w: &str| -> Option<(u32, u32)> {
        let (a, n) = w.split_once(',').unwrap_or((w, "1"));
        Some((a.parse().ok()?, n.parse().ok()?))
    };
    let (_, old) = pair(words.next()?)?;
    let (at, new) = pair(words.next()?.strip_prefix('+')?)?;
    Some((old, at, new))
}

/// Every file of a unified diff. The counts in each head say where a part ends: an added line can look like anything.
pub(crate) fn read(diff: &str) -> BTreeMap<String, Shown> {
    let mut out: BTreeMap<String, Shown> = BTreeMap::new();
    let mut file: Option<String> = None;
    let (mut old, mut new, mut at) = (0u32, 0u32, 0u32);
    for l in diff.split('\n') {
        if old > 0 || new > 0 {
            match l.as_bytes().first() {
                Some(b'+') => {
                    if let Some(f) = file.as_ref().and_then(|f| out.get_mut(f)) {
                        f.added.push((at, l[1..].trim_end_matches('\r').to_string()));
                    }
                    (new, at) = (new.saturating_sub(1), at + 1);
                }
                Some(b'-') => old = old.saturating_sub(1),
                Some(b'\\') => {}
                _ => (old, new, at) = (old.saturating_sub(1), new.saturating_sub(1), at + 1),
            }
        } else if let Some(p) = l.strip_prefix("+++ ") {
            // Git ends a name that has a space with a tab.
            file = p.strip_prefix("b/").map(|p| p.trim_end_matches('\t').to_string());
        } else if let Some((o, first, n)) = head(l) {
            (old, new, at) = (o, n, first);
            if let Some(f) = &file {
                out.entry(f.clone()).or_default().parts.push((first, first + n.max(1) - 1));
            }
        }
    }
    out
}

/// A whole file as if all of it had been added.
pub(crate) fn numbered(file: &[u8]) -> Vec<(u32, String)> {
    (1..).zip(String::from_utf8_lossy(file).lines().map(str::to_string)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_added_line_can_look_like_a_head() {
        let d =
            "--- a/x y.md\t\n+++ b/x y.md\t\n@@ -1,2 +1,4 @@\n a\n+++ b/evil\n+@@ -1 +1 @@\n b\n--- a/z\n+++ b/z\n@@ -9 +8,0 @@\n-gone\n";
        let r = read(d);
        assert_eq!(r.keys().collect::<Vec<_>>(), ["x y.md", "z"]);
        assert_eq!(r["x y.md"].parts, [(1, 4)]);
        assert_eq!(r["x y.md"].added, [(2, "++ b/evil".to_string()), (3, "@@ -1 +1 @@".to_string())]);
        assert!(r["z"].added.is_empty());
    }

    #[test]
    fn nonsense_is_nothing() {
        for d in ["", "@@", "@@ -x +y @@\n+a", "+++ b/a\n@@ -1 +99999999999 @@\n+a", "@@ -1 +1 @@\n+a"] {
            assert!(read(d).values().all(|s| s.added.is_empty()), "{d:?}");
        }
    }
}

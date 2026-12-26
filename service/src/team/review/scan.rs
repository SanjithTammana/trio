//! What Trio finds by itself, at no cost: keys and leftovers of a merge that nobody means to hand over.
//! It never repeats what it found: a key in a message would be a key given away once more.

use crate::team::review::find::Level;

/// Signs of a key, and how many letters and digits must follow for it to be a real one.
const KEYS: [(&str, usize, &str); 9] = [
    ("AKIA", 16, "an AWS key"),
    ("ghp_", 30, "a GitHub token"),
    ("github_pat_", 30, "a GitHub token"),
    ("glpat-", 18, "a GitLab token"),
    ("sk-ant-", 30, "an Anthropic key"),
    ("sk-proj-", 30, "an OpenAI key"),
    ("xoxb-", 20, "a Slack token"),
    ("sk_live_", 20, "a Stripe key"),
    ("AIza", 33, "a Google key"),
];

fn key(line: &str) -> Option<&'static str> {
    if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----") {
        return Some("a private key");
    }
    KEYS.iter().find_map(|(sign, long, what)| {
        line.match_indices(sign).find_map(|(at, _)| {
            // In the middle of a word it is something else.
            let before = line[..at].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric());
            let body: Vec<char> = line[at + sign.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || "_-".contains(*c)).collect();
            // `xxxx…` and `1234…` stand for a key; a real one is a mix.
            let kinds = body.iter().collect::<std::collections::BTreeSet<_>>().len();
            (!before && body.len() >= *long && kinds >= 8).then_some(*what)
        })
    })
}

/// The problems in the lines that were added to one file: line, level, what it is, how to fix it.
pub(crate) fn scan(added: &[(u32, String)]) -> Vec<(u32, Level, String, String)> {
    let mut out: Vec<(u32, Level, String, String)> = Vec::new();
    let starts = |c: &str| added.iter().find(|(_, l)| l.starts_with(c)).map(|x| x.0);
    if let (Some(at), Some(_)) = (starts("<<<<<<< "), starts(">>>>>>> ")) {
        out.push((at, Level::Must, "Both sides of a merge are still in the file".into(), "Keep one side and remove the marks.".into()));
    }
    for (at, l) in added {
        if let Some(what) = key(l)
            && !out.iter().any(|o| o.2.contains(what))
        {
            let how = "Take it out, load it from the environment, and get a new one if this was ever pushed.";
            out.push((*at, Level::Must, format!("Looks like {what} in the code"), how.into()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_told_from_a_word() {
        // Put together here, so that nobody takes the test itself for a leak.
        let real = format!("k = \"{}{}\"", "ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6");
        let some = [real.clone(), format!("{}{}", "AKIA", "Q3EGRZ7PLM2XK9TB"), format!("-----BEGIN RSA {}-----", "PRIVATE KEY")];
        for l in &some {
            let f = scan(&[(7, l.clone())]);
            assert!(f.len() == 1 && f[0].0 == 7, "{f:?}");
        }
        assert!(!format!("{:?}", scan(&[(7, real)])).contains("a1B2"), "it is not repeated");
        for l in ["ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", "token = os.environ['GHP']", "MAKIAQ3EGRZ7PLM2XK9TB", "sk-ant-…", "é AKIA é"]
        {
            assert!(scan(&[(1, l.into())]).is_empty(), "{l}");
        }
    }

    #[test]
    fn half_a_merge_mark_is_text() {
        let l = |t: &str| (1, t.to_string());
        assert_eq!(scan(&[l("<<<<<<< HEAD"), l("a"), l("======="), l(">>>>>>> x")]).len(), 1);
        assert!(scan(&[l("======="), l("<<<<<<< HEAD")]).is_empty());
    }
}

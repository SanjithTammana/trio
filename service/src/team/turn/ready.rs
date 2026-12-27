//! Finished work as text, for where there is no card: in another editor, or on a phone.

use crate::team::store::Chat;
use crate::team::turn::finish::Finish;

pub(crate) fn words(c: &Chat, f: &Finish) -> String {
    let files = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
    let mut out = format!("**Ready: {} changed**", files(f.files.len()));
    for x in f.files.iter().take(8) {
        out += &format!("\n- {}{}", x.path, x.add.zip(x.del).map(|(a, d)| format!(" (+{a} −{d})")).unwrap_or_default());
    }
    if f.files.len() > 8 {
        out += &format!("\n- and {} more", f.files.len() - 8);
    }
    out += "\n\n";
    if let Some(k) = &f.check {
        out += &format!("{}\n", k.words());
    }
    // The same command twice would only be the agent's word beside what Trio saw.
    let tests: Vec<_> = f.tests.iter().filter(|t| f.check.as_ref().is_none_or(|k| k.command != t.command)).collect();
    if tests.is_empty() && f.check.is_none() {
        out += "No test was run.";
    }
    for t in tests {
        let how = match t.ok {
            Some(true) => "Passed",
            Some(false) => "Failed",
            None => "No result",
        };
        out += &format!(
            "{how}: `{}`{}\n",
            crate::team::store::short(&t.command, 80).replace('`', "'"),
            if t.old { ", before the last edit" } else { "" }
        );
    }
    out = out.trim_end().to_string();
    out +=
        &f.review.as_ref().map_or("\n\nNobody reviewed it.".to_string(), |r| format!("\n\n{} reviewed it: {}", c.name(&r.seat), r.words));
    let open = c.open_findings();
    if !open.is_empty() {
        out += &format!("\n\n**Found: {}**", open.len());
        for f in open.iter().take(8) {
            out += &format!("\n- `{}`: {}", f.place(), f.title);
        }
    }
    out + if c.copy.is_some() { "\n\n`/apply` puts it into your project." } else { "\n\n`/undo` takes back the last turn." }
}

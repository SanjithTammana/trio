//! Small things done to text.

/// Clip to `max` chars on a char boundary, adding an ellipsis when cut.
pub fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Keep head (1,200 chars) + tail (1,700 chars) when `d` exceeds `max`, so test failures at the
/// bottom of logs are preserved instead of blindly truncated.
pub fn prune_detail(d: &str, max: usize) -> String {
    let total = d.chars().count();
    if total <= max {
        return d.to_string();
    }
    let head_len = (max * 2 / 5).min(1200);
    let tail_len = max.saturating_sub(head_len + 40);
    let head: String = d.chars().take(head_len).collect();
    let tail: String = d.chars().skip(total.saturating_sub(tail_len)).collect();
    let trimmed = total.saturating_sub(head_len + tail_len);
    format!("{head}\n... (trimmed {trimmed} chars) ...\n{tail}")
}

pub(crate) fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

pub(crate) fn split_argv(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None::<char>, false);
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                any = true;
            }
            None if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            None => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err(format!("{line:?}: a quote is not closed"));
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_detail_preserves_head_and_tail_failures() {
        let head = "HEADER_LINE\n".repeat(300);
        let tail = "FAIL: assertion failed at line 99";
        let big = format!("{head}{tail}");
        let pruned = prune_detail(&big, 3000);
        assert!(pruned.contains("HEADER_LINE"));
        assert!(pruned.contains("trimmed "));
        assert!(pruned.contains(tail));
    }
}

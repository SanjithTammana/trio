//! Whether two folders are the same place, however they are written.

pub(crate) fn same_folder(a: &str, b: &str) -> bool {
    let f = |s: &str| {
        let s = s.trim_start_matches(r"\\?\").replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    f(a) == f(b)
}

/// Whether work in one folder can touch the other: the same one, also through a link, or one inside the other.
pub(crate) fn overlap(a: &str, b: &str) -> bool {
    let real = |s: &str| std::fs::canonicalize(s).ok();
    match (real(a), real(b)) {
        (Some(a), Some(b)) => a.starts_with(&b) || b.starts_with(&a),
        _ => same_folder(a, b),
    }
}

use super::*;

/// A folder and a store of its own.
pub(in crate::team::saved) fn pretend(name: &str) -> (PathBuf, PathBuf, Snap) {
    let root = std::env::temp_dir().join(format!("trio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (dir, store) = (root.join("work"), root.join("store"));
    std::fs::create_dir_all(&dir).unwrap();
    let s = Snap { index: store.join("index-d"), store, dir: dir.clone() };
    s.init().unwrap();
    std::fs::create_dir_all(s.store.join("info")).unwrap();
    std::fs::write(s.store.join("info/attributes"), "* -text -filter -ident -working-tree-encoding\n").unwrap();
    std::fs::write(s.store.join("info/exclude"), NEVER).unwrap();
    (root, dir, s)
}

#[test]
fn what_changed_is_never_missed() {
    let (root, dir, s) = pretend("look");
    let put = |f: &str, t: &str| std::fs::write(dir.join(f), t).unwrap();
    put("a.txt", "one");
    put("b.txt", "two");
    let first = s.save().unwrap();
    assert_eq!(s.save().unwrap(), first, "nothing changed");
    // As long as before and in the same moment.
    for t in ["two", "six", "ten"] {
        let before = s.save().unwrap();
        put("a.txt", t);
        let after = s.save().unwrap();
        assert_ne!(before, after, "{t}");
        assert_eq!(s.file(&after, "a.txt").unwrap().unwrap(), t.as_bytes());
    }
    // Something was wrong for a moment: the next turn can be undone again.
    crate::base::sys::replace(&s.store.join("HEAD"), &s.store.join("away")).unwrap();
    assert!(s.save().is_err());
    crate::base::sys::replace(&s.store.join("away"), &s.store.join("HEAD")).unwrap();
    let before = s.save().unwrap();
    std::fs::remove_file(dir.join("b.txt")).unwrap();
    put("new one.txt", "x\ny\n");
    std::fs::write(dir.join("c.bin"), [0, 1, 2]).unwrap();
    let after = s.save().unwrap();
    let files = s.changed(&before, &after).unwrap();
    let seen: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.how.as_str(), f.add, f.del)).collect();
    assert_eq!(seen, [("b.txt", "D", Some(0), Some(1)), ("c.bin", "A", None, None), ("new one.txt", "A", Some(2), Some(0))]);
    let _ = std::fs::remove_dir_all(root);
}

/// A build or a log writes while Trio looks. That must not end anybody's turn.
#[test]
fn a_file_that_is_being_written_stops_nothing() {
    let (root, dir, s) = pretend("busy");
    let (f, done) = (dir.join("log.txt"), std::sync::atomic::AtomicBool::new(false));
    std::fs::write(&f, "x".repeat(50_000)).unwrap();
    std::fs::write(dir.join("a.txt"), "0").unwrap();
    s.save().unwrap();
    let (mut failed, rounds) = (Vec::new(), 300);
    std::thread::scope(|t| {
        t.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                // Emptied first, then as long as before.
                let _ = std::fs::write(&f, "y".repeat(50_000));
            }
        });
        for i in 1..=rounds {
            std::fs::write(dir.join("a.txt"), i.to_string()).unwrap();
            match s.save() {
                Ok(state) => assert_eq!(s.file(&state, "a.txt").unwrap().unwrap(), i.to_string().as_bytes()),
                Err(e) => failed.push(e),
            }
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(failed.is_empty(), "{} of {rounds}: {}", failed.len(), failed[0]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn what_nobody_wants_saved_is_left_out_and_said() {
    let (root, dir, s) = pretend("ignored");
    for d in ["node_modules/x", "logs"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    // Somebody else's repository in this one.
    Repository::init(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/in.txt"), "in").unwrap();
    for (f, t) in [(".gitignore", "*.log\nlogs/\n"), ("a.log", "l"), ("logs/b", "l"), ("node_modules/x/i.js", "l"), ("a.txt", "a")] {
        std::fs::write(dir.join(f), t).unwrap();
    }
    let state = s.save().unwrap();
    let there = s.files(&state, &[".gitignore", "a.log", "logs/b", "node_modules/x/i.js", "a.txt"].map(String::from)).unwrap();
    let mut names: Vec<_> = there.into_keys().collect();
    names.sort();
    assert_eq!(names, [".gitignore", "a.txt"]);
    let mut out = s.left_out().unwrap();
    out.sort();
    assert_eq!(out, ["a.log", "logs/b", "sub"]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_folder_is_no_file_and_bytes_stay_as_they_are() {
    let (root, dir, s) = pretend("read");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let put = |n: &str, t: &[u8]| std::fs::write(dir.join(n), t).unwrap();
    put("sub/a b.txt", b"one\r\n");
    put("bytes", &[0, 10, 255, 10]);
    let one = s.save().unwrap();
    put("sub/a b.txt", b"");
    put("\u{e9}.txt", b"new");
    let two = s.save().unwrap();
    let ask = ["sub/a b.txt", "bytes", "\u{e9}.txt", "sub", "none"].map(String::from);
    let got = s.files_in(&[&one, &two], &ask).unwrap();
    assert_eq!((got[0].len(), &got[0]["sub/a b.txt"][..], &got[0]["bytes"][..]), (2, &b"one\r\n"[..], &[0u8, 10, 255, 10][..]));
    assert_eq!((got[1].len(), &got[1]["sub/a b.txt"][..], &got[1]["\u{e9}.txt"][..]), (3, &b""[..], &b"new"[..]));
    assert!(s.files("0123456789012345678901234567890123456789", &ask).is_err(), "not a state without files");
    let _ = std::fs::remove_dir_all(root);
}

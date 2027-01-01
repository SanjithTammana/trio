//! The claims of `proofs.md` about `merge` and `lay`, tried in every small case there is.

use crate::team::saved::carry::{Laid, merge};
use crate::team::saved::snap::{Snap, tests::pretend};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;

/// What goes wrong at a write.
#[derive(Clone, Copy)]
enum Wrong {
    /// The computer fails after so many writes.
    Cut(usize),
    /// One write is refused after so many.
    Refused(usize),
}

thread_local! {
    static WRONG: Cell<Option<Wrong>> = const { Cell::new(None) };
}

/// Every write to a file goes through here.
pub(super) fn step() -> Result<(), String> {
    match WRONG.take() {
        Some(Wrong::Cut(0)) => resume_unwind(Box::new("cut off")),
        Some(Wrong::Refused(0)) => return Err("refused".into()),
        Some(Wrong::Cut(n)) => WRONG.set(Some(Wrong::Cut(n - 1))),
        Some(Wrong::Refused(n)) => WRONG.set(Some(Wrong::Refused(n - 1))),
        None => {}
    }
    Ok(())
}

type Text = Option<Vec<u8>>;

/// No file, and every file of up to `most` lines over `abc`.
fn texts(most: usize, abc: &[&str]) -> Vec<Text> {
    let (mut all, mut last) = (vec![None, Some(Vec::new())], vec![Vec::new()]);
    for _ in 0..most {
        last = last.iter().flat_map(|l| abc.iter().map(move |c| [l.as_slice(), c.as_bytes(), b"\n"].concat())).collect();
        all.extend(last.iter().cloned().map(Some));
    }
    all
}

#[test]
fn claim_1_a_merge_takes_nothing_away_and_invents_nothing() {
    let all = texts(3, &["a", "b"]);
    for a in &all {
        for b in &all {
            assert_eq!(merge(a, a, b).unwrap().as_ref(), Some(b), "nobody else was there: it is the work");
            assert_eq!(merge(b, a, a).unwrap().as_ref(), Some(b), "no work: it stays");
            assert_eq!(merge(b, a, b).unwrap().as_ref(), Some(b), "it is there already: once is enough");
        }
    }
    // The copy has other line endings than the project: what happens to a file is the same.
    let dos = |t: &Text| t.as_ref().map(|t| String::from_utf8_lossy(t).replace('\n', "\r\n").into_bytes());
    for (n, a, b) in all.iter().flat_map(|n| all.iter().map(move |a| (n, a))).flat_map(|(n, a)| all.iter().map(move |b| (n, a, b))) {
        if n.as_ref().is_some_and(|n| n.contains(&b'\n')) {
            assert_eq!(merge(n, &dos(a), &dos(b)).unwrap(), merge(n, a, b).unwrap(), "{n:?} {a:?} {b:?}");
        }
    }
    // Two people each put a line of their own somewhere into any text: both are there once, and every line that was.
    for t in all.iter().flatten() {
        let lines: Vec<&[u8]> = t.split_inclusive(|b| *b == b'\n').collect();
        let with = |at: usize, new: &'static [u8]| Some([&lines[..at], &[new], &lines[at..]].concat().concat());
        for (i, j) in (0..=lines.len()).flat_map(|i| (0..=lines.len()).map(move |j| (i, j))) {
            let Some(got) = merge(&with(i, b"mine\n"), &Some(t.clone()), &with(j, b"yours\n")).unwrap() else { continue };
            let mut got: Vec<Vec<u8>> = got.unwrap().split_inclusive(|b| *b == b'\n').map(<[u8]>::to_vec).collect();
            got.sort();
            let mut want: Vec<Vec<u8>> = lines.iter().map(|l| l.to_vec()).chain([b"mine\n".to_vec(), b"yours\n".to_vec()]).collect();
            want.sort();
            assert_eq!(got, want, "{i} {j} in {:?}", String::from_utf8_lossy(t));
        }
    }
}

#[test]
fn claim_2_a_merge_cannot_be_done_again() {
    // Why a step that was cut off is never merged again, but laid again.
    let t = |s: &str| Some(s.as_bytes().to_vec());
    let (a, b) = (t("a\n"), t("a\na\n"));
    let once = merge(&t("b\na\n"), &a, &b).unwrap().unwrap();
    let twice = merge(&once, &a, &b).unwrap().unwrap();
    assert_eq!((once, twice), (t("b\na\na\n"), t("b\na\na\na\n")));
}

fn read(at: &Path) -> Text {
    std::fs::read(at).ok()
}

fn set(at: &Path, t: &Text) {
    match t {
        Some(t) => std::fs::write(at, t).unwrap(),
        None => drop(std::fs::remove_file(at)),
    }
}

const FILES: [&str; 2] = ["a", "b"];

type Act = Option<(usize, Text)>;
type Each = fn(&Snap, &Path, &[Text; 2], &[Text; 2], (&str, &str), Act);

/// Runs `each` with every pair of states of two files, and every single thing the person can do to one of them.
fn every_case(name: &str, each: Each) {
    // The parts have nothing to do with each other: each has a folder of its own.
    std::thread::scope(|all| {
        for part in 0..4 {
            all.spawn(move || {
                let (root, dir, s) = pretend(&format!("{name}{part}"));
                let one = [None, Some(b"1".to_vec()), Some(b"2".to_vec())];
                let mut states = Vec::new();
                for x in &one {
                    for y in &one {
                        begin(&dir, &[x.clone(), y.clone()]);
                        states.push(([x.clone(), y.clone()], s.save().unwrap()));
                    }
                }
                let mut acts = vec![None];
                acts.extend((0..2).flat_map(|f| [None, Some(b"2".to_vec()), Some(b"9".to_vec())].map(|t| Some((f, t)))));
                for (from, a) in states.iter().skip(part).step_by(4) {
                    for (to, b) in states.iter().filter(|(_, b)| a != b) {
                        acts.iter().for_each(|act| each(&s, &dir, from, to, (a, b), act.clone()));
                    }
                }
                let _ = std::fs::remove_dir_all(root);
            });
        }
    });
}

fn now(dir: &Path) -> [Text; 2] {
    FILES.map(|f| read(&dir.join(f)))
}

fn begin(dir: &Path, t: &[Text; 2]) {
    FILES.iter().zip(t).for_each(|(f, t)| set(&dir.join(f), t));
}

#[test]
fn claim_3_all_or_nothing_whatever_somebody_wrote_before() {
    every_case("whole", |s, dir, from, to, (a, b), act| {
        for wrong in [None, Some(Wrong::Refused(0)), Some(Wrong::Refused(1))] {
            begin(dir, from);
            if let Some((f, t)) = &act {
                set(&dir.join(FILES[*f]), t);
            }
            let before = now(dir);
            WRONG.set(wrong);
            let laid = s.lay(a, b, false).unwrap();
            WRONG.set(None);
            let after = now(dir);
            match laid {
                Laid::Done(others) => {
                    assert!(others.is_empty());
                    for f in 0..2 {
                        assert_eq!(after[f], if from[f] == to[f] { before[f].clone() } else { to[f].clone() });
                    }
                }
                Laid::Back(_) => assert_eq!(after, before),
                // Two things went wrong: somebody wrote, and then the disk refused to take ours back. Then it can still be finished.
                Laid::Broken(_) => {
                    assert!(act.is_some() && matches!(wrong, Some(Wrong::Refused(1))));
                    assert!(matches!(s.lay(a, b, true), Ok(Laid::Done(o)) if o == [FILES[act.as_ref().unwrap().0]]));
                }
            }
        }
    });
}

#[test]
fn claim_4_what_was_cut_off_is_finished_and_nobody_elses_work_is_touched() {
    every_case("cut", |s, dir, from, to, (a, b), act| {
        for cut in 0..3 {
            begin(dir, from);
            WRONG.set(Some(Wrong::Cut(cut)));
            let _ = catch_unwind(AssertUnwindSafe(|| s.lay(a, b, false).map(|_| ())));
            WRONG.set(None);
            // What a write that was cut off leaves beside the file.
            std::fs::write(dir.join("a.1.2.3.tmp"), "half").unwrap();
            if let Some((f, t)) = &act {
                set(&dir.join(FILES[*f]), t);
            }
            let found = now(dir);
            let Ok(Laid::Done(others)) = s.lay(a, b, true) else { panic!("not finished") };
            let after = now(dir);
            for f in 0..2 {
                let theirs = from[f] != to[f] && found[f] != from[f] && found[f] != to[f];
                assert_eq!(others.contains(&FILES[f].to_string()), theirs);
                assert_eq!(after[f], if theirs || from[f] == to[f] { found[f].clone() } else { to[f].clone() });
            }
            if from[0] != to[0] {
                assert!(!dir.join("a.1.2.3.tmp").exists(), "nothing is left lying around");
            }
            // Again and again changes nothing any more.
            assert!(matches!(s.lay(a, b, true), Ok(Laid::Done(o)) if o == others));
            assert_eq!(now(dir), after);
            let _ = std::fs::remove_file(dir.join("a.1.2.3.tmp"));
        }
    });
}

//! Goes through every state the model can come to.

use super::{At, Fault, State};
use std::collections::{HashMap, VecDeque};

/// How many states there are, or what goes wrong and how it comes to that.
fn explore(fault: Fault, small: bool) -> Result<usize, (String, Vec<String>)> {
    let mut first = State::first();
    if small {
        (first.agent, first.person, first.turns, first.fails) = (1, 1, 1, 1);
    }
    let mut seen: HashMap<State, usize> = HashMap::from([(first.clone(), 0)]);
    let mut came: Vec<(usize, String)> = vec![(0, "the beginning".into())];
    let mut todo = VecDeque::from([first]);
    // For each state, how many steps lead to it: afterwards they are taken away one by one. If some stay, it goes in a circle.
    let (mut into, mut on): (Vec<u32>, Vec<Vec<usize>>) = (vec![0], vec![vec![]]);
    while let Some(s) = todo.pop_front() {
        let me = seen[&s];
        let path = |mut at: usize| {
            let mut out = vec![];
            while at != 0 {
                out.push(came[at].1.clone());
                at = came[at].0;
            }
            out.reverse();
            out
        };
        if let Some(why) = s.wrong() {
            return Err((why.into(), path(me)));
        }
        let next = s.next(fault);
        if next.is_empty() && s.at != At::Rest {
            return Err(("P6 it does not go on".into(), path(me)));
        }
        for n in next {
            let id = seen.get(&n).copied().unwrap_or_else(|| {
                let id = came.len();
                came.push((me, if small { format!("{n:?}") } else { String::new() }));
                into.push(0);
                on.push(vec![]);
                seen.insert(n.clone(), id);
                todo.push_back(n);
                id
            });
            into[id] += 1;
            on[me].push(id);
        }
    }
    let (mut free, mut gone) = (vec![0], 0);
    while let Some(i) = free.pop() {
        gone += 1;
        for n in &on[i] {
            into[*n] -= 1;
            if into[*n] == 0 {
                free.push(*n);
            }
        }
    }
    if gone == came.len() { Ok(gone) } else { Err(("P7 it can go on for ever".into(), vec![])) }
}

#[test]
fn claim_5_nothing_is_lost_or_there_twice_in_any_order_with_any_failure() {
    let small = explore(Fault::None, true).unwrap_or_else(|(why, how)| panic!("{why}\n{}", how.join("\n")));
    let all = explore(Fault::None, false).unwrap_or_else(|(why, _)| panic!("{why}"));
    println!("{small} and {all} states");
}

#[test]
fn the_check_finds_faults() {
    for f in [Fault::MergeAgain, Fault::NotWritten, Fault::Blind, Fault::Twice] {
        let (why, how) = explore(f, true).expect_err(&format!("{f:?} was not found"));
        println!("{f:?}: {why}, after {} steps", how.len());
    }
}

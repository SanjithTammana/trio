//! Signs in a run's own steps that it is getting nowhere: a step or a tool failing the same way
//! again and again, and edit→test rounds that never pass. Counting only, no model.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};

/// How many steps are remembered (failing, or not yet answered), and how many edited files.
const KEEP: usize = 32;

const FILES: usize = 200;

/// A failure is told apart by the end of its output, where the error stands.
const TAIL: usize = 1500;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trouble {
    /// Files it edited, as it named them.
    pub files: Vec<String>,
    /// Edit→test rounds in a row that failed, since tests last passed.
    pub rounds: u32,
    /// An edit worked since tests last ran.
    fresh: bool,
    /// Steps still failing the same way, and tools that only fail that way whatever they are asked:
    /// which, the failure, how often in a row, and the batch it last did in.
    failing: VecDeque<(u64, u64, u32, Option<u64>)>,
    /// Steps begun, by the id their result will name.
    begun: VecDeque<(String, Step)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Step {
    key: u64,
    tool: u64,
    test: bool,
    /// The message that sent it, when known: what one message sends is one try.
    batch: Option<u64>,
    /// What it edits, if it works.
    pub(crate) edits: Option<String>,
}

impl Step {
    pub(crate) fn new(tool: &str, input: &str, test: bool, batch: &str) -> Self {
        Self { key: print(&(tool, input)), tool: print(&tool), test, batch: (!batch.is_empty()).then(|| print(&batch)), edits: None }
    }
}

impl Trouble {
    /// The most times in a row one step or tool has failed the same way.
    pub fn repeats(&self) -> u32 {
        self.failing.iter().map(|f| f.2).max().unwrap_or(0)
    }

    pub(super) fn edited(&mut self, file: &str) {
        self.fresh = true;
        if !file.is_empty() && self.files.len() < FILES && !self.files.iter().any(|f| f == file) {
            self.files.push(file.to_string());
        }
    }

    pub(crate) fn begin(&mut self, id: &str, step: Step) {
        self.begun.push_back((id.to_string(), step));
        if self.begun.len() > KEEP {
            self.begun.pop_front();
        }
    }

    /// The result of the step begun as `id`.
    pub(crate) fn result(&mut self, id: &str, failed: bool, output: &str) {
        if let Some(i) = self.begun.iter().position(|(b, _)| b == id) {
            let (_, step) = self.begun.remove(i).expect("just found");
            self.end(&step, failed, output);
            if let Some(file) = step.edits.filter(|_| !failed) {
                self.edited(&file);
            }
        }
    }

    pub(super) fn end(&mut self, step: &Step, failed: bool, output: &str) {
        let tail = tail(output);
        if step.test {
            // A pipe hides the exit code of the tests before it, so their own words count too.
            if failed || says_failed(tail) {
                self.rounds += u32::from(std::mem::take(&mut self.fresh));
            } else if !output.contains("running in background") {
                self.rounds = 0;
                self.fresh = false;
            }
        }
        let how = plain(tail);
        // Two searches that find nothing both say "exit 1" at most: no sign that the tool is broken.
        let telling = how.split(' ').count() > 3;
        let how = print(&how);
        for key in [step.key, step.tool] {
            let was = self.failing.iter().position(|f| f.0 == key).and_then(|i| self.failing.remove(i));
            if failed && (telling || key == step.key) {
                let times = was.filter(|w| w.1 == how).map_or(1, |w| w.2 + u32::from(step.batch.is_none() || w.3 != step.batch));
                self.failing.push_back((key, how, times, step.batch));
                if self.failing.len() > KEEP {
                    self.failing.pop_front();
                }
            }
        }
    }
}

pub(crate) fn print(x: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

fn tail(s: &str) -> &str {
    let mut at = s.len().saturating_sub(TAIL);
    while !s.is_char_boundary(at) {
        at += 1;
    }
    &s[at..]
}

/// Text without what differs from one try to the next: words with a number in them (times, lines,
/// ids) and spacing. A code stays: `HTTP 401`, `exit 1`, `status: 503`.
pub(crate) fn plain(s: &str) -> String {
    let mut code = false;
    let words = s.split_whitespace().map(|w| {
        let said = !code && w.contains(|c: char| c.is_ascii_digit());
        let name = w.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_lowercase();
        code = matches!(name.as_str(), "exit" | "code" | "status" | "http" | "error");
        if said { "#" } else { w }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// "test result: FAILED", "3 failed", "Tests: 2 failed": what the usual runners print.
pub(crate) fn says_failed(s: &str) -> bool {
    let words: Vec<&str> = s.split_whitespace().collect();
    s.contains("test result: FAILED")
        || words.windows(2).any(|w| {
            w[1].trim_end_matches([',', ';', '.', ')']).eq_ignore_ascii_case("failed")
                && w[0].trim_start_matches('(').parse::<u32>().is_ok_and(|n| n > 0)
        })
}

/// A command that runs tests, by the usual runners' names.
pub(crate) fn is_test(cmd: &str) -> bool {
    let c = cmd.to_ascii_lowercase();
    [
        "cargo test",
        "cargo nextest",
        "pytest",
        "npm test",
        "npm run test",
        "pnpm test",
        "yarn test",
        "go test",
        "jest",
        "vitest",
        "mvn test",
        "gradle test",
        "ctest",
        "dotnet test",
        "node --test",
        "bun test",
        "deno test",
        "tox",
        "rspec",
        "phpunit",
        "swift test",
        "unittest",
        "check.mjs",
    ]
    .iter()
    .any(|t| c.contains(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(tool: &str, what: &str, test: bool) -> Step {
        Step::new(tool, what, test, "")
    }

    #[test]
    fn a_code_tells_failures_apart_and_a_time_does_not() {
        assert_eq!(plain("HTTP 401 after  3.2s"), "HTTP 401 after #");
        assert_ne!(plain("exit 1"), plain("exit 2"));
        assert_ne!(plain("status: 401"), plain("status: 403"));
        assert_eq!(plain("a.rs:12 took 5 ms"), plain("a.rs:40 took 19 ms"));
    }

    #[test]
    fn a_step_failing_the_same_way_counts_up_until_it_works_or_fails_otherwise() {
        let mut t = Trouble::default();
        let build = step("Bash", "cargo build", false);
        for (secs, line) in [(1, 12), (22, 15), (3, 9)] {
            t.end(&build, true, &format!("error[E0425] at src/a.rs:{line}\nfailed in {secs}s"));
            t.end(&step("Bash", "ls", false), false, "");
        }
        assert_eq!(t.repeats(), 3, "times and lines differ, the error does not");
        t.end(&step("Bash", "cargo test", false), true, "error[E0425] at src/a.rs:1");
        assert_eq!(t.repeats(), 3, "another step");
        t.end(&build, true, "no space left on device");
        assert_eq!(t.repeats(), 1, "another failure");
        t.end(&build, false, "");
        t.end(&step("Bash", "cargo test", false), false, "");
        assert_eq!(t.repeats(), 0);
        let search = |what: &str| step("Search", what, false);
        for what in ["parking", "video"] {
            t.end(&search(what), true, "input is not JSON");
            t.end(&step("Bash", "ls", false), false, "");
        }
        assert_eq!(t.repeats(), 2, "a tool that only fails, whatever it is asked");
        t.end(&search("lots"), false, "");
        t.end(&search("video"), true, "input is not JSON");
        assert_eq!(t.repeats(), 2, "the tool works; that one step still does not");
        t.end(&search("video"), false, "");
        assert_eq!(t.repeats(), 1);
        let mut t = Trouble::default();
        for what in ["grep a", "grep b", "grep c"] {
            t.end(&step("shell", what, false), true, "\nexit 1");
        }
        assert_eq!(t.repeats(), 1, "searches that found nothing");
        for i in 0..KEEP * 2 {
            t.end(&step("Bash", &i.to_string(), false), true, "x");
            t.begin(&i.to_string(), Step::default());
        }
        assert_eq!((t.failing.len(), t.begun.len()), (KEEP, KEEP));
    }

    #[test]
    fn steps_sent_together_are_one_try() {
        let mut t = Trouble::default();
        for round in 1..=2 {
            for file in ["a", "b", "c"] {
                t.begin(file, Step::new("Edit", file, false, &round.to_string()));
            }
            for file in ["a", "b", "c"] {
                t.result(file, true, "read it first");
            }
            assert_eq!(t.repeats(), round);
        }
        t.result("a", true, "read it first");
        assert_eq!(t.repeats(), 2, "a result is taken once");
    }

    #[test]
    fn rounds_count_failed_tests_after_an_edit_until_tests_pass() {
        let mut t = Trouble::default();
        let test = |t: &mut Trouble, edited: bool, failed: bool, said: &str| {
            if edited {
                t.edited("a.rs");
            }
            t.end(&step("Bash", "cargo test | tail", true), failed, said);
        };
        test(&mut t, false, true, "");
        assert_eq!(t.rounds, 0, "nothing was edited yet");
        test(&mut t, true, true, "");
        test(&mut t, true, false, "test result: FAILED. 3 passed; 1 failed;");
        test(&mut t, true, false, "== 2 failed, 5 passed in 0.12s ==");
        assert_eq!(t.rounds, 3, "a pipe hides the exit code, not the words");
        test(&mut t, false, true, "");
        test(&mut t, true, false, "Command running in background with ID: b1");
        assert_eq!(t.rounds, 3, "no edit between, or no result yet");
        test(&mut t, true, false, "test result: ok. 9 passed; 0 failed;");
        assert_eq!(t.rounds, 0);
    }

    #[test]
    fn long_output_is_cut_on_a_character() {
        let mut t = Trouble::default();
        let step = step("Bash", "ls", false);
        t.end(&step, true, &"é".repeat(TAIL));
        t.end(&step, true, &format!("x{}", "é".repeat(TAIL)));
        assert_eq!(t.repeats(), 2);
    }
}

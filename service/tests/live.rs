//! The live tests, as part of `cargo test`: only where TRIO_LIVE names some. The nightly run that plants faults in the
//! rules needs them, since a fault counts as noticed only by what `cargo test` runs.

#[test]
#[allow(clippy::disallowed_methods, reason = "the rule is for Trio itself, and a test outside it cannot reach `sys`")]
fn live() {
    let Ok(names) = std::env::var("TRIO_LIVE") else { return };
    let done = std::process::Command::new("node")
        .args(["tests/run.mjs", env!("CARGO_BIN_EXE_trio")])
        .args(names.split_whitespace())
        .status()
        .expect("node is there");
    assert!(done.success());
}

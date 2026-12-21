//! External contract tests for the `atto-code` library and CLI.
//!
//! The library side pins `preview`: one scripted item, one unit of budget,
//! a 4096-byte ceiling. The CLI side pins the process contract a shell can
//! rely on: exit codes and stdout/stderr shape.

use std::process::Command;

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_atto-code"))
        .args(args)
        .output()
        .expect("failed to run atto-code");
    (
        out.status.code().expect("process exited via signal"),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn preview_passes_small_text_through() {
    assert_eq!(atto_code::preview("hello".into()), Ok("hello".to_owned()));
}

#[test]
fn preview_accepts_exactly_4096_bytes() {
    let text = "x".repeat(4096);
    assert_eq!(atto_code::preview(text.clone()), Ok(text));
}

#[test]
fn preview_rejects_4097_bytes() {
    let text = "x".repeat(4097);
    assert_eq!(atto_code::preview(text), Err(atto_harness::Stop::TooLarge));
}

#[test]
fn preview_of_empty_string_is_success() {
    // Empty text is a real sample, not exhaustion; only a missing item stops.
    assert_eq!(atto_code::preview(String::new()), Ok(String::new()));
}

#[test]
fn cli_without_argument_exits_two_with_usage() {
    let (code, stdout, stderr) = cli(&[]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert!(stderr.contains("usage"), "stderr must explain usage: {stderr:?}");
}

#[test]
fn cli_prints_preview_on_stdout() {
    let (code, stdout, stderr) = cli(&["hello"]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(stdout, "Preview \"hello\"\n");
}

#[test]
fn cli_prints_error_on_stderr_and_exits_one() {
    let big = "x".repeat(4097);
    let (code, stdout, stderr) = cli(&[&big]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(stderr.contains("TooLarge"), "stderr must carry the Debug form: {stderr:?}");
}

#[test]
fn cli_takes_only_the_first_argument() {
    // Extra arguments are ignored; the contract is `atto-code <sample-text>`.
    let (code, stdout, _) = cli(&["first", "second", "third"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "Preview \"first\"\n");
}
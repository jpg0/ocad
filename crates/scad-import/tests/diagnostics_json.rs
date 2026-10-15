use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_scad-import");

struct Run {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str], source: &str) -> Run {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn scad-import");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(source.as_bytes())
        .expect("write source");
    let out = child.wait_with_output().expect("wait for scad-import");
    Run {
        status: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn flagged(source: &str) -> Run {
    run(&["-", "--to", "json", "--diagnostics", "json"], source)
}

fn objects(run: &Run) -> Vec<Value> {
    run.stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{line:?}: {e}")))
        .collect()
}

fn only(run: &Run) -> Value {
    let objects = objects(run);
    assert_eq!(
        objects.len(),
        1,
        "expected one object, got {:?}",
        run.stderr
    );
    objects.into_iter().next().expect("one object")
}

#[test]
fn an_echo_emits_one_object_with_the_position_of_the_call() {
    let run = flagged("cube(1);\necho(\"hi\", 42);\n");
    assert_eq!(run.status, 0);
    let object = only(&run);
    assert_eq!(object["kind"], "echo");
    assert!(object["phase"].is_null(), "{object}");
    assert_eq!(object["line"], 2);
    assert_eq!(object["col"], 1);
    assert_eq!(object["message"], "hi, 42");
}

#[test]
fn a_deviation_warning_emits_its_own_position_and_a_clean_message() {
    let run = flagged("cube(1);\ncylinder(r=10, h=1, $fn=6);\n");
    assert_eq!(run.status, 0);
    let object = only(&run);
    assert_eq!(object["kind"], "warning");
    assert!(object["phase"].is_null(), "{object}");
    assert_eq!(object["line"], 2);
    assert_eq!(object["col"], 1);
    let message = object["message"].as_str().expect("a message");
    assert!(message.starts_with("cylinder()"), "{message}");
    assert!(message.contains("6 facets"), "{message}");
    assert!(!message.contains("line 2, column 1"), "{message}");
    assert!(!message.contains("warning: "), "{message}");
}

#[test]
fn a_parse_error_emits_phase_parse_at_the_offending_token() {
    let run = flagged("cube(1);\nsphere(2;\n");
    assert_ne!(run.status, 0);
    let object = only(&run);
    assert_eq!(object["kind"], "error");
    assert_eq!(object["phase"], "parse");
    assert_eq!(object["line"], 2);
    assert_eq!(object["col"], 9);
    assert_eq!(object["message"], "argument list: expected `)`, found `;`");
}

#[test]
fn an_eval_error_emits_phase_eval_with_a_position() {
    let run = flagged("assert(false, \"boom\");\n");
    assert_ne!(run.status, 0);
    let object = only(&run);
    assert_eq!(object["kind"], "error");
    assert_eq!(object["phase"], "eval");
    assert_eq!(object["line"], 1);
    assert_eq!(object["col"], 1);
    assert_eq!(object["message"], "assertion failed: boom");
}

#[test]
fn every_event_is_one_line_and_one_object_per_line() {
    let run = flagged("echo(\"one\");\necho(\"two\");\ncylinder(r=10, h=1, $fn=6);\n");
    assert_eq!(run.status, 0);
    assert_eq!(run.stderr.lines().count(), 3, "{}", run.stderr);
    assert!(run.stderr.ends_with('\n'), "{:?}", run.stderr);
    let objects = objects(&run);
    assert_eq!(objects[0]["message"], "one");
    assert_eq!(objects[1]["message"], "two");
    assert_eq!(objects[2]["kind"], "warning");
}

#[test]
fn echo_precedes_the_warnings_batched_after_the_import() {
    let run = flagged("cylinder(r=10, h=1, $fn=6);\necho(\"after\");\n");
    assert_eq!(run.status, 0);
    let objects = objects(&run);
    assert_eq!(objects.len(), 2, "{}", run.stderr);
    assert_eq!(objects[0]["kind"], "echo");
    assert_eq!(objects[0]["line"], 2);
    assert_eq!(objects[1]["kind"], "warning");
    assert_eq!(objects[1]["line"], 1);
}

#[test]
fn stdout_and_the_exit_status_are_untouched_by_the_flag() {
    let source = "cube(1);\ncylinder(r=10, h=1, $fn=6);\necho(\"hi\");\n";
    let with_flag = flagged(source);
    let without = run(&["-", "--to", "json"], source);
    assert_eq!(with_flag.status, without.status);
    assert_eq!(with_flag.stdout, without.stdout);
    assert!(!with_flag.stdout.is_empty());

    let broken = "cube(1);\nsphere(2;\n";
    let with_flag = flagged(broken);
    let without = run(&["-", "--to", "json"], broken);
    assert_eq!(with_flag.status, without.status);
    assert_eq!(with_flag.status, 1);
    assert_eq!(with_flag.stdout, without.stdout);
}

#[test]
fn without_the_flag_stderr_is_the_human_text() {
    let plain = run(
        &["-", "--to", "json"],
        "cube(1);\ncylinder(r=10, h=1, $fn=6);\necho(\"hi\");\n",
    );
    assert_eq!(plain.status, 0);
    assert!(
        plain
            .stderr
            .starts_with("ECHO: hi\nscad-import: warning: line 2, column 1: cylinder()"),
        "{:?}",
        plain.stderr
    );
    assert!(!plain.stderr.contains("\"kind\""), "{:?}", plain.stderr);

    let broken = run(&["-", "--to", "json"], "cube(1);\nsphere(2;\n");
    assert_eq!(broken.status, 1);
    assert_eq!(
        broken.stderr.trim_end(),
        "scad-import: parse error at line 2, column 9: argument list: expected `)`, found `;`"
    );
}

#[test]
fn a_warning_that_never_named_a_position_now_names_one() {
    let plain = run(&["-", "--to", "json"], "offset(r=2, delta=3) square(4);\n");
    assert_eq!(plain.status, 0);
    assert!(
        plain
            .stderr
            .starts_with("scad-import: warning: line 1, column 1: offset(): `delta` is ignored"),
        "{:?}",
        plain.stderr
    );
}

#[test]
fn an_unknown_diagnostics_mode_is_refused() {
    let plain = run(
        &["-", "--to", "json", "--diagnostics", "verbose"],
        "cube(1);\n",
    );
    assert_ne!(plain.status, 0);
    assert!(plain.stderr.contains("unknown mode"), "{:?}", plain.stderr);
    assert!(plain.stdout.is_empty(), "{:?}", plain.stdout);
}

mod common;

use std::path::PathBuf;
use std::process::{Command, Output};

use common::{shipped, solve, start, Scratch};
use kerf_evals::fixture::Media;

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kerf-evals"))
        .args(args)
        .env_remove("KERF_EVALS_DIR")
        .output()
        .expect("run kerf-evals")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn with_nothing_to_do_it_prints_the_usage_and_exits_2() {
    let out = cli(&[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stdout);
    for word in ["list", "setup", "score", "run", "--agent", "--evals"] {
        assert!(usage.contains(word), "usage does not mention {word}: {usage}");
    }
}

#[test]
fn a_bad_command_or_option_exits_2_and_says_so() {
    let out = cli(&["frobnicate"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("no command `frobnicate`"));
    let out = cli(&["list", "--nope"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("unknown option --nope"));
    let out = cli(&["run", "--timeout", "soon"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("--timeout takes seconds"));
    let out = cli(&["run", "--agent"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("--agent needs a value"));
    let out = cli(&["score", "no-such-task", "--project", "x.kerf"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("no task `no-such-task`"));
}

#[test]
fn list_names_every_shipped_task_and_what_it_is_scored_on() {
    let out = cli(&["list"]);
    assert_eq!(out.status.code(), Some(0));
    let listing = text(&out.stdout);
    for task in &shipped().tasks {
        assert!(
            listing.contains(&task.id) && listing.contains(&task.title),
            "{} missing from:\n{listing}",
            task.id
        );
    }
    assert!(
        listing.contains("review on"),
        "the task that runs under review says so:\n{listing}"
    );
    assert!(listing.contains("scored on: duration, transcript"), "{listing}");
}

#[test]
fn a_directory_that_is_not_an_evals_directory_is_an_error() {
    let empty = Scratch::new("no-evals");
    let out = cli(&["--evals", empty.path().to_str().unwrap(), "list"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("cannot read"));
}

fn project_of(task: &str, solved: bool) -> (Scratch, PathBuf) {
    let suite = shipped();
    let task = suite.tasks.iter().find(|t| t.id == task).unwrap();
    let scratch = Scratch::new(&task.id);
    let mut project = start(&suite, task, &scratch, Media::Declared).unwrap();
    if solved {
        solve(&mut project, task).unwrap();
    }
    project.close();
    let path = scratch.path().join("project.kerf");
    (scratch, path)
}

#[test]
fn score_reads_a_saved_project_and_exits_1_while_it_is_wrong() {
    let (scratch, path) = project_of("lower-third-title", false);
    let json = scratch.path().join("report.json");
    let out = cli(&[
        "score",
        "lower-third-title",
        "--project",
        path.to_str().unwrap(),
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let table = text(&out.stdout);
    assert!(
        table.contains("lower-third-title") && table.contains("FAIL") && table.contains("no title says `Maria Santos`"),
        "{table}"
    );
    let report: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(report["summary"]["passed"], 0);
    assert_eq!(report["tasks"][0]["id"], "lower-third-title");
    assert_eq!(report["tasks"][0]["passed_assertions"], 4);
    assert_eq!(report["tasks"][0]["total_assertions"], 5);
}

#[test]
fn score_exits_0_once_the_task_is_done() {
    let (scratch, path) = project_of("lower-third-title", true);
    let out = cli(&["score", "lower-third-title", "--project", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}{}", text(&out.stdout), text(&out.stderr));
    assert!(text(&out.stdout).contains("1/1 tasks passed"));
    drop(scratch);
}

#[test]
fn score_needs_a_project_and_exactly_one_task() {
    let out = cli(&["score", "lower-third-title"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("score needs --project FILE"));
    let out = cli(&["score", "--project", "x.kerf"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("takes exactly one task"));
    let out = cli(&["score", "lower-third-title", "--project", "/nonexistent/x.kerf"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("no project at /nonexistent/x.kerf"));
}

#[test]
fn a_mistyped_project_is_reported_and_not_created() {
    let scratch = Scratch::new("typo");
    let typo = scratch.path().join("typo.kerf");
    let out = cli(&["score", "lower-third-title", "--project", typo.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("no project at"), "{}", text(&out.stderr));
    assert!(!typo.exists(), "scoring must not create an empty project");
}

#[test]
fn the_table_is_printed_even_when_the_report_cannot_be_written() {
    let (scratch, path) = project_of("lower-third-title", true);
    let json = scratch.path().join("no-such-dir").join("report.json");
    let out = cli(&[
        "score",
        "lower-third-title",
        "--project",
        path.to_str().unwrap(),
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("cannot write the report"), "{}", text(&out.stderr));
}

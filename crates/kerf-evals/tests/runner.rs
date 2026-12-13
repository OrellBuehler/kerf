#![cfg(unix)]
//! `kerf-evals run` end to end against a real headless kerf-app, with stand-ins for the agent. Needs
//! ffmpeg and a built kerf-app beside the test binaries (`cargo build -p kerf-app --no-default-features`),
//! or KERF_APP naming one: run them with `-- --ignored`.

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::Scratch;
use serde_json::Value;

fn kerf_app() -> PathBuf {
    if let Some(path) = std::env::var_os("KERF_APP") {
        return path.into();
    }
    let beside = Path::new(env!("CARGO_BIN_EXE_kerf-evals")).with_file_name("kerf-app");
    assert!(
        beside.is_file(),
        "no kerf-app at {}: build it with `cargo build -p kerf-app --no-default-features`",
        beside.display()
    );
    beside
}

fn on_path(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|paths| std::env::split_paths(&paths).map(|dir| dir.join(name)).find(|p| p.is_file()))
        .unwrap_or_else(|| panic!("no {name} on PATH"))
}

fn processes_mentioning(needle: &str) -> Vec<String> {
    let listing = Command::new("ps").args(["-eo", "pid=,args="]).output().unwrap();
    String::from_utf8_lossy(&listing.stdout)
        .lines()
        .filter(|line| line.contains(needle))
        .map(String::from)
        .collect()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    let state = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&state.stdout);
    !state.trim().is_empty() && !state.trim().starts_with('Z')
}

fn wait_until(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

fn terminate(child: &std::process::Child) {
    // SAFETY: `kill` takes plain integers; the child is still ours, so its pid is not reused.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
}

fn pid_file(path: &Path) -> Option<i32> {
    std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse().ok())
}

struct Ran {
    code: Option<i32>,
    table: String,
    report: Value,
    dir: PathBuf,
}

fn run(scratch: &Scratch, task: &str, agent: &str, extra: &[&str]) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kerf-evals"));
    command.args(["run", task, "--agent", agent]);
    finish(scratch, task, command, extra)
}

fn finish(scratch: &Scratch, task: &str, mut command: Command, extra: &[&str]) -> Ran {
    let out = scratch.path().join("run");
    let result = command
        .arg("--kerf-app")
        .arg(kerf_app())
        .arg("--out")
        .arg(&out)
        .args(extra)
        .env_remove("KERF_EVAL_AGENT")
        .output()
        .expect("run kerf-evals");
    let report = std::fs::read_to_string(out.join("report.json"))
        .map(|text| serde_json::from_str(&text).unwrap())
        .unwrap_or(Value::Null);
    Ran {
        code: result.status.code(),
        table: String::from_utf8_lossy(&result.stdout).into_owned(),
        report,
        dir: out.join(task),
    }
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn a_stand_in_agent_that_makes_the_right_calls_passes_the_task() {
    let scratch = Scratch::new("runner-pass");
    let stub = common::evals_dir().join("stub-agent.sh");
    let ran = run(&scratch, "interview-to-45s", &format!("sh '{}'", stub.display()), &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.table);
    assert!(ran.table.contains("1/1 tasks passed"), "{}", ran.table);
    let task = &ran.report["tasks"][0];
    assert_eq!(task["passed"], true);
    assert_eq!(task["run"]["tool_calls"], 2, "the stub writes KERF_EVAL_STATS");
    assert_eq!(task["run"]["agent_exit"], 0);
    assert_eq!(task["run"]["timed_out"], false);
    assert_eq!(task["run"]["error"], Value::Null);
    assert_eq!(task["facts"]["agent_revisions"], 1);
    assert!(task["run"]["wall_secs"].as_f64().unwrap() > 0.0);
    for file in [
        "project.kerf",
        "prompt.txt",
        "mcp.json",
        "kerf-app.log",
        "agent.out",
        "agent.err",
        "media/interview.mp4",
    ] {
        assert!(ran.dir.join(file).exists(), "{file} is kept for debugging");
    }
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn an_agent_that_does_nothing_fails_every_check_that_needs_work() {
    let scratch = Scratch::new("runner-noop");
    let ran = run(&scratch, "interview-to-45s", "true", &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    let task = &ran.report["tasks"][0];
    assert_eq!(task["passed"], false);
    assert_eq!(task["run"]["error"], Value::Null);
    assert_eq!(
        task["run"]["tool_calls"],
        Value::Null,
        "no transcript and no stats file: no count"
    );
    assert_eq!(task["facts"]["agent_revisions"], 0);
    assert!(ran.table.contains("FAIL") && ran.table.contains("duration"), "{}", ran.table);
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn an_agent_that_runs_too_long_is_stopped_and_the_project_is_still_scored() {
    let scratch = Scratch::new("runner-timeout");
    let started = std::time::Instant::now();
    let ran = run(&scratch, "lower-third-title", "sleep 120", &["--timeout", "2"]);
    assert!(started.elapsed().as_secs() < 100, "the agent was not killed");
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    let task = &ran.report["tasks"][0];
    assert_eq!(task["run"]["timed_out"], true);
    assert!(task["run"]["error"].as_str().unwrap().contains("stopped after 2 s"));
    assert_eq!(task["total_assertions"], 5, "what was left is scored anyway");
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn the_timeout_is_enforced_on_a_machine_with_no_kill_command() {
    let scratch = Scratch::new("runner-nokill");
    let bin = scratch.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for tool in ["sh", "sleep"] {
        std::os::unix::fs::symlink(on_path(tool), bin.join(tool)).unwrap();
    }
    assert!(!bin.join("kill").exists());
    let mut command = Command::new(env!("CARGO_BIN_EXE_kerf-evals"));
    command
        .args([
            "run",
            "lower-third-title",
            "--agent",
            "sleep 300 & echo $! > \"$KERF_EVAL_DIR/bg.pid\"; wait",
        ])
        .env("PATH", &bin)
        .env("KERF_FFMPEG", on_path("ffmpeg"))
        .env("KERF_FFPROBE", on_path("ffprobe"));
    let started = Instant::now();
    let ran = finish(&scratch, "lower-third-title", command, &["--timeout", "3"]);
    assert!(started.elapsed().as_secs() < 120, "the agent was not stopped");
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    let task = &ran.report["tasks"][0];
    assert_eq!(task["run"]["timed_out"], true, "{}", ran.table);
    let background = pid_file(&ran.dir.join("bg.pid")).expect("the agent started its background job");
    wait_until("the agent's background job to die with its group", 10, || !alive(background));
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn interrupting_kerf_evals_stops_the_agent_its_children_and_kerf_app() {
    let scratch = Scratch::new("runner-sigterm");
    let out = scratch.path().join("run");
    let dir = out.join("lower-third-title");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kerf-evals"))
        .args([
            "run",
            "lower-third-title",
            "--agent",
            "echo $$ > \"$KERF_EVAL_DIR/agent.pid\"; sleep 300 & echo $! > \"$KERF_EVAL_DIR/bg.pid\"; wait",
            "--kerf-app",
        ])
        .arg(kerf_app())
        .arg("--out")
        .arg(&out)
        .env_remove("KERF_EVAL_AGENT")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the agent to start", 120, || {
        pid_file(&dir.join("agent.pid")).is_some() && pid_file(&dir.join("bg.pid")).is_some()
    });
    let (agent, background) = (
        pid_file(&dir.join("agent.pid")).unwrap(),
        pid_file(&dir.join("bg.pid")).unwrap(),
    );
    let dir_text = dir.display().to_string();
    assert!(!processes_mentioning(&dir_text).is_empty(), "kerf-app is up");
    assert!(alive(agent) && alive(background));

    terminate(&child);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(started.elapsed().as_secs() < 60, "kerf-evals did not stop");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(status.code(), Some(130));
    wait_until("the agent and its background job to be gone", 10, || {
        !alive(agent) && !alive(background)
    });
    wait_until("kerf-app to be gone", 10, || processes_mentioning(&dir_text).is_empty());
    let report: Value = serde_json::from_str(&std::fs::read_to_string(out.join("report.json")).unwrap()).unwrap();
    let task = &report["tasks"][0];
    assert_eq!(task["passed"], false);
    assert_eq!(task["run"]["error"], "interrupted");
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn interrupting_kerf_evals_while_it_builds_the_media_leaves_no_ffmpeg_behind() {
    let scratch = Scratch::new("runner-sigterm-build");
    let out = scratch.path().join("run");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kerf-evals"))
        .args(["run", "music-bed", "--agent", "true", "--kerf-app"])
        .arg(kerf_app())
        .arg("--out")
        .arg(&out)
        .env_remove("KERF_EVAL_AGENT")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    for line in lines.by_ref() {
        if line.unwrap().ends_with(": music-bed") {
            break;
        }
    }
    terminate(&child);
    wait_until("kerf-evals to stop", 60, || child.try_wait().unwrap().is_some());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let dir_text = out.display().to_string();
    wait_until("no process to be left", 10, || processes_mentioning(&dir_text).is_empty());
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn files_left_in_a_reused_output_directory_cannot_satisfy_a_check() {
    let scratch = Scratch::new("runner-stale");
    let task_dir = scratch.path().join("run").join("deliver-youtube");
    std::fs::create_dir_all(task_dir.join("out")).unwrap();
    let stale = task_dir.join("out").join("final.mp4");
    let made = Command::new(on_path("ffmpeg"))
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1920x1080:rate=10:duration=30",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=duration=30",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(&stale)
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::write(task_dir.join("agent-stats.json"), r#"{"tool_calls": 99}"#).unwrap();
    let ran = run(&scratch, "deliver-youtube", "true", &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    let task = &ran.report["tasks"][0];
    assert_eq!(task["run"]["tool_calls"], Value::Null, "the old stats file is not read");
    assert!(!stale.exists(), "the old export is gone");
    let export = task["assertions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "export")
        .unwrap();
    assert_eq!(export["ok"], false);
    assert!(export["detail"].as_str().unwrap().contains("was not written"), "{export}");
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn the_agent_gets_the_server_and_the_task_in_its_environment() {
    let scratch = Scratch::new("runner-env");
    let probe = scratch.path().join("env.txt");
    let agent = format!(
        "env | grep '^KERF_EVAL_' | sort > '{}'; cat \"$KERF_EVAL_PROMPT_FILE\" >> '{}'",
        probe.display(),
        probe.display()
    );
    let ran = run(&scratch, "deliver-youtube", &agent, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    let seen = std::fs::read_to_string(&probe).unwrap();
    for name in [
        "KERF_EVAL_TASK=deliver-youtube",
        "KERF_EVAL_URL=http://127.0.0.1:",
        "KERF_EVAL_TOKEN=",
        "KERF_EVAL_MCP_CONFIG=",
        "KERF_EVAL_PROMPT_FILE=",
        "KERF_EVAL_OUT=",
        "KERF_EVAL_STATS=",
        "KERF_EVAL_EVALS=",
    ] {
        assert!(seen.contains(name), "{name} is not in the agent's environment:\n{seen}");
    }
    let out_dir = ran.dir.join("out");
    assert!(
        seen.contains(&format!("{}/final.mp4", out_dir.display())),
        "the prompt names the real output path:\n{seen}"
    );
    assert!(!seen.contains("{out}"));
    let config: Value = serde_json::from_str(&std::fs::read_to_string(ran.dir.join("mcp.json")).unwrap()).unwrap();
    assert_eq!(config["mcpServers"]["kerf"]["type"], "http");
    assert!(config["mcpServers"]["kerf"]["headers"]["Authorization"]
        .as_str()
        .unwrap()
        .starts_with("Bearer "));
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn a_task_marked_review_starts_the_server_holding_the_agents_edits() {
    let scratch = Scratch::new("runner-review");
    let ran = run(&scratch, "review-trim", "true", &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    assert_eq!(ran.report["tasks"][0]["run"]["error"], Value::Null);
    let log = std::fs::read_to_string(ran.dir.join("kerf-app.log")).unwrap();
    assert!(log.contains("review=true"), "{log}");
    let live = run(&scratch, "lower-third-title", "true", &[]);
    let log = std::fs::read_to_string(live.dir.join("kerf-app.log")).unwrap();
    assert!(log.contains("review=false"), "{log}");
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn setup_builds_a_tasks_starting_project_for_trying_by_hand() {
    let scratch = Scratch::new("runner-setup");
    let dir = scratch.path().join("start");
    let out = Command::new(env!("CARGO_BIN_EXE_kerf-evals"))
        .args(["setup", "music-bed", "--out"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let printed = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(printed.contains("project.kerf") && printed.contains("prompt:"), "{printed}");
    for file in ["project.kerf", "media/tutorial.mp4", "media/bed.m4a"] {
        assert!(dir.join(file).is_file(), "{file}");
    }
    let score = Command::new(env!("CARGO_BIN_EXE_kerf-evals"))
        .args(["score", "music-bed", "--project"])
        .arg(dir.join("project.kerf"))
        .output()
        .unwrap();
    assert_eq!(score.status.code(), Some(1), "the untouched project does not pass");
}

#[test]
#[ignore = "needs ffmpeg"]
fn setup_takes_a_relative_output_directory() {
    let scratch = Scratch::new("runner-setup-relative");
    let out = Command::new(env!("CARGO_BIN_EXE_kerf-evals"))
        .args(["setup", "lower-third-title", "--out", "nested/start"])
        .current_dir(scratch.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let printed = String::from_utf8_lossy(&out.stdout).into_owned();
    let project = printed.lines().next().unwrap();
    assert!(
        Path::new(project).is_absolute() && project.ends_with("nested/start/project.kerf"),
        "{printed}"
    );
    assert!(scratch.path().join("nested/start/project.kerf").is_file());
    let notice = String::from_utf8_lossy(&out.stderr);
    assert!(notice.contains("delete it"), "{notice}");
}

#[test]
#[ignore = "needs ffmpeg and a built kerf-app"]
fn without_an_agent_it_runs_the_claude_cli_in_print_mode_against_the_server() {
    let scratch = Scratch::new("runner-default");
    let bin = scratch.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let record = scratch.path().join("claude-call.txt");
    let fake = bin.join("claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{record}'\ncat >> '{record}'\n\
             echo '{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"name\":\"mcp__kerf__list_assets\"}}]}}}}'\n\
             echo '{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"name\":\"a\"}},{{\"type\":\"tool_use\",\"name\":\"b\"}}]}}}}'\n\
             echo '{{\"type\":\"result\",\"num_turns\":3,\"total_cost_usd\":0.25}}'\n",
            record = record.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_kerf-evals"));
    command.args(["run", "lower-third-title"]).env(
        "PATH",
        format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()),
    );
    let ran = finish(&scratch, "lower-third-title", command, &["--max-budget-usd", "1.5"]);
    assert_eq!(ran.code, Some(1), "{}", ran.table);
    let task = &ran.report["tasks"][0];
    assert_eq!(task["run"]["tool_calls"], 3);
    assert_eq!(task["run"]["turns"], 3);
    assert_eq!(task["run"]["cost_usd"], 0.25);

    let call = std::fs::read_to_string(&record).unwrap();
    let lines: Vec<&str> = call.lines().collect();
    for flag in [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--mcp-config",
        "--strict-mcp-config",
        "--permission-mode",
        "--setting-sources",
        "--disable-slash-commands",
        "--max-budget-usd",
    ] {
        assert!(lines.contains(&flag), "no {flag} in {lines:?}");
    }
    let at = lines.iter().position(|l| *l == "--setting-sources").unwrap();
    assert_eq!(lines[at + 1], "", "no settings source is loaded");
    let at = lines.iter().position(|l| *l == "--max-budget-usd").unwrap();
    assert_eq!(lines[at + 1], "1.5");
    assert!(
        !lines.iter().any(|l| l.contains("model")),
        "no model is chosen for the user: {lines:?}"
    );
    let config_at = lines.iter().position(|l| *l == "--mcp-config").unwrap() + 1;
    assert_eq!(Path::new(lines[config_at]), ran.dir.join("mcp.json"));
    let prompt = std::fs::read_to_string(ran.dir.join("prompt.txt")).unwrap();
    assert!(call.ends_with(prompt.trim_end()), "the prompt arrives on stdin:\n{call}");
}

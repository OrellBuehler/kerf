use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use kerf_core::Project;
use serde_json::Value;

use crate::fixture::{self, Media};
use crate::proc::{self, Proc};
use crate::report::{RunStats, TaskReport};
use crate::score::{self, Truth};
use crate::task::{Suite, Task};

pub const DEFAULT_AGENT: &str = "claude -p --output-format stream-json --verbose --no-session-persistence \
    --setting-sources \"\" --disable-slash-commands \
    --mcp-config \"$KERF_EVAL_MCP_CONFIG\" --strict-mcp-config --tools \"\" --allowedTools mcp__kerf \
    --permission-mode dontAsk ${KERF_EVAL_MAX_BUDGET_USD:+--max-budget-usd \"$KERF_EVAL_MAX_BUDGET_USD\"} \
    < \"$KERF_EVAL_PROMPT_FILE\"";

pub const BUDGET_ENV: &str = "KERF_EVAL_MAX_BUDGET_USD";

const READY_TIMEOUT: Duration = Duration::from_secs(120);
const STOP_TIMEOUT: Duration = Duration::from_secs(30);
const WATCH: Duration = Duration::from_millis(100);

const OWN_DIRS: [&str; 5] = ["media", "data", "cache", "out", "agent"];
const OWN_FILES: [&str; 10] = [
    "project.kerf",
    "project.kerf-journal",
    "project.kerf-wal",
    "project.kerf-shm",
    "prompt.txt",
    "mcp.json",
    "agent.out",
    "agent.err",
    "agent-stats.json",
    "kerf-app.log",
];

#[derive(Debug, Clone)]
pub struct Options {
    pub agent: String,
    pub kerf_app: PathBuf,
    pub evals: PathBuf,
    pub out: PathBuf,
    pub timeout: Option<u64>,
    pub max_budget_usd: Option<f64>,
}

struct Server {
    proc: Proc,
    url: String,
}

/// Remove what an earlier attempt left in a task's directory, so nothing stale can satisfy a check.
pub fn clean(dir: &Path) -> Result<()> {
    let gone = |result: std::io::Result<()>| match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    for name in OWN_DIRS {
        gone(std::fs::remove_dir_all(dir.join(name))).with_context(|| format!("cannot clear {name}/ in {}", dir.display()))?;
    }
    for name in OWN_FILES {
        gone(std::fs::remove_file(dir.join(name))).with_context(|| format!("cannot clear {name} in {}", dir.display()))?;
    }
    Ok(())
}

pub fn default_kerf_app() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("KERF_APP") {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe()?;
    let name = if cfg!(windows) { "kerf-app.exe" } else { "kerf-app" };
    let sibling = exe.with_file_name(name);
    if sibling.is_file() {
        Ok(sibling)
    } else {
        bail!(
            "no kerf-app beside {}: build it with `cargo build -p kerf-app --no-default-features` (same profile), or name it with --kerf-app / KERF_APP",
            exe.display()
        )
    }
}

fn token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

fn start_server(opts: &Options, dir: &Path, token: &str, review: bool) -> Result<Server> {
    let log_path = dir.join("kerf-app.log");
    let mut command = Command::new(&opts.kerf_app);
    command
        .args(["--headless", "--mcp-addr", "127.0.0.1:0", "--data-dir"])
        .arg(dir.join("data"))
        .arg("--cache-dir")
        .arg(dir.join("cache"))
        .arg("--project")
        .arg(dir.join("project.kerf"));
    if review {
        command.arg("--review");
    }
    command
        .env("KERF_MCP_TOKEN", token)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("KERF_MCP_ADDR")
        .env_remove("KERF_WORKSPACE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(&log_path)?);
    let mut proc = Proc::spawn(&mut command).with_context(|| format!("cannot start {}", opts.kerf_app.display()))?;
    let stdout = proc.stdout().context("no stdout")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let mut server = Server {
        proc,
        url: String::new(),
    };
    let deadline = Instant::now() + READY_TIMEOUT;
    let line = loop {
        match rx.recv_timeout(WATCH) {
            Ok(line) => break line,
            Err(RecvTimeoutError::Timeout) => {
                if proc::interrupted() {
                    bail!("interrupted");
                }
                if Instant::now() >= deadline {
                    bail!(
                        "kerf-app printed no ready line in {READY_TIMEOUT:?}; see {}",
                        log_path.display()
                    );
                }
            }
            Err(RecvTimeoutError::Disconnected) => bail!("kerf-app closed its output; see {}", log_path.display()),
        }
    };
    let ready: Value = serde_json::from_str(line.trim()).with_context(|| {
        format!(
            "kerf-app's first line is not its ready line: {line:?}; see {}",
            log_path.display()
        )
    })?;
    server.url = ready["url"].as_str().context("the ready line has no url")?.to_string();
    if ready["agent_review"].as_bool() != Some(review) {
        bail!("kerf-app started with agent_review {}, want {review}", ready["agent_review"]);
    }
    Ok(server)
}

fn stop_server(server: &mut Server) -> Option<String> {
    if server.proc.stop(STOP_TIMEOUT) {
        None
    } else {
        Some(format!("kerf-app did not stop in {STOP_TIMEOUT:?} and was killed"))
    }
}

struct Agent {
    exit: Option<i32>,
    timed_out: bool,
    server_died: Option<String>,
    interrupted: bool,
}

impl Agent {
    fn ended(exit: Option<i32>) -> Self {
        Self {
            exit,
            timed_out: false,
            server_died: None,
            interrupted: false,
        }
    }
}

fn run_agent(opts: &Options, task: &Task, dir: &Path, server: &mut Server, token: &str) -> Result<Agent> {
    let work = dir.join("agent");
    std::fs::create_dir_all(&work)?;
    let out = dir.join("out");
    std::fs::create_dir_all(&out)?;
    let prompt_file = dir.join("prompt.txt");
    std::fs::write(&prompt_file, task.prompt_for(&out))?;
    let mcp_config = dir.join("mcp.json");
    let config = serde_json::json!({
        "mcpServers": { "kerf": { "type": "http", "url": server.url, "headers": { "Authorization": format!("Bearer {token}") } } }
    });
    std::fs::write(&mcp_config, serde_json::to_string_pretty(&config)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&mcp_config, std::fs::Permissions::from_mode(0o600))?;
    }
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(&opts.agent)
        .current_dir(&work)
        .env("KERF_EVAL_TASK", &task.id)
        .env("KERF_EVAL_EVALS", &opts.evals)
        .env("KERF_EVAL_URL", &server.url)
        .env("KERF_EVAL_TOKEN", token)
        .env("KERF_EVAL_MCP_CONFIG", &mcp_config)
        .env("KERF_EVAL_PROMPT_FILE", &prompt_file)
        .env("KERF_EVAL_DIR", dir)
        .env("KERF_EVAL_OUT", &out)
        .env("KERF_EVAL_STATS", dir.join("agent-stats.json"))
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(dir.join("agent.out"))?)
        .stderr(std::fs::File::create(dir.join("agent.err"))?);
    if let Some(budget) = opts.max_budget_usd {
        command.env(BUDGET_ENV, budget.to_string());
    }
    let mut agent = Proc::spawn(&mut command).context("cannot start the agent command (it runs with `sh -c`)")?;
    let timeout = Duration::from_secs(opts.timeout.unwrap_or(task.timeout_secs));
    let started = Instant::now();
    loop {
        if let Some(status) = agent.poll()? {
            return Ok(Agent::ended(status.code()));
        }
        if proc::interrupted() {
            agent.kill();
            return Ok(Agent {
                interrupted: true,
                ..Agent::ended(None)
            });
        }
        if let Ok(Some(status)) = server.proc.poll() {
            agent.kill();
            return Ok(Agent {
                server_died: Some(format!(
                    "kerf-app exited early ({status}); see {}",
                    dir.join("kerf-app.log").display()
                )),
                ..Agent::ended(None)
            });
        }
        if started.elapsed() > timeout {
            agent.kill();
            return Ok(Agent {
                timed_out: true,
                ..Agent::ended(None)
            });
        }
        std::thread::sleep(WATCH);
    }
}

pub fn agent_stats(stdout: &str, stats_file: Option<&str>) -> (Option<u64>, Option<u64>, Option<f64>) {
    if let Some(Ok(stats)) = stats_file.map(serde_json::from_str::<Value>) {
        let tools = stats["tool_calls"].as_u64();
        let turns = stats["turns"].as_u64();
        let cost = stats["cost_usd"].as_f64();
        if tools.is_some() || turns.is_some() || cost.is_some() {
            return (tools, turns, cost);
        }
    }
    let (mut tools, mut turns, mut cost) = (None, None, None);
    for event in stdout.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        match event["type"].as_str() {
            Some("assistant") => {
                let used = event["message"]["content"]
                    .as_array()
                    .map_or(0, |items| items.iter().filter(|i| i["type"] == "tool_use").count() as u64);
                *tools.get_or_insert(0) += used;
            }
            Some("result") => {
                turns = event["num_turns"].as_u64().or(turns);
                cost = event["total_cost_usd"].as_f64().or(cost);
            }
            _ => {}
        }
    }
    (tools, turns, cost)
}

pub fn run_task(suite: &Suite, task: &Task, opts: &Options) -> TaskReport {
    let mut stats = RunStats::default();
    let dir = opts.out.join(&task.id);
    match attempt(suite, task, opts, &dir, &mut stats) {
        Ok(report) => report,
        Err(e) => {
            stats.error = Some(format!("{e:#}"));
            TaskReport::failed(&task.id, &task.title, stats)
        }
    }
}

fn attempt(suite: &Suite, task: &Task, opts: &Options, dir: &Path, stats: &mut RunStats) -> Result<TaskReport> {
    clean(dir)?;
    std::fs::create_dir_all(dir.join("data"))?;
    let fixtures = suite.fixtures_of(task);
    let (project, project_path) =
        fixture::build(&fixtures, &task.timeline, dir, Media::Generate).context("building the fixture")?;
    project.close();
    std::fs::write(
        dir.join("data").join("settings.json"),
        r#"{"auto_analysis":{"transcript":false}}"#,
    )?;

    let token = token();
    let mut server = start_server(opts, dir, &token, task.review)?;
    let started = Instant::now();
    let agent = run_agent(opts, task, dir, &mut server, &token);
    stats.wall_secs = Some(started.elapsed().as_secs_f64());
    let stopped = stop_server(&mut server);
    drop(server);
    let agent = agent?;
    if agent.interrupted {
        bail!("interrupted");
    }
    stats.agent_exit = agent.exit;
    stats.timed_out = agent.timed_out;
    let stdout = std::fs::read_to_string(dir.join("agent.out")).unwrap_or_default();
    let file = std::fs::read_to_string(dir.join("agent-stats.json")).ok();
    (stats.tool_calls, stats.turns, stats.cost_usd) = agent_stats(&stdout, file.as_deref());
    if let Some(why) = agent.server_died.or(stopped) {
        stats.error = Some(why);
    }
    if agent.timed_out {
        stats
            .error
            .get_or_insert_with(|| format!("the agent was stopped after {} s", opts.timeout.unwrap_or(task.timeout_secs)));
    }

    let mut project = Project::open(&project_path).context("opening the resulting project")?;
    let scored = score::score_task(&mut project, task, &Truth::of(&fixtures), &dir.join("out"))?;
    project.close();
    Ok(TaskReport::new(
        &task.id,
        &task.title,
        scored.outcomes,
        scored.facts,
        std::mem::take(stats),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STREAM: &str = r#"{"type":"system","subtype":"init"}
{"type":"assistant","message":{"content":[{"type":"text","text":"on it"},{"type":"tool_use","name":"mcp__kerf__get_editing_guide","input":{}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","content":"..."}]}}
{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__kerf__cut_clip","input":{}},{"type":"tool_use","name":"mcp__kerf__review_cut","input":{}}]}}
not json at all
{"type":"result","subtype":"success","num_turns":4,"total_cost_usd":0.5}
"#;

    #[test]
    fn tool_calls_turns_and_cost_come_out_of_a_stream_json_transcript() {
        assert_eq!(agent_stats(STREAM, None), (Some(3), Some(4), Some(0.5)));
    }

    #[test]
    fn a_transcript_with_no_events_has_no_numbers() {
        assert_eq!(agent_stats("", None), (None, None, None));
        assert_eq!(agent_stats("plain text from some other agent\n", None), (None, None, None));
    }

    #[test]
    fn a_transcript_without_a_result_still_counts_the_calls_it_has() {
        let cut = STREAM.lines().take(3).collect::<Vec<_>>().join("\n");
        assert_eq!(agent_stats(&cut, None), (Some(1), None, None));
    }

    #[test]
    fn a_stats_file_written_by_the_agent_wins_over_its_transcript() {
        let file = r#"{"tool_calls": 17, "turns": 6, "cost_usd": 1.25}"#;
        assert_eq!(agent_stats(STREAM, Some(file)), (Some(17), Some(6), Some(1.25)));
        assert_eq!(agent_stats("", Some(r#"{"tool_calls": 2}"#)), (Some(2), None, None));
    }

    #[test]
    fn a_stats_file_that_says_nothing_usable_falls_back_to_the_transcript() {
        assert_eq!(agent_stats(STREAM, Some("{}")), (Some(3), Some(4), Some(0.5)));
        assert_eq!(agent_stats(STREAM, Some("garbage")), (Some(3), Some(4), Some(0.5)));
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kerf-evals-run-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn clearing_a_task_directory_removes_what_an_attempt_makes_and_nothing_else() {
        let dir = scratch();
        for dir_name in ["media", "data", "cache", "out", "agent", "notes"] {
            std::fs::create_dir_all(dir.join(dir_name)).unwrap();
            std::fs::write(dir.join(dir_name).join("file"), "x").unwrap();
        }
        for file in OWN_FILES.iter().chain(&["keep.txt"]) {
            std::fs::write(dir.join(file), "x").unwrap();
        }
        clean(&dir).unwrap();
        for name in OWN_DIRS.iter().chain(&OWN_FILES) {
            assert!(!dir.join(name).exists(), "{name} is left");
        }
        assert!(dir.join("keep.txt").is_file() && dir.join("notes/file").is_file());
        clean(&dir).unwrap();
        clean(&dir.join("never-made")).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    fn default_agent_arguments(budget: Option<&str>) -> Vec<String> {
        let echo = DEFAULT_AGENT.replacen("claude", "printf '%s\\n'", 1);
        let mut command = Command::new("sh");
        command
            .args(["-c", &echo])
            .env("KERF_EVAL_MCP_CONFIG", "/x/mcp.json")
            .env("KERF_EVAL_PROMPT_FILE", "/dev/null")
            .env_remove(BUDGET_ENV);
        if let Some(budget) = budget {
            command.env(BUDGET_ENV, budget);
        }
        let out = command.output().unwrap();
        String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect()
    }

    #[cfg(unix)]
    #[test]
    fn the_default_agent_ignores_the_operators_settings_and_takes_a_budget_when_given_one() {
        let plain = default_agent_arguments(None);
        let at = plain
            .iter()
            .position(|a| a == "--setting-sources")
            .expect("settings are not inherited");
        assert_eq!(plain[at + 1], "", "no settings source at all");
        assert!(plain.iter().any(|a| a == "--disable-slash-commands"));
        assert!(plain.iter().any(|a| a == "--strict-mcp-config"));
        let at = plain.iter().position(|a| a == "--mcp-config").unwrap();
        assert_eq!(plain[at + 1], "/x/mcp.json");
        assert!(!plain.iter().any(|a| a.contains("budget")), "{plain:?}");

        let capped = default_agent_arguments(Some("2.5"));
        let at = capped
            .iter()
            .position(|a| a == "--max-budget-usd")
            .expect("the budget is passed on");
        assert_eq!(capped[at + 1], "2.5");
        assert_eq!(capped.len(), plain.len() + 2);
    }

    #[test]
    fn tokens_are_long_and_distinct() {
        let (a, b) = (token(), token());
        assert!(a.len() >= 32 && a != b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }
}

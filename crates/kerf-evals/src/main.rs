use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use kerf_core::Project;
use kerf_evals::fixture::{self, Media};
use kerf_evals::proc;
use kerf_evals::report::{Report, RunStats, TaskReport};
use kerf_evals::run::{self, Options};
use kerf_evals::score::{self, Truth};
use kerf_evals::task::Suite;

const USAGE: &str = "\
kerf-evals [--evals DIR] COMMAND

Fixed editing tasks, run against Kerf's headless MCP server and scored on the resulting project.

  list                            the tasks and what each is scored on
  setup TASK [--out DIR]          build a task's starting project (media and .kerf) in DIR
  score TASK --project FILE       score a project as it is now, without running an agent
        [--out DIR] [--json FILE]   --out is where the task's export assertions look (default: beside the project)
  run [TASK...]                   run each task (default: all) with an agent and score it
        [--agent CMD]               the agent command, run with `sh -c` (default: KERF_EVAL_AGENT, else the claude CLI)
        [--kerf-app PATH]           the kerf-app binary (default: KERF_APP, else the one beside this binary)
        [--out DIR]                 where each task's directory goes (default: a new directory under the repository's
                                    target/, else the system temp dir); a task's earlier files in it are cleared
        [--json FILE]               write the report here (default: DIR/report.json)
        [--timeout SECS]            stop an agent after this long (default: the task's own)
        [--max-budget-usd AMOUNT]   with the default agent, stop it after spending this much (KERF_EVAL_MAX_BUDGET_USD)

--evals DIR (or KERF_EVALS_DIR) is the directory with tasks/ and fixtures/ (default: the repository's evals/).
Exit code: 0 when everything passed, 1 when a task failed, 2 on a usage error, 130 when interrupted.";

fn say(text: &str) {
    let _ = write!(std::io::stdout().lock(), "{text}");
}

fn complain(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

struct Cli {
    evals: Option<PathBuf>,
    command: String,
    tasks: Vec<String>,
    out: Option<PathBuf>,
    project: Option<PathBuf>,
    json: Option<PathBuf>,
    agent: Option<String>,
    kerf_app: Option<PathBuf>,
    timeout: Option<u64>,
    max_budget_usd: Option<f64>,
}

fn parse(args: Vec<String>) -> Result<Option<Cli>> {
    let mut cli = Cli {
        evals: None,
        command: String::new(),
        tasks: Vec::new(),
        out: None,
        project: None,
        json: None,
        agent: None,
        kerf_app: None,
        timeout: None,
        max_budget_usd: None,
    };
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        let mut value = |flag: &str| rest.next().with_context(|| format!("{flag} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--evals" => cli.evals = Some(value("--evals")?.into()),
            "--out" => cli.out = Some(value("--out")?.into()),
            "--project" => cli.project = Some(value("--project")?.into()),
            "--json" => cli.json = Some(value("--json")?.into()),
            "--agent" => cli.agent = Some(value("--agent")?),
            "--kerf-app" => cli.kerf_app = Some(value("--kerf-app")?.into()),
            "--timeout" => {
                let text = value("--timeout")?;
                cli.timeout = Some(
                    text.parse()
                        .ok()
                        .filter(|s| *s > 0)
                        .with_context(|| format!("--timeout takes seconds, not {text:?}"))?,
                );
            }
            "--max-budget-usd" => {
                let text = value("--max-budget-usd")?;
                cli.max_budget_usd = Some(
                    text.parse()
                        .ok()
                        .filter(|v: &f64| v.is_finite() && *v > 0.0)
                        .with_context(|| format!("--max-budget-usd takes dollars, not {text:?}"))?,
                );
            }
            flag if flag.starts_with("--") => bail!("unknown option {flag}"),
            _ if cli.command.is_empty() => cli.command = arg,
            _ => cli.tasks.push(arg),
        }
    }
    if cli.command.is_empty() {
        return Ok(None);
    }
    Ok(Some(cli))
}

fn evals_dir(cli: &Cli) -> PathBuf {
    cli.evals
        .clone()
        .or_else(|| std::env::var_os("KERF_EVALS_DIR").map(PathBuf::from))
        .unwrap_or_else(|| {
            let built = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals");
            if built.is_dir() {
                built
            } else {
                PathBuf::from("evals")
            }
        })
}

fn fresh_out() -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    if target.is_dir() {
        target.join("kerf-evals").join(stamp)
    } else {
        std::env::temp_dir().join(format!("kerf-evals-{stamp}"))
    }
}

fn writable(path: &Path) -> Result<()> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map(drop)
        .with_context(|| format!("cannot write the report to {}", path.display()))
}

fn one_task<'a>(suite: &'a Suite, cli: &Cli) -> Result<&'a kerf_evals::task::Task> {
    match suite.select(&cli.tasks)?.as_slice() {
        [only] if cli.tasks.len() == 1 => Ok(only),
        _ => bail!("{} takes exactly one task", cli.command),
    }
}

fn go(cli: Cli) -> Result<bool> {
    let suite = Suite::load(&evals_dir(&cli))?;
    match cli.command.as_str() {
        "list" => {
            for task in &suite.tasks {
                let kinds: Vec<&str> = task.assertions.iter().map(|a| a.kind()).collect();
                say(&format!(
                    "{}  {}\n    fixture {}{}; scored on: {}\n",
                    task.id,
                    task.title,
                    task.fixture.ids().join(" + "),
                    if task.review { ", review on" } else { "" },
                    kinds.join(", ")
                ));
            }
            Ok(true)
        }
        "setup" => {
            let task = one_task(&suite, &cli)?;
            let dir = cli.out.clone().unwrap_or_else(|| fresh_out().join(&task.id));
            std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
            let dir = dir.canonicalize()?;
            if dir.join("project.kerf").exists() {
                run::clean(&dir)?;
            }
            let (project, path) = fixture::build(&suite.fixtures_of(task), &task.timeline, &dir, Media::Generate)?;
            project.close();
            complain(&format!(
                "kerf-evals: the generated media and project are in {}; delete it when you are done",
                dir.display()
            ));
            say(&format!(
                "{}\nprompt: {}\n",
                path.display(),
                task.prompt_for(&dir.join("out")).replace('\n', " ")
            ));
            Ok(true)
        }
        "score" => {
            let task = one_task(&suite, &cli)?;
            let path = cli.project.clone().context("score needs --project FILE")?;
            let out = cli
                .out
                .clone()
                .unwrap_or_else(|| path.parent().map(|p| p.join("out")).unwrap_or_default());
            if !path.is_file() {
                bail!("no project at {}", path.display());
            }
            if let Some(json) = &cli.json {
                writable(json)?;
            }
            let mut project = Project::open(&path).with_context(|| format!("cannot open {}", path.display()))?;
            let truth = Truth::of(&suite.fixtures_of(task));
            let scored = score::score_task(&mut project, task, &truth, &out)?;
            project.close();
            let report = Report::new(
                None,
                chrono::Utc::now().to_rfc3339(),
                vec![TaskReport::new(
                    &task.id,
                    &task.title,
                    scored.outcomes,
                    scored.facts,
                    RunStats::default(),
                )],
            );
            finish(&report, cli.json.as_deref())?;
            Ok(report.all_passed())
        }
        "run" => {
            let tasks = suite.select(&cli.tasks)?;
            let agent = cli
                .agent
                .clone()
                .or_else(|| std::env::var("KERF_EVAL_AGENT").ok().filter(|a| !a.trim().is_empty()))
                .unwrap_or_else(|| run::DEFAULT_AGENT.to_string());
            let out = cli.out.clone().unwrap_or_else(fresh_out);
            std::fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
            let out = out.canonicalize()?;
            let json = cli.json.clone().unwrap_or_else(|| out.join("report.json"));
            let evals = evals_dir(&cli);
            let opts = Options {
                agent: agent.clone(),
                kerf_app: match &cli.kerf_app {
                    Some(path) => path.clone(),
                    None => run::default_kerf_app()?,
                },
                evals: evals
                    .canonicalize()
                    .with_context(|| format!("cannot read {}", evals.display()))?,
                out: out.clone(),
                timeout: cli.timeout,
                max_budget_usd: cli.max_budget_usd,
            };
            writable(&json)?;
            complain(&format!(
                "kerf-evals: running {} tasks in {} (the generated media and logs stay there; delete it when you are done)",
                tasks.len(),
                out.display()
            ));
            let started_at = chrono::Utc::now().to_rfc3339();
            let mut reports = Vec::new();
            for task in tasks {
                if proc::interrupted() {
                    break;
                }
                complain(&format!("kerf-evals: {}", task.id));
                reports.push(run::run_task(&suite, task, &opts));
            }
            let report = Report::new(Some(agent), started_at, reports);
            finish(&report, Some(&json))?;
            Ok(report.all_passed())
        }
        other => bail!("no command `{other}`\n\n{USAGE}"),
    }
}

fn finish(report: &Report, json: Option<&Path>) -> Result<()> {
    say(&report.table());
    if let Some(path) = json {
        std::fs::write(path, serde_json::to_string_pretty(report)?)
            .with_context(|| format!("cannot write {}", path.display()))?;
        complain(&format!("kerf-evals: report written to {}", path.display()));
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = match parse(std::env::args().skip(1).collect()) {
        Ok(Some(cli)) => cli,
        Ok(None) => {
            say(&format!("{USAGE}\n"));
            return ExitCode::from(2);
        }
        Err(e) => {
            complain(&format!("kerf-evals: {e:#}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    proc::catch_signals();
    let result = go(cli);
    if proc::interrupted() {
        complain("kerf-evals: interrupted");
        return ExitCode::from(130);
    }
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            complain(&format!("kerf-evals: {e:#}"));
            ExitCode::from(2)
        }
    }
}

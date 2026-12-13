use serde::Serialize;
use serde_json::Value;

use crate::score::Outcome;

pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Default, Serialize)]
pub struct RunStats {
    pub wall_secs: Option<f64>,
    pub agent_exit: Option<i32>,
    pub timed_out: bool,
    pub tool_calls: Option<u64>,
    pub turns: Option<u64>,
    pub cost_usd: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskReport {
    pub id: String,
    pub title: String,
    pub passed: bool,
    pub passed_assertions: usize,
    pub total_assertions: usize,
    pub assertions: Vec<Outcome>,
    pub facts: Value,
    pub run: RunStats,
}

impl TaskReport {
    pub fn new(id: &str, title: &str, assertions: Vec<Outcome>, facts: Value, run: RunStats) -> Self {
        let passed_assertions = assertions.iter().filter(|o| o.ok).count();
        Self {
            id: id.to_string(),
            title: title.to_string(),
            passed: run.error.is_none() && passed_assertions == assertions.len(),
            passed_assertions,
            total_assertions: assertions.len(),
            assertions,
            facts,
            run,
        }
    }

    pub fn failed(id: &str, title: &str, run: RunStats) -> Self {
        Self {
            id: id.to_string(),
            title: title.to_string(),
            passed: false,
            passed_assertions: 0,
            total_assertions: 0,
            assertions: Vec::new(),
            facts: Value::Null,
            run,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub tasks: usize,
    pub passed: usize,
    pub assertions: usize,
    pub passed_assertions: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: u32,
    pub kerf_version: &'static str,
    pub started_at: String,
    pub agent: Option<String>,
    pub tasks: Vec<TaskReport>,
    pub summary: Summary,
}

impl Report {
    pub fn new(agent: Option<String>, started_at: String, tasks: Vec<TaskReport>) -> Self {
        let summary = Summary {
            tasks: tasks.len(),
            passed: tasks.iter().filter(|t| t.passed).count(),
            assertions: tasks.iter().map(|t| t.total_assertions).sum(),
            passed_assertions: tasks.iter().map(|t| t.passed_assertions).sum(),
        };
        Self {
            schema: SCHEMA,
            kerf_version: env!("CARGO_PKG_VERSION"),
            started_at,
            agent: agent.map(|a| redact(&a)),
            tasks,
            summary,
        }
    }

    pub fn all_passed(&self) -> bool {
        self.summary.passed == self.summary.tasks
    }

    pub fn table(&self) -> String {
        let width = self.tasks.iter().map(|t| t.id.len()).max().unwrap_or(4).max(4);
        let mut out = format!("{:<width$}  result  checks  tools  time\n", "task");
        for task in &self.tasks {
            let tools = task.run.tool_calls.map_or("-".to_string(), |n| n.to_string());
            let time = task.run.wall_secs.map_or("-".to_string(), format_secs);
            out.push_str(&format!(
                "{:<width$}  {:<6}  {:<7} {:<6} {}\n",
                task.id,
                if task.passed { "pass" } else { "FAIL" },
                format!("{}/{}", task.passed_assertions, task.total_assertions),
                tools,
                time
            ));
            if let Some(error) = &task.run.error {
                out.push_str(&format!("    error: {error}\n"));
            }
            if let Some(code) = task.run.agent_exit.filter(|c| *c != 0) {
                out.push_str(&format!("    note: the agent exited with status {code}\n"));
            }
            let held: Vec<&str> = task.assertions.iter().filter(|o| o.ok).map(|o| o.kind).collect();
            if !held.is_empty() {
                out.push_str(&format!("    pass  {}\n", held.join(", ")));
            }
            for outcome in task.assertions.iter().filter(|o| !o.ok) {
                out.push_str(&format!("    fail  {}: {}\n", outcome.kind, outcome.detail));
            }
        }
        out.push_str(&format!(
            "\n{}/{} tasks passed, {}/{} checks\n",
            self.summary.passed, self.summary.tasks, self.summary.passed_assertions, self.summary.assertions
        ));
        out
    }
}

const SECRET_NAMES: [&str; 5] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"];
const SECRET_PREFIXES: [&str; 3] = ["sk-", "ghp_", "github_pat_"];
const QUOTES: [char; 2] = ['"', '\''];

fn secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && SECRET_NAMES.iter().any(|s| upper.contains(s))
}

fn secret_value(value: &str) -> bool {
    SECRET_PREFIXES.iter().any(|p| value.starts_with(p))
}

/// The agent command with what looks like a secret blanked: `NAME=value` for a name with KEY, TOKEN, SECRET or
/// PASSWORD in it, the word after `Bearer` or after a flag named like that, and words that start like an API key.
/// Best effort: a command that carries a secret should read it from the environment instead.
pub fn redact(command: &str) -> String {
    let mut parts: Vec<(&str, bool)> = Vec::new();
    let mut from = 0;
    for (at, c) in command.char_indices() {
        let space = c.is_whitespace();
        if at > from && space != command[from..].chars().next().is_some_and(char::is_whitespace) {
            parts.push((&command[from..at], !space));
            from = at;
        }
    }
    if from < command.len() {
        parts.push((
            &command[from..],
            command[from..].chars().next().is_some_and(char::is_whitespace),
        ));
    }
    let mut out = String::new();
    let mut hide_next = false;
    let mut i = 0;
    while i < parts.len() {
        let (text, space) = parts[i];
        i += 1;
        if space {
            out.push_str(text);
            continue;
        }
        let bare = text.trim_matches(QUOTES);
        if std::mem::take(&mut hide_next) && !bare.starts_with('$') {
            out.push_str("***");
            continue;
        }
        if bare.eq_ignore_ascii_case("bearer") {
            hide_next = true;
        } else if let Some((name, value)) = text.split_once('=') {
            if secret_name(name.trim_start_matches(QUOTES)) || secret_value(value.trim_start_matches(QUOTES)) {
                out.push_str(name);
                out.push_str("=***");
                if let Some(quote) = value.chars().next().filter(|c| QUOTES.contains(c)) {
                    if !value[1..].contains(quote) {
                        while i < parts.len() {
                            let closes = parts[i].0.contains(quote);
                            i += 1;
                            if closes {
                                break;
                            }
                        }
                    }
                }
                continue;
            }
        } else if secret_value(bare) {
            out.push_str("***");
            continue;
        } else if text.starts_with('-') && secret_name(text.trim_start_matches('-')) {
            hide_next = true;
        }
        out.push_str(text);
    }
    out
}

pub fn format_secs(secs: f64) -> String {
    let whole = secs.round() as u64;
    if whole >= 60 {
        format!("{}m{:02}s", whole / 60, whole % 60)
    } else {
        format!("{secs:.1}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::Assertion;
    use serde_json::json;

    fn outcome(kind: &'static str, ok: bool, detail: &str) -> Outcome {
        Outcome {
            kind,
            ok,
            detail: detail.to_string(),
            spec: Assertion::Staged { open: true },
        }
    }

    fn run(wall: f64, tools: Option<u64>) -> RunStats {
        RunStats {
            wall_secs: Some(wall),
            tool_calls: tools,
            ..RunStats::default()
        }
    }

    fn mixed() -> Report {
        let passed = TaskReport::new(
            "alpha",
            "Alpha",
            vec![outcome("duration", true, "46s")],
            json!({}),
            run(12.34, Some(9)),
        );
        let failed = TaskReport::new(
            "bravo-task",
            "Bravo",
            vec![
                outcome("gaps", true, "0 gaps"),
                outcome("review", false, "2 warnings, want at most 0"),
            ],
            json!({ "duration": 3.0 }),
            run(125.0, None),
        );
        Report::new(
            Some("my agent".to_string()),
            "2026-01-01T00:00:00Z".to_string(),
            vec![passed, failed],
        )
    }

    #[test]
    fn a_task_passes_only_when_every_assertion_does_and_nothing_went_wrong() {
        let all = TaskReport::new(
            "t",
            "T",
            vec![outcome("a", true, ""), outcome("b", true, "")],
            Value::Null,
            RunStats::default(),
        );
        assert!(all.passed && all.passed_assertions == 2 && all.total_assertions == 2);
        let one_short = TaskReport::new(
            "t",
            "T",
            vec![outcome("a", true, ""), outcome("b", false, "")],
            Value::Null,
            RunStats::default(),
        );
        assert!(!one_short.passed && one_short.passed_assertions == 1);
        let timed_out = RunStats {
            error: Some("the agent was stopped".to_string()),
            ..RunStats::default()
        };
        assert!(!TaskReport::new("t", "T", vec![outcome("a", true, "")], Value::Null, timed_out.clone()).passed);
        let broken = TaskReport::failed("t", "T", timed_out);
        assert!(!broken.passed && broken.total_assertions == 0);
    }

    #[test]
    fn the_summary_counts_tasks_and_checks() {
        let report = mixed();
        assert_eq!((report.summary.tasks, report.summary.passed), (2, 1));
        assert_eq!((report.summary.assertions, report.summary.passed_assertions), (3, 2));
        assert!(!report.all_passed());
        assert!(Report::new(None, String::new(), vec![]).all_passed());
    }

    #[test]
    fn the_table_lists_each_task_names_what_held_and_explains_what_failed() {
        let table = mixed().table();
        let lines: Vec<&str> = table.lines().collect();
        assert!(
            lines[0].starts_with("task") && lines[0].contains("result") && lines[0].contains("tools"),
            "{table}"
        );
        assert!(
            lines[1].starts_with("alpha") && lines[1].contains("pass") && lines[1].contains("1/1") && lines[1].contains("12.3s"),
            "{table}"
        );
        assert!(lines[1].contains(" 9 "), "{table}");
        assert_eq!(lines[2].trim(), "pass  duration", "{table}");
        assert!(
            lines[3].starts_with("bravo-task")
                && lines[3].contains("FAIL")
                && lines[3].contains("1/2")
                && lines[3].contains("2m05s"),
            "{table}"
        );
        assert_eq!(lines[4].trim(), "pass  gaps", "{table}");
        assert_eq!(lines[5].trim(), "fail  review: 2 warnings, want at most 0", "{table}");
        assert!(!table.contains("0 gaps"), "only a failure is explained");
        assert!(table.contains("1/2 tasks passed, 2/3 checks"), "{table}");
    }

    #[test]
    fn the_table_says_when_the_run_itself_went_wrong() {
        let stats = RunStats {
            error: Some("kerf-app exited early".to_string()),
            agent_exit: Some(3),
            ..RunStats::default()
        };
        let report = Report::new(None, String::new(), vec![TaskReport::failed("t", "T", stats)]);
        let table = report.table();
        assert!(
            table.contains("error: kerf-app exited early") && table.contains("status 3"),
            "{table}"
        );
    }

    #[test]
    fn the_report_is_json_a_script_can_read() {
        let value = serde_json::to_value(mixed()).unwrap();
        assert_eq!(value["schema"], 1);
        assert_eq!(value["agent"], "my agent");
        assert_eq!(value["summary"]["passed"], 1);
        assert_eq!(value["tasks"][1]["assertions"][1]["kind"], "review");
        assert_eq!(value["tasks"][1]["assertions"][1]["ok"], false);
        assert_eq!(value["tasks"][1]["assertions"][1]["spec"]["kind"], "staged");
        assert_eq!(value["tasks"][0]["run"]["tool_calls"], 9);
        assert_eq!(value["tasks"][1]["run"]["tool_calls"], Value::Null);
        assert!(value["kerf_version"].as_str().is_some_and(|v| !v.is_empty()));
    }

    #[test]
    fn the_agent_command_is_written_to_the_report_without_its_secrets() {
        let cases = [
            ("ANTHROPIC_API_KEY=sk-ant-123 claude -p", "ANTHROPIC_API_KEY=*** claude -p"),
            ("MY_TOKEN=\"two words\" run --fast", "MY_TOKEN=*** run --fast"),
            ("run --api-key abc123 --fast", "run --api-key *** --fast"),
            ("run --password=hunter2", "run --password=***"),
            (
                "curl -H 'Authorization: Bearer abc.def' x",
                "curl -H 'Authorization: Bearer *** x",
            ),
            ("call sk-live-999 now", "call *** now"),
            ("sh -c 'SECRET=abc curl x'", "sh -c 'SECRET=*** curl x'"),
            ("a  b\tc", "a  b\tc"),
        ];
        for (input, want) in cases {
            assert_eq!(redact(input), want, "{input}");
        }
        let kept = [
            "claude -p --mcp-config \"$KERF_EVAL_MCP_CONFIG\" --max-budget-usd 2",
            "curl -H \"Authorization: Bearer $KERF_EVAL_TOKEN\" x",
            "FOO=bar run",
        ];
        for input in kept {
            assert_eq!(redact(input), input);
        }
        assert_eq!(redact(crate::run::DEFAULT_AGENT), crate::run::DEFAULT_AGENT);
        let report = Report::new(Some("K_API_KEY=abc run".to_string()), String::new(), vec![]);
        assert_eq!(report.agent.as_deref(), Some("K_API_KEY=*** run"));
    }

    #[test]
    fn seconds_read_as_minutes_past_a_minute() {
        assert_eq!(format_secs(0.04), "0.0s");
        assert_eq!(format_secs(59.2), "59.2s");
        assert_eq!(format_secs(60.0), "1m00s");
        assert_eq!(format_secs(754.0), "12m34s");
    }
}

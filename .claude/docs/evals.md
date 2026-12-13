# Agent evaluations (`crates/kerf-evals`, `evals/`)

Fixed editing tasks an agent does through the embedded MCP server, scored by reading the `.kerf` it leaves
behind. No model judges anything: every check is a number from kerf-core (`review_cut`, `platform::check`,
`Timeline` math, `cut_transcript`, `probe_asset`, the loudness analyzer). Agent runs are local and manual
(they cost money and are not deterministic); everything else is a normal `cargo test`.

## Layout

- `evals/tasks/<id>.json` one task each; `evals/fixtures/<id>.json` the media a task starts from; the file stem
  is the id (`[a-z0-9-]+`) and `Suite::load` refuses a mismatch. `evals/stub-agent.sh` is a stand-in agent.
- `crates/kerf-evals`: `task.rs` (task + assertion types, validation, `Suite`), `fixture.rs` (media + seeded
  analysis -> a `Project`), `score.rs` (the assertions), `run.rs` (server + agent + scoring per task),
  `proc.rs` (child processes: groups, kills, interrupts), `report.rs` (JSON + table), `main.rs` (CLI). The runner
  runs the agent with `sh -c`, so it is for Unix / WSL; the crate builds and its tests run on every CI platform with
  the workspace (`runner.rs` is `cfg(unix)`; the process-group code is too, `libc` is a unix-only dependency).
  kerf-evals is a developer tool: it is not shipped and has no `ffmpeg` feature (it never links libav).

## Running

```bash
cargo build -p kerf-app --no-default-features        # the runner starts this binary (KERF_APP / --kerf-app name another)
cargo run -p kerf-evals -- list                       # tasks and what each is scored on
cargo run -p kerf-evals -- run [TASK...]              # default agent: the `claude` CLI in print mode
cargo run -p kerf-evals -- run interview-to-45s --agent 'sh "$KERF_EVAL_EVALS/stub-agent.sh"'   # no model, no cost
cargo run -p kerf-evals -- setup TASK --out DIR       # build one starting project to try by hand
cargo run -p kerf-evals -- score TASK --project DIR/project.kerf   # score any project against a task
cargo test -p kerf-evals --no-default-features -- --ignored        # ffmpeg-backed tests (see Tests)
```

`run` builds each task's fixture in `<out>/<task>/` (what an earlier attempt left there is cleared first: `project.kerf`
and its journal, `media/ data/ cache/ out/ agent/` and the agent's files, so a stale `out/final.mp4` or
`agent-stats.json` cannot satisfy a check; nothing else in the directory is touched), starts `kerf-app --headless --mcp-addr 127.0.0.1:0 --project
<out>/<task>/project.kerf` (own `--data-dir` / `--cache-dir`, proxies off, a fresh token), runs the agent, stops the
server (SIGTERM; edits are already on disk), opens the project and scores it. The report is `<out>/report.json`
(`schema`, `summary`, per task `assertions[]` with `ok` / `detail` / the `spec`, `facts`, `run`) plus a table on
stdout (printed before the report is written, so an unwritable `--json` loses nothing; the path is checked before
the first task); the exit code is 0 when every task passed, 1 when one failed, 2 on a usage error, 130 when
interrupted. `<out>/<task>/` keeps `agent.out`, `agent.err`, `kerf-app.log`, `prompt.txt`, `mcp.json` and the media for
debugging. **`--out` defaults to `target/kerf-evals/<timestamp>/` in the repository** (else the system temp dir)
and the run says where; the generated media is tens of megabytes per task and nothing deletes it, so remove the
directory when you are done. `report.json` records the `--agent` string with what looks like a secret blanked
(`NAME=value` for a name with KEY / TOKEN / SECRET / PASSWORD in it, a word after `Bearer` or such a flag, `sk-...`);
that is best effort, so keep keys in the environment, never inline in the command.

**Processes.** The agent and kerf-app each lead their own process group (`proc.rs`). A timeout, a dead server, an
interrupt, a panic (a `Drop` guard) and a normal exit all end with a SIGKILL of the whole group, so a backgrounded
grandchild or a leftover ffmpeg does not outlive the task; the group is signalled while its leader is still
unreaped (`waitid(WNOWAIT)`), never by a pid that may have been reused. Nothing shells out to `kill`, and every wait
is bounded (the server's stop waits 30 s after SIGTERM, then kills; the fixture's ffmpeg has a 300 s limit).
SIGINT / SIGTERM / SIGHUP stop the run cleanly: the agent group is killed, kerf-app is stopped, the interrupted task
is reported as failed (`error: interrupted`), the report is still written and the exit code is 130; a second signal
skips the grace periods. A SIGKILL of kerf-evals itself cannot be intercepted and leaves its children running.

**The agent command** is run with `sh -c` in `<out>/<task>/agent/` (an empty directory) with no placeholders, only
environment: `KERF_EVAL_URL`, `KERF_EVAL_TOKEN`, `KERF_EVAL_MCP_CONFIG` (a Claude-style `mcpServers` file for the
server), `KERF_EVAL_PROMPT_FILE`, `KERF_EVAL_OUT` (where exports go: the prompt's `{out}`), `KERF_EVAL_DIR`,
`KERF_EVAL_TASK`, `KERF_EVAL_EVALS`, `KERF_EVAL_STATS`. It chooses itself with `--agent`, else `KERF_EVAL_AGENT`,
else `DEFAULT_AGENT` in `run.rs` (`claude -p --output-format stream-json --verbose --no-session-persistence
--setting-sources "" --disable-slash-commands --mcp-config ... --strict-mcp-config --tools "" --allowedTools mcp__kerf
--permission-mode dontAsk [--max-budget-usd N] < prompt`). It loads none of the operator's user, project or local
settings (hooks, skills, `CLAUDE.md`, MCP servers), so a score does not depend on whose machine ran it; a login that
lives in `apiKeyHelper` in those settings therefore does not carry over (use `ANTHROPIC_API_KEY` or write your own
command). `--max-budget-usd AMOUNT` (or `KERF_EVAL_MAX_BUDGET_USD` in the environment) caps what one task may
spend. **No model is named anywhere**: set `ANTHROPIC_MODEL` or write your own command. The server only logs failing calls, so tool calls, turns and cost come
from the agent: stream-json `tool_use` blocks and the `result` event are read from stdout, or the agent writes
`{"tool_calls":N,"turns":N,"cost_usd":X}` to `$KERF_EVAL_STATS` (which wins). A non-zero exit does not fail a task by
itself (the project is what is scored); a timeout (`timeout_secs`, `--timeout`) kills the agent's process group, is
reported as an error and the project is still scored.

**Live or review.** Headless lands agent edits live unless `--review`. Evals run **live** by default, so a task is
judged on the cut the agent built, not on a proposal it could not apply; a task with `"review": true` runs the server
with `--review` and is scored on the proposal (`working_timeline()` reads the staged one), which is how the
review-trim task checks that an agent proposes without applying. `duration` with `live: true` reads the live cut.

## Task file

```json
{ "id": "...", "title": "...", "fixture": "name" | ["a", "b"], "timeline": [{"asset":"x.mp4","start":0,"end":12,"at":0}],
  "review": false, "timeout_secs": 1200, "prompt": "...{out}...", "assertions": [ ... ] }
```

Unknown fields are errors. `timeline` places clips (source seconds, `at` the timeline start, default appended) before
the agent starts, for tasks that begin from a cut. The prompt reads like a request, names no tools and may say
`{out}` for the export directory; files are named in the prompt by their asset name. A fixture is
`{ id, description, assets: [{ name, duration, video?: {width,height,fps}, audio?: {kind:"speech"} | {kind:"music",bpm},
speech: [{start,end,text}], scenes: [secs], analyze: ["loudness","rhythm", ...] }] }`; names end in `.mp4` (picture),
`.m4a` or `.wav`.

**Fixtures need no download and no binary in git.** Media is lavfi at run time (`testsrc2` picture, `hue` steps at
`scenes`, `aevalsrc` tone bursts gated by `speech` lines or a kick-and-pad at `bpm`). Speech is not speech, so the
transcript cannot come from whisper: the fixture seeds `AssetAnalysis` itself (`Project::set_analysis`: the lines as
segments with estimated words, silences from the gaps >= 0.5 s, scene times, `ran` set) and measures `analyze`
steps for real. A name is a plain file name (no `/`, `\\`, `..`): it is joined onto the task's `media/`. A filler word ("Um,") is its own line so its times are exact. `auto_analysis.transcript` is switched
off in the run's `settings.json` so an import cannot overwrite the seed; an agent that asks `analyze_asset` for a
transcript still can (that is a bad run, not a harness fault).

## Assertions

All must hold for a task to pass; the report also gives passed / total. Judging checks (`gaps`, `review`, `silence`,
`transcript`) fail on an empty cut. `silence` and `transcript` are judged against the **fixture's own lines** (the
ground truth the media was made from: the quiet stretches are the exact gaps between lines, however short, and the
words are the lines), not against the project's analysis table, which an agent can re-run or overwrite and whose
measured pauses differ from the written ones by a few hundredths of a second. `review` reads the project, so it
trusts the seeded analysis in the table. Thresholds on a pause are set a little off the fixture's own pauses
(`silence` max 1.1 s against pauses of exactly 1.0 s).

| kind | fields | holds when |
| --- | --- | --- |
| `duration` | `min`/`max` secs, `live` | the cut (working timeline, audio included) is in range; `live` reads the applied cut |
| `clips` | `track` video/audio, `min`/`max` | clip count on those lanes |
| `gaps` | `track`, `max` | holes in what a lane plays (from 0 to its last clip, a leading hole counts, 1 ms eps) are at most `max`; clips on all the lane's tracks cover together, so a title on a track of its own over the footage is not a hole (`track` unset: video and audio together; set it to `video` to judge the picture alone) |
| `delivery` | `width`, `height`, `fps` | the project's delivery frame is set to exactly that |
| `captions` | `min`/`max` | generated captions are counted and all sit inside the cut |
| `review` | `checks`, `max_warnings` (0) | `review_cut` warnings among `checks` (default all) are at most `max_warnings`; tips never count; **a check that could not run** (`skipped`: no transcript, no silence analysis) fails the assertion ("NOT CHECKED"), except `stale_captions` when the cut has no captions; list `checks` explicitly for footage that has no speech |
| `platform` | `target`, `max_warnings` | `platform::check`: no errors and warnings <= `max_warnings` (none = any) |
| `master` | `limiter`, `true_peak` | the master bus flags are as given |
| `ducked` | `asset` | every track holding that asset ducks under the mix |
| `asset_use` | `asset`, `min_secs`, `max_secs`, `ends_within`, `max_gain` | how long it plays (the union of its clips' spans, so a picture and its detached sound count once), its end within `ends_within` s of the picture's end, track x clip gain at most `max_gain` |
| `transcript` | `keeps`, `drops` | what the cut says (the fixture's lines through `Timeline::cut_transcript`, by words, case and punctuation ignored) contains every `keeps` phrase and no `drops` phrase; a `keeps` list should name a phrase per sentence the prompt says to keep |
| `silence` | `max_secs` | the longest silence the cut plays (the fixture's quiet stretches mapped through the clips with sound, adjacent runs merged) is at most that |
| `staged` | `open` | a staged proposal is (not) open |
| `title` | `text`, `starts_before`, `min_secs` | a text overlay, svg overlay or title clip says `text` (case-insensitive), starts in time, lasts, ends inside the cut |
| `audio_effects` | `min_clips` | that many clips carry audio effects (EQ, compressor, ...) |
| `export` | `path` (under `{out}`), `width`+`height`, `min_secs`, `max_secs`, `audio`, `loudness {lufs,tolerance}`, `max_true_peak_dbtp` | the file exists, probes as that, and its measured loudness / true peak are in range |
| `any_of` | `of` (>= 2) | one alternative holds (all are reported) |

## Adding a task

1. A fixture in `evals/fixtures/` if none fits (keep media to tens of seconds; `kerf-evals setup` renders it).
2. `evals/tasks/<id>.json`: a prompt that states the outcome, assertions that pin it. Prefer ranges to exact values,
   check content with `transcript` rather than clip counts, and add `review` so craft defects count.
3. A solution in `solve()` in `crates/kerf-evals/tests/common/mod.rs`, made with `Project` calls. `shipped.rs` then
   proves the untouched project fails, the solution passes everything but `export`, and the ignored `media.rs`
   test proves it again with real media and a real export.
4. A new assertion kind: the variant and its `validate` in `task.rs`, the check in `score.rs`, a pass and a fail
   case in `tests/scoring.rs` and a valid / invalid case in `tests/parse.rs`.

## Tests

`cargo test -p kerf-evals --no-default-features` (CI, no ffmpeg, no model): parser and validation (`parse.rs`,
`cli.rs`), a pass and a fail for every assertion in `scoring.rs` on hand-built projects (`Media::Declared`: assets
declared without files; it includes a title clip on its own track, an overwritten analysis table, a skipped review
check), the shipped tasks (`shipped.rs`), stats parsing, redaction and the report, and the child-process code
(`proc.rs`: group kills, `Drop`, a missing `kill` is irrelevant, bounded runs). `-- --ignored` needs ffmpeg
(`media.rs`: every fixture renders and probes, the speech sits where `silencedetect` finds it, every task passes
with real media and a real export) and for `runner.rs` a built kerf-app (end to end with stand-in agents, a fake
`claude` for the default command, a timeout on a PATH with no `kill`, SIGTERM to kerf-evals mid-run and mid-build,
a reused output directory, review mode, `setup`).

## Not verified / caveats

- The default `claude` command is covered by a fake `claude` binary (arguments, prompt on stdin, stats parsing),
  not by a real model: run one task with a real agent before trusting a score.
- FFmpeg 4.4.2 (the local one) renders every solution and measures -16 LUFS for the podcast export; other builds are
  untested. The lavfi expressions use only `gte`/`lt`/`mod`/`exp`/`sin`.
- A run is one sample of a non-deterministic agent: repeat it before comparing two agents or two Kerf versions.
- The `silence` / `transcript` ground truth is the fixture's, so a project whose media does not match its fixture
  (an agent that imports other files) is judged as if it did; and `review` still reads the project's analysis table.
- The default command's hermetic flags (`--setting-sources ""`) were checked against `claude --help` and the
  CLI's argument validation only; no paid run was made.
- The scorer cannot see how the agent got there (calls that failed, retries); `agent_revisions` in `facts` counts
  its saved edits.

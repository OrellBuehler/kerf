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
  `report.rs` (JSON + table), `main.rs` (CLI). The runner runs the agent with `sh -c`, so it is for Unix / WSL;
  the crate builds and its tests run on every CI platform with the workspace (`runner.rs` is `cfg(unix)`).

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

`run` builds each task's fixture in `<out>/<task>/`, starts `kerf-app --headless --mcp-addr 127.0.0.1:0 --project
<out>/<task>/project.kerf` (own `--data-dir` / `--cache-dir`, proxies off, a fresh token), runs the agent, stops the
server (SIGTERM; edits are already on disk), opens the project and scores it. The report is `<out>/report.json`
(`schema`, `summary`, per task `assertions[]` with `ok` / `detail` / the `spec`, `facts`, `run`) plus a table on
stdout; the exit code is 0 when every task passed, 1 when one failed, 2 on a usage error. `<out>/<task>/` keeps
`agent.out`, `agent.err`, `kerf-app.log`, `prompt.txt`, `mcp.json` and the media for debugging.

**The agent command** is run with `sh -c` in `<out>/<task>/agent/` (an empty directory) with no placeholders, only
environment: `KERF_EVAL_URL`, `KERF_EVAL_TOKEN`, `KERF_EVAL_MCP_CONFIG` (a Claude-style `mcpServers` file for the
server), `KERF_EVAL_PROMPT_FILE`, `KERF_EVAL_OUT` (where exports go: the prompt's `{out}`), `KERF_EVAL_DIR`,
`KERF_EVAL_TASK`, `KERF_EVAL_EVALS`, `KERF_EVAL_STATS`. It chooses itself with `--agent`, else `KERF_EVAL_AGENT`,
else `DEFAULT_AGENT` in `run.rs` (`claude -p --output-format stream-json --verbose --mcp-config ... --strict-mcp-config
--tools "" --allowedTools mcp__kerf --permission-mode dontAsk < prompt`). **No model is named anywhere**: set
`ANTHROPIC_MODEL` or write your own command. The server only logs failing calls, so tool calls, turns and cost come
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
steps for real. A filler word ("Um,") is its own line so its times are exact. `auto_analysis.transcript` is switched
off in the run's `settings.json` so an import cannot overwrite the seed; an agent that asks `analyze_asset` for a
transcript still can (that is a bad run, not a harness fault).

## Assertions

All must hold for a task to pass; the report also gives passed / total. Judging checks (`gaps`, `review`, `silence`)
fail on an empty cut.

| kind | fields | holds when |
| --- | --- | --- |
| `duration` | `min`/`max` secs, `live` | the cut (working timeline, audio included) is in range; `live` reads the applied cut |
| `clips` | `track` video/audio, `min`/`max` | clip count on those lanes |
| `gaps` | `track`, `max` | holes in a lane (incl. a leading one, 1 ms eps) are at most `max` |
| `delivery` | `width`, `height`, `fps` | the project's delivery frame is set to exactly that |
| `captions` | `min`/`max` | generated captions are counted and all sit inside the cut |
| `review` | `checks`, `max_warnings` (0) | `review_cut` warnings among `checks` (default all) are at most `max_warnings`; tips never count |
| `platform` | `target`, `max_warnings` | `platform::check`: no errors and warnings <= `max_warnings` (none = any) |
| `master` | `limiter`, `true_peak` | the master bus flags are as given |
| `ducked` | `asset` | every track holding that asset ducks under the mix |
| `asset_use` | `asset`, `min_secs`, `max_secs`, `ends_within`, `max_gain` | its total length, its end within `ends_within` s of the picture's end, track x clip gain at most `max_gain` |
| `transcript` | `keeps`, `drops` | `cut_transcript` (what the cut says, by words, case and punctuation ignored) contains every `keeps` phrase and no `drops` phrase |
| `silence` | `max_secs` | the longest silence (seeded analysis mapped through the clips, adjacent runs merged) is at most that |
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
declared without files), the shipped tasks (`shipped.rs`), stats parsing and the report. `-- --ignored` needs ffmpeg
(`media.rs`: every fixture renders and probes, the speech sits where `silencedetect` finds it, every task passes
with real media and a real export) and for `runner.rs` a built kerf-app (end to end with stand-in agents, a fake
`claude` for the default command, a timeout, review mode, `setup`).

## Not verified / caveats

- The default `claude` command is covered by a fake `claude` binary (arguments, prompt on stdin, stats parsing),
  not by a real model: run one task with a real agent before trusting a score.
- FFmpeg 4.4.2 (the local one) renders every solution and measures -16 LUFS for the podcast export; other builds are
  untested. The lavfi expressions use only `gte`/`lt`/`mod`/`exp`/`sin`.
- A run is one sample of a non-deterministic agent: repeat it before comparing two agents or two Kerf versions.
- The scorer cannot see how the agent got there (calls that failed, retries); `agent_revisions` in `facts` counts
  its saved edits.

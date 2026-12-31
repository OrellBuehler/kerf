# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What Kerf is

A cross-platform desktop app for AI-assisted, **non-destructive** video/audio editing.
A Cargo workspace of four Rust crates + a Tauri-embedded SvelteKit frontend. The
distinguishing feature: an **MCP server embedded in the app** (streamable HTTP,
`127.0.0.1:7777/mcp`) lets an LLM analyze media and assemble edits through the same
engine the GUI uses. Nothing is re-encoded until export.

- `kerf-core` — the UI-agnostic engine: domain model + timeline math, `Project`
  (SQLite), analysis, and the FFmpeg engine.
- `kerf-app` — the only shipped binary (`kerf-evals` is a developer tool). A **thin adapter** exposing the `Project` API twice:
  Tauri commands to the webview and MCP tools to an agent, over one shared
  `Arc<Mutex<Project>>`. No editing logic here.
- `kerf-gpu` — wgpu compositor; `kerf-app` links it for the opt-in GPU preview surface
  (off by default): stills, scrubs, live drags and forward playback draw there, and a frame it
  cannot draw exactly is FFmpeg's. Export is FFmpeg's alone.
- `kerf-evals` — the agent evaluation suite: fixed tasks (`evals/`) an agent does through the
  headless MCP server, scored on the `.kerf` it leaves (`.claude/docs/evals.md`). Not shipped.
- `frontend/` — SvelteKit 3 / Svelte 5 runes, Tailwind 4, Bun. Imports use the `#lib/…`
  subpath import (`package.json` `imports`), not `$lib`.

## Detailed docs — read the brief before touching a subsystem

Most rules in these files exist because a bug already happened. They record *why*.

The nine largest have a **brief**, `.claude/docs/brief/<same name>.md`: their rules only, under headed
sections, each rule with a phrase to grep the full file for. Read the brief's map and the sections your
change touches, then open the full file at that phrase for the measurement or the story behind a rule.
The full files have no headings and lines thousands of characters long: grep them, do not read them
whole. The full file is authoritative; where the two disagree, the brief is wrong and gets fixed.
Briefs: `gpu`, `frontend`, `engine-cli`, `core-project`, `app`, `core-render-plan`, `mcp`, `core-model`,
`frontend-timeline`. The other five files are short enough to read.

| File | Covers |
| --- | --- |
| `.claude/docs/engine-cli.md` | `engine/cli.rs` and `engine/cli/*.rs`: probe, proxies (head pad, sidecars), HW encode/decode, `cpu.rs` budget, export graph, stills (decoded once, moving stills), master bus, levels, masks, keyframe expressions, keyed zoom order, 360/v360, Insta360 stitch, stills, playback stream, rotation, HDR tone-map, per-property channel graph (keyed colour / volume), grade (curves / LUTs / wheels), scopes, loudness and true-peak limiter, constant-power crossfades |
| `.claude/docs/engine-media.md` | `peaks.rs` waveforms, `filmstrip.rs`, libav backend, whisper transcription (word timings, VAD, speakers), audio sync, Kokoro TTS voiceover, optional cargo features |
| `.claude/docs/core-model.md` | `model.rs` and `model/*.rs`: clips, easing, transitions, captions, caption import, beats, diff, ripple, edit modes, per-property keyframe channels, markers / chapters, timecode, OTIO / EDL interchange, hostile-input tests |
| `.claude/docs/core-links.md` | Linked A/V: detach/reattach, carried edits, sync lock, `run_edit`, the links corpus |
| `.claude/docs/core-render-plan.md` | `platform.rs`, `review.rs` (the `review_cut` lint), `render_plan.rs` / `planner.rs` / `plan_caps.rs`, frame picks, GPU refusal rules, colour / partly-keyed transforms in the plan |
| `.claude/docs/core-golden.md` | The golden argv oracle and how to bless it |
| `.claude/docs/core-project.md` | `project.rs` and `project/*.rs`: persistence, ripple flag, smart crop, multi-format delivery, task queue, staged agent edits (owners, partial accept, restore), schema versions and migrations, crash recovery, motion templates and embedded fonts, `analysis.rs` (analysis steps, per-kind status), `proxy.rs` (proxy status / queue / settings), `cache_cap.rs` (opt-in headless disk cap, cache inventory) |
| `.claude/docs/gpu.md` | kerf-gpu: frame cache, y4m/showinfo parsing, router, `FrameSource`, `FrameCursor`, presenting a frame (A2), parity harness findings |
| `.claude/docs/mcp.md` | The embedded MCP server: auth (bearer token, origin check), sessions (HTTP, stdio, the in-app agent's in-process one), background jobs, tool annotations, every tool |
| `.claude/docs/app.md` | kerf-app shell: CSP, single instance, launch args, window reveal, commands list, settings, logging, the GPU preview surface (`gpu_preview.rs`), the in-app agent (`agent/`: key, transport, loop) |
| `.claude/docs/evals.md` | The agent evals (`crates/kerf-evals`, `evals/`): running a task against the headless server with any agent command, the task / fixture files, every assertion, adding a task, what CI runs |
| `.claude/docs/build-and-ci.md` | Debug identity, prek checks, CI, auto-update, release workflow, PR builds |
| `.claude/docs/frontend.md` | Theming, design system, title-bar menu bar, dockable workspaces (stored layouts, offered panels, reset), library, inspector, titles, mixer, export dialog, agent panel, notifications, keymap, settings, updater, GPU preview in the page, browser harness |
| `.claude/docs/frontend-timeline.md` | The timeline: gestures, frame quantizing, ripple/selection/group moves/zoom, roll/slip/slide, linked A/V UI, waveforms, filmstrips, track heights, minimap, clip overlays |

Project subagents in `.claude/agents/`: `engine`, `frontend`, `surface` (wire a core op
into Tauri command + MCP tool + api.ts), `gpu`, `parity` (independent GPU / FFmpeg parity
checker: edits tests only, judges every GPU change), and read-only `reviewer` / `verifier`.

## The `ffmpeg` feature — read this first

`ffmpeg-next` links the system FFmpeg dev libraries, which are **not always installed**.
`kerf-core`, `kerf-gpu` and `kerf-app` have a default-on `ffmpeg` feature that forwards to
`kerf-core/ffmpeg` (`kerf-evals` has none: it only drives the FFmpeg binaries and never links libav);
`kerf-core` is declared `default-features = false` in the workspace, so
`--no-default-features` really disables it everywhere. The **CLI engine
(`engine/cli.rs`) is always compiled** and drives the `ffmpeg` / `ffprobe` binaries
(override with `KERF_FFMPEG` / `KERF_FFPROBE`) — probe, analysis, previews, waveforms
and export all work without the dev libs. Only the in-process libav probe (and the
experimental `libav-render`) needs them. Transcription (FFmpeg's `whisper` filter or the
`whisper` feature) and voiceover (ONNX Runtime, loaded dynamically) work in every build.

- **With FFmpeg dev libs**: `cargo build` / `cargo run -p kerf-app`.
- **Without them** (CI, UI work): pass `--no-default-features`.

## Common commands

```bash
# Rust — verify / test without FFmpeg dev libs (works everywhere)
cargo check --workspace --no-default-features
cargo test  -p kerf-core --no-default-features
cargo test  -p kerf-core --no-default-features split_and_remove_roundtrip   # single test

# Tests that drive the real ffmpeg binary or download a model are #[ignore]d —
# run them when touching the engine or the export graph:
cargo test -p kerf-core --no-default-features -- --ignored
# GPU compositor vs FFmpeg (needs ffmpeg + an adapter; Mesa lavapipe is enough):
cargo test -p kerf-gpu --no-default-features --features local-suites -- --ignored

# Re-bless the golden argv oracle after an *intended* graph change (git diff is the guard)
KERF_GOLDEN_BLESS=1 cargo test -p kerf-core --no-default-features golden -- --nocapture
# Regenerate the linked-A/V corpus the frontend replays
KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- links_corpus

# Everything a commit / a push checks
prek run --all-files
prek run --all-files --hook-stage pre-push

# Frontend (Bun) — from frontend/
bun install
bun run dev      # http://localhost:1420; seeded in-memory harness outside Tauri
bun run build    # static SPA -> frontend/build (consumed by Tauri)
bun run check    # svelte-check (fails on warnings in prek)
bun run test     # bun test over src/**/*.test.ts

# Desktop app — Tauri config is NOT at the default path
bunx @tauri-apps/cli@2 dev   --config crates/kerf-app/tauri.conf.json
bunx @tauri-apps/cli@2 build --config crates/kerf-app/tauri.conf.json
cargo run -p kerf-app        # also works; runs the frontend dev command first

# MCP without a window (CI, servers): ready line on stdout, logs on stderr
cargo run -p kerf-app --no-default-features -- --headless --mcp-addr 127.0.0.1:7777 [--project x.kerf]

# Agent evals (local, manual; the default agent is the `claude` CLI; no model is named): a task per file in evals/
cargo build -p kerf-app --no-default-features && cargo run -p kerf-evals -- run [TASK...] [--agent CMD]
cargo test -p kerf-evals --no-default-features              # the scorer, parsers and shipped tasks: no model, no ffmpeg

# MCP: run the app, then
#   claude mcp add --transport http kerf http://127.0.0.1:7777/mcp \
#     --header "Authorization: Bearer <token>"   (Settings > Agent shows it; KERF_MCP_ADDR overrides the address)

# Release: prepare-release.yml pushes release/X.Y.Z but cannot open the PR (Actions may not
# create PRs), so open it yourself; read the site against the release notes before that
# (site/README.md); after merging, publish vX.Y.Z on the merge commit with hand-written notes in
# the style of the previous release
gh workflow run prepare-release.yml -f version=X.Y.Z
gh pr create --base main --head release/X.Y.Z --title "release X.Y.Z"
gh release create vX.Y.Z --target <merge sha> --title vX.Y.Z --notes-file notes.md
```

Debug builds use their own identifier (`ch.orellbuehler.kerf.dev`), so a dev run does not
touch an installed Kerf's settings — see `.claude/docs/build-and-ci.md`.

## Invariants that apply everywhere

- **Engine first, then surfaces.** New capability lands in `kerf-core`, then as a Tauri
  command (`commands/<domain>.rs`, registered in `lib.rs`), an MCP tool (`mcp/<domain>.rs`), the `api.ts`
  bridge + its browser-harness fallback, and `types.ts`. Serde structs ↔ `types.ts` stay in sync (a bun
  test compares the names, `types-mirror.test.ts`); JSON is snake_case. Code the
  MCP server reaches takes a `Shell` / `&impl Host` (`shell.rs`), never an `AppHandle`: it also runs headless.
- **Never hold the project lock across media work.** Resolve inputs under the lock,
  release it, run ffmpeg / decode / inference, re-lock to apply (`*_inputs` → static
  `decode_*` / `sample_*` → `apply_*`). No Tauri command runs on the main thread: quick
  ones are `#[tauri::command(async)]`, heavy ones go through `blocking()`.
- **Agent edits stage.** Edits with `EditSource::Agent` go into the staged proposal (with the
  user's review on, the default; off, they land live as ordinary revisions, task work included,
  unless a proposal is open); every read an edit depends on goes through `working_timeline()`. Mutating MCP tools use
  the `edit()` helper, which emits `project-changed` only *after* releasing the lock.
- **All timeline edits go through `edit_timeline` / `run_edit`**, which apply ripple and
  the linked-A/V sync lock; layout-deciding ops use `edit_timeline_exact`. Timeline math
  lives in `model.rs` and `model/*.rs`, pure and unit-tested.
- **The stored shape is versioned.** A change to what a `.kerf` file holds — a table, or a field or
  variant in its JSON — appends a step to `store::MIGRATIONS`; a `.kerftemplate` manifest change appends
  to `template::model::UPGRADES`. `persist_tests` fails when the stored timeline moves without one.
- **Existing graphs stay byte-identical.** A new option is omitted from the argv at its
  neutral value. The golden oracle (`engine/cli/golden.rs`) fails on any argv change;
  bless only intended changes, one at a time, and tie the moved cases to a family.
- **Filter-graph safety.** Any expression containing commas must be quoted in the filter
  value; colours go through `valid_color`, enum-ish strings are allow-listed, `drawtext`
  escapes `%` and strips control chars. An expression may nest ~100 levels — anything
  generated per input item must be a balanced tree, not a chain. Unit tests on the graph
  *string* are not enough: render it (`#[ignore]`d tests) when the shape changes.
- **Machine budget.** Whole-file background jobs take `cpu::lease`; what the UI draws
  from or an agent looks at is ungated but thread-capped and niced. Thread flags are
  added at spawn time (`cpu::limit_args`), never in the pure builders. The queue has three lanes —
  **foreground** (export, levels, voiceover, stitch: what a user waits on) before **proxy** before
  **background** (analysis): a proxy goes before analysis and after foreground jobs, reserving its
  place when queued (`cpu::reserve`). A job that waits for the slot says so and polls its cancel.
- **Nothing waits on a child process forever** — every ffmpeg / ffprobe read has a
  timeout and a kill, and nothing is spawned or waited on under a lock.
- **Export reads originals; preview reads proxies.** A proxy must answer `-ss T` with the
  frame the original does.
- **TS mirrors are faithful.** `ripple.ts`, `multi-edit.ts`, `edit-modes.ts`,
  `link-ops.ts`, `captions.ts`, `easing.ts`, `mixer.ts`, `levels.ts`, … replay the Rust
  tests; change a rule in kerf-core and its mirror together.
- **GPU path refuses rather than approximates**: anything not drawn exactly is
  `Unsupported` and falls back to FFmpeg. Every visual change gets a parity case.
- **Frontend**: no colour literals outside `theme.ts` / `kerf-tokens.css` (a bun test
  scans); no hand-written shortcut labels (use the `keymap.ts` registry); gestures write
  **one** edit on release and Escape / pointercancel / blur abandon them.
- **Docs**: when you change a subsystem, update its `.claude/docs/*.md` file in the same PR,
  concisely, and the rule's line in its brief (`.claude/docs/brief/`) when it adds, changes or lifts a
  rule. Add new commands/tools to the lists in `app.md` / `mcp.md`.
- **The site follows the app.** `site/` is the marketing page. A change users can see (a feature, a tool, a platform
  or requirement, a changed screen) updates it in the same PR; `site/README.md` says which file. A PR that needs
  nothing there says so in its description.

## Conventions

- License is **MIT** (public repo). New crates inherit it via
  `license.workspace = true`; don't add license headers.
- Versions were pinned against the crates.io sparse index / npm; check there (not the
  blocked crates.io JSON API) before bumping.
- Rust lints are `[workspace.lints]` (no `dbg!` / `todo!` / `println!`); every crate opts
  in with `[lints] workspace = true`.
- **Push a PR branch only when it is ready to test.** Every push to a non-draft PR
  rebuilds three installers (`pr-build.yml`, ~7–13 min each) on shared runners. Commit
  locally as often as you like; push once there is something worth installing.

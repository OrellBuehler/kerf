# kerf-core: `project.rs`, `analysis.rs`, `error.rs`

**Where `project.rs`'s code lives.** `project.rs` keeps the types and the `Project` struct, `create` / `open` / `close` / `save_as`,
`meta`, the ripple and links flags, the core every edit goes through (`tx`, `edit_timeline*`, `run_edit`), staged edits, history,
`check_output_path` / `export*`, the row helpers and `Page`; the `impl Project` blocks of the domains below live in `project/`
(old children: `music`, `sfx`, `audio_sync`, `store`, `exports`, `batch`, `behavior`, `motion`, `templates`, `title_clips`, `tags`,
`title_text`, `stabilize`, `thumbnails`; their `mod` lines are still in `project.rs`). Moved code is re-exported with
`use x::*`, so `project::Name` paths are unchanged. `assets.rs`: import, relink, removal, missing files, analysis
(`import_asset`, `relink_asset`, `remove_asset`, `analyze_asset`, `Relinked`, `RemovedAsset`, `MissingAsset`).
`previews.rs`: frames, proxies, sheets, levels, review, stills, waveforms, filmstrips (`frame_at`, `proxy_inputs`, `skim_asset`,
`composite_timeline_*`, `cut_summary`, `measure_levels`, `waveform*`, `energy`). `timeline_ops.rs`: `add_clip_to_timeline`, `split_at`,
`trim`, `move_clips`, the roll / slip / slide / split-remove / insert / duplicate edits. `settings.rs`: tracks, master bus, delivery
format, `set_volume` / `set_fade` / `set_speed*` / `set_transform*`, `remove*`. `framing.rs`: smart crop and framing for other
deliveries. `look.rs`: colour, grade, mask, blend, transition, effects, keyframes, per-property channels. `audio_edits.rs`:
`remove_silence`, `snap_to_beats`, music fit, detach / reattach audio, `link_clips`, `concatenate`. `tasks.rs`: the task queue.
`sample.rs`: `seed_sample`. `reframe.rs`: projection and 360 reframe. `overlays.rs`: markers, text overlays, animated SVG titles
(`SvgSource`, `SvgOverlayResult`). `transcript.rs`: captions, `cut_transcript*`, `import_captions`, voiceover, stems, stored
transcripts (`CutTranscript`, `StemsPlaced`). `validate.rs`: `finite`, `check_color`, `validate_*`, `MAX_CHANNEL_KEYS`. A method
two of these call is `pub(super)`. `SFX_TRACK` stays in `project.rs` (`frontend/src/lib/sfx.test.ts` reads it there).

- `project.rs` — `Project` wraps a `rusqlite::Connection`. **Persistence shape:**
  `assets` and `analysis` are real tables (streams/analysis stored as JSON columns);
  the **entire timeline is a single JSON blob** in a one-row `timeline` table. All
  edits go through `edit_timeline(|tl| ...)` which loads → mutates → saves the blob.
  **Ripple mode** is a project flag (`ripple_mode` / `set_ripple_mode`, in `meta`
  like `speech_model`: persisted with the file, default off, not an edit) that
  `edit_timeline` honors for every op — it snapshots the timeline, runs the op,
  and stores `after.ripple_from(&before)`, on the staged path too (so the review
  diff shows the clips that followed). It is applied there, not per op, so a new
  op ripples with no code of its own; with the flag off nothing is cloned and
  nothing changes. `Project::with_ripple(Option<bool>, |p| ..)` forces it on/off
  for the calls inside (`None` inherits) — how a tool takes an optional `ripple`
  argument; `ripple_active()` is the effective answer. The ops that decide their
  own layout go through `edit_timeline_exact` and never ripple: `ripple_delete`,
  `cut_clip_range`, the beat snap, `reorder`, `move_clip(s)`, `insert_clips`.
  `trim` re-reads its clip afterwards because a ripple can move it. A forced-on
  `remove_clips` is the multi-select ripple delete. `move_clips` / `remove_clips`
  are single revisions (`Move N clips` / `Remove N clips`), and refuse clips on a locked track.
  **A lock is the core's to enforce, not only the GUI's**: every single-clip op that changes what is
  on a track, where, how long or whether it plays — split, trim, cut range, move (source and
  destination), reorder, ripple delete, remove, speed, enable / disable, add, paste / duplicate, and the
  placing ops (a title or a voiceover on a named track or the locked `VO` lane, the beat snap on a named
  track) — refuses a locked track (`Timeline::ensure_editable` / `ensure_track_editable`, inside the edit, so
  on the timeline the edit lands on: `track V1 is locked`, nothing written), as the group ops, roll /
  slip / slide, detach / reattach and link / unlink already did. A clip's look and sound (volume, fades,
  effects, grade, transform, keyframes) stay editable; the GUI turns off only what the core refuses
  (`track-locks.ts`: the Inspector's Rate, Reverse, Remove and Ripple delete, the clip menu's Duplicate; a
  paste aimed at a locked track lands on the first unlocked one of its kind). A clip added with no track
  named goes to the first **unlocked** track of its kind (`default_track`; all of them locked refuses with
  `… unlock one, or add a track`, and `add_asset_audio` makes a new audio track as a detach does). **The lock
  is the user's**: an agent may lock a track but not unlock one (`set_track_locked(false)` refused, review on or
  off, so a lock is never only advisory) nor remove a locked one; the user may remove their own. **A lock set
  while an agent's proposal is open holds for it, and one lifted follows too**: a track is locked for the agent
  when it is locked live now, or the proposal locked it where the cut it branched from had not
  (`effective_lock`: `live || (proposal && !base)` — a lock the proposal only inherited follows the user, who
  may have lifted it since). `working_timeline()` lays that over the proposal for every agent read (so
  `get_timeline_state` shows the lock it is refused by), and `run_edit`'s staged path does the same for the edit
  and takes it off again, so the stored proposal never records the user's lock as its own. A forced accept
  (`apply_staged(force)`) of a stale proposal lands its timeline with the same locks, so the user's current
  locks survive it and an inherited lock they lifted is not put back (the harness's forced accept, `landingLocks`,
  too). An agent's `set_track_locked` answers with the track as it then holds for the agent: re-locking in a
  proposal a track the user unlocked since it branched does not hold (that lock is the inherited one, and follows
  the user), and the answer says `locked: false` rather than claim it. A paste (`insert_clips`) and an add to a
  named track (`add_clip_to_timeline`) refuse a clip on a track it cannot play on (`check_track_kind`) — no
  picture on a video track, no sound on an audio track (a title is a picture; footage with both may go on
  either, as a detached sound does); a duplicate keeps a clip on the track it is already on and does not ask (nor look the asset up).
  `link-ops.ts` mirrors all of it for the harness (`link-ops.test.ts`, `api-locks.test.ts`).
  `roll_edit` / `slip_clip` / `slide_clip` (`Roll edit` / `Slip clip` / `Slide
  clip`, one revision each, `source_limits()` read before the edit) are
  `edit_timeline_exact` — they move no length, only where footage changes hands;
  `split_remove` (`Split and remove left|right`) goes through `edit_timeline` and
  follows the mode, re-reading its clip like `trim`; `split_remove_clips` is that
  for a group — one revision (`Split and remove left (2 clips)`), the single-clip
  `split_remove` being a group of one. All of them refuse a locked track.
  **Range edits** (`project/range_ops.rs`, math in `model/range_edit.rs`, `core-model.md`): `split_all_tracks(at, tracks)`
  (`Split all tracks (N clips)`), `lift_range(from, to, tracks)` (`Lift range (N clips)`), `extract_range(..)`
  (`Extract range (N clips)`) and `ripple_delete_gap(track, at)` (`Ripple delete gap`) are one `edit_named_exact`
  revision each — they decide their own layout, so project ripple mode and `with_ripple` do nothing to them (a rippled
  lift would be an extract) — and `run_edit`'s sync lock, guard, `check_new` and staging still apply: an agent's
  call lands in its proposal, a refusal (nothing to cut, a locked partner, a hostile time) writes no revision and no
  proposal. `tracks: Option<&[Uuid]>` is the targeting Kerf has no switch for: `None` = every unlocked track. Links
  follow `links_active()` (`with_links(Some(false))` cuts exactly the targeted tracks' clips). **One frame** is read inside
  the edit's closure, from the timeline as the edit finds it (the staged one for an agent): `1 / delivery_rate(timeline,
  assets)` with the project's assets, the rate held to 1–240 fps (`one_frame`), what the model's "no slivers" rule takes a sliver
  to be (a lift / extract is refused when it would leave a remainder shorter than a frame; a cut of every track leaves a
  half-sliver clip whole). **What the sync lock trimmed** (`lock_trimmed` of `RangeEdit` / `GapClosed`) is read after the edit:
  the closure keeps the timeline the model op left (only when links are on and something is linked), and the clips of the
  working timeline now that are shorter than they were are the lock's (`trimmed_by_lock`). Playhead trim
  ("ripple trim previous / next edit to playhead", Resolve trim start / end) is NOT a new op: it is
  `split_remove_clips(cuts, Left|Right)` under `with_ripple(Some(true))` (or the project flag); in a gap use
  `extract_range(gap_start, at, [track])` / `extract_range(at, gap_end, [track])` or `ripple_delete_gap`.
  **Restoring a cut** (`Project::restore_source_range(asset, from, to, track_id)`, `project/timeline_ops.rs`, math in
  `model/restore.rs`, `core-model.md`): the inverse of `cut_clip_range` for what a cut leaves (exact in the middle of a clip; at
  a clip's edge the range comes back on its same-footage partners, and `Restored.edge_partners` lists the ones that grew), one
  `Restore range` revision through `edit_named_exact`, so it never ripples and `run_edit`'s sync lock, guard and staging apply
  (an agent's lands in its proposal; a refusal leaves no revision and no proposal). `track_id` is the track the cut was made on
  (a track that is not there is `track not found`); without it a restore the choice of track would change is refused. It plans
  twice: first on `working_timeline()` with `links_active()` and `source_limits()` to learn which clips to name to the sync lock
  (`RestorePlan::anchors`) and which tail each joined partner replaces (`RestorePlan::origins`, put in `Project::edit_origin`,
  which `run_edit` takes for its conform pass — a one-shot hand-over, not state), then again inside the edit on the timeline the
  edit finds (the staged one for an agent); the sounds the lock trimmed go to `edit_notes` as for every edit.
  `with_links(Some(false))` puts back the named track alone. Tests in `project/restore_tests.rs`: one revision and undo, agent
  staging, the track naming, and the property tests (see `core-model.md`).
  **Several edits as one** (`project/batch.rs`): `Project::batch(label, dry_run, |p| …)` runs ordinary edit calls inside one
  transaction — each still through `run_edit` (ripple, sync lock, locks, checks; each sees the ones before) — and records
  them as **one** step: live, `run_edit` skips its revision while `batch` is set and the batch writes one (`label`, else the
  one edit's label or `N edits: kinds`, plus the trimmed-sound suffix); staged, the first edit pushes the step (undo entry +
  label, relabelled at the end) and the rest only move the proposal (`continue_staged_step`), so `undo_staged` takes back the
  whole batch. **Live edits hold the timeline parsed**: each starts from the one before it (`BatchSteps::held`, `Project::hold_timeline`), checks
  it finite (`check_finite`, so the edit that makes a `NaN` is the one refused) and leaves the stored blob unwritten until the batch
  ends or something reads it (`timeline_json`, `referenced_files`, `working_has_links` answers from the held one; a write by anything
  but the batch's own edits, `save_timeline_str`, replaces it), which halves the cost of a long batch on a big cut. A failure rolls everything back, a proposal the batch opened included; `dry_run` rolls back after reading the
  working timeline (`Batch { result, before, after, label }`, `diff()`). Batches do not nest. Every write's transaction is
  `Project::tx`: `BEGIN` at the top level, a `SAVEPOINT` inside a batch's.
  **Two counters tell the app that the project under a job is not the one it left.**
  `generation()` moves when `replace_with` swaps a project in (open / new): a job notes it
  when it resolves its inputs under the lock and drops its result if it changed. **`replace_with_saved_copy`
  is the one swap that does not move it** — Save As reopens the copy it wrote, which is the same project in
  another file, so jobs in flight (analysis, import, voiceover, proxies) still land; the change count carries on
  across it too. Only that swap may use it. Both swaps **return the project replaced** (`#[must_use]`;
  `agent_review` carries over): the caller `close()`s it after releasing the lock (see crash recovery). `change_count()`
  is SQLite's `total_changes` — every row written through the connection (analysis merges,
  ripple mode, meta, a declined proxy …), so "did anything write while the lock was released?"
  is two numbers, not a content fingerprint. It is **monotonic across `replace_with`** (the swapped-in
  project's connection restarts at zero; the count carries on from the one it replaced), so a number
  noted under the old project can never equal one read under the new — `generation()` still says
  *which* project. `merge_analysis` / `set_analysis` (and
  `place_stems`) answer `AssetNotFound` for an asset that is gone instead of writing for nothing.
  **`save_as` is atomic** (`store::vacuum_into_atomic`, below): a failure leaves the destination as
  it was (it used to be deleted first), and saving onto the file the project is open on is a no-op; the
  destination is held to `check_output_path` first (never over an asset's source, a stitched capture, a
  proxy or the cache). **`insert_asset` is an upsert** (`ON CONFLICT … DO
  UPDATE`), never `INSERT OR REPLACE`: replacing deletes the row first and `analysis` hangs off it
  with `ON DELETE CASCADE`, so marking an asset 360 used to drop its transcript.
  **The media library** is filesystem work (stat, ffprobe, reading file ends), so each op is split to
  keep it out from under the project lock: an `_inputs` read under the lock (database only), a
  static fn that touches files with the lock released, an `apply_*` under it again — the
  `*_inputs → static → apply_*` shape of every media job. `missing_assets_inputs()` →
  `Project::find_missing_assets(files)` (a stat per asset; `missing_assets()` is the two behind
  `&self`, for a caller with no lock). `asset_files_inputs()` → `Project::stat_asset_files(files)` is the same split for the
  file facts the library sorts by (`AssetFileInfo`: size, modified, created; nothing stored, no migration; `asset_files()` the two together).
  `asset_playback_timeline(&asset)` is the pure one-clip timeline of a single asset (its displayed size and rate as the delivery frame;
  audio only is `InvalidArgument`); `proxy_input(id)` under the lock → `Project::asset_playback(input)` (disk: the ready proxy swapped
  in, the Proxy-only waits) is what `start_asset_playback` streams. `relink_inputs(id)` (the stored asset) →
  `Project::probe_relink(&old, path, cancel)` (probe, compatibility check, then **the old file's
  size and a SHA-256 of both files' first and last MiB** — `paths::same_content`, `None` when the old
  file is gone) → `apply_relink_probed(id, &RelinkProbe)` (no file touched; refused when the entry's
  path is no longer the one probed against, "try again"); `relink_asset(id, path)` is all three plus
  `forget_media_caches`, and `apply_relink(id, &Asset)` (an already-probed asset, stat-only size
  compare) stays as the pre-split shape. **`Project::check_relink(&old, has_analysis, path, cancel)`** is the dry run
  (`probe_relink` + `RelinkProbe::keeps_analysis(&old)`, the rule the real relink applies) → `RelinkCheck
  {analysis_kept, has_analysis}`; `has_analysis(id)` is the locked read. Same kinds of stream, length within
  `RELINK_DURATION_TOLERANCE` s or 1 %; **analysis is kept only for the same media moved** — same
  length to the millisecond, same streams, and, when the old file was there to compare, the same size
  *and* ends (an old file that is gone leaves length + streams to decide); otherwise it is dropped. A
  hand-set projection, the id, name and clips carry over. `remove_asset(id, force)` (`AssetInUse` while
  a clip of the live cut or the proposal uses it; `force` removes those clips as one never-rippling
  `Remove media` revision and strips the proposal and a kept discarded one). **Both are the user's,
  and an agent's call is refused outright** — `AgentReviewRequired` with review on, an
  `InvalidArgument` with it off (a session could be open, and a forced removal would then edit the
  proposal while the asset row left the live cut). **History does not bring removed media back**:
  `restore` (undo / redo / revert) refuses a snapshot with a clip of an asset that is no longer in
  the library — naming it, from the `removed_assets` meta list (`[id, name]`, newest 200) — rather than
  put clips of nothing on the timeline; steps from before the media was used still restore. Caches keyed
  by the file's path / size / mtime are cleaned by the static `forget_media_caches(path)`, which
  probes and so runs with the lock released.
  **Paths**: `probe_asset` / `probe_asset_with(path, cancel)` (so every import) want an absolute path to
  an existing regular file and refuse `http:` / `concat:` / `pipe:` strings and relative paths
  (`paths.rs`); `check_output_path(out)` refuses an export onto an asset's source, a stitched
  capture file, the project database and its journal, or anything inside Kerf's cache, canonicalised so
  a symlink, hard link or `..` detour cannot hide it — `export`, `export_with`, `export_still` and
  `save_as` call it. It canonicalises and stats, so an adapter that renders with the lock released
  takes `output_path_inputs()` (a `paths::Protected` list, database + environment only) under the lock
  and runs the static `Project::check_output_path_with(out, &protected)` after releasing it.
  `referenced_files()` lists every file the project names on disk — `media` (asset and capture files) and `luts`
  (each LUT in the cut, the history snapshots, the proposal and its undo steps) — for a host that confines files to a directory.
  `history_page(Page)` / `list_tasks_page(Page)` window a long list from the newest end
  (`Page { limit, offset }`) and return the total.
  **What a setter accepts is checked where it is set**: a non-finite number is refused by every
  numeric setter and, as the net under all of them, by the serde walk every stored timeline
  goes through (`core-model.md`); `set_volume` clamps to `MAX_CHANNEL_VOLUME` like the track and
  master faders; overlay / marker / chroma-key colours go through `valid_color` when set;
  `add_overlay` / `update_overlay` refuse a title with a box and more than one line, or more than 8 lines (`TextOverlay::check_lines`; `update_overlay` only when
  the text or the box is given, so an older stored title that has both can still be moved, resized and restyled); the box of a boxed title with breaks draws one line;
  audio effect parameters are held to the ranges of the FFmpeg filters they become (`acompressor`:
  threshold −60..0 dB, ratio 1..20, attack 0.01..2000 ms, release 0.01..9000 ms, makeup 0..36 dB;
  `agate` ≤ 0 dB; `afftdn` reduction 0.01..97 dB, floor −80..−20 dB; EQ gain ±900 dB; frequencies above 0 up to 999999 Hz — an `#[ignore]`d test runs
  every boundary through the real ffmpeg), video effects likewise (`gblur` 0..1024, `unsharp`
  −2..5, `chromakey` similarity ≥ 1e-5); a clip added or trimmed stays inside its footage
  (`source_in ≥ 0`, `source_out ≤` the asset's length, a still has no end), the new/trimmed clip
  may not land on another clip of its lane (checked after the ripple, so ripple mode still
  pushes the later clips along), and `add_clip_to_timeline` keeps the track sorted;
  `set_speed` is held to `MIN_SPEED..=MAX_SPEED`, and so is every key of `set_speed_ramp` (`core-model.md`).
  **The file** (`project/store.rs`): `PRAGMA user_version` is the schema version, brought forward by
  `MIGRATIONS` (one step each, each in its own transaction stamping the version it reached; never edit
  a shipped step, append one). Version 0 is every file written before versions existed (the legacy
  baseline; v0→v1 is the old probe-then-`ALTER` columns); v1→v2 adds `staged.owner` / `staged.assets`
  (below); v2→v3 adds the `fonts` table (below); v3→v4 adds `assets.music_score`; v4→v5 changes no table — a clip may be a
  generated title (`Clip.generator`, in the timeline JSON), and the number alone keeps an older build, which would read such a clip
  as one of missing media and drop its title on the next save, from opening the file (a JSON step: `needed` always, so the file is
  copied aside first; `persisted/timelines-v5.json` holds a title clip); v5→v6 is a JSON step for `Fit::Blur` (`"fit":"blur"`
  in a delivery frame, a variant an older build fails on) and `StreamInfo.lead` (an asset stream's late-start offset, a field
  an older build drops on its next write): `run` a no-op, `needed` always, `needed_to_read` false;
  `persisted/timelines-v6.json` holds a blurred-fill cut; v6→v7 is the same kind of JSON step for keyed mask and crop numbers
  (`Property` `mask_x`, `mask_y`, `mask_width`, `mask_height`, `mask_feather`, `crop_zoom`, `crop_x`, `crop_y` in a clip's
  channels: variants an older build fails on, and with them the whole timeline); `persisted/timelines-v7.json` holds a cut
  keying both; v7→v8 is a JSON step for a **new meaning** in the same shape: a title's `svg` (a template's, or custom artwork
  converted with `convert_title_text`) may hold its text as glyph outlines (`<g data-kerf-text="">`, "Text as glyph
  outlines" below) and a `<text>` may carry a box only outlines draw ("A text's box" below); an older build draws such a
  title but splices new values into the hidden text (its `set_template_values` reports success and nothing visible
  changes), saves it as a template and draws a box unwrapped; `persisted/timelines-v8.json` holds an outlined template
  title; v8→v9 is the same kind of JSON step for a text animation (`data-kerf-animate` on a `<text>`, compiled into per-glyph
  SMIL inside its glyph group; "Text animations" below): an older build draws the compiled animation it finds but does not know
  the attribute, so setting that title's text again (a template value, a box, Draw as outlines) drops the animation while the
  attribute stays; `persisted/timelines-v9.json` holds an animated template title; v9→v10 is a JSON step for a **new field**,
  `StreamInfo.color_range` (`"pc"` / `"tv"`) in an asset's `streams` JSON column
  (the range the file declares, which a `yuv420p` VP9 / HEVC / AV1 file flags where its format name says nothing: the GPU plan refuses such a
  picture on it, `core-render-plan.md`): an older build drops it at its next write of the asset and would draw the picture as limited range; an asset stored before has none
  and reads "not known" (omitted when `None`, so a stored stream stays byte-identical), judged by its name as it always was, until a
  relink or a fresh import probes it again; no timeline JSON moves, so there is no `persisted/` file for v10; v10→v11 is a JSON step
  for a **new field** in a text animation, `curves` (`data-kerf-animate`, "Text animations" below): an older build reads the
  attribute strictly and refuses it, so the next time it sets that title's text again the text stays text and the animation stops
  playing, while the attribute stays; an animation with no curves is written as it was, so a stored title without them is
  byte-identical, and a `.kerftemplate` manifest is unchanged (the animation is in its `title.svg`; no `UPGRADES` step);
  `persisted/timelines-v11.json` holds a title with a spring; v11→v12 is a JSON step for a **new field**,
  `Delivery.fps` (`"fps"` beside `"fit"` in the timeline's `format`; the delivery frame rate, 1..240, `Project::set_delivery_format`
  validates it and labels the revision `Deliver 1080x1920 at 50 fps`): an older build drops it at its next write and the
  export then goes back to the first clip's rate without a word; a delivery with none is written as before
  (`a_delivery_with_no_rate_stores_exactly_what_it_always_did`), `run` a no-op, `needed` always,
  `needed_to_read` false; `persisted/timelines-v12.json` holds a 9:16 delivery at 50 fps.
  v12→v13 is a JSON step for a **new field**, `Timeline.thumbnails` (designed thumbnails, below): an older build drops them
  at its next write; a timeline with none is written as before, `run` a no-op, `needed` always, `needed_to_read` false;
  `persisted/timelines-v13.json` holds a vertical thumbnail with a headline.
  v13→v14 is a JSON step for a **new field**, `Clip.speed_ramp` (a speed ramp, `core-model.md`): an older build drops it at
  its next write of the clip and the clip then plays at its constant speed, a different length; a clip with none is written as
  before, `run` a no-op, `needed` always, `needed_to_read` false (`a_v13_file_is_backed_up_stamped_v14_and_keeps_its_speed_ramps`);
  `persisted/timelines-v14.json` holds a clip on a ramp with a held segment.
  v14→v15 adds `assets.tags` (JSON `Tag` list, NULL for none; a probe-and-`ALTER`, `needed` exactly when the column is missing,
  `needed_to_read` true) and changes the shape of `staged.assets`: a held-back `StagedAssetChange` may be a tag change
  (`"tag_edit"` beside `"projection"`), which an older build would read as a projection change and so clear the asset's projection
  on accept (`a_v14_file_gains_the_tags_column_and_keeps_a_backup`); no timeline JSON moves, so there is no `persisted/` file for v15.
  v15→v16 is a JSON step for a **new variant**, `AudioEffect::Denoise` (`{"type":"denoise",…}` in a clip's `audio`): an older
  build cannot read it, and with it the whole timeline; a chain without one is written as before, `run` a no-op, `needed` always,
  `needed_to_read` false (`a_v15_file_is_backed_up_stamped_v16_and_keeps_its_denoise`); `persisted/timelines-v16.json` holds a
  denoised clip with its floor tracked.
  v16→v17 is a JSON step for a **new field**, `Clip.blend_mode` (a blend mode, `core-model.md`): an older build drops it at
  its next write of the clip and the clip then composites as plain alpha-over; a clip at `normal` is written as before,
  `run` a no-op, `needed` always, `needed_to_read` false (`a_v16_file_is_backed_up_stamped_v17_and_keeps_its_blend_modes`);
  `persisted/timelines-v17.json` holds a screened clip. `Project::set_blend_mode(clip, mode)` is one revision ("Set blend
  mode"), refuses a clip on an audio track, and stages like any agent edit (`project/blend_tests.rs`).
  v17→v18 is a JSON step for a **new field**, `Clip.stabilize` (`core-model.md`): an older build drops it at its next write
  of the clip, which then plays shaken; a clip with none is written as before, `run` a no-op, `needed` always,
  `needed_to_read` false (`a_v17_file_is_backed_up_stamped_v18_and_keeps_its_stabilized_clip`); the analysis is a cache
  beside the footage, not in the file; `persisted/timelines-v18.json` holds a stabilized clip with a fixed zoom.
  v18→v19 adds `assets.sound_effect` (JSON `SfxSpec`, NULL for none; a probe-and-`ALTER` like `music_score`, `needed` exactly when
  the column is missing, `needed_to_read` true since `ASSET_COLUMNS` selects it): an older build would drop the spec at its next
  write of the asset and could no longer reshape the effect (`a_v18_file_gains_the_sound_effect_column_and_keeps_a_backup`); the
  effects sit on ordinary audio tracks as ordinary clips, so no timeline JSON moves and there is no `persisted/` file for v19.
  v19→v20 is a JSON step for a **new field**, `Clip.behaviors` (live behaviours, `core-model.md`): an older build drops it at its next
  write of the clip, which then stops swaying or shaking; a clip with none is written as before, `run` a no-op, `needed` always,
  `needed_to_read` false (`a_v19_file_is_backed_up_stamped_v20_and_keeps_its_behaviours`); `persisted/timelines-v20.json` holds a clip with
  a sway and a seeded shake. `Project::set_behaviors` ("Set behaviours" / "Clear behaviours") and `bake_behaviors` ("Bake behaviours") are one
  revision each, all or nothing, and stage like any agent edit (`project/behavior_tests.rs`).
  v20→v21 is a JSON step for a **new field**, `StreamInfo.time_base` (the video stream's tick, `[1, 1000]`, in the `streams` column): the
  export's `setpts` truncates a clip's start to a whole tick of it, which decides where the clip's first frame can land
  (`ClipTiming::drawn_slots`, `engine-cli.md` "folded"). An older build drops it at its next write of the asset; an asset stored before has
  none, which is "not known" and keeps its clips out of a fold. Importing the file again returns the stored row and does not probe it; an
  export that could fold a run of the asset's blended clips **backfills** the tick instead (`engine::time_base_inputs` → a bounded
  `engine::probe_time_bases`, lock released → `Project::apply_time_bases`, which writes the video stream's tick, once, for the path
  probed, as no revision; a failed probe leaves it unknown; `a_tick_found_for_an_asset_without_one_is_kept_once_and_is_no_edit`);
  (`run` a no-op, `needed` always, `needed_to_read` false;
  `a_v20_file_is_backed_up_stamped_v21_and_keeps_its_time_bases`). No timeline JSON moves, so there is no `persisted/` file for v21.
  v21→v22 is a JSON step for **new fields and variants**, the stretch (GAP-2: `Transform.scale_x` / `scale_y`, omitted at 1, and the
  `Property` variants `scale_x` / `scale_y` a clip's channels key them with, `core-model.md`): an older build drops the fields at its next
  write (the picture is drawn unstretched) and fails on the variant (`run` a no-op, `needed` always, `needed_to_read` false;
  `a_v21_file_is_backed_up_stamped_v22_and_keeps_its_stretch`); `persisted/timelines-v22.json` holds a stretched sample clip and the golden
  stretch family's sample, and the v20 file still writes back byte for byte. The ops: **`Project::set_transform_patch(clip, TransformPatch)`**
  (the static numbers a patch names, the stretch included, `Transform::check_stretch`: finite, `> 0`, `<= MAX_STRETCH`; one
  revision, an agent's staged; the positional `set_transform` delegates to it with no stretch) and `set_transform_at` (a keyed axis
  gets a key, an unkeyed one its static value); per-axis keys go through `set_property_keyframes` / `set_property_tracks` /
  `copy_keyframes` (`Property::check`), `clear_keyframes` and `set_keyframe_easing` without a property take them with the transform's
  (`project/stretch_tests.rs`).
  v22→v23 adds a table, **`shot_notes`** (the footage index, below): `run` creates it, `needed` is `!has_table`, `needed_to_read` false (reads
  answer no notes without the table, so a write-protected v22 file opens as it is); no timeline JSON moves, so there is no `persisted/` file
  for v23 (`a_v22_file_gains_the_shot_notes_table_and_keeps_a_backup`). The table is a quiet one for `plan_epoch::table_moves_plan` (a
  description moves no preview) and maps to `ASSETS` in `project_activity::table_area`.
  The schema is at **v23** (`SCHEMA_VERSION`). `persist_tests` pins which steps a file has pending with
  `store::pending_steps` (a legacy file that has every column: `[4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 17, 19, 20, 21]`). A step's `needed_to_read` says whether a build that
  cannot write must still refuse a file lacking what it adds: true for the v1, v2, v4, v15 and v19 columns (the reads
  name them), false for the `fonts` table (reads tolerate its absence), so a write-protected v2 project
  opens as it is. A new file is stamped `SCHEMA_VERSION`; a
  file newer than that is refused before anything is written (`Error::NewerProject`, "made by a newer
  Kerf", which the GUI toasts); an older file is first copied beside itself as
  `<stem> (schema vN backup).kerf` (kept if one already exists), then upgraded. Each step has a
  `needed` probe and a `destructive` flag: no backup when no pending step would change the file (only
  the version is stamped), and a backup that fails (full disk, read-only folder) is a warning unless a
  pending step is destructive. A **read-only** file (SQLite fell back to read-only) opens as it is,
  nothing written; one that needs a real upgrade is refused with a "copy it somewhere you can write"
  message. `SCHEMA` still runs first, so a step must tolerate tables it creates. **The version covers the
  JSON in the tables too** (timeline, history, proposal, analysis, asset streams): a change an older build
  would drop (an unknown field, at its next write) or misread (an unknown variant) is a step of its own —
  `run` a no-op (or a JSON rewrite), `needed` always (so the file is copied aside first), `needed_to_read`
  false. `persist_tests` keeps `persisted/timelines-v<N>.json` (the sample's timeline and eight of the golden
  oracle's) for each version that moved the stored shape: every one must still read, and the newest must
  round-trip unchanged, so moving the shape fails until a step is appended and `KERF_BLESS_PERSISTED=1`
  writes the new version's file (add it to `PERSISTED`); a tables-only step needs no file. `meta.kerf_version` is the build that made the file, `meta.last_kerf_version`
  the last one that opened it to write. **Save As is atomic** (`vacuum_into_atomic`):
  `VACUUM INTO` a hidden temp file in the target's directory, fsync it, rename it over the target,
  fsync the directory on unix; any failure removes the temp file and leaves the old target as it was.
  Each save first deletes this target's own `.<name>.<uuid>.tmp` files over an hour old (a crashed
  save's). Saving a project onto its own file is a no-op. **The history is bounded**: `record_revision` keeps
  the newest `history_limit` revisions (`DEFAULT_HISTORY_LIMIT` 500, `KERF_HISTORY_LIMIT` overrides,
  `set_history_limit` per project, minimum 1 — the head is always the newest after a record), and
  never prunes a staged proposal's `base_seq` or anything after it. The oldest revision left is the new
  baseline: undo stops there and `revision_diff` of it is empty, like revision 0. `revert_to` /
  `diff_revisions` only reach revisions `history()` still lists. Stored JSON is not compressed.
  **Crash recovery** (`recovery.rs`): an untitled project can live in `<root>/<session>/untitled.kerf`
  (`Project::create_recovery`), its directory held under an OS lock (`File::try_lock` on
  `<session>/lock`, a separate file because Windows byte-range locks would block SQLite) for as long
  as it is open, and **unlocked explicitly** on drop (`SessionLock`): the lock belongs to the open
  file, which a child forked by another thread (`pre_exec` spawns fork) shares until it execs, so
  closing alone could leave a let-go session locked; `path()` stays `None`, so it still reads as unsaved. `recovery::scan(root, skip)`
  offers the directories whose lock it can take and that hold work (assets, a revision past 0, a task
  or a proposal — the `summarize` read opens read-write so SQLite can roll back a crash's hot
  journal; a table the file lacks counts as empty, so a 0-byte or half-created file is cleaned up),
  holding them locked as `Recoverable`; one it locked that holds nothing is deleted. A
  directory is **never** deleted unless this process holds its lock: `WouldBlock` (a running
  instance) and any other lock error (unsupported, permissions) or an unreadable project leave it
  alone. `Project::open_recovered` reopens one. `replace_with` / `replace_with_saved_copy` swap under the lock and **return** the
  project replaced (`#[must_use]`); the caller `close()`s it after releasing the lock, which deletes
  its recovery directory (it was saved, recovered into another, or let go). `close_at_exit` deletes it
  only when it holds no work (the same `summarize` rule) — anything else waits for the next launch.
  A headless `kerf-app` without `--data-dir` keeps its untitled project in the desktop app's recovery root; its session lock
  keeps a running window's scan away from it, and work it leaves at exit is offered at the window's next launch.
  `Project::sample()` seeds an in-memory demo (two assets + analysis + a starter
  timeline + a sample task queue); it backs the kerf-core tests, but the app now
  launches with an **empty** untitled project (`Project::create_recovery`, see above) — the user imports media or
  opens a `.kerf` file to populate it.
  `analyze_asset`, `frame_at`, `waveform` and `waveform_range` delegate to the engine; editing ops are
  unchanged. `snap_to_beats(track_id, tolerance)` is "cut to the beat": it collects
  every asset's cached `Tempo`, builds the grid and aligns one track (or every
  unlocked video track) to it, defaulting the tolerance to half a beat so each cut
  moves to the beat it is already nearest; it errors when nothing rhythmic has been
  analyzed rather than silently doing nothing.
  `smart_crop(clip_id)` is "frame it for where it's going": reshaping a cut throws
  away most of one axis and both fits pick that axis blindly — `Cover` takes the
  middle, `Contain` letterboxes — so it samples where each shot's content actually
  sits and writes the crop that keeps it, **per clip**, as one `Smart crop` revision.
  Split three ways for the lock-free pattern (`smart_crop_inputs` under the lock →
  the static `sample_smart_crops` with it released → `apply_smart_crops` under it
  again); the result is an ordinary `Transform` crop, which the graph already applies
  *before* the fit scale, so the preview, the still and the export all follow and the
  inspector's sliders still have the last word. Clips already the delivery shape and
  360-reframed clips are left out (that camera *is* the framing decision), and a pass
  that changes nothing writes no revision.
  **A held stretch is framed for** (`FramingStretch`, `model/delivery.rs`, pure): the chain fits the crop and only
  then stretches it, so a crop of the frame's shape was drawn 33 % too wide at `scale_x` 1.33 (its sides cut) and
  barred under a squash. Each `SmartCropJob` carries the clip's held stretch (`FramingStretch::of`), each plan its
  fit (`SmartCropPlan.fit`, the project delivery's; `FramingPlan.fits`, each shape's, from the first delivery of
  it), and `FramingStretch::frame(aspect, fit)` gives the crop's aspect and the middle of it the frame shows. A crop
  takes back only what the fit leaves room for: under Cover a squash (a crop `1/s` longer on that axis), under
  Contain a factor over 1 (a crop `s` shorter), which is `aspect * sy / sx` exactly where the stretched picture then
  *is* the frame. A factor over 1 under Cover hangs over the edge whatever the crop, so the crop keeps the frame's
  shape (it shows the most of the scene) and `SalienceMap::crop_seen` places it by the middle `1/s` the frame shows
  (content the stretch hangs above or below the frame counts for nothing); a squash under Contain leaves bars
  whatever the crop. The part both axes share is a zoom, left alone as `scale` is (an even stretch frames as none);
  a Cover chain that cuts the cover to the frame before stretching (a mask, a vignette, a moving zoom: `fit_order`
  `Fitted`) is framed for the frame's shape; "already the delivery shape" means the shape that lands on it.
  **Limit:** a stretch that moves has no one shape to land and is framed as none (too wide or barred wherever it is
  off 1). With no stretch every crop is the one made before, to the bit
  (`an_unstretched_framing_is_the_one_made_before_the_stretch_to_the_bit`), so stored framings stand and a re-run
  writes no revision; a delivery framing (`Clip.framings`) made before a stretch was set waits for the next framing pass (a multi-format
  export that frames). The project-frame smart crop does not: it crops again a clip whose stretched shape still needs it, but
  skips one that already lands on the frame and keeps the crop it had there, which only *Reset crop* clears.
  **One cut, every platform**: the same project can be delivered at several
  frames in one pass (a 9:16 Reel, a 1:1 post and a 16:9 upload), which is
  what exposed the tension in smart crop — its crop is baked into the
  transform for *one* shape, and framing for a second overwrote the first. So
  a clip carries **`Clip.framings`**, a crop per delivery shape (`Framing`,
  keyed by the reduced ratio `Delivery::ratio`, `(9, 16)`) beside the
  transform's, and **`Timeline::for_delivery(delivery)`** (pure +
  unit-tested) is the render of the cut at another frame: a copy whose format
  is that delivery and whose clips wear the crop they carry for its shape — the
  same change-the-timeline-not-the-graph pattern as `for_render`, so the graph
  builders never learned about it. A clip with no framing for the shape keeps
  the crop it has (never throw away a hand-made crop), which is why the framing
  pass writes an *identity* framing for a shot already that shape: a lookup
  miss would otherwise leave a 16:9 shot cut 9:16 delivering at 16:9 as the
  strip its 9:16 crop keeps. Generated captions are re-fit to the new aspect
  (`fit_size` again); typed titles are left alone. The framing pass is the
  smart-crop trio again for the *other* shapes — `framing_inputs(deliveries)`
  under the lock (the project frame's own ratio excluded, duplicates
  collapsed), the static `sample_framings` with it released (**one** salience
  decode per clip, a crop per shape from it — the map is a property of the
  shot, the crop of the frame), `apply_framings` under it as one `Frame for
  9:16, 1:1` revision that a re-run leaves alone — and `engine::render_variants`
  renders `ExportVariant`s (a `Delivery` + an output path; `ExportVariant::beside`
  names each file by shape, `cut-9x16.mp4`, an `x` because `:` is not a Windows
  filename character), each variant's `resolution` / `fit` taken from its
  delivery, reporting a `VariantProgress` (which file of how many plus the
  overall fraction). With `together` (the app's default, `single_pass`) every
  file comes out of **one ffmpeg run** (`engine/cli/together.rs`, see
  engine-cli.md): the sources decoded once and `split` into each frame's graph,
  the mix built once and `asplit` into each file, a stop removing every file it
  touched (`VariantProgress.together`, `variant` 0). Without it, or where one run
  cannot write them (two-pass, a hardware encoder, an audio-only container, two
  variants on one file name), they render **one after another**, and a cancel
  deletes the file in flight and keeps the finished ones.
  **Side-files of a delivery** (`project/exports.rs`): `delivery_inputs` snapshots the
  working timeline, the *original* assets, the render frame rate (`render_geometry`) and the
  project's name under the lock; the static `captions_document` (refused with no captions;
  it and `markers_document` read `for_render`, as the export does),
  `interchange_document` (OTIO / EDL, refused with no clips) and `markers_document` (CSV /
  YouTube, refused with no markers) build the text with it released, and `write_document`
  writes it. `edit_marker` / `add_marker_with` take a `MarkerPatch` as one revision. The same file holds the
  export-size pair: `export_size_inputs` snapshots the working timeline and original assets (`ExportSizeInputs`, an agent is
  sized on its own proposal) under the lock, the static `estimate_export_size(&inputs, &opts, &deliveries)` computes
  without it (`engine-cli.md`, "The export size estimate"), and `platform_report_sized(frame, range, bounds)` is
  `platform_report` with that estimate's `SizeBounds` held to a platform's recorded file-size cap (`core-render-plan.md`);
  the static `measure_export_size(&inputs, &opts, &deliveries, budget, progress, cancel)` is the seconds-long version, sample
  encodes of the snapshot's cut for the files the model can only bound (`engine-cli.md`, "The measured estimate"): ungated, holds
  no lock, reads originals, cancellable; the only error is `Cancelled` (by `cancel`, or a newer measurement superseding it).
  **Interchange** (`interchange/`, pure, no file I/O) returns text plus a `Report` (`Level`
  info / warning, identical messages merged with a count — FilmCraft's design). **OTIO**
  (`otio.rs`): every track (`enabled` = not muted), gaps, `Transition.1` from `transition_fx`
  (a dissolve or motion transition is `in_offset` 0 / `out_offset` the achieved overlap, a
  dip `d/2` either side, none written for a hard cut), `LinearTimeWarp` for speed, an
  `ExternalReference` `file://` URL to `Asset::path`, the timeline's markers on the stack, and
  `metadata.kerf` holding each clip's whole serde state, each track's mixer flags, the
  overlays, SVG titles, format and master. **EDL** (`edl.rs`): one video track
  (`video_track`, 0 = V1), record from `01:00:00:00`, source from the file's zero, frames at
  the rate (`Timebase`: NTSC rates exact, drop-frame at 29.97 / 59.94 with `;` before the
  frames), 8-character reels from the file stem made unique per file, `* FROM CLIP NAME` /
  `* TO CLIP NAME` / `* SOURCE FILE`, a dissolve as the outgoing `C` line plus the incoming
  `D nnn` (`BL` with no predecessor), dips written as cuts and slides / pushes as dissolves
  (reported), `M2` at speed × timebase (negative reversed) with the source out at
  `src_in ± record frames × |speed|` (counting down when reversed), disabled clips left out,
  and the sound of A/V clips reported as not written (events are channel `V`).
  Golden text in `interchange/golden/*.{otio,edl}` (`golden.rs`; bless with
  `KERF_INTERCHANGE_BLESS=1 cargo test -p kerf-core --no-default-features interchange`).
  **Marker lists** (`interchange/markers.rs`): `markers_csv` (RFC 4180, every cell quoted,
  free-text cells starting with `= + - @` / tab / CR — or one of the four after leading
  whitespace — prefixed with `'`), `youtube_chapters` (chapter markers, else all; `0:00 Intro`
  added when the first is later, fewer than three or shorter than 10 s reported, not
  enforced) and `ffmetadata_chapters` (chapter markers only, each to the next or its own
  duration, `= ; # \` and newlines escaped; `None` with none).
  **What changed, without the lock** (`project_activity.rs`): the update hook that moves the plan epoch
  also marks the written table's area (`TIMELINE` timeline / history, `PROPOSAL` staged / staged_undo,
  `TASKS`, `ASSETS` assets / analysis, `PROJECT` the rest), and `swap_in` marks them all. Marks gather in
  one process-wide set until `take()`; the `set_listener` callback runs (under the lock, on the writing
  thread) only when an area goes from clean to marked, and once as it is set if marks are pending (the
  project opened at launch marked them before anyone listened), so it must only wake something — the MCP
  activity stream (mcp.md) is its one listener. Same blind spots as the epoch; a rolled-back write still marks.
  The **agent task queue** is a real `tasks` table (one row per `Task`,
  columns not JSON): `add_task` / `list_tasks` / `claim_next_task` / `complete_task`
  / `fail_task` / `resolve_task` / `remove_task` drive the `queued → working →
  ready → done` (or `failed`) lifecycle in `model.rs`.
  **Agent edits are staged, not applied** — the thing that makes an agent safe to
  leave running on someone's cut. A one-row `staged` table holds a proposal (the
  timeline being built, the one it branched from, the edit labels, the task it
  belongs to); `edit_timeline` routes an edit into it whenever the actor is
  `Agent` and a session is open, so the timeline the user is looking at never
  moves under them. `begin_staging` opens one, `staged()` reports it *with its
  diff* and whether it went `stale` (the user kept cutting, so applying would
  replace their newer work — refused unless `apply_staged(force)`),
  `apply_staged` lands it as **one** revision attributed to the agent (an empty
  proposal just closes, rather than putting a no-op edit in the user's history)
  and `discard_staged` throws it away. `working_timeline()` is the read side:
  the proposal while the agent has one, the live timeline otherwise — every read
  an edit depends on goes through it (including the preview, still and export
  paths), so the agent can *look at* the cut it is proposing, and the GUI, which
  never stages, always sees the live one. `restore` (undo/redo/revert) refuses
  for an agent holding staged edits rather than walking the ground out from under
  them. The queue ties in at both ends: with review on `claim_next_task` opens a staging session
  for the task (**with review off it opens none — see below**), `resolve_task` applies it (accepting the task *is* accepting its
  edits) and `remove_task` discards it — **the proposal first, in one transaction with the delete**: an agent
  that does not own the proposal is refused `StagedEditOwnedByOther` with the task still in the queue (it used
  to delete the row and then fail). `diff_revisions` / `revision_diff` point
  the same diff at the stored history snapshots, so the edit log can say what an
  edit did rather than only which operation ran.
  **Review is the default (`set_agent_review`, on; the app sets it from Settings, it is not in the
  file and survives `replace_with`).** With it on, an `Agent`-actor edit with no session open
  *opens one* (in the same transaction as the edit, so a failing edit leaves no empty proposal),
  and an agent can neither land a proposal nor rewind the user's history: `apply_staged` (`force`
  included), `apply_staged_subset`, `resolve_task` of a task with staged edits, and
  `undo`/`redo`/`revert_to` as the agent are refused (`AgentReviewRequired` / an
  `InvalidArgument` for the history) — the actor on the lock *is* the "initiated by" argument.
  Off, an agent edits live unless a session is open — **task work too** (next paragraph). **A proposal has an owner** (the MCP
  session id, `staged.owner`; `StagedEdit` serialises only `owned_by_agent`, never the id): the
  adapter calls `ensure_agent_staging(owner)` inside the same lock as an agent edit — it **declares
  and checks and writes nothing**: it records which session is acting (`set_actor` forgets it at
  every lock) and answers `StagedEditOwnedByOther` to a different session (a caller that names nobody
  is "different" from an owner). The *edit* then opens the session (review on, none open) or lets a
  session with no owner (a claimed task's) be adopted by the first named editor, inside its own
  transaction — a call that opened it up front left an empty owned proposal behind whenever the
  edit then failed. Apply, discard and undo
  by a non-owner agent are refused the same way (the tool that only ends a proposal calls
  `declare_agent(owner)`, which records the session without opening anything); the user (GUI)
  is never refused. **A proposal whose session is gone is released**: `release_orphaned_staging(gone)` clears the
  owner when the adapter says the owning MCP session no longer exists (closed, expired, or the server restarted
  with a new token), so the agent that reconnected — or the next named session to edit — adopts it instead of
  being told another agent owns it; with no owner left, the ordinary adoption rule applies and the steps are kept.
  `set_ripple_mode` as an agent is refused while review is on (the flag is the user's toolbar setting and applies
  at once, to a proposal in progress too): the edit's `ripple` argument is how an agent ripples for one call.
  `claim_next_task(owner)` (review on) / `begin_staging(task, note, owner)` open a session for a given owner.
  **Review off: task work lands live** (`task_tests.rs`). `claim_next_task` then only marks the task `working` — no
  proposal — and every edit is an ordinary `edit_timeline` revision attributed to the agent (`history` source `agent`,
  one step each, undoable by the user or by the agent itself: `undo` works for an agent with review off and none open). The
  agent's reads are the live cut. `complete_task` is `done` when review is off and nothing is held back, `ready` otherwise
  (`task_work_waits`: review on — accepting is the user's even with no proposal left; or a proposal open that is the task's,
  is unowned, or is the calling session's, e.g. one it opened with `stage_edits`; a proposal another session owns is not this
  task's). `fail_task` only settles the task: the edits already made are not rolled back (they are in the history, and the
  agent's tool text says so). `stage_edits` / `begin_staging` still open a proposal with review off — the explicit opt-in to
  hold a change back — and a claim is still refused (`StagedEditPending`) while any non-terminal proposal is open, so a
  task's edits are never silently folded into someone else's. **What the proposal's owner gave, and what is left without
  one:** it kept two sessions from interleaving edits into one unapplied cut, and made the user's later edits mark it `stale`
  and the user's locks overlay it. A live edit has no such state to protect: each is one atomic read-modify-write under the
  project lock/transaction on the cut as it is *then* (so nothing is lost or goes stale; two sessions' edits interleave in
  history, the later of two edits to the same value wins, as for any two editors), the user's locks apply directly
  (`ensure_editable` on the live cut), and `claim_next_task` is atomic, so two sessions get different tasks (a proposal used
  to serialise them). Nothing replaces the owner because nothing is held; an explicit `stage_edits` proposal keeps its owner
  and blocks the other session's edits (`StagedEditOwnedByOther`) as before.
  **The switch flipping with a proposal open** is safe both ways because `run_edit` routes on whether a proposal *exists*, not
  on the flag: turned off, an open proposal stays open, keeps taking the agent's edits (its reads follow it, so they cannot split
  between it and the live cut), is never applied or discarded for the user, and now the owning agent may apply it itself
  (`apply_staged`) while the user can still accept, pick or discard it; `claim_next_task` is refused while it is open and
  `complete_task` leaves its task `ready`. Turned on mid-task, what already landed stays landed (it is in the history), the
  next agent edit opens a proposal (with no task: the claim opened none), and the agent's undo/redo/revert are refused again;
  `complete_task` then reads `ready`.
  **Asset-level agent writes are staged too**: `set_asset_projection` and `edit_asset_tags` (below) as the agent record a
  `StagedAssetChange` in the proposal (the `staged.assets` column) instead of rewriting the
  library, the agent's own `get_asset` / `list_assets` / `list_tags` read through the pending changes (the
  user's do not), and accepting writes them (no revision — the library is not in the edit
  history); asking for what the library already has stages nothing, and takes back an earlier ask.
  One `stage_asset_changes(label, [(id, change?)])` writes any mix as one undoable step.
  **Undo inside a proposal**: every step pushes the previous state onto `staged_undo` (a table, so
  an edit writes one timeline copy, not twenty), bounded at `STAGED_UNDO_DEPTH` (20) and emptied
  with the proposal; `undo_staged()` pops one — returning its label and the proposal —
  timeline edits and held-back asset changes alike. **Partial accept**:
  `apply_staged_subset(entry_ids, force)` takes ids from `staged.diff.entries[].id` (or an
  `asset_changes[].id`), writes them onto the live cut with `Timeline::merge_subset`
  (`core-model.md`) as one `Agent edit (k of n changes)` revision and reports what it did in a
  `SubsetApplied` (`auto_included` with reasons, `skipped`, `remaining`, `closed`, a
  `message`). The rest of the proposal **stays open, re-based onto the cut as it now is**:
  `base` and `base_seq` move, and the proposal's timeline is rebuilt as the live cut plus
  *exactly the changes not applied* (`Timeline::rebase_rest`, `core-model.md`) — not kept as it was,
  which after a forced accept lacks what the user did since and would diff as undoing it. A change
  that no longer fits the cut is dropped from the rest (counted in the `message`); it closes when
  nothing is left. **Discard is restorable**:
  `discard_staged` keeps a non-empty proposal in `meta` (`discarded_staged`, in the file, so it
  survives a restart); `discarded_staged()` previews it and `restore_discarded()` brings it
  back — only with no proposal open (`StagedEditPending`), once, possibly `stale`, with no undo
  history, owned by no session when the user restores it, with its task dropped if that was
  dismissed. **Who discarded it is kept** (`discarded_by_user` in the stored row): an agent may bring back
  only a proposal an agent discarded — one the user threw away stays thrown away unless the user restores it. An empty proposal is not kept and does not replace one that is. **The kept copy is dropped when it can only mislead**: when a newer proposal is
  really applied (`apply_staged`, `apply_staged_subset`; a session that changed nothing closing is not one), and when the project
  is replaced (`replace_with` — an open or new project; `replace_with_saved_copy`, Save As, keeps it). The `staged` table
  gained `owner` and `assets` (schema step v1 → v2 in `store.rs`, a probe-and-`ALTER` like `voiceover`'s
  v0 → v1, so a file at v1 is copied aside once as `(schema v1 backup)` before it is upgraded; an older
  file's open proposal loads with no owner and no asset changes).
  `plan_music_fit(clip, target)` / `fit_music(clip, target, fade_out)` fit a music clip on
  an audio track (normal speed, unlinked, with a cached `AssetAnalysis.music`) to `target`
  or, by default, the picture's end minus the clip's start; `fit_music` replaces the clip
  with `music_fit_clips` in one `edit_timeline_exact` revision ("Fit music to length") and
  refuses a result that would run into the next clip on the track.
  **Composed music** (`project/music.rs`, tests in `music_tests.rs`; the voiceover's shape again): an asset carries
  **`Asset.music_score`** (`MusicScore`, a `music_score` JSON column — schema step v3 → v4 in `store.rs`, a
  probe-and-`ALTER` like the others, so a v2 file is copied aside once as `(schema v2 backup)`), which is what lets a
  piece be edited and composed again and what its analysis is written from. **The request types refuse a misspelled
  field** (`#[serde(deny_unknown_fields)]` on `MusicScore`, `ScoreSection`, `ScoreHit`, `InstrumentOverrides`,
  `ComposeRequest`, `ScoreAlign`, `BandBalanceRequest`, `BandWindow`): `enrgy` is an error naming it, not a section
  with the default energy. The split: `compose_music_inputs(&ComposeRequest {score, track_id?, at?, align?,
  replace_clip_id?}) -> ComposePlan` under the lock — **everything that can be said wrong is said here, before the
  render**: the score resolves, the target track exists, is audio and is **not locked**, a replaced clip is on an
  audio track, of a **composed** asset, with no clip of the bed linked to a picture — then the music's start (the
  **earliest clip of the replaced bed**, else `at`, else the end of the track) and, with `align`, the **working
  timeline's** cuts (the boundaries *between* the clips of a video track, the picture's first start and last end being
  its edges) or markers go to `plan_score_to_picture`. **Last, the placement is rehearsed** (`check_music_fits`): a
  stand-in asset of the fitted score's length goes through the same `put_music` and then `ripple_lanes` (when
  `ripple_active()` — the project's flag or a `with_ripple` override around the call) and `check_own_lanes`, exactly
  what `edit_timeline` does, so a start (`at`) that lands on another clip of the track, or a longer recomposed piece
  that would run into the next clip, is refused **before the render** with edit_timeline's own words ("the clip would
  overlap another clip on M at …"); with ripple on a piece that only *pushes* what is there passes (a start *inside* a
  clip still fails: ripple never splits one). The render is never shorter than the score (`ceil` frames), so the
  rehearsal can pass what placing refuses by a frame, never the reverse. The plan holds the fitted score, the `AlignReport`, the
  request's own `track_id` / `at` / `replace_clip_id` **as given** (a `None` start is resolved when the music is
  placed, after what the track holds *then*), `replaces` (the clip ids of the bed, in time order; empty when a clip is
  added) and `music_start` (what the alignment used; informational) → static `synthesize_music(score, progress,
  cancel) -> Asset` (renders with the lock released, probes, names it `Music: <title>`) → `place_music(asset,
  track_id?, timeline_start?, replace_clip_id?)` under the lock: the score is resolved first (`rhythm`), then **the
  asset, its analysis and the edit are one transaction** — the store and the analysis run *inside* the `edit_timeline`
  closure, so a refused placement (a locked or bad target, a clip in the way, a bed linked to a picture) rolls back
  and stores no asset and no analysis, a staged agent edit included (an asset that was already in the library stays);
  the asset is stored (the same score is the same file, so the same asset), **its analysis is written from the score**
  (`Rhythm` kind: the exact grid as a full-confidence `Tempo`, the bars and phrases as `MusicAnalysis`, onsets, class
  music — nothing is analysed, so `get_music_structure`, `fit_music` and the beat snap work at once; other kinds an
  earlier pass cached stay), and **one `Add music` edit** puts the clip on the audio track named **`M`** (`MUSIC_TRACK`,
  made on first use like `VO`) after what it holds. An agent's edit stages through `edit_timeline` (the asset and its
  analysis land at once, the placement waits). **`replace_clip_id` replaces the whole bed**: every clip of the named
  clip's asset on its track — the segments `fit_music` made of one piece — is removed and **one** clip of the new
  render takes the place of the first, as one `Recompose music` revision: the named clip's id, the earliest start,
  the first clip's gain / fade-in / effects / keys and the last one's fade-out, `source_in` 0, `source_out` the new
  length, speed 1. It is registered with `edit_lanes` and goes through `edit_timeline`, so **ripple applies as to any
  edit** (the clips after the bed move by the difference in length) and without it a longer render that would run into
  the next clip is refused with nothing changed. `Composed.replaced` is the list of the clip ids that were replaced.
  **Band balance**
  (`band_balance_inputs(&BandBalanceRequest {asset_id? | clip_id? | range?, sections?}) -> BandPlan` under the lock →
  static `measure_band_balance(&plan, cancel) -> BandBalance` → `band_balance(&req)` for a caller with `&self`): exactly one
  target; times are the **target's own clock** (an asset's seconds, a clip's *source* seconds with its `volume` applied
  — its speed is not, a timeline's seconds for a `range` of the working timeline's mix); windows are the explicit
  `sections` (cut to the sound, each with ≥ 0.25 s), else a composed asset's **score sections** (named, numbered when a
  kind repeats), else the analysed bar grid in four-bar phrases (eight, sixteen … while there would be more than 16),
  else eight equal windows; `windows_from` says which. `BandBalance` carries the windows, the whole stretch as
  `overall` and `notes` (a heavy low end, a thin mid range, a dull top, a loudness swing, a window that is bassier than the
  whole). `analysis.rs` serves a composed asset's rhythm from `ScoreRhythm` (below the providers) instead of
  `FfmpegRhythmAnalyzer`.
  **Sound effects** (`project/sfx.rs`, tests in `sfx_tests.rs`; the split again): an asset carries **`Asset.sound_effect`**
  (`SfxSpec`, a `sound_effect` JSON column, schema v19). `SfxPlacement {spec (flattened), at, volume_db?, track_id?}` is flat on
  the wire; `deny_unknown_fields` cannot be combined with `flatten`, so `Deserialize` takes `at` / `volume_db` / `track_id` and hands the
  rest to `SfxSpec` (which refuses an unknown field and names it). **`at` is where the effect's hit point lands** (`model::sfx_anchor_s`:
  a whoosh's peak, an impact's first transient, a riser's end; `reverse` mirrors it), so the clip starts `anchor` earlier; a start
  before 0 is **cut off the head** (`source_in`, with a 4 ms fade-in) rather than moved — unless it is under 10 ms before 0
  (`SFX_HEAD_SNAP_S`), when the clip starts at 0 whole and the hit lands that late (a transient is its first milliseconds; the cut
  and the fade over it would take it) — and a hit that would leave under 20 ms of sound is refused naming the time it can land
  (rounded **up** to the hundredth it shows, and compared within 1e-9, so the time named is accepted). `model::sfx::span` is
  that one rule: `span_for` places by it and the suggestions' `lands` asks it. `sound_effects_inputs(&[SfxPlacement]) -> SfxPlan` under the lock: 1..=256
  placements, each spec valid (the error says `effects[i] (kind): …`), `at` finite and ≥ 0, `volume_db` −60..=12, a named track an
  existing **unlocked audio** track — all against the **working timeline** — and **last the placement is rehearsed**
  (`check_sfx_fits`: stand-in assets of the renders' lengths through the same `put_sound_effects`, then `ripple_lanes` when
  `ripple_active()` and `check_own_lanes`, the music rehearsal's shape), so a clip that would land on another clip of its named track
  is refused with edit_timeline's words before anything renders; the plan spells every spec out (`SfxSpec::resolved`: the length in
  whole milliseconds, clamped to the kind's range) and defaults the gain. → static `synthesize_sound_effects(&plan, cancel) ->
  Vec<Asset>` (lock released; one render, probe and asset per distinct spec; named `SFX: Whoosh`; `synthesize_sound_effect` for one) →
  `place_sound_effects(&assets, &plan) -> Vec<SfxPlaced>` under the lock (`SfxPlaced {clip, asset, hit}`: the clip, the asset it plays **as stored** — the same render put on twice is one row, so this is the first placement's, not the fresh copy a caller rendered — and the timeline second its **hit really falls on**, read through `Clip::source_to_timeline`, which is `at` except that a start under `SFX_HEAD_SNAP_S` before 0 is put at 0 and the hit lands that much later; `apply_sound_effect_update` returns the same): each asset must be the render of its planned spec (the same
  check as `apply_sound_effect_update`'s, naming `effects[i] (kind)`); the assets are stored **inside** the `edit_timeline` closure (a
  refused placement stores nothing, an agent's stages with its assets landing at once) and the whole batch is **one** `Add sound
  effects` revision (`Add sound effect` for one). **Lanes**: with no `track_id` an effect goes on the first **unlocked** audio track
  named `FX` (`SFX_TRACK`), `FX 2`, `FX 3`… (in that numeric order) whose clips leave `[start, end)` free — touching is not an
  overlap, the effects placed earlier in the same batch count — and otherwise on a new audio track at the end of the list named
  with the first number no audio track has (a locked `FX` is skipped, never used). The batch is placed in the order given, so the
  lanes depend on it (suggestions are sorted by time). `update_sound_effect_inputs(clip, &spec, volume_db?) -> SfxUpdate` → static
  `synthesize_sound_effect` → `apply_sound_effect_update(&asset, &update)` is the reshape: the clip is on an unlocked audio track and
  its asset has a `sound_effect` (else "that clip is not a sound effect"); one `Edit sound effect` revision keeps the **hit point's
  timeline position** (read from the clip as it stands when the swap is made, through `Clip::source_to_timeline`, so a trimmed or
  slowed clip is read right), the id, gain (unless `volume_db` is given), fades, audio effects and keys, and plays the whole new render
  at normal speed (trim and speed reset, as `Recompose music` does); it goes through `edit_timeline`, so ripple applies and without it
  a longer render that would run into the next clip is refused with nothing stored (the inputs rehearse it too).
  `preview_sound_effect(spec, cancel) -> PathBuf` is the audition: a render and no edit, written to the pruned *cache* dir
  (`engine-media.md`), not beside the effects in the data dir. `add_sound_effects` and `update_sound_effect` run the three steps with
  `&self` held for the whole of it and are `#[cfg(test)]`; the surfaces render with the lock released. An `#[ignore]`d test drives the real engine and ffprobe end to end.
  **Suggestions**: `suggest_sound_effects_inputs() -> SfxSuggestInputs` (under the lock: the **working timeline**, so an agent sees its
  own proposal, every asset, and the cached `AssetAnalysis` of the assets the cut uses — scene changes, transcript words, music
  structure; nothing is analysed) → pure `model::suggest_sound_effects(&inputs, &SfxSuggestRequest)`; `suggest_sound_effects(&req)`
  does both. A read: no revision. Each `SfxSuggestion.placement` is an `SfxPlacement` as `add_sound_effects` takes it (no `track_id`:
  the lanes allocate, so a riser and its impact land on `FX` and `FX 2`), and a test feeds them back. The rules are in `core-model.md`.
  `separate_stems_media(asset, progress, cancel)` (static, lock released) separates and
  probes the four stems; `place_stems(source, stems, clip?)` stores them (reusing
  imported ones) and, with a clip, lays each on a new audio track named after it at the
  clip's span/speed/gain and switches the clip's own sound off (audio clip disabled,
  picture `source_audio` off; a picture whose sound is on a linked clip is refused).
  **Animated SVG titles** (`add_svg_overlay(SvgSource, start, end?, SvgLayout)`,
  `update_svg_overlay(id, SvgOverlayPatch)`, `remove_svg_overlay(id)` — each one
  `edit_timeline` revision, so an agent's stage; see `core-model.md` for the model).
  **Parsing costs up to ~1.7 s, so a surface does it before it takes the project lock**:
  `SvgSource::check() -> Result<SvgChecked>` (`Custom(SvgDoc)` / `Preset`, params checked) then
  `Project::add_svg_overlay_parsed(SvgChecked, start, end?, SvgLayout)`, and `SvgOverlayPatch::check() ->
  Result<Option<SvgDoc>>` (exclusivity, params, finite times, the artwork parsed) then
  `Project::update_svg_overlay_parsed(id, patch, doc)` (a `doc` replaces the artwork and `patch.svg` is not
  parsed again; with `None` a `patch.svg` is still parsed, which is all `update_svg_overlay` is). The plain
  `add_svg_overlay` / `update_svg_overlay` are the check plus the parsed one and are `#[cfg(test)]`: no surface may
  parse under the lock, and none does (`lib.rs` and `mcp.rs` call the `_parsed` pair). `start` and `end` are held
  to `MAX_SVG_SECONDS` (24 h) on add and update (`check_svg_span`; `SvgOverlayPatch::check_cheap` refuses it before the lock).
  `SvgSource` is `Custom(String)` (parsed through `SvgDoc::parse` *before* the edit closure, so a
  bad document, a root that is not `<svg>`, no size or a cap exceeded is an `InvalidArgument` and
  writes no revision) or `Preset(SvgPreset)` (`svg::check_params`, then generated inside the
  closure for the *working* timeline's `preset_frame()`). Both return `SvgOverlayResult {overlay,
  warnings}` (what the sanitiser / SMIL reader could not honour). The end defaults to the
  document's `natural_duration` held to 2–30 s, else four seconds; placement is checked finite
  and sane (`check_svg_rect`; opacity 0..=1); a 51st title is refused; `Error::SvgOverlayNotFound`.
  An update's `svg` converts a preset to custom, its `preset_params` re-fills a preset and its
  `preset_kind` makes it another kind (both refused on custom art; `svg` is exclusive with either;
  both together are one edit; the id, name, timing, placement and draw order stay), and **a preset
  is re-made whenever its length changes** — a move that keeps the length keeps the artwork.
  `SvgDoc::default_span` (natural duration held to 2–30 s, else 4 s) is the end an add defaults to,
  also what `preview_svg_overlay` takes as a draft's length. `set_delivery_format` re-makes every preset for the new frame.
- **Motion templates** (`template/`, `project/templates.rs`; plan: `.claude/plans/motion-templates.md`). A
  template is an animated SVG title packaged with the fonts it needs and **controls** (a tagline, a brand
  colour, a logo) that change it without opening the artwork; it lives in a per-user library and is
  applied to any project. `SvgOverlay.template: Option<TemplateInstance>` (`template_id`, `name`,
  `controls`, `values`; absent from the JSON when `None`, so a project without templates stores the bytes it
  always did) is all a title remembers; **its artwork is its own `svg`** (a value is spliced into it, never
  kept beside it), and **`values` is read back from that `svg`** after every change (so it cannot drift;
  `image` controls are left out, their `data:` URL being in the `svg` already). A project never reaches
  back into the library: applying copies the SVG into the title and the fonts into the project.
  * **Format** (`archive.rs`): `.kerftemplate` is a zip of `manifest.json` (`format: "kerf-template"`,
    `version: 1`, `id` a lower-case UUID, `name`, `description`, `duration`, `width`, `height`,
    `controls`, `fonts`), `title.svg`, `fonts/*.ttf|otf` (≤ 8 MiB each, ≤ 16) and `poster.png`. Read into
    memory **by known names only** (never extracted: no entry name becomes a path); first the central
    directory is checked — ≤ 64 entries, every name plain (no `..`, `/` start, `\`, drive, NUL) and
    unique, no encryption, **the declared sizes summed ≤ 32 MiB** (a zip bomb deflates to kilobytes, so
    the declared size is what counts), no entries sharing bytes (`has_overlapping_entries`) — then each
    entry is capped (manifest 256 KiB, title 128 KiB, poster 4 MiB, font 8 MiB) and must be exactly as
    long as its header says. Unknown entries are ignored. The manifest's `format` and `version` are
    looked at before the rest is parsed: a newer version is refused as "made by a newer Kerf", an older one
    is brought forward by `model::UPGRADES` (`UPGRADES[i]` rewrites the JSON of version `i + 1` into `i + 2`;
    `VERSION` is `1 + UPGRADES.len()`; append one per format change) as it is read — a library file keeps its
    bytes. **A manifest field this build does not know is refused** (`unknown_field`, by its path, a `null`
    counting as absent) rather than dropped, so a format change must bump the version. A font must be a plain sfnt (`fonts::check_font`: not a `.ttc`, `fontdb` can parse it)
    and its manifest family becomes the family the file really is; **one whose `OS/2` `fsType` does not
    allow embedding (`fonts::embedding_allowed`: restricted licence 0x0002, preview & print 0x0004, bitmap
    only 0x0200) refuses the whole file** — when a file is read, so `import` and `get` both — as a font that
    cannot be read does: `save` leaves such a font out with a warning, and a file that carries one anyway
    was made elsewhere, so dropping it would hand back a template that draws other than the one sent. A poster that is not a PNG under
    2048 px is no poster. `to_bytes` is deterministic (fixed timestamps and order). The library is
    `dirs::data_dir()/kerf/templates/<id>.kerftemplate` (`KERF_TEMPLATES_DIR` overrides, read on every
    call).
  * **Controls** (`model.rs`, `validate.rs`, `values.rs`; JSON snake_case, mirrored in `types.ts`): `kind`
    `text` / `color` / `number` / `font` / `image`; `targets: [{element: <id>, attribute?}]` (`attribute`
    required except for `text`; a colour writes one of `fill stroke stop-color flood-color
    lighting-color color`, a font `font-family`, an image `href` / `xlink:href`; never `id`, `class`,
    `style`, a link or `on*` / `xmlns*`); `min` / `max` on a number only. Control ids are
    `[A-Za-z][A-Za-z0-9_-]{0,63}` and unique; at most 64 controls, 16 targets each. **Save-time
    validation** (`validate_controls`, run by `Template::validate` on the sanitised title): every target
    element exists exactly once, has the attribute (a `text` control aims at a `text` / `tspan` /
    `textPath`, an `image` one at an `<image>`), no two controls write the same place, and a text
    control's element holds no other control's target. **Values** (`apply_values`, pure, partial — only the
    named controls change; an unknown id is refused): text ≤ 2,000 characters, no control characters (`\r\n` and a lone `\r` become `\n` first; **any** value over the
    title's 128 KiB is refused before it is decoded or copied to a target);
    colour `#rgb[a]` / `#rrggbb[aa]` / a name `svgtypes` knows (bare letters, not
    `engine::valid_color`: that is FFmpeg's table, which has no `transparent`) / `none` / `currentColor` (no `@`, no `0x`, no function); number finite, within the bounds, written in plain
    decimal (**unitless**: `5px` is refused); font ≤ 64 characters of letters, digits, space, `- _ .`
    (an unknown family is a *warning*, the title draws in Geist); image a `data:` URL that passes
    `images::check_href` (the 16 Mpx header rule). Values are **spliced by byte range** (`svg::splice`,
    roxmltree ranges; text escaped `& < >`, an attribute escaped for its own quote; two edits on the same
    bytes are an error). **A `text` control sets the element's own text, not its contents**: the value goes
    into the first run of direct text (text and CDATA between the element's children), the other runs are
    emptied, and every child element, comment and processing instruction stays — a SMIL `<animate>` /
    `<set>` or a styled `<tspan>` inside the element survives (an element with no text gets it just before
    its end tag, `<x/>` is opened). `read_values` reads those same direct runs, so the value shown is the value
    a set writes (a word inside a `<tspan>` is its own control's). **The result then goes through
    `SvgDoc::parse`** (the sanitiser has the last word). An animation that animates the same attribute keeps its own values: a control sets the base.
  * **Text as glyph outlines** (`svg/outline.rs` on the text engine `text/`; plan phase 2). `Template::prepare` and
    `TemplateEditInputs::prepare` splice the values into the title's **text form** (`svg::restore_text`), sanitise, then
    `SvgDoc::outlined(db)` sets each `<text>` it can as glyph paths with the fonts the title would be drawn with
    (`fonts::svg_fontdb_with(template fonts)` on apply, `fonts::snapshot_for([svg]).db()` on a values change) and reads the
    result again. **The form is reversible**: the element is renamed `<g data-kerf-text="">` with every attribute, text run,
    `<tspan>` and animation still in it (none draws inside a `<g>`), plus one generated last child `<g data-kerf-glyphs="">`
    (an invisible `fill="none" stroke="none"` path of usvg's metric bounding box, so a filter / mask region measured on the
    group does not move, then a `<path>` per glyph; a span with its own paint gets a `<g>` with that paint around its
    glyphs). `restore_text` renames it back and drops the generated child, byte for byte. So `read_values` / `apply_values`
    work unchanged, `build_template` and `element_ids` restore first (a template and the save dialog see `<text>`), and the
    kept `font-family` keeps the fonts in the project while the controls can set the text again (`collect_unused_fonts`
    unchanged). A title draws the same with or without its fonts installed. **It draws what resvg drew** — the engine lays
    one chunk out as usvg does (font query plus `serif` fallback, per-character fallback faces, kerning on unless CSS
    `font-kerning: none` or `kerning="0"`, letter spacing after every cluster but the last and not in cursive scripts, word
    spacing, `wght` / `wdth` / `ital` / `slnt` and auto `opsz` variations, `dominant-baseline`, usvg's white-space
    trimming, its cascade through `simplecss`), pinned against usvg's glyph origins and bounding box and against the
    picture (`svg::outline` tests). **What only outlines honour**: SVG 2 `inline-size` wraps (UAX #14, greedy, lines on the
    anchor) and `white-space: pre-line` breaks at a newline, one `line-height` apart (`normal`: the face's ascent, descent
    and gap). **Anything else stays text**, drawn with its font as before: positioned or nested `<tspan>`s, `textPath`,
    `dx` / `dy` / `rotate` / `textLength` / an `x` list, a text inside `<clipPath>`, right-to-left or vertical text,
    decorations, small caps and other font features, `font-variation-settings`, a `context-*` paint or a `url()` one
    measured on the bounding box (every glyph would be its own; a gradient or pattern in `userSpaceOnUse`, its own or the
    first an `href` chain gives, is drawn the same and outlined), dashes, an animation of a layout property on it or an ancestor (or of anything but
    paint / opacity / visibility / display / transform on itself, or of a span), a `<style>` rule that would match
    differently once it is a `<g>` (or match a generated element), a character no installed face has, a colour glyph, or
    outlines that would take the title over 128 KiB (nothing is outlined then). A text kept as text that uses `inline-size`
    or `pre-line` is a warning (its lines do not wrap). A text a `<use>` instances (or one inside what it instances) stays
    text, and so does one with non-default `shape-rendering`, a marker, or a stroke under negative `letter-spacing`. A
    text that cannot fit the cap (24 bytes a visible character at least) is refused before it is laid out. A values change
    outlines with the embedded fonts the **new** title names (a font control may name one the old did not).
    `restore_text` refuses a source over the size or nesting cap before parsing it (it reads stored, unsanitised JSON). An
    older build would splice into the hidden runs, so this is schema step v8. MCP's `get_timeline_state` shows the text form.
    The wrap compares each candidate line from running f32 sums of the cluster advances (`text::layout` `Widths`), summed
    directly instead when within `1e-4` of the total of the width (a sum drifts; a break must not flip), and a line's own
    width is always the direct sum.
  * **A text's box and the title's text form** (`svg/text_box.rs`, `project/title_text.rs`; plan phase 2 part 2). A box is
    `inline-size` (the width) plus **`data-kerf-fit="shrink"`** (`FIT_MARK`; absent is `wrap`): a shrunk text is laid out on
    one line (one per `pre-line` newline) and, while its widest line is over the width, everything that follows the font
    size — each run's size, letter and word spacing, a relative `line-height` (a number, `em`, `ex`, `%`; not `px`) — is
    scaled by `width / widest` (up to four passes: the optical size moves with the size), never up. A text kept as text with a
    box says it does not wrap / shrink. `svg::set_text_box(svg, element, &TextBox {width, fit})` writes it on the `<text>`
    with that id (unique; a `<tspan>` or anything else is refused; a width finite, positive, at most `MAX_BOX_WIDTH`): its old
    `inline-size` / fit attributes and any `inline-size` in its `style` are cut, the width written **first in its `style`,
    `!important`** (`inline-size:Wpx !important`: it beats the attribute and any `<style>` rule, and comes before any
    declaration simplecss's tokenizer stops at — `drop-shadow(… rgba(…))`, one with no colon, `--x:…` — which would hide a
    later one; no box where a sheet mentions `inline-size` is `auto !important`, first too), the fit mark at the end of its
    start tag, nothing else moves; refused in `TitleTextInputs::text_box` when a template control targets the text's
    `inline-size` attribute (the box is that control's to set). `fixtures/text-box-corpus.json` (blessed with
    `KERF_BLESS_CORPUS=1 … -- text_box_corpus`) is what the frontend's port replays; `text_box_of` reads it
    back as the cascade weighs it (the `style`'s last `inline-size` first, `auto` none, else the attribute; a sheet is not
    read). `Project::title_text_inputs(id)` (floating or a title clip, any title but a **preset**, which is drawn again from its
    parameters; a template's stored controls checked with `validate_controls_shape`) → `TitleTextInputs::text_box(element,
    &box)` (text form → `set_text_box` → sanitise → outline with `snapshot_for` the new title; a box for a text that stays
    text — in `Outlined::kept` — is an error saying why, taking one away is not) or `::convert(TitleTextForm)` (`outlines`:
    each text that stays text is a warning, `SvgDoc::outlined_counted` / `Outlined::kept` saying why, and none at all an
    error; `text`: the text form, refused for a template title, whose values re-outline it, and for one with no outlines),
    which read a template's `values` back off the new artwork there, outside the lock → `Project::set_title_text_parsed(id,
    prepared, label)`, the "try again" rule of template values. The ops are the user's to make on custom titles and templates
    alike; a box survives a values change (it is in the text form the values are spliced into) and a save as a template
    (`build_template` restores, keeping it). **Custom artwork with a box and no outlines** (`update_svg_overlay` /
    `update_title_clip` / `add_*` with new `svg`) is drawn with its fonts: `SvgDoc::parse` adds `svg::BOX_NOTE` to its warnings
    (for an `inline-size` other than `auto`, written anywhere),
    which `outlined_counted` drops (what it outlines draws its box; a kept boxed text has its own warning) and
    `Template::validate` drops (a template is outlined whenever it is applied). A **template's poster** is drawn from the
    outlined title (`render_poster` outlines with the template's fonts), so a box shows on it, on save and on import alike.
    `user_space_paint` follows an `href` only within its family (gradient to gradient, pattern to pattern), as usvg does.
  * **Text animations** (`svg/text_animation.rs`, `svg/glyph_smil.rs`, `svg/curve.rs`, compiled in `svg/outline.rs`; plan phases 3a and 3b). A `<text>`
    carries its animation as JSON in **`data-kerf-animate`** (single-quoted; `TextAnimation::to_attribute`, `from_attribute`
    refuses an unknown field, a wrong type, a number out of bounds or an animation that changes nothing). It is **data, not
    SMIL**: the outline pass (`Template::prepare`, `TitleTextInputs`, `SvgDoc::outlined`) compiles it, so the attribute stays on
    the `<g data-kerf-text>` and `restore_text` drops the generated animation with the rest of the glyph group (the text form is
    unchanged byte for byte), a template saved from an animated title carries the attribute, and applying it plays it. The
    model is an After Effects text animator: a **range selector** (a window `start..end` as fractions of the text, slid from
    `offset.from` to `offset.to` over the animation with an `easing`, and a `shape`: `square`, `ramp_up` / `ramp_down` — which
    hold 1 / 0 beyond the window, so a unit the window has passed is fully animated —, `triangle`, `round`, `smooth`) gives
    each **unit** (`by`: character, word, line; spaces are not units; a unit sits at `(i + 0.5) / n`) an amount 0..1 that moves
    with time; a **wiggly selector** (`rate` a second, `min`..`max` in -1..1, `correlation` 0..1 between units, `seed`; seeded
    smooth value noise from a splitmix64 hash, so it is the same on every machine and export; faded in and out over
    `min(0.25, duration / 4)` s so the text comes to rest) multiplies it; **properties in em** (`x`, `y`, `rotation` degrees,
    `scale`, `opacity`, `blur`, each the value at an amount of 1; the neutral ones leave the text as it is and at least one must
    differ) are applied at that amount. `delay` / `duration` (0..30 / 0.05..30 s) place it on the title's own clock; the title's
    default length follows `SvgDoc::natural_duration`. **Compiled** (`glyph_smil::wrap`, per unit): the amount is sampled every
    1/120 s, reduced by Ramer-Douglas-Peucker to the points a straight line stays within 0.4 % of an em of movement or blur, 0.2°
    and 0.4 % of scale or opacity (one 8-bit level) of (a hard `square` edge stays a step one cell wide; all of a unit's
    properties share the points and one `keyTimes`). **At most 96 points, in one pass**: the stretch furthest off its chord is
    split first (a heap, each stretch read once) until every one is within tolerance or 96 points are kept, so a simple signal
    gets exactly plain RDP's points and a noisy one (a wiggle with more new values, rate × duration, than 96 points can draw: hundreds) keeps the 96 that
    cut its worst errors. **Never loosen the tolerance to fit**: an earlier version did, past the
    noise's amplitude, and a long or fast wiggle compiled to *no* animation; a channel `varies` against the real tolerance. **Work
    cap**: a document's units are sampled at most `MAX_WORK` (3 M) times in all, a unit costing its grid (up to 7,201: delay +
    duration ≤ 60 s), **and once more for each different curve on a property the animation changes** (`glyph_smil::unit_work`: a
    spring is an `exp`, a `sin` and a `cos` an amount, a speed curve solves a cubic) — 416 units of the longest animation with no
    curve, 208 with one, ~0.6 s in release — else the text stays text with a warning; the 128 KiB
    cap usually ends a heavy one first. Written as a `<g>` round the unit's paths holding `animateTransform`
    (translate, rotate, scale, `additive="sum"`, in that order), `animate` on `opacity` and, for blur, a `<filter
    filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">` with its `feGaussianBlur` and an `animate` of
    `stdDeviation` (the region is the unit's ink and 2.5σ and a tenth of an em around it, in the group's own coordinates, so it
    moves with the unit; ids `kf-blur-N` skip any the document has). **Rotation and scale turn about the unit's centre** (the
    middle of its ink, 0.35 em above its baseline), so when either is in use the unit's paths are written relative to it under
    `translate(cx cy)`. A property that does not change over the animation is an attribute (`transform`, `opacity`), not an
    animation; a unit the amount never reaches gets no group. A text with an animation and a `<style>` rule that could match
    what it generates (`El::Anim` in the cascade), an unreadable attribute, more than 600 units, more than the document's 2,000
    animations or more bytes than the 128 KiB cap leaves, **stays text** with a warning saying its animation does not play
    (`Outlined::kept`, like a box); custom artwork with the attribute and no outlines says `svg::ANIMATE_NOTE`, which
    `outlined_counted` and `Template::validate` drop. **`TitleTextInputs::text_animation(element, Option<&TextAnimation>)`**
    (`svg::set_text_animation` on the text form, then outline; refused when a template control targets the attribute; a text
    that stays text is an error saying why, and so is a title with nothing set as outlines (outlines that did not read back —
    `outlined_counted` falls back to the un-outlined title then, count 0 — or nothing to draw: "nothing in the title could be set as outlines"); taking an animation off a title that was never outlined leaves it so) → `set_title_text_parsed`,
    the box's lock-free shape; `svg::text_animation_presets()` lists the **eight presets** (rise, fade in, typewriter, pop, blur
    in, spin in, drop in, wiggle: plain `TextAnimation`s, copied onto the text and referred to by nothing). `fixtures/text-animation-corpus.json`
    (`KERF_BLESS_CORPUS=1 … -- text_animation_corpus`) is what the frontend's `withTextAnimation`, `animationJson`, `parseAnimation`
    and presets replay (`parses`: attribute JSON and what `from_attribute` makes of it; serde refuses a `7.0` or `1e3` seed, which
    `JSON.parse` cannot tell from `7`, so `parseAnimation` reads the raw token; a repeated key it does not refuse). `#[ignore]`d `svg_rendered` tests export a typed and a wiggling blurred text through the real ffmpeg
    (each frame is its still, letters arrive in order, a seeded wiggle is the same twice, a spring grows past its size and settles). No graph change, no golden family.
    **Curves (3b, `svg/curve.rs`)**: `curves` {x, y, scale, rotation, opacity, blur}, each an optional `Curve` (`{"kind":"speed",
    out_speed, out_influence, in_speed, in_influence}` or `{"kind":"spring","bounce"}`, read strictly), shape how a property travels
    between the text as drawn (amount 0) and its value (amount 1). **Written for a unit settling into its place**, the way every preset
    runs (the amount falls 1 → 0): `Curve::progress(a)` is how far along the path the property is when it is `a` of the way (0 at its
    value, 1 at rest, free to go beyond either), and the factor on the property's change is `1 - progress(1 - amount)` (`Curve::settle`;
    a negative amount, from a wiggle, is the positive one mirrored; no curve is the amount itself, so a straight animation compiles
    **byte-identical**: checked against the previous build over every preset and extreme properties). So an overshoot carries the property
    through its resting value and back, and a unit leaving its place (the amount rising, `ramp_down`) walks the same path backwards
    (a wind-up first). A `square` window jumps 1 → 0 and a curve has nothing to shape there. **Speed** is After Effects' temporal ease
    normalised to a segment of length 1: speeds in multiples of the average speed (-5..5), influences the share of the segment each
    holds (0.01..1), a cubic Bezier through `(out_influence, out_speed * out_influence)` and `(1 - in_influence, 1 - in_speed *
    in_influence)`, solved for time by Newton with a bisection fallback (x only moves forward). **Spring** is a damped oscillator of
    ratio `1 - bounce` (`bounce` 0.05..0.8: a sixth of the way past rest at 0.5, five swings at 0.8) stretched to be a thousandth
    of its swing at the end, the remainder spread linearly so it ends exactly at rest. **Bounded by construction**: a curve may carry
    a value past the one the animation gives it, so each sample is clamped to its property's own bound (`MAX_MOVE` 20 em, `MAX_TURN`
    3600°, scale `MIN_SCALE`..`MAX_SCALE` 10, blur 0..1 em, opacity 0..1 as SVG clamps it), and a curve cannot produce a non-finite
    number (`progress` falls back to the straight line on one). The compiled points are the same sampling and the same ≤ 96-point
    simplify, so a spring takes a unit from ~8 points to ~30 (23 characters of `rise`: 15 KB straight, 20 KB sprung; `spin_in` 21 →
    30 KB). `TextAnimation::with_motion_curve(Option<Curve>)` puts a curve on the x, y, scale and rotation the animation **changes** (and
    none on the others; opacity's and blur's stay: a spring on a fade only trembles under 1) and refuses one for an animation that
    changes none; `motion_curve()` reads back the shared curve (or a mix). `curve_presets()`: linear, ease_in, ease_out, ease_in_out
    (Easy Ease thirds), overshoot (about 11 % past), spring (bounce 0.5). The eight animation presets are unchanged (no curves). The
    corpus carries the curve presets, `with_motion_curve` / `motion_curve` over six animations × every curve, and curve `parses`.
  * **Lock-free shape.** The zip, the fonts, the sanitiser and the poster are all outside the project lock.
    Apply: `TemplateLibrary::get(id)` (or any `Template`) → `Template::prepare(&values)` →
    `PreparedTemplate` → under the lock `Project::apply_template_parsed(prepared, start, end?, SvgLayout)`.
    The end defaults to `start + manifest.duration`; `SvgLayout` places it (the whole frame) and may
    rename it (the template's name); one `Add template title “Name”` edit through `edit_timeline` (an
    agent's is staged). Set values: `Project::template_edit_inputs(overlay)` (reads
    `working_timeline()`) → `TemplateEditInputs::prepare(&values)` → `Project::set_template_values_parsed`,
    one `Set template values` edit that **refuses a title that changed since it was prepared**. The
    controls a title stored are checked again (`validate_controls_shape`, in `template_edit_inputs` and in
    `prepare`) before they are trusted to say where a value goes, and **no values is an `InvalidArgument`**
    (`prepare` refuses it) rather than a revision that changed nothing — every surface gets that one answer. The
    plain `apply_template` / `set_template_values` are `#[cfg(test)]`, like `add_svg_overlay`. An
    `update_svg_overlay` with `svg` replaces the artwork and so **ends the template** (the controls point
    into the old one); a rename or a move keeps it. The diff says `Tagline “A” → “B”` for a values change.
  * **Library** (`library.rs`, app-level — not a timeline edit, not undone, not staged): `list()` reads only
    each manifest, sorts by name, and returns the files that did not read in `problems` instead of
    failing; a file is only listed if its name is its manifest's id **and its extension is exactly
    `.kerftemplate`** (`path_of` writes no other, so what is listed is what `get` / `delete` / `export` reach);
    it also removes a `.kerf-tmp-*.tmp` file older than ten minutes (the remains of a write that never
    finished). `save(&TemplateSource, request)`
    (`Project::template_source(overlay)` reads the source under the lock; the rest needs no project) builds
    a template (`save.rs`): the controls validated against the title, the size from its `viewBox`, the fonts
    its `font-family` values resolve to (attributes, `style`, `<style>` rules and SMIL `set` / `animate`;
    each family at the weights and slants the document names plus regular, through the **same font
    database the renderer uses** so a project's own embedded fonts are found; Geist and the CSS generic
    families are never embedded; a face over 8 MiB, in a `.ttc`, not installed or flagged **restricted
    embedding** in its `OS/2` `fsType` is left out with a warning) and a poster drawn at half the
    duration with exactly those fonts (`fonts::svg_fontdb_with`). `import(path)` reads and **validates the
    whole file** (the title re-sanitised, the controls checked against it, a missing poster drawn), then
    writes a fresh canonical file — the library never keeps the bytes of the original; an id the
    library has is `already_present` when the content is the same, else the import is kept under a new
    id (`added_as_copy`), never overwriting; a damaged entry of that id is replaced. **The copy's id is made
    from its content** (a version-8 UUID of the template's digest), so importing the same file again finds
    its copy and says `already_present` instead of adding a third. `export(id, dest)`
    copies the library file atomically (a directory gets `<name>.kerftemplate`, a name Windows reserves for
    a device — `con`, `nul`, `com1` ... — gets an underscore in front). Every write is a temp file beside
    the target under a random name, opened `create_new` (a file or link planted there is never written
    through), fsync, rename. `delete(id)`; ids are checked as UUIDs before they become a file name. **The
    library is bounded** — `MAX_TEMPLATES` (500) files and `MAX_BYTES` (2 GiB) in all, checked by `add`
    (so by `save` and `import` too; replacing an entry never grows the count) with an error that says to
    delete some.
  * **Embedded fonts** (`fonts.rs`, `project/templates.rs`): the `fonts` table (`sha256` primary key,
    `family`, `data`; schema v3) holds what the project embeds; `apply_template_parsed` stores a template's
    fonts in the edit's transaction (a font already stored is skipped without being written; a row whose
    bytes do not hash to its key is skipped on read) up to 128 MiB. **A font stays while a title names its
    family and not longer** (`collect_unused_fonts`): a font is kept when the source of a title on the live
    timeline *or on the open proposal* names its family (`fonts::names_family`, a case-blind substring: a name
    in a caption costs one font too many, never one too few), and the rest are deleted **when a proposal is
    discarded (or closed with nothing left of it), on Save As (the project saved and its copy) and when a project is opened** — nowhere else, so
    undo can still bring a deleted title's font back until one of those. Once collected a font is gone: undoing
    to a revision whose title used it, or restoring a discarded proposal, draws that title in Geist until the
    template is applied again. That is what stops a template an agent applied and the user turned down from
    keeping the 128 MiB for ever.
    **Opening a project registers nothing**: `Project::open` only reads its fonts into memory
    (`Project.embedded`), because an opened project may never become the open one (the user cancels,
    `open_project` is refused for unsaved work, Save As's copy fails to swap). **The process's set is replaced
    at the swap** (`replace_with` / `replace_with_saved_copy` → `activate_fonts`, from what the project holds,
    so no table is read under the lock; `activate_fonts` is public for a program that opens one project and
    never swaps), and applying a template adds to it (`register_embedded`); each moves the plan epoch when the
    set changed. The registry is **process-wide** (per thread under `cfg(test)` in kerf-core), so tests in another
    crate that open projects on parallel threads and look at fonts must serialise.
    **A title is drawn with the fonts it names**, not with everything registered: planning a title takes
    `fonts::snapshot_for` (a `FontSet`: the registered fonts whose family the title's source names, with their
    digest and, built on first use, their database), and that one value keys the pictures *and* draws them
    (`SvgSeq::fonts`, `StillSvg::fonts`), so the key cannot name another set than the pictures were drawn with
    however the registry moves between planning and drawing. So a template font held for a proposal's review
    is in no key and no picture of a title that does not name it. **Residual:** a *live* title that names the
    same family (an installed Arial, say) is drawn with the proposal's embedded Arial while the proposal is
    open, since embedded faces win over installed ones and nothing marks a font as the proposal's; it is the
    same pixels as accepting it, and the font goes if the proposal is discarded. The registry's lock is held
    only to swap an `Arc`, never across a build of the font database (a system scan and every face parsed:
    seconds), so `replace_embedded` / `embedded_digest` and the swap under the project lock never wait on
    one. See `engine-cli.md` for how the SVG font database and the picture cache keys follow.
- **Titles on tracks** (`project/title_clips.rs`; the model is `core-model.md` "Generated clips"). The floating titles' lock-free
  shape: the artwork is read before the lock and only placed under it, one `edit_timeline` revision each (ripple, the lane
  check and an agent's staging apply as for any added clip). `add_title_clip_parsed(SvgDoc, start, duration?,
  TitleClipPlacement {track_id?, name?})` (`Add title clip`; the length defaults to `SvgDoc::default_span`),
  `apply_template_clip_parsed(PreparedTemplate, start, duration?, placement)` (`Add template title “Name”`; the template's
  length; its fonts stored in the edit's transaction and held as `apply_template_parsed` does, `hold_fonts`), both answering
  `TitleClipResult {clip, track_id, warnings}`. **Placement**: the named track (must exist and be video; a clip there over the span
  is refused by the lane check unless ripple makes room), else the **lowest** unlocked video track with nothing over the span — an
  end card after the last shot lands beside it on V1, ready for a transition — else a new video track on top named `V{n}`.
  `update_title_clip_parsed(clip_id, TitleClipPatch {name?, svg?}, doc?)` (`Update title clip`) renames or replaces the artwork
  (which ends a template; nothing to change is refused). **Template values on either kind**: `template_edit_inputs(id)` and
  `template_source(id)` take a floating title's id or a title clip's (whose length for a save is `source_out`), and
  `set_title_values_parsed(id, prepared) -> TitleEdited::{Overlay, Clip}` dispatches (`set_template_values_parsed` stays the
  floating-only call). `collect_unused_fonts` keeps a font a title clip names (`title_sources`). Ops that look an asset up for every
  clip skip generated ones (`proxy_waits`, `refuse_removed_media`); ones about a clip's sound say a title has none
  (`detach_audio`, skipped and reported by `detach_audio_clips`; `audio_sync_inputs`; a band balance of a clip). A range for
  `measure_levels` or a mix band balance is checked against `Timeline::untitled_duration` (the cut the pass renders, its titles
  dropped), so a span inside a silent title tail is refused (`range_past_the_sound`) rather than widened to the whole cut. At
  most `MAX_TITLE_CLIPS` (50) titles on tracks: `put_title` refuses the 51st, and the invariant net refuses an op (a split)
  that would make one.
- **Footage index** (`footage.rs` pure, `footage/search.rs` pure, `project/footage.rs` the `Project` half, tests in `footage.rs`,
  `footage/search.rs` and `project/footage_tests.rs`). What the pictures show, written once by whoever looked (an agent, through the MCP
  tools `list_shots` / `set_shot_notes` / `search_footage` / `clear_shot_notes`, `mcp.md`) and searched later. A `ShotNote` is `asset_id`,
  a SOURCE range, a description (<= 500 chars), tags (<= 16 of <= 40, lower case) and `written_at`; the `shot_notes` table is keyed
  `(asset_id, start_secs)`, `ON DELETE CASCADE`, so removing an asset takes its notes. **Keyed by range, never by a scene index**, so
  running scene detection again orphans nothing: `Project::shot_list(asset)` reads the notes and the cached `scene_changes`
  (`AssetAnalysis::done(Scenes)`; none run = the whole asset is one stretch, `scenes_analyzed: false`) and lays them side by side
  (`footage::shots`): every note, plus the parts of each scene range no note covers (a gap under `MIN_SHOT` = 0.25 s is not reported),
  each with a `frame_time` (its middle, ms-rounded) to hand to `get_frame`. **The notes of an asset never overlap**: `footage::paint`
  gives a new note its range and cuts back what it overlaps (a split keeps the text, tags and `written_at` of the old note; a piece under
  `MIN_SHOT` is dropped), `ShotNotesWritten` says how many were `trimmed` / `removed`. `set_shot_notes(asset, &[ShotNoteInput])` is all
  or nothing (`footage::check_notes`: finite, `0 <= start < duration`, `end` <= duration + 0.05 s (clamped), >= `MIN_SHOT`, a description
  that is non-empty and has no control or bidi-override character, <= 200 notes a call, none overlapping another in the call, <= 2000
  an asset; an asset with no picture takes none and has no `shot_list`) in one transaction. A still is as long as it is placed for
  (`shot_length`: its probed length, at least `DEFAULT_IMAGE_DURATION`; the probe reports none or one frame's worth), so it can be
  described as one shot. **It is not an edit**: no revision, nothing staged, not undoable (derived data, like the analysis cache);
  an agent's note lands live even with review on (`a_write_is_no_edit_and_an_agents_goes_in_no_proposal`). A relink to **different
  media** drops the notes with the analysis (`apply_relink_probed`, the same `keep` rule; the relink prompt counts them in
  `has_analysis`); the same media moved keeps them. A row a hand edit made unreadable (no range, tags that are not a list) is skipped on
  read, never an error. **Search** (`footage::search_footage(FootageSearchInputs, &FootageQuery)`, inputs read under the lock by
  `Project::footage_search_inputs`, ranked with it released): the words of the query and of a note fold as `transcript::search::terms`
  does, then lose a plural `s` and a final `e` (`jumps` finds `jump`, `beaches` finds `beach`); small words (`the`, `of`) are looked
  for only when nothing else is left; a note scores 1 per query word in its description and 2 per word in a tag; notes holding every
  word (`complete`) come first, then score, then library order and time; `tags` filter (all must be on the note, folded), `all_words`
  drops partial notes; hits carry `in_cut` (the working timeline's clips, `transcript::search::cut_uses`); `indexed_assets` and
  `assets_without_notes` (count + first ten ids, only assets with a picture) say what the search could not see. Transcript hits are
  not mixed in: paging and ranking differ, so the two tools point at each other.
- **Asset tags** (`project/tags.rs`, tests in `tags_tests.rs`; the model is `core-model.md` "Asset tags"). `Asset.tags` is the
  `assets.tags` JSON column (NULL when empty); a relink or a mark-as-360 rewrites the asset from the stored row, and importing
  a file already in the library returns that asset (`insert_or_get_asset`), so tags survive both. `edit_asset_tags(ids, &TagEdit)
  -> Vec<Asset>` resolves every asset and applies the edit to each before writing any (an unknown id, an invalid tag or the
  65th tag refuses the lot), then writes in one transaction with `UPDATE assets SET tags` — no revision. As the agent with
  review on or a proposal open it instead stages one `StagedAssetChange { id: "asset_tags:<asset id>", projection: null,
  tag_edit: Some(edit), summary: "Tag clip.mp4: +location: Cumbuco, -jump" }` per asset. **The held change is a delta, not
  a snapshot**: the agent's edits to the asset composed into one `TagEdit` (`TagEdit::then`: keys and removals add up, an add a
  later edit takes off drops out), run over the asset's tags **as they are when it is read** (`TagEdit::apply_capped`) — by the
  agent's `get_asset` / `list_assets` / `list_tags`, and at accept — so a tag the user added live in between is kept, and what
  would take the asset past 64 tags is left off (the last adds first) rather than failing the accept. An edit that leaves the
  agent's view as it is (same tags, same spelling, any order) stages nothing and pushes no undo step; one that brings the asset back
  to what the library has withdraws its change. `list_tags() ->
  TagSummary` and `list_assets_tagged(&[TagFilter])` read the agent's view. **`assemble_by_tag`** is three steps so the titles
  are read with the lock released: `assemble_by_tag_inputs(&AssembleByTag) -> AssemblePlan` (under the lock: the agent's view
  of the library filtered, sorted within by `imported_at` or name, grouped with `group_by_key`; no asset matching is an error),
  `AssemblePlan::prepare() -> PreparedAssemble` (lock-free: each group's title is a `LowerThird` (overlay) or `FadeUp` (card)
  preset rendered for the working timeline's frame and `SvgDoc::parse`d), `apply_assemble_by_tag(PreparedAssemble) ->
  AssembleSummary` (one `edit_named` revision `Assemble by <key> (N groups, M clips)`, so ripple, the sync lock and an agent's
  staging apply). `assemble_by_tag(req)` runs all three for a caller with no lock. Layout: the first clip starts at the end of
  the picture track (the first unlocked video track) when the plan has any picture, else at the end of the first audio track,
  so a long music bed on A1 does not push the picture out leaving black; a cursor then runs on across groups, so a
  picture-and-sound asset is one clip with its own sound and a sound-only one follows on the first unlocked audio track free
  over its span (a new `A{n}` when a bed is in the way). A **card** is a title clip of `title_seconds` placed first (on the lowest free video track, V1); an **overlay** is
  one over `min(title_seconds, first clip)` of the group's first clip, placed after the clips so it lands on the lowest free
  video track above them. The titles are title clips (`place`, `check_title_room`, the cap of 50 refuses the assembly whole)
  whose preset was rendered once for its span: like custom artwork it is not retimed by a later trim. The untagged group has no
  title. Assets with no stream, or no length, are skipped.
- **Stabilization** (`project/stabilize.rs`; the design is `crate::stabilize`, `engine-cli.md`). `set_clip_stabilize(clip,
  Option<Stabilize>)` is one `Stabilize clip` / `Stop stabilizing clip` revision through `edit_timeline` (so it stages; the
  setting the clip already has is no revision); the
  setting is `check`ed, and a clip on an audio track, a title, a still, a clip with no picture and 360 footage (a spherical
  asset or a reframed clip) are refused with why (`why_not_stabilized`); a locked track does not refuse it (a look). The
  analysis is the heavy-op split without an apply: `stabilize_inputs(clip)` under the lock (the working timeline's clip, its
  **original**, the picture's source window with its tail, `RANGE_MARGIN` 2 s either side held to the file, at most
  `MAX_ANALYSIS_SECONDS`, the picture's `lead`) → the static `analyze_stabilization(job, progress, cancel)` (nothing to do —
  `Ok(false)` — without vid.stab or when an analysis of the same file already covers the clip; else `measure_motion` in the
  background lane and `stabilize::store`), so a trim or split inside the window needs no new analysis.
  `stabilization_status_inputs(ids?)` (the named clips, else every stabilized one) → static `stabilization_statuses`: `off`,
  `unsupported`, `basic` (no vid.stab: `deshake`), then this session's job (`queued`, `analyzing`), else `ready` when a stored
  analysis of the original covers `source_in..source_out`, else the job's `failed`, else `missing`. `review_inputs` carries
  `stabilization_status_inputs(None)`, and `review`'s `unstabilized` check reads the statuses with the lock released.
- `analysis.rs` — transcription / scene / silence / rhythm are **pluggable traits**
  (`Transcriber`, `SceneDetector`, `SilenceDetector`, `RhythmAnalyzer`). Real impls
  now exist:
  `FfmpegSilenceDetector` / `FfmpegSceneDetector` (CLI engine, always available —
  scene detection decodes hardware-accelerated and scores at 640px, the metric
  being resolution-normalized; **from the asset's ready proxy** instead when
  `Project::scoring_proxy` finds one, see below), `FfmpegRhythmAnalyzer` (onsets + tempo +
  speech/music class from **one** PCM decode — they used to be three traits, each
  re-decoding the whole file), `WhisperFilterTranscriber` (the ffmpeg `whisper`
  filter, always compiled) and
  `WhisperTranscriber` (in-process, `whisper` feature); `NullAnalyzer` is still the
  fallback. `Transcriber::transcribe` takes a `ProgressFn` *and* a `CancelFn` —
  alone among the providers, because it can download a model and then run for
  minutes, which is both the only step worth reporting on and the only one worth
  being able to give up on.
  **Analysis runs in steps, one kind at a time.** `AnalysisKind` (`silence`, `scenes`,
  `loudness`, `rhythm`, `transcript`; `parse_list` takes the names an agent tries and `all`) is
  what an analysis is made of: `analyze_asset_steps(asset, kinds, progress, cancel)` runs only
  those, in pass order, and returns a `StepsRun` — a **patch** holding what the finished steps found
  (with those kinds in `patch.ran`), the steps that failed with why, and whether it was cancelled.
  `Project::merge_analysis(&patch)` folds it into the cached `AssetAnalysis` and leaves every other
  kind as it was (`AssetAnalysis::merge`); a step that is cancelled or fails caches **nothing**, a
  failed step no longer discards the ones that finished, and a run where every step failed is an
  error. `AssetAnalysis.ran` records which kinds completed, the only way to tell "ran and found no
  silence" from "never ran"; an analysis cached before it existed (no `ran`) counts a kind as done
  when it has data (`AssetAnalysis::done`, mirrored in `analysis-steps.ts`). `analysis_status`
  reads one `AnalysisState` per kind — `done`, `running`, `failed` (the session remembers the last
  failure per asset+kind, cleared by a later success), `off` (switched off in Settings, the master
  off, or no speech backend) or `not_run` — and `Project::analysis_statuses` all assets.
  `AutoAnalysis` (master `enabled` + one flag per kind) is the process-wide set behind
  Settings › Analysis; it replaces the old transcribe switch, which swapped in the null transcriber for
  *every* pass. Now the step set decides: `analyze_asset_steps(None)` runs `default_kinds()` (the
  per-kind toggles, minus transcript without a backend), a named list runs exactly that — so an
  agent cannot fetch a speech model for someone who turned transcription off, and a user can still
  transcribe one clip by hand. Transcribing with no backend is a failed step, not an empty
  transcript. **Word timings and speaker labels are part of the `transcript` step**, not a sixth
  kind: no model, one 16 kHz decode and a few seconds of DSP per hour next to minutes of inference,
  so they always run with it (reported as `transcribe` with the detail "timing words and labelling
  speakers") and per-kind status stays five kinds — `transcript` done means words and speakers were
  attempted. A transcript cached before (no `words`, no `speaker`) still reads as done; readers
  estimate its words on the fly (`transcript::words_of`), and `refine_transcript` adds them without
  re-transcribing: `Project::transcript(asset)` under the lock → static `refine_transcript_media` →
  `Project::store_transcript(asset, read, refined)` (a merge with `ran = [transcript]`, refused when the
  cache no longer holds `read`, so a refinement never overwrites a newer transcript). `speaker_ranges(asset, speaker?,
  join_gap)` (errors naming the known speakers for an unknown one, or when nothing is labelled) and
  `filler_words(asset, fillers)` (default um / uh / … / you know, phrases matched across words of one
  line) read it by word bounds. `transcript_search_inputs(asset_ids?)` is the locked half of a library-wide search
  (`transcript::search`, `engine-media.md`): the assets in library order, each one's analysis row as the stored JSON
  (unparsed — parsing is most of the cost) and the working timeline; an unknown id is `AssetNotFound`. **What a request runs** is `resolve_steps(asset, requested)`: a file with no audio is
  not asked for silence, loudness, rhythm or speech (silent b-roll used to get a failed transcript
  chip and an error toast on every import), a synthesized sound effect (`Asset.sound_effect`) keeps only silence and loudness
  (`AnalysisKind::fits_effect`: whisper would invent words over a whoosh, and it has no picture or beat), a still has nothing to
  analyze, and an empty answer is
  an `InvalidArgument` that says why (everything switched off; a silent file asked for its speech)
  rather than an empty run. `analyze_asset_steps` runs in the background lane of the heavy-job queue
  (`engine-cli.md`), announces `waiting`, can be stopped while queued, and hands the patch so far to
  `on_step` after each finished step so the adapter merges it then. `Project::analyze_asset` is the
  convenience over all of it.
- `proxy.rs` — preview proxies as something the user can see and steer. Settings the engine reads
  (`ProxySize`: 0 / 720 / 1080 / 1280, lenient on read; **a change of size cancels every queued or
  building proxy** — they are at the old width — and the adapter queues what is missing at the new one; `PreviewSource`: `auto` / `original` /
  `proxy_only`, unknown reads as `auto`; size 0 forces the original; **`ProxyEncoder`**: `software` (default) / `fast_gpu`,
  the opt-in **Fast (GPU)** proxies, an app setting (`proxy_encoder` in `settings.json`, not the `.kerf` file, so no
  `MIGRATIONS` step; an unknown name is an error in the type and the default in the settings file, which keeps the stored
  text; atomic mirrored into `engine::set_proxy_fast_gpu`; turning it on starts the machine's check in the background and
  re-arms a pipeline that stopped working; switching it rebuilds no proxy, Rebuild does; **`fast_gpu_status()`**: `{ available,
  checked, pipeline?, reason? }`, cheap, cached, never blocks, `not checked yet` until the background check is done),
  `ProxyStatus` per asset
  (`not_needed` for a still or audio-only, `off` with a reason, `missing`, `queued`, `building`
  with a fraction and ETA, `ready` with bytes, `failed` with the reason), and the queue: `queue_auto`
  (an import or project open — skipped for stills, when proxies are not wanted, for a deleted
  proxy, one somebody cancelled this session and one already on disk), `rebuild`, `delete`, `build_next`, `cancel`, `cancel_all`,
  `pause` / `resume`, `rerank`, `queue` (**The proxy line**, below). **The registry holds only
  what is in flight** (queued / building / failed this session); *ready* is the file on disk —
  what `ready_proxy` and the preview themselves ask — so a status cannot claim a proxy the preview
  would not use. Each submission has a generation; a worker only touches its own entry, never the one
  a rebuild put in its place. The adapters pass a `Notify` that turns each change into the
  `proxy-progress` event. A job stays `Queued` until it holds the machine's slot (its first report is
  0.0), and a *manual* Rebuild's progress shows under Always original, which builds none by itself.
  The queue has one worker, or two while **Fast (GPU)** is on and not ruled out (`KERF_PROXY_WORKERS` overrides;
  `workers_for`, read each time a worker looks for a job, and woken by `set_proxy_encoder`): the x264 encode is on the cores'
  one slot, so a second worker for it would only be an encode already past its ffprobe (the estimates know it:
  `Pipeline::parallelism`, software 1, gpu `min(workers, MAX_GPU_JOBS)`), where a fast build takes one of the hardware's
  two (`engine-cli.md`, "A proxy is x264 unless the opt-in Fast (GPU) pipeline builds it"). **`Pipeline`** is `software` or
  `gpu` (serde `gpu`); a job is queued under the one `predicted_pipeline` says (the setting on and the machine's check not
  having said no) and relabelled by the encode as it takes its slot (`ProxyRun::pipeline`: twice for a proxy whose GPU
  build failed and was built by x264, whose time then counts toward the software rate); a change of the setting relabels
  what waits. Estimates are per pipeline (`snapshot`): each pipeline's jobs are timed by its own rate and room, so
  `ProxyQueue.pipeline` / `rate` are those of the job at the head of the line (else of what a new job would be). A worker's per-job run is `catch_unwind`-guarded (`run_guarded`): a panic marks that job `Failed`
  and the worker takes the next one. A deleted proxy is remembered **in the project** (`Project::proxy_declined`,
  meta key `proxy_declined`, a list of asset ids; not an edit) so the next open does not build it
  again; a rebuild forgives it. Under **Proxy only** `Project::proxy_waits(from, to)` names the clips
  in range with no ready proxy; the GUI preview commands refuse to decode the original for them, an
  agent's reads do not ask. Export never reads a proxy whatever any of this says.
  **Analysis takes a ready proxy too** (`Project::scoring_proxy` for `FfmpegSceneDetector`,
  `Project::sheet_proxy` for `decode_contact_sheet` / the `skim_asset` sheet; pure
  `resolve_analysis_proxy`): the same `preview_source` rule (Always original, or size Off, reads
  the original; a proxy still building is not waited for, analysis already queues behind the proxy
  lane) plus `engine::proxy_fidelity` — an MP4 / MOV / Matroska source for times, also SDR
  YCbCr (not RGB) for scene scores (`engine-cli.md` has the exact gate and the measured limits). A proxy that fails to read falls
  back to the original. Smart crop's `salience_map` is not swapped.
- **The proxy line** (`proxy.rs`, `proxy/schedule.rs` the line, `proxy/estimate.rs` the estimates). The workers pull from an
  *ordered line*, not a FIFO channel, because what is wanted first changes after the jobs are queued: an import queues a
  hundred assets before anything is known, and what a preview waits on follows the playhead. Order: **asked for next**
  (`build_next`; asks stack, the latest first) before **a preview waits on it** before **the cut uses it** before the rest,
  arrival order within each (`schedule::Class`, `rank`). `proxy::rerank(waits, used)` *replaces* the last two sets: the caller
  resolves them under the project lock (`proxy::waiting_assets(&Project::proxy_waits(..))`, `Project::proxy_used_assets()` =
  non-generated clips on video tracks of `working_timeline()`), releases it, then calls; an unchanged pair does nothing.
  **A worker takes its job before it holds the machine** (the encode waits behind an export in the proxy lane), so a job a worker
  has but has not started **steps back**: the line sets its `give_way` flag when the queue is paused or a job that ranks before it
  arrives or is asked for, the encode's cancel check reads it until the slot is held (`holds_slot`, set at the first report), and a
  `Cancelled` with no `job.cancel` is a step back — `finished` puts the job in the line again with its arrival and ask stamps.
  Without it a Build next or a Pause would wait out an export. Once the encode holds the slot only a cancel stops it. The flags
  are atomics because the gate polls `cancel` *under its own lock*: locks are taken registry, line, gate, never the other way.
  **Pause** lets the encode under way finish and starts nothing new; waiting workers step back and every queued job's
  `cpu::Reservation` is dropped (a paused queue holding them would make analysis wait for proxies that are not coming); resume
  takes them again; jobs may still be queued meanwhile. **Cancel** (`cancel(asset)`, `cancel_all()`, which returns the assets for
  the caller to send their new statuses) takes a job back to *not built*: not `Failed`, its reservation dropped at once (a
  cancelled job used to keep it until a worker reached it), a running encode killed within 0.25 s with its `.part` removed;
  the key goes in a session set `queue_auto` consults, so the next import or project open does not queue it again, and
  `rebuild` / `build_next` forgive it. A change of proxy size or preview source (`abandon_all`) forgets every cancel and drops
  everything, failures included, silently; the user's Cancel all must not forget, or Always original → Auto would not rebuild what
  was cancelled. **`proxy::queue(inputs)`** is the snapshot, taken without the project lock: `jobs` in run order (builds under
  way first), `remaining`, `eta_secs`, `rate`, `pipeline`, `paused`, `waiting_on` (a worker has a job and a foreground job — or an
  analysis, never interrupted — holds the slot, read from the gate by `cpu::proxy_held_up_by`), `failed` (of `inputs`, for a
  Rebuild). **Estimates** are in *pixel-seconds* (width x height x seconds of the source, so a 4K clip is four 1080p ones): the
  rate is pixel-seconds built per wall second per worker, measured from this session's builds over the time the slot was held
  (not the wait for it: the old per-job `elapsed` / `eta` included the wait, so a proxy that sat ten minutes behind an export
  promised hours), smoothed (`SMOOTHING` 0.3) over finished jobs, per `Pipeline`, and a running build past 2% moves it by as much
  of it as is done, so the figure does not jump when it ends. No rate yet is no ETA, not a guess. The arithmetic
  (`finish_times`) is pure: list scheduling over `parallelism` workers, a running build first, an unknown size costing the
  average of the known; a paused queue has a time for the build under way and none for the rest. Each finished proxy logs one
  `info` line (pipeline, source size, media seconds, wall seconds, speed). **Change notification**: `set_queue_listener(f)` once at
  startup; `f` (no payload) is called when jobs join, start, end, are cancelled, the order changes, the pause flips or a failure
  appears or goes — not for progress (the per-job `Notify`) — from its own thread, never under a lock, coalesced (the first change
  at once, a burst as one call after 250 ms); the adapter emits an event and the page reads `queue`.
- `cache_cap.rs` — an **opt-in** ceiling on the regenerable disk caches, for a hosted headless server
  (`kerf-app --headless --cache-max-gb N` / `KERF_CACHE_MAX_GB`; nothing else starts it, so the desktop app,
  settings and stored shape are untouched). **Where caches live:** every one is under `paths::cache_dir()/kerf`
  — the OS cache dir unless `paths::set_cache_dir` (headless `--cache-dir` / `KERF_CACHE_DIR`) moved it, set once
  before anything reads it; never call `dirs::cache_dir()` directly. **Inventory** (`<cache>/kerf/…`):
  *pruned by the cap* — `proxies/` (`<hash>.mp4` / `.lead.mp4` + `.json` sidecar = one unit), `waveforms/`,
  `filmstrips/<hash>/`, `stems/<hash>/`, `music/`; *never pruned* — `models/`, `soundfonts/`, `runtime/`
  (downloads, dear to fetch again), `stitched/` (a stitched 360 file **is** the asset's source, not a cache of it;
  unbounded and outside the cap, budget for it), and the ones that bound themselves: `luts/` (30 days, 256 MB),
  `sfx-preview/` (32 files), `stabilize/` (by age; small), `fonts/`, `svg/<pid>/` (`KERF_SVG_CACHE_MB`, stale pids
  swept), `segments/<pid>-n/` (swept when the pid is gone). Not caches and never touched: the data dir's
  `sfx/`, `voiceovers/`, `music/` (the only copy), recovery files, logs (14 daily files).
  **The plan is pure** (`prune_plan(entries, cap)`): `CacheEntry` = one unit (`paths`, `bytes`, `used`, `Class`);
  only `Stale` (a `.part` older than 24 h, a crashed write's) and `Evictable` units go, stale first and then
  least recently used (`used` = later of modified / accessed; **`noatime` degrades it to write order**), ties by
  path, only until `total <= cap` (**a stale `.part` is swept only while the cache is over the cap**, not on its own),
  never a zero-byte unit. `classify` makes `InUse` (the open project's assets),
  `InFlight` (a `.part` / `.part.` name, or anything touched in the last 10 min — catches a stems folder between
  two of its files) and `Evictable`; `Plan::after` stays over the cap when the kept part alone is over it (logged
  as a warning, nothing else is removed). Bytes are apparent sizes (`len`), links are not followed.
  **In use** is `InUse::of(&assets, root)`, two things. (1) `engine::asset_cache_files(asset)`: the names of the
  asset's proxy (all four spellings — tone-mapped × head-padded — and sidecars, `cli::proxy_cache_files`), waveform,
  music analysis, stems folder and filmstrip, each a hash of `source_key(original)`: one stat, **no ffprobe**.
  (2) **The asset's own file**, and the directories above it down to the cache root, when it lies inside
  `<cache>/kerf` (also spelled through a link): **separated stems are project media, not a cache** —
  `place_stems` stores `stems/<hash>/<name>.flac` as the asset's path, and the unit (all four stems) stays whole
  while any one is an asset. **Never blind:** `run_once(root, cap, assets, now)` (the seam the thread calls, tested
  directly) skips the pass, removing nothing, when the closure's `list_assets` fails (an unreadable project is not an
  empty one) or when an asset's original cannot be stat'ed (`InUse::unreadable`: `source_key` falls back to size 0 /
  mtime 0, so the names of what exists cannot be worked out and protection would silently be lost — an offline
  asset pauses the cap, with a warn naming it, until it is back). The thread tells a skipped pass and an
  over-the-cap state **once when they begin and once when they end** (`Told::note`), not on every pass.
  **Locks:** `start(cap, assets)` takes a closure returning `Result<Vec<Asset>>` that reads the assets under the
  project lock and returns; the stats, the plan and the deletes happen after, on the `kerf-cache-cap` thread
  (`cpu::lower_current_thread`, nice 10). It runs at once, every 10 min, and 20 s after a `nudge()` (called when a
  proxy build, an analysis, a stems separation, a waveform write or a filmstrip publish finishes; a no-op without a
  pruner). `start` is `Err(reason)` when it cannot run (no cache dir, a pruner already runs, no thread): headless
  turns that into exit 2. **One process:** only this process's open project is protected; a desktop app or
  another server on the same cache directory has projects this pruner cannot see, so do not share one. **A removed proxy**
  reads `missing` (`ready_proxy` is an existence check, so `status` never claims it), previews fall back to the
  original, `remove` bumps `plan_epoch` so a plan made around it is remade, and `queue_auto` rebuilds it at the next
  open or import (when proxies are on); the open project's are never removed, so a running preview does not lose its file. Tests: the
  plan (cap, order, exclusions, in-flight, stale, ties), `classify`, a scan and a run on a temp dir (sidecars with
  their proxy, models and `stitched/` kept, links not followed), a stem asset keeping its folder (also through a
  link), a read error or an offline original removing nothing, the told-once state, `tests/headless.rs` end to end.
- `error.rs` — `Error`/`Result`; the `Ffmpeg(#[from] ffmpeg_next::Error)` variant is
  itself `#[cfg(feature = "ffmpeg")]`.
- **Thumbnails** (`project/thumbnails.rs`; the model is `core-model.md`, the drawing `engine-cli.md`). The template shape:
  `thumbnail_base(id?)` under the lock (the thumbnail as the working cut has it, or a new one's defaults: the delivery frame's
  shape — vertical / square / 4:5, else `youtube` 1280x720 — and the frame at 0), the static `prepare_thumbnail(base, &ThumbnailSpec,
  library)` with it released (each unset field keeps its value; `layers` is the whole new stack: a `ThumbnailLayerSpec` keeps a layer
  by `layer_id` — its artwork and placement, changed by what it names, template `values` spliced through `TemplateEditInputs` — or
  makes one from exactly one of `text` (`svg::render_headline`), `template_id` (`Template::prepare`), `svg`, `image` (a `data:` URL,
  checked by `template::image_data_url`, wrapped in an SVG of its own size); the sanitiser runs here), then
  `apply_thumbnail_parsed` — `Add thumbnail “X”` / `Change thumbnail “X”` through `edit_timeline` (so it stages, undoes and diffs),
  refused when the stored thumbnail is no longer the one prepared from ("try again"), a template's fonts stored and held like
  `apply_template_parsed`'s. `remove_thumbnail`; `MAX_THUMBNAILS` 20, `MAX_THUMBNAIL_LAYERS` 12. `collect_unused_fonts` keeps a font a
  thumbnail layer names (`Timeline::thumbnail_sources`). `thumbnail_render_inputs(id)` (thumbnail, working timeline, originals) and
  `frame_suggestion_inputs()` (plus each cut asset's analyzed `scene_changes`) feed `crate::thumbnail` with the lock released.

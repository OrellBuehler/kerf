# Engine: the FFmpeg backends (`crates/kerf-core/src/engine/`)

**Where `cli.rs`'s code lives.** `engine/cli.rs` is the parent of `engine/cli/`: it keeps the imports the children reach
through `use super::*`, the `mod` list (each new module re-exported with `use x::*`, so `engine::cli::name` still resolves),
`MAX_STREAM_*` / `MIN_STREAM_*` (`frontend/src/lib/playback-sync.test.ts` reads them from that file) and the `mod` lines of the
older children (`progress`, `levels`, `grade`, `blend`, `segments`, `scrub`, the tests, …). The rest is split by domain.
`spawn.rs`: `ffmpeg_bin`, `command` / `bg_command`, `output_supervised`, `run_piped_until`, `reap`, `run_ffmpeg_streamed_in`.
`hardware.rs`: hwaccel and hardware-encoder detection (`decode_hwaccel*`, `hw_encoders`). `probe.rs`: `probe`, `probe_from_json`,
rotation / projection / frame-rate readers. `source_traits.rs`: `source_traits`, `tonemap_chain`, `zscale_available`, `source_hdr`,
`proxy_fidelity`. `color_policy.rs`: `composite_color_policy` and its probe. `analysis.rs`: silence, scenes, `salience_map_cancellable`.
`extract.rs`: the frame cache, `frame_jpeg*`, `decode_frame`, contact sheets, `waveform*`, `audio_pcm*`. `proxy.rs`: `proxy_path`,
`build_proxy_args`, `generate_proxy*`, the sidecar. `stitch.rs`: `stitch_insta360*`. `export_options.rs`: `ExportOptions`, `Container`,
`LoudnessPreset`, `validate_export`. `export_format.rs`: `ExportFormat`, `delivery_frame` / `delivery_rate`. `export_size.rs`: `export_size_inputs`, `estimate_size`, `estimate_export`. `export_args.rs`:
`build_export_args`, `push_inputs*`, `push_output_opts`, `push_video_opts`, `export_graph` / `still_graph` / `export_args`.
`preview_stream.rs`: `stream_preview*`, `playback_params`, `preview_cut`, `pump_runs`. `render.rs`: `render_with_progress`,
`render_attempt`, `tune_export_args`, `export_resource`, `PassLogs`. `variants.rs`: `prepare_variants`, `render_variants*`.
`wide_graph.rs`: `cap_wide_graph`, `spawn_caps`, `export_graph_runs`, `spill_graph`, `graph_script_flag`, `fps_mode_flag`.
`progress_run.rs`: `Bar`, `run_ffmpeg_progress*`. `filter_graph.rs`: `build_filter_complex*`, `blend_folds`, `clip_sounds`,
`time_base_inputs`. `audio_graph.rs`: `master_filters`, `static_loudness_filters`, `audio_clip_chains`, `duck_gate_chains`,
`audio_effects_filter`. `placement.rs`: `fnum`, `motion_expr`, `placement_chain`, `zoom_scale`, `fit_scale`, `mask_filter`,
`keyed_mask_alpha`. `keyframes.rs`: `keyframe_expr` / `keyframe_value`. `video_fx.rs`: `eq_filter*`, `keyed_color_value`,
`chroma_filter`. `text.rs`: the `drawtext` builders, `text_raster_graph`. `video_chain.rs`: `video_clip_chain*`, `reframe_filter`,
`blur_fill`, `StillRoutes`. `stills.rs`: `timeline_frame*`, `export_still*`, `run_still_as`, `output_bounded`, `StillOutput`.
`still_graph.rs`: `build_still_args*`, `still_clip_chain*`. An item two of these use is `pub(super)`; what was `pub(super)` in the
one file (visible to `engine`) is `pub(in crate::engine)`.

## The `ffmpeg` feature — read this first

`ffmpeg-next` links the system FFmpeg dev libraries, which are **not always installed**.
Every crate has a default-on `ffmpeg` feature that forwards to `kerf-core/ffmpeg`.
In the workspace `Cargo.toml`, `kerf-core` is declared with `default-features = false`,
so the feature is **only** activated through these forwards — which is what makes
`--no-default-features` actually disable it everywhere.

**The engine has two backends** (`crates/kerf-core/src/engine/`):

- `cli.rs` is **always compiled** and drives the `ffmpeg` / `ffprobe` **binaries**
  (override with `KERF_FFMPEG` / `KERF_FFPROBE`). Probe, `silencedetect`, scene
  detection, preview frames (`frame_at`; `frame_jpeg` for a low-res JPEG), the
  per-asset **contact sheet** (`contact_sheet_cancellable` — a `tile`d grid of frames sampled
  across a range, for skimming footage), the **salience map** behind smart crop
  (`salience_map` / `build_salience_args` / `score_salience`, the last two pure +
  unit-tested — one pass decodes ~48 tiny gray frames of a source window and scores
  each cell by edge energy plus frame-to-frame motion, so a locked-off talking head
  scores on detail and a follow shot on both; deliberately *not* face detection —
  no model to ship, and the answer only has to beat a centre crop) and the
  **composited timeline still**
  (`timeline_frame_cancellable` / `build_still_args`, pure + unit-tested — overlays
  every clip visible at a timeline time onto a black canvas, mirroring the export
  geometry, so an agent can *see the cut*; `cli/timeline_sheet.rs` tiles one per moment into
  `skim_timeline`'s **sheet of the cut** — up to four stills at a time through `run_still_as`
  (`StillSpawn`: niced, a share of the budget for non-proxy inputs via `tune_still_args_shared`,
  which at share 1 is `run_still`'s tuning exactly), then one `-f mjpeg … tile` run over the
  concatenated cells; one export pass would decode every frame of the span), the **cover frame** (`export_still` —
  the same graph and the same builder, but a `StillOutput::File` sink and no
  preview width cap, so the thumbnail is a real frame of the finished video at
  the delivery shape rather than a screenshot to crop back into agreement; the
  preview keeps its MJPEG pipe, which is why every pre-existing still test is
  byte-identical), waveforms, and export all live here, so
  they work in the `--no-default-features` build — only the binaries are needed,
  never the dev libraries. Preview decodes go through a **cached all-intra proxy**
  (`generate_proxy` in the background, `ready_proxy` never blocks, resolved by
  `Project::preview_source`; export always reads the original): `proxy_width`
  gives 1280 normally but 3072 for a spherical asset, because reframing crops
  ~100° out of the sphere and would otherwise leave ~355 real pixels. That width
  is part of the cache key, so marking an asset 360 rebuilds its proxy.
  **A proxy must answer `-ss T` with the frame the original does, including when
  the video starts late**: ffmpeg's input `-ss` is relative to the *container's*
  start (its earliest stream), and a proxy is video-only, so for a source whose
  video starts after its audio (`head_lead` = video start − container start,
  above 1 ms; audio at 0, video at 0.08 s) a plain proxy starts at the video and
  every seek lands `lead` seconds deeper into the footage than the export's.
  FFmpeg ≤ 6 hid this by accident (its default cfr mp4 sync pads the head, but
  regrids every frame to a grid anchored at zero — half a frame off for most
  leads, so still a frame out at every boundary); FFmpeg 7+ defaults an mp4 to
  vfr and keeps the late start, so the bundled 9.0 proxies were two frames out at
  half a second (a five-second lead: five seconds). `build_proxy_args(head_pad)`
  fixes only those sources: one clone of the first frame at t=0, merged in front
  of the stream by `interleave` (orders by timestamp, µs time base, so every
  other frame keeps its exact pts), with `-fps_mode vfr` spelled by
  `fps_mode_flag()` (`-vsync` before 5.1; 9.0 removed it). Not `-fps_mode cfr`:
  that regrids every frame and turns variable-frame-rate phone footage constant.
  The key gains `|lead` for these sources only (every ordinary file's key is
  unchanged, so nothing else is rebuilt) and the file is named `<hash>.lead.mp4`:
  that it is padded is a fact about the *file*, so it travels in the name
  (`is_head_padded_proxy`, pure) instead of a flag on `Asset` beside the swapped
  path. `source_traits` is the one cached ffprobe per file that answers HDR, the
  lead, the container and the range flag (`source_is_full_range`: `None` for an `ffprobe` that exits 0 and prints
  nothing that describes a file, so an asset that did not record its range is never read as limited on no evidence (such an answer is a **failed probe**: `probe_source_traits` returns `None`, which the cache remembers for the failure backoff and then asks again, instead of caching the neutral traits of an ordinary file for good);
  `source_is_full_range_known` is the same answer from the cache alone, `ProbeCache::peek`, which spawns and waits on
  nothing, for a render: each file's slot is an `RwLock`, a probe holds the write side, so only a probe in progress makes a peek miss, never another reader) — killed after 20 s, one probe however many threads ask, a failure
  remembered 60 s like `proxy_video_info`'s (`engine/source_probe.rs`'s `ProbeCache`, which the
  GPU frame source's seek-point probe sits behind too). `run_piped_until` is the bounded child every such probe runs
  in (`pub`: the compositor's probes use it too): killed at the deadline, and **no thread a child's descendant can keep
  alive is joined** (a wrapper that does not `exec` holds the pipes past the kill and past its own exit; the output is waited
  for no longer than the deadline plus a 250 ms grace). **An encode reads it once**
  (`generate_proxy_with` takes the traits first and gives them to `proxy_path_for`, the tone-map and the pad): a
  second reading, after a wait in the proxy lane, could answer otherwise once a failed probe's minute had passed,
  and write a plain picture under the tone-mapped or padded name (or the other way round) and keep it for good. The clone is a frame the original has no counterpart
  for, so a clip read from the proxy's start with no `-ss` (`clip_seek` 0 — a cut
  from the very head of the source) would hold it for `lead` while the export
  starts on the real first frame: `transition_fx` sets `ClipFx.head_pad` from the
  input's name and `video_clip_chain` opens that chain with `trim=start_frame=1`.
  Any seeked read skips the clone already. Ordinary assets get no such filter and
  an unchanged argv. **MPEG-TS is not fixed and is left alone**
  (`.ts`/`.mts`/`.m2ts`, `format_name` `mpegts`: lead reported 0, plain proxy,
  unchanged key): the TS demuxer measures the container start over the streams it
  reads, so the audio-less read rebases the video to zero and no pad can restore
  the original's offset — a late-starting transport stream still previews its
  seeks `lead` off. **The export keeps a late-start source's sync.** The probe records
  the lead on the video stream (`StreamInfo::lead`, `video_lead`), measured from the earliest
  picture or sound stream's start — not ffprobe's `format.start_time`, which a subtitle or data
  track can pull earlier while the export rebases picture and sound to their own first frames
  alike (picture and sound both at 40 ms behind a text track at 0: no lead); above 1 ms; at or past
  the duration it is a broken start and reads 0 (`lead_within`); transport streams included, as the
  export reads their sound too; libav measures the same. `transition_fx` carries it as
  `ClipFx::lead`. A window that starts inside the lead is **not seeked** (`clip_seek(start,
  lead)`; the MOV demuxer, given a time before the first picture, lands every stream on that
  picture, so the sound before it was lost and the clip's audio played early too), and `setpts`
  adds `picture_delay` = `(lead − window start) / speed` to the clip's start, spelled
  `+(start+delay)/TB` (forward clips only: a reversed one plays its window's end first and is on
  time; the lead is the end it leaves bare). Before, `setpts=PTS-STARTPTS` put the first picture at
  the clip's start, `lead − source_in` early against its sound. Nothing of the clip is drawn before
  the delay (the source has no picture there). **A fade-in starts on the first picture**
  (`ClipTiming::fades`: the clip's fade and a dip's fade up get `st` = `start + picture_delay`,
  length kept within the clip): anchored at the clip's start it was spent on the gap, and a fade
  no longer than the delay was never seen. **A dissolve's ramp ends with the outgoing tail**
  (`st` = `start + delay`, `d` = `len − delay`), so the incoming picture is whole when the outgoing
  one goes; a dissolve no longer than the delay has no ramp (the picture comes in whole after the
  tail, over the background). A fade step of no length is never emitted (FFmpeg reads `d=0` as 25
  frames). The playback hand-over (`Planner::open_windows`) keeps a fade-in's window from the
  clip's start, so a stream started in the gap does not slice the fade away. **Known limits:** a
  reversed clip's bare end (the last `delay` of it, after its picture ran out) still takes its
  fade-out there, so that much of the fade is spent on nothing; and a file whose text track starts
  before its sound and picture, cut from before the sound's start, rebases the sound to the clip's
  start (early by the part of the gap before it) while the picture's delay is measured from the
  sound — rare enough (a subtitle track leading by up to a second, a cut inside it) to leave. The
  scrubbed still (`-ss` at or after) shows the first picture in the gap — not made to agree, as the
  export's first drawn frame is the `fps` slot of `start + delay`, which no still-side rule gives
  exactly. `frame_pick` takes `FpsPick::lead` for the same seek and start. A `.lead` padded proxy
  keeps the original's lead (its footage keeps the original's times after the clone) and gets the
  same delay after dropping the clone; any other proxy's picture starts where its own file does, so
  it has its own lead (`media::decoded_lead`, `Project::preview_assets_of`). Every other argv is
  byte-identical; the golden `late-start-delay` family pins the new one. Assets imported before the
  lead was recorded read 0 (the old placement) until they are relinked or re-imported. Measured on
  a render (`cli/late_start.rs`, `#[ignore]`d; 6.1 and 9.0): a flash and a click at one moment of an
  MOV / Matroska source 70 ms and 0.5 s late land together, head, inside the lead, past it, speed
  0.5 / 2 and reversed; a fade-in on a white source 0.5 s late ramps after its first picture. Found
  there, not fixed: a seek into Matroska lands the sound up to a block late on any file (14 ms on
  6.1, 57 ms on 9.0 with PCM), and `atempo` spreads an onset tens of ms early.
  **A proxy describes itself.** `generate_proxy` writes `<hash>.json` beside the proxy
  (`<hash>.lead.json` for a padded one) *before* it renames the proxy into place, so a
  reader that finds the file finds its description: a `ProxySidecar` (version, the proxy's
  byte size, and the `StreamInfo` of **the proxy's** video stream — its size, always-`yuv420p`
  format, untagged-or-bt709 colour, upright rotation, probed with the same `probe` the import
  uses). `read_proxy_sidecar` accepts it only if the version is current and the size is the
  file's, so a replaced or half-written one reads as none. `proxy_video_info` is the reader:
  the sidecar, else **one** cached `ffprobe` (per file, size and mtime; a failure is
  remembered 60 s) written back as the sidecar — a proxy made before sidecars existed costs one
  probe, ever, and it spawns a process, so it runs off the project lock. `finalize_proxy`
  puts the encode in place: **if `dst` is already there** (a concurrent generator got there
  first) the new encode is dropped and **no sidecar is written** over the winner's; otherwise
  the sidecar goes first and the rename second. Each sidecar writer has its own temp name
  (`<hash>.json.<pid>.<n>.part`, a process-wide counter: two threads writing one sidecar must
  not share one), distinct from the proxy's `<hash>.<pid>.part` — a sidecar written through
  the proxy's name once renamed the half-finished proxy away. A test that generates a proxy
  into the user's cache cleans up with `test_support::ProxyGuard` / `remove_proxy`, which
  remove the sidecar as well (they used to leave `<hash>.json` behind). Only a
  probe is added: `generate_proxy`'s own argv, and every argv in the golden oracle, is
  unchanged. `proxy_path` still costs the one cached `source_traits` probe of the *original*
  (it keys the file on HDR and the lead), as it did before.
  **Whole-file analysis reads the proxy when one is ready** (never waited for: no file yet, "Always
  original" or size Off, or a proxy that fails to read, and the original is read). Scene detection
  (`detect_scenes_preferring(original, proxy, threshold)`, fed by `Project::scoring_proxy`) and a
  contact sheet (`Project::sheet_proxy`) swap the path and nothing else, so no golden argv moves.
  **The gate** is `proxy_fidelity`, from the cached `source_traits` of the original. *Times* (the
  sheet): an MP4 / MOV / Matroska / WebM source (a transport stream's pad is not fixed and every
  other container is unproven). *Scores* (scene detection): also SDR (no HLG / PQ transfer) and
  `luma_plane` — a planar or semi-planar YCbCr or gray picture, whose plane 0 is the luma that
  `select='scene'` scores and that a yuv420p proxy has; RGB (`gbrp`: the G plane; `rgb24`, `bgr0`:
  every interleaved byte), packed YCbCr, a palette, alpha, an unknown or unprobed `pix_fmt` read the
  original. Measured on the pinned 9.0.2 (`cli/scenes_on_proxy.rs`, `#[ignore]`d), through the software
  (libx264) proxy — a hardware-encoded one is unmeasured, which is why `Project::scoring_proxy` reads the original for the scores of one: cut lists frame-exact for H.264, 10-bit
  HEVC, 4:2:2 HEVC, a late video in MP4 and Matroska (the `.lead` pad's clone scores 0, and so does
  the real first frame it duplicates), a display-matrix portrait clip and variable-rate Matroska;
  the unpadded proxy of a late video is `lead` early. What a proxy does move is a frame's *score*,
  by at most ~0.02 on SDR YCbCr (grain, compression), so a cut scored within that of the threshold
  can flip; each fixture asserts its scores keep clear of it. HLG moves it by 0.20 to 0.21 (the
  original is scored in its code values, the proxy is tone-mapped) and RGB by 0.53 (cuts lost), so
  those read the original for scenes; a sheet only looks, so it takes the proxy (tone-mapped once).
  FFmpeg 6 and older write a constant-rate proxy, so a variable-rate source's cuts are within half
  a frame there. A sheet from a `.lead` proxy prefixes `trim=start_frame=1` when it starts at 0.000
  (a later seek has skipped the clone), or the clone takes a slot and every cell shows its
  neighbour's frame. Both reads are bounded: `-progress pipe:2` is added at spawn time and
  `output_unless_stalled` kills ffmpeg after a stretch of stderr silence, so a hung proxy read
  falls back to the original (a stalled original read is an error, not a short list of cuts).
  ffmpeg reports **nothing until a frame has reached the output**, so the bound has to fit the
  read: the scene pass selects frame 0 too (`eq(n,0)`, dropped again by `parse_scenes`, which
  skips showinfo's `n:0`; never a cut) and reports every second from the start, 60 s
  (`READ_STALL`) of silence being a wedge; a contact sheet's `tile` outputs only when the window
  is decoded, so its bound is `sheet_stall` = 30 s per second of window, between 60 s and 2 h
  (a 4:2:2 4K sheet is silent for the whole decode: 29 to 39 s measured).
  `salience_map` (smart crop, framing) stays on the original: its crop moved by up to 4.6 % of the
  frame width between original and proxy.
  **Every ffmpeg / ffprobe child is supervised: nothing waits for one for ever, and a job's
  Stop reaches the child, not just the gap before the next one.** Four shapes, by what the read is.
  *Whole-file reads with a `-progress` stream* (`detect_silence_cancellable`, the scene pass,
  `measure_loudness_cancellable`, `salience_map_cancellable`) go through `output_supervised(cmd,
  stall, total, cancel)`: `-progress pipe:2` at spawn time, killed after `READ_STALL` of stderr
  silence (or an optional wall-clock `total`, for a read with no progress to hear; pass
  `Duration::MAX` as the stall), `cancel` polled 50 times a second (`Collected.cancelled`, mapped to
  `Error::Cancelled`), and the lease taken with `cpu::lease_waiting(.., cancel)` (the plain `cpu::lease()` is
  test-only now; a free slot is
  taken without a look at the cancel, so each also checks it once after the lease).
  *PCM decodes* (`decode_audio_mono_f32` behind rhythm / energy / in-process whisper,
  `pcm::decode_audio_cancellable` behind stems, `waveform`) stream stdout through
  `peaks::pump_pcm_cancellable`: killed after a stall of no audio, cancel polled every 100 ms.
  *Moment reads and probes* (`probe`, `run_frame_decode`, `audio_pcm`, the once-per-process
  capability probes `zscale_available` / `help_flags` / `alimiter_latency_available` /
  `afftdn_delays` / `whisper::filter_available`) use `output_bounded` with a wall-clock limit (**300 s** for the
  import probe — ffprobe prints nothing until it is done, so there is no stall to listen for, and a
  share that is slow to wake needs minutes, not seconds; 60 s capability, 120 s a frame, 60 s an
  audio window); a capability probe that times out reads as
  "cannot run at all", like a binary that will not start. **The reads a job drives take a cancel**:
  `probe_cancellable` (behind `Project::probe_asset_with`, so `probe_import_with` and the relink),
  `frame_jpeg_cancellable` / `frame_jpeg_region_cancellable` (behind
  `Project::decode_preview_frame_cancellable` / `decode_preview_region_cancellable`) and
  `audio_pcm_cancellable` (`Project::decode_audio_pcm_cancellable`) go through
  `output_bounded_cancellable(cmd, limit, Option<cancel>)`: with a cancel it is `output_supervised`
  (stall off, `limit` as the wall-clock `total`), so a stop kills the child and the answer is
  `Error::Cancelled` — which the frame decode never reads as a hardware failure (no software
  retry, `HWACCEL_OK` untouched). With `None` it is the plain `output_bounded`: the scrub's frame
  decodes keep the path with no polling interval (a scrubbed frame is superseded, not cancelled). *Streamed jobs* (export, proxy,
  stitch, whisper filter) use `run_ffmpeg_progress_as` / `run_ffmpeg_streamed_in`: stall bound
  plus cancel, then `reap`. **`reap(child)` is the only way to `wait()` on a child whose pipes
  have closed**: 30 s of grace, then kill (`child.wait()` after a pipe closes blocked for good on a
  muxer flushing to a share that went away). The in-process libav probe (`ffmpeg` feature) runs on
  a thread and is abandoned after 300 s or when its cancel goes true (`probe_within`, polled every
  50 ms; the thread cannot be killed, it holds only the path). After `paths::confine_demuxers` (a confined headless run)
  every probe is the `ffprobe` one with `-format_whitelist paths::MEDIA_DEMUXERS` before the input (`probe_args`; off,
  the argv is unchanged), so a playlist or manifest is refused before FFmpeg opens anything it names. **A failed decode is an error, never an empty answer**: a `silencedetect` or
  scene pass that exits non-zero, and a `loudnorm` run that does (it prints its summary on the way
  out, a plausible number for a file never read to its end), fail with ffmpeg's last words;
  the one non-zero exit that is an answer is a file with no stream of that kind ("Output file
  does not contain any stream": no silence, no cuts), as the `0:a:0?` / `0:v:0?` maps always
  meant. Analysis threads the pass's cancel into the providers (`SilenceDetector::detect_silence`
  / `SceneDetector::detect_scenes` / `LoudnessAnalyzer::measure` / `RhythmAnalyzer::analyze_rhythm`
  all take a `CancelFn`), so Stop ends the step in flight. `fn` pairs: the plain name is the
  no-cancel wrapper where something outside the engine uses it (`export_still`,
  `stitch_insta360`, `download_speech_model`, `Project::probe_import`, `render_still`,
  `sample_smart_crops`, `sample_framings`), `_cancellable` / `_with` the hooked one. The smart-crop
  samplers report the fraction of clips done (`progress(f32)`, `0.0` first) and a stop is `Cancelled`, not a
  skipped clip; the cover (`Project::render_still_cancellable`) has no fraction to report, only a cancel.
  **A render that fails or is cancelled removes what it wrote**: `render_with_progress` (and so
  `render_variants` one after another, one call per variant; its single pass does the same for
  every output) wraps the run in `discarding_partial` — `file_mtime`
  before, `discard_partial(path, before)` after anything but `Completed` — which removes the
  output only if this run touched it (`mtime != before`), so a cancel while queued, or a failure
  before ffmpeg opened the output (bad options, a source that will not open), leaves last week's
  export at that path alone. Never an unconditional `remove_file` after a cancel. Same for
  `export_still_cancellable` (a cover) and `stitch_insta360_with` (the `.part` goes, and a
  cancelled run is `Err(Cancelled)`, never renamed into the cache). The two-pass stats files are
  a drop guard, so a failed first pass cleans them too.
  **The speech-model download** (`download.rs`) reads its body on a thread: no byte for 60 s is a
  *stall* (error, `.part` kept for the resume), Cancel is polled every 200 ms whatever the socket
  is doing, and the request has resolve / send / response timeouts (a connect timeout was all it
  had; a quiet connection blocked the read for good, deaf to Cancel).
  **A proxy reports, can be abandoned, and cannot hang.** `generate_proxy_with(src, width,
  ProxyRun { reservation, duration, progress, cancel })` is `generate_proxy` with hooks (the
  latter is it with none): the encode runs through `run_ffmpeg_streamed`, which writes
  `-progress pipe:1 -stats_period 0.5` **at spawn time** (like the thread caps — `build_proxy_args`
  and the golden oracle do not move), turns `out_time_us / duration` into a fraction held under 1
  (the file is not in place until it is renamed), polls `cancel` between reports (kill, remove the
  `.part`, `Error::Cancelled`) and kills ffmpeg after `EXPORT_STALL` (300 s) without a word — it
  used to be a bare `.output()` that waited forever *while holding the machine's one heavy slot*.
  The first report (0.0) comes when the encode holds the slot, so a proxy queued behind an export
  is not shown building. **A stalled hardware decode is a hardware failure like a refusal**
  (`retry_proxy_in_software`, pure): it turns hardware decode off for the process and the
  proxy is run again once in software, instead of hanging 300 s per proxy; a cancel is never retried. **A failed proxy's reason is the end of ffmpeg's log, not the log** (`proxy_failure_reason`, pure): a Canon clip whose copy was cut short (full size on disk, zeros after the first 15%) made ffmpeg write four lines for each of 2800 undecodable frames, the stored reason was 775 KB, and `proxy_status` / `get_asset_metadata` answered 800 KB; the reason is now the last 8 lines (1200 characters at most), led by "the file is damaged" when ffmpeg gave up on its decode error rate. Each
  encode's temp file is `<hash>.<pid>.<n>.part` (a counter), so a rebuild that cancels the encode
  before it does not share one with its replacement. **The size is a setting**: `proxy_width(projection)`
  = `proxy_width_for(projection, proxy_base_width())`, the base width being 1280 (the default, whose
  cache stays valid) or the 720 / 1080 Settings pick (`set_proxy_base_width`, driven by
  `proxy::set_proxy_size`); a spherical source keeps the 3072 / 1280 ratio capped at 3072 (set when
  proxies were hardware-encoded, which stops at 4096 across; the cap stays). The width is in the
  key, so each size is its own file. `remove_proxy_files(src, width)` deletes a proxy and its sidecar. `proxy_cache_files(src, width)` names all eight
  files (four key spellings, each with a sidecar) from one stat of the source and no probe, for the cache cap's keep list
  (`core-project.md`); `proxy_path` and every cache dir come from `paths::cache_dir()`, which a headless `--cache-dir` moves.
  **GPU acceleration**: `hw_encoders()` probes once per process which hardware encoders this
  ffmpeg can *actually* use: each compiled-in candidate gets a one-frame test encode, because
  `-encoders` alone is not proof (`KERF_HW_ENCODE=none` disables). Candidates are
  `HW_ENCODER_CANDIDATES` (NVENC, QSV, VideoToolbox, AMF incl. `av1_amf`: system-memory frames),
  then `VAAPI_ENCODER_CANDIDATES`. One thread per vendor, its encoders one at a time (consumer
  NVENC counts sessions); a test encode still running at 20 s is killed and ends its family or
  render node, and the `-encoders` listing gets 60 s (a cold first launch under a virus scan must
  not cache "none"). Surfaced as the `hw_encoders` command, the `export_capabilities` tool and
  the dialog's codec list plus a **Fast (GPU)** preset (frontend.md).
  **A proxy is x264 unless the opt-in Fast (GPU) pipeline builds it.** The default, for NVENC / QSV /
  VideoToolbox users too: `generate_proxy_with` runs `libx264 -g 1` (`proxy_encode_args(None, ..)`, pinned by a
  test over every combination of the other inputs) with hardware *decode* only. The measurement behind that was
  a 7900 XT, 4K HEVC10 to 720p all-intra, 8 s: `d3d11va` + x264 1.90 s / 1.0 CPU-s against `d3d11va` + AMF
  1.85 s / 0.56 CPU-s, the same wall time, with AMF proxies a third larger (7.35 vs 5.54 MB), and one refusal
  turned hardware encode off for every later proxy and stitch (`HW_ENCODE_OK` is the Insta360 stitch's alone:
  first verified HEVC hardware encoder, libx264 on any failure). **It did not settle whether a hardware
  encode could be faster**: both runs still downloaded every 4K frame from the decoder and scaled it on the
  cores (`-vf scale`, software), and the x264 run used about 1.0 CPU-s in 1.9 s of wall time on 16 threads, so
  decode, download and scale were the limit and the encoder was never the part being timed. A pipeline with no
  download was not measured. That is what the opt-in adds (`ProxyEncoder::FastGpu`, setting `proxy_encoder`,
  `proxy_fast.rs`; **no vendor pipeline below has been run on real hardware**, every one is unconfirmed, and
  what makes that harmless is the shape around it):

  * **The pipelines** (`fast_proxy_args`, pure, one builder, `FastVendor::ALL` order = the order they are probed):
    `-hwaccel X -hwaccel_output_format X -i IN -an -vf <scaler> -c:v h264_X <rate control> -g 1 -bf 0 <-fps_mode
    vfr> -f mp4`. NVENC: `cuda`, `scale_cuda=w=W:h=H:interp_algo=bilinear:format=nv12`, `-rc vbr -cq 24 -b:v 0
    -preset p2`. AMF (the native AMF pipeline of AMD's wiki "FFmpeg and AMF HW Acceleration", section 4.2,
    which keeps the frames AMF surfaces end to end): `amf`, `vpp_amf=w=W:h=H:format=nv12:scale_type=bilinear`,
    `-rc cqp -qp_i 24 -qp_p 24 -quality speed`, also `-max_b_frames 0`. Quick Sync: `qsv`, `vpp_qsv=w=W:h=H:
    format=nv12` (**not confirmed from an Intel page**), `-global_quality 24 -preset veryfast`. VAAPI (Linux AMD
    / Intel): `vaapi` with `-hwaccel_device` the render node the encoder probe verified, `scale_vaapi=w=W:h=H:
    format=nv12`, `-rc_mode CQP -global_quality 24`. Quality is the x264 CRF's number taken 1:1 (the stitch's
    `quality_args`; larger files than x264 are the price of speed). No `-r`, no `-ss`, no trim, `-an`, no
    `-pix_fmt`, no `-threads` / `-progress` (spawn time, as for every run). **The size is explicit and even**
    (`fast_dims`: `min(W, iw)` wide, the height rounded to the nearest even number, a half going up: equal to
    what `scale='min(W,iw)':-2` makes, measured over random sizes on FFmpeg 4.4 and 9.0), because the GPU
    scalers do not share `scale`'s expressions; sizes under 256 or over 4096 a side are refused. Not measured
    elsewhere than that the pinned FFmpeg 9.0.2 **parses** every argv above (each fails at device creation on a
    machine with no device, not at an option), picks the `h264_amf` / `h264_qsv` wrapper decoder for `-hwaccel
    amf` / `qsv` ("Selecting decoder ... because of requested hwaccel method"), and lists the filters and
    encoders; the Windows build was not inspected, which is why the probe checks.
  * **Verified before use** (`detect_fast_pipeline`, once per process on its own thread, never on the caller's;
    `fast_gpu_status` starts it and answers `not checked yet` until it is done): `KERF_HW_ENCODE` and
    `KERF_HWACCEL` honoured; the vendor's `-hwaccels` entry and scaler filter listed by *this* ffmpeg; its
    encoder in `hw_encoders()` (necessary, not sufficient: that is a one-frame software-fed encode); then the
    **whole pipeline** (decode, GPU scale, encode) run on tiny generated clips (1280x720, 15 frames, x264 8-bit,
    x265 8-bit and 10-bit when this ffmpeg has `libx265`) to 640x360, one vendor at a time (consumer NVENC
    counts sessions), killed after `HW_PROBE_TIMEOUT` like the encoder probe, and judged by the same guard the
    real builds use. A vendor is offered only for the kinds of source whose clip passed (`SourceClass`: a
    pipeline that decodes 8-bit H.264 says nothing about 10-bit HEVC); H.264 is required. First that passes
    wins; if none, `reason` carries each vendor's first two error lines.
  * **Refused, built by x264 as ever** (`fast_eligible`, pure, every doubt a refusal): HDR (the tone-map chain
    runs on the cores); a video that starts after its container (the head pad is `split` / `trim` /
    `interleave`); a rotated picture (autorotate inserts a software transpose and a proxy is written upright);
    interlaced fields; non-square pixels; more than one picture stream; a container that is not MP4 / MOV /
    Matroska / WebM, MPEG-TS included; a container index that does not say how many frames and for how long
    (Matroska: the guard compares exactly that, so Matroska is x264's); full range (the scalers' range
    handling is unverified); anything `InputFacts::hardware_decodes` does not vouch for (H.264 4:2:0 at 8 bit,
    HEVC 4:2:0 at 8 or 10 bit; AV1, 4:2:2, High10 stay x264, which also means `-extra_hw_frames` is not
    needed); a size the encoders do not take. `KERF_HWACCEL=none` and `KERF_HW_ENCODE=none` are honoured where the
    check reads them, once per process (`detect_fast_pipeline`), not per build. What the **previews** learned about
    hardware decode (`decode_hwaccel()`: any rescue of a still, a frame grab or a stream clears it, whatever failed,
    and a runner without `libva-drm` clears it on its first `-hwaccel auto` abort) is deliberately **not asked**: it
    is about `auto`, the pipeline names its own accelerator, and the check ran that accelerator on a clip. (It was
    asked once, and the four stand-in tests failed on the CI runner, where it is cleared by the time they run.)
  * **Parity** ("a proxy must answer `-ss T` with the frame the original does"): every fast build is read back
    (`check_fast_output`, one bounded `ffprobe` of the proxy's packets) and must be the proxy x264 would have
    made of this source: its size is the plan's, **exactly the source's frame count** (the container's own),
    first timestamp zero (a source starting with its container is rebased to zero by the software encode too),
    strictly increasing timestamps whose end lands on the source's length within two mean frame intervals, and the
    source's colour tags (matrix, primaries, transfer; a range of `tv` equals none). A proxy that is not is
    deleted and built again by x264. `-fps_mode vfr` (`-vsync` before 5.1) is what keeps the encoder from
    regridding. The guard accepts x264's own proxy of CFR 25 / 30 / 60 fps sources and a variable-rate one
    (`#[ignore]`d, both FFmpegs) and refuses a cut and a retimed one.
  * **Failure** (`fast_then_software`, pure over two closures so a failing runner is a test): a fast build that
    exits non-zero, stalls (`FAST_STALL`, 60 s without a word, not the software encode's 300) or does not pass the
    guard is deleted and the same proxy runs on the x264 path (`software_build`), labelled and timed as x264.
    The pipeline's **own conviction flag** (`FAST_PROXY_HEALTH`, never `HW_ENCODE_OK`, never the export's or the
    decode's flags) turns it off for the process: at once when the x264 rebuild then works and the failure was a
    stall or read as the hardware's (`looks_like_hardware_pipeline_failure`: no device, no session, a missing
    library, a format with no path between the filter and the encoder, plus `looks_like_hardware_decode_failure`),
    after three in a row when it did not (a proxy the guard refused is one of those; a fast build that passes
    resets the count). A failure the x264 rebuild shares is the file's and counts for nothing. Turning the
    setting off and on again re-arms it; `fast_gpu_status` says `Fast (GPU) stopped working this session: ...`.
  * **Machine budget**: the build leases `cpu::Resource::Gpu` in the **proxy lane** (`lease_proxy_gpu_waiting`),
    dropping the cores' place it reserved when it was queued (it will not use the cores); `KERF_GPU_LANE=off`
    keeps it on the cores' slot. See "The hardware's slot" below; the proxy queue runs two workers while it is on
    and likely, and labels each job with the pipeline it is **actually** on.
  * **Sidecar**: `<hash>.json` gains an optional `encoder` (`h264_amf`, ...; absent = libx264, so every proxy
    already on disk stays valid). The cache path and key are unchanged: switching the setting rebuilds nothing,
    Rebuild does. `proxy_hardware_encoded(proxy)` says which; **scene scores read the original** for such a
    proxy (`Project::scoring_proxy`: the few hundredths measured are x264's), times and contact sheets read it
    (the guard checked the frames). A sidecar written again for a proxy that lost its own keeps what the stale one
    said (`stored_proxy_encoder`), never turning a hardware proxy into an x264 one.
  * **Tests pin their world per thread** (`with_fast_world`, `with_pinned_fast_check`, `with_ffmpeg`): the setting, the
    conviction, the capability check and the `ffmpeg` a test drives are thread-local overrides in test builds, so a test
    that builds through the pipeline writes nothing process-wide and cannot leave the setting on for one running beside
    it; the tests that do flip the process's (the setter's re-arm, the choice) hold `fast_test_lock`. The learned
    `HWACCEL_OK` is compared by no test: one unit test leaves it cleared for the process.
  * Verified here (no GPU): pure argv tests per vendor with exact strings, eligibility, evenness, the guard, the
    failure and conviction logic with an injected failing runner, the sidecar with and without the field; and
    `#[ignore]`d against the real ffmpeg (`proxy_fast_rendered.rs`, FFmpeg 4.4.2 and 9.0.2): every vendor's whole
    pipeline fails cleanly with a reason where its hardware is not; the setting on with no GPU checks once and
    builds every proxy in software; and a **stand-in** (a script that runs the real ffmpeg on the software
    equivalent of the AMF argv and logs what it was given) drives the real runner through a good fast build (the
    encoder lands in the sidecar), a build the guard refuses and one that fails like a missing device (rebuilt
    in x264, the pipeline turned off, the next proxy not even tried on it). Not verified: that any vendor's
    pipeline runs on real hardware, that a hardware encoder's colour tags and timestamps pass the guard
    (the guard makes the answer "no" harmless, and the log names the reason), the speed.
  **Export on AMF**: constant QP is `hw_qp(vc, crf)` (CRF + 6, at most 51; `av1_amf` CRF x 4, at
  most 255) and `-quality quality`. Source, the media review's 4K HEVC10 to 1080p30 8 s SDR render
  on an RX 7900 XT scored against a lossless render (PSNR of noisy synthetic content): x264 medium
  CRF 20 5.59 MB / 45.1 dB; `h264_amf` QP 20 (the old 1:1) 10.7 MB / 48.9 dB; QP 26 5.31 MB /
  45.5 dB (5.21 MB with `-quality quality`); `hevc_amf` QP 26 5.56 MB / 46.1 dB; `av1_amf` QP 90
  6.41 MB / 46.4 dB. The AV1 slope (the SVT-AV1 0..63 scale on 0..255) and the offset on real
  footage (VMAF) are **unconfirmed**, so x264 stays every default and "Fast (GPU)" is opt-in.
  NVENC, QSV and VideoToolbox are unchanged and unmeasured; the stitch's `quality_args` keeps AMF
  1:1 (a source decoded again). `-profile:v baseline` is no AMF name: `constrained_baseline`.
  **VAAPI export** (Linux AMD / Intel): the encoders take only frames on the device, so the builder
  names `-vaapi_device` (stand-in `VAAPI_DEFAULT_DEVICE`, builder stays pure) and the graph ends
  `[vhw]format=nv12,hwupload[outv]` after the titles (no `-pix_fmt`; validation allows only 8-bit
  4:2:0). At spawn `tune_export_args` swaps in the probed render node (`/dev/dri/renderD*`, four at
  most, or `KERF_VAAPI_DEVICE`; first node where anything encodes). An export that is the first to
  ask starts the probe on a thread and waits 10 s (`vaapi_device_within`), then keeps the stand-in
  node. Rate control `-rc_mode CQP -global_quality hw_qp(crf)` (lossless 1); the offset is the AMD
  one. Stitches never see VAAPI, and a proxy sees it only through the Fast (GPU) pipeline (`-hwaccel vaapi`, `scale_vaapi`, no `hwupload`). Unconfirmed without a GPU: that an upload plus encode
  runs (the graph is rendered with the upload removed, `#[ignore]`d), `/dev/dri` in AppImage /
  Flatpak, the distro's `libva` (a missing one aborts the probe, read as no VAAPI). Background
  decodes (proxy, stitch, scene detection of an original, the composited still) use the same
  `-hwaccel` (default `auto`, `KERF_HWACCEL=none` to disable) with a learned
  software fallback shared with the preview path (`disable_decode_hwaccel()` is how a
  decoder outside the engine, `kerf-gpu`'s runs, teaches it one); the GUI defaults export
  `hwaccel` to `auto` too, and `render_with_progress` retries a failed
  hardware-decode export once in software so the default can never lose a render.
  **What each input is actually asked for** is `engine/decode_policy.rs`, applied to the
  built argv at **spawn** (`tune_inputs`; the builders still emit `-hwaccel` as the options
  say, which is what the golden oracle pins) from what is known of the file behind each
  `-i` — an asset's recorded codec / `pix_fmt`, or for a bare path the cached
  `source_traits` probe (taken only where the answer can depend on it, `facts_matter`: not on
  Linux / macOS for a long read). Rules, all pure and unit-tested (`resolve_hwaccel`): **a preview
  proxy (`is_cache_proxy`, by its `kerf/proxies/<hash>.mp4` name) is never decoded in
  hardware** — the session costs 70-80 ms a process against a 3 ms intra frame, and a
  sustained stream from it is faster in software too; **a one-frame read of proxies runs on
  one thread** (`-threads 1` ahead of each such `-i`, `cpu::single_frame_args` for the graph
  and the encoder; a still that also reads an original keeps the budget's caps, a 4K
  long-GOP seek needs them: one thread was 77 % slower); on **Windows `auto` becomes
  `d3d11va`** for H.264 / HEVC (`auto` picks DXVA2: slower, 4x the CPU), any other codec stays
  `auto` so one with no D3D11VA decoder is not handed a named one; a one-frame read of a
  **non-4:2:0 original (4:2:2, 4:4:4, 12 bit) asks for none** on Windows and Linux (AMD and
  most NVIDIA decoders lack it, the attempt is all cost; macOS is exempt, Intel iGPUs lose the
  attempt — name `KERF_HWACCEL=qsv`/`vaapi` to force it, a named accelerator always goes
  through verbatim); a long read (stream, export, proxy, scenes, filmstrip) still tries.
  There is **no size threshold** (the review's "hardware only above 1080p" is not
  implemented): a small original still asks. **A named accelerator exits non-zero with no
  device where `auto` fell back quietly** (ffmpeg 9.0.2 ends with `No device available for
  decoder` and `Hardware device setup failed`), so what a rerun in software teaches the process
  differs by path. **Unclassified, as before** — any rescue clears `disable_decode_hwaccel`'s
  flag, which the previews read: stills, frame grabs, the stream (before its first frame), scenes,
  salience, filmstrips. **Classified** — only a failure whose text names an unobtainable decoder
  (`looks_like_hardware_decode_failure`: those two phrases, `Unrecognized hwaccel`, a bad
  `hwaccel` option, `requires hwaccel`, and the pinned build's `implib-gen: ... failed to load library` abort (SIGABRT) for a hardware library — `libva-drm.so.2` missing makes every `auto` and `vaapi` run die on a Linux box without libva; *not* `Device creation failed`, `Using auto hwaccel` or
  `Failed setup for format`, which a successful `auto` run prints too, so a missing output
  directory or a full disk is not the hardware's) convicts, through `convict_hardware_decode`
  (which also sets the separate `HWACCEL_PROVEN_BAD`): `render_with_progress`
  (`retry_export_in_software`) and `generate_proxy_with` (the decoder is all the hardware a proxy
  uses; a *stall* convicts it before the rerun, via the unclassified flag only). **An export drops its symbolic `auto` before the argv is built
  (`export_hwaccel_request`) under `KERF_HWACCEL=none` or once `HWACCEL_PROVEN_BAD` is set** — not
  on the previews' flag, so one spurious preview rescue does not send every export to software;
  the GUI's "GPU decode" toggle still shows on meanwhile, and the first export after only a
  preview learned the device is missing still launches and reruns once. A named accelerator is
  never dropped — it fails and reruns once per export on a machine without the device. Stream and
  export decide whether a failed run may blame hardware at all from the rewritten argv (an input
  really handed `-hwaccel`), not from the request: **an export whose tuned argv has no
  `-hwaccel` (a proxy or image-only timeline) gets no software rerun**, because the rerun would
  be byte-identical (pinned by a test). Call sites: `tune_still_args` (`run_still`),
  `stream_preview_once`, `tune_export_args`, `decode_frame` / `decode_hwaccel_for`;
  `limit_frame_args` is the same for `kerf-gpu`'s per-layer decodes. **The Insta360 stitch is
  not tuned**: it keeps the plain request (`auto`, never `d3d11va`).
  **How much of the machine any of this may take** is `engine/cpu.rs`. FFmpeg is
  written to finish as fast as it can — every run grabs every core and nothing
  coordinates one run with the next — so an agent analyzing eight sources over
  MCP used to spawn eight all-cores, whole-file decodes at once (each buffering
  its PCM, so gigabytes too) and leave the desktop unusable for no wall-clock
  gain. Two moving parts: **one heavy job at a time** (`cpu::lease`, a reentrant
  gate — an export's second pass and a stitch inside an import must not queue
  behind themselves; **in three lanes** (`cpu::Priority`): **foreground** — an export (each
  variant), a levels measurement, a voiceover, an Insta360 stitch at import, a smart crop: whatever
  a user is actively waiting on, and the default lane of a plain `lease()` — goes before **proxy**,
  which goes before **background** — analysis steps and transcription, which run inside
  `cpu::in_background` so every whole-file decode they reach into queues there without knowing.
  Within a lane the slot goes in arrival order (tickets, not whichever thread the scheduler
  wakes). Foreground first because an export started on a freshly opened 80-clip project must not
  sit at 0% behind every proxy build; proxy before background because the preview is decoding the
  original until a proxy lands while analysis is only wanted eventually. **A proxy reserves its place
  when it is queued** (`cpu::reserve()` → `Reservation::lease_waiting`), not when its worker thread
  gets as far as asking: `spawn_proxy` runs in the import before the webview can start the analysis
  of the very file, and without the reservation the analysis took the slot while the worker was
  still in its ffprobe, then held it for a whole scene-detection pass over 5K HEVC. A reservation
  blocks background work, never the foreground. A job already running is never interrupted — a
  waiter waits for the step in flight, not for the queue. **A job that waits says why and can be
  stopped while it does**: `lease_waiting(on_wait, cancel)` calls `on_wait(Wait::Proxy | Wait::Job)`
  when it first has to wait (and again if the reason changes — never under the gate's lock) and
  polls `cancel` four times a second, returning `Error::Cancelled` and leaving its queue. The export
  says it through `ExportProgress.waiting` ("waiting for the preview proxy"; the dialog and status
  bar show it instead of 0%), analysis through the `waiting` stage, a voiceover through its `waiting`
  stage, a levels measurement only honours the Stop; a proxy waiting for its slot is cancelled by a
  delete / rebuild / settings change without ever starting. **`cancel` is polled under the gate's own lock**
  (`acquire` calls it holding the state guard), so a cancel closure reads atomics and takes no lock a caller of
  the gate may hold while it reserves or releases (the proxy line's flags are atomics for this reason).
  `cpu::proxy_held_up_by()` reads the gate without taking a place: a foreground job holding or queued for the
  slot, else a background job holding it, else nothing: the proxy queue's snapshot says it as `waiting_on`. **Still one job on the cores at a time at
  any budget**: two at once would be two shares of the machine, which is what `cpu_percent` says one
  job may take) and **a share of the cores for that job** (`cpu_percent`,
  seeded from `KERF_CPU_PERCENT`, set at runtime by the app's settings). **Gated** =
  a whole-file job whose *result* is wanted later and that nobody is looking at:
  silence / scene / loudness detection, the PCM decode behind rhythm and in-process
  whisper, transcription, proxy, stitch, export. **Ungated** = whatever the UI is
  *drawing from* or an agent is *looking at*, which must not wait out a render:
  the moment reads (a scrubbed frame, the composited still, a clip's audio, the
  preview stream, a contact sheet) and the timeline's per-asset drawings — the
  waveform pyramid and the filmstrip — which do read the whole file, once, and cache
  it, but are what an opened project's clips are painted from. Ungated is not free:
  those are still thread-capped and run a couple at a time (the waveform and filmstrip decodes are niced
  too; a scrubbed still, a scrub window and the preview stream keep normal priority, being what the user waits on), and the
  filmstrip, a *video* decode that runs beside the proxy encode of the very file it
  samples, holds its own tighter cap (below).
  The share becomes `-threads` / `-filter_threads` / `-filter_complex_threads`,
  written in at **spawn** time (`cpu::limit_args` / `limit_cmd`) rather than in
  the pure argument builders, so those keep describing exactly what ffmpeg is
  handed; `-threads` goes in twice because ffmpeg assigns it to whichever *file
  group* it sits in — at the front for the decoder, immediately before the last
  argument (the output sink) for the encoder. Plus below-normal scheduling
  priority (`cpu::background`, a creation flag on Windows / `nice` on unix),
  which is the half that actually keeps the desktop responsive. At **100%** none
  of the second half applies: no flags, no priority change, byte-identical
  invocations to the ones Kerf always issued — for the jobs that were always
  issued. The one exception is by design: the filmstrip decode uses `cpu::cap_args`
  / `cpu::background_always`, which hold at every budget, because "at 100% leave
  ffmpeg alone" is for the job that owns the machine, and the filmstrip is the side
  job that must stay out of that job's way.
  **A wide graph is capped further** (`cap_wide_graph`, written with the rest by `spawn_caps` in `cli.rs`): every `scale`, written or
  inserted by FFmpeg where two pixel formats differ, holds a swscale pool of `-filter_complex_threads` threads of its own (an
  `hflip` shares the graph's pool), so a graph holds *contexts x threads*: 100 butted blended clips 3,600 threads on 4 cores on
  9.0.2 and 6.1 alike (about 10 contexts a clip), 300 plain clips of one file the same. A macOS process may not hold that
  (`kern.num_taskthreads`, 2,560 as XNU ships it; unverified on a Mac): the swscaler fails to initialise (`Resource temporarily
  unavailable`) and the rawvideo encoder with it (`ff_frame_thread_encoder_init failed`), which CI saw, and which an
  `LD_PRELOAD` that fails `pthread_create` past 2,560 threads reproduces on Linux. `graph_contexts` (the format-taking filters, about
  twice the contexts held) times the threads is kept to 1,536: `-filter_complex_threads` is lowered to `1536 / contexts`, at least 1
  (no pool); a graph that fits is handed what it always was, and the builders' argv is untouched (golden). 100 clips: 17 threads
  at most; 40 folded clips at 1080p on 4 cores: 7.6 s at 3 threads, 8.8 at 2, 10.7 at 1. **A graph that runs a `chromakey` or a
  `gblur` is not lowered** (`SLICE_DEPENDENT_FILTERS`: their results depend on the slice count, which the plan and the compositor
  take to be the budget's), and stays exposed to the process limit as before.
  The cap is one function, `wide_graph_cap(GraphShape { contexts, slice_dependent }, granted)`, shared by the spawn and by the GPU plan (a 10-bit 4:2:0
  frame's dither on FFmpeg 6.1 depends on the threads, `gpu.md`), and `export_graph_runs` gives the plan the graph of each run of the export (its parts, else the one: `export_parts`, the decision `render_attempt` takes).
  **The slice threads a graph runs on** (`cpu::graph_thread_range`, what the GPU plan judges a `gblur` over, and
  `cpu::exact_graph_threads`, what a `chromakey` is drawn at) are the budget's where `limit_args` caps the graph, else
  FFmpeg's own default, `min(av_cpu_count() + 1, 16)`, one on one CPU. **One read of the machine** (`cpu::machine`): one
  `sched_getaffinity`, whose CPUs are FFmpeg's count (`cpu::ffmpeg_cpu_count()`: `av_cpu_count` is
  `CPU_COUNT(sched_getaffinity(0))` on Linux in 6.1 and 9.0, the calling thread's mask, which a child spawned from that
  thread inherits) and whose count limited by the cgroup quota is the cores the budget is a share of (`cpu::cores()`,
  what `cpu::budget()` takes at spawn and the plan uses to judge it: plan and spawn derive them alike). The quota is `available_parallelism`'s own rule of Rust 1.99.1 mirrored (`engine/cpu/cgroup.rs`: v2
  `cpu.max` over the ancestors, v1 `cfs_quota_us / cfs_period_us` by the usual mounts or mountinfo, the smallest,
  rounded down, at least one; `cores_are_available_parallelism` holds it equal on the test host, an ignored test
  under real quotas of 0.5 to 3 CPUs and a cpuset), and `available_parallelism` itself is only the fallback when the
  call fails and on the other systems. Count and cores come out of the same mask, so an affinity that changes
  meanwhile (a cgroup cpuset resize moves every thread, `taskset -p` without `-a` one) cannot give the count of one
  machine with the cores of another; a quota that changes while its files are read is not covered. At 100% the range
  reads neither the cores nor the quota. The range is that one number; a container limited to two of sixty-four CPUs by a
  quota runs FFmpeg's graph on sixteen where `cores()` says two. **The caps written at spawn are one read too**:
  `cpu::budget()` is a `Budget`, the threads and the cores they are a share of from one `machine()` read; `limit_args`,
  `cap_args`, `limit_cmd` and `limit_outputs_args` take it and leave the cap out when it is all the cores, so the comparison
  is with the cores the budget was taken of and never a second read of an affinity that moved (a `Lease` carries the budget
  it was granted with, `lease.budget()`; a part of one, a decoder's or a proxy's, is `budget.with_threads(n)`; a bare count is not a budget, so passing one is a compile error). After a change of **one thread's** affinity the
  thread that judges a frame and the thread that spawns the export can disagree (accepted; a cgroup change moves them
  all).
  **`ffmpeg_cpu_count()` is `None`** on Windows and macOS (FFmpeg counts a process affinity mask and `sysctl`
  there; not reproduced) **and when the call fails** (a host with more CPUs than a `cpu_set_t` holds, a seccomp
  filter): there `av_cpu_count` keeps its initial **one** (`int nb_cpus = 1`; measured under a seccomp EPERM filter on
  6.1.1 and 9.0.2, "detected 1 logical cores"), so the range is `1..=16`, never `cores()` up. A consumer treats a range
  as a range: `gblur` is judged over all of it, and a `chromakey`, whose window starts over at each slice and is drawn at
  one count (`Compositor::graph_threads_for`), is refused by the plan ("a chroma key over a graph whose slice-thread
  count is not known") unless the count is one number (a pin, a single frame, the budget's cap, a reproduced count);
  `cpu::graph_threads()` is only the low end of the range, an estimate and not a count.
  **FFmpeg's own process must count what Kerf counts, so `cli::command` — the one place a child of the engine or the
  compositor is built (`ffmpeg_command`, `bg_command`) — removes the OpenMP binding variables from its environment**
  (`OPENMP_BINDING_VARS`: `OMP_PROC_BIND`, `OMP_PLACES`, `GOMP_CPU_AFFINITY`, `KMP_AFFINITY`; `env_remove`, the argv
  untouched, so the golden oracle does not move). The distro FFmpeg 6.1.1 links `libgomp` (the pinned 9.0.2 does not),
  which pins the initial thread of the process to the first place before `main` when any of the first three is
  set, so `av_cpu_count` read 1 and the graph ran on one thread where Kerf judged five. Measured on 6.1.1 under
  `taskset -c 0-3`: those three (`OMP_PROC_BIND` with any value but `false`, `OMP_PLACES` with any list but `sockets`
  here, `GOMP_CPU_AFFINITY` with any) make it 1, and `OMP_NUM_THREADS`, `OMP_THREAD_LIMIT`, `OMP_WAIT_POLICY`,
  `OMP_DYNAMIC`, `OMP_STACKSIZE`, `GOMP_SPINCOUNT`, `OMP_DISPLAY_ENV`, `OMP_SCHEDULE` and `KMP_AFFINITY` (no LLVM
  runtime to measure it on; removed on its documentation) leave it at 4. Only binding is removed, so the whisper
  filter's OpenMP loops (whisper.cpp) keep the user's thread count and wait policy; what they lose is a pinning the
  user asked of `ffmpeg` itself. Kerf's own process may load `libgomp` too (the `ffmpeg` feature links the distro's
  libav*, which pull it in): with a binding variable set it binds Kerf's initial thread at load, and every thread
  made after inherits that mask, the plan's count and the children's alike, so the two still agree because a child
  inherits the mask it is spawned with and nothing in its own environment narrows it further (measured with the `ffmpeg` feature, under
  `taskset -c 0-3`: with `OMP_PROC_BIND=true`, `OMP_PLACES=cores` or `GOMP_CPU_AFFINITY=0-3` the process reads 1 CPU, and so does the
  FFmpeg it spawns; the plan judges one thread and FFmpeg runs one).
  **The hardware's slot** (`cpu::Resource::Gpu`, `MAX_GPU_JOBS` 2) is the one exception to one job at a time, and
  two kinds of job take it: an **export** that qualifies, and a **preview proxy built by the opt-in Fast (GPU)
  pipeline** (above). A job that is hardware from end to end feeds the decoder and the encoder with 0.3 to 0.7 of a core, so it
  neither waits for the cores' job nor holds it up, and two together finish about a third sooner than one after
  the other (a third gains nothing). Same three lanes (foreground, proxy, background; arrival order within one): an
  export is foreground and a queued one goes before a queued proxy; a job already running is never interrupted, so
  a hardware export that arrives while both slots hold proxies waits for the first to end (the lane order, not a
  reservation). **A proxy that is not a fast build takes the cores' slot**: its encode is x264 on the cores
  whatever decodes it (`proxy_encode_args`: a hardware H.264 intra pass behind a software scale costs the same wall
  time, writes proxies a third larger, and one refusal used to turn hardware encoding off for the process), and
  hardware decode alone is the light part. `generate_proxy_with` decides before it holds any slot
  (`choose_pipeline`): a plan gets the hardware's slot in the proxy lane (`lease_proxy_gpu_waiting`, the cores'
  reserved place dropped), everything else the cores', and the fallback of a failed fast build asks for the cores'
  in the same lane. The proxy queue runs **one worker, or two (`MAX_GPU_JOBS`) while Fast (GPU) is on and not ruled
  out** (`workers_for`; read each time a worker looks for a job, so the setting acts at once; `KERF_PROXY_WORKERS`
  overrides outright): with the cores' one slot a second worker only has a job waiting at the gate, so the software
  estimates do not divide by it (`Pipeline::parallelism`: software 1, gpu `min(workers, MAX_GPU_JOBS)`); each
  pipeline's jobs are timed by their own measured rate and parallelism, and a job's `pipeline` is the one it is
  *actually* on (it says so as it takes its slot). The caller decides what qualifies and every doubt is the cores.
  `export_resource` (judged on the tuned argv): the lane on, a hardware `-c:v` (`enc_family`: NVENC, QSV, AMF,
  VideoToolbox, VAAPI), every input an image or a video with a **named** `-hwaccel` that decodes it (`auto` is never
  named: it falls back to software without a word, so on Linux and macOS only an explicitly named accelerator
  qualifies, and on Windows `decode_policy` makes `auto` `d3d11va`) and a stream the decoder has
  (`InputFacts::hardware_decodes`: H.264 4:2:0 at **8 bit**, since High10 has no D3D11VA, DXVA2 or VAAPI decoder and
  ffmpeg decodes it in software without a word, or HEVC 4:2:0 at 8 or 10 bit; an H.264 stream whose depth was not
  recorded is not assumed to be 8), and a graph whose filters are all in `HARDWARE_GRAPH_FILTERS` (scale, pad,
  overlay, fps, the VAAPI tail `format=nv12,hwupload`, ... and the sound ones; none of `zscale` / `geq` / `rotate` /
  `v360` / `drawtext` / a blur / a grade). `-vaapi_device` is a global option written ahead of the inputs and is not looked at (the
  encoder name and the upload carry the VAAPI export), and `tune_export_args` swaps in the render node the probe
  verified before the argv is judged. The rerun after a hardware decode failure asks no input for hardware, so it is
  the cores' and is a fresh attempt that asks for the cores' slot. `KERF_GPU_LANE=off` / `cpu::set_gpu_lane(false)`
  keeps every job on the cores' slot. Not measured on a GPU (none here): the gate and the classification are
  unit-tested, and the 0.3 to 0.7 core and +32 % figures are the review's, from an RX 7900 XT.
  Export is a **positional, multi-track** `filter_complex`
  (`build_export_args` / `build_filter_complex`, both pure + unit-tested): a black
  canvas with every video clip `overlay`'d at its `timeline_start` (later tracks on
  top, gaps fall through to black) and every audio-bearing clip `adelay`'d to its
  position and summed with `amix` — so clip positions, gaps and track layering all
  render. **Clip edges:** each clip's chain trims its `picture_window` (read a source frame and
  an output frame past its out point, forward clips), puts it on the grid with `fps=` and cuts
  it with `trim=end_pts=<end_frame>`; the overlay's `enable` opens a frame early
  (`ClipTiming::enable_window`). Back-to-back clips then leave no frame between them wherever
  the cut and the sources' frames fall (`rendered.rs`,
  `back_to_back_clips_leave_no_frame_between_them`). `ExportOptions.fit` decides what happens when the delivery aspect differs
  from the footage: `Contain` (the default, and the historical behaviour) scales to
  fit and pads, `Cover` scales with `force_original_aspect_ratio=increase` and crops
  — which is what makes the vertical / square presets produce a usable shot rather
  than a strip of picture in a black field. It sets the *base* fit only; a clip with
  its own transform still composes on top. **`Blur`** is Contain over a blurred copy of the
  same picture that covers the frame (`blur_fill`, pure): `split`, the copy scaled to *cover* a
  thumbnail an eighth of the frame on each side (`2*floor(w/16)` x `2*floor(h/16)`, at least 4x4,
  bilinear) and cropped to it, `boxblur=r:2` (r = a sixteenth of the thumbnail's smaller side, whole
  pixels, at least 1 — under half the chroma plane, which `boxblur` requires — so the strength is
  only roughly the same from one frame size to another), scaled back up bilinear, and the picture's
  own Contain `scale` (the delivery's flags, `force_divisible_by=2` ahead of a tone-map) `overlay`'d
  centred on it — a full-frame picture, so it takes the place of `pad`. A blur of a few dozen pixels
  at the cost of one on a thumbnail. The inner pads are named per clip (`bf<instance>` in the export,
  `bf<layer>` in the still); the string joins the chain like one filter
  (`...,split[..];...;[..][..]overlay=...,setsar=1,...`). **Which clips take it** is
  `takes_blur_fill`'s (pure), the same answer for the export and the still: a picture placed by the
  plain fit that leaves bars. Not one moved, scaled, rotated, cropped or keyframed by its transform
  (a picture-in-picture on its own fill is not what anyone asked for; the still asks of the clip,
  not of its sampled pose), not a 360 reframe (it draws the frame itself), not a see-through one —
  an alpha source (`Asset::has_alpha`, which the still is given as the export is), a chroma key, a
  mask: the fill would show through its clear part as a blurred halo — and not one of the frame's
  own shape or of an unprobed one (nothing to fill; it would cost ~7 ms a frame for nothing). Those
  are given a Contain format by the caller, so their argv is Contain's byte for byte (`pad`
  included in the still). The still's thumbnail is an eighth of the *still's* canvas. The
  `overlay` composes in 8-bit 4:2:0 (its default) except for an HDR clip, fitted ahead of its
  tone-map, which takes `format=yuv420p10` (FFmpeg 4.4 has it) so the fill does not band it; the
  still tone-maps first, so it keeps the default. The GPU compositor draws the fill for a clip that takes it (`blur_fill_clip` is the plan's half of `takes_blur_fill`; `.claude/docs/gpu.md`,
  *The blurred fill*), plane for plane, where the picture is 8-bit `yuv420p` and the scaler is measured exact (behind a layer FFmpeg 9 converts into the composite's matrix as its scales resize it, a dissolving clip's or a still's, the fill's up-scale converts too: `kerf_core::blur_fill_chain` is the text the GPU probe runs for it, `gpu.md`). Rendered in `cli/blur_rendered.rs` (`#[ignore]`d, 6.1 and 9.0): a
  white / black source in a vertical frame keeps the picture, its bars are the picture blurred
  across the edge (Contain's are black), the still draws the export's frame (3 levels at worst),
  and a half-transparent FFV1 source renders under Blur exactly as under Contain; a 10-bit HLG ramp's
  picture is Contain's to 2 levels (the tone-map's error diffusion), 5 with an 8-bit overlay.
  **A zoom is part of the fit where it can be** (`Clip::fit_order(fit, cover_overflows)` -> `FitOrder`, pure, the one
  answer for the export, the stream, the scrubbed still and the plan). The chain used to fit the picture to the delivery
  frame and then enlarge the *fitted* picture by the transform's zoom (a 4096x2160 clip at 3.37x in 1080x1920 was scaled to
  1080x570 and up again: ~70% of its detail gone), and under Cover it cropped to the frame before the transform, so a
  `pos_x` pan revealed black instead of the overflow. Now **`Folded`** (Contain / Blur, a static zoom over 1, or a keyed
  one that holds still: `Clip::held_scale`): one `fit_scale`, `scale=W*S:H*S:force_original_aspect_ratio=decrease` (the
  delivery's flags kept; ahead of a tone-map the box is `max(2,2*trunc((W*S)/2))` and `force_divisible_by=2`; below
  `TINY_SCALE` `max(1,..)`), the same size as before to within a pixel. **`Uncropped`** (Cover): the same with `increase` and
  *no* crop to the frame, so the overlay cuts what hangs over the canvas and a position pans across the real picture;
  `bound_crop` then keeps the frame bounded with a **centred** `crop=w='iw-4*floor(max(0,iw-N)/4)':h=..` (N = twice
  the half frame plus the greatest |pos| (a keyed curve's points, a slide / push's travel) turned with the picture
  (a static rotation exactly, a keyed one as the circle round the frame), +8 px and 3 sigma of a blur): centred so the
  overlay's own `(W-w)/2` still puts the centre where the whole picture would be, cut in fours so an even picture stays
  even and each side loses an even amount (the overlay's round-down-to-even then changes nothing). Rendered
  (`cli/zoom_fit.rs`, `#[ignore]`d, 4.4.2) it is **bit-identical** (PSNR 99 dB) to the source scaled and cropped by hand,
  and the still is bit-identical to the export; with a rotation the bounded picture is the whole cover's to 49.6 dB (8 degrees),
  99 dB (90) and 47.7 dB (keyed) on a slowly changing picture (`rotw` of a different size moves the centre half a pixel). The
  bound saves the overlay and everything after it, **not the `scale` before it**, which is the cover times the zoom (63 Mpx for
  4K 16:9 zoomed 3x in a vertical frame): cropping the source first would, at the price of the exact geometry; not done. Uncropped needs the cover to hang over the frame
  (`layer_geometry::cover_overflows`: the displayed size is known and another shape, else cautious yes) *and* a zoom (either
  side of 1) or a pan, or any zoom in; **a picture of the frame's own shape keeps its chain for a move or a zoom out** (a
  webcam PiP over a 16:9 cut in a 16:9 frame: nothing past the frame to reveal). Unchanged, byte for byte: the identity;
  Cover at scale 1 with no pan (a turn, a fade, a crop); a zoom out under Contain (the cascade loses nothing worth a
  filter and the compositor draws it); a **moving** zoom (below: it is the chain's last stage, at the fit size); a Cover
  clip with a **mask or vignette** where the cover overhangs (both are laid out over the picture the chain hands them, the
  frame's); a reframed clip and a title (their pictures come out at the frame's size). Folding the moving zoom
  (`iw*fit*expr` from the source size) was left: every stage between the fit and the zoom (colour, grade, effects, mask,
  `rotate`, fades, the tone-map) would run at source size, 4x the pixels (`geq` ~150 ms a frame at 1080p) and with a blur's
  sigma, a vignette and a mask edge defined at another scale. Only a chain with nothing between (a bare Ken Burns) could be
  folded, and that would make every GPU-6 keyed-zoom case a refusal, unredrawable here (no adapter), on a per-frame
  `force_original_aspect_ratio` that was not measured on 6.1 / 9.0. The still follows
  (`still_clip_chain_graded(.., order, bound)`; judged at the *delivery* frame) **and bounds an `Uncropped` picture with the
  export's window**, on its own canvas: `bound_crop((ow, oh), pan_reach, turned, bound_margin * ow / W)`, every length
  scaled, the blur's margin too (else a preview's window is relatively wider and a mask lands elsewhere), so at the delivery's
  width it is the export's text. It was left unbounded ("one frame"), but a mask or a vignette is laid over that window: a 16:9
  picture in a 640x360 Cover frame zoomed to 2 with the default hard mask cut the export's middle row at 156..485 and the still's
  at 0..640 (253 levels, mean 125); a vignette 98 levels, mean 29. Bounded, both are the export's to the level at the delivery's
  width (the vignette to its dither, below). **At a preview's size** the window's 4 px steps are the canvas's own, so a mask edge
  is within 1 px of the export's scaled at half the delivery's width and 2.0 px off at a third (640 for 1920), **with or without a
  blur**: a hard mask on a same-shape cover zoomed to 2 under a blur of sigma 4 and 10, and a title at sigma 6, cut within 1.4 px of
  the export's on both axes at half and a third (`a_blurred_masked_cover_keeps_its_mask_where_the_export_cuts_it_at_a_previews_size`).
  Keeping the blur's three sigma unscaled instead (`8 * s + 3 sigma`) was tried and reverted: it moved that mask 3.5 to 11.4 px (at
  1920: sigma 10 at 640 from 153..488 to 143..498). **With a blur the still cuts the window twice** (`still_window`, `placement.rs`). The still blurs its smaller picture with the clip's
  own sigma (`video_effect_filter` does not scale it) while its window's margin is scaled, so near the canvas edge the blur read the
  window's clamped edge: a band up to about 51 px wide at a third of the width for sigma 10, 12 levels at most (measured at 1920; 49 px,
  15 levels on a busy 640 x 360 picture). The first crop is now the margin the export has at this resolution (`bound_margin` unscaled:
  the export's own text at the still's resolution), then the blur, then the export-proportional `bound_crop` right after the **last**
  blur and ahead of `format` / the chroma key / the mask, so a mask or a vignette after it is laid over the proportional window. The
  crop keeps the picture's four-pixel lattice, so on an even picture the second lands where the one proportional crop did. On an odd one
  (a 4:3 picture's `scale=640*1.23:360*1.23:force_original_aspect_ratio=increase` is 787 wide) the 4:2:0 `crop` rounds the width and
  height down to even, the second starts from the first's lattice, and the window is the one crop's or a step (4 px) wider, never
  narrower (787: the export's 672 leaves 674, then 651 leaves 654; the one crop 650, a pixel under its need): the picture does not see
  it (the canvas is cut from the window's centre), a mask laid over it sees half a step at most (a unit test over 700 picture widths).
  One crop, as before, where nothing blurs, at the delivery's own size (the two are one text) and where a vignette comes
  before the blur (it would be laid over the wide window). **Measured** (`still_blur_bound_rendered.rs`, `#[ignore]`d: a busy and a flat
  picture at 1920x1080 and 640x360, zoomed to 2 under Cover, sigma 4, 6 and 10, a pan, still widths from the delivery's own down to a
  sixth, under rect, ellipse, feathered, inverted and inverted-feathered masks), the blurred still against the export rendered at the
  still's own resolution: 11 to 29 levels off at preview widths with one window (0 at the delivery's), **0 on 9.0.2 at every size**,
  whole frame and wherever a mask keeps the picture; where it hides it the still is black; the mask's edges are where they were, at most
  1.9 px off the export at the delivery's size scaled (1.9 with one window too; the 3.5 to 11.4 px of the widened one is gone). **On 4.4.2**
  the same cases are 2 levels worst, mean up to 0.49, **as at the delivery's size before the change**: the still's `scale`, `gblur` and
  `overlay` negotiate `yuva420p` where the export's chain is held to `yuv420p` by its trailing `format`, and a `format=yuv420p` right
  behind the blur makes the still exact there (measured by hand); the tests hold 4.4 to 2 levels / mean 0.6 and 9.0 to 1 / 0.1
  (`ffmpeg_major`). Left: that `format` in the still moves every still's argv. **Odd sizes** (three more `#[ignore]`d cases: a 1600x1200 picture
  at zoom 1.23 and 1.37 of a 1080p delivery, widths 1920 / 960 / 640 / 320, and at 1.23 of a 640x360 delivery, widths 640 / 320 / 213,
  sigma 2.5; the picture comes out 787 wide at a third of 1.23): the whole frame against the export at the still's resolution is 0
  levels off on 9.0.2 at every size with the two crops, the one proportional crop the still had before 4 to 15 (up to 10 at a third,
  13 to 15 at a sixth); on 4.4.2 the 2-level floor with two crops, 5 to 15 with one; the mask's edges are at most 1.5 px off the
  export's, scaled, with either. The kept pixels of a mask are not held there: under a mask the export itself puts a busy odd picture a
  pixel off the unmasked one (24 to 39 levels, at the delivery's own width too, where the still's graph is the export's text). The GPU
  refuses an `Uncropped` cover (`FoldedFit`), so it draws none of these. **A title** is ordered as a picture of the frame's shape (`rf.is_some() ||
  clip.is_generated()`, as `video_chain.rs` does): the still read the size of an asset a title has none of (unknown, "hangs
  over"), so a title zoomed in under Cover was cropped to the frame and enlarged (its mask on the whole enlarged frame: 246 levels)
  and one zoomed out or moved got a window the export lacks. Golden: structural
  families `zoom-folded`, `cover-uncropped` and their `still-` / `preview-` forms; the moved sets equal them exactly.
  **The still pads a clip as the export does: by whether the clip is animated, not by the pose it samples.** The export
  pads (and gives the plain fit, `Fitted`) only `geom_identity = t.is_identity() && !anim` (`anim = Clip::is_animated`: a
  transform number keyed, the stretch's too, or moved by a behaviour); the still read the sampled `tf` alone, so a keyed clip
  at a moment it samples to the identity was letterboxed to the whole frame there and bare in the file. The still now takes
  `Clip::is_animated` (`still_clip_chain_graded(.., animated, ..)`) and the clip's own `fit_order`. Measured
  (`still_pad_rendered.rs`, 9.0.2, 720x540 into 640x360 Contain, opacity keyed 0 to 1 over a second, frame at 3 s): the
  default hard mask cut the export's middle row at 200..441 and the still's at 160..481 (as 1920 wide: 600..1323 against
  480..1443; 243 levels, mean 10.8), and Blur alike (an animated clip takes no fill); without a mask, a track below showed
  beside the picture in the file and was hidden by black bars in the still (128 levels, mean 17), a vignette was laid over
  the padded frame (42 levels, mean 9.7); a moving position or zoom sampled at its rest pose was placed padded; a keyed
  position under Cover was the plain fit where the export is `Uncropped` (a blur's edge 55 levels). A screen blend's clear
  bars and a plain clip over black changed nothing visible. Now each is the export's to the level, except a `vignette`'s
  5 levels (mean 0.6): its dither is a generator that runs on across frames, which an unanimated clip shows the same. The
  moving-still route and the stretch's rules are unchanged (a stretch that moves already counted). The plan's still mode
  follows (`core-render-plan.md`). **A keyed opacity is the export's `geq` in the still too**: a clip whose opacity has a key below
  1 is drawn by the export through `format=yuva420p,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='(curve)*alpha(X,Y)'` on every
  frame, at 1 included; the still now writes that `geq` with the value it samples (`(v)*alpha(X,Y)`, `(keep)*(v)*alpha(X,Y)` under a
  mask), where it took the static opacity's RGB round trip below 1 and ran nothing at 1. Found on the distro FFmpeg 6.1, whose `geq`
  is not the identity on the colour planes (it copies a plane's last column and row from their neighbours, `geq_edge`): the
  unmasked opacity-keyed stills at 1 were 2 to 3 levels off the export there (a few pixels of the picture's last row, where its V
  plane differs from the row above by a level after the fit `scale`), exact on 9.0.2 and 4.4.2; a masked one ran a `geq` in both
  and was exact. **The larger reasons are on every build:** below 1 the old still's RGB round trip was 4 to 13 levels off the
  export's alpha-only `geq` (7 at 0.5), 33 when turned 30 degrees, and 10 to 59 inside the clip's fades (59 in a fade-in, 10 in a
  fade-out at 1), because its fades ran on `yuv420p` (black 16) where the export's run on the alpha plane (black 0); they run on
  the alpha plane in both now. Each is exact now on 9.0.2 and 4.4.2 (`still_pad_rendered.rs`, the `keyed-opacity-*` cases). The
  plan carries the still's `keyed_alpha` and the compositor draws it as an export frame's (`core-render-plan.md`, `gpu.md`).
  **What it costs:** the one-shot still of an opacity-keyed clip runs a `geq` (measured, 9.0.2, a proxy-shaped input: one keyed
  clip 25-30 ms became 49 at 960 wide and 34-56 became 127 at 1920; three keyed layers 137 became 323 at 1920; on long-GOP
  originals the decode dominates). Plain scrubbing does not pay it (a scrub window already runs the export graph and its frames
  are cached); what pays is a frame a window refuses (inside a fade or a transition, a title's last frame) and the one-shot users:
  the MCP frame tool, the scopes, `export_still`. Follow-up: an alpha-only filter would be exact only where the build's `geq` edge
  is `Exact` (9.0.2, 4.4.2), so it needs a graph that depends on the build, or a change to the export (moving its digests).
  **One alpha level off the grid:** the still writes `fnum(tf.opacity)`, the curve at `transform_at(local)`
  (`still_graph.rs`, `planner.rs`'s Still `keyed_opacity`), where the export evaluates the curve at the frame's time in FFmpeg's
  arithmetic; off the frame grid the truncated alphas differ by a step on 5 of 13,376 sampled frames (export 255, still 254 at the
  end of a ramp starting at 1.3 s, 50 fps). The GPU matches the still. Follow-up: evaluate `keyframe_value(curve,
  ffmpeg_frame_time(k, pick), start)` as the Motion plan does, for the graph and the still plan alike. **GPU coverage:** on a real
  adapter unchanged or better (the fades and quarter turns of a keyed-opacity clip are drawn now); refused where the curve is at 1:
  a dip to white (needed), and mixed matrices where colour is negotiated (FFmpeg 9 style), which is **wider than needed**:
  `convert_refusal`'s arm `|| layer.keyed_alpha.is_some()` fires at `keyed_alpha` 255, although FFmpeg's keyed still at 1 equals
  the unkeyed one in 16 of 16 measured cases (it is needed while a fade runs), and its text says "an opacity below 1" at 1. Follow-up,
  repro `checker/sp/opacity/refused/bt709 over untagged/plain @ 0.75`; not changed here. While the `geq`-edge probe has not answered
  (and under bare A0 caps) every paused frame of an opacity-keyed clip goes to FFmpeg (`Unsupported::KeyedOpacity`).
  **Known differences left:** a clip whose rotation turns (a key or a sway / spin), sampled
  where it is at 0 degrees: the export's `rotate` in its `hypot(iw,ih)` box leaves a 2-column fringe at the picture's edge that
  the still, which writes no `rotate` at 0, does not draw (a sway at its zero: 173 levels worst, mean 0.42). The playback
  stream's window margin is the export's, unscaled at the stream's preview size (`video_chain.rs` `bound_margin` via
  `preview_stream.rs`), so pausing can move a mask edge by a few preview pixels against playback (3 px at 640 wide, 7 with a
  blur of sigma 4): scaling it would move the preview-stream golden. An older one, found in review and not changed here: a
  static opacity on a clip whose position moves is 9 to 12 levels off (a moving still image, 21 to 50 levels off, is fixed: `A moving still`).
  **The shape itself is a property of the project**, not of one render:
  `Timeline.format: Option<Delivery>` (`{width, height, fit, fps?}`) is the frame the cut
  is being made *for*. `export_format` applies it between the footage-derived
  default and an explicit `opts.resolution` — so the shape follows the footage when
  unset (every pre-existing timeline, byte-identical graphs), the project frame when
  set, and a size typed into the export dialog always wins. **The frame rate is the same
  kind of default** (`Delivery.fps`, schema v12): without it `fmt.fps` is the rate of the first
  clip with a picture in stored order — whichever that is in mixed footage (100, 24 and
  29.97 fps: the export an agent got at 24 when the user's earlier ones were 50) — and a
  delivery that states one (`Delivery::rate()`, 1..240, a stored value out of range ignored
  rather than reaching a graph) replaces it, with `opts.fps` still winning over both. `export_format_sourced` also says
  which of the three set it (`FpsSource`: `Options` / `Delivery` / `Footage`, else `Default` 30),
  which `delivery_rate` (the summary's `export_fps`), `exported_frame` and `variant_frame` (what an
  export result reports: `ExportedFrame {width, height, fps, fps_source}`, `None` for an audio
  container or a cut with no picture; computed from `export_timeline`, so a range and a muted
  track count as the render counts them) hand out. `check_delivery_fps` makes `23.976` / `29.97` / `59.94` (within 0.005 of
  `n * 1000 / 1001`) the exact NTSC rate, because FFmpeg reads the short decimals as `2997/100`, not
  `30000/1001` (`Rational::from_fps` of the stored value is the rational a probed 29.97 source has). A variant keeps the
  project's rate (`Timeline::for_delivery` copies `fps` unless the variant names its own), so
  `render_variants` and `together` write every file at it. No golden moves: a delivery with no rate
  builds the argv it always did (`with_no_delivery_rate_the_export_follows_the_first_clip_as_it_always_did`);
  with one, `the_delivery_rate_is_the_default_of_every_render_path_and_an_explicit_one_wins` pins the
  canvas `r=`, every clip's `fps=`, `playback_params`, the preview graph and `render_geometry` (the GPU plan's
  canvas, `scrub`'s grid and the OTIO / EDL rate read the same number). Because
  `preview_resolution` and `build_timeline_frame_args` already derive their canvas
  from `export_format`, the streamed playback, the scrubbed still and the export all
  render the same frame from that one change — `Timeline::slice`/`for_render` carry
  `format` through so range export and playback keep it. `still_clip_chain` honors
  `fit` too (it used to letterbox unconditionally, so the one frame you looked at
  while cutting was the one shape you were never going to ship).
  Every track carries a **mixer strip**: `Track.volume` (the fader) and
  `Track.pan`. The fader rides each clip *after* its own gain and effect chain —
  a channel strip, so pulling a music bed down does not change what its
  compressor was reacting to — and the pan is a **balance** (`Track::pan_gains`,
  pure + unit-tested), not a constant-power law: the side you turn towards stays
  at unity and the other is attenuated away, because leaning a finished stereo
  track should not make it louder. Both are omitted from the graph at their
  neutral values, so every pre-existing mix is byte-identical, and the pan is
  dropped entirely on a mono delivery. A clip's `adelay` is whole milliseconds when its start is one, else an exact sample count (`adelay=NS`, `audio_delay`) — ms rounding put a bar-aligned splice up to 0.5 ms off its neighbour. Tracks flagged `Track.duck` are mixed
  into their own bus and
  `sidechaincompress`'d against the rest before the final sum (music dips under
  dialogue); With `MasterBus.duck_depth_db` set the duck is a **speech gate** instead
  (`duck_gate_chains`): a constant 1.0 through a `sidechaingate` keyed by the rest makes a
  0/1 "speech" curve (300 ms release = hangover), smoothed by a fast (7 Hz) and a slow
  (1.2 Hz) one-pole and maxed (rises in ~50 ms, falls over ~300 ms), and the ducked bus is
  `amultiply`'d by `1 - (1 - depth) * curve` — exactly `depth` dB under speech, verified
  rendered (±0.5 dB). Traps: a sidechain filter **ends with the shorter input**, and the key (the rest of the
  mix) ends where the last clip that is not ducked does, so the compressor path cut a bed off there
  (measured on FFmpeg 9.0.2: 6 s of bed under 2 s of dialogue exported 6 s of picture and 2 s of sound; a
  1 s..5.5 s range of it, 1 s of 4.5; `stream_mix_pcm` and the meters read the same 2 s). **Both duck paths now pad
  the key with an unbounded `apad`**: the compressor's is `duck_compressor_chains` (`[akside]apad[akpad]`, then
  `[aduck][akpad]sidechaincompress=threshold=0.05:ratio=8:attack=20:release=400[aducked]`), the gate's is
  the head of `duck_gate_chains` (the preview's `duck-corpus.ts` reads both chains' literals out of `filter_graph.rs` /
  `audio_graph.rs`, so they stay one string literal per chain). Unbounded because the bus is finite (every clip's chain is trimmed): its own
  last sample is the end, where a `whole_dur` of the timeline's length would round to another sample. While the key speaks the output is
  byte-identical to the unpadded graph; after it the compressor has released and the bus plays at its own level.
  **The bus is endless too, and cut back to its own end afterwards** (`duck_bus_open_chains` / `duck_bus_close_chains`, in
  `filter_graph.rs`, around either duck): the ducked tracks' mix is `[abus]`, then `[abus]asplit=2[abusend][abusin]` and
  `[abusin]apad[aduck]` ahead of the duck, and `[abusend]aeval=1:c=same[abusone]` and `[abusone][aducked]amultiply[aduckend]` after it, the
  sum reading `[aduckend]`. Why (the padded key alone was a race, found on a CI runner: the 6 s picture with 5.840 s of sound in the gate's
  `together` export, 5.925 s in the compressor's `apart`): `sidechaincompress` and `sidechaingate` (`af_sidechaincompress.c` / `af_agate.c`,
  `activate`) buffer both inputs, process the shorter buffer and then **forward the end of the main input as soon as its link queue is
  empty, whatever the main buffer still holds**. The padded key's next frame comes only when the filter has run dry and asked for it, so
  when the bus's last frame and its end reach the graph before that request the filter ends with the bus's last 3584 samples (75 ms; 160 ms
  in another phase) still in its buffer, in every file of a `together` run alike. It is real missing audio, not a measurement artifact:
  284416 of 288000 samples decode, the first 5.89 s sample-identical to a good run, and `ashowinfo` taps in a failing run end the filter's
  output at 284416 with the bus's last 1280-sample frame arriving after it and the key's next pad frame never made. What decides it is how
  the demux / decode threads and the filter thread interleave (read from `ffmpeg_sched.c` / `ffmpeg_filter.c`: the filter thread injects
  every queued input frame before it asks the graph for more output; not traced beyond the logs), so it needs a core with other busy work on it
  (a one-off measurement, not something to repeat on a shared workstation: FFmpeg 9.0.2 pinned to one core with a busy process on every core
  lost the tail in 4 of 2100 compressor `together` renders and 10 of 2100 gate ones, two copies of ffmpeg sharing one core in none of 300,
  a pure-lavfi graph never (the pull order asks for the key first, and
  the end is only ever sent after the last frame was asked for)). With both inputs endless neither filter is handed an end to forward
  early. `amultiply` ends with its shorter input too, but pairs what is queued sample for sample with no buffer of its own, and the
  shorter is the bus's constant 1, so the end is the bus's last sample and times 1 is the identity (the same samples on mono, within a float
  step on stereo, where the final sum's format is no longer chosen by the duck's output). The compressor graph with the endless bus was 0 in 2100 on
  the same footing; the gate's was rendered, not run at that scale. `engine/cli/duck_rendered.rs`
  (`-- --ignored duck_rendered`) pins both paths through the real ffmpeg: the exported length (wav, and an
  mp4 whose sound is as long as its picture to `SOUND_TOLERANCE` = 0.05 s, `RENDERS` = 4 renders of each case because the end was a
  race: a clean render proves little, and 0.075 s used to pass the old 0.1 s), a ranged export, every file of a multi-format export (apart and in one
  run), the streamed mix and the meters (`short_term_max_lufs` is `None` under 3 s of mix), the dip while the key speaks (compressor about -10 dB
  mono / -7.4 dB stereo, gate exactly its depth) and the bed back at its own level after. Its mono cases need a
  newer ffmpeg than 4.4.2: there a mono mix fails at the compressor (`No channel layout for input 1`, with the pad
  or without it; stereo is fine). A digitally
  silent key holds `sidechaingate` **open** (1e-6 floor), and `amix` silently drops a
  negative weight. **The preview ducks the same way**: `frontend/src/lib/duck.ts` ports the
  compressor and the gate chain per sample (the compressor to the float, the gate to 0.06 dB
  against ffmpeg 9.0.2), `duck.test.ts` replays `fixtures/duck-corpus.json`, which
  `duck-corpus.ts` writes through the real ffmpeg from the chains read out of
  `duck_gate_chains` and the compressor line in `build_filter_complex`, and fails when a
  constant there moves. The preview plays a ducked track to its own end, so the one assertion that the
  compressor's key is padded waits on the engine's `fix/duck-key-end` (a todo in `duck.test.ts` until the source says so),
  and the corpus holds the padded chain. `ExportOptions.loudness` (`LoudnessPreset`: youtube / spotify -14, apple
  -16, broadcast -23 LUFS, all -1 dBTP, `loudnorm` TP half a dB under) wins over the bool;
  youtube is byte-identical to `loudnorm: true`.
  `ExportOptions.loudnorm` appends a single-pass `loudnorm` to -14 LUFS
  on the final mix. **Captions and chapters ride along** (`cli/side_files.rs`):
  `ExportOptions.embed_captions` muxes the cut's captions as a soft subtitle stream
  (`mov_text` in mp4 / mov, `webvtt` in webm, `srt` in mkv; `validate_export` refuses it for
  any other container) — **not the default track** (`-disposition:s:0 0`), since the captions
  are burned in as well unless `skip_burned_captions` (neutral `false`, omitted) drops the
  generated overlays from the picture — and `caption_sidecars` writes `.srt` / `.vtt` beside the
  output **only once the render has completed** (a cancelled or failed export never touches a
  file there; a file that cannot be written is reported *after* the render is safe — the finished video
  is not discarded for it, `render_with_progress` writes them outside `discarding_partial`), an existing one refused up front unless `overwrite_sidecars` (the MCP `overwrite`,
  the GUI's confirmation; `check_caption_sidecars` checks every variant first). Captions asked
  for when the cut has none are refused; a range they do not reach just carries none. Chapter
  markers become the
  file's chapters in mp4 / mov / mkv / webm / m4a. The builders stay pure: the render
  (`side_files::prepare`, from `for_render` + the range slice) writes a SubRip and an
  FFMETADATA temp file and names them in the render-only `#[serde(skip)]` fields
  `subtitle_input` / `chapters_input`; the builder then adds `-f srt -i …` / `-f ffmetadata
  -i …` after the clips and titles, `-map N:s:0 -c:s <codec>` and `-map_chapters M`
  (skipped on a first pass). Unset, nothing is added — the golden oracle is unchanged —
  and `export_resource` skips those inputs when judging the GPU lane. The `#[ignore]`d
  `ffprobe_sees_the_subtitle_stream_and_the_chapters` renders mp4 / mkv / webm and probes.
  `ExportOptions.range` renders only a span by building the
  graph from `Timeline::slice(start, end)` (a shifted sub-timeline copy — boundary
  clips retrimmed honoring speed/reverse, keyframes resampled, overlays clipped).
  **The master bus** (`Timeline.master: MasterBus {volume, limiter, ceiling_db}`,
  defaulted and not written while `is_default`) is the last stage of the mix:
  after the final `amix` / duck sum and **before** `loudnorm`, `master_filters`
  (pure + unit-tested) appends `volume=` and `alimiter=limit=…:attack=5:release=100:
  level=0:latency=1`, each omitted while `is_neutral` (unity and no limiter — a
  stored ceiling alone changes nothing), so every earlier graph is byte-identical.
  Two `alimiter` options are load-bearing: its default **auto-levels** (scales the
  output back up so the peak sits at full scale — the ceiling would become makeup
  gain), and without `latency=1` its lookahead delays the whole mix by the attack
  and drops its tail (sound out of step with the picture); an ignored test fails
  without either. **`latency` is probed, not assumed**: FFmpeg 4.4 (Ubuntu 22.04's
  system ffmpeg) has no such option and refuses the whole graph with `Option
  'latency' not found` — every limiter-on export and every `get_levels` —, so
  `alimiter_latency_available()` (once per process, like `zscale_available` /
  `graph_script_flag`: `ffmpeg -h filter=alimiter` lists a `latency` line, pure
  `help_lists_latency`; a binary that will not run reads as having it) decides
  whether `master_filters` spells `:latency=1`. Without it the limiter is emitted
  as `…:level=0` and the mix trails the picture by the 5 ms attack and loses its
  last 5 ms (under a frame at any rate; nothing compensates it). A `cfg(test)`
  thread-local (`with_alimiter_latency`) pins the answer for the unit tests and the
  golden oracle; an ignored test checks the probe against a real `alimiter=…:latency=1`
  run, and the levels tests run on 4.4 as well as 6.1 and 9.0 (their delay check is
  skipped where the option is absent). The ceiling is a **sample**-peak ceiling (no
  oversampling), rounded to six decimals so the text never rides on a libm `pow`'s
  last digit; `get_levels` reports the true peak, which runs *above* the sample
  ceiling (measured on 9.0.2 at a -1 dBFS ceiling: an 11 kHz tone read -0.2 dBTP,
  15 kHz +0.1) — which is why the default ceiling (`MASTER_DEFAULT_CEILING_DB`) is
  **-1.5 dBFS**, `loudnorm`'s own TP target, and not the -1 dBTP that platforms ask
  for. `for_render` / `for_delivery` / `slice` carry
  it (range export and variants keep the mix; the playback stream has no sound),
  `safe_volume` / `safe_ceiling_db` re-clamp in the builder (a `.kerf` never passes
  the clamping ops), and `DiffKind::MasterChanged` stops a master-only agent
  proposal diffing as empty and being discarded by `apply_staged`.
  **The preview plays the same filter**: `frontend/src/lib/alimiter.ts` ports `alimiter` sample for sample as
  current releases have it (4.4–4.4.4, 5.1–5.1.4, 6.0, 6.0.1 and plain 6.1 read an empty lookahead slot,
  `buffer[-1]`, where every other release, and the port, counts it as 0 — the guard is in 7.0 and was
  backported to 4.4.5, 5.1.5 and 6.1.1), and the ignored `alimiter_corpus` test (`engine/cli/alimiter_corpus.rs`) runs seeded signals at
  8 / 44.1 / 48 / 96 kHz — a 0 dB ceiling among them, and a five-second 48 kHz case whose gain comes back past
  unity a dozen times — through the real ffmpeg with `limiter_filter`'s own text into
  `fixtures/alimiter-corpus.json`, which `alimiter.test.ts` replays to the bit (a case over 2000 frames is kept as
  its FNV-1a and length, not its samples). 6.1.1 and 9.0.2 write the same corpus. Bless with
  `KERF_BLESS_CORPUS=1`, which the links corpus shares; a change to the limiter text moves this corpus too.
  **`MasterBus.true_peak`** (opt-in, not written while off, read only with the limiter on) runs the
  limiter oversampled: `aresample=<4×rate>,alimiter=…,aresample=<rate>` (`oversampled`), so the
  peaks between samples stay under the ceiling (rendered: an 11 kHz tone pushed into a -1 dB ceiling
  reads ≤ -0.9 dBTP with it, more without). Latency probing is the same `limiter_filter`.
  **AAC under a ceiling gets `-aac_pns 0`** (`holds_peak_ceiling`: `master.limiter`, or `loudness` /
  `loudnorm`, static or not; `push_output_opts` writes it right after `-c:a aac`, `together.rs` passes
  the first variant's answer to every file since they share its mix). The native encoder's perceptual noise
  substitution (on in the `twoloop` coder, FFmpeg 9.0's default; 4.4 defaults to `fast`) adds isolated +3..+8
  dBTP spikes after click-like transients, even from a mix held at about -1.2 dBTP; with it off every
  test signal stayed within ~1 dB of the WAV export. The option exists in 4.4 and 9.0, so it is not probed.
  Omitted without a ceiling (argv unchanged) and for every other codec; `audio_codec: None` (the container
  picks) is not covered. Ignored test: `an_aac_export_through_the_limiter_keeps_its_true_peak` (`levels.rs`).
  **Static loudness** (`ExportOptions.loudness_static`, with a `loudness` / `loudnorm` target):
  instead of single-pass `loudnorm` (which rides the gain and overshoots TP), `render_with_progress`
  first runs one `levels::static_loudness_gain` pass (after the preflight; skipped when nothing writes
  sound — a silent cut, `include_audio` off, a video-only container; its slot wait is the export's
  `waiting` line and the pass itself is `ExportStage::Metering` with a real fraction, see *Export
  progress* below). `prepare_variants` preflights
  every variant and then measures **once** for all of them; `render_variants` runs it, and the app's
  one-variant-per-call loop calls it first and hands its options on. The pass meters the export's
  own graph with the normalization off and fills the `serde(skip)`
  `loudness_gain_db` with `target − I` (±`LOUDNESS_MAX_GAIN_DB` 30; 0 for a mix under the gate); the
  builder then emits `volume=<g>dB` (omitted under 0.005) and the oversampled limiter at the target's
  -1 dBTP less `STATIC_TP_MARGIN_DB` 0.3 (the resample back rings over what it held). Off, every graph
  is byte-identical; a cancel during the measure is `Cancelled`. Rendered: two passages 18 dB apart
  land on -14 / -23 LUFS ±0.5 and stay 18 dB apart, TP ≤ -0.95; clicks given +10 dB stay ≤ -0.95 dBTP.
  **Export progress** (`cli/progress.rs`, pure + unit-tested). `ExportProgress.fraction` is over the *whole*
  export, `elapsed_secs` since it began; each stage owns a share of the bar (`ExportProgress::within`;
  `metering_share`: 0.08 with a picture, 0.4 for sound alone, 0 when nothing is metered; the render takes the
  rest) and says what it is in `stage` (`ExportStage`: `metering`, `starting`, `rendering`, `finishing`,
  `measuring`). `waiting` (queued for the slot, drawing the animated titles) wins over `stage`. The
  metering pass walks the mix: `MeterParser::position` is the furthest `t:` of the `ebur128` frame log over the
  mix's length, told at every full percent and at most five times a second (`metered_fraction`). **Measured
  on FFmpeg 4.4.2** (`export_progress_rendered.rs`, a 1080p source with one keyframe, range 120–151.5 s,
  x264 slow CRF 17, AAC, faststart): ffmpeg prints **no** `-progress` block while it opens the footage and
  decodes up to an input `-ss`; the first block arrives with the first packet (`out_time_us=0`) and the output
  file is empty until then (12 s on a loaded 16-core machine here, minutes for a long-GOP 4K file) — the
  old loop only parsed `out_time_us`, so the callback said nothing at all and the last words stayed up (the
  metering pass's, at 0.0); with `faststart` the file is rewritten after the last `out_time` and before
  `progress=end`. The range's offset itself is not the cause: the input seek rebases the timestamps, the
  output starts at 0 and is measured against the range's own length. So `run_progress_with` says
  `starting` at spawn and once a second until the first packet; `ProgressReader` reads a block at its
  `progress=` line (`out_time_us`, else `out_time_ms` — microseconds despite the name — else `out_time`;
  `N/A` is no position); a pass is held at 99 % until ffmpeg has exited (`finishing` from 99.8 %, the
  muxer closing the file); the time left is judged from the **first output** (`eta_secs`), not the spawn
  (the first estimate used to read 1136 s). **`EXPORT_STALL` is judged on movement, not on lines**
  (`run_progress_stalling`): a run is stopped after 300 s without one frame more or one later output position;
  FFmpeg 7+ prints a block every `-stats_period` whatever the graph does, so a part stuck on a 45 MP still went
  on "reporting" the same frame for hours. A slow run that moves is never stopped (fake-ffmpeg unit test). The
  error says where it stuck (`stuck at frame N, T s of output` / `nothing written yet`), and a part that fails
  is prefixed with what it draws (`part_drawing`: its span, then each clip with its picture size, most pixels a
  frame first, a still marked `scaled once` or `resampled every frame`). It also covers the silent start: a
  seek that needs more than 300 s of decoding is killed as a stall. `render_variants` gives each file an equal share of what
  metering left (`variants_eta` adds the files still to come to the time left). Not fixed: on FFmpeg 4.4.x
  a single-pass `loudnorm,aresample=<rate>` that reaches an encoder fails with `Cannot select channel
  layout for the link between filters Parsed_aresample … and format_out` (loudnorm leaves the layout
  unset; an `aformat=channel_layouts=` after it works) — static loudness and the levels pass are
  unaffected, and a fix moves every loudnorm graph in the golden oracle.
  **Every delivery frame in one run** (`cli/together.rs`, `render_variants(.., together: true, ..)`):
  `build_together_args` (pure) builds each variant's graph with the export's own
  `build_filter_complex_with` over `for_delivery` + `export_timeline`, then `relabel`s it into a
  namespace (`d<k>_…`; the scanner reads a `[` as ffmpeg's parser does — not quoted, not escaped —
  and a golden test reads every corpus graph back unchanged through it). Filter **instance names**
  are not labels, so they are named apart at the build (`build_filter_complex_with`'s `instances`,
  empty for every graph that runs alone): frame `k > 0` names a keyed reframe `v360@d<k>c3` and its
  `sendcmd` targets that name — `sendcmd` delivers to the first instance of a name only, so a shared
  `v360@c3` left every other frame's camera at its static pose. The first frame keeps the single
  export's names. `v360` is the only commanded instance the export graph has (`ebur128@` is the
  metered graph's, `drawtext` / `volume` take no commands). The clips' inputs must be
  the same argv for every variant (they are: `for_delivery` moves crops and captions only), and each
  input picture read by more than one graph is decoded once and `[N:v]split=K[inN_k]`; the mix is
  the first variant's alone, `[d0_outa]asplit=K[mixk]`, so every file carries the same samples.
  Each variant's animated titles are its own inputs after the clips' (their `[N:v]` shifted), the
  captions / chapters inputs come once after those and are mapped into every output, and each
  output gets `push_output_opts` (the tail `build_export_args_phase` shares) and its path;
  `sinks_from_end` locates the outputs after `tune_inputs` and the spill move the indices.
  `render_variants` returns a `VariantsRun` (status, files completed, whether one run wrote them).
  `render_together` follows `render_with_progress` once for the lot (hwaccel request, titles drawn
  per frame, side files once, sidecars checked first and written after, the software rerun,
  `discard_partial` of every output on anything but `Completed`), and runs through
  `run_ffmpeg_progress_into` with every sink: the foreground lease, the stall bound and the cancel
  as ever, and `cpu::limit_outputs_args` giving each encoder `shared_threads(threads, K)` (the
  decode cap once at the front; nothing at 100%). Refused (`renders_together`) and rendered one
  after another instead: a single variant, two-pass (one stats file per encoder), a hardware
  encoder (one session per file: an NVENC session cap or a second VAAPI upload is unproven here),
  an audio-only container, two variants on one file name; `build_together_args` also answers
  `None` for a cut with no picture. The single-delivery argv is untouched (the golden oracle's
  first 6400 cases; its `together-*` family appends 400 cases of this builder). Rendered
  (`cli/together_rendered.rs`, `#[ignore]`d): x264 `-crf 0` + FLAC in Matroska from two clips with
  sound, a 9:16 framing and an animated title, whole and as a range — every `framemd5` line of
  each file equals the variant rendered alone, and so does every file of a keyed 360 reframe
  (`a_keyed_reframe_pans_in_every_file`); a stop removes all three files, a stop before the
  run spares the files already there. The x264 output of a lossy encode is not compared (the
  encoder threads differ between the two runs).
  **A long export is rendered in parts** (`cli/segments.rs`; the tests are `segments_tests.rs`, pure, and
  `segments_rendered.rs`, `#[ignore]`d). One run opens **every** clip of the span as an input, and each started
  decoder holds its frames in flight whether or not the cut has reached its clip. Measured (FFmpeg 4.4.2, 16 threads,
  4K / 5.3K HEVC 10-bit, x264 `veryfast` to 1080p50): a decoder costs 0.8 / 1.5 GB at default threads (about 95 MB per
  megapixel, in proportion to its threads; 270 / 460 MB at two), so 4 UHD inputs hold 4.4 GB before the first frame
  and 8 went over 6.6 GB; the reported reel (47 inputs) took 7.2 GB in 6 s on the pinned 9.0.2 with no frame out, and
  21 GB in 20 s on the Windows build with `d3d11va`, then sat at 0 frames until killed (the 300 s stall).
  `plan_export` plans the span into parts **only when the whole span is over `SEGMENT_LIMITS`** (32 megapixels
  of open decode area, 16 inputs, 6 blended clips; a still counts a quarter): below it nothing here runs and the argv is the single
  run's, byte for byte (the golden oracle's first 8000 cases). `KERF_EXPORT_PARTS=off` never splits, a number
  replaces the 32; a gif, an audio-only container, a VAAPI encode, and a cut no cut can help are left whole.
  The blend limit is the backstop for what cannot fold (cuts that share a frame, a tick not recorded) and for folds that nest:
  `PlanClip::fork` is `Own` (one fork) or one of a folded `Run` (the clips of it a part holds cost what they would nested, up to
  `RUN_FORKS`); a part nests 6 forks at most (`PLAYBACK_LIMITS` too). The runs are the whole cut's (`blend_folds`): a part holding two
  or more clips of one folds them. The golden parts oracle passes `blends: usize::MAX`. **A cut is made for the forks only if it lowers
  the heaviest part**: layers on screen together nest in every part, and a part costs a lossless write and read (9.0.2: 8 stacked
  layers 6.8 s whole, 8.9 s in 6 parts; 9 layers 17 s and 30 s).
  * **Where to cut** (`plan_parts`, pure): greedily from the front, each part reaching as far as the limits allow, at
    the frame where a clip's last drawable frame has gone or the next one's first comes (`touch`: a hair wide,
    the window closed at both ends as `between` is, so a hard cut is one frame of overlap), preferring a cut no clip
    straddles. A clip that straddles a cut is an input of **both** parts, read from **its own start in both**
    with its own seek, trim, fades and keys, so a transition, a fade or a keyed zoom across a cut is the single
    run's chain, not an approximation of it. A footage clip is not cut through if that makes a part decode more than
    `preroll_s` (20 s) of source to drop it (a long clip under many short ones keeps the cut away: re-seeking a
    clip mid-way would have to know its first frame's timestamp, which `-ss` rebases away). A **still image** costs
    nothing: its frames are made up, so a part restarts it (`Restart`: `-f image2 -pattern_type none -framerate`,
    `loop=loop=n-1:size=1,settb,setpts=N+k,trim=end_frame=n`, the end from `frame_pick::fps_span`, the model of the
    `fps` pick) at the cut however long it has been on screen — unless something keeps a count across frames (a
    keyed crop's or a moving still's `perspective`, `vignette`'s dither, speed, reverse), when it is read from its
    start like footage.
  * **Time is the export's.** A part's canvas is frames `first..first+n` of the whole export's (`color=...:d=(n-0.5)/fps`,
    `setpts=N+first`: counted in frames, a half frame of slack in the duration so no rounding adds or drops
    one), the clips' chains come from `build_filter_complex_with` unchanged (given the **whole cut's** `ClipFx` table
    and a plan over the clips of the part, `Scope` / `InputScope`), and every timestamp a clip, title or caption
    expression sees is the one it has in the single run; the part is shifted to start at zero only as it leaves the
    graph (`setpts=PTS-STARTPTS`). Nothing is rebased, so nothing moves by an ulp. Titles (floating SVG) read the
    pictures of the whole export's directory from the first one the part needs (`-start_number`); captions are the
    overlays that touch it. A part with no clip is the canvas in the 8-bit 4:2:0 the overlays compose in.
    `canvas_frames` reproduces `color=d=`'s frame count (checked against the binary). A clip's **chain is the whole
    run's** for the same reason: the fit order (`Clip::fit_order`: a zoom in folded into the fit, a Cover left
    uncropped, or fitted first) is decided by the clip, the frame and the clip's picture, so a still the part restarts
    keeps its asset's size for `cover_overflows` (only a title and a reprojected picture are the frame's size; the
    stamp is not the test). `a_part_fits_and_zooms_a_clip_in_the_order_the_whole_export_does` (a keyed zoom that holds
    still, Cover clips and stills restarted at a cut) and the corpus test in `golden.rs` hold every part's chains against the whole's.
  * **The join is lossless, and the encode is one.** Each part is FFV1 (intra, `-coder 1`, in Matroska, `-pix_fmt yuv420p`
    — **every part the same format**: a mid-stream change of pixel format made the concat reader reconfigure the graph and
    lose frames) of exactly its frame count, checked from ffmpeg's `frame=`; the **last pass** reads them with the concat
    demuxer (each file with its exact `duration`), re-stamps `settb=expr=1/fps,setpts=N`, and writes the file with the
    user's codec, rate control, two passes, faststart, hardware encoder and container options through the same
    `push_output_opts`. Why not encode each part in the final codec and `concat -c copy`: that needs identical SPS
    / GOP / rate-control state at every join and clean DTS across B-frame delays (the seams this design cannot have: one
    encoder, one frame sequence), does nothing for two-pass, gif or a hardware session, and faststart would need a
    remux anyway. The cost is disk: a lossless intermediate of the span (1080p50 is about 12 MB/s), in
    `<cache>/kerf/segments/<pid>-<n>` (or `KERF_SEGMENT_DIR`), removed on success, failure, cancel and panic (`KERF_KEEP_PARTS` keeps it
    for debugging; a dead process's are swept at the next start).
  * **Sound is one pass.** The last pass mixes the whole cut from the clips that have any, each opened `-vn`
    (`InputScope::sound_only`, no picture decoder dragged along; `InputPlan::base` shifts the graph's `[N:a]` past the concat
    input), through the export's own audio graph, so ducking, the master bus, `loudnorm`, the static loudness gain and the
    encoder see the whole program: no click, gap or pumping at a join is possible, not merely unlikely. On 4.4.2 the sound of a
    cut in parts is sample-for-sample the whole export's; on 9.0.2 two runs of the *same* whole export differ in the last
    0.1 to 0.25 s (loudnorm's flush, by up to 0.08 of full scale), so the tests allow the last half second.
  * **Budget and watchdog.** The parts and the last pass run under **one** foreground `cpu::lease` taken first
    (nothing queued gets in between), each as a `run_ffmpeg_progress_counted` child with the stall watchdog and cancel
    as ever; each part's decoders are `-threads 4` (`cpu::cap_input_threads`: `limit_args`' head flags reach only the first
    input's group, so every other decoder used to run on all cores), a third of the memory per megapixel and 70 fps
    against 86 for 4K HEVC 10-bit. `ExportProgress.part` (`ExportPart`: `rendering part 2 of 5`, then `encoding`) rides beside
    `stage` (each part's run reports `Starting` / `Rendering` as any run does, its `Finishing` told as `Rendering`: only the last pass closes
    the file; the parts take 55 % of the bar, the last pass the rest); `together` refuses a cut that needs parts (each delivery
    renders in parts on its own).
  * **Measured** on the reported shape (43 inputs: 4K / 5.3K HEVC 10-bit at 24 / 29.97 / 30, three PNG overlays across
    the whole span, a music bed; 1080p50 libx264 `veryfast` crf 17, 60 s, pinned 9.0.2): single run killed at 7.2 GB in 6 s
    with no frame out; in 42 parts it completes in 195 s, first progress after 11.5 s, peak 1.3 GB over all children. `a_reel_of_many_big_inputs_completes_in_parts_...` (24 UHD
    inputs, `#[ignore]`d) holds the peak under 2.5 GB. Rendered whole and in parts, lossless, every frame and every
    sample of a timeline with a crossfade, a dip, fades, a keyed zoom, a speed change, a faded logo, an animated SVG title and
    captions is the same at the planner's cuts and at cuts chosen inside each of those, in 8 and 10 bit, on 4.4.2 and 9.0.2;
    golden: `golden/parts.txt` (`core-golden.md`). Not done: cutting a long footage clip mid-way (it keeps the cuts
    away), `together` in parts (one delivery at a time instead), pipelining the parts into the encode (the intermediate
    exists whole before the last pass starts), and a free-space check before the parts start.
  **Levels** (`Project::levels_inputs` → static `measure_levels` → `engine::mix_levels`,
  `engine/cli/levels.rs`; lock-free split again): one ffmpeg pass over the export's own
  audio graph. `build_filter_complex_metered` is `build_filter_complex` plus taps
  (byte-identical with metering off): each track's clips are summed into a submix,
  `asplit` into an `ebur128@t<i>` meter, and the finished mix — after the master and
  the optional `loudnorm` — is tapped last, so the master reading is what the file
  contains (an ignored test renders the file and reads it back). A track's reading is
  its strip output, before the duck bus and the master; every tap reads sample + **true**
  peak (`peak=sample+true`: the oversampling roughly doubles a meter's cost — measured
  about 5 ms of work per second of audio per tap — and which track is hot is the
  question). `MeterParser` reads stderr line by
  line — frame lines carry the short-term maximum (`-120.7` until the first 3 s
  window closes is `None`), the `Summary:` block is one log call so only its first
  line is prefixed — and `-inf` / the -70 LUFS gate floor read as `None`. Whole-file,
  so `cpu::lease` + thread caps; a stall watchdog (120 s with no stderr line; a meter
  logs ten a second) and `cancel` kill the child. `Levels.notes` is the advice
  against -14 LUFS / -1 dBTP, and it takes the **master bus** the mix went through
  (`Levels::new(.., &timeline.master)`, `level_notes`): over -1 dBTP with the limiter
  off says turn it on with true-peak limiting, but with it **already on** says turn on
  `set_master_true_peak` or lower its ceiling by the overshoot plus 0.5 dB
  (`LEVELS_CEILING_MARGIN_DB`, clamped to the filter's floor; at the floor, lower the
  master instead) — the old advice looped an agent that followed it, because the plain
  limiter holds the sample peak and the overshoot is between samples. With `true_peak`
  already on only the lower ceiling (or, at the floor, the master) is offered.
  A track over 0 dBFS before the master is told so without claiming a clip: the graph
  is float, so nothing clips until the mix is written and the master can still bring
  it under. `levels.ts` `levelNotes` mirrors the words exactly (a string in both
  languages' tests pins that).
  **An export reads back what it wrote** (`cli/written.rs`, `render_measured` / `render_variants_measured`,
  `measure_export` underneath). `get_levels` measures the timeline's mix; the file is what a platform judges and a
  lossy encode moves (an AAC re-encode put a limited peak back over its ceiling, and an agent had to run
  `ffmpeg -af ebur128=peak=true` itself). After a **completed** export (`render_with_progress`'s own
  contract is unchanged: it returns a `RenderStatus`) the file is probed — `ffprobe -show_format -show_streams`,
  `output_bounded_cancellable` 60 s — into an `ExportReport`: `container` (ffprobe's format name), `duration_secs`,
  `size_bytes`, overall `bit_rate` (the size over the length when the container does not say), `video` (codec, size,
  fps — the average, else `r_frame_rate` —, `pix_fmt`, bit rate), `audio` (codec, rate, channels, bit rate: what the
  packets add up to, not the `-b:a` asked for). With sound its first audio stream is metered —
  `ffmpeg -vn -sn -dn -i file -map 0:a:0 -af ebur128@file=peak=sample+true -f null -`, read by the same
  `levels::run_meters` loop and `MeterParser` as the levels pass — into `loudness` (a `LevelReading`: integrated,
  range, sample and true peak, short-term maximum), beside the `target` (`LoudnessPreset` of `loudness` / `loudnorm`)
  and `true_peak_over_db`, how far the true peak is over that target's ceiling (compared to a tenth, as shown, and
  only when over). **It never fails the export**: the file is written and valid, so a probe or meter failure, or a
  stop, is `problem` and the rest stands; Stop during it keeps the finished file. It is the last part of the same job
  (`ExportStage::Measuring` in the last `VERIFY_SHARE` 3 % of the bar, ended at 1.0; each file of a multi-format
  export takes an equal share) and **ungated** like `stream_mix_pcm` — `cap_args`-capped and niced, no heavy-job
  lease: it reads a file the export just wrote (hot in the page cache) at about 1 % of real time, and taking the
  slot would let a proxy that started meanwhile hold a finished export's answer for minutes. A multi-format run
  that did not complete returns no reports (a stopped single pass removed every file; one after another keeps
  files that were never measured). Rendered (`#[ignore]`d, `written.rs`, `export_progress_rendered.rs`): a static
  -14 LUFS AAC mp4 reads -14.0 LUFS / -13.9 dBTP from the file, a sound-only wav has no picture, a silent mp4 no
  loudness, a missing file and a stop are reported not raised, and each variant is read at its own frame.
  **`stream_mix_pcm`** (same file) is the other reader of that graph: `build_mix_pcm_args` is `build_filter_complex` (no meters)
  with `-map [outa] -ac N -ar R -f f32le pipe:1`, streamed through `pump_pcm_cancellable` — what band balance measures over
  a range of the mix (`engine-media.md`); ungated, `cap_args`-capped and niced like the agent's other reads.
  **The export size estimate** (`cli/export_size.rs`; pure tests `export_size_tests.rs`, measured ones `export_size_rendered.rs`,
  `#[ignore]`d). What the dialog shows beside Export and what the platform check holds against a platform's cap, before
  anyone waits for the render: pure, **no ffmpeg, no file read, no lock**. `export_size_inputs(timeline, assets, opts)` ->
  `SizeInputs` (the length of the range or the cut, the picture as the export renders it — an `ExportedFrame`: size, rate and
  where the rate came from — and the sound's rate and channels) gates exactly as `build_export_args` does (`export_timeline`,
  `export_format_sourced`, `clip_sounds`: an audio-only container has no picture, a GIF no sound, `include_audio` off no sound,
  a muted track is absent); `estimate_size(&SizeInputs, &ExportOptions)` -> `SizeEstimate { basis, low_bytes, high_bytes, note }`
  is total (any options and inputs answer, `unknown` with a reason for what the model lacks: an empty cut, nothing to write, an
  encoder or an audio codec it does not know, a bitrate mode with no bitrate, or one ffmpeg reads as nothing); `estimate_export(timeline, assets, opts, deliveries)` -> `ExportSizeEstimate { files: [FileSizeEstimate { delivery?,
  duration_secs, frame?, estimate }], total? }`, one file or one per delivery frame (`for_delivery`, the delivery's own size and
  fit, as `render_variants` writes them; `total` absent when any file is `unknown`). `Project::export_size_inputs()` snapshots the
  working timeline and the original assets under the lock (`ExportSizeInputs`, an agent is sized on its own proposal), the
  static `Project::estimate_export_size(&inputs, &opts, &deliveries)` computes without it, so the dialog re-runs the second
  on every change of options; `platform_report_sized(frame, range, bounds)` is `core-render-plan.md`'s. What changes the
  estimate: container, `video_codec` / `audio_codec`, `rate_control`, `crf`, `video_bitrate` (+ `max_rate`), `preset`, `tune`,
  `profile_v`, `pix_fmt`, `prores_profile`, `resolution` / `fit` / `fps` (and the project's delivery format and rate), the
  audio bitrate, rate and channels, `include_audio`, `embed_captions`, `range`, the cut. What does not: `hwaccel`, `faststart`,
  loudness, metadata, caption sidecars, the GIF dither (0.07..0.11 bytes per pixel per frame on soft footage, inside the GIF band).
  `SizeBasis`: **`exact`** — PCM is rate x channels x width x length, constant-bitrate MP3 its bitrate (both within the
  container's headers: under 1 kB beside 3.8 MB of WAV, about 3 % wide for MP3, whose bitrates not on its own list snap and
  read `targeted`); **`targeted`** — a video or lossy-audio bitrate x length; **`measured`** — sample encodes of the cut, below; **`modelled`** — constant quality, ProRes, GIF,
  lossless, FLAC / ALAC, hardware; **`unknown`** (bounds 0, `bounds()` is `None`). The low end is a **floor** and the high end a
  **ceiling**, never a prediction; the log-midpoint (`sqrt(low x high)`) is where plain footage landed (0.43..0.75 of the way up
  the band) and is what a UI that wants one figure may show with the range beside it.
  **The CRF model** is two curves per codec of bits per pixel per frame against the CRF at 1080p30 8-bit 4:2:0, halving every
  N CRF steps: `low` for soft pictures (a talking head, a slide, a screen) and `high` for grainy, high-detail ones. Measured on
  the pinned FFmpeg 9.0.2 on three lavfi classes — soft (`testsrc2` blurred), plain (`testsrc2`), grainy (`testsrc2` + temporal
  `noise`, pre-encoded at 0.405 bpp as a camera would hand it, so compressed footage, not raw noise): x264 medium CRF 23
  0.014 / 0.098 / 0.58 bpp (CRF 14..38: 0.034..0.0047 / 0.20..0.017 / 1.46..0.022), x265 CRF 23 0.0061 / 0.13 / 0.54,
  SVT-AV1 preset 8 CRF 30 0.0045 / 0.14 / 0.54, VP9 `-cpu-used 4` CRF 31 0.0051 / 0.12 / 0.64. The low curve sits at 0.6x the
  soft class and the high at 1.4x the grainy (`H264` / `HEVC` / `AV1` / `VP9`, halving every 8.4 / 8.5 / 12 / 10 CRF steps low
  and 7 / 6.5 / 7 / 8 high). Factors on top, each measured on the same classes: **size** (soft 4K read 0.65x, 360p 2.6x of
  1080p's per pixel, grainy flat: the floor falls with pixels^-0.35 above 1080p and never rises, the ceiling does not
  move); **frame rate** (60 fps 0.67x soft / 0.83x grainy of 30, 15 fps 1.4x / 1.2x: `(fps/30)^-0.6` on the floor,
  `^-0.3` on the ceiling, fps held to 12..120); **preset** (x264 ultrafast 2.7x soft / 1.7x grainy, superfast 2.0x / 1.3x,
  veryslow 0.76x soft; x265 ultrafast 0.82x soft / 0.61x grainy; SVT 2..12 0.78..1.15x; VP9 `-cpu-used` 0..8 0.86..1.04x);
  **tune / profile / pix_fmt** (they only raise the ceiling: grain 1.6x, zerolatency 1.5x, fastdecode 1.3x, stillimage
  1.2x, baseline 1.15x, 4:2:2 / 4:4:4 1.3x, all capped at 2x together; animation lowers the floor 0.8x); **no `-crf`** reads
  the encoder's own default (x264 23, x265 28, SVT-AV1 35, VP9 about 32, measured identical to those CRFs; a hardware
  encoder the dialog's default, 23 / 25 / 30). With **no encoder named** ffmpeg 9.0.2 takes x264 and AAC for mp4 and
  mov, x264 and Vorbis for mkv, VP9 and Opus for webm (checked, and held by the bare-container rows of the rendered tests).
  **`-crf 0` on `libsvtav1` is not lossless** (`push_video_opts`, fixed): ffmpeg's wrapper reads 0 as "no CRF" and wrote the
  default (35), at exactly the bytes of no `-crf` at all, so `RateControl::Lossless` and the dialog's CRF 0 were lossy for
  that encoder. It is `-svtav1-params lossless=1` now (no `-crf`), for the Lossless mode and for `crf: 0` in the CRF mode,
  as `-crf 0` is lossless for x264; bit-exact on the pinned 9.0.2 (SVT-AV1 4.2.0), held by the decoded md5 of an export against
  an x264 lossless export of the same cut (`svt_av1_lossless_export_decodes_to_the_same_pixels_as_x264_lossless`,
  `#[ignore]`d). An SVT-AV1 old enough not to know the key warns and ignores it (the old defect again, unverified on those
  builds; the app ships the pinned one). Golden: the export and parts digests moved in 60 blocks, 95 cases, exactly the
  `libsvtav1` cases with Lossless or CRF 0 that write a picture (126 such cases; the other 31 are audio-only containers or a
  range past the picture, no `-c:v`); still and preview did not move. The frontend's `buildCommandPreview` prints
  `-svtav1-params lossless=1` for it. x264 / x265 / VP9 `-crf 0` / `-lossless 1` read 0.08..9 bpp (measured 0.15..8.4 over the classes and white
  noise; SVT-AV1 `lossless=1` 0.59 / 0.69 / 4.6 at 360p). **ProRes** is intra at a rate the profile sets: bpp per profile
  (Proxy 0.30..1.0, LT 0.65..2.2, Standard 0.85..3.1, HQ 1.15..4.7, 4444 / XQ 1.5..19; Apple's 220 Mbps for HQ is inside), the
  soft end falling with pixels^-0.35 and the grainy end rising below 1080p with (1080p/pixels)^0.3 (HQ grainy 6.2 bpp at 360p,
  3.7 at 4K); the CRF and the rate control are not read. **GIF**: 0.01..0.9 bytes per pixel per frame (measured 0.001
  static, 0.05..0.10 gradients and blur, 0.62..0.68 grain; any dither); frames x pixels, so the 480p 15 fps preset.
  **A bitrate** is `x264 -b:v` x length with a hold that depends on the length: low 0.6x, high `1.1 + (5 s / length)^1.7`
  capped at 3x (single-pass ABR on grainy 1080p at 8 Mbps landed 1.71x at 5 s, 1.28x at 10 s, 1.10x at 20 s, 1.04x at 40 s;
  two-pass 1.0x from 10 s, 1.6..2.6x at 3-5 s: the first keyframe is spent before the average settles). A smooth gradient or a
  static card written at a target far over what it needs comes out well under it (0.34x, 0.00x): the low end holds for pictures
  that need the bits, the high end for every picture. A `max_rate` under the target is the target (x264 / x265 / NVENC);
  hardware encoders read a 0.45x floor and a top 1.35x the software one, `modelled`. **Sound**: `aac` up to 1.08x of its
  bitrate (default 64 kbps a channel, 71 measured mono) with a 100 B/s silence floor (silence 4 kbps whatever the target; 320k
  cannot be spent: 233..284), `libopus` the same to 1.6x of its bitrate (VBR: 0.7..1.4x of 128k; the default is 96k and does
  not halve in mono: 121..139 stereo, 89 mono on tones), Vorbis, matroska's default, a quality not a bitrate (6 kbps silence,
  30..35 tones, 83 noise: 128k x 1.1 on top, `modelled`), `libmp3lame` CBR (default 128k stereo, **64k mono**), FLAC / ALAC 0.001..1.7x of 16-bit PCM (silence to
  noise; ALAC on the export graph's silence wrote 0.5x, not the 4 kbps a direct encode did). **Container**: fixed 1..24 kB, 12-16
  B a frame and 200-400 B a second of sound, x0.5 low and x2 high; embedded captions 200 kB on top of the high end.
  **Hardware encoders** read the software curve of their codec (H.264 and HEVC both the x264 curve: the one clip on an RX 7900
  XT, `hw_qp`, put `hevc_amf` at the x264 size; AV1 the SVT-AV1 curve) with the floor x0.6 / ceiling x1.8 for AMF and VAAPI and
  x0.5 / x2.5 for NVENC and QuickSync, x0.4 / x3 for VideoToolbox (nothing measured): wider because there is no data, and the
  note says so. No hardware encoder ran for the calibration (WSL has none), so those widths are unverified;
  `a_hardware_encoders_band_holds_when_there_is_one` measures them on a machine that has one. **How wide it ended up**
  (rendered, 192 files, all inside): x264 CRF 74..145x (about 100x at 1080p; the Web 1080p default CRF 20 is 252 kB..25 MB for
  three seconds), x265 160..230x, VP9 110..380x, SVT-AV1 170..385x, a bare `.webm` (VP9 + Opus) 310x, ProRes 3..9x, GIF 90x, lossless 110..200x, bitrate 2..2.6x,
  AAC 53..127x (silence), FLAC / ALAC 740..835x, exact 1.0x. Headroom: the grainy CRF class sits 0.75..0.97 of the way up
  the band (the closest tops, high / real: SVT-AV1 1.21x, x264 1.32x, VP9 1.40x, GIF 1.42x, x265 1.44x, ProRes 1.44x, bitrate
  1.13x, AAC 1.13x), the soft class 0.06..0.43 (x264 1.34x above the floor at worst). **Outside the band on purpose**: raw white noise (x264 CRF 23 costs 2.8 bpp, 3.5x the top;
  at CRF 14 4.4), a source with more bits per pixel than the 0.405 bpp one (60 Mbps noise at 1080p30 costs 1.15 bpp at CRF 23,
  1.4x the top), and a static card (0.0005 bpp) or a still-image slideshow, which can come out under the low end. Nothing a
  camera records is noise, and a band that covered it would say "up to gigabytes" of every export. Not modelled: image-sequence
  outputs (no container writes one), a source's own bitrate (a picture's complexity is the one thing that would narrow the
  band, and `StreamInfo` carries no bit rate or size; the files are not read), HDR / 10-bit sources beyond the pix_fmt factor, the
  Insta360 stitch, and burned-in captions or titles. The frontend's open end "no size warnings until an engine estimate
  exists" has its engine half here and in `platform_report_sized`.
  **The measured estimate** (`cli/export_size_measure.rs`; pure and stand-in tests `export_size_measure_tests.rs`, real ones
  `export_size_measure_rendered.rs` (the helpers and one smoke test) and `export_size_measure_calibration.rs`): a model band of ×74–385 at a CRF
  is true and not worth showing, because the footage is the one thing that decides it and it can be read.
  `measure_export_size(timeline, assets, opts, deliveries, budget, progress, cancel)` -> the same `ExportSizeEstimate`
  (`Project::measure_export_size(&inputs, &opts, &deliveries, budget, &mut progress, &cancel)`, static, over the same `ExportSizeInputs`;
  `DEFAULT_MEASURE_BUDGET` 8 s, `MAX_MEASURE_BUDGET` 10 min; `SizeMeasureProgress { windows_done, windows_planned }`, per shape) with basis
  **`measured`** for every file the model could only bound (`modelled`: CRF, ProRes, GIF, lossless, hardware, FLAC / ALAC / Vorbis); `exact`,
  `targeted` and `unknown` files are the model's, nothing spawned. A measured `SizeEstimate` also carries `sampled { sampled_secs, total_secs, whole }`
  and `floor_bytes` (below). **The only error is `Error::Cancelled`**: by `cancel`, or because a later call started; everything else (an encoder
  that failed, the first window late, no room in the temp folder, a hardware encoder beside an export, a temp folder that cannot be made) is the
  model's estimate with the reason appended to its note. **What it promises**: the range holds *if the sampled seconds are typical of the cut*; a busy
  stretch the samples missed makes the file larger and **the high end is not a guarantee** (the note says so: "sampled 7 of 60 s ... a busy stretch
  the samples missed would make the file larger"; calibrated by a 3 s burst of noise in one calm asset that no window landed on: real 7.27 MB, the
  measured band 4.90–7.11 MB, 26 % over the centre and 2 % over the high end; the model's ceiling, 42 MB, held it). **A platform error is never built
  on a sampled low end**: `SizeBounds.floor_bytes` is the model's own floor, or a whole encode's, or the lower of the model's floor and the measured low
  end for windows, and `check_sized` errors only on the floor (`core-render-plan.md`). **Surface contract**: show the instant
  `estimate_export_size` first; debounce changes of options (a few hundred ms); call `measure_export_size` off the lock in a job with a cancel flag and
  cancel it on every change of options (a newer call supersedes an older one anyway, which then returns `Cancelled`: one measurement runs at a time per
  process, the latest; a call with nothing to measure, or cancelled before it started, does not supersede); do not call it while an export is running
  if the encoder is a hardware one (decided here, below); show `estimate.note` and `sampled`, and the range as a range.
  **Windows**: `planned_windows` = 3 + one per 15 s of the span, at most 12, of `WINDOW_SECS` 1 s, evenly spaced, each snapped inside the clip under it,
  the footage no window landed on given one (the footage with two gives one up), each speaking for the stretch of the span nearest it (`weight`); a
  span of 5 s or less, or one the windows would cover half of, is encoded **whole**. `plan_windows` is pure and deterministic; they run in `spread_order`
  (the middle, then each half's middle) so the ones done when the time ends are spread. **Real encode**: `build_export_args` over `range: window` of the
  original timeline (the builders and the golden untouched), `tune_export_args`, the export's own container written to a temp file in a folder removed on
  every way out. **Left out of a sample**, and named in the note when the cut has it (`LeftOut`): title clips and SVG overlays (their pictures are drawn
  under the heavy slot), captions muxed in (`embed_captions`), chapters, loudness normalisation; also `faststart` and the title tag. **Burned captions
  are the real export's**: the options' `skip_burned_captions` is kept, so the graph burns them (and typed titles, drawn by the graph) as the export does.
  **Read**: one `ffprobe -show_packets`; the **first picture packet is the window's forced keyframe** (a keyframe in 30 frames of a window, one in 250 of a
  file) and is left out of the rate, the sound's first (priming) the same; `K x (I - P)` is added back for the periodic keyframes of the whole (`K` =
  frames / the encoder's default interval, measured on 9.0.2 at 30 fps: x264 / x265 250, VP9 128, SVT-AV1 161, plus one at each cut; ProRes and GIF none).
  **Band**: half-width `max(15 %, t x se)`, `se` Wolter's successive-difference standard error of the mean of the windows' rate in time order, `t` Student's
  two-sided 95 % for `done - 1` degrees of freedom (12.7 for two windows, 2.8 for five, 2.4 for seven; `student_t95`), opened by `sqrt(planned / done)`
  when the time stopped it short, 50 % for a single window, 5 % for a whole encode, doubled for a hardware encoder, capped at 3; **asymmetric**: the low
  end is `half` under the centre, the high end `half x 1.5` over it (a burst costs more than a lull saves; a whole encode is symmetric); the container's
  overhead is added. **Lane: ungated, niced, thread-capped**, not a `cpu::lease`: a window is a moment read of a second, like a scrubbed frame, wanted now
  by a dialog, and a foreground lease would queue behind a running export, proxy or analysis (minutes) while the budget ran out; the price is that it shares
  the cores with a running render, so it runs as the export's own reads do: `cpu::background_always` (below-normal priority even at a 100 % CPU budget, as filmstrips run beside a heavy job) and
  `cpu::budget().shared(2)` (half the budget's threads). **Hardware encoders**: not sampled while a foreground job holds or waits for the gate
  (`cpu::foreground_busy()`, a read taking no place): their encoder sessions are limited (consumer NVENC counts them) and a sample must not take one from
  the export; that file falls back to the model with the reason. **What the budget bounds**: when a window may *begin* (one the average cost says will
  not finish is not begun); a window that has begun is killed at the budget plus 2 s (3 s from its start at least); the `ffprobe` of its file is held to what is left of that (2 s at least, 20 s at most);
  the hardware-decode retry in software takes what is left and is skipped when none is. **Not under the budget**: the asset time-base backfill (made
  only while the budget is not spent, and after the first cancel poll; its probes have their own limits), the SVT-AV1 capability probe of a lossless SVT-AV1
  request (once per binary, 20 s) and a VAAPI device wait (10 s). `started + budget` is `checked_add`, the budget clamped to 10 min. **Disk**: before
  any window is made the model's high end for the longest one must fit under `TEMP_CAP` (512 MB) and half the free space of the temp folder (Unix:
  `statvfs`; elsewhere only the cap), else the file falls back with the reason; every window encode carries `-fs` (3x that estimate, 512 MB at most) as a
  hard stop and a file that reached it is a failure. **Several deliveries**: shapes that share a fit, an aspect and a rate are one group (`measure_groups`): the
  largest is encoded and the others are its measurement scaled by the model's ratio (the geometric middle of each band) with 30 % more room, saying so;
  a shape of another fit or aspect is measured on its own, each group in an equal share of what is left of the budget (fewer windows, a wider band), and a
  group the budget cannot reach falls back to the model with the reason. **Why**: the same 360x640 pixels exported cover, contained with bars and blur-filled
  were 9.40, 2.36 and 3.35 MB. **Measured** (rendered, 53 full exports, all inside except the burst above): a minute of 360p soft > plain > grainy in each order, seven
  windows, **x264 ×4.6–7.2** (1.1–1.4 s), x265 ×4.2–6.3 (2.6–2.9 s), SVT-AV1 ×4.2–6.5 (2.0–2.2 s), VP9 ×4.7–7.7 (2.8–3.2 s), ProRes ×1.5–1.7, GIF
  ×3.6–4.3, lossless x264 / SVT-AV1 ×4.8–6.3 (1.3–3.1 s), with AAC ×4.4–5.3, FLAC ×5.7–12, ALAC ×1.5–1.6; footage that does not change **×1.44–1.48** (40 s,
  five windows, 0.7–1.2 s) and a short cut encoded whole **×1.12–1.28**; **1080p**, 30 s of three sections, five windows: x264 CRF 20 **×24 in 5.4 s**, x265 ×24 in
  7.5 s, SVT-AV1 ×17 in 4.2 s (against the model's ×100, ×200 and ×300; the Student multiplier and the skew widened these from ×5, ×4.5 and ×4.1 of the plain
  twice-the-error band, which five windows over a 40-to-1 spread cannot honestly narrow); six shapes in 5.5 s: ×7.8 (cover 360x640), ×13 (270x480
  cover, scaled from it), ×5.1 (square), ×5.4 (landscape with bars), ×2.5 (portrait with bars), ×2.3 (blur fill). The real size sat inside every band that does not
  claim a burst: at least 1.05x above the low end and 1.06x under the high (the whole-cut and even-footage rows). A 0.5 s budget on x265 veryslow at 1080p returned
  the model's answer in 3.1 s. **Tests**: the stand-in tests (unix) run a hung ffmpeg, a hung ffprobe and a cancel during either as `exec sleep` scripts that
  write their pid and assert the process is gone, a newer call superseding an older, the temp bound spawning nothing, the hardware rule; the plan, the
  band, the keyframe correction and the notes are pure tests. **CI**: the real suites are `export_size_calibration` and `export_size_measure_calibration`
  (tuned on the pinned FFmpeg 9 on one machine, minutes long, assert widths and a budget's wall time): `ci.yml` `--skip`s both and each test returns unless
  `calibrated_here()` (FFmpeg 9, or `KERF_SIZE_CALIBRATION=any`); the hardware one also needs `KERF_SIZE_HARDWARE=1`. What runs on every lane is
  `smoke_a_real_export_is_inside_the_estimate_it_was_given` and `smoke_a_measurement_of_even_footage_holds_the_whole_file` (also run against the
  distro 4.4.2: pass in 2 s), with no assertion on speed. **B, calibration from history: not done, there is no data**: nothing a previous export wrote is in the
  project file (`ExportReport` is answered to the caller, `history` holds edits, `tasks` agent prompts, `meta` flags), and a table was not to be added.
  **`valid_bitrate` and ffmpeg's number reader differ** (found, left): `valid_bitrate` accepts a lowercase `m`, which `av_strtod` reads as *milli*: `-b:v 8m` is
  0.008 bit/s, x264 ignores it and writes its CRF 23 default (1.5 Mbps measured against `8M`'s 10), so a person who typed `8m` meaning 8 Mbps gets neither;
  the estimate reads tokens as ffmpeg does (`bitrate_bps`: `k` / `K` kilo, `M` mega, `m` milli, `Mi` binary, `B` bytes x 8, exponents) and says
  `unknown` with the reason for one that reads as under 1 bit/s. `valid_bitrate` refuses what ffmpeg also reads (`2e6`, `8Mi`, `1MB`, `100h`), which is the safe way round.
  **SVT-AV1 lossless needs a build that knows `lossless=1`** (`cli/svt_lossless.rs`): `svt_av1_lossless_supported()` asks the ffmpeg once per binary (a 64x64 encode
  with the parameter at the warning level, read for the encoder's own `Error parsing option`, killed at 20 s, cached, never under a lock; a probe that cannot run is no answer and
  not kept) and `export_preflight` **refuses** a lossless SVT-AV1 export (the mode, or CRF 0) where it says no, with a sentence naming x264 / x265 / VP9 lossless
  or an SVT-AV1 CRF of 1 or more; a measurement falls back with the same sentence. Windows ships the pinned build; Linux and macOS use the user's.
  **`Clip.mask`** cuts a clip to a rectangle or ellipse (centre / size in
  fractions of the rendered frame, feathered, optionally inverted): outside it
  the clip goes transparent and a lower track shows through. Deliberately *one*
  primitive that composes with the track stack rather than a masking mode per
  use — a blurred face is a duplicated shot on the track above, blurred and
  masked; a region grade is the same with a colour. That is also what keeps it a
  single filter in the linear per-clip chain (`mask_filter`, a `geq` rewriting
  only the alpha plane — no branch in the graph): one expression covers both
  shapes, each axis scaled so the edge is at distance 1, `max` for a rectangle
  and `hypot` for an ellipse. `geq` is per-pixel and slow, the cost keyframed
  opacity already pays. A constant opacity below 1 comes after it (`colorchannelmixer` in the RGB round trip), so it maps the mask's alpha level by level (`lrint(level * opacity)`; `kerf_core::layer_geometry::ffmpeg_alpha_of`), and a keyed opacity shares the mask's `geq` (`(keep)*(curve)*alpha(X,Y)`, `f64` left to right and truncated: `kerf_core::mask_alpha_plane_keyed`, held to the filter on 17.0 million samples by `rendered::a_keyed_mask_plane_is_the_geq_planes_sample_for_sample`). Its alpha plane is also computed without FFmpeg (`mask_alpha_plane`, sample for sample the `geq`'s: `f64`
  arithmetic, truncated into 8 bits), which the GPU compositor draws once per `(mask, size)`. **`geq` is not the identity on the colour planes on every build**: 6.1's bilinear read clamps to `w - 2` / `h - 2`, so the masked picture's last column and row are the ones before them (9.0 copies); `geq_edge()` (`engine/geq_edge.rs`) measures it.
  **Video fades are timed on the timeline**: `video_clip_chain`'s `setpts` has
  already moved the frames to `timeline_start`, so every `fade` (in / out, dip,
  dissolve) starts at `timeline_start + …` — timed from 0 they blacked out any
  later clip with a fade-out and dropped its fade-in and transitions. Audio is
  re-based to the clip before `adelay`, so its `afade`s stay clip-local. **A crossfade is
  constant-power**: an `afade` that is wholly one half of a **real pair** (`ClipFx::afade_in_power` on
  the incoming clip, `tail_power` on the outgoing one — set by `transition_fx` only for a dissolve or
  motion transition from an adjacent partner, with no clip fade or dip folded into the fade) gets
  `:curve=qsin` (sin in, cos out; linear ramps dipped 3 dB mid-way). Everything else keeps the old
  linear ramp: a fade up from black (no partner), a mixed fade, and a pair whose overlap plays the same
  samples on both sides (`clip_timing::same_sound`: one asset, same speed and direction, the incoming
  clip picking up within `overlap · speed` of where the outgoing handle continues — a cut inside one
  take, a music fit's splice between continuous bars) or that is a de-click splice of one recording
  (≤ `SPLICE_CROSSFADE_S`, a music fit's splice between bars chosen to sound alike): correlated sound
  a linear pair sums to unity where qsin swells +3 dB (the music-fit render tests are sample-exact on
  it, and a fitted loop must not peak over its source). Rendered: `a_crossfade_keeps_the_power_constant` (two tones, ±0.3 dB through the
  overlap; -2 dB at a quarter with the curve compiled out). `audio-mix.ts` mirrors it (`crossfadeIn`,
  `fadeInTimes`: the preview ramps through 16 points of the sine; `crossfadePair` / `sameSound` pair
  the clip on its track as it renders, disabled clips left out, and approximate the overlap without
  the outgoing handle).
  **The scrubbed still draws fades, dips, dissolves, slides and pushes as the file does**
  (`engine/cli/still_fx.rs`; it used to show each clip's own span unfaded — the incoming clip alone
  inside a dissolve, 176 levels off the export's frame — and the agent's `timeline_frame`, the cover
  and the preview fallback all went through that). `still_layers` takes the clips from
  `active_video_clips_with_tails` (an outgoing clip stays a layer for its `ClipFx::tail`, read from
  the source it borrows) and, per layer, the `ClipTiming::fades` still changing the picture at output
  frame `k = Rational::frame_containing(t)` and the slide / push travel at `ffmpeg_frame_time(k)`
  (added to the overlay position; `overlay` truncates it to pixels as it does in the file). A fade
  is the export's own `fade` filter, run where the export runs it (after the rotation, ahead of a
  moving zoom) on the frame restamped as frame `k` of a `1/fps` stream
  (`settb=expr=den/num,setpts=k,fade=…,setpts=PTS-STARTPTS`: a `fade` counts frames of its input
  time base, and `overlay` shows a secondary frame only from its timestamp on). A chain with no alpha
  plane ends `format=yuv420p` after the fades (`yuva420p` for an alpha source), as the export's does:
  left to negotiation `fade` runs on the `yuva420p` the overlay asks for, where black is 0 and not
  the limited-range 16, up to 17 levels off on the way to black. A clip that entered through a
  dissolve is on an alpha plane for good in the export (`xfade_in > 0`), so a later fade of its own
  or a dip out runs on `yuva420p` too: the alpha decision is made from the clip's whole `fades()`
  list whenever a fade is in progress (`StillFades::alpha_chain`), not from the ramp alone. A tail
  is open for the frames whose slot starts inside its window (`active_video_clips_with_tails`'s
  `tail_at`: the exact slot start plus a nanosecond), not for the still's raw `t`: a window of
  18.3 frames closes inside one, and that frame still draws the tail (on the grid the frame that
  starts at the window's end has none). A fade that is not changing the
  picture is left out, so every still outside a transition keeps its argv (golden: 1581 of 5600
  still cases moved, exactly the new `still-fade` / `still-tail` / `still-travel` families; export
  and preview 0). **Everything that renders a still now returns the export's frame inside a
  transition**: `timeline_frame` / `preview_timeline`, the preview fallback and `export_cover`, so a
  cover at `t = 0` of a clip with a fade-in is black (or mid-fade at a later `t`), as the video's
  frame is. Measured (`still_rendered.rs`, `#[ignore]`d, 6.1 and 9.0, 24 to 60 fps): every
  pixel of every frame of a dissolve (also from black, from a still image, with a reversed or 2x
  outgoing clip, a transformed, graded, translucent or zooming incoming one, over another track,
  with the clips' own fades, one that fades or dips out after its dissolve, and a 0.61 s transition
  at 30 fps asked for at the start, middle and end of every frame), a dip to black, a fade-in / out
  and the eight slides and pushes is equal to the export's; a dip to white is up to 2 levels off outside its fade, where the file's
  `fade c=white` at full strength still rounds. The still's frame *pick* is unchanged (`-ss`, not
  the `fps` filter's), so moving footage can differ from the file by a source frame as ever.
  **Scrubbed frames (`engine/cli/scrub.rs`, `still_cache.rs`).** A still is one process (55 to 150 ms, of which 3 to
  10 is the frame), so `ScrubFrames` (one per process, in `AppState`) pays the process once per **window**. `frame()`
  quantises `t` to the cut's frame grid (`Rational::frame_containing`, drawn at the slot's start as the export draws
  it; the raw `-ss` landed a source frame late) and serves it from a bounded LRU (`KERF_SCRUB_CACHE_MB` 64, 2048
  entries). **The key is the still's own argv** (`StillKey`: a hash of `build_still_args_rendered` at that frame
  plus the size and mtime of every `-i`), so nothing is invalidated: an edit that changes the frame, a landed proxy
  or a replaced file is another key, an edit elsewhere leaves it, an undo is a hit.
  - **A miss starts one window**: the export graph over `Timeline::slice`, `-frames:v n` (24, `KERF_SCRUB_WINDOW`),
    its reader filing each JPEG under the key of the still it stands for; the request returns when *its* frame is
    out. A request the running window will draw (its own cut says so, asked off the lock) waits, any other kills it
    ("latest wins"). A scrub within 8 frames of the end of a finished window starts the next (`read_ahead_frames`).
  - **Lead.** A window starts 1 frame before the one asked for (2 after it going back), so the step the other way is
    a hit. That holds over an original too: reaching `k` the process decodes every frame from the keyframe, so `k - 1`
    costs a filter and a JPEG, and without it a click then a step back is a miss that starts a window of its own (870 ms
    against 0.1 on a 1080p long-GOP original, 370 for the one-shot). A drag back is one window behind the frame:
    over originals a short window at the frame for the first step back saved 160 ms on that step and cost 1.2 s on the
    drag, and a short first window doubled a forward drag from a cold start, so neither is used.
  - **Lifecycle.** Spawned off the lock (`Reading::Window`, one thread when every input is cheap: 192 to 109 ms for
    three proxy layers). Killed by `stop()` (playback), `clear()` (project opened), an edit or jump, a reaper (10 s
    with nothing drawn, 5 s between frames; parked on the condvar when idle) and `Drop`. `stop` / `clear` bump an
    epoch, so a request already waiting or a read-ahead already planned starts nothing after. A window that died or
    stalled by itself is not restarted for the same request (the one-shot answers); one another request replaced is.
  - **Window frame = the still, or the export where the still is off** (`scrub_rendered.rs`, `#[ignore]`d, 6.1 and
    9.0, 20 cases): byte for byte on 9.0 for plain cuts (30, 29.97 and 23.976 cuts, 60 or 2x sources, offsets, titles
    incl. an animated one over a box, captions), the export's frame on a reversed clip, the still's picture to the
    encoder's rounding over another track, an image, Cover, a grade. **On 6.1 the still is the odd one out on every
    cut**: its bare `color` base (the window's has `format=yuv420p`) lets `overlay` settle on another pixel format,
    14 levels off on one-pixel chroma lines; the window is the export. `Snapshot::plain` refuses (the one-shot draws
    it) a fade, dissolve, slide, push or tail, a source that is not a whole multiple of the cut's rate (24 or 25 in 30,
    1.5x, 0.5x: the `fps` pick follows where the slice starts), the last frame of a title (`drawtext`'s `between`
    includes `end`), an animated SVG title on screen (below), 360 and HDR.
  - **Measured** (`tests/scrub_bench.rs`, release, 1280x720 proxies at 960 px, 4 shared cores, 3 runs;
    `docs/review-2026-10-10/after/perf-4/`), 1 layer / 3, FFmpeg 9.0.2: one-shot 50-71 / 94-119 ms; first frame of a
    window 71-89 / 104-132 (10 to 20 ms *more* than a still); next frames of a 60 Hz drag 0.0-0.1 / 4.8-9.0 ms; a held
    frame 0.01 ms; twenty steps 1.0-1.4 s / 1.9-2.4 s against the drag's own 0.32 s. Originals, backward drags and
    jumps: the README there.
  **What a clip does in time is `clip_timing.rs`** (pure, `pub(crate)`, no dependency
  on the engine): `ClipFx` (what its transitions gave it: tail, dissolve, dips, travel,
  HDR, head pad), `transition_fx` (indexed by flat clip *storage* index over the
  `for_render()`ed timeline and the graph's own asset list; `clips_with_fx` pairs each
  clip with its entry), `clip_source_window` / `clip_seek`, `is_head_padded_proxy` and
  `ClipTiming`, whose `window` / `fades` / `motion_keys` the builders *format* into
  `enable=`, `fade=` and the `overlay` x/y expressions, and whose `enabled(t)` /
  `motion_at(t)` / `FadeStep::progress_at_frame` a frame renderer *evaluates* — one
  decision, two readers. `fades` is video-only (`audio_clip_chain` composes the same
  `ClipFx` its own way and shares only the duration, window and seek). **The number is
  not what FFmpeg does with it**: `enabled(t, fps)` is the overlay's `enable` predicate
  (`enable_window`: opened one canvas frame early, closed at `end`), necessary and not
  sufficient — a clip is drawn from its first frame's slot up to `end_frame` of its end and
  nothing at `end`; graph expressions are evaluated at `ffmpeg_frame_time(k) = k * (den / num)`,
  an ulp off `k / fps`, which with the window opened at `start` dropped the first frame of a
  third of the frame-aligned clips at 24 fps and half at 29.97 (a black frame at a cut on
  `30.6` at 30 fps), hence the frame of slack (the stream has nothing before its first slot,
  and an overlay with no frame yet passes the base through); and a `fade`
  counts frames (`S = round(st * fps)`, `N = round(d * fps)`, `i / N`), it does not
  interpolate time. Exact rationals are for the frame pick alone: `Rational` is the delivery
  rate as FFmpeg parses the text the graph prints (`av_d2q(x, 1001000)`, ported and checked
  against `showinfo` on both builds: `29.97` runs on 2997/100, `29.97002997002997` on
  30000/1001), with `frame_time(k)` for what the graph evaluates and `exact_time(k)` for the
  pick. Each is pinned against
  rendered pixels by `#[ignore]`d tests in `engine/cli/rendered.rs` (both FFmpegs). Moving
  the extraction changed no argv byte: the golden oracle below is the proof, and the next
  change to these numbers has to go through it. Shared test fixtures (assets, streams,
  clips, tracks) live in `engine/test_support.rs`.
  **Denoise** (`AudioEffect::Denoise`, `engine/cli/denoise.rs`) is `afftdn=nr=…:nf=…` (`:tn=1` only when the
  floor is tracked). `afftdn` works on windows of three hops of `sample_rate / 80`; **since FFmpeg 5.1 its output
  is the window two hops back, stamped with the input's time**: the sound comes out `2 * (sr / 80)` samples late
  (25 ms at 48 kHz, 1102 samples at 44.1 kHz) and its last two hops are lost. **4.4 / 5.0 keep the time but not the
  length**: a hop comes out only while a whole window is buffered and nothing is flushed, so `hop * floor(n / hop) -
  2 * hop` samples come out (25–37 ms of tail lost, nothing under three hops) and the first two hops are a partial
  overlap-add, ~15 dB down. `afftdn_delays()` (once per process: `ffmpeg -h filter=afftdn` lists `noise_reduction`, the
  long names the rewrite added; a binary that will not run reads as delaying; `with_afftdn_delay` pins it in tests)
  picks the wrap. Delaying: `asetpts=PTS-STARTPTS,apad=pad_dur=0.024995,afftdn=…,atrim=start=0.024995,asetpts=PTS-STARTPTS`,
  rebased (`atrim`'s `start` reads timestamps, and the preview's `-ss` decode does not start at 0), padded and trimmed by
  the delay; `0.024995` rounds to exactly the delay at 8, 12, 16, 24, 32, 44.1, 48 and 96 kHz (a sample off at 22.05,
  88.2, 192). Not delaying: `asetpts=PTS-STARTPTS,adelay=delays=40:all=1,apad=pad_dur=0.04,afftdn=…,atrim=start=0.04:end=<len+0.04>,asetpts=PTS-STARTPTS`:
  40 ms of silence at each end (more than three hops, a whole number of samples at every rate from 8 to 192 kHz, so
  `adelay` and `atrim` cut the same samples) makes the head a full overlap-add and flushes the tail, and the clip's
  length (`audio_effect_filter`'s `len`, `ClipTiming::duration`) cuts it back; the preview's `audio_effects_filter`
  has no length and is cut by `audio_pcm`'s own `-t`. Only the delaying text is in the golden oracle (it is pinned
  there); the other is unit-tested. It runs at the source's rate, after the tempo, like every clip effect.
  `denoise_rendered` (`#[ignore]`d; run on 6.1.1, and on the 4.4.1 and 5.0.1 static builds via `KERF_FFMPEG` /
  `KERF_FFPROBE`) holds the export (44.1 / 48 kHz, 1x / 1.5x, a clip with loud ends) and the preview decode to a lag
  of **0** samples against the dry render, the same length (on 4.4 / 5.0 the clip's own: dry, 4.4's `atempo` runs a
  few ms past it at 1.5x), the burst and the last 20 ms within 0.5 dB, the first 12 ms within 1.5 dB (6.1's filter
  leaves them ~1 dB down while it adapts; 4.4 / 5.0 within 0.02 dB), the hiss down by > 10 dB (~21 dB on 6.1, 12–14 on
  4.4 / 5.0), and the chain written for the other kind of filter to the delay the probe claims (+1199 / 1200 output
  samples on 6.1, −1199 / 1200 on 4.4 / 5.0), so the probe is measured. It is level-dependent (`is_dynamic`): its
  floor is an absolute level.
  The per-clip chains (`video_clip_chain` / `audio_clip_chain`) also realize
  each clip's **video effects** (`gblur`/`unsharp`/`hue`/`negate`/`vignette`, and
  `chromakey` which keeps alpha so a lower track shows through), **audio effects**
  (`highpass`/`lowpass`/`equalizer`/`acompressor`/`agate`/`afftdn`, the denoise above) and **transform keyframes**
  — a moving zoom or position via the placement `perspective` (below), a held one via
  `scale` and the `overlay` x/y, rotation via `rotate`, opacity via `geq` (all driven by piecewise-linear
  `keyframe_expr` over clip-local time). **An expression may nest about 100 levels** (libavutil's
  `av_expr_parse` stack: the whole text, each bracket and each function argument is one level; the
  next is `EMFILE`, which the filter reports as `Invalid argument` — the 101st on 4.4.2, a level
  sooner on 9.0.2) **and a chain of `if(lt(..))` is a level per polyline point**, twelve to an
  eased segment: ten eased keys failed the export *and* the playback stream. So above
  `KEYFRAME_TREE_POINTS` (24) points `keyframe_expr` writes a **balanced binary tree** over the
  segments (`if(lt(t,t_mid),left,right)`, the head and tail holds wrapped around it): `log2(n)`
  levels, and `log2(n)` comparisons an evaluation where the chain walked all of them (a `geq`
  pays that per pixel). Up to the threshold the text is the chain every earlier graph carried, so
  the golden oracle did not move. Chain and tree pick the one segment whose span holds the time
  (a step's empty span is never reached), so they evaluate alike: the sweep's evaluator enforces
  the limit (`NESTING_LIMIT`) and holds the tree to `interpolate`, a unit test bounds the nesting
  of 40 eased keys, and `keyed_zoom.rs`'s `a_clip_with_many_eased_keys_exports_and_plays_back`
  renders thirteen eased keys on every animated channel through the export and `stream_preview`
  against `transform_at` (it failed on both FFmpegs before the tree). Anything else that writes
  an expression per input item must be a tree too. **The keyframed zoom is the one stage that changes a
  picture's size from frame to frame, and almost nothing after it can follow**:
  `format` negotiation inserts a fixed-size converter (`overlay` takes `yuva420p`
  only, so a chain ending `format=yuv420p` got one), and `geq` / `rotate` / `eq` /
  `gblur` / `zscale` read the frame size once, when the graph is configured — a filter
  after a `scale eval=frame` was pinned to the *first* frame's size for the whole clip, so
  a scale-only zoom never showed, a keyed opacity ramp and a keyed rotation ran at the
  first frame's geometry, and the zoom itself sat before `fps` and was read at the
  *source* frame's time (a 10 fps clip in a 30 fps export zoomed in three-frame steps).
  So when `Clip::zoom_animated()` (the keyed scale actually moves; position / rotation /
  opacity-only keys keep their chain, bar the rotation's fill below) `video_clip_chain` puts the zoom **last**: crop,
  fit, `setsar`, **`fps`**, tone-map, `eq`, effects, `format=yuva420p`, chroma key,
  mask / opacity `geq`, `rotate`, fades — all at the constant fit size — then the
  zoom (it was a `scale ... eval=frame` feeding `overlay`, which centred each frame's own
  `w`/`h`; it is now the placement below). The zoom is therefore evaluated at the
  **output** frame's time, on both FFmpegs. Two costs of that order, both bounded: an
  effect, mask or `rotate` now acts on the picture at fit size and the zoom magnifies the
  result (a blur grows with the zoom, as in an NLE's effect-then-motion order; a hard mask
  edge is as soft as the zoom is large), and those filters run on the fit-size picture even
  when the zoom shrinks it (`geq` is ~150 ms a frame at 1080p, so a keyed-opacity clip zoomed
  out pays what the fit-size clip would — `KERF_ZOOM_COST=1` times it, `keyed_zoom_cost`).
  **The scrubbed still follows the same order** (`still_clip_chain(.., zoom_last)`, fed
  `Clip::zoom_animated()`): it used to zoom first, so its blur was the same softness at every
  zoom while the export's grew with it (a sigma-6 edge was 26 px wide in the still and 18 in
  the file at a zoom of 0.5; the two now agree: 18 and 18 there, 56 and 56 at 1.6). Every other clip's still, and every other
  clip's export, zooms first as ever, so **there is a step where the keys stop being equal**
  (1.6 to 1.6000001): a blur or a hard mask edge is a zoom's factor softer on one side of it
  than the other, because "unkeyed or held" and "moving" are two orders and an effect's size is
  defined by where in the order it sits. It is inherent to leaving every held and unkeyed clip
  byte-identical; moving the held keyed clips across too would only move the step to the first
  keyframe. **`rotate=…:fillcolor=none` is not
  transparent**: `none` means "do not fill", the corners keep whatever the buffer `rotate`
  reuses held, and a rotation that *moves* leaves every earlier pose behind (the "erratic"
  rotation; the opaque footprint of a rigidly turning rectangle grew 44k → 64k pixels on
  6.1 and 9.0 alike), so the keyed rotation fills `black@0`; the static rotation, whose
  footprint never changes, keeps `none` and its argv. The rendered tests
  (`engine/cli/keyed_zoom.rs`, `#[ignore]`d, both FFmpegs) measure the picture and the
  blue box inside it on **every output frame** against `Clip::transform_at` and every
  eighth against the scrubbed still, for the zoom alone and with position, opacity,
  rotation, crop, mask, effects, grade, fades, HLG, Cover, a still, speed, reverse, every
  transition, a range export, every frame rate, a slow source, a shared input and the
  playback stream (`KERF_ZOOM_KEEP` keeps what they rendered, `KERF_ZOOM_VERBOSE` prints
  the frames worth a look; their oracle, `expected`, takes `Clip::fit_order` into account: a static zoom or a
  position over a Cover picture that hangs over the frame is the **whole cover** zoomed and cut by the canvas,
  not the cropped frame zoomed, which the alpha case "transparent FFV1, cover" (4:3 in 16:9, 0.8, pos 0.1) caught);
  `rendered.rs`'s `a_keyframed_zoom_is_read_at_the_output_frame_…`
  is the mechanism, straight off the filter. The plan (`render_plan`) mirrors the order by
  refusing what a compositor does not order that way: a Motion plan refuses a moving zoom (`Unsupported::KeyedZoom`, until
  `GpuCaps::keyed_zoom`, which `kerf-gpu` sets: it draws the grade, effects, mask and fades at the fit size and zooms after
  them), and a Still plan without the cap refuses one with a grade, rotation, fade of opacity,
  mask or effect in front of it (`Unsupported::ZoomBehind`) — a pure zoom, whose two orders are
  one chain, is always drawn; with the cap a rotation, an opacity below 1 and a dip to white in front of the zoom are still refused; `Animated.zooms` is `Clip::zoom_animated()` itself, which holds every
  key against the first one *in time*. Three more graph bugs of the same shape are fixed beside
  it. **A tiny scale snapped to full size**: `scale` reads a width or height that evaluates to 0
  as "unset" and keeps the input's, so 0.0004 of a frame drew at 100%; below `TINY_SCALE` (0.01,
  on the static zoom, any key of a keyed one, and the still) the sizes are `max(1, ...)`
  (`zoom_scale`), and above it no graph has changed. **HDR footage aborted on an odd size**:
  `zscale` (the tone-map, which follows the geometry) refuses a size not divisible by its
  subsampling, and 4:3 footage Contain-fitted into 9:16 is 405 rows high, so for an HDR clip the
  Contain fit says `force_divisible_by=2` and a constant zoom is `max(2,2*trunc(x/2))` (a moving
  zoom runs after the tone-map and needs neither; SDR is byte-identical). **Alpha sources were
  flattened**: a chain with no alpha plane of its own ended in `format=<pix_fmt>`, which has none,
  so a transparent PNG sticker or an FFV1 clip cut-out drew as a whole rectangle where the still
  (no terminal format) kept the cut-out, and a moving zoom (terminal `yuva420p`) flipped it back;
  `ClipFx.alpha` (`Asset::has_alpha`: the probed pixel format of the first video stream is an
  alpha one; an unrecorded format is not) ends such a chain in `format=yuva420p`.
  **A moving zoom or position is placed at sub-pixel positions** (`placement_filters`, when
  `Clip::placement_animated()`: the keyed scale, `pos_x` or `pos_y` actually moves). The zoom as a
  per-frame `scale` made whole-pixel sizes (`2*trunc(../2)` ahead of a tone-map) and the overlay's
  `x`/`y` truncate and round down to even in 4:2:0 (`normalize_xy`), so a slow Ken Burns (a 3:2 still,
  1.10 to 1.17 and a pan of 0.04 over 3.5 s at 50 fps, Cover) moved in irregular one- and two-pixel
  steps: a box's centroid jumped 2.7 px between frames. The chain now ends `format=yuva420p` (unless
  it has alpha already), `pad` (transparent `black@0`, centred, to at least the canvas and 2 px past
  the picture: `perspective` clamps to the edge, so what it reads past the picture is clear),
  `perspective=..:interpolation=linear:eval=frame` (corners: canvas pixel `X` reads the picture at
  `(X + 0.5 - cx) / s + w/2 - 0.5`, `cx` the canvas centre plus the position and a slide / push's
  travel), then `crop` to the canvas round the same centre; the overlay puts that at `0:0`. The pad's
  and crop's offsets are even whole numbers (`2*ceil(..)`, `2*floor(..)`), so neither rounds and
  `perspective`, which knows only its own size, computes the same window. Its time is
  `perspective_time` off a pinned `fps` (`keyed_crop_fps`), as a keyed crop's. The centroid now
  steps by < 0.1 px and sits within 0.05 px of `transform_at` (`keyed_zoom.rs`,
  `a_slow_zoom_and_pan_moves_by_fractions_of_a_pixel`, which fails on the old chain); about the cost of
  the old chain at 1080p. Bilinear: a strong zoom out aliases more than swscale's filter did, and a
  zoom in is upsampled from the fit size as before (the source's detail past the fit is not used). A
  picture under a pixel is drawn at its own size (no 1 px floor). A fade on a chain with no alpha plane
  gets `format=<pix_fmt>` ahead of the placement, so it does not negotiate into the `yuva420p` after it
  (where black is 0). **The scrubbed still runs the same placement** (`placement_chain` with the
  sampled zoom, position and travel, no `eval=frame`; `still_clip_chain_graded(.., placement)`), so it
  is the export's frame (`still_rendered.rs`'s dissolve into a zoom, 1 level). The shared builder is
  `placement_chain`. A held zoom or position keeps its graph. **`kerf-gpu` draws this chain** (`gpu.md`, "The placement": the pad's sizes, the
  corners the expressions evaluate to, the filter's matrix and its `lrint` table, the bilinear integer resample: 0 differing samples against both
  FFmpegs); an odd-height picture, an RGB one (and 4:4:4 / 4:2:2 where the probe says the graph's conversion is not the decode's), a rotation, translucency or dip to white ahead of it stay FFmpeg's.
  **Per-property channels in the graph.** A clip's transform is built number by number from
  `Clip::is_keyed`, not from "is it animated": `video_clip_chain` writes a keyed scale as the
  `scale eval=frame` (last, when it moves), a keyed rotation as the `black@0`-filled `rotate`, a keyed
  opacity as the `geq` alpha, and builds every number it does **not** key from the static transform as
  an unkeyed clip does (a constant `scale`, a constant `rotate=…:fillcolor=none`, `colorchannelmixer`);
  the overlay's `x` / `y` are each the curve or the static offset (`curve_or_static`). Any keyed number
  makes the clip "animated" for the pad / centre decision exactly as the bundle did, so a bundle clip
  (all five keyed) is byte-identical.
  **The stretch in the graph** (`engine/cli/stretch.rs`; model in `core-model.md`): width and height scaled apart, in
  the picture's own axes, **ahead of the rotation** (an editor's non-uniform scale is turned whole), on top of the zoom;
  nothing is written at 1, 1, so no graph without one moved (golden: 16 lines appended, 0 deleted). **Held still** it is
  the zoom's own `scale` with a factor per side (`stretch_scale`: `scale=iw*S*ax:ih*S*ay`; a keyed held zoom's
  `w='iw*(expr)*ax'`; `max(1,..)` where a side can fall under `TINY_SCALE`, even sizes ahead of a tone-map), or, where the
  zoom is the fit's own resample (`Folded`, `Uncropped`), a stage of its own right after that `scale` (before Cover's
  bounding `crop`, whose window is in frame pixels, which the stretched picture's are); under a moving zoom it is a stage
  at the zoom's place and the placement zooms after. **Moving**, it cannot be a `scale` (nothing after a size that changes
  per frame follows it, and the `rotate` after it reads its size once), so it is drawn on a **frame of its own**
  (`stretch_box`): `format=yuva420p` (once: not when the chain already ends in it), `pad` with transparency, then one
  bilinear `perspective` per frame stretching about the frame's centre (pixel `X` reads `(X + 0.5 - W/2)/s + W/2 - 0.5`;
  an odd picture's centre is half a pixel off it, as the placement's), over the `in`-time of a pinned `fps`
  (`keyed_crop_fps`, as the placement), after the mask / opacity, before the turn. **The whole zoom is drawn in that frame**
  (static, keyed and held, or moving: `driven_expr`, a breath included; factor per axis `(zoom)*(stretch)`): no `scale`
  zooms the picture before it and the placement after it only moves it, so the picture entering the frame is the fit
  (never more than the canvas) and nothing magnifies the frame afterwards. **The frame is bounded by what the canvas can
  show** (`StretchBound`, `stretch_bound`): the whole picture and 2 px of transparency past it at the least (a squash reads
  transparency past the picture, never a clamped edge), growing with the greatest magnification (the zoom's greatest key or
  static value, a breath's `1+amount`, the stretch's reach: printed as those factors, `iw*10*1.5`, no float noise) only up to
  `window_need` of the canvas: half of it plus the position's reach (`pan_reach`: the curve's extremes, behaviours, a slide
  or push's travel) on each side, turned with the picture (`turned`: the rotated window's box for a static angle, the circle
  for a keyed or behaviour turn), plus 4 px (`pad=w='iw+4*ceil(max(0,min(iw*M,CAP)-iw)/4)+4'`; `iw+4` where the axis never
  grows). Every pixel the canvas shows is inside it, so the bound cuts no picture. Upright it changes nothing drawn
  (rendered: the same frames as the unbounded graph, 4.4.2 and 9.0.2); under any rotation, static or keyed, the bounded
  frame's size parity shifts the turned picture's edge by a constant 0.5 px against the unbounded graph (measured), and
  nothing else. Before the bound a 1080p width keyed 1 to 10 under a
  keyed rotation was a 19204x1084 frame and a 19234 square turn (3 frames: 5.98 s, 2.18 GB on 9.0.2); it is 2216x1084 and
  a 2467 square (0.52 s, 165 MB). 4K both axes 1 to 10 was 38404x21604 and ENOMEM under a 4.5 GB cap; it is 3852x2172
  (0.45 s, 411 MB); the worst, both axes 1 to 10 on a static zoom of 10 under a keyed turn at 4K, is 4420 a side and a 6251
  turn (`a_moving_stretch_frame_is_never_more_than_the_canvas_shows`). An extreme position (the picture several frames off
  the canvas) widens the window with it. Its chain is on an alpha plane (`needs_alpha`), so the planner counts it an
  unmeasured route. A moving stretch, like a moving zoom, is `Fitted`: an overflowing **Cover** clip is cropped to the frame
  before it is stretched, so a squash that moves shows bars where the cover had picture. **Keys held at 1 count as animation**
  (`is_animated`, so the clip is centred by the overlay rather than padded, as scale keys held at 1 already are) but draw no
  stretch (`is_stretched` is false; no stage, no frame). The scrubbed still draws the same frame with the moment's numbers
  (`still_clip_chain_graded(.., stretch)`, the bound judged on its own canvas with the clip's timing in the cut), and the
  identity check is off for it whatever it samples to; a moving still with a stretch keeps the general chain
  (`StillStatic::of_clip`). Rendered: `stretch_rendered.rs` (static, folded, Cover squash, keyed held, moving, moving under a
  quarter turn, moving zoom on a held stretch, a still image: every frame within 1.2 px of the transform's box, the still the
  export's frame at 99 dB; a four-quadrant picture held and moving under 90 and 30 degrees, each quadrant's centroid within
  2 px of where the transform puts it, so neither a mirror nor a turn the wrong way passes; 4.4.2 and 9.0.2). **The frame's
  `pad` and an odd picture** (measured there, for `layer_geometry`'s `StretchDrawn`): `pad` fills the right margin from the
  even-rounded width, so an odd last column is always covered; an odd last row is covered when `pad` fills the frame in place
  (an `eq`, a mask's `geq`, an opacity before it) and copied with the picture under a plain chain or a chroma key, and a grayscale
  differs between the export and the still: the chain's buffers decide, as for a letterbox (`RenderPlan::odd_pad`). The same
  file pins `LayerGeometry`'s box and mask box of a stretched picture against both renders (`core-render-plan.md`, "The stretch in
  the geometry").
  **Live behaviours in the graph** (`engine/cli/behavior.rs`; `core-model.md`). Every place a transform number becomes an expression of
  time goes through **`driven_expr(clip, prop, tvar)`**: the number's curve (or its static value, `curve_or_static`) and then each live
  behaviour that moves it, `(curve)+(term)` for position and rotation and `(curve)*(1+term)` for the zoom, where `term` is
  `amount*sin(2*PI*speed*u)` (sway, breathe), `speed*360*u` (spin), `speed*cos(angle*PI/180)*u` / `sin(..)` (drift) or
  `amount*(0.5*sin(2*PI*f*u+p)+0.3*sin(..)+0.2*sin(..))` (shake, `f` / `p` printed from `Behavior::waves`) and `u` is
  `((tvar-<timeline_start>)+<phase>)`. The call sites are the overlay `x` / `y` of an animated clip, `placement_filters` (scale and
  position, over the `perspective` frame counter), the held-keyed `zoom_scale`, the keyed `rotate`, and `still_motion`'s pose; a number no
  behaviour moves comes out as `keyframe_expr` always did, so a clip without behaviours is byte-identical (the golden digests of the first
  10000 cases did not move) and **a behaviour that moves nothing is left out**. The text is the model's arithmetic operation for operation
  (`Behavior::term`), with nothing transcendental printed as a number (`cos(angle*PI/180)` is left to the filter), so the **export's and
  the stream's expression text** is the same on every machine (the one libm-dependent output is the **scrubbed still**, which evaluates
  the pose at a moment and prints its numbers; and the whole-pixel sizes of the cover crop and the moving-still window, which come from
  the behaviours' `cos` / `sin` reach through a `ceil` and an epsilon, can in principle step on a boundary) and `sweep`'s evaluator (`sin` / `cos` added) holds it to `property_at` at every time (`the_text_is_the_models_arithmetic_at_every_time`).
  The chain is chosen by `Clip::is_driven` / `rotation_turns`, not `is_keyed`: sway and spin take the `black@0`-filled `hypot` `rotate`;
  breathe, drift and shake the moving-zoom / sub-pixel placement (zoom last), a still image the moving-still route when it covers the frame
  at every frame (`still_motion_for` judges **every** frame of a clip with behaviours, a sinusoid's extremes being between points, at the
  times the export evaluates the pose at: output frame `slot + k` of the delivery's grid, `slot` from `keyed_crop_fps` as `each_frame`
  reads it, less the clip's start — not `length / count` from its first instant, which for a clip that does not start on a frame read a
  fast shake's peaks off by up to 14 % of its amplitude; a clip without behaviours keeps the even samples and the curve points, so no
  earlier digest moved — and leaves one of over 20000 frames to the general chain). Terms add a few levels to the curve's (a 13-key eased tree plus all five kinds stays well
  under libavutil's 100: tested with `eval`, which enforces the limit, and rendered), and a two-minute shake is a few hundred characters
  of graph (a sampled one is 3600 keys a number; Windows caps a command line at 32 K). `behavior_rendered.rs` (`#[ignore]`d, 6.1.1) holds
  every output frame to `transform_at` and every eighth to the scrubbed still for each kind alone and together, on keys, at 1.5x / 0.5x
  / reversed, on a still (the moving-still route included), under both fits, in a range export, at five frame rates, in the playback
  stream, with 13 eased keys, and a split clip to the whole one (within 1 level).
  **The grade after the `eq`** (`Clip.grade`, `model/grade.rs`; filters in `engine/cli/grade.rs`, the same in
  `video_clip_chain` and `still_clip_chain_graded`): **LUT → curves → wheels** (Lumetri's order: basic, creative,
  curves, wheels), after the tone-map and the `eq`, before effects and any alpha plane; each part is omitted at neutral
  (no grade, a LUT at 0 %, identity curves, neutral wheels), so no golden moved. **Curves are `lutrgb` expressions**, not a
  file: per channel `st(0,val/maxval)`, the channel's curve then the master as a balanced `if(lt(..))` tree over the
  points down to one segment's Horner cubic (the model's Fritsch–Carlson constants, printed exactly), then
  `round(maxval*clip(ld(0),0,1))` — the integer FFmpeg stores is the model's at any depth (a unit test evaluates the
  expression for every 8- and 10-bit value). `curves` would draw its own overshooting spline; `lut1d` truncates and
  needs a file. **The LUT is `lut3d=file='…':interp=tetrahedral` over Kerf's copy** (`color_lut.rs`): the user's
  `.cube` is parsed strictly (3D only, size 2–65, unit domain, `size³` finite rows, 32 MB cap; FFmpeg's reader ignores a
  `DOMAIN_MIN` before the size and misreads CR-only files), rewritten to `<cache>/kerf/luts/<fnv>.cube` with the
  intensity baked in (exact: tetrahedral interpolation of an affine table is itself), path escaped like `fontfile=`. A
  missing or broken file is **left out** of a preview or still with a warning, like a missing font, and **refused by an
  export** (`check_export_luts` in `export_preflight`, naming the file). The builders read the disk for the copy, so they
  run off the project lock. The copies are pruned on the first lookup of a run: older than 30 days (a reused copy's mtime
  is touched), then least recently used past 256 MB. Parse errors give the line and a fixed message, never the file's
  text. **Wheels are
  `colorbalance`**: a puck `(x, y)` in the unit disc is `(x, -x/2 + √3/2 y, -x/2 - √3/2 y)` plus the lightness on all
  three, held to ±1, rounded to 1e-4, zeros omitted; the filter weighs its ranges by a pixel's max + min (a sum, not
  the mean: measured, 6.1 and 9.0.2), so midtones act on fairly dark pixels and a mid grey is highlights. All three are RGB filters: FFmpeg converts in
  with the frames' matrix, but **6.1 converts back as BT.601 and leaves the tag `unknown`** (a BT.709 HD clip came back 7
  levels off, mis-tagged; 9.0.2 keeps both). So for a tagged picture (`ClipFx::frame_matrix` / `model::frame_matrix`:
  the stream's YCbCr tag, BT.709 after a tone-map or the graph's BT.709 label) the grade ends in
  `scale=out_color_matrix=<m>,format=yuv444p|yuv444p10le|yuv444p12le|yuv444p16le,setparams=colorspace=<m>`; an untagged
  picture is BT.601 both ways and gets nothing. `the_grade_text_is_pinned` pins the curves / wheels / matrix text.
  `grade_rendered.rs` (`#[ignore]`d, 6.1 and 9.0.2) holds the export and the still to the model within 4 levels
  (inverting / S / per-channel curves, a channel-rotating and a squaring LUT at 100 / 50 %, a missing LUT, each wheel
  range, all three in order) and an HD BT.709 clip's export to the model in its own RGB, delivered with the ungraded
  clip's tags. That clip's still is not held to the model: its RGB is the composite's matrix
  (`composite_color_policy`), not the clip's.
  **The GPU draws this chain** (`gpu.md`, "The clip's grade"): the order of the three filters, the `frame_matrix` rule (`model::frame_matrix_tag`, which the plan's
  `grade_tag` reads) and the closing `scale=out_color_matrix` are what its route (`GradeRoute`) and `kerf-gpu/tests/grade.rs` are held to; `kerf_core::grade_filter_chain(grade,
  matrix)` hands the tests the very text `video_clip_chain` writes. Change one of them and the parity cases (both FFmpegs) move with it.
  **A keyed colour is an `eq` with `eval=frame`** (`eq_filter_keyed`):
  each keyed number a quoted expression of the frame's time `t` — `t` is the frame timestamp, which
  `setpts` has put on the timeline, so clip-local time is `(t-start)` as everywhere else — the unkeyed
  numbers stay the plain numbers, the temperature is `gamma_r='1+0.3*(…)'` / `gamma_b='1-0.3*(…)'`.
  **Measured, on FFmpeg 4.4.2 and 9.0.2 alike**: every `eq` number (`brightness`, `contrast`,
  `saturation`, `gamma`, `gamma_r`, `gamma_b`) accepts an expression under `eval=frame`, the centre
  pixel of every fifth output frame is **0 levels** from the static-`eq` still of the same moment
  (3 with a keyed opacity beside it: the still takes a constant opacity through the RGB round trip, the
  file a `geq`) at 24 / 25 / 29.97 / 30 / 60 fps, late on the timeline, at speed 2 / 0.5 / reversed,
  under a moving zoom, beside a static grade and in a range export
  (`engine/cli/keyed_channels.rs`, `#[ignore]`d; without `eval=frame` it fails at the second frame). A test
  picture's luma must sit away from 128 or a `contrast` ramp does nothing visible (it pivots there).
  `keyed_color_value(clip, T)` is the same expressions evaluated in Rust (each keyed number through `keyframe_value`, the
  temperature's `gamma_r` / `gamma_b` as `1 + 0.3 t` / `1 - 0.3 t`): the Motion plan carries it as the layer's colour, and
  the GPU compositor builds `eq`'s tables from it every frame (`gpu.md`, byte for byte on 6.1.1 and 9.0.2).
  **A keyed mask** is the mask's own alpha `geq` (`keyed_mask_alpha`): the same distance and feather ramp as
  `mask_keep_expr`, but each keyed number's curve (over `geq`'s `T`) is evaluated **once a row** — at `X` 0 it is
  stored with `st(slot,…)` (slots 0–4 in `Property::MASK` order, a keyed opacity beside it in 5) and every other
  pixel reads `ld(slot)`; a slice thread has its own expression copy and walks its rows from `X` 0. A keyed
  feather is guarded `if(lte(F,0.000001),lte(d,1),clip((1-d)/F,0,1))` so a feather keyed to nothing is the
  static hard edge; a static mask's argv is untouched. **A keyed crop** is `perspective` (`crop_remap_filter`,
  `crop_corners`; `sense=source`, `interpolation=linear`, `eval=frame`) reading the picture through the window of
  `Clip::crop_window_at`: `S = 1/zoom`, top-left corner `((1+pan)*W/2-0.5)*(1-S)`, bottom-right
  `W-((1-pan)*W/2+0.5)*(1-S)` (pixel centres; each corner holds one copy of each curve). It is placed after the
  static `crop` and `setpts`, before the fit `scale` (source resolution, the picture keeps its size).
  `perspective` has no clock, only its frame count `in` (from 1), so the `fps` ahead of it is hoisted there
  **with `start_time` pinned** to the chain's first timeline time (`keyed_crop_fps`): `fps` rounds it (whole
  microseconds) to its own ticks half away from zero (`frame_pick::rescale_near`), so frame `in` is output frame
  `k0 + in - 1` at time `(k0 + in - 1) * den / num`. The FFmpeg still runs the same `crop_corners` text with the
  numbers of that moment. A crop whose zoom never leaves 1 is not animated (`crop_animated`) and writes nothing.
  **Cost, measured on FFmpeg 6.1** (12 frames of 4K `testsrc2` scaled to 1080p for the crop, 1080p for the mask,
  three eased keys per number): a keyed crop as a per-pixel `geq` took 241.6 s, as `perspective` 1.9 s (a fixed
  lookup table per frame); a keyed mask with its curves per pixel 43.2 s, once a row 7.7 s, against 6.45 s for
  the static mask. The graph grows with the keys: each curve is a balanced `if` tree, written 8 times (once per
  corner coordinate) for the crop's zoom and 4 times for each pan — about 2.2 MB of graph (spilled to a file
  like any long graph) with 100 eased keys on all three.
  **Parity, measured on FFmpeg 6.1** (`engine/cli/keyed_mask_crop.rs`, `#[ignore]`d; 4.4 and 9.0 were not
  available where it was written): a keyed mask's every fifth output frame is within 4 levels (mean ≤ 0.4) of the
  still of the same moment, which draws `mask_at` through the static `geq` (centre, size, feather to a hard edge
  and back, an inverted ellipse, beside a keyed opacity, speed 2, reversed, late, a range export); a keyed crop
  puts a box within 1 px of where the window of that moment says on **every** output frame, and on detailed
  content (`testsrc2`) every fifth frame is ≥ 50 dB PSNR and within 8 levels of the still (zoom, pan at a held
  zoom, on top of a static crop, speed 2, reversed, late and off the frame grid, a range export).
  **A moving still** (`cli/still_motion.rs`, `StillMotion`, pure): a still image whose zoom, position or
  animated crop moves (`Clip::picture_moves`) is otherwise drawn as footage is: a moving zoom or position by the
  placement above, from the picture fitted to the frame (the 8K detail past the fit unused, the 45 MP picture fitted
  again every frame; in 0.30.0 a whole-pixel `scale eval=frame` and `overlay`: 1-2 px steps, the centre wobbling as
  `(W-w)/2` changed parity), and a keyed crop a `perspective` at the source's 45 MP 4:4:4 a frame. Where it draws
  what that chain would, it takes this path instead (`placed` is then false): the still is scaled **once** (ahead of the `loop`) to the smallest size
  with a pixel for every frame pixel at the clip's greatest magnification (`HEADROOM` 2% over it; the delivery's
  scaler, Lanczos when it names none), cut once (even steps) to what any frame reads, and every frame is one
  `perspective` (`sense=source`, bilinear, `eval=frame`, its time from `in` behind a pinned `fps` as a keyed
  crop's) mapping the frame onto the window of the fit, `transform_at`'s zoom and position and `crop_window_at`,
  then `crop=W:H:0:0`: the frame comes out whole and is overlaid at the corner (a slide or push still moves it).
  The scrubbed still runs the same filters with the numbers of its moment (`StillMotion::at`) **out of the export's copy**: scaled
  once for the greatest magnification of every frame of the clip (`still_moves_for`, the samples the export judges, at the
  still's own canvas), not for the moment alone (another size, so another Lanczos resample: 42 to 116 levels off the export's
  frame on a busy 2400x1600 picture at 640x360 and at half of it, exact only where the moment is the clip's greatest zoom; both builds),
  the input gets
  `-framerate` alone, a part reads it from its start (`restartable`), and the GPU compositor draws it from the copy
  FFmpeg makes (`gpu.md`, "Moving stills"; the pure model is `kerf_core::still_motion`: `StillStatic` / `StillSample` /
  `StillMotion::build` / `corners` (`StillMotion::new` wraps them for a clip in tests; the engine and the planner build from
  `still_moves_for`'s statics and samples), and `cli::StillRoutes`,
  which the planner asks per clip; the text builders here are unchanged). The playback stream and a range export build their copy over the slice they
  render (the clip they are handed is the slice), so a zoom-out's copy there can differ from the paused still's (pre-existing). **Eligibility** (`still_motion_for`, judged at the delivery frame over every
  frame of the clip and the curves' points): an image, no rotation (static or keyed), mask, reframe, HDR,
  blur / sharpen / vignette, a known size, the crop never wider than the picture, and the picture covering the
  whole frame at every frame under the clip's own fit order (Cover's frame crop when `Fitted`); anything else,
  a zoom out or a pan past the edge, keeps the general chain. **Measured on 6.1.1, 4 cores**
  (`still_motion_rendered.rs`, `#[ignore]`d: an 8192x5464 4:4:4 JPEG of ~45 MB with grain and a box, 3.5 s at
  50 fps, every frame's box edges measured sub-pixel against the model): in 0.30.0, a keyed zoom + pan was 660 ms a
  frame at 1080p and 687 at 2160p, its edges off by 1.4 / 1.8 px with 1.95 px steps, a keyed crop 984 / 1021 ms a
  frame, ~1 GB resident; now 21 ms / 73 ms a frame (a 3.5 s photo at 4K/50 in 13 s), 285 / 455 MB, every edge
  within 0.08 px of the model and every frame's step within 0.09 px of the curve's (zoom + pan, held zoom + pan,
  crop in, crop out). Not measured on 9.0 (none where it was written). A zoom range much wider than 2x reads the
  copy at a step above 1 px at its widest frame (bilinear, some aliasing); the copy is not cached across runs.
  Golden: the appended `ken-burns` family (`ken_burns_for`), `ken-burns`, `still-ken-burns`,
  `preview-ken-burns`, `ken-burns-scaled-once`; the decode-once hold moved every case with a still in the
  export, preview and parts files, and seven still cases that draw a moving still.
  The still's copy for every frame of the clip (above) re-blessed `still.txt` alone: 51 of 10800 still cases in 12 of 108 blocks,
  exactly the structural `still-ken-burns-clip-copy` (a moving still whose copy for its canvas differs from the one its moment alone
  would make; the rest of `still-ken-burns`, 3616 cases, kept its argv: the copy for its moment was already the clip's);
  no export, preview or parts digest moved. `still_ken_burns_rendered.rs` (`#[ignore]`d) holds the still to the export's frame k, the
  frames compared pixel by pixel as `rgb24`, at the delivery's size and at half of it against the export rendered at that resolution:
  six moves (zoom in / out + pan, held zoom + pan, animated crop, a late start, Contain zoomed to cover), 40 frames, worst 0 on
  9.0.2 and 4.4.2 (116 before, mean 2.6). A pure test in the same file (`the_still_makes_the_copy_the_export_makes_at_every_moment_of_the_clip`) holds the copy's text
  (`scale=Q:flags=lanczos,crop=..`) equal to the export's at that resolution at four moments of each move (it fails on the moment-only copy). `RenderPlan::for_render` / `StillLayer::geometry` build the GPU's copy over
  `StillLayer::samples` the same way, so the compositor draws from the copy the export makes (`gpu.md`).
  **A keyed volume** is `asetnsamples=n=128:p=0,volume='…':eval=frame` placed *after* `atempo`, so its `t`
  is the clip's own playing time (checked at speed 0.5 / 2, reversed, late on the timeline, range
  export). `volume` holds one gain for a whole frame and decoders hand over 1024 samples (21 ms) — a fade
  would step audibly — so the frames are cut to 128 samples first (2.7 ms at 48 kHz); **`p=0` is
  required** (the default pads the last frame with silence). With that, on both builds, the render is
  the unkeyed render scaled **sample for sample** by the curve at the start of each 128-sample frame (worst
  difference 1.5e-8 in float, five easings), and the frame size is a lag of at most 2.7 ms against the
  curve. One knife edge: a hold's step that lands exactly on a frame's start flips on the float rounding
  of `t` (2.2 s is frame 825 and read as "before the step"), so the tests keep steps off that grid.
  `sweep.rs` evaluates the export's `eq` numbers and `volume` expression at every output frame / time and
  holds them to `layer.color` / `Clip::volume_at` (and that a plan's turn or opacity is *realised* in the
  graph — it caught the partial-keying branches in mutation checks).
  **Any such expression must be quoted in
  the filter value** — it contains commas, and an unquoted comma is where the
  graph parser thinks the filter ended; an unquoted `overlay=x=` and `drawtext`
  x/y made every animated clip and every animated overlay abort the render with
  `No such filter`, invisibly, because the graph *string* looked right and every
  unit test asserted on the string. Free-form strings get the same care: overlay /
  box / chroma-key colours pass `valid_color` (`engine/colors.rs`; else a safe default — a `.kerf` file
  never goes through `validate_export`), which is **ffmpeg's own grammar, not "looks like a
  colour"**: a name from `av_parse_color`'s table (lower-cased, binary-searched; `grey`, `darkgrey`,
  `lightgray`, `rebeccapurple` and `transparent` are *not* in it), `#RRGGBB[AA]` or `0xRRGGBB[AA]`
  (lower-case `0x` only; `#RGB` is refused by ffmpeg), each with an optional `@alpha` that is a
  decimal `0..=1` or `0x0..0xff` — never `random` (a new colour per parse, so preview and export
  disagree). `every_name_is_parsed_by_ffmpeg` (`#[ignore]`d) renders every table name, both cases,
  and the hex / alpha forms through the real binary, `pix_fmt` / `scaler` / `gif_dither` are
  allow-listed, and overlay text escapes `%` as `\\%` (a bare `%` makes
  `drawtext` render nothing while ffmpeg exits 0). **Text overlays** (`Timeline.overlays`) are
  `drawtext`'d onto the final composite (animated x/y/alpha exprs when keyframed); the
  still / preview path samples `Clip::transform_at` and draws overlays statically.
  **A plain title is one `drawtext` per line** (`model/title_lines.rs` for the numbers, `engine/cli/text.rs` for the graph,
  `engine/cli/title_lines.rs` for the tests). FFmpeg lays a multi-line text out per build: measured with the real binaries, the pitch of
  a text with a line feed is the ink height of the tallest glyph run on 4.4.2 (34 px at size 48) and the font's line height on 9.0.2
  (62 px), `text_align` is an unknown option on 4.4.2, and a CRLF is two breaks on 9.0.2. So Kerf draws the lines itself. A text with a line
  break (LF, CR, CRLF as one, U+2028 / U+2029) is split (`title_draws`): controls but the tab dropped as `clean_drawtext` does, the blank
  lines at either end gone (a stray final Enter moves nothing), a blank line between two **holding its slot and drawing nothing**, more than
  `MAX_TITLE_LINES` (8) folded into the last line with spaces (the engine refuses an edit of more, `check_lines`; this guards a hand-edited
  project). Each line is its own `drawtext`, the chain joined by `,` in one filter chain, centred by `x=(w*px-text_w/2)` and placed by its
  **baseline**: `y=(h*py+offset-ascent)`, `ascent` being `drawtext`'s own variable (the baseline's distance below the top of what it
  draws), which lands the baseline on the expression on 4.4.2 and 9.0.2 alike (the absolute row may still differ by a pixel between the
  two builds, as a single-line title's does: 11 of 27 positions measured). The offset is Kerf's, from the font's pixel size only (`px = round(frame_h
  * size)`, at least 1): pitch `round(1.2 * px)`, slot `i` of `n` at `(2i - (n-1)) * pitch / 2 + 0.35 * px`, rounded to the quarter pixel, so the
  number prints short and every route that evaluates it gets the same one (`line_pitch`, `line_offset`). A keyed title repeats its quoted `x`,
  `y` and `alpha` expressions per line (a balanced tree is not needed: eight copies, not a chain per item). **What stays as it was, byte for byte:** a text
  with no break, a title with a box (a valid `bg`, `draws_box`; an unreadable colour is no box), and a text that is one line once its blank edges are
  gone are one `drawtext` with `y=(h*py-text_h/2)`, the ink-centred form, so every graph of a project without a multi-line title is the same.
  **Known limits, on purpose:** a box and more than one line are refused together (a chain of boxed lines leaves plates that gap or overlap by the
  canvas' size, its padding being a fixed 12 px; the box on a boxed title that already has breaks, from an older project or an agent, draws
  the one flattened line); the lines are centred (no left or right alignment); and a title that goes from one line to two moves by up to ~0.08 em
  (a single line is centred on its ink, which depends on its glyphs, lines on baselines). Tests: the argv shape and the plan's text per line
  (unit), the baseline of every slot at several sizes, the still against the export at every size (accented, CJK and mixed-script lines among them: FFmpeg 6.1.1's `measure_text`
  is said to take a character count for a byte length, which both paths read alike), a blank line's gap, a boxed title, and a hostile title (`%{pts}`, `50% off`,
  quotes, colons, brackets, a trailing backslash, an injection lookalike, right-to-left and combining text, every kind of break) line by line against the same chain with each line
  read literally from a `textfile=` (`expansion=none`) at the same baseline (the five `#[ignore]`d render tests of `engine/cli/title_lines.rs`, run on every FFmpeg CI has), and the golden family `title-lines*`.
  **A `drawtext` value is read by three parsers, and `escape_drawtext` writes for all three**: the text *expansion*
  (a backslash escapes, `%` starts `%{..}`), the filter's *option string* (`av_get_token` ends a value at `:`, a backslash
  escapes, an apostrophe quotes, blanks at the ends are dropped) and the *filtergraph* (`'...'` protects `[],;`, an
  apostrophe is `'\''`). So `\` -> `\\` and `%` -> `\%` for the expansion, then `\` -> `\\`, `'` -> `\'`, `:` -> `\:` and an end
  blank -> `\ ` for the option string, then `'` -> `'\''` for the graph. A line break (LF, CR, CRLF as one, U+2028/2029) is one
  space (`drawtext` starts a new line at a CR too) and other control characters but a tab are dropped. It used to write for the last alone, and **an
  apostrophe swallowed every option after it** (the title came out as small black garbage at the top left: `It's here` drew
  `Its here:fontsize=36:fontcolor=...`), **a colon failed the whole render on FFmpeg 9** (`No option name near ' b'`) and cut the
  text on 6.1, and a backslash vanished. `drawtext_text_is_what_the_user_typed` (`#[ignore]`d) renders each against the same
  text read literally from a file (`textfile=` + `expansion=none`) on whichever FFmpeg runs it. `fontfile=` is escaped the same
  way minus the expansion level, which is also what a Windows path (`C:\Fonts\a.ttf` -> `C\:\\Fonts\\a.ttf`) needs (not run on
  Windows). **Every overlay names a font file**: `fonts::resolve_text_font` — the installed family it names, else the shipped
  Geist (`crates/kerf-core/assets/fonts`, SIL OFL 1.1, Regular and Bold, written to `<cache>/kerf/fonts/<name>-<digest>.ttf`;
  else to a per-user `0700` directory in the temp one, `kerf-fonts-<uid>`, refused if it is someone else's or open to others) —
  **checked on every use** (a `stat`, the bytes compared only when it changed, never trusting a length), rewritten when the cache
  was cleared or `/tmp` swept while the app ran, and a failed write is not remembered — because a bare `drawtext` asks its own build for "Sans" (nothing at all in a build without fontconfig, which
  is what the Windows and macOS bundles ship) and a render plan can only name a file. Geist covers Latin, Latin Extended and
  Cyrillic; Greek (a few letters) and CJK draw as `drawtext`'s missing-glyph boxes, as they did in a system Sans without
  them. The golden pins the default at a fixed path (`fonts::with_pinned_default_font`). `text_raster_graph` is the same
  `drawtext` for the GPU compositor's rasteriser (`gpu.md`).
  **Animated SVG titles** (`Timeline.svg_overlays`, `engine/cli/svg_layer.rs`, `svg/raster.rs`; the SMIL subset is `core-model.md`).
  ffmpeg never sees an SVG: resvg draws `SvgDoc::at(doc_t)` — a static document per moment — into a PNG, ffmpeg `overlay`s the
  PNG, and nothing in the graph is animated, so an export, the scrubbed still, the stream and an agent's contact sheet draw one
  title from one rasteriser. `raster::render(svg, pw, ph, opacity)` fits the document "contain" into the rectangle, clipped to its
  own viewport (a slide-in from outside the `viewBox` is not seen in the margin), with the alpha already multiplied by the
  opacity (the graph has no `colorchannelmixer` for it); fonts are a `fonts::FontSet`'s database (`raster::render_with`; `render` uses `fonts::svg_fontdb()`, the whole registered set):
  the open project's **embedded** fonts *that the title names*, then the system's and the shipped Geist, Geist standing for serif and
  sans-serif and for the family nothing has, so text never vanishes; an embedded face is loaded first so it beats an installed one of
  the same family — a template's typeface wins on the machine that also has another build of it; `fonts::replace_embedded` /
  `register_embedded` change the registered set, a `FontSet` is immutable and builds its database once, on first use, outside the
  registry's lock (the one built for the process when no embedded font is named); a template title's text is already glyph
  paths (`svg/outline.rs`, `core-project.md` "Text as glyph outlines"), so it draws the same whatever is installed — its source
  still names its families, so its `FontSet` and key are what they were, and nothing in the raster path or the graph changed
  (`RASTER_VERSION` and the golden stand); an `<image>` `href` that is not `data:` is
  nothing (no file read, no network), `resources_dir` is `None`, and a `data:` image is decoded only after its **header** says it
  is within 16 Mpx (`svg/images.rs`: `imagesize`, the crate usvg sizes with; the decoders allocate what the header claims, so
  60,000 x 60,000 bytes-of-header aborted the process) — the resolver answers "nothing" for one that is not, whatever the
  document says. `render` also refuses a picture that would cost more than `cost::MAX_FRAME_OPS` (2e9 per-pixel operations:
  `feConvolveMatrix` its order, `feTurbulence` its octaves, a plain primitive 10, plus a pixmap per isolated group and the pixels
  each path covers). **`feMorphology` is not charged by its radius**: resvg 0.51's `filtra` erodes and dilates by van Herk /
  Gil-Werman, a few operations a pixel for any window, and allocates by the region, so it costs `min(window, cost::MORPHOLOGY)` a
  pixel (30, three plain primitives). Measured in release on an AVX2 machine, per primitive of a chain at 1080p, 4K and 8K: one to
  2.6 times a blur of the same run whatever the radius, the top with a radius whose working rows outgrow the cache. The `min`
  with the old window `(2r_x + 1)(2r_y + 1)` keeps every document that was accepted before at or under what it cost, and leaves a
  radius rounding to 0 charged 1 a pixel although it runs like any other. **The estimate walks usvg's tree as resvg draws it**: the transform carried down is the root
  transform given to `resvg::render` times every group's own `transform` (a `viewBox` bigger or smaller than the size is a transform
  on usvg's root group; `<g transform="scale(1000)">` and an `animateTransform` count), a mask / pattern / `feImage` restarts from
  the transform resvg gives it, and a region or layer is held to `max_filter_bbox` (5W x 5H of the pixmap, the region itself in an
  `feImage`), not to the canvas. It runs on the static document of *that moment* (`at(t)`) at the size drawn, so a title that grows
  into a heavy filter is refused at the frame where it does, before that frame is drawn; the same walk runs at a nominal 1080p when a
  document is read. A pattern tile larger than a layer may be is refused (the allocation would abort). **Bounded, not interruptible**:
  resvg cannot be stopped half way through a picture, so what keeps `prepare` (the `PREVIEW_DRAWING` slot, the foreground lease) from
  being held for minutes is that one picture is held to seconds, and a cancel or the deadline is looked at between pictures. **Draw order**: clips, then SVG overlays in list order, then text
  (captions on top): the clips land on `vsvg`, and the titles end on `vtext` / `vcomp` (gif) / the final pad, so a graph without
  titles is byte-identical (golden `0..6000` unmoved).
  - **An export or a stream reads a numbered sequence**: `-f image2 -framerate {fps} -i {dir}/%06d.png` after the clips' inputs
    (`svg_layer::push_inputs`, `%` in the directory escaped `%%`; `push_inputs` itself is untouched, so the levels graph, which has
    no picture, adds none). Frame `j` is the document at `doc_t0 + j/fps` for exactly the output frames the overlay's
    `between(t,start,end)` is true on (closed at both ends, `Rational::frame_time`, and not past the cut's last frame). The chain
    is `[n:v]settb=expr=den/num,setpts=N+k0[svgI]` then `overlay=x:y:eof_action=pass:enable='between(t,start,end)'`: **counted in
    frames, not seconds** (`PTS-STARTPTS+k0*den/num/TB` truncates in doubles and puts a picture a frame off; a mutation to `N+k0+1`
    fails two rendered tests). `x`/`y` are the rectangle's pixel corner (`round(x*W)`, may be negative; a rectangle off the frame or
    over 50 Mpx is left out). The image2 input needs no `-hwaccel`; `export_resource` sees an input that is no asset and
    keeps such an export on the cores' slot. A title at or past the end of the cut, or at a position that is not a time, is left
    out before its frame is searched for (`window`; the helpers clamp at 1e9 s — a start of 1e300 used to loop or overflow), and
    a title's `start` / `end` are held to 24 h on add and update (`MAX_SVG_SECONDS`).
  - **A document that cannot move is one picture** (`Kind::Held`; `svg::may_animate(src)` is false when the sanitised text has no
    animation element — a text test, so the builders stay pure): `-f image2 -pattern_type none -loop 1 -framerate {fps} -i
    {dir}/000000.png`, the same `settb,setpts=N+k` chain, one PNG instead of a link a frame, keyed by artwork, size and opacity only
    (not by when, how long, rate or clock, so trimming a held title keeps its picture). The loop is infinite and ends with the main
    input (measured, ffmpeg 6.1.1, two-pass and the stream included). A text that mentions an animation the reader dropped is
    still a sequence of links.
  - **The stream's pictures are named for the title, not the playhead** (`stream_sequences(titles, total, sliced, start, fmt)`;
    `PreviewCut` keeps the unsliced titles): a title is drawn once on the output's frame grid, keyed exactly as an export of that
    cut at that size and rate would, and a stream from any playhead **on a frame of its grid** (to a millionth of a frame) reads
    the directory from picture `j0` (`-start_number j0`, omitted at 0) landing on the sliced frame `first + j0 - frame_at(start)`
    (`setpts=N+k`); one between frames keeps the exact per-playhead sequence (the title would be a fraction of a frame off the
    picture under it). `build_filter_complex_with` takes those sequences so the graph indexes the inputs the argv carries.
    `prepare` draws only `SvgSeq::needed()` (the rest of the title from the playhead), writes `complete` only when every picture
    is there, and later streams draw only what is missing — a replay or a seek back draws nothing.
  - **The pictures are on disk before ffmpeg is spawned** (no spawn has a stdin; two-pass and the software retry re-run ffmpeg):
    `render_with_progress` calls `svg_layer::prepare_export` before `retry_export_in_software`, once for the lot, and holds the pins
    until the render is over; a cut whose titles are drawn already never leases. Otherwise it takes its own foreground
    `cpu::lease_waiting` (saying so through `ExportProgress.waiting`, then `"rendering animated titles"`), draws on
    `lease.threads()` threads and releases the lease before ffmpeg asks for its own; a cancel is polled 40 times a second and is
    `RenderStatus::Cancelled`. `export_timeline` (for_render + range slice) is what the builder and `prepare_export` both start
    from, and a variant (`render_variants`) prepares its own size. **A request that would be refused is refused first**
    (`export_preflight`: no clips, `validate_export`), before a title is drawn. The stream (`stream_preview_once`: `preview_cut` →
    `prepare_preview` → `preview_args`; `build_preview_args[_with]` are the test/golden seam over the same two) draws its titles
    on the budget's threads, ungated, for at most 10 s counted from the call (`animated title too heavy to preview`), **one
    preparation at a time** (`PreviewSlot` on a `PreviewGate`: a seek that supersedes a stream waits for it to notice, not beside it;
    the process has one gate and a test the calling thread's own, so stream tests do not wait for or cancel each other —
    `prepare_preview_in` takes a named one for a test that puts two threads on it) and **with a
    cancel**: `stream_preview_until(.., cancel, on_frame)` (`stream_preview_with` is it with `|| false`; `start_playback` passes
    "superseded or stopped"), looked at 40 times a second, before each document is read and every 16 frames of the compare. A
    picture in flight is finished first. **Memory and priority**: `prepare` runs no more threads than
    `RENDER_MEMORY` (1 GiB) allows (12 bytes a pixel of the picture + 8 a pixel of the widest embedded image, per thread). **An
    export's titles (`prepare`, `Priority::Behind`) draw with `cpu::background_thread()`** (below normal when the budget is under 100%:
    `nice(10)` on the thread on Linux, relative to what it has like `cpu::background`; the *utility* QoS class on macOS, not
    `PRIO_DARWIN_BG`, whose I/O throttling is hard; **Windows left alone** — no binding for `SetThreadPriority` in the tree), **the
    stream's (`prepare_as(.., Priority::Normal)`) do not**: Play is waiting for them, with 10 s, and a thread at utility QoS / nice 10
    beside a running ffmpeg or a test suite gets a fraction of a core (the macOS CI run of `a_text_heavy_title_is_drawn_inside_the_streams_budget`
    went past 10 s where Linux took 3.9; not reproducible off a Mac, so the three changes here are the measured and the
    reasoned causes together); the budget still caps how many. **The fonts are read before the drawing, outside the deadline**
    (`fonts::warm()` in `prepare_as` once there is something to draw; the deadline is moved by the time it took, and Setup warms
    them at launch): the first picture of a process loads every installed face, hundreds on a Mac, from a cold disk. **A picture
    of the cache is `raster::encode_frame_png`** (`png` `Fast` + `Sub`, clear and opaque pixels passed through, the rest
    un-multiplied by tiny-skia's own rule; a test pins the decoded pixels equal to `encode_png`'s): the default level was most of
    a picture's cost (release, 960 x 540: 13.7 ms -> 1.2), and unoptimised it was 195 ms (a debug build runs the stream's 10 s too:
    the workspace `Cargo.toml` optimises `png`, `fdeflate`, `crc32fast` and `simd-adler32` in the dev profile, which with the quick level took the ignored
    budget test from 3.9 s to 0.7 s on 4 cores). `encode_png` stays for the agent's contact sheet, where size matters. The parsed
    documents are kept (`DocCache`, last 6 by digest of the source) so a scrub or a replay reads a title once.
  - **The cache** (`<cache>/kerf/svg/<pid>/<key>/NNNNNN.png` + a `complete` marker, else a private `kerf-svg-<uid>` directory in the
    temp one, else a unique `0700` `kerf-svg-<pid>-<nanos>-<n>` made with a plain `mkdir`): `key` = SHA-256 of `RASTER_VERSION` (2 since resvg 0.51's
    `filtra` filters and layer bounds: the bump moved exactly the golden `svg-*` / `still-svg*` / `preview-svg-*` blocks, 60-71), the
    sanitised source, the document clock at the first picture, the rate, the picture count, the pixel size and the opacity —
    **not the position** (moving a title keeps its frames) and **not the installed fonts**: the system's database and this
    directory are both built once per process and the directory is emptied at the first use (`claim_dir`: a pid is reused, and a
    marker left by an earlier run is not trusted). **The embedded fonts the title names are in the key when there are any**
    (`svg_layer::digest` mixes in the digest of the title's `FontSet`, a hash of its fonts' SHA-256s; with none nothing is added, so every
    existing key and the golden argv are byte for byte what they were): opening another project or applying a template changes the
    registered set, and a picture drawn with another one is not served (the `DocCache`, which only parses, ignores it); a font the
    title does not name is in neither its key nor its picture. **The `FontSet` is taken once, when the title is planned**
    (`svg_sequences` / `stream_sequences` / `still_svgs` take `fonts::snapshot()` and each title `named_by` its own source) and rides in
    `SvgSeq::fonts` / `StillSvg::fonts`: the key and `draw_run` / `ensure_stills` use the same value, so a project swapped in between
    planning and drawing (an export being prepared) cannot draw a picture under the neighbour's key. Under `cfg(test)` the registry is
    per thread, so tests cannot key each other's pictures; `tests/embedded_fonts.rs` runs the process-wide one. A frame is renamed into place whole, so one that exists is right and an interrupted run resumes;
    the marker is last, and `mark_complete` refuses a directory that is gone (it used to recreate it empty, "complete"). A
    sequence is **ready** when the marker is there and so are its first and last picture. Consecutive missing frames whose `at()`
    text is the same are one render and hard links (copy where links fail). Directories of dead pids are removed at the first use
    (Windows: untouched for a day); within the process `raster::trim` holds the total to `KERF_SVG_CACHE_MB` (1024), dropping the
    least recently used sequence or `still-*.png`, **never a pinned one** (`raster::Pin`, taken before the marker is looked at).
    **The check and the removal are one step**: `evict` takes the pins' lock, and renames the entry to `.gone-*` before it deletes
    it, so a pin taken during a trim either stops it or finds the place empty; **an entry that will not rename (a handle open on it on Windows) is left whole and tried at the next trim**, never emptied: deleting its files after the lock lets a preparer pin and re-mark a directory whose frames are going, and under the lock stalls every pin. Trim runs only
    after something was written. `raster::with_pinned_dir` (tests, per thread) fixes the directory so the builders stay pure and
    the golden oracle machine-independent. **An argv path is the cache directory's text, then `/` and the names below it**
    (`svg_layer::argv_root`; `SvgSeq.input`, `StillSvg.input`), never `Path::join`: on Windows `join` puts a `\` before the key
    (`/kerf-test/svg\<key>/%06d.png`), so the argv, the path assertions and the golden digests would differ by OS. The `PathBuf`s
    (`dir`, `path`) stay for the file system, and only the directory's `%` is doubled for the sequence.
  - **A still reads one PNG** (`still_svgs`: the overlays with `start <= t < end` at the still's own size; `still-{key}.png`, the
    key over the document clock at `t`; `-f image2 -pattern_type none -i path`, so a `%d`, `[` or `*` in the cache path is a
    character of it — ffmpeg 6.1 otherwise looks for `a1 [1]/still-….png` and a glob): `run_still` calls `still_titles` (drawn on the
    calling thread, ungated, pinned) before spawning, so `timeline_frame`, `timeline_frame_region`, `export_still` and the MCP `preview_timeline` get it. The scrub cache
    needs no `stat` of such a file (`file_stamp`: its name is its content, and it may not exist yet when the key is asked for);
    `Snapshot::plain` is false from a title's first frame to its last (the one-shot draws it), and `window_args` cuts the titles
    out of its slice so a window never names a picture that is not there.
  - **The compositor reads the same arithmetic** (`gpu.md` "Animated SVG titles", `core-render-plan.md`): the plan's floating titles come from
    `svg_layer::sequence_of` (the output frames a title is on and the clock at the first: `svg_sequences` lays out by it), `rect_of`
    (`rect_px`'s rectangle for a plan that carries the placement), `clamped_opacity`, and the pictures are drawn by `picture_png` (what
    `draw_run` and `ensure_stills` write) and named by `picture_key`; `overlay_chains` is the text of the two chains `push_chains` writes for a
    title, which the compositor's probe runs. None of them changes a graph: the golden digests are the same.
  - **Measured** (`svg_rendered.rs`, `#[ignore]`d, ffmpeg 6.1.1): a box sliding 26 px/s makes a frame off a pixel off; every
    export frame equals the scrubbed still of its moment within 2 levels at 24 / 25 / 29.97 / 30 / 60 fps, frames outside the
    title are the plain cut exactly, both ends are drawn and the frame after is not; a range export continues the animation
    (offset), a translucent title partly off the frame equals its still, a two-pass export draws once (and a second export finds
    the sequence drawn), gif and 10-bit exports, a `%` in the cache path (and `%d [1]*?` for stills and held pictures), a cancel, a
    held title (export frames equal the still, the export ends with the cut, stream and two-pass), a stream replayed or started
    elsewhere reading the one directory, and the stream (from the playhead mid-title the
    box is already across). A 10 s text-heavy lower third at 960 px: 301 frames in 3.0 s on 4 shared cores (10 ms a frame).
    **Not drawn**: `animateMotion`, CSS animation, an `<image>` whose `href` is not a `data:` URL of PNG / JPEG / GIF / WebP.
  **Titles on tracks** (generated clips, `svg_layer::clip_sequences`, tests in `engine/cli/title_clips.rs`). A title clip's
  input is the same rasteriser's pictures a floating title reads, drawn **over the whole frame** (`fmt` size, opaque, the clip's
  chain fits and places it), one per output frame the clip is on — from the first at or after its start to the last **before** its
  end, tail included (a decoded clip has no frame at its end either) — picture `j` the document at the slot start of frame
  `first + j` on the clip's clock (`doc_t0 = source_in + exact_time(first) - timeline_start`). A clip on no frame still has one
  picture, so every clip has its input. A document that cannot move is the held picture, looped. `push_inputs` pushes the
  sequence (never shared by `plan_inputs`) and records `InputPlan::stamps`, and `video_clip_chain_stamped` starts the chain with
  `settb=expr=den/num,setpts=N+k` (`,trim=end_frame=n` for a held picture) in place of `trim` / `reverse` / `setpts`; everything
  after (crop, fit, zoom, colour, grade, effects, `format=yuva420p` for its alpha, fades, dips) is the clip's own chain, so a dip
  to white fades the title's pixels and a dissolve its alpha (a transparent title over nothing dips only its artwork; give an
  end card a background to dip the whole frame). **Drawn before the spawn** like the floating titles: `prepare_export` and the
  stream (`PreviewCut::pictures`) prepare them with the overlays' sequences; the stream's are named for the slice (a stream from
  another playhead draws the rest of the title again; the floating titles' grid-named reuse is not done for clips yet). **A still**
  reads one picture of the document at the layer's source time over the canvas (`still_clip_picture`, `-f image2 -pattern_type
  none`, drawn by `still_titles`), through the image path of the still chain; `active_video_clips` does not clamp a title's source
  time to an asset. **A graph that draws no picture names no title**: `export_timeline` drops title clips for an audio-only
  container (`drop_titles`), as the levels and mix passes and a scrub window do (a window's frames are never under a title: a
  title clip has no asset, so `Snapshot::plain` is false over it and the one-shot still draws it). Interchange: OTIO writes a
  `GeneratorReference.1` (`generator_kind` `KerfTitle`, the artwork in `metadata.kerf`), the EDL leaves titles out with a warning.
  Golden: the `title-clip*` family (`core-golden.md`). Measured (`#[ignore]`d, 6.1.1): every export frame of a sliding title on
  a track equals its still within 2 levels at 24 / 25 / 29.97 / 30 fps and the frames off it are the plain cut; a dip to white
  from the shot into an end card is white at the cut and the card holds its last state when extended; a head-trimmed title starts
  part-way; a held one ends with its clip; the stream from mid-title shows it part-way across.
  **360 footage** is reprojected by `v360`: `StreamInfo.projection` is detected at
  probe time (`detect_projection` — a `Spherical Mapping` side-data entry, or an
  Insta360 `.insv` whose frame is two squares side by side; deliberately *no*
  bare-aspect guess) or set by hand with `set_asset_projection` (a persisted
  per-**asset** override for footage neither signal catches — a stitched equirect
  that lost its metadata; it sticks so every later cut reframes), and clips cut
  from such an asset get a default
  `Clip.reframe` (`Clip::for_asset`) aiming a virtual camera at the sphere. In
  `video_clip_chain` a reframed clip runs `setpts → fps → [sendcmd] → v360@c{n} →
  [crop]` *before* the fit `scale`: `fps` is hoisted so an 8K source reprojects at
  the output rate, `v360`'s `w`/`h` render straight to the export frame, and
  `crop` moves after reprojection (edge fractions of a raw fisheye frame are
  meaningless). Animation goes through `sendcmd` because `v360`'s yaw/pitch/roll/
  `d_fov` are command-settable — but each command rebuilds its remap LUT (~32 ms
  at 1080p), so `reframe_commands` emits only channels that actually move, gates
  on `REFRAME_CMD_TOLERANCE`, and leads each command by half a frame. Values are
  wrapped/clamped first: `v360` **silently discards** an out-of-range command.
  `fov` maps to `d_fov` (aspect-correct on its own; `h_fov` would stretch). The
  resulting graph outgrows argv — Linux caps one argument at 128 KiB, Windows the
  whole command line at 32767 — so `externalize_filter_complex` spills anything
  over `GRAPH_ARG_MAX` to a temp file, passed via `-filter_complex_script` or,
  where FFmpeg 8 removed that option, the `-/filter_complex <file>` form that
  replaced it (`graph_script_flag` probes `-h full` once per process). `GRAPH_ARG_MAX` and `spill_long_graph` are `pub`: the compositor's
  child processes that carry a long graph use them (the text sequences, and every probe's `Budget::ffmpeg`, `gpu.md`). The
  still path samples `Clip::reframe_at` to a constant `v360` instead, and
  `export_format` ignores a reframed clip's source dimensions so a 5760x2880
  capture does not become the deliverable size.
  A real **Insta360 capture is a *pair* of files** (`VID_…_00_….mp4` /
  `…_10_….mp4`), one circular fisheye per lens — neither is 360 on its own, so
  `Project::probe_import` stitches them at import: `insta360_pair` recognizes a
  square frame whose positional `_00_`/`_10_` lens token has a sibling on disk,
  `stitch_insta360` runs `hstack → v360=dfisheye:e:…:roll=180` (the lenses record
  upside down) into a 5760x2880 file cached at
  `<cache>/kerf/stitched/<hash>.mp4` keyed by *both* lens files (HEVC via a
  verified GPU encoder when one exists — the frame is too wide for h264 NVENC —
  else libx264 CRF 15), and the asset
  that lands describes **that** file (projection forced to `Equirect` — the CLI
  can't write an `sv3d` box) with the originals kept in `Asset.source_paths`.
  It is a full re-encode (~2x realtime in software, far faster on a GPU), so it
  streams progress (`import-progress`
  in the app; `stitch_insta360_with` / `Project::probe_import_with` also take a cancel, polled
  while it waits on the same pair's other stitch, for the slot, and while it encodes), is serialized
  per pair (a claim on the cache file in a set + condvar, never a mutex held across the encode; a
  waiting stitch polls its cancel every 100 ms and takes the other's result when it lands), and dedupes via `insert_or_get_asset` —
  importing the other lens afterwards is a cache hit resolving to the same asset.
  Each input gets a **per-input `-ss` fast-seek** to its clip's source-window
  start (shared `clip_source_window`/`clip_seek`, frame-accurate against the
  seek-relative `trim`), so a cut from deep in a long source decodes only the kept
  region, not everything from `t=0`. **Still images** (PNG/JPEG/… — detected at
  probe time via `is_still_codec` + no audio + sub-second duration, flagged on the
  stream as `StreamInfo.image` and given `DEFAULT_IMAGE_DURATION` on import) are the
  exception: a still has no source timeline, so its input is its one frame (`-framerate fps`, no
  `-ss`), **decoded once** and held at the head of its chain by `loop=loop=N-1:size=1` (`still_pictures`:
  the N frames before the window's end that `-loop 1 -framerate fps -t <window>` gave, so the pixels
  are the ones that gave), and its in-graph `trim` stays absolute (seek forced to 0). `-loop 1`
  decoded the file again for every output frame: 0.8 s a frame for a 45 MP camera JPEG on 6.1 (50
  frames of a static one at 4K went from 44 s to 3 s). `frame_*`/`timeline_frame` likewise decode the
  single frame without seeking, and **a frame grab or a contact sheet at the start does not seek at
  all** (`seek_unless_start`): on a JPEG still (the `image2` demuxer) any `-ss`, 0 included, makes
  ffmpeg exit 0 having decoded nothing (6.1, 9.0), which `get_frame` / `skim_asset` reported as
  "could not extract frame at 0.000s:" with no reason. The **composited still's `-ss` is spelled to the microsecond**
  (`kerf_core::seek_arg`, `{:.6}`, which `kerf-gpu`'s `decode_args` calls too): `-ss` is
  exact on a fine time base, and with a
  frame at 1.0006 s `-ss 1.0006` returns it where the old `{:.3}` spelling, `1.001`,
  skipped to the next frame (`a_still_picks_the_frame_at_a_fine_time_base_second`,
  `#[ignore]`d, both FFmpegs). `render_with_progress` streams ffmpeg's `-progress` to
  report `{fraction, elapsed_secs, eta_secs}` and polls a cancel callback (killing ffmpeg →
  `RenderStatus::Cancelled`, the partial output removed — see `discard_partial` above);
  `render_with` is the no-op-callback wrapper.
  `audio_pcm` decodes a source window to raw mono s16le PCM (input-side `-ss`) —
  the GUI's Web Audio preview playback fetches clip audio through it.
  **Playback is a real video stream**, not a slideshow: `stream_preview` hands a
  whole span to **one long-lived ffmpeg** (a spawn-seek-decode-exit cycle per frame
  caps well below frame rate however fast the machine is) and reads composited
  JPEGs off its stdout, split on the `FFD8`/`FFD9` markers. It composites through
  **the same graph the export builds** — `push_inputs` + `build_filter_complex`
  over a `Timeline::slice` from the playhead, both now shared with
  `build_export_args` — so what plays is what renders: every track, effect,
  keyframe and overlay, and the same `Timeline::for_render` gate, so a muted or
  solo-shadowed track is as absent from playback as from the file. Only the ends
  differ: proxy paths in (the caller passes
  `timeline_frame_inputs`' proxy-swapped assets), `-c:v mjpeg -f image2pipe pipe:1`
  out. **A stream plays in parts** (`preview_parts`, `segments::PLAYBACK_LIMITS`: two inputs a part, 10 s of
  pre-roll): one run opens every clip from the playhead to the end before its first frame, about 40 ms a clip
  here (4.4.2) and ~100 on the Windows build, so a 19-clip reel took 2 s to start playing. The export's
  planner (`plan_export`) cuts the slice, each part is the export's part graph (`push_part_picture`, shared
  with `build_part_args`) with `-frames:v` and the JPEG sink (`preview_part_args`), and `pump_runs` starts
  the next part's ffmpeg once this one has shown its first frame — the pipe holds it at its first frames
  until its turn — on one clock (a frame's time and slot are its part's first frame plus its index). A cut
  within the limits is the one run, argv unchanged. Measured: first frame ~115 ms at 5, 20 or 40 clips
  (was 0.25 / 0.8 / 1.6 s), no late frame at the seams even with 0.25 s clips;
  `the_playback_stream_in_parts_is_the_stream_in_one_run` (`#[ignore]`d) holds every JPEG equal to the one
  run's, from the start, mid-crossfade and off the grid. A part that dies before its first frame having
  asked for hardware decode turns it off and is started again in software (the old whole-stream retry);
  `KERF_PLAYBACK_PARTS=off` plays in one run. **Nothing waits on ffmpeg forever**: the stream reads stdout on a side
  thread and gives up (killing the child, so the hwaccel retry falls back to
  software) after 30 s with no first frame or 15 s between frames; an export
  polls cancel every 250 ms rather than per progress line and is killed after
  300 s with no `-progress` at all; each `hw_encoders` probe is capped at 20 s;
  and a spilled graph file is unique per call, since two renders sharing a tag
  used to delete each other's script. Frames are **paced to the requested fps against the wall clock**, which
  throttles ffmpeg through pipe backpressure instead of letting it race ahead and
  buffer the whole timeline, and each carries its timeline time so the webview can
  drop one the audio clock has already passed, and `late` (seconds behind its slot on
  that schedule; 0 when early) so a caller can tell a hiccup from a stream that renders
  slower than it plays — late grows frame by frame in the second case. **Rate and
  width are `playback_params`** (pure, unit-tested; `stream_preview_with` takes a
  `PlaybackRequest { fps, max_width }`, `stream_preview` is a stated rate at the default
  width): an unstated rate is **the cut's own** — `export_format` of `for_render()` (the delivery
  frame's rate when it states one, else the first clip as it renders: a
  muted track's footage does not set it) — clamped to `MIN_STREAM_FPS..=MAX_STREAM_FPS`
  (1..60: a display paints no more), and a stated one is clamped the same, a NaN /
  zero / negative one counting as unstated; an unstated width is 960
  (`PREVIEW_STREAM_WIDTH`), a stated one is clamped to 64..=1920 (the frame tools' own
  cap), and `preview_resolution` still never renders wider than the footage. The preview
  asks for its pane's width (`preview-size.ts`) so a playing frame is as sharp as the paused
  one. Neither moves a golden: the builders take them as arguments. **A stream that cannot
  keep up is restarted cheaper by the page, not caught up by the engine** — see
  `frontend.md`: ffmpeg has no wall clock, so frames dropped after it rendered them save
  nothing, and a stream at 50 of 60 fps is a sixth of a second further behind per second.
  Measured here (4 shared cores, no GPU, ffmpeg 6.1, a 1280x720 all-intra proxy, JPEG q6, 3
  threads): unpaced, one clip renders ~200 fps at 960 px (~12 ms CPU a frame), 160 at 1440, 80 at
  1920; three layers 130 / 85 / 45. Paced at the cut's rate it delivers 24.1 / 30.1 / 60.1 fps with a
  p99 lateness under 6 ms, for 0.40 / 0.43 / 0.68 cores (one layer, 1280 px) and 0.56 / 0.65 / 1.07
  (three layers) — 60 fps costs about 1.7x the CPU of the 24 it used to be for 2.5x the frames. On
  one pinned core at a 25% budget, 3 layers at 60 fps hold at 960 px (0.89 of the core) and not at
  1280 (~50 fps) or 1920 (25), which is the overload the page steps down from.
  **With the GPU preview on, the GPU may play a session instead** (`app.md`, *GPU playback*): the same Motion plan of the same
  `Timeline::slice` (`PlayCut`, `core-render-plan.md`), drawn by the compositor from one forward-only `FrameCursor` per clip, and `stream_preview` is
  what it hands over to (`SpanPlan::handover`) when a frame ahead is one the compositor does not draw. The stream is unchanged and is still the
  default and the fallback for every session the GPU does not take.
  **Phone and camera footage** needs two things the container says rather than
  the pixels. *Rotation*: an iPhone portrait clip is a landscape frame plus a
  `Display Matrix`, and every FFmpeg decode autorotates it (nothing here passes
  `-noautorotate`; a proxy is written upright with no matrix of its own). The probe
  (`display_rotation`, the `Display Matrix` side data, or the clockwise `rotate`
  tag on an FFmpeg old enough to lack it) therefore reports the **displayed**
  size in `StreamInfo.width/height` — what `export_format`, fit/crop, smart crop
  and the bin's spec line all do their geometry against — and keeps the angle in
  `StreamInfo.rotation`. *Range*: `StreamInfo.color_range` records the sample range the file
  declares, `pc` (full) or `tv` (limited), from ffprobe's `color_range` (`range_tag`; `unknown`,
  nothing and anything else read as `None`; the libav probe's `range_name` agrees) for a video
  stream. A VP9 / HEVC / AV1 file flagged full range is plain `yuv420p` to `pix_fmt`, which is why the
  flag is recorded (`render_plan.rs` refuses the picture on it, `core-render-plan.md`). It is stored as
  ffprobe says it, so an RGB picture (a PNG) and a gray one read `pc` too, on every FFmpeg: the plan reads the
  flag on YCbCr formats only. Schema v10 added
  it, so an asset stored before has `None`, which is "not known" and is judged by its name as it
  always was; relinking replaces an asset's streams and records it. `fps` goes through `nominal_fps`: `r_frame_rate` on a
  jittery variable-frame-rate clip can be a multiple of the real rate (a ~30 fps
  clip probing as 120), so past 1.5x the average the average, snapped to a
  standard rate, is used instead. *HDR*: `StreamInfo.color_transfer` /
  `color_primaries` are recorded at probe and `StreamInfo::hdr()` names HLG
  (`arib-std-b67`; a Dolby Vision profile 8.4 iPhone file's base layer is HLG) or
  PQ (`smpte2084`). Squeezing those into `yuv420p` untouched is washed-out,
  mis-tagged picture, so every decode tone-maps to 8-bit SDR BT.709 **exactly
  once** (`tonemap_chain`, pure + unit-tested): `zscale` to light-linear float,
  BT.709 primaries, `tonemap=mobius` (linear to 70%, then a shoulder, so midtones
  are not re-graded), `zscale` back to BT.709 with error diffusion — or, when
  `zscale_available()` (probed once per process, like `graph_script_flag`) finds
  no libzimg, a `colorspace` primaries/matrix move, near-right for HLG. The
  *graph* paths get it from `ClipFx.hdr` (set in `transition_fx` from the asset),
  placed in `video_clip_chain` after the fit scale and `fps` — so the float stage
  runs on delivery-sized, kept frames — and before any colour work; the composited
  still prefixes it per clip. The *single-input* decodes (`decode_frame`,
  `contact_sheet`, `generate_proxy`) have only a path, so they ask `source_hdr`
  (a view of `source_traits`, one cached ffprobe per file) and append the chain
  after their own downscale.
  Salience and scene detection are analysis, not picture, and read the raw
  frames of the original; scene detection reads the proxy's instead only where
  `proxy_fidelity` says its scores are the same (SDR YCbCr in MP4 / MOV / Matroska, see
  above). **The proxy is where preview footage is converted**: `generate_proxy`
  tone-maps while it downsizes, `Project::preview_assets` hands the graph the
  proxy-swapped asset as `Asset::as_sdr_proxy` (same geometry, no HDR tags), and
  a file's proxy key gains `|sdr` when it is HDR, so a proxy cached before this
  existed (an untouched HDR picture) is rebuilt rather than trusted. Until the
  proxy lands the preview tone-maps the original in the graph, which is the same
  conversion; export always reads the original. Both go through plain software
  filters after the decode, so `-hwaccel` (frames come back to system memory, and
  a 4:2:2 or otherwise unsupported stream falls back to software inside
  `auto`, or via the one-shot retry for a named accelerator) is unaffected.
  SDR sources produce byte-identical argv and graphs. The input's transfer,
  primaries and matrix are stated to `zscale` rather than read from the frame, so
  a stripped-tag phone file does not abort the graph with "no path between
  colorspaces". Assets saved before these fields existed deserialize as SDR with
  the coded size; re-importing the file re-probes it.
  **The chroma location** (`engine/chroma_location.rs`, `chroma_reset()`). FFmpeg 9.1's `scale` (the ones ffmpeg
  auto-inserts included) resamples chroma from where the frame is tagged; every build before it reads every picture as
  `center`. Measured on 9.1: `left`-tagged H.264 / HEVC drew different pixels on every 4:2:0 to RGB path (131 tests),
  and HEVC's topleft / a JPEG's center reached the output file's tag. So where the tag is honoured, every chain over a
  video or picture input opens with `setparams=chroma_location=unspecified,`, after which 9.1 is byte for byte 9.0.2
  (pixels and the output's tag, libx264 / libx265 / prores / vp9, left / center / topleft sources). Elsewhere the argv
  is unchanged. **Selected by behaviour, never by version**: one run converts the same samples tagged `left` and `center`
  to 4:4:4 and compares (after `-h filter=setparams` shows the option at all: 6.1 has none, and is taken not to honour);
  a probe that fails or times out is "not honoured" and retried after a backoff. Not measured on 6.1 (CI) or on the
  macOS builds. Honouring the tag instead (chroma drawn where the file put it) is an open improvement: it changes every
  9.1 pixel and the GPU's conversions with it. **Where it goes**: the export's clip pads (the `split` of a shared input,
  a part's and `together`'s), the stills, the playback stream and scrub (same graphs), title pictures, the concat of
  parts, stitch (each lens on a chain of its own), software proxies, filmstrip thumbnails, `decode_frame`, contact and
  timeline sheets, scene / salience / stabilization reads, `transcode_image`, and the GPU's decodes. Not the fast (GPU)
  proxy: its frames never leave the device and no software filter reads them (not tried: no device here); every reader of
  such a proxy resets it. `-hwaccel` paths hand software frames to the graph, so the reset sits after the download.
  **The tone map sits behind the reset** like everything else. `zscale` reads the tag, but before 9.1 `vf_scale` drops
  it, so there the tone map saw it only where it came ahead of every scale (an unstabilised still, a stabilised chain)
  while the export read `left`. Nothing writes the tag back. On 9.1 the still, export, proxy, stream and stabilised
  chains of a `center` / `topleft` HDR source all read `left`, and export, stream, proxy and extract are 9.0.2's
  exactly; 9.0.2's unstabilised still and stabilised chains differ from them, as they differ from 9.0.2's own export
  (measured: 128x72 10-bit, HLG and PQ).
  **Known gap: 4:2:2 footage with a 90 / 270 display rotation.** Autorotate's `transpose` takes no 4:2:2, so FFmpeg puts a
  `scale` (`yuv422p` to `yuv444p`) ahead of the chain, which reads the tag on 9.1 before the reset can take it off.
  Stills, export and the GPU still agree with each other; the picture differs from 9.0.2's (chroma only, 45 to 68 levels
  at most on test charts, Y identical).
  **The BT.709 label** (`model::bt709_labels`, `BT709_LABEL` = `setparams=colorspace=bt709`). FFmpeg reads a picture
  that names no matrix as BT.601, every player shows untagged HD as BT.709, and FFmpeg 9 negotiates the matrix along
  the graph: untagged HD beside a BT.709 clip is *converted* from the BT.601 it was read as (its colours 28 dB off the footage's,
  against 42.7 dB labelled) and the GPU compositor refuses the stack. So an **untagged HD YCbCr input is labelled
  BT.709 when another input of the same graph names a matrix** (HDR, which the graph tone-maps to a tagged BT.709 picture,
  or a tag that is the *file's* word: not `unknown` / `unspecified` / `reserved`, and **not a decoder's default** —
  probed on 6.1.1 and 9.0.2, a PNG of any layout (`rgb24`, `rgba`, `gray`) is tagged `gbr` (so is RGB video, depending on the
  encoder: FFV1 `bgr0` on 9.0.2 and not on 6.1.1), a JPEG and a WebP `bt470bg`, and the `mjpeg`, `amv`, `speedhq` and `jpegls` decoders
  (MJPEG video, AMV, NDI's SpeedHQ, JPEG-LS) tag **everything** they decode `bt470bg`, whatever the pixel format (JPEG-LS `rgb24`, `gray`
  and `gray16le` alike), as do the decode-only `mjpegb`, `sp5x`, `thp` and `smvjpeg`, which share MJPEG's decoder
  initialisation (no encoder, so no sample file to probe; `mxpeg` is listed on the same assumption), so a logo, a photo or a webcam clip beside HD names nothing;
  `StreamInfo::names_a_matrix`, `DEFAULT_TAG_CODECS`), and only then. HD is mpv's rule, `width >= 1280 ||
  height > 576`, on the **original's** displayed size (a proxy at a small size in Settings is still labelled as its
  original is: the preview's assets keep the original's metadata and the plan reads it, `PlanStream::label_bt709`);
  YCbCr on the `pix_fmt_layout` allow-list; never `yuvj…` (JFIF, a webcam's MJPEG), RGB, grey, alpha or a still image.
  **The principle is "a tag a decoder writes by default is not the file's word", not a mirror of those exclusions**: the
  naming exclusion is by decoder (`DEFAULT_TAG_CODECS`), by `gbr`, by RGB and by still image. Grey, alpha and SD pictures are
  never labelled but do name a matrix when tagged, and so does `yuvj…` footage from any other codec: FFmpeg's h264 decoder
  calls every full-range stream `yuvj420p`, and OBS's, a drone's or a phone's `h264 yuvj420p pc bt709` is a stated matrix that
  labels the untagged HD beside it (an *untagged* `yuvj` clip is still never labelled itself). The golden oracle holds it over
  the whole corpus by metamorphosis
  (`a_decoders_default_tag_names_no_matrix_in_any_graph_of_the_corpus`: every case with an HDR clip is built again with that
  clip replaced by each of those shapes, one rule at a time, and by explicitly tagged H.264 clips as the control). `Asset::hdr()` is the first video
  stream's, like every graph input (`[i:v]`) and the label. **A single clip, and any graph with no
  input naming a matrix, is byte-identical** (the golden oracle holds it for all 6000 cases: stripping the label from
  the new argv gives the old one). It is not a proxy label: proxies of untagged HD stay untagged, so no proxy key
  moves and nothing is re-encoded, and the preview's graph (original metadata, proxy pixels) labels exactly as the
  export's does. One table decides it, `ClipFx.label_bt709` (`transition_fx` → `graph_bt709_labels`, indexed like the
  rest of `fx`), so `build_filter_complex` (the export, the levels meter, the playback stream, the scrub window) and
  the planner read the same answer; the still decides over its own inputs, the layers on screen
  (`StillLayer.label_bt709`). **The decision is the graph's, not the frame's**: a BT.709 clip anywhere in the cut labels
  an HD clip that is never on screen with it (negotiation is per graph), and a stream, a scrub window or a ranged
  export that starts past it, being a graph of its own, does not hold it (opaque pictures are the same either way; a
  translucent HD layer, coloured text or a dip to white differs, measured on the clip alone labelled against not (below): a window frame is the
  export's or the still's picture, as `scrub.rs` says, and the one-shot still of a frame decides over the layers on screen;
  the difference is a translucent layer 1 level in the export on 9.0.2 and 8 on 6.1.1 (6.1.1: still 14, stream 11, scrub window 14),
  coloured text 16 levels on its own pixels on 9.0.2 and none on 6.1.1, a dip to white 2 levels on 9.0.2 and 15 on 6.1.1 in the
  export).
  The filter is **the first of the clip's chain**, ahead of `trim` and every scaler; **never** the
  `-colorspace` output option, which FFmpeg 9 takes as an order to convert (22 levels). It is a tag, not a conversion: the
  picture is then what a file tagged BT.709 would be, to the bit in all four builders and in every chain
  (`a_labelled_input_renders_as_a_file_tagged_bt709_is_in_all_four_builders` renders opaque, translucent, graded, rotated,
  vignetted and fading layers; `a_labelled_clip_dips_through_white_as_a_file_tagged_bt709_does` the dip). **Why first, and not
  after the geometry** (the first design, measured closer to the footage beside a BT.601 neighbour, 42.7 against 38.7 dB): FFmpeg
  has the nearest scaler convert the picture for a filter that only takes another pixel format, and the fit `scale` is that scaler
  for a dip to white's `fade` (RGB only). A label behind it states the matrix of a picture already read as BT.601: the round trip
  went BT.601 out of YUV and BT.709 back, up to 17 levels (9.0.2) and 31 (6.1.1) off the same footage tagged in the file on every
  frame of the clip (32.0 and 26.7 dB in the render test), and the GPU, which draws the labelled clip as BT.709, was that far off
  the export. Ahead of everything there is nothing it can miss. The cost is exactly the tag's: beside a BT.601 neighbour, the stack
  FFmpeg 9 converts and the GPU refuses, the HD clip lands 38.7 dB from the footage's colours where it would have been 42.7 dB
  (the unlabelled 28.0). It also makes **untagged HD beside
  footage tagged `smpte170m` / `bt470bg` a mixed stack** where FFmpeg read both as BT.601: the export converts the HD
  into the neighbour's matrix (the colours become right, the argv moves) and the GPU now refuses it on 9.0.2.
  **FFmpeg 6.1 (`FixedBt601`)**: the label negotiates nothing there and only changes an HD layer that takes the RGB round
  trip in a mixed stack: a translucent one, or an HD clip dipping through white (`yuv420p -> rgb24 -> yuv420p`, which reads
  the matrix the label states). Measured on 6.1.1 in the render scenario of `a_labelled_clip_dips_through_white_as_a_file_tagged_bt709_does`
  and its translucent twin (1 s of BT.709 footage with 1 s of untagged HD, 640x360 at 10 fps, a 0.6 s dip; the label on against the
  same argv with `setparams=colorspace=bt709,` removed, over **every frame** of the lossless export and on all planes, worst level
  on any plane): a translucent HD layer 40.7 dB / 8 levels in the export, 39.2 / 14 in the still, 39.7 / 21 in the stream's
  first frame and 38.6 / 23 in the scrub window's (towards the BT.709 reading a tagged layer already has); a dip to white
  33.0 dB / 15 levels into the HD clip and 32.5 / 15 out of it. The round trip is in the chain for every frame of the clip, so the
  15 levels are on every frame where the picture is fully visible (the ramp's own frames read 0, 5, 11 into the HD clip and 15, 11, 5 out of it
  as the white takes over). On 9.0.2 the same
  scenarios move 39.5 dB / 9 (export), 38.2 / 14, 37.9 / 23 and 38.1 / 24 for the translucent layer, and 33.1 dB / 16 into and 27.9 / 32
  out of the HD clip for the dip, mostly the matrix negotiation the label settles (the stack's other frames move by it too).
  Opaque pictures, text, fades to black, grades, rotations, masks, vignettes and dissolves are byte-identical there. It is applied under
  every policy because the builders cannot ask for the policy: `composite_color_policy()` is measured *by running
  `build_still_args`* under its own mutex, so a builder that asked would deadlock, and a non-probing read would
  answer differently before and after the first probe. The plan mirrors it (`PlanStream::matrix()` is BT.709 for a
  labelled layer under any policy, which a translucent round trip reads). The reset is metadata only, so `export_resource` (which queue lane an export takes) counts it as `null`; a test that states an argv pins it off (`pin_chroma_reset`), since the machine's ffmpeg is not its subject.

**Scopes** (`scopes.rs`, pure but for `timeline_scopes`). The frame is `timeline_frame_yuv_cancellable` (`timeline_scopes_cancellable` is the cancel-taking entry; `timeline_scopes` passes none): the still's own graph with a
`StillOutput::Yuv444Pipe` sink (`-f rawvideo -pix_fmt yuv444p`, a new sink, so no golden moves), from the **originals**
(`export_still_inputs`) at the delivery width — the Y'CbCr samples the file holds, not an `rgb24` pipe, whose matrix is the
composite's (BT.601 on FFmpeg 6) rather than the one a player decodes the untagged delivery with. `yuv444_to_rgba` decodes
them limited-range with the delivery's matrix (`delivery_matrix`: BT.709 at 1280 wide or over 576 tall, else BT.601; a
caller can name `bt601` / `bt709` / `bt2020`), clipping what the cube cannot hold, as a screen does. `analyze` reads every
pixel for the summary and the histogram (min / max / mean, pixels at 0 and 255 — a single clipped pixel is counted, which a
decimated read misses) and a decimated frame (at most 480 x 270 samples) for the waveform, parade and vectorscope grids and
the peaks (a 64² vectorscope, cells with at least 1 % of the samples). A measurement, not a frame anyone waits to see:
ungated by `cpu::lease`, but niced (`bg_command`) and thread-capped by the still's spawn-time tuning, supervised like every still (`output_supervised_sized`: `STILL_TIMEOUT`, the cancel, killed past either), at most
`MAX_SCOPE_WIDTH` (3840) wide, the pipe read into a buffer sized from the frame (the `capacity` of `output_supervised_sized`, `output_bounded` takes one too). `scopes_of_a_rendered_frame` (`#[ignore]`d) holds a one-pixel clip through the real graph.
  **Blend modes** (`Clip::blend_mode`, `engine/cli/blend.rs`; the module docs are the long form). A clip at `normal` keeps its
  `[cur][v{flat}]overlay=…` byte for byte. Any other mode replaces that one statement with `blend_chains`: the composite is split
  (`format=yuv420p` first, the 8-bit 4:2:0 every `overlay` composes in) into one copy that passes on to the last `overlay` and one
  `select`ed to the clip's window (the `enable`'s own `between(t,…)`) and split three ways, so only the window's frames are
  converted (1080p: ~30 ms a blended frame against ~3 for a plain `overlay`; outside the window a `split`); the still has one
  frame and no `select`. The clip's pad is split and laid out as a whole
  frame **twice by the very `overlay` the plain composite would use** (position, travel, per-frame zoom, `enable`): opaque
  (`lutyuv=a=255`, which follows a per-frame size where a `format` would pin it) onto a copy, for its colour, and onto a copy made
  transparent (`lutyuv=a=0`), `alphaextract`ed, for its alpha (one `overlay` onto a transparent canvas would mix the canvas's
  chroma into a translucent layer); `alphamerge`, both frames to `gbrap` and `blend=c0_mode=M:c1_mode=M:c2_mode=M` (the clip on
  top; `c3` left `normal` copies the clip's alpha), back to `yuva420p`, and a last `overlay` onto the untouched composite:
  `composite·(1−α) + mode(clip, composite)·α`, so opacity (static or keyed), mask, key, fades and a dissolve's alpha weigh the
  mix, and outside the clip's picture (or its window) the composite is byte for byte. **A blended clip's fades and dips are
  alpha fades** (`ClipTiming::fades` makes every step `FadeTint::Alpha`, keeping its timing; the chain then establishes
  `yuva420p` as for a dissolve): faded as colour, a multiplied clip went through black and a screened one through white. **Its
  letterbox bars are transparent** (`letterbox_pad` with `keeps_clear_bars`: `format=yuva420p,pad=…:color=black@0` under
  Contain) unless a filter after the pad drops the alpha — a tone-map, a grade given back to a tagged matrix
  (`format=yuv444p…`), `vignette` — and then they stay black. **Its static rotation fills with `black@0`** (`static_rotate`), not
  `none`, whose zeroed chroma put the rotated edge 33 levels of luma off. The scrubbed still uses the same chains with its own
  placement (`still_overlay`) and the same fades, bars and fill (`StillBlend`); a title on a track composites like footage.
  **Colour**: blend modes are RGB, and both conversions name the composite's matrix, the bottom layer's tag (`composite_matrix`:
  BT.709 for a labelled layer, else `frame_matrix`), with `tv` range: FFmpeg 9 negotiates that tag anyway (so the composite
  outside the clip stays byte for byte; naming another made it convert the whole composite at the last `overlay`), FFmpeg 6
  carries the composite untagged and mixed BT.709 footage in BT.601's RGB (4 to 30 levels off). An untagged bottom layer names
  nothing (BT.601 both ways). The scaler is `neighbor` (bicubic bled 14 levels of chroma across the clip's edge). Rendered
  (`blend_rendered.rs`, `#[ignore]`d, 6.1 and 9.0): every mode at full and half opacity within 2.5 levels of `BlendMode::apply`
  over the composite's colours, BT.709 footage within 1.5 through BT.709 and the still equal to it, the composite outside the
  clip byte for byte and outside its window frame for frame, the graph run with `normal` equal to the plain `overlay` (byte for
  byte for flat colours, 1 level for a smooth picture, a rotated picture's luma byte for byte), a fade / dip to black / dip to
  white staying between the composite and the mix, a letterboxed clip's bars leaving the lower track byte for byte, a keyed
  opacity from 0 equal to the composite at its first frame, a moving zoom blended over a growing area, a mask cutting the
  blend, the still equal to the export (0 levels). **Limits**: a 4:2:0 picture whose pixel and block chroma make no RGB colour
  (sharp saturated edges) is clipped into the gamut (~25 levels at such edges); along an edge that cuts a 2x2 chroma block (a
  rotated clip's slant, an odd-sized layer's last column / row) the blend takes the block's chroma from one pixel where
  `overlay` weighs it by the block's alpha (up to 80 levels of chroma in those blocks); the bars above stay black. The GPU
  compositor draws it where it is exact (`gpu.md`, "Blend modes"; `colour_chains` / `blend_colour_graph` / `blend_probe_graph` are the text its probe runs,
  `composite_matrix` is mirrored by `PlanCanvas::blend_tag`): the colour half of the chain is integer arithmetic held to the filters over every value, **`lutyuv=a=255` is `clipval`**
  (the clip's Y held to 16..235, U and V to 16..240), and `gbrp` is another swscale path than the chain's `gbrap`. **A clip below full opacity** has its
  `format=yuva420p,colorchannelmixer=aa=…` (the RGB round trip) ahead of the chain's `split`, so the `argb` picture is converted to `yuva420p` twice (once per branch, for the clip's colour and for its alpha plane), and its fades are
  `fade alpha=1` steps on the RGBA alpha, each rounding on its own, **before** that conversion's 256/255 scale; a resized clip's chain is the plain fit's, the blend begins after it. Golden: the appended `blend` family.
  **A run of blended clips is folded into one fork** (`blend::fold_runs` / `blend_fold`; `blend_folds` in `cli.rs` decides the
  runs; tests `blend_fold_tests.rs`, `blend_fold_rendered.rs` and `blend_fold_checker.rs`, the last two `#[ignore]`d, on 6.1 and 9.0.2).
  Each blended clip forks the composite and joins it back, so the forks nest, and FFmpeg 9.0.2 multiplies the work by ~3.3 a nested
  fork (12 clips of one file: no frame in 250 s; 6.1 is linear). Rules:
  * **Run**: 7 or more consecutive blended footage clips of one track (`FOLD_MIN`) whose drawn frames share none. They become
    `[cur]format=yuv420p,split=N+1`, each clip's own chains unchanged up to `[bld{flat}y]`, then `overlay=eof_action=pass` laying
    the mixed frames in turn onto `[bldf{first}]`: the same pictures as the nested graph, frame for frame (on a frame at most one stage
    has an alpha; the others lay alpha 0, a no-op). Shorter runs keep the nested graph byte for byte; `with_fold_min` (test only) turns
    it off. 9.0.2: 12 clips 1.4 s, 100 clips 5 s; hundreds are quadratic (libavfilter scans every filter per activation: 400 clips
    190 s), with no cap.
  * **Guard** (`ClipTiming::drawn_slots`): a still or title is not footage; `Rational::from_fps` must equal `from_fps_filter`; the
    slots `[first, end_frame(window().1))` (the dissolve tail included) must be pairwise disjoint. `first` is the lower of the start's
    nearest slot (half a frame and `SLOT_SLACK` early) and the slot of the start **truncated to the source's tick**:
    `setpts=PTS-STARTPTS+S/TB` is an `(int64_t)` cast, so the first frame lands at `trunc(S / TB)` ticks of the source stream's time
    base (`StreamInfo.time_base`, schema v21, `ClipFx::time_base`) and `fps` rounds that to the nearest slot (Matroska at 59.94 fps:
    0.0259 s on slot 1, not 2; a 25 fps AVI under a 30 fps canvas: 0.1 / 0.2 / 0.3 / 0.4 s on 2 / 6 / 8 / 12). Coarse ticks fold less
    (an AVI only on its own frames). `settb` is not added to a chain: it would move the clip's frames, and the picture with the fold.
  * **No tick, no fold**: a stream with none recorded is drawn anywhere, `(0, i64::MAX)`. An asset stored before v21 is **backfilled
    at export**: `time_base_inputs` (the assets of runs that could fold) → `probe_time_bases` (a bounded `ffprobe` each, cached per
    process, lock released; `render_with_progress` and `render_variants` do these and `with_time_bases` themselves) →
    `Project::apply_time_bases` (a write to the asset's streams, no revision; the holder of the project calls it after). A failed probe
    keeps `None`: nested, and the planner cuts it into parts.
  * **Threads**: a fold holds about 10 swscale contexts a clip, each with a pool; `cap_wide_graph` (above, with the budget) keeps a
    long run's to a few hundred threads, 100 clips to 17.
  * **A run, a break**: a shared frame, an overlap, a tail, a plain clip or a still ends a run; the next starts at the clip that broke it.
  * **Folds nest with each other and with clips** (9.0.2, 10-clip runs on separate tracks: 1 run 1.6 s, 3 runs 10 s, 4 runs over 120 s),
    so the planner prices a run at `RUN_FORKS` (3) forks.
  **Speed ramps** (`Clip::speed_ramp`: keys of clip-local timeline time, speed and `linear` / `hold`; `model/speed_ramp.rs` is the
  map, `Clip::along` / `local_at_along` its two directions; `clip_timing/ramp.rs` is what the graph prints). Nothing reads
  `speed_mag()` for a ramped clip: the window, the tail, `picture_window`, the handle, the scrub, the plan, the cover and the
  thumbnail times all go through the map. *Picture*: `setpts='st(0,(PTS-STARTPTS)*TB);(E+start)/TB'`, `E` the map's inverse in
  closed form, per region of the keys: a hold (or equal speeds) is `T+(r-R)/v`, a linear segment `T+2x/(v+sqrt(v*v+2k*x))` with
  `x = r-R` (no cancellation where `k` is near 0), `r` stored once with `st(0,…)` / `ld(0)`, the regions a **balanced**
  `if(lte(ld(0),R_j),…)` tree (16 keys: 5 `if`s, 13 bracket levels, 1.3 kB, where a chain would be 16 deep of libavutil's ~100) and
  the whole value quoted (it holds commas and a `;`). `Ex` is the text *and* the arithmetic (every operation parenthesised, no
  exponent in a number), so `eval` computes what the graph does: tested against `local_at_along` over 60 random ramps and
  rendered against the real binary, forward, reversed, from the head of a file, in the middle of one, and playing on under a
  dissolve, where 0 of 191 / 146 / 191 / 106 / 108 output frames differ from the numbered source's frames picked by the
  model's `setpts` truncation and `fps` rounding (6.1 and 9.0). `reverse` stamps the reversed frames with the forward
  timestamps, so `r` is source seconds into the playing direction either way. A tail (`ClipFx::tail`) is
  `along(dur+tail)-along(dur)` source seconds past the window (`clip_source_window`) and `picture_window` reads on a source
  frame and an output frame of the ramp's pace there: a clip that ends mid-ramp plays on through the *rest of the ramp* as far
  as its handle goes (`transition_fx`: `local_at_along(span + handle) - duration`); `same_sound` is false for a ramped side
  (a rate that moves plays no two samples alike). A window that starts inside a late file's lead starts the clock late
  (`ramp_offset` = `lead - window start`, inside the `st`) where a constant speed adds `(start+delay)`. **Everything keyed is on
  the clock after `setpts`** and so unchanged by a ramp: keyframes, channels, fades, `sendcmd`, a keyed volume (the chains'
  text is equal with and without a ramp, and a keyed opacity's pixels are, byte for byte).
  *Sound*: `atempo` has one tempo per stream, and its `tempo` command is no way round — measured on 6.1 and 9.0 alike: each command
  re-origins the stream and drops the drift control that holds the long-run tempo, losing 1024 samples of source (21 ms) per
  command on transient material (a click track with 43 commands came out 0.9 s short of its cut), and one instance per step
  loses up to 20 ms of length each. So `audio_steps` cuts the ramp — a hold, and the stretch before the first key and
  after the last, one step each; a moving speed in steps whose chord stays within 8 ms of source of the curve (`slope·step²/8`),
  0.12 to 1 s long, at most 128 of them (a ramp of minutes needs more: its steps lengthen, counted before any is allocated, and the chord strays further from the curve mid-step, never at an edge) — with
  `tempo = source span / timeline span`, so the sound meets the picture at every edge whatever `atempo` does inside one. A step
  is its own chain over the stream after `atrim`, `asetpts`, `areverse` and `aresample` to the delivery rate (the sample
  counts below are in it): `atrim` of its part with a 60 ms roll-in and a 100 ms flush, `atempo` stages (the fewest within
  0.5..2 sharing the tempo; none at 1x; the per-stage tempo is the `stages`-th root by `sqrt` or bisection, and the
  stage count by doubling, never `powf` / `log2`: the last digit of a libm `pow` differs between glibc with and without
  FMA, macOS, Windows and arm and is printed in the graph and in the `atrim` a piece is read from, so `tempo_advance` sums
  its stages by plain multiplication too), `adelay` for a first step that starts before the source does, `apad=whole_len` and
  `atrim=start_sample:end_sample` to the exact samples of its share of the timeline plus half a 2 ms crossfade each side
  (`audio_pieces`, pure: the pieces less the overlaps come to `round(total·rate)` samples at 22 to 96 kHz), and `acrossfade`
  chains them (`ar{flat}s{i}` → `p{i}` → `x{i}` → the clip's usual tail). `atempo` plays its content early, 13 to 19 ms of its
  input *whatever* the tempo and the file (the same on 6.1 and 9.0; the onset of the constant-speed clip too), counted per
  stage by the tempo of the stages before it (`tempo_advance` = `0.0145 · (1 + s + s² …)`, held at its 0.25x and 8x values),
  so each step is read that much later. Measured with a click every half second: **heard −8.0 to +3.0 ms from the map from 0.5x
  to 8x** (+15.8 at 0.25x), and on the hold-and-ramp clip, forward / from the head / reversed, **within 6.7 ms** at every click,
  the sound as long as the cut (`a_click_is_heard_where_the_map_says_at_every_tempo`,
  `a_ramped_clips_sound_meets_its_picture_at_every_step`); a clip cut from inside a late file's lead keeps its flash and
  click within a frame. The steps are independent WSOLA runs, so a steady tone changes phase at a seam: a 440 Hz sine is 24 to 30 dB
  over its residual through ramps and 38 through one `atempo` (`a_steady_tone_keeps_its_pitch_through_a_ramps_seams`), a
  10 ms crossfade 18 to 26, 40 ms 17 — hence 2 ms, a click-free splice and no more. **`adelay` stamps the silence it puts out
  first with no time when its input arrives late** (it does here: nothing leaves the crossfades until the first pieces are cut),
  and the muxer takes `INT64_MAX` for a stamp ("Non-monotonic DTS", then "Conversion failed" some twenty packets in); the ramped
  chain ends `asetpts=N/SR/TB` (the stream is whole samples from the clip's start). Found by a full AAC / mp4 export of a 600 s
  stereo file with a 16-key ramp (174 s of cut in 10 s on a debug build, picture and sound as long as the cut); the raw-sample
  tests do not see it. The scrubbed still is `-ss` at the map's source time: the export's frame or a neighbour (28 of 51 forward
  and 22 of 51 reversed exactly, never further than the ramp's pace; a reversed still is a frame past the export's, as at a
  constant speed). The golden family `speed-ramp` (400 appended cases, `ramp_for`) and `ramp_rendered.rs` (`cargo test … --
  --ignored ramp_rendered`) hold it; the GPU refuses a ramped layer (`core-render-plan.md`).

**Stabilization** (`crate::stabilize`, `engine/cli/stabilize.rs`; the model is `core-model.md`, the project ops
`core-project.md`). **vid.stab when the binary has it** (`vidstab_available`: `-filters` lists `vidstabdetect` and
`vidstabtransform`, probed once, a test override `with_vidstab`; the bundled GPL builds have libvidstab, a minimal or LGPL one
does not), **`deshake` otherwise**. *Measuring* (`measure_motion`, background lane — no progress while it waits for the slot,
so the job reads `queued` — `READ_STALL`, the cancel, in a fresh work directory, emptied first, so the files have plain names,
not escaped paths): the clip's window of the **original** through
`scale=w='min(1920,iw)':h=-2,vidstabdetect=result=motions.trf:shakiness=5:accuracy=15,showinfo` (each frame's time from
`showinfo`'s integer `pts` in the stream's time base plus the seek, its size from `s:`), then one frame through the same scale
and `vidstabtransform=input=motions.trf:debug=1`, which solves vid.stab's per-frame transforms as it opens and writes them as
`global_motions.trf` (a fresh process, so its `rand()` in the gradient descent is the same sequence vid.stab's own second
pass would use). The `MotionAnalysis` (times, `[x, y, angle]` per frame, measured size, the original's `source_key`) is kept
as `<cache>/kerf/stabilize/<asset id>/<digest>.json`. A lookup (`analysis_for`) takes, of the analyses of the same file that
cover the window, the one that starts earliest, then ends latest, then the newest: a head-trimmed slice of a clip (a preview
from the playhead, a split's second half) keeps its end and so picks what the whole clip picks. A proxy's lookup holds the
analysis' stamp to the file it names (the original must still be that file). `stabilize::forget` drops an asset's analyses
when it is removed or relinked (`Project::forget_removed_caches` / `forget_relinked_caches`, lock released); the first slice
written in a run prunes, on a thread of its own (it stats originals), slices unused for a week, working directories older than
a day, and analyses that are unreadable, of a replaced file, or of a file missing for 90 days.
*Correcting*: `stabilize::corrections` is vid.stab's `cameraPathGaussian` (relative transforms integrated, a gaussian of
radius `round(strength × fps)`, the path minus its average; vid.stab's own zoom term zeroed as its transform pass zeroes
it), operation for operation, over the whole analysis, and **every graph hands `vidstabtransform` only the absolute
corrections of the frames it reads** (`relative=0:smoothing=0:optzoom=0:zoom=Z:crop=black:interpol=bicubic`, vid.stab's
old transforms format, written once as `<cache>/kerf/stabilize/slices/<digest>.trf` like a LUT's copy), scaled to the frame
the input decodes — always given: an original's displayed size (a 4K original, measured at 1920, is moved by twice the
measured pixels), a proxy's from `proxy_video_info`. So a preview from the playhead, a one-frame still, a proxy and
the export move a frame alike; vid.stab's two passes would smooth and zoom over whatever stream they are given. The zoom is
the setting's, else `auto_zoom` over the **whole analysis** (1st / 99th percentile of the shifts, rotation left out, ≤ 30 %),
so a slice of the clip — playback, scrub, a range export, a split half — gets the zoom the whole clip gets.
*Which frame is which*: vid.stab numbers frames from the first it gets, so a stabilized clip's input is opened `SEEK_PAD` (3)
source frames early (`clip_input_seek`, used for the `-ss`, the input dedup key, the picture's and the sound's trims and the
parts' input count) and its chain trims at `Slice::start`, the midpoint before the first frame the slice corrects (or half a
frame before it), never on a frame, so the first frame kept is the slice's first on the original and on a proxy alike; the
filter goes straight after that `trim`, before `reverse` and the retime, since the correction is per source frame (speed,
reverse and ramps keep it). An HDR clip is **tone-mapped before it is steadied** in every graph: the export moves its
tone-map from after `fps` to straight after the `trim` for a stabilized clip (at the source size, so dearer; the later one is
left out), the still has always tone-mapped first, and a preview's SDR proxy was tone-mapped when it was encoded; and a
10-bit HDR picture reaches vid.stab's 8 bits only as SDR (steadied first, HLG / PQ would be cut to 8 bits before the
tone-map, and band). The error-diffusion dither then lays a fresh pattern on each frame of the moving footage, a level of
noise per pixel the render test reads past on 4x4 block means. A still seeks
to the same midpoint and runs the one-line slice after its tone-map. A clip whose
analysis does not cover it (or whose window opens before it) gets no filter and plays as shot; an image, a title and 360
footage never do. *deshake*: `rx` / `ry` 16 to 64 (the filter takes multiples of 16) at about `0.5 % + 2.5 % × strength` of
the width it reads, `edge=mirror`, then a centred `crop=w=iw/k:h=ih/k` by the zoom (else twice the reach); temporal, so a
still or a stream from the playhead starts it afresh. **A clip that will play as shot** (`unsteady_clips`: its status
`missing`, `queued`, `analyzing`, `failed` or `unsupported`) is never refused an export: `review_cut`'s `unstabilized` check,
the MCP `export` answer's `warnings` and the export dialog say so. **Known limits**: vid.stab and deshake are 8-bit filters, so
a 10-bit SDR source is converted ahead of them; FFmpeg 6 regrids a variable-rate source's proxy, so its frames can drift from
the original's and the preview's correction with them (the bundled 9.0 keeps the frames); the detect pass's `showinfo` log is
held in memory (a line a frame, about 40 MB for the longest window, an hour at 60 fps); the corrections are pinned against the
libvidstab the bundled builds carry (1.1), and another version's transform solve or old-format reader may move frames
differently. Tests:
the math and the slices (`stabilize.rs`), the argv and log parsing (`cli/stabilize.rs`), hostile logs and analyses, and
`cli/stabilize_rendered.rs` (`#[ignore]`d, real ffmpeg): Kerf's corrections against vid.stab's own two passes frame for frame
(from the first frame and from the middle), a stabilized export forward / reversed / at 2× holding a shaken still pattern
still, `deshake` steadying it without vid.stab, the still equal to the export's frame and a half-size proxy moved by half,
an analysis job measured, kept, found again and stopped, and an HLG clip steadied in the export with the still placed as its
frame (by correlation: the still's RGB of HDR footage is the composite's matrix). Unit tests pin a 4K original's slice scaled by 2, a slice of a
clip zoomed as the whole clip (a drifting, non-periodic analysis), and the HDR tone-map ahead of the stabilizer.

## Thumbnails (`thumbnail.rs`)

A designed thumbnail is drawn without a graph of its own: the background is `export_still` of `VideoGraphics::background_of`
the cut, to a temporary PNG, with `opts.resolution` the delivery frame times `Thumbnail::background_scale` (and times the preview
width over the thumbnail's for a preview) — at scale 1 the argv is the cover's, so the golden oracle does not move. The frame is
cropped and scaled with tiny-skia (bicubic), each layer drawn by `svg::raster::render_with` with the fonts its sources name
(`fonts::snapshot_for`) and composited source-over; a PNG is written atomically, a `.jpg` / `.webp` is that PNG through
`transcode_image` (`-c:v mjpeg -q:v 2` / `libwebp -quality 90`, killed past `STILL_TIMEOUT`, cancellable, a failed run's file
removed). **Frame suggestions** (`suggest_frames`): `candidate_times` (pure) splits each video clip's clean window — its span less
fades, its `transition_in` and the next clip's — at its asset's analyzed scene changes and takes each piece's middle, topped up
with evenly spread times, at most 24; each is `timeline_frame_yuv_cancellable` at 320 px of the cut with no graphics, three at a
time; `frame_stats` (mean, spread, clipped share and Laplacian variance of the Y plane) drops black / faded / flat frames
(`is_blank`), `score_frames` weighs sharpness (relative to the sharpest) 0.5, exposure 0.25, contrast 0.25, and `pick_best` keeps
the top N at least `span / 4N` apart; the answer carries a labelled PNG contact sheet of them. The `#[ignore]`d
`a_thumbnail_renders_at_its_size_with_its_layers_and_leaves_the_cover_alone` (`project/thumbnails.rs`) renders lavfi media:
sizes, a headline changing only its band, PNG / JPEG / WebP, a vertical crop, the cover byte-identical, and suggestions.

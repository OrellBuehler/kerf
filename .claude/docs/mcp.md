# Embedded MCP server (`crates/kerf-app/src/mcp.rs`)

**Where the tools live.** `mcp.rs` keeps the server type, the helpers every tool shares (`edit()`, `act()`, the locks, `json`, `core_err`), the instructions and guide, the `ServerHandler` impl, `router()` and four orientation tools (`get_timeline_state`, `get_editor_context`, `get_editing_guide`, `timeline_summary`). The other tools sit with their parameter structs in the module of their domain — `library`, `analysis`, `editing`, `linked`, `clip_look`, `keyframes`, `mix`, `music`, `sound`, `titles`, `captions`, `review`, `tasks`, `delivery`, `looking`, beside the older `jobs`, `reads`, `project_tools`, `templates`, `batch`, `thumbnails`, `files` — each under its own `#[tool_router(router = tool_router_<module>, vis = "pub(super)")]` impl that `router()` adds to the sum. A new tool goes into its domain's module; a new domain is a new module and a new term in that sum. What `batch.rs` or the tests reach is `pub(super)` (the `*_op` bodies and their parameter structs).

The app **is** the MCP server — there is no separate binary. `mcp::start` (called from `lib.rs`'s Tauri `.setup`
hook, or by `kerf-app --headless` with no Tauri app at all — `app.md`) hosts the tools over `rmcp`'s **streamable-HTTP** transport (`StreamableHttpService` + `LocalSessionManager`, nested
into an `axum` router) at `/mcp`, on `127.0.0.1:7777` by default. The server's whole lifecycle is `mcp/server.rs`; the
tools are in `mcp.rs` and the modules of `mcp/` (above; `server.rs` has its own), each
with its own `#[tool_router(router = …)]` impl — `router()` adds them together once.

**Instructions and the guide.** Clients cut server `instructions` short (Claude Code shows 4096 characters) and load
deferred tools only when the model searches for them, so `INSTRUCTIONS` is a short routing note (≤ 3500 characters,
pinned by a test): use Kerf instead of ffmpeg, the core loop, staging, locks, and "call `get_editing_guide` first". The
whole cross-tool workflow is `EDITING_GUIDE`, which `get_editing_guide` returns; the tests that pin a workflow paragraph
read that. Keep a tool's description short too (the up-front cap applies to it) and put the reference for its
arguments in their `schemars` docs, as `compose_music` does for `score` and `align`. Where this file says "the
`instructions`" for a workflow, read the guide.

**Connecting and auth** (`mcp/server.rs`, settings `mcp_enabled` / `mcp_addr` / `mcp_require_token` / `mcp_token`,
`mcp_commands.rs` for the GUI). Every request needs `Authorization: Bearer <token>` (`mcp_require_token`, on by default;
the token is 32 random bytes in hex, made on the first start and kept in the settings file, compared in constant time by an
axum middleware that reads the *live* token). **A different token (or `mcp_require_token` switched) restarts the
listener** (`needs_restart`): every session opened under the old credentials ends with it, so a session id from before
no longer answers (404, and the old token 401s) — revoking a token is immediate, not "the next request"; the clients
that hold the new token initialize again. A refused request is logged at most once every ten seconds with how many were
left out. The token never reaches a log line (`McpConfig`, `Auth` and `Settings` print `<redacted>`), `generate_token` retries the OS
and returns an error rather than falling back to something guessable (or panicking), a token that could not be saved is kept
for the run and reported as `token_problem` in `mcp_connection_info` (and one that could not be made keeps the server off
while a token is required, saying so as its `error`). rmcp's
`.enforce_origin_validation()` with an empty allow-list refuses any request that carries an `Origin` (native clients send
none; a web page must not drive the editor through the loopback port), and rmcp validates the inbound **`Host`** against
`allowed_hosts` (loopback plus whatever the bind address names; a wildcard bind yields an empty list = allow any). A bind
beyond loopback is refused unless the token is required (`bind_problem`, also checked when settings are patched).
`KERF_MCP_ADDR` still overrides the stored address. A headless run holds the server to `server::Overrides` (applied in
`McpConfig::from_settings`, so no settings change undoes them): on, token required, `--mcp-addr` > `KERF_MCP_ADDR` > stored,
and `KERF_MCP_TOKEN` (checked like a stored token, used for that run only and never written; no token is generated while it
is set) > stored > generated. The status keeps the listener's `bound` address, so a `:0` bind reports its real port
(`wait_listening`); `stop` switches the listener off and waits for it, `finish_jobs` cancels every job and waits. A supervisor task restarts the listener when the address or the enabled
switch changes (`settings::update` → `settings_changed`; sessions on the old listener end), and reports a bind failure through
`server_error()` instead of exiting. `mcp_connection_info` returns the URL, the token, `running` / `error` and the ready-made
`claude mcp add --transport http kerf <url> --header "Authorization: Bearer <token>"` (the URL quoted when it has a query) plus a generic
`mcpServers` JSON snippet, and `tool_sets` (name, description, tool count: Prompts and tool sets, below);
`regenerate_mcp_token` and `set_mcp_settings` (only `mcp_*` and `agent_review`) are the other two commands.
**Workspace** (`mcp/workspace.rs`, headless `--workspace DIR` / `KERF_WORKSPACE` only, carried in `server::Overrides`
into `KerfMcp.workspace`; the desktop app, the Tauri commands and a headless run without it are untouched). Every path a
client names goes through `KerfMcp::path_arg` (`workspace::confine`; identity without a workspace) **before** the tool's
own checks, which then see an absolute path: `import_asset`, `import_captions`, `set_grade`'s `lut_path`, `open_project`,
`save_project_as`, `import_template`, `export_template`, template / thumbnail `image_files` and `image_file`, and every
`output_path` (`export`, `export_variants`, `export_cover`, `export_srt`, `export_captions`, `export_interchange`,
`export_markers`, `export_thumbnail`; the files they name beside it — variants, thumbnails, caption sidecars
(`ExportOptions::caption_sidecar_paths`) — are held to it too, `check_beside`). A relative path
resolves against DIR; the network check, a URL refusal (`looks_like_url`: on Unix only `scheme://` or a scheme FFmpeg
knows, so `take1:final.mp4` is a file; on Windows any `xx:`) and a pure lexical fold-and-compare (`inside`, both platforms'
spellings tested; Windows drive-relative `C:x`, rooted `\x`, `a:stream` and trailing dots / spaces refused) run before
any filesystem call; then the deepest existing ancestor is canonicalised and must lie in the canonical DIR (a link out of
it, or one that leads nowhere, is refused), and the tool uses that resolved path. Refusals are `invalid_params` naming the
workspace. In answers, `call_tool` cuts DIR's JSON-escaped spelling plus a separator after a `"` in each text block
(`relative_in`; no re-serialising, stored paths stay absolute), so a path inside DIR comes back relative and can be passed
back; resources (`kerf://jobs/…`) and error messages keep absolute paths. `project_info` gains `workspace` and the
instructions a `WORKSPACE_NOTE` (where a tool says "absolute path", a relative one is taken) plus DIR, dropped rather
than going past 3500 characters (`instructions`, which also rewords the two "absolute path" phrases), only when set.
DIR may not be a filesystem root, and Kerf's own settings, data, token file, cache and template library may not lie in
it (exit 2, checked before any of them is made).
**What a file in DIR could reach outside it** is refused too: `set_speech_model` takes only a model name
(`check_speech_model`; the engine reads a name with a separator or `.bin` as a file and reports whether it exists); a
project opened (`open_project`, `--project`) must name only files in DIR or Kerf's generated-media dirs (`music`,
`voiceovers`, `sfx` in the data dir, `stitched`, `stems` in the cache — not the whole cache), spelled with no `.` / `..`
part (after a link the kernel's `..` is not the folded one), and the stored speech model must be a name
(`Project::referenced_files` → media and LUTs from the cut, its history, an open proposal and its undo steps;
`check_project`, before the swap). **No playlist or manifest**: `Workspace::open` turns on
`kerf_core::paths::confine_demuxers`, after which every probe passes `-format_whitelist MEDIA_DEMUXERS` (no HLS, DASH,
concat, SDP, IMF, SVG) and FFmpeg refuses such a file — whatever its name or padding — before opening an entry; a
content sniff could not, FFmpeg reads up to 1 MiB to decide. `image2` is allowed and reads `x%d.png` as a sequence of
other files, so a media path with a `%` is refused (`refuse_pattern`). `Workspace::check_media` runs that probe (on
`blocking`) in `import_asset` and for each media file `check_project` sees — one missing or not a regular file refuses the
project, since nothing would probe it when it appears — and resolves and probes an Insta360 lens file's sibling, which
the stitch reads. The whitelist guards the import / open probe only: later reads (proxies, analysis, export) trust that
the file did not change, so keep one tenant per container. This is confinement at the API
level only: FFmpeg, the decoders and the rest of the process run with the server's own rights, so a hosted deployment
should add OS isolation (a container or a user that sees only DIR and Kerf's directories).
**Media in and out** (`mcp/files.rs`, `mcp/fetch.rs`; only with a workspace). Over HTTP, `launch` merges
`files::router` beside `/mcp` (no router without a workspace: a `/files` request is a 404 and nothing else changes), inside
the same `require_bearer` layer, and the handler repeats rmcp's checks: an `Origin` is a 403, the `Host` must be on
`server::hosts` (`allowed_hosts` plus `--public-url`'s host). The request path is %-decoded and must be **plain**
(`request_path` / `check_plain`: relative, no `.` / `..` / empty part, no `\`, no control character), then `locate`s through
`Workspace::resolve` and must equal DIR joined with it — so any symbolic link on the way is a 403, not followed (and the
GET opens with `O_NOFOLLOW`; listings leave links out). `PUT /files/<path>` streams the body to `<name>.<8 hex>.part`
beside the target (parents made inside DIR, a `Part` guard deletes it if the request drops), `sync_all`, then `place`s it:
`?overwrite=1` renames over, otherwise a hard link that fails on an existing name (409). Over `--max-upload-gb` (announced
or counted) is 413; a body silent for 60 s is 408; a fifth upload in flight is 503 (`Slot`, four at once); ENOSPC / quota,
or an upload that would leave under 1 GiB free on DIR's filesystem (`check_room`: `statvfs`, the announced length up front,
again every 64 MiB; not checked on Windows), is 507 with the `.part` gone. **`refuse_in_use`** runs on every PUT (before and
after the body, whether the target exists or not), DELETE and `import_url` destination: `check_name` refuses any
`*.kerf-journal` / `-wal` / `-shm` of any project (SQLite plays a hot journal back into the project that opens it — the
journal of the open one normally does not exist, so an existence-gated check would let it through) and a name whose `.part`
would pass 255 bytes (400); then the target must not be a file the open project uses (`Project::output_path_inputs` read
under the lock, `paths::same_file` after it: sources, capture files, the `.kerf` and its side files, through hard links and
case folding), else 409. The file system calls run on the blocking pool (`on_disk`). At start a headless run with a workspace
sweeps Kerf's own `.part` files (`<name>.<8 hex>.part`) older than 24 h (`sweep_stale_parts`). `GET` streams a file (`ReaderStream`, a
`Content-Type` by extension, `nosniff`, `attachment`) with `Content-Length` and one `Range` (`parse_range`: `a-b`, `a-`,
`-n`; several or malformed → the whole file; past the end → 416); a directory, a trailing `/` or `?list` answers
`{path, entries: [{name, size, modified, is_dir}], truncated?}` (`list_dir`, at most 5000). `DELETE` removes a file (409 when
the project uses it) or an empty directory. Errors are `{"error"}` JSON. **An uploaded file is bytes, not trusted media**:
PUT checks no format, so a playlist or manifest lands like anything else; it is trusted only once `Workspace::check_media`
(the demuxer-whitelisted probe) passes it, which `import_run` runs right before the probe for `import_asset` (also on the
call) and `import_url` alike, and `check_project` on open. The tools (`WORKSPACE_TOOLS`, `files::offered`: absent from `tools/list` and "tool not found" on a call without
a workspace, so the desktop and an unconfined server list exactly what they did): `list_files {dir?}`, `file_url {path}` (HTTP
only: `{path, url, exists, is_dir, size, header}`, the URL on `--public-url`, else the `Host` the MCP request came in on,
else the listener; descriptions say the bearer token is needed) and `import_url {url, path?, background?}` (only with
`--allow-url-import`; a long tool: download on the blocking pool, 0..0.9 of the progress, then `import_run`, the body
`import_asset` shares; the default path is `downloads/<fetch::file_name>` numbered when taken, a given one must be free; a
file the import refuses is deleted). **SSRF** (`fetch.rs`): only `http` / `https`, no credentials in the URL; each hop's host
is resolved here (10 s) and refused unless **every** address is public (`is_public`: v4 refuses 0/8, 10/8, 100.64/10, 127/8,
169.254/16, 172.16/12, 192.0.0/24, 192.0.2/24, 192.88.99/24, 192.168/16, 198.18/15, 198.51.100/24, 203.0.113/24, 224/4 and
up; v6 allows only 2000::/3 minus 2001::/23, 2001:db8::/32, 3fff::/20, and judges `::ffff:` mapped, NAT64 `64:ff9b::/96` and
6to4 `2002::/16` by their IPv4; `::/96`, ULA `fc00::/7`, link-local, multicast refused); ureq then connects through
`Pinned`, a resolver that answers that host with the vetted addresses only (no second lookup to rebind), with no proxy
whatever the environment says. Redirects are followed by hand (`join`), each hop checked again, at most 5; connect 15 s,
response 60 s, 60 s of silence (a reader thread, the cancel polled every 200 ms), the size cap on the announced length
and on the bytes, `.part` + no-clobber `place`. Tests: the classifier's ranges and edges, the URL rules, `join`,
`file_name`, and a loopback server (`Limits::permit` swapped) for redirects, a private hop, the cap, an existing file, an
encoded body, a cancel. Also refused: this machine's own addresses (`own_addresses`, `getifaddrs`; compared canonically, so
a mapped spelling too; not listed on Windows), and 168.63.129.16 / 100.100.100.200 by name. A host that does not resolve
and one that is not public get the same message (`not_public`), which never names the address. The body must be
`identity`: ureq asks for it, decodes gzip itself whatever a server sends (a crate feature, not per agent; the cap
counts the decoded bytes) and any other `Content-Encoding` is refused. The body's whole budget is 2 h; a stalled reader
thread lives until then, so at most four may exist (`READERS`, a fifth `import_url` is refused). Free space as for uploads.
It shares the **same** `Arc<Mutex<Project>>` the Tauri commands hold, so the agent edits the project the user has open.
**stdio** (`kerf-app --headless --stdio`, `app.md`; rmcp `transport-io`): `server::start_stdio` does what `start` does short
of a listener and a token (none is made or stored, the pipe is the trust boundary; no `CONTROL`, so `stop` is a no-op) and
`Stdio::serve` runs **one** `KerfMcp::over_stdio` on stdin / stdout. With no HTTP request it carries what one would say:
its session id `stdio-<uuid>` (stable for the process; `note_session` falls back to it, so ownership, `note_session_seen`
and `owner()` work as over HTTP) and the `--tools` selection (`KerfMcp::selection`, `Selection::from_list`). `session_exists`
answers true for that id (`STDIO_SESSION`), so it is never judged gone for want of a listener; its `Listener::lasting()`
never drops subscriptions for a quiet client (nothing expires a stdio session: it ends with the pipe). Progress, cancel and
the job relay ride rmcp's peer / `ct` as on HTTP.
**In process (the in-app agent, `app.md`).** The Agent panel's chat calls these same tools without a socket: `AppSession::serve` (`mcp/server.rs`) runs one `KerfMcp::over_stdio` on one end of a `tokio::io::duplex` pipe (no listener, no token: nothing outside the process can reach it) and `agent/tools.rs` talks to it with an rmcp client (`list_all_tools`, `call_tool`; dropping a call's future cancels the request). The session id is `app-agent-<uuid>` (`APP_AGENT_PREFIX`), so ownership works as over stdio, and `session_alive` answers true for such an id exactly while its `AppSession` lives (registered in `APP_AGENT_SESSIONS`, unregistered on drop), so a proposal the chat owned is judged orphaned once the conversation is reset and the next `lock_agent` releases it to the user. `get_info` reaches the in-process client too: its `initialize` result's `instructions` is the system prompt's tail (never a copy of `INSTRUCTIONS`), and the handshake counts as `LAST_AGENT_ACTIVITY` like any agent's, so the panel's "last call" is not evidence of an external agent. The in-app agent is not offered the task queue (`list_tasks`, `add_task`, `claim_next_task`, `complete_task`, `fail_task`, `resolve_task`, `remove_task`) nor `open_project`, `new_project` or `save_project_as` (`agent::tools::DENIED`); a test checks each of those names is a registered tool, so a rename fails there and not silently. Its tool list is `list_all_tools`, read when each run connects (every send starts a connection of its own, so it is read once per send, not once per conversation), shown to the model through the API's tool search with all but a few hot tools deferred; the list is sorted and its text fixed, so the request's cached prefix is the same bytes from one send to the next. Leaving a denied tool out of that list does not stop a call by name (the system prompt and the editing guide name them): the loop refuses any name it did not offer, and `McpTools::call` does too (`app.md`). `get_editing_guide`'s answer is given to this client with a leading note that the task queue and the open/new/save-as tools are not available.
**The app around the server is a `Shell`** (`shell.rs`): `KerfMcp.app` is `Shell::Gui(AppHandle)` or
`Shell::Headless`, whose inherent `emit` / `state` / `try_state` / `listen` / `unlisten` mirror Tauri's, so tools write
`self.app.emit(…)` and `self.app.state::<crate::AppState>()` either way (not `tauri::Emitter::emit(&app, …)` or
`use tauri::Manager`: `Shell` implements neither trait). Headless, events reach only in-process listeners, `try_state`
answers `AppState` and the recovery state (an `EditorContextState` is `None`: `get_editor_context` says `reported: false`),
`note_open` leaves the desktop's recent list alone, and the agent's edits land live (review off for that process only,
`--review` keeps it; `get_settings` reports the switch in force). The `lib.rs` / `settings.rs` / `recovery.rs` helpers the
server reaches take `&impl Host`. Patterns that matter if you edit
it: `#[tool_router]` on the impl + `#[tool_handler]` on `impl ServerHandler` — **no
`tool_router` field on the struct** (the macro would call `Self::tool_router()`).
That default is also the reason for the `router()` `OnceLock`: the generated
`call_tool` / `list_tools` / `get_tool` each *evaluate* the router expression, so
the sum of the routers rebuilds all ~140 routes — a schema lookup, a boxed handler
and a map insert apiece, ~250 µs of release-build work — on **every request**.
The routes are fixed at compile time, so it is built once and
`#[tool_handler(router = router())]` hands out a borrow.
`ServerInfo` is `#[non_exhaustive]`, so `get_info` builds it via `Default::default()`
then mutates fields — including `server_info` (`server_identity`), because that
default is filled from **rmcp's own** crate identity and left alone the server
introduces itself to every client as "rmcp". Most tools return `Result<String, McpError>` (**compact** JSON: `json()` no longer pretty-prints — indentation is a third of a timeline's weight), but the
five **visual** tools — `get_frame` (a single drill-in frame), `skim_asset` (a
contact-sheet montage of an asset + a text index of cell→timestamp, for finding good
parts), `preview_timeline` (the composited cut at a timeline time), `skim_timeline` (below) and
`preview_svg_overlay` (below) — return
`Result<CallToolResult, McpError>` built by the `image_result` helper (`png_result` for the
SVG sheet, a drawing JPEG would smear): a caption
`Content::text` plus a `Content::image(bare_base64, "image/jpeg")` block the LLM can
actually *see* (rmcp wants bare base64 + MIME, **not** a `data:` URL). `preview_timeline` stays the one-shot
still (`composite_timeline_frame`, the working cut, the exact time asked): the scrub cache and its windows
(`app.md`) are the GUI's, where frames come one after another from a dragged playhead.
**`skim_timeline`** is `skim_asset` for the cut: `columns`×`rows` moments over `[start, end)` of the working cut
(`Project::timeline_sheet_window`, the whole cut by default; same grid defaults and clamps, `sheet_grid`), each the
one-shot still `preview_timeline` draws from the preview's proxies at `cell_width`, drawn up to four at a time
(`engine::timeline_sheet_cancellable`: niced, `limit_args_shared` for non-proxy inputs, the first failure or the
request's cancel stops the rest) and tiled by one more small ffmpeg (`-f mjpeg` over the concatenated cells, `tile`).
A gap is the still's black canvas. The caption indexes cell → timeline time → the clips on screen bottom first
(`timeline_sheet_cells`: the still's own `still_layers`, so a transition's outgoing clip counts), or `no clip (gap)`.
`cell` (+ `max_width`, `region`) opens one cell as `preview_timeline` would, never rebuilding the sheet. A 4x4 sheet of
proxied footage is about a second. No Tauri command: the GUI has its filmstrips and the preview.
**`get_scopes`** measures instead of showing (`kerf_core::scopes`, `engine-cli.md`): the summary of the frame the
export writes at a time — per channel min / max / mean, pixels clipped at 0 and 1 counted over every pixel, the mean
chroma's hue and saturation, the densest vectorscope spots — so an agent checks exposure, clipping or a cast with no
image tokens; `grids` (waveform / parade / vectorscope / histogram, default 64 x 64 / 48, each `grid_size` field
optional) only when asked, `max_width` clamped to 3840. There is no
tool for the render bar (`get_render_bar`): how the GUI's preview plays a span is nothing an agent acts on.
**Look, then look closer**: `get_frame` and `preview_timeline` take an optional
`region` (a `Region` — fractions of the frame, normalized into it) that is
cropped out *before* the scale to `max_width`, and `skim_asset` takes a `cell`
that opens one sheet cell as a full frame (`contact_sheet_times` recomputes the
cell's moment, so the sheet is never rebuilt). A vision model spends the same
image tokens on whatever it is handed, so a quarter of the frame at 640 px
shows four times the detail of the whole frame at 640 px — and beats a larger
`max_width`, which costs more and still loses small text. A zoom reads the
**original** source rather than the 1280 proxy (`decode_preview_region` — the
proxy threw away the pixels being asked for), at `ZOOM_QUALITY` 2 instead of
the preview's 4, and never upscales: the composite (`timeline_frame_region`)
renders a canvas wide enough for the region alone to be `max_width`, capped at
the delivery frame, then crops. A full region is the byte-identical plain
decode. The caption echoes the region back after normalization so the model's
next crop is in the coordinates that were actually used. There is deliberately
no general image-ops tool — a crop for inspection is how a frame is presented,
not an edit. The `lock()`
helper sets `EditSource::Agent` per-op under the shared lock (the GUI's `project()`
helper sets `User` the same way); every **mutating** tool goes through the `edit()`
helper, which runs the op under the lock, **releases it**, and only then emits a
`project-changed` Tauri event so the webview re-fetches and the edit shows up
live in the GUI — that order matters, because the re-fetch the event triggers
takes the same lock. `set_speech_model` emits `speech-model-changed` instead,
which the webview listens for to re-read the transcription status: it reads that
once at launch, and `project-changed` would re-fetch the timeline, history and
task queue, none of which moved. `set_ripple_mode` is the same shape (it emits
`ripple-mode-changed`, not `project-changed`: a flag, not an edit). **Ripple over
MCP**: `get_ripple_mode` / `set_ripple_mode` read and write the project flag
(the latter flips the *user's* toolbar setting, so the core refuses it for an agent while
review is on — a call that wants one different answer passes `ripple` instead), `move_clips`
(`moves: [{clip_id, timeline_start, track_id?}]`, ids parsed by `clip_moves`) and
`remove_clips` (`clip_ids`, answering `{removed, ripple_active, rippled,
clips_shifted}` — `rippled` is *measured* (`Timeline::clips_moved_since`, the clips
standing elsewhere afterwards, matched by id), not the mode echoed back: ripple is an
attempt, skipped on a locked track and declined for a lane the shift would leave
overlapping) are the one-revision group edits, and the edits that follow the mode — `trim`, `set_speed`, `set_speed_ramp`, `remove`,
`remove_clips`, `add_clip_to_timeline`, `split_at`, `split_remove`, `generate_voiceover`'s and
`compose_music`'s placement — take an optional `ripple` that is `project.with_ripple(p.ripple, …)`
around the core call (omitted follows the project; `false` is the escape hatch); their
descriptions say plainly that the push can be skipped, and an add *inside* a clip leaves
the overlap.
`set_speed_ramp { clip_id, keys: [{time, speed, easing?}], link?, ripple? }` is `set_speed`'s body around `Project::set_speed_ramp`
(`with_links` over `with_ripple`; batchable): keys are clip-local *timeline* seconds, speeds `0.01..=100` magnitudes (direction stays the
clip's sign), empty `keys` clears (an error when there is no ramp), the core refuses more than 16 keys and two at one time. Its description
carries the slow-mo example; `set_speed` replaces a ramp; `get_timeline_state` shows `speed_ramp` on the clip.
The ops that decide their own layout (`ripple_delete`, `cut_clip_range`, `restore_source_range`,
`snap_to_beats`, `move_clip`, `move_clips`, `roll_edit`, `slip_clip`, `slide_clip`,
`reorder`, `duplicate_clips`, `split_all_tracks`, `lift_range`, `extract_range`, `ripple_delete_gap`) take none, which `ripple_is_an_optional_argument_on_exactly_the_edits_that_follow_the_mode`
pins against the generated schemas. **`restore_source_range { asset_id, from, to, track_id?, link? }`** is the inverse of `cut_clip_range`: the
same source times (or any part of the range from one end of the cut) put back where the cut took them, the cut's two halves one
clip again, the clips after it moved later, and a picture's detached sound and the linked clips after it with them
(`Project::restore_source_range`, `core-model.md`). **`track_id` is the track the cut was made on** (the clip given to
`cut_clip_range` is on it): everything after the cut on that track moves back, linked or not, while on the others only the linked
clips do, so without it every candidate track is tried: all the same → it goes through; two or more that work and differ (an unlinked clip after the cut) → refused and asks for it; some that fail → refused with the reason of one that does, the track named (`if the cut was made on A1: …`), since no refusal proves the cut was not made there; the tool
used to take the first track by order, and restored a cut made on the sound as if made on the picture. It is exact for a cut in
the middle of a clip; at a clip's **edge** it puts the range back on the clip and its linked partners of the same footage, so a
partner that was shorter there or trimmed inside the range grows by more than it had — the description says so and the answer lists
them in `edge_partners` (ids). A partner of other footage or out of step is refused, and a linked clip the cut swallowed, a sound
the sync lock shortened and a clip the cut left alone in its dissolved link group are not known: they are not grown and not re-linked. It refuses, changing nothing, what it cannot put
back: the range still shown, nothing beside it, reversed / retimed clips, animation the cut dropped keys of (the back of a larger cut: restore its front first), halves that
differ, a partner cut another way, a locked track, a clip it would land on. `link: false` puts back the named track's pieces alone.
Answers `{asset_id, from, to, seconds, closed, clips, edge_partners}` (`seconds` it plays for, `closed` when the cut is whole again).
Annotated like `cut_clip_range` (an edit, `Core`), `edit()`-staged for an agent, batchable in `apply_edits`, no `ripple` (`restore_source_range` in
`link_is_an_optional_argument_on_exactly_the_edits_that_carry_linked_clips`). **Linked A/V over MCP**: `detach_audio` / `reattach_audio` (`clip_id`; detach answers
`{clip, track_id, created_track}`), `detach_audio_clips` (`clip_ids`; one revision, answers
`{detached, skipped}` with a reason per skipped clip), `reattach_audio_clips` (`clip_ids`; one revision, all or
nothing, answers the pictures), and `set_volume` / `set_fade` / `set_clip_enabled` say a picture whose sound was
detached (`source_audio: false`) carries none — its linked audio clip is the one to edit, `extract_audio` (answers the same;
**no longer appends** an asset that is not on a video track — that is `add_asset_audio`),
`link_clips` / `unlink_clips` (`clip_ids`), and an optional
`link` on exactly the edits that carry linked clips (`link_is_an_optional_argument_on_exactly_the_edits_that_carry_linked_clips`
pins it against the generated schemas, the way `ripple` is pinned); `timeline_summary` gives each
track `linked_clips` / `detached_sound_clips`, and the server `instructions` carry one paragraph.
**Locked tracks hold over MCP**: the core refuses every layout edit on a locked track, the agent's
staged ones included, even for a lock the user set while the proposal was open — and the agent *sees*
that lock (`get_timeline_state` reads `working_timeline()`, which lays the live locks over the proposal).
An agent may lock but not unlock a track, nor remove a locked one (`core-project.md`). The `instructions`
and `set_track_locked`'s description say what a lock refuses and leaves, in the refusal's own words
(`the_server_instructions_say_what_a_locked_track_refuses`, `an_agent_session_is_refused_a_locked_track_and_cannot_unlock_it`);
`cut_clip`, `remove_silence`, `add_asset_audio` and `concatenate` say they use the first **unlocked** track,
and the `ripple` descriptions that a ripple never moves a locked track and placing on one is refused.
**Grading over MCP**: `set_grade` (`clip_id`, `curves?` `{master, red, green, blue: [{x, y}]}`, `wheels?`
`{shadows, midtones, highlights: {x, y, lightness}}`, `lut_path?` (`""` removes), `lut_intensity?`): omitted parts are
kept, the same `lut_path` without an intensity keeps the current one; a new LUT file is read and checked before the
lock is taken (`KerfMcp::lut_file`: `path_arg`, `require_local_input_path`, `validate_import_path`, `inspect_lut` — the one
check of a client's LUT, which `apply_edits` makes too); the clip comes back. The nested curves / wheels are MCP-only mirrors (`CurvesArg`, `WheelsArg`, …) with
`deny_unknown_fields`, so `mastre` is refused; the persisted model stays lenient.
**Blend modes over MCP**: `set_blend_mode` (`clip_id`, `mode`: `normal`, `multiply`, `screen`, `overlay`, `hard_light`, `add`,
`darken`, `lighten`, `difference`, `exclusion`; `BlendMode::parse` also takes `hard-light`, `linear dodge`, …, and an unknown name
is `invalid_params` listing the modes) is `Project::set_blend_mode` (a clip on an audio track is refused; batchable; a `Set` in the
`Clips` tool set). Its description says what each mode is for (screen a light leak shot on black, multiply a texture), that
opacity, mask, key, fades and dips still weigh the mix (a blended clip's fades are alpha fades, `engine-cli.md`), that letterbox
bars leave the lower tracks alone, and what it costs (several times a plain clip's work per frame while on screen; the GPU
preview leaves its frames to FFmpeg); the server `instructions` name it beside `set_mask`; the clip comes back with
`blend_mode` (absent at `normal`).
**Per-property animation over MCP**: `set_property_keyframes` (`clip_id`, `prop`, `keys:
[{time, value, easing?}]`; `[]` makes the number static again; the clip comes back) animates one number —
a transform number, a colour number, the clip's volume, a number of its mask (`mask_x` ... `mask_feather`; refused on a
clip with no mask, and `set_mask` with no shape clears them), the animated crop (`crop_zoom`, `crop_x`, `crop_y`) or the
stretch (`scale_x`, `scale_y`: the width or height alone, a factor that **multiplies** `scale`, (0, 10], 1 = none; keyed in
tracks of their own only, never by `set_keyframes`; the static value is `set_transform`'s `scale_x` / `scale_y`, see
`set_transform_at` below; `clear_keyframes` takes their keys with the transform's and says so) — independently of the rest,
`set_property_tracks` (`clip_id`, `tracks: [{prop, keys}]`) re-keys several numbers in one edit (the dope
sheet's gestures; a number twice or none at all is refused; each track is `PropertyTrackArg` with `keys` required and
`deny_unknown_fields`, since the model's `PropertyTrack` reads a misspelt `keys` as none and would make the number static), `copy_keyframes` (`from_clip_id`, `to_clip_id`,
`props?`, `offset?`) gives another clip the same
animation, and `set_keyframe_easing` takes an optional `prop`; the server `instructions` mention them.
**Motion presets over MCP** (`apply_motion_preset` + `list_motion_presets`; the pure op is kerf-core's `model/motion.rs`, `core-model.md`):
`apply_motion_preset { clip_ids, preset, mode?, at?, duration?, intensity? }` writes an entrance, exit or emphasis into
every clip as **one** revision (`Project::apply_motion_preset`: all or nothing, a clip named twice once, an audio-track
clip refuses the lot, a locked track does not; staged for an agent like any edit) and answers `{preset, mode, applied:
[{clip_id, start, end}]}` — the window each clip got, in seconds from its start, because a `duration` longer than the clip is
**clamped**, not refused (the model checks `end - start`). The description lists the 23 ids by kind (a test holds the list
and the kinds to `motion_presets()`) and says what the schema docs repeat: relative to the clip's own pose, `add` (default)
merges into the keys inside the window and keeps the outside, `replace` replaces those numbers' keys, `at` / `duration` /
`intensity` (0.25 to 2). `list_motion_presets` (read) is the catalogue as `motion_presets()` serves it (id, label, kind,
`default_duration` absent for `push_in` / `pull_out`, hint, numbers keyed): a separate tool, as `list_svg_presets` and
`list_text_animation_presets` are. Both are in the `keyframes` set (`hints.rs`; `apply_motion_preset` is `Set`:
applying a preset twice is a no-op), `apply_motion_preset` is batchable in `apply_edits`, and the `instructions` and the guide name it.
**Live behaviours over MCP** (`set_behaviors` + `bake_behaviors`; the pure model is kerf-core's `model/behavior.rs` and `project/behavior.rs`,
`core-model.md`): `set_behaviors { clip_ids, behaviors }` gives each clip the list as **its whole list** (replacing, `[]` clears; at most 8) in
one revision (`Project::set_behaviors`: all or nothing, a clip named twice once, an audio-track clip refuses the lot, a locked track does not;
staged for an agent like any edit) and answers `{clips: [{clip_id, behaviors}]}`. A behaviour is JSON tagged by `kind` — `sway {amount: degrees,
speed: Hz}`, `breathe {amount: fraction, speed: Hz}`, `spin {speed: turns/s, signed}`, `drift {speed: frames/s, signed, angle: degrees, 0 = right,
90 = down}`, `shake {amount: frame fraction, speed: Hz, seed}`, each with `phase` (seconds, default 0) — and a number past its limit
(`MAX_SWAY_DEGREES` 180, `MAX_BEHAVIOR_HZ` 30, `MAX_BREATHE` 0.9, `MAX_SPIN_TURNS` 10, `MAX_DRIFT` 5, `MAX_SHAKE` 0.25) refuses the call as
`invalid_params`; the **schema description of `behaviors` carries every one of those limits** (a test holds it to the core's constants), so a
model need not learn them from a refusal. The tool description says what an agent must know: behaviours **ride on top of the clip's pose and
keys** (a later `set_transform_at` / `add_keyframe` / motion preset writes the pose without them), only scale, position and rotation move, they
**export exactly** as a short expression (not keys, so length costs nothing), a split or range export carries the motion on, the GPU preview
**falls back to FFmpeg** for a clip with them, and the list replaces (read it first: `get_timeline_state` shows `behaviors` on a clip, being plain
serde of the clip). `bake_behaviors { clip_ids, fps? }` samples the combined motion into linear keys on the numbers they move at the frame grid
(default: the delivery's rate, else the footage's, else 30) and clears them, one revision, answering `{baked: [{clip_id, properties, keys, fps}]}`; a
clip with none, or one a bake would put past 1000 keys a number on (about 33 s at 30 fps), refuses the call with the core's "split the clip" message.
Both are in the `keyframes` set (`hints.rs`: `set_behaviors` is `Set`, a list replaced by itself is the same cut; `bake_behaviors` is `Edit`, which claims
no idempotence), both batch in `apply_edits` (so `set_behaviors` then `bake_behaviors` is one step), and the `instructions` (one clause) and the guide name them.
**The stretch over MCP**: `set_transform` and `set_transform_at` take optional `scale_x` / `scale_y` (the width / height alone,
factors that **multiply** `scale`, greater than 0 and at most 10, 1 = none, so 1 clears a stretch) and call
`Project::set_transform_patch` / `set_transform_at`, whose `TransformPatch::check_values` (`Transform::check_stretch`) refuses
0, a negative, past 10 and NaN as `invalid_params` before anything changes (the other numbers the call names are not set
either); both descriptions say what the stretch is, its range and that 1 clears it, and `apply_edits` takes the two fields as
the tools do (the same parameter structs; the GUI's *Reset stretch* is one `apply_edits` of `set_transform` at 1 and
`set_property_tracks` emptying both axes' tracks). Pinned by `set_transform_stretches_stages_clears_with_one_and_refuses_a_factor_out_of_range`
(`mcp/tests.rs`), `a_stretch_that_is_not_a_number_is_refused` (`clip_look.rs`) and
`the_stretch_batches_and_a_factor_out_of_range_refuses_the_batch_whole` (`batch.rs`). `set_transform_at` (`clip_id`, `time`,
any transform field, the stretch's included) poses a clip at a moment of it in one edit without the agent first working out
what is animated: a keyed number gets a key at `time` (bundle or own track, whichever drives it; a stretch axis in its own
track), the rest and the crop are static (`Clip::pose_transform`); it is what the Preview's handles write.
**Edit modes over MCP**: `roll_edit` (`clip_a`
the earlier clip, `clip_b`, `delta` seconds), `slip_clip` (`delta` in *source*
seconds, positive = later in its own footage) and `slide_clip` answer the
`EditOutcome` JSON (`applied` / `clamped` say how far a clamp let it go; a clamp to
nothing is `invalid_params` naming the limit), and `split_remove` (`side` is the
`SplitSide` enum in the schema, so a typo is rejected at the schema) answers the
surviving clip, `split_remove_clips { cuts: [{clip_id, at}], side, ripple? }` does it
to several clips as one revision (a picture and its sound; ids parsed by `clip_cuts`);
the server `instructions` mention them all. **Range edits over MCP** (`mcp/editing.rs`; core `project/range_ops.rs`, `core-model.md` *Range edits*):
`split_all_tracks { at, track_ids?, link? }` (Premiere's Add Edit to All Tracks) answers `{at, cuts: [{track_id, left, right}], skipped}`;
`lift_range { from, to, track_ids?, link? }` and `extract_range { .. }` (one `RangeEditParams`) answer `{from, to, removed, trimmed,
split, moved, closed, tracks, skipped, lock_trimmed}` (`from` / `to` are the range asked for; `skipped` the locked tracks holding a
clip the edit would have cut, or for an extract moved, when no track was named; `lock_trimmed` what the sync lock trimmed back,
`[{track_id, track, clip_id, seconds}]`; `split_all_tracks` adds `not_cut`, the targeted tracks' clips left whole because a half
would be a sliver); `ripple_delete_gap { track_id, at, link? }` answers `{track_id, from, to, moved, lock_trimmed}`. Each is
`self.edit(|p| Self::<tool>_op(p, params))` (batchable, one staged step or revision) around `with_links(p.link, …)` and **no
`with_ripple`**: they ignore the project's ripple mode (a lift that rippled would be an extract), so none takes `ripple` (the ripple
pin test lists them). `track_ids` omitted is **every unlocked track** (locked ones the time or range reaches are left alone and named
under `skipped`; a named track must exist and be unlocked, an empty list is refused by the core), parsed by `track_ids` (`track_ids[]`
in the error). The descriptions say what a model cannot see: which tracks by default, that **lift leaves the gap and extract closes
it**, that **text overlays, floating titles and markers do not move on an extract** (re-place them, caption last), what link does,
that a range which would leave a sliver (a remainder shorter than one frame) is refused with the nearest range that works and is
never changed (and a cut leaving one is not made), that `extract_range` does not trim a sound that only leads its picture into the
range but carries it like `ripple_delete_gap` — the sync lock trims back the LINKED sound of the neighbouring shot it lands on
(`lock_trimmed` says which) and refuses an unlinked clip or a picture, naming the lane — and
the refusals (`the_range_edit_tools_say_which_tracks_they_work_on_and_what_they_leave_behind`, `the_range_edits_stage_one_step_each_and_a_refusal_stages_nothing`).
The server `instructions` are untouched (their budget is near the cap); the guide carries one sentence. The server `instructions` carry the ripple
paragraph (check `get_ripple_mode` before trimming or removing). Because agent edits **stage**, "live in the GUI" now means the
proposal appears for review, not that the cut changes: the read tools
(`get_timeline_state`, `timeline_summary`, `preview_timeline`, `export`) go through
`working_timeline`, so the agent sees the cut it is building, and
`timeline_summary` carries `staged_changes` so it cannot mistake one for the other,
and a per-track `gaps` list — a hole between clips (or before the first one) is
black picture, which is the kind of defect an agent has to be *told* about since
it never watches the cut. `core_err` splits the caller's mistakes (a stale id, an
out-of-range value, a stale staged edit) out as `invalid_params`: reported as
`internal_error`, a mistyped uuid reads to a model as a broken server rather than
as something it can fix and retry. Sizes an agent picks out of a schema
description — `get_waveform`/`get_energy`/`get_waveform_range` buckets,
`get_frame`/`preview_timeline` widths — are clamped rather than trusted, the way `skim_asset` already clamps its
grid. `get_waveform_range` reads an asset's audio as signed min/max peaks per
channel over a **source-seconds** window (the cached peak pyramid, so the first call
per file decodes and every later window is a slice); it answers in *compact* JSON
(pretty-printing puts each of up to 16k numbers on its own line) and rejects a window
with `end <= start` as `invalid_params`, since the engine reads one as a row of
zeros and a model would take that for silence. `set_speech_model` is the write side of `transcription_status`
(`download_speech_model` only fills the cache; transcription uses whichever model
is *selected*, so downloading without selecting was a silent no-op) — it makes
both writes the GUI picker makes, though the picker itself only re-reads at
launch, so a model an agent selects shows there on the next start.
`sync_clips_by_audio { reference_clip_id, clip_id, force? }` moves a clip into sync with another by
their sound (inputs under `lock_agent`, decode + correlate without it, `apply_audio_sync` under it
again; `context.ct` cancels it, a slot wait goes out as a progress notification) and answers
`AudioSync` (offset, confidence, distinct — `null` for no rival peak —, reliable, inverted, applied);
`project-changed` only when it moved. Its description says only each clip's used source window is
compared. `export` and `export_variants` progress say `metering loudness` while a static normalization meters (see Background jobs). `export`'s `options.loudness_static` is in its description.
`set_delivery_format`'s `fit` takes `cover` (the default), `contain` or `blur` (the whole
picture over a blurred, enlarged copy of itself; a clip placed by its transform gets plain bars).
Its **`fps`** is the delivery frame rate (`Delivery::fps`, 1 to 240, `23.976` / `29.97` / `59.94` made the exact
`n * 1000 / 1001`; refused otherwise): every export, the playback and the stills default to it, and an
explicit `options.fps` wins. Without one an export takes the **first** clip with a picture's rate, which in
mixed footage (100, 24 and 29.97 fps) is arbitrary, so the tool, `export` and the server `instructions` all
say to set it. **Omitting `fps` keeps the project's current rate** (a reshape does not lose it; `next_delivery` is the pure rule), `0` clears it,
`fps` alone (no width / height) changes just the rate of the frame the project has (refused when there is none), and
a call with none of the three clears the frame, rate included. The answer carries `format` (with `fps`),
`export_fps` (`{fps, from}`: what an export would write, `from` = `delivery` / `footage`, absent with nothing to
follow) and the brief. `timeline_summary` shows the same: `delivery_format` reads `1080x1920 (cover, 50 fps)`
when the rate is stated, and `export_fps` is always there for a cut with a picture; `get_timeline_state` is the
timeline JSON, so `format.fps`. **`export` reports the frame it wrote**: `{output, width, height, fps, fps_source}`
(`kerf_core::exported_frame`, taken from the same snapshot the render reads; `fps_source` is `options` /
`delivery` / `footage`; an audio-only render has no picture and none of the four), and each `export_variants`
output has the `width` / `height` / `fps` / `fps_source` of that file (`variant_frame`: `for_delivery` keeps the project's
rate, `options.resolution` and `fit` are the variant's) beside `format`.
`stabilize_clip { clip_id, enabled?, strength?, zoom?, auto_zoom?, background? }` (a long tool, `Set` in the `clips` set) is
the edit first — what is not named keeps the clip's current value (a strength-only call keeps a fixed zoom; `auto_zoom: true`
goes back to automatic, not with `zoom`), and a setting equal to the clip's is no edit (no `edit()`, no proposal opened);
otherwise `Project::set_clip_stabilize` through `edit()`, so it stages and a bad number or a clip that cannot be steadied (a
still, a title, a clip of sound, 360) is an error on the call — then the analysis: `stabilize_inputs` under `lock_agent_as`
(the proposal's clip), `Project::analyze_stabilization` on the blocking pool with the lock released (stopped by the
request, `cancel_job`, the GUI's Stop through `begin_stabilize`, or a replaced project), the status read back; it answers
`{clip_id, stabilize, status}` (`enabled: false` answers at once with `off`, no analysis). `stabilization_status
{ clip_ids? }` (`Read`) is `stabilization_status_inputs` under the lock and `stabilization_statuses` off it: `off`,
`unsupported`, `basic` (deshake, no vid.stab), `missing`, `queued`, `analyzing`, `failed`, `ready`. `get_timeline_state` shows
the setting as the clip's `stabilize`. `export` answers `warnings` (one line per stabilized clip in the exported span that
exported as shot, `unsteady_clips` read with the lock released) when there are any, and `review_cut` has an `unstabilized`
check (`export`'s `review` leaves that one out).
`smart_crop` frames each shot for the delivery frame (the server `instructions`
pair it with `set_delivery_format`, since reshaping to 9:16 otherwise keeps
whatever was in the middle). `export_variants` is the one-call multi-format
delivery: `formats` are shape names (`9:16` / `1:1` / `4:5` / `16:9`, or
`WxH` — `Delivery::parse`), it runs the framing pass first unless
`smart_crop` is false (the one write it makes, `project-changed` only when a
clip actually changed), renders through `render_variants` with progress on
the client's token naming the file in flight (`rendering 3 together (9:16, 1:1, 16:9)` for a
single pass; `, rendering part 2 of 5` / `, encoding` after it when that file is rendered in parts, as the
plain `export`'s `rendering part 2 of 5, 3m to go` is), and reports each file with the
platforms it is `ready_for` and its non-tip issues — judged at *that* file's
frame and over the span of the export's `range` (`variant_output` →
`cut_summary_in(Some(frame), range)`), so the agent does not run
`platform_check` per variant afterwards. `single_pass` (default true) is `render_variants`'
`together`; the result says whether the run was one (`single_pass`, from `VariantsRun.together`), and a cancelled one removed
every file (`export cancelled; the N files rendering together were removed`). `generate_captions` / `clear_captions` caption the
cut; its `style` picks `lines` or `word_punch` and the `instructions` say to
prefer the latter for a vertical cut, since nothing in a tool list tells an
agent that the subtitle shape is not what social captions look like. They also
say to caption **last** and to re-run after any further
edit, because captions are placed in timeline time and a later trim moves the
words out from under them — which an agent has no way to infer from the tool
list.
`import_captions` is the same step for a `.srt` / `.vtt` / `.ass` / `.ssa` file: an absolute
`path` or inline `text` (exactly one), a `base` (`timeline`, or `source` with an
`asset_id` — `CaptionTimeBase::resolve`, shared with the GUI, refuses a contradiction
rather than preferring one half), the `generate_captions` look and an `offset`; it
reads and parses on the blocking pool *before* taking the lock, and returns the
`ImportSummary` rather than every overlay, and the `instructions` call it the caption
step (last, and it replaces the generated set).
`export_captions` writes the cut's captions (`.srt` / `.vtt`), `export_interchange` the cut as
OTIO or a CMX 3600 EDL and `export_markers` the markers as CSV or YouTube chapters — each
refuses to overwrite without `overwrite`, builds the file with the lock released and the last
two return `{path, report}`. `export`'s options take `embed_captions` / `caption_sidecars`.
`add_marker` / `update_marker` take `duration`, `comment` and `kind` (`comment` / `chapter`).
`generate_voiceover` narrates a script onto the `VO` track (optionally captioning the
cut in the same call), forwarding synthesis progress to the client's token and
re-emitting `voiceover-progress` so the GUI shows an agent's voiceover too; like an
import, the generated asset lands for the user at once, while its placement and
captions stage. `voiceover_status` is its read side.
**Animated SVG titles over MCP**: `add_svg_overlay { svg | preset + params, start, end?, x?, y?, width?, height?,
opacity?, name? }` (exactly one source: `svg_source` refuses both, neither, a preset without `params` and `params`
without a preset as `invalid_params`), `update_svg_overlay { overlay_id, name?, svg?, preset_params?, preset_kind?, start?,
end?, x?, y?, width?, height?, opacity? }` (`preset_kind` switches a preset title to another kind in **one edit** that
keeps its id, name, timing and draw order; a custom title refuses it, and `svg` is exclusive with it and `preset_params`),
`remove_svg_overlay { overlay_id }` and `list_svg_presets` (the catalogue:
`kind`, `label`, `params: [{name, required, default?}]`). The mutating three go through `edit()`, so they stage like
any agent edit; `Error::SvgOverlayNotFound` is `invalid_params` in `core_err`. **The document is read before the lock**:
the add and update tools are `async`, read the source on `blocking` (`SvgSource::check` / `SvgOverlayPatch::check`, up to
~1.7 s for a heavy document), and only then `edit()` runs `add_svg_overlay_parsed` / `update_svg_overlay_parsed` under the
lock. They answer `{overlay, warnings}` with
the overlay as an `SvgOverlaySummary` — **no source** (it can be 128 KiB, and a preset's is generated; `svg_bytes`
says how big), which `timeline_summary` lists the same way under `svg_overlays` (absent when none) — and
`warnings` are what the sanitiser or the SMIL reader dropped, so an agent that wrote CSS animations or
`animateMotion` is told rather than left with a title that does not move. **Writing one is a loop**: `validate_svg { svg }`
(read-only, no lock, on `blocking`) answers `{svg_bytes, warnings, natural_duration}` — the size of the sanitised
document, what would be dropped, and when the animation settles (null for a still or an endless loop) — and never echoes the
source; `preview_svg_overlay { overlay_id | svg, times? | count?, max_width? }` answers a **PNG contact sheet** from
`kerf_core::svg::raster::contact_sheet` plus a text index (cell → seconds after the title appears). `overlay_id` is
resolved under the lock from `working_timeline()` (so the proposal, staged edits included), together with the timeline's
`preset_frame()`, the lock is released, and only then is the document read and drawn (`svg_preview`, pure and unit-tested);
`svg` is a draft (its sanitiser warnings come back in the caption; its length is `SvgDoc::default_span`). `times` are seconds
after the title appears (an overlay's slice `offset` is added for the document clock; the labels in the image are that
clock, the caption says so), `count` (default 6, clamped to 1..=36) spreads cells from the first frame to the end; both
together, neither source or both sources are `invalid_params`, and a `times` list the sheet cannot hold is refused rather than
cut short. `max_width` is the width of **one cell** (default 480, 64..=960); a sheet over 16 Mpx in all
(`raster::MAX_SHEET_PIXELS`: 36 cells at 1920 px would be 100) is `invalid_params` telling to ask for smaller cells or fewer
moments. It shows the title alone over dark grey, not over
the footage — `preview_timeline` is for that. `get_timeline_state` returns the source, but one over 4 KiB
(`SVG_INLINE_LIMIT`; a title can be 128 KiB and a timeline holds 50) is replaced by a note with its size unless
`full_svg: true` (`elide_large_svg` edits the owned working copy, so nothing is lost and field order is unchanged).
The tool descriptions and the server `instructions` carry the
subset: SMIL only (`animate` / `set` / `animateTransform` / `animateColor`), times **relative to the overlay's start**,
a `viewBox` (or width and height) required, the viewBox = the delivery frame for full-frame artwork, what is
dropped (CSS animations, scripts, links and external images or fonts, `animateMotion`; the only image kept is an `<image>`
whose href is a `data:image/png|jpeg|gif|webp` URI) and the loop validate_svg → preview_svg_overlay → add_svg_overlay →
preview_timeline; tests pin the texts (including the order of that loop) and the schemas.
**Motion templates over MCP** (`mcp/templates.rs`, its own `tool_router_templates`; the model is `core-project.md` "Motion
templates"). A template is an animated SVG title kept in the user's library with named **controls** (`text` / `color` /
`number` / `font` / `image`, each aimed at element ids of the artwork). `list_templates` (read-only, no lock: `TemplateLibrary::list`
on `blocking`, `{templates, problems}`; the poster is not returned, an agent looks with `preview_svg_overlay`) and the library
writes `save_template { overlay_id, name, description?, controls? }`, `import_template { path }`, `export_template { template_id,
output_path, overwrite? }` and `delete_template { template_id }` are **not edits of the cut**: nothing stages or undoes, and the
tool emits `templates-changed` (not `project-changed`) so an open library grid can refresh. `save_template` reads the title
under `lock_agent_as` from `working_timeline()` (a staged title can be kept), releases it, and only then builds the file (fonts,
sanitiser, poster); `controls` are `TemplateControlArg`s (`deny_unknown_fields`, so a misspelt key is refused, not dropped).
**`apply_template { template_id, values?, image_files?, start, end?, x?, y?, width?, height?, opacity?, name? }`** and
**`set_template_values { overlay_id, values?, image_files? }`** are edits: the file is read and `prepare`d (splice + sanitiser, up to
~1.7 s) on `blocking` **before** the lock, and `edit()` then runs `apply_template_parsed` / `set_template_values_parsed`, so they
stage like any agent edit (`set_template_values` reads the title it splices from `working_timeline()` and the core refuses a
title that changed in between: "try again"). Both answer `SvgOverlayOutcome` — the title as an `SvgOverlaySummary`, whose new
`template` (`template_id`, `name`, `controls` without their targets, `values`) is how an agent learns the control ids to set,
and `warnings`; `timeline_summary` lists it the same way. (A template title's `svg` holds its text as glyph outlines, a
`<g data-kerf-text="">` with the text still inside it; `get_timeline_state` shows it in its text form (`svg::restore_text`,
before the 4 KiB elision, its description says so), and an agent sets the text through `set_template_values`.) `values` are strings by control id (partial; an unknown id is
`invalid_params`); an `image` control takes a picture **file** through `image_files` (control id → absolute path, at most 8,
`require_local_input_path` then `crate::template_image_data_url`: the file is opened, looked at through the handle and read at most
one byte past `template::MAX_IMAGE_BYTES` — 94 KiB, what fits in a title, the limit the engine judges by — and then
`template::image_data_url`), and a control in both maps is refused. `set_template_values` with no values (and no files) is the engine's
`InvalidArgument` ("no values to set"), not an adapter check.
`import_template` takes the import-path rules (`require_local_input_path`, then the `.kerftemplate` name check, and only then
`validate_import_path` on `blocking`); `export_template` is `export_srt`'s shape (`require_local_output_path`, the `.kerftemplate`
extension so no directory or other-extension guessing) and **everything that looks at the disk runs in one `blocking` step**
(`export_now`: `refuse_overwrite`, the refusal of a path inside the library directory — it canonicalises — and `check_outputs_now`,
then the write), the async worker doing none of it. **`delete_template`
is refused while `agent_review` is on** (a template is the user's own work and the delete cannot be undone), annotated destructive
like `export_template`; `save_template` and `apply_template` are annotated as edits, `set_template_values` / `import_template` as
idempotent sets. The instructions place the loop after the SVG one: author with `id`s → `validate_svg` → `add_svg_overlay` →
preview → `save_template` with `controls` → `apply_template`; tests pin that order and the schemas.
**Titles on tracks over MCP.** `add_title_clip { svg, start, duration?, track_id?, name? }` (Edit) and `update_title_clip {
clip_id, name?, svg? }` (Set) read the SVG on `blocking` before the lock and `edit()` runs `add_title_clip_parsed` /
`update_title_clip_parsed`; `apply_template` takes **`on_track: true`** (and `track_id?`) to put the template on a video track
instead (`apply_template_clip_parsed`; `end` becomes the duration; x / y / width / height / opacity are refused with it — the clip's
transform places it). These answer `TitleClipOutcome {title_clip: TitleClipSummary {id, track_id, name, start, end, source_in,
template?, svg_bytes}, warnings}`; `set_template_values` dispatches on the id (`set_title_values_parsed`) and answers the overlay or
the title clip; `save_template` and `preview_svg_overlay` take a title clip's id too. `timeline_summary` lists `title_clips`
(the clips are also counted in their tracks); `get_timeline_state` elides a large title clip's source like a floating one's. The
instructions say a title can be a clip on a track that takes a transition (a dip to white into an end card).
**A title's text over MCP** (`mcp/templates.rs`). **`set_title_text_box { title_id, element, width?, fit? }`** gives a `<text>`
of any title but a preset a box (`width` in the title's units, omitted to take it away; `fit` `wrap` | `shrink`; a box for a
text that cannot be an outline is an error saying why, and its description says new `svg` through `update_svg_overlay` /
`update_title_clip` draws text with its fonts again, which `svg::BOX_NOTE` in their warnings repeats) and
**`convert_title_text { title_id, to: "outlines" | "text" }`** draws its text as glyph outlines or with its fonts (a template
title cannot go back to text). Both take `title_text_inputs` and prepare on `blocking` before the lock, then `edit()` runs
`set_title_text_parsed`, answering the overlay or the title clip (`title_text_outcome`, which `set_template_values` shares);
both are idempotent sets. `svg_bytes` in `SvgOverlaySummary` / `TitleClipSummary` is the **text form's** size
(`text_form_bytes`, the source `get_timeline_state` shows), not the stored one with its paths; `validate_svg`'s is the sanitised
document's (an agent's own source is never outlined). The instructions name `set_title_text_box` for text of any length.
**`set_title_text_animation { title_id, element, preset?, delay?, duration?, curve?, animation? }`** animates a `<text>` (any title but a
preset): a `preset` id (`list_text_animation_presets`: rise, fade_in, typewriter, pop, blur_in, spin_in, drop_in, wiggle) or a whole
`animation` of the agent's own (`by`, `delay`, `duration`, `easing`, `range`, `wiggle`, `properties` in em, `curves`; every field
has a default), `delay` / `duration` overriding either's, neither taking the animation away; one that changes nothing or is out of
bounds, a text that cannot be an outline and a `preset` with an `animation` are errors saying why. **`curve`** is a curve preset id
(`list_text_animation_curves`: linear, ease_in, ease_out, ease_in_out, overshoot, spring) put on the x, y, scale and rotation the
animation changes (`TextAnimation::with_motion_curve`, via `resolve_animation`): it needs a `preset` or an `animation` and one that
moves, scales or turns something, else it is an error saying so; opacity and blur keep the curves the animation has (set those, or any
property's own, through `animation.curves`: `{kind: "spring", bounce}` or `{kind: "speed", out_speed, out_influence, in_speed,
in_influence}`). Same lock-free shape as the box
(`TitleTextInputs::text_animation` on `blocking`, then `edit()` → `set_title_text_parsed`, label `Set text animation`); the
`get_timeline_state` source shows it as `data-kerf-animate` on the `<text>`. **`list_text_animation_presets`** (read) returns
`[{id, name, description, animation}]`; **`list_text_animation_curves`** (read) returns `[{id, name, description, curve}]` (`curve`
`null` for linear). The instructions name the animation tool, its presets and its curves.
`import_asset` refuses a UNC / device-namespace `path` before any filesystem call (`require_local_input_path`), then a URL,
protocol, relative path or missing file (`validate_import_path`). It is the one write that does **not** stage — a file on disk is not
an edit to the user's cut, so imported media (and its background proxy) lands for
them immediately, reporting on the same `import-progress` event a lens-pair
stitch drives for the GUI. `export` takes rmcp's `RequestContext` beside its
`Parameters`: a render runs for minutes, so it forwards ffmpeg's progress to the
client's `progressToken` and passes `context.ct` as the cancel callback (both through `jobs::Run`; `background: true`
makes it a job instead). A failed or cancelled render removes only what *this run* wrote
(`kerf_core::discard_partial` against the `file_mtime` taken before — core does it, the tool repeats it so a cancel can
never leave debris), and the output is refused when it is a file the project still uses (`Project::check_output_path`:
a source, a proxy, the project itself). **A completed `export` / `export_variants` keeps the tick it backfilled**: the render
asks an asset stored without a time base for it when a blend fold could use it (`time_base_inputs` → the cached
`probe_time_bases`), and `crate::keep_time_bases` repeats that ask on the same timeline and assets with no lock held, then takes
`lock_agent_as` for the one `Project::apply_time_bases` (database only: no revision, nothing staged, no `project-changed`); a
failure of that write is logged (`warn`) and does not fail the export. **A completed `export` / `export_variants` says what
`review_cut` would have said** (`export_review`, answered as `review`): an agent that cut and exported without ever calling
`review_cut` (an eval run did, four hard audio cuts shipped each time) still hears of it and can fix and export again. The one
read added under the lock is `Project::review_analyses` of the timeline the export already read (`export_variants` also reads the
stabilization inputs there), so the review judges what is rendered; a review that cannot be set up is logged (`warn`) and left
out, never a refused export. The pure review runs after the render completed, with the lock released, so a cancelled or failed
export never pays for it, over the exported `range`. Measured in a debug build on 1500 clips and a 20 000-word transcript: 35 ms of
analysis reads under the lock, 58 ms for the review. Which checks run follows the file written (`export_checks`): no picture
checks (`flash_frame`, `black_gap`, `jump_cut`, `unstabilized`) for an audio container, no sound checks (`mid_word_cut`,
`hard_audio_cut`) for a silent file (`include_audio: false`, a gif), `stale_captions` only where the captions are burned in,
muxed in or written beside the file; `export` also leaves out `unstabilized` (its `warnings` says it), `export_variants` has no such
line and runs it, once for all the files (they share the options and differ in frame, not in editing). It is judged at the project's
frame rate, not an `options.fps` override (`review` takes no rate), and the descriptions say so. Only warnings count, never tips; one
entry per kind in order of first appearance, `{found: [{kind, count, first_time}], message}` (times in timeline seconds; no issue
list: `review_cut` has it, tips and each `fix` too, so the counts are not `review_cut`'s), a top-level key (beside `outputs` for
variants) that is absent when there is nothing to say, so a clean cut's answer is unchanged byte for byte. Absent therefore means the
checks that could run found nothing, not that none was skipped for want of analysis (`review_cut` says which; no key says it here, to
keep the answer identical), and the descriptions say that. A background job's result is the same answer. `export_capabilities` lists the
verified hardware encoders (it runs the probe); a `video_codec` from outside that list is the
caller's risk, and a `*_vaapi` one on a machine nothing has probed yet waits up to 10 s for the
probe to name the render node before the export starts (`vaapi_device_within`). Progress goes
through an unbounded channel to a spawned forwarder (`jobs::foreground`) because the render itself is
on the blocking pool and `notify_progress` is async; the forwarder drains the
channel even with no token, so a client that asked for no progress doesn't leave
ticks piling up.
**Music**: `get_music_structure { asset_id }` (compact: bpm, grid, bar starts, intro end,
phrases — no chroma; errors until analyzed, `music: null` without a pulse),
`plan_music_fit { clip_id, target? }` (read-only `MusicFit`) and `fit_music { clip_id,
target?, fade_out? }` (default `fade_out` true; answers `{fit: MusicFitReport, timeline}`;
decides its own layout, so it takes no `ripple`), `set_master_duck { depth_db? }` (the
speech gate; omitted = compressor), `stems_status` and `separate_stems { asset_id, clip_id? }`
(async, progress through the token like `generate_voiceover`, cancel via `context.ct`, the
GUI sees `stems-progress`; answers `StemsPlaced`), and `export`'s `options.loudness` preset. The server
`instructions` route music under a cut through analyze → fit_music → duck.
**Composed music**: `compose_music { score, track_id?, at?, align?, replace_clip_id?, ripple?, background? }` is
`generate_voiceover`'s shape: `score` is the core `MusicScore` itself (its schema, with the doc comments as
descriptions; a misspelled field in it, in a section, hit or `align` is an error — `deny_unknown_fields` there and on
the local `ComposeAlignParams` — and `seed` is bounded to 2^53 − 1 so it survives JSON), `track_id` / `replace_clip_id`
/ `align.track_id` are strings parsed with `parse_arg` (so a bad id names its argument), `align` is `{to:
cuts|markers, track_id?, max_tempo_change?}`. The request is checked, and the score fitted to the picture, **before
anything renders** — `compose_music_inputs` under `lock_agent_edit` and `with_ripple(p.ripple, …)` (a proposal
another session owns refuses here, not after a minute of rendering; an invalid score, a bad or locked track, a
replaced clip that is not composed music or is linked, or a placement that would land on another clip of the track
under the ripple in force is `invalid_params` naming the section / chord / lane) and it reads the **working timeline**
(staged cuts included). It then renders with the lock released (`synthesize_music` on `plan.score`, progress stages
`download_soundfont` / `waiting` / `render` to the client's token **and** re-emitted as the GUI's `music-progress`;
the GUI's `cancel_music` ends it too via `begin_music`, and so does a replaced project, `stop_or_replaced`) and
lands it with `place_music(&asset, plan.track_id, plan.at, plan.replace_clip_id)` — the request's own placement,
**as given** (a missing `at` means after what the track holds *when it is placed*) — under `lock_agent_edit` +
`with_ripple(ripple)`: the asset and its score-written analysis land at once, the placement stages, and a placement
that is refused (the cut changed while it rendered) stores neither. `track_id` is not `M`-only: any audio track.
`replace_clip_id` replaces the **whole bed** (every clip of its asset on the track becomes one clip). The answer
is `{asset, clip, score, align, replaced}` — `score` is the score **as rendered** (the aligned tempo and added hits),
`replaced` the ids of the clips that were replaced (`plan.replaces`; empty when a clip was added),
and the asset drops its own `music_score` copy (`list_assets` still shows it, which is how an agent finds the score
to edit before a `replace_clip_id` call). The ALIGN paragraph of the description is the rule of `plan_score_to_picture`
as it is: the dropout before a drop is always added, the riser only when the drop does not follow a build and starts at
least half a bar in (a test pins the words). `music_status` is its read side (SoundFont ready, bytes to fetch,
compositions in flight, the styles). `get_band_balance { asset_id? | clip_id? | range?, sections? }` is
`get_levels`' shape (read-only, resolve under `lock_agent_as`, decode with the lock released, `context.ct` and a
replaced project stop it): exactly one target is checked by the core (`invalid_params` otherwise), and the answer is the
core `BandBalance` (windows, `overall`, `windows_from`, `notes`). The description and the `score` / `align` schema docs carry everything a model needs to
write a score — styles, section kinds and what each does to the arrangement, chord names and roman numerals, the hit
kinds in **music** seconds, align's rules, recomposing — and a test pins that they do. The guide routes a music
request compose_music (align to the cuts) → fit_music → duck → get_levels / get_band_balance.
**Sound effects** (`mcp.rs`, answers shaped in `reads::sfx_*`; the core is `project/sfx.rs`, `core-project.md`): `list_sound_effects` (read-only; the
catalogue as `SfxPreset` rows plus a `hit` in words, the spec `defaults` and the `lanes` note), `add_sound_effects { effects:
[SfxPlacement], ripple? }`, `update_sound_effect { clip_id, kind, …spec, volume_db?, ripple? }` and `suggest_sound_effects { range?, density?,
categories?, kinds? }` (read-only; **the core's `SfxSuggestRequest` is its parameter struct**, so its schema and field docs come from
kerf-core). All four are in the `audio` set. **A placement is flat** — `{kind, at, duration_s?, pitch?, intensity?, tail?, reverse?, seed?, volume_db?,
track_id?}` — and `at` is where the effect's **hit** lands, not where its clip starts (a whoosh's peak, an impact's first transient, a riser's
end): the `effects` doc, the tool description and the guide all say so, and so does the `hit` text of `list_sound_effects`. An unknown field is an
error naming it (`SfxPlacement` has a hand-written `Deserialize` because `deny_unknown_fields` does not survive `flatten`; **`UpdateSoundEffectParams`
does the same** around `SfxSpec`, so `{"clip_id":…,"kind":…,"pitc":2}` is refused, not ignored). `update_sound_effect` takes the **whole** spec
(what it leaves out is back at its default, not at what the clip has; the answer of `add_sound_effects` and `list_assets`' `sound_effect` show the
current one) and keeps the clip's id, gain, fades, effects and the position of its **hit**. They are the `compose_music` shape without the job:
`sound_effects_inputs` / `update_sound_effect_inputs` run **before anything renders** under `lock_agent_edit` and `with_ripple(p.ripple, …)` (a bad
spec, time, gain, track, a clip in the way of a named track or a head that cannot land is `invalid_params` naming `effects[i] (kind)`; a proposal
another session owns refuses here), the render runs on the blocking pool with the lock released (`synthesize_sound_effects`, stopped by the
request's `ct` and by a replaced project, `stop_or_replaced`), and landing it is `KerfMcp::edit` (so `project-changed` is emitted after the lock is
released) around `place_sound_effects` / `apply_sound_effect_update` and `require_generation`. The assets land at once, the clips stage as **one**
revision (`Add sound effects`). Rendering takes milliseconds, so there is no `background` and no progress; `add_sound_effects_now` /
`update_sound_effect_now` take the cancel as a closure so a test can drive them without a request. The answer is `{clips: [{clip_id, asset_id,
track_id, track_name, kind, at, start, end, volume_db, spec}], assets: [{id, name, duration}]}` in the order asked (the lane is read from the
working timeline after placing, so `FX 2` shows where a riser went). It is built from core's `SfxPlaced` (`reads::sfx_answer`): `at` is the hit **core
read from the placed clip** — an impact asked for at 0 starts there and is heard at 0.004 — not the time asked for, and `assets` are the rows the clips
play **as stored**, so adding the same effect twice names one asset id that `list_assets` has, never the fresh copy a second render made; `update_sound_effect`
answers one such row (core's `SfxPlaced` too). `list_sound_effects` carries `max_pitch_semitones`, and the counts its texts state (`21 kinds`) are pinned to
`SfxKind::ALL` by tests. **There is no MCP tool that previews a sound**: auditioning is the GUI's `preview_sound_effect` (a model does not hear), on purpose. `suggest_sound_effects` answers `{density, count, suggestions: [{placement, source, reason, score}], next}` from the
working cut (`suggest_sound_effects_inputs` under `lock_agent_as`, the pure `suggest_sound_effects` with it released): each `placement` is an element
of `effects` as it stands, and a test feeds them back through `sound_effects_inputs`. Hints: `add_sound_effects` is `Edit` (not idempotent, no
download, so not `Generate`), `update_sound_effect` `Set`, the other two `Read`. The **`sound_design { density?, range? }`** prompt is suggest →
review → add → `get_levels` / `get_band_balance`, and the guide has a paragraph after the music one (`the_guide_and_the_prompt_route_a_sound_effect_request_…`
pins its order). `list_assets` shows an effect asset's `sound_effect` (the spec in the full view, the kind in the compact line).
`set_master_volume` / `set_master_limiter` / `set_master_true_peak` are staged edits like any other;
`get_levels` (`range?`, `loudnorm?`) measures the working timeline (the proposal) and takes
`context.ct` as its cancel, and the guide (`EDITING_GUIDE`, pinned by a
test) sends a social cut through it (-14 LUFS, true peak under -1 dBTP, fix with
the master tools or `loudnorm`). `set_master_limiter` names the ceiling the engine really
defaults to (a test ties its text to `MASTER_DEFAULT_CEILING_DB`) and says that a true peak still
over -1 dBTP with the limiter on is fixed by `set_master_true_peak` or a lower ceiling, not by
switching it on again.
`platform_check` (optional `range`, `{start, end}` timeline seconds: judge only the span an export of
that range would write, on the sliced cut) tells it whether the cut is publishable where it is going
(and the server `instructions` tell it to run that before reporting a cut
finished — an agent that assembles a four-minute Reel has done the work and lost
the audience), and `export_cover` writes a plain frame of the video as its cover.
**Thumbnails** (`mcp/thumbnails.rs`; core `model/thumbnail.rs`, `project/thumbnails.rs`, `thumbnail.rs`) are pictures
designed beside the cut that never appear in it: `Timeline.thumbnails`, each a frame (`time_secs`), a size (`youtube`,
`vertical`, `square`, `4:5`, `16:9` or `WxH`; a new one takes the delivery frame's shape), a focus point for the crop,
`graphics` (which of the video's own titles / captions the background keeps; default titles, no captions) and a stack of
layers — a headline (`text`: `svg::render_headline`, static, its viewBox boxed to the text), a library template with
values, custom SVG or a picture file — each fitted into a rect of the thumbnail and drawn at its settled moment unless `at`
says otherwise. `add_thumbnail` / `update_thumbnail` (the `layers` list is the whole new stack; `layer_id` keeps one, with
new placement or template `values`) / `remove_thumbnail` are staged edits (`edit()`), the files and templates read on the
blocking pool before the lock; one diffs as a single `thumbnails_changed` entry. `preview_thumbnail` (proxies,
`max_width`) answers the PNG; `export_thumbnail` writes `.png` / `.jpg` / `.webp` from the originals, every thumbnail
beside the path when no id is given, refusing to overwrite, `background` via `long_tool`. `suggest_thumbnail_frames`
(`count`, `range`) answers the scored frames as the caption's JSON and a numbered contact sheet. `timeline_summary` lists
the thumbnails without their sources.
`review_cut { range?, checks? }` is the other half of that step (the guide and `INSTRUCTIONS` name both): read-only,
`Project::review_inputs` under `lock_agent_as` on `blocking`, the pure `kerf_core::review::review` after the lock is
released (`core-render-plan.md`). `checks` are names (`flash_frame`, `mid_word_cut`, `hard_audio_cut`, `jump_cut`,
`stale_captions`, `black_gap`, `unstabilized`; omitted or empty = all, an unknown one `invalid_params` listing them); the answer is
compact `{issues: [{kind, severity, time, end?, clip_ids, message, fix}], counts_by_kind, checked, skipped: [{check,
reason}]}` — a check whose analysis is missing (no transcript, no silence analysis, captions from elsewhere) is
skipped with the reason and the `analyze_asset` step to run, never guessed. `export` and `export_variants` answer a summary of the
same review as `review` (see `export`).
`stage_edits` / `staged_diff` (the entries plus a rendered text summary) /
`apply_staged_edits` / `discard_staged_edits` drive it explicitly, and
`revision_diff` explains a past revision. The server `instructions` spell the flow
out, since an agent that does not know its edits are held back would report a cut
the user has not got.

**Transcript reads.** Words are most of a transcript (~1.4 MB for two hours), so `analyze_asset` and
`get_asset_metadata` answer a summary (`reads::AnalysisSummary`: counts, the head of the text and the speaker
labels; never the words or the lines). `get_transcript { asset_id, words?, speaker?, from?, to?, offset?,
limit? }` (`reads.rs`) pages the lines overlapping the source window, each with its `speaker`, at most `limit`
(default 100, ≤ 500) from `offset` with `total`, `speakers` and `next_offset` to page on; `words: true` (default
false) adds the words, estimated on the fly for a transcript cached before words were recorded.
`get_cut_transcript { range?, words?, speaker?, offset?, limit? }` (`reads.rs`) is the same read for the **cut**, the one
text-based editing works from: `Project::cut_transcript_inputs` (working timeline + cached transcripts, under the lock) then
`CutTranscriptInputs::read` (`Timeline::cut_transcript`, pure, lock released). Lines `{start, end, text, speaker, clip_id,
track_id, asset_id, source_start, source_end}` in timeline seconds, time-ordered, filtered to those overlapping `range`
(timeline seconds, `require_window`) and paged like `get_transcript` (`lines`, `total`, `next_offset`); `words: true` keeps
each word's timeline and source bounds (for `cut_clip_range` on the line's clip). `untranscribed` (omitted when empty) names
the audible assets with an audio stream that have no transcript yet, with their clip count, so the agent knows what to
`analyze_asset`. The `EDITING_GUIDE` names it as the read for cutting by words.
`speaker_ranges { asset_id, speaker?, join_gap?, offset?, limit? }` (gap clamped 0..10 s, default 0.75) is "cut to speaker": each
speaker's source-time ranges (by each word's label, not the line's majority; a window of `limit` ≤ 2000 per speaker, `total_ranges`
and `more` say what is left) and speaking time.
`find_filler_words { asset_id, fillers?, offset?, limit? }` (≤ 100 fillers) returns fillers by word bounds for
`cut_clip_range`, paged (`total`, `next_offset`; `limit` ≤ 1000). `search_transcripts { query, asset_ids?, speaker?, mode?,
offset?, limit? }` (`reads.rs`, also the `search_transcripts` command) is "where does anyone say X" over the whole library
(`transcript::search`, `engine-media.md`): hits in library order then time (`limit` 50, ≤ 500), each with word-exact source
`start`/`end`, `speaker`, `context` (match between « and »), `words_estimated` and `in_cut` (the working timeline's clips using
the range, timeline seconds, `partial` / `disabled`), plus `searched_assets` and `assets_without_transcript` (count + first ten
ids; an asset with no sound counts only when named). The cached analysis JSON is read under `lock_agent_as`
(`transcript_search_inputs`), parsed and matched on `blocking` with the lock released. `refine_transcript { asset_id, background? }` re-times words and labels speakers on a cached
transcript through `crate::run_refine`, the Tauri command's body: background lane, `analysis-progress`,
stopped by the request's cancellation or the GUI's analysis Stop (`begin_analysis`), refused if a newer
transcript landed meanwhile or the project was replaced (`require_generation`), `analysis-status` after
(not `project-changed`: only analysis moved). `sync_clips_by_audio` is a long tool the same way (`background`,
progress for a wait on the heavy-job slot, `stop_or_replaced`), and its move stages like any agent edit
(`lock_agent_edit`). `get_scopes` takes the request's cancellation and reads the working timeline (the
proposal); `set_grade` checks a new LUT path like an import (absolute, local, an existing regular file, no URL or
network share) before it reads it.

**Proxies and analysis steps.** `analyze_asset { asset_id, steps? }` runs only the named kinds
(`silence`, `scenes`, `loudness`, `rhythm`, `transcript`, `all`; aliases such as `tempo` / `transcription`
parse) and merges them into the cache; omitted, it runs what the user left on in Settings ›
Analysis, so an agent cannot fetch a speech model for someone who turned transcription off — naming
`transcript` overrides that. It shares `run_analysis` with the GUI command, so the bin's chips update
live for an agent's run too; the result is the cached analysis plus `analysis_status` and, for a partial
failure, `failed: [{step, reason}]` (a run where every step failed is an error; a step that fails does
not stop the others). `get_asset_metadata` adds `analysis_status` and `proxy`, and the file's `size_bytes` and `modified` (`AssetFileInfo::stat`
with the lock released; `null` when the file cannot be read). `proxy_status
{ asset_id? }` (one asset or all), `rebuild_proxy` and `delete_proxy` steer the preview cache — a proxy is
a cache, not an edit, so none of them stage. **`proxy_status` answers `{proxies, queue}`** (it was a bare array of the
statuses): `proxies` is what it was, `queue` the line the builds wait in, from `kerf_core::proxy::queue` over every asset (read
with the lock released, before the statuses, which touch the disk) and shaped for a model by `reads::QueueBrief`: `jobs` in run order,
each `{asset_id, name, state, position, fraction? (building only), eta_secs?}` — `position` 1 is the build under way, an `eta_secs`
counts the jobs before it, a paused queue has one only for the build under way — then `remaining` (the whole count), the total
`eta_secs?` (absent until Kerf has timed a build, and while paused with jobs waiting), `paused`, `waiting_on?` (the sentence
completes "waiting for ...": an export, analysis already running, another proxy) and `failed: [{asset_id, name, reason}]`. The core's
`rate`, `pipeline` and the source's size stay out; `jobs` and `failed` are cut to the first 20 (`QUEUE_LIST_LIMIT`), except the asset
asked about (`asset_id`), whose own job and failure are kept wherever they stand. **`rebuild_proxy { asset_id, next? }`**: `next:
true` is `proxy::build_next` (`proxy_queue::prioritize_proxy_now`) instead of a rebuild — the asset's proxy goes first in the queue,
a proxy that is ready is left alone, a build under way keeps going, a deleted or cancelled one is wanted again, the same refusals
(`invalid_params`: a file that needs none, proxies off) — and answers the status. That is the one way an agent steers the order;
**cancelling, pausing and resuming the queue are the user's** (their machine's budget) and have no tool, as `delete_proxy` is
the agent's only way to stop a build. A queued proxy goes before any analysis that is waiting for
the machine, and a `scenes` step and the `skim_asset` sheet read a ready proxy instead of the original (an
SDR YCbCr MP4 / MOV / Matroska source for scenes, any such container for the sheet; `core-project.md`); the zoomed `cell` is still
a full-detail frame of the original.
`analysis_status { asset_id? }` reads the per-kind state of one asset or all of them. The proxy and analysis
tools take the project as the agent (`lock_agent`: activity stamped, edits attributed). Asking
`analyze_asset` for nothing it can run — everything switched off and no `steps`, or only audio steps on
a file with no audio — is an invalid-params error, not an empty result.

**Strict arguments, hints and editor context.** The `call_tool` override refuses a call
naming a key its tool's `input_schema` does not list (`mcp/args.rs`) as invalid params
(-32602), naming the key and the accepted ones (or "it takes no arguments") — serde drops
an unknown key, so `trim { rippel: false }` used to trim with the project's mode and report
success. The accepted set follows `allOf` / `anyOf` / `oneOf` and local `$ref`s (a
`#[serde(flatten)]` struct or enum), and a schema with `additionalProperties` (a flattened
map) accepts anything. Only **top-level** keys are checked; keys inside a nested object
(`export`'s `options`, a `moves` entry) are still dropped by serde. schemars does not list
`#[serde(alias)]` names, so the check would refuse them: parameter structs take no alias
(`mcp_parameters_take_no_serde_alias` scans `mcp.rs` and the `mcp/` modules). Every tool has a `title` and the four hints from the table in
`mcp/hints.rs`, applied to the routes once in `router()`; `every_tool_is_titled_and_annotated`
fails on a tool missing from it (and on an entry naming no tool), so **a new tool needs a
row there** — whose last column is its tool set (below). Staged (or undoable) agent edits are not destructive; applying / discarding a
proposal, `resolve_task` / `remove_task`, undo / redo / `revert_to` (the live cut), the
exports (a file outside the project) and `delete_proxy` are. Reads and previews are
`readOnlyHint`, and `openWorldHint` marks the tools that may download a model.
`get_editor_context` returns what the webview last reported (`app.md`): playhead,
`selected_clip_ids`, `mark_in` / `mark_out`, `visible_range`, `focused_panel`,
`selected_asset_id`, with `age_secs` and `stale`; before any report (headless) it is
`{reported: false, stale: true, note}`. The `instructions` point "this clip" / "here" at it.

**Batches (`mcp/batch.rs`).** `apply_edits { ops: [{tool, args}], dry_run?, label? }` runs a plan of edits as **one**
revision (one staged step with review on) through `Project::batch` (`core-project.md`), all or nothing. `tool` must be in
`BATCHABLE` — the quick edits that change only the cut (the editing, linked, look, keyframe, mix, overlay and marker tools,
`set_delivery_format`, `fit_music`, `clear_captions`, `set_grade`); a long job, a file, an import, captions,
SVG titles, staging, history or settings is refused naming the op. Each op is checked before the lock like a call of its own
(`args::unknown_argument` against that tool's schema, at most 200 ops, `EditOp` itself `deny_unknown_fields`, `args` a map) and runs the
tool's **own body**: every batchable tool is `edit(|p| Self::<tool>_op(p, params))`, and the batch reads `args` into the
same parameter struct and calls the same `_op`, so `ripple` / `link` and every refusal are the tool's. A failing op is the
tool's error with `op K (tool): ` in front (same code). A string `"$K.path"` in `args` is replaced by that value of op K's
answer (an earlier op; keys or indices, digits only; `"$$…"` is a literal `$`, so a user's `$100` is sent as `$$100`; the bytes copied
this way add up to at most `MAX_REFERENCE_BYTES`, 1 MiB, per batch). A `label` is cut at `MAX_LABEL_CHARS` (200) characters. The tool is
`async` over `blocking()` and the batch is refused whole, rolled back, when the ops so far have held the project lock past
`AGENT_DEADLINE` (10 s, checked between ops: the staged steps each re-read the proposal, ~36 s for 100 cuts of a 4000-clip cut in a
debug build). **A `set_grade` op's LUT file is read before the lock** (`read_luts`, inside the tool's `blocking` step, before
`lock_agent_edit`): each distinct non-empty `lut_path` once, with `KerfMcp::lut_file` — the standalone `set_grade`'s own check, so the
workspace and local-file rules are the same and a batch reads no file `set_grade` could not — and every op naming it is rewritten to
the path as checked (resolved in the workspace). A file that fails refuses the whole batch before anything is staged, in
`set_grade`'s words after `op K (set_grade): ` (K the first op naming it). A `lut_path` written as a reference (`"$0.…"`) is refused by
`check` (it is read before any op runs); `"$$…"` is text. Under the lock the op stores the checked path and reads nothing (the model
keeps a LUT as `{path, intensity}`; the graph builders read the table off the lock), and `run_ops` refuses (internal error) a LUT
path not in the `Luts` that `read_luts` answered. The reading is not lock time (the deadline starts in `run_ops`), and a LUT's bytes
never enter an op or an answer, so they are not counted in `MAX_REFERENCE_BYTES`; each file is bounded by `color_lut`'s 32 MB cap.
A 200-op batch naming one file reads it once. The answer: `results` (each op's answer: one clip whole,
the clips inside a larger answer cut to id / asset / span by `compact`), `timeline_brief`, the `label` and `staged`, or for `dry_run` the `diff` (`diff_page` of
before → after) — a dry run keeps nothing and emits no `project-changed`. The GUI's `apply_edits` command (`commands/editing.rs`,
`app.md`) runs the same ops through `check` (with `MAX_USER_OPS`, 300, in place of the agent's 200), `read_luts` (with the GUI
`set_grade`'s check, `inspect_lut`) and `run_ops` (with `USER_DEADLINE`, 4 s), as the user: live, never staged, answering the timeline and `results` instead of `timeline_brief` / `staged`.

## The footage index (`mcp/shots.rs`)

Four tools over `kerf-core`'s footage index (`core-project.md` "Footage index"), all in the `core` tool set beside `skim_asset`
(the agent that looks writes down what it saw): `list_shots { asset_id, undescribed_only?, offset?, limit? }` (`limit` 100, <= 500;
`reads::page_of` / `paged`, the page's `items` renamed `shots`; `described` / `undescribed` / `scenes_analyzed` / `duration`
count the whole asset, and a `note` says scene detection has not run) — each shot is `{start, end, frame_time, described,
description?, tags?, written_at?}` in SOURCE seconds, the undescribed stretches being the work still to do;
`set_shot_notes { asset_id, notes: [{start, end, description, tags?}] }` (`ShotNoteInput`, `deny_unknown_fields`; one asset a
call, <= 200 notes, all or nothing, `tags` may be null; `Destroy`: a note overwrites what was there and nothing stages it; answers `written`, `trimmed`, `removed`, `total`, `undescribed`); `search_footage { query?,
asset_ids?, tags?, all_words?, offset?, limit? }` (`limit` 50, <= 500; `query` is optional so a search may be by tag alone;
`footage_search_inputs` under `lock_agent_as` on `blocking`, ranked with the lock released, so `in_cut` reads the agent's own
proposal like `search_transcripts` does); `clear_shot_notes { asset_id, range? }` (`Erase`: all of an asset's notes, or those
overlapping a SOURCE range; answers `removed`).
**None of it is an edit of the cut**: `set_shot_notes` and `clear_shot_notes` take `self.lock()` (no `lock_agent_edit`, so no
proposal opens, nothing stages, no revision) and tell the webview with their own event, **`shot-notes-changed`** (not
`project-changed`; `clear_shot_notes` only when something went), after the lock is released, so the Inspector's Shots section reads
again; a refused call emits nothing. The tool descriptions say so, and name each other's neighbours: `search_footage` ends "What is
SAID is search_transcripts", `search_transcripts` "What the footage SHOWS is search_footage" — transcript hits are not folded into
the footage search (different ranking, different paging). The prompt `index_footage { assets?, focus? }` is the workflow (list the
shots to describe, look with `skim_asset` / `get_frame` at each `frame_time`, write them in one call per asset, check with a
search); the guide and `INSTRUCTIONS` say to search the index before skimming footage again (`INSTRUCTIONS` has no room for more
than a clause: the workspace test needs it under the budget with a 64-character root). Tests:
`an_agent_describes_footage_and_finds_it_again_and_none_of_it_is_an_edit` (review on: nothing staged, no revision, the right event
and not `project-changed`, a refused call tells nothing, a search sees the proposal) and
`the_footage_index_tools_are_hinted_and_strict`.

## Prompts and tool sets (`mcp/prompts.rs`, `mcp/toolsets.rs`)

**Prompts.** `get_info` advertises `prompts`; `list_prompts` / `get_prompt` (written by hand, not rmcp's prompt macros)
serve `prompts::list` / `prompts::get`: `rough_cut_from_transcript { assets?, target_length?, brief? }`, `podcast_cleanup
{ asset?, loudness? }` (its voice chain is highpass, denoise, compressor, gate, in that order), `social_reel { platform, length?, aspect? }`, `music_bed { music?, style? }`, `sound_design { density?, range? }`, `deliver { output?,
platform? }` and `index_footage { assets?, focus? }` — the guide's workflows as a numbered step list in one user message (Claude Code offers them as
`/mcp__kerf__<name>`). Each step is the guide's own rule (staging, captions last, `get_ripple_mode` first, platform_check
and get_levels before done, export reads the proposal), not new behaviour. A prompt names its tools in **backticks** and only
tools: `every_tool_a_prompt_names_is_registered` renders each with only its required arguments and with all of them and
fails on a backticked name that is no tool (field names stay unquoted), on fewer than five tools, or on a long text. An
unknown prompt, an argument it does not take and a missing (or blank) required one are `invalid_params` naming what is
accepted.
**Tool sets.** Each `hints::TOOLS` row ends with the tool's one `ToolSet` — `core` (looking, cutting and arranging, volume /
fade / transition, review and history, jobs, the project's basics), `analysis`, `clips`, `keyframes`, `titles`, `audio`,
`music`, `delivery`, `tasks`, `project` — so a new tool's author edits one row; `every_tool_is_in_one_tool_set` pins that.
A client asks for some with **`?tools=core,titles` on the MCP URL** (`--tools core,titles` over stdio; repeated `tools` parameters add up, `%2C` reads as a
comma). It is read from each request's `http::request::Parts` (rmcp puts them in the `RequestContext` extensions), so it
needs no session state; no query, an empty one or `all` is every tool, which keeps existing setups as they were. `initialize`
refuses a name that is no set (`invalid_params` listing the sets), where the client is connecting; `list_tools` (overridden,
the `router()` borrow filtered, the cache hints of the generated one kept) shows the selected sets plus `ESSENTIALS`
(`get_editing_guide`, `timeline_summary`, `staged_diff`, `job_status`), and `get_editing_guide` appends a line naming the
sets listed and the ones left out (`Selection::note`). **A call to a tool outside the selection still runs**: the selection
trims the context a client loads, the bearer token is the permission, and the guide and the prompts name tools across sets,
so refusing would only stop an agent in a client that lets it call by name. `mcp_connection_info.tool_sets`
(`toolsets::catalogue`) feeds the chips in `McpConnect` that put the selection on the URL and in the snippets.

## Review, ownership and the live cut

Agent edits **stage** (`core-project.md`). The adapter's part:

- **Identity.** rmcp makes one `KerfMcp` per session, and `call_tool` stores the request's `Mcp-Session-Id` in it
  (`note_session`, read back by `owner()`; none for a client that keeps no session). `lock()` / `lock_agent_as` hand the
  project that id (`Project::declare_agent`), and **`edit()`** — every timeline edit — also calls
  `Project::ensure_agent_staging(owner)` first, which declares the session and refuses a proposal another session owns
  (`StagedEditOwnedByOther`, `invalid_params`); the edit itself then opens the session's proposal when review is on
  (lazily, in its own transaction — a failed edit leaves none behind). `staged_diff` / `StagedEdit` say only
  `owned_by_agent`, never the session id. `act()` is `edit()` without that step, for what
  is not an edit of the cut (tasks, apply / discard / undo of the proposal, history). The blocking-pool edits (voiceover
  placement, stems, smart crop, framings, caption import) take `lock_agent_edit`.
- **Review is the user's switch** (`agent_review`, default on, read at every agent lock from `settings::agent_review()`).
  With it on `apply_staged_edits` (`force` included), `apply_staged_subset` and `resolve_task` of a task with a proposal
  are refused by the core (`AgentReviewRequired`: "the user applies agent edits in Kerf"), and the adapter also refuses
  `undo` / `redo` / `revert_to` (`refuse_live_history`) — they would rewrite the user's live cut with nothing to review.
  `undo_staged_edit` (the last step of the proposal, up to 20), `discard_staged_edits` and `restore_discarded_edits` (the
  last discarded proposal, once) work on the agent's own proposal at any time. `get_settings` shows `agent_review`;
  `set_settings` cannot change it.
- **Review off: task work lands live.** `claim_next_task` opens a proposal only with review on; off, it just marks the task
  `working` and each edit is an ordinary revision attributed to the agent (undoable, `undo` allowed for the agent), so the
  tool text, `INSTRUCTIONS` and `EDITING_GUIDE` tell the agent there is no proposal to check or hand over. `complete_task`
  answers a task that is `done` (the GUI's "Applied") when nothing is held back and `ready` while review is on or a proposal
  of the task's, or the caller's, is still open; `fail_task` only settles it and the edits made stay on the cut (the
  description says so, so the agent undoes them or reports what is left); `resolve_task` stays the user's accept (an agent may
  call it with review off). `stage_edits` is kept as the explicit opt-in to hold a change back when review is off (its text
  says so; `apply_staged_edits` then lands it, or the user does). A proposal already open when the switch is turned off stays
  open, keeps taking the agent's edits and is never applied for it; `claim_next_task` is refused while it is open. No
  proposal means no session owner: two sessions each claim a different task (the claim is atomic) and edit the same live
  cut, the project lock serialising every edit, and the guide tells the agent to re-read after a pause.
- **A proposal outlives its session.** `note_session` records every session id that made a call (`server::note_session_seen`);
  `lock_agent` asks `Project::release_orphaned_staging` whether the proposal's owner is a session that was seen and is
  no longer on any listener (closed, expired, or gone with a restart — a new token ends them all), and clears the owner if
  so, so the agent that reconnected, or the next to edit, adopts its own old proposal with its steps instead of being told
  another agent owns it. An id never seen is treated as alive: ownership is let go of only on evidence. The stdio
  session is always alive (`the_stdio_session_is_never_judged_gone`), and any other `stdio-…` owner — an earlier stdio
  run's, persisted in the file — is gone, seen or not (`the_next_stdio_run_takes_over_the_proposal_an_earlier_one_left`).
  An in-app agent session (`app-agent-…`) is alive while its `AppSession` is registered and gone otherwise, seen or not (`a_new_conversation_takes_over_the_proposal_of_one_that_ended`). `note_session_seen` ignores `app-agent-` and `stdio-` ids: `session_alive` answers for them before the list is looked at, and a conversation a day would otherwise push external HTTP sessions out of its 64 places (`app_agent_and_stdio_sessions_do_not_crowd_the_seen_list`).
- **What the user alone does.** `discard_unsaved` on `open_project` / `new_project` is refused while review is on (the
  user confirms throwing unsaved work away, in Kerf's window); `save_project_as` will not replace an existing file while
  review is on, whatever `overwrite` says, and every export-family tool and Save As is held off Kerf's own settings and logs
  (`crate::check_output`, beside the project's sources and proxies); `set_ripple_mode` is refused (the `ripple` argument
  on an edit is the per-call way); `restore_discarded_edits` brings back only what an agent discarded, never what the
  user did; `remove_task` by a session that does not own the task's proposal leaves the task in the queue;
  `delete_template` is refused, since a template is theirs and a delete cannot be undone (Motion templates over MCP, above).
- **Results are summaries.** `apply_staged_edits`, `discard_staged_edits`, `undo`, `redo`, `revert_to`, `smart_crop`,
  `fit_music` and `snap_to_beats` answer `reads::timeline_brief` (durations, clip counts per track) instead of the whole
  timeline; `staged_diff` has the entries (each with an `id`, the key `apply_staged_subset` takes). The tools that
  set a track's switches answer `reads::track_brief` (the track without its clips, with a `clip_count`),
  `set_delivery_format` the format, the `export_fps` it gives and a `timeline_brief`, `remove_task` the id and how many tasks remain.

## Background jobs (`mcp/jobs.rs`)

`analyze_asset`, `export`, `export_variants`, `generate_voiceover`, `compose_music`, `separate_stems`, `download_speech_model`,
`import_asset`, `import_url`, `smart_crop`, `stabilize_clip`, `refine_transcript` and `sync_clips_by_audio` take `background: true` and answer `{job_id}` at once; `job_status`, `cancel_job` and
`list_jobs` read and stop them (or subscribe to `kerf://jobs/{job_id}`, below). Each is written once against `jobs::Run` (`cancelled()` + `progress(fraction, message)`):
a foreground call builds it from the request (`foreground`: the `ct` cancellation token and the `progressToken`, with a relay
task that keeps progress monotonic), a background one from its record in `Jobs` (bounded: 8 running, 48 records, a finished
job forgotten after an hour). `KerfMcp::long_tool` does the branching, so **argument validation stays in the tool body,
before it** — a bad path or id is an error on the call, not a job that fails later. The GUI's Stop reaches the agent's run
of the same job: `analyze_asset`, `refine_transcript` (the analysis Stop), `import_asset`, `download_speech_model`, `export_cover`, `generate_voiceover`,
`compose_music`, `separate_stems`, `smart_crop`, `stabilize_clip`, `export` and `export_variants` poll the `StopEpoch` the GUI's own button trips
(`Run::also_cancelled_by(begin_analysis() / begin_import() / begin_model_download() / begin_cover_export() /
begin_voiceover() / begin_music() / begin_stems() / begin_smart_crop() / begin_stabilize() / begin_export())`; a Stop pressed before a run began does not end
it, and a run begun after is not wiped by one), and the voiceover, music, stems, smart-crop and framing jobs also stop when the
project is replaced (`stop_or_replaced`). `analyze_asset` also forwards the GUI's `analysis-progress` events for its asset
to the client (`AnalysisProgressRelay`, through `Shell::listen`: Tauri's listener in the window, an in-process bus headless); `download_speech_model` emits `model-progress` like the GUI's own download.
Every job that resolves inputs under the lock notes `Project::generation()` and refuses to land its result in a project
opened since (`require_generation`) — a Save As does not count as one (`replace_with_saved_copy` keeps it). The reads
that decode (`get_waveform`, `get_waveform_range`, `get_energy`, `skim_asset`, `preview_timeline`, `skim_timeline`, `get_frame`) take the
request's cancellation token, so a dropped request kills its ffmpeg; `export_cover` reports `reading the cut` →
`rendering the cover frame` → `cover written` on the `progressToken`. **`export` and `export_variants` word every tick
from the engine's `ExportProgress`** (`export_message` / `variants_message`): the queue (`waiting for the preview
proxy`), `metering loudness` (a static loudness pass, with a real fraction), `starting ffmpeg and seeking the
footage` (nothing written yet — a range deep into a long recording), `rendering, … to go`, `finishing the file`;
`progress` is over the whole export and only moves forward (`export_variants` gives its smart-crop framing pass the
first tenth). `export` used to say `rendering` at 0.0 for all of those. **`export` answers `{output, report}`**
and `export_variants` adds a `report` to each entry of `outputs`: an `ExportReport` read back from the written file
(container, `video`, `audio`, size, duration, bit rates and — with sound — the file's own `loudness`, the `target`,
`true_peak_over_db` when a lossy encode left the true peak over the target's ceiling, `problem` when the measurement
failed or was stopped), in the same job and under the same cancel; both descriptions say so (`job_status`' `result`
carries it for a background job). `get_levels` is still the timeline mix.

## Live activity stream (`mcp/activity.rs`)

What an agent is told without polling: **resource-updated notifications** (MCP's own mechanism; logging
notifications are deprecated by SEP-2577 and not used). `get_info` advertises `resources` with `subscribe`;
`list_resources` / `list_resource_templates` / `read_resource` serve `kerf://project` (`project_brief`:
`generation`, the working timeline's `timeline_brief`, the proposal's `owned_by_agent` / `edits` / `stale`),
`kerf://tasks` (the first page of `list_tasks`), `kerf://jobs` (`list_jobs`) and `kerf://jobs/{job_id}`
(`job_status`) — the polling tools' answers, which stay (`resource_text`: the project read under its lock
as the session, the jobs with none). Subscribing: `resources/subscribe` / `unsubscribe` (legacy protocols;
an unknown URI is `resource_not_found`, and so is a job URI whose id is not `job-` and eight lowercase hex
digits or that the registry does not know; at most 64 per session), the notification riding the
session's standalone SSE stream (`GET /mcp`, behind the same bearer and origin checks: a stream without
the token is a 401), or at `2026-07-28` `subscriptions/listen` (`accepted_subscription_filter` keeps only
this server's URIs; `listen` sends through the subscription's sink until the request ends).
**Producers never wait**: one `tokio::sync::broadcast` channel (capacity 256) takes `Event::Job(id)` from
the `Jobs` registry (begin, every report, finish — published after its lock is released) and
`Event::Project(areas)` from `kerf_core::project_activity` (core-project.md): its listener runs under the
project lock and only wakes `pump_project` (started by `mcp::start`), which takes the marks 200 ms later and
publishes with no lock held; a listener set while marks are pending (the project opened at launch, before
`mcp::start`) is woken at once, or an area marked then would never be newly marked again. **Per session**,
`Listener` (a field of `KerfMcp`, so cloned into every handle) holds the subscribed URIs; the first
subscribe starts its task (and its channel receiver), which gathers what arrives in a 200 ms
window into a `Batch` (a job's ticks are one, areas OR together) and sends one notification per subscribed
resource it changed (`kerf://project` for timeline / proposal / assets / project areas, `kerf://tasks` for
tasks, `kerf://jobs` for any job, the job's own URI for it). A send that takes over 10 s or fails is given
up and the next batch tells everything; a reader that fell behind the channel (`Lagged`) is told every
resource it subscribed changed — so a slow client holds no backlog and blocks nothing upstream. The task
holds only a `Weak` of the listener and a token the listener cancels on drop: it ends with the session's
last `KerfMcp` handle (session closed, expired, or the listener restarted). **Liveness follows the client,
not our sends**: rmcp's idle expiry (5 min) counts any message the handler sends, so a task that kept
sending would keep a crashed client's session — and the proposal it owns (`release_orphaned_staging`) —
alive for ever. Every client request (`call_tool`, the `resources/*` requests, `ping`) `touch`es the
listener, and once the client has asked nothing for 5 minutes the task drops the subscriptions and stops
(at its next batch); rmcp then expires the session 5 minutes after the last send. The instructions say
so: a subscriber pings at least every five minutes, and reads a resource once right after subscribing,
since nothing before the subscription is replayed (also in `long_tool`'s `next` hint). `listen` gives up a
send after the same 10 s. Tests: `Batch` and the gather /
lag / end / quiet rules, the subscription cap and the job-id shape, the pump publishing a write made to an
area marked before it started (`activity.rs`), `a_resource_reads_what_its_polling_tool_answers` (`mcp.rs`), and `a_subscribed_session_hears_a_job_move_on_its_stream` (`server.rs`:
the real listener, middleware and session, over a socket).

## Small answers, paged reads (`mcp/reads.rs`)

`list_assets` pages (`offset` / `limit`, 100 by default, at most 500; `{total, offset, returned, next_offset, newest_imported_at, note?, assets}`, and
only the assets of the page are looked at on the disk) and lists each asset with `source_missing` (stat, outside the lock), `proxy` (`ProxyBrief`: state, fraction, ETA,
reason) and per-kind `analysis` states. A big library is the reason for three more things (`assets_page`, a pure function the tests drive with a
66-asset library): **a page is also cut at ~20,000 characters** (`ASSET_PAGE_CHARS`, always at least one asset, `next_offset` where it stopped, a
`note` saying so; proxies are looked up 16 assets at a time, so a short page does not pay for the ones left out). A whole entry is ~1 KB (every
stream the probe found, a music score without a bound), so a full page holds ~25 GoPro-style assets, not the 100 of `limit`.
**`fields: "compact"`** (default `full`, so no existing caller loses a field; a full page past 8,000 characters carries a `note` naming it) answers
`AssetLine`: `id`, `name`, `duration` (to the ms), `media` (`3840x2160@59.94`, `4000x3000 still`, `audio`, `data`), `imported_at`, `proxy` (the state
only), `analysis` (`all`, `none`, or the done kinds as `silence scenes`), and only when set `analysis_running`, `analysis_failed`, `music_score` (true;
the score is in the full entry and `get_asset_metadata`) and `source_missing` — ~200 characters, a quarter of the full entry. **`imported_after`**
(RFC 3339, strictly after) is how an agent finds what an import added: assets already carry `imported_at` (the column the list is ordered by, so no
migration), the list is already oldest-import-first, and `newest_imported_at` (the whole library's, whatever the filter) is the baseline to take
before importing and hand back afterwards; `total` and `offset` then count within the matches. A time that does not parse is `invalid_params`.
**Tags.** `Asset.tags` shows in both views (`full` as the model's `[{key?, value}]`, `compact` as text, `location: Cumbuco` / `jump`, absent when
none) and `tags: [TagFilter]` narrows `list_assets` (`AssetsQuery::tags`, checked up front so a bad term is `invalid_params`; applied after
`newest_imported_at` is taken, so `total` / `offset` count within the matches like `imported_after`). `list_tags` (read-only; the agent's view, so
its pending tags count) answers core's `TagSummary`. `edit_asset_tags { asset_ids, add?, remove?, remove_keys? }` is `edit()` around
`Project::edit_asset_tags` (annotated `Set`: idempotent; with review on the change is a staged `asset_tags:<id>` entry that `staged_diff` lists under
`asset_changes`, with it off it lands live; no revision either way) and answers `{assets: [{id, name, tags}]}`. `assemble_by_tag` takes core's
`AssembleByTag` as its parameters (schema and field docs come from `kerf-core`) and is the `add_title_clip` shape: `assemble_by_tag_inputs` +
`prepare` on the blocking pool as this session (titles drawn with the lock released), then `edit(apply_assemble_by_tag)`; one staged step, not
batchable. Tags are objects, not `"key: value"` strings, in every argument; `edit_asset_tags`' `add` / `remove` entries refuse a member other than `key` and `value` (`TagArg`, `deny_unknown_fields`: `{"keys":…}` is `invalid_params`, not a plain tag), while the model's `Tag` stays lenient for what is stored. A staged `asset_tags:<id>` entry carries `tag_edit` (the agent's edits composed), not the list they made.
`get_asset_metadata` and `analyze_asset` answer an `AnalysisSummary` (counts, totals,
the first ~600 characters of the transcript); `get_transcript` and `get_analysis_detail` page the lists (`offset` / `limit`,
`next_offset`, windows in source seconds; `get_transcript` also takes `speaker` and `words`: the lines carry their speaker label and the
timed words only on request, `speakers` lists the labels, and the summaries name the speakers but never carry words); `get_timeline_state` moves the *generated* captions into a `captions` window
(`captions_offset` / `captions_limit`; `full: true` for everything) and, past 200 clips, windows the clips too
(`clips_offset` / `clips_limit`, a `clips_window` object with `next_offset`); `staged_diff` and `revision_diff` answer the
diff's numbers and headline with `entries` paged (`offset` / `limit`, 100 by default); `history` and `list_tasks` take
`offset` / `limit` and answer `{total, next_offset, …}`; `missing_assets` lists the assets whose source file is gone (read-only:
relinking and removing media are the user's); `generate_captions` answers a count, the first few overlays and the first hundred ids.
`timeline_summary` carries `media_notes` (the media a cut uses whose proxy is not ready or whose file is gone) and
`clips_without_proxy` per track.

## Project and settings tools (`mcp/project_tools.rs`)

`project_info`, `save_project`, `save_project_as` (absolute `.kerf`, `overwrite`, reopen guarded by `change_count` and
`require_generation`; the swap keeps the generation, so jobs in flight still land), `open_project`, `new_project`
(all three record the open project for the recent list / "reopen last project", as the GUI does):
`new_project` starts an untitled project in a crash-recovery file like the window's New (`recovery::untitled`), and each swap `close()`s the project it replaced once the lock is released (an untitled one's recovery directory goes with it). Replacing a project that exists only in memory (or untitled) needs `discard_unsaved`, which review forbids (above); a swap emits
`project-replaced` (the page reloads like after its own open) and does what the GUI's open does (`restore_speech_model`,
`respawn_proxies`, scrub cache). `get_settings` / `set_settings` are an allow-list (`READABLE` / `WRITABLE`): auto_analysis,
cpu_percent, proxy_size, preview_source, time_display, plus `agent_review` read-only — never the theme, layout, workspaces,
shortcuts, token, address or review switch. `set_settings` emits `settings-changed` with the full `SettingsView` as its
payload, which the page applies.

## Tool index

Every tool, by purpose (a test pins that this list names each registered tool, and another that the README's tool lists and
`### The tools (N)` heading match the registered count, and that `site/data/tools.yaml` is exactly the registered set, which the
site prints and counts, with every tool its scripted hero names among them — keep prose free of numbers):

- **Project and library**: `project_info`, `save_project`, `save_project_as`, `open_project`, `new_project`, `list_assets`,
  `missing_assets`, `get_asset_metadata`, `import_asset`, `set_asset_projection`, `list_fonts`, `list_tags`, `edit_asset_tags`.
- **Analysis and proxies**: `analyze_asset`, `analysis_status`, `get_transcript`, `get_cut_transcript`, `speaker_ranges`, `find_filler_words`,
  `search_transcripts`, `refine_transcript`, `get_analysis_detail`,
  `transcription_status`, `download_speech_model`, `set_speech_model`, `proxy_status`, `rebuild_proxy`, `delete_proxy`,
  `get_music_structure`.
- **Looking and measuring**: `get_editing_guide`, `timeline_summary`, `get_timeline_state`, `get_editor_context`, `get_scopes`, `skim_asset`, `get_frame`, `preview_timeline`, `skim_timeline`,
  `get_waveform`, `get_waveform_range`, `get_energy`, `get_levels`, `get_band_balance`, `platform_check`, `review_cut`.
- **Footage index**: `list_shots`, `set_shot_notes`, `search_footage`, `clear_shot_notes`.
- **Editing the cut**: `cut_clip`, `add_clip_to_timeline`, `split_at`, `trim`, `reorder`, `move_clip`, `move_clips`,
  `ripple_delete`, `cut_clip_range`, `restore_source_range`, `roll_edit`, `slip_clip`, `slide_clip`, `split_remove`, `split_remove_clips`, `split_all_tracks`,
  `lift_range`, `extract_range`, `ripple_delete_gap`, `remove`,
  `remove_clips`, `duplicate_clips`, `concatenate`, `assemble_by_tag`, `remove_silence`, `snap_to_beats`, `sync_clips_by_audio`, `smart_crop`, `add_track`,
  `remove_track`, `get_ripple_mode`, `set_ripple_mode`, `apply_edits`.
- **Linked picture and sound**: `extract_audio`, `add_asset_audio`, `detach_audio`, `detach_audio_clips`, `reattach_audio`,
  `reattach_audio_clips`, `link_clips`, `unlink_clips`.
- **Clip look and sound**: `set_volume`, `set_fade`, `set_speed`, `set_speed_ramp`, `set_transform`, `set_transform_at`, `set_color`, `set_transition`,
  `set_grade`, `set_video_effects`, `set_audio_effects`, `set_mask`, `set_blend_mode`, `set_clip_enabled`, `stabilize_clip`,
  `stabilization_status`.
- **Keyframes and 360**: `set_keyframes`, `add_keyframe`, `set_keyframe_easing`, `set_property_keyframes`,
  `set_property_tracks`, `copy_keyframes`, `apply_motion_preset`, `list_motion_presets`, `set_behaviors`, `bake_behaviors`,
  `clear_keyframes`, `set_reframe`, `clear_reframe`, `set_reframe_keyframes`, `add_reframe_keyframe`.
- **Mix and music**: `set_track_volume`, `set_track_pan`, `set_track_duck`, `set_track_muted`, `set_track_solo`,
  `set_track_locked`, `set_master_volume`, `set_master_limiter`, `set_master_true_peak`, `set_master_duck`, `plan_music_fit`, `fit_music`,
  `compose_music`, `music_status`, `separate_stems`, `stems_status`.
- **Sound effects**: `list_sound_effects`, `suggest_sound_effects`, `add_sound_effects`, `update_sound_effect`.
- **Titles, captions, markers, frame**: `add_overlay`, `update_overlay`, `remove_overlay`, `set_overlay_keyframes`,
  `add_svg_overlay`, `update_svg_overlay`, `remove_svg_overlay`, `add_title_clip`, `update_title_clip`, `list_svg_presets`, `validate_svg`, `preview_svg_overlay`,
  `preview_svg_preset`, `list_templates`, `save_template`, `apply_template`, `set_template_values`, `set_title_text_box`,
  `set_title_text_animation`, `list_text_animation_presets`, `list_text_animation_curves`, `convert_title_text`, `import_template`,
  `export_template`, `delete_template`, `generate_captions`, `import_captions`, `clear_captions`, `export_srt`, `export_captions`, `add_marker`,
  `update_marker`, `remove_marker`, `set_delivery_format`. **`add_overlay` / `update_overlay` take lines**: a line break (`\n`, `\r\n`, U+2028 / U+2029) in
  `text` makes a title of several centred lines (up to 8, a blank line in the middle holding its place), drawn identically by the export, the still, the
  GPU preview and the page (`model/title_lines.rs`); a title with a box (`bg`) is one line, so an edit that leaves a box and a second line (or more than 8
  lines) is refused with the engine's reason (`check_lines`), and `update_overlay` with `bg` on a multi-line title is refused the same way. The tool
  descriptions say so.
- **Voiceover**: `generate_voiceover`, `voiceover_status`.
- **Delivery**: `export`, `export_variants`, `export_cover`, `export_capabilities`, `export_interchange`, `export_markers`.
- **Thumbnails**: `add_thumbnail`, `update_thumbnail`, `remove_thumbnail`, `preview_thumbnail`, `export_thumbnail`,
  `suggest_thumbnail_frames`.
- **Review and history**: `stage_edits`, `staged_diff`, `apply_staged_edits`, `apply_staged_subset`, `discard_staged_edits`,
  `undo_staged_edit`, `restore_discarded_edits`, `history`, `revision_diff`, `undo`, `redo`, `revert_to`.
- **Task queue**: `list_tasks`, `add_task`, `claim_next_task`, `complete_task`, `fail_task`, `resolve_task`, `remove_task`.
- **Background jobs**: `job_status`, `cancel_job`, `list_jobs`.
- **Settings**: `get_settings`, `set_settings`.
- **Workspace files** (headless with `--workspace` only): `list_files`, `file_url`, `import_url`.

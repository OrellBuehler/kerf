//! `apply_edits`: several timeline edits as one revision (or one staged step), all or nothing.
//!
//! Each op names a quick, pure edit tool and takes exactly that tool's arguments — the same
//! parameter struct, the same strict refusal of a key its schema does not list, the same body
//! (`*_op`), so `ripple` and `link` mean what they mean on the tool. The ops run in order inside
//! [`Project::batch`]; a string `"$2.right.id"` in an op's arguments is op 2's answer at that path.
//!
//! The GUI's `apply_edits` command (`commands::editing`) runs the same ops through [`check`],
//! [`read_luts`] and [`run_ops`], as the user: they land live as one revision, never staged.
//!
//! A `set_grade` op may name a LUT file: [`read_luts`] reads and checks each file once, before the
//! project is locked, with the check the caller's own `set_grade` makes; under the lock the op stores
//! the checked path and reads nothing, and [`run_ops`] sets no LUT path that was not read that way.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kerf_core::{Batch, Project};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::JsonObject;
use rmcp::{schemars, tool, tool_router, ErrorData as McpError};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{args, blocking, core_err, json, lock_agent_edit, parse_arg, reads, router, KerfMcp};

/// The most ops one agent call runs.
const MAX_OPS: usize = 200;

/// The most ops the GUI runs as one revision. A user's own edit can outnumber an agent's plan (a search
/// that cuts every one of 300 "um"s), and each op is a whole edit under the project lock.
pub(crate) const MAX_USER_OPS: usize = 300;

/// How long the GUI's batch may hold the project lock, checked between ops: past it the batch is refused whole and
/// rolled back, whatever the size of the cut (the cap on ops is no bound on a cut of thousands of clips).
pub(crate) const USER_DEADLINE: Duration = Duration::from_secs(4);

/// How long an agent's batch may hold the project lock, checked between ops. Its staged steps each re-read the proposal, so
/// 200 edits of a cut of thousands of clips can take as long as that; past it the batch is refused whole.
const AGENT_DEADLINE: Duration = Duration::from_secs(10);

/// The most bytes of earlier answers one batch may copy into later ops through `"$K.path"`. A LUT file's bytes are not
/// among them: [`read_luts`] reads the file before the lock and only its path goes into an op or an answer.
const MAX_REFERENCE_BYTES: usize = 1 << 20;

/// The longest name a batch's revision keeps, in characters; longer is cut short with `…`.
const MAX_LABEL_CHARS: usize = 200;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ApplyEditsParams {
    /// The edits, run in order. Each is `{tool, args}`: `tool` one of the edit tools listed under it,
    /// `args` exactly the arguments that tool takes (its `ripple` / `link` included).
    /// A string of the form `"$K.path"` anywhere in `args` is replaced by the value at `path` in op
    /// K's answer (K counts from 0 and must be an earlier op; path segments are object keys or array
    /// indices): `"$0.right.id"` is the right half of a split_at at op 0, `"$1.0.id"` the first clip a
    /// move_clips at op 1 returned. Write `"$$…"` for a literal string starting with `$`. A set_grade
    /// lut_path is read before the ops run, so it is written out, never a reference.
    pub ops: Vec<EditOp>,
    /// Run the edits and report what they would change (the per-op answers, the timeline after and
    /// a diff against the cut now), keeping nothing. Default false.
    pub dry_run: Option<bool>,
    /// The name of the one revision or staged step the edits make (history, staged_diff). Omitted,
    /// it is the edit's own label for one op, else a count and the kinds of edit.
    pub label: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditOp {
    /// The edit tool to run, one of: cut_clip, add_clip_to_timeline, split_at, trim, reorder, move_clip,
    /// move_clips, ripple_delete, cut_clip_range, restore_source_range, roll_edit, slip_clip, slide_clip, split_remove,
    /// split_remove_clips, split_all_tracks, lift_range, extract_range, ripple_delete_gap, remove, remove_clips, duplicate_clips, concatenate, remove_silence, snap_to_beats,
    /// add_track, remove_track, extract_audio, add_asset_audio, detach_audio, detach_audio_clips,
    /// reattach_audio, reattach_audio_clips, link_clips, unlink_clips, set_volume, set_fade, set_speed,
    /// set_speed_ramp, set_transform, set_transform_at, set_color, set_grade, set_transition,
    /// set_video_effects, set_audio_effects, set_mask, set_blend_mode, set_clip_enabled, set_keyframes, add_keyframe,
    /// set_keyframe_easing, set_property_keyframes, set_property_tracks, copy_keyframes, apply_motion_preset,
    /// set_behaviors, bake_behaviors, clear_keyframes,
    /// set_reframe, clear_reframe, set_reframe_keyframes, add_reframe_keyframe, set_track_volume,
    /// set_track_pan, set_track_duck, set_track_muted, set_track_solo, set_track_locked, set_master_volume,
    /// set_master_limiter, set_master_true_peak, set_master_duck, fit_music, add_overlay, update_overlay,
    /// remove_overlay, set_overlay_keyframes, remove_svg_overlay, clear_captions, add_marker, update_marker,
    /// remove_marker, set_delivery_format.
    pub tool: String,
    /// Its arguments, as the tool takes them on its own.
    #[serde(default)]
    pub args: JsonObject,
}

/// clear_captions takes no arguments.
#[derive(serde::Deserialize)]
struct NoArgs {}

/// The edit tools an op may name, each with the body the tool itself runs. Only quick edits that
/// change the cut and nothing else: no long or blocking job, no file, no library, settings, staging
/// or history.
macro_rules! batchable {
    ($($tool:ident => $op:expr),* $(,)?) => {
        pub(super) const BATCHABLE: &[&str] = &[$(stringify!($tool)),*];

        fn dispatch(project: &Project, tool: &str, args: JsonObject) -> Option<Result<String, McpError>> {
            match tool {
                $(stringify!($tool) => Some(op(project, args, $op)),)*
                _ => None,
            }
        }
    };
}

batchable! {
    cut_clip => KerfMcp::cut_clip_op,
    add_clip_to_timeline => KerfMcp::add_clip_to_timeline_op,
    split_at => KerfMcp::split_at_op,
    trim => KerfMcp::trim_op,
    reorder => KerfMcp::reorder_op,
    move_clip => KerfMcp::move_clip_op,
    move_clips => KerfMcp::move_clips_op,
    ripple_delete => KerfMcp::ripple_delete_op,
    cut_clip_range => KerfMcp::cut_clip_range_op,
    restore_source_range => KerfMcp::restore_source_range_op,
    roll_edit => KerfMcp::roll_edit_op,
    slip_clip => KerfMcp::slip_clip_op,
    slide_clip => KerfMcp::slide_clip_op,
    split_remove => KerfMcp::split_remove_op,
    split_remove_clips => KerfMcp::split_remove_clips_op,
    split_all_tracks => KerfMcp::split_all_tracks_op,
    lift_range => KerfMcp::lift_range_op,
    extract_range => KerfMcp::extract_range_op,
    ripple_delete_gap => KerfMcp::ripple_delete_gap_op,
    remove => KerfMcp::remove_op,
    remove_clips => KerfMcp::remove_clips_op,
    duplicate_clips => KerfMcp::duplicate_clips_op,
    concatenate => KerfMcp::concatenate_op,
    remove_silence => KerfMcp::remove_silence_op,
    snap_to_beats => KerfMcp::snap_to_beats_op,
    add_track => KerfMcp::add_track_op,
    remove_track => KerfMcp::remove_track_op,
    extract_audio => KerfMcp::extract_audio_op,
    add_asset_audio => KerfMcp::add_asset_audio_op,
    detach_audio => KerfMcp::detach_audio_op,
    detach_audio_clips => KerfMcp::detach_audio_clips_op,
    reattach_audio => KerfMcp::reattach_audio_op,
    reattach_audio_clips => KerfMcp::reattach_audio_clips_op,
    link_clips => KerfMcp::link_clips_op,
    unlink_clips => KerfMcp::unlink_clips_op,
    set_volume => KerfMcp::set_volume_op,
    set_fade => KerfMcp::set_fade_op,
    set_speed => KerfMcp::set_speed_op,
    set_speed_ramp => KerfMcp::set_speed_ramp_op,
    set_transform => KerfMcp::set_transform_op,
    set_transform_at => KerfMcp::set_transform_at_op,
    set_color => KerfMcp::set_color_op,
    set_grade => set_grade,
    set_transition => KerfMcp::set_transition_op,
    set_video_effects => KerfMcp::set_video_effects_op,
    set_audio_effects => KerfMcp::set_audio_effects_op,
    set_mask => KerfMcp::set_mask_op,
    set_blend_mode => KerfMcp::set_blend_mode_op,
    set_clip_enabled => KerfMcp::set_clip_enabled_op,
    set_keyframes => KerfMcp::set_keyframes_op,
    add_keyframe => KerfMcp::add_keyframe_op,
    set_keyframe_easing => KerfMcp::set_keyframe_easing_op,
    set_property_keyframes => KerfMcp::set_property_keyframes_op,
    set_property_tracks => KerfMcp::set_property_tracks_op,
    copy_keyframes => KerfMcp::copy_keyframes_op,
    apply_motion_preset => KerfMcp::apply_motion_preset_op,
    set_behaviors => KerfMcp::set_behaviors_op,
    bake_behaviors => KerfMcp::bake_behaviors_op,
    clear_keyframes => KerfMcp::clear_keyframes_op,
    set_reframe => KerfMcp::set_reframe_op,
    clear_reframe => KerfMcp::clear_reframe_op,
    set_reframe_keyframes => KerfMcp::set_reframe_keyframes_op,
    add_reframe_keyframe => KerfMcp::add_reframe_keyframe_op,
    set_track_volume => KerfMcp::set_track_volume_op,
    set_track_pan => KerfMcp::set_track_pan_op,
    set_track_duck => KerfMcp::set_track_duck_op,
    set_track_muted => KerfMcp::set_track_muted_op,
    set_track_solo => KerfMcp::set_track_solo_op,
    set_track_locked => KerfMcp::set_track_locked_op,
    set_master_volume => KerfMcp::set_master_volume_op,
    set_master_limiter => KerfMcp::set_master_limiter_op,
    set_master_true_peak => KerfMcp::set_master_true_peak_op,
    set_master_duck => KerfMcp::set_master_duck_op,
    fit_music => KerfMcp::fit_music_op,
    add_overlay => KerfMcp::add_overlay_op,
    update_overlay => KerfMcp::update_overlay_op,
    remove_overlay => KerfMcp::remove_overlay_op,
    set_overlay_keyframes => KerfMcp::set_overlay_keyframes_op,
    remove_svg_overlay => KerfMcp::remove_svg_overlay_op,
    clear_captions => |project: &Project, _: NoArgs| KerfMcp::clear_captions_op(project),
    add_marker => KerfMcp::add_marker_op,
    update_marker => KerfMcp::update_marker_op,
    remove_marker => KerfMcp::remove_marker_op,
    set_delivery_format => KerfMcp::set_delivery_format_op,
}

/// Run one op's body on its arguments, read into the tool's own parameter struct.
fn op<P: DeserializeOwned>(
    project: &Project,
    args: JsonObject,
    body: impl FnOnce(&Project, P) -> Result<String, McpError>,
) -> Result<String, McpError> {
    let params = serde_json::from_value(Value::Object(args))
        .map_err(|e| McpError::invalid_params(format!("failed to deserialize parameters: {e}"), None))?;
    body(project, params)
}

/// set_grade as the tool runs it under its lock. Its LUT file, if it names one, was read and checked before the batch
/// took the project ([`read_luts`], held to that by [`run_ops`]): this stores the checked path and reads nothing.
fn set_grade(project: &Project, p: super::GradeParams) -> Result<String, McpError> {
    let clip_id = parse_arg("clip_id", &p.clip_id)?;
    KerfMcp::set_grade_op(project, clip_id, p)
}

#[tool_router(router = tool_router_batch, vis = "pub(super)")]
impl KerfMcp {
    #[tool(
        description = "Run several timeline edits as ONE edit — one revision (one undo step), or one staged step while \
                       your edits are held for review — all or nothing: if op K fails nothing is applied and the error \
                       names op K, its tool and why. Each op is {tool, args}: a quick edit tool (the list is in `ops`) \
                       with exactly the arguments it takes on its own, `ripple` and `link` included. Later ops can use \
                       what earlier ones made (\"$0.right.id\"; see `ops`). `dry_run` reports what the edits would \
                       change and keeps nothing. A set_grade lut_path is checked as set_grade checks it, each file once \
                       before the edits run: one that fails refuses them all. Imports, analysis, captions, SVG titles, \
                       voiceover, music, smart_crop, exports, staging, history and settings are refused: call them on \
                       their own. Returns each op's answer (a list or pair of clips cut down to their places), the \
                       timeline afterwards in brief and, for a dry run, the diff."
    )]
    async fn apply_edits(&self, Parameters(p): Parameters<ApplyEditsParams>) -> Result<String, McpError> {
        check(&p.ops, MAX_OPS)?;
        let dry_run = p.dry_run.unwrap_or(false);
        // LUT files are read, then seconds go by under the project lock on a big cut: on the blocking pool, not on a
        // worker the whole app shares.
        let (shared, owner, workspace) = (self.project.clone(), self.owner(), self.workspace.clone());
        let out = blocking(move || {
            apply_now(&shared, owner.as_deref(), p, |path| {
                KerfMcp::lut_file(workspace.as_deref(), path)
            })
        })
        .await?;
        if !dry_run {
            self.changed();
        }
        Ok(out)
    }
}

/// The tool's body, after [`check`]: the LUT files read with `read` (set_grade's own check, `KerfMcp::lut_file`) while
/// the project is unlocked, then the ops run as one staged step under the agent's lock. Nothing is emitted here: the
/// tool says `project-changed` once this has returned, the lock let go.
fn apply_now(
    project: &Mutex<Project>,
    owner: Option<&str>,
    mut p: ApplyEditsParams,
    read: impl FnMut(&str) -> Result<String, McpError>,
) -> Result<String, McpError> {
    let luts = read_luts(&mut p.ops, read)?;
    let guard = lock_agent_edit(project, owner)?;
    run(&guard, p, &luts)
}

/// Refuse what can be told without the project: no ops, more than `max`, a tool that is not a
/// batchable edit, an argument the tool does not take, a LUT path given as a reference.
pub(crate) fn check(ops: &[EditOp], max: usize) -> Result<(), McpError> {
    if ops.is_empty() {
        return Err(McpError::invalid_params("`ops` must list at least one edit", None));
    }
    if ops.len() > max {
        return Err(McpError::invalid_params(
            format!("`ops` lists {} edits; one call runs at most {max}", ops.len()),
            None,
        ));
    }
    for (i, op) in ops.iter().enumerate() {
        let fail = |why: String| McpError::invalid_params(format!("op {i} ({}): {why}", op.tool), None);
        if !BATCHABLE.contains(&op.tool.as_str()) {
            return Err(fail(match router().get(&op.tool) {
                Some(_) => "not an edit apply_edits runs (long jobs, files, imports, captions, titles from SVG, \
                            staging, history and settings run on their own); call it by itself"
                    .to_string(),
                None => "no such tool".to_string(),
            }));
        }
        if let Some(why) = router()
            .get(&op.tool)
            .and_then(|tool| args::unknown_argument(tool, Some(&op.args)))
        {
            return Err(fail(why));
        }
        if op.tool == "set_grade" && lut_path(&op.args).is_some_and(is_reference) {
            return Err(fail(
                "a lut_path is a file read before the edits run: write the path out, not an earlier op's answer (\"$K…\")"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

/// A `set_grade` op's `lut_path` when it is text that names a file (`""` removes a LUT and names none).
fn lut_path(args: &JsonObject) -> Option<&str> {
    args.get("lut_path").and_then(Value::as_str).filter(|path| !path.is_empty())
}

/// Whether `s` is a `"$K.path"` reference [`resolve`] replaces with an earlier answer (`"$$…"` is text).
fn is_reference(s: &str) -> bool {
    !s.starts_with("$$") && !matches!(reference(s, &[]), Ok(None))
}

/// The LUT files a batch's `set_grade` ops name, each read and checked before the project was locked ([`read_luts`]):
/// the paths as the ops hold them now. Under the lock [`run_ops`] sets no other.
pub(crate) struct Luts(HashSet<String>);

/// Read and check every LUT file the `set_grade` ops of a [`check`]ed batch name, **once a file and before the project
/// is locked**, with `read`: the caller's own set_grade check (the agent's `KerfMcp::lut_file`, with its workspace and
/// local-file rules; the GUI's `inspect_lut`), which answers the path as set_grade stores it. Each op's `lut_path` is
/// rewritten to that path, so the ops under the lock only store it. A file that fails refuses the whole batch before
/// anything runs, in the check's own words after `op K (set_grade): `, K the first op that names it. A 300-clip paste
/// of one LUT reads it once. The time this takes is not lock time: the batch's deadline starts in [`run_ops`].
pub(crate) fn read_luts(ops: &mut [EditOp], mut read: impl FnMut(&str) -> Result<String, McpError>) -> Result<Luts, McpError> {
    let mut stored: HashMap<String, String> = HashMap::new();
    for (i, op) in ops.iter_mut().enumerate() {
        if op.tool != "set_grade" {
            continue;
        }
        let Some(Value::String(written)) = op.args.get_mut("lut_path") else {
            continue;
        };
        if written.is_empty() {
            continue;
        }
        // The text `resolve` will read: `"$$…"` is a literal `$…` (a reference was refused by `check`).
        let path = match written.strip_prefix("$$") {
            Some(rest) => format!("${rest}"),
            None => written.clone(),
        };
        let checked = match stored.get(&path) {
            Some(checked) => checked.clone(),
            None => {
                let checked =
                    read(&path).map_err(|e| McpError::new(e.code, format!("op {i} ({}): {}", op.tool, e.message), e.data))?;
                stored.insert(path, checked.clone());
                checked
            }
        };
        *written = if checked.starts_with('$') {
            format!("${checked}")
        } else {
            checked
        };
    }
    Ok(Luts(stored.into_values().collect()))
}

struct Failed(McpError);

impl From<kerf_core::Error> for Failed {
    fn from(e: kerf_core::Error) -> Self {
        Failed(core_err(e))
    }
}

/// A batch's revision name as it is kept (`MAX_LABEL_CHARS`): trimmed, cut short with `…` past the cap.
fn cap_label(label: &str) -> String {
    let named = label.trim();
    if named.chars().count() <= MAX_LABEL_CHARS {
        return named.to_string();
    }
    let mut cut: String = named.chars().take(MAX_LABEL_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// Run `ops` (already [`check`]ed, their LUT files read by [`read_luts`] into `luts`) as one batch on
/// the locked project, whoever's lock it is — the MCP tool's agent or the GUI's user: all or nothing,
/// one revision (or staged step), named `label`. The batch's `result` is each op's answer, every clip
/// in a larger one cut down to its place ([`compact`]); a failing op is the tool's own error with
/// `op K (tool): ` in front. A set_grade whose LUT path is not in `luts` is refused: no file is read
/// under the lock.
///
/// `deadline` bounds the time the batch holds the lock, checked between ops: when the ops so far
/// have taken longer, the next one refuses the batch (and everything is rolled back). `None` is no bound.
pub(crate) fn run_ops(
    project: &Project,
    ops: Vec<EditOp>,
    label: Option<&str>,
    dry_run: bool,
    deadline: Option<Duration>,
    luts: &Luts,
) -> Result<Batch<Vec<Value>>, McpError> {
    let label = label.map(cap_label);
    let started = Instant::now();
    let done: Batch<Vec<Value>> = project
        .batch(label.as_deref(), dry_run, |project| {
            let mut answers: Vec<Value> = Vec::with_capacity(ops.len());
            let mut spent = 0usize;
            for (i, EditOp { tool, mut args }) in ops.into_iter().enumerate() {
                let fail = |e: McpError| Failed(McpError::new(e.code, format!("op {i} ({tool}): {}", e.message), e.data));
                if let Some(limit) = deadline.filter(|limit| i > 0 && started.elapsed() > *limit) {
                    return Err(fail(McpError::invalid_params(
                        format!(
                            "the {i} edit{} before it took more than {} s under the project lock; nothing was applied, send fewer edits",
                            if i == 1 { "" } else { "s" },
                            limit.as_secs_f64()
                        ),
                        None,
                    )));
                }
                for value in args.values_mut() {
                    resolve(value, &answers, &mut spent).map_err(|why| fail(McpError::invalid_params(why, None)))?;
                }
                if tool == "set_grade" && lut_path(&args).is_some_and(|path| !luts.0.contains(path)) {
                    return Err(fail(McpError::internal_error(
                        "its LUT file was not read before the batch took the project; nothing was applied",
                        None,
                    )));
                }
                let answer = dispatch(project, &tool, args)
                    .unwrap_or_else(|| Err(McpError::invalid_params("not an edit apply_edits runs", None)))
                    .map_err(fail)?;
                answers.push(serde_json::from_str(&answer).unwrap_or(Value::String(answer)));
            }
            Ok::<_, Failed>(answers)
        })
        .map_err(|Failed(e)| e)?;
    Ok(Batch {
        result: done.result.iter().map(compact_answer).collect(),
        before: done.before,
        after: done.after,
        label: done.label,
    })
}

/// Run the ops as one batch on the locked project and answer.
fn run(project: &Project, p: ApplyEditsParams, luts: &Luts) -> Result<String, McpError> {
    let dry_run = p.dry_run.unwrap_or(false);
    let done = run_ops(project, p.ops, p.label.as_deref(), dry_run, Some(AGENT_DEADLINE), luts)?;
    let results = &done.result;
    let mut out = serde_json::json!({
        "applied": !dry_run,
        "ops": results.len(),
        "results": results,
        "timeline": reads::timeline_brief(&done.after),
    });
    if let Some(label) = &done.label {
        out["label"] = label.as_str().into();
    }
    if dry_run {
        out["diff"] = reads::diff_page(&done.diff(), None, None);
    } else {
        out["staged"] = project.staged_timeline().map_err(core_err)?.is_some().into();
    }
    json(&out)
}

/// Replace every `"$K.path"` string in `value` by that value of answer K (`"$$…"` is a literal `$…`). `spent` counts
/// the bytes copied so far in the batch: one that takes it past `MAX_REFERENCE_BYTES` is refused.
fn resolve(value: &mut Value, answers: &[Value], spent: &mut usize) -> Result<(), String> {
    match value {
        Value::String(s) => {
            if let Some(literal) = s.strip_prefix("$$") {
                *s = format!("${literal}");
            } else if let Some(found) = reference(s, answers)? {
                *spent += serde_json::to_string(&found).map_or(0, |copy| copy.len());
                if *spent > MAX_REFERENCE_BYTES {
                    return Err(format!(
                        "the references in this batch copy more than {MAX_REFERENCE_BYTES} bytes of earlier answers (\"{s}\" is one): refer to less, or send fewer edits"
                    ));
                }
                *value = found;
            }
        }
        Value::Array(items) => {
            for item in items {
                resolve(item, answers, spent)?;
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                resolve(item, answers, spent)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A non-negative whole number written in digits only (`"+1"` and `" 1"` are not one).
fn digits(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// The value `s` refers to, `None` when it is no reference (`$` then digits, then `.segment`s).
fn reference(s: &str, answers: &[Value]) -> Result<Option<Value>, String> {
    let Some(rest) = s.strip_prefix('$') else { return Ok(None) };
    let mut parts = rest.split('.');
    let Some(index) = parts.next().and_then(digits) else {
        return Ok(None);
    };
    let path: Vec<&str> = parts.collect();
    if path.iter().any(|seg| seg.is_empty() || seg.contains(char::is_whitespace)) {
        return Ok(None);
    }
    let Some(mut node) = answers.get(index) else {
        return Err(format!(
            "\"{s}\" refers to op {index}, which has not run yet (an op can only use earlier ops' answers)"
        ));
    };
    for seg in &path {
        node = match node {
            Value::Object(map) => map.get(*seg),
            Value::Array(items) => digits(seg).and_then(|k| items.get(k)),
            _ => None,
        }
        .ok_or_else(|| format!("\"{s}\": op {index}'s answer has nothing at `{}`", path.join(".")))?;
    }
    Ok(Some(node.clone()))
}

/// An op's answer as the tool gives it when it is the one clip the op edited, else with every clip in it
/// cut down to its place (`compact`).
fn compact_answer(value: &Value) -> Value {
    if is_clip(value) {
        return value.clone();
    }
    compact(value)
}

fn is_clip(value: &Value) -> bool {
    value.get("asset_id").is_some() && value.get("timeline_start").is_some()
}

/// `value` with every clip in it cut to where it is: its id, asset, place and span.
fn compact(value: &Value) -> Value {
    match value {
        Value::Object(_) if is_clip(value) => match serde_json::from_value::<kerf_core::Clip>(value.clone()) {
            Ok(clip) => {
                let mut out = serde_json::json!({
                    "id": clip.id,
                    "asset_id": clip.asset_id,
                    "timeline_start": clip.timeline_start,
                    "timeline_end": clip.timeline_end(),
                    "source_in": clip.source_in,
                    "source_out": clip.source_out,
                });
                if let Some(link) = clip.link_id {
                    out["link_id"] = serde_json::json!(link);
                }
                out
            }
            Err(_) => value.clone(),
        },
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), compact(v))).collect()),
        Value::Array(items) => Value::Array(items.iter().map(compact).collect()),
        _ => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_now, cap_label, check, read_luts, resolve, run_ops, ApplyEditsParams, Luts, BATCHABLE, MAX_LABEL_CHARS, MAX_OPS,
    };
    use crate::mcp::{router, KerfMcp, Workspace};
    use kerf_core::Project;
    use serde_json::{json, Value};
    use std::sync::Mutex;

    fn params(v: Value) -> ApplyEditsParams {
        serde_json::from_value(v).unwrap()
    }

    /// Check and run as the tool does, as the agent, with its edits held for review and its LUT files read by `read`.
    fn apply_reading(
        project: &Mutex<Project>,
        v: Value,
        read: impl FnMut(&str) -> Result<String, rmcp::ErrorData>,
    ) -> Result<Value, rmcp::ErrorData> {
        let p = params(v);
        check(&p.ops, MAX_OPS)?;
        project.lock().unwrap().set_agent_review(true);
        apply_now(project, Some("s1"), p, read).map(|s| serde_json::from_str(&s).unwrap())
    }

    /// Check and run as the tool does on a server without a workspace.
    fn apply(project: &Mutex<Project>, v: Value) -> Result<Value, rmcp::ErrorData> {
        apply_reading(project, v, |path| KerfMcp::lut_file(None, path))
    }

    fn sample() -> (Mutex<Project>, Vec<String>) {
        let project = Project::sample().unwrap();
        let ids = project.timeline().unwrap().tracks[0]
            .clips
            .iter()
            .map(|c| c.id.to_string())
            .collect();
        (Mutex::new(project), ids)
    }

    fn proposal_steps(project: &Mutex<Project>) -> Option<usize> {
        project.lock().unwrap().staged().unwrap().map(|s| s.edits.len())
    }

    #[test]
    fn every_batchable_tool_is_a_registered_edit_named_in_the_schema() {
        let schema = serde_json::to_string(&router().get("apply_edits").unwrap().input_schema)
            .unwrap()
            .replace("\\n", " ");
        let words: Vec<&str> = schema.split(|c: char| !(c.is_ascii_lowercase() || c == '_')).collect();
        for name in BATCHABLE {
            assert!(words.contains(name), "{name} is not listed under `tool`");
            let tool = router().get(name).unwrap_or_else(|| panic!("{name} is not a tool"));
            let read_only = tool.annotations.as_ref().and_then(|a| a.read_only_hint).unwrap_or(false);
            assert!(!read_only, "{name} is read-only");
        }
    }

    #[test]
    fn ops_that_are_not_quick_edits_or_misspell_an_argument_are_refused_before_the_lock() {
        for (op, said) in [
            (json!({"tool": "export", "args": {}}), "op 0 (export): not an edit"),
            (json!({"tool": "undo"}), "op 0 (undo): not an edit"),
            (json!({"tool": "generate_voiceover"}), "not an edit"),
            (json!({"tool": "frobnicate"}), "no such tool"),
            (
                json!({"tool": "trim", "args": {"clip_id": "x", "rippel": true}}),
                "unknown argument \"rippel\" for trim",
            ),
            (
                json!({"tool": "set_grade", "args": {"clip_id": "x", "lut_path": "$0.grade.lut.path"}}),
                "op 0 (set_grade): a lut_path is a file read before the edits run",
            ),
        ] {
            let err = check(&params(json!({ "ops": [op] })).ops, MAX_OPS).unwrap_err();
            assert!(err.message.contains(said), "{}", err.message);
        }
        assert!(check(&params(json!({"ops": []})).ops, MAX_OPS).is_err());
        // A path is text: one that starts with `$` is written `$$…`, and `""` removes a LUT.
        for path in ["/a.cube", "$$/a.cube", ""] {
            let op = json!({"tool": "set_grade", "args": {"clip_id": "x", "lut_path": path}});
            check(&params(json!({ "ops": [op] })).ops, MAX_OPS).unwrap();
        }
        assert!(serde_json::from_value::<ApplyEditsParams>(json!({"ops": [{"tool": "trim", "arg": {}}]})).is_err());
    }

    #[test]
    fn the_ops_stage_as_one_step_and_later_ops_use_what_earlier_ones_made() {
        let (project, ids) = sample();
        let out = apply(
            &project,
            json!({"ops": [
                {"tool": "split_at", "args": {"clip_id": ids[0], "at": 1.0}},
                {"tool": "set_volume", "args": {"clip_id": "$0.right.id", "volume": 0.5}},
                {"tool": "add_marker", "args": {"time": 0.5, "name": "$$5 shot"}},
            ], "label": "Split the open"}),
        )
        .unwrap();
        assert_eq!(out["applied"], true);
        assert_eq!(out["label"], "Split the open");
        assert_eq!(out["staged"], true);
        assert_eq!(out["results"][1]["volume"], 0.5);
        assert!(
            out["results"][0]["right"]["timeline_end"].is_number(),
            "clips are compact: {out}"
        );
        assert!(out["results"][0]["right"].get("transform").is_none());
        assert_eq!(out["results"][2]["name"], "$5 shot");
        assert_eq!(proposal_steps(&project), Some(1));
        let staged = project.lock().unwrap().staged().unwrap().unwrap();
        assert_eq!(staged.edits, ["Split the open"]);
    }

    #[test]
    fn a_failing_op_applies_nothing_and_names_itself() {
        let (project, ids) = sample();
        let before = project.lock().unwrap().timeline().unwrap().duration();
        let err = apply(
            &project,
            json!({"ops": [
                {"tool": "set_volume", "args": {"clip_id": ids[0], "volume": 0.5}},
                {"tool": "trim", "args": {"clip_id": "not-a-uuid", "source_in": 1.0}},
            ]}),
        )
        .unwrap_err();
        assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS);
        assert!(
            err.message.starts_with("op 1 (trim): `clip_id` must be a UUID"),
            "{}",
            err.message
        );
        assert_eq!(proposal_steps(&project), None, "nothing staged, not even the proposal");
        assert_eq!(project.lock().unwrap().timeline().unwrap().duration(), before);

        let err = apply(
            &project,
            json!({"ops": [{"tool": "set_volume", "args": {"clip_id": "$1.id", "volume": 0.5}}]}),
        )
        .unwrap_err();
        assert!(err.message.contains("has not run yet"), "{}", err.message);
    }

    #[test]
    fn motion_presets_batch_as_one_step_with_the_window_each_clip_got() {
        let (project, ids) = sample();
        let out = apply(
            &project,
            json!({"ops": [
                {"tool": "apply_motion_preset", "args": {"clip_ids": [ids[0]], "preset": "fade_in"}},
                {"tool": "apply_motion_preset", "args": {"clip_ids": [ids[0]], "preset": "slide_out_to_left", "duration": 0.4}},
                {"tool": "apply_motion_preset", "args": {"clip_ids": [ids[0]], "preset": "push_in", "mode": "replace"}},
            ], "label": "Animate the open"}),
        )
        .unwrap();
        assert_eq!(out["ops"], 3);
        assert_eq!(out["results"][0]["applied"][0]["clip_id"], ids[0].as_str());
        assert_eq!(out["results"][0]["applied"][0]["start"], 0.0);
        assert_eq!(out["results"][0]["applied"][0]["end"], 0.5);
        let length = project.lock().unwrap().timeline().unwrap().tracks[0].clips[0].duration();
        assert_eq!(
            out["results"][1]["applied"][0]["end"], length,
            "the exit ends on the clip's end"
        );
        assert_eq!(out["results"][2]["mode"], "replace");
        assert_eq!(proposal_steps(&project), Some(1), "one staged step for the three");
        let err = apply(
            &project,
            json!({"ops": [{"tool": "apply_motion_preset", "args": {"clip_ids": [ids[0]], "preset": "pulse", "intensity": 9.0}}]}),
        )
        .unwrap_err();
        assert!(
            err.message
                .starts_with("op 0 (apply_motion_preset): invalid argument: intensity must be within"),
            "{}",
            err.message
        );
    }

    #[test]
    fn behaviors_batch_with_a_bake_as_one_step() {
        let (project, ids) = sample();
        let out = apply(
            &project,
            json!({"ops": [
                {"tool": "set_behaviors", "args": {"clip_ids": [ids[0]], "behaviors": [
                    {"kind": "sway", "amount": 4.0, "speed": 0.5},
                    {"kind": "shake", "amount": 0.01, "speed": 6.0, "seed": 3},
                ]}},
                {"tool": "set_behaviors", "args": {"clip_ids": [ids[0]], "behaviors": [
                    {"kind": "spin", "speed": 0.1},
                ]}},
                {"tool": "bake_behaviors", "args": {"clip_ids": [ids[0]], "fps": 10.0}},
            ], "label": "Spin it, then key it"}),
        )
        .unwrap();
        assert_eq!(out["ops"], 3);
        assert_eq!(out["results"][0]["clips"][0]["behaviors"].as_array().unwrap().len(), 2);
        assert_eq!(out["results"][1]["clips"][0]["behaviors"][0]["kind"], "spin");
        assert_eq!(out["results"][2]["baked"][0]["properties"], json!(["rotation"]));
        assert_eq!(out["results"][2]["baked"][0]["fps"], 10.0);
        assert_eq!(proposal_steps(&project), Some(1), "one staged step for the three");
        let staged = project.lock().unwrap().staged_timeline().unwrap().unwrap();
        let clip = staged.clip(ids[0].parse().unwrap()).unwrap();
        assert!(clip.behaviors.is_empty() && !clip.property_keys(kerf_core::Property::Rotation).is_empty());

        let err = apply(
            &project,
            json!({"ops": [{"tool": "set_behaviors", "args": {"clip_ids": [ids[0]], "behaviors": [
                {"kind": "sway", "amount": 400.0, "speed": 1.0},
            ]}}]}),
        )
        .unwrap_err();
        assert!(
            err.message
                .starts_with("op 0 (set_behaviors): invalid argument: sway amount must be"),
            "{}",
            err.message
        );
        let err = apply(
            &project,
            json!({"ops": [{"tool": "bake_behaviors", "args": {"clip_ids": [ids[0]]}}]}),
        )
        .unwrap_err();
        assert!(err.message.contains("no behaviours to bake"), "{}", err.message);
    }

    #[test]
    fn a_blend_mode_batches_and_an_unknown_one_is_the_callers_to_fix() {
        let (project, ids) = sample();
        let out = apply(
            &project,
            json!({"ops": [{"tool": "set_blend_mode", "args": {"clip_id": ids[0], "mode": "screen"}}]}),
        )
        .unwrap();
        assert_eq!(out["results"][0]["blend_mode"], "screen", "{out}");
        let out = apply(
            &project,
            json!({"ops": [{"tool": "set_blend_mode", "args": {"clip_id": ids[0], "mode": "Hard light"}}]}),
        )
        .unwrap();
        assert_eq!(
            out["results"][0]["blend_mode"], "hard_light",
            "a common spelling reads: {out}"
        );
        let out = apply(
            &project,
            json!({"ops": [{"tool": "set_blend_mode", "args": {"clip_id": ids[0], "mode": "normal"}}]}),
        )
        .unwrap();
        assert!(out["results"][0].get("blend_mode").is_none(), "normal is the default: {out}");
        let err = apply(
            &project,
            json!({"ops": [{"tool": "set_blend_mode", "args": {"clip_id": ids[0], "mode": "soft_light"}}]}),
        )
        .unwrap_err();
        assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS, "{}", err.message);
        assert!(
            err.message.starts_with("op 0 (set_blend_mode)") && err.message.contains("multiply"),
            "{}",
            err.message
        );
    }

    #[test]
    fn a_speed_ramp_batches_and_a_bad_ramp_is_the_callers_to_fix() {
        let (project, ids) = sample();
        let slow_mo = json!([
            {"time": 0.0, "speed": 1.0},
            {"time": 0.5, "speed": 0.3},
            {"time": 1.5, "speed": 0.3, "easing": "hold"},
            {"time": 2.0, "speed": 1.0},
        ]);
        let out = apply(
            &project,
            json!({"ops": [{"tool": "set_speed_ramp", "args": {"clip_id": ids[0], "keys": slow_mo}}]}),
        )
        .unwrap();
        let clip = &out["results"][0];
        assert_eq!(clip["speed_ramp"].as_array().map(Vec::len), Some(4), "{clip}");
        assert_eq!(clip["speed_ramp"][2]["easing"], "hold");
        assert!(clip["speed_ramp"][0].get("easing").is_none(), "linear is the default: {clip}");

        let out = apply(
            &project,
            json!({"ops": [{"tool": "set_speed_ramp", "args": {"clip_id": ids[0], "keys": []}}]}),
        )
        .unwrap();
        assert!(
            out["results"][0].get("speed_ramp").is_none(),
            "empty keys clear the ramp: {out}"
        );

        for (keys, said) in [
            (
                json!([{"time": 1.0, "speed": 1.0}, {"time": 1.0, "speed": 2.0}]),
                "op 0 (set_speed_ramp)",
            ),
            (json!([{"time": 0.0, "speed": 500.0}]), "op 0 (set_speed_ramp)"),
            (
                json!([{"time": 0.0, "speed": 1.0, "easing": "ease"}]),
                "op 0 (set_speed_ramp)",
            ),
        ] {
            let err = apply(
                &project,
                json!({"ops": [{"tool": "set_speed_ramp", "args": {"clip_id": ids[0], "keys": keys}}]}),
            )
            .unwrap_err();
            assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS, "{}", err.message);
            assert!(err.message.starts_with(said), "{}", err.message);
        }
    }

    /// The strings the page's `resolve` (batch-edits.ts) is held to: the same vectors are spelled in `batch-edits.test.ts`,
    /// so a user's text that starts with `$` means the same on both sides, whichever runs the batch.
    #[test]
    fn a_text_that_starts_with_a_dollar_is_a_reference_unless_it_is_escaped() {
        let answers = [json!({"id": "x1"})];
        for (given, read) in [
            ("$$100", "$100"),
            ("$$0", "$0"),
            ("$$1.5M", "$1.5M"),
            ("$$", "$"),
            ("$$$5", "$$5"),
            ("$$0.id", "$0.id"),
            ("$5 shot", "$5 shot"),
            ("$abc", "$abc"),
            ("$0. x", "$0. x"),
            ("$+0", "$+0"),
            ("$-1", "$-1"),
            ("a$0", "a$0"),
            ("$", "$"),
            ("100$", "100$"),
        ] {
            let mut value = json!(given);
            resolve(&mut value, &answers, &mut 0).unwrap();
            assert_eq!(value, json!(read), "{given}");
        }
        let mut value = json!("$0.id");
        resolve(&mut value, &answers, &mut 0).unwrap();
        assert_eq!(value, json!("x1"));
        for refused in ["$1", "$0.nothing", "$0.id.deeper", "$00.0"] {
            assert!(resolve(&mut json!(refused), &answers, &mut 0).is_err(), "{refused}");
        }
        // Only the keys an answer holds: `constructor` and `__proto__` are none.
        assert!(resolve(&mut json!("$0.constructor"), &answers, &mut 0).is_err());
    }

    /// The vectors `capLabel` (batch-edits.ts) is held to too.
    #[test]
    fn the_name_of_a_revision_is_cut_to_two_hundred_characters() {
        assert_eq!(MAX_LABEL_CHARS, 200);
        assert_eq!(cap_label("  Tidy the open  "), "Tidy the open");
        assert_eq!(cap_label(&"a".repeat(200)), "a".repeat(200));
        assert_eq!(cap_label(&"a".repeat(201)), format!("{}…", "a".repeat(199)));
        assert_eq!(cap_label(&"é".repeat(250)), format!("{}…", "é".repeat(199)));
        assert_eq!(
            cap_label(&format!("  {}  ", "😀".repeat(201))),
            format!("{}…", "😀".repeat(199))
        );
        assert_eq!(cap_label("   "), "");
    }

    #[test]
    fn exactly_the_agents_cap_passes_the_check_and_one_more_does_not() {
        let ops = |n: usize| {
            params(
                json!({"ops": (0..n).map(|_| json!({"tool": "remove_marker", "args": {"marker_id": "x"}})).collect::<Vec<_>>()}),
            )
            .ops
        };
        check(&ops(MAX_OPS), MAX_OPS).unwrap();
        let err = check(&ops(MAX_OPS + 1), MAX_OPS).unwrap_err();
        assert!(err.message.contains(&format!("at most {MAX_OPS}")), "{}", err.message);
    }

    #[test]
    fn a_dry_run_answers_the_diff_and_keeps_nothing() {
        let (project, ids) = sample();
        let out = apply(
            &project,
            json!({"ops": [{"tool": "remove", "args": {"clip_id": ids[0]}}], "dry_run": true}),
        )
        .unwrap();
        assert_eq!(out["applied"], false);
        assert!(out.get("label").is_none());
        assert!(out["diff"]["entries"]["total"].as_u64().unwrap() >= 1, "{out}");
        assert_eq!(proposal_steps(&project), None);
    }

    /// A directory of its own holding `film.cube`, a usable LUT.
    fn lut_dir() -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("kerf-batch-lut-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let film = dir.join("film.cube");
        std::fs::write(&film, kerf_core::color_lut::Lut3d::identity(2).to_cube(0.5)).unwrap();
        (dir, film.to_string_lossy().into_owned())
    }

    /// The live cut, as text to compare.
    fn live(project: &Mutex<Project>) -> String {
        serde_json::to_string(&project.lock().unwrap().timeline().unwrap()).unwrap()
    }

    fn lut_of(timeline: &kerf_core::Timeline, id: &str) -> Option<kerf_core::ClipLut> {
        timeline.clip(id.parse().unwrap()).unwrap().grade.lut.clone()
    }

    #[test]
    fn each_lut_file_is_read_once_and_the_ops_hold_the_path_as_it_was_checked() {
        let mut ops = params(json!({"ops": [
            {"tool": "set_grade", "args": {"clip_id": "a", "lut_path": "film.cube"}},
            {"tool": "set_grade", "args": {"clip_id": "b", "lut_path": "film.cube", "lut_intensity": 0.5}},
            {"tool": "set_grade", "args": {"clip_id": "c", "lut_path": ""}},
            {"tool": "set_grade", "args": {"clip_id": "d", "curves": {}}},
            {"tool": "set_grade", "args": {"clip_id": "e", "lut_path": "$$odd.cube"}},
            {"tool": "set_grade", "args": {"clip_id": "f", "lut_path": "other.cube"}},
        ]}))
        .ops;
        let mut asked = Vec::new();
        let luts = read_luts(&mut ops, |path| {
            asked.push(path.to_string());
            Ok(format!("/ws/{path}"))
        })
        .unwrap();
        assert_eq!(
            asked,
            ["film.cube", "$odd.cube", "other.cube"],
            "once a file, `$$` read as text"
        );
        let path = |i: usize| ops[i].args.get("lut_path").cloned();
        assert_eq!(path(0), Some(json!("/ws/film.cube")));
        assert_eq!(path(1), Some(json!("/ws/film.cube")));
        assert_eq!(path(2), Some(json!("")), "a removal names no file");
        assert_eq!(path(3), None);
        assert_eq!(path(4), Some(json!("/ws/$odd.cube")));
        let mut held: Vec<&String> = luts.0.iter().collect();
        held.sort();
        assert_eq!(held, ["/ws/$odd.cube", "/ws/film.cube", "/ws/other.cube"]);

        // A checked path that starts with `$` is written so `resolve` hands it back as it is.
        let mut ops = params(json!({"ops": [{"tool": "set_grade", "args": {"clip_id": "a", "lut_path": "$$odd.cube"}}]})).ops;
        let luts = read_luts(&mut ops, |path| Ok(path.to_string())).unwrap();
        let mut value = ops[0].args["lut_path"].clone();
        assert_eq!(value, json!("$$odd.cube"));
        resolve(&mut value, &[], &mut 0).unwrap();
        assert!(luts.0.contains(value.as_str().unwrap()));
    }

    #[test]
    fn a_lut_goes_on_every_clip_named_read_once_with_the_project_unlocked_as_one_staged_step() {
        let (project, ids) = sample();
        let (dir, film) = lut_dir();
        let ops: Vec<Value> = (0..MAX_OPS)
            .map(|i| json!({"tool": "set_grade", "args": {"clip_id": ids[i % 2], "lut_path": film, "lut_intensity": 0.5}}))
            .collect();
        let mut reads = 0;
        let out = apply_reading(&project, json!({"ops": ops, "label": "Paste look"}), |path| {
            assert!(project.try_lock().is_ok(), "a LUT file was read with the project locked");
            reads += 1;
            KerfMcp::lut_file(None, path)
        })
        .unwrap();
        assert_eq!(reads, 1, "one file, read once for {MAX_OPS} ops");
        assert_eq!(out["staged"], true);
        assert_eq!(proposal_steps(&project), Some(1), "one staged step");
        let staged = project.lock().unwrap().staged_timeline().unwrap().unwrap();
        let live = project.lock().unwrap().timeline().unwrap();
        for id in &ids {
            let lut = lut_of(&staged, id).unwrap();
            assert_eq!((lut.path.as_str(), lut.intensity), (film.as_str(), 0.5));
            assert_eq!(lut_of(&live, id), None, "held for review, not live");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_lut_that_fails_set_grades_check_refuses_the_batch_before_anything_is_staged() {
        let (project, ids) = sample();
        let (dir, film) = lut_dir();
        let gone = dir.join("gone.cube").to_string_lossy().into_owned();
        let before = live(&project);
        for bad in [
            gone.as_str(),
            "\\\\host\\share\\film.cube",
            "http://host/film.cube",
            "film.cube",
        ] {
            let err = apply(
                &project,
                json!({"ops": [
                    {"tool": "set_grade", "args": {"clip_id": ids[0], "lut_path": film}},
                    {"tool": "set_grade", "args": {"clip_id": ids[1], "lut_path": bad}},
                    {"tool": "set_volume", "args": {"clip_id": ids[0], "volume": 0.5}},
                ]}),
            )
            .unwrap_err();
            // set_grade on its own says exactly this.
            let alone = KerfMcp::lut_file(None, bad).unwrap_err();
            assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS, "{bad}");
            assert_eq!(err.message, format!("op 1 (set_grade): {}", alone.message));
            assert_eq!(proposal_steps(&project), None, "nothing staged, not even the proposal");
            assert_eq!(live(&project), before);
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_agents_lut_is_held_to_its_workspace_in_a_batch_as_on_its_own() {
        let (project, ids) = sample();
        let (root, _) = lut_dir();
        std::fs::create_dir_all(root.join("luts")).unwrap();
        std::fs::rename(root.join("film.cube"), root.join("luts").join("film.cube")).unwrap();
        let (elsewhere, outside) = lut_dir();
        let ws = Workspace::open(&root).unwrap();
        let read = |path: &str| KerfMcp::lut_file(Some(&ws), path);
        let set = |path: &str| json!({"ops": [{"tool": "set_grade", "args": {"clip_id": ids[0], "lut_path": path}}]});

        let err = apply_reading(&project, set(&outside), read).unwrap_err();
        assert!(err.message.contains("outside the workspace"), "{}", err.message);
        assert_eq!(
            err.message,
            format!("op 0 (set_grade): {}", read(&outside).unwrap_err().message)
        );
        assert_eq!(proposal_steps(&project), None);

        apply_reading(&project, set("luts/film.cube"), read).unwrap();
        let staged = project.lock().unwrap().staged_timeline().unwrap().unwrap();
        let inside = std::path::Path::new(ws.root()).join("luts").join("film.cube");
        assert_eq!(
            lut_of(&staged, &ids[0]).map(|l| l.path),
            Some(inside.to_string_lossy().into_owned()),
            "stored as the workspace's absolute path"
        );
        std::fs::remove_dir_all(root).ok();
        std::fs::remove_dir_all(elsewhere).ok();
    }

    #[test]
    fn the_batch_sets_no_lut_that_was_not_read_before_the_lock() {
        let (project, ids) = sample();
        let before = live(&project);
        let ops = params(json!({"ops": [
            {"tool": "set_volume", "args": {"clip_id": ids[0], "volume": 0.5}},
            {"tool": "set_grade", "args": {"clip_id": ids[0], "lut_path": "/never/read.cube"}},
        ]}))
        .ops;
        let guard = project.lock().unwrap();
        let err = run_ops(&guard, ops, None, false, None, &Luts(Default::default())).unwrap_err();
        drop(guard);
        assert_eq!(err.code, rmcp::model::ErrorCode::INTERNAL_ERROR);
        assert!(
            err.message
                .starts_with("op 1 (set_grade): its LUT file was not read before the batch"),
            "{}",
            err.message
        );
        assert_eq!(live(&project), before, "the edit before it is undone");
    }

    #[test]
    fn nothing_under_the_lock_looks_at_the_lut_file_again() {
        let (project, ids) = sample();
        // The reader vouches for a file that is not there: were anything under the lock to open, parse or even stat it,
        // the batch would fail.
        let nowhere = std::env::temp_dir()
            .join(format!("kerf-nowhere-{}", uuid::Uuid::new_v4().simple()))
            .join("x.cube")
            .to_string_lossy()
            .into_owned();
        let out = apply_reading(
            &project,
            json!({"ops": [
                {"tool": "set_grade", "args": {"clip_id": ids[0], "lut_path": "luts/film.cube"}},
                {"tool": "set_grade", "args": {"clip_id": ids[1], "lut_path": "luts/film.cube", "lut_intensity": 0.3}},
            ]}),
            |_| Ok(nowhere.clone()),
        )
        .unwrap();
        assert_eq!(out["staged"], true);
        let staged = project.lock().unwrap().staged_timeline().unwrap().unwrap();
        for (id, intensity) in [(&ids[0], 1.0), (&ids[1], 0.3)] {
            let lut = lut_of(&staged, id).unwrap();
            assert_eq!((lut.path.as_str(), lut.intensity), (nowhere.as_str(), intensity));
        }
        assert!(!std::path::Path::new(&nowhere).exists());
    }

    /// The stretch rides in a batch as the tool's own arguments: the batch is one staged step, and a factor out of range
    /// in any op refuses the whole batch, naming the op.
    #[test]
    fn the_stretch_batches_and_a_factor_out_of_range_refuses_the_batch_whole() {
        let (project, ids) = sample();
        let err = apply(
            &project,
            json!({"ops": [
                {"tool": "set_transform", "args": {"clip_id": ids[0], "pos_x": 0.25}},
                {"tool": "set_transform", "args": {"clip_id": ids[0], "scale_y": 11.0}},
            ]}),
        )
        .unwrap_err();
        assert!(err.message.starts_with("op 1 (set_transform): "), "{}", err.message);
        assert!(err.message.contains("scale_x and scale_y must be"), "{}", err.message);
        assert_eq!(proposal_steps(&project), None);
        apply(
            &project,
            json!({"ops": [
                {"tool": "set_transform", "args": {"clip_id": ids[0], "scale_x": 0.5}},
                {"tool": "set_transform_at", "args": {"clip_id": ids[0], "time": 1.0, "scale_y": 2.0}},
            ]}),
        )
        .unwrap();
        assert_eq!(proposal_steps(&project), Some(1));
        let staged = project.lock().unwrap().staged_timeline().unwrap().unwrap();
        assert_eq!(staged.tracks[0].clips[0].transform.stretch(), (0.5, 2.0));
        assert_eq!(
            project.lock().unwrap().timeline().unwrap().tracks[0].clips[0]
                .transform
                .stretch(),
            (1.0, 1.0)
        );
    }
}

// The linked edits as the project makes them — the faithful TS mirror of `Project`'s
// link-aware ops and of `Project::run_edit` around them (crates/kerf-core/src/project.rs).
// Pure over a timeline, used by the browser harness in `api.ts`, and replayed by the
// differential test (`links-corpus.test.ts`) against a corpus that kerf-core itself writes —
// so a rule changed in Rust has to change here, or that test names the edit it broke.
//
// `runEdit` is `run_edit`: the edit runs on a scratch copy, then — when ripple applies — the
// per-lane ripple, then — with links in force and something linked — the sync lock
// (`conformLinks`, the clips the edit named as its anchors, judging which of them it moved
// apart on the timeline as the edit itself left it), the lane check on the partners a trim
// carried (`checkCarriedLanes`) and the sync guard, and finally a link left
// with one clip is dissolved. A throw leaves the caller's timeline exactly as it was. A sound
// trimmed to make room for a linked clip is reported: the label ends `(trimmed sound on A2)`.
//
// Each op returns the timeline it leaves, what it returned (`result`) and the revision `label`
// the project would record — a group edit counts the partners it carried, which only the edit
// knows.

import { MAX_SPEED, MIN_SPEED, SOURCE_EPS, type SourceLimits } from './edit-modes';
import {
	clipById,
	clipNotFound,
	dissolveAllOrphans,
	firstSyncBreak,
	hasLinks,
	invalid,
	linkClips as linkClipsOn,
	linkPartners,
	locateIndex,
	newId,
	syncBreakError,
	unlinkClips as unlinkClipsOn,
	unlockedPartners,
	withLinkPartners
} from './link-groups';
import {
	carryExtentEdit,
	carryLinksSince,
	checkCarriedLanes,
	checkedRamp,
	cutClipRange,
	cutClipRangeLinked,
	detachAudio,
	detachAudioMany,
	reattachAudio,
	reattachAudioMany,
	rippleDeleteClip,
	rippleDeleteLinked,
	setSpeedLinked,
	setSpeedRampAlone,
	setSpeedRampLinked,
	splitClip,
	splitClipLinked,
	withLinkedCuts,
	withLinkedMoves,
	type Detached,
	type DetachedMany
} from './links';
import { moveClips as moveClipsOn, removeClips as removeClipsOn } from './multi-edit';
import { applyRestore, planRestore, restoreAnchors, restoreOrigins } from './restore';
import { checkOwnLanes, conformLinks, rippleLanes } from './ripple';
import { splitRemoveClips as splitRemoveClipsOn } from './edit-modes';
import { MAX_DELIVERY_FPS, MIN_DELIVERY_FPS } from './delivery-formats';
import {
	type RangeCtx,
	extractRange as extractRangeOn,
	liftRange as liftRangeOn,
	rippleDeleteGap as rippleDeleteGapOn,
	splitAllTracks as splitAllTracksOn
} from './range-edit';
import type { Asset, Clip, ClipCut, ClipMove, CutAll, GapClosed, LockTrim, RangeEdit, Restored, SpeedKey, SplitSide, Timeline, Track } from './types';
import { clipDuration } from './types';
import { trimRamp } from './speed-ramp';

/** What a call is made under: the project's ripple mode (or the call's override), whether
 *  links are in force (`link: false` is off), how far each asset's footage reaches and which
 *  assets carry sound. */
export interface EditEnv {
	ripple: boolean;
	links: boolean;
	footage: SourceLimits;
	hasAudio: (assetId: string) => boolean;
	/** The rate the cut renders at (`delivery_rate`: the delivery frame's, else the first picture's, else 30 fps), read
	 *  from the timeline as the edit finds it — what a range edit takes one frame to be. Absent is 30 fps. */
	frameRate?: (timeline: Timeline) => number;
	/** An asset's name and length, for the sentence that says a clip ran past its end. */
	asset?: (assetId: string) => { name: string; duration: number; streams?: readonly { kind: string }[] } | undefined;
}

export interface Edited<R = void> {
	timeline: Timeline;
	result: R;
	/** The revision label the project records for it. */
	label: string;
}

interface RunOptions {
	ripple: boolean;
	links: boolean;
	/** The clips the edit named: their track speaks for a link group when the sync lock must choose. */
	anchors?: readonly string[];
	/** A clip the edit put together out of pieces, and the piece the sync lock judges it against
	 *  (`Project::edit_origin`). */
	origin?: ReadonlyMap<string, string>;
	/** The clips the edit itself put somewhere (a trimmed or a new clip): none may end up on another clip
	 *  of its track (`Project::edit_lanes`, checked after the ripple, which may have made the room). */
	lanes?: readonly string[];
}

/** What `runEdit` made: the timeline, what the edit returned, and the tracks whose sound it trimmed. */
export interface Ran<R> {
	timeline: Timeline;
	result: R;
	/** A track name per sound trimmed to make room, in the order it happened (`Project::edit_notes`). */
	notes: string[];
}

/** `trimmed_suffix`: `" (trimmed sound on A2, A3)"` — each track once, in order — or nothing. */
export function trimmedSuffix(notes: readonly string[]): string {
	const seen = [...new Set(notes)];
	return seen.length === 0 ? '' : ` (trimmed sound on ${seen.join(', ')})`;
}

/** `Project::run_edit`: run `edit` on a scratch copy of `timeline` and settle what it left. `edit`
 *  gets the notes list to report the sounds it trims into and the list to put the partners a trim
 *  carried on (`Project::edit_carried`), which are lane-checked once the ripple has run. */
export function runEdit<R>(
	timeline: Timeline,
	opts: RunOptions,
	edit: (scratch: Timeline, notes: string[], carried: string[]) => R
): Ran<R> {
	let next: Timeline = structuredClone(timeline);
	const notes: string[] = [];
	const carried: string[] = [];
	const sync = opts.links && hasLinks(next);
	const lanes = opts.lanes ?? [];
	const before = opts.ripple || sync || lanes.length > 0 ? structuredClone(next) : null;
	const result = edit(next, notes, carried);
	if (before) {
		// What the edit itself left, before the per-lane ripple moves each track by its own
		// length: which of the clips it named it *moved apart* is judged there.
		const left = opts.ripple && sync ? structuredClone(next) : undefined;
		if (opts.ripple) next = rippleLanes(next, before);
		if (sync) {
			conformLinks(next, before, new Set(opts.anchors ?? []), new Map(opts.origin ?? []), left, notes);
			checkCarriedLanes(next, before, carried);
			const broke = firstSyncBreak(next, before);
			if (broke) throw syncBreakError(broke);
		}
		checkOwnLanes(next, before, lanes);
	}
	if (hasLinks(next)) dissolveAllOrphans(next);
	return { timeline: next, result, notes };
}

const edited = <R>(done: Ran<R>, label: string): Edited<R> => ({
	timeline: done.timeline,
	result: done.result,
	label: label + trimmedSuffix(done.notes)
});

/** The track a clip is on, and its index there. */
function locate(tl: Timeline, clipId: string): [Track, number] | null {
	const at = locateIndex(tl, clipId);
	return at ? [tl.tracks[at[0]], at[1]] : null;
}

/** `Timeline::ensure_editable`: a layout edit to a clip on a locked track is refused (its look and
 *  sound stay editable). */
export function ensureEditable(tl: Timeline, clipId: string) {
	const found = locate(tl, clipId);
	if (!found) throw clipNotFound(clipId);
	if (found[0].locked) throw invalid(`track ${found[0].name} is locked`);
}

/** `Timeline::ensure_track_editable`: nothing is put on (or re-laid on) a locked track. */
export function ensureTrackEditable(tl: Timeline, trackId: string) {
	const track = tl.tracks.find((x) => x.id === trackId);
	if (!track) throw new Error(`track not found: ${trackId}`);
	if (track.locked) throw invalid(`track ${track.name} is locked`);
}

/** `check_track_kind`: a clip only on a track it can play on — a picture on video (a title is one), sound on
 *  audio; `hint` ends the sentence. */
function checkTrackKind(track: Track, picture: boolean, sound: boolean, hint: string) {
	const [fits, kind, has] = track.kind === 'audio' ? [sound, 'audio', 'sound'] : [picture, 'video', 'picture'];
	if (!fits) throw invalid(`a clip with no ${has} cannot go on ${kind} track ${track.name} — ${hint}`);
}

/** `default_track`: where a clip of `kind` goes when the edit names no track — the first unlocked one. */
export function defaultTrack(tl: Timeline, kind: Track['kind']): Track {
	const track = tl.tracks.find((x) => x.kind === kind && !x.locked);
	if (track) return track;
	if (tl.tracks.some((x) => x.kind === kind))
		throw invalid(`every ${kind === 'audio' ? 'audio' : 'video'} track is locked — unlock one, or add a track`);
	throw new Error('no suitable track for asset');
}

// ---- split / trim / cut ----------------------------------------------------------

/** `Project::split_at`: the clip, and every partner that has `at` inside it, split there. */
export function splitAt(tl: Timeline, env: EditEnv, clipId: string, at: number): Edited<[Clip, Clip]> {
	return edited(
		runEdit(tl, env, (t) => {
			ensureEditable(t, clipId);
			return env.links ? splitClipLinked(t, clipId, at) : splitClip(t, clipId, at);
		}),
		'Split clip'
	);
}

/** `Project::add_clip_to_timeline`: a clip of `[sourceIn, sourceOut)` of an asset on a track (the first one of
 *  the asset's kind when none is named), at `timelineStart` or after the last clip. The footage must exist, the
 *  start must not be negative, the lane stays sorted, and the clip may not end up on another clip of its
 *  track — judged after the ripple, which is how an insert onto footage pushes the later clips along instead. */
export function addClip(
	tl: Timeline,
	env: EditEnv,
	asset: Pick<Asset, 'id' | 'name' | 'duration' | 'streams'>,
	trackId: string | null | undefined,
	sourceIn: number,
	sourceOut: number,
	timelineStart?: number | null
): Edited<Clip> {
	if (!Number.isFinite(sourceIn) || !Number.isFinite(sourceOut)) throw invalid('source_in and source_out must be finite numbers');
	if (sourceIn < 0) throw invalid('source_in must be >= 0');
	if (sourceOut <= sourceIn) throw invalid('source_out must be greater than source_in');
	const limit = env.footage.get(asset.id) ?? asset.duration;
	if (sourceOut > limit + SOURCE_EPS)
		throw invalid(`source_out ${sourceOut.toFixed(3)} s is past the end of "${asset.name}" (${asset.duration.toFixed(3)} s long)`);
	if (timelineStart != null && (!Number.isFinite(timelineStart) || timelineStart < 0)) throw invalid('timeline_start must be >= 0');
	const kind = asset.streams.some((s) => s.kind === 'video') ? 'video' : asset.streams.some((s) => s.kind === 'audio') ? 'audio' : 'data';
	const id = newId();
	return edited(
		runEdit(tl, { ...env, lanes: [id] }, (t) => {
			if (trackId) ensureTrackEditable(t, trackId);
			const track = trackId ? t.tracks.find((x) => x.id === trackId)! : defaultTrack(t, kind as Track['kind']);
			if (trackId)
				checkTrackKind(
					track,
					asset.streams.some((s) => s.kind === 'video'),
					asset.streams.some((s) => s.kind === 'audio'),
					'add it to a track of its kind'
				);
			const start = timelineStart ?? track.clips.reduce((m, c) => Math.max(m, c.timeline_start + clipDuration(c)), 0);
			const clip: Clip = { id, asset_id: asset.id, source_in: sourceIn, source_out: sourceOut, timeline_start: start, volume: 1, fade_in: 0, fade_out: 0 };
			track.clips.push(clip);
			track.clips.sort((a, b) => a.timeline_start - b.timeline_start);
			return structuredClone(clip);
		}),
		'Add clip'
	);
}

/** `Project::trim`: new source in/out (and start) for a clip; the partners follow the edge. The points must be
 *  finite, `source_in` at least 0 and `source_out` no further than the asset's footage; the trimmed clip may not
 *  end up on another clip of its track (judged after the ripple, which may make the room). */
export function trim(
	tl: Timeline,
	env: EditEnv,
	clipId: string,
	sourceIn?: number | null,
	sourceOut?: number | null,
	timelineStart?: number | null
): Edited<void> {
	if ([sourceIn, sourceOut, timelineStart].some((v) => v != null && !Number.isFinite(v)))
		throw invalid('source_in, source_out and timeline_start must be finite numbers');
	if (sourceIn != null && sourceIn < 0) throw invalid('source_in must be >= 0');
	return edited(
		runEdit(tl, { ...env, anchors: [clipId], lanes: [clipId] }, (t, notes, carried) => {
			ensureEditable(t, clipId);
			const found = locate(t, clipId);
			if (!found) throw clipNotFound(clipId);
			const [track, ci] = found;
			const clip = track.clips[ci];
			const was = structuredClone(clip);
			if (sourceOut != null) {
				const limit = env.footage.get(clip.asset_id);
				const info = env.asset?.(clip.asset_id);
				if (limit !== undefined && sourceOut > limit + SOURCE_EPS)
					throw invalid(
						`source_out ${sourceOut.toFixed(3)} s is past the end of "${info?.name ?? clip.asset_id}" (${(info?.duration ?? limit).toFixed(3)} s long)`
					);
			}
			if (sourceIn != null) clip.source_in = sourceIn;
			if (sourceOut != null) clip.source_out = sourceOut;
			if (clip.source_out <= clip.source_in) throw invalid('source_out must be greater than source_in');
			// A ramp rides with the footage: a head given up (or taken on) rebases it, so the tail stays put.
			trimRamp(was, clip);
			if (timelineStart != null) {
				clip.timeline_start = Math.max(0, timelineStart);
				track.clips.sort((a, b) => a.timeline_start - b.timeline_start);
			}
			if (env.links) carried.push(...carryExtentEdit(t, clipId, was, env.footage, notes).map((p) => p.id));
		}),
		'Trim clip'
	);
}

/** `Project::cut_clip_range`: a source span out of a clip; never rippled, it closes its own gap. */
export function cutRange(tl: Timeline, env: EditEnv, clipId: string, from: number, to: number): Edited<Clip[]> {
	return edited(
		runEdit(tl, { ...env, ripple: false, anchors: [clipId] }, (t, notes) => {
			ensureEditable(t, clipId);
			return env.links ? cutClipRangeLinked(t, clipId, from, to, notes) : cutClipRange(t, clipId, from, to);
		}),
		'Cut range'
	);
}

/** `Project::restore_source_range`: a cut source range put back where `cutRange` took it out — one `Restore range`
 *  revision that never ripples, the cut's two halves one clip again and its linked partners put back with it.
 *  `trackId` is the track the cut was made on; without it a restore the choice of track would change is refused. */
export function restoreRange(tl: Timeline, env: EditEnv, assetId: string, from: number, to: number, trackId?: string): Edited<Restored> {
	finite('from', from);
	finite('to', to);
	if (env.asset && !env.asset(assetId)) throw new Error(`asset not found: ${assetId}`);
	// The clips the edit names to the sync lock are known before it runs: the plan reads the cut the edit will find.
	const first = planRestore(tl, assetId, from, to, env.links, env.footage, trackId);
	return edited(
		runEdit(tl, { ...env, ripple: false, anchors: restoreAnchors(first), origin: restoreOrigins(first) }, (t, notes) => {
			const plan = planRestore(t, assetId, from, to, env.links, env.footage, trackId);
			return applyRestore(t, plan, notes);
		}),
		'Restore range'
	);
}

/** `Project::ripple_delete`: remove a clip and close its track's gap; never rippled again. */
export function rippleDelete(tl: Timeline, env: EditEnv, clipId: string): Edited<void> {
	return edited(
		runEdit(tl, { ...env, ripple: false, anchors: [clipId] }, (t, notes) => {
			ensureEditable(t, clipId);
			if (env.links) rippleDeleteLinked(t, clipId, notes);
			else rippleDeleteClip(t, clipId);
		}),
		'Ripple delete'
	);
}

// ---- remove / speed / move / reorder ---------------------------------------------

/** `Timeline::remove_clips_linked`: `ids` and every clip linked to one of them, all or nothing —
 *  a partner on a locked track refuses the lot with the error that names the link. */
export function removeClipsLinked(tl: Timeline, ids: readonly string[]): number {
	const named = new Set(ids);
	for (const id of ids) if (locateIndex(tl, id)) unlockedPartners(tl, id, named);
	return removeClipsOn(tl, withLinkPartners(tl, [...ids]));
}

/** `Project::remove_clips`: the clips and their partners, one revision. */
export function removeClips(tl: Timeline, env: EditEnv, ids: readonly string[]): Edited<number> {
	const done = runEdit(tl, { ...env, anchors: ids }, (t) => (env.links ? removeClipsLinked(t, ids) : removeClipsOn(t, [...ids])));
	const n = done.result;
	const label = n === 1 ? (env.ripple ? 'Ripple delete' : 'Remove clip') : `${env.ripple ? 'Ripple delete' : 'Remove'} ${n} clips`;
	return edited(done, label);
}

/** `Project::remove`: a clip with partners is a group removal; one without is a plain remove. */
export function remove(tl: Timeline, env: EditEnv, clipId: string): Edited<number> {
	if (env.links && linkPartners(tl, clipId).length > 0) return removeClips(tl, env, [clipId]);
	const done = runEdit(tl, { ...env, anchors: [clipId] }, (t) => {
		ensureEditable(t, clipId);
		const found = locate(t, clipId)!;
		found[0].clips.splice(found[1], 1);
		return 1;
	});
	return edited(done, 'Remove clip');
}

/** `Project::set_speed`: the clip and its partners retimed by the same ratio. */
export function setSpeed(tl: Timeline, env: EditEnv, clipId: string, speed: number): Edited<Clip> {
	if (!Number.isFinite(speed) || speed === 0) throw invalid('speed must be a non-zero, finite number');
	if (Math.abs(speed) < MIN_SPEED || Math.abs(speed) > MAX_SPEED)
		throw invalid(`speed must be between ${MIN_SPEED}× and ${MAX_SPEED}× (negative to reverse), got ${speed}`);
	return edited(
		runEdit(tl, { ...env, anchors: [clipId] }, (t) => {
			ensureEditable(t, clipId);
			if (env.links) return setSpeedLinked(t, clipId, speed);
			const found = locate(t, clipId);
			if (!found) throw clipNotFound(clipId);
			found[0].clips[found[1]].speed = speed;
			delete found[0].clips[found[1]].speed_ramp;
			return structuredClone(found[0].clips[found[1]]);
		}),
		'Set speed'
	);
}

/** `Project::set_speed_ramp`: the clip (and its partners, on the timeline) given a speed ramp over the same footage —
 *  the length changes, so the ripple and the sync lock follow like a speed change. Empty `keys` clears it; clearing a
 *  clip with no ramp is refused. */
export function setSpeedRamp(tl: Timeline, env: EditEnv, clipId: string, keys: readonly SpeedKey[]): Edited<Clip> {
	const sorted = checkedRamp(keys);
	return edited(
		runEdit(tl, { ...env, anchors: [clipId] }, (t) => {
			ensureEditable(t, clipId);
			return env.links ? setSpeedRampLinked(t, clipId, sorted) : setSpeedRampAlone(t, clipId, sorted);
		}),
		'Set speed ramp'
	);
}

/** `Project::move_clips`: a group move, never rippled; the partners travel by the same Δt. */
export function moveClips(tl: Timeline, env: EditEnv, moves: readonly ClipMove[]): Edited<Clip[]> {
	const done = runEdit(tl, { ...env, ripple: false, anchors: moves.map((m) => m.clip_id) }, (t) => {
		const all = env.links ? withLinkedMoves(t, [...moves]) : [...moves];
		return moveClipsOn(t, all);
	});
	return edited(done, done.result.length === 1 ? 'Move clip' : `Move ${done.result.length} clips`);
}

/** `Project::reorder`: re-lay one track with a clip at a new index; its linked partners follow. */
export function reorder(tl: Timeline, env: EditEnv, trackId: string, clipId: string, newIndex: number): Edited<void> {
	return edited(
		runEdit(tl, { ...env, ripple: false, anchors: [clipId] }, (t) => {
			ensureTrackEditable(t, trackId);
			const track = t.tracks.find((x) => x.id === trackId)!;
			const cur = track.clips.findIndex((c) => c.id === clipId);
			if (cur < 0) throw clipNotFound(clipId);
			const [clip] = track.clips.splice(cur, 1);
			track.clips.splice(Math.min(newIndex, track.clips.length), 0, clip);
			let cursor = 0;
			for (const c of track.clips) {
				c.timeline_start = cursor;
				cursor += clipDuration(c);
			}
		}),
		'Reorder clip'
	);
}

/** `Project::split_remove_clips`: cut clips at a time and drop one side, with their partners. */
export function splitRemoveClips(tl: Timeline, env: EditEnv, cuts: readonly ClipCut[], side: SplitSide): Edited<Clip[]> {
	const what = side === 'left' ? 'Split and remove left' : 'Split and remove right';
	const done = runEdit(tl, { ...env, anchors: cuts.map((c) => c.clip_id) }, (t) => {
		const all = env.links ? withLinkedCuts(t, cuts) : [...cuts];
		return splitRemoveClipsOn(t, all, side);
	});
	return edited(done, done.result.length > 1 ? `${what} (${done.result.length} clips)` : what);
}

// ---- range edits: cut every track, lift, extract, delete a gap ---------------------
// Each is one revision of `Project::edit_named_exact` (`project/range_ops.rs`): they name a time or a range and decide
// their own layout, so the project's ripple mode does not apply to them — a lift must leave its gap whatever the toolbar
// says, an extract and a gap delete close it themselves — while the sync lock and the guard still run. The maths is
// `range-edit.ts`'s.

/** `validate::finite`: refuse a number that is NaN or infinite, naming what it was for. */
function finite(what: string, v: number) {
	if (!Number.isFinite(v)) throw invalid(`${what} must be a finite number`);
}

/** One frame of the cut, in seconds (`one_frame`): the rate it renders at as the edit finds the timeline, held to what
 *  a delivery rate may be so an absurd footage rate cannot make the threshold seconds long. What a range edit takes for
 *  a sliver. */
const oneFrame = (env: EditEnv, t: Timeline): number =>
	1 / Math.min(Math.max(env.frameRate?.(t) ?? 30, MIN_DELIVERY_FPS), MAX_DELIVERY_FPS);

/** `range_edit::clip_name`: what a refusal calls a clip — a title's own name, else its asset's. */
function clipName(env: EditEnv, clip: Clip): string | undefined {
	const g = clip.generator;
	if (g) return (g.name ?? '').trim() || g.template?.name || 'SVG';
	return env.asset?.(clip.asset_id)?.name;
}

/** What a range edit reads besides the timeline (`RangeCtx`). */
const rangeCtx = (env: EditEnv, t: Timeline): RangeCtx => ({
	links: env.links,
	frame: oneFrame(env, t),
	nameOf: (clip) => clipName(env, clip)
});

/** `Project::trimmed_by_lock`: what the sync lock trimmed — every clip that is on both timelines and shorter in `after`
 *  than it was in `editEnd` (the timeline as the model op left it, before the lock ran). */
function trimmedByLock(editEnd: Timeline, after: Timeline): LockTrim[] {
	const was = new Map<string, number>();
	for (const clip of editEnd.tracks.flatMap((t) => t.clips)) was.set(clip.id, clipDuration(clip));
	const out: LockTrim[] = [];
	for (const track of after.tracks) {
		for (const clip of track.clips) {
			const lost = (was.get(clip.id) ?? clipDuration(clip)) - clipDuration(clip);
			if (lost > 1e-6) out.push({ track_id: track.id, track: track.name, clip_id: clip.id, seconds: lost });
		}
	}
	return out;
}

/** `runEdit` for a range edit: the op's own answer, with what the sync lock trimmed after it (`lock_trimmed`) filled in. */
function ranOp<R extends { lock_trimmed: LockTrim[] }>(tl: Timeline, env: EditEnv, op: (t: Timeline) => R) {
	let editEnd = null as Timeline | null;
	const done = runEdit(tl, { ...env, ripple: false }, (t) => {
		const result = op(t);
		editEnd = env.links && hasLinks(t) ? structuredClone(t) : null;
		return result;
	});
	if (editEnd) done.result.lock_trimmed = trimmedByLock(editEnd, done.timeline);
	return done;
}

/** The label of a revision that cut `n` clips: the plain `verb` for one, `(N clips)` appended for more. */
const counted = (verb: string, n: number) => (n <= 1 ? verb : `${verb} (${n} clips)`);

/** `Project::split_all_tracks`: every clip with `at` inside it on the targeted tracks (none named: every unlocked
 *  one), and each partner it has when links are in force, cut there — one `Split all tracks (N clips)` revision. */
export function splitAllTracks(tl: Timeline, env: EditEnv, at: number, tracks?: readonly string[] | null): Edited<CutAll> {
	finite('the cut time', at);
	const done = runEdit(tl, { ...env, ripple: false }, (t) => splitAllTracksOn(t, at, tracks, rangeCtx(env, t)));
	return edited(done, counted('Split all tracks', done.result.cuts.length));
}

/** `Project::lift_range`: `[from, to)` taken off the targeted tracks, the gap left — `Lift range (N clips)`. */
export function liftRange(
	tl: Timeline,
	env: EditEnv,
	from: number,
	to: number,
	tracks?: readonly string[] | null
): Edited<RangeEdit> {
	finite('the start of the range', from);
	finite('the end of the range', to);
	const done = ranOp(tl, env, (t) => liftRangeOn(t, from, to, tracks, rangeCtx(env, t)));
	const r = done.result;
	return edited(done, counted('Lift range', r.removed + r.trimmed + r.split));
}

/** `Project::extract_range`: `[from, to)` taken off the targeted tracks and the gap closed — `Extract range (N clips)`. */
export function extractRange(
	tl: Timeline,
	env: EditEnv,
	from: number,
	to: number,
	tracks?: readonly string[] | null
): Edited<RangeEdit> {
	finite('the start of the range', from);
	finite('the end of the range', to);
	const done = ranOp(tl, env, (t) => extractRangeOn(t, from, to, tracks, rangeCtx(env, t)));
	const r = done.result;
	return edited(done, counted('Extract range', r.removed + r.trimmed + r.split));
}

/** `Project::ripple_delete_gap`: the empty stretch of one track closed, its partners following through the sync lock. */
export function rippleDeleteGap(tl: Timeline, env: EditEnv, trackId: string, at: number): Edited<GapClosed> {
	finite("the gap's time", at);
	return edited(
		ranOp(tl, env, (t) => rippleDeleteGapOn(t, trackId, at)),
		'Ripple delete gap'
	);
}

/** `Project::snap_to_beats`'s re-sync half: `carryLinksSince` over a lane-level retime. */
export function carrySince(tl: Timeline, env: EditEnv, retime: (t: Timeline) => void): Edited<void> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t, notes, carried) => {
			const snapshot = structuredClone(t);
			retime(t);
			if (env.links) carried.push(...carryLinksSince(t, snapshot, env.footage, notes));
		}),
		'Cut to the beat'
	);
}

// ---- detach / reattach / extract / add audio ---------------------------------------

/** `Project::detach_audio`. */
export function detach(tl: Timeline, env: EditEnv, clipId: string): Edited<Detached> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => {
			const clip = clipById(t, clipId);
			if (!clip) throw clipNotFound(clipId);
			return detachAudio(t, clipId, env.hasAudio(clip.asset_id));
		}),
		'Detach audio'
	);
}

/** `Project::detach_audio_clips`: several clips, one revision; a clip that cannot be is skipped. */
export function detachClips(tl: Timeline, env: EditEnv, ids: readonly string[]): Edited<DetachedMany> {
	const done = runEdit(tl, { ...env, ripple: false }, (t) => detachAudioMany(t, ids, env.hasAudio));
	return edited(done, done.result.detached.length === 1 ? 'Detach audio' : `Detach audio (${done.result.detached.length} clips)`);
}

/** `Project::reattach_audio`. */
export function reattach(tl: Timeline, env: EditEnv, clipId: string): Edited<Clip> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => reattachAudio(t, clipId)),
		'Reattach audio'
	);
}

/** `Project::reattach_audio_clips`: several pairs, one revision, all or nothing. */
export function reattachClips(tl: Timeline, env: EditEnv, ids: readonly string[]): Edited<Clip[]> {
	const done = runEdit(tl, { ...env, ripple: false }, (t) => reattachAudioMany(t, ids));
	return edited(done, done.result.length === 1 ? 'Reattach audio' : `Reattach audio (${done.result.length} clips)`);
}

/** `Project::extract_audio`: every clip of the asset on a video track still playing its own
 *  sound is detached; nothing to detach is an error, not a quiet fall-through. */
export function extractAudio(tl: Timeline, env: EditEnv, assetId: string): Edited<DetachedMany> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => {
			const onVideo = t.tracks.filter((x) => x.kind === 'video').flatMap((x) => x.clips).filter((c) => c.asset_id === assetId);
			const sounding = onVideo.filter((c) => c.source_audio !== false).map((c) => c.id);
			if (sounding.length === 0)
				throw invalid(
					onVideo.length === 0
						? 'no clip of this asset is on a video track, so there is no sound of its own to extract — add_asset_audio puts its audio on an audio track'
						: "this asset's sound is already on an audio track"
				);
			return detachAudioMany(t, sounding, () => true);
		}),
		'Extract audio'
	);
}

/** `Project::add_asset_audio`: the asset's whole audio as a clip at the end of the first audio track. */
export function addAssetAudio(tl: Timeline, env: EditEnv, asset: Pick<Asset, 'id' | 'duration'>): Edited<Clip> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => {
			// Every audio track locked, the sound gets one of its own, as a detach does.
			let track = t.tracks.find((x) => x.kind === 'audio' && !x.locked);
			if (!track) {
				track = { id: newId(), kind: 'audio', name: `A${t.tracks.filter((x) => x.kind === 'audio').length + 1}`, clips: [] };
				t.tracks.push(track);
			}
			const start = track.clips.reduce((m, c) => Math.max(m, c.timeline_start + clipDuration(c)), 0);
			const clip: Clip = {
				id: newId(),
				asset_id: asset.id,
				source_in: 0,
				source_out: asset.duration,
				timeline_start: start,
				volume: 1,
				fade_in: 0,
				fade_out: 0
			};
			track.clips.push(clip);
			return structuredClone(clip);
		}),
		'Add audio'
	);
}

/** `Project::link_clips`. */
export function link(tl: Timeline, env: EditEnv, ids: readonly string[]): Edited<string> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => linkClipsOn(t, [...ids])),
		`Link ${ids.length} clips`
	);
}

/** `Project::unlink_clips`. */
export function unlink(tl: Timeline, env: EditEnv, ids: readonly string[]): Edited<number> {
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => unlinkClipsOn(t, [...ids])),
		'Unlink clips'
	);
}

// ---- paste -----------------------------------------------------------------------

/** One clipboard entry: the clip's data plus the track it should land on. */
export interface PastePlacement {
	track_id: string;
	clip: Clip;
}

/** `Project::insert_clips`: copies of `placements`, the earliest landing at `at`, each with a new
 *  id; all or nothing — a copy that would overlap what is there or another copy refuses the lot.
 *  A copy of a linked *group* is linked to its fellow copies under a fresh id, and a picture
 *  copy left without its sound gets its own back (see `pasteLinks`). Never rippled. */
export function insertClips(
	tl: Timeline,
	env: EditEnv,
	placements: readonly PastePlacement[],
	at: number,
	checkKind = true
): Edited<Clip[]> {
	if (placements.length === 0) throw invalid('no clips to insert');
	const where = Math.max(at, 0);
	const base = Math.min(...placements.map((p) => p.clip.timeline_start));
	return edited(
		runEdit(tl, { ...env, ripple: false }, (t) => {
			const kindOf = (id: string) => t.tracks.find((x) => x.id === id)?.kind;
			const fresh = pasteLinks(
				placements.map((p) => {
					const kind = kindOf(p.track_id);
					return { clip: p.clip, kind: kind ?? 'video' };
				})
			);
			const staged: { ti: number; clip: Clip }[] = placements.map((p) => {
				ensureTrackEditable(t, p.track_id);
				const ti = t.tracks.findIndex((x) => x.id === p.track_id);
				// A clip only on a track it can play on: a picture (a title is one) on video, sound on audio — judged
				// where the asset's streams are known, as `Project::insert_clips` does (a duplicate does not ask).
				if (checkKind) {
					const streams = p.clip.generator ? undefined : env.asset?.(p.clip.asset_id)?.streams;
					const picture = p.clip.generator ? true : streams ? streams.some((x) => x.kind === 'video') : true;
					const sound = p.clip.generator ? false : streams ? streams.some((x) => x.kind === 'audio') : true;
					checkTrackKind(t.tracks[ti], picture, sound, 'paste it on a track of its kind');
				}
				const copy: Clip = JSON.parse(JSON.stringify(p.clip));
				copy.id = newId();
				copy.timeline_start = where + (p.clip.timeline_start - base);
				fresh(p.clip, copy, t.tracks[ti].kind);
				return { ti, clip: copy };
			});
			staged.forEach(({ ti, clip }, i) => {
				const [start, end] = [clip.timeline_start, clip.timeline_start + clipDuration(clip)];
				const hitsExisting = t.tracks[ti].clips.some((c) => start < c.timeline_start + clipDuration(c) && c.timeline_start < end);
				const hitsSibling = staged.some(
					(o, j) => j !== i && o.ti === ti && start < o.clip.timeline_start + clipDuration(o.clip) && o.clip.timeline_start < end
				);
				if (hitsExisting || hitsSibling) throw invalid('pasted clips would overlap existing clips — move the playhead to free space');
			});
			for (const { ti, clip } of staged) {
				t.tracks[ti].clips.push(clip);
				t.tracks[ti].clips.sort((a, b) => a.timeline_start - b.timeline_start);
			}
			return staged.map((x) => structuredClone(x.clip));
		}),
		'Insert clips'
	);
}

/** `Project::duplicate_clips`: `insertClips` of the named clips, each staying on its track. */
export function duplicateClips(tl: Timeline, env: EditEnv, ids: readonly string[], at: number): Edited<Clip[]> {
	const placements = ids.map((id) => {
		const found = locate(tl, id);
		if (!found) throw clipNotFound(id);
		return { track_id: found[0].id, clip: structuredClone(found[0].clips[found[1]]) };
	});
	return insertClips(tl, env, placements, at, false);
}

/** What pasting does to link ids and to a detached picture's sound (`Project::insert_clips`).
 *  A copy is a new clip, so it cannot share a group with its original — but copies of a linked
 *  *group* are linked to each other under a fresh id, and a copy whose partner was not pasted
 *  with it is unlinked. A muted picture is silent *because* its sound plays from its partner:
 *  pasted without a partner that carries the same footage's audio it gets its own sound back.
 *  Returns what to call on each `[original, copy, copy's track kind]` after the copies exist. */
export function pasteLinks(
	originals: readonly { clip: Clip; kind: Track['kind'] }[]
): (original: Clip, copy: Clip, kind: Track['kind']) => void {
	const members = new Map<string, number>();
	for (const { clip } of originals) if (clip.link_id) members.set(clip.link_id, (members.get(clip.link_id) ?? 0) + 1);
	const fresh = new Map<string, string>();
	for (const [link, n] of members) if (n >= 2) fresh.set(link, newId());
	// Which `(fresh link, asset)` pairs have an audio-track copy carrying them.
	const carriers = new Set<string>();
	for (const { clip, kind } of originals) {
		const next = clip.link_id ? fresh.get(clip.link_id) : undefined;
		if (kind === 'audio' && next) carriers.add(`${next}|${clip.asset_id}`);
	}
	return (original, copy, kind) => {
		const next = original.link_id ? fresh.get(original.link_id) : undefined;
		if (next) copy.link_id = next;
		else delete copy.link_id;
		if (kind === 'video' && copy.source_audio === false && !(next && carriers.has(`${next}|${copy.asset_id}`))) {
			delete copy.source_audio;
		}
	};
}

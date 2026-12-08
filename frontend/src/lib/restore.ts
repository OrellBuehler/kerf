// Putting a cut source range back — the faithful TS mirror of kerf-core's `model/restore.rs`
// (`Timeline::restore_plan` / `apply_restore`): the inverse of `cutClipRangeLinked`. Pure; used by the
// browser harness in `api.ts` and by the transcript panel, which asks `planRestore` whether a cut can come
// back before it offers to. The desktop app asks the backend, which applies these very rules, and
// `links-corpus.test.ts` replays what it did.
//
// A cut leaves two pieces of one clip side by side, whose footage stops at one point and starts again at a
// later one. The range comes back next to the footage that is still there: the piece before grows to its end,
// the piece after grows back to its start, and both together become one clip again. The track of those pieces
// is the first one that has them (the track the transcript names); everything after the seam on it moves later
// by the length the range plays for, and on the other tracks only what the cut moved goes back — the linked
// pieces of the same cut, then the linked clips after them through the sync lock. Never rippled.
//
// What it refuses is whatever the cut would not have left, because putting it back would be a guess: a clip
// reversed, at another speed, ramped, animated or generated; two pieces that differ in more than a cut's marks;
// a partner not cut the same way; another track ending or beginning at the range without being part of the cut;
// a clip that would run into one it is not linked to; footage that does not reach; a locked track. Every
// refusal is a plan's, decided before anything changes.

import { formatTime as fmtTime } from './diff';
import { ADJACENT_EPS, type SourceLimits } from './edit-modes';
import { clipById, clipNotFound, invalid, linkPartners, locateIndex, lockedPartner } from './link-groups';
import { conformLinks, DIFF_EPS } from './ripple';
import { clipDuration, isRamped, isReversed } from './speed-ramp';
import type { Clip, Restored, Timeline, Track } from './types';

/** How close a clip's edge is to the range's for the range to be next to it, and a seam's two sides to be side by
 *  side (`SEAM`). */
const SEAM = ADJACENT_EPS;

/** How much of the range a clip may show before it counts as still on the timeline (`SHOWN`): a cut leaves float
 *  slivers, and a sliver is not footage. */
export const SHOWN = 1e-6;

/** What a cut leaves of the clip it was made in, and nothing else: these differ between its two pieces (`MARKS`). */
const MARKS = ['id', 'link_id', 'source_in', 'source_out', 'timeline_start', 'fade_in', 'fade_out', 'transition_in'] as const;

/** Which clips of a seam the range is next to. */
export type RestoreSide = 'before' | 'after' | 'both';

/** The pieces of one track a restore works on: the clip before the cut and the clip after it. */
interface Seam {
	before?: string;
	after?: string;
}

/** What a restore will do, decided on a timeline by `planRestore`. */
export interface RestorePlan {
	from: number;
	to: number;
	side: RestoreSide;
	/** How long the range plays for, in timeline seconds: how far everything after the seam moves. */
	seconds: number;
	/** Where the seam is on the timeline. */
	at: number;
	named: Seam;
	partners: Seam[];
	/** The clips of the cut's later half that stay clips of their own and join the clip it comes back into. */
	survivors: string[];
	links: boolean;
}

/** The clip that grows on the named track: what the sync lock takes as the one the edit named. */
export const namedClip = (plan: RestorePlan): string => (plan.side === 'after' ? plan.named.after : plan.named.before)!;

/** The clips an edit that runs this plan names to the sync lock (`RestorePlan::anchors`). */
export const restoreAnchors = (plan: RestorePlan): string[] => [namedClip(plan), ...plan.survivors];

const endOf = (c: Clip) => c.timeline_start + clipDuration(c);
const windowOf = (c: Clip): [number, number] => [Math.min(c.source_in, c.source_out), Math.max(c.source_in, c.source_out)];

/** Whether a clip carries any animation: a cut re-times it onto the piece after the cut, which cannot be undone. */
const animated = (c: Clip) =>
	(c.keyframes?.length ?? 0) > 0 || (c.channels?.length ?? 0) > 0 || (c.behaviors?.length ?? 0) > 0 || (c.reframe?.keyframes?.length ?? 0) > 0;

/** Two JSON values as `serde_json` would compare them: objects by their keys (an absent key and a `null` are the
 *  same), arrays in order. */
function same(a: unknown, b: unknown): boolean {
	if (a === b) return true;
	if (a == null || b == null) return a == null && b == null;
	if (typeof a !== 'object' || typeof b !== 'object') return false;
	if (Array.isArray(a) || Array.isArray(b)) {
		return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((x, i) => same(x, b[i]));
	}
	const [x, y] = [a as Record<string, unknown>, b as Record<string, unknown>];
	const keys = new Set([...Object.keys(x), ...Object.keys(y)]);
	for (const k of keys) if (!same(x[k], y[k])) return false;
	return true;
}

/** Whether two clips look and sound alike, their cut marks aside (`look(a) == look(b)`). */
function alike(a: Clip, b: Clip): boolean {
	const [x, y] = [{ ...a } as Record<string, unknown>, { ...b } as Record<string, unknown>];
	for (const k of MARKS) {
		delete x[k];
		delete y[k];
	}
	return same(x, y);
}

/** What stands between `c` and being put back exactly, or nothing (`plain`). */
function plain(c: Clip, track: Track) {
	const why = c.generator
		? 'is a generated clip'
		: isReversed(c)
			? 'plays in reverse'
			: isRamped(c)
				? 'has a speed ramp'
				: Math.abs((c.speed ?? 1) - 1) > 1e-9
					? 'plays at another speed'
					: animated(c)
						? 'is animated'
						: null;
	if (why)
		throw invalid(
			`the clip on ${track.name} ${why}, and a cut in a clip that does not play plainly forward at normal speed cannot be put back exactly`
		);
}

/** The refusal for a linked clip that runs through the place the cut was. */
const through = (track: Track, c: Clip) =>
	invalid(`the linked clip on ${track.name} runs through the cut at ${fmtTime(c.timeline_start)}, so the cut is not what it was`);

const reach = (footage: SourceLimits, c: Clip) => footage.get(c.asset_id) ?? Infinity;

type Site = [number, string[], string[]];

/** The clips of `asset` on track `ti` whose footage ends where `from` is, and whose footage starts where `to` is. */
function nextTo(timeline: Timeline, ti: number, asset: string, from: number, to: number): [string[], string[]] {
	const before: string[] = [];
	const after: string[] = [];
	for (const c of timeline.tracks[ti].clips.filter((x) => x.asset_id === asset)) {
		const [lo, hi] = windowOf(c);
		if (Math.abs(hi - from) <= SEAM) before.push(c.id);
		if (Math.abs(lo - to) <= SEAM) after.push(c.id);
	}
	return [before, after];
}

/**
 * Decide a restore of `[from, to]` of `asset`'s footage on `timeline`, or say why it cannot be done exactly
 * (`Timeline::restore_plan`). With `links` off only the named track's pieces are put back and nothing else is
 * looked at. `footage` is how far each asset's footage reaches. Changes nothing; throws the refusal.
 */
export function planRestore(timeline: Timeline, asset: string, from: number, to: number, links: boolean, footage: SourceLimits): RestorePlan {
	if (!Number.isFinite(from) || !Number.isFinite(to)) throw invalid('the range to restore must have finite ends');
	if (to < from - DIFF_EPS) throw invalid(`the range to restore ends (${fmtTime(to)}) before it starts (${fmtTime(from)})`);
	if (to - from <= DIFF_EPS) throw invalid('the range to restore is empty');
	let any = false;
	for (const track of timeline.tracks) {
		for (const c of track.clips.filter((x) => x.asset_id === asset)) {
			any = true;
			const [lo, hi] = windowOf(c);
			if (Math.min(to, hi) - Math.max(from, lo) > SHOWN)
				throw invalid(
					`${track.name} still shows part of that range at ${fmtTime(c.timeline_start)}: only footage that is missing from the timeline can be put back`
				);
		}
	}
	if (!any) throw invalid('no clip of that footage is on the timeline, so there is nothing to put the range back next to');

	const sites: Site[] = timeline.tracks
		.map((_, ti): Site => [ti, ...nextTo(timeline, ti, asset, from, to)])
		.filter(([, b, a]) => b.length > 0 || a.length > 0);
	if (sites.length === 0)
		throw invalid(
			'no clip ends where that range starts or begins where it ends: a range comes back next to footage that is still on the timeline, from one end of the cut'
		);
	const [ti, before, after] = sites[0];
	const track = timeline.tracks[ti];
	for (const [what, ids] of [
		['end', before],
		['begin', after]
	] as const) {
		if (ids.length > 1) throw invalid(`${ids.length} clips on ${track.name} ${what} at that range, so it is not clear which one it belongs to`);
	}
	if (track.locked) throw invalid(`track ${track.name} is locked`);
	const b = before.length > 0 ? clipById(timeline, before[0]) : undefined;
	const a = after.length > 0 ? clipById(timeline, after[0]) : undefined;
	for (const c of [b, a]) if (c) plain(c, track);

	let side: RestoreSide;
	let seconds: number;
	let at: number;
	if (b && a) {
		if (Math.abs(a.timeline_start - endOf(b)) > SEAM)
			throw invalid(
				`the clip before the cut and the clip after it are not side by side on ${track.name}, so it is not clear which cut this is`
			);
		if (!alike(b, a))
			throw invalid(
				`the clips either side of the cut on ${track.name} differ (volume, effects, colour or the like), and putting it back would have to pick one`
			);
		if (Math.abs(b.fade_out) > DIFF_EPS || Math.abs(a.fade_in) > DIFF_EPS || a.transition_in)
			throw invalid(`the clips either side of the cut on ${track.name} carry a fade or a transition at it — take that off first`);
		[side, seconds, at] = ['both', a.source_in - b.source_out, endOf(b)];
	} else if (b) {
		if (to > reach(footage, b) + SEAM) throw invalid(`the footage ends at ${fmtTime(reach(footage, b))}: the range reaches past it`);
		[side, seconds, at] = ['before', to - b.source_out, endOf(b)];
	} else {
		if (from < -SEAM) throw invalid('the range starts before the footage does');
		[side, seconds, at] = ['after', a!.source_in - from, a!.timeline_start];
	}
	if (seconds <= DIFF_EPS) throw invalid('there is nothing between the clips to put back');
	const plan: RestorePlan = {
		from,
		to,
		side,
		seconds,
		at,
		named: { before: b?.id, after: a?.id },
		partners: [],
		survivors: [],
		links
	};
	if (links) planPartners(timeline, plan, ti, footage, sites);
	return plan;
}

/** The partners of the pieces a restore is named on: what the cut took out of their tracks too (`plan_partners`). */
function planPartners(timeline: Timeline, plan: RestorePlan, named: number, footage: SourceLimits, sites: Site[]) {
	const { at: s, seconds: amount, side } = plan;
	const trackOf = (id: string) => locateIndex(timeline, id)![0];
	// The cut's two halves: what stayed before it kept the group, what came after got a new one.
	const lefts = new Map<number, string>();
	const rights = new Map<number, string>();
	if (plan.named.before) for (const id of linkPartners(timeline, plan.named.before)) lefts.set(trackOf(id), id);
	if (plan.named.after) for (const id of linkPartners(timeline, plan.named.after)) rights.set(trackOf(id), id);
	const lanes = [...new Set([...lefts.keys(), ...rights.keys()].filter((t) => t !== named))].sort((x, y) => x - y);
	const claimed = new Set<string>([plan.named.before, plan.named.after].filter((x): x is string => !!x));
	for (const ti of lanes) {
		const track = timeline.tracks[ti];
		const l = lefts.has(ti) ? clipById(timeline, lefts.get(ti)!) : undefined;
		const r = rights.has(ti) ? clipById(timeline, rights.get(ti)!) : undefined;
		// Where the partner's pieces stand against the seam: touching it, or wholly to one side.
		const touchesL = !!l && Math.abs(endOf(l) - s) <= SEAM;
		const touchesR = !!r && Math.abs(r.timeline_start - s) <= SEAM;
		if (l && !touchesL && endOf(l) > s) throw through(track, l);
		if (r && !touchesR && r.timeline_start < s) throw through(track, r);
		const needsL = side !== 'after';
		const needsR = side !== 'before';
		const found = (touchesL || !needsL) && (touchesR || !needsR) && (touchesL || touchesR);
		const seam: Seam = {};
		if (found) {
			for (const c of [needsL ? l : undefined, needsR ? r : undefined]) if (c) plain(c, track);
			if (track.locked) throw lockedPartner(track);
			if (side === 'before') {
				const c = l!;
				if (c.source_out + amount > reach(footage, c) + SEAM)
					throw invalid(`the footage of the linked clip on ${track.name} does not reach far enough to put the range back`);
				seam.before = c.id;
			} else if (side === 'after') {
				const c = r!;
				if (c.source_in - amount < -SEAM)
					throw invalid(`the footage of the linked clip on ${track.name} does not reach far enough back to put the range back`);
				seam.after = c.id;
			} else {
				const [c, d] = [l!, r!];
				if (c.asset_id !== d.asset_id || Math.abs(d.source_in - c.source_out - amount) > SEAM)
					throw invalid(`the linked clip on ${track.name} was cut at another stretch than this one, so it cannot be put back with it`);
				if (!alike(c, d))
					throw invalid(`the two halves of the linked clip on ${track.name} differ, and putting it back would have to pick one`);
				if (Math.abs(c.fade_out) > DIFF_EPS || Math.abs(d.fade_in) > DIFF_EPS || d.transition_in)
					throw invalid(`the linked clip on ${track.name} carries a fade or a transition at the cut — take that off first`);
				seam.before = c.id;
				seam.after = d.id;
			}
			for (const id of [seam.before, seam.after]) if (id) claimed.add(id);
			plan.partners.push(seam);
		} else if ((touchesL && needsL) || (touchesR && needsR)) {
			throw invalid(
				`the linked clip on ${track.name} was not cut the way the one on ${timeline.tracks[named].name} was, so it cannot be put back with it`
			);
		} else if (side === 'both') {
			// Wholly before the cut, or wholly after it: the clips after join the one the cut closes.
			if (r) plan.survivors.push(r.id);
		}
	}
	// Another track next to the range, not part of this cut: it is not clear it should come back too.
	for (const [ti, before, after] of sites) {
		if (ti === named) continue;
		if ([...before, ...after].some((id) => !claimed.has(id)))
			throw invalid(
				`${timeline.tracks[ti].name} also has a clip next to that range which is not linked to this cut, so it is not clear whether it should come back too`
			);
	}
}

/**
 * Carry out a plan on `timeline`, or leave it exactly as it was and say why not (`Timeline::apply_restore`).
 * `notes` collects the tracks whose sound the sync lock trimmed to make room.
 */
export function applyRestore(timeline: Timeline, plan: RestorePlan, notes: string[] = []): Restored {
	const before = structuredClone(timeline);
	const next = structuredClone(timeline);
	const { seconds: amount, side } = plan;
	const named = namedClip(plan);
	const namedClipNow = clipById(next, named);
	if (!namedClipNow) throw clipNotFound(named);
	const asset = namedClipNow.asset_id;
	const [ti] = locateIndex(next, named)!;
	const oldEnd = endOf(namedClipNow);

	// Everything after the seam on the named track makes room.
	for (const c of next.tracks[ti].clips) if (c.id !== named && c.timeline_start >= oldEnd - SEAM) c.timeline_start += amount;
	const seams: Seam[] = [plan.named, ...plan.partners];
	const grown: string[] = [];
	seams.forEach((seam, n) => {
		// The named track's pieces grow to the range's own ends; a partner's by the same length.
		if (side === 'before') {
			const c = clipById(next, seam.before!)!;
			c.source_out = n === 0 ? plan.to : c.source_out + amount;
			grown.push(c.id);
		} else if (side === 'after') {
			const c = clipById(next, seam.after!)!;
			c.source_in = n === 0 ? plan.from : c.source_in - amount;
			grown.push(c.id);
		} else {
			const reaches = clipById(next, seam.after!)!.source_in;
			const c = clipById(next, seam.before!)!;
			c.source_out = reaches;
			grown.push(c.id);
		}
	});
	// The linked clips after the seam follow the named track (the cut moved them with it).
	if (plan.links) conformLinks(next, before, new Set([named]), new Map(), undefined, notes);
	// Two halves become one clip again.
	if (side === 'both') {
		const gone = new Set<string>();
		for (const seam of seams) {
			const tail = clipById(next, seam.after!)!;
			const c = clipById(next, seam.before!)!;
			c.source_out = tail.source_out;
			c.fade_out = tail.fade_out;
			gone.add(tail.id);
		}
		for (const track of next.tracks) track.clips = track.clips.filter((c) => !gone.has(c.id));
		// What was linked to the second half is linked to the clip now: the group the first half kept, or — when it
		// had none left — the one the second half's partners were given.
		const group =
			clipById(next, plan.named.before!)?.link_id ?? plan.survivors.map((id) => clipById(next, id)?.link_id).find((l) => !!l) ?? undefined;
		for (const id of [...plan.survivors, plan.named.before!]) {
			const c = clipById(next, id);
			if (!c) continue;
			if (group) c.link_id = group;
			else delete c.link_id;
		}
	}
	for (const track of next.tracks) track.clips.sort((x, y) => x.timeline_start - y.timeline_start);
	// The clips that grew must not sit on anything they did not already overlap.
	const over = (p: Clip, q: Clip) => Math.min(endOf(p), endOf(q)) - Math.max(p.timeline_start, q.timeline_start);
	for (const id of grown) {
		const [lane] = locateIndex(next, id)!;
		const x = clipById(next, id)!;
		for (const y of next.tracks[lane].clips.filter((c) => c.id !== x.id)) {
			const [p, q] = [clipById(before, x.id), clipById(before, y.id)];
			const was = p && q ? Math.max(over(p, q), 0) : 0;
			if (over(x, y) > SEAM && over(x, y) > was + SEAM)
				throw invalid(
					`putting it back would lay footage on another clip on ${next.tracks[lane].name} at ${fmtTime(Math.max(y.timeline_start, x.timeline_start))} — move that clip first`
				);
		}
	}
	const clips = grown.flatMap((id) => {
		const c = clipById(next, id);
		return c ? [structuredClone(c)] : [];
	});
	timeline.tracks = next.tracks;
	return { asset_id: asset, from: plan.from, to: plan.to, seconds: amount, closed: side === 'both', clips };
}

/** `Timeline::restore_source_range_linked`: `planRestore` then `applyRestore`. */
export function restoreSourceRangeLinked(
	timeline: Timeline,
	asset: string,
	from: number,
	to: number,
	links: boolean,
	footage: SourceLimits,
	notes: string[] = []
): Restored {
	return applyRestore(timeline, planRestore(timeline, asset, from, to, links, footage), notes);
}

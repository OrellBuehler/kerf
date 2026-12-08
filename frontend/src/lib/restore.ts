// Putting a cut source range back — the faithful TS mirror of kerf-core's `model/restore.rs`
// (`Timeline::restore_plan` / `apply_restore`): the inverse of `cutClipRangeLinked`. Pure; used by the
// browser harness in `api.ts` and by the transcript panel, which asks `planRestore` whether a cut can come
// back before it offers to. The desktop app asks the backend, which applies these very rules, and
// `links-corpus.test.ts` replays what it did.
//
// A cut leaves two pieces of one clip side by side, whose footage stops at one point and starts again at a
// later one. The range comes back next to the footage that is still there: the piece before grows to its end,
// the piece after grows back to its start, and both together become one clip again. The track of those pieces
// is the one the caller names (`track`); without a name, when more than one track carries them, the restore is
// done on each in turn and goes through only if they all leave the timeline the same. Everything after the seam
// on the named track moves later by the length the range plays for, and on the other tracks only what the cut
// moved goes back — the linked pieces of the same cut, then the linked clips after them through the sync lock.
// Never rippled.
//
// A cut in the middle of a clip is put back exactly. One at a clip's edge cannot say how far a partner reached
// before it: the range comes back on the clip and on its linked partners of the same footage in step with it,
// and those partners are reported (`edge_partners`); a partner of other footage, or out of step, is refused.
//
// What it refuses is whatever the cut would not have left, because putting it back would be a guess: a clip
// reversed, at another speed, ramped or generated; animation the cut re-timed and cannot give back; two pieces
// that differ in more than a cut's marks; a partner not cut the same way; another track ending or beginning at
// the range without being part of the cut; a clip that would run into one it is not linked to; footage that does
// not reach; a locked track. Every refusal is a plan's, decided before anything changes.

import { formatTime as fmtTime } from './diff';
import { ADJACENT_EPS, rebaseAnimation, type SourceLimits } from './edit-modes';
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
	/** Set when the restore was not named on a track and every track it could have been named on leaves the timeline the
	 *  same: the clips grown at an edge that *any* of them would report (`RestorePlan::agreed`). */
	agreed?: string[];
}

/** The clip that grows on the named track: what the sync lock takes as the one the edit named. */
export const namedClip = (plan: RestorePlan): string => (plan.side === 'after' ? plan.named.after : plan.named.before)!;

/** The clips an edit that runs this plan names to the sync lock (`RestorePlan::anchors`). */
export const restoreAnchors = (plan: RestorePlan): string[] => [namedClip(plan), ...plan.survivors];

/** The pieces the restore puts together out of two, and the one the sync lock judges each by (`RestorePlan::origins`):
 *  a partner cut in two at the edge of the named clip comes back as its first half, which never took part in the
 *  cut's link, while the second half did and moved with the named clip. */
export const restoreOrigins = (plan: RestorePlan): Map<string, string> =>
	new Map(plan.side === 'after' ? plan.partners.filter((s) => s.before && s.after).map((s): [string, string] => [s.before!, s.after!]) : []);

const endOf = (c: Clip) => c.timeline_start + clipDuration(c);
const windowOf = (c: Clip): [number, number] => [Math.min(c.source_in, c.source_out), Math.max(c.source_in, c.source_out)];

/** Whether a clip carries any animation: a cut re-times it onto the piece after the cut, which cannot be undone. */
const animated = (c: Clip) =>
	(c.keyframes?.length ?? 0) > 0 || (c.channels?.length ?? 0) > 0 || (c.behaviors?.length ?? 0) > 0 || (c.reframe?.keyframes?.length ?? 0) > 0;

/** Two JSON values as `same` in the engine compares them: numbers to within the rounding of re-timing a key twice,
 *  objects by their keys (an absent key and a `null` are the same), arrays in order. */
function same(a: unknown, b: unknown): boolean {
	if (a === b) return true;
	if (a == null || b == null) return a == null && b == null;
	if (typeof a === 'number' && typeof b === 'number') return Math.abs(a - b) <= 1e-9 * Math.max(Math.abs(a), Math.abs(b), 1);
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

/** Whether `tail` is what a cut leaves of the clip `head` is the start of (`tail_of`): the same clip but for the
 *  marks, and its animation re-timed by the footage before it, as the cut does. The head keeps the whole of the
 *  animation, which is why putting two halves together is exact and a tail alone cannot be put back. */
function tailOf(head: Clip, tail: Clip): boolean {
	const expected = structuredClone(head);
	rebaseAnimation(expected, tail.source_in - head.source_in);
	return alike(expected, tail);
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
					: null;
	if (why)
		throw invalid(
			`the clip on ${track.name} ${why}, and a cut in a clip that does not play plainly forward at normal speed cannot be put back exactly`
		);
}

/** The refusal for animation on the clip after the range, with nothing before it (`animation_lost`): the cut re-timed its keys
 *  onto what was left and dropped the ones before the cut, which only the clip before the cut still holds. */
const animationLost = (track: Track) =>
	invalid(
		`the clip on ${track.name} is animated, and the cut re-timed its keys onto what was left and took the ones before the cut with it, so putting the range back in front of it cannot restore them exactly: if more of the cut is missing before this range, restore that first (the clip before the cut keeps its animation), otherwise undo the cut instead`
	);

/** Whether a partner's piece `p` sits where a mirrored cut leaves it next to the named clip's piece `n` (`in_step`). */
const inStep = (n: Clip, p: Clip) =>
	n.asset_id === p.asset_id && Math.abs(n.source_in - n.timeline_start - (p.source_in - p.timeline_start)) <= SEAM;

/** The refusal for a partner at a clip's edge that is of other footage than the clip, or out of step with it. */
const outOfStep = (track: Track) =>
	invalid(
		`the linked clip on ${track.name} is of other footage than the clip the range comes back in, or is not in step with it, so how much of it the cut took cannot be told from what is left: undo the cut instead`
	);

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
 * looked at. `footage` is how far each asset's footage reaches. `track` names the track the cut was made on; without
 * it, when more than one track carries the pieces, the restore must leave the timeline the same whichever of them
 * it is named on, or it is refused and asks. Changes nothing; throws the refusal.
 */
export function planRestore(
	timeline: Timeline,
	asset: string,
	from: number,
	to: number,
	links: boolean,
	footage: SourceLimits,
	track?: string
): RestorePlan {
	if (!Number.isFinite(from) || !Number.isFinite(to)) throw invalid('the range to restore must have finite ends');
	if (to < from - DIFF_EPS) throw invalid(`the range to restore ends (${fmtTime(to)}) before it starts (${fmtTime(from)})`);
	if (to - from <= DIFF_EPS) throw invalid('the range to restore is empty');
	let any = false;
	for (const t of timeline.tracks) {
		for (const c of t.clips.filter((x) => x.asset_id === asset)) {
			any = true;
			const [lo, hi] = windowOf(c);
			if (Math.min(to, hi) - Math.max(from, lo) > SHOWN)
				throw invalid(
					`${t.name} still shows part of that range at ${fmtTime(c.timeline_start)}: only footage that is missing from the timeline can be put back`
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
	const planOn = (site: Site) => planNamed(timeline, site, from, to, links, footage, sites);
	if (track !== undefined) {
		const ti = timeline.tracks.findIndex((t) => t.id === track);
		if (ti < 0) throw new Error(`track not found: ${track}`);
		const site = sites.find((x) => x[0] === ti);
		if (!site) throw invalid(`${timeline.tracks[ti].name} has no clip next to that range, so the cut cannot have been made on it`);
		return planOn(site);
	}
	if (sites.length === 1) return planOn(sites[0]);
	// Several tracks carry the pieces. The one the cut was named on is where everything after it moved by the range,
	// linked or not; on the others only the linked clips did. So each is tried, on a copy.
	const done: { site: number; plan: RestorePlan; tracks: Track[]; restored: Restored }[] = [];
	const failed: { site: number; error: unknown }[] = [];
	sites.forEach((site, k) => {
		try {
			const plan = planOn(site);
			const next = structuredClone(timeline);
			const restored = applyRestore(next, plan, []);
			done.push({ site: k, plan, tracks: next.tracks, restored });
		} catch (error) {
			failed.push({ site: k, error });
		}
	});
	const name = (k: number) => timeline.tracks[sites[k][0]].name;
	// Nothing can be done on any of them: the reason is theirs — the same one if they agree, else the first track's, with
	// the track named (what the others say is about other tracks).
	if (done.length === 0) {
		const [{ site, error }, ...rest] = failed;
		throw rest.every((f) => messageOf(f.error) === messageOf(error)) ? error : asCutOn(name(site), error);
	}
	// Two or more can, and they leave the timeline differently: only the caller knows which. (The text is true of
	// exactly this case, so it is given for no other.)
	if (!done.every((d) => same(d.tracks, done[0].tracks)))
		throw invalid(
			`the cut could have been made on ${done.map((d) => name(d.site)).join(' or ')}, and the clips after it that are not linked to it end up in different places depending on which: say which track it was made on, or undo the cut instead`
		);
	// Some can and some cannot: what the ones that cannot would have left is not known (a track can be locked, a half edited
	// or a partner linked elsewhere after the cut), so what the others do is not taken for it.
	if (failed.length > 0) throw asCutOn(name(failed[0].site), failed[0].error, done.map((d) => name(d.site)));
	// Every track agrees on the timeline, but not on which clips are the named one: the answer reports all of them.
	const flagged: string[] = [];
	for (const d of done) for (const id of d.restored.edge_partners) if (!flagged.includes(id)) flagged.push(id);
	return { ...done[0].plan, agreed: flagged };
}

const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** A refusal said of the restore as a cut made on `track`, when it is one of several the cut could have been made on
 *  (`as_cut_on`): the reason, with the track it is for named — unless the sentence names it already; `ok` are the tracks it
 *  would be put back on, when there are some. */
function asCutOn(track: string, e: unknown, ok?: string[]): unknown {
	const m = messageOf(e);
	const prefix = 'invalid argument: ';
	if (!m.startsWith(prefix)) return e;
	const why = m.slice(prefix.length);
	if (!ok) return names(why, track) ? e : invalid(`if the cut was made on ${track}: ${why}`);
	return invalid(`if the cut was made on ${track}: ${why} (made on ${ok.join(' or ')} it would be put back: name the track it was made on, or undo the cut instead)`);
}

/** Whether `text` names the track `name`: as a whole word (`V1` is not in `V10`). */
function names(text: string, name: string): boolean {
	const word = /[\p{L}\p{N}]/u;
	for (let at = text.indexOf(name); at >= 0; at = text.indexOf(name, at + 1)) {
		const [before, after] = [text.slice(0, at), text.slice(at + name.length)];
		const prev = Array.from(before).pop();
		const next = Array.from(after)[0];
		if (!(prev && word.test(prev)) && !(next && word.test(next))) return true;
	}
	return false;
}

/** A restore named on the track of `site`: its pieces, and what the cut did to the tracks they are linked to (`plan_on`). */
function planNamed(timeline: Timeline, site: Site, from: number, to: number, links: boolean, footage: SourceLimits, sites: Site[]): RestorePlan {
	const [ti, before, after] = site;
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
		if (!tailOf(b, a))
			throw invalid(
				`the clips either side of the cut on ${track.name} differ (volume, effects, colour, animation or the like), and putting it back would have to pick one`
			);
		if (Math.abs(b.fade_out) > DIFF_EPS || Math.abs(a.fade_in) > DIFF_EPS || a.transition_in)
			throw invalid(`the clips either side of the cut on ${track.name} carry a fade or a transition at it — take that off first`);
		[side, seconds, at] = ['both', a.source_in - b.source_out, endOf(b)];
	} else if (b) {
		if (to > reach(footage, b) + SEAM) throw invalid(`the footage ends at ${fmtTime(reach(footage, b))}: the range reaches past it`);
		[side, seconds, at] = ['before', to - b.source_out, endOf(b)];
	} else {
		if (from < -SEAM) throw invalid('the range starts before the footage does');
		if (animated(a!)) throw animationLost(track);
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
	if (links) planPartners(timeline, plan, ti, sites);
	return plan;
}

/** The other half of a partner's clip, when the cut at the named clip's edge cut the partner in two (`other_half`):
 *  the piece of `lane` that touches the seam from the far side of `c`, which the cut left alone, so nothing links it
 *  to the named clip. It is put back together with `c` only when that is the cut undone and nothing else is attached
 *  to it. */
function otherHalf(timeline: Timeline, lane: number, c: Clip, cIsHead: boolean, seamAt: number, amount: number): string | undefined {
	const found = timeline.tracks[lane].clips.filter(
		(h) => h.id !== c.id && h.asset_id === c.asset_id && Math.abs(cIsHead ? h.timeline_start - seamAt : endOf(h) - seamAt) <= SEAM
	);
	if (found.length !== 1) return undefined;
	const h = found[0];
	const [head, tail] = cIsHead ? [c, h] : [h, c];
	let plainOk = true;
	try {
		plain(h, timeline.tracks[lane]);
	} catch {
		plainOk = false;
	}
	const whole =
		plainOk &&
		Math.abs(tail.source_in - head.source_out - amount) <= SEAM &&
		tailOf(head, tail) &&
		Math.abs(head.fade_out) <= DIFF_EPS &&
		Math.abs(tail.fade_in) <= DIFF_EPS &&
		!tail.transition_in &&
		linkPartners(timeline, h.id).length === 0;
	return whole ? h.id : undefined;
}

/** The partners of the pieces a restore is named on: what the cut took out of their tracks too (`plan_partners`). */
function planPartners(timeline: Timeline, plan: RestorePlan, named: number, sites: Site[]) {
	const { at: s, seconds: amount, side } = plan;
	const trackOf = (id: string) => locateIndex(timeline, id)![0];
	// The cut's two halves: what stayed before it kept the group, what came after got a new one.
	const lefts = new Map<number, string>();
	const rights = new Map<number, string>();
	if (plan.named.before) for (const id of linkPartners(timeline, plan.named.before)) lefts.set(trackOf(id), id);
	if (plan.named.after) for (const id of linkPartners(timeline, plan.named.after)) rights.set(trackOf(id), id);
	const lanes = [...new Set([...lefts.keys(), ...rights.keys()].filter((t) => t !== named))].sort((x, y) => x - y);
	const claimed = new Set<string>([plan.named.before, plan.named.after].filter((x): x is string => !!x));
	// The piece of the named clip a partner's is held against: the one it grows with.
	const anchor = clipById(timeline, (side === 'after' ? plan.named.after : plan.named.before)!)!;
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
		let seam: Seam = {};
		if (found) {
			for (const c of [needsL ? l : undefined, needsR ? r : undefined]) if (c) plain(c, track);
			if (track.locked) throw lockedPartner(track);
			if (side === 'before' || side === 'after') {
				const head = side === 'before';
				const c = (head ? l : r)!;
				const h = otherHalf(timeline, ti, c, head, s, amount);
				if (h) {
					// The cut left this partner in two, one half unlinked from the named clip: together again.
					seam = head ? { before: c.id, after: h } : { before: h, after: c.id };
				} else {
					if (!inStep(anchor, c)) throw outOfStep(track);
					if (!head && animated(c)) throw animationLost(track);
					if (head) seam.before = c.id;
					else seam.after = c.id;
				}
			} else {
				const [c, d] = [l!, r!];
				if (c.asset_id !== d.asset_id || Math.abs(d.source_in - c.source_out - amount) > SEAM)
					throw invalid(`the linked clip on ${track.name} was cut at another stretch than this one, so it cannot be put back with it`);
				if (!tailOf(c, d))
					throw invalid(
						`the two halves of the linked clip on ${track.name} differ (volume, effects, animation or the like), and putting it back would have to pick one`
					);
				if (Math.abs(c.fade_out) > DIFF_EPS || Math.abs(d.fade_in) > DIFF_EPS || d.transition_in)
					throw invalid(`the linked clip on ${track.name} carries a fade or a transition at the cut — take that off first`);
				seam = { before: c.id, after: d.id };
			}
			for (const id of [seam.before, seam.after]) if (id) claimed.add(id);
			plan.partners.push(seam);
		} else if ((touchesL && needsL) || (touchesR && needsR)) {
			throw invalid(
				`the linked clip on ${track.name} was not cut the way the one on ${timeline.tracks[named].name} was (it ends or begins inside the cut, so how far it went is not known), so it cannot be put back with it`
			);
		} else if (side === 'both') {
			// Wholly before the cut, or wholly after it: the clips after join the one the cut closes.
			if (r) plan.survivors.push(r.id);
		}
	}
	// Another track next to the range, not part of this cut: it is not clear it should come back too.
	for (const [ti, before, after] of sites) {
		if (ti === named) continue;
		const ids = [...before, ...after];
		const [mine, others] = [ids.filter((id) => claimed.has(id)), ids.filter((id) => !claimed.has(id))];
		if (others.length > 0)
			throw invalid(
				mine.length === 0
					? `${timeline.tracks[ti].name} also has a clip next to that range which is not linked to this cut, so it is not clear whether it should come back too`
					: `${timeline.tracks[ti].name} was cut in two at that range, and its other piece is not something restore can put back with it (it is linked to other clips, or is not the same clip any more): undo the cut instead`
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
	for (const seam of seams) {
		// The pieces grow to the range's own ends: the named clip's, and the partners' of the same footage in step.
		if (seam.before && seam.after) {
			// Two halves of one clip become one again. With the named clip's own halves (a cut in the middle of it) the
			// head meets the tail now and the sync lock below moves what follows; a partner cut in two at the edge of
			// the named clip has its other half left where the cut put it, and is joined after.
			if (side === 'both') clipById(next, seam.before)!.source_out = clipById(next, seam.after)!.source_in;
			grown.push(seam.before);
		} else if (seam.before) {
			clipById(next, seam.before)!.source_out = plan.to;
			grown.push(seam.before);
		} else {
			clipById(next, seam.after!)!.source_in = plan.from;
			grown.push(seam.after!);
		}
	}
	// A partner the cut left in two at the named clip's edge is one clip again before the sync lock looks at it: its
	// other half was never linked to the named clip, and the lock must not take the joined clip for a member that is
	// out of step. (The named clip's own halves are joined after, once the lock has moved what follows.)
	const gone = new Set<string>();
	const joined: [string, string][] = seams.filter((x) => x.before && x.after).map((x) => [x.before!, x.after!]);
	const join = ([b, a]: [string, string]) => {
		const tail = clipById(next, a)!;
		const c = clipById(next, b)!;
		c.source_out = tail.source_out;
		c.fade_out = tail.fade_out;
		gone.add(a);
	};
	const drop = () => {
		for (const track of next.tracks) track.clips = track.clips.filter((c) => !gone.has(c.id));
	};
	if (side !== 'both') {
		joined.forEach(join);
		drop();
	}
	// The linked clips after the seam follow the named track (the cut moved them with it).
	if (plan.links) conformLinks(next, before, new Set([named]), new Map(), undefined, notes);
	if (side === 'both') {
		// Two halves become one clip again.
		joined.forEach(join);
		drop();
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
	} else if (side === 'after') {
		// A partner joined at the edge is the group's again: the one the named clip's side of the cut was given.
		const group = clipById(next, named)?.link_id;
		for (const [b] of joined) {
			const c = clipById(next, b);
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
	// The partners that grew at an edge, as one piece: what the cut took of them there is not known.
	const edge_partners = plan.partners.filter((x) => !x.before !== !x.after).map((x) => (x.before ?? x.after)!);
	if (plan.agreed) {
		// Not named on a track: the named clip is whichever the cut was made on, so it is the same answer whichever track the
		// plan happened to be built on — every clip any of them reports, in timeline order.
		for (const id of plan.agreed) if (!edge_partners.includes(id)) edge_partners.push(id);
		const place = (id: string) => {
			const [lane, at] = locateIndex(next, id) ?? [Infinity, Infinity];
			return lane * 1e9 + at;
		};
		edge_partners.sort((p, q) => place(p) - place(q));
		grown.sort((p, q) => place(p) - place(q));
	}
	const clips = grown.flatMap((id) => {
		const c = clipById(next, id);
		return c ? [structuredClone(c)] : [];
	});
	timeline.tracks = next.tracks;
	return { asset_id: asset, from: plan.from, to: plan.to, seconds: amount, closed: side === 'both', clips, edge_partners };
}

/** `Timeline::restore_source_range_linked`: `planRestore` then `applyRestore`. */
export function restoreSourceRangeLinked(
	timeline: Timeline,
	asset: string,
	from: number,
	to: number,
	links: boolean,
	footage: SourceLimits,
	track?: string,
	notes: string[] = []
): Restored {
	return applyRestore(timeline, planRestore(timeline, asset, from, to, links, footage, track), notes);
}

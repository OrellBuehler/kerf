// The Transcript panel as text you select and cut. A line's words are what a selection runs over when it has word
// times; a line without them is one piece. The keys move the selection, a filter narrows the lines, and a selection
// becomes the `cut_clip_range` ops of ONE `apply_edits` revision; a cut on the timeline that can be undone exactly is
// the one `trim` that puts it back (`restorePlans`). The panel draws what this returns; nothing here reads the page.

import { MAX_EDITS } from './batch-edits';
import type { TranscriptSpan } from './editor-ui.svelte';
import { clipShowing, SHOWN_EPS, srcToTimeline } from './transcript';
import { matches, terms, wordsOf } from './transcript-search';
import { clipDuration } from './types';
import type { Clip, EditOp, Track, TranscriptSegment, Word } from './types';

/** Narrower than this a stretch of footage is nothing to cut or put back (the engine refuses under 1e-9). */
const EPS = 1e-6;

/** One piece a selection is made of: a word of a line with word times, else the whole line. */
export interface TxToken {
	line: number;
	/** The line's words (`TxLayout.words[line]`) this piece covers: `[from, to)`. */
	from: number;
	to: number;
	/** Source seconds. */
	start: number;
	end: number;
}

export interface TxLayout {
	/** Each line's words as drawn (`wordsOf`, so a filter's match is a word on screen). */
	words: string[][];
	tokens: TxToken[];
	/** Each line's tokens, `[first, last]`. */
	lines: [number, number][];
	/** The tokens by their start, and the longest, to find those over a span of footage by halving. */
	order: number[];
	longest: number;
}

const timedWord = (w: Word) => Number.isFinite(w.start) && Number.isFinite(w.end);

/** The tokens of a transcript, in order: a word each where the line has word times, else one for the line. */
export function layoutTranscript(segments: readonly TranscriptSegment[]): TxLayout {
	const words: string[][] = [];
	const tokens: TxToken[] = [];
	const lines: [number, number][] = [];
	segments.forEach((seg, line) => {
		const shown = wordsOf(seg).map((w) => w.text.trim());
		words.push(shown.length ? shown : [seg.text.trim()]);
		const own = seg.words ?? [];
		const first = tokens.length;
		if (own.length > 0 && own.every(timedWord)) {
			own.forEach((w, i) => tokens.push({ line, from: i, to: i + 1, start: Math.min(w.start, w.end), end: Math.max(w.start, w.end) }));
		} else {
			tokens.push({ line, from: 0, to: words[line].length, start: Math.min(seg.start, seg.end), end: Math.max(seg.start, seg.end) });
		}
		lines.push([first, tokens.length - 1]);
	});
	const order = tokens.map((_, i) => i).sort((a, b) => tokens[a].start - tokens[b].start || a - b);
	const longest = tokens.reduce((n, t) => Math.max(n, t.end - t.start), 0);
	return { words, tokens, lines, order, longest };
}

// ---- the selection ----------------------------------------------------------------------------------------------

/** Tokens `anchor` to `focus`, either way round: the anchor stays put while the selection is extended. */
export interface TxSelection {
	anchor: number;
	focus: number;
}

/** The selection, and the line the keyboard is on (the list's one tab stop). */
export interface TxCursor {
	sel: TxSelection | null;
	line: number | null;
}

/** The selected tokens, in order: those between anchor and focus on the lines shown (a line the filter hides is
 *  never part of what is cut). */
export function selectedTokens(sel: TxSelection | null, layout: TxLayout, shown: ReadonlySet<number>): number[] {
	if (!sel || layout.tokens.length === 0) return [];
	const lo = Math.max(0, Math.min(sel.anchor, sel.focus));
	const hi = Math.min(layout.tokens.length - 1, Math.max(sel.anchor, sel.focus));
	const out: number[] = [];
	for (let t = lo; t <= hi; t++) if (shown.has(layout.tokens[t].line)) out.push(t);
	return out;
}

/** The whole of `line`. */
export function wholeLine(layout: TxLayout, line: number): TxSelection {
	return { anchor: layout.lines[line][0], focus: layout.lines[line][1] };
}

/** What the list does with a key, given the action the registry names for it (`settings.actionFor`). */
export type TxIntent =
	| { kind: 'move'; move: 'up' | 'down' | 'left' | 'right'; extend: boolean }
	| { kind: 'all' }
	| { kind: 'cut' }
	| { kind: 'copy' }
	| { kind: 'seek' }
	| { kind: 'clear' };

interface KeyLike {
	key: string;
	shiftKey: boolean;
	ctrlKey: boolean;
	metaKey: boolean;
	altKey: boolean;
}

const ARROWS: Record<string, 'up' | 'down' | 'left' | 'right'> = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' };

/** The list's keys. The arrows move through the text as they would in a text field (with Shift they extend), Enter
 *  moves the playhead to the selection, Escape lets it go; Delete, Select all and Copy are whatever keys the user has bound to
 *  those actions. Anything else is the page's (Space still plays). */
export function listIntent(e: KeyLike, action: string | null): TxIntent | null {
	if (e.key === 'Escape' || action === 'edit.clearSelection') return { kind: 'clear' };
	if (action === 'edit.delete' || action === 'edit.rippleDelete') return { kind: 'cut' };
	if (action === 'edit.selectAll') return { kind: 'all' };
	if (action === 'edit.copy') return { kind: 'copy' };
	const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
	if (plain && !e.shiftKey && e.key === 'Enter') return { kind: 'seek' };
	const move = ARROWS[e.key];
	return plain && move ? { kind: 'move', move, extend: e.shiftKey } : null;
}

/** Where a key leaves the selection. Up / Down take the line before / after (the whole of it); with Shift they extend
 *  the selection a line at a time from its anchor. Left / Right step a word (a line without word times is one), or
 *  collapse a selection of several to its start / end; with Shift they move its free end a word. With nothing selected
 *  any arrow takes the line the keyboard is on. `shown` is the lines on screen, in order. */
export function moveSelection(at: TxCursor, intent: TxIntent, layout: TxLayout, shown: readonly number[]): TxCursor {
	if (shown.length === 0) return { sel: null, line: null };
	const pos = new Map(shown.map((line, i) => [line, i]));
	const lineOf = (t: number) => layout.tokens[t].line;
	const first = (line: number) => layout.lines[line][0];
	const last = (line: number) => layout.lines[line][1];
	const done = (sel: TxSelection): TxCursor => ({ sel, line: lineOf(sel.focus) });
	if (intent.kind === 'all') return done({ anchor: first(shown[0]), focus: last(shown[shown.length - 1]) });
	if (intent.kind !== 'move') return at;
	const sel = at.sel && pos.has(lineOf(at.sel.focus)) && pos.has(lineOf(at.sel.anchor)) ? at.sel : null;
	if (!sel) {
		const line = at.line !== null && pos.has(at.line) ? at.line : shown[0];
		return done(wholeLine(layout, line));
	}
	const { focus } = sel;
	let anchor = sel.anchor;
	const step = (line: number, by: number) => shown[Math.min(shown.length - 1, Math.max(0, pos.get(line)! + by))];
	/** The token after / before `t` on a line shown, or `t` at either end. */
	const nextToken = (t: number, by: 1 | -1) => {
		const u = t + by;
		if (u >= 0 && u < layout.tokens.length && pos.has(lineOf(u))) return u;
		const line = step(lineOf(t), by);
		if (line === lineOf(t)) return t;
		return by > 0 ? first(line) : last(line);
	};
	switch (intent.move) {
		case 'down':
		case 'up': {
			const by = intent.move === 'down' ? 1 : -1;
			const line = step(lineOf(focus), by);
			if (!intent.extend) return done(wholeLine(layout, line));
			// A whole line is a line: grown either way it stays in, so its anchor is the edge away from the growth.
			const al = lineOf(anchor);
			if (lineOf(focus) === al && Math.min(anchor, focus) === first(al) && Math.max(anchor, focus) === last(al)) {
				anchor = by > 0 ? first(al) : last(al);
			}
			const a = pos.get(al)!;
			const l = pos.get(line)!;
			// Past the anchor's line the free end takes the far edge of the line; short of it, the near edge; on it,
			// the edge on the side the selection was on — so a run grown down and shrunk back up keeps its anchor.
			const after = l > a || (l === a && (focus > anchor || (focus === anchor && by > 0)));
			return done({ anchor, focus: after ? last(line) : first(line) });
		}
		case 'left':
		case 'right': {
			const by = intent.move === 'right' ? 1 : -1;
			if (intent.extend) return done({ anchor, focus: nextToken(focus, by) });
			if (anchor !== focus) {
				const t = by > 0 ? Math.max(anchor, focus) : Math.min(anchor, focus);
				return done({ anchor: t, focus: t });
			}
			const t = nextToken(focus, by);
			return done({ anchor: t, focus: t });
		}
	}
}

// ---- the filter -------------------------------------------------------------------------------------------------

export interface TxFilter {
	/** The lines that say it (or run into a match). */
	lines: Set<number>;
	/** The matched words of each line (indices into `TxLayout.words[line]`). */
	words: Map<number, Set<number>>;
}

/** The lines that say `query` — its words in order, the last one perhaps only begun (`search_transcripts`' phrase
 *  match, its folding of case, accents and apostrophes) — and the words that matched. `null` when the query has no
 *  word to look for: nothing is filtered. */
export function filterTranscript(segments: readonly TranscriptSegment[], query: string): TxFilter | null {
	const q = terms(query);
	if (q.length === 0) return null;
	const lines = new Set<number>();
	const words = new Map<number, Set<number>>();
	const count = segments.map((seg) => wordsOf(seg).length);
	for (const [[s0, w0], [s1, w1]] of matches(segments, q, 'phrase', true)) {
		for (let s = s0; s <= s1; s++) {
			lines.add(s);
			const lit = words.get(s) ?? new Set<number>();
			for (let w = s === s0 ? w0 : 0; w <= (s === s1 ? w1 : count[s] - 1); w++) lit.add(w);
			words.set(s, lit);
		}
	}
	return { lines, words };
}

// ---- what is still on the timeline ------------------------------------------------------------------------------

const windowOf = (c: Clip): [number, number] => [Math.min(c.source_in, c.source_out), Math.max(c.source_in, c.source_out)];

/** One clip of the asset, with its footage window. */
export interface Placed {
	clip: Clip;
	track: Track;
	/** The track's place on the timeline. */
	order: number;
	w0: number;
	w1: number;
}

/** The asset's clips on one timeline, read once per timeline: what a cut plan and the restores look things up in. */
export interface TxClips {
	assetId: string | null;
	tracks: readonly Track[];
	/** By track, then time — the order `clipShowing` breaks a tie in, and a part of a span is cut from. */
	placed: Placed[];
	/** `placed` by the start of its window, with the longest window, to find the clips a span runs over by halving. */
	byStart: Placed[];
	longest: number;
	/** Every clip of a link group (of any asset), with its track. */
	groups: Map<string, { clip: Clip; track: Track }[]>;
}

export function indexClips(assetId: string | null, tracks: readonly Track[]): TxClips {
	const placed: Placed[] = [];
	const groups = new Map<string, { clip: Clip; track: Track }[]>();
	tracks.forEach((track, order) => {
		for (const clip of track.clips) {
			if (clip.link_id) {
				const g = groups.get(clip.link_id);
				if (g) g.push({ clip, track });
				else groups.set(clip.link_id, [{ clip, track }]);
			}
			if (clip.asset_id !== assetId) continue;
			const [w0, w1] = windowOf(clip);
			placed.push({ clip, track, order, w0, w1 });
		}
	});
	placed.sort((p, q) => p.order - q.order || p.clip.timeline_start - q.clip.timeline_start);
	const byStart = [...placed].sort((p, q) => p.w0 - q.w0);
	const longest = placed.reduce((n, p) => Math.max(n, p.w1 - p.w0), 0);
	return { assetId, tracks, placed, byStart, longest, groups };
}

/** The first index of `list` whose `key` is at least `at`, by halving (`list` ordered by `key`). */
function lowerBound<T>(list: readonly T[], at: number, key: (item: T) => number): number {
	let lo = 0;
	let hi = list.length;
	while (lo < hi) {
		const mid = (lo + hi) >> 1;
		if (key(list[mid]) < at) lo = mid + 1;
		else hi = mid;
	}
	return lo;
}

/** The first index of `list` whose `key` is more than `at`. */
function upperBound<T>(list: readonly T[], at: number, key: (item: T) => number): number {
	let lo = 0;
	let hi = list.length;
	while (lo < hi) {
		const mid = (lo + hi) >> 1;
		if (key(list[mid]) <= at) lo = mid + 1;
		else hi = mid;
	}
	return lo;
}

/** The asset's clips whose footage overlaps `[a, b]` by more than `SHOWN_EPS`, by track then time. */
function clipsOver(clips: TxClips, a: number, b: number): Placed[] {
	const from = lowerBound(clips.byStart, a - clips.longest - SHOWN_EPS, (p) => p.w0);
	const to = lowerBound(clips.byStart, b, (p) => p.w0);
	const out: Placed[] = [];
	for (let i = from; i < to; i++) {
		const p = clips.byStart[i];
		if (Math.min(b, p.w1) - Math.max(a, p.w0) > SHOWN_EPS) out.push(p);
	}
	return out.sort((p, q) => p.order - q.order || p.clip.timeline_start - q.clip.timeline_start);
}

/** Whether each token is gone from the timeline: no clip of the asset shows more than `SHOWN_EPS` of it (the rule a
 *  line is struck through by, `clipShowing` — float noise at a cut is not footage). */
export function goneTokens(layout: TxLayout, clips: TxClips): boolean[] {
	const spans = clips.placed.map((p): [number, number] => [p.w0, p.w1]).sort((a, b) => a[0] - b[0]);
	const union: [number, number][] = [];
	for (const [a, b] of spans) {
		const tail = union[union.length - 1];
		if (tail && a <= tail[1]) tail[1] = Math.max(tail[1], b);
		else union.push([a, b]);
	}
	return layout.tokens.map(({ start, end }) => {
		// The stretches that end after the token starts and start before it ends: a sliver of one is not enough.
		for (let i = upperBound(union, start, (s) => s[1]); i < union.length && union[i][0] <= end; i++) {
			const [u0, u1] = union[i];
			if (end > start ? Math.min(end, u1) - Math.max(start, u0) > SHOWN_EPS : start > u0 + SHOWN_EPS && start < u1 - SHOWN_EPS) return false;
		}
		return true;
	});
}

/** Where a token is on the timeline: the start of the part of it the timeline shows, and the end of that part. */
export function onTimeline(token: TxToken, assetId: string | null, tracks: readonly Track[]): { at: number; end: number } | null {
	const clip = clipShowing(token, assetId, tracks);
	if (!clip) return null;
	const a = srcToTimeline(clip, Math.max(token.start, clip.source_in));
	const b = srcToTimeline(clip, Math.min(token.end, clip.source_out));
	return { at: Math.min(a, b), end: Math.max(a, b) };
}

/** The words of `tokens`, as one line of text. */
export function tokenText(layout: TxLayout, tokens: readonly number[]): string {
	return tokens
		.flatMap((t) => {
			const { line, from, to } = layout.tokens[t];
			return layout.words[line].slice(from, to);
		})
		.filter(Boolean)
		.join(' ');
}

/** `“text”`, cut short with `…` past `max` characters — at a space when there is one in its second half: a
 *  revision's name. */
export function quoted(text: string, max = 48): string {
	const chars = Array.from(text.trim().replace(/\s+/g, ' '));
	if (chars.length <= max) return `“${chars.join('')}”`;
	let cut = chars.slice(0, max - 1).join('');
	const space = cut.lastIndexOf(' ');
	if (space > cut.length / 2) cut = cut.slice(0, space);
	return `“${cut.replace(/[\s,;:.]+$/, '')}…”`;
}

// ---- cutting a selection ----------------------------------------------------------------------------------------

export interface CutPlan {
	/** `cut_clip_range` ops, latest on the timeline first: a cut leaves the piece before it with the clip's id, so the
	 *  ops after it (earlier on the timeline) still name clips that exist. */
	ops: EditOp[];
	/** What the timeline draws of the selection: the stretches it removes (`cut`), and where the same footage plays on
	 *  and is left alone. */
	spans: TranscriptSpan[];
	/** Words of the selection still on the timeline. */
	words: number;
	/** Timeline seconds the cuts take out of the clips they name. */
	seconds: number;
	/** The locked tracks a cut would have to change. */
	locked: string[];
	/** The revision's name. */
	label: string;
	/** More ops than one revision runs (`MAX_EDITS`). */
	tooMany: boolean;
}

/** `[lo, hi]` less the stretches of `taken` (ordered, apart), looking only at those it overlaps. */
function subtract(lo: number, hi: number, taken: readonly [number, number][]): [number, number][] {
	const free: [number, number][] = [];
	let at = lo;
	for (let i = upperBound(taken, lo, (s) => s[1]); i < taken.length && taken[i][0] < hi; i++) {
		if (taken[i][0] - at > EPS) free.push([at, taken[i][0]]);
		at = Math.max(at, taken[i][1]);
	}
	if (hi - at > EPS) free.push([at, hi]);
	return free;
}

/** Put `[lo, hi]` into `taken`, keeping it ordered and its stretches apart. */
function take(taken: [number, number][], lo: number, hi: number): void {
	const i = lowerBound(taken, lo, (s) => s[1]);
	let j = i;
	let a = lo;
	let b = hi;
	while (j < taken.length && taken[j][0] <= b) {
		a = Math.min(a, taken[j][0]);
		b = Math.max(b, taken[j][1]);
		j++;
	}
	taken.splice(i, j - i, [a, b]);
}

const stretch = (c: Clip, from: number, to: number): [number, number] => {
	const a = srcToTimeline(c, from);
	const b = srcToTimeline(c, to);
	return [Math.min(a, b), Math.max(a, b)];
};

const endOf = (c: Clip) => c.timeline_start + clipDuration(c);

/**
 * The selection as one revision of cuts. Each run of selected tokens (a line the filter hides ends a run) is a span of
 * the asset's footage, from its first word's start to its last word's end — the pauses inside it go, those either side
 * stay. Every part of that span on the timeline is cut from one clip that shows it, the first by track and time (a
 * linked cut closes up the named clip's own track, while on its partners' tracks only the linked clips follow and the
 * rest stay put, so naming the interview's sound on A1 rather than its picture on V1 would leave the b-roll after it
 * behind a gap); the clips linked to it lose the same stretch with it (the op's own sync lock), and any other clip
 * showing the same footage again is left alone and drawn as such. One op per clip a run touches.
 */
export function planCut(layout: TxLayout, selected: readonly number[], gone: readonly boolean[], clips: TxClips): CutPlan {
	const runs: [number, number][] = [];
	for (const t of selected) {
		const tail = runs[runs.length - 1];
		if (tail && t === tail[1] + 1) tail[1] = t;
		else runs.push([t, t]);
	}
	const targets: { p: Placed; from: number; to: number; s: number; e: number }[] = [];
	const spans: TranscriptSpan[] = [];
	for (const [r0, r1] of runs) {
		let a = Infinity;
		let b = -Infinity;
		for (let t = r0; t <= r1; t++) {
			a = Math.min(a, layout.tokens[t].start);
			b = Math.max(b, layout.tokens[t].end);
		}
		if (!(b - a > EPS)) continue;
		const taken: [number, number][] = [];
		const carried = new Set<string>();
		for (const p of clipsOver(clips, a, b)) {
			const { clip, track } = p;
			if (carried.has(clip.id)) continue;
			const lo = Math.max(a, p.w0);
			const hi = Math.min(b, p.w1);
			const free = subtract(lo, hi, taken);
			if (free.length === 0) {
				const [s, e] = stretch(clip, lo, hi);
				spans.push({ clip_id: clip.id, track_id: track.id, start: s, end: e, cut: false });
				continue;
			}
			for (const [from, to] of free) targets.push({ p, from, to, ...spanOf(clip, from, to) });
			take(taken, lo, hi);
			for (const q of clip.link_id ? (clips.groups.get(clip.link_id) ?? []) : []) if (q.clip.id !== clip.id) carried.add(q.clip.id);
		}
	}
	targets.sort((p, q) => q.s - p.s || p.p.order - q.p.order);
	let seconds = 0;
	for (const { p, s, e } of targets) {
		const { clip, track } = p;
		seconds += e - s;
		spans.push({ clip_id: clip.id, track_id: track.id, start: s, end: e, cut: true });
		for (const q of clip.link_id ? (clips.groups.get(clip.link_id) ?? []) : []) {
			if (q.clip.id === clip.id) continue;
			const ps = Math.max(s, q.clip.timeline_start);
			const pe = Math.min(e, endOf(q.clip));
			if (pe - ps > EPS) spans.push({ clip_id: q.clip.id, track_id: q.track.id, start: ps, end: pe, cut: true });
		}
	}
	const live = selected.filter((t) => !gone[t]);
	const words = live.reduce((n, t) => n + layout.tokens[t].to - layout.tokens[t].from, 0);
	const text = tokenText(layout, live);
	return {
		ops: targets.map(({ p, from, to }) => ({ tool: 'cut_clip_range', args: { clip_id: p.clip.id, from, to } })),
		spans,
		words,
		seconds,
		locked: [...new Set(targets.filter((t) => t.p.track.locked).map((t) => t.p.track.name))],
		label: text ? `Cut ${quoted(text)}` : 'Cut from the transcript',
		tooMany: targets.length > MAX_EDITS
	};
}

function spanOf(c: Clip, from: number, to: number): { s: number; e: number } {
	const [s, e] = stretch(c, from, to);
	return { s, e };
}

/** Why a batch was refused, without the `op 2 (cut_clip_range): ` the batch puts in front: the panel names the op. */
export function batchReason(e: unknown): string {
	return (e instanceof Error ? e.message : String(e)).replace(/^op \d+ \([a-z_]+\):\s*/, '');
}

// ---- putting a cut back -----------------------------------------------------------------------------------------

/** How close two edges are to be one (the sync lock carries a partner's edge within 1 ms). */
const EDGE = 1e-3;

export interface RestorePlan {
	/** The one rippling `trim` that undoes the cut. */
	op: EditOp;
	label: string;
	/** The tokens it puts back, `[first, last]`. */
	first: number;
	last: number;
}

export interface Restores {
	plans: RestorePlan[];
	/** The plan each token is put back by (an index into `plans`), or -1. */
	of: Int32Array;
}

/** What `cut_clip_range` changes between the two pieces it leaves of one clip; everything else of theirs is the clip's. */
const CUT_MARKS = new Set(['id', 'link_id', 'source_in', 'source_out', 'timeline_start', 'fade_in', 'fade_out', 'transition_in']);

/** A value as text with its keys in order, absent and `null` fields left out: two clones compare equal. */
function stable(v: unknown): string {
	if (Array.isArray(v)) return `[${v.map(stable).join(',')}]`;
	if (v && typeof v === 'object') {
		const entries = Object.entries(v as Record<string, unknown>).filter(([, x]) => x !== undefined && x !== null);
		return `{${entries
			.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
			.map(([k, x]) => `${JSON.stringify(k)}:${stable(x)}`)
			.join(',')}}`;
	}
	return JSON.stringify(v);
}

/** A clip as it looks and sounds, its cut marks aside. */
const lookOf = (c: Clip) => stable(Object.fromEntries(Object.entries(c).filter(([k]) => !CUT_MARKS.has(k))));

/** Animation a cut re-times on its tail piece (`rebase_animation`): two pieces of it are not the clip's halves as stored. */
const animated = (c: Clip) =>
	!!(c.keyframes?.length || c.channels?.length || c.behaviors?.length || c.reframe?.keyframes?.length || c.speed_ramp?.length);

/** Whether `a` then `b` are the two pieces `cut_clip_range` leaves of one clip: the marks it leaves (no fade out on the
 *  first, no fade in or transition on the second), one forward speed, no animation, and otherwise the same clip — a split
 *  of a clip given another volume, look or transition is two clips, and growing the first over the cut would play the
 *  second's footage in the first's look. */
function pieces(a: Clip, b: Clip): boolean {
	if (a.fade_out !== 0 || b.fade_in !== 0 || b.transition_in) return false;
	if (!((a.speed ?? 1) > 0) || (a.speed ?? 1) !== (b.speed ?? 1)) return false;
	return !animated(a) && !animated(b) && lookOf(a) === lookOf(b);
}

/** The clips after `edge` on a track, by start, with the least of what each would need to have been moved by the cut. */
interface Followers {
	starts: number[];
	/** For the clips from each index on: the earliest of the latest start their link group has on the trimmed clip's
	 *  track (`-Infinity` for a clip in no group, or in one with nobody there). */
	least: number[];
}

/** Why two clips side by side are not a cut that can be put back exactly, or `null` when they are. */
function seamProblem(h: Placed, t: Placed, clips: TxClips, followers: (on: Track, trimmed: Track) => Followers): string | null {
	const H = h.clip;
	const T = t.clip;
	if (Math.abs(endOf(H) - T.timeline_start) > SHOWN_EPS) return 'apart on the timeline';
	if (!(T.source_in - H.source_out > EPS)) return 'no footage between them';
	if (h.track.locked) return 'locked';
	if (!pieces(H, T)) return 'not two pieces of one clip';
	if (!H.link_id !== !T.link_id) return 'one linked, one not';
	if (!H.link_id || !T.link_id) return null;
	const heads = (clips.groups.get(H.link_id) ?? []).filter((q) => q.clip.id !== H.id);
	const tails = (clips.groups.get(T.link_id) ?? []).filter((q) => q.clip.id !== T.id);
	if (heads.length !== tails.length) return 'partners differ';
	// This panel's cut names the first track's clip of a group, and the restore trims the same one: a seam on a later
	// track of the group is the partner's side of a cut named above it, whose own track the ripple must not push.
	if (heads.some((q) => clips.tracks.indexOf(q.track) < h.order)) return 'not the track the cut was named on';
	const removed = (T.source_in - H.source_out) / Math.abs(H.speed ?? 1);
	for (const p of heads) {
		const edge = endOf(p.clip);
		// The trim carries the partner's edge only when it is the same edge; the partner's own piece after the cut is right
		// behind it on its track, is the other half of the same clip, and lost the same stretch.
		if (p.track === h.track || p.track.locked || Math.abs(edge - endOf(H)) > EDGE) return 'partner edge';
		const q = tails.find((q) => q.track === p.track && Math.abs(q.clip.timeline_start - edge) <= EDGE);
		if (!q) return 'partner tail';
		if (!pieces(p.clip, q.clip)) return 'partner pieces differ';
		if (Math.abs((q.clip.source_in - p.clip.source_out) / Math.abs(p.clip.speed ?? 1) - removed) > EDGE) return 'partner lost another stretch';
		// The ripple moves every clip after the partner's edge on its track. The cut, named on the trimmed clip's track,
		// moved there only the partner's own pieces and the clips of a group with a member on that track after the cut (the
		// sync lock brought them along): any other clip after the edge — unlinked, or linked to something elsewhere, like a
		// b-roll's own sound — stood still, and the restore would push it (and drag its group with it).
		const f = followers(p.track, h.track);
		const i = lowerBound(f.starts, edge - EDGE, (x) => x);
		if (i < f.least.length && f.least[i] < T.timeline_start - EDGE) return 'a clip after the partner the cut did not move';
	}
	return null;
}

/** Whether a token is in the gap `(x, y)` of a seam: more than a sliver of it, or, for a word with no length, the
 *  point strictly inside (as `goneTokens` reads one). */
const inGap = (tok: TxToken, x: number, y: number) =>
	tok.end > tok.start ? Math.min(y, tok.end) - Math.max(x, tok.start) > SHOWN_EPS : tok.start > x + SHOWN_EPS && tok.start < y - SHOWN_EPS;

/**
 * The cuts on the timeline that can be put back as exactly the cut undone, once per timeline. A cut is a **seam**: two
 * clips of the asset side by side on one track, with no gap, at one forward speed, whose footage stops at one point and
 * starts again at a later one, carrying the marks `cut_clip_range` leaves (no fade out before, no fade in or transition
 * after) and otherwise the same clip (volume, look, effects, no animation). Putting it back is one rippling `trim` of the
 * clip before, played on to where the one after starts; it is offered when the gap holds only gone tokens (at least one,
 * one run) and the ripple moves nothing the cut did not: each partner of the clip before shares its edge, has its own
 * piece right after it, and every other clip after it on its track belongs to a group the cut moved (one with a member
 * on the trimmed clip's track after the cut). Pieces moved apart, a trim that left a gap, a split into two different
 * clips, anything else after a partner: no restore.
 *
 * **Restore IS offered, and is not the cut undone,** in two cases the timeline cannot tell from a cut: a cut that named
 * the sound (on a later track) left the unlinked clips on the picture's track standing behind a gap, and the restore,
 * trimming the picture, pushes them; and two excerpts of one asset that end up back to back (placed that way, or after
 * a whole piece was cut out) look like a cut, and the restore fills in footage that was never in it, or a cut-out piece's
 * footage in the look and marks of the piece before. A core op that re-inserts a cut span into the clip it came from,
 * knowing the tracks the cut closed, would close both.
 */
export function restorePlans(layout: TxLayout, gone: readonly boolean[], clips: TxClips): Restores {
	const of = new Int32Array(layout.tokens.length).fill(-1);
	const plans: RestorePlan[] = [];
	const mine = new Map<string, Placed>(clips.placed.map((p) => [p.clip.id, p]));
	const lanes = new Map(clips.tracks.map((track) => [track.id, [...track.clips].sort((a, b) => a.timeline_start - b.timeline_start)]));
	// The latest start a link group has on a track, and the followers of a track as seen from another, read once.
	const latest = new Map<string, number>();
	const latestOn = (group: string, track: string) => {
		const key = `${group} ${track}`;
		let at = latest.get(key);
		if (at === undefined) {
			at = Math.max(-Infinity, ...(clips.groups.get(group) ?? []).filter((m) => m.track.id === track).map((m) => m.clip.timeline_start));
			latest.set(key, at);
		}
		return at;
	};
	const seen = new Map<string, Followers>();
	const followers = (on: Track, trimmed: Track): Followers => {
		const key = `${on.id} ${trimmed.id}`;
		let f = seen.get(key);
		if (!f) {
			const lane = lanes.get(on.id) ?? [];
			const least = lane.map((c) => (c.link_id ? latestOn(c.link_id, trimmed.id) : -Infinity));
			for (let i = least.length - 2; i >= 0; i--) least[i] = Math.min(least[i], least[i + 1]);
			f = { starts: lane.map((c) => c.timeline_start), least };
			seen.set(key, f);
		}
		return f;
	};
	for (const track of clips.tracks) {
		const lane = lanes.get(track.id) ?? [];
		for (let i = 1; i < lane.length; i++) {
			const h = mine.get(lane[i - 1].id);
			const t = mine.get(lane[i].id);
			if (!h || !t || seamProblem(h, t, clips, followers)) continue;
			const x = h.clip.source_out;
			const y = t.clip.source_in;
			// The tokens in the gap: all gone, one run.
			let first = -1;
			let last = -1;
			let ok = true;
			const lo = lowerBound(layout.order, x - layout.longest - SHOWN_EPS, (k) => layout.tokens[k].start);
			for (let k = lo; k < layout.order.length && layout.tokens[layout.order[k]].start < y; k++) {
				const n = layout.order[k];
				if (!inGap(layout.tokens[n], x, y)) continue;
				if (!gone[n]) ok = false;
				first = first < 0 ? n : Math.min(first, n);
				last = Math.max(last, n);
			}
			if (!ok || first < 0) continue;
			let count = 0;
			for (let n = first; n <= last; n++) if (inGap(layout.tokens[n], x, y)) count++;
			if (count !== last - first + 1 || of.subarray(first, last + 1).some((v) => v >= 0)) continue;
			const text = tokenText(layout, Array.from({ length: last - first + 1 }, (_, k) => first + k));
			of.fill(plans.length, first, last + 1);
			plans.push({ op: { tool: 'trim', args: { clip_id: h.clip.id, source_out: y, ripple: true } }, label: `Restore ${quoted(text)}`, first, last });
		}
	}
	return { plans, of };
}

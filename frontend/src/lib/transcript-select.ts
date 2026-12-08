// The Transcript panel as text you select and cut. A line's words are what a selection runs over when it has word
// times; a line without them is one piece. The keys move the selection, a filter narrows the lines, and a selection
// becomes the `cut_clip_range` ops of ONE `apply_edits` revision. The panel draws what this returns; nothing here reads
// the page.

import { MAX_EDITS } from './batch-edits';
import type { TranscriptSpan } from './editor-ui.svelte';
import type { SourceLimits } from './edit-modes';
import { tidyReason } from './failure-copy';
import { restoreRange } from './link-ops';
import { clipShowing, SHOWN_EPS, srcToTimeline } from './transcript';
import { matches, terms, wordsOf } from './transcript-search';
import { clipDuration } from './types';
import type { Clip, EditOp, Revision, Timeline, Track, TranscriptSegment, Word } from './types';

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
	return { words, tokens, lines };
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
	| { kind: 'restore' }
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
	if (action === 'edit.restoreWords') return { kind: 'restore' };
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

/** The asset's clips on one timeline, read once per timeline: what the gone words and a cut plan look things up in. */
export interface TxClips {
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
	return { placed, byStart, longest, groups };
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

/** The stretches of the asset's footage that some clip shows, ordered and apart (overlapping windows count once). */
function shownUnion(clips: TxClips): [number, number][] {
	const spans = clips.placed.map((p): [number, number] => [p.w0, p.w1]).sort((a, b) => a[0] - b[0]);
	const union: [number, number][] = [];
	for (const [a, b] of spans) {
		const tail = union[union.length - 1];
		if (tail && a <= tail[1]) tail[1] = Math.max(tail[1], b);
		else union.push([a, b]);
	}
	return union;
}

/** Whether each token is gone from the timeline: no clip of the asset shows more than `SHOWN_EPS` of it (the rule a
 *  line is struck through by, `clipShowing` — float noise at a cut is not footage). */
export function goneTokens(layout: TxLayout, clips: TxClips): boolean[] {
	const union = shownUnion(clips);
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
	/** The footage each op cuts and the track of the clip it names, in the ops' order: what a restore needs to know
	 *  to put a cut back on the track it was made on (`CutMemo`). */
	cuts: { from: number; to: number; track_id: string }[];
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
		tooMany: targets.length > MAX_EDITS,
		cuts: targets.map(({ p, from, to }) => ({ from, to, track_id: p.track.id }))
	};
}

function spanOf(c: Clip, from: number, to: number): { s: number; e: number } {
	const [s, e] = stretch(c, from, to);
	return { s, e };
}

// ---- restoring a selection --------------------------------------------------------------------------------------

/** More restores than this are not asked about live: each is a whole edit of a copy of the cut, so what the panel
 *  works out on every settled selection stays small, and a bigger one is checked by the edit itself. */
export const LIVE_RESTORE_CHECKS = 24;

export interface RestoreWordsPlan {
	/** `restore_source_range` ops, one per stretch of the selection's footage that is missing from the timeline,
	 *  earliest first: each comes back next to footage that is still there. */
	ops: EditOp[];
	/** Words of the selection that are cut from the timeline. */
	words: number;
	/** Timeline seconds they play for once back. */
	seconds: number;
	/** The revision's name. */
	label: string;
	/** Why it cannot be done as it stands, in a sentence — what the engine says when it refuses, for as many ops as
	 *  `LIVE_RESTORE_CHECKS` allows asking about, in order — else `null`. */
	refused: string | null;
	/** More ops than one revision runs (`MAX_EDITS`). */
	tooMany: boolean;
	/** Whether the engine was asked (every op was tried on a copy of the cut). */
	checked: boolean;
}

/** A revision's identity: its `seq` alone is not one — an undo and then an edit records the next revision under the same
 *  number (the engine deletes what lies after the head and assigns head + 1) — so the time it was recorded at goes with it,
 *  which the revision that comes after an undo never shares. `null` without a current revision. */
export function revisionStamp(history: readonly Pick<Revision, 'seq' | 'created_at' | 'current'>[]): string | null {
	const head = history.find((r) => r.current);
	return head ? `${head.seq}@${head.created_at}` : null;
}

/** A cut the panel made: the footage it took, the track of the clip it named, and the revision it left behind
 *  (`revisionStamp`). A restore is told the track only while that revision is still the project's current one: any edit
 *  since — the user's own on the timeline, an agent's, one made after an undo — and what the memo says about the cut may
 *  no longer be true. An undo ends it too, and a redo gives it back: the revision it stamps is current again. */
export interface CutMemo {
	asset_id: string;
	from: number;
	to: number;
	track_id: string;
	rev: string;
}

/** The memos still true after the panel's own edit took the project from the revision `before` to `after`, and `added`
 *  (cuts it just made, on `assetId`): memos from before an edit that was not the panel's are dropped, the rest are
 *  stamped with the new revision, and a memo the new cuts overlap is replaced by them. */
export function rememberCuts(
	memos: readonly CutMemo[],
	before: string | null,
	after: string | null,
	assetId: string | null,
	added: readonly { from: number; to: number; track_id: string }[]
): CutMemo[] {
	if (after === null) return [];
	const kept = memos
		.filter((m) => m.rev === before)
		.filter((m) => !added.some((c) => m.asset_id === assetId && c.from < m.to - EPS && m.from < c.to - EPS))
		.map((m) => ({ ...m, rev: after }));
	return assetId ? [...kept, ...added.map((c) => ({ ...c, asset_id: assetId, rev: after }))] : kept;
}

/** The track the cut that took `[from, to]` of `assetId` was made on, when the panel made it and nothing has been edited
 *  since (`current` is the project's current revision, `revisionStamp`). */
export function cutTrack(memos: readonly CutMemo[], current: string | null, assetId: string, from: number, to: number): string | undefined {
	if (current === null) return undefined;
	return memos.find((m) => m.rev === current && m.asset_id === assetId && m.from < to - EPS && from < m.to - EPS)?.track_id;
}

/** What a refusal of `restore_source_range` says to someone who selected words. */
export function restoreReason(error: unknown): string {
	const text = tidyReason(batchReason(error));
	const which = /^The cut could have been made on (.+?), and the clips after it/.exec(text);
	if (which)
		return `Cannot tell which track this cut was made on (${which[1]}), and where the clips after it end up depends on it: undo the cut instead`;
	// It works as a cut made on one track and not on another, and the panel has no way to say which it was.
	const only = /^If the cut was made on (.+?): (.+) \(made on (.+?) it would be put back: name the track it was made on, or undo the cut instead\)$/s.exec(text);
	if (only)
		return `Cannot tell which track this cut was made on: put back as one made on ${only[3]} it works, as one made on ${only[1]} it does not (${only[2]}); undo the cut instead`;
	if (text.startsWith('No clip ends where that range starts'))
		return 'Restore from the first or the last cut word: a word in the middle of a cut has nothing beside it to come back to';
	if (text.startsWith('No clip of that footage is on the timeline'))
		return 'None of this footage is on the timeline, so there is nothing to put the words back next to';
	return text;
}

/**
 * The words of `selected` that are cut from the timeline, as one revision of restores (`restore_source_range`, the
 * inverse of the cut): each run of cut words is a span of the asset's footage, from its first word's start to its last
 * word's end, less what some clip still shows — the pauses a cut left either side stay where they are. Each stretch that
 * is missing comes back next to the footage beside it, so a stretch in the middle of a cut, with nothing beside it, is
 * refused. With `timeline`, every op is tried on a copy of it, in order, as the engine will run them, and the first
 * refusal is `refused`; without, nothing is asked and `refused` is `null`. `trackOf` says the track a stretch was cut on
 * when it is known (`cutTrack`); a restore the choice of track would change is refused without it.
 */
export function planRestoreWords(
	layout: TxLayout,
	selected: readonly number[],
	gone: readonly boolean[],
	clips: TxClips,
	assetId: string | null,
	check?: { timeline: Timeline; footage: SourceLimits },
	trackOf?: (from: number, to: number) => string | undefined
): RestoreWordsPlan {
	const runs: [number, number][] = [];
	for (const t of selected) {
		if (!gone[t]) continue;
		const tail = runs[runs.length - 1];
		if (tail && t === tail[1] + 1) tail[1] = t;
		else runs.push([t, t]);
	}
	const union = shownUnion(clips);
	const stretches: [number, number][] = [];
	let words = 0;
	for (const [r0, r1] of runs) {
		let a = Infinity;
		let b = -Infinity;
		for (let t = r0; t <= r1; t++) {
			a = Math.min(a, layout.tokens[t].start);
			b = Math.max(b, layout.tokens[t].end);
			words += layout.tokens[t].to - layout.tokens[t].from;
		}
		if (b - a > EPS) stretches.push(...subtract(a, b, union));
	}
	stretches.sort((p, q) => p[0] - q[0]);
	const ops: EditOp[] = assetId
		? stretches.map(([from, to]) => {
				const track_id = trackOf?.(from, to);
				return { tool: 'restore_source_range', args: { asset_id: assetId, from, to, ...(track_id ? { track_id } : {}) } };
			})
		: [];
	const text = tokenText(
		layout,
		runs.flatMap(([r0, r1]) => Array.from({ length: r1 - r0 + 1 }, (_, i) => r0 + i))
	);
	const plan: RestoreWordsPlan = {
		ops,
		words,
		seconds: stretches.reduce((n, [a, b]) => n + (b - a), 0),
		label: text ? `Restore ${quoted(text)}` : 'Restore from the transcript',
		refused: null,
		tooMany: ops.length > MAX_EDITS,
		checked: false
	};
	if (check && ops.length > 0 && ops.length <= LIVE_RESTORE_CHECKS) {
		plan.checked = true;
		let timeline = check.timeline;
		const env = { ripple: false, links: true, footage: check.footage, hasAudio: () => false };
		for (const { args } of ops) {
			try {
				timeline = restoreRange(timeline, env, assetId!, args!.from as number, args!.to as number, args!.track_id as string | undefined).timeline;
			} catch (e) {
				plan.refused = restoreReason(e);
				break;
			}
		}
	}
	return plan;
}

/** Why a batch was refused, without the `op 2 (cut_clip_range): ` the batch puts in front: the panel names the op. */
export function batchReason(e: unknown): string {
	return (e instanceof Error ? e.message : String(e)).replace(/^op \d+ \([a-z_]+\):\s*/, '');
}

// The Transcript panel as text you select and cut. A line's words are what a selection runs over when it has word
// times; a line without them is one piece. The keys move the selection, a filter narrows the lines, and a selection
// becomes the `cut_clip_range` ops of ONE `apply_edits` revision — or, for a run that is gone, the one `trim` that
// puts it back where it was cut out. The panel draws what this returns; nothing here reads the page.

import { MAX_EDITS } from './batch-edits';
import type { TranscriptSpan } from './editor-ui.svelte';
import { isRamped } from './speed-ramp';
import { clipShowing, srcToTimeline } from './transcript';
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
 *  plays from the selection, Escape lets it go; Delete, Select all and Copy are whatever keys the user has bound to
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

/** Whether each token is gone from the timeline: no clip of the asset shows any of it (the rule a line is struck
 *  through by, `clipShowing`). */
export function goneTokens(layout: TxLayout, assetId: string | null, tracks: readonly Track[]): boolean[] {
	const spans = tracks
		.flatMap((t) => t.clips)
		.filter((c) => c.asset_id === assetId)
		.map(windowOf)
		.sort((a, b) => a[0] - b[0]);
	const union: [number, number][] = [];
	for (const [a, b] of spans) {
		const tail = union[union.length - 1];
		if (tail && a <= tail[1]) tail[1] = Math.max(tail[1], b);
		else union.push([a, b]);
	}
	return layout.tokens.map(({ start, end }) => {
		// The first stretch that ends after the token starts, by halving.
		let lo = 0;
		let hi = union.length;
		while (lo < hi) {
			const mid = (lo + hi) >> 1;
			if (union[mid][1] > start) hi = mid;
			else lo = mid + 1;
		}
		const u = union[lo];
		if (!u) return true;
		return end > start ? !(Math.min(end, u[1]) - Math.max(start, u[0]) > 0) : !(start > u[0] && start < u[1]);
	});
}

/** Where to play from for a token: the start of the part of it the timeline shows, and the end of that part. */
export function playFrom(token: TxToken, assetId: string | null, tracks: readonly Track[]): { at: number; end: number } | null {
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

interface Placed {
	clip: Clip;
	track: Track;
	order: number;
}

/** The clips of the asset in the order a selection is cut from them: by track, then time — the order `clipShowing`
 *  breaks a tie in. The track matters: a linked cut closes up the named clip's own track, while on its partners' tracks
 *  only the linked clips follow and the rest stay put, so naming the interview's sound on A1 rather than its picture on
 *  V1 would leave the b-roll after it standing behind a gap. */
function placed(assetId: string | null, tracks: readonly Track[]): Placed[] {
	const out: Placed[] = [];
	tracks.forEach((track, order) => {
		for (const clip of track.clips) if (clip.asset_id === assetId) out.push({ clip, track, order });
	});
	return out.sort((p, q) => p.order - q.order || p.clip.timeline_start - q.clip.timeline_start);
}

/** `[lo, hi]` less every stretch of `taken`. */
function subtract(lo: number, hi: number, taken: readonly [number, number][]): [number, number][] {
	let free: [number, number][] = [[lo, hi]];
	for (const [a, b] of taken) {
		free = free.flatMap(([x, y]): [number, number][] => {
			if (b <= x || a >= y) return [[x, y]];
			return [
				[x, Math.min(a, y)],
				[Math.max(b, x), y]
			].filter(([p, q]) => q - p > EPS) as [number, number][];
		});
	}
	return free.filter(([p, q]) => q - p > EPS);
}

const stretch = (c: Clip, from: number, to: number): [number, number] => {
	const a = srcToTimeline(c, from);
	const b = srcToTimeline(c, to);
	return [Math.min(a, b), Math.max(a, b)];
};

/**
 * The selection as one revision of cuts. Each run of selected tokens (a line the filter hides ends a run) is a span of
 * the asset's footage, from its first word's start to its last word's end — the pauses inside it go, those either side
 * stay. Every part of that span on the timeline is cut from one clip that shows it, the first by track and time; the
 * clips linked to it lose the same stretch with it (the op's own sync lock), and any other clip showing the same
 * footage again is left alone and drawn as such. One op per clip a run touches.
 */
export function planCut(
	layout: TxLayout,
	selected: readonly number[],
	gone: readonly boolean[],
	assetId: string | null,
	tracks: readonly Track[]
): CutPlan {
	const runs: [number, number][] = [];
	for (const t of selected) {
		const tail = runs[runs.length - 1];
		if (tail && t === tail[1] + 1) tail[1] = t;
		else runs.push([t, t]);
	}
	const clips = placed(assetId, tracks);
	const all = tracks.flatMap((track) => track.clips.map((clip) => ({ clip, track })));
	const targets: { clip: Clip; track: Track; order: number; from: number; to: number; at: number }[] = [];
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
		for (const { clip, track, order } of clips) {
			if (carried.has(clip.id)) continue;
			const [w0, w1] = windowOf(clip);
			const lo = Math.max(a, w0);
			const hi = Math.min(b, w1);
			if (hi - lo <= EPS) continue;
			const free = subtract(lo, hi, taken);
			if (free.length === 0) {
				const [s, e] = stretch(clip, lo, hi);
				spans.push({ clip_id: clip.id, track_id: track.id, start: s, end: e, cut: false });
				continue;
			}
			for (const [from, to] of free) targets.push({ clip, track, order, from, to, at: stretch(clip, from, to)[0] });
			taken.push([lo, hi]);
			if (clip.link_id) for (const p of all) if (p.clip.link_id === clip.link_id && p.clip.id !== clip.id) carried.add(p.clip.id);
		}
	}
	targets.sort((p, q) => q.at - p.at || p.order - q.order);
	for (const { clip, track, from, to } of targets) {
		const [s, e] = stretch(clip, from, to);
		spans.push({ clip_id: clip.id, track_id: track.id, start: s, end: e, cut: true });
		if (!clip.link_id) continue;
		for (const p of all) {
			if (p.clip.link_id !== clip.link_id || p.clip.id === clip.id) continue;
			const ps = Math.max(s, p.clip.timeline_start);
			const pe = Math.min(e, p.clip.timeline_start + clipDuration(p.clip));
			if (pe - ps > EPS) spans.push({ clip_id: p.clip.id, track_id: p.track.id, start: ps, end: pe, cut: true });
		}
	}
	const seconds = targets.reduce((n, { clip, from, to }) => {
		const [s, e] = stretch(clip, from, to);
		return n + e - s;
	}, 0);
	const live = selected.filter((t) => !gone[t]);
	const words = live.reduce((n, t) => n + layout.tokens[t].to - layout.tokens[t].from, 0);
	const text = tokenText(layout, live);
	return {
		ops: targets.map(({ clip, from, to }) => ({ tool: 'cut_clip_range', args: { clip_id: clip.id, from, to } })),
		spans,
		words,
		seconds,
		locked: [...new Set(targets.filter((t) => t.track.locked).map((t) => t.track.name))],
		label: text ? `Cut ${quoted(text)}` : 'Cut from the transcript',
		tooMany: targets.length > MAX_EDITS
	};
}

/** Why a batch was refused, without the `op 2 (cut_clip_range): ` the batch puts in front: the panel names the op. */
export function batchReason(e: unknown): string {
	return (e instanceof Error ? e.message : String(e)).replace(/^op \d+ \([a-z_]+\):\s*/, '');
}

// ---- putting a cut run back -------------------------------------------------------------------------------------

export interface RestorePlan {
	op: EditOp;
	label: string;
}

/**
 * Put a run of gone tokens back where it was cut out, as one rippling `trim`: the clip that ends where the run's
 * footage began is played on to the run's end (or, with none, the clip that starts where it ended is started at the
 * run's start), and its linked partners follow the edge they share. Only when that is exactly the run — nothing of
 * the token before it (or after it) is missing too, so the clip ends in the pause before the run — on a clip that
 * plays forward without a speed ramp, on a track that is not locked; else `null`, and Undo is the way back.
 */
export function planRestore(
	layout: TxLayout,
	run: readonly [number, number],
	gone: readonly boolean[],
	assetId: string | null,
	tracks: readonly Track[],
	duration?: number
): RestorePlan | null {
	const [r0, r1] = run;
	if (r0 < 0 || r1 >= layout.tokens.length || r1 < r0) return null;
	let a = Infinity;
	let b = -Infinity;
	for (let t = r0; t <= r1; t++) {
		if (!gone[t]) return null;
		a = Math.min(a, layout.tokens[t].start);
		b = Math.max(b, layout.tokens[t].end);
	}
	if (!(b - a > EPS) || (duration !== undefined && b > duration + EPS)) return null;
	// The pause before the run (from the end of the token before it) and the one after it (to the start of the next).
	const lo = Math.min(a, r0 > 0 ? layout.tokens[r0 - 1].end : 0);
	const hi = Math.max(b, r1 + 1 < layout.tokens.length ? layout.tokens[r1 + 1].start : Infinity);
	const able = placed(assetId, tracks).filter(({ clip, track }) => (clip.speed ?? 1) > 0 && !isRamped(clip) && !track.locked);
	const text = quoted(tokenText(layout, Array.from({ length: r1 - r0 + 1 }, (_, i) => r0 + i)));
	const before = able
		.filter(({ clip }) => clip.source_out >= lo - EPS && clip.source_out <= a + EPS)
		.sort((p, q) => q.clip.source_out - p.clip.source_out)[0];
	if (before) return { op: { tool: 'trim', args: { clip_id: before.clip.id, source_out: b, ripple: true } }, label: `Restore ${text}` };
	const after = able
		.filter(({ clip }) => clip.source_in <= hi + EPS && clip.source_in >= b - EPS)
		.sort((p, q) => p.clip.source_in - q.clip.source_in)[0];
	if (after) return { op: { tool: 'trim', args: { clip_id: after.clip.id, source_in: a, ripple: true } }, label: `Restore ${text}` };
	return null;
}

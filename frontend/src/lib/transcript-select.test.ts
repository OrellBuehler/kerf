import { describe, expect, test } from 'bun:test';
import { MAX_EDITS } from './batch-edits';
import {
	filterTranscript,
	goneTokens,
	indexClips,
	layoutTranscript,
	listIntent,
	moveSelection,
	planCut,
	planRestoreWords,
	cutTrack,
	rememberCuts,
	restoreReason,
	revisionStamp,
	LIVE_RESTORE_CHECKS,
	onTimeline,
	quoted,
	selectedTokens,
	tokenText,
	wholeLine,
	type TxCursor,
	type TxIntent
} from './transcript-select';
import { cutRange, restoreRange } from './link-ops';
import { clipShowing, srcToTimeline } from './transcript';
import type { Clip, EditOp, Timeline, Track, TranscriptSegment } from './types';

// Three lines of asset `a`: the first and last with word times, the middle one without (one piece).
// Tokens: line 0 → 0 1 2, line 1 → 3, line 2 → 4 5 6 7 8.
const w = (text: string, start: number, end: number) => ({ text, start, end });
const SEGMENTS: TranscriptSegment[] = [
	{ start: 0, end: 4, text: 'Hello there, friend.', words: [w('Hello', 0.2, 0.6), w('there,', 0.7, 1.1), w('friend.', 1.2, 1.9)] },
	{ start: 4, end: 8, text: 'Café owners say ünits.' },
	{
		start: 8,
		end: 12,
		text: 'We are talking about editing.',
		words: [w('We', 8.1, 8.3), w('are', 8.4, 8.6), w('talking', 8.7, 9.2), w('about', 9.3, 9.6), w('editing.', 9.7, 10.4)]
	}
];
const layout = layoutTranscript(SEGMENTS);
const ALL = [0, 1, 2];

const clip = (over: Partial<Clip>): Clip =>
	({ id: 'v', asset_id: 'a', source_in: 0, source_out: 12, timeline_start: 0, volume: 1, fade_in: 0, fade_out: 0, ...over }) as Clip;
const track = (id: string, clips: Clip[], over: Partial<Track> = {}): Track => ({ id, kind: 'video', name: id.toUpperCase(), clips, ...over }) as Track;
/** V1: the interview's picture `v` then a b-roll; A1: its sound `s`, linked to `v`. */
const linked = (): Track[] => [
	track('v1', [clip({ id: 'v', link_id: 'L', source_audio: false }), clip({ id: 'x', asset_id: 'b', source_out: 5, timeline_start: 12 })]),
	track('a1', [clip({ id: 's', link_id: 'L' })], { kind: 'audio' })
];
const goneOf = (tracks: Track[]) => goneTokens(layout, indexClips('a', tracks));
const cutOf = (picked: number[], tracks: Track[]) => planCut(layout, picked, goneOf(tracks), indexClips('a', tracks));

describe('layoutTranscript', () => {
	test('a line with word times is a token per word, one without is one token', () => {
		expect(layout.lines).toEqual([
			[0, 2],
			[3, 3],
			[4, 8]
		]);
		expect(layout.tokens[1]).toEqual({ line: 0, from: 1, to: 2, start: 0.7, end: 1.1 });
		expect(layout.tokens[3]).toEqual({ line: 1, from: 0, to: 4, start: 4, end: 8 });
		// The words drawn are the ones a filter matches: the line without times is its text, a word each.
		expect(layout.words[1]).toEqual(['Café', 'owners', 'say', 'ünits.']);
	});

	test('a line whose word times are broken is one piece; an empty line is still a line', () => {
		const odd = layoutTranscript([
			{ start: 0, end: 2, text: 'a b', words: [w('a', 0, 1), w('b', Number.NaN, 2)] },
			{ start: 3, end: 3, text: '' }
		]);
		expect(odd.tokens).toEqual([
			{ line: 0, from: 0, to: 2, start: 0, end: 2 },
			{ line: 1, from: 0, to: 1, start: 3, end: 3 }
		]);
		expect(odd.words[1]).toEqual(['']);
	});

	test('the text of a selection is its words', () => {
		expect(tokenText(layout, [2, 3, 4])).toBe('friend. Café owners say ünits. We');
	});
});

describe('selectedTokens', () => {
	test('runs from anchor to focus either way round, over the lines shown only', () => {
		expect(selectedTokens({ anchor: 5, focus: 2 }, layout, new Set(ALL))).toEqual([2, 3, 4, 5]);
		expect(selectedTokens({ anchor: 2, focus: 5 }, layout, new Set([0, 2]))).toEqual([2, 4, 5]);
		expect(selectedTokens(null, layout, new Set(ALL))).toEqual([]);
	});
});

describe('listIntent', () => {
	const key = (k: string, mods: Partial<Record<'shiftKey' | 'ctrlKey' | 'metaKey' | 'altKey', boolean>> = {}) => ({
		key: k,
		shiftKey: false,
		ctrlKey: false,
		metaKey: false,
		altKey: false,
		...mods
	});

	test('the arrows move, with Shift they extend; with another modifier they are not the list’s', () => {
		expect(listIntent(key('ArrowDown'), 'playback.nextEdit')).toEqual({ kind: 'move', move: 'down', extend: false });
		expect(listIntent(key('ArrowLeft', { shiftKey: true }), 'playback.jumpBack')).toEqual({ kind: 'move', move: 'left', extend: true });
		expect(listIntent(key('ArrowDown', { ctrlKey: true }), null)).toBeNull();
		expect(listIntent(key('ArrowUp', { altKey: true }), null)).toBeNull();
	});

	test('Enter moves the playhead to the selection and Escape lets it go', () => {
		expect(listIntent(key('Enter'), null)).toEqual({ kind: 'seek' });
		expect(listIntent(key('Enter', { shiftKey: true }), null)).toBeNull();
		expect(listIntent(key('Escape'), 'edit.clearSelection')).toEqual({ kind: 'clear' });
	});

	test('delete, select all and copy are whatever keys those actions are bound to', () => {
		expect(listIntent(key('Delete'), 'edit.delete')).toEqual({ kind: 'cut' });
		expect(listIntent(key('Backspace'), 'edit.delete')).toEqual({ kind: 'cut' });
		expect(listIntent(key('Delete', { shiftKey: true }), 'edit.rippleDelete')).toEqual({ kind: 'cut' });
		expect(listIntent(key('x'), 'edit.delete')).toEqual({ kind: 'cut' });
		expect(listIntent(key('Delete'), null)).toBeNull();
		expect(listIntent(key('a', { ctrlKey: true }), 'edit.selectAll')).toEqual({ kind: 'all' });
		expect(listIntent(key('c', { ctrlKey: true }), 'edit.copy')).toEqual({ kind: 'copy' });
	});

	test('restore is whatever key the restore action is bound to', () => {
		expect(listIntent(key('Backspace', { ctrlKey: true, shiftKey: true }), 'edit.restoreWords')).toEqual({ kind: 'restore' });
		expect(listIntent(key('r'), 'edit.restoreWords')).toEqual({ kind: 'restore' });
		expect(listIntent(key('Backspace', { ctrlKey: true, shiftKey: true }), null)).toBeNull();
	});

	test('the rest is the page’s: Space still plays', () => {
		expect(listIntent(key(' '), 'playback.toggle')).toBeNull();
		expect(listIntent(key('x', { ctrlKey: true }), 'edit.cut')).toBeNull();
	});
});

describe('moveSelection', () => {
	const move = (m: 'up' | 'down' | 'left' | 'right', extend = false): TxIntent => ({ kind: 'move', move: m, extend });
	const run = (from: TxCursor, keys: TxIntent[], shown = ALL) => keys.reduce((at, k) => moveSelection(at, k, layout, shown), from);
	const none: TxCursor = { sel: null, line: null };
	const line = (n: number): TxCursor => ({ sel: wholeLine(layout, n), line: n });

	test('with nothing selected an arrow takes the line the keyboard is on', () => {
		expect(run(none, [move('down')])).toEqual(line(0));
		expect(run({ sel: null, line: 2 }, [move('up')])).toEqual(line(2));
		expect(run({ sel: null, line: 1 }, [move('right')])).toEqual(line(1));
	});

	test('Up and Down take the whole line before or after, and stop at the ends', () => {
		expect(run(line(0), [move('down')])).toEqual(line(1));
		expect(run(line(0), [move('down'), move('down'), move('down')])).toEqual(line(2));
		expect(run(line(1), [move('up'), move('up')])).toEqual(line(0));
		// From a few words, the next line whole.
		expect(run({ sel: { anchor: 5, focus: 6 }, line: 2 }, [move('up')])).toEqual(line(1));
	});

	test('Shift+Down grows a line at a time from the anchor and Shift+Up gives it back', () => {
		const grown = run(line(0), [move('down', true), move('down', true)]);
		expect(grown.sel).toEqual({ anchor: 0, focus: 8 });
		expect(run(grown, [move('up', true)]).sel).toEqual({ anchor: 0, focus: 3 });
		expect(run(grown, [move('up', true), move('up', true)]).sel).toEqual({ anchor: 0, focus: 2 });
	});

	test('Shift+Up from a whole line keeps that line and takes the one above', () => {
		const up = run(line(2), [move('up', true)]);
		expect(selectedTokens(up.sel, layout, new Set(ALL))).toEqual([3, 4, 5, 6, 7, 8]);
		expect(up.line).toBe(1);
		// And back down: the anchor's line alone again.
		expect(selectedTokens(run(up, [move('down', true)]).sel, layout, new Set(ALL))).toEqual([4, 5, 6, 7, 8]);
	});

	test('Shift+Down from a few words keeps the anchor where it is', () => {
		const from: TxCursor = { sel: { anchor: 1, focus: 1 }, line: 0 };
		expect(run(from, [move('down', true)]).sel).toEqual({ anchor: 1, focus: 3 });
	});

	test('Left and Right step a word, across lines, or collapse a selection to its end', () => {
		const one = (t: number): TxCursor => ({ sel: { anchor: t, focus: t }, line: layout.tokens[t].line });
		expect(run(one(1), [move('right')])).toEqual(one(2));
		expect(run(one(2), [move('right')])).toEqual(one(3));
		expect(run(one(3), [move('right')])).toEqual(one(4));
		expect(run(one(8), [move('right')])).toEqual(one(8));
		expect(run(one(0), [move('left')])).toEqual(one(0));
		expect(run(line(0), [move('right')])).toEqual(one(2));
		expect(run(line(0), [move('left')])).toEqual(one(0));
	});

	test('Shift+Left and Shift+Right move the free end a word', () => {
		const from: TxCursor = { sel: { anchor: 1, focus: 1 }, line: 0 };
		expect(run(from, [move('right', true), move('right', true)]).sel).toEqual({ anchor: 1, focus: 3 });
		expect(run(from, [move('left', true), move('left', true)]).sel).toEqual({ anchor: 1, focus: 0 });
	});

	test('a line the filter hides is stepped over', () => {
		const shown = [0, 2];
		expect(run({ sel: { anchor: 2, focus: 2 }, line: 0 }, [move('right')], shown).sel).toEqual({ anchor: 4, focus: 4 });
		expect(run(line(0), [move('down')], shown)).toEqual(line(2));
		expect(run(line(2), [move('up', true)], shown).sel).toEqual({ anchor: 8, focus: 0 });
		// A selection on a line that is no longer shown starts again from the line the keyboard is on.
		expect(run({ sel: wholeLine(layout, 1), line: 1 }, [move('down')], shown)).toEqual(line(0));
	});

	test('select all takes every line shown', () => {
		const all = run(none, [{ kind: 'all' }], [0, 2]);
		expect(all.sel).toEqual({ anchor: 0, focus: 8 });
		expect(selectedTokens(all.sel, layout, new Set([0, 2]))).toEqual([0, 1, 2, 4, 5, 6, 7, 8]);
	});

	test('nothing shown, nothing selected', () => {
		expect(run(line(1), [move('down')], [])).toEqual(none);
	});
});

describe('filterTranscript', () => {
	const hits = (q: string) => {
		const f = filterTranscript(SEGMENTS, q);
		return f && { lines: [...f.lines], words: Object.fromEntries([...f.words].map(([l, s]) => [l, [...s]])) };
	};

	test('the words in order, the last one perhaps only begun', () => {
		expect(hits('talk')).toEqual({ lines: [2], words: { 2: [2] } });
		expect(hits('talking about')).toEqual({ lines: [2], words: { 2: [2, 3] } });
		expect(hits('tal about')).toEqual({ lines: [], words: {} });
	});

	test('case, accents and punctuation do not matter', () => {
		expect(hits('CAFE')).toEqual({ lines: [1], words: { 1: [0] } });
		expect(hits('there friend')).toEqual({ lines: [0], words: { 0: [1, 2] } });
		expect(hits('Units')).toEqual({ lines: [1], words: { 1: [3] } });
	});

	test('a phrase may run from one line into the next', () => {
		expect(hits('friend café')).toEqual({ lines: [0, 1], words: { 0: [2], 1: [0] } });
	});

	test('a query with no word in it filters nothing', () => {
		expect(filterTranscript(SEGMENTS, '')).toBeNull();
		expect(filterTranscript(SEGMENTS, '  !? ')).toBeNull();
	});
});

describe('goneTokens', () => {
	test('a token is gone when no clip of the asset shows any of it', () => {
		const tracks = [track('v1', [clip({ source_out: 1 }), clip({ id: 'y', source_in: 8.5, source_out: 9, timeline_start: 1 })])];
		expect(goneOf(tracks)).toEqual([false, false, true, true, true, false, false, true, true]);
		// Another asset's clip shows none of it.
		expect(goneOf([track('v1', [clip({ asset_id: 'b' })])]).every(Boolean)).toBe(true);
	});

	test('overlapping clips count once', () => {
		const tracks = [track('v1', [clip({ source_out: 5 }), clip({ id: 'y', source_in: 3, source_out: 9, timeline_start: 5 })])];
		expect(goneOf(tracks)).toEqual([false, false, false, false, false, false, false, true, true]);
	});

	test('a sliver of float noise at a cut is not the word shown', () => {
		// "friend." (1.2 – 1.9) cut out of a linked pair that starts at 0.7: the sound's tail piece comes out a hair early.
		const tracks = [
			track('v1', [
				clip({ id: 'v', source_out: 1.2, timeline_start: 0.7, link_id: 'L' }),
				clip({ id: "v'", source_in: 1.9, timeline_start: 1.9, link_id: 'M' })
			]),
			track('a1', [
				clip({ id: 's', source_out: 1.2, timeline_start: 0.7, link_id: 'L' }),
				clip({ id: "s'", source_in: 1.8999999999999995, timeline_start: 1.9, link_id: 'M' })
			])
		];
		expect(goneOf(tracks).slice(0, 4)).toEqual([false, false, true, false]);
		expect(clipShowing(layout.tokens[2], 'a', tracks)).toBeNull();
		// So the cut word reads as cut and offers nothing to cut ("1 word · 0.0 s", then "already cut", with any overlap).
		const p = cutOf([2], tracks);
		expect([p.ops, p.words]).toEqual([[], 0]);
	});
});

describe('onTimeline', () => {
	test('is the part of the token the timeline shows', () => {
		const tracks = [track('v1', [clip({ source_in: 0.4, source_out: 12, timeline_start: 3 })])];
		expect(onTimeline(layout.tokens[0], 'a', tracks)).toEqual({ at: 3, end: expect.closeTo(3.2, 9) as unknown as number });
		expect(onTimeline(layout.tokens[0], 'a', [])).toBeNull();
	});
});

/** Run a plan's ops one after the other through the TS mirror of the engine's `cut_clip_range`, as the batch does. */
function runCuts(tracks: Track[], ops: EditOp[]): Track[] {
	const env = { ripple: false, links: true, footage: new Map([['a', 12], ['b', 12]]), hasAudio: () => true };
	let tl = { tracks: structuredClone(tracks), overlays: [], markers: [] } as unknown as Timeline;
	for (const { args = {} } of ops) tl = cutRange(tl, env, args.clip_id as string, args.from as number, args.to as number).timeline;
	return tl.tracks;
}

describe('planCut', () => {
	test('a few words of a linked picture and sound are one op on the picture, and both lose the stretch', () => {
		const p = cutOf([1, 2], linked());
		expect(p.ops).toEqual([{ tool: 'cut_clip_range', args: { clip_id: 'v', from: 0.7, to: 1.9 } }]);
		expect(p.spans).toEqual([
			{ clip_id: 'v', track_id: 'v1', start: 0.7, end: 1.9, cut: true },
			{ clip_id: 's', track_id: 'a1', start: 0.7, end: 1.9, cut: true }
		]);
		expect(p.words).toBe(2);
		expect(p.seconds).toBeCloseTo(1.2, 9);
		expect(p.label).toBe('Cut “there, friend.”');
		expect(p.locked).toEqual([]);
		expect(p.tooMany).toBe(false);
	});

	test('a line the filter hides splits the selection: two cuts, the later one first', () => {
		const p = cutOf([2, 4], linked());
		expect(p.ops.map((o) => o.args)).toEqual([
			{ clip_id: 'v', from: 8.1, to: 8.3 },
			{ clip_id: 'v', from: 1.2, to: 1.9 }
		]);
		expect(goneOf(runCuts(linked(), p.ops))).toEqual([false, false, true, false, true, false, false, false, false]);
	});

	test('a selection over two clips cuts each its part — the pause between them too — the later first', () => {
		const tracks = [track('v1', [clip({ source_out: 5 }), clip({ id: 'v2', source_in: 5, timeline_start: 5 })])];
		const p = cutOf([2, 3, 4], tracks);
		expect(p.ops.map((o) => o.args)).toEqual([
			{ clip_id: 'v2', from: 5, to: 8.3 },
			{ clip_id: 'v', from: 1.2, to: 5 }
		]);
		expect(goneOf(runCuts(tracks, p.ops)).slice(2, 5)).toEqual([true, true, true]);
	});

	test('a reversed clip: the lower footage plays later, so it is cut first, and the second cut still finds its clip', () => {
		const tracks = [track('v1', [clip({ speed: -1 })])];
		const p = cutOf([2, 4], tracks);
		expect(p.ops.map((o) => o.args)).toEqual([
			{ clip_id: 'v', from: 1.2, to: 1.9 },
			{ clip_id: 'v', from: 8.1, to: 8.3 }
		]);
		expect(p.spans.map((s) => [s.start, s.end].map((t) => +t.toFixed(6)))).toEqual([
			[10.1, 10.8],
			[3.7, 3.9]
		]);
		expect(goneOf(runCuts(tracks, p.ops))).toEqual([false, false, true, false, true, false, false, false, false]);
	});

	test('a ramped clip: the cut is in footage time, drawn where the ramp plays it', () => {
		const ramped = clip({ speed_ramp: [{ time: 0, speed: 1 }, { time: 4, speed: 2 }] });
		const tracks = [track('v1', [ramped])];
		const p = cutOf([5, 6], tracks);
		expect(p.ops.map((o) => o.args)).toEqual([{ clip_id: 'v', from: 8.4, to: 9.2 }]);
		expect(p.spans[0].start).toBeCloseTo(srcToTimeline(ramped, 8.4), 9);
		expect(p.spans[0].end).toBeCloseTo(srcToTimeline(ramped, 9.2), 9);
		expect(p.spans[0].end - p.spans[0].start).toBeLessThan(0.8);
		expect(goneOf(runCuts(tracks, p.ops)).slice(4, 8)).toEqual([false, true, true, false]);
	});

	test('the same footage playing again elsewhere is left alone and drawn as such', () => {
		const tracks = [...linked(), track('v2', [clip({ id: 'again', timeline_start: 30 })])];
		const p = cutOf([0], tracks);
		expect(p.ops).toHaveLength(1);
		expect(p.spans.find((s) => s.clip_id === 'again')).toEqual({ clip_id: 'again', track_id: 'v2', start: 30.2, end: 30.6, cut: false });
	});

	test('what is already gone is not cut again, and is not counted', () => {
		const tracks = [track('v1', [clip({ source_out: 1 })])];
		const p = cutOf([0, 1, 2], tracks);
		expect(p.ops.map((o) => o.args)).toEqual([{ clip_id: 'v', from: 0.2, to: 1 }]);
		expect(p.words).toBe(2);
		const none = cutOf([3], tracks);
		expect(none.ops).toEqual([]);
		expect(none.words).toBe(0);
		expect(none.label).toBe('Cut from the transcript');
	});

	test('a locked track is named before anything is asked', () => {
		const tracks = linked();
		tracks[0].locked = true;
		expect(cutOf([0], tracks).locked).toEqual(['V1']);
	});

	test('more cuts than one revision runs is said up front', () => {
		const many: TranscriptSegment[] = Array.from({ length: MAX_EDITS + 1 }, (_, i) => ({ start: i, end: i + 1, text: `w${i}` }));
		const big = layoutTranscript(many);
		const tracks = Array.from({ length: MAX_EDITS + 1 }, (_, i) =>
			track(`t${i}`, [clip({ id: `c${i}`, source_in: i, source_out: i + 1, timeline_start: i })])
		);
		const idx = indexClips('a', tracks);
		const p = planCut(big, big.tokens.map((_, i) => i), goneTokens(big, idx), idx);
		expect(p.ops).toHaveLength(MAX_EDITS + 1);
		expect(p.tooMany).toBe(true);
	});
});

describe('planRestoreWords', () => {
	const FOOTAGE = new Map([
		['a', 60],
		['b', 60]
	]);
	const tl = (tracks: Track[]) => ({ tracks }) as unknown as Timeline;
	/** The linked pair with `spans` of the interview cut out of it — the cut the transcript panel makes — and what the panel then asks. */
	function afterCuts(spans: [number, number][]) {
		let t = tl(linked());
		for (const [from, to] of spans) {
			const holder = t.tracks[0].clips.find((c) => c.asset_id === 'a' && c.source_in <= from && to <= c.source_out)!;
			t = cutRange(t, { ripple: false, links: true, footage: FOOTAGE, hasAudio: () => true }, holder.id, from, to).timeline;
		}
		return t;
	}
	/** What the panel asks, the cut having been made on V1 (the panel's memory of it) unless `named` is `false`. */
	const restoreOf = (picked: number[], t: Timeline, check = true, named = true) => {
		const idx = indexClips('a', t.tracks);
		return planRestoreWords(
			layout,
			picked,
			goneTokens(layout, idx),
			idx,
			'a',
			check ? { timeline: t, footage: FOOTAGE } : undefined,
			named ? () => 'v1' : undefined
		);
	};

	test('the words of a cut are one op for the stretch they took, and putting it back is the timeline before the cut', () => {
		const before = tl(linked());
		const t = afterCuts([[0.7, 1.9]]);
		const p = restoreOf([1, 2], t);
		expect(p.ops).toEqual([{ tool: 'restore_source_range', args: { asset_id: 'a', from: 0.7, to: 1.9, track_id: 'v1' } }]);
		expect(p.words).toBe(2);
		expect(p.seconds).toBeCloseTo(1.2, 9);
		expect(p.label).toBe('Restore “there, friend.”');
		expect(p.refused).toBeNull();
		expect(p.checked).toBe(true);
		expect(p.tooMany).toBe(false);
		const back = restoreRange(t, { ripple: false, links: true, footage: FOOTAGE, hasAudio: () => true }, 'a', 0.7, 1.9, 'v1').timeline;
		expect(back.tracks.map((x) => x.clips.map((c) => [c.timeline_start, c.source_in, c.source_out]))).toEqual(
			before.tracks.map((x) => x.clips.map((c) => [c.timeline_start, c.source_in, c.source_out]))
		);
	});

	test('only the cut words of a selection count: the ones still on the timeline are not put back twice', () => {
		const t = afterCuts([[0.7, 1.9]]);
		const p = restoreOf([0, 1, 2, 3], t);
		expect(p.ops).toEqual([{ tool: 'restore_source_range', args: { asset_id: 'a', from: 0.7, to: 1.9, track_id: 'v1' } }]);
		expect(p.words).toBe(2);
		expect(p.refused).toBeNull();
		const none = restoreOf([0, 3], t);
		expect(none.ops).toEqual([]);
		expect(none.words).toBe(0);
		expect(none.label).toBe('Restore from the transcript');
	});

	test('the pauses a cut left either side stay: two cuts with a word between them are two stretches, earliest first', () => {
		const t = afterCuts([
			[1.2, 1.9],
			[0.2, 0.6]
		]);
		const p = restoreOf([0, 1, 2], t);
		expect(p.ops.map((o) => [o.args!.from, o.args!.to])).toEqual([
			[0.2, 0.6],
			[1.2, 1.9]
		]);
		expect(p.refused).toBeNull();
		expect(p.words).toBe(2);
	});

	test('a word in the middle of a cut has nothing beside it, and the reason says where to start', () => {
		const t = afterCuts([[0.2, 1.9]]);
		const p = restoreOf([1], t);
		expect(p.ops).toHaveLength(1);
		expect(p.refused).toBe('Restore from the first or the last cut word: a word in the middle of a cut has nothing beside it to come back to');
		expect(restoreOf([0, 1], t).refused).toBeNull();
		expect(restoreOf([1, 2], t).refused).toBeNull();
	});

	test('a cut the panel did not make that works as one made on a track and not on another says so and to undo it instead', () => {
		const t = afterCuts([[0.7, 1.9]]);
		const p = restoreOf([1, 2], t, true, false);
		expect(p.ops).toEqual([{ tool: 'restore_source_range', args: { asset_id: 'a', from: 0.7, to: 1.9 } }]);
		expect(p.refused).toMatch(
			/^Cannot tell which track this cut was made on: put back as one made on V1 it works, as one made on A1 it does not \(the clip linked to this one would run into another clip on V1 at [0-9:.]+ that is not linked to it — move that clip first\); undo the cut instead$/
		);
	});

	test('two tracks that both work and end up differently are asked about by name', () => {
		const asked =
			'op 0 (restore_source_range): invalid argument: the cut could have been made on V1 or A1, and the clips after it that are not linked to it end up in different places depending on which: say which track it was made on, or undo the cut instead';
		expect(restoreReason(new Error(asked))).toBe(
			'Cannot tell which track this cut was made on (V1 or A1), and where the clips after it end up depends on it: undo the cut instead'
		);
		// A reason that is not about the track is left as the engine says it.
		expect(restoreReason(new Error('op 0 (restore_source_range): invalid argument: track V1 is locked'))).toBe('Track V1 is locked');
	});

	test('what the engine refuses is the reason: a locked track names itself', () => {
		const t = afterCuts([[0.7, 1.9]]);
		t.tracks[0].locked = true;
		expect(restoreOf([1, 2], t).refused).toBe('Track V1 is locked');
		const sound = afterCuts([[0.7, 1.9]]);
		sound.tracks[1].locked = true;
		expect(restoreOf([1, 2], sound).refused).toBe('A linked clip is on locked track A1 — unlock it first');
	});

	test('without a timeline to try them on nothing is asked, and as many ops as are asked about are the limit', () => {
		const t = afterCuts([[0.7, 1.9]]);
		const p = restoreOf([1, 2], t, false);
		expect(p.checked).toBe(false);
		expect(p.refused).toBeNull();
		expect(p.ops).toHaveLength(1);
		expect(LIVE_RESTORE_CHECKS).toBeLessThan(MAX_EDITS);
	});

	test('more stretches than one revision runs is said up front, and no footage on the timeline is a reason of its own', () => {
		const words = Array.from({ length: MAX_EDITS * 2 + 2 }, (_, i) => w('w', i, i + 0.5));
		const many = layoutTranscript([{ start: 0, end: words.length, text: 'w', words }]);
		const shown = [track('v1', [clip({ id: 'v', source_in: -1, source_out: -0.5 })])];
		const idx = indexClips('a', shown);
		const everyOther = many.tokens.map((_, i) => i).filter((i) => i % 2 === 0);
		const p = planRestoreWords(many, everyOther, goneTokens(many, idx), idx, 'a');
		expect(p.ops).toHaveLength(MAX_EDITS + 1);
		expect(p.tooMany).toBe(true);
		expect(restoreReason(new Error('op 0 (restore_source_range): invalid argument: no clip of that footage is on the timeline, so there is nothing to put the range back next to'))).toBe(
			'None of this footage is on the timeline, so there is nothing to put the words back next to'
		);
	});
});

describe('the track a cut was made on', () => {
	const cuts = [{ from: 0.7, to: 1.9, track_id: 'v1' }];

	test('the cut plan says the track of the clip each op names, in the ops order', () => {
		const tracks = linked();
		const p = cutOf([1, 2], tracks);
		expect(p.ops).toHaveLength(1);
		expect(p.cuts).toEqual([{ from: 0.7, to: 1.9, track_id: 'v1' }]);
		const both = cutOf([0, 1, 2, 4], tracks);
		expect(both.cuts.map((c) => [c.from, c.to])).toEqual(both.ops.map((o) => [o.args!.from as number, o.args!.to as number]));
	});

	/** The history list as the engine reports it: revisions 1..n, the one at `head` current, `at` the time each was recorded. */
	const history = (head: number, at: Record<number, string>) =>
		Object.keys(at)
			.map(Number)
			.sort((a, b) => a - b)
			.map((seq) => ({ seq, created_at: at[seq], current: seq === head }));

	test('it is known while the revision the cut left is the current one, for the footage it took and a part of it', () => {
		const memos = rememberCuts([], '4@t4', '5@t5', 'a', cuts);
		expect(memos).toEqual([{ asset_id: 'a', from: 0.7, to: 1.9, track_id: 'v1', rev: '5@t5' }]);
		expect(cutTrack(memos, '5@t5', 'a', 0.7, 1.9)).toBe('v1');
		expect(cutTrack(memos, '5@t5', 'a', 0.7, 1.2)).toBe('v1');
		expect(cutTrack(memos, '5@t5', 'a', 1.9, 2.5)).toBeUndefined();
		expect(cutTrack(memos, '5@t5', 'b', 0.7, 1.9)).toBeUndefined();
	});

	test('an edit that was not the panel own — or an undo — ends it, and a redo gives it back', () => {
		const memos = rememberCuts([], '4@t4', '5@t5', 'a', cuts);
		expect(cutTrack(memos, '6@t6', 'a', 0.7, 1.9)).toBeUndefined();
		expect(cutTrack(memos, '4@t4', 'a', 0.7, 1.9)).toBeUndefined();
		expect(cutTrack(memos, '5@t5', 'a', 0.7, 1.9)).toBe('v1');
		expect(cutTrack(memos, null, 'a', 0.7, 1.9)).toBeUndefined();
	});

	test('a revision number the engine reuses after an undo is not the revision the cut left', () => {
		// The cut is revision 2. Undo goes to 1; an unrelated edit then records revision 2 again — the same number, a later time.
		const cutRev = revisionStamp(history(2, { 1: 't1', 2: 't2' }));
		const memos = rememberCuts([], revisionStamp(history(1, { 1: 't1' })), cutRev, 'a', cuts);
		expect(cutTrack(memos, cutRev, 'a', 0.7, 1.9)).toBe('v1');
		const undone = revisionStamp(history(1, { 1: 't1', 2: 't2' }));
		expect(cutTrack(memos, undone, 'a', 0.7, 1.9)).toBeUndefined();
		const unrelated = revisionStamp(history(2, { 1: 't1', 2: 't3' }));
		expect(unrelated).not.toBe(cutRev);
		expect(cutTrack(memos, unrelated, 'a', 0.7, 1.9)).toBeUndefined();
		// And a redo, which brings the very revision back, brings the memo with it.
		expect(cutTrack(memos, revisionStamp(history(2, { 1: 't1', 2: 't2' })), 'a', 0.7, 1.9)).toBe('v1');
		// The panel's own next edit after the unrelated one starts from nothing it can trust.
		const next = rememberCuts(memos, unrelated, revisionStamp(history(3, { 1: 't1', 2: 't3', 3: 't4' })), 'a', []);
		expect(next).toEqual([]);
	});

	test('no current revision is no stamp', () => {
		expect(revisionStamp([])).toBeNull();
		expect(revisionStamp([{ seq: 1, created_at: 't1', current: false }])).toBeNull();
	});

	test('the panel own next edit keeps what is still true, drops what an outside edit made stale, and a re-cut replaces', () => {
		const first = rememberCuts([], '1@t1', '2@t2', 'a', cuts);
		const second = rememberCuts(first, '2@t2', '3@t3', 'a', [{ from: 5, to: 6, track_id: 'a1' }]);
		expect(second.map((m) => [m.from, m.track_id, m.rev])).toEqual([
			[0.7, 'v1', '3@t3'],
			[5, 'a1', '3@t3']
		]);
		// Somebody edited between (the project went 3 → 4 outside the panel): the older memos are not carried on.
		const third = rememberCuts(second, '4@t4', '5@t5', 'a', [{ from: 8, to: 9, track_id: 'v1' }]);
		expect(third.map((m) => [m.from, m.rev])).toEqual([[8, '5@t5']]);
		// A new cut over footage an older memo covers replaces it.
		const again = rememberCuts(second, '3@t3', '4@t4', 'a', [{ from: 0.8, to: 1.0, track_id: 'a1' }]);
		expect(again.map((m) => [m.from, m.track_id])).toEqual([
			[5, 'a1'],
			[0.8, 'a1']
		]);
		expect(rememberCuts(second, '3@t3', null, 'a', [])).toEqual([]);
	});
});

describe('a long transcript', () => {
	// 2,000 lines of nine words over 600 linked picture / sound pairs, every third line cut out: what the panel works out
	// on every change of the timeline, and the cut plan of everything selected, which it works out on every move of a
	// drag. The bound is loose on purpose — an all-pairs cut plan took hundreds of milliseconds here; this takes a few.
	const LINES = 2000;
	const segments: TranscriptSegment[] = Array.from({ length: LINES }, (_, l) => {
		const s = l * 3;
		return {
			start: s,
			end: s + 3,
			text: 'w '.repeat(9).trim(),
			words: Array.from({ length: 9 }, (_, k) => w('w', s + k * 0.32, s + k * 0.32 + 0.28))
		};
	});
	const big = layoutTranscript(segments);
	// Each pair plays two lines and the line after them is cut out (at word edges).
	const PAIRS = 600;
	const v: Clip[] = [];
	const a: Clip[] = [];
	for (let i = 0; i < PAIRS; i++) {
		const src = i * 9;
		v.push(clip({ id: `v${i}`, source_in: src, source_out: src + 6, timeline_start: i * 6, link_id: `L${i}`, source_audio: false }));
		a.push(clip({ id: `a${i}`, source_in: src, source_out: src + 6, timeline_start: i * 6, link_id: `L${i}` }));
	}
	const tracks = [track('v1', v), track('a1', a, { kind: 'audio' })];

	test('the gone words and a cut of everything stay fast', () => {
		const t0 = performance.now();
		const idx = indexClips('a', tracks);
		const gone = goneTokens(big, idx);
		const p = planCut(big, big.tokens.map((_, i) => i), gone, idx);
		const took = performance.now() - t0;
		// Every third line of the 1,800 the pairs span, and the 200 after the last pair.
		expect(gone.filter(Boolean).length).toBe((600 + 200) * 9);
		// One op per picture (its sound goes with it), the sound drawn with it.
		expect(p.ops).toHaveLength(PAIRS);
		expect(p.spans).toHaveLength(2 * PAIRS);
		expect(took).toBeLessThan(2000);
	});
});

describe('quoted', () => {
	test('short text whole, long text cut at a word', () => {
		expect(quoted('  Hello   there ')).toBe('“Hello there”');
		expect(quoted('Today we are talking about non-destructive editing.', 30)).toBe('“Today we are talking about…”');
		expect(quoted('a'.repeat(60), 10)).toBe(`“${'a'.repeat(9)}…”`);
	});
});

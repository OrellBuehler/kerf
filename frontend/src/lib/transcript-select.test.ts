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
	onTimeline,
	quoted,
	restorePlans,
	selectedTokens,
	tokenText,
	wholeLine,
	type TxCursor,
	type TxIntent
} from './transcript-select';
import { cutRange } from './link-ops';
import { clipShowing, srcToTimeline } from './transcript';
import { DEFAULT_TRANSFORM } from './types';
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
const restoresOf = (tracks: Track[]) => restorePlans(layout, goneOf(tracks), indexClips('a', tracks));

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
		// So the cut word reads as cut, offers nothing to cut, and can be put back.
		const p = cutOf([2], tracks);
		expect([p.ops, p.words]).toEqual([[], 0]);
		const r = restoresOf(tracks);
		expect(r.plans.map((x) => [x.first, x.last, x.op.args])).toEqual([[2, 2, { clip_id: 'v', source_out: 1.9, ripple: true }]]);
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

describe('restorePlans', () => {
	// Words 1–2 ("there, friend.") cut out of the linked pair: `v [0, 0.7)` `v' [1.9, 12)` on V1 over `s` `s'` on A1, the
	// b-roll after the picture on V1 (the cut closed V1 up, so it moved with it).
	const afterCut = (over: Partial<Clip> = {}) => [
		track('v1', [
			clip({ source_out: 0.7, link_id: 'L', source_audio: false, ...over }),
			clip({ id: "v'", source_in: 1.9, timeline_start: 0.7, link_id: 'M', source_audio: false, ...over }),
			clip({ id: 'x', asset_id: 'b', source_out: 5, timeline_start: 10.8 })
		]),
		track('a1', [clip({ id: 's', source_out: 0.7, link_id: 'L', ...over }), clip({ id: "s'", source_in: 1.9, timeline_start: 0.7, link_id: 'M', ...over })], {
			kind: 'audio'
		})
	];
	const restore = (tracks: Track[]) => restoresOf(tracks).plans.map((r) => ({ op: r.op.args, label: r.label, first: r.first, last: r.last }));

	test('a cut is put back by playing the piece before it on to where the piece after it starts', () => {
		const r = restoresOf(afterCut());
		expect(r.plans).toEqual([
			{ op: { tool: 'trim', args: { clip_id: 'v', source_out: 1.9, ripple: true } }, label: 'Restore “there, friend.”', first: 1, last: 2 }
		]);
		expect([...r.of]).toEqual([-1, 0, 0, -1, -1, -1, -1, -1, -1]);
	});

	test('a cut that took several lines comes back whole', () => {
		const tracks = [track('v1', [clip({ source_out: 0.7 }), clip({ id: "v'", source_in: 8.6, timeline_start: 0.7 })])];
		expect(restore(tracks)).toEqual([{ op: { clip_id: 'v', source_out: 8.6, ripple: true }, label: 'Restore “there, friend. Café owners say ünits. We are”', first: 1, last: 5 }]);
	});

	test('the ripple would move an unlinked clip after the partner that the cut left standing: no restore', () => {
		const tracks = afterCut();
		tracks[1].clips.push(clip({ id: 'music', asset_id: 'b', source_out: 5, timeline_start: 14 }));
		expect(restore(tracks)).toEqual([]);
	});

	test('pieces apart on the timeline, a trim that left a gap, or footage never in the cut: no restore', () => {
		const apart = afterCut();
		apart[0].clips[1].timeline_start = 30;
		apart[1].clips[1].timeline_start = 30;
		expect(restore(apart)).toEqual([]);
		// The picture trimmed back to 8 with no ripple, its sound with it: the gap after it is a gap, not a cut.
		const trimmed = [
			track('v1', [clip({ source_out: 8, link_id: 'L' }), clip({ id: 'x', asset_id: 'b', source_out: 5, timeline_start: 12 })]),
			track('a1', [clip({ id: 's', source_out: 8, link_id: 'L' })], { kind: 'audio' })
		];
		expect(goneOf(trimmed).slice(3)).toEqual([false, true, true, true, true, true]);
		expect(restore(trimmed)).toEqual([]);
		// Footage the timeline never had: the line after the clip's end.
		expect(restore([track('v1', [clip({ source_out: 4 }), clip({ id: 'x', asset_id: 'b', timeline_start: 4 })])])).toEqual([]);
	});

	test('the pieces must be one clip cut: same speed and direction, no ramp, partners cut with it, nothing locked', () => {
		expect(restore(afterCut({ speed: -1 }))).toEqual([]);
		expect(restore(afterCut({ speed_ramp: [{ time: 0, speed: 1 }, { time: 0.5, speed: 2 }] }))).toEqual([]);
		const faster = afterCut();
		faster[0].clips[1].speed = 2;
		expect(restore(faster)).toEqual([]);
		const unpartnered = afterCut();
		unpartnered[1].clips.splice(1, 1);
		expect(restore(unpartnered)).toEqual([]);
		const locked = afterCut();
		locked[1].locked = true;
		expect(restore(locked)).toEqual([]);
	});

	test('a split into two different clips is two clips: a cut across it has no restore', () => {
		// V1 `v [0, 5)` | `v2 [5, 12)`; "friend." to "We" (1.2 – 8.3) cut: v2 loses 5 – 8.3, v 1.2 – 5.
		const split = (look: Partial<Clip>) => [track('v1', [clip({ source_out: 5 }), clip({ id: 'v2', source_in: 5, timeline_start: 5, ...look })])];
		const key = { time: 0, scale: 1, pos_x: 0, pos_y: 0, rotation: 0, opacity: 1 };
		for (const look of [
			{ volume: 0.5 },
			{ transform: { ...DEFAULT_TRANSFORM, scale: 1.2 } },
			{ transition_in: { kind: 'crossfade', duration: 0.5 } },
			{ fade_in: 0.3 },
			{ keyframes: [key, { ...key, time: 2, scale: 1.5 }] }
		] as Partial<Clip>[]) {
			const tracks = split(look);
			const p = cutOf([2, 3, 4], tracks);
			expect(p.ops.map((o) => o.args?.clip_id)).toEqual(['v2', 'v']);
			expect(restore(runCuts(tracks, p.ops)), JSON.stringify(look)).toEqual([]);
		}
		// Two pieces of one clip (a plain split): the restore grows the first over the cut, and the cut is undone.
		const same = split({});
		const after = runCuts(same, cutOf([2, 3, 4], same).ops);
		expect(restore(after)).toEqual([{ op: { clip_id: 'v', source_out: 8.3, ripple: true }, label: 'Restore “friend. Café owners say ünits. We”', first: 2, last: 4 }]);
		// A fade out on the piece before is no mark a cut leaves either.
		const faded = runCuts(same, cutOf([2, 3, 4], same).ops);
		faded[0].clips[0].fade_out = 0.2;
		expect(restore(faded)).toEqual([]);
	});

	test('a b-roll’s own sound after the partner, which the cut left standing, is not pushed', () => {
		// x on V2 linked to its sound y on A1, both at 14: the cut (named on V1) moved neither.
		const other = afterCut();
		other.push(track('v2', [clip({ id: 'bx', asset_id: 'b', source_out: 3, timeline_start: 14, link_id: 'X' })]));
		other[1].clips.push(clip({ id: 'by', asset_id: 'b', source_out: 3, timeline_start: 14, link_id: 'X' }));
		expect(restore(other)).toEqual([]);
		// The b-roll after the interview on V1 linked to its sound on A1: the cut closed V1 up and the sound came with it.
		const moved = afterCut();
		moved[0].clips[2].link_id = 'X';
		moved[1].clips.push(clip({ id: 'xs', asset_id: 'b', source_out: 5, timeline_start: 10.8, link_id: 'X' }));
		expect(restore(moved)).toHaveLength(1);
	});

	test('a seam on the sound’s track is the partner side of a cut named on the picture: no restore there', () => {
		const tracks = afterCut();
		// The picture's pieces differ (another look on the piece after), so V1 offers nothing — and A1 must not either.
		tracks[0].clips[1].volume = 0.5;
		expect(restore(tracks)).toEqual([]);
	});

	test('the partner’s pieces must be one clip cut too', () => {
		const tracks = afterCut();
		tracks[1].clips[1].volume = 0.5;
		expect(restore(tracks)).toEqual([]);
	});

	test('a word with no length inside the cut is in it', () => {
		const point: TranscriptSegment[] = [
			{ start: 0, end: 2, text: 'a b p c d', words: [w('a', 0.2, 0.6), w('b', 0.7, 0.9), w('p', 0.95, 0.95), w('c', 1, 1.1), w('d', 1.2, 1.9)] }
		];
		const pl = layoutTranscript(point);
		// "b p c" (0.7 – 1.1) cut out of `v`.
		const tracks = [track('v1', [clip({ source_out: 0.7 }), clip({ id: "v'", source_in: 1.1, timeline_start: 0.7 })])];
		const idx = indexClips('a', tracks);
		const gone = goneTokens(pl, idx);
		expect(gone).toEqual([false, true, true, true, false]);
		expect(restorePlans(pl, gone, idx).plans.map((r) => [r.first, r.last, r.op.args])).toEqual([[1, 3, { clip_id: 'v', source_out: 1.1, ripple: true }]]);
	});

	test('a gap that holds a word still on the timeline elsewhere is not put back', () => {
		const tracks = [...afterCut(), track('v2', [clip({ id: 'again', source_in: 1.5, source_out: 2, timeline_start: 30 })])];
		expect(restore(tracks)).toEqual([]);
	});
});

describe('a long transcript', () => {
	// 2,000 lines of nine words over 600 linked picture / sound pairs, every other stretch of footage cut out: what the
	// panel works out on every change of the timeline, and the cut plan of everything selected, which it works out on
	// every move of a drag. The bound is loose on purpose — the old per-line restore and the all-pairs cut plan took
	// hundreds of milliseconds here; these take a few.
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
	// Each pair plays two lines and the line after them is cut out, as the panel's cut leaves it (at word edges).
	const PAIRS = 600;
	const v: Clip[] = [];
	const a: Clip[] = [];
	for (let i = 0; i < PAIRS; i++) {
		const src = i * 9;
		v.push(clip({ id: `v${i}`, source_in: src, source_out: src + 6, timeline_start: i * 6, link_id: `L${i}`, source_audio: false }));
		a.push(clip({ id: `a${i}`, source_in: src, source_out: src + 6, timeline_start: i * 6, link_id: `L${i}` }));
	}
	const tracks = [track('v1', v), track('a1', a, { kind: 'audio' })];

	test('the gone words, the restores and a cut of everything stay fast', () => {
		const t0 = performance.now();
		const idx = indexClips('a', tracks);
		const gone = goneTokens(big, idx);
		const r = restorePlans(big, gone, idx);
		const p = planCut(big, big.tokens.map((_, i) => i), gone, idx);
		const took = performance.now() - t0;
		expect(gone.filter(Boolean).length).toBeGreaterThan(big.tokens.length / 3);
		// Every seam is a cut of one line that can be put back (the last pair has no piece after it).
		expect(r.plans.length).toBe(PAIRS - 1);
		expect(r.plans[0]).toMatchObject({ first: 18, last: 26 });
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

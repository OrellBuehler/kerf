import { describe, expect, test } from 'bun:test';
import { MAX_EDITS } from './batch-edits';
import {
	filterTranscript,
	goneTokens,
	layoutTranscript,
	listIntent,
	moveSelection,
	planCut,
	planRestore,
	playFrom,
	quoted,
	selectedTokens,
	tokenText,
	wholeLine,
	type TxCursor,
	type TxIntent
} from './transcript-select';
import type { Clip, Track, TranscriptSegment } from './types';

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
const cutOf = (picked: number[], tracks: Track[]) => planCut(layout, picked, goneTokens(layout, 'a', tracks), 'a', tracks);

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

	test('Enter plays from the selection and Escape lets it go', () => {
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
		expect(goneTokens(layout, 'a', tracks)).toEqual([false, false, true, true, true, false, false, true, true]);
		// Another asset's clip shows none of it.
		expect(goneTokens(layout, 'a', [track('v1', [clip({ asset_id: 'b' })])]).every(Boolean)).toBe(true);
	});

	test('overlapping clips count once', () => {
		const tracks = [track('v1', [clip({ source_out: 5 }), clip({ id: 'y', source_in: 3, source_out: 9, timeline_start: 5 })])];
		expect(goneTokens(layout, 'a', tracks)).toEqual([false, false, false, false, false, false, false, true, true]);
	});
});

describe('playFrom', () => {
	test('plays from the part of the token the timeline shows', () => {
		const tracks = [track('v1', [clip({ source_in: 0.4, source_out: 12, timeline_start: 3 })])];
		expect(playFrom(layout.tokens[0], 'a', tracks)).toEqual({ at: 3, end: expect.closeTo(3.2, 9) as unknown as number });
		expect(playFrom(layout.tokens[0], 'a', [])).toBeNull();
	});
});

describe('planCut', () => {
	test('a few words of a linked picture and sound are one op on the picture, and both lose the stretch', () => {
		const p = cutOf([1, 2], linked());
		expect(p.ops).toEqual([{ tool: 'cut_clip_range', args: { clip_id: 'v', from: 0.7, to: 1.9 } }]);
		expect(p.spans).toEqual([
			{ clip_id: 'v', track_id: 'v1', start: 0.7, end: 1.9, cut: true },
			{ clip_id: 's', track_id: 'a1', start: 0.7, end: 1.9, cut: true }
		]);
		expect(p.words).toBe(2);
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
	});

	test('a selection over two clips cuts each its part — the pause between them too — the later first', () => {
		const tracks = [track('v1', [clip({ source_out: 5 }), clip({ id: 'v2', source_in: 5, timeline_start: 5 })])];
		const p = cutOf([2, 3, 4], tracks);
		expect(p.ops.map((o) => o.args)).toEqual([
			{ clip_id: 'v2', from: 5, to: 8.3 },
			{ clip_id: 'v', from: 1.2, to: 5 }
		]);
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
		const picked = big.tokens.map((_, i) => i);
		const p = planCut(big, picked, goneTokens(big, 'a', tracks), 'a', tracks);
		expect(p.ops).toHaveLength(MAX_EDITS + 1);
		expect(p.tooMany).toBe(true);
	});
});

describe('planRestore', () => {
	// Words 1–2 ("there, friend.") cut out of `v`: `v [0, 0.7)` and `v'` from 1.9.
	const afterCut = (over: Partial<Clip> = {}, trackOver: Partial<Track> = {}) => [
		track('v1', [clip({ source_out: 0.7, ...over }), clip({ id: "v'", source_in: 1.9, timeline_start: 0.7 })], trackOver)
	];
	const restore = (tracks: Track[], run: [number, number] = [1, 2], duration?: number) =>
		planRestore(layout, run, goneTokens(layout, 'a', tracks), 'a', tracks, duration);

	test('the clip that ends where the run began plays on to its end', () => {
		expect(restore(afterCut())).toEqual({
			op: { tool: 'trim', args: { clip_id: 'v', source_out: 1.9, ripple: true } },
			label: 'Restore “there, friend.”'
		});
	});

	test('with none, the clip that starts where it ended starts at its start', () => {
		const tracks = afterCut({ speed: -1 });
		expect(restore(tracks)?.op).toEqual({ tool: 'trim', args: { clip_id: "v'", source_in: 0.7, ripple: true } });
	});

	test('only a run that is all gone, from a clip that ends in the pause before it', () => {
		expect(restore(afterCut(), [0, 2])).toBeNull();
		// Word 2 alone: word 1 before it is gone too, and the clip before ends before word 1.
		expect(restore(afterCut(), [2, 2])).toEqual({
			op: { tool: 'trim', args: { clip_id: "v'", source_in: 1.2, ripple: true } },
			label: 'Restore “friend.”'
		});
	});

	test('a reversed or ramped clip, a locked track or footage the file does not have is no restore', () => {
		const neither = (tracks: Track[]) => tracks[0].clips.splice(1, 1) && tracks;
		expect(restore(neither(afterCut({ speed: -1 })))).toBeNull();
		expect(restore(neither(afterCut({ speed_ramp: [{ time: 0, speed: 1 }, { time: 0.5, speed: 2 }] })))).toBeNull();
		expect(restore(afterCut({}, { locked: true }))).toBeNull();
		expect(restore(neither(afterCut()), [1, 2], 1.5)).toBeNull();
		expect(restore(neither(afterCut()), [1, 2], 2)).not.toBeNull();
	});
});

describe('quoted', () => {
	test('short text whole, long text cut at a word', () => {
		expect(quoted('  Hello   there ')).toBe('“Hello there”');
		expect(quoted('Today we are talking about non-destructive editing.', 30)).toBe('“Today we are talking about…”');
		expect(quoted('a'.repeat(60), 10)).toBe(`“${'a'.repeat(9)}…”`);
	});
});

import { afterAll, beforeEach, describe, expect, test } from 'bun:test';
import { addClip, applyEdits, getAssetMetadata, getHistory, getTimeline, moveClip, revertTo, setRippleMode, splitClip, trimClip, undo } from './api';
import { transcriptLines } from './transcript';
import { goneTokens, indexClips, layoutTranscript, planCut, restorePlans, selectedTokens, wholeLine, type TxLayout } from './transcript-select';
import type { Timeline, TranscriptSegment } from './types';
import { clipDuration } from './types';

// The Transcript panel's cuts and restores, run through the browser harness's `applyEdits` — the contract of the
// backend's `apply_edits`: ONE revision, all or nothing. The harness cut is V1 `c1 [0, 12.5)` (picture only) `c2`
// (the b-roll) over A1 `c3 [0, 12.5)` (the interview's sound, linked to c1); the interview's transcript is three lines,
// the first two with word times (line 0's words run 0.3 – 4.9, line 1's 5.8 – 12.45), the third (14 – 22) with none and
// not in the cut.

const INTERVIEW = '11111111-1111-1111-1111-111111111111';
const MUSIC = '33333333-3333-3333-3333-333333333333';

let segments: TranscriptSegment[] = [];
let layout: TxLayout;

const head = async () => (await getHistory()).find((r) => r.current)!.seq;
const all = (layout: TxLayout) => new Set(layout.lines.map((_, i) => i));
const footage = (t: Timeline, track = 0) => t.tracks[track].clips.filter((c) => c.asset_id === INTERVIEW).reduce((s, c) => s + clipDuration(c), 0);

function plan(t: Timeline, lines: number[]) {
	const sel = { anchor: wholeLine(layout, lines[0]).anchor, focus: wholeLine(layout, lines[lines.length - 1]).focus };
	const picked = selectedTokens(sel, layout, all(layout));
	return planCut(layout, picked, goneOf(t), indexClips(INTERVIEW, t.tracks));
}

const goneOf = (t: Timeline) => goneTokens(layout, indexClips(INTERVIEW, t.tracks));
const restoresOf = (t: Timeline) => restorePlans(layout, goneOf(t), indexClips(INTERVIEW, t.tracks));
/** The restore that puts back token `n`, if any. */
const restoreFor = (t: Timeline, n: number) => {
	const r = restoresOf(t);
	return r.of[n] >= 0 ? r.plans[r.of[n]] : null;
};
/** Where everything of the cut is, zoom-free: each clip's footage and place, the interview's pieces as one stretch. */
function layoutOf(t: Timeline) {
	return t.tracks.map((tr) => {
		const mine = tr.clips.filter((c) => c.asset_id === INTERVIEW);
		const rest = tr.clips.filter((c) => c.asset_id !== INTERVIEW).map((c) => `${c.id}@${c.timeline_start.toFixed(6)}`);
		const span = mine.length ? `${Math.min(...mine.map((c) => c.timeline_start)).toFixed(6)}+${footage(t, t.tracks.indexOf(tr)).toFixed(6)}` : '';
		return [span, ...rest].join(' ');
	});
}

beforeEach(async () => {
	await setRippleMode(false);
	await revertTo(0);
	segments = (await getAssetMetadata(INTERVIEW)).analysis!.transcript;
	layout = layoutTranscript(segments);
});

afterAll(async () => {
	await setRippleMode(false);
	await revertTo(0);
});

describe('cutting a selection from the transcript', () => {
	test('two lines are one revision, and one undo brings both back', async () => {
		const before = await getTimeline();
		const was = await head();
		const p = plan(before, [0, 1]);
		// The picture (c1, the first track's) is named and its sound (c3) is linked to it: one op, both lose the stretch,
		// and V1 closes up behind it.
		expect(p.ops).toEqual([{ tool: 'cut_clip_range', args: { clip_id: 'c1', from: 0.3, to: 12.45 } }]);
		expect(p.spans.map((s) => [s.clip_id, s.cut])).toEqual([
			['c1', true],
			['c3', true]
		]);
		const done = await applyEdits(p.ops, p.label);
		expect(await head()).toBe(was + 1);
		expect(done.label).toBe('Cut “Welcome back to the channel. Today we are…”');
		expect(footage(done.timeline, 0)).toBeCloseTo(12.5 - 12.15, 6);
		expect(footage(done.timeline, 1)).toBeCloseTo(12.5 - 12.15, 6);
		// The b-roll after the interview moved up with it.
		expect(done.timeline.tracks[0].clips.find((c) => c.id === 'c2')!.timeline_start).toBeCloseTo(12.5 - 12.15, 6);
		const lines = transcriptLines(segments, INTERVIEW, done.timeline.tracks);
		expect(lines.map((l) => l.clip === null)).toEqual([true, true, true]);
		await undo();
		expect(await getTimeline()).toEqual(before);
	});

	test('a range over two clips is one revision too', async () => {
		// Cut the interview in two between the lines: the selection now runs over both pieces.
		await splitClip('c1', 5.2);
		const before = await getTimeline();
		const was = await head();
		const p = plan(before, [0, 1]);
		expect(p.ops).toHaveLength(2);
		// The later piece first: the earlier one keeps its id whatever the later cut does.
		expect(p.ops[0].args).toMatchObject({ from: 5.2, to: 12.45 });
		expect(p.ops[1].args).toEqual({ clip_id: 'c1', from: 0.3, to: 5.2 });
		const done = await applyEdits(p.ops, p.label);
		expect(await head()).toBe(was + 1);
		// The pause between the lines went with them: what is left is the lead-in and the tail.
		expect(footage(done.timeline, 1)).toBeCloseTo(0.3 + (12.5 - 12.45), 6);
		expect(footage(done.timeline, 0)).toBeCloseTo(0.3 + (12.5 - 12.45), 6);
		await undo();
		expect(await getTimeline()).toEqual(before);
	});

	test('a few words are cut and the words either side stay', async () => {
		const before = await getTimeline();
		// "talking about" — tokens 8 and 9 (line 0 has five words, line 1 starts at token 5).
		const p = planCut(layout, [8, 9], goneOf(before), indexClips(INTERVIEW, before.tracks));
		expect(p.words).toBe(2);
		expect(p.ops).toEqual([{ tool: 'cut_clip_range', args: { clip_id: 'c1', from: 7.3, to: 8.7 } }]);
		const done = await applyEdits(p.ops, p.label);
		const gone = goneOf(done.timeline);
		expect(gone.map((g, i) => (g ? i : -1)).filter((i) => i >= 0)).toEqual([8, 9, 12]);
	});
});

describe('restoring what was cut', () => {
	test('a cut line comes back where it was, as one revision, and the cut is as it was before it', async () => {
		const before = await getTimeline();
		const cut = plan(before, [0]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		// The lead-in before the words and the rest after them are side by side: that seam is the cut.
		const restore = restoreFor(afterCut, 0)!;
		expect([restore.first, restore.last]).toEqual([0, 4]);
		expect(restore.op).toEqual({ tool: 'trim', args: { clip_id: 'c1', source_out: 4.9, ripple: true } });
		const was = await head();
		const back = (await applyEdits([restore.op], restore.label)).timeline;
		expect(await head()).toBe(was + 1);
		expect(transcriptLines(segments, INTERVIEW, back.tracks)[0].clip).not.toBeNull();
		// Picture and sound play the whole 12.5 s from 0 again, and the b-roll is where it was.
		expect(layoutOf(back)).toEqual(layoutOf(before));
	});

	test('a cut of two lines comes back whole, from any line of it', async () => {
		const before = await getTimeline();
		const cut = plan(before, [0, 1]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		const restore = restoreFor(afterCut, 0)!;
		expect([restore.first, restore.last]).toEqual([0, 11]);
		expect(restoreFor(afterCut, 9)).toEqual(restore);
		expect(restore.op).toEqual({ tool: 'trim', args: { clip_id: 'c1', source_out: 12.45, ripple: true } });
		const back = (await applyEdits([restore.op], restore.label)).timeline;
		expect(layoutOf(back)).toEqual(layoutOf(before));
	});

	test('the line past the interview’s end, with the b-roll after it, is no seam: no restore', async () => {
		const before = await getTimeline();
		expect(goneOf(before)[12]).toBe(true);
		expect(restoreFor(before, 12)).toBeNull();
	});

	test('a cut that left an unlinked clip after the partner standing has no restore: the ripple would move it', async () => {
		await addClip(MUSIC, 0, 5, 'a1', 14);
		const before = await getTimeline();
		const cut = plan(before, [1]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		// The cut closed V1 up and moved only the linked sound on A1: the music stayed at 14.
		const music = (t: Timeline) => t.tracks[1].clips.find((c) => c.asset_id === MUSIC)!.timeline_start;
		expect(music(afterCut)).toBeCloseTo(14, 9);
		expect(goneOf(afterCut).slice(5, 12).every(Boolean)).toBe(true);
		expect(restoreFor(afterCut, 5)).toBeNull();
	});

	test('pieces of a cut moved apart on the timeline have no restore', async () => {
		const before = await getTimeline();
		const cut = plan(before, [0]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		const tail = afterCut.tracks[0].clips.find((c) => c.asset_id === INTERVIEW && c.id !== 'c1')!;
		await moveClip('c2', 40);
		const moved = await moveClip(tail.id, 30);
		expect(moved.tracks[0].clips.find((c) => c.id === tail.id)!.timeline_start).toBeCloseTo(30, 9);
		expect(goneOf(moved).slice(0, 5).every(Boolean)).toBe(true);
		expect(restoreFor(moved, 0)).toBeNull();
	});

	test('a tail trimmed back with a gap after it is not a cut', async () => {
		const trimmed = await trimClip('c1', undefined, 10);
		expect(trimmed.tracks[0].clips.find((c) => c.id === 'c2')!.timeline_start).toBeCloseTo(12.5, 9);
		expect(goneOf(trimmed)[11]).toBe(true);
		expect(restoreFor(trimmed, 11)).toBeNull();
	});

	test('a cut of a clip that does not start at 0 strikes its last word (no float sliver) and comes back exactly', async () => {
		await moveClip('c2', 20);
		await moveClip('c1', 0.7);
		const before = await getTimeline();
		expect(before.tracks[1].clips[0].timeline_start).toBeCloseTo(0.7, 9);
		const cut = plan(before, [0]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		expect(goneOf(afterCut).slice(0, 6)).toEqual([true, true, true, true, true, false]);
		const restore = restoreFor(afterCut, 4)!;
		expect([restore.first, restore.last]).toEqual([0, 4]);
		const back = (await applyEdits([restore.op], restore.label)).timeline;
		expect(layoutOf(back)).toEqual(layoutOf(before));
	});
});

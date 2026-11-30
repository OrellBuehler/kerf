import { afterAll, beforeEach, describe, expect, test } from 'bun:test';
import { applyEdits, getAssetMetadata, getHistory, getTimeline, revertTo, setRippleMode, splitClip, undo } from './api';
import { transcriptLines } from './transcript';
import { goneTokens, layoutTranscript, planCut, planRestore, selectedTokens, wholeLine, type TxLayout } from './transcript-select';
import type { Timeline, TranscriptSegment } from './types';
import { clipDuration } from './types';

// The Transcript panel's cuts and restores, run through the browser harness's `applyEdits` — the contract of the
// backend's `apply_edits`: ONE revision, all or nothing. The harness cut is V1 `c1 [0, 12.5)` (picture only) `c2`
// (the b-roll) over A1 `c3 [0, 12.5)` (the interview's sound, linked to c1); the interview's transcript is three lines,
// the first two with word times (line 0's words end at 4.9, line 1's run 5.8 – 12.45), the third (14 – 22) with none and
// not in the cut.

const INTERVIEW = '11111111-1111-1111-1111-111111111111';

let segments: TranscriptSegment[] = [];
let layout: TxLayout;

const head = async () => (await getHistory()).find((r) => r.current)!.seq;
const all = (layout: TxLayout) => new Set(layout.lines.map((_, i) => i));
const footage = (t: Timeline, track = 0) => t.tracks[track].clips.filter((c) => c.asset_id === INTERVIEW).reduce((s, c) => s + clipDuration(c), 0);

function plan(t: Timeline, lines: number[]) {
	const sel = { anchor: wholeLine(layout, lines[0]).anchor, focus: wholeLine(layout, lines[lines.length - 1]).focus };
	const picked = selectedTokens(sel, layout, all(layout));
	return planCut(layout, picked, goneTokens(layout, INTERVIEW, t.tracks), INTERVIEW, t.tracks);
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
		const p = planCut(layout, [8, 9], goneTokens(layout, INTERVIEW, before.tracks), INTERVIEW, before.tracks);
		expect(p.words).toBe(2);
		expect(p.ops).toEqual([{ tool: 'cut_clip_range', args: { clip_id: 'c1', from: 7.3, to: 8.7 } }]);
		const done = await applyEdits(p.ops, p.label);
		const gone = goneTokens(layout, INTERVIEW, done.timeline.tracks);
		expect(gone.map((g, i) => (g ? i : -1)).filter((i) => i >= 0)).toEqual([8, 9, 12]);
	});
});

describe('restoring what was cut', () => {
	test('a cut line comes back where it was, as one revision, and plays as before', async () => {
		const before = await getTimeline();
		const cut = plan(before, [0]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		const gone = goneTokens(layout, INTERVIEW, afterCut.tracks);
		const restore = planRestore(layout, layout.lines[0], gone, INTERVIEW, afterCut.tracks, 120);
		// Nothing before line 0 plays on the timeline but its lead-in, which ends where the words began: that clip is
		// played on to the words' end.
		expect(restore?.op).toEqual({ tool: 'trim', args: { clip_id: 'c1', source_out: 4.9, ripple: true } });
		const was = await head();
		const back = (await applyEdits([restore!.op], restore!.label)).timeline;
		expect(await head()).toBe(was + 1);
		expect(transcriptLines(segments, INTERVIEW, back.tracks)[0].clip).not.toBeNull();
		// Picture and sound both play the whole 12.5 s again, and the b-roll is where it was.
		expect(footage(back, 0)).toBeCloseTo(12.5, 6);
		expect(footage(back, 1)).toBeCloseTo(12.5, 6);
		expect(back.tracks[0].clips.find((c) => c.id === 'c2')!.timeline_start).toBeCloseTo(12.5, 6);
	});

	test('a run cut in one go comes back in one go, or from either end', async () => {
		const before = await getTimeline();
		const cut = plan(before, [0, 1]);
		const afterCut = (await applyEdits(cut.ops, cut.label)).timeline;
		const gone = goneTokens(layout, INTERVIEW, afterCut.tracks);
		// Line 0 alone: the clip before it ends where it began, so it grows back to its end — but the pause after it was
		// cut too, and the rest of the run stays gone.
		expect(planRestore(layout, layout.lines[0], gone, INTERVIEW, afterCut.tracks, 120)?.op.args).toEqual({ clip_id: 'c1', source_out: 4.9, ripple: true });
		// Line 1 alone: nothing ends where it began (the pause before it went with line 0), but the piece after it starts
		// where it ended: that piece starts earlier, at line 1's first word.
		const tail = afterCut.tracks[0].clips.find((c) => c.asset_id === INTERVIEW && c.id !== 'c1')!;
		expect(planRestore(layout, layout.lines[1], gone, INTERVIEW, afterCut.tracks, 120)?.op.args).toEqual({ clip_id: tail.id, source_in: 5.8, ripple: true });
		// A word in the middle of the run has neither.
		expect(planRestore(layout, [layout.lines[1][0] + 2, layout.lines[1][0] + 2], gone, INTERVIEW, afterCut.tracks, 120)).toBeNull();
		// The whole run is put back in one go.
		const run = planRestore(layout, [layout.lines[0][0], layout.lines[1][1]], gone, INTERVIEW, afterCut.tracks, 120);
		expect(run?.op).toEqual({ tool: 'trim', args: { clip_id: 'c1', source_out: 12.45, ripple: true } });
		const back = (await applyEdits([run!.op], run!.label)).timeline;
		expect(footage(back, 0)).toBeCloseTo(12.5, 6);
		expect(footage(back, 1)).toBeCloseTo(12.5, 6);
	});

	test('the line that never was in the cut is played on from the end of the one before it', async () => {
		const before = await getTimeline();
		const gone = goneTokens(layout, INTERVIEW, before.tracks);
		const restore = planRestore(layout, layout.lines[2], gone, INTERVIEW, before.tracks, 120);
		expect(restore?.op).toEqual({ tool: 'trim', args: { clip_id: 'c1', source_out: 22, ripple: true } });
		const back = (await applyEdits([restore!.op], restore!.label)).timeline;
		expect(transcriptLines(segments, INTERVIEW, back.tracks)[2].clip).not.toBeNull();
		expect(footage(back, 0)).toBeCloseTo(22, 6);
		expect(footage(back, 1)).toBeCloseTo(22, 6);
		// The b-roll after it made room.
		expect(back.tracks[0].clips.find((c) => c.id === 'c2')!.timeline_start).toBeCloseTo(22, 6);
	});
});

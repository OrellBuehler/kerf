import { describe, expect, test } from 'bun:test';
import { offPlayheadChip, offPlayheadLine, type OffPlayheadInput } from './off-playhead';
import { DEFAULT_TRANSFORM, type Clip, type Timeline } from './types';

const clip = (id: string, start: number, length: number): Clip => ({
	id,
	asset_id: `a-${id}`,
	source_in: 0,
	source_out: length,
	timeline_start: start,
	volume: 1,
	fade_in: 0,
	fade_out: 0,
	transform: DEFAULT_TRANSFORM
});

const timeline: Timeline = {
	tracks: [
		{ id: 'v1', kind: 'video', name: 'V1', clips: [clip('c1', 0, 10), clip('c2', 10, 5), clip('c4', 20, 5)] },
		{ id: 'a1', kind: 'audio', name: 'A1', clips: [clip('c3', 0, 10)] }
	]
};

const input = (o: Partial<OffPlayheadInput>): OffPlayheadInput => ({
	timeline,
	workspace: 'edit',
	playhead: 2,
	selected: null,
	selection: new Set(),
	look: null,
	settled: null,
	...o
});

describe('the off-playhead chip', () => {
	test('Color and Motion: whenever the selected picture is off the playhead', () => {
		for (const workspace of ['color', 'motion']) {
			expect(offPlayheadChip(input({ workspace, selected: 'c2', selection: new Set(['c2']) }))).toEqual({ clipId: 'c2', more: 0 });
			expect(offPlayheadChip(input({ workspace, selected: 'c2', selection: new Set(['c2']), playhead: 12 }))).toBeNull();
		}
		// A sound is not what the Preview shows.
		expect(offPlayheadChip(input({ workspace: 'color', selected: 'c3', selection: new Set(['c3']), playhead: 12 }))).toBeNull();
	});

	test('Edit and the rest: a selection alone never shows it', () => {
		for (const workspace of ['edit', 'audio', 'deliver', 'w-1234abcd', null]) {
			expect(offPlayheadChip(input({ workspace, selected: 'c2', selection: new Set(['c2']) }))).toBeNull();
		}
	});

	test('anywhere, after a look landed off the playhead, until the playhead is on one of its clips', () => {
		const look = { clipIds: ['c4', 'c2'], epoch: 3 };
		const after = input({ look, selected: 'c2', selection: new Set(['c2', 'c4']) });
		expect(offPlayheadChip(after)).toEqual({ clipId: 'c2', more: 1 });
		expect(offPlayheadChip({ ...after, playhead: 21 })).toBeNull();
	});

	test('the after-a-look chip goes once pressed, once the selection left its clips, or once they are gone', () => {
		const look = { clipIds: ['c2'], epoch: 3 };
		expect(offPlayheadChip(input({ look, selected: 'c2', selection: new Set(['c2']), settled: 3 }))).toBeNull();
		expect(offPlayheadChip(input({ look, selected: 'c1', selection: new Set(['c1']) }))).toBeNull();
		expect(offPlayheadChip(input({ look: { clipIds: ['gone'], epoch: 4 }, selection: new Set(['gone']) }))).toBeNull();
		// A newer look is news again.
		expect(offPlayheadChip(input({ look: { clipIds: ['c2'], epoch: 4 }, selected: 'c2', selection: new Set(['c2']), settled: 3 }))).toEqual({
			clipId: 'c2',
			more: 0
		});
	});

	test('its words', () => {
		expect(offPlayheadLine('broll.mp4', 0)).toBe('Playhead is outside broll.mp4');
		expect(offPlayheadLine('broll.mp4', 2)).toBe('Playhead is outside broll.mp4 and 2 more');
	});
});

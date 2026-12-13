import { describe, expect, test } from 'bun:test';
import { searchFootage, shotList, shotsOf } from './footage-index';
import type { Asset, ShotNote, Timeline } from './types';

// The harness's `list_shots` and `search_footage`, held to the cases `footage.rs` and `footage/search.rs` test.

const asset = (id: string, video = true, duration = 60): Asset =>
	({
		id,
		path: `/${id}.mp4`,
		name: `${id}.mp4`,
		duration,
		streams: [{ index: 0, kind: video ? 'video' : 'audio', codec: 'x' }],
		imported_at: ''
	}) as unknown as Asset;

const note = (asset_id: string, start: number, end: number, description: string, tags: string[] = []): ShotNote => ({
	asset_id,
	start,
	end,
	description,
	tags,
	written_at: '2026-12-01T10:00:00Z'
});

const empty = { tracks: [] } as unknown as Timeline;

describe('the shot list', () => {
	test('without scene detection the whole asset is one undescribed stretch', () => {
		const shots = shotsOf(60, null, []);
		expect(shots).toEqual([{ start: 0, end: 60, frame_time: 30, described: false }]);
		expect(shotList(asset('a'), null, []).scenes_analyzed).toBe(false);
	});

	test('the notes and the undescribed stretches of the detected scenes lie side by side, in time order', () => {
		const notes = [note('a', 10, 25, 'second'), note('a', 40, 60, 'last', ['sunset'])];
		const list = shotList(asset('a'), [0, 10, 25, 40, 70, Number.NaN], notes);
		expect([list.scenes_analyzed, list.described, list.undescribed]).toEqual([true, 2, 2]);
		expect(list.shots.map((s) => [s.start, s.end, s.described])).toEqual([
			[0, 10, false],
			[10, 25, true],
			[25, 40, false],
			[40, 60, true]
		]);
		expect(list.shots[3].tags).toEqual(['sunset']);
		expect(list.shots[0].tags).toBeUndefined();
	});

	test('a note keeps its range when the scenes are detected again, and a gap shorter than a shot is not reported', () => {
		const notes = [note('a', 10, 25, 'second')];
		const again = shotsOf(60, [12, 45], notes);
		expect(again.filter((s) => !s.described).map((s) => [s.start, s.end])).toEqual([
			[0, 10],
			[25, 45],
			[45, 60]
		]);
		expect(shotsOf(60, null, [note('a', 0.1, 60, 'x')]).filter((s) => !s.described)).toEqual([]);
	});

	test('a still is as long as it is placed for, and footage without a picture has no shots', () => {
		for (const probed of [0, 0.04, 5]) {
			const still = asset('s', true, probed);
			still.streams[0].image = true;
			const list = shotList(still, null, []);
			expect([list.duration, list.shots.length, list.shots[0].frame_time]).toEqual([5, 1, 2.5]);
		}
		expect(() => shotList(asset('song', false), null, [])).toThrow('no picture');
	});
});

describe('the footage search', () => {
	const library = [asset('a'), asset('b'), asset('c'), asset('song', false)];
	const notes = {
		a: [note('a', 0, 10, 'A surfer JUMPS over the lip of the wave'), note('a', 10, 20, 'Empty beach at dawn', ['sunset'])],
		b: [note('b', 5, 9, 'Sunset over the beach, a surfer walks')]
	};
	const found = (query: string, rest = {}) => searchFootage(library, notes, empty, { query, ...rest });

	test('a word is found whatever its case, accents or plural; whole words only', () => {
		expect(found('jump').total).toBe(1);
		expect(found('Jumps').total).toBe(1);
		expect(found('BEACHES').total).toBe(2);
		expect(found('waves').total).toBe(1);
		expect(found('ju').total).toBe(0);
	});

	test('a note with every word comes before one with some, and a word in a tag counts double', () => {
		const surf = found('surfer sunset');
		expect(surf.hits.map((h) => [h.asset_id, h.start, h.complete])).toEqual([
			['b', 5, true],
			['a', 10, false],
			['a', 0, false]
		]);
		expect(surf.hits[1].score).toBe(2);
		expect(surf.hits[2].score).toBe(1);
		expect(found('surfer sunset', { all_words: true }).total).toBe(1);
	});

	test('small words are left out unless the query is nothing else', () => {
		expect(found('the beach').total).toBe(2);
		expect(found('the').total).toBe(2);
	});

	test('tags filter, and a query may be tags alone', () => {
		expect(found('', { tags: ['SUNSET'] }).hits.map((h) => h.asset_id)).toEqual(['a']);
		expect(() => found('')).toThrow('give words');
		expect(() => found('x', { tags: ['?!'] })).toThrow('no words');
	});

	test('what has no notes is counted, and what has no picture is not', () => {
		const all = found('beach');
		expect(all.indexed_assets).toBe(2);
		expect(all.assets_without_notes).toEqual({ count: 1, asset_ids: ['c'] });
		expect(searchFootage(library, notes, empty, { query: 'beach', asset_ids: ['a'] }).assets_without_notes.count).toBe(0);
	});

	test('paging says where the next page starts, and the cut says where it uses a hit', () => {
		const first = found('beach', { limit: 1 });
		expect([first.total, first.returned, first.next_offset]).toEqual([2, 1, 1]);
		expect(found('beach', { offset: 1, limit: 1 }).next_offset).toBeUndefined();
		const cut = {
			tracks: [{ id: 't', clips: [{ id: 'c1', asset_id: 'a', source_in: 5, source_out: 30, timeline_start: 100 }] }]
		} as unknown as Timeline;
		const used = searchFootage(library, notes, cut, { query: 'jump' }).hits[0].in_cut;
		expect(used).toHaveLength(1);
		expect([used[0].clip_id, used[0].start, used[0].end, used[0].partial]).toEqual(['c1', 100, 105, true]);
	});
});

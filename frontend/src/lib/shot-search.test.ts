import { describe, expect, test } from 'bun:test';
import { searchFootage } from './footage-index';
import { NO_FILTER } from './bin-view';
import {
	FIRST_SHOTS,
	NOTES_PROBE,
	addShot,
	emptyBinLine,
	heldCue,
	hitKey,
	limit,
	loadShots,
	newestOnly,
	noShotsLine,
	searchWords,
	searchesShots,
	shotKey,
	shotPool,
	shotQuery,
	shotView,
	shotsFound,
	showAllLabel
} from './shot-search';
import type { Asset, FootageQuery, FootageSearch, ShotNote, Timeline } from './types';

const asset = (id: string, name: string, over: Partial<Asset> = {}): Asset =>
	({
		id,
		path: `/media/${name}`,
		name,
		duration: 60,
		streams: [{ index: 0, kind: 'video', codec: 'x', width: 1920, height: 1080 }],
		imported_at: '2026-12-01T10:00:00Z',
		...over
	}) as unknown as Asset;

const sound = asset('s', 'song.mp3', { streams: [{ index: 0, kind: 'audio', codec: 'mp3' }] as Asset['streams'] });
const tagged = asset('a', 'DSC0012.mov', { tags: [{ key: 'shoot', value: 'beach' }] });
const plain = asset('b', 'interview.mp4');
const library = [tagged, plain, sound];
const noFacts = () => undefined;

const note = (asset_id: string, start: number, end: number, description: string): ShotNote => ({
	asset_id,
	start,
	end,
	description,
	tags: [],
	written_at: '2026-12-01T10:00:00Z'
});
const empty = { tracks: [] } as unknown as Timeline;

describe('what is searched', () => {
	test('no filter but the name: the whole library, so nothing is named', () => {
		expect(shotPool(library, noFacts, [], NO_FILTER)).toBeNull();
		expect(shotPool(library, noFacts, [], { ...NO_FILTER, text: 'surfer' })).toBeNull();
		expect(shotQuery('  surfer ', null)).toEqual({ query: 'surfer' });
	});

	test('a kind, property, date or tag filter holds the shots to the assets that pass it, the name not', () => {
		expect(shotPool(library, noFacts, [], { ...NO_FILTER, text: 'surfer', kinds: ['video'] })).toEqual(['a', 'b']);
		expect(shotPool(library, noFacts, [{ key: 'shoot', value: 'beach' }], { ...NO_FILTER, text: 'surfer' })).toEqual(['a']);
		expect(shotPool(library, noFacts, [], { ...NO_FILTER, props: ['sound:without'], text: 'interview' })).toEqual(['a', 'b']);
		expect(shotPool(library, noFacts, [], { ...NO_FILTER, from: '2027-01-01' })).toEqual([]);
		expect(shotQuery('surfer', ['a'])).toEqual({ query: 'surfer', asset_ids: ['a'] });
		expect(shotQuery('surfer', [])).toEqual({ query: 'surfer', asset_ids: [] });
	});

	test('text with no word in it is not searched', () => {
		for (const text of ['', '   ', '—', '...']) {
			expect(shotQuery(text, null)).toBeNull();
			expect(searchesShots(true, text)).toBe(false);
		}
		expect(searchesShots(true, 'a')).toBe(true);
	});
});

describe('when the section is drawn', () => {
	const probe = (notes: Record<string, ShotNote[]>) => searchFootage(library, notes, empty, NOTES_PROBE);

	test('with no note anywhere there is no section, and the probe says so whatever it matches', () => {
		expect(probe({}).indexed_assets).toBe(0);
		expect(probe({ a: [note('a', 0, 5, 'Waves on rocks')] }).indexed_assets).toBe(1);
		expect(searchesShots(probe({}).indexed_assets > 0, 'surfer')).toBe(false);
		expect(shotView({ searching: searchesShots(false, 'surfer'), found: null, failed: false })).toBe('hidden');
	});

	test('nothing until the first answer, then its hits, its line or its failure', () => {
		const found = searchFootage(library, { a: [note('a', 0, 5, 'A surfer')] }, empty, { query: 'surfer' });
		expect(shotView({ searching: true, found: null, failed: false })).toBe('hidden');
		expect(shotView({ searching: true, found, failed: false })).toBe('hits');
		const nothing = searchFootage(library, { a: [note('a', 0, 5, 'A dog')] }, empty, { query: 'surfer' });
		expect(shotView({ searching: true, found: nothing, failed: false })).toBe('none');
		expect(shotView({ searching: true, found: null, failed: true })).toBe('failed');
		expect(shotView({ searching: false, found, failed: true })).toBe('hidden');
	});
});

describe('the pages', () => {
	const notes = { a: Array.from({ length: 12 }, (_, i) => note('a', i * 2, i * 2 + 2, 'A surfer on a wave')) };
	const asked: FootageQuery[] = [];
	const search = async (q: FootageQuery): Promise<FootageSearch> => {
		asked.push(q);
		return searchFootage(library, notes, empty, q);
	};

	test('the first five are asked for and no more; all of them are asked for again from the top', async () => {
		asked.length = 0;
		const first = await loadShots(search, { query: 'surfer' }, FIRST_SHOTS);
		expect([first.total, first.hits.length]).toEqual([12, 5]);
		expect(asked.map((q) => [q.offset, q.limit])).toEqual([[0, 5]]);
		asked.length = 0;
		const all = await loadShots(search, { query: 'surfer' }, Infinity);
		expect([all.total, all.hits.length, all.returned]).toEqual([12, 12, 12]);
		expect(all.hits.map((h) => h.start)).toEqual(Array.from({ length: 12 }, (_, i) => i * 2));
		expect(asked.map((q) => [q.offset, q.limit])).toEqual([[0, 500]]);
	});

	test('a note written between two pages moves the order: a hit that comes twice is listed once', async () => {
		const growing = { a: [10, 20, 30].map((s) => note('a', s, s + 2, 'A surfer')) };
		let pages = 0;
		const got = await loadShots(
			async (q) => {
				const page = searchFootage(library, growing, empty, { ...q, limit: 2 });
				if (pages++ === 0) growing.a.push(note('a', 0, 2, 'A surfer'));
				return page;
			},
			{ query: 'surfer' },
			Infinity
		);
		expect(pages).toBe(2);
		expect(got.hits.map(hitKey)).toEqual(['a|10|12', 'a|20|22', 'a|30|32']);
		expect(got.returned).toBe(3);
	});

	test('a list longer than a page is followed to its end', async () => {
		const pages: [number | null | undefined, number | null | undefined][] = [];
		const many = { a: Array.from({ length: 1100 }, (_, i) => note('a', i, i + 1, 'A surfer')) };
		const got = await loadShots(
			async (q) => {
				pages.push([q.offset, q.limit]);
				return searchFootage(library, many, empty, q);
			},
			{ query: 'surfer' },
			Infinity
		);
		expect(got.hits).toHaveLength(1100);
		expect(pages).toEqual([
			[0, 500],
			[500, 500],
			[1000, 500]
		]);
	});

	test('a short list is one page', async () => {
		asked.length = 0;
		const found = await loadShots(search, { query: 'surfer' }, FIRST_SHOTS);
		expect(await loadShots(search, { query: 'zebra' }, FIRST_SHOTS)).toMatchObject({ total: 0, hits: [] });
		expect(found.hits.length).toBe(5);
		expect(asked).toHaveLength(2);
	});
});

describe('a stale answer', () => {
	const held = <T>() => {
		let resolve!: (v: T) => void;
		let reject!: (e: unknown) => void;
		const promise = new Promise<T>((a, b) => ((resolve = a), (reject = b)));
		return { promise, resolve, reject };
	};

	test('is dropped, even when it comes back last', async () => {
		const runner = newestOnly();
		const slow = held<string>();
		const fast = held<string>();
		const first = runner.run(() => slow.promise);
		const second = runner.run(() => fast.promise);
		fast.resolve('new');
		slow.resolve('old');
		expect(await second).toBe('new');
		expect(await first).toBeUndefined();
	});

	test('is dropped after drop, and its failure with it; the newest failure is heard', async () => {
		const runner = newestOnly();
		const waiting = held<string>();
		const gone = runner.run(() => waiting.promise);
		runner.drop();
		waiting.reject(new Error('too late'));
		expect(await gone).toBeUndefined();
		await expect(runner.run(() => Promise.reject(new Error('now')))).rejects.toThrow('now');
	});
});

describe('the decode slots', () => {
	test('never more than two at once, in the order asked, and a failure frees its slot', async () => {
		const slots = limit(2);
		let running = 0;
		let most = 0;
		const order: number[] = [];
		const jobs = [0, 1, 2, 3, 4].map((i) =>
			slots(async () => {
				most = Math.max(most, ++running);
				order.push(i);
				await new Promise((r) => setTimeout(r, 2));
				running--;
				if (i === 1) throw new Error('decode failed');
				return i;
			}).catch(() => -1)
		);
		expect(await Promise.all(jobs)).toEqual([0, -1, 2, 3, 4]);
		expect([most, order]).toEqual([2, [0, 1, 2, 3, 4]]);
	});
});

describe('a picked shot', () => {
	const hit = { asset_id: 'a', start: 9, end: 12 };

	test('goes onto the timeline as its own stretch, at the playhead, on no named track', () => {
		expect(addShot((...args) => args, hit, 30)).toEqual(['a', 9, 12, undefined, 30]);
	});

	test('cues the preview only while the Inspector is on its asset, in the project it was picked in', () => {
		const cue = { assetId: 'a', time: 9, epoch: 1 };
		expect(heldCue(cue, 'a', 1)).toBe(cue);
		expect(heldCue(cue, 'b', 1)).toBeNull();
		expect(heldCue(cue, null, 1)).toBeNull();
		expect(heldCue(cue, 'a', 2)).toBeNull();
		expect(heldCue(null, 'a', 1)).toBeNull();
	});
});

describe('the words', () => {
	test('the line with no hits counts what nobody has described', () => {
		expect(noShotsLine(0, false)).toBe('No shot description matches.');
		expect(noShotsLine(1, false)).toBe('No shot description matches. Nobody has described 1 video yet.');
		expect(noShotsLine(3, false)).toBe('No shot description matches. Nobody has described 3 videos yet.');
		expect(noShotsLine(2, true)).toBe('No shot description matches. Nobody has described 2 videos or stills yet.');
	});

	test('the field says it searches shots only when somebody described one', () => {
		expect(searchWords(false)).toEqual({ placeholder: 'Filter by name', label: 'Filter the media by file name' });
		expect(searchWords(true).placeholder).toBe('Search names and shots');
		expect(searchWords(true).label).toContain('shot descriptions');
	});

	test('the empty tiles speak of names only while shots are searched', () => {
		expect(emptyBinLine(false, false)).toBe('Nothing in the library matches these filters.');
		expect(emptyBinLine(false, true)).toBe('Nothing in the library matches these filters and tags.');
		expect(emptyBinLine(true, false)).toBe('No file name matches these filters.');
		expect(emptyBinLine(true, true)).toBe('No file name matches these filters and tags.');
	});

	test('counts and keys', () => {
		expect([shotsFound(1), shotsFound(4), showAllLabel(12)]).toEqual(['1 shot found', '4 shots found', 'Show all 12']);
		expect(shotKey('/a.mp4', { start: 1, end: 2 })).toBe('/a.mp4@1.500');
	});
});

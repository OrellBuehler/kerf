// The browser harness's footage index: `list_shots` and `search_footage` (kerf-core `footage`, `footage::search`).
// A word is folded as the transcript search folds it and loses a trailing plural `s` and a final `e`; a note with every word of the
// query comes before one with some, and a word in a tag counts double.
import { cutUses, terms } from './transcript-search';
import type { Asset, FootageHit, FootageQuery, FootageSearch, Shot, ShotList, ShotNote, Timeline } from './types';

const MIN_SHOT = 0.25;
const TAG_WEIGHT = 2;
const SMALL_WORDS = new Set(
	'a an and are as at be by for from in is it of on or the to was with'.split(' ')
);

const middle = (start: number, end: number) => Math.round(((start + end) / 2) * 1000) / 1000;

/** The shots of an asset: every note, and the parts of its detected scenes no note covers (`scenes` is the scene
 *  changes, `null` when detection has not run: the whole asset is then one stretch). `notes` is sorted. */
export function shotsOf(duration: number, scenes: readonly number[] | null, notes: readonly ShotNote[]): Shot[] {
	const out: Shot[] = notes.map((n) => ({
		start: n.start,
		end: n.end,
		frame_time: middle(n.start, n.end),
		described: true,
		description: n.description,
		...(n.tags.length ? { tags: n.tags } : {}),
		written_at: n.written_at
	}));
	if (Number.isFinite(duration) && duration > 0) {
		const cuts = [...new Set((scenes ?? []).filter((c) => Number.isFinite(c) && c > 0 && c < duration))].sort((a, b) => a - b);
		const edges = [0, ...cuts, duration];
		for (let i = 0; i + 1 < edges.length; i++) {
			const [a, b] = [edges[i], edges[i + 1]];
			let cursor = a;
			const gap = (from: number, to: number) => {
				if (to - from >= MIN_SHOT - 1e-9) {
					out.push({ start: from, end: to, frame_time: middle(from, to), described: false });
				}
			};
			for (const n of notes.filter((n) => n.end > a && n.start < b)) {
				if (n.start > cursor) gap(cursor, Math.min(n.start, b));
				cursor = Math.max(cursor, n.end);
			}
			if (cursor < b) gap(cursor, b);
		}
	}
	return out.sort((x, y) => x.start - y.start);
}

const DEFAULT_IMAGE_DURATION = 5;

/** How long an asset is for describing: a still is as long as it is placed for (the probe reports none or one frame's worth). */
export const shotLength = (asset: Asset) =>
	asset.streams.some((s) => s.image) ? Math.max(asset.duration, DEFAULT_IMAGE_DURATION) : asset.duration;

export function shotList(asset: Asset, scenes: readonly number[] | null, notes: readonly ShotNote[]): ShotList {
	if (!asset.streams.some((s) => s.kind === 'video')) throw new Error(`${asset.name} has no picture, so it has no shots to describe`);
	const length = shotLength(asset);
	const shots = shotsOf(length, scenes, notes);
	const described = shots.filter((s) => s.described).length;
	return {
		asset_id: asset.id,
		asset_name: asset.name,
		duration: length,
		scenes_analyzed: scenes !== null,
		described,
		undescribed: shots.length - described,
		shots
	};
}

function stem(word: string): string {
	let out = word;
	if ([...out].length > 3 && out.endsWith('s') && !out.endsWith('ss')) out = out.slice(0, -1);
	if ([...out].length > 3 && out.endsWith('e')) out = out.slice(0, -1);
	return out;
}

const words = (text: string) => terms(text).map(stem);

function queryWords(query: string): string[] {
	const all = [...new Set(words(query))];
	const big = all.filter((w) => !SMALL_WORDS.has(w));
	return big.length ? big : all;
}

const tagKey = (tag: string) => terms(tag).join(' ');

export function searchFootage(
	assets: readonly Asset[],
	notes: Readonly<Record<string, readonly ShotNote[] | undefined>>,
	timeline: Timeline,
	q: FootageQuery
): FootageSearch {
	const wanted = queryWords(q.query ?? '');
	const filter = (q.tags ?? []).map(tagKey);
	if (filter.some((f) => !f)) throw new Error('invalid argument: a tag to filter by has no words');
	if (!wanted.length && !filter.length) throw new Error('invalid argument: give words to look for, or tags to list');
	const offset = q.offset ?? 0;
	const limit = Math.min(500, Math.max(1, q.limit ?? 50));
	const named = q.asset_ids ? new Set(q.asset_ids) : null;
	const ranked: { place: number; note: ShotNote; score: number; complete: boolean }[] = [];
	const indexed = new Set<string>();
	const pool = assets.filter((a) => !named || named.has(a.id));
	pool.forEach((asset, place) => {
		for (const note of notes[asset.id] ?? []) {
			indexed.add(asset.id);
			const keys = note.tags.map(tagKey);
			if (!filter.every((f) => keys.includes(f))) continue;
			const inDescription = new Set(words(note.description));
			const inTags = new Set(note.tags.flatMap(words));
			let score = 0;
			let found = 0;
			for (const w of wanted) {
				if (inTags.has(w)) {
					score += TAG_WEIGHT;
					found++;
				} else if (inDescription.has(w)) {
					score += 1;
					found++;
				}
			}
			const complete = found === wanted.length;
			if ((found === 0 && wanted.length > 0) || (q.all_words && !complete)) continue;
			ranked.push({ place, note, score, complete });
		}
	});
	ranked.sort((a, b) => Number(b.complete) - Number(a.complete) || b.score - a.score || a.place - b.place || a.note.start - b.note.start);
	const missing = pool.filter((a) => a.streams.some((s) => s.kind === 'video') && !indexed.has(a.id));
	const hits: FootageHit[] = ranked.slice(offset, offset + limit).map(({ place, note, score, complete }) => ({
		asset_id: note.asset_id,
		asset_name: pool[place].name,
		start: note.start,
		end: note.end,
		description: note.description,
		tags: note.tags,
		score,
		complete,
		in_cut: cutUses(timeline, note.asset_id, note.start, note.end)
	}));
	const next = offset + hits.length;
	return {
		total: ranked.length,
		offset,
		returned: hits.length,
		...(next < ranked.length ? { next_offset: next } : {}),
		indexed_assets: indexed.size,
		assets_without_notes: { count: missing.length, asset_ids: missing.slice(0, 10).map((a) => a.id) },
		hits
	};
}

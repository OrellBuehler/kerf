// The library's footage search: what it asks for, when the Shots section of the Media tab is drawn and what it says
// (`ShotResults.svelte` draws it). Names decide the tiles (`bin-view.ts`), shot notes decide these rows.

import { DEFAULT_SORT, binView, filterActive, type BinFacts, type BinFilter } from './bin-view';
import { Generation } from './generation';
import { filterByTags } from './tag-ui';
import { terms } from './transcript-search';
import type { Asset, FootageHit, FootageQuery, FootageSearch, TagFilter } from './types';

/** Hits listed before "Show all". */
export const FIRST_SHOTS = 5;
/** The most one search may ask for (`footage::search::MAX_LIMIT`). */
const PAGE = 500;
/** How long the words settle before they are searched, ms. */
export const SEARCH_DELAY_MS = 200;

/** The answer's `indexed_assets` counts every asset with notes whatever matched, so one search tells whether anybody
 *  has described anything. A search needs a word: any will do. */
export const NOTES_PROBE: FootageQuery = { query: 'a', limit: 1 };

/** The assets the bin's filters let through with the name left out of them, or `null` while no other filter is in
 *  force. A shot of `DSC0012.mov` is found by what it shows, so the name must not hide it. */
export function shotPool(
	assets: readonly Asset[],
	factsOf: (id: string) => BinFacts | undefined,
	tagFilter: readonly TagFilter[],
	binFilter: BinFilter
): string[] | null {
	const unnamed = { ...binFilter, text: '' };
	if (tagFilter.length === 0 && !filterActive(unnamed)) return null;
	return binView(filterByTags(assets, tagFilter), factsOf, unnamed, DEFAULT_SORT).map((a) => a.id);
}

/** Whether the Media tab searches the shots for this text: somebody has described footage and there is a word. */
export function searchesShots(hasNotes: boolean, text: string): boolean {
	return hasNotes && terms(text).length > 0;
}

/** What to ask the footage search for, or `null` when the text holds no word to look for. */
export function shotQuery(text: string, pool: string[] | null): FootageQuery | null {
	const query = text.trim();
	if (terms(query).length === 0) return null;
	return pool ? { query, asset_ids: pool } : { query };
}

export type ShotView = 'hidden' | 'hits' | 'none' | 'failed';

/** What the section draws: nothing until there is something to say. */
export function shotView(s: { searching: boolean; found: FootageSearch | null; failed: boolean }): ShotView {
	if (!s.searching) return 'hidden';
	if (s.failed) return 'failed';
	if (!s.found) return 'hidden';
	return s.found.total > 0 ? 'hits' : 'none';
}

/** What names a hit: a new note cuts back the ones it overlaps, so a stretch of an asset holds one. */
export const hitKey = (h: Pick<FootageHit, 'asset_id' | 'start' | 'end'>) => `${h.asset_id}|${h.start}|${h.end}`;

/** The first `want` hits, asked a page at a time from the top and no further than `want`. A note written between two
 *  pages moves the order, so a hit can come twice: it is listed once (the list is keyed by it). */
export async function loadShots(
	search: (q: FootageQuery) => Promise<FootageSearch>,
	query: FootageQuery,
	want: number
): Promise<FootageSearch> {
	const hits = new Map<string, FootageHit>();
	let offset = 0;
	for (;;) {
		const page = await search({ ...query, offset, limit: Math.min(PAGE, want - offset) });
		for (const h of page.hits) hits.set(hitKey(h), h);
		if (page.next_offset === undefined || page.next_offset >= want) {
			return { ...page, offset: 0, returned: hits.size, hits: [...hits.values()] };
		}
		offset = page.next_offset;
	}
}

/** A shot onto the timeline: just its stretch of the source, at the playhead, on the track the backend picks (as a
 *  tile's *Add at playhead*). */
export function addShot<T>(
	add: (assetId: string, sourceIn: number, sourceOut: number, trackId: undefined, timelineStart: number) => T,
	hit: Pick<FootageHit, 'asset_id' | 'start' | 'end'>,
	at: number
): T {
	return add(hit.asset_id, hit.start, hit.end, undefined, at);
}

/** A time the asset Inspector's preview is asked to stand at: a shot picked in the search. */
export type SourceCue = { assetId: string; time: number; epoch: number };

/** The cue while it still holds: the Inspector is on its asset, in the project the shot was picked in. */
export function heldCue(cue: SourceCue | null, subject: string | null, epoch: number): SourceCue | null {
	return cue && cue.assetId === subject && cue.epoch === epoch ? cue : null;
}

/** Newest wins: the answer of a search that a later one (or `drop`) overtook is `undefined`, failure included. */
export function newestOnly() {
	const generation = new Generation();
	return {
		drop: () => void generation.advance(),
		async run<T>(task: () => Promise<T>): Promise<T | undefined> {
			const mine = generation.advance();
			try {
				const out = await task();
				return generation.isCurrent(mine) ? out : undefined;
			} catch (e) {
				if (generation.isCurrent(mine)) throw e;
				return undefined;
			}
		}
	};
}

/** At most `n` tasks at once, the rest in the order they came: a thumbnail decode each, not one per row at once. */
export function limit(n: number) {
	let running = 0;
	const waiting: (() => void)[] = [];
	return async <T>(task: () => Promise<T>): Promise<T> => {
		if (running < n) running++;
		else await new Promise<void>((free) => waiting.push(free));
		try {
			return await task();
		} finally {
			// The slot goes straight to whoever waits, so a newcomer cannot slip in between.
			const next = waiting.shift();
			if (next) next();
			else running--;
		}
	};
}

/** The time whose picture stands for a shot: its middle. */
export const shotMiddle = (h: Pick<FootageHit, 'start' | 'end'>) => (h.start + h.end) / 2;

/** A thumbnail's key: the file and the time, so relinking to another file asks again. */
export const shotKey = (path: string, h: Pick<FootageHit, 'start' | 'end'>) => `${path}@${shotMiddle(h).toFixed(3)}`;

export const shotsFound = (n: number) => (n === 1 ? '1 shot found' : `${n} shots found`);

export const showAllLabel = (total: number) => `Show all ${total}`;

/** The one line when nothing matched, with how much of the library the search could not see. The count is of every
 *  file with a picture, a still among them. */
export function noShotsLine(missing: number, stills: boolean): string {
	const line = 'No shot description matches.';
	if (missing <= 0) return line;
	const noun = stills ? (missing === 1 ? 'video or still' : 'videos or stills') : missing === 1 ? 'video' : 'videos';
	return `${line} Nobody has described ${missing} ${noun} yet.`;
}

/** The filter field's words: it searches the shot notes only once there are any. */
export function searchWords(hasNotes: boolean): { placeholder: string; label: string } {
	return hasNotes
		? { placeholder: 'Search names and shots', label: 'Filter the media by file name and search the shot descriptions' }
		: { placeholder: 'Filter by name', label: 'Filter the media by file name' };
}

/** The line over an empty tile list. With shots being searched it speaks of names only, so it never denies them. */
export function emptyBinLine(searching: boolean, tags: boolean): string {
	const what = searching ? 'No file name matches' : 'Nothing in the library matches';
	return `${what} these filters${tags ? ' and tags' : ''}.`;
}

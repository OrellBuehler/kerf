// The Inspector's Shots section, in words: what the header says and which shots are listed (`ShotNotes.svelte` draws it).

import type { Shot, ShotList } from './types';

/** Described shots the section lists; the rest are counted. A long clip an agent described in detail can hold hundreds. */
export const SHOWN_SHOTS = 50;

/** The header's one line: nothing yet, or how many shots are described and how many are left. */
export function shotsSummary(list: Pick<ShotList, 'described' | 'undescribed'> | null): string {
	if (!list || list.described === 0) return list ? 'none' : '';
	return list.undescribed > 0 ? `${list.described} described · ${list.undescribed} left` : `${list.described} described`;
}

/** The shots somebody described, in time order, and how many more there are than `SHOWN_SHOTS`. */
export function describedShots(list: Pick<ShotList, 'shots'>): { shown: Shot[]; hidden: number } {
	const all = list.shots.filter((s) => s.described);
	return { shown: all.slice(0, SHOWN_SHOTS), hidden: Math.max(0, all.length - SHOWN_SHOTS) };
}

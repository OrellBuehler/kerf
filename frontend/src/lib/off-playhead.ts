// When the Preview says "Playhead is outside <clip> — Go to clip" — pure.
//
// The Preview and the scopes show the frame under the playhead, which is not always the selected clip's: a click selects
// and nothing more (`frontend-timeline.md`), so a look, a grade or a key put on a clip the playhead is not on changes
// nothing that can be seen. The chip says so and takes the playhead there (`ui.goToClip`). It shows:
//  - in the Color and Motion workspaces (`PARKING_WORKSPACES`: what the work there is judged by is the picture), for as
//    long as the selected picture is off the playhead — a selection there parks the playhead unless Settings › Editing
//    says not to, so this is the playhead moved away on purpose, or parking turned off;
//  - in every workspace, only after a look landed on clips none of which the playhead is on (`ui.lookOffPlayhead`, set by
//    `look-ops.ts`), until the playhead is on one of them, the selection has moved off all of them, or the chip was
//    pressed. So Edit (where a click selecting without moving the playhead is the point) is never nagged by a selection
//    alone.

import { PARKING_WORKSPACES, playheadInside } from './playhead-park';
import { profileKey } from './inspector-state';
import type { Clip, Timeline } from './types';

export interface OffPlayheadChip {
	/** The clip Go to clip goes to. */
	clipId: string;
	/** How many other clips the look also went on (none for a selection). */
	more: number;
}

export interface OffPlayheadInput {
	timeline: Pick<Timeline, 'tracks'>;
	/** The active workspace's key. */
	workspace: string | null | undefined;
	playhead: number;
	/** The primary selected clip, or null. */
	selected: string | null;
	/** Every selected clip. */
	selection: ReadonlySet<string>;
	/** The clips the last look went on while the playhead was on none of them (`ui.lookOffPlayhead`). */
	look: { clipIds: readonly string[]; epoch: number } | null;
	/** The look whose chip was pressed or dismissed (its `epoch`). */
	settled: number | null;
}

/** The pictures of the cut by id: a clip on a video track. */
function pictures(timeline: Pick<Timeline, 'tracks'>): Map<string, Clip> {
	const out = new Map<string, Clip>();
	for (const t of timeline.tracks) if (t.kind === 'video') for (const c of t.clips) out.set(c.id, c);
	return out;
}

export function offPlayheadChip(i: OffPlayheadInput): OffPlayheadChip | null {
	const shown = pictures(i.timeline);
	if (i.selected && PARKING_WORKSPACES.includes(profileKey(i.workspace))) {
		const c = shown.get(i.selected);
		if (c && !playheadInside(c, i.playhead)) return { clipId: c.id, more: 0 };
	}
	if (!i.look || i.look.epoch === i.settled) return null;
	const clips = i.look.clipIds.map((id) => shown.get(id)).filter((c): c is Clip => !!c);
	if (clips.length === 0 || clips.some((c) => playheadInside(c, i.playhead))) return null;
	if (!clips.some((c) => i.selection.has(c.id))) return null;
	const first = [...clips].sort((a, b) => a.timeline_start - b.timeline_start)[0];
	return { clipId: first.id, more: clips.length - 1 };
}

/** The chip's words: `Playhead is outside broll.mp4` (`and 2 more` when the look went on more). */
export function offPlayheadLine(name: string, more: number): string {
	return `Playhead is outside ${name}${more > 0 ? ` and ${more} more` : ''}`;
}

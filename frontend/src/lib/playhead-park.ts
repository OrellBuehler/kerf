// Where a click that selects a clip leaves the playhead — pure.
//
// Everywhere a click on a clip selects it and nothing more: the playhead stays where it was parked, so a clip can be
// picked and then cut at the playhead (`frontend-timeline.md`). The Color and Motion workspaces are the exception. There
// the Preview and the scopes are what the work is judged by, and both show the frame under the playhead: a look put on a
// clip the playhead is not on changes nothing that can be seen, and reads as broken. So there a plain selection of a clip
// the playhead is not on parks the playhead on the clip's first frame. One setting (Settings › Editing, on by default)
// turns it off; it never applies in the other workspaces, nor in one the user saved (which reads as Edit).

import { profileKey } from './inspector-state';
import { clipDuration } from './types';
import type { Clip } from './types';

/** The workspaces whose selection parks the playhead. */
export const PARKING_WORKSPACES: readonly string[] = ['color', 'motion'];

/** Within this of an edge counts as on it (the playhead's own float dust). */
const EPS = 1e-6;

type Span = Pick<Clip, 'timeline_start' | 'source_in' | 'source_out' | 'speed' | 'speed_ramp'>;

/** Whether the frame under `playhead` is one of the clip's: from its first frame up to, not including, its end (the
 *  frame at the end is the next clip's, as the Preview draws it). */
export function playheadInside(clip: Span, playhead: number): boolean {
	const end = clip.timeline_start + clipDuration(clip as Clip);
	return playhead >= clip.timeline_start - EPS && playhead < end - EPS;
}

/** Whether selecting a clip parks the playhead in `workspace` with the setting `enabled`. */
export const parksIn = (workspace: string | null | undefined, enabled: boolean): boolean =>
	enabled && PARKING_WORKSPACES.includes(profileKey(workspace));

/** Where a plain selection of `clip` puts the playhead: the clip's start (the caller seeks to the first frame at or after
 *  it), or `null` when the playhead stays — it is on the clip already, or this workspace does not park. */
export function parkTime(clip: Span, playhead: number, workspace: string | null | undefined, enabled: boolean): number | null {
	if (!parksIn(workspace, enabled) || playheadInside(clip, playhead)) return null;
	return clip.timeline_start;
}

// The Transcript panel's right-click menu — pure. What the selection can do: cut it from the timeline, put its cut words
// back, copy its text. A row that cannot run is off and says why, as every row of the clip menu does, and the keys shown
// are the registry's (`key`). While the agent's proposal is on screen the two edits are held (`heldForPreview`) and the
// copy is not: a copy only reads.

import type { MenuItem } from './context-menu.svelte';
import { heldForPreview } from './menu-items';

/** What the rows are built from: the words the menu acts on, as the panel's plans say. */
export interface TranscriptMenuInput {
	/** Words of the selection still on the timeline (what Cut would remove). */
	cutWords: number;
	/** Why Cut cannot run when it has words to cut (a locked track, too many pieces), else `null`. */
	cutRefused: string | null;
	/** Words of the selection that are cut from the timeline (what Restore would bring back). */
	restoreWords: number;
	/** Why Restore cannot run when it has words to bring back (the engine's own refusal), else `null`. */
	restoreRefused: string | null;
	/** The selection has text to copy. */
	copyable: boolean;
	/** The key an action has in the registry (`settings.shortcut`); empty for none. */
	key: (actionId: string) => string;
	/** The agent's proposal is on screen, read-only: the edits are off with the reason, the copy stays on. */
	previewing?: boolean;
}

export interface TranscriptMenuActions {
	cut(): void;
	restore(): void;
	copy(): void;
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

export function transcriptMenu(i: TranscriptMenuInput, a: TranscriptMenuActions): MenuItem[] {
	const cutOff = i.cutWords === 0 ? 'Everything selected is cut from the timeline already' : i.cutRefused;
	const restoreOff = i.restoreWords === 0 ? 'Nothing selected is cut from the timeline' : i.restoreRefused;
	const edits = heldForPreview(
		[
			{
				label: i.cutWords > 0 ? `Cut ${plural(i.cutWords, 'word')}` : 'Cut',
				icon: 'Scissors',
				shortcut: i.key('edit.delete') || undefined,
				disabled: cutOff !== null,
				reason: cutOff ?? undefined,
				action: a.cut
			},
			{
				label: i.restoreWords > 0 ? `Restore ${plural(i.restoreWords, 'word')}` : 'Restore',
				icon: 'rotate-ccw',
				shortcut: i.key('edit.restoreWords') || undefined,
				disabled: restoreOff !== null,
				reason: restoreOff ?? undefined,
				action: a.restore
			}
		],
		!!i.previewing
	);
	return [
		...edits,
		{ type: 'separator' },
		{
			label: 'Copy text',
			icon: 'copy',
			shortcut: i.key('edit.copy') || undefined,
			disabled: !i.copyable,
			reason: i.copyable ? undefined : 'Nothing is selected',
			action: a.copy
		}
	];
}

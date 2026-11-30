// The clip menu's look rows — pure. Copy look / Paste look (a look is the picture's colour, grade and video effects,
// `looks.ts`) go in a *Look* group of their own; Copy audio effects / Paste audio effects go in the menu's *Audio*
// group, since a look is about the picture and pasting one must not change what footage sounds like. Each row that is
// off says why, as every row of the clip menu does, and the keys shown are the registry's (`key`). While the agent's
// proposal is on screen the pastes are held (`heldForPreview`) and the copies are not: a copy only reads, as Copy does.

import type { MenuItem } from './context-menu.svelte';
import { heldForPreview } from './menu-items';

/** What the rows are built from: the clicked clip, what is held to paste, and what a paste would act on (the whole
 *  selection when the clicked clip is in it). */
export interface LookMenuInput {
	/** The clicked clip draws a picture, so it has a look to copy. */
	picture: boolean;
	/** The clicked clip plays sound of its own, and how many audio effects it has. */
	sound: boolean;
	audioEffects: number;
	/** A look, and an audio effect chain, have been copied. */
	lookHeld: boolean;
	chainHeld: boolean;
	/** The clips a paste goes on — pictures for a look, clips with sound for effects — and whether it changes any. */
	lookTargets: number;
	lookChanges: boolean;
	soundTargets: number;
	chainChanges: boolean;
	/** The key an action has in the registry (`settings.shortcut`); empty for none. */
	key: (actionId: string) => string;
	/** The agent's proposal is on screen, read-only: the pastes are off with the reason, the copies stay on. */
	previewing?: boolean;
}

export interface LookMenuActions {
	copyLook(): void;
	pasteLook(): void;
	copyAudioEffects(): void;
	pasteAudioEffects(): void;
}

/** Whether Paste look can run, and why not: the Inspector's Color header asks the same. */
export function pasteLookOffer(i: Pick<LookMenuInput, 'lookHeld' | 'lookTargets' | 'lookChanges'>): { disabled: boolean; reason?: string } {
	if (!i.lookHeld) return { disabled: true, reason: 'Copy the look of a clip first' };
	if (i.lookTargets === 0) return { disabled: true, reason: 'None of the selected clips has a picture' };
	if (!i.lookChanges) return { disabled: true, reason: i.lookTargets > 1 ? 'They have this look already' : 'This clip has this look already' };
	return { disabled: false };
}

/** Paste look's name: how many clips it goes on when that is more than one. */
export const pasteLookLabel = (targets: number): string => (targets > 1 ? `Paste look onto ${targets} clips` : 'Paste look');

export function lookRows(i: LookMenuInput, a: LookMenuActions): { look: MenuItem[]; audio: MenuItem[] } {
	const look: MenuItem[] =
		i.picture || i.lookTargets > 0
			? [
					{
						label: 'Copy look',
						icon: 'palette',
						shortcut: i.key('edit.copyLook') || undefined,
						disabled: !i.picture,
						reason: i.picture ? undefined : 'A sound has no look to copy',
						action: a.copyLook
					},
					...heldForPreview(
						[
							{
								label: pasteLookLabel(i.lookTargets),
								icon: 'clipboard',
								shortcut: i.key('edit.pasteLook') || undefined,
								...pasteLookOffer(i),
								action: a.pasteLook
							}
						],
						!!i.previewing
					)
				]
			: [];
	const chainOff = !i.chainHeld
		? 'Copy the audio effects of a clip first'
		: i.soundTargets === 0
			? 'None of the selected clips plays sound of its own'
			: !i.chainChanges
				? i.soundTargets > 1
					? 'They have these effects already'
					: 'This clip has these effects already'
				: undefined;
	const audio: MenuItem[] =
		i.sound || i.soundTargets > 0
			? [
					{ type: 'separator' },
					{
						label: 'Copy audio effects',
						icon: 'copy',
						disabled: !i.sound || i.audioEffects === 0,
						reason: !i.sound ? 'This clip plays no sound of its own' : i.audioEffects === 0 ? 'This clip has no audio effects' : undefined,
						action: a.copyAudioEffects
					},
					...heldForPreview(
						[
							{
								label: i.soundTargets > 1 ? `Paste audio effects onto ${i.soundTargets} clips` : 'Paste audio effects',
								icon: 'clipboard',
								disabled: chainOff !== undefined,
								reason: chainOff,
								action: a.pasteAudioEffects
							}
						],
						!!i.previewing
					)
				]
			: [];
	return { look, audio };
}

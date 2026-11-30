// Putting looks on clips from a click — the library's looks, Reset and effect tiles, Copy / Paste look, Copy / Paste
// audio effects, the looks a user saves. What is written is planned by `looks.ts` (pure) and goes in as ONE revision
// through `editor.applyEdits`, onto every clip of the selection it fits (pictures for a look, clips with sound for audio
// effects), refused in words before anything is asked when it is more than one change can carry (`planTooBig`). Every way
// in that writes says first when the proposal is on screen (`holdForPreview`) and reports a refusal through `report`, as
// every edit does; a copy only reads, and works on the proposal's clips too.

import { editor } from './state.svelte';
import { ui } from './editor-ui.svelte';
import { settings } from './settings.svelte';
import { toast } from './notifications.svelte';
import { holdForPreview, report } from './ops';
import { undoAction } from './undo-guard';
import { playheadInside } from './playhead-park';
import { colorAnimated } from './channels';
import {
	copyChain,
	lookLabel,
	lutNotice,
	lookOf,
	lookTargets,
	planAddAudioEffect,
	planAddVideoEffect,
	planAudioChain,
	planColor,
	planLook,
	planReset,
	planTooBig,
	soundTargets,
	type Look,
	type LookPlan
} from './looks';
import { lookRows } from './look-menu';
import {
	addUserLook,
	checkLookName,
	newLookId,
	removeUserLook,
	renameUserLook,
	restoreUserLook,
	saveBlocked,
	suggestLookName
} from './user-looks';
import type { MenuItem } from './context-menu.svelte';
import type { ActionId } from './keymap';
import type { AudioEffect, Clip, Color, VideoEffect } from './types';

const clipById = (id: string): Clip | undefined => editor.timeline.tracks.flatMap((t) => t.clips).find((c) => c.id === id);

/** The clips of the selection a look goes on: those that draw a picture. */
export const lookSelection = (): Clip[] => lookTargets(editor.timeline, editor.assets, editor.selectedClipIds);
/** The clips of the selection audio effects go on: those that play sound of their own. */
export const soundSelection = (): Clip[] => soundTargets(editor.timeline, editor.assets, editor.selectedClipIds);

/** The clip a look is copied or saved from: the clip named, else the selected one when it draws a picture, else the
 *  first picture of the selection. */
function lookSource(clipId?: string): Clip | undefined {
	if (clipId) return lookTargets(editor.timeline, editor.assets, [clipId])[0];
	const pictures = lookSelection();
	return pictures.find((c) => c.id === editor.selectedClipId) ?? pictures[0];
}

const name = (clip: Clip) => editor.assetName(clip.asset_id);
const clipsWord = (n: number) => (n === 1 ? '1 clip' : `${n} clips`);

/** What a run says when it is over: the sentence for what went on (`wrote`, with an Undo; none for a library chip, which
 *  says nothing when it simply works), and the look it put on, whose LUT may have been left. */
interface Said {
	wrote?: string;
	/** Say nothing when all went on (a chip, which shows what it did by being lit); `wrote` is then only for the LUT. */
	quiet?: boolean;
	look?: Look;
	targets?: readonly Clip[];
}

/** Write a plan as one revision named `label`, and say what it did: what went on (with an Undo), or — instead of that, not
 *  on top of it — that a LUT was left off, naming the file; and that a clip's colour keys outrank the look's numbers.
 *  More than one change can carry is refused in words first; nothing to write writes nothing. Resolves whether anything
 *  was written. */
async function runPlan(plan: LookPlan, label: string, said: Said = {}): Promise<boolean> {
	const tooBig = planTooBig(plan);
	if (tooBig) {
		toast.info(tooBig);
		return false;
	}
	const lut = said.look ? lutNotice(plan, said.look, said.targets ?? [], said.wrote ?? 'The look went on') : null;
	if (plan.edits.length === 0) {
		if (lut) toast.warning(lut.text, { description: lut.description });
		return false;
	}
	try {
		await editor.applyEdits(plan.edits, lookLabel(label, plan.changed.length));
	} catch (e) {
		report(e);
		return false;
	}
	// The Preview and the scopes show the frame under the playhead: when none of the clips is there, nothing seen changed.
	const changed = plan.changed.map(clipById).filter((c): c is Clip => !!c);
	ui.noteLookOffPlayhead(changed.some((c) => playheadInside(c, ui.time)) ? [] : changed.map((c) => c.id));
	if (lut) toast.warning(lut.text, { description: lut.description, action: undoAction() });
	else if (said.wrote && !said.quiet) toast(said.wrote, { action: undoAction() });
	if (plan.keyed.length) {
		toast.info(`${plan.keyed.length === 1 ? 'One clip keeps its' : `${clipsWord(plan.keyed.length)} keep their`} color keyframes`, {
			description: 'A keyed number follows its keys, not the look: clear them in the Inspector’s Color section to use the look’s.'
		});
	}
	return true;
}

/** A copied or saved look keeps the clip's static colour numbers: its colour keys are animation, which Copy keyframes
 *  carries. Said when the clip has them, so the look is not taken for what the clip shows at the playhead. */
const keyedNote = (clip: Clip) =>
	colorAnimated(clip) ? 'Its color keyframes are not part of the look: the look keeps the color numbers the clip has without them.' : undefined;

// ---- the library's looks, Reset and tiles --------------------------------------------------------------------------

/** A colour look of the library's onto the selection's pictures (the five numbers; the grade and effects stay). */
export async function applyColorLook(color: Color, label: string): Promise<void> {
	if (holdForPreview()) return;
	await runPlan(planColor(color, lookSelection()), `Look ${label}`);
}

/** Back to neutral colour numbers on every picture selected (the grade and the effects stay). */
export async function resetLooks(): Promise<void> {
	if (holdForPreview()) return;
	await runPlan(planReset(lookSelection()), 'Reset color');
}

/** One more video effect, last in the chain of every picture selected (a tile). */
export async function addVideoEffect(effect: VideoEffect, label: string): Promise<void> {
	if (holdForPreview()) return;
	await runPlan(planAddVideoEffect(effect, lookSelection()), `Add ${label}`);
}

/** One more audio effect, last in the chain of every clip selected that plays sound of its own (a tile). */
export async function addAudioEffect(effect: AudioEffect, label: string): Promise<void> {
	if (holdForPreview()) return;
	await runPlan(planAddAudioEffect(effect, soundSelection()), `Add ${label}`);
}

// ---- Copy look / Paste look, Copy / Paste audio effects -----------------------------------------------------------

/** **Copy look**: the colour, grade and video effects of a clip (the one named, else the selection's picture), kept as
 *  they are now — a paste puts this look on, whatever the clip does afterwards. */
export function copyLook(clipId?: string): void {
	const clip = lookSource(clipId);
	if (!clip) {
		toast.info('Select a clip with a picture to copy its look');
		return;
	}
	ui.lookClipboard = lookOf(clip);
	const keyed = keyedNote(clip);
	const text = `Copied the look of ${name(clip)} — select clips and paste it`;
	if (keyed) toast.info(text, { description: keyed });
	else toast(text);
}

/** **Paste look**: the copied look onto every picture selected, as one revision. */
export async function pasteLook(): Promise<void> {
	if (holdForPreview()) return;
	const look = ui.lookClipboard;
	if (!look) {
		toast.info('Copy the look of a clip first');
		return;
	}
	const targets = lookSelection();
	if (targets.length === 0) {
		toast.info('Select the clips to paste the look onto');
		return;
	}
	const plan = planLook(look, targets);
	if (plan.edits.length === 0 && plan.lutLeft.length === 0) {
		toast.info(targets.length > 1 ? 'They have this look already' : 'This clip has this look already');
		return;
	}
	await runPlan(plan, 'Paste look', { wrote: `Pasted the look onto ${clipsWord(plan.changed.length)}`, look, targets });
}

/** **Copy audio effects** of a clip (the one named, else the selected one that plays sound). */
export function copyAudioEffects(clipId?: string): void {
	const sounds = clipId ? soundTargets(editor.timeline, editor.assets, [clipId]) : soundSelection();
	const clip = sounds.find((c) => c.id === (clipId ?? editor.selectedClipId)) ?? sounds[0];
	if (!clip || !(clip.audio ?? []).length) {
		toast.info(clip ? 'This clip has no audio effects to copy' : 'Select a clip with sound to copy its audio effects');
		return;
	}
	ui.audioFxClipboard = copyChain(clip.audio);
	toast(`Copied the audio effects of ${name(clip)} — select clips and paste them`);
}

/** **Paste audio effects**: the copied chain onto every clip selected that plays sound, in place of its own. */
export async function pasteAudioEffects(): Promise<void> {
	if (holdForPreview()) return;
	const chain = ui.audioFxClipboard;
	if (!chain) {
		toast.info('Copy the audio effects of a clip first');
		return;
	}
	const plan = planAudioChain(chain, soundSelection());
	if (plan.edits.length === 0) {
		toast.info(soundSelection().length === 0 ? 'Select the clips to paste the effects onto' : 'They have these effects already');
		return;
	}
	await runPlan(plan, 'Paste audio effects', { wrote: `Pasted the audio effects onto ${clipsWord(plan.changed.length)}` });
}

/** The clip menu's look rows for the clip right-clicked (`look-menu.ts`): the menu acts on the selection, which the
 *  right-click made hold that clip. */
export function lookMenuFor(clipId: string): { look: MenuItem[]; audio: MenuItem[] } {
	const clicked = clipById(clipId);
	const pictures = lookSelection();
	const sounds = soundSelection();
	const own = clicked ? soundTargets(editor.timeline, editor.assets, [clipId]) : [];
	return lookRows(
		{
			picture: !!clicked && lookTargets(editor.timeline, editor.assets, [clipId]).length > 0,
			sound: own.length > 0,
			audioEffects: own[0]?.audio?.length ?? 0,
			lookHeld: !!ui.lookClipboard,
			chainHeld: !!ui.audioFxClipboard,
			lookTargets: pictures.length,
			lookChanges: !!ui.lookClipboard && planLook(ui.lookClipboard, pictures).edits.length > 0,
			soundTargets: sounds.length,
			chainChanges: !!ui.audioFxClipboard && planAudioChain(ui.audioFxClipboard, sounds).edits.length > 0,
			key: (id) => settings.shortcut(id as ActionId),
			previewing: editor.previewingStaged
		},
		{
			copyLook: () => copyLook(clipId),
			pasteLook: () => void pasteLook(),
			copyAudioEffects: () => copyAudioEffects(clipId),
			pasteAudioEffects: () => void pasteAudioEffects()
		}
	);
}

// ---- the user's own looks --------------------------------------------------------------------------------------------

/** Why Save look cannot keep the selection's look, or null when it can. */
export function saveLookBlocked(): string | null {
	const clip = lookSource();
	if (!clip) return 'Select a clip with a picture to save its look';
	return saveBlocked(settings.looks, lookOf(clip));
}

/** **Save look**: the selection's picture look, kept under the next free name ("Look 3"). Resolves to the new look's id
 *  (the library then lets it be named), or null when nothing was kept. */
export function saveLook(): string | null {
	const clip = lookSource();
	const why = saveLookBlocked();
	if (!clip || why) {
		toast.info(why ?? 'Select a clip with a picture to save its look');
		return null;
	}
	const id = newLookId(settings.looks);
	const named = suggestLookName(settings.looks);
	settings.setLooks(addUserLook(settings.looks, id, named, lookOf(clip)));
	const keyed = keyedNote(clip);
	if (keyed) toast.info(`Saved the look of ${name(clip)} without its color keyframes`, { description: keyed });
	return id;
}

/** Name a saved look. Resolves to why the name cannot be used, or null once it is the look's. */
export function renameLook(id: string, raw: string): string | null {
	const look = settings.looks.find((l) => l.id === id);
	if (!look) return null;
	const check = checkLookName(settings.looks, raw, id);
	if (!check.ok) return check.reason;
	if (check.name !== look.name) settings.setLooks(renameUserLook(settings.looks, id, check.name));
	return null;
}

/** Forget a saved look, with an Undo that puts it back where it was. */
export function deleteLook(id: string): void {
	const index = settings.looks.findIndex((l) => l.id === id);
	if (index < 0) return;
	const gone = settings.looks[index];
	settings.setLooks(removeUserLook(settings.looks, id));
	toast(`Deleted the look ${gone.name}`, {
		action: { label: 'Undo', onClick: () => settings.setLooks(restoreUserLook(settings.looks, gone, index)) }
	});
}

/** A saved look onto every picture selected: its colour, grade and effects, as one revision. */
export async function applyUserLook(id: string): Promise<void> {
	if (holdForPreview()) return;
	const saved = settings.looks.find((l) => l.id === id);
	if (!saved) return;
	const targets = lookSelection();
	const plan = planLook(saved.look, targets);
	await runPlan(plan, `Look ${saved.name}`, {
		look: saved.look,
		targets,
		wrote: `${saved.name} went on ${clipsWord(plan.changed.length)}`,
		quiet: true
	});
}

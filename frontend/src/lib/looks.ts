// A clip's look, and how one is carried onto other clips — pure.
//
// A *look* is what a clip's picture is given: its five colour numbers, its grade (curves, wheels, LUT) and its chain of
// video effects. Its sound is not part of it: a look pasted onto footage leaves what it sounds like alone, and audio
// effects have a copy and a paste of their own (`planAudioChain`). Nor is anything that moves or shapes the picture
// (transform, crop, mask, blend, keyframes): Copy keyframes carries the animation.
//
// Everything that puts a look on clips — the library's looks, Reset and effect tiles, Paste look, a saved look —
// acts on every picture clip of the selection and is ONE revision: the plans here are the ops of the backend's
// `apply_edits` (`editor.applyEdits`), one per number set, grade and chain that changes, and nothing for a clip that
// already has it. The one thing a batch cannot carry is a LUT file the clip does not have already: a LUT is read and
// checked before an edit takes the project, which `apply_edits` refuses to do for a `lut_path`, so a plan names those
// clips (`lutLeft`) and leaves their LUT as it is.

import { MAX_EDITS } from './batch-edits';
import { colorAnimated } from './channels';
import { lutName, normalizeGrade } from './grade';
import { titleOf } from './title-clips';
import { DEFAULT_COLOR } from './types';
import type { Asset, AudioEffect, Clip, Color, EditOp, Grade, Timeline, Track, VideoEffect } from './types';

export interface Look {
	color: Color;
	/** As the backend keeps it (`normalizeGrade`): a part that does nothing is absent. */
	grade: Grade;
	effects: VideoEffect[];
}

/** The plain picture: neutral numbers, no grade, no effects. */
export const NEUTRAL_LOOK: Look = { color: { ...DEFAULT_COLOR }, grade: {}, effects: [] };

/** A clip's five colour numbers as plain values (the static ones: keys, where a number has them, decide what is seen). */
export function colorOf(clip: Pick<Clip, 'color'>): Color {
	const c = clip.color;
	return {
		brightness: c?.brightness ?? DEFAULT_COLOR.brightness,
		contrast: c?.contrast ?? DEFAULT_COLOR.contrast,
		saturation: c?.saturation ?? DEFAULT_COLOR.saturation,
		gamma: c?.gamma ?? DEFAULT_COLOR.gamma,
		temperature: c?.temperature ?? DEFAULT_COLOR.temperature
	};
}

/** A copy of an effect chain made of plain objects, safe to keep after the clip it was read from changes. */
export function copyChain<E extends { type: string }>(chain: readonly E[] | null | undefined): E[] {
	return (chain ?? []).map((e) => ({ ...e }));
}

/** What a clip looks like, as a value of its own (nothing in it is the clip's). */
export function lookOf(clip: Pick<Clip, 'color' | 'grade' | 'effects'>): Look {
	return { color: colorOf(clip), grade: normalizeGrade(clip.grade), effects: copyChain(clip.effects) };
}

const close = (a: number, b: number) => Math.abs(a - b) < 1e-9;
const COLOR_KEYS = ['brightness', 'contrast', 'saturation', 'gamma', 'temperature'] as const;

export const sameColor = (a: Color, b: Color): boolean => COLOR_KEYS.every((k) => close(a[k] ?? DEFAULT_COLOR[k], b[k] ?? DEFAULT_COLOR[k]));

/** JSON with every object's keys in order, so two values that hold the same are the same string. */
function canonical(v: unknown): string {
	if (Array.isArray(v)) return `[${v.map(canonical).join(',')}]`;
	if (v !== null && typeof v === 'object') {
		const o = v as Record<string, unknown>;
		const keys = Object.keys(o)
			.filter((k) => o[k] !== undefined)
			.sort();
		return `{${keys.map((k) => `${JSON.stringify(k)}:${canonical(o[k])}`).join(',')}}`;
	}
	return JSON.stringify(v ?? null);
}

export const sameGrade = (a: Grade | null | undefined, b: Grade | null | undefined): boolean =>
	canonical(normalizeGrade(a)) === canonical(normalizeGrade(b));

export const sameChain = (a: readonly { type: string }[] | null | undefined, b: readonly { type: string }[] | null | undefined): boolean =>
	canonical(a ?? []) === canonical(b ?? []);

export const sameLook = (a: Look, b: Look): boolean => sameColor(a.color, b.color) && sameGrade(a.grade, b.grade) && sameChain(a.effects, b.effects);

export const isNeutralLook = (look: Look): boolean => sameLook(look, NEUTRAL_LOOK);

/** What a look holds, in a few words: `color, curves, wheels, LUT, 2 effects`; `nothing` for the plain picture. */
export function lookParts(look: Look): string {
	const g = normalizeGrade(look.grade);
	const parts = [
		!sameColor(look.color, DEFAULT_COLOR) && 'color',
		g.curves && 'curves',
		g.wheels && 'wheels',
		g.lut && 'LUT',
		look.effects.length > 0 && (look.effects.length === 1 ? '1 effect' : `${look.effects.length} effects`)
	].filter((p): p is string => typeof p === 'string');
	return parts.length ? parts.join(', ') : 'nothing';
}

// ---- which clips take a look, which take audio effects -------------------------------------------------------------

type Streams = Pick<Asset, 'id' | 'streams'>;

/** Whether a clip draws a picture: a title, or footage with a picture, on a picture track — the Inspector's rule for
 *  which clips have a Color section (`clipBlocks`). The sound half of a linked pair has the picture's asset and draws
 *  nothing. */
export function drawsPicture(clip: Pick<Clip, 'asset_id' | 'generator'>, track: Pick<Track, 'kind'>, assets: readonly Streams[]): boolean {
	if (track.kind === 'audio') return false;
	if (titleOf(clip)) return true;
	return assets.find((a) => a.id === clip.asset_id)?.streams.some((s) => s.kind === 'video') ?? false;
}

/** Whether a clip plays sound of its own that effects shape: footage with sound whose sound was not detached (the
 *  Inspector's Audio effects rule). */
export function playsSound(clip: Pick<Clip, 'asset_id' | 'source_audio'>, assets: readonly Streams[]): boolean {
	if (clip.source_audio === false) return false;
	return assets.find((a) => a.id === clip.asset_id)?.streams.some((s) => s.kind === 'audio') ?? false;
}

/** The clips named in `ids`, in the order they play (then the order of their tracks). */
function placed(timeline: Timeline, ids: readonly string[]): { clip: Clip; track: Track }[] {
	const want = new Set(ids);
	const out: { clip: Clip; track: Track; lane: number }[] = [];
	timeline.tracks.forEach((track, lane) => {
		for (const clip of track.clips) if (want.has(clip.id)) out.push({ clip, track, lane });
	});
	return out.sort((a, b) => a.clip.timeline_start - b.clip.timeline_start || a.lane - b.lane);
}

/** The clips of `ids` a look goes on: those that draw a picture. */
export function lookTargets(timeline: Timeline, assets: readonly Streams[], ids: readonly string[]): Clip[] {
	return placed(timeline, ids)
		.filter((p) => drawsPicture(p.clip, p.track, assets))
		.map((p) => p.clip);
}

/** The clips of `ids` audio effects go on: those that play sound of their own. */
export function soundTargets(timeline: Timeline, assets: readonly Streams[], ids: readonly string[]): Clip[] {
	return placed(timeline, ids)
		.filter((p) => playsSound(p.clip, assets))
		.map((p) => p.clip);
}

// ---- the edits that put a look on clips ------------------------------------------------------------------------------

export interface LookPlan {
	/** The `apply_edits` ops: empty when every clip already is what was asked. */
	edits: EditOp[];
	/** The clips the ops change, in the order given. */
	changed: string[];
	/** Clips whose LUT a pasted look could not set: a LUT file is read before an edit takes the project, and a batch does
	 *  not read files (`apply_edits` refuses a `lut_path`). Their LUT is left as it is. */
	lutLeft: string[];
	/** Clips whose colour numbers are keyed: their keys, not the static numbers a look writes, decide their colour. */
	keyed: string[];
}

/** One plan from what each clip needs: `ops(clip)` answers the clip's ops and whether its LUT was left. */
function plan(targets: readonly Clip[], ops: (clip: Clip) => { edits: EditOp[]; lutLeft?: boolean }): LookPlan {
	const out: LookPlan = { edits: [], changed: [], lutLeft: [], keyed: [] };
	for (const clip of targets) {
		const r = ops(clip);
		if (r.edits.length) {
			out.edits.push(...r.edits);
			out.changed.push(clip.id);
			if (r.edits.some((e) => e.tool === 'set_color') && colorAnimated(clip)) out.keyed.push(clip.id);
		}
		if (r.lutLeft) out.lutLeft.push(clip.id);
	}
	return out;
}

/** `set_color` with all five numbers, when the clip's differ. */
function colorOp(clip: Clip, color: Color): EditOp[] {
	return sameColor(colorOf(clip), color) ? [] : [{ tool: 'set_color', args: { clip_id: clip.id, ...color } }];
}

/** `set_grade` with the parts that differ from `want` (`{}` clears curves or wheels, `""` removes a LUT). A LUT file the
 *  clip does not have cannot be set by a batch: that is said, not written. */
function gradeOp(clip: Clip, want: Grade): { edits: EditOp[]; lutLeft: boolean } {
	const have = normalizeGrade(clip.grade);
	const to = normalizeGrade(want);
	const args: Record<string, unknown> = {};
	if (canonical(have.curves ?? null) !== canonical(to.curves ?? null)) args.curves = to.curves ?? {};
	if (canonical(have.wheels ?? null) !== canonical(to.wheels ?? null)) args.wheels = to.wheels ?? {};
	let lutLeft = false;
	if (!to.lut) {
		if (have.lut) args.lut_path = '';
	} else if (have.lut?.path === to.lut.path) {
		if (!close(have.lut.intensity, to.lut.intensity)) args.lut_intensity = to.lut.intensity;
	} else {
		lutLeft = true;
	}
	return { edits: Object.keys(args).length ? [{ tool: 'set_grade', args: { clip_id: clip.id, ...args } }] : [], lutLeft };
}

function chainOp(clip: Clip, tool: 'set_video_effects' | 'set_audio_effects', have: readonly { type: string }[] | undefined, want: readonly { type: string }[]): EditOp[] {
	return sameChain(have, want) ? [] : [{ tool, args: { clip_id: clip.id, effects: copyChain(want) } }];
}

/** A whole look onto each clip: its colour, its grade and its video effects (Paste look, a saved look). */
export function planLook(look: Look, targets: readonly Clip[]): LookPlan {
	return plan(targets, (clip) => {
		const grade = gradeOp(clip, look.grade);
		return {
			edits: [...colorOp(clip, look.color), ...grade.edits, ...chainOp(clip, 'set_video_effects', clip.effects, look.effects)],
			lutLeft: grade.lutLeft
		};
	});
}

/** A colour look of the library's onto each clip: the five numbers, nothing else. */
export function planColor(color: Color, targets: readonly Clip[]): LookPlan {
	return plan(targets, (clip) => ({ edits: colorOp(clip, color) }));
}

/** Back to neutral colour numbers — what the library's Reset is, as the Inspector's *Reset color* is. The grade (curves,
 *  wheels, a LUT file that is costly to choose again) and the effects stay: each has its own way off. */
export function planReset(targets: readonly Clip[]): LookPlan {
	return plan(targets, (clip) => ({ edits: colorOp(clip, DEFAULT_COLOR) }));
}

/** Whether Reset has anything to take off. */
export const resetChanges = (targets: readonly Clip[]): boolean => planReset(targets).edits.length > 0;

/** One more video effect at the end of each clip's chain. */
export function planAddVideoEffect(effect: VideoEffect, targets: readonly Clip[]): LookPlan {
	return plan(targets, (clip) => ({ edits: chainOp(clip, 'set_video_effects', clip.effects, [...(clip.effects ?? []), effect]) }));
}

/** One more audio effect at the end of each clip's chain. */
export function planAddAudioEffect(effect: AudioEffect, targets: readonly Clip[]): LookPlan {
	return plan(targets, (clip) => ({ edits: chainOp(clip, 'set_audio_effects', clip.audio, [...(clip.audio ?? []), effect]) }));
}

/** A copied audio effect chain onto each clip, in place of its own (Paste audio effects). */
export function planAudioChain(chain: readonly AudioEffect[], targets: readonly Clip[]): LookPlan {
	return plan(targets, (clip) => ({ edits: chainOp(clip, 'set_audio_effects', clip.audio, chain) }));
}

/** Whether every clip already has the look `has` is asked about (a chip lit for the selection); none: false. */
export const allHave = (targets: readonly Clip[], has: (clip: Clip) => boolean): boolean => targets.length > 0 && targets.every(has);

/** Why a plan is more than one change can carry (`apply_edits` runs at most `MAX_EDITS` ops, and a look is up to three
 *  a clip), said in words before anything is asked, or null when it fits. The number it gives always fits, whichever clips
 *  are picked: the most ops any clip of the plan needs, into the cap. */
export function planTooBig(plan: LookPlan, max = MAX_EDITS): string | null {
	if (plan.edits.length <= max) return null;
	const per = new Map<string, number>();
	for (const e of plan.edits) per.set(String(e.args?.clip_id), (per.get(String(e.args?.clip_id)) ?? 0) + 1);
	const most = Math.max(1, ...per.values());
	return `That is ${plan.changed.length} clips to change at once, more than one change takes: select up to ${Math.floor(max / most)} at a time and try again`;
}

/** What is said when a look's LUT was left off clips (`lutLeft`): its file by name, what went on (`wrote`, the sentence
 *  for the rest of it; unused when nothing else was written), and that a clip with a LUT of its own keeps it. */
export function lutNotice(plan: LookPlan, look: Look, targets: readonly Clip[], wrote: string): { text: string; description: string } | null {
	const lut = normalizeGrade(look.grade).lut;
	const n = plan.lutLeft.length;
	if (!lut || n === 0) return null;
	const file = lutName(lut.path);
	const own = targets.filter((c) => plan.lutLeft.includes(c.id) && normalizeGrade(c.grade).lut).length;
	// The count of clips the LUT was left off is said where the LUT is: what went on (`wrote`) counts other clips.
	const left = `${file} was left off ${n === 1 ? '1 clip' : `${n} clips`}`;
	const text = plan.edits.length ? `${wrote} — ${left}` : `The LUT ${left}`;
	const keeps = own === 0 ? '' : n === 1 ? ' It keeps the LUT it had.' : own === n ? ' They keep the LUTs they had.' : ` ${own === 1 ? 'One of them keeps the LUT it had' : `${own} of them keep the LUTs they had`}.`;
	return {
		text,
		description: `A look cannot set a LUT file yet: choose ${file} in the Inspector's LUT section for ${n === 1 ? 'that clip' : 'each of them'}.${keeps}`
	};
}

/** The line that says a look or an effect goes on several clips (`null` for one): how many, and of how many selected when
 *  some of the selection cannot take it (a sound for a look, a picture whose sound was detached for an audio effect). */
export function selectionLine(targets: number, selected: number, kind: 'look' | 'sound'): string | null {
	if (targets < 2) return null;
	const goes = kind === 'look' ? 'a look or an effect goes on each of them, as one change.' : 'an audio effect goes on each of them, as one change.';
	if (targets >= selected) return `${targets} clips selected — ${goes}`;
	return `${targets} of the ${selected} selected clips ${kind === 'look' ? 'have a picture' : 'play sound of their own'} — ${goes}`;
}

/** The name of the one revision a plan is: the verb, and how many clips when it is more than one. */
export function lookLabel(verb: string, clips: number): string {
	return clips > 1 ? `${verb} (${clips} clips)` : verb;
}

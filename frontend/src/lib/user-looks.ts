// The looks a user saves (the library's *Save look*) — pure.
//
// Stored as one opaque value in `Settings.looks` (Rust keeps it as JSON and never reads it): `{ version: 1, looks: [{ id,
// name, color, grade, effects }] }`. This module is the only place that knows the shape, and it reads what it finds field
// by field: a look that cannot be read costs only itself, a number outside the engine's range is held to it, an effect
// the build does not know is left out, and a name is tidied as a workspace's is. What is read is what the chips show and
// what a click puts on clips, so it must be something the engine takes.

import { CURVE_CHANNELS, MAX_CURVE_POINTS, WHEEL_RANGES, normalizeGrade } from './grade';
import { COLOR_LOOKS } from './style-presets';
import { DEFAULT_COLOR } from './types';
import type { Color, Curves, Grade, VideoEffect, Wheel, Wheels } from './types';
import { tidyName } from './workspaces';
import { validColor } from './title-color';
import { copyChain, sameLook, type Look } from './looks';

export const USER_LOOKS_VERSION = 1;
/** How many looks a user may keep: the row of chips is a palette, not a library. */
export const MAX_USER_LOOKS = 40;
/** The longest name a look's chip carries. */
export const MAX_LOOK_NAME = 24;
/** The most video effects a saved look keeps: more than a look is for, and a hand-edited file of thousands is refused. */
export const MAX_LOOK_EFFECTS = 32;

export interface UserLook {
	/** `l-` and eight characters, made up when it is saved; what rename and delete name it by. */
	id: string;
	name: string;
	look: Look;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => v !== null && typeof v === 'object' && !Array.isArray(v);
const num = (v: unknown): number | undefined => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);
const held = (v: unknown, lo: number, hi: number, fallback: number): number => {
	const n = num(v);
	return n === undefined ? fallback : Math.min(hi, Math.max(lo, n));
};

/** The colour numbers' ranges, as `Color::check_values` holds them. */
const COLOR_RANGE: Record<keyof Color, [number, number]> = {
	brightness: [-1, 1],
	contrast: [0, 4],
	saturation: [0, 3],
	gamma: [0.1, 10],
	temperature: [-1, 1]
};

function readColor(v: unknown): Color {
	const o = isObj(v) ? v : {};
	const out = { ...DEFAULT_COLOR };
	for (const k of Object.keys(COLOR_RANGE) as (keyof Color)[]) {
		const [lo, hi] = COLOR_RANGE[k];
		out[k] = held(o[k], lo, hi, DEFAULT_COLOR[k]);
	}
	return out;
}

function readGrade(v: unknown): Grade {
	if (!isObj(v)) return {};
	const grade: Grade = {};
	if (isObj(v.curves)) {
		const curves: Curves = {};
		for (const ch of CURVE_CHANNELS) {
			const points = v.curves[ch];
			if (!Array.isArray(points)) continue;
			curves[ch] = points
				.filter((p): p is Obj => isObj(p) && num(p.x) !== undefined && num(p.y) !== undefined)
				.slice(0, MAX_CURVE_POINTS)
				.map((p) => ({ x: p.x as number, y: p.y as number }));
		}
		grade.curves = curves;
	}
	if (isObj(v.wheels)) {
		const w = v.wheels;
		const wheel = (r: unknown): Wheel => {
			const o = isObj(r) ? r : {};
			return { x: held(o.x, -1, 1, 0), y: held(o.y, -1, 1, 0), lightness: held(o.lightness, -1, 1, 0) };
		};
		grade.wheels = Object.fromEntries(WHEEL_RANGES.map((r) => [r, wheel(w[r])])) as unknown as Wheels;
	}
	if (isObj(v.lut) && typeof v.lut.path === 'string' && v.lut.path.trim() !== '') {
		grade.lut = { path: v.lut.path, intensity: held(v.lut.intensity, 0, 1, 1) };
	}
	return normalizeGrade(grade);
}

/** The video effects this build knows, each with its numbers held to the range of the filter it becomes
 *  (`validate_video_effect`). */
function readEffect(v: unknown): VideoEffect | null {
	if (!isObj(v)) return null;
	switch (v.type) {
		case 'blur':
			return { type: 'blur', sigma: held(v.sigma, 0, 1024, 6) };
		case 'sharpen':
			return { type: 'sharpen', amount: held(v.amount, -2, 5, 1) };
		case 'grayscale':
		case 'invert':
		case 'vignette':
			return { type: v.type };
		case 'chroma_key':
			// A colour the engine would refuse (`valid_color`, ported in `title-color.ts`) costs this effect, not the whole
			// look: applied, it would fail every clip it went on.
			if (v.color !== undefined && (typeof v.color !== 'string' || !validColor(v.color))) return null;
			return {
				type: 'chroma_key',
				color: typeof v.color === 'string' ? v.color : 'green',
				similarity: held(v.similarity, 0.00001, 1, 0.15),
				blend: held(v.blend, 0, 1, 0.1)
			};
		default:
			return null;
	}
}

/** A name as it is kept: tidied (`tidyName`) and cut to `MAX_LOOK_NAME` characters. */
export function lookName(raw: string): string {
	return Array.from(tidyName(raw)).slice(0, MAX_LOOK_NAME).join('').trim();
}

const taken = (looks: readonly UserLook[], name: string, except?: string): string | null => {
	const lower = name.toLowerCase();
	const builtIn = COLOR_LOOKS.find((l) => l.label.toLowerCase() === lower);
	if (builtIn) return builtIn.label;
	return looks.find((l) => l.id !== except && l.name.toLowerCase() === lower)?.name ?? null;
};

/** What is stored, read look by look: one that cannot be read is left out, a second one of an id or a name is left out
 *  too (the first stays), and no more than `MAX_USER_LOOKS` are kept. A value of a newer version is read the same way:
 *  what this build knows of it is what it shows. */
export function parseUserLooks(raw: unknown): UserLook[] {
	const list = isObj(raw) && Array.isArray(raw.looks) ? raw.looks : [];
	const out: UserLook[] = [];
	for (const item of list) {
		if (out.length >= MAX_USER_LOOKS) break;
		if (!isObj(item) || typeof item.id !== 'string' || !/^l-[a-z0-9]{1,16}$/.test(item.id)) continue;
		const name = typeof item.name === 'string' ? lookName(item.name) : '';
		if (name === '' || out.some((l) => l.id === item.id) || taken(out, name)) continue;
		const effects = Array.isArray(item.effects)
			? item.effects
					.map(readEffect)
					.filter((e): e is VideoEffect => e !== null)
					.slice(0, MAX_LOOK_EFFECTS)
			: [];
		out.push({ id: item.id, name, look: { color: readColor(item.color), grade: readGrade(item.grade), effects } });
	}
	return out;
}

/** What is written: the version and each look as plain values. */
export function serializeUserLooks(looks: readonly UserLook[]): { version: number; looks: unknown[] } {
	return {
		version: USER_LOOKS_VERSION,
		looks: looks.map((l) => ({
			id: l.id,
			name: l.name,
			color: { ...l.look.color },
			grade: normalizeGrade(l.look.grade),
			effects: copyChain(l.look.effects)
		}))
	};
}

export type NameCheck = { ok: true; name: string } | { ok: false; reason: string };

/** Whether `raw` can name a look (`except`: the look being renamed): something once tidied, within the length, and not the
 *  name of a built-in look or of another of the user's. */
export function checkLookName(looks: readonly UserLook[], raw: string, except?: string): NameCheck {
	const name = tidyName(raw);
	if (name === '') return { ok: false, reason: 'Give the look a name' };
	if (Array.from(name).length > MAX_LOOK_NAME) return { ok: false, reason: `A look's name is at most ${MAX_LOOK_NAME} characters` };
	const clash = taken(looks, name, except);
	if (clash) return { ok: false, reason: `There is already a look called ${clash}` };
	return { ok: true, name };
}

/** A name to give a new look: `Look 1`, `Look 2`, … the first that is free. */
export function suggestLookName(looks: readonly UserLook[]): string {
	for (let n = 1; ; n++) if (checkLookName(looks, `Look ${n}`).ok) return `Look ${n}`;
}

/** An id no look of `looks` has. `random` is `Math.random`. */
export function newLookId(looks: readonly UserLook[], random: () => number = Math.random): string {
	for (;;) {
		const id = `l-${Math.floor(random() * 36 ** 8)
			.toString(36)
			.padStart(8, '0')}`;
		if (!looks.some((l) => l.id === id)) return id;
	}
}

/** Why `look` cannot be kept as another one, or null when it can: the room, and a look kept already. */
export function saveBlocked(looks: readonly UserLook[], look: Look): string | null {
	if (looks.length >= MAX_USER_LOOKS) return `You can keep ${MAX_USER_LOOKS} looks — delete one to save another`;
	if (look.effects.length > MAX_LOOK_EFFECTS) return `A look keeps at most ${MAX_LOOK_EFFECTS} effects, and this clip has ${look.effects.length}`;
	const same = looks.find((l) => sameLook(l.look, look));
	return same ? `That look is saved already, as ${same.name}` : null;
}

/** `looks` with `look` kept last under `id` and `name` (the caller checked both, `saveBlocked` and `checkLookName`). */
export function addUserLook(looks: readonly UserLook[], id: string, name: string, look: Look): UserLook[] {
	return [...looks, { id, name: lookName(name), look: { color: { ...look.color }, grade: normalizeGrade(look.grade), effects: copyChain(look.effects) } }];
}

/** `looks` with the one called `id` named `name` (checked). */
export function renameUserLook(looks: readonly UserLook[], id: string, name: string): UserLook[] {
	return looks.map((l) => (l.id === id ? { ...l, name: lookName(name) } : l));
}

/** `looks` without the one called `id`. */
export function removeUserLook(looks: readonly UserLook[], id: string): UserLook[] {
	return looks.filter((l) => l.id !== id);
}

/** `looks` with `look` put back at `index` (an Undo of a delete), unless one of its id or name is there by now. */
export function restoreUserLook(looks: readonly UserLook[], look: UserLook, index: number): UserLook[] {
	if (looks.some((l) => l.id === look.id) || taken(looks, look.name) || looks.length >= MAX_USER_LOOKS) return [...looks];
	const at = Math.max(0, Math.min(index, looks.length));
	return [...looks.slice(0, at), look, ...looks.slice(at)];
}

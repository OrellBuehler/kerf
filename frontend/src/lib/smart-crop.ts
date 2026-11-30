/**
 * Smart crop, the shape half.
 *
 * `kerf_core::model` decides the real thing in the app: it samples where a
 * shot's content sits and picks the crop window that keeps it. Only the
 * *shape* arithmetic — does this footage have to be cropped at all, for the
 * shape its stretch lands on, and how much of which axis survives — is
 * mirrored here: the Inspector asks it whether *Smart crop* has anything to do
 * (the core refuses a clip that already lands on the frame), and the browser
 * harness, which has no decoder to sample with, always lands on the centre
 * window. One decision, made in Rust (`FramingStretch`, `needs_crop`), pinned
 * by `smart-crop.test.ts`.
 */

import { heldStretch, stretchMoves, transformAnimated, zoomAnimated } from './channels';
import { isIdentity } from './layer-geometry';
import { heldScale } from './mask-handles';
import { DEFAULT_TRANSFORM, type Clip, type Fit } from './types';

/** Aspects within this relative tolerance are the same shape. Mirrors `model.rs`. */
export const ASPECT_TOLERANCE = 0.01;

export interface CropFrame {
	left: number;
	right: number;
	top: number;
	bottom: number;
	/** How far the window sits from a plain centre crop (0 = dead centre). */
	offset: number;
}

/** Whether footage of this shape loses part of itself filling `targetAspect`. */
export function needsCrop(sourceWidth: number, sourceHeight: number, targetAspect: number): boolean {
	const source = sourceWidth / Math.max(sourceHeight, 1);
	if (!isFinite(source) || source <= 0 || !isFinite(targetAspect) || targetAspect <= 0) return false;
	return Math.abs((source - targetAspect) / targetAspect) > ASPECT_TOLERANCE;
}

/**
 * The centred crop for `targetAspect` — what a `Cover` fit does on its own,
 * and what the harness proposes in place of a sampled window. `null` when the
 * footage is already that shape.
 */
export function centeredCrop(sourceWidth: number, sourceHeight: number, targetAspect: number): CropFrame | null {
	if (!needsCrop(sourceWidth, sourceHeight, targetAspect)) return null;
	const source = sourceWidth / Math.max(sourceHeight, 1);
	const horizontal = source > targetAspect;
	const keep = Math.min(1, Math.max(0.01, horizontal ? targetAspect / source : source / targetAspect));
	const edge = (1 - keep) / 2;
	return horizontal
		? { left: edge, right: edge, top: 0, bottom: 0, offset: 0 }
		: { left: 0, right: 0, top: edge, bottom: edge, offset: 0 };
}

/**
 * The crop to frame a clip with for a frame of `aspect` delivered with `fit`, given the stretch it holds
 * (`[scale_x, scale_y]`, `[1, 1]` for none and for one that moves), and the middle part of that crop the
 * frame shows (`[width, height]` fractions). Mirrors `FramingStretch::frame`: the chain fits the crop and then
 * stretches it, so a crop takes back only what the fit leaves room for — under `cover` a squash (a crop that
 * much longer on that axis; a factor over 1 hangs over the edge whatever the crop), under `contain` a factor
 * over 1 (a crop that much shorter; a squash leaves bars). The part both axes share is a zoom, left alone.
 * `coverCutFirst`: the clip's chain cuts a cover to the frame before stretching it (a mask, a vignette, a
 * moving zoom), so the frame's own shape is framed for. With no stretch: `aspect` and all of it.
 */
export function frameStretch(
	aspect: number,
	fit: Fit,
	stretch: [number, number],
	coverCutFirst = false
): { aspect: number; seen: [number, number] } {
	const [sx, sy] = stretch;
	const sane = (v: number) => isFinite(v) && v > 0;
	if ((sx === 1 && sy === 1) || !sane(sx) || !sane(sy) || !sane(aspect)) return { aspect, seen: [1, 1] };
	let crop = (aspect * Math.max(sy, 1)) / Math.max(sx, 1);
	if (fit === 'cover') crop = coverCutFirst ? aspect : (aspect * Math.min(sy, 1)) / Math.min(sx, 1);
	const [wide, tall] = [crop / aspect, aspect / crop];
	const fitted = fit === 'cover' ? [Math.max(wide, 1), Math.max(tall, 1)] : [Math.min(wide, 1), Math.min(tall, 1)];
	const seen = (f: number, s: number) => (f * s > 1 + 1e-9 ? 1 / (f * s) : 1);
	return { aspect: crop, seen: [seen(fitted[0], sx), seen(fitted[1], sy)] };
}

/** What framing a clip has to know of its stretch (`FramingStretch`): the stretch it holds still at (`[1, 1]` for none
 *  and for one that moves), and whether its chain cuts a cover fit to the frame before stretching. */
export interface FramingStretch {
	stretch: [number, number];
	coverCutFirst: boolean;
}

/** `FramingStretch::NONE`: every framing is the one made before the stretch existed. */
export const NO_FRAMING_STRETCH: FramingStretch = { stretch: [1, 1], coverCutFirst: false };

/** `FramingStretch::of`: none for a clip with no stretch, keys at 1 or a stretch that moves (`Clip::held_stretch`);
 *  else the stretch it holds and whether `Clip::fit_order(Fit::Cover, true)` is `Fitted` for it (`coverCutFirst`). */
export function framingStretchOf(clip: Clip): FramingStretch {
	const held = heldStretch(clip);
	if (!held || (held[0] === 1 && held[1] === 1)) return NO_FRAMING_STRETCH;
	return { stretch: held, coverCutFirst: coverCutFirst(clip) };
}

/** `clip.fit_order(Fit::Cover, true) == FitOrder::Fitted`, for a clip that holds a stretch off 1 (all
 *  `FramingStretch::of` asks it of): the plain fit, a moving zoom or stretch, a zoom that is not a number, or a mask or
 *  a vignette on an overflowing cover. Anything else is `Uncropped`: with the stretch held off 1, `fit_order`'s
 *  `reveals` holds whatever the zoom and the pan, so the pan extent never decides here. */
function coverCutFirst(clip: Clip): boolean {
	if ((isIdentity({ ...DEFAULT_TRANSFORM, ...(clip.transform ?? {}) }) && !transformAnimated(clip)) || zoomAnimated(clip) || stretchMoves(clip)) {
		return true;
	}
	const scale = heldScale(clip);
	if (scale === null || !(Number.isFinite(scale) && scale > 0)) return true;
	return !!clip.mask || (clip.effects ?? []).some((e) => e.type === 'vignette');
}

/** The aspect a crop of `clip` is framed for, for a frame of `aspect` delivered with `fit`
 *  (`FramingStretch::of(clip).frame(aspect, fit).0`): `aspect` itself for a clip with no held stretch. What
 *  `Project::smart_crop_inputs` asks `needs_crop` of, so *Smart crop* is offered exactly when the core has a window to
 *  choose. */
export function framedAspect(clip: Clip, aspect: number, fit: Fit): number {
	const { stretch, coverCutFirst } = framingStretchOf(clip);
	return frameStretch(aspect, fit, stretch, coverCutFirst).aspect;
}

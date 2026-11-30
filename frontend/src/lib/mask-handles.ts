/* The Preview's mask handles — pure. A clip's mask is a shape in fractions of the picture its chain hands the mask's
 * `geq` (`video_chain.rs`, `still_graph.rs`): after the crop, the fit and the clip's own zoom, before the rotation. So
 * the frame the fractions are of is the picture box the transform handles draw (`pictureBox`, turned with the picture),
 * except for a letterboxed layer with an unanimated identity transform, whose picture is padded to the whole canvas
 * before the mask is cut (the layer, `maskFrame`). A moved, scaled, cropped or turned clip carries its mask with it.
 *
 * Where the export and the paused preview cut a mask on different pictures, or the page cannot work out the one the
 * export uses, no handle is drawn (`maskRefusal`): a handle must never write fractions of a box the export does not use.
 *
 * Gestures work in those fractions and answer the mask numbers they change; snapping, the Shift constraints and the
 * write (a key at the playhead for a keyed number, the static mask otherwise, `maskWrite`) are here, the pointer plumbing
 * is `MaskHandles.svelte`'s. */

import { baseAt, isKeyed, isStretched, propertyKeys, transformAnimated, upsertKey, zoomAnimated, MAX_MASK_SIZE, MIN_MASK_SIZE } from './channels';
import { resolveLayer, YUV420, type LayerGeometry } from './layer-geometry';
import { nearestSnap, pictureBox, toLocal, type Box, type Canvas } from './transform-handles';
import { DEFAULT_MASK, DEFAULT_TRANSFORM, type Clip, type Mask, type Property, type PropertyTrack } from './types';

/** The mask numbers a gesture can move, and the property each is keyed as. */
export type MaskNumber = 'x' | 'y' | 'width' | 'height' | 'feather';
export const MASK_NUMBERS: readonly MaskNumber[] = ['x', 'y', 'width', 'height', 'feather'];
export const MASK_PROPERTY: Record<MaskNumber, Property> = {
	x: 'mask_x',
	y: 'mask_y',
	width: 'mask_width',
	height: 'mask_height',
	feather: 'mask_feather'
};

/** The frame a mask's fractions are of, on the canvas: the picture as the mask filter gets it. A letterboxed identity
 *  layer is padded to the whole canvas first (`letterbox_pad` before the `geq`), so its frame is the layer; any other
 *  is the picture, turned with it. (A letterboxed layer whose transform is animated is padded by no renderer, only by
 *  the page's own geometry, `resolveLayer(.., STILL)`: `maskRefusal` keeps the handles off it.) */
export function maskFrame(g: LayerGeometry): Box {
	if (g.matte) return { cx: g.origin[0] + g.layer[0] / 2, cy: g.origin[1] + g.layer[1] / 2, w: g.layer[0], h: g.layer[1], angle: 0 };
	return pictureBox(g);
}

/** `cover_overflows`: whether the cover of `src` (cropped as `tf` crops it) hangs over a `frame` by two pixels or more.
 *  The crop alone counts (every other number neutral, the stretch's too). A picture whose size or crop cannot be read
 *  answers `true`, the cautious answer, as the engine's does. */
export function coverOverflows(src: [number, number] | null, frame: [number, number], tf: Clip['transform']): boolean {
	if (!src) return true;
	const crop = { ...DEFAULT_TRANSFORM, ...tf, scale: 1, scale_x: 1, scale_y: 1, pos_x: 0, pos_y: 0, rotation: 0, opacity: 1 };
	const got = resolveLayer(src, frame, 'cover', crop, YUV420);
	if ('err' in got) return true;
	const [fw, fh] = got.ok.stages[0].scaled;
	return fw >= frame[0] + 2 || fh >= frame[1] + 2;
}

/** `Clip::held_scale`: the zoom of a clip whose zoom does not move (a keyed one that holds is its first value), else null. */
export function heldScale(clip: Clip): number | null {
	if (zoomAnimated(clip)) return null;
	return isKeyed(clip, 'scale') ? baseAt(clip, 'scale', 0) : (clip.transform?.scale ?? 1);
}

/** Why the handles cannot be drawn on this clip's mask, or `null` when they can (then edited in the Inspector):
 *  - a stretched picture (`isStretched`): a stretch that holds still is drawn before the mask is cut, so the frame is the
 *    stretched picture; one that moves after it, stretching the mask with the picture (`video_chain.rs`, `still_graph.rs`).
 *    Either way the frame is a stretched box, which `layer-geometry.ts` (a port of `layer_geometry.rs`, which has no
 *    stretch) does not place. Being first, it also keeps the zoom rule below away from the two rules `Clip::fit_order`
 *    has for a stretch (a moving one is `Fitted`, a held one reveals as a zoom);
 *  - a letterboxed layer (`g.matte`, the pose at the playhead the identity) whose transform is animated
 *    (`Clip::is_animated`: a number of the transform keyed or moved by a behaviour): the export never pads a clip whose
 *    transform is animated (`geom_identity = t.is_identity() && !anim`, `video_chain.rs`) and cuts its mask on the
 *    fitted picture, and so do the scrubbed still and the plan's still mode (`still_graph.rs`, `Keyed::SAMPLED`). Only
 *    the page's own geometry (`resolveLayer(.., STILL)`) still pads a pose that samples to the identity, so a handle
 *    would sit on a padded frame the mask is not cut on;
 *  - a Fill & crop picture of the frame's own shape held zoomed in, cut to a window around the overlay's reach before
 *    the mask is laid over it (`FitOrder::Uncropped`, `bound_crop`), a window the page does not work out. */
export function maskRefusal(clip: Clip, src: [number, number] | null, canvas: Canvas, g?: Pick<LayerGeometry, 'matte'>): string | null {
	if (isStretched(clip)) return MASK_REFUSED_STRETCHED;
	if (g?.matte && transformAnimated(clip)) return MASK_REFUSED_ANIMATED;
	if (canvas.fit !== 'cover') return null;
	const held = heldScale(clip);
	if (held === null || !(held > 1 + 1e-9)) return null;
	if (coverOverflows(src, [canvas.width, canvas.height], clip.transform)) return null;
	return MASK_REFUSED_ZOOMED;
}

export const MASK_REFUSED_ANIMATED =
	'This clip does not fill the frame and its transform is animated, so its mask is cut on the picture alone, which the Preview does not place for it yet: set the mask in the Inspector.';
export const MASK_REFUSED_STRETCHED =
	"This clip is stretched (Scale X / Scale Y), and its mask is cut on a stretched picture the Preview does not place yet: set the mask in the Inspector. The stretch itself is keyed in the Keyframes panel; Reset stretch in the Inspector's Transform section clears it, and the handles come back.";
export const MASK_REFUSED_ZOOMED =
	'This clip is zoomed in under Fill & crop, where its mask is cut on a window the Preview does not place: set the mask in the Inspector.';

/** A canvas point as fractions of the frame (`0..1` across and down the picture, before it was turned). */
export function toFraction(frame: Box, x: number, y: number): [number, number] {
	const [lx, ly] = toLocal(frame, x, y);
	return [frame.w > 0 ? lx / frame.w + 0.5 : 0.5, frame.h > 0 ? ly / frame.h + 0.5 : 0.5];
}

/** The mask's own box on the canvas: its centre, full width and height in canvas px, turned with the frame. */
export function maskBox(frame: Box, m: Pick<Mask, 'x' | 'y' | 'width' | 'height'>): Box {
	const lx = (m.x - 0.5) * frame.w;
	const ly = (m.y - 0.5) * frame.h;
	const c = Math.cos(frame.angle);
	const s = Math.sin(frame.angle);
	return { cx: frame.cx + lx * c - ly * s, cy: frame.cy + lx * s + ly * c, w: m.width * frame.w, h: m.height * frame.h, angle: frame.angle };
}

/** How far a point (fractions of the frame) is from the mask's centre in the mask's own measure: 1 on the edge, as the
 *  `geq` measures it (`max` of the two axes for a rectangle, `hypot` for an ellipse). */
export function shapeDistance(m: Pick<Mask, 'shape' | 'x' | 'y' | 'width' | 'height'>, u: number, v: number): number {
	const nx = (u - m.x) / Math.max(m.width / 2, 1e-9);
	const ny = (v - m.y) / Math.max(m.height / 2, 1e-9);
	return m.shape === 'ellipse' ? Math.hypot(nx, ny) : Math.max(Math.abs(nx), Math.abs(ny));
}

/** Where the feather knob is measured (fractions of the frame): on the mask's vertical axis, on the inner edge of the
 *  feather — where the mask is fully kept, `1 - feather` of the half-height up from the centre, which is that edge for a
 *  rectangle and an ellipse alike. The page draws the knob a few pixels to the right of that point
 *  (`FEATHER_KNOB_OFFSET`), so it is clear of the top edge handle at no feather and of the centre puck at full feather. */
export function featherKnob(m: Pick<Mask, 'shape' | 'x' | 'y' | 'width' | 'height' | 'feather'>): [number, number] {
	return [m.x, m.y - ((1 - m.feather) * m.height) / 2];
}

/** How far (CSS px) right of its point the feather knob is drawn, along the mask's own horizontal. */
export const FEATHER_KNOB_OFFSET = 16;

/** Under this half-width on screen (CSS px) the knob at `FEATHER_KNOB_OFFSET` would sit on the right edge handle (both are
 *  10 px): it is drawn past the right edge instead. */
export const KNOB_CLEAR_HALF_WIDTH = 28;

/** How far (CSS px) right of the mask's vertical axis the feather knob is drawn on a mask `halfWidthPx` wide on each side:
 *  beside the axis, clear of the top edge handle and the centre puck; on a narrow mask past its right edge, clear of the
 *  edge handle too. */
export function featherKnobOffset(halfWidthPx: number): number {
	return halfWidthPx < KNOB_CLEAR_HALF_WIDTH ? Math.max(halfWidthPx, 0) + 14 : FEATHER_KNOB_OFFSET;
}

// ---- gestures ----------------------------------------------------------------------

/** A line the mask snapped to, in fractions of the frame. */
export interface MaskGuide {
	axis: 'x' | 'y';
	at: number;
}

/** Snapping in fractions of the frame: `threshold` is how near counts, across and down. */
export interface MaskSnap {
	on: boolean;
	threshold: [number, number];
}

export interface MaskMoved {
	patch: Partial<Mask>;
	guides: MaskGuide[];
}

/** What the mask snaps to: the picture's edges and centre lines. */
export const MASK_TARGETS: readonly number[] = [0, 0.5, 1];

/** The decimals a gesture writes a mask number to (the transform handles' four). */
const round = (v: number) => Math.round(v * 10000) / 10000 + 0;
const unit = (v: number) => Math.min(Math.max(v, 0), 1);
const side = (v: number) => Math.min(Math.max(v, MIN_MASK_SIZE), MAX_MASK_SIZE);

/** Drag the mask by `(du, dv)` fractions of the frame. Shift (`axis`) keeps it on the axis it moved most along; snapping
 *  brings its centre or an edge onto the picture's edges or centre lines. The centre stays on the picture (the engine
 *  holds it there, `Mask::normalized`). */
export function moveMask(start: Mask, du: number, dv: number, snap: MaskSnap, axis = false): MaskMoved {
	if (axis) {
		if (Math.abs(du) >= Math.abs(dv)) dv = 0;
		else du = 0;
	}
	const guides: MaskGuide[] = [];
	let x = start.x + du;
	let y = start.y + dv;
	if (snap.on) {
		const hx = start.width / 2;
		const hy = start.height / 2;
		const sx = axis && du === 0 ? null : nearestSnap([x - hx, x, x + hx], MASK_TARGETS, snap.threshold[0]);
		const sy = axis && dv === 0 ? null : nearestSnap([y - hy, y, y + hy], MASK_TARGETS, snap.threshold[1]);
		if (sx) {
			x += sx.shift;
			guides.push({ axis: 'x', at: sx.at });
		}
		if (sy) {
			y += sy.shift;
			guides.push({ axis: 'y', at: sy.at });
		}
	}
	return { patch: { x: round(unit(x)), y: round(unit(y)) }, guides };
}

export type MaskEdge = 'left' | 'right' | 'top' | 'bottom';

/** Drag an edge of the mask to the pointer (`at`, fractions of the frame): the opposite edge stays where it is, or with
 *  Shift (`symmetric`) the centre does and both edges move. The edge snaps to the picture's edges and centre lines; a
 *  side never goes under the engine's smallest nor over its largest, and the centre stays on the picture. */
export function edgeMask(start: Mask, edge: MaskEdge, at: [number, number], snap: MaskSnap, symmetric = false): MaskMoved {
	const across = edge === 'left' || edge === 'right';
	const c = across ? start.x : start.y;
	const size = across ? start.width : start.height;
	const sign = edge === 'right' || edge === 'bottom' ? 1 : -1;
	let p = across ? at[0] : at[1];
	const guides: MaskGuide[] = [];
	if (snap.on) {
		const s = nearestSnap([p], MASK_TARGETS, snap.threshold[across ? 0 : 1]);
		if (s) {
			p += s.shift;
			guides.push({ axis: across ? 'x' : 'y', at: s.at });
		}
	}
	let nextSize: number;
	let nextCentre: number;
	if (symmetric) {
		nextSize = side(2 * Math.max(sign * (p - c), 0));
		nextCentre = c;
	} else {
		const fixed = c - (sign * size) / 2;
		nextSize = side(sign * (p - fixed));
		nextCentre = unit(fixed + (sign * nextSize) / 2);
	}
	const patch: Partial<Mask> = across ? { width: round(nextSize), x: round(nextCentre) } : { height: round(nextSize), y: round(nextCentre) };
	return { patch, guides };
}

/** Drag the feather knob along its axis (the mask's vertical): the feather is how far in from the edge the pointer is,
 *  as a share of the half-height, measured from where the press began (`from`) so a press a little off the knob does not
 *  jump it. Down towards the centre softens, up towards the edge hardens; across does nothing. Snaps to a hard edge (0). */
export function featherMask(start: Mask, from: [number, number], at: [number, number], snap: MaskSnap): MaskMoved {
	const half = Math.max(start.height / 2, 1e-9);
	const along = (p: [number, number]) => Math.abs(p[1] - start.y) / half;
	const offset = 1 - start.feather - along(from);
	let feather = unit(1 - (along(at) + offset));
	if (snap.on && feather <= snap.threshold[1] / half) feather = 0;
	return { patch: { feather: round(feather) }, guides: [] };
}

// ---- the write -------------------------------------------------------------------------------------

/** What a gesture writes: the static mask (`set_mask`) for the numbers that are not keyed, a key at the playhead
 *  (`set_property_tracks`) for those that are. Both, when a gesture moved one of each: the page writes the pair as one
 *  revision (`apply_edits`). */
export interface MaskWrite {
	mask: Mask | null;
	tracks: PropertyTrack[];
	/** The unkeyed numbers that changed: what a drag frame draws (`maskDraft`), a keyed one not being drafted. */
	statics: Partial<Mask>;
}

/** Only what the gesture changed, against the mask it started from rounded as the gesture writes it: a number left
 *  alone is not written (no key for it) and a gesture that changes nothing writes nothing (`null`). `time` is the
 *  clip-local playhead a key goes at (`keyTime`); the static mask is built on the clip's own, never on the sampled one,
 *  so a keyed number's static value is left as it was. */
export function maskWrite(clip: Clip, start: Mask, patch: Partial<Mask>, time: number): MaskWrite | null {
	const statics: Partial<Mask> = {};
	const tracks: PropertyTrack[] = [];
	for (const k of MASK_NUMBERS) {
		const v = patch[k];
		if (v === undefined || v === round(start[k])) continue;
		const prop = MASK_PROPERTY[k];
		if (isKeyed(clip, prop)) tracks.push({ prop, keys: upsertKey(propertyKeys(clip, prop), { time, value: v }) });
		else statics[k] = v;
	}
	const mask = Object.keys(statics).length > 0 ? { ...DEFAULT_MASK, ...(clip.mask ?? {}), ...statics } : null;
	return mask || tracks.length > 0 ? { mask, tracks, statics } : null;
}

/** One gesture's bookkeeping, apart from the pointer: the patch the handle answers, what it would write, and the draft it
 *  keeps in the Preview's slot (`draft` is handed the unkeyed numbers that moved, or `null` to clear it). However it ends —
 *  released, abandoned (Escape, a lost pointer, a blur, the clip gone) or the Preview unmounted mid-drag — it ends once,
 *  and an ended gesture neither drafts nor writes. */
export class MaskGesture {
	patch: Partial<Mask> = {};
	moved = false;
	#ended = false;
	constructor(
		readonly clip: Clip,
		readonly start: Mask,
		/** Clip-local seconds a key is written at (`keyTime`). */
		readonly time: number,
		private readonly draft: (statics: Partial<Mask> | null) => void
	) {}

	get ended(): boolean {
		return this.#ended;
	}

	/** What the gesture would write now (`maskWrite`), or `null`. */
	planned(): MaskWrite | null {
		return this.moved ? maskWrite(this.clip, this.start, this.patch, this.time) : null;
	}

	/** The pointer moved: the patch the handle answers, drafted for the GPU preview unless a keyed number moved (its key,
	 *  not the static mask, is what is drawn, and a draft does not draw keys). */
	update(patch: Partial<Mask>): void {
		if (this.#ended) return;
		this.patch = patch;
		this.moved = true;
		const w = this.planned();
		this.draft(w && w.tracks.length === 0 ? w.statics : null);
	}

	/** The button was released: what to write, once (`null`: nothing). The draft is the caller's to clear when the write
	 *  has landed, so the picture does not step back first. */
	release(): MaskWrite | null {
		if (this.#ended) return null;
		this.#ended = true;
		return this.planned();
	}

	/** Given up: nothing written, the draft cleared. */
	abandon(): void {
		if (this.#ended) return;
		this.#ended = true;
		this.draft(null);
	}
}

export type MaskHandle = 'move' | MaskEdge | 'feather';

/** What the pointer says while a gesture is held. */
export function maskReadout(handle: MaskHandle, m: Mask): string {
	const pct = (v: number) => `${Math.round(v * 1000) / 10}%`;
	switch (handle) {
		case 'move':
			return `mask x ${pct(m.x)} · y ${pct(m.y)}`;
		case 'left':
		case 'right':
			return `mask width ${pct(m.width)}`;
		case 'top':
		case 'bottom':
			return `mask height ${pct(m.height)}`;
		case 'feather':
			return `feather ${pct(m.feather)}`;
	}
}

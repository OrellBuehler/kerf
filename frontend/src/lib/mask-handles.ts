/* The Preview's mask handles — pure. A clip's mask is a shape in fractions of the picture its chain hands the mask's
 * `geq` (`video_chain.rs`, `still_graph.rs`): after the crop, the fit and the clip's own zoom, before the rotation. So
 * the frame the fractions are of is the picture box of the still's placement (`pictureBox` of `maskGeometry`, turned with the
 * picture: the transform handles' box, `Layer.box`, except for an unstretched clip in its `Folded` order, where theirs is
 * fit-then-zoom), except for a letterboxed layer with an unanimated identity transform, whose picture is padded to the
 * whole canvas before the mask is cut (the layer, `maskFrame`). A moved, scaled, cropped or turned clip carries its mask with it.
 * A stretch is the picture's own: one that holds still is cut on (the `scale` comes before the `geq`), so the frame is the
 * stretched picture; one that moves is drawn after it, the masked picture stretched about its frame's centre, so the
 * fractions land on that picture as drawn (`LayerGeometry::mask_box`).
 *
 * The frame is placed as the scrubbed still places the clip (`maskGeometry`, `stillPlacementOf`): the pose at the playhead,
 * the clip's fit order, a moving stretch's frame and, for a clip whose transform is animated, `Keyed::SAMPLED` — never
 * padded to the frame, whatever the pose samples to, so a letterboxed clip that is keyed sits on its fitted picture even at a
 * moment its pose is the identity, where an unanimated one is the padded layer.
 *
 * Where the export and the paused preview cut a mask on different pictures, or the page cannot work out the one the
 * export uses, no handle is drawn (`maskRefusal`): a handle must never write fractions of a box the export does not use.
 *
 * Gestures work in those fractions and answer the mask numbers they change; snapping, the Shift constraints and the
 * write (a key at the playhead for a keyed number, the static mask otherwise, `maskWrite`) are here, the pointer plumbing
 * is `MaskHandles.svelte`'s. */

import { coverOverflows, heldScale, stillPlacementOf } from './clip-placement';
import { isKeyed, propertyKeys, stretchMoves, upsertKey, MAX_MASK_SIZE, MIN_MASK_SIZE } from './channels';
import type { LayerGeometry } from './layer-geometry';
import { geometryOf, nearestSnap, pictureBox, toLocal, type Box, type Canvas, type Layer } from './transform-handles';
import { DEFAULT_MASK, type Clip, type Mask, type Property, type PropertyTrack } from './types';

export { coverOverflows, heldScale };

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

/** The geometry a clip's mask is cut on, at the playhead: the picture placed as the scrubbed still places it
 *  (`stillPlacementOf`: the pose with the behaviours on top, `Keyed::SAMPLED` for an animated clip, the clip's fit order, a
 *  moving stretch's frame), which is the planner's own placement of the layer. Null only where nothing is drawn (an empty crop).
 *  Apart from the transform handles' box (`Layer.geometry`), which keeps an unstretched clip's fit-then-zoom. */
export function maskGeometry(layer: Pick<Layer, 'clip' | 'src' | 'grid' | 'pose'>, canvas: Canvas): LayerGeometry | null {
	return geometryOf(layer.src, layer.grid, canvas, layer.pose, stillPlacementOf(layer.clip, layer.src, canvas));
}

/** The frame a mask's fractions are of, on the canvas: the picture as the mask filter gets it. A letterboxed identity
 *  layer is padded to the whole canvas first (`letterbox_pad` before the `geq`), so its frame is the layer; any other
 *  is the picture, turned with it. (A clip whose transform is animated is never padded, in the export or the still:
 *  `Keyed::SAMPLED` has no matte, so its frame is its fitted picture even where its pose is the identity.) */
export function maskFrame(g: LayerGeometry): Box {
	if (g.matte) return { cx: g.origin[0] + g.layer[0] / 2, cy: g.origin[1] + g.layer[1] / 2, w: g.layer[0], h: g.layer[1], angle: 0 };
	const b = pictureBox(g);
	if (!g.stretch) return b;
	// A moving stretch: the whole picture the mask was cut on, times the factor. `pad` covers an odd last column (and
	// row, as its buffers fall) after the mask, which the drawn box leaves out: the frame reaches that pixel past it.
	const [fx, fy] = g.stretch.factor;
	const dx = ((g.picture[0] % 2) * fx) / 2;
	const dy = ((g.picture[1] % 2) * fy) / 2;
	const c = Math.cos(b.angle);
	const s = Math.sin(b.angle);
	return { cx: b.cx + dx * c - dy * s, cy: b.cy + dx * s + dy * c, w: g.picture[0] * fx, h: g.picture[1] * fy, angle: b.angle };
}

/** Why the handles cannot be drawn on this clip's mask, or `null` when they can (then edited in the Inspector): a Fill & crop
 *  picture of the frame's own shape held zoomed in, cut to a window around the overlay's reach before the mask is laid over
 *  it (`FitOrder::Uncropped`, `bound_crop`), a window the page does not work out. That is `fit_order`'s `Uncropped` for a clip
 *  with a mask, exactly (a bun test holds the two together over the planner's corpus); every other order the geometry places.
 *
 *  (A letterboxed clip whose transform is animated used to be refused here: no renderer pads it, the export's
 *  `geom_identity = t.is_identity() && !anim` and the still's `Keyed::SAMPLED` leave it bare, and the page's geometry alone
 *  padded a pose that samples to the identity. `maskGeometry` places it as the still does now.) */
export function maskRefusal(clip: Clip, src: [number, number] | null, canvas: Canvas): string | null {
	// (A stretch that moves is `Fitted` whatever its zoom: cut on the frame-shaped picture, never on the window. A held one
	// reveals as a zoom does, which under a mask is `Uncropped` exactly where the rule below says.)
	if (canvas.fit !== 'cover' || stretchMoves(clip)) return null;
	const held = heldScale(clip);
	if (held === null || !(held > 1 + 1e-9)) return null;
	if (coverOverflows(src, [canvas.width, canvas.height], clip.transform)) return null;
	return MASK_REFUSED_ZOOMED;
}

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

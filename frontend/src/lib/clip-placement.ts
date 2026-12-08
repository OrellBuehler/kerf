/* What the Preview has to know of a clip to place its picture as the scrubbed still does, beyond the pose at the
 * playhead: whether the clip is keyed (`Keyed::SAMPLED`: a clip whose transform is animated is never padded to the
 * frame, whatever its pose samples to), the order its chain fits and zooms in (`Clip::fit_order`) and, for a stretch that
 * moves, the frame the stretch is drawn on (`engine::cli::stretch_frame`, the clip on its own). Faithful ports of
 * kerf-core: the frame is replayed over the corpus kerf-core writes (`stretch_frames` in
 * `fixtures/layer-geometry-corpus.json`, `layer-geometry.test.ts`), the order's clauses are pinned against the Rust
 * (`clip-placement.test.ts`), and `stillPlacementOf` over the clips the planner places (`fixtures/sampled-placement-corpus.json`,
 * `sampled-placement.test.ts`: its pose, keyed numbers, order and the boxes of the geometry they make).
 *
 * Two placements. `stillPlacementOf` is the still's own, whatever the clip: it is what a mask is cut on (`maskGeometry`).
 * `placementOf` is what the transform handles' box is drawn from, and keeps the box it always had (fit then zoom) for a
 * clip that is not stretched, which the plan's render and the corpus's earlier cases are held to; it is the still's for a
 * stretched one, and for an animated one it takes from the still only that the clip is never padded to the frame. */

import { liveBehaviors, sanitized, isNeutral } from './behaviors';
import {
	baseAt,
	clampProperty,
	heldStretch,
	isDriven,
	isKeyed,
	isStretched,
	propertyCurve,
	propertyKeys,
	rotationTurns,
	staticValue,
	stretchMoves,
	transformAnimated,
	zoomAnimated
} from './channels';
import { isIdentity, magnification, resolveLayer, SAMPLED, STILL, YUV420, type FitOrder, type Keyed, type Placement, type StretchFrame } from './layer-geometry';
import { clipDuration, DEFAULT_TRANSFORM, type Clip, type Fit } from './types';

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

/** `Behavior::reach`: the farthest a (sanitized, live) behaviour moves a position from the pose over `horizon` seconds. */
function behaviorReach(b: ReturnType<typeof sanitized>, prop: 'pos_x' | 'pos_y', horizon: number): number {
	if (b.kind === 'drift') {
		const rad = (b.angle * Math.PI) / 180;
		const along = Math.abs(prop === 'pos_x' ? Math.cos(rad) : Math.sin(rad));
		return Math.abs(b.speed) * along * Math.max(Math.abs(b.phase), Math.abs(b.phase + Math.max(horizon, 0)));
	}
	return b.kind === 'shake' ? b.amount : 0;
}

/** `Clip::pan_extent_over`: the furthest the picture is moved from the centre over `horizon` seconds of its clock, in
 *  frame widths and heights: the static position or a keyed one's greatest value (the eased polyline), and the
 *  behaviours' reach on top. */
export function panExtentOver(clip: Clip, horizon: number): [number, number] {
	const reach = (prop: 'pos_x' | 'pos_y') =>
		(isKeyed(clip, prop) ? propertyCurve(clip, prop).reduce((m, p) => Math.max(m, Math.abs(p[1])), 0) : Math.abs(staticValue(clip, prop))) +
		(clip.behaviors ?? [])
			.map(sanitized)
			.filter((b) => !isNeutral(b))
			.reduce((sum, b) => sum + behaviorReach(b, prop, horizon), 0);
	return [reach('pos_x'), reach('pos_y')];
}

/** `Clip::fit_order`: the identity, a moving zoom or stretch and a zoom that is no number are fit then zoom; under Contain
 *  a zoom in is the fit's own (`folded`); under Cover a picture that has more to show than the frame and is zoomed,
 *  stretched (held) or moved, or any zoom in, is not cut to the frame (`uncropped`) — unless a mask or a vignette is laid
 *  over an overflowing cover. `overflows` is `coverOverflows` for the clip's picture and the frame. */
export function fitOrder(clip: Clip, fit: Fit, overflows: boolean): FitOrder {
	const tf = { ...DEFAULT_TRANSFORM, ...(clip.transform ?? {}) };
	if ((isIdentity(tf) && !transformAnimated(clip)) || zoomAnimated(clip) || stretchMoves(clip)) return 'fitted';
	const scale = heldScale(clip);
	if (scale === null || !(Number.isFinite(scale) && scale > 0)) return 'fitted';
	const zoomsIn = scale > 1 + 1e-9;
	if (fit !== 'cover') return zoomsIn ? 'folded' : 'fitted';
	const pictureRelative = !!clip.mask || (clip.effects ?? []).some((e) => e.type === 'vignette');
	if (overflows && pictureRelative) return 'fitted';
	const [px, py] = panExtentOver(clip, clipDuration(clip));
	const held = heldStretch(clip);
	const stretched = !!held && (held[0] !== 1 || held[1] !== 1);
	const reveals = overflows && (Math.abs(scale - 1) > 1e-9 || stretched || px > 1e-9 || py > 1e-9);
	return reveals || zoomsIn ? 'uncropped' : 'fitted';
}

/** `window_need`: the window, centred on the picture, that holds all a `frame`-sized canvas can show of it: half the
 *  frame plus the position's reach, turned with the picture, and `margin` px on every side. */
function windowNeed(frame: [number, number], pan: [number, number], turn: 'none' | 'keyed' | number, margin: number): [number, number] {
	const ax = frame[0] * (0.5 + pan[0]);
	const ay = frame[1] * (0.5 + pan[1]);
	let wx = ax;
	let wy = ay;
	if (turn === 'keyed') {
		wx = wy = Math.hypot(ax, ay);
	} else if (turn !== 'none') {
		const c = Math.abs(Math.cos(turn));
		const s = Math.abs(Math.sin(turn));
		wx = ax * c + ay * s;
		wy = ax * s + ay * c;
	}
	const need = (half: number) => {
		const v = 2 * half + 2 * margin - 1e-6;
		return Number.isFinite(v) ? Math.min(Math.max(Math.ceil(v), 2), 1e9) : 1e9;
	};
	return [need(wx), need(wy)];
}

/** The px kept round the window a moving stretch's frame is bounded by (`FRAME_MARGIN`). */
const FRAME_MARGIN = 4;

/** `stretch_frame`: what bounds the frame a moment of `clip`'s moving stretch is drawn on, for the clip on its own (no
 *  slide's or push's travel, no transition's tail: the still of a clip under one may draw a larger frame, which moves the
 *  overlay's rounding by up to two pixels where the frame hangs off the canvas or is turned). Each axis's greatest
 *  magnification is the zoom's greatest key (or its static value), each breath's most and the stretch's reach; the cap is
 *  what a `canvas` shows of the picture moved as far as it ever is and turned as it is. */
export function stretchFrameOf(clip: Clip, canvas: [number, number]): StretchFrame {
	const zoom = isKeyed(clip, 'scale')
		? propertyKeys(clip, 'scale').reduce((m, k) => Math.max(m, k.value), 2.2250738585072014e-308)
		: clampProperty('scale', clip.transform?.scale ?? 1);
	const breaths = liveBehaviors(clip.behaviors).flatMap((b) => (b.kind === 'breathe' ? [1 + b.amount] : []));
	const reach = (p: 'scale_x' | 'scale_y') => {
		const keys = propertyKeys(clip, p);
		return keys.length > 0 ? keys.reduce((m, k) => Math.max(m, k.value), -Infinity) : clampProperty(p, clip.transform?.[p] ?? 1);
	};
	const axis = (r: number) => magnification([zoom, ...breaths, r]);
	const start = clip.timeline_start;
	const pan = panExtentOver(clip, start + clipDuration(clip) - start);
	const turn = rotationTurns(clip)
		? 'keyed'
		: !isDriven(clip, 'rotation') && (clip.transform?.rotation ?? 0) !== 0
			? (clip.transform?.rotation ?? 0) * (Math.PI / 180)
			: 'none';
	return { most: [axis(reach('scale_x')), axis(reach('scale_y'))], cap: windowNeed(canvas, pan, turn, FRAME_MARGIN) };
}

/** The numbers a still gives a clip's layer as keyed (`RenderPlan::placement` in a still): none for a clip whose transform
 *  is not animated (`Clip::is_animated`), else `Keyed::SAMPLED`, every number sampled at the playhead and drawn as a static one
 *  and the clip never padded to the frame, with a keyed opacity kept keyed (the still runs the export's `geq` alpha). */
export function sampledKeys(clip: Clip): Keyed | null {
	return transformAnimated(clip) ? { ...SAMPLED, opacity: isKeyed(clip, 'opacity') } : null;
}

/** How the scrubbed still places `clip`'s picture beyond its pose, whatever the clip: its keyed numbers (`sampledKeys`), the
 *  order its chain fits and zooms in (`fitOrder`) and, when its stretch moves, the frame it is drawn on. The planner's and
 *  the still graph's own placement (`stretch_rendered.rs`' `geometry_at`), which a mask is cut on. (Not the sub-pixel
 *  `perspective` a moving zoom or position ends in: the geometry's integer box is the page's, as for the transform handles.) */
export function stillPlacementOf(clip: Clip, src: [number, number], canvas: { width: number; height: number; fit: Fit }): Placement {
	const frame: [number, number] = [canvas.width, canvas.height];
	return {
		...STILL,
		keyframed: sampledKeys(clip),
		order: fitOrder(clip, canvas.fit, coverOverflows(src, frame, clip.transform)),
		stretch: stretchMoves(clip) ? stretchFrameOf(clip, frame) : null
	};
}

/** How the scrubbed still places `clip`'s picture for the transform handles' box: the still's own for a stretched clip (its
 *  fit order and, when its stretch moves, its frame); for every other clip the plain still (`STILL`, fit then zoom, as it
 *  always was), but for an animated one, which is never padded to the frame (`sampledKeys`): a letterboxed picture whose pose
 *  samples to the identity is drawn bare, where the file draws it. */
export function placementOf(clip: Clip, src: [number, number], canvas: { width: number; height: number; fit: Fit }): Placement {
	if (isStretched(clip)) return stillPlacementOf(clip, src, canvas);
	const keyframed = sampledKeys(clip);
	return keyframed ? { ...STILL, keyframed } : STILL;
}

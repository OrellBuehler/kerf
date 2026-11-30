/* The Preview's transform handles — pure. A clip's picture is drawn where the export puts it:
 * the canvas is `export_format`'s (the delivery frame, else the first picture's size), the picture
 * box is `layer-geometry.ts`'s port of the engine's own integer geometry, so a handle sits on the
 * edge the file has. Gestures work in canvas pixels and answer the transform numbers they change;
 * snapping, the 90° detent and the Shift constraints are here, the pointer plumbing is
 * `TransformHandles.svelte`'s. One edit is written per gesture, on release (`set_transform_at`). A stretched picture
 * (Scale X / Scale Y) is placed with its stretch (`placementOf`: its fit order, and the frame a moving one is drawn on);
 * no gesture here writes the stretch. The one picture placed without a box is a moving stretch's of odd height
 * (`Layer.unplaced`), whose last row the export draws or covers as its other filters fall.
 *
 * A clip's live behaviours (a sway, a shake, ...) move the picture, so the box is drawn **at the picture** (the pose
 * with the behaviours on top, where the frame on screen has it) and the gesture is worked out there, but what is
 * written is the pose they ride on (`toBase`): a drag moves the pose, and the behaviour goes on moving it. */

import { placementOf } from './clip-placement';
import { baseTransformAt, isDriven, keyTime, poseTransform, stretchMoves, transformAt } from './channels';
import {
	pixFmtSubsampling,
	resolveLayer,
	resolveLayerAnyGrid,
	STILL,
	stretchOf,
	YUV420,
	type LayerGeometry,
	type Placement,
	type Resolved
} from './layer-geometry';
import { trackRenders } from './levels';
import { clipDuration, DEFAULT_TRANSFORM, type Asset, type Clip, type Fit, type Timeline, type Transform } from './types';

export interface Canvas {
	width: number;
	height: number;
	fit: Fit;
}

/** The frame the cut renders at, as `export_format` decides it with no export options: the
 *  delivery frame, else the first picture of the rendered cut (a 360 clip reframed to flat keeps
 *  1920×1080), clamped to even sides. */
export function renderCanvas(timeline: Timeline, assets: readonly Asset[]): Canvas {
	let width = 1920;
	let height = 1080;
	outer: for (const track of timeline.tracks) {
		if (!trackRenders(timeline, track)) continue;
		for (const clip of track.clips) {
			if (clip.enabled === false) continue;
			const v = assets.find((a) => a.id === clip.asset_id)?.streams.find((s) => s.kind === 'video');
			if (!v) continue;
			if (clip.reframe?.output !== 'flat' && v.width && v.height) {
				width = v.width;
				height = v.height;
			}
			break outer;
		}
	}
	if (timeline.format) {
		width = timeline.format.width;
		height = timeline.format.height;
	}
	return { width: Math.max(width & ~1, 2), height: Math.max(height & ~1, 2), fit: timeline.format?.fit ?? 'contain' };
}

/** A clip's picture on the canvas: its centre and size in canvas pixels and its clockwise turn. */
export interface Box {
	cx: number;
	cy: number;
	w: number;
	h: number;
	/** Clockwise radians. */
	angle: number;
}

export interface Layer {
	clip: Clip;
	/** Seconds into the clip at the time asked (what a key is written at). */
	local: number;
	src: [number, number];
	grid: [number, number] | null;
	/** The picture: the pose with the clip's live behaviours on top, which the box is drawn at. */
	pose: Transform;
	/** The pose without behaviours (`baseTransformAt`): what a drag writes into (see `toBase`). The same numbers as
	 *  `pose` for a clip without behaviours. */
	base: Transform;
	geometry: LayerGeometry;
	box: Box;
	/** How the still places the picture beyond its pose (`placementOf`): the clip's fit order and the frame a moving
	 *  stretch is drawn on; the plain still for a clip fitted then zoomed with no moving stretch. */
	placement: Placement;
	/** A stretch that moves on a picture of odd height: `pad` copies the last row onto the stretch's frame or covers it
	 *  as the clip's other filters fall (a plain chain keeps it, a colour correction, a mask or an opacity covers it; a
	 *  grayscale differs between the export and the still), so its bottom edge is not known to a row times the factor.
	 *  It gets no box: no snap target (`otherBoxes`), no motion path, and a click on it (`topLayerAt`) selects it and
	 *  moves nothing; the handles say why (`TRANSFORM_REFUSED_UNPLACED`). Its mask is cut before the frame and placed. */
	unplaced: boolean;
}

export const TRANSFORM_REFUSED_UNPLACED =
	"This clip's stretch (Scale X / Scale Y) changes over the clip, and its picture, fitted to the frame, has an odd height: whether the export draws that picture's last row depends on the clip's other filters, so the Preview cannot say where its bottom edge is and draws no box. Set its position, scale, rotation and opacity in the Inspector.";

/** Where the geometry puts the picture: the letterboxed picture of an identity layer (its
 *  matte is the canvas), else the picture centred in the overlaid (rotated) layer, a moving stretch's at the size it is
 *  drawn this moment (`LayerGeometry::picture_box`). */
export function pictureBox(g: LayerGeometry): Box {
	if (g.matte) {
		return { cx: g.picture_at[0] + g.picture_shows[0] / 2, cy: g.picture_at[1] + g.picture_shows[1] / 2, w: g.picture_shows[0], h: g.picture_shows[1], angle: 0 };
	}
	const [w, h] = g.stretch ? g.stretch.size : g.picture;
	return { cx: g.origin[0] + g.layer[0] / 2, cy: g.origin[1] + g.layer[1] / 2, w, h, angle: g.rotation?.angle ?? 0 };
}

/** The geometry of `src` posed `pose`, as the still places it (`placement`: the clip's, `placementOf`): on the
 *  picture's own chroma grid, else the one every grid agrees on, else (a crop that rounds differently per grid) 4:2:0's.
 *  Opacity moves nothing: a translucent picture of odd size has the box it has opaque. Null only when nothing is drawn
 *  (an empty crop). */
export function geometryOf(
	src: [number, number],
	grid: [number, number] | null,
	canvas: Canvas,
	pose: Transform,
	placement: Placement = STILL
): LayerGeometry | null {
	const size: [number, number] = [canvas.width, canvas.height];
	let got: Resolved = grid ? resolveLayer(src, size, canvas.fit, pose, grid, placement) : resolveLayerAnyGrid(src, size, canvas.fit, pose, placement);
	if ('err' in got && !grid) got = resolveLayer(src, size, canvas.fit, pose, YUV420, placement);
	return 'ok' in got ? got.ok : null;
}

/** Whether a picture's bottom edge is not known (`Layer.unplaced`): a moving stretch's of odd height. */
const unplacedOf = (g: LayerGeometry) => !!g.stretch && g.picture[1] % 2 === 1;

/** `clip` as a transform edit written at clip-local `local` would leave it (`set_transform_at`, `poseTransform`: a key at
 *  `local` for a keyed number, in its own track or the legacy bundle, the static value otherwise), on a copy: what a
 *  gesture's ghost is placed by. */
export function posedClip(clip: Clip, local: number, patch: Partial<Transform>): Clip {
	const copy: Clip = {
		...clip,
		transform: { ...DEFAULT_TRANSFORM, ...(clip.transform ?? {}) },
		...(clip.keyframes ? { keyframes: clip.keyframes.map((k) => ({ ...k })) } : {}),
		...(clip.channels ? { channels: clip.channels.map((c) => ({ ...c, keys: c.keys.map((k) => ({ ...k })) })) } : {})
	};
	poseTransform(copy, local, patch);
	return copy;
}

/** The geometry a gesture's ghost is drawn from: `layer`'s picture posed with `patch`, placed as the clip the edit
 *  would leave (its fit order and a moving stretch's frame move with its zoom, position and turn). */
export function ghostGeometry(layer: Pick<Layer, 'clip' | 'local' | 'src' | 'grid' | 'pose' | 'base'>, canvas: Canvas, patch: Partial<Transform>): LayerGeometry | null {
	const placement = placementOf(posedClip(layer.clip, layer.local, toBase(layer, patch)), layer.src, canvas);
	return geometryOf(layer.src, layer.grid, canvas, { ...layer.pose, ...patch }, placement);
}

/** The pictures on screen at `time`, bottom to top (a later video track composites over an
 *  earlier one): rendered tracks, enabled clips, flat footage. */
export function layersAt(timeline: Timeline, assets: readonly Asset[], canvas: Canvas, time: number): Layer[] {
	const out: Layer[] = [];
	for (const track of timeline.tracks) {
		if (track.kind !== 'video' || !trackRenders(timeline, track)) continue;
		const clip = track.clips.find((c) => time >= c.timeline_start && time < c.timeline_start + clipDuration(c));
		if (!clip || clip.enabled === false || clip.reframe) continue;
		const v = assets.find((a) => a.id === clip.asset_id)?.streams.find((s) => s.kind === 'video');
		if (!v?.width || !v.height) continue;
		const src: [number, number] = [v.width, v.height];
		const grid = v.pix_fmt ? pixFmtSubsampling(v.pix_fmt) : null;
		const local = keyTime(clip, time);
		const pose = { ...DEFAULT_TRANSFORM, ...transformAt(clip, local) };
		const base = { ...DEFAULT_TRANSFORM, ...baseTransformAt(clip, local) };
		const placement = placementOf(clip, src, canvas);
		const geometry = geometryOf(src, grid, canvas, pose, placement);
		if (!geometry) continue;
		out.push({ clip, local, src, grid, pose, base, geometry, box: pictureBox(geometry), placement, unplaced: unplacedOf(geometry) });
	}
	return out;
}

/** `p` in the box's own frame: from its centre, unturned. */
export function toLocal(box: Box, x: number, y: number): [number, number] {
	const dx = x - box.cx;
	const dy = y - box.cy;
	const c = Math.cos(box.angle);
	const s = Math.sin(box.angle);
	return [dx * c + dy * s, -dx * s + dy * c];
}

export function contains(box: Box, x: number, y: number): boolean {
	const [lx, ly] = toLocal(box, x, y);
	return Math.abs(lx) <= box.w / 2 && Math.abs(ly) <= box.h / 2;
}

/** The topmost picture under a point (its box, where it is drawn: a squashed picture is found only on itself),
 *  skipping the clips `skip` says no to (a locked track). A picture with no box (`Layer.unplaced`) stops the search like
 *  any other, at the box it is drawn in to a row: the caller selects it and starts no gesture, rather than the click
 *  falling through to a clip under it and moving that one. */
export function topLayerAt(layers: readonly Layer[], x: number, y: number, skip: (c: Clip) => boolean = () => false): Layer | null {
	for (let i = layers.length - 1; i >= 0; i--) {
		if (!skip(layers[i].clip) && contains(layers[i].box, x, y)) return layers[i];
	}
	return null;
}

/** The boxes of the pictures other than `clipId`'s, which a gesture snaps to (a picture with no box is none). */
export function otherBoxes(layers: readonly Layer[], clipId: string): Box[] {
	return layers.filter((l) => l.clip.id !== clipId && !l.unplaced).map((l) => l.box);
}

/** Half the width and height of the box's axis-aligned bounds. */
export function halfExtents(box: Box): [number, number] {
	const c = Math.abs(Math.cos(box.angle));
	const s = Math.abs(Math.sin(box.angle));
	return [(box.w * c + box.h * s) / 2, (box.w * s + box.h * c) / 2];
}

// ---- where the handles are drawn ---------------------------------------------------

/** A point of the box, from its centre in its own axes (`lx` right, `ly` down, before the turn), on the canvas. */
function boxPoint(box: Box, lx: number, ly: number): [number, number] {
	const c = Math.cos(box.angle);
	const s = Math.sin(box.angle);
	return [box.cx + lx * c - ly * s, box.cy + lx * s + ly * c];
}

/** The part of the segment `p0` → `p1` inside the rectangle `[x0, x1] x [y0, y1]`, as the range of `t` (`p0 + t (p1 - p0)`,
 *  `0..1`), or null when none of it is (Liang-Barsky). */
function clipSegment(p0: [number, number], p1: [number, number], [x0, y0, x1, y1]: [number, number, number, number]): [number, number] | null {
	let t0 = 0;
	let t1 = 1;
	const dx = p1[0] - p0[0];
	const dy = p1[1] - p0[1];
	for (const [p, q] of [
		[-dx, p0[0] - x0],
		[dx, x1 - p0[0]],
		[-dy, p0[1] - y0],
		[dy, y1 - p0[1]]
	]) {
		if (p === 0) {
			if (q < 0) return null;
		} else {
			const r = q / p;
			if (p < 0) t0 = Math.max(t0, r);
			else t1 = Math.min(t1, r);
		}
	}
	return t0 <= t1 ? [t0, t1] : null;
}

const along = (p0: [number, number], p1: [number, number], t: number): [number, number] => [p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t];

/** The corners in the order the page draws them: top left, top right, bottom left, bottom right (the box's own). */
export const CORNER_SIGNS: readonly (readonly [number, number])[] = [
	[-1, -1],
	[1, -1],
	[-1, 1],
	[1, 1]
];

/** Where each handle of a box is drawn so it can be reached: the box may run far past the frame (a zoomed Cover picture is
 *  the whole cover), and a handle off the frame is out of the Preview, under its transport bar, or nowhere at all. */
export interface HandleSpots {
	/** Per corner (`CORNER_SIGNS`): the true corner when it is on the frame, else the point of its half-diagonal from the
	 *  centre nearest it that is (a corner scales by its distance from the centre, so any point of that line is the
	 *  corner to a gesture), else null (no part of it is on the frame). */
	corners: ([number, number] | null)[];
	/** Per edge: its midpoint when it is on the frame, else the point of the edge on the frame nearest the midpoint (a crop
	 *  reads only how far across the edge the pointer is), else null. */
	edges: Record<Edge, [number, number] | null>;
	/** The rotate knob: `gap` above the top edge's middle, else the point of the ray to it from the centre nearest it that
	 *  is within `margin` of the frame, else the point of that area nearest it (a turn reads only the angle about the
	 *  centre). */
	knob: [number, number];
	/** The knob is where it belongs, so its stem (from the top edge) is drawn. */
	stem: boolean;
}

/** The `HandleSpots` of `box` on a `frame` (`[width, height]`, canvas px), the knob `gap` above the box and kept within
 *  `margin` of the frame (canvas px). */
export function handleSpots(box: Box, frame: [number, number], gap: number, margin: number): HandleSpots {
	const area: [number, number, number, number] = [0, 0, frame[0], frame[1]];
	const centre: [number, number] = [box.cx, box.cy];
	const corner = ([sx, sy]: readonly [number, number]) => boxPoint(box, (sx * box.w) / 2, (sy * box.h) / 2);
	const corners = CORNER_SIGNS.map((sign) => {
		const c = corner(sign);
		const t = clipSegment(centre, c, area);
		return t ? along(centre, c, t[1]) : null;
	});
	const [tl, tr, bl, br] = CORNER_SIGNS.map(corner);
	const edge = (a: [number, number], b: [number, number]) => {
		const t = clipSegment(a, b, area);
		return t ? along(a, b, Math.min(Math.max(0.5, t[0]), t[1])) : null;
	};
	const edges: Record<Edge, [number, number] | null> = { left: edge(tl, bl), right: edge(tr, br), top: edge(tl, tr), bottom: edge(bl, br) };
	const want = boxPoint(box, 0, -box.h / 2 - gap);
	const roomy: [number, number, number, number] = [-margin, -margin, frame[0] + margin, frame[1] + margin];
	if (want[0] >= roomy[0] && want[0] <= roomy[2] && want[1] >= roomy[1] && want[1] <= roomy[3]) {
		return { corners, edges, knob: want, stem: true };
	}
	const t = clipSegment(centre, want, roomy);
	const knob: [number, number] =
		t && t[1] > 0
			? along(centre, want, t[1])
			: [Math.min(Math.max(want[0], roomy[0]), roomy[2]), Math.min(Math.max(want[1], roomy[1]), roomy[3])];
	return { corners, edges, knob, stem: false };
}

// ---- snapping ------------------------------------------------------------------

/** A line a box can snap to (canvas px): a vertical one at `x`, or a horizontal one at `y`. */
export interface Guide {
	axis: 'x' | 'y';
	at: number;
}

export interface Targets {
	xs: number[];
	ys: number[];
}

/** The platform chrome the safe-area guides shade, as fractions of the frame. */
export interface Chrome {
	top: number;
	bottom: number;
	right: number;
}

/** What a box snaps to: the frame's edges and centre lines, the title-safe box and the shaded
 *  platform chrome when the guides are drawn, and the edges and centres of the other pictures. */
export function snapTargets(canvas: Canvas, others: readonly Box[], chrome: Chrome | null): Targets {
	const { width: W, height: H } = canvas;
	const xs = [0, W / 2, W];
	const ys = [0, H / 2, H];
	if (chrome) {
		xs.push(W * 0.05, W * 0.95, W * (1 - chrome.right));
		ys.push(H * 0.05, H * 0.95, H * chrome.top, H * (1 - chrome.bottom));
	}
	for (const b of others) {
		const [hx, hy] = halfExtents(b);
		xs.push(b.cx - hx, b.cx, b.cx + hx);
		ys.push(b.cy - hy, b.cy, b.cy + hy);
	}
	return { xs, ys };
}

/** The shift that brings one of `features` onto one of `targets` within `threshold`, nearest first. */
export function nearestSnap(features: readonly number[], targets: readonly number[], threshold: number): { shift: number; at: number } | null {
	let best: { shift: number; at: number } | null = null;
	for (const f of features) {
		for (const t of targets) {
			const d = t - f;
			if (Math.abs(d) <= threshold && (!best || Math.abs(d) < Math.abs(best.shift))) best = { shift: d, at: t };
		}
	}
	return best;
}

// ---- gestures ----------------------------------------------------------------------

export interface Snapping {
	on: boolean;
	targets: Targets;
	/** In canvas px. */
	threshold: number;
}

export interface Moved {
	patch: Partial<Transform>;
	guides: Guide[];
}

const round = (v: number, places: number) => {
	const k = 10 ** places;
	return Math.round(v * k) / k + 0;
};

/** The decimals a gesture writes each number to. */
const PLACES: Partial<Record<keyof Transform, number>> = {
	scale: 4,
	pos_x: 4,
	pos_y: 4,
	rotation: 2,
	crop_left: 4,
	crop_right: 4,
	crop_top: 4,
	crop_bottom: 4
};
const fix = (k: keyof Transform, v: number) => round(v, PLACES[k] ?? 4);

/** Drag the picture by `(dx, dy)` canvas px. Shift (`axis`) keeps it on the axis it moved most
 *  along; snapping brings an edge or the centre of its bounds onto a target. The position is a
 *  fraction of the frame, so a delta in pixels is a delta in `pos` exactly. */
export function movePose(start: Transform, box: Box, dx: number, dy: number, canvas: Canvas, snap: Snapping, axis = false): Moved {
	if (axis) {
		if (Math.abs(dx) >= Math.abs(dy)) dy = 0;
		else dx = 0;
	}
	const guides: Guide[] = [];
	if (snap.on) {
		const [hx, hy] = halfExtents(box);
		const cx = box.cx + dx;
		const cy = box.cy + dy;
		const sx = axis && dx === 0 ? null : nearestSnap([cx - hx, cx, cx + hx], snap.targets.xs, snap.threshold);
		const sy = axis && dy === 0 ? null : nearestSnap([cy - hy, cy, cy + hy], snap.targets.ys, snap.threshold);
		if (sx) {
			dx += sx.shift;
			guides.push({ axis: 'x', at: sx.at });
		}
		if (sy) {
			dy += sy.shift;
			guides.push({ axis: 'y', at: sy.at });
		}
	}
	return { patch: { pos_x: fix('pos_x', start.pos_x + dx / canvas.width), pos_y: fix('pos_y', start.pos_y + dy / canvas.height) }, guides };
}

export const MIN_SCALE = 0.01;
export const MAX_SCALE = 20;

/** Scale about the centre: the pointer's distance from it against where the press started. Snapping
 *  stops an edge of the bounds on a target, or the picture at its fitted size (100%). */
export function scalePose(start: Transform, box: Box, from: [number, number], to: [number, number], snap: Snapping): Moved {
	const d0 = Math.hypot(from[0] - box.cx, from[1] - box.cy);
	const d1 = Math.hypot(to[0] - box.cx, to[1] - box.cy);
	let scale = d0 > 0 ? start.scale * (d1 / d0) : start.scale;
	const guides: Guide[] = [];
	if (snap.on && start.scale > 0) {
		const [hx, hy] = halfExtents(box);
		// Each candidate as a scale, and how far it moves the bounds' edge (px) from where the pointer has it.
		const now = scale / start.scale;
		let best: { scale: number; px: number; guide: Guide | null } | null = null;
		const consider = (s: number, px: number, guide: Guide | null) => {
			if (px <= snap.threshold && (!best || px < best.px)) best = { scale: s, px, guide };
		};
		consider(1, Math.abs(1 / start.scale - now) * Math.max(hx, hy), null);
		for (const x of snap.targets.xs) {
			const r = hx > 0 ? Math.abs(x - box.cx) / hx : 0;
			if (r > 0) consider(start.scale * r, Math.abs(r - now) * hx, { axis: 'x', at: x });
		}
		for (const y of snap.targets.ys) {
			const r = hy > 0 ? Math.abs(y - box.cy) / hy : 0;
			if (r > 0) consider(start.scale * r, Math.abs(r - now) * hy, { axis: 'y', at: y });
		}
		const b = best as { scale: number; px: number; guide: Guide | null } | null;
		if (b) {
			scale = b.scale;
			if (b.guide) guides.push(b.guide);
		}
	}
	return { patch: { scale: fix('scale', Math.min(Math.max(scale, MIN_SCALE), MAX_SCALE)) }, guides };
}

/** How near a right angle a turn snaps onto it, and the step Shift turns in. */
export const RIGHT_ANGLE_DETENT = 5;
export const ROTATE_STEP = 15;

/** The degrees (clockwise) the pointer turned round the box's centre going from `from` to `to`:
 *  the short way, so a gesture adds these up move by move and can go round more than once. */
export function sweep(box: Box, from: [number, number], to: [number, number]): number {
	const a0 = Math.atan2(from[1] - box.cy, from[0] - box.cx);
	const a1 = Math.atan2(to[1] - box.cy, to[0] - box.cx);
	const d = ((a1 - a0) * 180) / Math.PI;
	return ((((d + 180) % 360) + 360) % 360) - 180;
}

/** Turn by `swept` degrees from where the gesture started. Shift turns in 15° steps; otherwise a
 *  turn within 5° of a right angle lands on it (unless snapping is off). */
export function rotatePose(start: Transform, swept: number, snap: boolean, steps = false): Moved {
	let rotation = start.rotation + swept;
	if (steps) rotation = Math.round(rotation / ROTATE_STEP) * ROTATE_STEP;
	else if (snap) {
		const right = Math.round(rotation / 90) * 90;
		if (Math.abs(rotation - right) <= RIGHT_ANGLE_DETENT) rotation = right;
	}
	return { patch: { rotation: fix('rotation', rotation) }, guides: [] };
}

export type Edge = 'left' | 'right' | 'top' | 'bottom';

/** The smallest share of the source a crop leaves on an axis. */
export const MIN_CROP_LEFT = 0.02;

/** Whether the edges of this layer can be cropped where it is drawn: a Contain or blurred fit (a
 *  Cover fit shows a frame-shaped window of the picture whatever the crop, so its edges are not the crop's),
 *  and a position, scale, rotation and stretch that neither are keyed to move nor are moved by a live behaviour (the
 *  crop is one number for the whole clip, and keeping the picture still while it changes moves those). */
export function croppable(clip: Clip, canvas: Canvas): boolean {
	return canvas.fit !== 'cover' && !(['scale', 'pos_x', 'pos_y', 'rotation'] as const).some((p) => isDriven(clip, p)) && !stretchMoves(clip);
}

/** The contain fit's ideal factor for a `w`×`h` window: canvas px per source px. */
const fitFactor = (canvas: Canvas, w: number, h: number) => Math.min(canvas.width / w, canvas.height / h);

/**
 * Crop an edge to where the pointer is, keeping the rest of the picture where it was: the export
 * re-fits a cropped window and centres it, so the scale and position are moved to undo that —
 * the content stays the same size in the same place and only the dragged edge moves. Snapping
 * stops the edge on a target while the picture is upright.
 */
export function cropPose(start: Transform, layer: Pick<Layer, 'src' | 'box' | 'geometry'>, edge: Edge, to: [number, number], canvas: Canvas, snap: Snapping): Moved {
	const [iw, ih] = layer.src;
	const box = layer.box;
	const win = layer.geometry.stages[0].src;
	const kx = box.w / win.w;
	const ky = box.h / win.h;
	let [lx, ly] = toLocal(box, to[0], to[1]);
	const guides: Guide[] = [];
	if (snap.on && Math.abs(Math.sin(box.angle)) < 1e-9 && Math.cos(box.angle) > 0) {
		if (edge === 'left' || edge === 'right') {
			const s = nearestSnap([box.cx + lx], snap.targets.xs, snap.threshold);
			if (s) {
				lx += s.shift;
				guides.push({ axis: 'x', at: s.at });
			}
		} else {
			const s = nearestSnap([box.cy + ly], snap.targets.ys, snap.threshold);
			if (s) {
				ly += s.shift;
				guides.push({ axis: 'y', at: s.at });
			}
		}
	}
	// The source pixel under the pointer, then the crop that puts the edge there.
	const sx = win.x + win.w / 2 + lx / kx;
	const sy = win.y + win.h / 2 + ly / ky;
	const crop = { left: start.crop_left, right: start.crop_right, top: start.crop_top, bottom: start.crop_bottom };
	const clamp = (v: number, hi: number) => Math.min(Math.max(v, 0), Math.max(hi, 0));
	if (edge === 'left') crop.left = clamp(sx / iw, 1 - crop.right - MIN_CROP_LEFT);
	if (edge === 'right') crop.right = clamp(1 - sx / iw, 1 - crop.left - MIN_CROP_LEFT);
	if (edge === 'top') crop.top = clamp(sy / ih, 1 - crop.bottom - MIN_CROP_LEFT);
	if (edge === 'bottom') crop.bottom = clamp(1 - sy / ih, 1 - crop.top - MIN_CROP_LEFT);
	const ww0 = iw * (1 - start.crop_left - start.crop_right);
	const wh0 = ih * (1 - start.crop_top - start.crop_bottom);
	const ww1 = iw * (1 - crop.left - crop.right);
	const wh1 = ih * (1 - crop.top - crop.bottom);
	const scale = start.scale * (fitFactor(canvas, ww0, wh0) / fitFactor(canvas, ww1, wh1));
	// The window's centre moved this far in the source; the picture's centre goes with it, turned.
	const dsx = (iw * (crop.left - crop.right) - iw * (start.crop_left - start.crop_right)) / 2;
	const dsy = (ih * (crop.top - crop.bottom) - ih * (start.crop_top - start.crop_bottom)) / 2;
	// Canvas px per source px along the picture's own axes: the fit, the zoom and each axis's stretch (held: a moving one is
	// not cropped here, `croppable`).
	const k = start.scale * fitFactor(canvas, ww0, wh0);
	const [ax, ay] = stretchOf(start);
	const c = Math.cos(box.angle);
	const s = Math.sin(box.angle);
	const dx = (dsx * ax * c - dsy * ay * s) * k;
	const dy = (dsx * ax * s + dsy * ay * c) * k;
	const patch: Partial<Transform> = {
		scale: fix('scale', Math.min(Math.max(scale, MIN_SCALE), MAX_SCALE)),
		pos_x: fix('pos_x', start.pos_x + dx / canvas.width),
		pos_y: fix('pos_y', start.pos_y + dy / canvas.height)
	};
	if (edge === 'left') patch.crop_left = fix('crop_left', crop.left);
	if (edge === 'right') patch.crop_right = fix('crop_right', crop.right);
	if (edge === 'top') patch.crop_top = fix('crop_top', crop.top);
	if (edge === 'bottom') patch.crop_bottom = fix('crop_bottom', crop.bottom);
	return { patch, guides };
}

/** One move of a gesture's pointer: what it writes, the guides it snapped to, and the box it leaves (the ghost). */
export interface Step {
	patch: Partial<Transform>;
	guides: Guide[];
	ghost: Box | null;
	swept: number;
}

export interface Gesture {
	kind: 'move' | 'scale' | 'rotate' | 'crop';
	edge?: Edge;
	layer: Layer;
	/** Where the press was, and where the pointer was last (canvas px). */
	from: [number, number];
	last: [number, number];
	/** Degrees turned so far (a turn). */
	swept: number;
}

/** A gesture's pointer at `at`: the patch, worked out from the box it was pressed on, and snapped against the box the
 *  patch leaves. A move or a zoom can change the clip's fit order (a Cover clip at 100% and centred is the frame's
 *  window; moved or zoomed, the whole cover), and then the ghost is another box than the one pressed: the snap is
 *  judged on that box (the ghost's extents at the pointer, which within one order scale and move with the pose), and a
 *  guide its edge does not reach once placed is dropped, the pose left where the pointer has it. */
export function dragStep(g: Gesture, at: [number, number], canvas: Canvas, snap: Snapping, shift: boolean): Step {
	const start = g.layer.pose;
	const b = g.layer.box;
	const free: Snapping = { ...snap, on: false };
	const boxOf = (patch: Partial<Transform>) => {
		const geometry = ghostGeometry(g.layer, canvas, patch);
		return geometry ? pictureBox(geometry) : null;
	};
	let swept = g.swept;
	let m: Moved;
	switch (g.kind) {
		case 'move': {
			let dx = at[0] - g.from[0];
			let dy = at[1] - g.from[1];
			if (shift) {
				if (Math.abs(dx) >= Math.abs(dy)) dy = 0;
				else dx = 0;
			}
			const loose = movePose(start, b, dx, dy, canvas, free, shift);
			const ghost = boxOf(loose.patch) ?? b;
			// The ghost moved back to where the press began: what the snap adds the pointer's travel to.
			m = movePose(start, { ...ghost, cx: ghost.cx - dx, cy: ghost.cy - dy }, dx, dy, canvas, snap, shift);
			if (snap.on && m.guides.length) m = held(m, loose, boxOf, snap);
			break;
		}
		case 'scale': {
			const loose = scalePose(start, b, g.from, at, free);
			const now = (loose.patch.scale ?? start.scale) / start.scale;
			const ghost = boxOf(loose.patch) ?? b;
			// The ghost's extents at the start's zoom, about the pressed box's centre (what the pointer's distance is read from).
			m = scalePose(start, { ...ghost, cx: b.cx, cy: b.cy, w: ghost.w / now, h: ghost.h / now }, g.from, at, snap);
			if (snap.on && m.guides.length) m = held(m, loose, boxOf, snap);
			break;
		}
		case 'rotate':
			swept += sweep(b, g.last, at);
			m = rotatePose(start, swept, snap.on, shift);
			break;
		case 'crop':
			m = cropPose(start, g.layer, g.edge!, at, canvas, snap);
			break;
	}
	return { patch: m.patch, guides: m.guides, ghost: boxOf(m.patch), swept };
}

/** `snapped` if the box it leaves still has a feature (an edge or the centre line of its bounds) on each of its guides,
 *  else `loose`: a snap worked out in one fit order that lands in another is no snap. */
function held(snapped: Moved, loose: Moved, boxOf: (patch: Partial<Transform>) => Box | null, snap: Snapping): Moved {
	const box = boxOf(snapped.patch);
	if (!box) return loose;
	const [hx, hy] = halfExtents(box);
	const on = (gd: Guide) => {
		const features = gd.axis === 'x' ? [box.cx - hx, box.cx, box.cx + hx] : [box.cy - hy, box.cy, box.cy + hy];
		return features.some((f) => Math.abs(f - gd.at) <= Math.max(snap.threshold, 1));
	};
	return snapped.guides.every(on) ? snapped : loose;
}

/** A patch worked out against the picture (the box on screen, live behaviours included) as the numbers to write: a
 *  behaviour rides on top of the pose, so the pose that puts the picture where the pointer took it is the target less
 *  what the behaviour adds at this moment (a position and a rotation are offset by it, the zoom is divided by the
 *  factor a breath multiplies it by). A clip without behaviours has the same pose and picture, and the patch is
 *  returned as it was. */
export function toBase(layer: Pick<Layer, 'pose' | 'base'>, patch: Partial<Transform>): Partial<Transform> {
	const out: Partial<Transform> = { ...patch };
	for (const k of ['pos_x', 'pos_y', 'rotation'] as const) {
		const v = patch[k];
		if (v !== undefined) out[k] = fix(k, v - (layer.pose[k] - layer.base[k]));
	}
	if (patch.scale !== undefined && layer.pose.scale > 0) out.scale = fix('scale', patch.scale * (layer.base.scale / layer.pose.scale));
	return out;
}

/** Only what the gesture changed, against the pose it started from rounded as the gesture writes
 *  it: a number left alone (the other axis of a Shift move, a drag back to the start) is not
 *  re-written, so it gets no key and an edit that changes nothing writes nothing. */
export function changed(start: Transform, patch: Partial<Transform>): Partial<Transform> {
	const out: Partial<Transform> = {};
	for (const k of Object.keys(patch) as (keyof Transform)[]) {
		const v = patch[k];
		if (v !== undefined && v !== fix(k, start[k] ?? 1)) out[k] = v;
	}
	return out;
}

/** The resize cursor for a handle at `base` degrees (0 = east, clockwise) on a box turned `angle`. */
export function resizeCursor(base: number, angle: number): string {
	const deg = ((((base + (angle * 180) / Math.PI) % 180) + 180) % 180);
	const step = Math.round(deg / 45) % 4;
	return ['ew-resize', 'nwse-resize', 'ns-resize', 'nesw-resize'][step];
}

/** What the pointer says while a gesture is held. */
export function readout(kind: 'move' | 'scale' | 'rotate' | 'crop', pose: Transform, edge?: Edge): string {
	const pct = (v: number) => `${Math.round(v * 1000) / 10}%`;
	switch (kind) {
		case 'move':
			return `x ${pct(pose.pos_x)} · y ${pct(pose.pos_y)}`;
		case 'scale':
			return pct(pose.scale);
		case 'rotate':
			return `${Math.round(pose.rotation * 10) / 10}°`;
		case 'crop': {
			const key = `crop_${edge ?? 'left'}` as keyof Transform;
			return `crop ${edge} ${pct(pose[key] ?? 0)}`;
		}
	}
}

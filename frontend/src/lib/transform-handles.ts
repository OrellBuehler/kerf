/* The Preview's transform handles — pure. A clip's picture is drawn where the export puts it:
 * the canvas is `export_format`'s (the delivery frame, else the first picture's size), the picture
 * box is `layer-geometry.ts`'s port of the engine's own integer geometry, so a handle sits on the
 * edge the file has. Gestures work in canvas pixels and answer the transform numbers they change;
 * snapping, the 90° detent and the Shift constraints are here, the pointer plumbing is
 * `TransformHandles.svelte`'s. One edit is written per gesture, on release (`set_transform_at`). A stretched picture
 * (Scale X / Scale Y) is placed with its stretch (`placementOf`: its fit order, and the frame a moving one is drawn on), and a
 * clip whose transform is animated is never padded to the frame, as the export and the still draw it (`sampledKeys`); every
 * other clip's box is fit-then-zoom. (The mask handles' frame is the still's whole placement, `maskGeometry`, not this box.)
 * Move, corner scale, turn and crop never write the stretch, an edge held with the primary modifier (or an edge that cannot crop)
 * writes it and nothing else (`stretchPose`). The one picture placed without a box is a moving stretch's of odd height
 * (`Layer.unplaced`), whose last row the export draws or covers as its other filters fall.
 *
 * A clip's live behaviours (a sway, a shake, ...) move the picture, so the box is drawn **at the picture** (the pose
 * with the behaviours on top, where the frame on screen has it) and the gesture is worked out there, but what is
 * written is the pose they ride on (`toBase`): a drag moves the pose, and the behaviour goes on moving it. */

import { coverOverflows, placementOf } from './clip-placement';
import { baseTransformAt, isDriven, isStretched, keyTime, MAX_STRETCH, MIN_STRETCH, poseTransform, stretchMoves, transformAt } from './channels';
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
import type { Platform } from './keymap';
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
	/** How the still places the picture beyond its pose (`placementOf`): a stretched clip's fit order and the frame a
	 *  moving stretch is drawn on; the plain still for every other clip, but never padded to the frame where its transform is
	 *  animated (`sampledKeys`). The mask handles place the clip by `stillPlacementOf` instead. */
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

/** The geometry of `src` posed `pose`, as the still places it (`placement`: a stretched clip's, `placementOf`): on the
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
	scale_x: 4,
	scale_y: 4,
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

/** The picture's own axis an edge stretches: the left and right edges its width (`x`), the top and bottom its height (`y`). */
export const edgeAxis = (edge: Edge): 'x' | 'y' => (edge === 'left' || edge === 'right' ? 'x' : 'y');

/** Whether the platform's primary modifier is down (Command on a Mac, Ctrl elsewhere): what turns an edge that crops into
 *  one that stretches. A Mac's Ctrl-click is a right click, so it is not the one there. */
export const primaryHeld = (e: { ctrlKey: boolean; metaKey: boolean }, platform: Platform): boolean => (platform === 'mac' ? e.metaKey : e.ctrlKey);

/** What a press on an edge grip does: it stretches where an edge cannot crop, and where one can, only with the primary
 *  modifier down. `held` is the press's own (`primaryHeld` of the pointer event that went down), never a modifier last
 *  heard of from the keyboard: a key released while the listeners were away (a play, a proposal's preview) is not heard. */
export const edgePress = (crop: boolean, stretchable: boolean, held: boolean): 'crop' | 'stretch' => (stretchable && (!crop || held) ? 'stretch' : 'crop');

/** What the four edge grips are drawn as, ahead of a press: hollow ones crop, solid ones stretch (the primary modifier turns
 *  the first into the second, so the look follows `held`), none where neither can be. The look is a hint, a press decides
 *  for itself (`edgePress`). */
export const edgeLook = (crop: boolean, stretchable: boolean, held: boolean): 'crop' | 'stretch' | null =>
	crop && !(held && stretchable) ? 'crop' : stretchable ? 'stretch' : null;

/**
 * Stretch one of the picture's own axes by dragging an edge, about the box's centre as a corner scales: the edge goes where
 * the pointer goes along the picture's axis (a turned picture is dragged along its own, whatever angle the pointer takes),
 * its opposite edge goes the same distance the other way, and nothing but `scale_x` / `scale_y` is written — the position,
 * the zoom, the turn and the crop stay as they are, so a keyed one is not keyed by it. The factor is the pointer's distance
 * from the centre along that axis against where the press started (so a press a pixel or two off the edge does not
 * jump), applied to the stretch the pose has (a held one multiplies, a keyed one is sampled at the playhead), held to
 * `MIN_STRETCH..=MAX_STRETCH`; a pointer taken across the centre leaves the least. Snapping stops the picture at no
 * stretch (1) or an edge of its bounds on a target, as the corners do; the opposite edge snaps the same way. `rests` is
 * whether the picture at no stretch has its box where the stretch puts it (`stretchRests`): where it has not (Fill & crop
 * placing an unstretched clip as the frame's window), stopping at 1 would flash that window, so it is no stop.
 */
export function stretchPose(start: Transform, box: Box, edge: Edge, from: [number, number], to: [number, number], snap: Snapping, rests = true): Moved {
	const axis = edgeAxis(edge);
	const prop = axis === 'x' ? 'scale_x' : 'scale_y';
	const out = edge === 'right' || edge === 'bottom' ? 1 : -1;
	const [fx, fy] = toLocal(box, from[0], from[1]);
	const [tx, ty] = toLocal(box, to[0], to[1]);
	const d0 = out * (axis === 'x' ? fx : fy);
	const d1 = out * (axis === 'x' ? tx : ty);
	// Pressed on the centre side of the centre, or so close to it that a pixel is a different factor: nothing to stretch by.
	if (!(d0 >= 1)) return { patch: {}, guides: [] };
	const held = stretchOf(start)[axis === 'x' ? 0 : 1];
	const now = d1 / d0;
	let factor = now;
	const guides: Guide[] = [];
	if (snap.on) {
		const half = (axis === 'x' ? box.w : box.h) / 2;
		const other = (axis === 'x' ? box.h : box.w) / 2;
		const c = Math.abs(Math.cos(box.angle));
		const s = Math.abs(Math.sin(box.angle));
		// The bounds' half extents as the factor grows: `reach * factor + keep` along each frame axis.
		const [rx, ry] = axis === 'x' ? [half * c, half * s] : [half * s, half * c];
		const [kx, ky] = axis === 'x' ? [other * s, other * c] : [other * c, other * s];
		type Candidate = { factor: number; px: number; guide: Guide | null; near: boolean };
		let best: Candidate | null = null;
		// Of two as close, the one the dragged edge is the nearer to (the opposite edge reaches the mirror line at the same factor).
		const consider = (f: number, px: number, guide: Guide | null, near: boolean) => {
			const b = best as Candidate | null;
			if (f > 0 && px <= snap.threshold && (!b || px < b.px - 1e-9 || (Math.abs(px - b.px) <= 1e-9 && near && !b.near))) best = { factor: f, px, guide, near };
		};
		if (rests) consider(1 / held, Math.abs(1 / held - now) * half, null, true);
		// The edge's way out, on the frame: a line on that side of the centre is the dragged edge's own.
		const outX = out * (axis === 'x' ? Math.cos(box.angle) : -Math.sin(box.angle));
		const outY = out * (axis === 'x' ? Math.sin(box.angle) : Math.cos(box.angle));
		// A target line the bounds' edge could stop on: the factor that puts it there, and how far (px) that moves the edge.
		const line = (at: number, centre: number, reach: number, keep: number, guide: Guide, way: number) => {
			const f = (Math.abs(at - centre) - keep) / reach;
			consider(f, Math.abs(f - now) * reach, guide, (at - centre) * way >= 0);
		};
		if (rx > 1e-9) for (const x of snap.targets.xs) line(x, box.cx, rx, kx, { axis: 'x', at: x }, outX);
		if (ry > 1e-9) for (const y of snap.targets.ys) line(y, box.cy, ry, ky, { axis: 'y', at: y }, outY);
		const b = best as Candidate | null;
		if (b) {
			factor = b.factor;
			if (b.guide) guides.push(b.guide);
		}
	}
	const next = Math.min(Math.max(held * factor, MIN_STRETCH), MAX_STRETCH);
	return { patch: { [prop]: fix(prop, next) }, guides };
}

/** How much a probe stretches an axis by in `stretchReach` (the other way when that would pass the most). */
const PROBE = 1.25;

/**
 * Whether the box on screen is the picture's own extent, so an edge of it is where the picture's edge is and stretching
 * moves the two together. `placementOf` places a stretched clip in its fit order and a clip with no stretch as the plain
 * still, which agree everywhere but under a Fill & crop frame the picture overflows: there the unstretched box is the
 * frame's window and the stretched one the whole cover, so the first pixel of a drag would send the edge off with it.
 * Probed on the clip as the edit would leave it (`ghostGeometry`): stretch each axis by a quarter and see the box follow on
 * that axis and keep its other side, to a few pixels (`overlay` rounds to even, a zoom folded into the fit is a pixel or two
 * out). A box that does not follow offers no stretch handle, and the Inspector's Scale X / Scale Y write the first stretch.
 */
export function stretchReach(layer: Pick<Layer, 'clip' | 'local' | 'src' | 'grid' | 'pose' | 'base' | 'box'>, canvas: Canvas): boolean {
	const stretch = stretchOf(layer.pose);
	return (['x', 'y'] as const).every((axis) => boxFollows(layer, canvas, axis, stretch[axis === 'x' ? 0 : 1], layer.box));
}

/** Whether `box`, the picture's box with `axis` stretched `held`, moves with that axis's stretch: probe it a quarter more (the
 *  other way where that would pass the most) and see the box follow on that axis and keep its other side. */
function boxFollows(layer: Pick<Layer, 'clip' | 'local' | 'src' | 'grid' | 'pose' | 'base' | 'box'>, canvas: Canvas, axis: 'x' | 'y', held: number, box: Box): boolean {
	const to = held * PROBE <= MAX_STRETCH ? held * PROBE : held / PROBE;
	const g = ghostGeometry(layer, canvas, axis === 'x' ? { scale_x: to } : { scale_y: to });
	if (!g) return false;
	const probed = pictureBox(g);
	const [side, across] = axis === 'x' ? [probed.w - box.w * (to / held), probed.h - box.h] : [probed.h - box.h * (to / held), probed.w - box.w];
	const size = Math.max(box.w, box.h) * Math.max(to / held, 1);
	const tolerance = 3 + 0.005 * size;
	return Math.abs(side) <= tolerance && Math.abs(across) <= tolerance;
}

/**
 * Whether `clip` has no edge to stretch it by in the Preview until it has a stretch, the Inspector's Scale X / Scale Y being
 * the way to the first one: it has none (`isStretched`) and sits under a Fill & crop frame its picture overflows, where its
 * box is the frame's window (`stretchReach` is false there). Worked out from the clip alone, so the Inspector can say so
 * without a picture at the playhead.
 */
export function stretchStartsInRows(clip: Clip, assets: readonly Asset[], canvas: Canvas): boolean {
	if (canvas.fit !== 'cover' || isStretched(clip)) return false;
	const v = assets.find((a) => a.id === clip.asset_id)?.streams.find((s) => s.kind === 'video');
	if (!v?.width || !v.height) return false;
	return coverOverflows([v.width, v.height], [canvas.width, canvas.height], clip.transform);
}

/**
 * Whether the picture with no stretch on the axis `edge` stretches has its box where a stretch from there puts it: the same
 * probe as `stretchReach`, taken from 1. It is false where the clip with no stretch at all is placed as the plain still (a
 * Fill & crop frame its picture overflows: the box is the frame's window, the first stretch sends it to the whole cover), so a
 * drag through 1 would flash that window. A clip that keeps the other axis's stretch is placed by its fit order at 1 too, and
 * answers true.
 */
export function stretchRests(layer: Pick<Layer, 'clip' | 'local' | 'src' | 'grid' | 'pose' | 'base' | 'box'>, canvas: Canvas, edge: Edge): boolean {
	const axis = edgeAxis(edge);
	const g = ghostGeometry(layer, canvas, axis === 'x' ? { scale_x: 1 } : { scale_y: 1 });
	return g ? boxFollows(layer, canvas, axis, 1, pictureBox(g)) : false;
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
export function readout(kind: 'move' | 'scale' | 'rotate' | 'crop' | 'stretch', pose: Transform, edge?: Edge): string {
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
		case 'stretch': {
			const y = edgeAxis(edge ?? 'left') === 'y';
			return `Scale ${y ? 'Y' : 'X'} ${pct((y ? pose.scale_y : pose.scale_x) ?? 1)}`;
		}
	}
}

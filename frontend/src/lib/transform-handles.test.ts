import { describe, expect, test } from 'bun:test';
import {
	changed,
	contains,
	croppable,
	cropPose,
	edgeAxis,
	edgeLook,
	edgePress,
	geometryOf,
	layersAt,
	movePose,
	otherBoxes,
	pictureBox,
	primaryHeld,
	readout,
	renderCanvas,
	resizeCursor,
	rotatePose,
	scalePose,
	snapTargets,
	stretchPose,
	stretchReach,
	stretchRests,
	stretchStartsInRows,
	sweep,
	toBase,
	topLayerAt,
	ghostGeometry,
	posedClip,
	type Canvas,
	type Edge,
	type Snapping
} from './transform-handles';
import { MAX_STRETCH, MIN_STRETCH } from './channels';
import { STILL } from './layer-geometry';
import { DEFAULT_TRANSFORM, type Asset, type Clip, type Timeline, type Track, type Transform } from './types';

const asset = (id: string, width: number, height: number, pix_fmt = 'yuv420p'): Asset => ({
	id,
	path: `/${id}.mp4`,
	name: `${id}.mp4`,
	duration: 60,
	imported_at: '',
	streams: [{ index: 0, kind: 'video', codec: 'h264', width, height, pix_fmt }]
});

const clip = (id: string, assetId: string, start = 0, transform: Partial<Transform> = {}): Clip => ({
	id,
	asset_id: assetId,
	source_in: 0,
	source_out: 10,
	timeline_start: start,
	volume: 1,
	fade_in: 0,
	fade_out: 0,
	transform: { ...DEFAULT_TRANSFORM, ...transform }
});

const track = (id: string, clips: Clip[], extra: Partial<Track> = {}): Track => ({ id, kind: 'video', name: id, clips, ...extra });

const tf = (t: Partial<Transform> = {}): Transform => ({ ...DEFAULT_TRANSFORM, ...t });
const off: Snapping = { on: false, targets: { xs: [], ys: [] }, threshold: 0 };
const W169: Canvas = { width: 1920, height: 1080, fit: 'contain' };

describe('renderCanvas follows export_format', () => {
	test('the first picture decides, a delivery frame overrides, sides are even', () => {
		const assets = [asset('a', 1281, 721), asset('b', 640, 480)];
		const tl: Timeline = { tracks: [track('v1', [clip('c1', 'a')]), track('v2', [clip('c2', 'b')])] };
		expect(renderCanvas(tl, assets)).toEqual({ width: 1280, height: 720, fit: 'contain' });
		expect(renderCanvas({ ...tl, format: { width: 1080, height: 1920, fit: 'cover' } }, assets)).toEqual({ width: 1080, height: 1920, fit: 'cover' });
		const muted: Timeline = { tracks: [track('v1', [clip('c1', 'a')], { muted: true }), track('v2', [clip('c2', 'b')])] };
		expect(renderCanvas(muted, assets)).toMatchObject({ width: 640, height: 480 });
		expect(renderCanvas({ tracks: [] }, assets)).toMatchObject({ width: 1920, height: 1080 });
	});
});

describe('the picture box is where the geometry puts it', () => {
	test('an identity layer in a letterbox is the letterboxed picture', () => {
		const g = geometryOf([640, 360], [1, 1], { width: 360, height: 640, fit: 'contain' }, tf())!;
		expect(pictureBox(g)).toEqual({ cx: 180, cy: 218 + 101, w: 360, h: 202, angle: 0 });
	});

	test('a picture-in-picture is centred in its overlaid layer, on overlay`s rounding', () => {
		const g = geometryOf([640, 360], [1, 1], { width: 640, height: 360, fit: 'contain' }, tf({ scale: 0.5, pos_x: 0.1 }))!;
		expect(g.origin).toEqual([224, 90]);
		expect(pictureBox(g)).toEqual({ cx: 384, cy: 180, w: 320, h: 180, angle: 0 });
	});

	test('a translucent picture of odd size keeps the box it has opaque', () => {
		const canvas = { width: 1279, height: 721, fit: 'contain' as const };
		const opaque = geometryOf([720, 1280], [1, 1], canvas, tf({ scale: 0.5 }))!;
		const translucent = geometryOf([720, 1280], [1, 1], canvas, tf({ scale: 0.5, opacity: 0.5 }));
		expect(translucent).not.toBeNull();
		expect(pictureBox(translucent!)).toEqual(pictureBox(opaque));
		expect(geometryOf([720, 1280], [1, 1], canvas, tf({ crop_left: 0.6, crop_right: 0.6, opacity: 0.5 }))).toBeNull();
	});

	test('a turned picture keeps its own size and turns about its centre', () => {
		const g = geometryOf([640, 360], [1, 1], { width: 640, height: 360, fit: 'contain' }, tf({ rotation: 90 }))!;
		const b = pictureBox(g);
		expect([b.w, b.h, b.angle]).toEqual([640, 360, Math.PI / 2]);
		expect(Math.abs(b.cx - 320)).toBeLessThanOrEqual(1);
		expect(contains(b, 320, 10)).toBe(true);
		expect(contains(b, 10, 180)).toBe(false);
	});
});

describe('layers at the playhead', () => {
	const assets = [asset('a', 1920, 1080), asset('b', 1920, 1080)];
	const tl: Timeline = {
		tracks: [track('v1', [clip('base', 'a')]), track('v2', [clip('pip', 'b', 0, { scale: 0.25, pos_x: 0.3, pos_y: 0.3 })]), track('v3', [clip('later', 'a', 20)])]
	};
	const layers = layersAt(tl, assets, W169, 1);

	test('bottom to top, only what is on screen', () => {
		expect(layers.map((l) => l.clip.id)).toEqual(['base', 'pip']);
	});

	test('a click picks the topmost picture under it, passing over a locked one', () => {
		const pip = layers[1].box;
		expect(topLayerAt(layers, pip.cx, pip.cy)?.clip.id).toBe('pip');
		expect(topLayerAt(layers, 100, 100)?.clip.id).toBe('base');
		expect(topLayerAt(layers, pip.cx, pip.cy, (c) => c.id === 'pip')?.clip.id).toBe('base');
	});

	test('a stretched picture is placed with its stretch: its box is where it is drawn, and a snap target', () => {
		const stretchedTl: Timeline = { tracks: [track('v1', [clip('base', 'a')]), track('v2', [clip('pip', 'b', 0, { scale: 0.25, pos_x: 0.3, pos_y: 0.3, scale_x: 1.5 })])] };
		const placed = layersAt(stretchedTl, assets, W169, 1);
		expect(placed.map((l) => [l.clip.id, l.unplaced])).toEqual([
			['base', false],
			['pip', false]
		]);
		// `scale=iw*0.25*1.5:ih*0.25`: 720x270, centred at the position (its top at 405 + 324 = 729, down to even).
		const pip = placed[1].box;
		expect([pip.w, pip.h, pip.cx, pip.cy]).toEqual([720, 270, 960 + 576, 728 + 135]);
		expect(topLayerAt(placed, pip.cx + (pip.w / 2) * 0.95, pip.cy)?.clip.id).toBe('pip');
		expect(topLayerAt(placed, pip.cx + (pip.w / 2) * 1.05, pip.cy)?.clip.id).toBe('base');
		expect(otherBoxes(placed, 'base')).toEqual([pip]);
		// A squashed picture is found on itself only: a click beside it reaches the clip below.
		const squashed = layersAt({ tracks: [track('v1', [clip('base', 'a')]), track('v2', [clip('pip', 'b', 0, { scale: 0.25, pos_x: 0.3, pos_y: 0.3, scale_y: 0.5 })])] }, assets, W169, 1);
		const flat = squashed[1].box;
		expect([flat.w, flat.h]).toEqual([480, 135]);
		expect(topLayerAt(squashed, flat.cx, flat.cy + (flat.h / 2) * 0.9)?.clip.id).toBe('pip');
		expect(topLayerAt(squashed, flat.cx, flat.cy + (flat.h / 2) * 1.5)?.clip.id).toBe('base');
		expect(topLayerAt(placed, pip.cx, pip.cy, (c) => c.id === 'pip')?.clip.id).toBe('base');
		// A moving stretch is drawn on its frame at the playhead's factor: 0.5 to 2 over 2 s is 1.25 at 1 s.
		const keyed = (values: number[]): Clip => ({ ...clip('k', 'a'), channels: [{ prop: 'scale_x', keys: values.map((value, i) => ({ time: i * 2, value })) }] });
		const [moving] = layersAt({ tracks: [track('v1', [keyed([0.5, 2])])] }, assets, W169, 1);
		expect(moving.placement.stretch).toBeTruthy();
		expect(moving.geometry.stretch?.factor).toEqual([1.25, 1]);
		expect([moving.box.w, moving.box.h, moving.box.cx, moving.box.cy, moving.unplaced]).toEqual([2400, 1080, 960, 540, false]);
		// Keys holding it at 1 are no stretch: the plain still.
		const [held] = layersAt({ tracks: [track('v1', [keyed([1, 1])])] }, assets, W169, 1);
		expect([held.placement.stretch ?? null, held.placement.order ?? 'fitted', held.box.w]).toEqual([null, 'fitted', 1920]);
	});

	test('a moving stretch on a picture of odd height has no box: its last row is the chain`s to keep or cover', () => {
		// 2000x1001 in a 1920x1080 frame is 1920x961.
		const odd = [asset('o', 2000, 1001)];
		const moving: Clip = { ...clip('m', 'o'), channels: [{ prop: 'scale_y', keys: [{ time: 0, value: 0.5 }, { time: 2, value: 1.5 }] }] };
		const [l] = layersAt({ tracks: [track('v1', [moving])] }, odd, W169, 1);
		expect([l.geometry.picture, l.unplaced]).toEqual([[1920, 961], true]);
		// It still stops a click (selects it, moves nothing), is no snap target, and a held stretch on it is placed.
		expect(topLayerAt([l], l.box.cx, l.box.cy)?.clip.id).toBe('m');
		expect(otherBoxes([l], 'x')).toEqual([]);
		const [h] = layersAt({ tracks: [track('v1', [clip('h', 'o', 0, { scale_y: 0.5 })])] }, odd, W169, 1);
		expect([h.geometry.picture, h.unplaced]).toEqual([[1920, 480], false]);
	});

	test('a stretched clip is placed in its fit order: a zoom in under Contain is the fit`s own, Cover is not cut first', () => {
		const assets169 = [asset('a', 1920, 1080)];
		// Contain zoomed in: one `scale` to 1920*1.25 x 1080*1.25, then the stretch.
		const [folded] = layersAt({ tracks: [track('v1', [clip('f', 'a', 0, { scale: 1.25, scale_x: 0.4 })])] }, assets169, W169, 1);
		expect([folded.placement.order, folded.geometry.stages.map((s) => s.scaled)]).toEqual(['folded', [[2400, 1350], [960, 1350]]]);
		// 16:9 under a 9:16 Cover frame, squashed to a quarter: the whole cover, 3413 wide, squashed to 853.
		const tall: Canvas = { width: 1080, height: 1920, fit: 'cover' };
		const [cover] = layersAt({ tracks: [track('v1', [clip('c', 'a', 0, { scale_x: 0.25 })])] }, assets169, tall, 1);
		expect([cover.placement.order, cover.box.w, cover.box.h]).toEqual(['uncropped', 853, 1920]);
		// Unstretched, the same clips keep the plain still's placement (fit then zoom), as before the stretch: a zoomed Cover
		// clip's box is the frame's window times the zoom (648x1152 at 0.6), not the cover the still draws (a follow-up).
		const [plain] = layersAt({ tracks: [track('v1', [clip('p', 'a', 0, { scale: 1.25 })])] }, assets169, W169, 1);
		expect([plain.placement, plain.geometry.stages.length]).toEqual([STILL, 2]);
		const [wide] = layersAt({ tracks: [track('v1', [clip('w', 'a', 0, { scale: 0.6 })])] }, assets169, tall, 1);
		expect([wide.placement, wide.box.w, wide.box.h]).toEqual([STILL, 648, 1152]);
	});

	test('a gesture`s ghost poses the clip as the edit would: a number keyed in the legacy bundle is keyed there', () => {
		const bundled: Clip = {
			...clip('b', 'a'),
			keyframes: [
				{ time: 0, scale: 1, pos_x: 0, pos_y: 0, rotation: 0, opacity: 1 },
				{ time: 4, scale: 2, pos_x: 0, pos_y: 0, rotation: 0, opacity: 1 }
			]
		};
		const posed = posedClip(bundled, 1, { scale: 3 });
		expect(posed.keyframes?.map((k) => [k.time, k.scale])).toEqual([
			[0, 1],
			[1, 3],
			[4, 2]
		]);
		// The clip on the page is not touched.
		expect(bundled.keyframes?.length).toBe(2);
	});

	test('a gesture`s ghost is placed as the clip the edit leaves: the order follows the zoom, the stretch stays', () => {
		const assets169 = [asset('a', 1920, 1080)];
		const [l] = layersAt({ tracks: [track('v1', [clip('s', 'a', 0, { scale: 0.8, scale_x: 1.5 })])] }, assets169, W169, 1);
		expect(l.placement.order ?? 'fitted').toBe('fitted');
		const g = ghostGeometry(l, W169, { scale: 1.25 })!;
		expect(g.stages.map((s) => s.scaled)).toEqual([
			[2400, 1350],
			[3600, 1350]
		]);
		// A keyed number is keyed at the playhead, an unkeyed one set, and the stretch is left alone.
		const keyed: Clip = { ...clip('k', 'a', 0, { scale_x: 1.5 }), channels: [{ prop: 'scale', keys: [{ time: 0, value: 1 }, { time: 4, value: 2 }] }] };
		const posed = posedClip(keyed, 1, { scale: 3, pos_x: 0.2 });
		expect(posed.channels?.find((c) => c.prop === 'scale')?.keys.map((k) => [k.time, k.value])).toEqual([
			[0, 1],
			[1, 3],
			[4, 2]
		]);
		expect([posed.transform?.scale, posed.transform?.pos_x, posed.transform?.scale_x]).toEqual([1, 0.2, 1.5]);
	});

	test('a keyed clip is placed at its pose at the time', () => {
		const keyed: Clip = { ...clip('k', 'a'), keyframes: [{ time: 0, scale: 1, pos_x: 0, pos_y: 0, rotation: 0, opacity: 1 }, { time: 2, scale: 0.5, pos_x: 0.2, pos_y: 0, rotation: 0, opacity: 1 }] };
		const [l] = layersAt({ tracks: [track('v1', [keyed])] }, assets, W169, 1);
		expect([l.pose.scale, l.pose.pos_x, l.local]).toEqual([0.75, 0.1, 1]);
	});
});

describe('move', () => {
	const box = { cx: 960, cy: 540, w: 480, h: 270, angle: 0 };
	const snap: Snapping = { on: true, targets: snapTargets(W169, [], null), threshold: 8 };

	test('a pixel delta is a position delta of the frame', () => {
		expect(movePose(tf(), box, 192, -108, W169, off).patch).toEqual({ pos_x: 0.1, pos_y: -0.1 });
	});

	test('Shift keeps it on the axis it moved most along', () => {
		expect(movePose(tf(), box, 192, 30, W169, off, true).patch).toEqual({ pos_x: 0.1, pos_y: 0 });
	});

	test('an edge or the centre stops on the frame`s lines', () => {
		// The left edge 5 px from the frame's left edge.
		const m = movePose(tf(), box, -715, 3, W169, snap);
		expect(m.patch.pos_x).toBe(-0.375);
		expect(m.patch.pos_y).toBe(0);
		expect(m.guides).toEqual([
			{ axis: 'x', at: 0 },
			{ axis: 'y', at: 540 }
		]);
		expect(movePose(tf(), box, -715, 3, W169, { ...snap, on: false }).guides).toEqual([]);
	});

	test('other pictures and the safe areas are targets', () => {
		const t = snapTargets({ width: 1080, height: 1920, fit: 'cover' }, [{ cx: 300, cy: 300, w: 100, h: 100, angle: 0 }], { top: 0.08, bottom: 0.2, right: 0.14 });
		expect(t.xs).toContain(250);
		expect(t.ys).toContain(1920 * 0.08);
		expect(t.ys).toContain(1920 * 0.8);
		expect(t.xs).toContain(1080 * 0.86);
	});
});

describe('scale', () => {
	const box = { cx: 960, cy: 540, w: 960, h: 540, angle: 0 };
	test('the distance from the centre scales it', () => {
		expect(scalePose(tf({ scale: 0.5 }), box, [1200, 540], [1440, 540], off).patch).toEqual({ scale: 1 });
	});

	test('it stops at its fitted size, and an edge stops on the frame`s', () => {
		const snap: Snapping = { on: true, targets: { xs: [], ys: [] }, threshold: 8 };
		expect(scalePose(tf({ scale: 0.5 }), box, [1200, 540], [1437, 540], snap).patch).toEqual({ scale: 1 });
		const edges: Snapping = { on: true, targets: { xs: [1700], ys: [] }, threshold: 8 };
		const m = scalePose(tf({ scale: 0.5 }), box, [1440, 540], [1695, 540], edges);
		expect(m.patch.scale).toBeCloseTo(0.5 * (740 / 480), 4);
		expect(m.guides).toEqual([{ axis: 'x', at: 1700 }]);
	});
});

describe('rotate', () => {
	const box = { cx: 0, cy: 0, w: 10, h: 10, angle: 0 };
	test('the sweep goes the short way, so a gesture can add it up past a half turn', () => {
		expect(sweep(box, [10, 0], [0, 10])).toBeCloseTo(90);
		expect(sweep(box, [-10, 1], [-10, -1])).toBeCloseTo(11.42, 1);
	});

	test('a right angle catches within 5°, Shift turns in 15° steps', () => {
		expect(rotatePose(tf(), 86, true).patch).toEqual({ rotation: 90 });
		expect(rotatePose(tf(), 84, true).patch).toEqual({ rotation: 84 });
		expect(rotatePose(tf(), 86, false).patch).toEqual({ rotation: 86 });
		expect(rotatePose(tf({ rotation: 10 }), 26, true, true).patch).toEqual({ rotation: 30 });
		expect(rotatePose(tf({ rotation: 180 }), 183, true).patch).toEqual({ rotation: 360 });
	});
});

describe('crop keeps the rest of the picture where it was', () => {
	const edgesOf = (canvas: Canvas, src: [number, number], pose: Transform) => {
		const b = pictureBox(geometryOf(src, [1, 1], canvas, pose)!);
		return { left: b.cx - b.w / 2, right: b.cx + b.w / 2, top: b.cy - b.h / 2, bottom: b.cy + b.h / 2 };
	};
	const lay = (canvas: Canvas, src: [number, number], pose: Transform) => {
		const geometry = geometryOf(src, [1, 1], canvas, pose)!;
		return { src, geometry, box: pictureBox(geometry) };
	};

	test('the right edge of a full-frame picture', () => {
		const m = cropPose(tf(), lay(W169, [1920, 1080], tf()), 'right', [1536, 500], W169, off);
		expect(m.patch).toEqual({ crop_right: 0.2, scale: 1, pos_x: -0.1, pos_y: 0 });
		const e = edgesOf(W169, [1920, 1080], tf(m.patch));
		expect(Math.abs(e.right - 1536)).toBeLessThanOrEqual(1);
		expect(Math.abs(e.left - 0)).toBeLessThanOrEqual(1);
	});

	test('a width-bound picture is scaled back so its content does not grow', () => {
		const tall: Canvas = { width: 1080, height: 1920, fit: 'contain' };
		const before = edgesOf(tall, [1920, 1080], tf());
		const m = cropPose(tf(), lay(tall, [1920, 1080], tf()), 'left', [270, 960], tall, off);
		expect(m.patch.crop_left).toBe(0.25);
		expect(m.patch.scale).toBe(0.75);
		const e = edgesOf(tall, [1920, 1080], tf(m.patch));
		expect(Math.abs(e.left - 270)).toBeLessThanOrEqual(1);
		expect(Math.abs(e.right - before.right)).toBeLessThanOrEqual(1);
		expect(Math.abs(e.top - before.top)).toBeLessThanOrEqual(1);
	});

	test('a turned picture crops along its own edge', () => {
		const start = tf({ scale: 0.5, rotation: 90 });
		const l = lay(W169, [1920, 1080], start);
		// Turned a quarter clockwise, the picture's top edge faces right.
		const m = cropPose(start, l, 'top', [l.box.cx + 100, l.box.cy], W169, off);
		const after = pictureBox(geometryOf([1920, 1080], [1, 1], W169, tf({ ...start, ...m.patch }))!);
		// The far (bottom) edge stays: it faces left, at cx - h/2 (to `overlay`'s even pixel).
		expect(Math.abs(after.cx - after.h / 2 - (l.box.cx - l.box.h / 2))).toBeLessThanOrEqual(2);
		expect(Math.abs(after.cx + after.h / 2 - (l.box.cx + 100))).toBeLessThanOrEqual(2);
	});

	test('a crop never takes the whole picture', () => {
		const m = cropPose(tf(), lay(W169, [1920, 1080], tf()), 'right', [-500, 500], W169, off);
		expect(m.patch.crop_right).toBe(0.98);
	});

	test('only a contain fit with an unkeyed placement is cropped in place', () => {
		const c = clip('c', 'a');
		expect(croppable(c, W169)).toBe(true);
		expect(croppable(c, { ...W169, fit: 'cover' })).toBe(false);
		expect(croppable(c, { ...W169, fit: 'blur' })).toBe(true);
		expect(croppable({ ...c, channels: [{ prop: 'pos_x', keys: [{ time: 0, value: 0 }] }] }, W169)).toBe(false);
		expect(croppable({ ...c, channels: [{ prop: 'opacity', keys: [{ time: 0, value: 1 }] }] }, W169)).toBe(true);
		// A held stretch is cropped in place; one that moves is not (keeping the picture still moves with it).
		expect(croppable(clip('s', 'a', 0, { scale_x: 1.5 }), W169)).toBe(true);
		const moving: Clip = { ...c, channels: [{ prop: 'scale_y', keys: [{ time: 0, value: 1 }, { time: 1, value: 2 }] }] };
		expect(croppable(moving, W169)).toBe(false);
	});

	test('a stretched picture`s cropped content stays where it was: the shift is stretched with the picture', () => {
		const start = tf({ scale: 0.5, scale_x: 1.6, scale_y: 0.7, rotation: 30 });
		const l = lay(W169, [1920, 1080], start);
		// The left edge, turned: drag it a third of the way in along the picture's own horizontal.
		const along = (d: number): [number, number] => [l.box.cx + d * Math.cos(l.box.angle), l.box.cy + d * Math.sin(l.box.angle)];
		const m = cropPose(start, l, 'left', along(-l.box.w / 6), W169, off);
		const after = pictureBox(geometryOf([1920, 1080], [1, 1], W169, tf({ ...start, ...m.patch }))!);
		// The right edge (the far one) stays to `overlay`'s even pixel, the left lands under the pointer.
		const edge = (b: typeof after, side: number): [number, number] => [b.cx + ((side * b.w) / 2) * Math.cos(b.angle), b.cy + ((side * b.w) / 2) * Math.sin(b.angle)];
		const [rx0, ry0] = edge(l.box, 1);
		const [rx1, ry1] = edge(after, 1);
		expect(Math.hypot(rx1 - rx0, ry1 - ry0)).toBeLessThanOrEqual(2);
		const [lx1, ly1] = edge(after, -1);
		const [px, py] = along(-l.box.w / 6);
		expect(Math.hypot(lx1 - px, ly1 - py)).toBeLessThanOrEqual(2);
		expect(after.h).toBe(l.box.h);
	});
});

test('a gesture that changes nothing writes nothing', () => {
	expect(changed(tf({ pos_x: 0.1 }), { pos_x: 0.1, pos_y: 0 })).toEqual({});
	expect(changed(tf(), { pos_x: 0.1, pos_y: 0 })).toEqual({ pos_x: 0.1 });
});

test('a number the gesture left alone is not written, though the start had more decimals', () => {
	const start = tf({ pos_x: 0.123456, pos_y: -0.0987654, rotation: 12.3456 });
	const box = { cx: 960, cy: 540, w: 480, h: 270, angle: 0 };
	const shifted = movePose(start, box, 192, 30, W169, off, true).patch;
	expect(changed(start, shifted)).toEqual({ pos_x: 0.2235 });
	expect(changed(start, movePose(start, box, 0, 0, W169, off).patch)).toEqual({});
	expect(changed(start, { rotation: 12.35 })).toEqual({});
});

test('cursors turn with the box', () => {
	expect(resizeCursor(0, 0)).toBe('ew-resize');
	expect(resizeCursor(45, 0)).toBe('nwse-resize');
	expect(resizeCursor(0, Math.PI / 2)).toBe('ns-resize');
	expect(resizeCursor(135, 0)).toBe('nesw-resize');
});

test('readouts', () => {
	expect(readout('move', tf({ pos_x: 0.125, pos_y: -0.05 }))).toBe('x 12.5% · y -5%');
	expect(readout('rotate', tf({ rotation: 44.96 }))).toBe('45°');
	expect(readout('crop', tf({ crop_right: 0.2 }), 'right')).toBe('crop right 20%');
	expect(readout('scale', tf({ scale: 0.5, scale_x: 1.5 }))).toBe('50%');
});

test('a gesture never writes the stretch, nor folds it into the scale', () => {
	const pose = tf({ scale: 0.5, scale_x: 1.5, scale_y: 0.8 });
	const box = { cx: 960, cy: 540, w: 720, h: 216, angle: 0 };
	const scaled = scalePose(pose, box, [1320, 540], [1680, 540], off).patch;
	expect(scaled).toEqual({ scale: 1 });
	expect(changed(pose, toBase({ pose, base: pose }, scaled))).toEqual({ scale: 1 });
	expect(Object.keys(changed(pose, toBase({ pose, base: pose }, rotatePose(pose, 30, false).patch)))).toEqual(['rotation']);
	expect(Object.keys(changed(pose, toBase({ pose, base: pose }, movePose(pose, box, 96, 54, W169, off).patch)))).toEqual(['pos_x', 'pos_y']);
});

describe('live behaviours: the box is at the picture, a drag writes the pose', () => {
	const assets = [asset('a', 1920, 1080)];
	// A quarter-turn of a 1 Hz sway at 0.25 s: the picture is 5° off the pose it rides on.
	const swaying: Clip = {
		...clip('s', 'a', 0, { scale: 0.5, pos_x: 0.1, rotation: 10 }),
		behaviors: [
			{ kind: 'sway', amount: 5, speed: 1 },
			{ kind: 'breathe', amount: 0.2, speed: 1 },
			{ kind: 'drift', speed: 0.1, angle: 90 }
		]
	};
	const at = 0.25;
	const [layer] = layersAt({ tracks: [track('v1', [swaying])] }, assets, W169, at);

	test('the layer has the picture and the pose it rides on', () => {
		expect(layer.base).toMatchObject({ scale: 0.5, pos_x: 0.1, pos_y: 0, rotation: 10 });
		expect(layer.pose.rotation).toBeCloseTo(15, 9);
		expect(layer.pose.scale).toBeCloseTo(0.5 * 1.2, 9);
		expect(layer.pose.pos_y).toBeCloseTo(0.025, 9);
		expect(layer.pose.pos_x).toBeCloseTo(0.1, 9);
		expect(layer.box.angle).toBeCloseTo((15 * Math.PI) / 180, 9);
		const plain = layersAt({ tracks: [track('v1', [clip('p', 'a', 0, { scale: 0.5, pos_x: 0.1, rotation: 10 })])] }, assets, W169, at)[0];
		expect(plain.base).toEqual(plain.pose);
	});

	test('what is written puts the picture where the pointer took it, the behaviours on top', () => {
		// Drag the picture 96 px right and 54 px down: the position moves by a twentieth of the frame each way.
		const moved = movePose(layer.pose, layer.box, 96, 54, W169, off).patch;
		expect(moved.pos_x).toBeCloseTo(0.15, 4);
		const written = toBase(layer, moved);
		expect(written.pos_x).toBeCloseTo(0.15, 4);
		expect(written.pos_y).toBeCloseTo(0.05, 4);
		const after: Clip = { ...swaying, transform: { ...swaying.transform!, ...written } };
		const [next] = layersAt({ tracks: [track('v1', [after])] }, assets, W169, at);
		expect(next.pose.pos_x).toBeCloseTo(moved.pos_x!, 3);
		expect(next.pose.pos_y).toBeCloseTo(moved.pos_y!, 3);
		// A turn and a zoom the same way.
		const turned = toBase(layer, rotatePose(layer.pose, 20, false).patch);
		expect(turned.rotation).toBeCloseTo(10 + 20, 2);
		const grown = toBase(layer, { scale: 0.9 });
		expect(grown.scale).toBeCloseTo(0.9 / 1.2, 4);
	});

	test('without behaviours a patch is written as it was', () => {
		const plain = layersAt({ tracks: [track('v1', [clip('p', 'a', 0, { scale: 0.5, pos_x: 0.1 })])] }, assets, W169, at)[0];
		const patch = { pos_x: 0.2, pos_y: -0.05, rotation: 7, scale: 0.7, crop_left: 0.1 };
		expect(toBase(plain, patch)).toEqual(patch);
	});

	test('a clip a behaviour moves is not cropped in place', () => {
		expect(croppable(clip('c', 'a'), W169)).toBe(true);
		expect(croppable({ ...clip('c', 'a'), behaviors: [{ kind: 'sway', amount: 5, speed: 1 }] }, W169)).toBe(false);
		expect(croppable({ ...clip('c', 'a'), behaviors: [{ kind: 'sway', amount: 0, speed: 1 }] }, W169), 'one that moves nothing is not live').toBe(true);
	});
});

// Gestures on an ordinary (unstretched) clip, with snapping on, as they were before the stretch: an edit that changes
// nothing writes nothing, the 100% detent writes exactly 1, a crop handle dragged past the frame writes its crop. (A
// wider package that places every clip in its fit order must keep these.)
describe('gestures on an ordinary clip write what they always did', () => {
	const shot = [asset('a', 1920, 1080)];
	const one = (t: Partial<Transform>, canvas: Canvas = W169) => layersAt({ tracks: [track('v1', [clip('c', 'a', 0, t)])] }, shot, canvas, 1)[0];
	const snapOn = (canvas: Canvas = W169) => ({ on: true, targets: snapTargets(canvas, [], null), threshold: 6 });
	const written = (l: ReturnType<typeof one>, patch: Partial<Transform>) => toBase(l, changed(l.pose, patch));
	const corner = (l: ReturnType<typeof one>): [number, number] => [l.box.cx + l.box.w / 2, l.box.cy + l.box.h / 2];
	const toward = (l: ReturnType<typeof one>, s: number): [number, number] => {
		const c = corner(l);
		return [l.box.cx + (c[0] - l.box.cx) * s, l.box.cy + (c[1] - l.box.cy) * s];
	};

	test('a full-frame clip`s corner released in the 100% detent writes nothing', () => {
		const l = one({});
		const m = scalePose(l.pose, l.box, corner(l), [corner(l)[0] + 4, corner(l)[1] + 2], snapOn());
		expect(m.patch).toEqual({ scale: 1 });
		expect(written(l, m.patch)).toEqual({});
	});

	test('a zoom of 105% dragged back near 100% writes exactly 1, under Contain and under Cover', () => {
		const contain = one({ scale: 1.05 });
		expect(written(contain, scalePose(contain.pose, contain.box, corner(contain), toward(contain, 1.0005 / 1.05), snapOn()).patch)).toEqual({ scale: 1 });
		const tall: Canvas = { width: 1080, height: 1920, fit: 'cover' };
		const cover = one({ scale: 1.05 }, tall);
		expect(written(cover, scalePose(cover.pose, cover.box, corner(cover), toward(cover, 1.0005 / 1.05), snapOn(tall)).patch)).toEqual({ scale: 1 });
	});

	test('a centred picture-in-picture dragged away and back writes nothing', () => {
		// (At 0.4 the overlay's offsets are even, so its box is centred to the pixel; a 0.25 one's is a row high, and a
		// snap to the centre line writes that row, as it always has.)
		const l = one({ scale: 0.4 });
		const away = movePose(l.pose, l.box, 120, 80, W169, snapOn());
		expect(written(l, away.patch)).not.toEqual({});
		const back = movePose(l.pose, l.box, 3, 2, W169, snapOn());
		expect(back.patch).toEqual({ pos_x: 0, pos_y: 0 });
		expect(written(l, back.patch)).toEqual({});
	});

	test('a crop handle dragged past the frame`s edge and let go there writes the crop', () => {
		// 12 CSS px past the left edge of a 1920 px frame drawn about 724 px wide (the harness at 1600x900): 32 canvas px.
		const l = one({ scale: 1.2, crop_left: 0.3 });
		const m = cropPose(l.pose, l, 'left', [-32, l.box.cy], W169, snapOn());
		expect(written(l, m.patch)).toEqual({ pos_x: -0.0485, crop_left: 0.2192 });
	});
});

const snapOn = (canvas: Canvas = W169, threshold = 6): Snapping => ({ on: true, targets: snapTargets(canvas, [], null), threshold });
/** The point of `edge` of `l`'s box `along` px further out, on the box's own axis (whatever its angle). */
const onEdge = (l: Pick<ReturnType<typeof layersAt>[number], 'box'>, edge: Edge, along: number, across = 0): [number, number] => {
	const b = l.box;
	const x = edgeAxis(edge) === 'x';
	const out = edge === 'right' || edge === 'bottom' ? 1 : -1;
	const u: [number, number] = x ? [Math.cos(b.angle), Math.sin(b.angle)] : [-Math.sin(b.angle), Math.cos(b.angle)];
	const v: [number, number] = x ? [-u[1], u[0]] : [u[1], -u[0]];
	const reach = out * ((x ? b.w : b.h) / 2 + along);
	return [b.cx + u[0] * reach + v[0] * across, b.cy + u[1] * reach + v[1] * across];
};

// An edge drag that stretches one of the picture's own axes (`stretchPose`): about the centre as a corner scales, along the
// picture's axis whatever the angle, writing `scale_x` / `scale_y` and nothing else.
describe('an edge stretches one axis of the picture about its centre', () => {
	const shot = [asset('a', 1920, 1080)];
	const one = (t: Partial<Transform>, canvas: Canvas = W169) => layersAt({ tracks: [track('v1', [clip('c', 'a', 0, t)])] }, shot, canvas, 1)[0];
	test('each edge is the axis it lies across: left and right the width, top and bottom the height', () => {
		expect(['left', 'right', 'top', 'bottom'].map((e) => edgeAxis(e as Edge))).toEqual(['x', 'x', 'y', 'y']);
	});

	test('the edge goes where the pointer goes, the opposite edge the same way out: a fifth further is a fifth more', () => {
		const l = one({ scale: 0.5 });
		expect([l.box.w, l.box.h]).toEqual([960, 540]);
		const right = stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', 96), off);
		expect(right.patch).toEqual({ scale_x: 1.2 });
		expect(stretchPose(l.pose, l.box, 'left', onEdge(l, 'left', 0), onEdge(l, 'left', 96), off).patch).toEqual({ scale_x: 1.2 });
		expect(stretchPose(l.pose, l.box, 'bottom', onEdge(l, 'bottom', 0), onEdge(l, 'bottom', 54), off).patch).toEqual({ scale_y: 1.2 });
		expect(stretchPose(l.pose, l.box, 'top', onEdge(l, 'top', 0), onEdge(l, 'top', 54), off).patch).toEqual({ scale_y: 1.2 });
		// In, as well as out; and the pointer's other axis is not read.
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', -240, 300), off).patch).toEqual({ scale_x: 0.5 });
		expect(right.guides).toEqual([]);
		// What is written is the stretch alone, whatever else the pose holds, so a keyed position or zoom is not keyed by it.
		const posed = one({ scale: 0.5, pos_x: 0.1, rotation: 20, crop_left: 0.1 });
		const m = stretchPose(posed.pose, posed.box, 'right', onEdge(posed, 'right', 0), onEdge(posed, 'right', 40), off);
		expect(Object.keys(m.patch)).toEqual(['scale_x']);
		expect(Object.keys(changed(posed.pose, m.patch))).toEqual(['scale_x']);
	});

	test('a held stretch is multiplied, and a press a few pixels off the edge does not jump', () => {
		const l = one({ scale: 0.5, scale_x: 1.5 });
		expect(l.box.w).toBe(1440);
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', 144), off).patch).toEqual({ scale_x: 1.8 });
		const press = onEdge(l, 'right', 3);
		expect(changed(l.pose, stretchPose(l.pose, l.box, 'right', press, press, off).patch)).toEqual({});
		// The other axis of a stretched clip is its own.
		const both = one({ scale: 0.5, scale_x: 1.5, scale_y: 0.8 });
		expect(stretchPose(both.pose, both.box, 'bottom', onEdge(both, 'bottom', 0), onEdge(both, 'bottom', 43.2), off).patch).toEqual({ scale_y: 0.96 });
	});

	test('a turned picture is stretched along its own axis, whatever way the pointer takes', () => {
		const l = one({ scale: 0.5, rotation: 30 });
		const along = stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', 96), off).patch;
		expect(along).toEqual({ scale_x: 1.2 });
		// Straight across its axis: nothing. The same 96 px sideways on the screen reads only its share along the axis.
		expect(changed(l.pose, stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', 0, 200), off).patch)).toEqual({});
		const edge = onEdge(l, 'right', 0);
		const screen = stretchPose(l.pose, l.box, 'right', edge, [edge[0] + 96, edge[1]], off).patch.scale_x!;
		expect(screen).toBeCloseTo(1 + (96 * Math.cos(l.box.angle)) / 480, 3);
		// A quarter turn puts the picture's width on the screen's vertical: moving across the screen changes nothing.
		const quarter = one({ scale: 0.5, rotation: 90 });
		const p = onEdge(quarter, 'right', 0);
		expect(changed(quarter.pose, stretchPose(quarter.pose, quarter.box, 'right', p, [p[0] + 150, p[1]], off).patch)).toEqual({});
		expect(stretchPose(quarter.pose, quarter.box, 'right', p, [p[0], p[1] + 96], off).patch.scale_x).toBeCloseTo(1.2, 3);
	});

	test('the picture the edit leaves has its edge under the pointer, turned or not, and every other side where it was', () => {
		for (const start of [{ scale: 0.5 }, { scale: 0.5, rotation: 30, scale_x: 1.6, scale_y: 0.7 }, { scale: 0.4, rotation: -75, pos_x: 0.1, pos_y: -0.1 }]) {
			for (const edge of ['left', 'right', 'top', 'bottom'] as Edge[]) {
				const l = one(start);
				const to = onEdge(l, edge, 80);
				const m = stretchPose(l.pose, l.box, edge, onEdge(l, edge, 0), to, off);
				const after = pictureBox(ghostGeometry(l, W169, m.patch)!);
				// Its angle and centre are the same (`overlay` rounds to even), the other side the same length, this one as far as the pointer.
				expect(after.angle).toBeCloseTo(l.box.angle, 9);
				expect(Math.hypot(after.cx - l.box.cx, after.cy - l.box.cy)).toBeLessThanOrEqual(2);
				const x = edgeAxis(edge) === 'x';
				expect(Math.abs((x ? after.h : after.w) - (x ? l.box.h : l.box.w))).toBeLessThanOrEqual(2);
				const half = (x ? after.w : after.h) / 2;
				const u = x ? [Math.cos(after.angle), Math.sin(after.angle)] : [-Math.sin(after.angle), Math.cos(after.angle)];
				const out = edge === 'right' || edge === 'bottom' ? 1 : -1;
				const reach = ((to[0] - after.cx) * u[0] + (to[1] - after.cy) * u[1]) * out;
				expect(Math.abs(half - reach), `${JSON.stringify(start)} ${edge}`).toBeLessThanOrEqual(2);
			}
		}
	});

	test('it stops at no stretch (100%): a held one dragged back lands on exactly 1, and Alt (snapping off) leaves it as dragged', () => {
		const l = one({ scale: 0.5, scale_x: 1.3 });
		const half = l.box.w / 2;
		// The pointer where a factor of 1 / 1.3 puts it, four-thousandths over: about 2.5 px from the detent.
		const near = onEdge(l, 'right', half * (1 / 1.3) * 1.004 - half);
		const m = stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), near, snapOn());
		expect(m.patch).toEqual({ scale_x: 1 });
		expect(m.guides).toEqual([]);
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), near, off).patch.scale_x).toBeCloseTo(1.004, 4);
		// Where the picture with no stretch has no box of its own to be at (`stretchRests`), 1 is no stop.
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), near, snapOn(), false).patch.scale_x).toBeCloseTo(1.004, 4);
		// An unstretched clip at the press has nothing to write, snapping or not.
		const plain = one({ scale: 0.5 });
		expect(changed(plain.pose, stretchPose(plain.pose, plain.box, 'right', onEdge(plain, 'right', 0), onEdge(plain, 'right', 2), snapOn()).patch)).toEqual({});
	});

	test('it stops an edge of the bounds on the frame`s lines, the guide on the side it is dragged to', () => {
		const l = one({ scale: 0.5 });
		// The right edge 2 px short of the frame's (1920): the bounds go to x = 1920 and, being about the centre, 0.
		const m = stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), [1918, 540], snapOn());
		expect(m.patch).toEqual({ scale_x: 2 });
		expect(m.guides).toEqual([{ axis: 'x', at: 1920 }]);
		const left = stretchPose(l.pose, l.box, 'left', onEdge(l, 'left', 0), [3, 540], snapOn());
		expect(left.patch).toEqual({ scale_x: 2 });
		expect(left.guides).toEqual([{ axis: 'x', at: 0 }]);
		// The bottom edge to the frame's bottom; the other axis is not drawn on.
		const bottom = stretchPose(l.pose, l.box, 'bottom', onEdge(l, 'bottom', 0), [960, 1077], snapOn());
		expect(bottom.patch).toEqual({ scale_y: 2 });
		expect(bottom.guides).toEqual([{ axis: 'y', at: 1080 }]);
		// Far from any line nothing snaps; out of reach (threshold) it does not either.
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), [1700, 540], snapOn()).guides).toEqual([]);
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), [1890, 540], snapOn(W169, 6)).guides).toEqual([]);
		// Another picture's edge is a target as the corners' are.
		const others = { on: true, targets: snapTargets(W169, [{ cx: 1500, cy: 300, w: 200, h: 100, angle: 0 }], null), threshold: 6 };
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), [1603, 540], others).guides).toEqual([{ axis: 'x', at: 1600 }]);
	});

	test('a turned box stops by its bounds, along its own axis: a quarter turn reaches the horizontal lines', () => {
		const l = one({ scale: 0.5, rotation: 90 });
		expect(l.box.angle).toBeCloseTo(Math.PI / 2, 9);
		// Its width is on the screen's vertical now: dragging its right edge down 2 px short of the frame's bottom.
		const m = stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), [960, 1078], snapOn());
		expect(m.patch.scale_x).toBeCloseTo(540 / 480, 4);
		expect(m.guides).toEqual([{ axis: 'y', at: 1080 }]);
		// The lines across its axis cannot be reached by it.
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), [1913, 540], snapOn()).guides.filter((g) => g.axis === 'x')).toEqual([]);
	});

	test('it is held to what the engine takes, and a pointer taken across the centre leaves the least', () => {
		const l = one({ scale: 0.5 });
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', 1e6), off).patch).toEqual({ scale_x: MAX_STRETCH });
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', -2000), off).patch).toEqual({ scale_x: MIN_STRETCH });
		expect(stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', -479.9), off).patch.scale_x).toBe(MIN_STRETCH);
		// A press on the centre (a box too small to have an edge to take) has no factor to apply.
		expect(stretchPose(l.pose, l.box, 'right', [l.box.cx, l.box.cy], [l.box.cx + 300, l.box.cy], off).patch).toEqual({});
	});

	test('the stretch is written at 4 decimals, only when it differs from the start, as the other numbers are', () => {
		const start = tf({ scale: 0.5, scale_x: 1.23456 });
		expect(changed(start, { scale_x: 1.2346 })).toEqual({});
		expect(changed(start, { scale_x: 1.5 })).toEqual({ scale_x: 1.5 });
		expect(changed(tf({ scale: 0.5 }), { scale_x: 1 })).toEqual({});
		const l = one({ scale: 0.5 });
		const m = stretchPose(l.pose, l.box, 'right', onEdge(l, 'right', 0), onEdge(l, 'right', 100.123456), off).patch.scale_x!;
		expect(m).toBe(Math.round(m * 1e4) / 1e4);
	});

	test('a keyed axis is keyed at the playhead by the edit, and the ghost poses the clip so', () => {
		const keyed: Clip = { ...clip('k', 'a'), channels: [{ prop: 'scale_x', keys: [{ time: 0, value: 1 }, { time: 4, value: 2 }] }] };
		const posed = posedClip(keyed, 1, { scale_x: 3 });
		expect(posed.channels?.find((c) => c.prop === 'scale_x')?.keys.map((k) => [k.time, k.value])).toEqual([
			[0, 1],
			[1, 3],
			[4, 2]
		]);
		expect(posed.transform?.scale_x).toBe(1);
		// An axis that is not keyed is set, and the other axis's keys are untouched.
		const mixed = posedClip(keyed, 1, { scale_y: 0.5 });
		expect(mixed.transform?.scale_y).toBe(0.5);
		expect(mixed.channels?.map((c) => c.prop)).toEqual(['scale_x']);
	});

	test('the readout names the number as the Inspector does', () => {
		expect(readout('stretch', tf({ scale_x: 1.5 }), 'right')).toBe('Scale X 150%');
		expect(readout('stretch', tf({ scale_y: 0.8 }), 'top')).toBe('Scale Y 80%');
		expect(readout('stretch', tf(), 'left')).toBe('Scale X 100%');
	});

	test('the primary modifier is Command on a Mac and Ctrl elsewhere, never the other', () => {
		expect(primaryHeld({ ctrlKey: false, metaKey: true }, 'mac')).toBe(true);
		expect(primaryHeld({ ctrlKey: true, metaKey: false }, 'mac')).toBe(false);
		expect(primaryHeld({ ctrlKey: true, metaKey: false }, 'other')).toBe(true);
		expect(primaryHeld({ ctrlKey: false, metaKey: true }, 'other')).toBe(false);
	});

	test('a press on an edge decides from its own modifier: where it can crop, only the primary one stretches it', () => {
		const plain = { ctrlKey: false, metaKey: false };
		const ctrl = { ctrlKey: true, metaKey: false };
		// A Ctrl heard once and never let go (the listeners were away for a play or a proposal's preview) leaves the grips
		// looking held; the press carries its own modifiers, and a plain one on a croppable clip crops.
		expect(edgePress(true, true, primaryHeld(plain, 'other'))).toBe('crop');
		expect(edgePress(true, true, primaryHeld(ctrl, 'other'))).toBe('stretch');
		expect(edgePress(true, true, primaryHeld(ctrl, 'mac'))).toBe('crop');
		// Where an edge cannot crop it stretches, modifier or not; where it cannot stretch it crops.
		expect(edgePress(false, true, false)).toBe('stretch');
		expect(edgePress(false, true, true)).toBe('stretch');
		expect(edgePress(true, false, true)).toBe('crop');
		expect(edgePress(true, false, false)).toBe('crop');
	});

	test('the grips are drawn hollow to crop, solid to stretch, the primary modifier turning one into the other, none where neither', () => {
		expect(edgeLook(true, true, false)).toBe('crop');
		expect(edgeLook(true, true, true)).toBe('stretch');
		expect(edgeLook(true, false, true)).toBe('crop');
		expect(edgeLook(false, true, false)).toBe('stretch');
		expect(edgeLook(false, true, true)).toBe('stretch');
		expect(edgeLook(false, false, true)).toBeNull();
		expect(edgeLook(false, false, false)).toBeNull();
	});
});

// Where the box is the picture's own extent an edge of it can be stretched (`stretchReach`).
describe('an edge is offered where the box is the picture, and not where the stretch would send it off', () => {
	const shot = [asset('a', 1920, 1080)];
	const tall: Canvas = { width: 1080, height: 1920, fit: 'cover' };
	const one = (t: Partial<Transform>, canvas: Canvas = W169) => layersAt({ tracks: [track('v1', [clip('c', 'a', 0, t)])] }, shot, canvas, 1)[0];

	test('under Contain, whatever the zoom, turn and stretch', () => {
		for (const t of [{}, { scale: 0.5 }, { scale: 0.4, pos_x: 0.2, rotation: 33 }, { scale: 1.25 }, { scale: 0.5, scale_x: 1.6, scale_y: 0.7, rotation: 30 }, { scale: 2, scale_x: 0.3 }]) {
			expect(stretchReach(one(t), W169), JSON.stringify(t)).toBe(true);
		}
		const blur: Canvas = { ...W169, fit: 'blur' };
		expect(stretchReach(one({ scale: 0.5 }, blur), blur)).toBe(true);
		// A letterboxed picture: its box is the picture, not the frame.
		const box: Canvas = { width: 1080, height: 1920, fit: 'contain' };
		expect(stretchReach(one({}, box), box)).toBe(true);
	});

	test('a stretch at the most or the least still has an edge to drag, the probe going the other way', () => {
		expect(stretchReach(one({ scale: 0.4, scale_x: MAX_STRETCH }), W169)).toBe(true);
		expect(stretchReach(one({ scale: 0.4, scale_y: 0.05 }), W169)).toBe(true);
	});

	test('under Fill & crop a picture that overflows has the frame for a box until it is stretched', () => {
		// 16:9 in a 9:16 frame: the box is the 1080x1920 window, the stretched picture the 3413-wide cover.
		const plain = one({}, tall);
		expect([plain.box.w, plain.box.h]).toEqual([1080, 1920]);
		expect(stretchReach(plain, tall)).toBe(false);
		expect(stretchReach(one({ scale: 0.6 }, tall), tall)).toBe(false);
		const stretched = one({ scale_x: 1.5 }, tall);
		expect(stretched.box.w).toBeGreaterThan(3413);
		expect(stretchReach(stretched, tall)).toBe(true);
		// A picture the frame is the shape of has nothing hanging over it: the window is the picture.
		const cover: Canvas = { ...W169, fit: 'cover' };
		expect(stretchReach(one({}, cover), cover)).toBe(true);
	});

	test('no stretch is a place to stop only where the unstretched picture has its box: not under an overflowing Fill & crop frame', () => {
		// 16:9 in a 9:16 frame with a held stretch of 150% across: the box at 100% would be the frame's window.
		const l = one({ scale_x: 1.5 }, tall);
		expect(l.box.w).toBeGreaterThan(3413);
		expect(stretchRests(l, tall, 'right')).toBe(false);
		expect(stretchRests(one({ scale_x: 0.5 }, tall), tall, 'left')).toBe(false);
		const near = (e: Edge) => [onEdge(l, e, 0), onEdge(l, e, (l.box.w / 2) * (1 / 1.5) * 1.002 - l.box.w / 2)] as const;
		const [pressed, at] = near('right');
		const snapped = stretchPose(l.pose, l.box, 'right', pressed, at, snapOn(tall), stretchRests(l, tall, 'right'));
		expect(snapped.patch.scale_x).toBeCloseTo(1.002, 4);
		expect(stretchPose(l.pose, l.box, 'right', pressed, at, snapOn(tall)).patch.scale_x).toBe(1);
		// The other axis held stretched keeps the fit order at 1, so the box follows; so does everything under Contain.
		expect(stretchRests(one({ scale_x: 1.5, scale_y: 1.5 }, tall), tall, 'right')).toBe(true);
		expect(stretchRests(one({ scale: 0.5, scale_x: 1.3 }), W169, 'right')).toBe(true);
		expect(stretchRests(one({ scale: 0.5, scale_x: 1.3, rotation: 30 }), W169, 'top')).toBe(true);
		const cover: Canvas = { ...W169, fit: 'cover' };
		expect(stretchRests(one({ scale_x: 1.5 }, cover), cover, 'left')).toBe(true);
	});

	test('the Inspector says the first stretch is set in its rows where, and only where, the clip has no edge to be stretched by', () => {
		const cover: Canvas = { ...W169, fit: 'cover' };
		const cases: [Partial<Transform>, Canvas][] = [
			[{}, tall],
			[{ scale: 0.6 }, tall],
			[{ scale_x: 1.5 }, tall],
			[{ scale_x: 1.5, scale_y: 0.7 }, tall],
			[{}, cover],
			[{ scale: 0.5, scale_x: 1.4 }, W169],
			[{}, W169],
			[{ scale: 2 }, { ...W169, fit: 'blur' }]
		];
		for (const [t, canvas] of cases) {
			const stretched = t.scale_x !== undefined || t.scale_y !== undefined;
			const layer = one(t, canvas);
			const c = clip('c', 'a', 0, t);
			// Unstretched clips: it is the answer `stretchReach` gives for the clip as it is drawn.
			if (!stretched) expect(stretchStartsInRows(c, shot, canvas), JSON.stringify([t, canvas.fit])).toBe(!stretchReach(layer, canvas));
			else expect(stretchStartsInRows(c, shot, canvas), JSON.stringify([t, canvas.fit])).toBe(false);
		}
		expect(stretchStartsInRows(clip('c', 'a', 0, {}), shot, tall)).toBe(true);
		// A key at 1 throughout draws nothing, so it is no stretch; a clip with no picture has no box to ask about.
		const flat: Clip = { ...clip('f', 'a', 0, {}), channels: [{ prop: 'scale_x', keys: [{ time: 0, value: 1 }, { time: 2, value: 1 }] }] };
		expect(stretchStartsInRows(flat, shot, tall)).toBe(true);
		expect(stretchStartsInRows(clip('n', 'gone', 0, {}), shot, tall)).toBe(false);
	});

	test('a number that is keyed, or a behaviour, does not take the edge away', () => {
		const keyed: Clip = { ...clip('k', 'a', 0, { scale: 0.5 }), channels: [{ prop: 'scale_x', keys: [{ time: 0, value: 1 }, { time: 2, value: 2 }] }] };
		const [l] = layersAt({ tracks: [track('v1', [keyed])] }, shot, W169, 1);
		expect(stretchReach(l, W169)).toBe(true);
		const swaying: Clip = { ...clip('s', 'a', 0, { scale: 0.5 }), behaviors: [{ kind: 'sway', amount: 5, speed: 1 }] };
		const [b] = layersAt({ tracks: [track('v1', [swaying])] }, shot, W169, 0.25);
		expect(stretchReach(b, W169)).toBe(true);
	});
});

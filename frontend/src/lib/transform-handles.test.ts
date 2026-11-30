import { describe, expect, test } from 'bun:test';
import {
	changed,
	contains,
	croppable,
	cropPose,
	geometryOf,
	layersAt,
	movePose,
	otherBoxes,
	pictureBox,
	readout,
	renderCanvas,
	resizeCursor,
	rotatePose,
	scalePose,
	snapTargets,
	sweep,
	toBase,
	topLayerAt,
	ghostGeometry,
	posedClip,
	handleSpots,
	dragStep,
	CORNER_SIGNS,
	type Box,
	type Canvas,
	type Snapping
} from './transform-handles';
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
		// Unstretched, a clip is placed in its order too: the zoom in is the fit's own `scale`, one stage.
		const [plain] = layersAt({ tracks: [track('v1', [clip('p', 'a', 0, { scale: 1.25 })])] }, assets169, W169, 1);
		expect([plain.placement.order, plain.geometry.stages.map((s) => s.scaled)]).toEqual(['folded', [[2400, 1350]]]);
		// A 16:9 picture under a 9:16 Cover frame zoomed to 0.6 is the whole cover times the zoom (`fit_scale(1080, 1920,
		// 0.6, increase)`: 2048x1152), not the frame's window times it (648x1152), and is found anywhere on it.
		const [wide] = layersAt({ tracks: [track('v1', [clip('w', 'a', 0, { scale: 0.6 })])] }, assets169, tall, 1);
		expect([wide.placement.order, wide.box.w, wide.box.h]).toEqual(['uncropped', 2048, 1152]);
		expect(topLayerAt([wide], 40, 960)?.clip.id).toBe('w');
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

describe('handles are drawn where they can be reached', () => {
	const frame: [number, number] = [1000, 500];
	const near = (a: [number, number] | null, b: [number, number]) => {
		expect(a).not.toBeNull();
		expect(Math.hypot(a![0] - b[0], a![1] - b[1])).toBeLessThan(1e-9);
	};
	const cornerOf = (b: Box, [sx, sy]: readonly [number, number]): [number, number] => [
		b.cx + ((sx * b.w) / 2) * Math.cos(b.angle) - ((sy * b.h) / 2) * Math.sin(b.angle),
		b.cy + ((sx * b.w) / 2) * Math.sin(b.angle) + ((sy * b.h) / 2) * Math.cos(b.angle)
	];

	test('a box inside the frame has its handles where they belong', () => {
		const b: Box = { cx: 500, cy: 250, w: 400, h: 200, angle: 0 };
		const s = handleSpots(b, frame, 30, 20);
		CORNER_SIGNS.forEach((sign, i) => near(s.corners[i], cornerOf(b, sign)));
		near(s.edges.left, [300, 250]);
		near(s.edges.bottom, [500, 350]);
		near(s.knob, [500, 120]);
		expect(s.stem).toBe(true);
		// Turned, too: the corners are the box's own, the knob above its turned top edge.
		const t: Box = { ...b, angle: Math.PI / 6 };
		const ts = handleSpots(t, frame, 30, 20);
		CORNER_SIGNS.forEach((sign, i) => near(ts.corners[i], cornerOf(t, sign)));
		near(ts.knob, [500 + 130 * Math.sin(Math.PI / 6), 250 - 130 * Math.cos(Math.PI / 6)]);
	});

	test('a box partly off the frame: its corners slide in along their diagonals, its edges along themselves', () => {
		const b: Box = { cx: 900, cy: 250, w: 400, h: 200, angle: 0 };
		const s = handleSpots(b, frame, 30, 20);
		// The right corners (1100, 150) and (1100, 350) are off: the diagonals from (900, 250) cross x = 1000 halfway.
		near(s.corners[1], [1000, 200]);
		near(s.corners[3], [1000, 300]);
		near(s.corners[0], [700, 150]);
		// The right edge is wholly off; the top edge's midpoint is on.
		expect(s.edges.right).toBeNull();
		near(s.edges.top, [900, 150]);
		// A box whose top edge's middle is off: the handle is the point of the edge on the frame nearest it.
		const high: Box = { cx: 1050, cy: 250, w: 400, h: 200, angle: 0 };
		near(handleSpots(high, frame, 30, 20).edges.top, [1000, 150]);
	});

	test('a box covering the whole frame: every handle on the frame`s edge, the knob just past the top', () => {
		const b: Box = { cx: 500, cy: 250, w: 3000, h: 2000, angle: 0 };
		const s = handleSpots(b, frame, 30, 20);
		// The diagonal to (2000, 1250) leaves the frame through its bottom edge first.
		near(s.corners[3], [875, 500]);
		near(s.corners[0], [125, 0]);
		for (const e of ['left', 'right', 'top', 'bottom'] as const) expect(s.edges[e]).toBeNull();
		near(s.knob, [500, -20]);
		expect(s.stem).toBe(false);
		// Turned 30 degrees: each clamped corner is on its own half-diagonal, inside the frame.
		const t: Box = { ...b, angle: Math.PI / 6 };
		const ts = handleSpots(t, frame, 30, 20);
		CORNER_SIGNS.forEach((sign, i) => {
			const c = ts.corners[i]!;
			const full = cornerOf(t, sign);
			const cross = (c[0] - t.cx) * (full[1] - t.cy) - (c[1] - t.cy) * (full[0] - t.cx);
			expect(Math.abs(cross)).toBeLessThan(1e-6);
			expect(c[0] >= -1e-9 && c[0] <= 1000 + 1e-9 && c[1] >= -1e-9 && c[1] <= 500 + 1e-9).toBe(true);
		});
		// A box whose centre is off the frame and whose half-diagonal never crosses it has no handle there.
		const away: Box = { cx: 1500, cy: 250, w: 200, h: 100, angle: 0 };
		expect(handleSpots(away, frame, 30, 20).corners.every((c) => c === null)).toBe(true);
	});

	test('a clamped corner zooms as the true one: a drag of it by d is a drag of the corner by d over its share', () => {
		const start = tf({ scale: 1.2 });
		const b: Box = { cx: 500, cy: 250, w: 3000, h: 2000, angle: Math.PI / 9 };
		const spot = handleSpots(b, frame, 30, 20).corners[3]!;
		const full = cornerOf(b, CORNER_SIGNS[3]);
		const t = Math.hypot(spot[0] - b.cx, spot[1] - b.cy) / Math.hypot(full[0] - b.cx, full[1] - b.cy);
		const d: [number, number] = [37, -12];
		const clamped = scalePose(start, b, spot, [spot[0] + d[0], spot[1] + d[1]], off);
		const truly = scalePose(start, b, full, [full[0] + d[0] / t, full[1] + d[1] / t], off);
		expect(clamped.patch.scale).toBe(truly.patch.scale);
	});

	test('a clamped crop handle crops as the edge`s middle: the opposite edge stays', () => {
		const lay = (pose: Transform) => {
			const geometry = geometryOf([1920, 1080], [1, 1], W169, pose)!;
			return { src: [1920, 1080] as [number, number], geometry, box: pictureBox(geometry) };
		};
		// Half size, low: the left edge runs from y 918 to 1458, its middle (1188) under the frame's bottom.
		const start = tf({ scale: 0.5, pos_y: 0.6 });
		const l = lay(start);
		const spot = handleSpots(l.box, [1920, 1080], 30, 20).edges.left!;
		const middle: [number, number] = [l.box.cx - l.box.w / 2, l.box.cy];
		expect([spot[0], spot[1], middle[1]]).toEqual([middle[0], 1080, 1188]);
		const a = cropPose(start, l, 'left', [spot[0] + 100, spot[1] - 50], W169, off);
		const b = cropPose(start, l, 'left', [middle[0] + 100, middle[1]], W169, off);
		expect(a.patch).toEqual(b.patch);
		const after = pictureBox(geometryOf([1920, 1080], [1, 1], W169, tf({ ...start, ...a.patch }))!);
		expect(Math.abs(after.cx + after.w / 2 - (l.box.cx + l.box.w / 2))).toBeLessThanOrEqual(2);
	});
});

describe('a gesture that changes the fit order snaps against the box it leaves', () => {
	// A 16:9 shot under a 9:16 Fill & crop frame: centred at 100% it is the frame's window (1080x1920); moved or zoomed, the
	// whole cover (3413x1920 at 100%).
	const tall: Canvas = { width: 1080, height: 1920, fit: 'cover' };
	const shot = [asset('a', 1920, 1080)];
	const layerOf = (t: Partial<Transform>) => layersAt({ tracks: [track('v1', [clip('c', 'a', 0, t)])] }, shot, tall, 1)[0];
	const snapOn = (others: Box[] = []) => ({ on: true, targets: snapTargets(tall, others, null), threshold: 6 });
	const free = { on: false, targets: { xs: [], ys: [] }, threshold: 6 };
	const edgeOf = (b: Box) => b.cx - b.w / 2;
	const zoom = (l: ReturnType<typeof layerOf>) => {
		const corner: [number, number] = [l.box.cx + l.box.w / 2, l.box.cy + l.box.h / 2];
		const toward = (s: number): [number, number] => [l.box.cx + (corner[0] - l.box.cx) * s, l.box.cy + (corner[1] - l.box.cy) * s];
		return { g: { kind: 'scale' as const, layer: l, from: corner, last: corner, swept: 0 }, toward };
	};

	test('fitted to uncropped: a zoom past 100% is the whole cover, and snaps by the cover`s edge', () => {
		const l = layerOf({});
		expect([l.box.w, l.box.h]).toEqual([1080, 1920]);
		const { g, toward } = zoom(l);
		const loose = dragStep(g, toward(1.05), tall, free, false);
		expect([loose.patch.scale, loose.ghost!.w, loose.ghost!.h]).toEqual([1.05, 3584, 2016]);
		// Another picture's edge 3 px left of the cover's left edge: the zoom snaps it there (by the window's extents it
		// was 1200 px away).
		const other: Box = { cx: edgeOf(loose.ghost!) - 3 - 50, cy: 960, w: 100, h: 100, angle: 0 };
		const step = dragStep(g, toward(1.05), tall, snapOn([other]), false);
		expect(step.guides).toEqual([{ axis: 'x', at: edgeOf(loose.ghost!) - 3 }]);
		expect(Math.abs(edgeOf(step.ghost!) - (edgeOf(loose.ghost!) - 3))).toBeLessThanOrEqual(1);
	});

	test('uncropped to fitted: zoomed back to 100% the clip is the window again', () => {
		const l = layerOf({ scale: 1.05 });
		expect(l.box.w).toBe(3584);
		const { g, toward } = zoom(l);
		// At exactly 100% the clip is fitted: the 1080x1920 window; at 102% still the cover.
		const back = dragStep(g, toward(1 / 1.05), tall, free, false);
		expect([back.patch.scale, back.ghost!.w, back.ghost!.h]).toEqual([1, 1080, 1920]);
		const loose = dragStep(g, toward(1.02 / 1.05), tall, free, false);
		expect([loose.patch.scale, loose.ghost!.w]).toEqual([1.02, 3481]);
		// At 100.2% the cover's top and bottom edges are 2 px past the frame's: they snap there, judged on the cover.
		const step = dragStep(g, toward(1.002 / 1.05), tall, snapOn(), false);
		expect(step.guides.map((gd) => gd.axis)).toEqual(['y']);
		expect(step.ghost!.w).toBeGreaterThan(3000);
		expect(Math.abs(step.ghost!.cy - step.ghost!.h / 2)).toBeLessThanOrEqual(1);
	});

	test('fitted to uncropped and back by a move: the cover`s edge snaps, and a snap that lands in the window is dropped', () => {
		const l = layerOf({});
		// Moved 1169.5 px right the cover's left edge is 3 px past the frame's: it snaps there (the window's edge, at
		// 1169.5, is near nothing).
		const step = dragStep({ kind: 'move', layer: l, from: [540, 960], last: [540, 960], swept: 0 }, [540 + 1169.5, 960], tall, snapOn(), false);
		expect(step.guides).toContainEqual({ axis: 'x', at: 0 });
		expect(step.ghost!.w).toBe(3413);
		expect(Math.abs(edgeOf(step.ghost!))).toBeLessThanOrEqual(1);
		// Moved back exactly, it is the window again.
		const moved = layerOf({ pos_x: 0.1 });
		expect(moved.box.w).toBe(3413);
		const back = dragStep({ kind: 'move', layer: moved, from: [moved.box.cx, 960], last: [moved.box.cx, 960], swept: 0 }, [moved.box.cx - 108, 960], tall, free, false);
		expect([back.patch.pos_x, back.ghost!.w]).toEqual([0, 1080]);
		// A target where that move would take the cover's edge (-1166) draws the snap to it; there the clip is the window,
		// whose edge is at 0: the snap is dropped, and the clip stays where the pointer has it (still the cover).
		const other: Box = { cx: -1166 - 50, cy: 960, w: 100, h: 100, angle: 0 };
		const near = dragStep({ kind: 'move', layer: moved, from: [moved.box.cx, 960], last: [moved.box.cx, 960], swept: 0 }, [moved.box.cx - 106, 960], tall, snapOn([other]), false);
		expect(near.guides.some((gd) => gd.axis === 'x')).toBe(false);
		expect([near.patch.pos_x, near.ghost!.w]).toEqual([Math.round((0.1 - 106 / 1080) * 1e4) / 1e4, 3413]);
	});
});

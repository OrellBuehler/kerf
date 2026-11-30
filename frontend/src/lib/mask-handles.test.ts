import { describe, expect, test } from 'bun:test';
import {
	coverOverflows,
	edgeMask,
	featherKnob,
	featherMask,
	heldScale,
	maskBox,
	maskFrame,
	maskReadout,
	maskRefusal,
	maskWrite,
	moveMask,
	shapeDistance,
	toFraction,
	type MaskSnap
} from './mask-handles';
import { geometryOf, layersAt, pictureBox, type Canvas } from './transform-handles';
import { DEFAULT_MASK, DEFAULT_TRANSFORM, type Asset, type Clip, type Mask, type Timeline, type Transform } from './types';

const tf = (t: Partial<Transform> = {}): Transform => ({ ...DEFAULT_TRANSFORM, ...t });
const mask = (m: Partial<Mask> = {}): Mask => ({ ...DEFAULT_MASK, ...m });
const clip = (extra: Partial<Clip> = {}): Clip => ({
	id: 'c',
	asset_id: 'a',
	source_in: 0,
	source_out: 10,
	timeline_start: 0,
	volume: 1,
	fade_in: 0,
	fade_out: 0,
	transform: tf(),
	...extra
});
const W169: Canvas = { width: 1920, height: 1080, fit: 'contain' };
const off: MaskSnap = { on: false, threshold: [0, 0] };
const on: MaskSnap = { on: true, threshold: [0.01, 0.01] };
const near = (a: number, b: number, eps = 1e-9) => expect(Math.abs(a - b)).toBeLessThanOrEqual(eps);

describe('the frame a mask is a fraction of', () => {
	test('a letterboxed identity layer is padded to the canvas before the mask: the frame is the whole canvas', () => {
		const g = geometryOf([1080, 1920], [1, 1], W169, tf())!;
		expect(g.matte).toBe(true);
		expect(maskFrame(g)).toEqual({ cx: 960, cy: 540, w: 1920, h: 1080, angle: 0 });
		// The picture box the transform handles draw is the letterboxed picture, not the mask's frame.
		expect(pictureBox(g).w).toBeLessThan(1920);
	});

	test('a moved and scaled picture carries its mask: the frame is the picture box', () => {
		const g = geometryOf([1920, 1080], [1, 1], W169, tf({ scale: 0.5, pos_x: 0.1, pos_y: -0.2 }))!;
		expect(maskFrame(g)).toEqual(pictureBox(g));
		const frame = maskFrame(g);
		expect([frame.w, frame.h]).toEqual([960, 540]);
		// The mask centre at a quarter of the picture is a quarter of the way across the picture, wherever it was moved.
		const b = maskBox(frame, mask({ x: 0.25, y: 0.5, width: 0.2, height: 0.4 }));
		near(b.cx, frame.cx - frame.w / 4);
		near(b.cy, frame.cy);
		expect([b.w, b.h]).toEqual([192, 216]);
	});

	test('a cropped picture: the fractions are of what the crop kept, fitted', () => {
		const g = geometryOf([1920, 1080], [1, 1], W169, tf({ crop_left: 0.25, crop_right: 0.25 }))!;
		const frame = maskFrame(g);
		// Half the width kept, fitted to the height: a 960 x 1080 window drawn at 960 x 1080.
		expect([frame.w, frame.h]).toEqual([960, 1080]);
		near(frame.cx, 960);
	});

	test('a turned picture turns its mask about the picture centre', () => {
		const g = geometryOf([1920, 1080], [1, 1], W169, tf({ rotation: 90, scale: 0.5 }))!;
		const frame = maskFrame(g);
		expect(frame.angle).toBe(Math.PI / 2);
		// A mask on the right of the picture is below its centre once the picture is turned a quarter clockwise.
		const b = maskBox(frame, mask({ x: 1, y: 0.5 }));
		near(b.cx, frame.cx, 1e-6);
		near(b.cy, frame.cy + frame.w / 2, 1e-6);
		// And the pointer there reads back as the mask's own fractions.
		const [u, v] = toFraction(frame, b.cx, b.cy);
		near(u, 1, 1e-9);
		near(v, 0.5, 1e-9);
	});

	test('a Fill & crop frame: the cover is cut to the canvas first, the mask is of that', () => {
		const cover: Canvas = { width: 1080, height: 1920, fit: 'cover' };
		const g = geometryOf([1920, 1080], [1, 1], cover, tf({ scale: 0.8 }))!;
		const frame = maskFrame(g);
		expect([frame.w, frame.h]).toEqual([Math.trunc(1080 * 0.8), Math.trunc(1920 * 0.8)]);
	});

	test('a layer at the playhead has a frame drawn from its picture, behaviours included', () => {
		const asset: Asset = {
			id: 'a',
			path: '/a.mp4',
			name: 'a.mp4',
			duration: 60,
			imported_at: '',
			streams: [{ index: 0, kind: 'video', codec: 'h264', width: 1920, height: 1080, pix_fmt: 'yuv420p' }]
		};
		const tl: Timeline = { tracks: [{ id: 'v1', kind: 'video', name: 'V1', clips: [clip({ transform: tf({ scale: 0.5 }), mask: mask() })] }] };
		const [layer] = layersAt(tl, [asset], W169, 1);
		expect(maskFrame(layer.geometry)).toEqual(layer.box);
	});
});

describe('the shape as the engine measures it', () => {
	test('1 on the edge, 0 at the centre; a rectangle takes the larger axis, an ellipse the hypotenuse', () => {
		const r = mask({ x: 0.5, y: 0.5, width: 0.4, height: 0.2 });
		expect(shapeDistance(r, 0.7, 0.5)).toBeCloseTo(1, 12);
		expect(shapeDistance(r, 0.5, 0.6)).toBeCloseTo(1, 12);
		expect(shapeDistance(r, 0.7, 0.6)).toBeCloseTo(1, 12);
		expect(shapeDistance({ ...r, shape: 'ellipse' }, 0.7, 0.6)).toBeCloseTo(Math.SQRT2, 12);
		expect(shapeDistance(r, 0.5, 0.5)).toBe(0);
	});

	test('the feather knob sits where the mask is fully kept, 1 - feather out, for both shapes', () => {
		for (const shape of ['rect', 'ellipse'] as const) {
			for (const feather of [0, 0.15, 0.6, 1]) {
				const m = mask({ shape, x: 0.4, y: 0.6, width: 0.5, height: 0.3, feather });
				const [u, v] = featherKnob(m);
				expect(shapeDistance(m, u, v)).toBeCloseTo(1 - feather, 12);
				expect(u).toBeGreaterThanOrEqual(m.x);
				expect(v).toBeLessThanOrEqual(m.y);
			}
		}
	});
});

describe('gestures', () => {
	test('a move adds the pointer travel, held to the picture; Shift keeps to the axis moved most along', () => {
		expect(moveMask(mask(), 0.1, -0.05, off).patch).toEqual({ x: 0.6, y: 0.45 });
		expect(moveMask(mask(), 0.8, 0, off).patch).toEqual({ x: 1, y: 0.5 });
		expect(moveMask(mask(), 0.1, 0.04, off, true).patch).toEqual({ x: 0.6, y: 0.5 });
		expect(moveMask(mask(), 0.01, -0.2, off, true).patch).toEqual({ x: 0.5, y: 0.3 });
	});

	test('a move snaps an edge or the centre onto the picture`s edges and centre lines', () => {
		// Width 0.5: its left edge is 0.004 from the picture's left edge after the move.
		const got = moveMask(mask({ x: 0.5 }), -0.246, 0.3, on);
		expect(got.patch.x).toBe(0.25);
		expect(got.guides).toEqual([{ axis: 'x', at: 0 }]);
		expect(moveMask(mask(), -0.246, 0.3, off).patch.x).toBe(0.254);
	});

	test('an edge follows the pointer and the opposite edge stays', () => {
		const m = mask({ x: 0.5, width: 0.4 });
		expect(edgeMask(m, 'right', [0.9, 0.5], off).patch).toEqual({ width: 0.6, x: 0.6 });
		expect(edgeMask(m, 'left', [0.1, 0.5], off).patch).toEqual({ width: 0.6, x: 0.4 });
		const t = mask({ y: 0.5, height: 0.2 });
		expect(edgeMask(t, 'top', [0.5, 0.2], off).patch).toEqual({ height: 0.4, y: 0.4 });
		expect(edgeMask(t, 'bottom', [0.5, 0.8], off).patch).toEqual({ height: 0.4, y: 0.6 });
	});

	test('Shift sizes about the centre; a side never goes under the engine`s smallest nor flips', () => {
		const m = mask({ x: 0.5, width: 0.4 });
		expect(edgeMask(m, 'right', [0.8, 0.5], off, true).patch).toEqual({ width: 0.6, x: 0.5 });
		// Dragged past the opposite edge: the smallest side, the left edge where it was.
		expect(edgeMask(m, 'right', [0.1, 0.5], off).patch).toEqual({ width: 0.01, x: 0.305 });
		expect(edgeMask(m, 'right', [0.1, 0.5], off, true).patch).toEqual({ width: 0.01, x: 0.5 });
		// Far out: the largest side, the centre held to the picture.
		expect(edgeMask(m, 'right', [9, 0.5], off).patch).toEqual({ width: 2, x: 1 });
	});

	test('an edge snaps to the picture`s centre line', () => {
		const got = edgeMask(mask({ x: 0.3, width: 0.2 }), 'right', [0.495, 0.5], on);
		expect(got.patch).toEqual({ width: 0.3, x: 0.35 });
		expect(got.guides).toEqual([{ axis: 'x', at: 0.5 }]);
	});

	test('the feather follows the pointer from where the press began, held to 0..1, snapping to a hard edge', () => {
		const m = mask({ x: 0.5, y: 0.5, width: 0.4, height: 0.4, feather: 0.2 });
		const knob = featherKnob(m);
		// Pressed a little off the knob: nothing moves until the pointer does.
		const off3: [number, number] = [knob[0] + 0.01, knob[1]];
		expect(featherMask(m, off3, off3, off).patch.feather).toBe(0.2);
		// Towards the centre is softer; out to the edge is hard.
		expect(featherMask(m, knob, [0.5 + 0.1, 0.5 - 0.1], off).patch.feather).toBeCloseTo(0.5, 9);
		expect(featherMask(m, knob, [0.5, 0.5], off).patch.feather).toBe(1);
		expect(featherMask(m, knob, [0.95, 0.05], off).patch.feather).toBe(0);
		expect(featherMask(m, knob, [0.5 + 0.199, 0.5 - 0.199], off).patch.feather).toBe(0.005);
		expect(featherMask(m, knob, [0.5 + 0.199, 0.5 - 0.199], on).patch.feather).toBe(0);
	});
});

describe('what is written', () => {
	const start = mask({ x: 0.5, y: 0.5, width: 0.5, height: 0.5, feather: 0.15 });

	test('an unkeyed mask is one static mask, built on the clip`s own', () => {
		const c = clip({ mask: mask({ shape: 'ellipse', inverted: true }) });
		expect(maskWrite(c, start, { x: 0.6, y: 0.5 }, 1)).toEqual({ mask: { ...mask({ shape: 'ellipse', inverted: true }), x: 0.6 }, tracks: [], statics: { x: 0.6 } });
	});

	test('a keyed number is a key at the playhead, the rest of its keys kept', () => {
		const c = clip({
			mask: mask(),
			channels: [{ prop: 'mask_width', keys: [{ time: 0, value: 0.3 }, { time: 4, value: 0.7 }] }]
		});
		expect(maskWrite(c, start, { width: 0.65, x: 0.5 }, 2)).toEqual({
			mask: null,
			tracks: [{ prop: 'mask_width', keys: [{ time: 0, value: 0.3 }, { time: 2, value: 0.65 }, { time: 4, value: 0.7 }] }],
			statics: {}
		});
	});

	test('one of each: both, for the page to write as one revision', () => {
		const c = clip({ mask: mask(), channels: [{ prop: 'mask_y', keys: [{ time: 0, value: 0.5 }] }] });
		const w = maskWrite(c, start, { x: 0.7, y: 0.2 }, 0);
		expect(w?.mask?.x).toBe(0.7);
		expect(w?.mask?.y).toBe(0.5);
		expect(w?.tracks).toEqual([{ prop: 'mask_y', keys: [{ time: 0, value: 0.2 }] }]);
		expect(w?.statics).toEqual({ x: 0.7 });
	});

	test('a gesture that changes nothing writes nothing', () => {
		expect(maskWrite(clip({ mask: start }), start, { x: 0.5, y: 0.5 }, 0)).toBeNull();
		expect(maskWrite(clip({ mask: start }), { ...start, x: 0.123456 }, { x: 0.1235 }, 0)).toBeNull();
	});

	test('the readout names the number a handle moves', () => {
		expect(maskReadout('move', mask({ x: 0.425, y: 0.5 }))).toBe('mask x 42.5% · y 50%');
		expect(maskReadout('left', mask({ width: 0.3 }))).toBe('mask width 30%');
		expect(maskReadout('bottom', mask({ height: 0.3 }))).toBe('mask height 30%');
		expect(maskReadout('feather', mask({ feather: 0.25 }))).toBe('feather 25%');
	});
});

describe('where the handles are refused', () => {
	const cover: Canvas = { width: 1920, height: 1080, fit: 'cover' };

	test('a cover of the frame`s own shape does not overflow; another shape, or a crop, does', () => {
		expect(coverOverflows([3840, 2160], [1920, 1080], tf())).toBe(false);
		expect(coverOverflows([1440, 1080], [1920, 1080], tf())).toBe(true);
		expect(coverOverflows([3840, 2160], [1920, 1080], tf({ crop_left: 0.2 }))).toBe(true);
		expect(coverOverflows(null, [1920, 1080], tf())).toBe(true);
	});

	test('only a same-shape Fill & crop picture held zoomed in is refused', () => {
		const zoomed = clip({ transform: tf({ scale: 1.5 }), mask: mask() });
		expect(maskRefusal(zoomed, [3840, 2160], cover)).toMatch(/Inspector/);
		expect(maskRefusal(zoomed, [3840, 2160], W169)).toBeNull();
		expect(maskRefusal(zoomed, [1440, 1080], cover)).toBeNull();
		expect(maskRefusal(clip({ transform: tf({ scale: 0.8 }), mask: mask() }), [3840, 2160], cover)).toBeNull();
		// A zoom that moves is placed at the end of the chain, after the mask: drawn.
		const moving = clip({ mask: mask(), channels: [{ prop: 'scale', keys: [{ time: 0, value: 1 }, { time: 2, value: 2 }] }] });
		expect(heldScale(moving)).toBeNull();
		expect(maskRefusal(moving, [3840, 2160], cover)).toBeNull();
		// One keyed to hold still is held at its value.
		const held = clip({ mask: mask(), channels: [{ prop: 'scale', keys: [{ time: 0, value: 1.4 }, { time: 2, value: 1.4 }] }] });
		expect(heldScale(held)).toBe(1.4);
		expect(maskRefusal(held, [3840, 2160], cover)).not.toBeNull();
	});
});

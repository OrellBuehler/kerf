import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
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
	MaskGesture,
	MASK_REFUSED_ANIMATED,
	MASK_REFUSED_ZOOMED,
	featherKnobOffset,
	type MaskSnap
} from './mask-handles';
import { STRETCH_PROPERTIES, TRANSFORM_PROPERTIES, transformAnimated } from './channels';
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

	test('the feather knob is dragged along its own axis, from where the press began, held to 0..1, snapping to a hard edge', () => {
		for (const shape of ['rect', 'ellipse'] as const) {
			const m = mask({ shape, x: 0.5, y: 0.5, width: 0.4, height: 0.4, feather: 0.2 });
			const knob = featherKnob(m);
			expect(knob[0]).toBe(0.5);
			// Pressed a little off the knob: nothing moves until the pointer does.
			const near: [number, number] = [knob[0] + 0.03, knob[1] + 0.005];
			expect(featherMask(m, near, near, off).patch.feather).toBe(0.2);
			// Straight down, towards the centre, is softer; straight up to the edge is hard; across does nothing.
			expect(featherMask(m, knob, [knob[0], knob[1] + 0.06], off).patch.feather).toBeCloseTo(0.5, 9);
			expect(featherMask(m, knob, [knob[0], 0.5], off).patch.feather).toBe(1);
			expect(featherMask(m, knob, [knob[0], 0.05], off).patch.feather).toBe(0);
			expect(featherMask(m, knob, [knob[0] - 0.3, knob[1]], off).patch.feather).toBe(0.2);
			expect(featherMask(m, knob, [knob[0], 0.5 - 0.199], off).patch.feather).toBe(0.005);
			expect(featherMask(m, knob, [knob[0], 0.5 - 0.199], on).patch.feather).toBe(0);
		}
	});

	test('the knob is drawn clear of the puck and every edge handle, on a mask of any size on screen', () => {
		// In CSS px about the mask's centre, its own axes: the puck is 16 px, the edge handles and the knob 10 px.
		const clear = (a: [number, number], b: [number, number], halves: number) =>
			Math.abs(a[0] - b[0]) >= halves || Math.abs(a[1] - b[1]) >= halves;
		for (let hw = 1; hw <= 160; hw += 0.5) {
			for (const hh of [2, 6, 12, 18.5, 30, 80]) {
				for (const feather of [0, 0.25, 0.5, 0.7, 0.85, 1]) {
					const knob: [number, number] = [featherKnobOffset(hw), -(1 - feather) * hh];
					const at = `hw ${hw} hh ${hh} feather ${feather}`;
					expect(clear(knob, [hw, 0], 10), `right ${at}`).toBe(true);
					expect(clear(knob, [-hw, 0], 10), `left ${at}`).toBe(true);
					expect(clear(knob, [0, -hh], 10), `top ${at}`).toBe(true);
					expect(clear(knob, [0, hh], 10), `bottom ${at}`).toBe(true);
					expect(clear(knob, [0, 0], 13), `puck ${at}`).toBe(true);
				}
			}
		}
		// The ~37 px wide mask of the review: past the right edge.
		expect(featherKnobOffset(18.5)).toBe(32.5);
		expect(featherKnobOffset(60)).toBe(16);
	});

	test('the knob can be grabbed back from both limits', () => {
		// At full feather it sits at the centre (drawn beside the puck) and comes back up; at none, on the top edge, and comes in.
		const full = mask({ x: 0.5, y: 0.5, height: 0.4, feather: 1 });
		expect(featherKnob(full)).toEqual([0.5, 0.5]);
		expect(featherMask(full, [0.5, 0.5], [0.5, 0.42], off).patch.feather).toBeCloseTo(0.6, 9);
		const hard = mask({ x: 0.5, y: 0.5, height: 0.4, feather: 0 });
		expect(featherKnob(hard)).toEqual([0.5, 0.3]);
		expect(featherMask(hard, [0.5, 0.3], [0.5, 0.34], off).patch.feather).toBeCloseTo(0.2, 9);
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

	test("a letterboxed clip whose transform is animated: every renderer cuts its mask on the picture, the page's geometry pads it", () => {
		// 1440×1080 in a 1920×1080 Contain frame, opacity keyed, at a pose that samples to the identity.
		const g = geometryOf([1440, 1080], [1, 1], W169, tf())!;
		expect(g.matte).toBe(true);
		const keyed = clip({ mask: mask(), channels: [{ prop: 'opacity', keys: [{ time: 0, value: 1 }, { time: 4, value: 1 }] }] });
		expect(maskRefusal(keyed, [1440, 1080], W169, g)).toBe(MASK_REFUSED_ANIMATED);
		// A behaviour animates it too (`is_driven`).
		const swaying = clip({ mask: mask(), behaviors: [{ kind: 'sway', amount: 0.2, speed: 1 }] as Clip['behaviors'] });
		expect(maskRefusal(swaying, [1440, 1080], W169, g)).toBe(MASK_REFUSED_ANIMATED);
		// Unanimated, the export pads it as the still does: drawn.
		expect(maskRefusal(clip({ mask: mask() }), [1440, 1080], W169, g)).toBeNull();
		// A picture that fills the frame is not padded by either: drawn, animated or not.
		const full = geometryOf([1920, 1080], [1, 1], W169, tf())!;
		expect(full.matte).toBe(false);
		expect(maskRefusal(keyed, [1920, 1080], W169, full)).toBeNull();
	});

	test('the engine pads only an unanimated identity layer before the mask (the reason above)', () => {
		const chain = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/engine/cli/video_chain.rs'), 'utf8');
		expect(chain).toContain('let geom_identity = t.is_identity() && !anim;');
		expect(chain).toContain('let anim = clip.is_animated();');
	});

	test('a cover of the frame`s own shape does not overflow; another shape, or a crop, does', () => {
		expect(coverOverflows([3840, 2160], [1920, 1080], tf())).toBe(false);
		expect(coverOverflows([1440, 1080], [1920, 1080], tf())).toBe(true);
		expect(coverOverflows([3840, 2160], [1920, 1080], tf({ crop_left: 0.2 }))).toBe(true);
		expect(coverOverflows(null, [1920, 1080], tf())).toBe(true);
		// The crop alone counts, as `cover_overflows` reads only it: a zoom, a move or a stretch changes nothing.
		for (const src of [[3840, 2160], [1440, 1080]] as [number, number][]) {
			const plain = coverOverflows(src, [1920, 1080], tf());
			expect(coverOverflows(src, [1920, 1080], tf({ scale: 2, pos_x: 0.3, rotation: 45, scale_x: 0.4, scale_y: 3 }))).toBe(plain);
		}
	});

	test('the engine`s overflow test reads the crop and the frame alone', () => {
		const geometry = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/layer_geometry.rs'), 'utf8');
		const body = /pub fn cover_overflows\([\s\S]*?\n\}/.exec(geometry)![0];
		expect(body).toContain('crop_window(iw, ih, tf, Subsampling::YUV420)');
		expect([...body.matchAll(/\btf\b/g)].length).toBe(2);
	});

	test('a stretched clip`s mask is placed: on the stretched picture when it holds still, on the picture as drawn when it moves', () => {
		const held = clip({ transform: tf({ scale: 0.5, scale_x: 1.5, scale_y: 0.8, rotation: 20 }), mask: mask() });
		const asset: Asset = {
			id: 'a',
			path: '/a.mp4',
			name: 'a.mp4',
			duration: 60,
			imported_at: '',
			streams: [{ index: 0, kind: 'video', codec: 'h264', width: 1920, height: 1080, pix_fmt: 'yuv420p' }]
		};
		const at = (c: Clip, canvas = W169) => layersAt({ tracks: [{ id: 'v1', kind: 'video', name: 'V1', clips: [c] }] }, [asset], canvas, 1)[0];
		for (const canvas of [W169, cover]) expect(maskRefusal(held, [1920, 1080], canvas, at(held, canvas).geometry)).toBeNull();
		// Held: the `scale` with the stretch comes before the `geq`, so the frame is the stretched picture (1440x432), turned.
		const h = at(held);
		expect(maskFrame(h.geometry)).toEqual(h.box);
		expect([h.box.w, h.box.h, h.box.angle]).toEqual([1440, 432, (20 * Math.PI) / 180]);
		// Moving: the masked picture is stretched about its frame's centre, so the frame is that picture as drawn.
		const keyed = (values: number[]) =>
			at(clip({ mask: mask(), channels: [{ prop: 'scale_y', keys: values.map((value, i) => ({ time: i * 2, value })) }] }), W169);
		const m = keyed([0.5, 1.5]);
		expect(maskRefusal(m.clip, [1920, 1080], W169, m.geometry)).toBeNull();
		expect(maskFrame(m.geometry)).toEqual(m.box);
		expect([m.box.w, m.box.h]).toEqual([1920, 1080]);
		// An odd picture: `pad` covers its last row and column after the mask, which the frame keeps: one pixel of the
		// picture past the drawn box's right and bottom edges, its left and top the same.
		const odd: Clip = clip({ asset_id: 'o', mask: mask(), channels: [{ prop: 'scale_y', keys: [{ time: 0, value: 0.5 }, { time: 2, value: 1.5 }] }] });
		const [o] = layersAt(
			{ tracks: [{ id: 'v1', kind: 'video', name: 'V1', clips: [odd] }] },
			[{ ...asset, id: 'o', streams: [{ ...asset.streams[0], width: 1999, height: 1001 }] }],
			W169,
			1
		);
		const f = maskFrame(o.geometry);
		const [fx, fy] = o.geometry.stretch!.factor;
		expect(o.geometry.picture).toEqual([1920, 961]);
		near(f.cx - f.w / 2, o.box.cx - o.box.w / 2);
		near(f.cy - f.h / 2, o.box.cy - o.box.h / 2);
		near(f.cx + f.w / 2, o.box.cx + o.box.w / 2);
		near(f.cy + f.h / 2, o.box.cy + o.box.h / 2 + fy);
		near(f.h, 961 * fy);
		expect(fx).toBe(1);
		// Keys at 1 throughout draw no stretch: drawn, as an animated transform (refused only where letterboxed).
		expect(maskRefusal(keyed([1, 1]).clip, [1920, 1080], W169, geometryOf([1920, 1080], [1, 1], W169, tf())!)).toBeNull();
		expect(maskRefusal(keyed([1, 1]).clip, [1440, 1080], W169, geometryOf([1440, 1080], [1, 1], W169, tf())!)).toBe(MASK_REFUSED_ANIMATED);
	});

	test('the engine cuts the mask after a stretch that holds still and before one that moves', () => {
		const chain = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/engine/cli/video_chain.rs'), 'utf8');
		const held = chain.indexOf('p.extend(held_stretch.map(|s| stretch_scale(');
		const cut = chain.indexOf('(Some(mask), None) => p.push(mask_filter(mask)),');
		const moving = chain.indexOf('if stretch_moves {\n        if p.last()');
		expect(held).toBeGreaterThan(0);
		expect(held).toBeLessThan(cut);
		expect(cut).toBeLessThan(moving);
		const still = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/engine/cli/still_graph.rs'), 'utf8');
		const stillHeld = still.indexOf('p.push(stretch_scale(zoom.as_deref()');
		// The still cuts the mask alone, or in one `geq` with a keyed opacity's value, as the export does: both arms sit there.
		const stillCut = still.indexOf('(Some(mask), None) => p.push(mask_filter(mask)),');
		const stillCutKeyed = still.indexOf("(Some(mask), Some(v)) => p.push(format!(\n            \"geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='({keep})*({v})*alpha(X,Y)'\"");
		const stillMoving = still.indexOf('p.extend(stretch_box((&fx, &fy), bound, false));');
		expect(stillHeld).toBeGreaterThan(0);
		for (const cut of [stillCut, stillCutKeyed]) {
			expect(cut).toBeGreaterThan(stillHeld);
			expect(cut).toBeLessThan(stillMoving);
		}
	});

	test('the zoom rule is `fit_order`s Uncropped for a clip with a mask, a held stretch`s too, never a moving one`s', () => {
		const clipRs = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model/clip.rs'), 'utf8');
		const body = /pub fn fit_order\([\s\S]*?\n {4}\}/.exec(clipRs)![0];
		// A moving stretch is Fitted (never the window); a held one reveals as a zoom, which only an overflowing cover does.
		expect(body).toContain('|| self.zoom_animated() || self.stretch_moves()');
		expect(body).toContain('let stretched = self.held_stretch()');
		expect(body).toContain('let reveals = cover_overflows && (');
		// A mask is picture-relative: an overflowing cover is Fitted, so only a same-shape one held zoomed in is Uncropped.
		expect(body).toContain('let picture_relative = self.mask.is_some()');
		expect(body).toContain('if cover_overflows && picture_relative {');
		const zoomed = clip({ transform: tf({ scale: 1.5, scale_x: 2 }), mask: mask() });
		expect(maskRefusal(zoomed, [3840, 2160], cover)).toBe(MASK_REFUSED_ZOOMED);
		expect(maskRefusal(zoomed, [1440, 1080], cover)).toBeNull();
		const moving = clip({ transform: tf({ scale: 1.5 }), mask: mask(), channels: [{ prop: 'scale_x', keys: [{ time: 0, value: 1 }, { time: 1, value: 2 }] }] });
		expect(maskRefusal(moving, [3840, 2160], cover)).toBeNull();
	});

	test('a transform is animated by its keys, the stretch`s included, or a behaviour: `Clip::is_animated`', () => {
		const clipRs = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model/clip.rs'), 'utf8');
		const body = /pub fn is_animated\(&self\) -> bool \{([\s\S]*?)\n {4}\}/.exec(clipRs)![1];
		expect(body.replace(/\s+/g, '')).toBe('Property::TRANSFORM.iter().chain(&Property::STRETCH).any(|p|self.is_driven(*p))');
		const channelsRs = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model/channels.rs'), 'utf8');
		const list = (name: string) =>
			[...new RegExp(`pub const ${name}: \\[Property; \\d+\\] = \\[([^\\]]*)\\];`).exec(channelsRs)![1].matchAll(/Property::(\w+)/g)].map((m) =>
				m[1].replace(/([a-z])([A-Z])/g, '$1_$2').toLowerCase()
			);
		expect(list('TRANSFORM')).toEqual([...TRANSFORM_PROPERTIES]);
		expect(list('STRETCH')).toEqual([...STRETCH_PROPERTIES]);
		// A behaviour never drives the stretch (`behaves` is for `is_transform()` numbers): its keys alone animate it.
		for (const prop of STRETCH_PROPERTIES) {
			expect(transformAnimated(clip({ channels: [{ prop, keys: [{ time: 0, value: 1 }] }] }))).toBe(true);
		}
		expect(transformAnimated(clip({ transform: tf({ scale_x: 1.5 }) }))).toBe(false);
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

describe('a gesture ends once, and an abandoned one leaves no draft', () => {
	const start = mask({ x: 0.5, y: 0.5, width: 0.5, height: 0.5, feather: 0.15 });
	const record = () => {
		const drafts: (Partial<Mask> | null)[] = [];
		return { drafts, draft: (d: Partial<Mask> | null) => void drafts.push(d) };
	};

	test('a move drafts the unkeyed numbers; abandoning clears the draft and writes nothing, whatever comes after', () => {
		const r = record();
		const g = new MaskGesture(clip({ mask: start }), start, 1, r.draft);
		g.update({ x: 0.6, y: 0.5 });
		expect(r.drafts).toEqual([{ x: 0.6 }]);
		g.abandon();
		expect(r.drafts.at(-1)).toBeNull();
		expect(g.ended).toBe(true);
		// The Preview unmounting after that, a late move or a late release: nothing more.
		g.abandon();
		g.update({ x: 0.9 });
		expect(g.release()).toBeNull();
		expect(r.drafts).toEqual([{ x: 0.6 }, null]);
	});

	test('a release answers the write once; a gesture that never moved writes nothing', () => {
		const r = record();
		const g = new MaskGesture(clip({ mask: start }), start, 1, r.draft);
		g.update({ width: 0.7, x: 0.6 });
		expect(g.release()).toEqual({ mask: { ...start, width: 0.7, x: 0.6 }, tracks: [], statics: { width: 0.7, x: 0.6 } });
		expect(g.release()).toBeNull();
		g.abandon();
		expect(r.drafts).toEqual([{ width: 0.7, x: 0.6 }]);
		expect(new MaskGesture(clip({ mask: start }), start, 1, record().draft).release()).toBeNull();
	});

	test('a keyed number is not drafted', () => {
		const r = record();
		const keyed = clip({ mask: start, channels: [{ prop: 'mask_x', keys: [{ time: 0, value: 0.5 }] }] });
		const g = new MaskGesture(keyed, start, 1, r.draft);
		g.update({ x: 0.6, y: 0.5 });
		expect(r.drafts).toEqual([null]);
		expect(g.release()?.tracks).toEqual([{ prop: 'mask_x', keys: [{ time: 0, value: 0.5 }, { time: 1, value: 0.6 }] }]);
	});
});

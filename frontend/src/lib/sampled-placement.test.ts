import { describe, expect, test } from 'bun:test';
import { isStretched, keyTime, transformAnimated, transformAt } from './channels';
import { coverOverflows, fitOrder, placementOf, sampledKeys, stillPlacementOf } from './clip-placement';
import corpus from './fixtures/sampled-placement-corpus.json';
import { pixFmtSubsampling, resolveLayer, SAMPLED, YUV420, type FitOrder, type Keyed, type LayerGeometry } from './layer-geometry';
import { maskFrame, maskGeometry, maskRefusal, MASK_REFUSED_ZOOMED } from './mask-handles';
import { geometryOf, layersAt, pictureBox, renderCanvas, type Box } from './transform-handles';
import { DEFAULT_TRANSFORM, type Asset, type Clip, type Fit, type Property, type Timeline, type Transform } from './types';

// The differential test for the Preview's placement of a clip as the scrubbed still places it. kerf-core asks its planner
// about each clip at a moment (`layer_geometry/sampled_corpus.rs` → `fixtures/sampled-placement-corpus.json`) and writes
// what it answered: the pose it samples, the keyed numbers it gives the layer (`Keyed::SAMPLED` for an animated clip, a
// keyed opacity kept keyed), the order the chain fits and zooms in, the geometry those make and its boxes. Every case is
// replayed here from the clip alone, through the page's own path (`layersAt`, `placementOf`, `maskGeometry`). Regenerate with
// `KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus` after an intended change.

interface Case {
	clip: Clip;
	src: [number, number];
	pix_fmt: string | null;
	canvas: [number, number];
	fit: Fit;
	at: number;
	pose: Partial<Transform>;
	keyed: Keyed | null;
	order: FitOrder;
	expect: { ok: LayerGeometry } | { err: string };
	boxes?: { picture: Box; mask: Box };
}

const cases = corpus.cases as unknown as Case[];

const timelineOf = (c: Case): Timeline => ({
	tracks: [{ id: 'v1', kind: 'video', name: 'V1', clips: [c.clip] }],
	format: { width: c.canvas[0], height: c.canvas[1], fit: c.fit }
});
const assetsOf = (c: Case): Asset[] => [
	{
		id: c.clip.asset_id,
		path: '/a.mp4',
		name: 'a.mp4',
		duration: 100,
		imported_at: '',
		streams: [{ index: 0, kind: 'video', codec: 'h264', width: c.src[0], height: c.src[1], ...(c.pix_fmt ? { pix_fmt: c.pix_fmt } : {}) }]
	}
];

/** `want` within the last bits a sine and a cosine may differ in: the corpus holds the blessing machine's libm's, which
 *  glibc, macOS, Windows and arm answer a unit in the last place apart (`model/behavior.rs`). Only what is made of a
 *  libm number (the pose, an angle, a moving stretch's factor) is read to this; every integer is read exactly. */
const closeTo = (have: number, want: number) => Math.abs(have - want) <= 1e-9 * Math.max(1, Math.abs(want));
/** A box: its angle to the tolerance and its centre and sides exactly, unless a stretch that moves makes them a factor's
 *  multiples (`moving`). */
const sameBox = (what: string, have: Box, want: Box, moving = false) => {
	expect([what, 'angle', closeTo(have.angle, want.angle)]).toEqual([what, 'angle', true]);
	for (const k of ['cx', 'cy', 'w', 'h'] as const) {
		if (moving) expect([what, k, closeTo(have[k], want[k])]).toEqual([what, k, true]);
		else expect([what, k, have[k]]).toEqual([what, k, want[k]]);
	}
};
/** A geometry: every integer exactly, the turn's angle and a moving stretch's factors to the tolerance. */
const sameGeometry = (what: string, have: LayerGeometry | null, want: LayerGeometry) => {
	expect(have).not.toBeNull();
	const bare = (g: LayerGeometry): LayerGeometry => ({
		...g,
		rotation: g.rotation && { ...g.rotation, angle: 0 },
		...(g.stretch ? { stretch: { ...g.stretch, factor: [0, 0] as [number, number] } } : {})
	});
	expect(bare(have!)).toEqual(bare(want));
	if (want.rotation) expect([what, 'angle', closeTo(have!.rotation!.angle, want.rotation.angle)]).toEqual([what, 'angle', true]);
	for (const i of [0, 1] as const) {
		if (want.stretch) expect([what, 'factor', i, closeTo(have!.stretch!.factor[i], want.stretch.factor[i])]).toEqual([what, 'factor', i, true]);
	}
};

describe('the sampled placement corpus', () => {
	test('has the families the engine places: an animated letterbox at the identity, folded and uncropped orders, stretches, refusals', () => {
		expect(cases.length).toBeGreaterThan(500);
		const ok = (c: Case) => 'ok' in c.expect;
		const geometry = (c: Case) => (c.expect as { ok: LayerGeometry }).ok;
		const identity = (c: Case) => {
			const p = c.pose;
			return [p.scale ?? 1, p.scale_x ?? 1, p.scale_y ?? 1, p.pos_x ?? 0, p.pos_y ?? 0, p.rotation ?? 0, p.opacity ?? 1].join() === '1,1,1,0,0,0,1';
		};
		const letterboxed = (c: Case) => ok(c) && geometry(c).picture.join() !== c.canvas.join();
		// What was refused: an animated clip on a letterbox, at a pose that samples to the identity, drawn bare and never as the matte.
		expect(cases.filter((c) => c.keyed && identity(c) && letterboxed(c) && !geometry(c).matte).length).toBeGreaterThanOrEqual(60);
		expect(cases.filter((c) => c.keyed && ok(c) && geometry(c).matte)).toEqual([]);
		// ...beside the same kind of clip unanimated, which stays the padded letterbox.
		expect(cases.filter((c) => !c.keyed && identity(c) && ok(c) && geometry(c).matte).length).toBeGreaterThanOrEqual(20);
		expect(cases.filter((c) => c.order === 'folded' && ok(c)).length).toBeGreaterThanOrEqual(20);
		expect(cases.filter((c) => c.order === 'uncropped' && ok(c)).length).toBeGreaterThanOrEqual(5);
		expect(cases.filter((c) => ok(c) && geometry(c).stretch).length).toBeGreaterThanOrEqual(20);
		expect(cases.filter((c) => !ok(c)).length).toBeGreaterThanOrEqual(3);
		expect(cases.filter((c) => c.keyed && ok(c) && geometry(c).rotation).length).toBeGreaterThanOrEqual(30);
		expect(cases.filter((c) => c.clip.behaviors?.length && ok(c)).length).toBeGreaterThanOrEqual(20);
		expect(cases.filter((c) => c.clip.keyframes?.length && ok(c)).length).toBeGreaterThanOrEqual(20);
		expect(new Set(cases.map((c) => c.canvas.join('x'))).size).toBeGreaterThanOrEqual(10);
		expect(cases.filter((c) => ok(c) && geometry(c).picture.some((v) => v % 2 === 1)).length).toBeGreaterThanOrEqual(40);
	});

	for (const [i, c] of cases.entries()) {
		test(`case ${i}: ${c.src.join('x')} in ${c.canvas.join('x')} ${c.fit} at ${c.at}`, () => {
			const timeline = timelineOf(c);
			const assets = assetsOf(c);
			const canvas = renderCanvas(timeline, assets);
			expect(canvas).toEqual({ width: c.canvas[0], height: c.canvas[1], fit: c.fit });
			const layers = layersAt(timeline, assets, canvas, c.at);
			const grid = c.pix_fmt ? pixFmtSubsampling(c.pix_fmt) : null;
			// The keyed numbers, the order and the pose are the planner's, worked out from the clip alone.
			expect(sampledKeys(c.clip)).toEqual(c.keyed);
			expect(fitOrder(c.clip, c.fit, coverOverflows(c.src, c.canvas, c.clip.transform))).toBe(c.order);
			const pose = { ...DEFAULT_TRANSFORM, ...transformAt(c.clip, keyTime(c.clip, c.at)) };
			for (const k of ['scale', 'scale_x', 'scale_y', 'pos_x', 'pos_y', 'rotation', 'opacity'] as const) {
				expect([k, closeTo(pose[k] ?? 1, c.pose[k] ?? (k === 'scale_x' || k === 'scale_y' ? 1 : DEFAULT_TRANSFORM[k]))]).toEqual([k, true]);
			}
			const placement = stillPlacementOf(c.clip, c.src, canvas);
			expect(placement.keyframed).toEqual(c.keyed);
			expect(placement.order).toBe(c.order);
			const g = geometryOf(c.src, grid, canvas, pose, placement);
			if ('err' in c.expect) {
				if (c.expect.err.startsWith('its crop rounds differently') && !grid) {
					// A picture whose pixel format is not told, with a crop that rounds differently on the grids it may be on: the
					// engine will not say, the page draws the 4:2:0 one (`geometryOf`), as it has for every clip.
					const on420 = resolveLayer(c.src, c.canvas, c.fit, pose, YUV420, placement);
					expect(g).toEqual('ok' in on420 ? on420.ok : null);
					expect(layers).toHaveLength(1);
					return;
				}
				// A geometry FFmpeg would fail to build: the Preview draws no picture, so no handle either.
				expect(g).toBeNull();
				expect(layers).toEqual([]);
				return;
			}
			expect(layers).toHaveLength(1);
			const [layer] = layers;
			// The page's geometry of the still's own placement is the engine's, every integer exactly, and so are its boxes.
			const moving = !!c.expect.ok.stretch;
			sameGeometry('geometry', g, c.expect.ok);
			sameGeometry('mask geometry', maskGeometry(layer, canvas), c.expect.ok);
			sameBox('picture', pictureBox(g!), c.boxes!.picture);
			sameBox('mask', maskFrame(maskGeometry(layer, canvas)!), c.boxes!.mask, moving);
			// The transform handles' box is the engine's wherever their placement is the still's: for a clip fitted then zoomed
			// (the order of every clip but a zoom in under Contain and a Cover that overflows) and for a stretched one.
			if (c.order === 'fitted' || isStretched(c.clip)) {
				sameGeometry('handles geometry', layer.geometry, c.expect.ok);
				sameBox('handles', layer.box, c.boxes!.picture);
			}
			// An animated clip is never padded to the frame, in either of the Preview's placements.
			if (transformAnimated(c.clip)) {
				expect(layer.geometry.matte).toBe(false);
				expect(placementOf(c.clip, c.src, canvas).keyframed).toEqual(c.keyed);
			}
			// What the mask handles still refuse is the window of a Fill & crop picture the engine does not cut to the frame
			// (`FitOrder::Uncropped`), which the page does not work out: nothing else.
			if (c.clip.mask) expect(maskRefusal(c.clip, c.src, canvas) !== null).toBe(c.order === 'uncropped');
		});
	}
});

describe('what the sampled placement is', () => {
	test('a clip is placed by the still when it is animated, whatever its pose: the keys, a behaviour, the stretch`s keys', () => {
		const clip = (extra: Partial<Clip>): Clip => ({
			id: 'c',
			asset_id: 'a',
			source_in: 0,
			source_out: 10,
			timeline_start: 0,
			volume: 1,
			fade_in: 0,
			fade_out: 0,
			transform: { ...DEFAULT_TRANSFORM },
			...extra
		});
		const key = (prop: Property, ...values: number[]) => ({ prop, keys: values.map((value, i) => ({ time: i, value })) });
		expect(sampledKeys(clip({}))).toBeNull();
		expect(sampledKeys(clip({ transform: { ...DEFAULT_TRANSFORM, scale: 2, scale_x: 1.5, rotation: 30, opacity: 0.5 } }))).toBeNull();
		for (const prop of ['scale', 'pos_x', 'pos_y', 'rotation', 'scale_x', 'scale_y'] as const) {
			expect([prop, sampledKeys(clip({ channels: [key(prop, 1, 1)] }))]).toEqual([prop, SAMPLED]);
		}
		expect(sampledKeys(clip({ channels: [key('opacity', 1, 1)] }))).toEqual({ ...SAMPLED, opacity: true });
		expect(sampledKeys(clip({ behaviors: [{ kind: 'sway', amount: 5, speed: 1 }] as Clip['behaviors'] }))).toEqual(SAMPLED);
		// A colour number, a mask or a crop key is no transform number: such a clip is placed as a static one.
		expect(sampledKeys(clip({ channels: [key('brightness', 0, 0.2)] }))).toBeNull();
		expect(sampledKeys(clip({ channels: [key('mask_x', 0.4, 0.6)] }))).toBeNull();
	});

	test('a mask is cut on a zoomed Fill & crop window the page does not work out: the only refusal left over the corpus', () => {
		const refused = cases.filter((c) => c.clip.mask && c.order === 'uncropped');
		expect(refused.length).toBeGreaterThanOrEqual(5);
		for (const c of refused) {
			expect(c.fit).toBe('cover');
			expect(maskRefusal(c.clip, c.src, { width: c.canvas[0], height: c.canvas[1], fit: c.fit })).toBe(MASK_REFUSED_ZOOMED);
		}
		// Every other clip with a mask is placed, whatever its keys: an animated letterbox included.
		const placed = cases.filter((c) => c.clip.mask && c.order !== 'uncropped');
		expect(placed.length).toBeGreaterThan(300);
		for (const c of placed) expect(maskRefusal(c.clip, c.src, { width: c.canvas[0], height: c.canvas[1], fit: c.fit })).toBeNull();
	});
});

import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { stretchFrameOf } from './clip-placement';
import corpus from './fixtures/layer-geometry-corpus.json';
import { maskFrame } from './mask-handles';
import { pictureBox, type Box } from './transform-handles';
import {
	ffmpegAlpha,
	MAGNIFICATION_MAX,
	pixFmtSubsampling,
	resolveLayer,
	resolveLayerAnyGrid,
	type FitOrder,
	type Keyed,
	type StretchFrame,
	type Subsampling
} from './layer-geometry';
import { DEFAULT_TRANSFORM, type Clip, type Fit, type Transform } from './types';

// The differential test for the port of kerf-core's `layer_geometry.rs`: kerf-core writes what it
// answered for each picture, canvas, fit, transform, grid and placement (`layer_geometry/corpus.rs`
// → `fixtures/layer-geometry-corpus.json`) and every case is replayed here. Regenerate with
// `KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus`
// after an intended change; this test then says what the port has to follow.

interface Case {
	src: [number, number];
	canvas: [number, number];
	fit: Fit;
	tf: Transform;
	sub: Subsampling | null;
	keyed: Keyed | null;
	offset: [number, number];
	/** Written only for a case not placed fit then zoom (its fit order folds the zoom in). */
	order?: FitOrder;
	/** Written only for a stretch that moves: its frame's bound. */
	stretch?: StretchFrame;
	expect: unknown;
	/** Written for the cases the Preview places beyond the plain still (a stretch, an order): `picture_box` / `mask_box`. */
	boxes?: { picture: Box; mask: Box };
}

const cases = corpus.cases as unknown as Case[];
const frames = (corpus as unknown as { stretch_frames: { clip: Clip; canvas: [number, number]; expect: StretchFrame }[] }).stretch_frames;

describe('layer geometry corpus', () => {
	test('has cases', () => {
		expect(cases.length).toBeGreaterThan(400);
	});
	for (const [i, c] of cases.entries()) {
		test(`case ${i}: ${c.src.join('x')} on ${c.canvas.join('x')} ${c.fit}`, () => {
			const placement = { keyframed: c.keyed, offset: c.offset, order: c.order, stretch: c.stretch };
			const got = c.sub ? resolveLayer(c.src, c.canvas, c.fit, c.tf, c.sub, placement) : resolveLayerAnyGrid(c.src, c.canvas, c.fit, c.tf, placement);
			expect(got).toEqual(c.expect as never);
			// The boxes the handles draw and the mask is cut in (`LayerGeometry::picture_box` / `mask_box`), to the last
			// bits a sine and a cosine may differ in.
			if (c.boxes && 'ok' in got) {
				for (const [what, have, want] of [
					['picture', pictureBox(got.ok), c.boxes.picture],
					['mask', maskFrame(got.ok), c.boxes.mask]
				] as const) {
					for (const k of ['cx', 'cy', 'w', 'h', 'angle'] as const) {
						expect([what, k, Math.abs(have[k] - want[k]) <= 1e-9 * Math.max(1, Math.abs(want[k]))]).toEqual([what, k, true]);
					}
				}
			}
		});
	}
	test('pixel formats', () => {
		for (const p of corpus.pix_fmts) expect([p.name, pixFmtSubsampling(p.name)]).toEqual([p.name, p.sub as Subsampling | null]);
	});
	test('has the boxes of the cases the Preview places, an odd picture`s mask frame past its drawn box', () => {
		const boxed = cases.filter((c) => c.boxes);
		expect(boxed.length).toBeGreaterThan(300);
		const reaches = (axis: 'w' | 'h') => boxed.filter((c) => c.boxes!.mask[axis] > c.boxes!.picture[axis] + 0.5).length;
		expect(reaches('w')).toBeGreaterThanOrEqual(2);
		expect(reaches('h')).toBeGreaterThanOrEqual(2);
	});
	test('has stretched cases: held in every order, and moving on its frame', () => {
		expect(cases.filter((c) => c.order === 'folded').length).toBeGreaterThan(20);
		expect(cases.filter((c) => c.order === 'uncropped').length).toBeGreaterThan(20);
		expect(cases.filter((c) => c.stretch).length).toBeGreaterThan(50);
		expect(frames.length).toBeGreaterThan(100);
	});
	// The frame a moving stretch is drawn on, as the engine bounds it for the clip on its own (`stretch_frame`).
	for (const [i, f] of frames.entries()) {
		test(`stretch frame ${i}: on ${f.canvas.join('x')}`, () => {
			expect(stretchFrameOf(f.clip, f.canvas)).toEqual(f.expect);
		});
	}
});

test('the identity is every number of kerf-core`s Transform at its default, the stretch`s included (`Transform::is_identity`)', () => {
	const look = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model/look.rs'), 'utf8');
	expect(look).toContain('*self == Transform::default()');
	const body = /pub struct Transform \{([\s\S]*?)\n\}/.exec(look)![1];
	const fields = [...body.matchAll(/pub (\w+): f64,/g)].map((m) => m[1] as keyof Transform);
	expect(fields).toContain('scale_x');
	expect(fields).toContain('scale_y');
	// A 4:3 picture in a 16:9 Contain frame: the identity is padded to the frame (a matte), anything else is not.
	expect(resolveLayer([1440, 1080], [1920, 1080], 'contain', { ...DEFAULT_TRANSFORM })).toMatchObject({ ok: { matte: true } });
	for (const f of fields) {
		const v = (DEFAULT_TRANSFORM[f] ?? 1) === 0 ? 0.1 : 0.9;
		expect([f, resolveLayer([1440, 1080], [1920, 1080], 'contain', { ...DEFAULT_TRANSFORM, [f]: v })]).toMatchObject([f, { ok: { matte: false } }]);
	}
});

test('the alpha FFmpeg writes: 50% is 129, not 128', () => {
	expect(ffmpegAlpha(0.5)).toBe(129);
	expect(ffmpegAlpha(0)).toBe(0);
	expect(ffmpegAlpha(1)).toBe(255);
});

test('a frame is grown by as many factors as the engine writes: the zoom, a breath per behaviour, the reach', () => {
	const geometry = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/layer_geometry.rs'), 'utf8');
	expect(geometry).toContain('pub const MAX: usize = 2 + crate::model::MAX_BEHAVIORS;');
	const behavior = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model/behavior.rs'), 'utf8');
	const max = Number(/pub const MAX_BEHAVIORS: usize = (\d+);/.exec(behavior)![1]);
	expect(MAGNIFICATION_MAX).toBe(2 + max);
});

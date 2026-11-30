import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { centeredCrop, framedAspect, frameStretch, framingStretchOf, needsCrop, NO_FRAMING_STRETCH } from './smart-crop';
import { DEFAULT_TRANSFORM, type Clip, type PropertyKey, type Transform } from './types';

describe('needsCrop', () => {
	test('same shape at a different size needs nothing', () => {
		expect(needsCrop(1920, 1080, 1280 / 720)).toBe(false);
		expect(needsCrop(1080, 1920, 1080 / 1920)).toBe(false);
	});

	test('a different shape does', () => {
		expect(needsCrop(1920, 1080, 1080 / 1920)).toBe(true);
		expect(needsCrop(1080, 1920, 16 / 9)).toBe(true);
		expect(needsCrop(1920, 1080, 4 / 5)).toBe(true);
	});

	test('nonsense is refused rather than guessed', () => {
		expect(needsCrop(1920, 1080, 0)).toBe(false);
		expect(needsCrop(1920, 1080, NaN)).toBe(false);
		expect(needsCrop(0, 1080, 1)).toBe(false);
	});
});

describe('centeredCrop', () => {
	test('16:9 into 9:16 crops the width symmetrically', () => {
		const crop = centeredCrop(1920, 1080, 1080 / 1920)!;
		expect(crop.top).toBe(0);
		expect(crop.bottom).toBe(0);
		expect(crop.left).toBeCloseTo(crop.right, 12);
		// 9:16 of 16:9 keeps 0.3164 of the width.
		expect(1 - crop.left - crop.right).toBeCloseTo((1080 * 1080) / (1920 * 1920), 12);
	});

	test('9:16 into 16:9 crops the height instead', () => {
		const crop = centeredCrop(1080, 1920, 16 / 9)!;
		expect(crop.left).toBe(0);
		expect(crop.right).toBe(0);
		expect(crop.top).toBeCloseTo(crop.bottom, 12);
	});

	test('matching footage is left alone', () => {
		expect(centeredCrop(1920, 1080, 16 / 9)).toBeNull();
	});
});

describe('frameStretch (`FramingStretch::frame`)', () => {
	const vertical = 9 / 16;
	const wide = 16 / 9;

	test('no stretch frames for the aspect itself, all of it shown', () => {
		for (const fit of ['contain', 'cover', 'blur'] as const) {
			for (const cut of [false, true]) {
				expect(frameStretch(vertical, fit, [1, 1], cut)).toEqual({ aspect: vertical, seen: [1, 1] });
			}
		}
	});

	test('a squash under cover is framed for with a crop that much longer', () => {
		const wider = frameStretch(vertical, 'cover', [0.75, 1]);
		expect(wider.aspect).toBeCloseTo(vertical / 0.75, 12);
		expect(wider.seen).toEqual([1, 1]);
		expect(frameStretch(vertical, 'cover', [1, 0.8]).aspect).toBeCloseTo(vertical * 0.8, 12);
		// A chain that cuts the cover first draws the same from any crop: the frame's own shape.
		expect(frameStretch(vertical, 'cover', [0.75, 1], true)).toEqual({ aspect: vertical, seen: [1, 1] });
	});

	test('a stretch under contain is framed for; under cover it hangs over the edge', () => {
		const narrower = frameStretch(wide, 'contain', [4 / 3, 1]);
		expect(narrower.aspect).toBeCloseTo(wide * 0.75, 12);
		expect(narrower.seen).toEqual([1, 1]);
		// 4:3 anamorphic footage de-squashed into 16:9 is already the shape.
		expect(needsCrop(1440, 1080, narrower.aspect)).toBe(false);
		const over = frameStretch(vertical, 'cover', [4 / 3, 1]);
		expect(over.aspect).toBe(vertical);
		expect(over.seen[0]).toBeCloseTo(0.75, 12);
		expect(over.seen[1]).toBe(1);
		// A squash under contain leaves bars whatever the crop.
		expect(frameStretch(wide, 'contain', [0.75, 1])).toEqual({ aspect: wide, seen: [1, 1] });
	});

	test('the part both axes share is a zoom', () => {
		for (const fit of ['contain', 'cover'] as const) {
			expect(frameStretch(vertical, fit, [0.5, 0.5]).aspect).toBe(vertical);
			expect(frameStretch(vertical, fit, [2, 2]).aspect).toBe(vertical);
		}
		const squashed = frameStretch(vertical, 'cover', [0.25, 0.5]).aspect;
		expect(squashed).toBeCloseTo(frameStretch(vertical, 'cover', [0.5, 1]).aspect, 12);
		const stretched = frameStretch(wide, 'contain', [10, 2]).aspect;
		expect(stretched).toBeCloseTo(frameStretch(wide, 'contain', [5, 1]).aspect, 12);
	});
});

const clipWith = (transform: Partial<Transform> = {}, extra: Partial<Clip> = {}): Clip => ({
	id: 'c',
	asset_id: 'a',
	source_in: 0,
	source_out: 4,
	timeline_start: 0,
	volume: 1,
	fade_in: 0,
	fade_out: 0,
	transform: { ...DEFAULT_TRANSFORM, ...transform },
	...extra
});
const keys = (...pairs: [number, number][]): PropertyKey[] => pairs.map(([time, value]) => ({ time, value }));

describe('framingStretchOf (`FramingStretch::of`)', () => {
	const rust = (file: string) => readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src', file), 'utf8');

	test('the same answers as `a_clip_is_framed_for_the_stretch_it_holds`', () => {
		expect(framingStretchOf(clipWith())).toBe(NO_FRAMING_STRETCH);
		const wide = clipWith({ scale_x: 1.5 });
		expect(framingStretchOf(wide)).toEqual({ stretch: [1.5, 1], coverCutFirst: false });
		expect(framingStretchOf({ ...wide, mask: { shape: 'rect', x: 0.5, y: 0.5, width: 0.5, height: 0.5, feather: 0.15 } }).coverCutFirst).toBe(true);
		expect(framingStretchOf({ ...wide, channels: [{ prop: 'scale_y', keys: keys([0, 0.5], [2, 0.5]) }] }).stretch).toEqual([1.5, 0.5]);
		expect(framingStretchOf({ ...wide, channels: [{ prop: 'scale_y', keys: keys([0, 0.5], [2, 0.8]) }] })).toEqual(NO_FRAMING_STRETCH);
		expect(framingStretchOf(clipWith({}, { channels: [{ prop: 'scale_x', keys: keys([0, 1], [2, 1]) }] }))).toEqual(NO_FRAMING_STRETCH);
	});

	test('a cover is cut first by a vignette, a moving zoom or a zoom that is no number; a held zoom or a pan reveals', () => {
		const wide = clipWith({ scale_x: 1.5 });
		expect(framingStretchOf({ ...wide, effects: [{ type: 'vignette' }] }).coverCutFirst).toBe(true);
		expect(framingStretchOf({ ...wide, effects: [{ type: 'grayscale' }] }).coverCutFirst).toBe(false);
		expect(framingStretchOf({ ...wide, channels: [{ prop: 'scale', keys: keys([0, 1], [2, 1.5]) }] }).coverCutFirst).toBe(true);
		expect(framingStretchOf(clipWith({ scale_x: 1.5, scale: Number.NaN })).coverCutFirst).toBe(true);
		for (const t of [{ scale: 1.5 }, { scale: 0.5 }, { pos_x: 0.3 }, { rotation: 20 }]) {
			expect(framingStretchOf(clipWith({ scale_x: 1.5, ...t })).coverCutFirst).toBe(false);
		}
		expect(framingStretchOf({ ...wide, channels: [{ prop: 'scale', keys: keys([0, 1.5], [2, 1.5]) }] }).coverCutFirst).toBe(false);
	});

	test('pinned to the Rust: `of` asks `fit_order(Cover, true)`, whose clauses for a held stretch are these', () => {
		const of = /pub fn of\(clip: &Clip\) -> Self \{([\s\S]*?)\n {4}\}/.exec(rust('model/delivery.rs'))![1].replace(/\s+/g, ' ');
		expect(of).toContain('match clip.held_stretch() { Some(stretch) if stretch != (1.0, 1.0) => Self {');
		expect(of).toContain('cover_cut_first: clip.fit_order(Fit::Cover, true) == FitOrder::Fitted,');
		expect(of).toContain('_ => Self::NONE,');
		const order = /pub fn fit_order\([\s\S]*?\n {4}\}/.exec(rust('model/clip.rs'))![0].replace(/\s+/g, ' ');
		// `Fitted` before the fit: the plain fit, a moving zoom or stretch, a zoom that is not a number ...
		expect(order).toContain('if (self.transform.is_identity() && !self.is_animated()) || self.zoom_animated() || self.stretch_moves() { return FitOrder::Fitted;');
		expect(order).toContain('let Some(scale) = self.held_scale().filter(|s| s.is_finite() && *s > 0.0) else { return FitOrder::Fitted;');
		// ... under an overflowing cover, a mask or a vignette ...
		expect(order).toContain('let picture_relative = self.mask.is_some() || self.effects.iter().any(|e| matches!(e, VideoEffect::Vignette));');
		expect(order).toContain('if cover_overflows && picture_relative { return FitOrder::Fitted;');
		// ... and otherwise a held stretch reveals (`Uncropped`), whatever the zoom and the pan.
		expect(order).toContain('let reveals = cover_overflows && ((scale - 1.0).abs() > 1e-9 || stretched || px > 1e-9 || py > 1e-9);');
		expect(order).toContain('if reveals || zooms_in { FitOrder::Uncropped');
	});

	test('Smart crop is offered for the shape a held stretch lands on, as `smart_crop_inputs` plans it', () => {
		const sixteenNine = 16 / 9;
		// A 16:9 shot stretched 1.33 wide in a 16:9 Contain cut: its frame-shaped picture hangs over the sides, so a
		// 4:3 window is planned (`a_stretched_clip_is_planned_for_the_shape_its_stretch_lands_on`): offered, and the
		// harness's centre window keeps the middle three quarters of the width.
		const stretched = clipWith({ scale_x: 4 / 3 });
		expect(needsCrop(1920, 1080, sixteenNine)).toBe(false);
		expect(framedAspect(stretched, sixteenNine, 'contain')).toBeCloseTo(4 / 3, 12);
		expect(needsCrop(1920, 1080, framedAspect(stretched, sixteenNine, 'contain'))).toBe(true);
		const crop = centeredCrop(1920, 1080, framedAspect(stretched, sixteenNine, 'contain'))!;
		expect([crop.left, crop.right, crop.top, crop.bottom].map((v) => +v.toFixed(12))).toEqual([0.125, 0.125, 0, 0]);
		// A 1440x1080 anamorphic shot stretched 4/3 wide lands on 16:9 already: nothing to reframe, so not offered
		// (the core would refuse with "every shot is already 1920x1080-shaped").
		expect(needsCrop(1440, 1080, sixteenNine)).toBe(true);
		expect(needsCrop(1440, 1080, framedAspect(stretched, sixteenNine, 'contain'))).toBe(false);
		// With no stretch the framed aspect is the frame's, bit for bit.
		for (const fit of ['contain', 'cover', 'blur'] as const) expect(framedAspect(clipWith(), 9 / 16, fit)).toBe(9 / 16);
	});

	test('the Inspector and the harness ask the framed aspect', () => {
		const lib = join(import.meta.dir);
		const inspector = readFileSync(join(lib, 'components/editor/Inspector.svelte'), 'utf8');
		expect(inspector).toContain("needsCrop(shotAspect.w, shotAspect.h, framedAspect(clip, deliveryAspect, editor.timeline.format?.fit ?? 'contain'))");
		const api = readFileSync(join(lib, 'api.ts'), 'utf8');
		expect(api).toContain("const framed = framedAspect(clip, aspect, fmt?.fit ?? 'contain');");
	});
});

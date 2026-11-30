import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fitOrder, panExtentOver, placementOf } from './clip-placement';
import { STILL } from './layer-geometry';
import { DEFAULT_MASK, DEFAULT_TRANSFORM, type Clip, type Transform } from './types';

// `fitOrder` is `Clip::fit_order`, clause by clause (its frame and the moving stretch's bound are replayed over kerf-core's
// corpus in `layer-geometry.test.ts`).

const clip = (t: Partial<Transform> = {}, extra: Partial<Clip> = {}): Clip => ({
	id: 'c',
	asset_id: 'a',
	source_in: 0,
	source_out: 4,
	timeline_start: 0,
	volume: 1,
	fade_in: 0,
	fade_out: 0,
	transform: { ...DEFAULT_TRANSFORM, ...t },
	...extra
});
const keys = (prop: 'scale' | 'scale_x' | 'pos_x', values: number[]) => ({ channels: [{ prop, keys: values.map((value, i) => ({ time: i, value })) }] });

describe('the order a clip is fitted and zoomed in', () => {
	test('the Rust clauses it follows', () => {
		const clipRs = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model/clip.rs'), 'utf8');
		const body = /pub fn fit_order\([\s\S]*?\n {4}\}/.exec(clipRs)![0].replace(/\s+/g, ' ');
		for (const clause of [
			'if (self.transform.is_identity() && !self.is_animated()) || self.zoom_animated() || self.stretch_moves() { return FitOrder::Fitted; }',
			'let Some(scale) = self.held_scale().filter(|s| s.is_finite() && *s > 0.0) else { return FitOrder::Fitted; };',
			'let zooms_in = scale > 1.0 + 1e-9;',
			'Fit::Contain | Fit::Blur if zooms_in => FitOrder::Folded,',
			'let picture_relative = self.mask.is_some() || self.effects.iter().any(|e| matches!(e, VideoEffect::Vignette));',
			'if cover_overflows && picture_relative { return FitOrder::Fitted; }',
			'let (px, py) = self.pan_extent();',
			'let stretched = self.held_stretch().is_some_and(|s| s != (1.0, 1.0));',
			'let reveals = cover_overflows && ((scale - 1.0).abs() > 1e-9 || stretched || px > 1e-9 || py > 1e-9);',
			'if reveals || zooms_in { FitOrder::Uncropped } else { FitOrder::Fitted }'
		]) {
			expect(body).toContain(clause);
		}
	});

	test('Contain: a zoom in is the fit`s own, anything else fit then zoom', () => {
		expect(fitOrder(clip(), 'contain', true)).toBe('fitted');
		expect(fitOrder(clip({ scale: 1.5 }), 'contain', true)).toBe('folded');
		expect(fitOrder(clip({ scale: 1.5, scale_x: 0.5 }), 'blur', true)).toBe('folded');
		expect(fitOrder(clip({ scale: 0.5, scale_x: 2 }), 'contain', true)).toBe('fitted');
		// A zoom or a stretch that moves is fitted whatever it holds.
		expect(fitOrder(clip({}, keys('scale', [1.5, 2])), 'contain', true)).toBe('fitted');
		expect(fitOrder(clip({ scale: 1.5 }, keys('scale_x', [1, 2])), 'contain', true)).toBe('fitted');
		// Keys that hold the zoom are its value.
		expect(fitOrder(clip({}, keys('scale', [1.5, 1.5])), 'contain', true)).toBe('folded');
	});

	test('Cover: a picture with more to show is not cut first when zoomed, stretched or moved; a mask keeps it cut', () => {
		expect(fitOrder(clip({ scale_x: 0.5 }), 'cover', true)).toBe('uncropped');
		expect(fitOrder(clip({ scale_x: 0.5 }), 'cover', false)).toBe('fitted');
		expect(fitOrder(clip({ scale_x: 0.5 }, { mask: DEFAULT_MASK }), 'cover', true)).toBe('fitted');
		expect(fitOrder(clip({ scale: 1.2 }, { mask: DEFAULT_MASK }), 'cover', false)).toBe('uncropped');
		expect(fitOrder(clip({ pos_x: 0.1 }), 'cover', true)).toBe('uncropped');
		expect(fitOrder(clip({ pos_x: 0.1 }), 'cover', false)).toBe('fitted');
		expect(fitOrder(clip({}, keys('pos_x', [0, 0.3])), 'cover', true)).toBe('uncropped');
		expect(fitOrder(clip({ rotation: 10 }), 'cover', true)).toBe('fitted');
	});

	test('the pan reaches a keyed position`s extreme and a behaviour`s throw', () => {
		expect(panExtentOver(clip({}, keys('pos_x', [0.2, -0.4])), 4)).toEqual([0.4, 0]);
		const drift = clip({ pos_y: 0.1 }, { behaviors: [{ kind: 'drift', speed: 0.1, angle: 90 }] });
		const [px, py] = panExtentOver(drift, 4);
		expect(px).toBeLessThan(1e-12);
		expect(py).toBeCloseTo(0.5, 12);
	});
});

describe('the placement the Preview hands the geometry', () => {
	const canvas = { width: 1920, height: 1080, fit: 'cover' as const };
	test('every clip carries its order: the plain still only for one fitted then zoomed', () => {
		// A 4:3 picture covering a 16:9 frame has more to show: zoomed, moved or stretched it is the whole cover.
		expect(placementOf(clip({ scale: 1.5, pos_x: 0.2 }), [1440, 1080], canvas)).toEqual({ ...STILL, order: 'uncropped', stretch: null });
		expect(placementOf(clip({ scale: 1.5 }), [1440, 1080], { ...canvas, fit: 'contain' })).toEqual({ ...STILL, order: 'folded', stretch: null });
		// Fitted (the identity, a zoom out under Contain, keys holding the stretch at 1): the plain still itself.
		expect(placementOf(clip(), [1440, 1080], canvas)).toBe(STILL);
		expect(placementOf(clip({ scale: 0.5 }), [1440, 1080], { ...canvas, fit: 'contain' })).toBe(STILL);
		expect(placementOf(clip({}, keys('scale_x', [1, 1])), [1440, 1080], canvas)).toBe(STILL);
		// A mask keeps an overflowing cover cut to the frame first.
		expect(placementOf(clip({ scale: 1.5 }, { mask: DEFAULT_MASK }), [1440, 1080], canvas)).toBe(STILL);
	});

	test('a stretched one carries its order, and the frame of a stretch that moves', () => {
		const held = placementOf(clip({ scale_x: 0.5 }), [1440, 1080], canvas);
		expect([held.order, held.stretch]).toEqual(['uncropped', null]);
		const moving = placementOf(clip({}, keys('scale_x', [1, 2.5])), [1440, 1080], canvas);
		expect(moving.order).toBe('fitted');
		expect(moving.stretch).toEqual({ most: [[2.5], []], cap: [1928, 1088] });
	});
});

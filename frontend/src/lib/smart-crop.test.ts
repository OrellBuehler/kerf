import { describe, expect, test } from 'bun:test';
import { centeredCrop, frameStretch, needsCrop } from './smart-crop';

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

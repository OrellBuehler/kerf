import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { shapeGuides } from './shape-guides';
import { formatsFor } from './delivery-formats';

/** What the export is handed for a ticked shape (`formatsFor`, `shapesWritten`): its frame and its fit. */
const shape = (id: string) => formatsFor([id])[0];

describe('shape guides', () => {
	test('a Fill & crop shape on a wider frame is a centred full-height window', () => {
		const [tall, square] = shapeGuides({ width: 1920, height: 1080 }, [shape('vertical'), shape('square')]);
		expect(tall).toMatchObject({ id: '1080x1920', label: '9:16 · cropped', window: { top: 0, height: 1 } });
		expect(tall.window!.width).toBeCloseTo(9 / 16 / (16 / 9), 12);
		expect(tall.window!.left).toBeCloseTo((1 - tall.window!.width) / 2, 12);
		expect(square.window!.width).toBeCloseTo(9 / 16, 12);
	});

	test('a Fill & crop shape on a taller frame is a centred full-width band', () => {
		const [square] = shapeGuides({ width: 1080, height: 1920 }, [shape('square')]);
		expect(square.window).toMatchObject({ left: 0, width: 1 });
		expect(square.window!.height).toBeCloseTo(9 / 16, 12);
		expect(square.window!.top).toBeCloseTo((1 - square.window!.height) / 2, 12);
	});

	test('a Fit shape keeps the whole picture with bars: no window, a label that says so', () => {
		// 16:9 is delivered Fit & letterbox: a 16:9 file of a 9:16 cut is the whole picture, pillarboxed.
		expect(shape('landscape').fit).toBe('contain');
		expect(shapeGuides({ width: 1080, height: 1920 }, [shape('landscape')])).toEqual([
			{ id: '1920x1080', label: '16:9 · whole frame, with bars', window: null }
		]);
		expect(shapeGuides({ width: 1080, height: 1920 }, [{ width: 1920, height: 1080, fit: 'blur' }])[0]).toMatchObject({
			label: '16:9 · whole frame, on a blurred fill',
			window: null
		});
	});

	test('the delivery keeps the shape`s own fit, as the guide reads it', () => {
		const model = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/model.rs'), 'utf8');
		// `for_delivery` swaps a clip's crop for its framing and changes nothing of the fit it is handed.
		expect(model).toContain('pub fn for_delivery(&self, delivery: Delivery) -> Timeline');
		expect(model).toMatch(/format: Some\(Delivery \{\s*fps: delivery\.fps\.or_else\([^)]*\)\),\s*\.\.delivery\s*\}\)/);
	});

	test('the frame`s own shape keeps everything and has no guide; nothing for no frame', () => {
		expect(shapeGuides({ width: 3840, height: 2160 }, [shape('landscape')])).toEqual([]);
		expect(shapeGuides({ width: 1080, height: 1080 }, [shape('square'), shape('portrait')]).map((g) => g.id)).toEqual(['1080x1350']);
		expect(shapeGuides({ width: 0, height: 1080 }, [shape('square')])).toEqual([]);
	});
});

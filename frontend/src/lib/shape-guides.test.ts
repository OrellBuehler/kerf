import { describe, expect, test } from 'bun:test';
import { shapeGuides } from './shape-guides';
import { VARIANT_PRESETS } from './delivery-formats';

const shape = (id: string) => VARIANT_PRESETS.find((p) => p.id === id)!;

describe('shape guides', () => {
	test('a tall or square shape on a landscape frame is a centred full-height window', () => {
		const [tall, square] = shapeGuides({ width: 1920, height: 1080 }, [shape('vertical'), shape('square')]);
		expect(tall).toMatchObject({ id: 'vertical', label: '9:16', top: 0, height: 1 });
		expect(tall.width).toBeCloseTo((9 / 16) / (16 / 9), 12);
		expect(tall.left).toBeCloseTo((1 - tall.width) / 2, 12);
		expect(square.width).toBeCloseTo(9 / 16, 12);
	});

	test('a wide shape on a tall frame is a centred full-width band', () => {
		const [wide] = shapeGuides({ width: 1080, height: 1920 }, [shape('landscape')]);
		expect(wide).toMatchObject({ left: 0, width: 1 });
		expect(wide.height).toBeCloseTo((9 / 16) / (16 / 9), 12);
		expect(wide.top).toBeCloseTo((1 - wide.height) / 2, 12);
	});

	test('the frame`s own shape keeps everything and has no guide; nothing for no frame', () => {
		expect(shapeGuides({ width: 3840, height: 2160 }, [shape('landscape')])).toEqual([]);
		expect(shapeGuides({ width: 1080, height: 1080 }, [shape('square'), shape('portrait')]).map((g) => g.id)).toEqual(['portrait']);
		expect(shapeGuides({ width: 0, height: 1080 }, [shape('square')])).toEqual([]);
	});
});

import { describe, expect, test } from 'bun:test';
import { describedShots, shotsSummary, SHOWN_SHOTS } from './shot-notes';
import type { Shot } from './types';

const shot = (start: number, described: boolean): Shot => ({
	start,
	end: start + 1,
	frame_time: start + 0.5,
	described,
	...(described ? { description: `shot ${start}` } : {})
});

describe('the Shots section', () => {
	test('the header says nothing before the list is read, none when nothing is described, then what is left', () => {
		expect(shotsSummary(null)).toBe('');
		expect(shotsSummary({ described: 0, undescribed: 4 })).toBe('none');
		expect(shotsSummary({ described: 2, undescribed: 4 })).toBe('2 described · 4 left');
		expect(shotsSummary({ described: 3, undescribed: 0 })).toBe('3 described');
	});

	test('only described shots are listed, the first SHOWN_SHOTS of them', () => {
		const few = describedShots({ shots: [shot(0, true), shot(1, false), shot(2, true)] });
		expect(few.shown.map((s) => s.start)).toEqual([0, 2]);
		expect(few.hidden).toBe(0);
		const many = describedShots({ shots: Array.from({ length: SHOWN_SHOTS + 7 }, (_, i) => shot(i, true)) });
		expect([many.shown.length, many.hidden]).toEqual([SHOWN_SHOTS, 7]);
	});
});

import { describe, expect, test } from 'bun:test';
import {
	clampSeconds,
	DEFAULT_EDITING,
	LENGTH_RANGE,
	parseEditing,
	placementOut,
	secondsLabel
} from './editing-prefs';
import { hold } from './number-field';

describe('parseEditing', () => {
	test('nothing stored is the defaults', () => {
		expect(parseEditing(null)).toEqual(DEFAULT_EDITING);
		expect(parseEditing(undefined)).toEqual(DEFAULT_EDITING);
		expect(parseEditing([])).toEqual(DEFAULT_EDITING);
		expect(parseEditing('snap')).toEqual(DEFAULT_EDITING);
	});

	test('a good value is kept and a bad one is that field alone', () => {
		expect(parseEditing({ snap: false, still_seconds: 8, title_seconds: 4.5, park_playhead: false })).toEqual({
			snap: false,
			still_seconds: 8,
			title_seconds: 4.5,
			park_playhead: false
		});
		expect(parseEditing({ snap: 'no', still_seconds: 'long', title_seconds: 4, park_playhead: 1 })).toEqual({
			snap: true,
			still_seconds: 5,
			title_seconds: 4,
			park_playhead: true
		});
		expect(parseEditing({ snap: false })).toEqual({ ...DEFAULT_EDITING, snap: false });
	});

	test('a value stored before the playhead parked parks it: the Color and Motion workspaces do by default', () => {
		expect(parseEditing({ snap: true, still_seconds: 5, title_seconds: 3 }).park_playhead).toBe(true);
	});

	test('lengths are held to the range and to half seconds', () => {
		expect(parseEditing({ still_seconds: 0 }).still_seconds).toBe(LENGTH_RANGE.min);
		expect(parseEditing({ still_seconds: 1e9 }).still_seconds).toBe(LENGTH_RANGE.max);
		expect(parseEditing({ title_seconds: 2.74 }).title_seconds).toBe(2.5);
		expect(parseEditing({ title_seconds: Number.NaN }).title_seconds).toBe(3);
		expect(clampSeconds('7', 5)).toBe(7);
		expect(clampSeconds('', 5)).toBe(5);
		expect(clampSeconds(null, 5)).toBe(5);
	});
});

describe('the Settings field', () => {
	test('the number box holds a typed length where the stored one is held: the range and the half second', () => {
		// `SettingsEditing` hands `LENGTH_RANGE` to its `NumberField`; what that box writes is what `clampSeconds` would keep.
		const box = { ...LENGTH_RANGE };
		for (const v of [-3, 0, 0.2, 0.74, 0.76, 1.24, 2.3, 5, 17.75, 59.8, 60, 60.3, 999])
			expect(hold(v, box), String(v)).toBe(clampSeconds(v, -1));
	});
});

describe('the defaults', () => {
	test('read as seconds', () => {
		expect(DEFAULT_EDITING.still_seconds).toBe(5);
		expect(secondsLabel(5)).toBe('5 s');
		expect(secondsLabel(2.5)).toBe('2.5 s');
	});
});

describe('placementOut', () => {
	test('a still takes the preference, footage takes its own length', () => {
		expect(placementOut({ duration: 5, streams: [{ image: true }] }, 8)).toBe(8);
		expect(placementOut({ duration: 42, streams: [{ image: false }, {}] }, 8)).toBe(42);
	});
});

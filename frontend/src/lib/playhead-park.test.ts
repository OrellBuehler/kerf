import { describe, expect, test } from 'bun:test';
import { PARKING_WORKSPACES, parkTime, parksIn, playheadInside } from './playhead-park';

// broll [12.5, 20.5): a selection of it in Color or Motion puts the playhead on its first frame when the playhead is
// elsewhere; everywhere else a click selects and nothing more.
const broll = { timeline_start: 12.5, source_in: 0, source_out: 8, speed: 1 };

describe('parking the playhead on a selected clip', () => {
	test('only in the Color and Motion workspaces, and only with the setting on', () => {
		expect(PARKING_WORKSPACES).toEqual(['color', 'motion']);
		expect(parkTime(broll, 0, 'color', true)).toBe(12.5);
		expect(parkTime(broll, 0, 'motion', true)).toBe(12.5);
		for (const ws of ['edit', 'audio', 'deliver', null, undefined]) expect(parkTime(broll, 0, ws, true)).toBeNull();
		expect(parkTime(broll, 0, 'color', false)).toBeNull();
	});

	test('a workspace the user saved reads as Edit, and does not park', () => {
		expect(parksIn('w-0a1b2c3d', true)).toBe(false);
	});

	test('a playhead already on the clip stays where it is, from its first frame up to its end', () => {
		expect(parkTime(broll, 12.5, 'color', true)).toBeNull();
		expect(parkTime(broll, 16, 'color', true)).toBeNull();
		expect(parkTime(broll, 20.5 - 1 / 30, 'color', true)).toBeNull();
		// The frame at the clip's end is the next clip's, as the Preview draws it.
		expect(parkTime(broll, 20.5, 'color', true)).toBe(12.5);
		expect(parkTime(broll, 12.5 - 1 / 30, 'color', true)).toBe(12.5);
	});

	test('a clip’s length counts its speed', () => {
		const fast = { ...broll, speed: 2 };
		expect(playheadInside(fast, 16.4)).toBe(true);
		expect(playheadInside(fast, 16.5)).toBe(false);
	});
});

import { afterAll, beforeEach, describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { applyEdits, getHistory, revertTo, setDeliveryFormat, setPropertyKeyframes, setTransform, setTransformAt, smartCrop } from './api';
import { isStretched, propertyKeys } from './channels';
import { stretchResetEdits } from './inspector-summary';
import { DEFAULT_TRANSFORM, type Clip, type Timeline } from './types';

// The stretch (Scale X / Scale Y) through the browser harness's `setTransform` / `setTransformAt`, which hold the
// backend's contract (`set_transform` / `set_transform_at` over `Project::set_transform_patch` / `set_transform_at`):
// the factors are checked as `Transform::check_stretch` checks them, 1 clears, and each call is one revision.

const clipOf = (t: Timeline, id: string): Clip => t.tracks.flatMap((tr) => tr.clips).find((c) => c.id === id)!;
const head = async () => (await getHistory()).find((r) => r.current)!.seq;

beforeEach(async () => {
	await revertTo(0);
});

afterAll(async () => {
	await revertTo(0);
});

describe('the stretch through set_transform (browser harness)', () => {
	test('set, then cleared with 1, one revision each; a stretch of 1 is left out as the backend leaves it out', async () => {
		const before = await head();
		let t = await setTransform('c1', { scale_x: 1.5, scale_y: 0.5 });
		let c = clipOf(t, 'c1');
		expect([c.transform?.scale_x, c.transform?.scale_y, isStretched(c)]).toEqual([1.5, 0.5, true]);
		expect(await head()).toBe(before + 1);
		t = await setTransform('c1', { scale_x: 1, scale_y: 1 });
		c = clipOf(t, 'c1');
		expect(isStretched(c)).toBe(false);
		expect(c.transform).not.toHaveProperty('scale_x');
		expect(c.transform).not.toHaveProperty('scale_y');
		expect(await head()).toBe(before + 2);
	});

	test('a factor the core refuses (0, negative, past 10, not a number) writes nothing', async () => {
		await setTransform('c1', { scale_x: 2 });
		const before = await head();
		for (const bad of [0, -1, 10.5, Number.NaN, Number.POSITIVE_INFINITY]) {
			await expect(setTransform('c1', { scale_y: bad, pos_x: 0.25 })).rejects.toThrow('scale_x and scale_y must be finite values > 0 and <= 10');
			await expect(setTransformAt('c1', 1, { scale_x: bad })).rejects.toThrow('scale_x and scale_y must be');
		}
		expect(await head()).toBe(before);
		const t = await setTransform('c1', { scale_y: 10 });
		expect(clipOf(t, 'c1').transform).toMatchObject({ scale_x: 2, scale_y: 10, pos_x: 0 });
	});

	test('set_transform_at keys a keyed axis and sets one that is not', async () => {
		await setPropertyKeyframes('c1', 'scale_y', [
			{ time: 0, value: 1 },
			{ time: 2, value: 2 }
		]);
		const t = await setTransformAt('c1', 1, { scale_x: 2, scale_y: 3 });
		const c = clipOf(t, 'c1');
		expect(c.transform?.scale_x).toBe(2);
		expect(c.transform).not.toHaveProperty('scale_y');
		expect(propertyKeys(c, 'scale_y').map((k) => [k.time, k.value])).toEqual([
			[0, 1],
			[1, 3],
			[2, 2]
		]);
	});

	test('Reset transform (the default transform) clears a static stretch, in one revision', async () => {
		// The Inspector's *Reset transform* is one `set_transform` of the default, which has the stretch at 1.
		const inspector = readFileSync(join(import.meta.dir, 'components/editor/Inspector.svelte'), 'utf8');
		expect(inspector).toContain("{ label: 'Reset transform', icon: 'rotate-ccw', action: () => run(() => editor.setTransform(c.id, DEFAULT_TRANSFORM)) }");
		expect(DEFAULT_TRANSFORM).toMatchObject({ scale: 1, scale_x: 1, scale_y: 1 });
		await setTransform('c1', { scale: 0.5, scale_x: 1.5, rotation: 30 });
		const before = await head();
		const t = await setTransform('c1', DEFAULT_TRANSFORM);
		const c = clipOf(t, 'c1');
		expect(isStretched(c)).toBe(false);
		expect(c.transform).toMatchObject({ scale: 1, rotation: 0 });
		expect(await head()).toBe(before + 1);
	});

	test('Reset stretch takes the static stretch and the stretch keys off as ONE revision', async () => {
		await setTransform('c1', { scale_x: 1.5 });
		await setPropertyKeyframes('c1', 'scale_y', [
			{ time: 0, value: 0.5 },
			{ time: 2, value: 2 }
		]);
		const edits = stretchResetEdits('c1');
		// A key put on the other axis after the page planned the reset (an agent's) goes with the rest.
		await setPropertyKeyframes('c1', 'scale_x', [{ time: 1, value: 2 }]);
		const before = await head();
		const done = await applyEdits(edits, 'Reset stretch');
		const c = clipOf(done.timeline, 'c1');
		expect(isStretched(c)).toBe(false);
		expect(propertyKeys(c, 'scale_y')).toEqual([]);
		expect(propertyKeys(c, 'scale_x')).toEqual([]);
		expect(c.channels).toBeUndefined();
		expect(c.transform).not.toHaveProperty('scale_x');
		expect(await head()).toBe(before + 1);
		expect((await getHistory()).find((r) => r.current)?.label).toBe('Reset stretch');
	});
});

describe('smart crop frames the shape a held stretch lands on (browser harness)', () => {
	const crop = (c: Clip) => [c.transform?.crop_left, c.transform?.crop_right, c.transform?.crop_top, c.transform?.crop_bottom].map((v) => +(v ?? 0).toFixed(12));

	test('a 16:9 shot stretched 4/3 wide in a 16:9 Contain cut gets a 4:3 window', async () => {
		await expect(smartCrop('c1')).rejects.toThrow('nothing to reframe');
		await setTransform('c1', { scale_x: 4 / 3 });
		expect(crop(clipOf(await smartCrop('c1'), 'c1'))).toEqual([0.125, 0.125, 0, 0]);
	});

	test('a shot whose stretch already lands on the frame has nothing to reframe', async () => {
		// The 4:3-anamorphic case with the harness's 16:9 footage: stretched 4/3 wide, it lands on a 64:27 frame.
		await setDeliveryFormat({ width: 2560, height: 1080, fit: 'contain' });
		const before = await head();
		await setTransform('c1', { scale_x: 4 / 3 });
		await expect(smartCrop('c1')).rejects.toThrow('nothing to reframe');
		expect(await head()).toBe(before + 1);
		// Unstretched, the same shot is cropped for that frame.
		await setTransform('c1', { scale_x: 1 });
		expect(crop(clipOf(await smartCrop('c1'), 'c1'))[2]).toBeGreaterThan(0);
	});
});

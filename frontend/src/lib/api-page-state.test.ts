import { afterAll, beforeEach, describe, expect, test } from 'bun:test';
import { getTimeline, revertTo, setAudioEffects, setKeyframes, setVideoEffects } from './api';
import type { AudioEffect, Keyframe, VideoEffect } from './types';

// What the page hands the browser harness comes out of its `$state`: the effects and keys of a clip on screen are
// proxies, and a list built from them (`[...effects, fresh]`, `effects.filter(…)`) holds them. The harness copies its
// cut with `structuredClone`, which throws on a proxy ("could not be cloned"), so these setters failed in `bun run dev`
// whenever a chain already had an entry. A `Proxy` stands in for the page's state here.

const proxied = <T extends object>(v: T): T => new Proxy(v, {});
const clip = async (id: string) => (await getTimeline()).tracks.flatMap((t) => t.clips).find((c) => c.id === id)!;

beforeEach(async () => {
	await revertTo(0);
});
afterAll(async () => {
	await revertTo(0);
});

describe('the harness takes what the page hands it', () => {
	test('a video effect chain holding state proxies', async () => {
		const chain = [proxied({ type: 'blur', sigma: 6 }), proxied({ type: 'vignette' })] as VideoEffect[];
		const t = await setVideoEffects('c2', chain);
		expect(t.tracks[0].clips.find((c) => c.id === 'c2')?.effects).toEqual([{ type: 'blur', sigma: 6 }, { type: 'vignette' }]);
	});

	test('an audio effect chain holding state proxies', async () => {
		const chain = [proxied({ type: 'highpass', hz: 80 })] as AudioEffect[];
		await setAudioEffects('c3', chain);
		expect((await clip('c3')).audio).toEqual([{ type: 'highpass', hz: 80 }]);
	});

	test('keyframes holding state proxies', async () => {
		const keys = [proxied({ time: 0, scale: 1 }), proxied({ time: 2, scale: 1.5 })] as Keyframe[];
		await setKeyframes('c2', keys);
		expect((await clip('c2')).keyframes?.map((k) => [k.time, k.scale])).toEqual([
			[0, 1],
			[2, 1.5]
		]);
	});

	test('what was handed in is a copy: changing it afterwards changes nothing in the cut', async () => {
		const blur = { type: 'blur', sigma: 6 } as VideoEffect & { sigma: number };
		await setVideoEffects('c2', [blur]);
		blur.sigma = 99;
		expect((await clip('c2')).effects).toEqual([{ type: 'blur', sigma: 6 }]);
	});
});

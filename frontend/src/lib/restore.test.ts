import { describe, expect, test } from 'bun:test';
import * as ops from './link-ops';
import { applyRestore, planRestore, restoreAnchors, restoreSourceRangeLinked } from './restore';
import type { Clip, Restored, Timeline, Track } from './types';

// `restore.ts` is the harness's port of `model/restore.rs`. The corpus (`links-corpus.test.ts`) replays what the engine
// did; these are the properties the port has to keep whatever the cut: a cut and then the restore of what it took is the
// timeline it came from, on every track, and what it cannot put back it says so and leaves the timeline alone.

const FOOTAGE = new Map([
	['a', 60],
	['b', 90]
]);
const env = (over: Partial<ops.EditEnv> = {}): ops.EditEnv => ({ ripple: false, links: true, footage: FOOTAGE, hasAudio: () => true, ...over });

const clip = (id: string, src: number, len: number, at: number, over: Partial<Clip> = {}): Clip =>
	({ id, asset_id: 'a', source_in: src, source_out: src + len, timeline_start: at, volume: 1, fade_in: 0, fade_out: 0, speed: 1, ...over }) as Clip;
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], over: Partial<Track> = {}): Track =>
	({ id, kind, name: id.toUpperCase(), clips, ...over }) as Track;

/** What a timeline looks like, ids and link group names aside: clips in order with their numbers, links by first appearance. */
function shape(t: Timeline) {
	const groups = new Map<string, number>();
	return t.tracks.map((tr) => ({
		name: tr.name,
		clips: [...tr.clips]
			.sort((x, y) => x.timeline_start - y.timeline_start || x.source_in - y.source_in)
			.map((c) => {
				let link: number | null = null;
				if (c.link_id) {
					if (!groups.has(c.link_id)) groups.set(c.link_id, groups.size);
					link = groups.get(c.link_id)!;
				}
				return [
					+c.timeline_start.toFixed(6),
					+c.source_in.toFixed(6),
					+c.source_out.toFixed(6),
					+(c.fade_in ?? 0).toFixed(6),
					+(c.fade_out ?? 0).toFixed(6),
					link
				];
			})
	}));
}

/** V1 and A1 with two linked shots, a bed on A2 that is linked to nothing. */
function base(): Timeline {
	return {
		tracks: [
			track('v1', 'video', [clip('c1', 5, 10, 1, { link_id: 'g1', source_audio: false }), clip('c2', 30, 8, 12, { link_id: 'g2', source_audio: false })]),
			track('a1', 'audio', [clip('s1', 5, 10, 1, { link_id: 'g1' }), clip('s2', 30, 8, 12, { link_id: 'g2' })]),
			track('a2', 'audio', [clip('bed', 0, 30, 0, { asset_id: 'b' })])
		]
	} as unknown as Timeline;
}

const cutThenRestore = (from: number, to: number, restoreFrom = from, restoreTo = to) => {
	const t0 = base();
	const cut = ops.cutRange(structuredClone(t0), env(), 'c1', from, to).timeline;
	const back = ops.restoreRange(cut, env(), 'a', restoreFrom, restoreTo, 'v1').timeline;
	return { t0, cut, back };
};

describe('restoring what a cut took out', () => {
	test('the whole range of a cut in the middle is the timeline it came from, sound and shots after it included', () => {
		const { t0, cut, back } = cutThenRestore(8, 11);
		expect(shape(cut)).not.toEqual(shape(t0));
		expect(shape(back)).toEqual(shape(t0));
	});

	test('a cut at the head and one at the tail', () => {
		for (const [from, to] of [
			[5, 8],
			[12, 15]
		]) {
			const { t0, back } = cutThenRestore(from, to);
			expect(shape(back)).toEqual(shape(t0));
		}
	});

	test('a part of a larger cut comes back from either end, and the rest after it is the whole', () => {
		const t0 = base();
		const cut = ops.cutRange(structuredClone(t0), env(), 'c1', 8, 12).timeline;
		const front = ops.restoreRange(cut, env(), 'a', 8, 10, 'v1').timeline;
		const rest = ops.restoreRange(front, env(), 'a', 10, 12, 'v1').timeline;
		expect(shape(rest)).toEqual(shape(t0));
		const back = ops.restoreRange(cut, env(), 'a', 10, 12, 'v1').timeline;
		expect(shape(ops.restoreRange(back, env(), 'a', 8, 10, 'v1').timeline)).toEqual(shape(t0));
	});

	test('the fades the cut took off the ends come back', () => {
		const t0 = base();
		for (const c of [t0.tracks[0].clips[0], t0.tracks[1].clips[0]]) Object.assign(c, { fade_in: 0.5, fade_out: 0.5 });
		const cut = ops.cutRange(structuredClone(t0), env(), 'c1', 8, 11).timeline;
		expect(shape(ops.restoreRange(cut, env(), 'a', 8, 11, 'v1').timeline)).toEqual(shape(t0));
	});

	test('the ripple mode is not looked at, and the answer says how far everything moved', () => {
		const { cut } = cutThenRestore(8, 11);
		const on = ops.restoreRange(cut, env({ ripple: true }), 'a', 8, 11, 'v1');
		const off = ops.restoreRange(cut, env({ ripple: false }), 'a', 8, 11, 'v1');
		expect(shape(on.timeline)).toEqual(shape(off.timeline));
		expect(on.result.seconds).toBeCloseTo(3, 9);
		expect(on.result.closed).toBe(true);
		expect(on.label).toBe('Restore range');
	});

	test('the unlinked bed stays where it was and the linked shots after the cut follow', () => {
		const { cut, back } = cutThenRestore(8, 11);
		expect(back.tracks[2].clips[0].timeline_start).toBe(0);
		expect(back.tracks[0].clips[1].timeline_start).toBe(12);
		expect(cut.tracks[0].clips.find((c) => c.source_in === 30)!.timeline_start).toBe(9);
	});

	test('with the links off only the named track comes back', () => {
		const { cut } = cutThenRestore(8, 11);
		const alone = ops.restoreRange(cut, env({ links: false }), 'a', 8, 11, 'v1').timeline;
		expect(alone.tracks[0].clips).toHaveLength(2);
		expect(alone.tracks[1].clips.length).toBeGreaterThan(2);
	});
});

describe('what it will not put back', () => {
	const refused = (t: Timeline, from: number, to: number, links = true, on: string | undefined = 'v1') => {
		const before = structuredClone(t);
		let message = '';
		try {
			ops.restoreRange(t, env({ links }), 'a', from, to, on);
		} catch (e) {
			message = (e as Error).message;
		}
		expect(t).toEqual(before);
		return message;
	};

	test('footage that is still shown, a range nothing is next to, an empty one', () => {
		const t0 = base();
		expect(refused(t0, 8, 11)).toContain('still shows part of that range');
		const { cut } = cutThenRestore(8, 12);
		expect(refused(cut, 9, 11)).toContain('no clip ends where that range starts');
		expect(refused(cut, 20, 22)).toContain('no clip ends where that range starts');
		expect(refused(cut, 9, 9)).toBe('invalid argument: the range to restore is empty');
		expect(refused(cut, 11, 8)).toContain('ends (0:08.0) before it starts (0:11.0)');
		expect(refused(cut, Number.NaN, 9)).toContain('finite');
	});

	test('a locked track and a locked partner', () => {
		const { cut } = cutThenRestore(8, 11);
		const v = structuredClone(cut);
		v.tracks[0].locked = true;
		expect(refused(v, 8, 11)).toBe('invalid argument: track V1 is locked');
		const a = structuredClone(cut);
		a.tracks[1].locked = true;
		expect(refused(a, 8, 11)).toContain('locked track A1');
	});

	test('clips that do not play plainly, or whose halves differ', () => {
		for (const [what, set, says] of [
			['reverse', (c: Clip) => (c.speed = -1), 'plays in reverse'],
			['speed', (c: Clip) => (c.speed = 2), 'plays at another speed']
		] as const) {
			const t0 = base();
			for (const c of [t0.tracks[0].clips[0], t0.tracks[1].clips[0]]) set(c);
			const cut = ops.cutRange(structuredClone(t0), env(), 'c1', 8, 11).timeline;
			expect(refused(cut, 8, 11), what).toContain(says);
		}
		const { cut } = cutThenRestore(8, 11);
		const differ = structuredClone(cut);
		differ.tracks[0].clips.find((c) => c.source_in > 10 && c.source_in < 12)!.volume = 0.5;
		expect(refused(differ, 8, 11)).toContain('differ');
		const fade = structuredClone(cut);
		fade.tracks[0].clips.find((c) => c.source_in > 10 && c.source_in < 12)!.fade_in = 0.3;
		expect(refused(fade, 8, 11)).toContain('fade or a transition');
	});

	test('a clip that would land on one it is not linked to, and footage that does not reach', () => {
		const { cut } = cutThenRestore(8, 11);
		const lane = structuredClone(cut);
		lane.tracks[1].clips.push(clip('x', 0, 1.5, 4.5, { asset_id: 'b' }));
		expect(refused(lane, 8, 11)).toContain('would lay footage on another clip on A1');
		const t0 = base();
		for (const c of [t0.tracks[0].clips[0], t0.tracks[1].clips[0]]) Object.assign(c, { source_in: 50, source_out: 60 });
		const tail = ops.cutRange(structuredClone(t0), env(), 'c1', 57, 60).timeline;
		expect(refused(tail, 57, 61)).toContain('the range reaches past it');
	});
});

describe('the plan', () => {
	test('names the clips the sync lock is told about: the one that grows, and the shots that join it', () => {
		const { cut } = cutThenRestore(8, 11);
		const plan = planRestore(cut, 'a', 8, 11, true, FOOTAGE, 'v1');
		expect(plan.side).toBe('both');
		expect(plan.seconds).toBeCloseTo(3, 9);
		expect(restoreAnchors(plan)[0]).toBe('c1');
	});

	test('applying a plan twice is refused the second time and changes nothing', () => {
		const { cut } = cutThenRestore(8, 11);
		const plan = planRestore(cut, 'a', 8, 11, true, FOOTAGE, 'v1');
		const t = structuredClone(cut);
		applyRestore(t, plan);
		const once = structuredClone(t);
		expect(() => applyRestore(t, plan)).toThrow();
		expect(t).toEqual(once);
		expect(() => restoreSourceRangeLinked(t, 'a', 8, 11, true, FOOTAGE, 'v1')).toThrow('still shows part of that range');
	});
});

describe('the track the cut was made on', () => {
	/** `base()` with a clip of the bed's footage after everything on V1 that is linked to nothing: where it ends up depends on which track the cut closed. */
	const withFollower = () => {
		const t = base();
		t.tracks[0].clips.push(clip('w', 0, 2, 30, { asset_id: 'b' }));
		return t;
	};
	const attempt = (t: Timeline, on?: string) => {
		try {
			return ops.restoreRange(structuredClone(t), env(), 'a', 8, 11, on);
		} catch (e) {
			return (e as Error).message;
		}
	};

	test('a cut made on the sound asks which track when the choice moves a clip, and is the cut undone when named right', () => {
		const t0 = withFollower();
		const cut = ops.cutRange(structuredClone(t0), env(), 's1', 8, 11).timeline;
		expect(attempt(cut)).toBe(
			'invalid argument: the cut could have been made on V1 or A1, and the clips after it that are not linked to it end up in different places depending on which: say which track it was made on, or undo the cut instead'
		);
		expect(shape((attempt(cut, 'a1') as ops.Edited<Restored>).timeline)).toEqual(shape(t0));
		expect(shape((attempt(cut, 'v1') as ops.Edited<Restored>).timeline)).not.toEqual(shape(t0));
	});

	test('a track that is not there, or has nothing at the range, cannot be the one it was cut on', () => {
		const cut = ops.cutRange(structuredClone(withFollower()), env(), 's1', 8, 11).timeline;
		expect(attempt(cut, 'nope')).toBe('track not found: nope');
		expect(attempt(cut, 'a2')).toBe('invalid argument: A2 has no clip next to that range, so the cut cannot have been made on it');
	});

	test('with nothing unlinked after the cut the choice changes nothing and is not asked', () => {
		const t0 = base();
		const cut = ops.cutRange(structuredClone(t0), env(), 's1', 8, 11).timeline;
		expect(shape((attempt(cut) as ops.Edited<Restored>).timeline)).toEqual(shape(t0));
	});
});

describe('which track it was made on, when only some of them can be restored', () => {
	test('what works on one track only is refused with the reason of the track that fails, not "different places"', () => {
		// A J-cut: put back as a cut made on the picture the sound is whole again; as one made on the sound, the picture's lone piece is not what it would have left.
		const t0 = base();
		Object.assign(t0.tracks[1].clips[0], { source_in: 4.5, source_out: 15.5, timeline_start: 0.5 });
		const cut = ops.cutRange(structuredClone(t0), env(), 'c1', 5, 7).timeline;
		const message = (on?: string) => {
			try {
				ops.restoreRange(structuredClone(cut), env(), 'a', 5, 7, on);
				return '';
			} catch (e) {
				return (e as Error).message;
			}
		};
		const unnamed = message();
		expect(unnamed).toStartWith('invalid argument: if the cut was made on A1: the linked clip on V1 was not cut the way the one on A1 was');
		expect(unnamed).toContain('made on V1 it would be put back');
		expect(unnamed).not.toContain('different places');
		expect(message('v1')).toBe('');
		expect(message('a1')).toStartWith('invalid argument: the linked clip on V1 was not cut the way');
	});

	test('when none can be restored the sentence names its track, unless it does already', () => {
		const t0 = base();
		const cut = ops.cutRange(structuredClone(t0), env(), 'c1', 8, 11).timeline;
		cut.tracks[0].locked = true;
		expect(() => ops.restoreRange(structuredClone(cut), env(), 'a', 8, 11)).toThrow('invalid argument: track V1 is locked');
		const sound = ops.cutRange(structuredClone(t0), env(), 'c1', 8, 11).timeline;
		sound.tracks[1].locked = true;
		expect(() => ops.restoreRange(structuredClone(sound), env(), 'a', 8, 11)).toThrow(
			'invalid argument: if the cut was made on V1: a linked clip is on locked track A1 — unlock it first'
		);
	});

	test('a restore every track agrees on names every clip any of them would flag, in timeline order', () => {
		const t0 = base();
		Object.assign(t0.tracks[1].clips[0], { source_in: 6, timeline_start: 2 });
		const cut = ops.cutRange(structuredClone(t0), env(), 'c1', 5, 7).timeline;
		const named = ops.restoreRange(structuredClone(cut), env(), 'a', 5, 7, 'v1');
		const unnamed = ops.restoreRange(structuredClone(cut), env(), 'a', 5, 7);
		expect(shape(unnamed.timeline)).toEqual(shape(named.timeline));
		expect(named.result.edge_partners).toHaveLength(1);
		expect(unnamed.result.edge_partners).toHaveLength(2);
		const [pictureLane, soundLane] = unnamed.timeline.tracks.map((t) => t.clips.map((c) => c.id));
		expect(unnamed.result.edge_partners).toEqual([pictureLane[0], soundLane[0]]);
		expect(unnamed.result.clips.map((c) => c.id)).toEqual([pictureLane[0], soundLane[0]]);
	});
});

describe('a partner that is not the clip it was cut with', () => {
	const cutAt = (t0: Timeline, from: number, to: number) => ops.cutRange(structuredClone(t0), env(), 'c1', from, to).timeline;

	test('a sound that starts after its picture grows at the picture\'s edge and is listed; inside the picture it is exact', () => {
		const t0 = base();
		Object.assign(t0.tracks[1].clips[0], { source_in: 6, timeline_start: 2 });
		const head = ops.restoreRange(cutAt(t0, 5, 7), env(), 'a', 5, 7, 'v1');
		expect(head.result.edge_partners).toHaveLength(1);
		expect(shape(head.timeline)).not.toEqual(shape(t0));
		const middle = ops.restoreRange(cutAt(t0, 9, 11), env(), 'a', 9, 11, 'v1');
		expect(middle.result.edge_partners).toEqual([]);
		expect(shape(middle.timeline)).toEqual(shape(t0));
	});

	test('a sound of other footage, or out of step, is refused at an edge', () => {
		for (const set of [(c: Clip) => (c.asset_id = 'b'), (c: Clip) => Object.assign(c, { source_in: 25, source_out: 34.5 })]) {
			const t0 = base();
			set(t0.tracks[1].clips[0]);
			expect(() => ops.restoreRange(cutAt(t0, 12, 15), env(), 'a', 12, 15, 'v1')).toThrow('undo the cut instead');
			const middle = ops.restoreRange(cutAt(t0, 9, 11), env(), 'a', 9, 11, 'v1');
			expect(shape(middle.timeline)).toEqual(shape(t0));
		}
	});

	test('a sound that leads its picture is cut in two at the picture\'s edge and is put together again', () => {
		const t0 = base();
		Object.assign(t0.tracks[1].clips[0], { source_in: 4.5, source_out: 15.5, timeline_start: 0.5 });
		for (const [from, to] of [
			[5, 7],
			[13, 15]
		]) {
			const done = ops.restoreRange(cutAt(t0, from, to), env(), 'a', from, to, 'v1');
			expect(shape(done.timeline), `${from}..${to}`).toEqual(shape(t0));
		}
	});
});

describe('clips with keys', () => {
	const keyed = () => {
		const t = base();
		const key = (time: number) => ({ time, scale: 1 + time / 10, pos_x: time / 20, pos_y: 0, rotation: 0, opacity: 1 });
		t.tracks[0].clips[0].keyframes = [key(1), key(5), key(9)] as Clip['keyframes'];
		return t;
	};

	test('a cut over the keys comes back with every one of them, and a cut at the clip start, which took the keys before it, does not', () => {
		const t0 = keyed();
		for (const [from, to] of [
			[7, 9],
			[9, 11],
			[6, 7.5],
			[12, 15]
		]) {
			const cut = ops.cutRange(structuredClone(t0), env(), 'c1', from, to).timeline;
			expect(ops.restoreRange(cut, env(), 'a', from, to, 'v1').timeline.tracks[0].clips[0].keyframes, `${from}..${to}`).toEqual(
				t0.tracks[0].clips[0].keyframes
			);
		}
		const head = ops.cutRange(structuredClone(t0), env(), 'c1', 5, 7).timeline;
		expect(() => ops.restoreRange(head, env(), 'a', 5, 7, 'v1')).toThrow('restore that first (the clip before the cut keeps its animation)');
	});
});

// ---- a cut and its restore, over many cuts ------------------------------------------------------------------------

/** xorshift64*, so a failing seed is the same failure everywhere. */
function rng(seed: number) {
	let x = BigInt(seed) * 0x9e3779b97f4a7c15n + 1n;
	const mask = (1n << 64n) - 1n;
	return () => {
		x ^= x >> 12n;
		x ^= (x << 25n) & mask;
		x ^= x >> 27n;
		return Number(((x * 0x2545f4914f6cdd1dn) & mask) >> 11n) / 2 ** 53;
	};
}

/** Three linked pictures and sounds, J/L-cut when `jl` (the sound leads or trails its picture), each of its own footage. */
function shots(r: () => number, jl: boolean): Timeline {
	const v: Clip[] = [];
	const a: Clip[] = [];
	let at = 1 + Math.round(r() * 2000) / 1000;
	let src = 2;
	for (let i = 0; i < 3; i++) {
		const len = 3 + Math.round(r() * 5000) / 1000;
		const lead = jl ? Math.round((r() - 0.3) * 1000) / 1000 : 0;
		v.push(clip(`v${i}`, src, len, at, { link_id: `g${i}`, source_audio: false }));
		a.push(clip(`s${i}`, src + lead, len, at + lead, { link_id: `g${i}` }));
		src += len + 4;
		at += len + (jl ? 1.5 : Math.round(r() * 1500) / 1000);
	}
	return { tracks: [track('v1', 'video', v), track('a1', 'audio', a)] } as unknown as Timeline;
}

describe('a cut and its restore, over many cuts', () => {
	const SEEDS = 400;
	for (const jl of [false, true]) {
		test(`${jl ? 'J/L-cut' : 'mirrored'} shots: what the cut took comes back, every track as it was, or is refused outright`, () => {
			let restored = 0;
			for (let seed = 1; seed <= SEEDS; seed++) {
				const r = rng(seed * (jl ? 7 : 3));
				const t0 = shots(r, jl);
				const pic = t0.tracks[0].clips[Math.floor(r() * 3)];
				const len = pic.source_out - pic.source_in;
				const a = Math.round((pic.source_in + (0.1 + r() * 0.3) * len) * 1000) / 1000;
				const b = Math.round((a + (0.1 + r() * 0.4) * len) * 1000) / 1000;
				const cut = ops.cutRange(structuredClone(t0), env({ ripple: r() < 0.5 }), pic.id, a, b).timeline;
				const where = `${jl ? 'jl' : 'mirrored'} seed ${seed}`;
				const kept = structuredClone(cut);
				try {
					const back = ops.restoreRange(cut, env(), 'a', a, b, 'v1').timeline;
					expect(shape(back), where).toEqual(shape(t0));
					restored++;
				} catch (e) {
					expect(cut, where).toEqual(kept);
					expect((e as Error).message, where).toMatch(/^invalid argument: /);
					expect(jl, `${where}: ${(e as Error).message}`).toBe(true);
				}
			}
			expect(restored).toBeGreaterThan(SEEDS / 2);
		});
	}
});

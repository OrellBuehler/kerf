import { describe, expect, test } from 'bun:test';
import { cutRange, splitAt, trim, type EditEnv } from './link-ops';
import { goneTokens, indexClips, layoutTranscript, planCut, restorePlans, type TxLayout } from './transcript-select';
import { DEFAULT_TRANSFORM, clipDuration } from './types';
import type { Clip, Timeline, Track, TranscriptSegment } from './types';

// Restore is only offered where it is the cut undone. Seeded, deterministic: an interview (one clip on V1, its sound on A1
// when linked) is split here and there, some pieces given another volume, scale, fade or transition, with b-roll after it
// on V1, another b-roll on V2 linked to its own sound on A1, music on A1, V2 sometimes locked; then one to three cuts of
// a run of words, planned as the panel plans them (`planCut`) and run op by op through the TS mirror of the engine. Every
// Restore offered after them is run too (the same mirror's rippling `trim`), and the timeline it leaves must be the one
// the cuts it undoes never happened on: the other cuts replayed from the start. Compared with each clip's place, footage
// and every property, two pieces of one clip side by side counted as one.

const INTERVIEW = 'a';
/** How many timelines; `KERF_FUZZ_SEEDS=10000 bun test transcript-restore-fuzz` for a longer run. */
const SEEDS = Number(process.env.KERF_FUZZ_SEEDS ?? 1000);
const env: EditEnv = {
	ripple: false,
	links: true,
	footage: new Map([
		['a', 40],
		['b', 40],
		['m', 40]
	]),
	hasAudio: () => true
};

/** 60 words over 30 s, ten to a line. */
const SEGMENTS: TranscriptSegment[] = Array.from({ length: 6 }, (_, l) => ({
	start: l * 5,
	end: l * 5 + 5,
	text: 'w '.repeat(10).trim(),
	words: Array.from({ length: 10 }, (_, k) => {
		const i = l * 10 + k;
		return { text: 'w', start: i * 0.5 + 0.05, end: i * 0.5 + 0.45 };
	})
}));
const layout: TxLayout = layoutTranscript(SEGMENTS);

function rng(seed: number) {
	let s = seed >>> 0;
	return () => {
		s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
		return s / 2 ** 32;
	};
}

const clip = (over: Partial<Clip>): Clip => ({ id: 'x', asset_id: 'a', source_in: 0, source_out: 1, timeline_start: 0, volume: 1, fade_in: 0, fade_out: 0, ...over }) as Clip;

/** One timeline to cut, from a seed. */
function setup(r: () => number): Timeline {
	const linked = r() < 0.7;
	const v1: Clip[] = [clip({ id: 'v', source_out: 30, ...(linked ? { link_id: 'L', source_audio: false } : {}) })];
	const v2: Clip[] = [];
	const a1: Clip[] = linked ? [clip({ id: 's', source_out: 30, link_id: 'L' })] : [];
	if (r() < 0.5) v1.push(clip({ id: 'broll', asset_id: 'b', source_out: 6, timeline_start: 30, ...(r() < 0.5 && linked ? { link_id: 'B' } : {}) }));
	if (v1[1]?.link_id) a1.push(clip({ id: 'broll-sound', asset_id: 'b', source_out: 6, timeline_start: 30, link_id: 'B' }));
	if (r() < 0.5) {
		// Another b-roll over the interview, linked to its own sound on A1 after the interview's.
		const at = 31 + Math.floor(r() * 4);
		v2.push(clip({ id: 'x2', asset_id: 'b', source_in: 10, source_out: 14, timeline_start: at, link_id: 'X' }));
		if (!a1.some((c) => c.timeline_start + clipDuration(c) > at && c.timeline_start < at + 4))
			a1.push(clip({ id: 'y2', asset_id: 'b', source_in: 10, source_out: 14, timeline_start: at, link_id: 'X' }));
		else v2[0].link_id = null;
	}
	if (r() < 0.4) a1.push(clip({ id: 'music', asset_id: 'm', source_out: 5, timeline_start: 37 }));
	let tl = {
		tracks: [
			{ id: 'v1', kind: 'video', name: 'V1', clips: v1 },
			{ id: 'v2', kind: 'video', name: 'V2', clips: v2, locked: r() < 0.15 },
			{ id: 'a1', kind: 'audio', name: 'A1', clips: a1.sort((p, q) => p.timeline_start - q.timeline_start) }
		] as Track[],
		overlays: [],
		markers: []
	} as unknown as Timeline;
	// Splits, each at a moment between words, then a look on some of the pieces (the picture's, now and then the sound's).
	const splits = Math.floor(r() * 4);
	for (let k = 0; k < splits; k++) {
		const pieces = tl.tracks[0].clips.filter((c) => c.asset_id === INTERVIEW);
		const at = Math.round(1 + r() * 27) / 2;
		const on = pieces.find((c) => c.timeline_start < at - 0.1 && c.timeline_start + clipDuration(c) > at + 0.1);
		if (on) tl = splitAt(tl, env, on.id, at).timeline;
	}
	for (const tr of [tl.tracks[0], tl.tracks[2]]) {
		const pieces = tr.clips.filter((c) => c.asset_id === INTERVIEW);
		pieces.forEach((c, i) => {
			if (r() > (tr.id === 'v1' ? 0.35 : 0.15)) return;
			const look = Math.floor(r() * 5);
			if (look === 0) c.volume = 0.5;
			else if (look === 1) c.transform = { ...DEFAULT_TRANSFORM, scale: 1.2 };
			else if (look === 2 && i > 0) c.fade_in = 0.25;
			else if (look === 3 && i < pieces.length - 1) c.fade_out = 0.25;
			else if (look === 4 && i > 0) c.transition_in = { kind: 'crossfade', duration: 0.4 };
		});
	}
	return tl;
}

/** A cut as the panel makes it: the plan for tokens `[t0, t1]`, its ops one after the other. */
function cut(tl: Timeline, [t0, t1]: [number, number]): Timeline | null {
	const idx = indexClips(INTERVIEW, tl.tracks);
	const plan = planCut(
		layout,
		Array.from({ length: t1 - t0 + 1 }, (_, i) => t0 + i),
		goneTokens(layout, idx),
		idx
	);
	if (plan.ops.length === 0 || plan.locked.length > 0) return null;
	try {
		for (const { args = {} } of plan.ops) tl = cutRange(tl, env, args.clip_id as string, args.from as number, args.to as number).timeline;
		return tl;
	} catch {
		return null;
	}
}

const CUT_MARKS = new Set(['id', 'link_id', 'source_in', 'source_out', 'timeline_start', 'fade_in', 'fade_out', 'transition_in']);
const stable = (v: unknown): string => {
	if (Array.isArray(v)) return `[${v.map(stable).join(',')}]`;
	if (v && typeof v === 'object')
		return `{${Object.entries(v)
			.filter(([, x]) => x != null)
			.sort(([a], [b]) => (a < b ? -1 : 1))
			.map(([k, x]) => `${k}:${stable(x)}`)
			.join(',')}}`;
	return JSON.stringify(v);
};
const lookOf = (c: Clip) => stable(Object.fromEntries(Object.entries(c).filter(([k]) => !CUT_MARKS.has(k))));
const n6 = (x: number) => (Math.abs(x) < 5e-7 ? 0 : x).toFixed(6);

/** The timeline as it plays: per track, each clip's place, footage and properties, two pieces of one clip as one. */
function canon(tl: Timeline): string[] {
	return tl.tracks.map((tr) => {
		const runs: Clip[] = [];
		for (const c of [...tr.clips].sort((p, q) => p.timeline_start - q.timeline_start)) {
			const prev = runs[runs.length - 1];
			const joins =
				prev &&
				prev.asset_id === c.asset_id &&
				Math.abs(prev.timeline_start + clipDuration(prev) - c.timeline_start) < 1e-6 &&
				Math.abs(prev.source_out - c.source_in) < 1e-6 &&
				prev.fade_out === 0 &&
				c.fade_in === 0 &&
				!c.transition_in &&
				lookOf(prev) === lookOf(c);
			if (joins) runs[runs.length - 1] = { ...prev, source_out: c.source_out, fade_out: c.fade_out };
			else runs.push({ ...c });
		}
		return `${tr.id}: ${runs
			.map((c) => `${c.asset_id}@${n6(c.timeline_start)} ${n6(c.source_in)}-${n6(c.source_out)} f${c.fade_in}/${c.fade_out} t${stable(c.transition_in)} ${lookOf(c)}`)
			.join(' | ')}`;
	});
}

describe('restore is the cut undone, or not offered', () => {
	test('seeded timelines', () => {
		let offers = 0;
		const mismatches: string[] = [];
		let wholePieces = 0;
		for (let seed = 1; seed <= SEEDS; seed++) {
			const r = rng(seed);
			const start = setup(r);
			const cuts: [number, number][] = [];
			/** Whether each cut took a whole clip of the interview out (an id that is gone after it). */
			const tookWhole: boolean[] = [];
			const ids = (t: Timeline) => t.tracks.flatMap((tr) => tr.clips).filter((c) => c.asset_id === INTERVIEW).map((c) => c.id);
			let tl: Timeline | null = start;
			const n = 1 + Math.floor(r() * 3);
			for (let k = 0; k < n && tl; k++) {
				const t0 = Math.floor(r() * 58);
				const run: [number, number] = [t0, Math.min(59, t0 + Math.floor(r() * 12))];
				const next = cut(tl, run);
				if (next) {
					const after = new Set(ids(next));
					tookWhole.push(ids(tl).some((id) => !after.has(id)));
					tl = next;
					cuts.push(run);
				}
			}
			if (!tl || cuts.length === 0) continue;
			const idx = indexClips(INTERVIEW, tl.tracks);
			const { plans } = restorePlans(layout, goneTokens(layout, idx), idx);
			for (const plan of plans) {
				offers++;
				const args = plan.op.args ?? {};
				let restored: Timeline;
				try {
					restored = trim(tl, { ...env, ripple: true }, args.clip_id as string, undefined, args.source_out as number).timeline;
				} catch (e) {
					mismatches.push(`seed ${seed}: offered, then refused: ${(e as Error).message}`);
					continue;
				}
				// What it should be: the cuts it does not undo, replayed on the timeline before any.
				const undone = (run: [number, number]) => run[0] >= plan.first && run[1] <= plan.last;
				const kept = cuts.filter((run) => !undone(run));
				let expected: Timeline | null = start;
				for (const run of kept) expected = expected && cut(expected, run);
				if (!expected) continue;
				const got = canon(restored);
				const want = canon(expected);
				if (got.join('\n') === want.join('\n')) continue;
				// A cut that took a whole piece out (one of the setup's, or one an earlier cut made) leaves the pieces either side
				// back to back, as two excerpts of one asset: the documented case where Restore is offered and fills the gap in the
				// look and marks of the piece before — the timeline cannot tell it from a cut. Anything else is a wrong restore.
				if (cuts.some((run, k) => undone(run) && tookWhole[k])) wholePieces++;
				else mismatches.push(`seed ${seed}, cuts ${JSON.stringify(cuts)}, restore ${plan.first}-${plan.last}:\n  got  ${got.join('\n       ')}\n  want ${want.join('\n       ')}`);
			}
		}
		// eslint-disable-next-line no-console
		console.log(`restore fuzz: ${offers} offers, ${mismatches.length} mismatches, ${wholePieces} whole pieces cut out`);
		if (process.env.KERF_FUZZ_SHOW) for (const m of mismatches) console.log(m);
		expect(mismatches.slice(0, 3)).toEqual([]);
		expect(offers).toBeGreaterThan(300);
		// The documented case is real but rare here; it is counted, not hidden.
		expect(wholePieces).toBeLessThan(offers / 20);
	}, 20 * SEEDS);
});

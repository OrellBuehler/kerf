import { describe, expect, test } from 'bun:test';
import {
	NEUTRAL_LOOK,
	allHave,
	drawsPicture,
	isNeutralLook,
	lookLabel,
	lookOf,
	lookParts,
	lookTargets,
	planAddAudioEffect,
	planAddVideoEffect,
	planAudioChain,
	planColor,
	planLook,
	planReset,
	planTooBig,
	lutNotice,
	selectionLine,
	playsSound,
	resetChanges,
	sameLook,
	soundTargets,
	type Look
} from './looks';
import { COLOR_LOOKS } from './style-presets';
import { lutProblem } from './lut-problem';
import { DEFAULT_COLOR, GENERATED_ASSET, type Asset, type Clip, type Timeline } from './types';

// The harness's shape: V1 `c1` (interview, sound detached) and `c2` (b-roll) over A1 `c3` (the interview's sound), a
// title on V2 and a music bed on A2.
const clip = (id: string, start: number, over: Partial<Clip> = {}): Clip => ({
	id,
	asset_id: 'broll',
	source_in: 0,
	source_out: 4,
	timeline_start: start,
	volume: 1,
	fade_in: 0,
	fade_out: 0,
	...over
});
const assets: Pick<Asset, 'id' | 'streams'>[] = [
	{ id: 'interview', streams: [{ kind: 'video' }, { kind: 'audio' }] as Asset['streams'] },
	{ id: 'broll', streams: [{ kind: 'video' }, { kind: 'audio' }] as Asset['streams'] },
	{ id: 'still', streams: [{ kind: 'video', image: true }] as Asset['streams'] },
	{ id: 'music', streams: [{ kind: 'audio' }] as Asset['streams'] }
];
const cool = COLOR_LOOKS.find((l) => l.id === 'cool')!.color;

function cut(): Timeline {
	return {
		tracks: [
			{
				id: 'v1',
				kind: 'video',
				name: 'V1',
				clips: [clip('c1', 0, { asset_id: 'interview', source_audio: false }), clip('c2', 4)]
			},
			{
				id: 'v2',
				kind: 'video',
				name: 'V2',
				clips: [clip('t1', 1, { asset_id: GENERATED_ASSET, generator: { kind: 'title', name: 'Hi', svg: '<svg/>' } as Clip['generator'] })]
			},
			{ id: 'a1', kind: 'audio', name: 'A1', clips: [clip('c3', 0, { asset_id: 'interview' })] },
			{ id: 'a2', kind: 'audio', name: 'A2', clips: [clip('m1', 0, { asset_id: 'music' })] }
		]
	} as Timeline;
}
const all = ['c1', 'c2', 't1', 'c3', 'm1'];
const byId = (t: Timeline, id: string) => t.tracks.flatMap((tr) => tr.clips).find((c) => c.id === id)!;

describe('what a look is', () => {
	test('the five colour numbers, the grade as the backend keeps it, and the video effects; never the sound', () => {
		const c = clip('x', 0, {
			color: { ...cool },
			grade: { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 0.9 }], red: [] }, wheels: null, lut: null },
			effects: [{ type: 'blur', sigma: 3 }],
			audio: [{ type: 'highpass', hz: 80 }]
		});
		const look = lookOf(c);
		expect(look).toEqual({
			color: cool,
			grade: { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 0.9 }] } },
			effects: [{ type: 'blur', sigma: 3 }]
		});
		expect(look).not.toHaveProperty('audio');
	});

	test('is a value of its own: changing the clip afterwards changes nothing in it', () => {
		const c = clip('x', 0, { color: { ...DEFAULT_COLOR }, effects: [{ type: 'blur', sigma: 3 }] });
		const look = lookOf(c);
		(c.effects![0] as { sigma: number }).sigma = 9;
		c.color!.brightness = 0.5;
		expect(look.effects).toEqual([{ type: 'blur', sigma: 3 }]);
		expect(look.color.brightness).toBe(0);
	});

	test('a clip with nothing set is the plain picture, and an old clip without temperature reads it as 0', () => {
		expect(isNeutralLook(lookOf(clip('x', 0)))).toBe(true);
		const old = clip('x', 0, { color: { brightness: 0, contrast: 1, saturation: 1, gamma: 1 } as Clip['color'] });
		expect(lookOf(old).color.temperature).toBe(0);
		expect(sameLook(lookOf(old), NEUTRAL_LOOK)).toBe(true);
	});

	test('two looks are the same whatever order an effect’s fields came in', () => {
		const a: Look = { ...NEUTRAL_LOOK, effects: [{ type: 'chroma_key', color: 'green', similarity: 0.1, blend: 0.1 }] };
		const b: Look = { ...NEUTRAL_LOOK, effects: [{ blend: 0.1, similarity: 0.1, color: 'green', type: 'chroma_key' } as Look['effects'][0]] };
		expect(sameLook(a, b)).toBe(true);
	});

	test('is said in a few words', () => {
		expect(lookParts(NEUTRAL_LOOK)).toBe('nothing');
		expect(
			lookParts({ color: cool, grade: { wheels: { shadows: { x: 0.2, y: 0, lightness: 0 }, midtones: { x: 0, y: 0, lightness: 0 }, highlights: { x: 0, y: 0, lightness: 0 } }, lut: { path: '/l.cube', intensity: 1 } }, effects: [{ type: 'grayscale' }, { type: 'vignette' }] })
		).toBe('color, wheels, LUT, 2 effects');
	});
});

describe('which clips take one', () => {
	test('a look goes on what draws a picture: footage with a picture and titles, on a picture track', () => {
		const t = cut();
		expect(lookTargets(t, assets, all).map((c) => c.id)).toEqual(['c1', 't1', 'c2']);
		// The sound half of a linked pair has the picture's asset and draws nothing.
		expect(drawsPicture(byId(t, 'c3'), t.tracks[2], assets)).toBe(false);
	});

	test('audio effects go on what plays sound of its own: not a picture whose sound was detached, not a title', () => {
		const t = cut();
		expect(soundTargets(t, assets, all).map((c) => c.id)).toEqual(['c3', 'm1', 'c2']);
		expect(playsSound(byId(t, 'c1'), assets)).toBe(false);
	});

	test('a clip whose footage the bin no longer has takes neither', () => {
		const t = cut();
		expect(lookTargets(t, [], ['c2'])).toEqual([]);
		expect(soundTargets(t, [], ['c2'])).toEqual([]);
	});
});

describe('the edits that put a look on clips', () => {
	test('a colour look is one set_color per clip that is not already it, with all five numbers', () => {
		const t = cut();
		byId(t, 'c2').color = { ...cool };
		const p = planColor(cool, lookTargets(t, assets, all));
		expect(p.edits).toEqual([
			{ tool: 'set_color', args: { clip_id: 'c1', ...cool } },
			{ tool: 'set_color', args: { clip_id: 't1', ...cool } }
		]);
		expect(p.changed).toEqual(['c1', 't1']);
	});

	test('a whole look writes only the parts that differ, and nothing for a clip that has it', () => {
		const t = cut();
		const look: Look = { color: cool, grade: { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] } }, effects: [{ type: 'blur', sigma: 2 }] };
		byId(t, 'c2').color = { ...cool };
		byId(t, 'c2').grade = { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] } };
		byId(t, 'c2').effects = [{ type: 'blur', sigma: 2 }];
		byId(t, 'c1').grade = { wheels: { shadows: { x: 0.3, y: 0, lightness: 0 }, midtones: { x: 0, y: 0, lightness: 0 }, highlights: { x: 0, y: 0, lightness: 0 } } };
		const p = planLook(look, [byId(t, 'c1'), byId(t, 'c2')]);
		expect(p.changed).toEqual(['c1']);
		expect(p.edits).toEqual([
			{ tool: 'set_color', args: { clip_id: 'c1', ...cool } },
			{ tool: 'set_grade', args: { clip_id: 'c1', curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] }, wheels: {} } },
			{ tool: 'set_video_effects', args: { clip_id: 'c1', effects: [{ type: 'blur', sigma: 2 }] } }
		]);
	});

	test('the plain look takes a LUT off; one with the clip’s own LUT changes only how much of it', () => {
		const t = cut();
		byId(t, 'c1').grade = { lut: { path: '/a.cube', intensity: 1 } };
		byId(t, 'c2').grade = { lut: { path: '/a.cube', intensity: 1 } };
		expect(planLook(NEUTRAL_LOOK, [byId(t, 'c1')]).edits).toEqual([{ tool: 'set_grade', args: { clip_id: 'c1', lut_path: '' } }]);
		const p = planLook({ ...NEUTRAL_LOOK, grade: { lut: { path: '/a.cube', intensity: 0.5 } } }, [byId(t, 'c2')]);
		expect(p.edits).toEqual([{ tool: 'set_grade', args: { clip_id: 'c2', lut_intensity: 0.5 } }]);
		expect([p.lutFile, p.lutLeft]).toEqual([null, []]);
	});

	test('a LUT file a clip does not have goes on with the rest, at the look’s intensity, in the same ops', () => {
		const t = cut();
		byId(t, 'c2').grade = { lut: { path: '/other.cube', intensity: 1 } };
		const p = planLook({ color: cool, grade: { lut: { path: '/a.cube', intensity: 0.6 } }, effects: [] }, [byId(t, 'c1'), byId(t, 'c2')]);
		expect(p.edits).toEqual([
			{ tool: 'set_color', args: { clip_id: 'c1', ...cool } },
			{ tool: 'set_grade', args: { clip_id: 'c1', lut_path: '/a.cube', lut_intensity: 0.6 } },
			{ tool: 'set_color', args: { clip_id: 'c2', ...cool } },
			{ tool: 'set_grade', args: { clip_id: 'c2', lut_path: '/a.cube', lut_intensity: 0.6 } }
		]);
		expect([p.changed, p.lutFile, p.lutLeft]).toEqual([['c1', 'c2'], '/a.cube', []]);
		// Only the LUT differs: the LUT is the change.
		byId(t, 'c1').color = { ...cool };
		const lutOnly = planLook({ color: cool, grade: { lut: { path: '/a.cube', intensity: 1 } }, effects: [] }, [byId(t, 'c1')]);
		expect(lutOnly.edits).toEqual([{ tool: 'set_grade', args: { clip_id: 'c1', lut_path: '/a.cube', lut_intensity: 1 } }]);
		// A path is text: one that starts with `$` is no reference to an earlier op's answer.
		const odd = planLook({ ...NEUTRAL_LOOK, grade: { lut: { path: '$looks/a.cube', intensity: 1 } } }, [byId(t, 'c1')]);
		expect(odd.edits.find((e) => e.tool === 'set_grade')?.args?.lut_path).toBe('$$looks/a.cube');
		expect(odd.lutFile).toBe('$looks/a.cube');
	});

	test('without its LUT file (one that cannot be used) the look leaves each clip’s LUT, names those clips and puts the rest on', () => {
		const t = cut();
		byId(t, 'c2').grade = { lut: { path: '/other.cube', intensity: 1 } };
		const look: Look = { color: cool, grade: { lut: { path: '/a.cube', intensity: 1 } }, effects: [] };
		const p = planLook(look, [byId(t, 'c1'), byId(t, 'c2')], { lut: false });
		expect([p.lutFile, p.lutLeft]).toEqual([null, ['c1', 'c2']]);
		expect(p.edits.every((e) => !('lut_path' in (e.args ?? {})))).toBe(true);
		expect(p.edits.map((e) => [e.tool, e.args?.clip_id])).toEqual([
			['set_color', 'c1'],
			['set_color', 'c2']
		]);
		// A clip that has the file already only has its intensity matched, with or without it.
		byId(t, 'c1').grade = { lut: { path: '/a.cube', intensity: 0.5 } };
		expect(planLook(look, [byId(t, 'c1')], { lut: false }).edits).toContainEqual({ tool: 'set_grade', args: { clip_id: 'c1', lut_intensity: 1 } });
		expect(planLook(look, [byId(t, 'c1')], { lut: false }).lutLeft).toEqual([]);
	});

	test('a clip whose colour is keyed is named: its keys, not the look’s numbers, decide its colour', () => {
		const t = cut();
		byId(t, 'c2').channels = [{ prop: 'saturation', keys: [{ time: 0, value: 1 }, { time: 1, value: 0 }] }];
		expect(planColor(cool, [byId(t, 'c1'), byId(t, 'c2')]).keyed).toEqual(['c2']);
	});

	test('Reset takes the colour numbers back to neutral and leaves the grade (a LUT is costly to choose again) and the effects', () => {
		const t = cut();
		byId(t, 'c1').color = { ...cool };
		byId(t, 'c1').grade = { curves: { red: [{ x: 0, y: 0.2 }, { x: 1, y: 1 }] }, lut: { path: '/a.cube', intensity: 1 } };
		byId(t, 'c1').effects = [{ type: 'grayscale' }];
		byId(t, 'c2').grade = { lut: { path: '/a.cube', intensity: 1 } };
		expect(planReset([byId(t, 'c1'), byId(t, 'c2')]).edits).toEqual([{ tool: 'set_color', args: { clip_id: 'c1', ...DEFAULT_COLOR } }]);
		// A clip with neutral numbers has nothing to reset, whatever its grade.
		expect(resetChanges([byId(t, 'c2')])).toBe(false);
	});

	test('an effect tile adds the effect at the end of every clip’s own chain', () => {
		const t = cut();
		byId(t, 'c2').effects = [{ type: 'grayscale' }];
		const p = planAddVideoEffect({ type: 'blur', sigma: 6 }, [byId(t, 'c1'), byId(t, 'c2')]);
		expect(p.edits).toEqual([
			{ tool: 'set_video_effects', args: { clip_id: 'c1', effects: [{ type: 'blur', sigma: 6 }] } },
			{ tool: 'set_video_effects', args: { clip_id: 'c2', effects: [{ type: 'grayscale' }, { type: 'blur', sigma: 6 }] } }
		]);
		const a = planAddAudioEffect({ type: 'gate', threshold_db: -45 }, [byId(t, 'c3')]);
		expect(a.edits).toEqual([{ tool: 'set_audio_effects', args: { clip_id: 'c3', effects: [{ type: 'gate', threshold_db: -45 }] } }]);
	});

	test('a pasted audio chain replaces each clip’s own, and is nothing where it is the same', () => {
		const t = cut();
		const chain = [{ type: 'highpass', hz: 80 } as const];
		byId(t, 'm1').audio = [{ type: 'highpass', hz: 80 }];
		const p = planAudioChain(chain, [byId(t, 'c3'), byId(t, 'm1')]);
		expect(p.edits).toEqual([{ tool: 'set_audio_effects', args: { clip_id: 'c3', effects: [{ type: 'highpass', hz: 80 }] } }]);
		// The chain handed over is a copy: a later change to the clipboard does not reach the ops.
		(chain[0] as { hz: number }).hz = 200;
		expect(p.edits[0].args?.effects).toEqual([{ type: 'highpass', hz: 80 }]);
	});

	test('a chip is lit only when every clip it would go on has it', () => {
		const t = cut();
		byId(t, 'c1').color = { ...cool };
		const targets = [byId(t, 'c1'), byId(t, 'c2')];
		const isCool = (c: Clip) => sameLook({ ...lookOf(c), color: lookOf(c).color }, { ...lookOf(c), color: cool });
		expect(allHave(targets, isCool)).toBe(false);
		byId(t, 'c2').color = { ...cool };
		expect(allHave(targets, isCool)).toBe(true);
		expect(allHave([], isCool)).toBe(false);
	});

	test('more than one change can carry is refused in words, saying how many clips fit, before anything is asked', () => {
		const many = Array.from({ length: 120 }, (_, i) => clip(`k${i}`, i * 4));
		const look: Look = { color: cool, grade: { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] } }, effects: [{ type: 'vignette' }] };
		const p = planLook(look, many);
		expect(p.edits).toHaveLength(360);
		expect(planTooBig(p)).toBe('That is 120 clips to change at once, more than one change takes: select up to 100 at a time and try again');
		// A colour look is one op a clip: 120 fit.
		expect(planTooBig(planColor(cool, many))).toBeNull();
		expect(planTooBig(p, 400)).toBeNull();
	});

	test('a plan of clips that need different numbers of ops gives the count that fits whichever clips are picked', () => {
		const look: Look = { color: cool, grade: { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] } }, effects: [{ type: 'vignette' }] };
		// 100 clips that need all three ops, then 200 that have the curves and the effect already and need only the colour.
		const heavy = Array.from({ length: 100 }, (_, i) => clip(`h${i}`, i * 4));
		const light = Array.from({ length: 200 }, (_, i) =>
			clip(`l${i}`, 400 + i * 4, { grade: look.grade, effects: [{ type: 'vignette' }] })
		);
		const said = 'That is 300 clips to change at once, more than one change takes: select up to 100 at a time and try again';
		expect(planLook(look, [...heavy, ...light]).edits).toHaveLength(500);
		expect(planTooBig(planLook(look, [...heavy, ...light]))).toBe(said);
		// The order the clips come in changes nothing.
		expect(planTooBig(planLook(look, [...light, ...heavy]))).toBe(said);
	});

	const gone = lutProblem('invalid argument: cannot open LUT /looks/film.cube: No such file or directory (os error 2)');
	const AFTER = " Put the file back and apply the look again, or choose a LUT in the Inspector's LUT section.";

	test('a LUT that could not be used is named with where it is and why, the rest of what went on with it, and a clip with a LUT of its own keeps it', () => {
		const t = cut();
		const look: Look = { color: cool, grade: { lut: { path: '/looks/film.cube', intensity: 1 } }, effects: [] };
		const one = planLook(look, [byId(t, 'c1')], { lut: false });
		expect(lutNotice(one, look, [byId(t, 'c1')], 'Pasted the look onto 1 clip', gone)).toEqual({
			text: 'Pasted the look onto 1 clip — film.cube was left off 1 clip',
			description: `Kerf can't find /looks/film.cube.${AFTER}`
		});
		byId(t, 'c2').grade = { lut: { path: '/looks/other.cube', intensity: 1 } };
		const two = planLook(look, [byId(t, 'c1'), byId(t, 'c2')], { lut: false });
		expect(lutNotice(two, look, [byId(t, 'c1'), byId(t, 'c2')], 'Pasted the look onto 2 clips', gone)?.description).toBe(
			`Kerf can't find /looks/film.cube.${AFTER} One of them keeps the LUT it had.`
		);
		// The file's own refusal decides the words.
		const unreadable = lutProblem('invalid argument: cannot read LUT /looks/film.cube: Permission denied (os error 13)');
		expect(lutNotice(one, look, [byId(t, 'c1')], 'x', unreadable)?.description).toBe(`Kerf can't open /looks/film.cube.${AFTER}`);
		const broken = lutProblem('invalid argument: not a usable .cube LUT (line 3): a row needs three numbers');
		expect(lutNotice(one, look, [byId(t, 'c1')], 'x', broken)?.description).toBe(`/looks/film.cube is not a LUT Kerf can use.${AFTER}`);
		// Only the LUT differed: nothing else went on, and that is what is said.
		byId(t, 'c1').color = { ...cool };
		const lutOnly = planLook(look, [byId(t, 'c1')], { lut: false });
		expect(lutOnly.edits).toEqual([]);
		expect(lutNotice(lutOnly, look, [byId(t, 'c1')], 'unused', gone)?.text).toBe('The LUT film.cube was left off 1 clip');
		// A plan that carried the file left it off nothing: there is nothing to say.
		expect(lutNotice(planLook(look, [byId(t, 'c1')]), look, [byId(t, 'c1')], 'x', gone)).toBeNull();
	});

	test('the clips the LUT was left off are counted where the LUT is said, apart from the clips that changed', () => {
		const look: Look = { color: cool, grade: { lut: { path: '/looks/film.cube', intensity: 1 } }, effects: [] };
		// c1 needs the colour and the LUT, c2 only the LUT: one clip changed, the LUT left off two.
		const t = cut();
		byId(t, 'c2').color = { ...cool };
		const a = planLook(look, [byId(t, 'c1'), byId(t, 'c2')], { lut: false });
		expect([a.changed, a.lutLeft]).toEqual([['c1'], ['c1', 'c2']]);
		expect(lutNotice(a, look, [byId(t, 'c1'), byId(t, 'c2')], 'Pasted the look onto 1 clip', gone)).toEqual({
			text: 'Pasted the look onto 1 clip — film.cube was left off 2 clips',
			description: `Kerf can't find /looks/film.cube.${AFTER}`
		});
		// c2 has the file already: both clips changed, the LUT left off one.
		const u = cut();
		byId(u, 'c2').grade = { lut: { path: '/looks/film.cube', intensity: 1 } };
		const b = planLook(look, [byId(u, 'c1'), byId(u, 'c2')], { lut: false });
		expect([b.changed, b.lutLeft]).toEqual([['c1', 'c2'], ['c1']]);
		expect(lutNotice(b, look, [byId(u, 'c1'), byId(u, 'c2')], 'Pasted the look onto 2 clips', gone)).toEqual({
			text: 'Pasted the look onto 2 clips — film.cube was left off 1 clip',
			description: `Kerf can't find /looks/film.cube.${AFTER}`
		});
		expect(lutNotice(planLook(NEUTRAL_LOOK, [byId(t, 'c1')]), NEUTRAL_LOOK, [byId(t, 'c1')], 'x', gone)).toBeNull();
	});

	test('the line over the looks says how many clips they go on, of how many selected', () => {
		expect(selectionLine(1, 4, 'look')).toBeNull();
		expect(selectionLine(3, 3, 'look')).toBe('3 clips selected — a look or an effect goes on each of them, as one change.');
		expect(selectionLine(3, 4, 'look')).toBe('3 of the 4 selected clips have a picture — a look or an effect goes on each of them, as one change.');
		expect(selectionLine(2, 5, 'sound')).toBe('2 of the 5 selected clips play sound of their own — an audio effect goes on each of them, as one change.');
	});

	test('the revision is named by what it did and, past one, how many clips', () => {
		expect(lookLabel('Paste look', 1)).toBe('Paste look');
		expect(lookLabel('Paste look', 3)).toBe('Paste look (3 clips)');
	});
});

import { describe, expect, test } from 'bun:test';
import { NEUTRAL_LOOK, type Look } from './looks';
import {
	MAX_LOOK_EFFECTS,
	MAX_LOOK_NAME,
	MAX_USER_LOOKS,
	addUserLook,
	checkLookName,
	lookName,
	newLookId,
	parseUserLooks,
	removeUserLook,
	renameUserLook,
	restoreUserLook,
	saveBlocked,
	serializeUserLooks,
	suggestLookName,
	type UserLook
} from './user-looks';
import { DEFAULT_COLOR } from './types';

const teal: Look = {
	color: { brightness: 0, contrast: 1.1, saturation: 1.05, gamma: 1, temperature: -0.2 },
	grade: { wheels: { shadows: { x: -0.3, y: 0, lightness: 0 }, midtones: { x: 0, y: 0, lightness: 0 }, highlights: { x: 0.2, y: 0, lightness: 0 } } },
	effects: [{ type: 'vignette' }]
};
const saved = (id: string, name: string, look: Look = teal): UserLook => ({ id, name, look });

describe('reading what was stored', () => {
	test('what was written reads back the same', () => {
		const looks = [saved('l-aaaaaaaa', 'Teal'), saved('l-bbbbbbbb', 'Mono', { ...NEUTRAL_LOOK, effects: [{ type: 'grayscale' }] })];
		expect(parseUserLooks(JSON.parse(JSON.stringify(serializeUserLooks(looks))))).toEqual(looks);
	});

	test('nothing stored, or not a list, is no looks', () => {
		for (const raw of [null, undefined, 3, 'looks', [], { looks: 'x' }]) expect(parseUserLooks(raw)).toEqual([]);
	});

	test('a look that cannot be read costs only itself, and a second of an id or a name is left out', () => {
		const raw = {
			version: 1,
			looks: [
				{ id: 'l-aaaaaaaa', name: 'Teal', color: teal.color },
				{ id: 'nope', name: 'Bad id' },
				{ id: 'l-bbbbbbbb', name: '   ' },
				{ id: 'l-aaaaaaaa', name: 'Same id' },
				{ id: 'l-cccccccc', name: 'TEAL' },
				{ id: 'l-dddddddd', name: 'Cool' },
				'not a look',
				{ id: 'l-eeeeeeee', name: 'Kept' }
			]
		};
		expect(parseUserLooks(raw).map((l) => l.name)).toEqual(['Teal', 'Kept']);
	});

	test('numbers are held to the engine’s ranges, and what is not a number is the default', () => {
		const [l] = parseUserLooks({
			looks: [{ id: 'l-aaaaaaaa', name: 'Wild', color: { brightness: 9, contrast: -1, saturation: 'x', gamma: 0, temperature: -3 } }]
		});
		expect(l.look.color).toEqual({ brightness: 1, contrast: 0, saturation: DEFAULT_COLOR.saturation, gamma: 0.1, temperature: -1 });
	});

	test('the grade is read part by part and kept as the backend keeps it', () => {
		const [l] = parseUserLooks({
			looks: [
				{
					id: 'l-aaaaaaaa',
					name: 'Graded',
					grade: {
						curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 0.9 }, { x: 'a', y: 1 }], blue: 'x', mastre: [] },
						wheels: { shadows: { x: 0, y: 0, lightness: 0 } },
						lut: { path: '/looks/film.cube', intensity: 4 }
					}
				}
			]
		});
		expect(l.look.grade).toEqual({ curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 0.9 }] }, lut: { path: '/looks/film.cube', intensity: 1 } });
	});

	test('an effect this build does not know is left out, and the others are held to their filter’s range', () => {
		const [l] = parseUserLooks({
			looks: [
				{
					id: 'l-aaaaaaaa',
					name: 'Fx',
					effects: [{ type: 'blur', sigma: 5000 }, { type: 'glow', amount: 2 }, { type: 'chroma_key', similarity: 0 }, { type: 'invert', extra: 1 }]
				}
			]
		});
		expect(l.look.effects).toEqual([
			{ type: 'blur', sigma: 1024 },
			{ type: 'chroma_key', color: 'green', similarity: 0.00001, blend: 0.1 },
			{ type: 'invert' }
		]);
	});

	test('a chroma key whose colour the engine would refuse costs that effect, not the look', () => {
		const [l] = parseUserLooks({
			looks: [
				{
					id: 'l-aaaaaaaa',
					name: 'Keys',
					effects: [
						{ type: 'chroma_key', color: 'not a colour', similarity: 0.2, blend: 0.1 },
						{ type: 'chroma_key', color: 7 },
						{ type: 'chroma_key', color: '0x00FF00@0.5', similarity: 0.2, blend: 0.1 },
						{ type: 'vignette' }
					]
				}
			]
		});
		expect(l.look.effects).toEqual([{ type: 'chroma_key', color: '0x00FF00@0.5', similarity: 0.2, blend: 0.1 }, { type: 'vignette' }]);
	});

	test('a look keeps at most a few dozen effects', () => {
		const [l] = parseUserLooks({ looks: [{ id: 'l-aaaaaaaa', name: 'Many', effects: Array.from({ length: 200 }, () => ({ type: 'invert' })) }] });
		expect(l.look.effects).toHaveLength(MAX_LOOK_EFFECTS);
		expect(saveBlocked([], { ...NEUTRAL_LOOK, effects: Array.from({ length: MAX_LOOK_EFFECTS + 1 }, () => ({ type: 'invert' as const })) })).toBe(
			`A look keeps at most ${MAX_LOOK_EFFECTS} effects, and this clip has ${MAX_LOOK_EFFECTS + 1}`
		);
	});

	test('no more than the most a user may keep', () => {
		const looks = Array.from({ length: MAX_USER_LOOKS + 5 }, (_, i) => ({ id: `l-${String(i).padStart(8, '0')}`, name: `Look ${i}` }));
		expect(parseUserLooks({ looks })).toHaveLength(MAX_USER_LOOKS);
	});
});

describe('names', () => {
	test('are tidied as a workspace’s are, and cut to the chip’s length', () => {
		expect(lookName('  Teal\u200b &\n orange  ')).toBe('Teal & orange');
		expect(Array.from(lookName('x'.repeat(40)))).toHaveLength(MAX_LOOK_NAME);
	});

	test('may not be empty, too long, a built-in look’s or another of the user’s', () => {
		const looks = [saved('l-aaaaaaaa', 'Teal')];
		expect(checkLookName(looks, ' \u200b ')).toEqual({ ok: false, reason: 'Give the look a name' });
		expect(checkLookName(looks, 'x'.repeat(MAX_LOOK_NAME + 1)).ok).toBe(false);
		expect(checkLookName(looks, 'cool')).toEqual({ ok: false, reason: 'There is already a look called Cool' });
		expect(checkLookName(looks, 'TEAL')).toEqual({ ok: false, reason: 'There is already a look called Teal' });
		expect(checkLookName(looks, 'TEAL', 'l-aaaaaaaa')).toEqual({ ok: true, name: 'TEAL' });
		expect(checkLookName(looks, ' Orange ')).toEqual({ ok: true, name: 'Orange' });
	});

	test('a new look is offered the first free “Look n”', () => {
		expect(suggestLookName([])).toBe('Look 1');
		expect(suggestLookName([saved('l-aaaaaaaa', 'Look 1'), saved('l-bbbbbbbb', 'look 2')])).toBe('Look 3');
	});
});

describe('keeping, renaming and deleting', () => {
	test('a look is kept last, as a copy, under a fresh id', () => {
		const looks = [saved('l-aaaaaaaa', 'Teal')];
		const id = newLookId(looks, () => 0);
		expect(id).toBe('l-00000000');
		const look: Look = { ...teal, effects: [{ type: 'blur', sigma: 2 }] };
		const next = addUserLook(looks, id, 'Soft', look);
		(look.effects[0] as { sigma: number }).sigma = 9;
		expect(next.map((l) => l.name)).toEqual(['Teal', 'Soft']);
		expect(next[1].look.effects).toEqual([{ type: 'blur', sigma: 2 }]);
	});

	test('a look already kept, or one past the room, is not kept again, and says why', () => {
		expect(saveBlocked([saved('l-aaaaaaaa', 'Teal')], teal)).toBe('That look is saved already, as Teal');
		const full = Array.from({ length: MAX_USER_LOOKS }, (_, i) => saved(`l-${i}`, `L${i}`, { ...NEUTRAL_LOOK, color: { ...DEFAULT_COLOR, brightness: i / 100 } }));
		expect(saveBlocked(full, teal)).toContain(`${MAX_USER_LOOKS} looks`);
		expect(saveBlocked([], teal)).toBeNull();
	});

	test('rename and delete touch only the look they name; a delete can be put back where it was', () => {
		const looks = [saved('l-aaaaaaaa', 'Teal'), saved('l-bbbbbbbb', 'Warm')];
		expect(renameUserLook(looks, 'l-bbbbbbbb', 'Sunset').map((l) => l.name)).toEqual(['Teal', 'Sunset']);
		const gone = removeUserLook(looks, 'l-aaaaaaaa');
		expect(gone.map((l) => l.name)).toEqual(['Warm']);
		expect(restoreUserLook(gone, looks[0], 0).map((l) => l.name)).toEqual(['Teal', 'Warm']);
		// One of its name came along meanwhile: the put-back is not made.
		expect(restoreUserLook([saved('l-cccccccc', 'teal')], looks[0], 0).map((l) => l.id)).toEqual(['l-cccccccc']);
	});
});

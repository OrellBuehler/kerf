import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
	artworkPoint,
	drawnPresetLine,
	drawnTitleText,
	fitLines,
	plainTitleEdit,
	presetEdit,
	presetLines,
	presetTakesSubtitle,
	presetText,
	presetTextAnchor
} from './title-editor';
import type { SvgOverlay, SvgPresetInfo, SvgPresetKind } from './types';

const preset = (kind: SvgPresetKind, text: string, subtitle?: string | null): Pick<SvgOverlay, 'preset'> => ({
	preset: { kind, params: { text, subtitle, color: '#ffffff', accent: '#ffb000', font: null } }
});
const info = (kind: SvgPresetKind, subtitle: boolean): SvgPresetInfo => ({
	kind,
	label: kind,
	params: [{ name: 'text', required: true }, ...(subtitle ? [{ name: 'subtitle', required: false }] : [])]
});
const engine = (path: string) => readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src', path), 'utf8');

describe('a plain title is one line, as drawtext draws it', () => {
	test('a break is the space the render draws; the same text writes nothing', () => {
		expect(plainTitleEdit({ text: 'Name — Role' }, 'Ada Lovelace')).toBe('Ada Lovelace');
		expect(plainTitleEdit({ text: 'x' }, 'Ada\nLovelace\r\nEngineer Poet')).toBe('Ada Lovelace Engineer Poet');
		expect(plainTitleEdit({ text: 'Same' }, 'Same')).toBeNull();
		expect(plainTitleEdit({ text: 'a b' }, 'a\nb')).toBeNull();
	});

	test('a stored break opens as the space it is drawn as, and nothing typed writes nothing', () => {
		// An agent writes `Name\nRole` through add_text_overlay; drawtext draws "Jane Doe CEO".
		for (const [stored, drawn] of [
			['Jane Doe\nCEO', 'Jane Doe CEO'],
			['Jane Doe\r\nCEO', 'Jane Doe CEO'],
			['Jane Doe\rCEO', 'Jane Doe CEO'],
			['Jane Doe CEO', 'Jane Doe CEO'],
			['a\n\nb', 'a  b']
		]) {
			expect(drawnTitleText(stored)).toBe(drawn);
			// The field opens on that and writes nothing when it is left as it was …
			expect(plainTitleEdit({ text: stored }, drawnTitleText(stored))).toBeNull();
		}
		// … and an edit keeps the word gap the break was drawn as.
		expect(plainTitleEdit({ text: 'Jane Doe\nCEO' }, `${drawnTitleText('Jane Doe\nCEO')}, Acme`)).toBe('Jane Doe CEO, Acme');
	});

	test('the engine says so: a line break in a text overlay collapses to a space', () => {
		// The rule this mirrors, read from the engine so the two cannot drift apart unnoticed.
		expect(engine('engine/cli/text.rs')).toContain("'\\n' | '\\r' | '\\u{2028}' | '\\u{2029}' => clean.push(' ')");
	});
});

describe('an animated preset title takes a second line only as its subtitle', () => {
	test('every preset but Word pop has a subtitle, by its listing first', () => {
		for (const kind of ['fade_up', 'typewriter', 'lower_third'] as const) expect(presetTakesSubtitle(kind, undefined)).toBe(true);
		expect(presetTakesSubtitle('word_pop', undefined)).toBe(false);
		expect(presetTakesSubtitle('lower_third', info('lower_third', false))).toBe(false);
		expect(presetLines(preset('lower_third', 'A'), undefined)).toBe(2);
		expect(presetLines(preset('word_pop', 'A'), undefined)).toBe(1);
		expect(presetLines({ preset: undefined }, undefined)).toBe(0);
	});

	test('the field opens on the text, then the subtitle', () => {
		expect(presetText(preset('lower_third', 'Ada', 'Engineer'), 2)).toBe('Ada\nEngineer');
		expect(presetText(preset('lower_third', 'Ada', null), 2)).toBe('Ada');
		expect(presetText(preset('word_pop', 'Ada', 'kept'), 1)).toBe('Ada');
	});

	test('each part opens as it is drawn, so a break inside the text stays in the text', () => {
		expect(drawnPresetLine('  Jane\tDoe\nCEO  ')).toBe('Jane Doe CEO');
		const o = preset('lower_third', 'Jane Doe\nCEO', 'Keynote');
		expect(presetText(o, 2)).toBe('Jane Doe CEO\nKeynote');
		// Left as it was: nothing written; " 2026" typed at the end goes on the subtitle, and no word moves.
		expect(presetEdit(o, presetText(o, 2), 2)).toBeNull();
		expect(presetEdit(o, `${presetText(o, 2)} 2026`, 2)).toMatchObject({
			patch: { preset_params: { text: 'Jane Doe CEO', subtitle: 'Keynote 2026' } }
		});
		expect(presetText(preset('lower_third', 'A', 'x\ny'), 2)).toBe('A\nx y');
		expect(presetText(preset('word_pop', 'one\ntwo'), 1)).toBe('one two');
	});

	test('no more lines than it has: a paste folds into the last', () => {
		expect(fitLines('a\nb\nc', 2)).toBe('a\nb c');
		expect(fitLines('a\r\nb', 1)).toBe('a b');
		expect(fitLines('a\nb', 2)).toBe('a\nb');
	});

	test('it writes every parameter, the first line the text and the second the subtitle', () => {
		const o = preset('lower_third', 'Your name', 'Your role');
		expect(presetEdit(o, 'Ada Lovelace\nEngineer', 2)).toEqual({
			patch: { preset_params: { text: 'Ada Lovelace', subtitle: 'Engineer', color: '#ffffff', accent: '#ffb000', font: null } }
		});
		// An empty second line takes the subtitle away.
		expect(presetEdit(o, 'Ada', 2)).toMatchObject({ patch: { preset_params: { text: 'Ada', subtitle: null } } });
		// One line keeps the subtitle the title has (Word pop draws none, but the parameter is not dropped).
		expect(presetEdit(preset('word_pop', 'Go', 'kept'), 'Go now', 1)).toMatchObject({ patch: { preset_params: { text: 'Go now', subtitle: 'kept' } } });
	});

	test('nothing changed writes nothing; no text or a long line is refused in the engine`s words', () => {
		expect(presetEdit(preset('lower_third', 'Ada', 'Engineer'), 'Ada\nEngineer', 2)).toBeNull();
		expect(presetEdit(preset('lower_third', 'Ada', null), 'Ada\n  ', 2)).toBeNull();
		expect(presetEdit(preset('lower_third', 'Ada', null), '  \nEngineer', 2)).toEqual({ refused: 'a preset needs some text' });
		expect(presetEdit(preset('lower_third', 'Ada', null), 'x'.repeat(201), 2)).toEqual({ refused: 'text is limited to 200 characters' });
		expect(presetEdit(preset('lower_third', 'Ada', null), `Ada\n${'é'.repeat(201)}`, 2)).toEqual({
			refused: 'subtitle is limited to 200 characters'
		});
		expect(presetEdit(preset('lower_third', 'Ada', null), 'x'.repeat(200), 2)).not.toHaveProperty('refused');
	});

	test('the limits and the words are the engine`s', () => {
		const rs = engine('svg/presets.rs');
		expect(rs).toContain('const MAX_TEXT_CHARS: usize = 200;');
		expect(rs).toContain('"a preset needs some text"');
		expect(rs).toContain('{what} is limited to {MAX_TEXT_CHARS} characters');
	});

	test('the field opens where the preset draws its text', () => {
		expect(presetTextAnchor('lower_third')).toEqual({ x: 0.06, y: 0.74, align: 'start', valign: 'top' });
		expect(presetTextAnchor('fade_up')).toMatchObject({ x: 0.5, y: 0.5 });
		const rs = engine('svg/presets.rs');
		expect(rs).toContain('let x0 = 0.06 * w;');
		expect(rs).toContain('let top = 0.74 * h;');
		// The whole frame: the artwork's point is the frame's.
		const frame = { width: 1920, height: 1080 };
		const whole = artworkPoint({ x: 0, y: 0, width: 1, height: 1 }, frame, frame, { x: 0.06, y: 0.74 });
		expect(whole.x).toBeCloseTo(0.06, 12);
		expect(whole.y).toBeCloseTo(0.74, 12);
		// A box of another shape: the artwork is fitted inside it, centred.
		const p = artworkPoint({ x: 0.5, y: 0, width: 0.5, height: 1 }, frame, frame, { x: 0, y: 0 });
		expect(p.x).toBeCloseTo(0.5, 12);
		expect(p.y).toBeCloseTo(0.25, 12);
	});
});

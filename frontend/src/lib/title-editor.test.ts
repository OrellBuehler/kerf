import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fitLines, plainTitleEdit, presetEdit, presetLines, presetTakesSubtitle, presetText } from './title-editor';
import type { SvgOverlay, SvgPresetInfo, SvgPresetKind } from './types';

const preset = (kind: SvgPresetKind, text: string, subtitle?: string | null): Pick<SvgOverlay, 'preset'> => ({
	preset: { kind, params: { text, subtitle, color: '#ffffff', accent: '#ffb000', font: null } }
});
const info = (kind: SvgPresetKind, subtitle: boolean): SvgPresetInfo => ({
	kind,
	label: kind,
	params: [{ name: 'text', required: true }, ...(subtitle ? [{ name: 'subtitle', required: false }] : [])]
});

describe('a plain title is one line, as drawtext draws it', () => {
	test('a break is the space the render draws; the same text writes nothing', () => {
		expect(plainTitleEdit({ text: 'Name — Role' }, 'Ada Lovelace')).toBe('Ada Lovelace');
		expect(plainTitleEdit({ text: 'x' }, 'Ada\nLovelace\r\nEngineer Poet')).toBe('Ada Lovelace Engineer Poet');
		expect(plainTitleEdit({ text: 'Same' }, 'Same')).toBeNull();
		expect(plainTitleEdit({ text: 'a b' }, 'a\nb')).toBeNull();
	});

	test('the engine says so: a line break in a text overlay collapses to a space', () => {
		// The rule this mirrors, read from the engine so the two cannot drift apart unnoticed.
		const text = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/engine/cli/text.rs'), 'utf8');
		expect(text).toContain("'\\n' | '\\r' | '\\u{2028}' | '\\u{2029}' => clean.push(' ')");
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

	test('nothing changed writes nothing; no text is refused in the engine`s words', () => {
		expect(presetEdit(preset('lower_third', 'Ada', 'Engineer'), 'Ada\nEngineer', 2)).toBeNull();
		expect(presetEdit(preset('lower_third', 'Ada', null), 'Ada\n  ', 2)).toBeNull();
		expect(presetEdit(preset('lower_third', 'Ada', null), '  \nEngineer', 2)).toEqual({ refused: 'a preset needs some text' });
	});
});

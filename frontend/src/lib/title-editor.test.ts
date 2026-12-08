import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
	artworkPoint,
	drawnPresetLine,
	drawnTitleText,
	fitLines,
	plainTitleEdit,
	plainTitleRefusal,
	plainTitleText,
	titleLinesText,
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

const BOX = 'black@0.5';

describe('a plain title with a box is one line, as drawtext draws it', () => {
	test('a break is the space the render draws; the same text writes nothing', () => {
		expect(plainTitleEdit({ text: 'Name — Role', bg: BOX }, 'Ada Lovelace')).toBe('Ada Lovelace');
		expect(plainTitleEdit({ text: 'x', bg: BOX }, 'Ada\nLovelace\r\nEngineer Poet')).toBe('Ada Lovelace Engineer Poet');
		expect(plainTitleEdit({ text: 'Same', bg: BOX }, 'Same')).toBeNull();
		expect(plainTitleEdit({ text: 'a b', bg: BOX }, 'a\nb')).toBeNull();
		expect(plainTitleRefusal({ bg: BOX }, 'a\nb\nc')).toBeNull();
	});

	test('a stored break opens as the space it is drawn as, and nothing typed writes nothing', () => {
		// An agent writes `Name\nRole` and a caption has a box: drawtext draws "Jane Doe CEO".
		for (const [stored, drawn] of [
			['Jane Doe\nCEO', 'Jane Doe CEO'],
			['Jane Doe\r\nCEO', 'Jane Doe CEO'],
			['Jane Doe\rCEO', 'Jane Doe CEO'],
			['Jane Doe CEO', 'Jane Doe CEO'],
			['a\n\nb', 'a  b']
		]) {
			expect(drawnTitleText(stored)).toBe(drawn);
			expect(plainTitleText({ text: stored, bg: BOX })).toBe(drawn);
			// The field opens on that and writes nothing when it is left as it was …
			expect(plainTitleEdit({ text: stored, bg: BOX }, plainTitleText({ text: stored, bg: BOX }))).toBeNull();
		}
		// … and an edit keeps the word gap the break was drawn as.
		const boxed = { text: 'Jane Doe\nCEO', bg: BOX };
		expect(plainTitleEdit(boxed, `${plainTitleText(boxed)}, Acme`)).toBe('Jane Doe CEO, Acme');
	});

	test('the other control characters are dropped, the tab kept, as clean_drawtext does', () => {
		const rs = engine('engine/cli/text.rs');
		// The arms this mirrors: a break is a space; any other `is_control` (Unicode Cc) but a blank is dropped.
		expect(rs).toContain("'\\r' if chars.peek() == Some(&'\\n') => {}");
		expect(rs).toContain('c if c.is_control() && !blank(c) => {}');
		expect(rs).toContain("let blank = |c: char| matches!(c, ' ' | '\\t');");
		const controls = [...Array.from({ length: 0x20 }, (_, i) => i), ...Array.from({ length: 0x21 }, (_, i) => 0x7f + i)].map((c) => String.fromCharCode(c));
		for (const c of controls) {
			const drawn = drawnTitleText(`a${c}b`);
			if (c === '\t') expect(drawn).toBe('a\tb');
			else if (c === '\n' || c === '\r') expect(drawn).toBe('a b');
			else expect(drawn, `U+${c.charCodeAt(0).toString(16).padStart(4, '0')}`).toBe('ab');
		}
		expect(drawnTitleText('Jane\u0000 Doe\u0085\r\nCEO\u2028x')).toBe('Jane Doe CEO x');
		// Not a control: kept.
		expect(drawnTitleText('a\u00a0b\ufeffc')).toBe('a\u00a0b\ufeffc');
	});

	test('the engine says so: a line break in a text overlay collapses to a space', () => {
		// The rule this mirrors, read from the engine so the two cannot drift apart unnoticed.
		expect(engine('engine/cli/text.rs')).toContain("'\\n' | '\\r' | '\\u{2028}' | '\\u{2029}' => clean.push(' ')");
	});
});

describe('a plain title with no box is its lines', () => {
	test('its field opens on the stored text with every break a line feed', () => {
		expect(plainTitleText({ text: 'Name\r\nRole\rCompany\u2028x' })).toBe('Name\nRole\nCompany\nx');
		expect(titleLinesText('a\u0007b\tc\u0085')).toBe('ab\tc');
		expect(plainTitleText({ text: 'One line' })).toBe('One line');
	});

	test('what is typed is written as lines, and what draws the same writes nothing', () => {
		expect(plainTitleEdit({ text: 'Name' }, 'Name\nRole')).toBe('Name\nRole');
		expect(plainTitleEdit({ text: 'Name\nRole' }, 'Name\r\nRole')).toBeNull();
		expect(plainTitleEdit({ text: 'Name\nRole' }, 'Name\nRole\n')).toBeNull();
		expect(plainTitleEdit({ text: 'Name\nRole' }, 'Name Role')).toBe('Name Role');
		expect(plainTitleEdit({ text: 'Name\nRole' }, 'Name\n\nRole')).toBe('Name\n\nRole');
		const stored = { text: 'Jane Doe\nCEO' };
		expect(plainTitleEdit(stored, plainTitleText(stored))).toBeNull();
		expect(plainTitleEdit(stored, 'Jane Doe\nCEO!')).toBe('Jane Doe\nCEO!');
	});

	test('more lines than a title draws are refused in the engine`s words', () => {
		expect(plainTitleRefusal({}, Array(8).fill('x').join('\n'))).toBeNull();
		expect(plainTitleRefusal({}, Array(8).fill('x').join('\n') + '\n\n')).toBeNull();
		expect(plainTitleRefusal({}, Array(9).fill('x').join('\n'))).toBe('a title has at most 8 lines; this one has 9');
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

	test('a preset line splits on Rust`s whitespace, not JS`s: a byte-order mark is a character', () => {
		const rs = engine('svg/presets.rs');
		// `clean_text`: a control is a space, then `split_whitespace` (`char::is_whitespace`, the White_Space property).
		expect(rs).toContain(".map(|c| if c.is_control() { ' ' } else { c })");
		expect(rs).toContain('.split_whitespace()');
		const white = [0x9, 0xa, 0xb, 0xc, 0xd, 0x20, 0x85, 0xa0, 0x1680, ...Array.from({ length: 11 }, (_, i) => 0x2000 + i), 0x2028, 0x2029, 0x202f, 0x205f, 0x3000];
		for (const c of white) expect(drawnPresetLine(`a${String.fromCharCode(c)}b`), `U+${c.toString(16)}`).toBe('a b');
		// Not White_Space in Rust (JS's \s takes U+FEFF): kept, so a subtitle-only edit writes no space into the text.
		for (const c of [0xfeff, 0x200b, 0x180e]) expect(drawnPresetLine(`a${String.fromCharCode(c)}b`)).toBe(`a${String.fromCharCode(c)}b`);
		const o = preset('lower_third', 'Jane\ufeffDoe', 'CEO');
		expect(presetEdit(o, `${presetText(o, 2)} 2026`, 2)).toMatchObject({ patch: { preset_params: { text: 'Jane\ufeffDoe', subtitle: 'CEO 2026' } } });
		// Other controls are spaces, as `is_control` says.
		expect(drawnPresetLine('a\u0001b\u007fc')).toBe('a b c');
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

describe('the Inspector`s title fields show the text as drawn too', () => {
	const inspector = readFileSync(join(import.meta.dir, 'components/editor/Inspector.svelte'), 'utf8');

	test('a plain title`s Text and a preset`s Text and Subtitle open on the drawn text, not the stored one', () => {
		// A title with a box is an input of one line, with no box a field of lines: neither opens on the stored text, which an
		// `<input>` would take the line break out of ("Jane DoeCEO" on any edit).
		expect(inspector).toContain('value={plainTitleText(o)}');
		expect(inspector).toContain('value={drawnPresetLine(preset.params.text)}');
		expect(inspector).toContain("value={drawnPresetLine(preset.params.subtitle ?? '')}");
		expect(inspector).not.toContain('value={o.text}');
		expect(inspector).not.toContain('value={preset.params.text}');
	});

	test('a title with no box is a field of several lines, written when it is left', () => {
		expect(inspector).toMatch(/\{#if titleHasBox\(o\)\}\s*<input/);
		expect(inspector).toMatch(/\{:else\}\s*<textarea/);
		expect(inspector).toContain('MAX_TITLE_LINES');
	});

	test('and compare against it: a field left drawing what the title draws writes nothing', () => {
		expect(inspector).toContain('const text = plainTitleEdit(t, typed);');
		expect(inspector).toContain('(t) => plainTitleText(t)');
		expect(inspector).toMatch(/drawnPresetLine\(typed\) === drawnPresetLine\(t\.preset\?\.params\.text \?\? ''\) \? null/);
		// What that field holds for a stored break, and what an edit of it writes.
		const stored = { text: 'Jane Doe\nCEO' };
		expect(plainTitleText(stored)).toBe('Jane Doe\nCEO');
		expect(plainTitleEdit(stored, 'Jane Doe\nCEO')).toBeNull();
		expect(plainTitleEdit(stored, 'Jane Doe\nCEO!')).toBe('Jane Doe\nCEO!');
		const boxed = { text: 'Jane Doe\nCEO', bg: 'black@0.5' };
		expect(plainTitleText(boxed)).toBe('Jane Doe CEO');
		expect(plainTitleEdit(boxed, 'Jane Doe CEO')).toBeNull();
		expect(plainTitleEdit(boxed, 'Jane Doe CEO!')).toBe('Jane Doe CEO!');
		expect(drawnPresetLine('Jane Doe\nCEO')).toBe('Jane Doe CEO');
	});
});

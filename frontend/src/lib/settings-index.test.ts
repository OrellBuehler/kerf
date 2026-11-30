import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { ENTRIES, SECTIONS, filterSettings, matches, sectionOrFirst, type SectionId } from './settings-index';
import { ANALYSIS_KINDS } from './analysis-steps';
import { COLOR_GROUPS, SHAPE_TOKENS } from './theme';

const EDITOR = join(import.meta.dir, 'components', 'editor');
const FILES: Record<Exclude<SectionId, 'keyboard'>, string> = {
	general: 'SettingsGeneral.svelte',
	appearance: 'SettingsAppearance.svelte',
	editing: 'SettingsEditing.svelte',
	preview: 'SettingsPreview.svelte',
	performance: 'SettingsPerformance.svelte',
	analysis: 'SettingsAnalysis.svelte',
	agent: 'SettingsAgent.svelte',
	advanced: 'SettingsAdvanced.svelte'
};

/** The ids a section's file answers to: `<SettingRow id="x">` and `filter.shows('x')`. */
function idsIn(file: string): Set<string> {
	const src = readFileSync(join(EDITOR, file), 'utf8');
	const ids = new Set<string>();
	for (const m of src.matchAll(/<SettingRow[^>]*?\bid="([^"{]+)"/g)) ids.add(m[1]);
	for (const m of src.matchAll(/filter\.shows\('([^']+)'\)/g)) ids.add(m[1]);
	for (const m of src.matchAll(/data-setting="([^"{]+)"/g)) ids.add(m[1]);
	return ids;
}

describe('the index and the rows say the same thing', () => {
	for (const [section, file] of Object.entries(FILES)) {
		test(`${section}: every row is searchable and every entry has a row`, () => {
			const found = idsIn(file);
			// Rows that are made in a loop name themselves from data.
			const dynamic = new Set<string>(ANALYSIS_KINDS.map((k) => `analyze-${k.kind}`));
			const entries = new Set(ENTRIES.filter((e) => e.section === section && !dynamic.has(e.id)).map((e) => e.id));
			const rows = new Set([...found].filter((id) => !dynamic.has(id)));
			expect([...rows].sort()).toEqual([...entries].sort());
		});
	}

	test('the looped rows are in the index too', () => {
		const src = readFileSync(join(EDITOR, FILES.analysis), 'utf8');
		expect(src).toContain('id="analyze-{k.kind}"');
		for (const k of ANALYSIS_KINDS) expect(ENTRIES.some((e) => e.id === `analyze-${k.kind}`)).toBe(true);
	});

	test('ids are unique and every entry is in a known section', () => {
		const ids = ENTRIES.map((e) => e.id);
		expect(new Set(ids).size).toBe(ids.length);
		const known = new Set(SECTIONS.map((s) => s.id));
		for (const e of ENTRIES) expect(known.has(e.section), e.id).toBe(true);
	});

	test('the sections are the nine the rail lists, General first', () => {
		expect(SECTIONS.map((s) => s.label)).toEqual([
			'General',
			'Appearance',
			'Editing',
			'Preview & playback',
			'Performance',
			'Analysis',
			'Agent',
			'Keyboard',
			'Advanced'
		]);
		expect(sectionOrFirst(undefined)).toBe('general');
		expect(sectionOrFirst('agent')).toBe('agent');
		expect(sectionOrFirst('speech')).toBe('general');
	});
});

describe('searching', () => {
	test('an empty query shows everything', () => {
		const f = filterSettings('   ');
		expect(f.query).toBe('');
		expect(f.ids.size).toBe(ENTRIES.length);
		expect(f.sections).toEqual(SECTIONS.map((s) => s.id));
	});

	test('a word finds the setting by its label, a keyword or the section it is in', () => {
		expect(filterSettings('timecode').ids.has('time-display')).toBe(true);
		expect(filterSettings('loudness').ids.has('analyze-loudness')).toBe(true);
		expect(filterSettings('whisper').ids.has('speech-model')).toBe(true);
		expect(filterSettings('token').ids.has('mcp-token')).toBe(true);
		// a section's name finds all of it
		const advanced = filterSettings('advanced');
		expect(advanced.sections).toEqual(['advanced']);
		expect(advanced.counts.advanced).toBe(ENTRIES.filter((e) => e.section === 'advanced').length);
	});

	test('every word has to match, in any order, in any case', () => {
		expect(filterSettings('RESET layout').ids.has('reset-layout')).toBe(true);
		expect(filterSettings('layout reset').ids.has('reset-layout')).toBe(true);
		expect(filterSettings('reset zebra').ids.size).toBe(0);
		expect(filterSettings('qwertyuiop').sections).toEqual([]);
	});

	test('the counts and the section list agree', () => {
		const f = filterSettings('snap');
		expect(f.ids.has('snap-default')).toBe(true);
		for (const s of SECTIONS) expect(f.counts[s.id] > 0).toBe(f.sections.includes(s.id));
	});

	test('a color, a shape value or a typeface finds the themes row, where the editor opens; so do the themes', () => {
		for (const word of ['scrim', 'kerf-500', 'Waveform', 'Dialog backdrop', 'corner', 'density', 'typeface', 'contrast', 'hex']) {
			expect(filterSettings(word).ids.has('theme'), word).toBe(true);
		}
		for (const g of COLOR_GROUPS) for (const t of g.tokens) expect(filterSettings(t.label).ids.has('theme'), t.label).toBe(true);
		for (const t of SHAPE_TOKENS) expect(filterSettings(t.label).ids.has('theme'), t.label).toBe(true);
		expect(filterSettings('duplicate').ids.has('theme')).toBe(true);
		expect(filterSettings('dark mode').ids.has('theme-follow')).toBe(true);
		expect(matches(ENTRIES[0], '')).toBe(true);
	});
});

/** The words of a row as a person reads them: a `hint="…"` attribute, or a `{#snippet hint()}` with its markup and expressions
 *  taken out (a status line drawn inside one is not prose). */
function hintsIn(file: string): string[] {
	const src = readFileSync(join(EDITOR, file), 'utf8');
	const out = [...src.matchAll(/\bhint="([^"]*)"/g)].map((m) => m[1].replace(/\{[^{}]*\}/g, 'x'));
	for (const m of src.matchAll(/\{#snippet hint\(\)\}([\s\S]*?)\{\/snippet\}/g)) {
		out.push(
			m[1]
				.replace(/<([a-z]+)[^>]*>[\s\S]*?<\/\1>/g, '')
				.replace(/\{[^{}]*\}/g, '')
				.replace(/\s+/g, ' ')
				.trim()
		);
	}
	return out;
}

describe('a row says what it does in two lines', () => {
	// About 90 characters a line at 12 px in the dialog's narrowest text column (a row with a switch, 780 px wide), and
	// two lines of it: what else there is to know is the row's `detail`, behind its More.
	const MAX = 190;
	for (const [section, file] of Object.entries(FILES)) {
		test(`${section}: no row's words run past ${MAX} characters`, () => {
			for (const hint of hintsIn(file)) expect(hint.length, `${hint.slice(0, 60)}… — move the rest to the row's detail`).toBeLessThanOrEqual(MAX);
		});
	}

	test('the rest is behind More: a button that says whether it is open, in the row', () => {
		const row = readFileSync(join(EDITOR, 'SettingRow.svelte'), 'utf8');
		expect(row).toContain('aria-expanded={more}');
		expect(row).toContain("{more ? 'Less' : 'More'}");
		expect(row).toContain('{#if detail && more}');
	});

	test('the Keyboard page opens under a heading like every other section', () => {
		const dialog = readFileSync(join(EDITOR, 'SettingsDialog.svelte'), 'utf8');
		expect(dialog).toContain('<KeyboardSettings heading={sectionHead} />');
		expect(readFileSync(join(EDITOR, 'KeyboardSettings.svelte'), 'utf8')).toContain('{@render heading()}');
		expect(SECTIONS.find((s) => s.id === 'keyboard')!.blurb.length).toBeGreaterThan(0);
	});

	test('the CPU limit is the kit’s slider row, not a bare range input', () => {
		const performance = readFileSync(join(EDITOR, FILES.performance), 'utf8');
		expect(performance).toContain('<SliderRow');
		expect(performance).not.toContain('type="range"');
	});
});

import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { ENTRIES, SECTIONS, entriesFor, filterSettings, matches, sectionOrFirst, type SectionId } from './settings-index';
import { ANALYSIS_KINDS } from './analysis-steps';
import { COLOR_GROUPS, SHAPE_TOKENS } from './theme';
import { PREVIEW_SOURCES } from './proxy-info';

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

	test('the assistant’s providers are found by name, by the server’s and by what is entered', () => {
		const found = (word: string, provider: 'anthropic' | 'openai' | 'custom') => filterSettings(word, entriesFor(provider)).ids;
		for (const word of ['OpenAI', 'Ollama', 'LM Studio', 'local model', 'base URL', 'OpenRouter']) {
			// Whichever provider is chosen, the choice that leads to the others is found.
			for (const provider of ['anthropic', 'openai', 'custom'] as const) {
				expect(found(word, provider).has('assistant-provider'), `${word} ${provider}`).toBe(true);
			}
		}
		for (const word of ['OpenAI', 'Ollama', 'LM Studio', 'local model']) {
			expect(found(word, 'custom').has('assistant-model'), word).toBe(true);
			expect(found(word, 'custom').has('assistant-key'), word).toBe(true);
		}
		for (const word of ['Ollama', 'LM Studio', 'local model', 'base URL', 'server address']) {
			expect(found(word, 'custom').has('assistant-url'), word).toBe(true);
		}
		for (const provider of ['anthropic', 'openai', 'custom'] as const) expect(found('API key', provider).has('assistant-key')).toBe(true);
	});

	test('the rows of a server of the user’s own are not results while another provider is chosen', () => {
		for (const provider of ['anthropic', 'openai'] as const) {
			const ids = entriesFor(provider).map((e) => e.id);
			expect(ids).not.toContain('assistant-url');
			expect(ids).not.toContain('assistant-format');
		}
		expect(entriesFor('custom')).toHaveLength(ENTRIES.length);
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

// ---- measuring a row's words ---------------------------------------------------------------------------------------------
// A row's words are measured at their longest, and an expression in them must say how long it can be: the guard fails closed,
// so a sentence cannot hide in a constant, a call or a template.

/** Expressions that print a value, not words (a time, a count), and the most characters that value takes. */
const VALUES: Record<string, number> = {
	'example(settings.timeMode)': 11,
	'secondsLabel(settings.editing.title_seconds)': 6,
	MAX_THEMES: 2
};
/** Expressions whose words live in another module: measured from that module here. */
const ELSEWHERE: Record<string, number> = {
	'PREVIEW_SOURCES.find((p) => p.source === settings.previewSource)?.hint': Math.max(...PREVIEW_SOURCES.map((p) => p.hint.length))
};
const HOW =
	"write it as a string literal, a ternary of literals (`a + b` is their sum), or TABLE[key] with TABLE declared in the file; a value that is not words goes in VALUES, words kept in another module in ELSEWHERE (settings-index.test.ts)";

/** Where `expr`'s top-level characters are (outside strings, brackets and braces). */
function topLevel(expr: string): boolean[] {
	const top: boolean[] = [];
	let depth = 0;
	let quote = '';
	for (let i = 0; i < expr.length; i++) {
		const c = expr[i];
		if (quote) {
			top.push(false);
			if (c === '\\') {
				top.push(false);
				i++;
			} else if (c === quote) quote = '';
			continue;
		}
		if (c === "'" || c === '"' || c === '`') {
			quote = c;
			top.push(false);
			continue;
		}
		if (c === '(' || c === '[' || c === '{') depth++;
		if (c === ')' || c === ']' || c === '}') depth--;
		top.push(depth === 0 && !'([{)]}'.includes(c));
	}
	return top;
}

/** Whether `expr` is one parenthesised whole: `(a ? 'b' : 'c')`, not `(a) + (b)`. */
function wrapped(expr: string): boolean {
	if (!expr.startsWith('(') || !expr.endsWith(')')) return false;
	let depth = 0;
	let quote = '';
	for (let i = 0; i < expr.length; i++) {
		const c = expr[i];
		if (quote) {
			if (c === '\\') i++;
			else if (c === quote) quote = '';
			continue;
		}
		if (c === "'" || c === '"' || c === '`') quote = c;
		else if (c === '(') depth++;
		else if (c === ')' && --depth === 0 && i < expr.length - 1) return false;
	}
	return true;
}

/** `cond ? a : b` at the top level, as its three parts; null when it is not one (`?.` and `??` are not). */
function ternary(expr: string): [string, string, string] | null {
	const top = topLevel(expr);
	const isQ = (i: number) => top[i] && expr[i] === '?' && expr[i + 1] !== '.' && expr[i + 1] !== '?' && expr[i - 1] !== '?';
	const q = [...expr].findIndex((_, i) => isQ(i));
	if (q < 0) return null;
	let nested = 0;
	for (let i = q + 1; i < expr.length; i++) {
		if (isQ(i)) nested++;
		else if (top[i] && expr[i] === ':') {
			if (nested === 0) return [expr.slice(0, q), expr.slice(q + 1, i), expr.slice(i + 1)];
			nested--;
		}
	}
	return null;
}

/** The most characters `{expr}` can print, or a failure that says how to write it. */
function measure(raw: string, src: string, where: string): number {
	const expr = raw.trim();
	if (expr in VALUES) return VALUES[expr];
	if (expr in ELSEWHERE) return ELSEWHERE[expr];
	const t = ternary(expr);
	if (t) return Math.max(measure(t[1], src, where), measure(t[2], src, where));
	const top = topLevel(expr);
	const plus = [...expr].flatMap((c, i) => (top[i] && c === '+' ? [i] : []));
	if (plus.length) {
		const cuts = [-1, ...plus, expr.length];
		return cuts.slice(1).reduce((n, at, k) => n + measure(expr.slice(cuts[k] + 1, at), src, where), 0);
	}
	if (wrapped(expr)) return measure(expr.slice(1, -1), src, where);
	const lit = /^(['"])((?:\\.|(?!\1)[^\\])*)\1$/s.exec(expr);
	if (lit) return lit[2].length;
	const plain = /^`([^`$\\]*)`$/s.exec(expr);
	if (plain) return plain[1].length;
	const table = /^([A-Za-z_]\w*)\[[^\]]+\]$/.exec(expr)?.[1];
	if (table) {
		const decl = new RegExp(`const ${table}\\b[^=]*=\\s*\\{([\\s\\S]*?)\\n\\t?\\};`).exec(src);
		if (!decl) throw new Error(`${where}: {${expr}} — ${table} is not declared in the file; ${HOW}`);
		const literals = [...decl[1].matchAll(/'((?:\\.|[^'\\])*)'|"((?:\\.|[^"\\])*)"/g)].map((m) => (m[1] ?? m[2]).length);
		return Math.max(0, ...literals);
	}
	throw new Error(`${where}: {${expr}} cannot be measured — ${HOW}`);
}

/** Each top-level `{…}` of `text`, with where it is. */
function braces(text: string): { start: number; end: number; expr: string }[] {
	const out: { start: number; end: number; expr: string }[] = [];
	for (let i = 0; i < text.length; i++) {
		if (text[i] !== '{') continue;
		let depth = 0;
		let quote = '';
		let j = i;
		for (; j < text.length; j++) {
			const c = text[j];
			if (quote) {
				if (c === '\\') j++;
				else if (c === quote) quote = '';
				continue;
			}
			if (c === "'" || c === '"' || c === '`') quote = c;
			else if (c === '{') depth++;
			else if (c === '}' && --depth === 0) break;
		}
		out.push({ start: i, end: j, expr: text.slice(i + 1, j) });
		i = j;
	}
	return out;
}

/** `text` (markup taken out) with each `{…}` as long as it can print at most: the worst case a reader meets. A block tag prints
 *  nothing (every branch's words are counted, which errs long). */
function worstCase(text: string, src = '', where = 'test'): string {
	let out = '';
	let at = 0;
	for (const b of braces(text)) {
		out += text.slice(at, b.start) + (/^[#:/@]/.test(b.expr) ? '' : 'x'.repeat(measure(b.expr, src, where)));
		at = b.end + 1;
	}
	return (out + text.slice(at)).replace(/\s+/g, ' ').trim();
}

/** The words of every row of `file`, at their longest: a `hint="…"` (with its `{…}`), a `hint={…}`, or a `{#snippet hint()}` with its
 *  markup taken out. An expression that cannot be measured fails, with how to write it. */
function hintsIn(file: string): string[] {
	const src = readFileSync(join(EDITOR, file), 'utf8');
	const out = [...src.matchAll(/\bhint="([^"]*)"/g)].map((m) => worstCase(m[1], src, file));
	// `hint={…}`: the attribute's own expression, found by its brace
	const marked = src.replace(/\bhint=(?=\{)/g, '\u0000');
	for (const b of braces(marked)) if (marked[b.start - 1] === '\u0000') out.push('x'.repeat(measure(b.expr, src, file)));
	for (const m of src.matchAll(/\{#snippet hint\(\)\}([\s\S]*?)\{\/snippet\}/g)) out.push(worstCase(m[1].replace(/<[^>]*>/g, ' '), src, file));
	return out;
}

/** The runs of words of every `{#snippet now()}` of `file` — between tags and block tags, each expression as its longest literal (a
 *  value from the machine or the server counts as nothing: it is not words written here). */
function nowRunsIn(file: string): string[] {
	const src = readFileSync(join(EDITOR, file), 'utf8');
	const out: string[] = [];
	for (const m of src.matchAll(/\{#snippet now\(\)\}([\s\S]*?)\{\/snippet\}/g)) {
		const body = m[1].replace(/<[^>]*>/g, '\u0000');
		let text = '';
		let at = 0;
		for (const b of braces(body)) {
			const literals = [...b.expr.matchAll(/'((?:\\.|[^'\\])*)'|"((?:\\.|[^"\\])*)"/g)].map((l) => l[1] ?? l[2]);
			text += body.slice(at, b.start) + (/^[#:/@]/.test(b.expr) ? '\u0000' : literals.sort((a, z) => z.length - a.length)[0] ?? '');
			at = b.end + 1;
		}
		text += body.slice(at);
		out.push(...text.split('\u0000').map((r) => r.replace(/\s+/g, ' ').trim()).filter(Boolean));
	}
	return out;
}

describe('the measure of a row’s words', () => {
	test('a sentence in an expression is counted at its longest, a sum as a sum, a value at its stated width', () => {
		expect(worstCase("A {on ? 'short' : 'a good deal longer'} B")).toBe(`A ${'x'.repeat(18)} B`);
		expect(worstCase('{#if x}one{:else}two{/if}')).toBe('onetwo');
		expect(worstCase("{'ab' + 'cde'}")).toBe('x'.repeat(5));
		expect(worstCase("{a ? (b ? 'x' : 'four') : 'yy'}")).toBe('x'.repeat(4));
		expect(worstCase("{('ab') + ('c')}")).toBe('x'.repeat(3));
		expect(worstCase('{example(settings.timeMode)}')).toBe('x'.repeat(VALUES['example(settings.timeMode)']));
	});

	test('fails closed: what it cannot measure is an error that says how to write it', () => {
		for (const expr of ['CONST', 'OBJ.key', 'fn(x)', '`${n} s left`', "parts.join(' ')", "on ? 'a' : other", "T[k] ?? 'x'"])
			expect(() => measure(expr, '', 'test'), expr).toThrow(/string literal, a ternary of literals/);
	});

	test('reads the table a hint looks up in, and the words another module keeps', () => {
		const analysis = hintsIn(FILES.analysis);
		expect(analysis).toContain('x'.repeat(Math.max(...Object.values(KIND_HELP_LENGTHS))));
		expect(ELSEWHERE['PREVIEW_SOURCES.find((p) => p.source === settings.previewSource)?.hint']).toBeGreaterThan(150);
	});
});

/** The longest of SettingsAnalysis' KIND_HELP, read off the file, to check the table is what the guard measured. */
const KIND_HELP_LENGTHS: Record<string, number> = (() => {
	const src = readFileSync(join(EDITOR, FILES.analysis), 'utf8');
	const decl = /const KIND_HELP\b[^=]*=\s*\{([\s\S]*?)\n\t?\};/.exec(src)![1];
	return Object.fromEntries([...decl.matchAll(/(\w+):\s*'((?:\\.|[^'\\])*)'/g)].map((m) => [m[1], m[2].length]));
})();

describe('a row says what it does in two lines', () => {
	// About 90 characters a line at 12 px in the dialog's narrowest text column (a row with a switch, 780 px wide), and
	// two lines of it: what else there is to know is the row's `detail`, behind its More.
	const MAX = 190;
	for (const [section, file] of Object.entries(FILES)) {
		test(`${section}: no row's words run past ${MAX} characters`, () => {
			for (const hint of hintsIn(file)) expect(hint.length, `${hint.slice(0, 60)}… — move the rest to the row's detail`).toBeLessThanOrEqual(MAX);
		});
	}

	// A row's `now` (a check of the machine, the server's state) is a line under the words: each run of its words fits on one line
	// and a half, so it never reads as more prose.
	const NOW_MAX = 120;
	for (const [section, file] of Object.entries(FILES)) {
		test(`${section}: no run of a row's now line passes ${NOW_MAX} characters`, () => {
			for (const run of nowRunsIn(file)) expect(run.length, `${run.slice(0, 60)}…`).toBeLessThanOrEqual(NOW_MAX);
		});
	}

	test('the rest is behind More: a button that says whether it is open, in the row', () => {
		const row = readFileSync(join(EDITOR, 'SettingRow.svelte'), 'utf8');
		expect(row).toContain('aria-expanded={more}');
		expect(row).toContain("{more ? 'Less' : 'More'}");
		// Every row has one: its name says which row it is about, and begins with the word on it.
		expect(row).toContain('aria-label="{more ? \'Less\' : \'More\'} about {label}"');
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
		// A drag moves the chips, the cores and the words with it; what is written is on the presets' 5 % steps.
		expect(performance).toContain('onLive={(v) => (live = v)}');
		expect(performance).toContain('threadsFor(cores, live, settings.cpuMinPercent)');
		expect(performance).toContain('settings.setCpuPercent(snapPercent(v, settings.cpuMinPercent))');
	});
});

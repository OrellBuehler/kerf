import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'svelte/compiler';
import { posix, SRC, uiSources } from './test-sources';

// The controls kit is the only vocabulary for a chip, a number in a box, a heading over a group and a panel's inset: the
// review found four chips at three heights, seven number fields, four heading idioms and four insets (8 / 10 / 12 / 14 px).
// Each was moved onto the kit (`Chip` / `ChoiceChips`, `NumberField`, `SectionHead`, `--panel-pad`); this fails when a
// hand-built one comes back. The exceptions are named, each with why.

const read = (path: string) => readFileSync(join(SRC, path), 'utf8');
const EDITOR = 'lib/components/editor/';
const sources = uiSources(SRC).map(posix);
const svelte = sources.filter((f) => f.endsWith('.svelte'));
const name = (f: string) => f.slice(f.lastIndexOf('/') + 1);

/** The declarations of a rule in a component's `<style>` (or a stylesheet), by its selector. */
function rule(source: string, selector: string): string {
	const at = source.indexOf(`${selector} {`);
	expect(at, `${selector} is not in the stylesheet`).toBeGreaterThan(-1);
	return source.slice(source.indexOf('{', at) + 1, source.indexOf('}', at));
}

describe('a chip is the kit’s', () => {
	test('no chip is drawn by a style helper', () => {
		const offenders = sources.filter((f) => /\bconst chip\s*=\s*\([^)]*\)\s*(?::\s*string\s*)?=>|function chip\s*\(|style="?\{chip\(/.test(read(f)));
		expect(offenders).toEqual([]);
		expect(sources).not.toContain('lib/chip.ts');
		expect(sources).not.toContain('lib/settings-ui.ts');
	});

	// The theme list in Settings › Appearance is a list of rows you pick one of: a radio group, not chips.
	const RADIO_ROWS = ['SettingsAppearance.svelte'];

	test('a plain button is a radio only in ChoiceChips (and the theme list’s rows)', () => {
		const offenders = svelte.filter(
			(f) => /<button\b(?:=>|[^>])*\brole="radio"/.test(read(f)) && name(f) !== 'ChoiceChips.svelte' && !RADIO_ROWS.includes(name(f))
		);
		expect(offenders).toEqual([]);
		for (const f of RADIO_ROWS) expect(read(`${EDITOR}${f}`), `${f} is no exception any more`).toMatch(/<button\b(?:=>|[^>])*\brole="radio"/);
	});

	test('ChoiceChips draws Chips: one height, one on look, the disabled ink rather than a dimmed copy', () => {
		const chips = read(`${EDITOR}ChoiceChips.svelte`);
		expect(chips).toContain('<Chip');
		expect(chips).not.toMatch(/opacity/);
		const css = read('lib/styles/controls.css');
		expect(rule(css, '.k-chip')).toMatch(/height:\s*var\(--control-sm\)/);
		expect(css).toContain(".k-chip[aria-checked='true']");
		expect(rule(css, '.k-chip:disabled,\n.k-chip[aria-disabled=\'true\']')).toMatch(/opacity:\s*1/);
	});
});

describe('a number is typed into the kit’s NumberField', () => {
	// Number inputs that are not the kit's box, and why each stays.
	const OWN_NUMBER = new Map<string, string>([
		['NumberField.svelte', 'the kit'],
		['SliderRow.svelte', 'the slider row’s own number, beside its track'],
		['GradeField.svelte', 'a grade wheel’s labelled number, routed through `key-route.ts` with the wheel'],
		['FaderMeter.svelte', 'the mixer’s typed level, a key run with its fader'],
		['TimecodeField.svelte', 'the playhead’s timecode, a readout you can type a place into'],
		['BehaviorsSection.svelte', 'a shake’s seed: a whole number that names a shake, refused (not held) when it is not one'],
		['Inspector.svelte', 'a title colour’s opacity: a `%` that `title-color.ts` reads into the colour’s alpha, written with the swatch and the hex as one colour edit (`commitTitleField`)'],
		['ComposeMusicDialog.svelte', 'a form: its numbers are a draft, checked on Compose and each problem said beside its field'],
		['MarkerDialog.svelte', 'a form: the length is a draft, checked on Save'],
		['FitMusicDialog.svelte', 'a form: the length is a draft, checked on Fit'],
		['TemplateControlEditor.svelte', 'a form: the range is a draft, checked on Save']
	]);
	// The markup is parsed, not matched: a pattern stopped at the first `>` (`oninput={(e) => …}` or `min={a > b ? 1 : 0}`
	// before `type=` hid the input), knew one quoting of `type` of four, and with a `g` flag carried its `lastIndex` from
	// one file into the next.
	interface El {
		type: string;
		name?: string;
		attributes?: { type: string; name: string; value: unknown }[];
		[key: string]: unknown;
	}
	/** An attribute's value as text when it is written out (`"number"`, `'number'`, `number`, `{'number'}`, `` {`number`} ``),
	 *  else `null`. */
	const written = (value: unknown): string | null => {
		if (value === undefined) return null;
		if (value === true) return '';
		const parts = (Array.isArray(value) ? value : [value]) as { type: string; data?: string; expression?: El }[];
		let out = '';
		for (const p of parts) {
			if (p.type === 'Text') out += p.data ?? '';
			else if (p.expression?.type === 'Literal' && typeof p.expression.value === 'string') out += p.expression.value as string;
			else if (p.expression?.type === 'TemplateLiteral' && (p.expression.expressions as unknown[]).length === 0)
				out += (p.expression.quasis as { value: { cooked: string } }[])[0]?.value.cooked ?? '';
			else return null;
		}
		return out;
	};
	/** How many `<input>`s of a component are number inputs: `type` number, or `inputmode` decimal / numeric. */
	const numberInputCount = (source: string): number => {
		let n = 0;
		const walk = (node: unknown) => {
			if (!node || typeof node !== 'object') return;
			if (Array.isArray(node)) return node.forEach(walk);
			const el = node as El;
			if (el.type === 'RegularElement' && el.name === 'input') {
				const value = (attr: string) => written(el.attributes?.find((a) => a.type === 'Attribute' && a.name.toLowerCase() === attr)?.value);
				if (value('type')?.trim().toLowerCase() === 'number' || /^(decimal|numeric)$/i.test(value('inputmode')?.trim() ?? '')) n += 1;
			}
			for (const k of Object.keys(el)) if (k !== 'parent') walk(el[k]);
		};
		walk(parse(source, { modern: true }).fragment);
		return n;
	};
	const numberInputs = (files: { name: string; source: string }[]) =>
		files.filter((f) => numberInputCount(f.source) > 0 && !OWN_NUMBER.has(f.name)).map((f) => f.name);

	test('no other number input', () => {
		expect(numberInputs(svelte.map((f) => ({ name: name(f), source: read(f) })))).toEqual([]);
	});

	test('the scan finds a hand-built field at the top of every file, one after another', () => {
		const planted = '<input type="number" />\n';
		const files = svelte.map((f) => ({ name: name(f), source: read(f) }));
		const two = files.findIndex((f, i) => !OWN_NUMBER.has(f.name) && files[i + 1] && !OWN_NUMBER.has(files[i + 1].name));
		const changed = files.map((f, i) => (i === two || i === two + 1 ? { ...f, source: planted + f.source } : f));
		expect(numberInputs(changed)).toEqual([files[two].name, files[two + 1].name]);
		// …and right after a file that is allowed one
		const own = files.findIndex((f, i) => OWN_NUMBER.has(f.name) && files[i + 1] && !OWN_NUMBER.has(files[i + 1].name));
		expect(numberInputs(files.map((f, i) => (i === own + 1 ? { ...f, source: planted + f.source } : f)))).toEqual([files[own + 1].name]);
	});

	test('the scan finds a number input however its attributes are written', () => {
		for (const markup of [
			'<input oninput={(e) => go(e)} type="number" />',
			'<input min={a > b ? 1 : 0} type="number" />',
			"<input type='number' />",
			'<input type=number />',
			"<input type={'number'} />",
			'<input type={`number`} />',
			'<input TYPE="Number" />',
			'<input class="x" inputmode=decimal />',
			"<input inputmode={'numeric'} />",
			'<div><span>{#if on}<input value={x > 1 ? 2 : 3} type="number">{/if}</span></div>'
		])
			expect(numberInputCount(markup), markup).toBe(1);
		for (const markup of ['<input type="text" />', '<input type={kind} />', '<label>type="number"</label>', '<input inputmode="text" />'])
			expect(numberInputCount(markup), markup).toBe(0);
	});

	test('the Inspector keeps one, the title colour’s opacity', () => {
		const inspector = read(`${EDITOR}Inspector.svelte`);
		expect(numberInputCount(inspector)).toBe(1);
		expect(inspector).toMatch(/inputmode="numeric"[\s\S]{0,400}opacity in percent/);
	});

	test('the adopted fields are the kit’s', () => {
		for (const f of ['MotionTab', 'ExportDialog', 'TemplateSection', 'SettingsEditing', 'Inspector', 'TransitionsTab', 'TitlesControls', 'TextSection'])
			expect(read(`${EDITOR}${f}.svelte`), f).toContain('<NumberField');
		expect(read(`${EDITOR}SettingsEditing.svelte`)).not.toContain('<Btn');
	});

	test('one box: 28 px, three widths, the unit inside it', () => {
		const css = read('lib/styles/controls.css');
		const box = rule(css, '.k-num');
		expect(box).toMatch(/height:\s*var\(--control-sm\)/);
		expect(box).toMatch(/--k-num-w:\s*90px/);
		expect(rule(css, ".k-num[data-size='xs']")).toMatch(/--k-num-w:\s*58px/);
		expect(rule(css, ".k-num[data-size='tc']")).toMatch(/--k-num-w:\s*110px/);
		expect(rule(css, '.k-num-unit')).toMatch(/position:\s*absolute/);
	});
});

describe('a heading over a group is SectionHead', () => {
	test('no hand-drawn overline anywhere', () => {
		expect(sources.filter((f) => /\bk-overline\b/.test(read(f)))).toEqual([]);
		expect(sources.filter((f) => /\bOVERLINE\b/.test(read(f)))).toEqual([]);
		// the settings' own copy of the overline: small caps in the label face, tracked .06em
		expect(svelte.filter((f) => /text-transform:\s*uppercase;\s*letter-spacing:\s*\.06em/.test(read(f)))).toEqual([]);
	});

	test('one margin and a rule of the theme’s line width, on by default', () => {
		const css = read('lib/styles/controls.css');
		expect(rule(css, '.k-head')).toMatch(/margin:\s*12px 0 8px/);
		expect(rule(css, '.k-head-rule')).toMatch(/height:\s*var\(--line-width\)/);
		expect(read(`${EDITOR}SectionHead.svelte`)).toContain('rule = true');
	});
});

describe('every panel is inset by --panel-pad', () => {
	const PAD = 'var(--panel-pad)';
	// Where each panel's content takes its inset from the panel's edge.
	const INLINE: Record<string, string[]> = {
		'Inspector.svelte': [`overflow-y:auto;padding:${PAD}`],
		'LibraryPanel.svelte': [`padding:0 6px 0 ${PAD}`, `overflow-y:auto;padding:${PAD}"><TitlesControls`],
		'MediaBin.svelte': [`overflow-y:auto;padding:${PAD}`],
		'EffectsTab.svelte': [`overflow-y:auto;padding:${PAD}`],
		'TransitionsTab.svelte': [`overflow-y:auto;padding:${PAD}`],
		'AudioTab.svelte': [`overflow-y:auto;padding:${PAD}`],
		'MotionTab.svelte': [`overflow-y:auto;padding:${PAD}`],
		'TranscriptPanel.svelte': [`overflow-y:auto;padding:${PAD}`, `padding:4px ${PAD} ${PAD}`],
		'AgentPanel.svelte': [`padding:0 ${PAD} ${PAD}`, `margin: 0 calc(${PAD} * -1)`],
		'DeliverPanel.svelte': [`<ScrollArea padding="${PAD}">`, `padding:10px ${PAD}`]
	};
	const RULES: Record<string, string[]> = {
		'Scopes.svelte': ['.scopes'],
		'DopeSheet.svelte': ['.bar', '.corner', '.label'],
		'SoundFx.svelte': ['.head', '.library', '.side', '.bar', '.quiet'],
		'ProxyQueue.svelte': ['.head', '.error', '.body']
	};

	test('each panel’s root takes the token', () => {
		for (const [file, needles] of Object.entries(INLINE))
			for (const n of needles) expect(read(`${EDITOR}${file}`), `${file}: ${n}`).toContain(n);
		for (const [file, selectors] of Object.entries(RULES)) {
			const source = read(`${EDITOR}${file}`);
			for (const s of selectors) expect(rule(source, `\t${s}`), `${file} ${s}`).toMatch(/padding:[^;]*var\(--panel-pad\)/);
		}
	});

	test('no panel root goes back to a number', () => {
		const files = [...Object.keys(INLINE), ...Object.keys(RULES)];
		for (const file of files) {
			const source = read(`${EDITOR}${file}`);
			expect(source, file).not.toMatch(/overflow-y:\s*auto;\s*padding:\s*\d+px(?:\s*["}]|\s+\d+px)/);
			expect(source, file).not.toMatch(/<ScrollArea padding="[^"]*\d+px \d+px/);
		}
		for (const [file, selectors] of Object.entries(RULES)) {
			const source = read(`${EDITOR}${file}`);
			for (const s of selectors) expect(rule(source, `\t${s}`), `${file} ${s}`).not.toMatch(/padding:\s*\d+px \d+px/);
		}
	});

	test('the token is a token, and the mixer keeps its console’s 8 px between strips', () => {
		expect(read('lib/styles/kerf-tokens.css')).toMatch(/--panel-pad:\s*12px;/);
		// Two 108 px strips and the 120 px master fit the 370 px the Audio workspace gives the mixer at 1366 px only with 8 px;
		// the strips hold their own content 4 px in, so a strip's words still start 12 px from the panel's edge.
		expect(rule(read(`${EDITOR}Mixer.svelte`), '\t.mixer')).toMatch(/padding:\s*8px;/);
	});
});

describe('a row’s label is one ink', () => {
	test('the slider rows, the form rows and the Inspector’s other rows label in --text-secondary', () => {
		expect(read(`${EDITOR}SliderRow.svelte`)).toMatch(/\.label \{[^}]*color:\s*var\(--text-secondary\)/);
		expect(read(`${EDITOR}FormRow.svelte`)).toMatch(/<label[\s\S]*?color:var\(--text-secondary\)/);
		const inspector = read(`${EDITOR}Inspector.svelte`);
		const labels = [...inspector.matchAll(/style=\{ROW_GRID\}>\s*<span style="([^"]*)"/g)].map((m) => m[1]);
		expect(labels.length).toBeGreaterThan(8);
		for (const l of labels) expect(l).toContain('color:var(--text-secondary)');
		const template = read(`${EDITOR}TemplateSection.svelte`);
		expect(template).toContain("const label = 'font-size:12px;color:var(--text-secondary)'");
		expect(template).toMatch(/style=\{ROW_GRID\}>\s*<span\b[^\n]*? style="\{label\}/);
		expect(read(`${EDITOR}TransitionsTab.svelte`)).toMatch(/<label style="[^"]*color:var\(--text-secondary\)">\s*<span>Length<\/span>/);
	});
});

describe('the settings switch is a switch', () => {
	test('a native checkbox with role="switch", drawn as a track and a knob', () => {
		const sw = read(`${EDITOR}Switch.svelte`);
		expect(sw).toContain('class="k-switch"');
		expect(sw).toContain('type="checkbox"');
		expect(sw).toContain('role="switch"');
		expect(sw).not.toContain('accent-color');
		const css = read('lib/styles/controls.css');
		expect(rule(css, '.k-switch')).toMatch(/appearance:\s*none/);
		expect(css).toContain('.k-switch:checked::before');
	});
});

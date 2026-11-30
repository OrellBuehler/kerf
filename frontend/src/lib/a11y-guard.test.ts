import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'svelte/compiler';
import { posix, SRC, uiSources } from './test-sources';

// What a screen reader is told about a control the eye reads at a glance: a button that is only a
// picture or a ✕ has a name, a chip that is on or off says which, a rail says where you are, and a
// text area shows where keyboard focus is. Each of these was found missing by the review and is a
// few lines to keep right — this keeps them right.

const read = (path: string) => readFileSync(join(SRC, path), 'utf8');
const EDITOR = 'lib/components/editor/';

interface Node {
	type: string;
	name?: string;
	start: number;
	end: number;
	attributes?: { type: string; name: string; value: unknown; start: number; end: number }[];
	fragment?: Node;
	nodes?: Node[];
	[key: string]: unknown;
}

const svelteFiles = uiSources(SRC)
	.filter((f) => f.endsWith('.svelte'))
	.map(posix);

/** Every element (plain or component) of a component: its node, the source and the line. */
function elements(file: string): { node: Node; source: string; at: string }[] {
	const source = read(file);
	const ast = parse(source, { modern: true });
	const out: { node: Node; source: string; at: string }[] = [];
	const walk = (n: unknown) => {
		if (!n || typeof n !== 'object') return;
		if (Array.isArray(n)) return n.forEach(walk);
		const node = n as Node;
		if (node.type === 'RegularElement' || node.type === 'Component')
			out.push({ node, source, at: `${file}:${source.slice(0, node.start).split('\n').length}` });
		for (const k of Object.keys(node)) if (k !== 'parent') walk(node[k]);
	};
	walk(ast.fragment);
	return out;
}

const attr = (node: Node, name: string) => node.attributes?.find((a) => a.type === 'Attribute' && a.name === name);
const hasAttr = (node: Node, name: string) => !!attr(node, name) || !!node.attributes?.some((a) => a.type === 'SpreadAttribute');
const directive = (node: Node, name: string) => node.attributes?.some((a) => a.type === 'UseDirective' && a.name === name);

/** The text a button is made of, in the source: its children with components and tags taken out. */
function textOf(node: Node, source: string): string {
	const out: string[] = [];
	const walk = (n: unknown) => {
		if (!n || typeof n !== 'object') return;
		if (Array.isArray(n)) return n.forEach(walk);
		const x = n as Node;
		if (x.type === 'Text') out.push(String((x as { data?: string }).data ?? ''));
		else if (x.type === 'ExpressionTag' || x.type === 'RenderTag') out.push('{}');
		else if (x.type === 'IfBlock' || x.type === 'EachBlock' || x.type === 'KeyBlock') out.push('{}');
		else if (x.type !== 'Component') for (const k of Object.keys(x)) if (k !== 'parent' && k !== 'attributes') walk(x[k]);
	};
	walk((node.fragment as Node | undefined)?.nodes ?? []);
	void source;
	return out.join('').replace(/\s+/g, ' ').trim();
}

const GLYPHS = /^[×✕✖✗xX+–—‹›«»▸▾▴▼]$/;

describe('buttons are named', () => {
	test('a plain button that is a picture or one glyph has an aria-label, a tooltip that names it, or labelled-by', () => {
		const offenders: string[] = [];
		for (const file of svelteFiles) {
			for (const { node, source, at } of elements(file)) {
				if (node.type !== 'RegularElement' || node.name !== 'button') continue;
				if (hasAttr(node, 'aria-label') || hasAttr(node, 'aria-labelledby') || directive(node, 'tip')) continue;
				const text = textOf(node, source);
				if (text === '' || GLYPHS.test(text)) offenders.push(`${at}  <button> reads as "${text || 'nothing'}"`);
			}
		}
		expect(offenders).toEqual([]);
	});

	test('a close or remove button that is a glyph is a picture with a name, not a ✕ the reader says as "multiplication"', () => {
		const offenders: string[] = [];
		for (const file of svelteFiles) {
			for (const { node, source, at } of elements(file)) {
				if (node.type !== 'RegularElement' || node.name !== 'button') continue;
				const text = textOf(node, source);
				if (/[×✕✖✗]/.test(text) && text.length <= 2) offenders.push(`${at}  <button>${text}</button> — use <Icon n="x"> and an aria-label`);
			}
		}
		expect(offenders).toEqual([]);
	});

	test('the buttons that take a title name themselves from it', () => {
		for (const name of ['IconBtn', 'ToolbarToggle'])
			expect(read(`${EDITOR}${name}.svelte`), name).toContain('aria-label={');
	});
});

describe('a chip that is on or off says which', () => {
	// A plain button styled by a helper (`style={look(on)}`) is a control look drawn by hand: whatever the helper is called
	// (it was `chip(on)`, a copy was renamed), it is one of these, each with why, or it is the kit's (`Chip`,
	// `ChoiceChips`, `ToolbarToggle`, `IconBtn`).
	const HAND_DRAWN = new Map<string, string>([
		['keycap', 'Settings › Keyboard: a shortcut drawn as its keys, an action that records a new one; lit while it records, which its label says'],
		['flagBtn', 'a track header’s flag (S, M, lock): a letter in a 24 px square in its own hue, `aria-pressed`']
	]);
	/** The helper a plain button's style is drawn by, and what it is handed. */
	const helperOf = (node: Node, source: string): { name: string; args: string } | null => {
		const style = attr(node, 'style');
		if (!style) return null;
		const m = /^style="?\{([A-Za-z_$][\w$]*)\(([^()]*(?:\([^()]*\)[^()]*)*)\)/.exec(source.slice(style.start, style.end));
		return m ? { name: m[1], args: m[2].trim() } : null;
	};
	const stated = (node: Node) => ['aria-pressed', 'aria-checked', 'aria-selected', 'aria-current'].some((a) => hasAttr(node, a));

	test('no button is drawn by a look helper but the named ones, and a look that follows a state says the state', () => {
		const offenders: string[] = [];
		const used = new Set<string>();
		for (const file of svelteFiles) {
			for (const { node, source, at } of elements(file)) {
				if (node.type !== 'RegularElement' || node.name !== 'button') continue;
				const helper = helperOf(node, source);
				if (!helper) continue;
				used.add(helper.name);
				if (!HAND_DRAWN.has(helper.name)) offenders.push(`${at}  <button> drawn by ${helper.name}(): use Chip / ChoiceChips / ToolbarToggle, or name it here with why`);
				// `look()` and `look(true)` / `look(false)` are a look; `look(on)` is a state, and says so.
				else if (!['', 'true', 'false'].includes(helper.args.split(',')[0].trim()) && !stated(node))
					offenders.push(`${at}  <button> is ${helper.name}(${helper.args}) and says nothing about being on`);
			}
		}
		expect(offenders).toEqual([]);
		// every exemption is still needed
		for (const name of HAND_DRAWN.keys()) expect(used.has(name), `${name} draws no button any more: drop it`).toBe(true);
	});

	test('no plain button carries the chip’s on wash by hand', () => {
		const offenders: string[] = [];
		for (const file of svelteFiles) {
			for (const { node, source, at } of elements(file)) {
				if (node.type !== 'RegularElement' || node.name !== 'button') continue;
				const style = attr(node, 'style');
				if (style && /--kerf-500\)\s*22%/.test(source.slice(style.start, style.end))) offenders.push(`${at}  <button> with the chip's on wash`);
			}
		}
		expect(offenders).toEqual([]);
	});

	test('the dialogs’ choices are radio chips, and a chip says which is on', () => {
		for (const f of ['VoiceoverDialog', 'MarkerDialog', 'FitMusicDialog'])
			expect(read(`${EDITOR}${f}.svelte`), f).toContain('<ChoiceChips');
		expect(read(`${EDITOR}SettingsPerformance.svelte`)).toContain('<Chip pressed={shown === p.percent}');
		const chip = read(`${EDITOR}Chip.svelte`);
		expect(chip).toContain('aria-pressed={radio ? undefined : pressed}');
		expect(chip).toContain('aria-checked={radio ? pressed : undefined}');
	});

	test('every <Chip> is given `pressed`, so a toggle never reads as an action', () => {
		const offenders: string[] = [];
		let seen = 0;
		for (const file of svelteFiles) {
			for (const { node, at } of elements(file)) {
				if (node.type !== 'Component' || node.name !== 'Chip') continue;
				seen++;
				if (!attr(node, 'pressed')) offenders.push(`${at}  <Chip> without pressed`);
			}
		}
		expect(seen).toBeGreaterThanOrEqual(8);
		expect(offenders).toEqual([]);
	});

	test('a group of radio chips is one tab stop that the arrows move through', () => {
		const chips = read(`${EDITOR}ChoiceChips.svelte`);
		expect(chips.match(/role="radiogroup"[^>]*>/g)?.length).toBe(1);
		expect(chips).toMatch(/role="radiogroup"[^>]*use:roving/);
		expect(chips.match(/role="radio"/g)?.length).toBe(1);
		// the tab stop is `tabStop()`'s pick — the chosen chip if it can take focus, else the first that can
		expect(chips).toContain('tabindex={i === stop ? 0 : -1}');
		expect(chips).toContain('enabled: !o.disabled');
		// every choice in the dialog is one of them
		for (const f of ['SettingsPreview', 'SettingsGeneral'])
			expect(read(`${EDITOR}${f}.svelte`), f).toContain('<ChoiceChips');
		expect(read(`${EDITOR}SettingsDialog.svelte`)).not.toContain('role="radio"');
		// …and a proxy size that cannot be chosen sits out of the tab order with the rest
		expect(read(`${EDITOR}SettingsPreview.svelte`)).toContain("disabled: settings.proxySize === 0 && p.source !== 'original'");
	});

	test('proxy size only moves focus on an arrow: choosing one rebuilds every proxy', () => {
		const preview = read(`${EDITOR}SettingsPreview.svelte`);
		expect(preview).toMatch(/label="Proxy size"[\s\S]*?follow=\{false\}/);
		expect(preview).toMatch(/label="Preview source"/);
		expect(read(`${EDITOR}ChoiceChips.svelte`)).toContain('use:roving={{ follow }}');
		const roving = read('lib/roving.ts');
		expect(roving).toContain('if (follow) radios[to].click();');
	});
});

describe('the settings rail says where you are', () => {
	test('it is a named nav, and the open section is aria-current', () => {
		const settings = read(`${EDITOR}SettingsDialog.svelte`);
		expect(settings).toContain('<nav\n\t\t\taria-label="Settings sections"');
		expect(settings).toContain("aria-current={here ? 'page' : undefined}");
		expect(settings).toContain('const here = !searching && section === s.id');
	});
});

describe('keyboard focus is drawn on a text area too', () => {
	test('the one focus rule lists textarea, so the voiceover script shows the 2 px ring and not the browser’s', () => {
		const layout = read('routes/layout.css');
		const rule = /^:where\(([\s\S]*?)\):focus-visible\s*\{[^}]*outline:\s*var\(--focus-outline\)/m.exec(layout);
		expect(rule, 'the global focus rule').not.toBeNull();
		for (const el of ['button', 'input', 'select', 'textarea']) expect(rule![1]).toContain(el);
	});

	test('the voiceover script sets no outline of its own', () => {
		const vo = read(`${EDITOR}VoiceoverDialog.svelte`);
		const area = /<textarea[\s\S]*?<\/textarea>/.exec(vo)![0];
		expect(area).not.toMatch(/outline/);
	});
});

describe('hit targets are 24 px at least', () => {
	const px = (css: string, selector: string, prop: string): number => {
		const at = css.indexOf(selector + ' {');
		expect(at, `${selector} is not in the stylesheet`).toBeGreaterThan(-1);
		const block = css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at));
		const m = new RegExp(`(?:^|[\\s;])${prop}:\\s*(\\d+)px`).exec(block);
		expect(m, `${selector} has no ${prop}`).not.toBeNull();
		return Number(m![1]);
	};

	test('the workspace tabs, the dock tab’s close X and the sash grip', () => {
		// The height is the density's `--control-tool`, which `theme.test.ts` holds to 24 px at every density.
		expect(read('lib/styles/controls.css').match(/\.k-tab \{[^}]*?height:\s*var\(--control-tool\)/)).not.toBeNull();
		const dock = read('lib/styles/dockview-kerf.css');
		const close = '.dockview-theme-kerf .dv-tab .dv-default-tab .dv-default-tab-action';
		expect(px(dock, close, 'width')).toBeGreaterThanOrEqual(22);
		expect(px(dock, close, 'height')).toBeGreaterThanOrEqual(22);
		// 4 px of line, 8 px to grab: the pseudo-element reaches 2 px past each side
		expect(dock).toContain('.dv-split-view-container.dv-horizontal > .dv-sash-container > .dv-sash::after');
		expect(dock).toContain('inset: 0 -2px');
		expect(dock).toContain('inset: -2px 0');
	});

	test('the title bar’s gear, bell and version chip are 28 px, in line with each other', () => {
		const bar = read(`${EDITOR}TitleBar.svelte`);
		expect(bar.match(/width:28px;height:28px/g)?.length).toBe(2);
		expect(bar).toMatch(/gap:5px;height:28px;padding:0 10px/);
	});

	test('the status bar’s Stop and Logs buttons, the source note that opens the proxy queue and the detached panels’ note and Return fit the 26 px bar at 24 px', () => {
		const status = read(`${EDITOR}StatusBar.svelte`);
		expect(status.match(/height:24px;padding:0 [68]px/g)?.length).toBe(7);
	});

	test('the notification log’s row buttons are 24 px', () => {
		const log = read(`${EDITOR}NotificationCenter.svelte`);
		expect(log.match(/width:24px;height:24px/g)?.length).toBe(2);
		expect(log).not.toContain('width:20px;height:20px');
	});
});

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
	return elementsIn(read(file), file);
}

/** The same, of a component's source as given (the guards' self-tests plant one). */
function elementsIn(source: string, file: string): { node: Node; source: string; at: string }[] {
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
	// A plain button's style that draws a control's look by hand — wherever declarations go in it (its start, or after a
	// `;`, in a quoted style or a template literal): a helper's call, plain or a member (`look(on)`, `looks.chip(on)`, it
	// was `chip(on)` and a copy was renamed), or a choice between two written looks (`on ? 'border-color:…' : '…'`).
	// A helper is one of these, named with why, or the control is the kit's (`Chip`, `ChoiceChips`, `ToolbarToggle`,
	// `IconBtn`); a look that follows a state says the state. Not caught: `style:` and `class:` toggles, and a look
	// built from values inside a declaration (`color:{x}`).
	const HAND_DRAWN = new Map<string, string>([
		['keycap', 'Settings › Keyboard: a shortcut drawn as its keys, an action that records a new one; lit while it records, which its label says'],
		['flagBtn', 'a track header’s flag (S, M, lock): a letter in a 24 px square in its own hue, `aria-pressed`']
	]);
	interface Expr {
		type: string;
		start: number;
		end: number;
		[key: string]: unknown;
	}
	/** A style attribute as its text and the expressions in it, in order; a template literal is opened into its pieces. */
	const styleParts = (node: Node): ({ text: string } | { expr: Expr })[] => {
		const style = attr(node, 'style');
		if (!style || style.value === true) return [];
		const out: ({ text: string } | { expr: Expr })[] = [];
		for (const p of (Array.isArray(style.value) ? style.value : [style.value]) as { type: string; data?: string; expression?: Expr }[]) {
			if (p.type === 'Text') out.push({ text: p.data ?? '' });
			else if (p.expression?.type === 'TemplateLiteral') {
				const quasis = p.expression.quasis as { value: { cooked: string } }[];
				const exprs = p.expression.expressions as Expr[];
				quasis.forEach((q, i) => {
					out.push({ text: q.value.cooked });
					if (exprs[i]) out.push({ expr: exprs[i] });
				});
			} else if (p.expression) out.push({ expr: p.expression });
		}
		return out;
	};
	const constant = (e: Expr | undefined): string | null =>
		!e
			? null
			: e.type === 'Literal' && typeof e.value === 'string'
				? (e.value as string)
				: e.type === 'TemplateLiteral' && (e.expressions as unknown[]).length === 0
					? ((e.quasis as { value: { cooked: string } }[])[0]?.value.cooked ?? '')
					: e.type === 'Identifier' && e.name === 'undefined'
						? ''
						: null;
	type Look = { kind: 'helper'; name: string; arg: string } | { kind: 'choice'; text: string };
	/** The looks drawn by hand in a button's style. */
	const looksOf = (node: Node, source: string): Look[] => {
		const out: Look[] = [];
		let before = '';
		for (const p of styleParts(node)) {
			if ('text' in p) {
				before += p.text;
				continue;
			}
			const e = p.expr;
			if (/(^|;)\s*$/.test(before)) {
				if (e.type === 'CallExpression') {
					const callee = e.callee as Expr;
					const args = e.arguments as Expr[];
					const name = source.slice(callee.start, callee.end);
					const last = callee.type === 'MemberExpression' ? source.slice((callee.property as Expr).start, (callee.property as Expr).end) : name;
					if (!/^(String|Number|Math\.)/.test(name)) out.push({ kind: 'helper', name: last, arg: args[0] ? source.slice(args[0].start, args[0].end) : '' });
				} else if (e.type === 'ConditionalExpression') {
					const a = constant(e.consequent as Expr);
					const b = constant(e.alternate as Expr);
					if (a !== null && b !== null && /:/.test(a + b)) out.push({ kind: 'choice', text: source.slice(e.start, e.end) });
				}
			}
			before += 'x';
		}
		return out;
	};
	const stated = (node: Node) => ['aria-pressed', 'aria-checked', 'aria-selected', 'aria-current', 'aria-expanded'].some((a) => hasAttr(node, a));
	/** What is wrong with the buttons of these elements, and the helpers they use. */
	const lookOffenders = (els: { node: Node; source: string; at: string }[], used = new Set<string>()): string[] => {
		const offenders: string[] = [];
		for (const { node, source, at } of els) {
			if (node.type !== 'RegularElement' || node.name !== 'button') continue;
			for (const look of looksOf(node, source)) {
				if (look.kind === 'choice') {
					if (!stated(node)) offenders.push(`${at}  <button> chooses its look (${look.text.slice(0, 40)}) and says nothing about being on`);
					continue;
				}
				used.add(look.name);
				if (!HAND_DRAWN.has(look.name)) offenders.push(`${at}  <button> drawn by ${look.name}(): use Chip / ChoiceChips / ToolbarToggle, or name it here with why`);
				// `look()` and `look(true)` / `look(false)` are a look; `look(on)` is a state, and says so.
				else if (!['', 'true', 'false'].includes(look.arg) && !stated(node)) offenders.push(`${at}  <button> is ${look.name}(${look.arg}) and says nothing about being on`);
			}
		}
		return offenders;
	};

	test('no button is drawn by a look helper but the named ones, and a look that follows a state says the state', () => {
		const used = new Set<string>();
		expect(svelteFiles.flatMap((f) => lookOffenders(elements(f), used))).toEqual([]);
		// every exemption is still needed
		for (const name of HAND_DRAWN.keys()) expect(used.has(name), `${name} draws no button any more: drop it`).toBe(true);
	});

	test('the scan finds a hand-drawn look wherever it is in the style, and however the helper is reached', () => {
		const planted = (markup: string) => lookOffenders(elementsIn(markup, 'planted.svelte'));
		// not first in the style
		expect(planted('<button style="display:flex;{chip(on)}">x</button>')).toHaveLength(1);
		expect(planted('<button style="display:flex; {chip(on)};gap:2px">x</button>')).toHaveLength(1);
		// in a template literal
		expect(planted('<button style={`gap:4px;${chip(on)}`}>x</button>')).toHaveLength(1);
		expect(planted('<button style={`${looks.chip(on)};gap:4px`}>x</button>')).toHaveLength(1);
		// a member call
		expect(planted('<button style={looks.chip(on)}>x</button>')).toHaveLength(1);
		// a choice between two written looks, unless it says its state
		expect(planted("<button style={on ? 'border-color:var(--kerf-500)' : 'border-color:var(--border-strong)'}>x</button>")).toHaveLength(1);
		expect(planted("<button aria-pressed={on} style={on ? 'border-color:var(--kerf-500)' : ''}>x</button>")).toEqual([]);
		// a named helper with a state says it; a value inside a declaration is no look
		expect(planted('<button style={keycap(on)}>x</button>')).toHaveLength(1);
		expect(planted('<button aria-pressed={on} style={keycap(on)}>x</button>')).toEqual([]);
		expect(planted('<button style="left:{Math.round(x)}px;width:{w(x)}px">x</button>')).toEqual([]);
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
		expect(chips).toMatch(/role="radiogroup"[^>]*\{@attach fromAction\(roving/);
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
		expect(read(`${EDITOR}ChoiceChips.svelte`)).toContain('{@attach fromAction(roving, () => ({ follow }))}');
		const roving = read('lib/roving.ts');
		expect(roving).toContain('if (follow) radios[to].click();');
	});
});

describe('the settings rail says where you are', () => {
	test('it is a named nav, and the open section is aria-current', () => {
		const settings = read(`${EDITOR}SettingsDialog.svelte`);
		expect(settings).toContain('<nav\n\t\t\taria-label="Settings sections"');
		expect(settings).toContain("aria-current={here ? 'page' : undefined}");
		expect(settings).toContain('{const here = $derived(!searching && section === s.id)}');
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

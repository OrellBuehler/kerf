import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { SRC } from './test-sources';

// The review's panel findings that were a few lines of markup each, and came back whenever someone
// pasted a neighbour: a tile that ran into its border, a review card whose Apply was below the fold,
// a master fader squeezed under three controls, the 360 override on every flat clip. These hold the
// shapes that fixed them; the numbers (a fader's travel, a summary's words) are tested beside the
// pure modules (`master-fx`, `inspector-summary`, `agent-status`, `first-run`).

const read = (path: string) => readFileSync(join(SRC, path), 'utf8');
const EDITOR = 'lib/components/editor/';
const CONTROLS = read('lib/styles/controls.css').replace(/\/\*[\s\S]*?\*\//g, '');

/** The declarations of the first rule for `selector` in a stylesheet. */
function rule(css: string, selector: string): string {
	const at = css.indexOf(`${selector} {`);
	expect(at, `${selector} is not in the stylesheet`).toBeGreaterThan(-1);
	return css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at));
}

describe('the library', () => {
	test('a tile is one line that ends in an ellipsis, in a grid cell wide enough for "Compressor"', () => {
		const tile = rule(CONTROLS, '.k-tile');
		expect(tile).toContain('white-space: nowrap');
		expect(tile).toContain('text-overflow: ellipsis');
		for (const tab of ['EffectsTab', 'AudioTab']) {
			const source = read(`${EDITOR}${tab}.svelte`);
			expect(source, tab).toContain('<Tile');
			expect(source, tab).toMatch(/minmax\((9\d|1\d\d)px,1fr\)/);
			expect(source, tab).not.toContain('minmax(76px');
		}
	});

	test('the Titles controls are equal buttons in a grid, with the two caption looks the only chips', () => {
		const titles = read(`${EDITOR}TitlesControls.svelte`);
		// Generate/Regenerate captions and Import: two equal cells when they fit, stacked when the panel is narrow (the
		// longer labels did not fit half a 300 px Inspector).
		expect(titles).toContain('grid-template-columns:repeat(auto-fit,minmax(142px,1fr))');
		expect(titles).toContain('Regenerate captions');
		expect(titles).toContain('Generate captions');
		expect(titles).toContain('repeat(auto-fill,minmax(104px,1fr))');
		expect(titles).not.toMatch(/flex:1[^;"]*"[^>]*>\s*\+ Text/);
		expect((titles.match(/<Chip\b/g) ?? []).length).toBe(2);
	});

	test('the count and the ways in are the library’s header, not a second heading in the bin', () => {
		const panel = read(`${EDITOR}LibraryPanel.svelte`);
		expect(panel).toContain('assetCount');
		expect(panel).toContain("settings.tip('Import media…', 'file.import')");
		const bin = read(`${EDITOR}MediaBin.svelte`);
		expect(bin).not.toMatch(/\{assets\.length\} assets/);
		expect(bin).toContain('<MediaChips assetId={a.asset.id} compact />');
	});

	test('a bin row says what a badge means: the use count has a tooltip', () => {
		expect(read(`${EDITOR}MediaBin.svelte`)).toMatch(/Used in \$\{a\.info\.uses/);
	});

	test('the right-click menu of an asset is actions only: its facts are the Inspector’s', () => {
		const bin = read(`${EDITOR}MediaBin.svelte`);
		expect(bin).not.toContain("type: 'info'");
		expect(read(`${EDITOR}Inspector.svelte`)).toContain('<AssetInspector asset={editor.selectedAsset} />');
	});
});

describe('the Inspector', () => {
	const inspector = read(`${EDITOR}Inspector.svelte`);
	const asset = read(`${EDITOR}AssetInspector.svelte`);

	test('is about what is selected: it adds no titles and applies no looks — the library, the lane and the menu do', () => {
		expect(inspector).not.toContain('TitlesControls');
		expect(inspector).not.toContain('COLOR_LOOKS');
		expect(inspector).not.toMatch(/addTextHere|makeCaptions|dropCaptions/);
		expect(read('lib/menus.ts')).toContain("act('title.add'");
		expect(read(`${EDITOR}Timeline.svelte`)).toContain("settings.shortcut('title.generateCaptions')");
	});

	test('an asset reads name, the ways onto the timeline, then a section per subject, with Relink / Remove last', () => {
		const add = asset.indexOf('>Add at playhead<');
		const media = asset.indexOf('title="Media"');
		const analysis = asset.indexOf('title="Analysis"');
		const remove = asset.indexOf('>Remove…<');
		expect(add).toBeGreaterThan(-1);
		expect(add).toBeLessThan(media);
		expect(media).toBeLessThan(analysis);
		expect(analysis).toBeLessThan(remove);
		// the analysis is one row per step it can give (what it found, or what it will give), not a row of chips over a list
		expect(asset).toContain('{#each facts.rows as r (r.kind)}{@render analysisRow(r)}{/each}');
		expect(asset).not.toContain('<MediaChips');
		expect(asset.slice(analysis, remove)).toContain('>Analyze<');
		expect((asset.match(/>Relink…</g) ?? []).length).toBe(2);
		expect(asset).toContain('{#if !gone}');
	});
});

describe('the agent panel', () => {
	const agent = read(`${EDITOR}AgentPanel.svelte`);

	test('the review buttons are the panel’s own row under the scrolling list, not a sticky part of the card', () => {
		const actions = /data-review-actions\s+style="([^"]*)"/.exec(agent);
		expect(actions, 'the review actions row').not.toBeNull();
		// `flex:none` between the scroll area and the composer: on screen whatever the list holds.
		expect(actions![1]).toContain('flex:none');
		expect(actions![1]).not.toContain('position:sticky');
		const scroll = agent.indexOf('overflow-y:auto');
		const bar = agent.indexOf('data-review-actions');
		const composer = agent.indexOf('<!-- add task -->');
		expect(scroll).toBeGreaterThan(-1);
		expect(bar).toBeGreaterThan(scroll);
		expect(composer).toBeGreaterThan(bar);
	});

	test('the setup card folds away when a proposal arrives, and a row of the proposal selects through the shared review action', () => {
		expect(agent).toContain('if (has && !hadStaged) agent.connectOpen = false');
		expect(agent).toContain('inspectChange(e)');
		expect(agent).toContain("from '#lib/proposal-actions'");
	});

	test('one status line, and no second "Agent queue" header over it', () => {
		expect(agent).toContain('agentLine(');
		expect(agent).not.toContain('Agent queue');
		expect(agent).not.toContain("working ? 'working' : 'idle'");
	});

	test('the composer is one 32 px row and its hint is the field’s description when the panel is short', () => {
		expect(agent).toContain('height:32px;padding:0 4px 0 10px');
		expect(agent).toContain('aria-describedby="agent-composer-hint"');
		expect(agent).toContain('showComposerHint(panelHeight)');
		expect(agent).toContain("'sr-only'");
	});

	test('the buttons are Btns on the one scale, not hand-drawn at 30 px', () => {
		expect(agent).not.toMatch(/height:30px/);
		expect(agent).not.toContain('border-radius:var(--radius-full)');
	});
});

describe('the shell says there is a proposal', () => {
	test('the dock sets a count on the Agent tab and the tab’s name says why', () => {
		const dock = read(`${EDITOR}Workspace.svelte`);
		expect(dock).toContain('proposalIndicator(editor.staged)');
		expect(dock).toContain('data-pending');
		expect(dock).toContain('.dv-tab[data-tab-panel-id="agent"]');
		expect(read('lib/styles/dockview-kerf.css')).toContain('.dv-default-tab-content[data-pending]::after');
	});

	test('the title bar has Export, with the keymap’s key, and a review chip that opens the Agent panel', () => {
		const bar = read(`${EDITOR}TitleBar.svelte`);
		expect(bar).toContain("settings.tip('Export…', 'file.export'");
		expect(bar).toContain('ui.openExport()');
		expect(bar).toContain('variant="primary"');
		expect(bar).toContain("workspace.show('agent')");
		expect(bar).toContain('proposalIndicator(editor.staged)');
	});
});

describe('the mixer', () => {
	const master = read(`${EDITOR}MasterStrip.svelte`);
	const fx = read(`${EDITOR}MasterFx.svelte`);

	test('the limiter, ceiling and duck mode are a popover beside the strip, never stacked over the fader', () => {
		// The strip has the button and nothing of the controls, so the fader keeps the strip's height (at 1366x768 they left it under half a track's).
		expect(master).toContain("class={['fx-toggle', ");
		expect(master).toContain('aria-expanded={fxOpen}');
		for (const part of ['label="Limiter"', 'label="True peak"', 'label="Limiter ceiling"', 'aria-label="Duck mode"']) {
			expect(fx, part).toContain(part);
			expect(master, part).not.toContain(part);
		}
		expect(master).not.toContain('{#if fxOpen}');
		// It is drawn in the panel (a body-level box has no Svelte events in a panel's own window), against the row.
		const mixer = read(`${EDITOR}Mixer.svelte`);
		expect(mixer).toContain("{#if pop === 'fx' && fxButton}");
		expect(mixer).toMatch(/\.row \{[^}]*position: relative/);
		const box = read(`${EDITOR}MixerPopover.svelte`);
		expect(box).not.toContain('appendChild');
		expect(box).toMatch(/\.pop \{[^}]*position: absolute/);
		expect(fx).toContain('<MixerPopover');
	});

	test('the depth slider only exists under the speech gate, and the footnote is gone', () => {
		expect(fx).toMatch(/\{#if gate\}\s*<div class="track">/);
		expect(read(`${EDITOR}Mixer.svelte`)).not.toContain('class="foot"');
	});

	test('the measured result is two lines on the strip and a popover, so it does not take the fader’s height', () => {
		expect(master).toContain("class={['delivery', ");
		expect(master).not.toContain('class="advice"');
		expect(read(`${EDITOR}MasterDelivery.svelte`)).toContain('class="advice"');
		expect(read(`${EDITOR}Mixer.svelte`)).toContain("{:else if pop === 'delivery'");
	});

	test('a muted strip leaves its M / S / D at full strength', () => {
		expect(read(`${EDITOR}MixerStrip.svelte`)).toContain(':not(header):not(.toggles)');
	});
});

describe('the inspector', () => {
	const inspector = read(`${EDITOR}Inspector.svelte`);

	test('the 360 override is under Advanced, and only a clip with nothing 360 about it gets that section', () => {
		expect(inspector).toContain('title="Advanced"');
		// which clip has which section is `clipBlocks`' (tested in `inspector-state.test.ts`); the panel hands it what is 360
		expect(inspector).toContain('has360: !!clip.reframe || !!sourceProjection');
		expect(inspector).not.toContain('Not detected as 360');
	});

	test('the Color section reads its summary from `colorSummary`, not "Custom" for a clip nobody touched', () => {
		expect(inspector).toContain('summary={colorSummary(clip, col)}');
		expect(inspector).not.toContain("?? 'Custom'");
	});

	test('the labels say what they are: Left / Right / Top / Bottom, Position X, Center, Transition', () => {
		for (const label of ["'Left'", "'Right'", "'Top'", "'Bottom'", "'Position X'", "'Center X'"]) expect(inspector, label).toContain(`rangeRow(${label}`);
		for (const gone of ["'Crop L'", "'Pos X'", "'Centre X'", 'Transition (in)']) expect(inspector, gone).not.toContain(gone);
	});

	test('a text field is set in the sans, and a field has one height', () => {
		expect(inspector).toContain('const textCss = `${FIELD};padding:0 8px`');
		expect(inspector).toMatch(/const FIELD = '[^']*height:var\(--control-sm\)/);
	});

	test('a checkbox is a CheckRow, box first', () => {
		expect(inspector).not.toContain('type="checkbox"');
	});
});

describe('the buttons', () => {
	test('a small Btn is 28 px, the height of every field beside it', () => {
		expect(rule(CONTROLS, ".k-btn[data-size='sm']")).toContain('--k-h: var(--control-sm)');
	});

	test('a chip is a toggle at that height, a tile too', () => {
		expect(rule(CONTROLS, '.k-chip')).toContain('height: var(--control-sm)');
		expect(rule(CONTROLS, '.k-tile')).toContain('height: var(--control-sm)');
	});
});

describe('the empty Preview', () => {
	const card = read(`${EDITOR}PreviewEmpty.svelte`);

	test('the card fills the pane and scrolls inside it instead of spilling over the transport', () => {
		expect(card).toMatch(/\.pane \{[^}]*position: absolute;[^}]*inset: 0;/);
		expect(card).toContain('grid-template-rows: minmax(0, 1fr)');
		expect(card).toMatch(/max-height:100%;overflow:auto/);
	});

	test('it gives way by the pane’s height: spacing, then the lines under each step, then the agent row', () => {
		const heights = [...card.matchAll(/@container \(max-height: (\d+)px\)/g)].map((m) => Number(m[1]));
		expect(heights).toEqual([344, 309, 259]);
		expect(card).toMatch(/@container \(max-height: 309px\) \{\s*\.body \{\s*display: none/);
		expect(card).toMatch(/@container \(max-height: 259px\) \{\s*\.agent \{\s*display: none/);
		// the Preview's pane is the container the queries are about
		expect(read(`${EDITOR}Preview.svelte`)).toContain('position:relative;container-type:size');
	});
});

describe('the Export buttons', () => {
	test('the title bar’s and the empty Preview’s are off for an empty cut but stay focusable, so the reason reaches the keyboard', () => {
		for (const f of ['TitleBar', 'PreviewEmpty']) {
			const source = read(`${EDITOR}${f}.svelte`);
			expect(source, f).toContain('exportButtonState(');
			expect(source, f).toContain("aria-disabled={exportState.disabled ? 'true' : undefined}");
			expect(source, f).toContain('if (!exportState.disabled) ui.openExport()');
			// not natively disabled: a disabled button cannot be focused, and its tooltip is the reason
			expect(source, f).not.toContain('disabled={exportState.disabled}');
		}
		expect(rule(CONTROLS, ".k-btn[aria-disabled='true']")).toContain('color: var(--text-disabled)');
		expect(CONTROLS).toContain(".k-btn:hover:not(:disabled):not([aria-disabled='true'])");
	});

	test('File › Export… and its key go by the same rule', () => {
		expect(read('lib/menus.ts')).toContain('exportButtonState({ clips: s.hasClips ? 1 : 0, running: s.exporting })');
		expect(read(`${EDITOR}MenuBar.svelte`)).toContain('exporting: editor.exportRun !== null');
		const page = read('routes/+page.svelte');
		expect(page).toMatch(/function onExport\(\) \{\s*const state = exportButtonState\(/);
	});
});

describe('smaller things the review asked for', () => {
	test('the dock’s close X is dimmed, not hidden, and shows for hover and keyboard focus only', () => {
		const dock = read('lib/styles/dockview-kerf.css');
		const x = '.dockview-theme-kerf .dv-tab .dv-default-tab .dv-default-tab-action {';
		const at = dock.lastIndexOf(x);
		expect(at).toBeGreaterThan(-1);
		const hidden = dock.slice(at, dock.indexOf('}', at));
		expect(hidden).toContain('opacity: 0');
		expect(hidden).toContain('pointer-events: none');
		expect(dock).not.toMatch(/dv-default-tab-action \{[^}]*visibility: hidden/);
		expect(dock).toContain('.dv-tab:focus-visible .dv-default-tab .dv-default-tab-action');
		expect(dock).not.toContain('.dv-tab:focus-within .dv-default-tab .dv-default-tab-action');
	});

	test('the page imports through the library’s one import, not a copy of it', () => {
		const page = read('routes/+page.svelte');
		expect(page).toContain("from '#lib/import-media'");
		expect(page).not.toContain('async function finishImport');
		expect(page).not.toContain('async function onImport');
	});

	test('the window title is derived once and the effect only sends it', () => {
		expect(read('routes/+page.svelte')).toContain('const title = $derived(windowTitle(');
	});

	test('the notification log’s buttons and filters are on the one control scale, not 22 px pills', () => {
		const log = read(`${EDITOR}NotificationCenter.svelte`);
		expect(log).toContain('<Btn');
		expect(log).toContain('<Chip pressed={filter === k}');
		expect(log).not.toContain('height:22px');
	});

	test('Duck is spelled out on a mixer strip, as in the timeline’s track header', () => {
		expect(read(`${EDITOR}MixerStrip.svelte`)).toContain('>DUCK</ToolbarToggle');
	});

	test('a clip’s Remove is red ink on the neutral edge, not an alarm-coloured outline', () => {
		expect(rule(CONTROLS, ".k-btn[data-variant='destructive'][data-quiet]")).toContain('--k-edge: var(--border-strong)');
		// the clip's Remove, the title's, and the animated title's
		expect(read(`${EDITOR}Inspector.svelte`).match(/data-quiet/g)?.length).toBe(3);
	});
});

describe('the mixer’s toggles', () => {
	const strip = read(`${EDITOR}MixerStrip.svelte`);
	const css = strip.slice(strip.indexOf('<style>'));
	const px = (selector: string, prop: string): number => {
		const at = css.indexOf(`${selector} {`);
		expect(at, selector).toBeGreaterThan(-1);
		const m = new RegExp(`(?:^|[\\s;])${prop}:\\s*(\\d+)px`).exec(css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at)));
		expect(m, `${selector} has no ${prop}`).not.toBeNull();
		return Number(m![1]);
	};

	test('M, S and DUCK are the toolbar’s toggle, so "on" is one look — not three hand-drawn ones', () => {
		expect(strip.match(/<ToolbarToggle/g)?.length).toBe(3);
		expect(strip).not.toMatch(/class="tog[ "]/);
		expect(css).not.toMatch(/\.tog[\s{.:]/);
		// A toggle announces itself as one.
		expect(strip.match(/pressed=\{strip\.(muted|solo|duck)\}/g)?.length).toBe(3);
	});

	test('M and S are the kit’s 24 px squares; DUCK takes what is left, and the strip holds all three', () => {
		const tokens = readFileSync(join(import.meta.dir, 'styles/kerf-tokens.css'), 'utf8');
		const tool = Number(/--control-tool:\s*(\d+)px/.exec(tokens)![1]);
		expect(tool).toBeGreaterThanOrEqual(24);
		expect(strip.match(/\bsquare\b/g)?.length).toBe(2);
		const width = px('.strip', 'width');
		const padding = 14; // 7 px a side
		const edges = 3; // a 1.5 px border a side, High contrast's
		const gaps = 2 * px('.toggles', 'gap');
		// What DUCK is left, with its own 4 px a side and four capitals of the toggle's 11 px label (about 7 px each).
		const left = width - padding - edges - gaps - 2 * tool;
		expect(left).toBeGreaterThanOrEqual(8 + 4 * 7);
	});
});

describe('the minimap', () => {
	test('draws its radii from the tokens', () => {
		const map = read(`${EDITOR}Minimap.svelte`);
		expect(map).not.toMatch(/border-radius:\s*\d/);
		expect(map).toContain('border-radius:var(--radius-xs)');
	});
});

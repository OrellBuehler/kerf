import { afterAll, beforeEach, describe, expect, mock, test } from 'bun:test';
import './test-runes';

// Parking the playhead on a selected clip (`parkPlayheadOn` over `playhead-park.ts`) as the page runs it, over the harness's
// cut: V1 `c1 [0, 12.5)` and `c2 [12.5, 20.5)`. Only Color and Motion park, never while playing, never with the setting off.
// The seek is watched rather than run: the rune stand-in computes the cut's length once, so the harness walk sees the move.

mock.module('./notifications.svelte', () => ({
	toast: Object.assign(() => {}, { success: () => {}, warning: () => {}, error: () => {}, info: () => {}, dismiss: () => {} })
}));

const { editor } = await import('./state.svelte');
const { ui } = await import('./editor-ui.svelte');
const { settings } = await import('./settings.svelte');
const { parkPlayheadOn, selectStep } = await import('./ops');
const { revertTo } = await import('./api');

const asked: unknown[] = [];
const seek = ui.seek;
const inWorkspace = (active: string) => (settings.workspaces = { ...settings.workspaces, active });

beforeEach(async () => {
	await revertTo(0);
	await editor.load();
	editor.clearSelection();
	asked.length = 0;
	ui.seek = (t, o) => void asked.push([t, o]);
	ui.time = 0;
	ui.playing = false;
	settings.editing = { ...settings.editing, park_playhead: true };
	inWorkspace('color');
});
afterAll(() => {
	ui.seek = seek;
	ui.playing = false;
	inWorkspace('edit');
});

describe('a selection parks the playhead', () => {
	test('in Color and Motion, on the first frame of a clip the playhead is not on', () => {
		parkPlayheadOn('c2');
		inWorkspace('motion');
		parkPlayheadOn('c2');
		expect(asked).toEqual([
			[12.5, { snap: 'up', end: 20.5 }],
			[12.5, { snap: 'up', end: 20.5 }]
		]);
	});

	test('not on a clip the playhead is on, not in Edit, Audio, Deliver or a saved workspace', () => {
		parkPlayheadOn('c1');
		for (const ws of ['edit', 'audio', 'deliver', 'w-0a1b2c3d']) {
			inWorkspace(ws);
			parkPlayheadOn('c2');
		}
		expect(asked).toEqual([]);
	});

	test('never while playing: a selection must not jump the play', () => {
		ui.playing = true;
		parkPlayheadOn('c2');
		expect(asked).toEqual([]);
	});

	test('not with Settings › Editing’s switch off', () => {
		settings.editing = { ...settings.editing, park_playhead: false };
		parkPlayheadOn('c2');
		expect(asked).toEqual([]);
	});

	test('the select keys park too; extending the selection does not', () => {
		editor.selectClip('c1');
		selectStep('next', false);
		expect(editor.selectedClipId).toBe('c2');
		expect(asked).toEqual([[12.5, { snap: 'up', end: 20.5 }]]);
		asked.length = 0;
		editor.selectClip('c1');
		selectStep('next', true);
		expect(asked).toEqual([]);
	});
});

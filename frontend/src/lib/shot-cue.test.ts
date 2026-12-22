import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, mock, test } from 'bun:test';
import './test-runes';
import type { TemplateInfo } from './types';

// The cue a picked shot leaves for the asset Inspector's preview: who takes it, what drops it, and where the
// player stands once it has it.

const real = { ...(await import('./api')) };
const stills: [string, number][] = [];
// Installed while the module loads, not in `beforeAll`: the imports below are evaluated first.
mock.module('./api', () => ({
	...real,
	getFrame: async (assetId: string, timeSecs: number) => {
		stills.push([assetId, timeSecs]);
		return null;
	}
}));
afterAll(() => {
	mock.module('./api', () => real);
});

const { editor } = await import('./state.svelte');
const { ui } = await import('./editor-ui.svelte');
const { SourcePlayer } = await import('./source-player.svelte');

const cue = () => ({ assetId: 'a', time: 9, epoch: editor.loadEpoch });
const nothingPicked = () => {
	editor.clearSelection();
	ui.selectedTemplate = null;
};

beforeEach(() => {
	nothingPicked();
	editor.selectedAssetId = 'a';
	ui.sourceCue = cue();
});
afterEach(() => {
	nothingPicked();
	editor.selectedAssetId = null;
	ui.sourceCue = null;
});

describe('the cue is taken', () => {
	test('once, by the preview of its asset', () => {
		expect(ui.takeCue('a')).toBe(9);
		expect(ui.sourceCue).toBeNull();
		expect(ui.takeCue('a')).toBeNull();
	});

	test('by nobody else: a preview of another asset gets no time and the cue goes', () => {
		expect(ui.takeCue('b')).toBeNull();
		expect(ui.sourceCue).toBeNull();
	});
});

describe('a cue still waiting', () => {
	test('stays while the Inspector is on its asset', () => {
		ui.dropStaleCue();
		expect(ui.takeCue('a')).toBe(9);
	});

	const moves: [string, () => void][] = [
		['another asset is picked', () => (editor.selectedAssetId = 'b')],
		['nothing is', () => (editor.selectedAssetId = null)],
		['a clip is', () => (editor.selectedClipId = 'c')],
		['a title is', () => (editor.selectedOverlayId = 't')],
		['an animated title is', () => (editor.selectedSvgOverlayId = 's')],
		['a template card is', () => (ui.selectedTemplate = {} as TemplateInfo)],
		['another project loads', () => editor.loadEpoch++]
	];
	for (const [name, move] of moves) {
		test(`is dropped when ${name}, and does not come back with the asset`, () => {
			move();
			ui.dropStaleCue();
			nothingPicked();
			editor.selectedAssetId = 'a';
			expect(ui.takeCue('a')).toBeNull();
		});
	}
});

describe('the preview stands where it is told', () => {
	// The player stops its clock on every load, and bun has no animation frames.
	const cancel = globalThis.cancelAnimationFrame;
	beforeAll(() => {
		globalThis.cancelAnimationFrame = () => {};
	});
	afterAll(() => {
		globalThis.cancelAnimationFrame = cancel;
	});
	const asset = { id: 'a', duration: 60, video: true, audio: true, fps: 30 };
	const load = (at?: number, of: typeof asset | null = asset) => {
		stills.length = 0;
		const player = new SourcePlayer();
		player.load(of, null, at);
		return player.time;
	};

	test('at the time asked, with the still of that time read', () => {
		expect(load(9)).toBe(9);
		expect(stills).toEqual([['a', 9]]);
	});

	test('at the start when none is asked, and inside the media when the time is outside it', () => {
		expect(load()).toBe(0);
		expect(load(-3)).toBe(0);
		expect(load(100)).toBe(60);
		expect(stills).toEqual([['a', 59.95]]);
	});

	test('with nothing to show there is nothing to read', () => {
		expect(load(9, null)).toBe(0);
		expect(stills).toEqual([]);
	});
});

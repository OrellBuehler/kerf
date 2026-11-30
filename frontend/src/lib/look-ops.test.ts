import { afterAll, beforeEach, describe, expect, mock, test } from 'bun:test';
import './test-runes';

// The library's looks and tiles, Copy / Paste look and the user's saved looks as the page runs them (`look-ops.ts`), over
// the browser harness's cut — V1 `c1 [0, 12.5)` (the interview's picture, sound detached) and `c2 [12.5, 20.5)` over A1
// `c3 [0, 12.5)` (the interview's sound), with a third picture `c4` added after `c2`. Each act is ONE revision over every
// clip of the selection it fits, and one undo takes it back. The toasts stand in for what only a window shows.

const shown: { kind: string; text: string }[] = [];
const note = (kind: string) => (text: string) => void shown.push({ kind, text });
mock.module('./notifications.svelte', () => ({
	toast: Object.assign(note('note'), {
		success: note('success'),
		warning: note('warning'),
		error: note('error'),
		info: note('info'),
		dismiss: () => {}
	})
}));

const { editor } = await import('./state.svelte');
const { ui } = await import('./editor-ui.svelte');
const { settings } = await import('./settings.svelte');
const ops = await import('./look-ops');
const { addClip, getHistory, revertTo } = await import('./api');
const { COLOR_LOOKS } = await import('./style-presets');
const { DEFAULT_COLOR } = await import('./types');

const cool = COLOR_LOOKS.find((l) => l.id === 'cool')!.color;
const head = async () => (await getHistory()).find((r) => r.current)!;
const clip = (id: string) => editor.timeline.tracks.flatMap((t) => t.clips).find((c) => c.id === id)!;
let c4 = '';

beforeEach(async () => {
	await revertTo(0);
	await editor.load();
	const t = await addClip(clip('c2').asset_id, 0, 4, 'v1', 20.5);
	c4 = t.tracks[0].clips.find((c) => c.timeline_start === 20.5)!.id;
	await editor.load();
	editor.clearSelection();
	ui.lookClipboard = null;
	ui.audioFxClipboard = null;
	settings.looks = [];
	shown.length = 0;
});
afterAll(async () => {
	editor.previewingStaged = false;
	await revertTo(0);
	await editor.load();
	editor.clearSelection();
});

const selectAll = () => editor.selectClips(['c1', 'c2', 'c3', c4], 'c2');
/** A menu's rows as `[label, off]`. */
const offs = (items: import('./context-menu.svelte').MenuItem[]) =>
	items.map((r) => (r.type === undefined || r.type === 'item' ? [r.label, !!r.disabled] : r.type));

describe('the library acts on every picture selected, as one change', () => {
	test('three pictures (and a sound) selected, Cool: all three change in one revision, one undo takes it back', async () => {
		selectAll();
		const before = (await head()).seq;
		await ops.applyColorLook(cool, 'Cool');
		for (const id of ['c1', 'c2', c4]) expect(clip(id).color).toEqual(cool);
		expect(clip('c3').color ?? DEFAULT_COLOR).toEqual(DEFAULT_COLOR);
		const now = await head();
		expect(now.seq).toBe(before + 1);
		expect(now.label).toBe('Look Cool (3 clips)');
		await editor.undo();
		for (const id of ['c1', 'c2', c4]) expect(clip(id).color ?? DEFAULT_COLOR).toEqual(DEFAULT_COLOR);
	});

	test('a look every clip has already writes nothing', async () => {
		selectAll();
		await ops.applyColorLook(cool, 'Cool');
		const seq = (await head()).seq;
		await ops.applyColorLook(cool, 'Cool');
		expect((await head()).seq).toBe(seq);
	});

	test('a tile adds its effect to each picture’s own chain; Reset takes colour and grade off and leaves the effects', async () => {
		await editor.setVideoEffects('c2', [{ type: 'grayscale' }]);
		selectAll();
		await ops.addVideoEffect({ type: 'blur', sigma: 6 }, 'Blur');
		expect(clip('c2').effects).toEqual([{ type: 'grayscale' }, { type: 'blur', sigma: 6 }]);
		expect(clip('c1').effects).toEqual([{ type: 'blur', sigma: 6 }]);
		expect(clip(c4).effects).toEqual([{ type: 'blur', sigma: 6 }]);
		expect((await head()).label).toBe('Add Blur (3 clips)');
		await ops.applyColorLook(cool, 'Cool');
		await editor.setGrade('c1', { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] } });
		await ops.resetLooks();
		for (const id of ['c1', 'c2', c4]) {
			expect(clip(id).color ?? DEFAULT_COLOR).toEqual(DEFAULT_COLOR);
			expect(clip(id).grade ?? {}).toEqual({});
		}
		expect(clip('c2').effects).toEqual([{ type: 'grayscale' }, { type: 'blur', sigma: 6 }]);
	});

	test('an audio tile goes on what plays sound: the sound clip, not the picture whose sound was detached', async () => {
		selectAll();
		await ops.addAudioEffect({ type: 'gate', threshold_db: -45 }, 'Gate');
		expect(clip('c3').audio).toEqual([{ type: 'gate', threshold_db: -45 }]);
		expect(clip('c1').audio ?? []).toEqual([]);
		// The harness's b-roll is a picture with no sound.
		expect(clip('c2').audio ?? []).toEqual([]);
		expect((await head()).label).toBe('Add Gate');
	});
});

describe('Copy look / Paste look', () => {
	test('copies colour, grade and effects from one clip and pastes them onto two as one revision', async () => {
		await editor.setColor('c1', cool);
		await editor.setGrade('c1', { wheels: { shadows: { x: -0.3, y: 0, lightness: 0 }, midtones: { x: 0, y: 0, lightness: 0 }, highlights: { x: 0, y: 0, lightness: 0 } } });
		await editor.setVideoEffects('c1', [{ type: 'vignette' }]);
		ops.copyLook('c1');
		expect(ui.lookClipboard?.effects).toEqual([{ type: 'vignette' }]);
		editor.selectClips(['c2', c4], 'c2');
		const before = (await head()).seq;
		await ops.pasteLook();
		for (const id of ['c2', c4]) {
			expect(clip(id).color).toEqual(cool);
			expect(clip(id).grade?.wheels?.shadows.x).toBeCloseTo(-0.3);
			expect(clip(id).effects).toEqual([{ type: 'vignette' }]);
		}
		expect((await head()).seq).toBe(before + 1);
		expect(shown.at(-1)?.text).toBe('Pasted the look onto 2 clips');
		await editor.undo();
		expect(clip('c2').effects ?? []).toEqual([]);
		expect(clip(c4).effects ?? []).toEqual([]);
	});

	test('the copy is the look as it was: an edit of the source afterwards is not pasted', async () => {
		await editor.setColor('c1', cool);
		ops.copyLook('c1');
		await editor.setColor('c1', { saturation: 0 });
		editor.selectClips(['c2'], 'c2');
		await ops.pasteLook();
		expect(clip('c2').color).toEqual(cool);
	});

	test('a paste that changes nothing says so and writes nothing', async () => {
		ops.copyLook('c2');
		editor.selectClips(['c2'], 'c2');
		const seq = (await head()).seq;
		await ops.pasteLook();
		expect((await head()).seq).toBe(seq);
		expect(shown.at(-1)).toEqual({ kind: 'info', text: 'This clip has this look already' });
	});

	test('the menu rows say what a paste would do', async () => {
		selectAll();
		expect(offs(ops.lookMenuFor('c2').look)).toEqual([
			['Copy look', false],
			['Paste look onto 3 clips', true]
		]);
		ops.copyLook('c1');
		await editor.setColor('c1', cool);
		ops.copyLook('c1');
		const rows = ops.lookMenuFor('c3');
		expect(offs(rows.look)).toEqual([
			['Copy look', true],
			['Paste look onto 3 clips', false]
		]);
	});

	test('audio effects have a copy and a paste of their own, onto the clips with sound', async () => {
		const music = (await addClip('33333333-3333-3333-3333-333333333333', 0, 6, undefined, 30)).tracks
			.flatMap((t) => t.clips)
			.find((c) => c.timeline_start === 30)!.id;
		await editor.load();
		await editor.setAudioEffects('c3', [{ type: 'highpass', hz: 80 }]);
		ops.copyAudioEffects('c3');
		editor.selectClips(['c1', 'c2', music], 'c1');
		await ops.pasteAudioEffects();
		expect(clip(music).audio).toEqual([{ type: 'highpass', hz: 80 }]);
		expect(clip('c1').audio ?? []).toEqual([]);
		expect(clip('c2').audio ?? []).toEqual([]);
		expect((await head()).label).toBe('Paste audio effects');
	});
});

describe('the user’s own looks', () => {
	test('Save look keeps the selection’s look under the next free name; it can be renamed, applied and deleted', async () => {
		await editor.setColor('c1', cool);
		await editor.setVideoEffects('c1', [{ type: 'blur', sigma: 2 }]);
		editor.selectClips(['c1', 'c3'], 'c1');
		const id = ops.saveLook()!;
		expect(settings.looks.map((l) => l.name)).toEqual(['Look 1']);
		expect(ops.saveLookBlocked()).toBe('That look is saved already, as Look 1');
		expect(ops.renameLook(id, 'Cool')).toBe('There is already a look called Cool');
		expect(ops.renameLook(id, ' Teal ')).toBeNull();
		expect(settings.looks[0].name).toBe('Teal');
		editor.selectClips(['c2', c4], 'c2');
		await ops.applyUserLook(id);
		expect(clip('c2').color).toEqual(cool);
		expect(clip(c4).effects).toEqual([{ type: 'blur', sigma: 2 }]);
		expect((await head()).label).toBe('Look Teal (2 clips)');
		ops.deleteLook(id);
		expect(settings.looks).toEqual([]);
	});

	test('a saved look with a LUT the clips do not have puts the rest on and says the LUT was left', async () => {
		settings.looks = [{ id: 'l-00000001', name: 'Film', look: { color: cool, grade: { lut: { path: '/looks/film.cube', intensity: 1 } }, effects: [] } }];
		editor.selectClips(['c2'], 'c2');
		await ops.applyUserLook('l-00000001');
		expect(clip('c2').color).toEqual(cool);
		expect(clip('c2').grade?.lut ?? null).toBeNull();
		expect(shown.some((s) => s.kind === 'warning' && s.text === 'The LUT was not put on one clip')).toBe(true);
	});
});

describe('while the proposal is on screen', () => {
	test('nothing is planned or written', async () => {
		selectAll();
		const seq = (await head()).seq;
		editor.previewingStaged = true;
		await ops.applyColorLook(cool, 'Cool');
		ops.copyLook('c1');
		editor.previewingStaged = false;
		expect((await head()).seq).toBe(seq);
		expect(ui.lookClipboard).toBeNull();
	});
});

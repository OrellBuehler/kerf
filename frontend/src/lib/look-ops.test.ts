import { afterAll, beforeEach, describe, expect, mock, test } from 'bun:test';
import './test-runes';

// The library's looks and tiles, Copy / Paste look and the user's saved looks as the page runs them (`look-ops.ts`), over
// the browser harness's cut — V1 `c1 [0, 12.5)` (the interview's picture, sound detached) and `c2 [12.5, 20.5)` over A1
// `c3 [0, 12.5)` (the interview's sound), with a third picture `c4` added after `c2`. Each act is ONE revision over every
// clip of the selection it fits, and one undo takes it back. The toasts stand in for what only a window shows.

const shown: { kind: string; text: string; description?: string; undo?: boolean }[] = [];
const note = (kind: string) => (text: string, opts?: { description?: string; action?: unknown }) =>
	void shown.push({ kind, text, ...(opts?.description ? { description: opts.description } : {}), ...(opts?.action ? { undo: true } : {}) });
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
const { addClip, devLutLooks, getHistory, revertTo } = await import('./api');
const { COLOR_LOOKS } = await import('./style-presets');
const { DEFAULT_COLOR } = await import('./types');
type EditOp = import('./types').EditOp;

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

/** Refuse every batch with `why`, writing nothing, as the backend does a batch it cannot run. Answers the edits of every
 *  batch asked for; `restoreBatch` puts the real one back. */
function refuseBatch(why: string): EditOp[][] {
	const asked: EditOp[][] = [];
	editor.applyEdits = async (edits: EditOp[]) => {
		asked.push(edits);
		throw new Error(why);
	};
	return asked;
}
/** Watch the batches the page asks the harness for; `restoreBatch` stops watching. */
function watchBatches(): EditOp[][] {
	const asked: EditOp[][] = [];
	editor.applyEdits = async (edits: EditOp[], label?: string) => {
		asked.push(edits);
		return realApplyEdits.call(editor, edits, label);
	};
	return asked;
}
const realApplyEdits = editor.applyEdits;
const restoreBatch = () => {
	editor.applyEdits = realApplyEdits;
};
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
		const before = (await head()).seq;
		await ops.resetLooks();
		for (const id of ['c1', 'c2', c4]) expect(clip(id).color ?? DEFAULT_COLOR).toEqual(DEFAULT_COLOR);
		// Colour only, as the Inspector's Reset color: the curves (and a LUT, costly to choose again) and the effects stay.
		expect(clip('c1').grade?.curves?.master).toHaveLength(2);
		expect(clip('c2').effects).toEqual([{ type: 'grayscale' }, { type: 'blur', sigma: 6 }]);
		expect(await head()).toMatchObject({ seq: before + 1, label: 'Reset color (3 clips)' });
	});

	test('more than one change can carry is refused in plain words, and nothing is asked', async () => {
		const broll = clip('c2').asset_id;
		for (let i = 0; i < 98; i++) await addClip(broll, 0, 1, 'v1', 24.5 + i);
		await editor.load();
		editor.selectAll();
		ui.lookClipboard = { color: cool, grade: { curves: { master: [{ x: 0, y: 0.1 }, { x: 1, y: 1 }] } }, effects: [{ type: 'vignette' }] };
		const before = (await head()).seq;
		shown.length = 0;
		await ops.pasteLook();
		expect((await head()).seq).toBe(before);
		expect(shown).toEqual([
			{ kind: 'info', text: 'That is 101 clips to change at once, more than one change takes: select up to 100 at a time and try again' }
		]);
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

	test('a look from a clip whose colour is keyed is copied without the keys, and says so', async () => {
		await editor.setPropertyKeyframes('c2', 'saturation', [
			{ time: 0, value: 1 },
			{ time: 2, value: 0 }
		]);
		ops.copyLook('c2');
		expect(shown.at(-1)).toMatchObject({ kind: 'info', text: 'Copied the look of broll.mp4 — select clips and paste it' });
		expect(shown.at(-1)?.description).toContain('color keyframes are not part of the look');
		expect(ui.lookClipboard?.color.saturation).toBe(1);
	});

	test('a look with a LUT copied from one clip is pasted onto two: all three have the file, in one revision one undo takes back', async () => {
		await editor.setColor('c1', cool);
		await editor.setGrade('c1', { lut: { path: '/looks/film.cube', intensity: 0.8 } });
		await editor.setGrade(c4, { lut: { path: '/looks/other.cube', intensity: 1 } });
		ops.copyLook('c1');
		editor.selectClips(['c2', c4], 'c2');
		const before = (await head()).seq;
		await ops.pasteLook();
		for (const id of ['c1', 'c2', c4]) expect(clip(id).grade?.lut).toEqual({ path: '/looks/film.cube', intensity: 0.8 });
		expect((await head()).seq).toBe(before + 1);
		expect(shown.at(-1)).toMatchObject({ kind: 'note', text: 'Pasted the look onto 2 clips', undo: true });
		await editor.undo();
		expect(clip('c2').grade?.lut ?? null).toBeNull();
		expect(clip(c4).grade?.lut?.path).toBe('/looks/other.cube');
	});

	test('a paste refused for something other than its LUT file is said as the batch says it, and the file is asked about once', async () => {
		const batches = refuseBatch('op 0 (set_color): clip not found');
		try {
			ui.lookClipboard = { color: cool, grade: { lut: { path: '/looks/film.cube', intensity: 1 } }, effects: [] };
			editor.selectClips(['c2'], 'c2');
			const seq = (await head()).seq;
			const looked = devLutLooks.length;
			await ops.pasteLook();
			expect(batches).toHaveLength(1);
			expect(devLutLooks.slice(looked)).toEqual(['/looks/film.cube']);
			expect((await head()).seq).toBe(seq);
			expect(shown.at(-1)).toEqual({ kind: 'error', text: 'op 0 (set_color): clip not found' });
		} finally {
			restoreBatch();
		}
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

	test('a saved look with a LUT the clips do not have puts it on with the rest, as one revision, and says nothing', async () => {
		settings.looks = [{ id: 'l-00000001', name: 'Film', look: { color: cool, grade: { lut: { path: '/looks/film.cube', intensity: 0.7 } }, effects: [] } }];
		await editor.setGrade(c4, { lut: { path: '/looks/other.cube', intensity: 1 } });
		editor.selectClips(['c2', c4], 'c2');
		const before = (await head()).seq;
		await ops.applyUserLook('l-00000001');
		for (const id of ['c2', c4]) {
			expect(clip(id).color).toEqual(cool);
			expect(clip(id).grade?.lut).toEqual({ path: '/looks/film.cube', intensity: 0.7 });
		}
		const now = await head();
		expect([now.seq, now.label]).toEqual([before + 1, 'Look Film (2 clips)']);
		expect(shown).toEqual([]);
		await editor.undo();
		expect(clip('c2').grade?.lut ?? null).toBeNull();
		expect(clip(c4).grade?.lut?.path).toBe('/looks/other.cube');
	});

	test('a saved look whose LUT file is gone goes on without it, and says which file, why, and that a clip with its own keeps it', async () => {
		// The harness's batch refuses a file its `inspectLut` cannot read, before any op runs, as the backend's does.
		const gone = '/harness/gone/film.cube';
		const batches = watchBatches();
		try {
			settings.looks = [{ id: 'l-00000001', name: 'Film', look: { color: cool, grade: { lut: { path: gone, intensity: 1 } }, effects: [] } }];
			await editor.setGrade(c4, { lut: { path: '/looks/other.cube', intensity: 1 } });
			editor.selectClips(['c2', c4], 'c2');
			const before = (await head()).seq;
			await ops.applyUserLook('l-00000001');
			expect(batches.map((b) => b.some((e) => 'lut_path' in (e.args ?? {})))).toEqual([true, false]);
			expect(clip('c2').color).toEqual(cool);
			expect(clip('c2').grade?.lut ?? null).toBeNull();
			expect(clip(c4).grade?.lut?.path).toBe('/looks/other.cube');
			expect((await head()).seq).toBe(before + 1);
			expect(shown).toEqual([
				{
					kind: 'warning',
					text: 'Film went on 2 clips — film.cube was left off 2 clips',
					description: `Kerf can't find ${gone}. Put the file back and apply the look again, or choose a LUT in the Inspector's LUT section. One of them keeps the LUT it had.`,
					undo: true
				}
			]);
		} finally {
			restoreBatch();
		}
	});

	test('the look without its LUT is planned on the clips as they are after the refusal, not as they were', async () => {
		const gone = '/harness/gone/film.cube';
		ui.lookClipboard = { color: cool, grade: { lut: { path: gone, intensity: 1 } }, effects: [{ type: 'vignette' }] };
		editor.selectClips(['c2', c4], 'c2');
		const asked: EditOp[][] = [];
		// While the first batch is on its way, an edit lands: c2 takes the look's colour, c4 is removed.
		editor.applyEdits = async (edits: EditOp[], label?: string) => {
			asked.push(edits);
			if (asked.length === 1) {
				await realApplyEdits.call(
					editor,
					[
						{ tool: 'set_color', args: { clip_id: 'c2', ...cool } },
						{ tool: 'remove', args: { clip_id: c4, ripple: false } }
					],
					'Meanwhile'
				);
			}
			return realApplyEdits.call(editor, edits, label);
		};
		try {
			await ops.pasteLook();
			expect(asked).toHaveLength(2);
			expect(asked[1]).toEqual([{ tool: 'set_video_effects', args: { clip_id: 'c2', effects: [{ type: 'vignette' }] } }]);
			expect(clip('c2').effects).toEqual([{ type: 'vignette' }]);
			expect(shown.at(-1)).toMatchObject({ kind: 'warning', text: 'Pasted the look onto 1 clip — film.cube was left off 1 clip', undo: true });
			expect(shown.some((s) => s.kind === 'error')).toBe(false);
		} finally {
			restoreBatch();
		}
	});
});

describe('while the proposal is on screen', () => {
	test('nothing is written, and a copy — which only reads — still copies', async () => {
		selectAll();
		const seq = (await head()).seq;
		editor.previewingStaged = true;
		await ops.applyColorLook(cool, 'Cool');
		ops.copyLook('c1');
		await ops.pasteLook();
		editor.previewingStaged = false;
		expect((await head()).seq).toBe(seq);
		expect(ui.lookClipboard).not.toBeNull();
	});
});

// What the canvas package's Preview chip ("the playhead is outside it — Go to clip") reads.
describe('the state the Preview reads about a look off the playhead', () => {
	test('lookOffPlayhead names the clips a look went on when none is under the playhead, and is cleared when one is', async () => {
		ui.seek(0);
		editor.selectClips(['c2', c4], 'c2');
		await ops.applyColorLook(cool, 'Cool');
		expect(ui.lookOffPlayhead?.clipIds).toEqual(['c2', c4]);
		const epoch = ui.lookOffPlayhead!.epoch;
		await ops.applyColorLook(COLOR_LOOKS[0].color, 'Punchy');
		expect(ui.lookOffPlayhead?.epoch).toBe(epoch + 1);
		editor.selectClips(['c1'], 'c1');
		await ops.applyColorLook(cool, 'Cool');
		expect(ui.lookOffPlayhead).toBeNull();
	});

	test('selectionOffPlayhead is the selected clip while the playhead is off it; goToClip asks for its first frame', () => {
		ui.time = 0;
		editor.selectClips(['c2'], 'c2');
		expect(ui.selectionOffPlayhead).toBe('c2');
		ui.time = 13;
		expect(ui.selectionOffPlayhead).toBeNull();
		editor.clearSelection();
		expect(ui.selectionOffPlayhead).toBeNull();
		// (The rune stand-in computes the cut's length once, so the seek itself is the harness walk's to see.)
		const asked: unknown[] = [];
		const seek = ui.seek;
		ui.seek = (t, o) => void asked.push([t, o]);
		try {
			ui.goToClip('c2');
			ui.goToClip('gone');
		} finally {
			ui.seek = seek;
		}
		expect(asked).toEqual([[12.5, { snap: 'up', end: 20.5 }]]);
	});
});

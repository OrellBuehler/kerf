import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, mock, test } from 'bun:test';

// The footage index through `api.ts`: the browser harness answers `listShots`, `searchFootage` and `clearShotNotes` from
// two seeded notes on the interview, and the desktop app calls its commands and hears `shot-notes-changed`.

const g = globalThis as unknown as { window?: unknown; localStorage?: Storage };
const realCore = { ...(await import('@tauri-apps/api/core')) };
const realEvent = { ...(await import('@tauri-apps/api/event')) };
const INTERVIEW = '11111111-1111-1111-1111-111111111111';
const BROLL = '22222222-2222-2222-2222-222222222222';

describe('the harness', () => {
	let api: typeof import('./api');
	beforeAll(async () => {
		g.window = { location: { search: '' } };
		const specifier = './api?footage';
		api = (await import(specifier)) as typeof import('./api');
	});
	afterAll(() => {
		delete g.window;
	});

	test('the interview has its two described shots and two scenes left, the b-roll none', async () => {
		const list = await api.listShots(INTERVIEW);
		expect([list.scenes_analyzed, list.described, list.undescribed]).toEqual([true, 2, 2]);
		expect(list.shots.map((s) => s.described)).toEqual([true, true, false, false]);
		const broll = await api.listShots(BROLL);
		expect([broll.described, broll.undescribed]).toEqual([0, 4]);
		await expect(api.listShots('nope')).rejects.toThrow('asset not found');
	});

	test('a search finds the interview by a word of a description or a tag', async () => {
		const found = await api.searchFootage({ query: 'laptop' });
		expect(found.hits.map((h) => h.asset_id)).toEqual([INTERVIEW]);
		expect(found.assets_without_notes.asset_ids).toContain(BROLL);
		expect((await api.searchFootage({ query: '', tags: ['studio'] })).total).toBe(1);
	});

	test('clearing takes the notes off, tells the listeners once, and a second clear says nothing', async () => {
		let heard = 0;
		const off = await api.onShotNotesChanged(() => void heard++);
		expect(await api.clearShotNotes(INTERVIEW)).toBe(2);
		expect(heard).toBe(1);
		expect((await api.listShots(INTERVIEW)).described).toBe(0);
		expect(await api.clearShotNotes(INTERVIEW)).toBe(0);
		expect(heard).toBe(1);
		off();
	});

	test('relinking to a different recording drops the notes and tells the listeners, the same media moved does not', async () => {
		let heard = 0;
		const off = await api.onShotNotesChanged(() => void heard++);
		const before = (await api.listShots(BROLL)).asset_name;
		await api.relinkAsset(BROLL, '/elsewhere/' + before);
		expect(heard).toBe(0);
		await api.relinkAsset(BROLL, '/elsewhere/another-recording.mp4');
		expect(heard).toBe(1);
		off();
	});
});

describe('the desktop app', () => {
	const calls: string[] = [];
	let handlers: (() => void)[] = [];
	let removed = 2;
	let api: typeof import('./api');

	beforeAll(async () => {
		mock.module('@tauri-apps/api/core', () => ({
			invoke: async (cmd: string, args: unknown) => {
				calls.push(`${cmd} ${JSON.stringify(args)}`);
				return cmd === 'clear_shot_notes' ? removed : { shots: [] };
			}
		}));
		mock.module('@tauri-apps/api/event', () => ({
			listen: async (name: string, cb: () => void) => {
				calls.push(`listen ${name}`);
				handlers.push(cb);
				return () => {
					handlers = handlers.filter((h) => h !== cb);
				};
			}
		}));
		const specifier = './api?footage-desktop';
		api = (await import(specifier)) as typeof import('./api');
	});
	beforeEach(() => {
		calls.length = 0;
		handlers = [];
		removed = 2;
		g.window = { __TAURI_INTERNALS__: {} };
	});
	afterEach(() => {
		delete g.window;
	});
	afterAll(() => {
		mock.module('@tauri-apps/api/core', () => realCore);
		mock.module('@tauri-apps/api/event', () => realEvent);
	});

	test('calls the three commands', async () => {
		await api.listShots('a');
		await api.searchFootage({ query: 'x' });
		await api.clearShotNotes('a');
		expect(calls).toEqual([
			'list_shots {"assetId":"a"}',
			'search_footage {"query":{"query":"x"}}',
			'clear_shot_notes {"assetId":"a"}'
		]);
	});

	test('hears the backend’s event for an agent’s change and the page’s own clear', async () => {
		let heard = 0;
		const off = await api.onShotNotesChanged(() => void heard++);
		expect(calls).toContain('listen shot-notes-changed');
		handlers.forEach((h) => h());
		expect(heard).toBe(1);
		await api.clearShotNotes('a');
		expect(heard).toBe(2);
		removed = 0;
		await api.clearShotNotes('a');
		expect(heard).toBe(2);
		off();
		expect(handlers).toHaveLength(0);
	});
});

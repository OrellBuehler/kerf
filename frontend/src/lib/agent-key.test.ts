import { describe, expect, test } from 'bun:test';
import './test-runes';
import { ADDRESS_FIRST, CustomServer, KeyEntry } from './agent-key.svelte';

// A key typed for one server must never be saved for, and so sent to, another. These drive the fields as the settings
// page holds them.

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A custom server's fields over a stored address whose saves answer when the test says. */
function fields(stored = 'http://a/v1') {
	const state = { saved: stored, sent: [] as string[], keys: [] as string[], edits: 0 };
	const pending: { url: string; ok: (tidy?: string) => void; no: (why: string) => void }[] = [];
	const server = new CustomServer(
		() => state.saved,
		(url) =>
			new Promise<string>((resolve, reject) => {
				state.sent.push(url);
				pending.push({
					url,
					ok: (tidy = url) => {
						state.saved = tidy;
						resolve(tidy);
					},
					no: (why) => reject(new Error(why))
				});
			}),
		() => state.edits++
	);
	const { address, key } = server;
	const save = () => server.saveKey(async (typed, url) => void state.keys.push(`${typed} for ${url}`));
	const accept = async (tidy?: string, i = 0) => {
		pending.splice(i, 1)[0].ok(tidy);
		await tick();
	};
	const refuse = async (i = 0) => {
		pending.splice(i, 1)[0].no('Use https.');
		await tick();
	};
	return { server, address, key, state, save, accept, refuse };
}

describe('a custom server’s key', () => {
	test('type an address, paste its key, Save key: the address is saved first, then the key', async () => {
		const { address, key, state, save, accept } = fields();
		address.type('http://b/v1');
		key.type('kb');
		const done = save();
		await tick();
		expect(state.sent).toEqual(['http://b/v1']);
		expect(state.keys).toEqual([]);
		await accept();
		expect(await done).toBe(true);
		expect(state.keys).toEqual(['kb for http://b/v1']);
		expect(key.draft).toBe('');
		expect(key.error).toBeNull();
	});

	test('it stays the key of the address as the server tidies it', async () => {
		const { address, key, state, save, accept } = fields();
		address.type(' HTTP://B:1/v1/ ');
		key.type('kb');
		void address.save();
		await accept('http://b:1/v1');
		expect(address.value).toBe('http://b:1/v1');
		expect(key.draft).toBe('kb');
		expect(await save()).toBe(true);
		expect(state.keys).toEqual(['kb for http://b:1/v1']);
	});

	test('one typed while the save is on its way follows the tidied address too', async () => {
		const { address, key, state, accept, save } = fields();
		address.type('http://B');
		void address.save();
		key.type('kb');
		await accept('http://b');
		expect(key.draft).toBe('kb');
		await save();
		expect(state.keys).toEqual(['kb for http://b']);
	});

	test('one typed for a server is gone when the address is changed, and does not come back with it', async () => {
		const { address, key, state, save } = fields();
		key.type('ka');
		key.replacing = true;
		address.type('http://b/v1');
		expect(key.draft).toBe('');
		expect(key.replacing).toBe(false);
		expect(await save()).toBe(false);
		address.type('http://a/v1');
		expect(key.draft).toBe('');
		expect(await save()).toBe(false);
		expect(state.sent).toEqual([]);
		expect(state.keys).toEqual([]);
		expect(state.edits).toBe(2);
	});

	for (const [how, back] of [
		['Escape', (address: CustomServer['address']) => address.restore()],
		['typing the old address again', (address: CustomServer['address']) => address.type('http://a/v1')]
	] as const) {
		test(`a refused address takes no key, and ${how} leaves none behind`, async () => {
			const { address, key, state, save, refuse } = fields();
			address.type('http://b.example');
			void address.save();
			await refuse();
			key.type('kb');
			const done = save();
			await refuse();
			expect(await done).toBe(false);
			expect(key.error).toBe(ADDRESS_FIRST);
			expect(key.draft).toBe('kb');
			expect(state.keys).toEqual([]);

			back(address);
			expect(key.draft).toBe('');
			expect(key.error).toBeNull();
			expect(await save()).toBe(false);
			expect(state.keys).toEqual([]);
		});
	}

	test('a save waiting for its address does not go when the address is typed over meanwhile', async () => {
		const { address, key, state, save, accept } = fields();
		address.type('http://b');
		key.type('kb');
		const done = save();
		address.type('http://c');
		void address.save();
		await accept();
		await accept();
		expect(await done).toBe(false);
		expect(state.saved).toBe('http://c');
		expect(state.keys).toEqual([]);
		expect(key.draft).toBe('');
		expect(key.error).toBeNull();
	});

	test('an address that changes elsewhere takes the key out of sight and keeps it from being sent', async () => {
		const { key, state, save } = fields();
		key.type('ka');
		state.saved = 'http://c';
		expect(key.draft).toBe('');
		expect(await save()).toBe(false);
		expect(state.keys).toEqual([]);
	});

	test('its refusal and Replace are not shown for a server the address changed to elsewhere', async () => {
		const { server, key, state } = fields();
		key.replacing = true;
		key.type('ka');
		await server.saveKey(async () => {
			throw new Error('not that key');
		});
		expect(key.replacing).toBe(true);
		expect(key.error).toBe('not that key');
		state.saved = 'http://c';
		expect(key.replacing).toBe(false);
		expect(key.error).toBeNull();
		key.type('kc');
		expect(key.replacing).toBe(false);
		expect(key.error).toBeNull();
	});

	test('giving up a key while it waits for the address sends nothing', async () => {
		const { address, key, state, save, accept } = fields();
		address.type('http://b');
		key.type('kb');
		const done = save();
		key.clear();
		await accept();
		expect(await done).toBe(false);
		expect(state.keys).toEqual([]);
		expect(key.busy).toBe(false);
	});
});

describe('a key that belongs to no address', () => {
	test('is sent as typed, kept and explained when refused, and cleared once saved', async () => {
		const key = new KeyEntry();
		const sent: string[] = [];
		key.type(' sk-1 ');
		expect(
			await key.save(
				async () => true,
				async () => {
					throw new Error('that does not look like a key');
				}
			)
		).toBe(false);
		expect(key.error).toBe('that does not look like a key');
		expect(key.draft).toBe(' sk-1 ');
		expect(await key.save(async () => true, async (typed) => void sent.push(typed))).toBe(true);
		expect(sent).toEqual(['sk-1']);
		expect(key.draft).toBe('');
		expect(await key.save(async () => true, async (typed) => void sent.push(typed))).toBe(false);
		expect(sent).toEqual(['sk-1']);
	});
});

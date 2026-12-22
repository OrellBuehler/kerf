import { describe, expect, test } from 'bun:test';
import './test-runes';
import { AddressField } from './agent-address.svelte';

// The order of events around the custom server's address: a key, a model or a format is for the server the address
// names, so what follows a save of the address waits for its answer and does not go when the answer is no.

/** A stored address whose saves answer when the test says, in any order. */
function server(saved = 'http://old/v1') {
	const state = { saved, sent: [] as string[], keys: [] as string[] };
	const pending: { url: string; ok: () => void; no: (why: string) => void }[] = [];
	const field = new AddressField(
		() => state.saved,
		(url) =>
			new Promise<void>((resolve, reject) => {
				state.sent.push(url);
				pending.push({
					url,
					ok: () => {
						state.saved = url;
						resolve();
					},
					no: (why) => reject(new Error(why))
				});
			})
	);
	/** What the page does when a key is saved. */
	const saveKey = async (key: string) => {
		if (await field.settle()) state.keys.push(`${key} for ${state.saved}`);
	};
	const answer = async (i = 0, why?: string) => {
		const [p] = pending.splice(i, 1);
		if (why) p.no(why);
		else p.ok();
		await new Promise((resolve) => setTimeout(resolve, 0));
	};
	return { field, state, pending, saveKey, answer };
}

describe('the address field', () => {
	test('shows the saved address until something is typed, and nothing is sent while typing', () => {
		const { field, state } = server();
		expect(field.value).toBe('http://old/v1');
		expect(field.unsaved).toBe(false);
		field.type('http://n');
		field.type('http://new/v1');
		expect(field.value).toBe('http://new/v1');
		expect(field.unsaved).toBe(true);
		expect(state.sent).toEqual([]);
		field.restore();
		expect(field.value).toBe('http://old/v1');
		expect(field.unsaved).toBe(false);
	});

	test('leaving the field and clicking Save key is one save of the address, and the key waits for it', async () => {
		const { field, state, saveKey, answer } = server();
		field.type(' http://new/v1 ');
		void field.save();
		const key = saveKey('k');
		await Promise.resolve();
		expect(state.sent).toEqual(['http://new/v1']);
		expect(state.keys).toEqual([]);
		await answer();
		await key;
		expect(state.keys).toEqual(['k for http://new/v1']);
		expect(field.value).toBe('http://new/v1');
		expect(field.draft).toBeNull();
	});

	test('a refused address keeps the typed words and its reason, and the key does not go', async () => {
		const { field, state, saveKey, answer } = server();
		field.type('http://example.com');
		void field.save();
		const key = saveKey('k');
		await answer(0, 'Use https.');
		await key;
		expect(state.keys).toEqual([]);
		expect(field.value).toBe('http://example.com');
		expect(field.error).toBe('Use https.');
		expect(field.unsaved).toBe(true);
		// Trying again asks again, and is refused again: still no key.
		const again = saveKey('k');
		await answer(0, 'Use https.');
		await again;
		expect(state.keys).toEqual([]);
		expect(state.saved).toBe('http://old/v1');
	});

	test('an address typed and not saved is saved before the key', async () => {
		const { field, state, saveKey, answer } = server();
		field.type('http://new/v1');
		const key = saveKey('k');
		expect(state.sent).toEqual(['http://new/v1']);
		await answer();
		await key;
		expect(state.keys).toEqual(['k for http://new/v1']);
	});

	test('words typed while a save is on its way are not saved by that answer, and hold the key back', async () => {
		const { field, state, saveKey, answer } = server();
		field.type('http://a');
		const key = saveKey('k');
		field.type('http://ab');
		await answer();
		await key;
		expect(state.saved).toBe('http://a');
		expect(field.value).toBe('http://ab');
		expect(state.keys).toEqual([]);
	});

	test('a refusal that comes after the words changed is not shown under the new ones', async () => {
		const { field, answer } = server();
		field.type('http://a');
		void field.save();
		field.type('http://ab');
		await answer(0, 'No.');
		expect(field.error).toBeNull();
		expect(field.value).toBe('http://ab');
	});

	test('the key waits for every save on its way, not only the one it began with', async () => {
		const { field, state, saveKey, answer } = server();
		field.type('http://a');
		void field.save();
		const key = saveKey('k');
		field.type('http://b');
		void field.save();
		await answer(0);
		expect(state.keys).toEqual([]);
		await answer(0);
		await key;
		expect(state.sent).toEqual(['http://a', 'http://b']);
		expect(state.keys).toEqual(['k for http://b']);
	});

	test('the first of two saves of the same words does not speak for the later one', async () => {
		const { field, state, answer } = server();
		for (const url of ['http://a', 'http://b', 'http://a']) {
			field.type(url);
			void field.save();
		}
		await answer(0);
		expect(field.draft).toBe('http://a');
		let settled = false;
		void field.settle().then(() => (settled = true));
		await answer(0);
		expect(settled).toBe(false);
		await answer(0);
		expect(settled).toBe(true);
		expect(state.saved).toBe('http://a');
		expect(field.draft).toBeNull();
	});

	test('the saved address typed back while another is on its way is sent after it', async () => {
		const { field, state, answer } = server();
		field.type('http://a');
		void field.save();
		field.type('http://old/v1');
		void field.save();
		expect(state.sent).toEqual(['http://a', 'http://old/v1']);
		await answer();
		await answer();
		expect(state.saved).toBe('http://old/v1');
		expect(field.value).toBe('http://old/v1');
	});

	test('the saved address typed back with nothing on its way is not written again', async () => {
		const { field, state } = server();
		field.type('http://old/v1 ');
		await field.save();
		expect(state.sent).toEqual([]);
		expect(field.draft).toBeNull();
	});
});

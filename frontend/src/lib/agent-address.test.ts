import { describe, expect, test } from 'bun:test';
import './test-runes';
import { AddressField } from './agent-address.svelte';

// The order of events around the custom server's address: what follows a save of the address waits for its answer and
// does not go when the answer is no (`agent-key.test.ts` has the key that waits).

/** A stored address whose saves answer when the test says, in any order. */
function server(saved = 'http://old/v1') {
	const state = { saved, sent: [] as string[], edits: 0 };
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
			}),
		() => state.edits++
	);
	const answer = async (i = 0, why?: string) => {
		const [p] = pending.splice(i, 1);
		if (why) p.no(why);
		else p.ok();
		await new Promise((resolve) => setTimeout(resolve, 0));
	};
	/** Whether the field came to show the address in force, once it has said so. */
	const settling = () => {
		const settled = { value: null as boolean | null };
		void field.settle().then((v) => (settled.value = v));
		return settled;
	};
	return { field, state, pending, settling, answer };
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

	test('leaving the field and then needing the address is one save of it, waited for', async () => {
		const { field, state, settling, answer } = server();
		field.type(' http://new/v1 ');
		void field.save();
		const settled = settling();
		await Promise.resolve();
		expect(state.sent).toEqual(['http://new/v1']);
		expect(settled.value).toBeNull();
		await answer();
		expect(settled.value).toBe(true);
		expect(field.value).toBe('http://new/v1');
		expect(field.draft).toBeNull();
	});

	test('a refused address keeps the typed words and its reason, and is not settled', async () => {
		const { field, state, settling, answer } = server();
		field.type('http://example.com');
		void field.save();
		const settled = settling();
		await answer(0, 'Use https.');
		expect(settled.value).toBe(false);
		expect(field.value).toBe('http://example.com');
		expect(field.error).toBe('Use https.');
		expect(field.unsaved).toBe(true);
		// Trying again asks again, and is refused again.
		const again = settling();
		await answer(0, 'Use https.');
		expect(again.value).toBe(false);
		expect(state.saved).toBe('http://old/v1');
	});

	test('an address typed and not saved is saved by whoever needs it', async () => {
		const { field, state, settling, answer } = server();
		field.type('http://new/v1');
		const settled = settling();
		expect(state.sent).toEqual(['http://new/v1']);
		await answer();
		expect(settled.value).toBe(true);
	});

	test('words typed while a save is on its way are not saved by that answer, and are not settled', async () => {
		const { field, state, settling, answer } = server();
		field.type('http://a');
		const settled = settling();
		field.type('http://ab');
		await answer();
		expect(settled.value).toBe(false);
		expect(state.saved).toBe('http://a');
		expect(field.value).toBe('http://ab');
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

	test('settling waits for every save on its way, not only the one it began with', async () => {
		const { field, state, settling, answer } = server();
		field.type('http://a');
		void field.save();
		const settled = settling();
		field.type('http://b');
		void field.save();
		await answer(0);
		expect(settled.value).toBeNull();
		await answer(0);
		expect(settled.value).toBe(true);
		expect(state.sent).toEqual(['http://a', 'http://b']);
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

	test('typing and giving up are told of; a save that lands, or words already saved, are not', async () => {
		const { field, state, answer } = server();
		field.type('http://a');
		void field.save();
		await answer();
		expect(state.edits).toBe(1);
		field.type('http://a ');
		await field.save();
		expect(state.edits).toBe(2);
		field.type('http://b');
		field.restore();
		expect(state.edits).toBe(4);
	});

	test('the saved address typed back with nothing on its way is not written again', async () => {
		const { field, state } = server();
		field.type('http://old/v1 ');
		await field.save();
		expect(state.sent).toEqual([]);
		expect(field.draft).toBeNull();
	});
});

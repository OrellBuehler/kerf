import { afterAll, describe, expect, mock, test } from 'bun:test';
import './test-runes';

// The assistant's settings writes: one at a time, and nothing older than what is on screen may land over it.

const g = globalThis as unknown as { document?: unknown };
const originalDocument = g.document;
// `absorb` puts the theme on the page root.
g.document = { documentElement: { style: { setProperty() {} }, classList: { toggle() {} } } };

// `notifications.svelte` pulls in svelte-sonner's components, which bun cannot load.
mock.module('./notifications.svelte', () => ({
	toast: Object.assign(() => {}, { success() {}, info() {}, error() {}, warning() {}, dismiss() {} })
}));

afterAll(() => {
	if (originalDocument === undefined) delete g.document;
	else g.document = originalDocument;
});

const { setSettings } = await import('./api');
const { settings } = await import('./settings.svelte');

async function fresh() {
	await setSettings({ agent_provider: 'anthropic', agent_custom_url: '', agent_custom_model: 'old', agent_custom_format: 'chat_completions' });
	const store = new (settings.constructor as new () => typeof settings)();
	await store.load();
	/** A job ahead in the queue that runs until released. */
	const hold = () => {
		let release = () => {};
		const done = store.assistantQueue.run(() => new Promise<void>((resolve) => (release = resolve)));
		return async () => {
			await new Promise((resolve) => setTimeout(resolve, 0));
			release();
			await done;
		};
	};
	return { store, hold };
}

describe('the assistant’s settings while writes are queued', () => {
	test('no older view lands over them, neither an earlier write’s answer nor another read', async () => {
		const { store, hold } = await fresh();
		const first = store.setAgentCustomFormat('responses');
		const release = hold();
		const second = store.setAgentModel('custom', 'new');
		await first;
		expect(store.agentCustomModel).toBe('new');
		await store.load();
		expect(store.agentCustomModel).toBe('new');
		await release();
		await second;
		expect(store.agentCustomModel).toBe('new');
		expect(store.agentCustomFormat).toBe('responses');
	});

	test('a saved address is taken from its own write even while another waits behind it', async () => {
		const { store, hold } = await fresh();
		const address = store.setAgentCustomUrl('HTTP://LocalHost:1234/v1/');
		const release = hold();
		const provider = store.setAgentProvider('custom');
		expect(await address).toBe('http://localhost:1234/v1');
		expect(store.agentCustomUrl).toBe('http://localhost:1234/v1');
		await release();
		await provider;
		expect(store.agentCustomUrl).toBe('http://localhost:1234/v1');
		await setSettings({ agent_provider: 'anthropic', agent_custom_url: '' });
	});

	test('a refused write is read back, so what was shown ahead of it goes', async () => {
		const { store } = await fresh();
		const before = store.agentModel;
		expect(before).not.toBe('');
		await expect(store.setAgentModel('anthropic', 'bad id!')).rejects.toThrow(/letters, digits/);
		expect(store.agentModel).toBe(before);
	});
});

import { describe, expect, test } from 'bun:test';
import './test-runes';
import { chat } from './agent-chat.svelte';
import { agentChatReset, agentChatSend, agentChatState, agentChatStop, agentModels, clearAgentApiKey, getSettings, setAgentApiKey, setSettings } from './api';

// The chat store over the browser harness's stand-in backend (`agent-chat-harness.ts`, what `api.ts` answers with outside
// the desktop app): what it knows about the key, which half of the panel it picks, and why a send did not go.

describe('the in-app agent store', () => {
	test('without a key it cannot send, says why, and picks the chat when no external agent is there', async () => {
		await chat.load();
		expect(chat.loaded).toBe(true);
		expect(chat.keySet).toBe(false);
		expect(chat.models.map((m) => m.id)).toContain('claude-sonnet-5-6');
		chat.draft = 'cut the silences';
		expect(chat.canSend).toBe(false);
		expect(await chat.send()).toBe(false);
		expect(chat.error).toContain('API key');
		expect(chat.draft).toBe('cut the silences');
		expect(chat.modeFor(false)).toBe('chat');
		expect(chat.modeFor(true)).toBe('queue');
	});

	test('a key makes it sendable and the chat the default even beside a connected agent; a pick overrides either', async () => {
		await expect(setAgentApiKey('anthropic', 'too short')).rejects.toThrow(/does not look like/);
		expect(await setAgentApiKey('anthropic', 'sk-ant-0123456789abcdefghijkl')).toBe(true);
		await chat.load();
		expect(chat.keySet).toBe(true);
		expect(chat.canSend).toBe(true);
		expect(chat.modeFor(true)).toBe('chat');
		chat.choice = 'queue';
		expect(chat.modeFor(false)).toBe('queue');
		chat.choice = null;
		expect(await clearAgentApiKey('anthropic')).toBe(false);
		await chat.load();
		expect(chat.keySet).toBe(false);
	});

	test('a quick action is sent without touching a message the user has not finished', async () => {
		expect(await setAgentApiKey('anthropic', 'sk-ant-0123456789abcdefghijkl')).toBe(true);
		await chat.load();
		chat.draft = 'make the intro shor';
		expect(await chat.sendText('Remove silences')).toBe(true);
		expect(chat.draft).toBe('make the intro shor');
		expect(chat.state.items.some((i) => i.kind === 'user' && i.text === 'Remove silences')).toBe(true);
		await chat.stop();
		await clearAgentApiKey('anthropic');
		await chat.load();
	});

	test('an empty draft is not sent and does not set an error', async () => {
		chat.error = null;
		chat.draft = '   ';
		expect(await chat.send()).toBe(false);
		expect(chat.error).toBeNull();
	});
});

describe('what the chat holds while the provider changes', () => {
	test('nothing of the old provider is shown while the write is on its way, and a read begun before it is dropped', async () => {
		await setAgentApiKey('anthropic', 'sk-ant-0123456789abcdefghijkl');
		await chat.load();
		expect(chat.provider?.kind).toBe('anthropic');
		expect(chat.keySet).toBe(true);
		const early = chat.load();
		let written = () => {};
		const write = chat.reconfigure(async () => {
			await new Promise<void>((resolve) => (written = resolve));
			await setSettings({ agent_provider: 'openai' });
		});
		expect(chat.provider).toBeNull();
		expect(chat.keySet).toBe(false);
		expect(chat.models).toEqual([]);
		await early;
		await chat.load();
		expect(chat.provider).toBeNull();
		expect(chat.keySet).toBe(false);
		written();
		await write;
		expect(chat.provider).toMatchObject({ kind: 'openai', missing: 'key' });
		expect(chat.keySet).toBe(false);
	});

	test('a refused write reads back what is in force', async () => {
		await expect(chat.reconfigure(() => setSettings({ agent_custom_url: 'http://example.com' }))).rejects.toThrow(/https/);
		expect(chat.provider?.kind).toBe('openai');
		await setSettings({ agent_provider: 'anthropic' });
		await clearAgentApiKey('anthropic');
		await chat.reload();
		expect(chat.provider?.kind).toBe('anthropic');
	});
});

describe('where a run in progress goes', () => {
	const own = { agent_provider: 'custom', agent_custom_url: 'http://localhost:11434/v1', agent_custom_model: 'qwen3:4b' } as const;
	/** No run of this test or of an earlier one is still winding down. */
	const over = async () => {
		await chat.stop();
		while ((await agentChatState()).running) await new Promise((resolve) => setTimeout(resolve, 20));
	};

	test('stays where it was sent whatever the settings say meanwhile, and a send refused during it changes nothing', async () => {
		await over();
		await setSettings({ agent_provider: 'openai' });
		await setAgentApiKey('openai', 'sk-0123456789abcdefghijkl');
		await chat.reload();
		expect(await chat.sendText('cut the silences')).toBe(true);
		expect(chat.running).toBe(true);
		await chat.reconfigure(() => setSettings(own));
		expect(chat.provider?.host).toBe('localhost:11434');
		expect(chat.destination).toMatchObject({ provider: { kind: 'openai', host: 'api.openai.com' }, model: 'gpt-6.2-sol' });
		expect(await chat.sendText('and again')).toBe(false);
		expect(chat.destination?.provider.host).toBe('api.openai.com');
		await over();
		expect(chat.destination).toMatchObject({ provider: { host: 'localhost:11434' }, model: 'qwen3:4b' });
		await clearAgentApiKey('openai');
		await agentChatReset();
	});

	test('is not taken from a send that was refused', async () => {
		await over();
		await setSettings({ agent_provider: 'openai' });
		await chat.reload();
		expect(await chat.sendText('hello')).toBe(false);
		await chat.reconfigure(() => setSettings(own));
		// A run the store did not send, so only a capture left behind could name another server for it.
		await agentChatSend('hello');
		expect(chat.running).toBe(true);
		expect(chat.destination?.provider.host).toBe('localhost:11434');
		await over();
		await agentChatReset();
		await setSettings({ agent_provider: 'anthropic', agent_custom_url: '', agent_custom_model: '' });
		await chat.reload();
	});
});

describe('the providers in the harness', () => {
	const ran = async () => {
		await agentChatStop();
		while ((await agentChatState()).running) await new Promise((resolve) => setTimeout(resolve, 20));
	};

	test('a custom server needs an address and a model, but no key', async () => {
		await setSettings({ agent_provider: 'custom', agent_custom_url: '', agent_custom_model: '' });
		expect((await agentChatState()).provider).toEqual({ kind: 'custom', name: 'Custom server', host: '', local: false, missing: 'url' });
		await expect(agentChatSend('hi')).rejects.toThrow('Set the server URL in Settings > Agent first.');
		await expect(setAgentApiKey('custom', 'local-key')).rejects.toThrow(/server's address first/);
		await expect(setSettings({ agent_custom_url: 'http://example.com/v1' })).rejects.toThrow(/https/);
		await expect(setSettings({ agent_custom_url: 'http://me@localhost' })).rejects.toThrow(/user name/);
		await expect(setSettings({ agent_custom_model: 'two words' })).rejects.toThrow(/letters, digits/);
		await setSettings({ agent_custom_url: 'http://localhost:11434/v1/' });
		expect((await getSettings()).agent_custom_url).toBe('http://localhost:11434/v1');
		expect((await agentChatState()).provider).toEqual({ kind: 'custom', name: 'localhost', host: 'localhost:11434', local: true, missing: 'model' });
		expect((await agentModels()).models.map((m) => m.id)).toContain('qwen3:4b');
		await setSettings({ agent_custom_model: 'qwen3:4b' });
		const ready = await agentChatState();
		expect(ready.provider.missing).toBeNull();
		expect(ready).toMatchObject({ key_set: false, model: 'qwen3:4b', models: [] });
	});

	test('a custom key is for the server it was saved for', async () => {
		expect(await setAgentApiKey('custom', 'local-key', 'http://localhost:11434/v1')).toBe(true);
		expect((await agentChatState()).key_set).toBe(true);
		await setSettings({ agent_custom_url: 'http://localhost:1234/v1' });
		expect((await agentChatState()).key_set).toBe(false);
		await setSettings({ agent_custom_url: 'http://localhost:11434/v1' });
		expect((await agentChatState()).key_set).toBe(true);
		expect(await clearAgentApiKey('custom')).toBe(false);
	});

	test('a key that names another address than the saved one, or none, is refused and not kept', async () => {
		for (const url of [undefined, 'http://localhost:1234/v1', 'https://openrouter.ai/api/v1', 'not an address']) {
			await expect(setAgentApiKey('custom', 'local-key', url)).rejects.toThrow(/server's address first/);
		}
		expect((await agentChatState()).key_set).toBe(false);
		// The same origin on another path is the same server.
		expect(await setAgentApiKey('custom', 'local-key', 'http://localhost:11434/api')).toBe(true);
		await clearAgentApiKey('custom');
	});

	test('OpenAI needs a key of its own, and another provider starts the history over', async () => {
		await agentChatSend('hello');
		await ran();
		await setSettings({ agent_provider: 'openai' });
		const state = await agentChatState();
		expect(state.provider).toMatchObject({ name: 'OpenAI', host: 'api.openai.com', local: false, missing: 'key' });
		expect(state.model).toBe('gpt-6.2-sol');
		await expect(agentChatSend('hi')).rejects.toThrow('Add your OpenAI API key in Settings > Agent first.');
		expect((await agentModels()).error).toContain('OpenAI API key');
		await setAgentApiKey('openai', 'sk-0123456789abcdefghijkl');
		await agentChatSend('hi');
		await ran();
		const notes = (await agentChatState()).items.flatMap((i) => (i.kind === 'notice' ? [i.text] : []));
		expect(notes).toContain('OpenAI answers from here on. It does not know what was said above.');
		await clearAgentApiKey('openai');
		await agentChatReset();
		await setSettings({ agent_provider: 'anthropic', agent_custom_url: '', agent_custom_model: '' });
		await chat.load();
	});
});

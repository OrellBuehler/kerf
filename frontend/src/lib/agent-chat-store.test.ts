import { describe, expect, test } from 'bun:test';
import './test-runes';
import { chat } from './agent-chat.svelte';
import { clearAgentApiKey, setAgentApiKey } from './api';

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
		await expect(setAgentApiKey('too short')).rejects.toThrow(/does not look like/);
		expect(await setAgentApiKey('sk-ant-0123456789abcdefghijkl')).toBe(true);
		await chat.load();
		expect(chat.keySet).toBe(true);
		expect(chat.canSend).toBe(true);
		expect(chat.modeFor(true)).toBe('chat');
		chat.choice = 'queue';
		expect(chat.modeFor(false)).toBe('queue');
		chat.choice = null;
		expect(await clearAgentApiKey()).toBe(false);
		await chat.load();
		expect(chat.keySet).toBe(false);
	});

	test('a quick action is sent without touching a message the user has not finished', async () => {
		expect(await setAgentApiKey('sk-ant-0123456789abcdefghijkl')).toBe(true);
		await chat.load();
		chat.draft = 'make the intro shor';
		expect(await chat.sendText('Remove silences')).toBe(true);
		expect(chat.draft).toBe('make the intro shor');
		expect(chat.state.items.some((i) => i.kind === 'user' && i.text === 'Remove silences')).toBe(true);
		await chat.stop();
		await clearAgentApiKey();
		await chat.load();
	});

	test('an empty draft is not sent and does not set an error', async () => {
		chat.error = null;
		chat.draft = '   ';
		expect(await chat.send()).toBe(false);
		expect(chat.error).toBeNull();
	});
});

describe('the model setting in the harness', () => {
	test('is refused when it is not a model id, like the backend refuses it', async () => {
		const { setHarnessAgentModel, harnessAgentModel } = await import('./agent-chat-harness');
		expect(() => setHarnessAgentModel('bad id!')).toThrow(/letters, digits/);
		expect(harnessAgentModel()).toBe('claude-sonnet-5-6');
	});
});

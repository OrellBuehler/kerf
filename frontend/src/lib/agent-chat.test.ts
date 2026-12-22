import { describe, expect, test } from 'bun:test';
import {
	NO_USAGE,
	assistantChipLegend,
	applyChatEvent,
	canSend,
	chatLine,
	contextLabel,
	emptyChat,
	fromSnapshot,
	hasDetail,
	picturesNote,
	snapshotIsNewer,
	toolDetail,
	toolLabel,
	type ChatState
} from './agent-chat';
import type { ChatEvent, ChatItem, ChatProvider, ChatSnapshot } from './types';

const ANTHROPIC: ChatProvider = { kind: 'anthropic', name: 'Anthropic', host: 'api.anthropic.com', local: false, missing: null };
const LOCAL: ChatProvider = { kind: 'custom', name: 'localhost', host: 'localhost:11434', local: true, missing: null };
const user = (id: string, text: string): ChatItem => ({ kind: 'user', id, text });
const assistant = (id: string, text: string): ChatItem => ({ kind: 'assistant', id, text });
const tool = (id: string, status: 'running' | 'done' | 'failed' | 'cancelled', extra: Partial<Extract<ChatItem, { kind: 'tool' }>> = {}): ChatItem => ({
	kind: 'tool',
	id,
	name: 'split_at',
	title: null,
	input: '{}',
	status,
	output: '',
	images: 0,
	...extra
});

const fold = (events: ChatEvent[], from: ChatState = emptyChat()) => events.reduce(applyChatEvent, from);

describe('agent chat reducer', () => {
	test('items are added in order and replaced by id', () => {
		const state = fold([
			{ type: 'item', seq: 1, item: user('u1', 'cut the intro') },
			{ type: 'item', seq: 2, item: tool('t1', 'running') },
			{ type: 'item', seq: 3, item: tool('t1', 'done', { output: '{"ok":true}' }) }
		]);
		expect(state.items.map((i) => i.id)).toEqual(['u1', 't1']);
		expect(state.items[1]).toMatchObject({ status: 'done', output: '{"ok":true}' });
		expect(state.seq).toBe(3);
	});

	test('deltas append to the assistant row they name and to nothing else', () => {
		const state = fold([
			{ type: 'item', seq: 1, item: assistant('a1', 'Cutting ') },
			{ type: 'delta', seq: 2, id: 'a1', text: 'the intro' },
			{ type: 'delta', seq: 3, id: 'nope', text: 'lost' },
			{ type: 'item', seq: 4, item: user('u1', 'x') },
			{ type: 'delta', seq: 5, id: 'u1', text: ' more' }
		]);
		expect(state.items[0]).toMatchObject({ text: 'Cutting the intro' });
		expect(state.items[1]).toMatchObject({ text: 'x' });
	});

	test('a final item with the whole text replaces what the deltas built', () => {
		const state = fold([
			{ type: 'item', seq: 1, item: assistant('a1', 'Hello th') },
			{ type: 'delta', seq: 2, id: 'a1', text: 'ere' },
			{ type: 'item', seq: 3, item: assistant('a1', 'Hello there.') }
		]);
		expect(state.items).toEqual([assistant('a1', 'Hello there.')]);
	});

	test('a row that is taken back goes away', () => {
		const state = fold([
			{ type: 'item', seq: 1, item: assistant('a1', 'half an ans') },
			{ type: 'remove', seq: 2, id: 'a1' }
		]);
		expect(state.items).toEqual([]);
	});

	test('running, status and usage are kept', () => {
		const usage = { ...NO_USAGE, requests: 2, context_tokens: 12_345 };
		const state = fold([
			{ type: 'running', seq: 1, running: true },
			{ type: 'status', seq: 2, text: 'Retrying in 4 s' },
			{ type: 'usage', seq: 3, usage }
		]);
		expect(state).toMatchObject({ running: true, status: 'Retrying in 4 s', usage });
		expect(fold([{ type: 'status', seq: 4, text: null }], state).status).toBeNull();
	});

	test('an event the state already includes changes nothing', () => {
		const snapshotState = fromSnapshot({
			seq: 10,
			running: false,
			items: [assistant('a1', 'Done.')],
			usage: NO_USAGE,
			status: null,
			key_set: true,
			model: 'claude-sonnet-5-5',
			models: [],
			provider: ANTHROPIC
		});
		const same = applyChatEvent(snapshotState, { type: 'delta', seq: 9, id: 'a1', text: ' again' });
		expect(same).toBe(snapshotState);
		expect(applyChatEvent(snapshotState, { type: 'delta', seq: 11, id: 'a1', text: '!' }).items[0]).toMatchObject({ text: 'Done.!' });
	});

	test('a reset empties the conversation and keeps counting', () => {
		const state = fold([
			{ type: 'item', seq: 1, item: user('u1', 'hi') },
			{ type: 'running', seq: 2, running: true },
			{ type: 'reset', seq: 3 }
		]);
		expect(state).toEqual({ ...emptyChat(), seq: 3 });
		expect(applyChatEvent(state, { type: 'item', seq: 2, item: user('u9', 'late') })).toBe(state);
	});

	test('a snapshot older than the state is not adopted', () => {
		const state = fold([{ type: 'running', seq: 5, running: true }]);
		const snapshot = (seq: number): ChatSnapshot => ({
			seq,
			running: false,
			items: [],
			usage: NO_USAGE,
			status: null,
			key_set: false,
			model: '',
			models: [],
			provider: ANTHROPIC
		});
		expect(snapshotIsNewer(state, snapshot(4))).toBe(false);
		expect(snapshotIsNewer(state, snapshot(5))).toBe(true);
		expect(snapshotIsNewer(state, snapshot(9))).toBe(true);
	});

	test('the state is never changed in place', () => {
		const before = fold([{ type: 'item', seq: 1, item: assistant('a1', 'a') }]);
		const frozen = JSON.stringify(before);
		fold([{ type: 'delta', seq: 2, id: 'a1', text: 'b' }], before);
		expect(JSON.stringify(before)).toBe(frozen);
	});
});

describe('agent chat helpers', () => {
	test('a tool row reads as its title, else its name', () => {
		expect(toolLabel(tool('t', 'done') as Extract<ChatItem, { kind: 'tool' }>)).toBe('split at');
		expect(toolLabel(tool('t', 'done', { title: 'Split clip' }) as Extract<ChatItem, { kind: 'tool' }>)).toBe('Split clip');
	});

	test('the context reads as a short count', () => {
		expect(contextLabel(NO_USAGE)).toBeNull();
		expect(contextLabel({ ...NO_USAGE, context_tokens: 850 })).toBe('850 tokens');
		expect(contextLabel({ ...NO_USAGE, context_tokens: 12_400 })).toBe('12.4k tokens');
		expect(contextLabel({ ...NO_USAGE, context_tokens: 250_000 })).toBe('250k tokens');
	});

	test('sending needs words, a provider with nothing missing and no run in flight', () => {
		const idle = emptyChat();
		expect(canSend('  ', idle, ANTHROPIC)).toBe(false);
		for (const missing of ['key', 'url', 'model'] as const) expect(canSend('hello', idle, { ...ANTHROPIC, missing })).toBe(false);
		// Unknown while the settings are read: nothing goes to a server that has not been named.
		expect(canSend('hello', idle, null)).toBe(false);
		expect(canSend('hello', { ...idle, running: true }, ANTHROPIC)).toBe(false);
		expect(canSend('hello', idle, ANTHROPIC)).toBe(true);
		// A server of the user's own needs no key.
		expect(canSend('hello', idle, LOCAL)).toBe(true);
	});
});

describe('a tool row opens to what was asked and answered', () => {
	const found = (input: string, output: string) =>
		toolDetail({ kind: 'tool', id: 't', name: 'find_tools', title: 'Searching the tools', input, status: 'done', output, images: 0 });

	test('Kerf’s own search reads like the built-in one: the words, then the names', () => {
		const answer = 'Found, and yours to call from your next step on:\nsplit_at: Split a clip\ntrim_clip: Trim a clip: both ends';
		expect(found('{"query":"split|trim"}', answer)).toEqual({ input: 'split|trim', output: 'split_at, trim_clip' });
	});

	test('what it cannot read is shown as it came', () => {
		expect(found('{"query":"cut', 'No tool matches "zebra". Try other words.')).toEqual({
			input: '{"query":"cut',
			output: 'No tool matches "zebra". Try other words.'
		});
		expect(found('{"limit":2}', 'find_tools needs a `query`')).toEqual({ input: '{"limit":2}', output: 'find_tools needs a `query`' });
	});

	test('another tool’s row is left alone', () => {
		const item = tool('t', 'done', { input: '{"query":"x"}', output: 'Found, and:\nsplit_at: Split' }) as Extract<ChatItem, { kind: 'tool' }>;
		expect(toolDetail(item)).toEqual({ input: item.input, output: item.output });
	});
});

describe('the status line of the chat half', () => {
	const line = (provider: ChatProvider | null, model = 'm') => chatLine({ provider, running: false, model, status: null });

	test('each missing thing has its own words', () => {
		expect(line({ ...ANTHROPIC, missing: 'key' }).text).toBe('No API key set');
		expect(line({ ...LOCAL, host: '', missing: 'url' }).text).toBe('No server address');
		expect(line({ ...LOCAL, missing: 'model' }).text).toBe('No model chosen');
		expect(line(null)).toEqual({ text: 'Assistant', detail: null, tone: 'muted', working: false });
	});

	test('ready names the model, and the host for anything but Anthropic', () => {
		expect(line(ANTHROPIC, 'claude-sonnet-5-5')).toEqual({
			text: 'Assistant ready',
			detail: 'claude-sonnet-5-5',
			tone: 'agent',
			working: false
		});
		expect(line(LOCAL, 'qwen3:4b').detail).toBe('qwen3:4b on localhost:11434');
		expect(line({ kind: 'openai', name: 'OpenAI', host: 'api.openai.com', local: false, missing: null }, 'gpt-6.2-sol').detail).toBe(
			'gpt-6.2-sol on api.openai.com'
		);
	});

	test('a run is said first, whatever is known of the provider', () => {
		const busy = chatLine({ provider: null, running: true, model: 'm', status: 'Retrying in 4 s' });
		expect(busy.working).toBe(true);
		expect(busy.detail).toBe('Retrying in 4 s');
	});

	test('a tool row opens when it has input, output or pictures', () => {
		const row = (over: Partial<Extract<ChatItem, { kind: 'tool' }>>): Extract<ChatItem, { kind: 'tool' }> => ({
			kind: 'tool',
			id: 't',
			name: 'x',
			title: null,
			input: '',
			status: 'done',
			output: '',
			images: 0,
			...over
		});
		expect(hasDetail(row({}))).toBe(false);
		expect(hasDetail(row({ input: '{}' }))).toBe(true);
		expect(hasDetail(row({ images: 1 }))).toBe(true);
		expect(picturesNote(0)).toBeNull();
		expect(picturesNote(1)).toBe('1 picture went to the model');
		expect(picturesNote(3)).toBe('3 pictures went to the model');
	});

});

describe('the Quick edits legend for the assistant', () => {
	test('follows the review switch', () => {
		expect(assistantChipLegend(true)).toContain('review before it lands');
		expect(assistantChipLegend(false)).toContain('land as it makes them');
	});
});

import { describe, expect, test } from 'bun:test';
import {
	FORMATS,
	MODELS_SHOWN,
	PROVIDERS,
	composerNote,
	destinationLine,
	filterModels,
	listStatus,
	missingCopy,
	modelAt,
	privacyNote,
	runningNote,
	workWithHint
} from './agent-provider';
import type { ChatMissing, ChatProvider } from './types';

const ANTHROPIC: ChatProvider = { kind: 'anthropic', name: 'Anthropic', host: 'api.anthropic.com', local: false, missing: null };
const OPENAI: ChatProvider = { kind: 'openai', name: 'OpenAI', host: 'api.openai.com', local: false, missing: null };
const LOCAL: ChatProvider = { kind: 'custom', name: 'localhost', host: 'localhost:11434', local: true, missing: null };
const REMOTE: ChatProvider = { kind: 'custom', name: 'openrouter.ai', host: 'openrouter.ai', local: false, missing: null };
const NOWHERE: ChatProvider = { kind: 'custom', name: 'Custom server', host: '', local: false, missing: 'url' };

describe('the choices', () => {
	test('the three providers and the three formats, the first of each the default', () => {
		expect(PROVIDERS.map((p) => p.value)).toEqual(['anthropic', 'openai', 'custom']);
		expect(FORMATS.map((f) => f.value)).toEqual(['chat_completions', 'responses', 'messages']);
		expect(FORMATS.map((f) => f.label)).toEqual(['OpenAI Chat Completions', 'OpenAI Responses', 'Anthropic Messages']);
	});
});

describe('where footage goes', () => {
	test('it names the host, and for a server on this computer that what it passes on is its affair', () => {
		expect(destinationLine(REMOTE)).toBe('Messages, project details and the frames the assistant looks at are sent to openrouter.ai.');
		expect(destinationLine(LOCAL)).toBe(
			'Messages, project details and the frames the assistant looks at are sent to the server on this computer (localhost:11434). What it passes on is up to it.'
		);
		expect(destinationLine(NOWHERE)).toBe('Nothing is sent until you set the server’s address.');
	});

	test('nothing promises that footage stays on the computer', () => {
		const said = [destinationLine(LOCAL), privacyNote(LOCAL), composerNote(LOCAL), workWithHint(LOCAL), modelAt('m', LOCAL)];
		for (const sentence of said) expect(sentence).not.toMatch(/stays? (local|on this computer)/);
	});

	test('a key is said to be stored here and sent to its provider, not to stay here', () => {
		for (const p of [ANTHROPIC, OPENAI]) {
			expect(privacyNote(p)).toContain(`your API key is stored on this computer and sent only to ${p.name}.`);
		}
	});

	test('a run that still goes to another server is said beside the new destination', () => {
		expect(runningNote(OPENAI, LOCAL)).toBe('The run in progress still sends to api.openai.com.');
		expect(runningNote(LOCAL, REMOTE)).toBe('The run in progress still sends to localhost:11434.');
		expect(runningNote(OPENAI, OPENAI)).toBe('');
		expect(runningNote(NOWHERE, OPENAI)).toBe('');
	});

	test('the chat says it where it starts, and under the composer', () => {
		expect(privacyNote(OPENAI)).toContain('your own OpenAI account');
		expect(privacyNote(OPENAI)).not.toContain('Anthropic');
		expect(privacyNote(ANTHROPIC)).toContain('Frames and transcripts');
		expect(privacyNote(REMOTE)).toContain('openrouter.ai');
		expect(composerNote(ANTHROPIC)).toBe('Frames and transcripts of your footage are sent to Anthropic while it works.');
		expect(composerNote(OPENAI)).toContain('api.openai.com');
		expect(composerNote(LOCAL)).toBe('Frames and transcripts of your footage are sent to the server on this computer (localhost:11434) while it works.');
		expect(composerNote(REMOTE)).toContain('openrouter.ai');
	});

	test('nothing names Anthropic for another provider', () => {
		for (const p of [OPENAI, LOCAL, REMOTE, NOWHERE]) {
			const said = [destinationLine(p), privacyNote(p), composerNote(p), workWithHint(p)];
			for (const m of ['key', 'url', 'model'] as ChatMissing[]) {
				const c = missingCopy(m, p);
				said.push(c.status, c.ask, c.button, c.placeholder, c.hint);
			}
			for (const sentence of said) expect(sentence).not.toContain('Anthropic');
		}
	});

	test('a model is named with its server for anything but Anthropic', () => {
		expect(modelAt('claude-sonnet-5-6', ANTHROPIC)).toBe('claude-sonnet-5-6');
		expect(modelAt('qwen3:4b', LOCAL)).toBe('qwen3:4b on localhost:11434');
	});
});

describe('what is missing', () => {
	test('each has its own sentence and leads to its own field', () => {
		const rows = (['key', 'url', 'model'] as ChatMissing[]).map((m) => missingCopy(m, REMOTE));
		expect(rows.map((r) => r.row)).toEqual(['assistant-key', 'assistant-url', 'assistant-model']);
		expect(new Set(rows.map((r) => r.ask)).size).toBe(3);
		expect(new Set(rows.map((r) => r.placeholder)).size).toBe(3);
		expect(missingCopy('key', OPENAI).ask).toContain('OpenAI API key');
		expect(missingCopy('model', LOCAL).ask).toContain('localhost:11434');
	});
});

describe('a list of a server’s models', () => {
	const many = Array.from({ length: 420 }, (_, i) => ({ id: `maker/model-${i}`, label: i % 2 ? `Model ${i}` : `maker/model-${i}` }));

	test('only so many are drawn, the chosen one first among them', () => {
		const all = filterModels(many, '', 'maker/model-300');
		expect(all.matched).toBe(420);
		expect(all.shown.length).toBe(MODELS_SHOWN);
		expect(all.shown[0].id).toBe('maker/model-300');
		expect(all.shown[1].id).toBe('maker/model-0');
		expect(filterModels(many, '', 'not listed').shown[0].id).toBe('maker/model-0');
	});

	test('every word has to be in the id or the label, in any case', () => {
		const found = filterModels(many, 'MODEL 41', 'maker/model-0');
		expect(found.shown.map((m) => m.id)).toContain('maker/model-41');
		expect(found.matched).toBe(found.shown.length);
		// A filtered list keeps the server's order.
		expect(found.shown[0].id).toBe('maker/model-41');
		expect(filterModels(many, 'zebra', 'maker/model-0')).toEqual({ shown: [], matched: 0 });
	});

	test('the line over it says what is being asked, why it failed, or how many there are', () => {
		const base = { kind: 'custom' as const, host: 'localhost:11434', models: 0, loading: false, error: null, answered: true };
		expect(listStatus({ ...base, loading: true })).toBe('Asking localhost:11434 for its models…');
		expect(listStatus({ ...base, error: 'Nothing is listening.' })).toBe('Nothing is listening.');
		expect(listStatus(base)).toBe('localhost:11434 lists no models. Type the id of one.');
		expect(listStatus({ ...base, answered: false })).toBe('');
		expect(listStatus({ ...base, models: 1 })).toBe('1 model on localhost:11434.');
		expect(listStatus({ ...base, kind: 'openai', host: 'api.openai.com', models: 30 })).toBe('30 models on OpenAI; not every one can chat.');
	});
});

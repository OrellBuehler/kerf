// The browser harness's stand-in for the in-app agent (`bun run dev`, no backend): a scripted conversation that
// streams, searches for a tool, calls a few (one returns a picture), and answers, so the panel can be seen and driven
// without a key or a network. It folds its own events through the same reducer the page uses.
//
//   ?agentkey=1        starts with an API key set (without it the panel offers to add one)
//   ?agentchat=error   the scripted run hits a rate limit, then an overload, and ends on the error

import { applyChatEvent, emptyChat, type ChatState } from './agent-chat';
import type { ChatEvent, ChatItem, ChatSnapshot, ChatUsage, ModelChoice } from './types';

export const HARNESS_DEFAULT_MODEL = 'claude-sonnet-5-6';
export const HARNESS_MODELS: ModelChoice[] = [
	{ id: 'claude-fable-5-2', label: 'Fable 5.2' },
	{ id: 'claude-opus-5-6', label: 'Opus 5.6' },
	{ id: 'claude-opus-5-5', label: 'Opus 5.5' },
	{ id: 'claude-sonnet-5-6', label: 'Sonnet 5.6' },
	{ id: 'claude-sonnet-5-5', label: 'Sonnet 5.5' },
	{ id: 'claude-haiku-5-5', label: 'Haiku 5.5' }
];

const MODEL_KEY = 'kerf.settings.agentModel';
const KEY_PATTERN = /^[\x21-\x7e]{20,512}$/;

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const flag = (name: string, value?: string) => {
	if (typeof window === 'undefined') return false;
	const params = new URLSearchParams(window.location.search);
	return value === undefined ? params.has(name) : params.get(name) === value;
};

export function harnessAgentModel(): string {
	try {
		return localStorage.getItem(MODEL_KEY) || HARNESS_DEFAULT_MODEL;
	} catch {
		return HARNESS_DEFAULT_MODEL;
	}
}

export function setHarnessAgentModel(model: string) {
	if (model.trim() && !/^[A-Za-z0-9._:-]{1,80}$/.test(model.trim())) throw new Error('a model id is letters, digits and - . _ : only (claude-sonnet-5-6)');
	try {
		localStorage.setItem(MODEL_KEY, model.trim() || HARNESS_DEFAULT_MODEL);
	} catch {
		// A private window with storage blocked keeps the default.
	}
}

class HarnessChat {
	state: ChatState = emptyChat();
	keySet = flag('agentkey');
	#listeners = new Set<(event: ChatEvent) => void>();
	#stopped = false;
	#turns = 0;

	snapshot(): ChatSnapshot {
		const { seq, running, items, usage, status } = this.state;
		return { seq, running, items, usage, status, key_set: this.keySet, model: harnessAgentModel(), models: HARNESS_MODELS };
	}

	listen(cb: (event: ChatEvent) => void): () => void {
		this.#listeners.add(cb);
		return () => void this.#listeners.delete(cb);
	}

	setKey(key: string): boolean {
		if (!KEY_PATTERN.test(key.trim())) throw new Error('that does not look like an Anthropic API key (one line, no spaces; they start with sk-ant-)');
		this.keySet = true;
		return true;
	}

	clearKey(): boolean {
		this.keySet = false;
		return false;
	}

	stop() {
		this.#stopped = true;
	}

	reset() {
		if (this.state.running) throw new Error('Stop the assistant first.');
		this.#emit({ type: 'reset', seq: this.state.seq + 1 });
	}

	#emit(event: ChatEvent) {
		this.state = applyChatEvent(this.state, event);
		this.#listeners.forEach((cb) => cb(event));
	}

	#next = () => this.state.seq + 1;
	#id = (prefix: string) => `${prefix}${++this.#turns}`;
	#item = (item: ChatItem) => this.#emit({ type: 'item', seq: this.#next(), item });
	#notice = (level: 'info' | 'warn' | 'error', text: string) => this.#item({ kind: 'notice', id: this.#id('n'), level, text });

	/** Stream `text` into a new assistant row, a few words at a time. */
	async #say(text: string): Promise<boolean> {
		const id = this.#id('a');
		const words = text.split(/(?<= )/);
		this.#item({ kind: 'assistant', id, text: words[0] });
		for (const word of words.slice(1)) {
			if (this.#stopped) return false;
			await sleep(35);
			this.#emit({ type: 'delta', seq: this.#next(), id, text: word });
		}
		this.#item({ kind: 'assistant', id, text });
		return true;
	}

	async #call(name: string, title: string, input: string, output: string, images = 0): Promise<boolean> {
		const id = this.#id('toolu_');
		const row = { kind: 'tool' as const, id, name, title, input, status: 'running' as const, output: '', images: 0 };
		this.#item(row);
		await sleep(450);
		if (this.#stopped) return false;
		this.#item({ ...row, status: 'done', output, images });
		return true;
	}

	async send(text: string): Promise<void> {
		if (!this.keySet) throw new Error('Add your Anthropic API key in Settings > Agent first.');
		if (this.state.running) throw new Error('The assistant is still working. Stop it, or wait for it to finish.');
		if (!text.trim()) throw new Error('Type what you want done.');
		this.#stopped = false;
		this.#item({ kind: 'user', id: this.#id('u'), text: text.trim() });
		this.#emit({ type: 'running', seq: this.#next(), running: true });
		void this.#script().then(() => {
			// A row still running belongs to a call that never answered.
			for (const row of this.state.items) {
				if (row.kind === 'tool' && row.status === 'running') this.#item({ ...row, status: 'cancelled' });
			}
			this.#emit({ type: 'status', seq: this.#next(), text: null });
			this.#emit({ type: 'running', seq: this.#next(), running: false });
		});
	}

	async #script() {
		const stopped = () => {
			if (!this.#stopped) return false;
			this.#notice('info', 'Stopped.');
			return true;
		};
		await sleep(300);
		if (stopped() || !(await this.#say("I'll look at the timeline first, then make the cut. "))) return void stopped();
		if (flag('agentchat', 'error')) {
			this.#emit({ type: 'status', seq: this.#next(), text: 'Rate limited. Retrying in 4 s (attempt 2 of 5)' });
			await sleep(1200);
			this.#emit({ type: 'status', seq: this.#next(), text: null });
			this.#notice('error', 'Anthropic is overloaded right now. Try again in a moment.');
			return;
		}
		if (!(await this.#call('timeline_summary', 'Timeline summary', '{}', '{"total_duration_secs":24.0,"track_count":2,"total_clip_count":3}'))) return void stopped();
		this.#item({
			kind: 'tool',
			id: this.#id('srvtoolu_'),
			name: 'tool_search',
			title: 'Searching the tools',
			input: 'skim_asset|split_at',
			status: 'done',
			output: 'skim_asset, split_at',
			images: 0
		});
		if (!(await this.#call('skim_asset', 'Skim an asset', '{"asset_id":"a1","columns":4}', 'A contact sheet of 16 frames, 0:00 to 0:24', 1))) return void stopped();
		if (!(await this.#call('split_at', 'Split clip', '{"clip_id":"c1","at":2.5}', '{"left":{"id":"c1"},"right":{"id":"c2"}}'))) return void stopped();
		if (!(await this.#say('Done: I split the opening clip at 2.5 s. The cut waits in the review card for you to accept or discard.'))) return void stopped();
		const usage: ChatUsage = {
			requests: this.state.usage.requests + 2,
			total: {
				input_tokens: this.state.usage.total.input_tokens + 2400,
				output_tokens: this.state.usage.total.output_tokens + 310,
				cache_read_input_tokens: this.state.usage.total.cache_read_input_tokens + 11800,
				cache_creation_input_tokens: this.state.usage.total.cache_creation_input_tokens + 900
			},
			context_tokens: 15100 + this.state.usage.requests * 1800
		};
		this.#emit({ type: 'usage', seq: this.#next(), usage });
	}
}

export const harnessChat = new HarnessChat();

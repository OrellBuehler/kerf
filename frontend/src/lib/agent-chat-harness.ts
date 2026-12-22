// The browser harness's stand-in for the in-app agent (`bun run dev`, no backend): a scripted conversation that
// streams, searches for a tool, calls a few (one returns a picture), and answers, so the panel can be seen and driven
// without a key or a network. It folds its own events through the same reducer the page uses. It also stands in for
// the providers: which one is picked, the keys, a custom server's address and model, and its list of models.
//
//   ?agentkey=1              starts with an API key set for every provider (without it the panel offers to add one)
//   ?agentchat=error         the scripted run hits a rate limit, then an overload, and ends on the error
//   ?agentprovider=custom    starts on a provider (`anthropic`, `openai` or `custom`)
//   ?agenturl=…              the custom server's address (`http://localhost:11434/v1` on `custom`; empty: none set)
//   ?agentmodel=…            the custom server's model (`qwen3:4b` on `custom`; empty: none chosen)
//   ?agentserver=refused     the custom server refuses the connection: the run and the model list say so
//   ?agentserver=many        the custom server lists several hundred models, as a gateway does

import { applyChatEvent, emptyChat, type ChatState } from './agent-chat';
import type {
	AgentFormat,
	AgentModels,
	AgentProvider,
	ChatEvent,
	ChatItem,
	ChatMissing,
	ChatProvider,
	ChatSnapshot,
	ChatUsage,
	ModelChoice,
	SettingsPatch
} from './types';

export const HARNESS_DEFAULT_MODEL = 'claude-sonnet-5-6';
export const HARNESS_DEFAULT_OPENAI_MODEL = 'gpt-6.2-sol';
export const HARNESS_MODELS: ModelChoice[] = [
	{ id: 'claude-fable-5-2', label: 'Fable 5.2' },
	{ id: 'claude-opus-5-6', label: 'Opus 5.6' },
	{ id: 'claude-opus-5-5', label: 'Opus 5.5' },
	{ id: 'claude-sonnet-5-6', label: 'Sonnet 5.6' },
	{ id: 'claude-sonnet-5-5', label: 'Sonnet 5.5' },
	{ id: 'claude-haiku-5-5', label: 'Haiku 5.5' }
];
export const HARNESS_OPENAI_MODELS: ModelChoice[] = [
	{ id: 'gpt-6.3-astra', label: 'GPT-6.3 Astra' },
	{ id: 'gpt-6.2-sol', label: 'GPT-6.2 Sol' },
	{ id: 'gpt-6.1-terra', label: 'GPT-6.1 Terra' },
	{ id: 'gpt-6-luna', label: 'GPT-6 Luna' }
];
/** What the stand-in custom server lists. */
const SERVER_MODELS: ModelChoice[] = ['qwen3:4b', 'qwen2.5vl:7b', 'llama3.2-vision:11b'].map((id) => ({ id, label: id }));
/** What a gateway lists (`?agentserver=many`): ids with slashes and tags, some with a name of their own. */
const GATEWAY_MODELS: ModelChoice[] = Array.from({ length: 420 }, (_, i) => {
	const maker = ['meta-llama', 'mistralai', 'qwen', 'google', 'deepseek'][i % 5];
	const id = `${maker}/model-${String(i).padStart(3, '0')}${i % 7 === 0 ? ':free' : ''}`;
	return { id, label: i % 3 === 0 ? `${maker} model ${i}` : id };
});

const MODEL_KEY = 'kerf.settings.agentModel';
const PROVIDER_KEY = 'kerf.settings.agentProviders';
const KEY_PATTERN = /^[\x21-\x7e]{20,512}$/;
const OWN_KEY_PATTERN = /^[\x21-\x7e]{1,4096}$/;
const SERVER_URL = 'http://localhost:11434/v1';

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const flag = (name: string, value?: string) => {
	if (typeof window === 'undefined') return false;
	const params = new URLSearchParams(window.location.search);
	return value === undefined ? params.has(name) : params.get(name) === value;
};

const param = (name: string) => (typeof window === 'undefined' ? null : new URLSearchParams(window.location.search).get(name));

export function harnessAgentModel(): string {
	try {
		return localStorage.getItem(MODEL_KEY) || HARNESS_DEFAULT_MODEL;
	} catch {
		return HARNESS_DEFAULT_MODEL;
	}
}

export function setHarnessAgentModel(model: string) {
	try {
		localStorage.setItem(MODEL_KEY, model.trim() || HARNESS_DEFAULT_MODEL);
	} catch {
		// A private window with storage blocked keeps the default.
	}
}

// ---- the providers -------------------------------------------------------------

interface ProviderSettings {
	agent_provider: AgentProvider;
	agent_openai_model: string;
	agent_custom_url: string;
	agent_custom_format: AgentFormat;
	agent_custom_model: string;
}

let providers: ProviderSettings | null = null;

/** The stored choice, with what the page's address asks for over it. */
export function harnessProvider(): ProviderSettings {
	if (providers) return { ...providers };
	let stored: Partial<ProviderSettings> = {};
	try {
		stored = JSON.parse(localStorage.getItem(PROVIDER_KEY) ?? '{}');
	} catch {
		// Storage blocked or garbled: the defaults.
	}
	const kind = param('agentprovider');
	const custom = kind === 'custom';
	providers = {
		agent_provider: 'anthropic',
		agent_openai_model: HARNESS_DEFAULT_OPENAI_MODEL,
		agent_custom_url: custom ? SERVER_URL : '',
		agent_custom_format: 'chat_completions',
		agent_custom_model: custom ? 'qwen3:4b' : '',
		...stored
	};
	if (kind === 'anthropic' || kind === 'openai' || kind === 'custom') providers.agent_provider = kind;
	const url = param('agenturl');
	if (url !== null) providers.agent_custom_url = url;
	const model = param('agentmodel');
	if (model !== null) providers.agent_custom_model = model;
	return { ...providers };
}

interface Address {
	base: string;
	origin: string;
	host: string;
	name: string;
	local: boolean;
}

const OCTET = '(25[0-5]|2[0-4]\\d|1\\d\\d|[1-9]?\\d)';
const FOUR_PLAIN = new RegExp(`^${OCTET}(\\.${OCTET}){3}$`);

/** Whether an IPv4 address is this computer, and whether it is at least on its network. */
function reach(a: number, b: number): { local: boolean; near: boolean } {
	const local = a === 127;
	return { local, near: local || a === 10 || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) };
}

/** The same of an IPv6 address as `URL` writes it, in brackets. */
function reach6(host: string): { local: boolean; near: boolean } {
	const mapped = /^\[::ffff:([0-9a-f]{1,4}):[0-9a-f]{1,4}\]$/.exec(host);
	if (mapped) {
		const high = parseInt(mapped[1], 16);
		return reach(high >> 8, high & 255);
	}
	const local = host === '[::1]';
	return { local, near: local || /^\[f[cd][0-9a-f]{2}:/.test(host) };
}

/** The backend's address rules (`parse_address`, `agent/provider.rs`), ported: a browser's `URL` tidies what the backend
 *  refuses (`2130706433`, a backslash, an empty port). */
function harnessAddress(raw: string): Address {
	const url = raw.trim();
	const shape = 'an address like http://localhost:11434/v1';
	if (!url) throw new Error(`enter the server's address, ${shape}`);
	if (url.length > 2048 || /[\s\x00-\x1f\x7f-\x9f\\]/.test(url)) throw new Error("the server's address has a space or a backslash in it");
	if (/[?#]/.test(url)) throw new Error("give the server's address without a ? or # part: each request adds its path to the end");
	const bad = () => new Error(`that is not ${shape}`);
	const parts = /^(https?):\/\/([^/]*)(\/.*)?$/i.exec(url);
	if (!parts) throw /^https?:/i.test(url) ? bad() : new Error("the server's address starts with http:// or https://");
	const [, written, authority, path = ''] = parts;
	if (authority.includes('@')) throw new Error("give the server's address without a user name or password; its key has a field of its own");
	const bracketed = authority.startsWith('[');
	const split = (bracketed ? /^\[([^\]]*)\](.*)$/ : /^([^:]*)(.*)$/).exec(authority);
	if (!split) throw bad();
	const [, rawHost, after] = split;
	let port: number | null = null;
	if (after) {
		port = Number(/^:(\d+)$/.exec(after)?.[1]);
		if (!(port >= 1 && port <= 65535)) throw bad();
	}
	let host: string;
	let at: { local: boolean; near: boolean };
	if (bracketed) {
		try {
			host = new URL(`http://[${rawHost}]`).hostname;
		} catch {
			throw bad();
		}
		at = reach6(host);
	} else {
		if (!/^[A-Za-z0-9._-]+$/.test(rawHost)) throw bad();
		host = rawHost.toLowerCase();
		const labels = host.replace(/\.$/, '');
		const all = labels.split('.');
		if (all.some((label) => !label)) throw bad();
		if (/^(\d+|0x[0-9a-f]*)$/.test(all[all.length - 1])) {
			if (!FOUR_PLAIN.test(host)) throw new Error('write an IP address as four plain numbers, like 192.168.1.5');
			const [a, b] = host.split('.').map(Number);
			at = reach(a, b);
		} else {
			const local = labels === 'localhost';
			at = { local, near: local || labels.endsWith('.local') || !host.includes('.') };
		}
	}
	const scheme = written.toLowerCase();
	if (scheme === 'http' && !at.near) {
		throw new Error(`${host} is not this computer or an address on your network, so it needs https: over plain http your key, your messages and your footage would cross the network unencrypted`);
	}
	const standard = scheme === 'https' ? 443 : 80;
	const shown = port !== null && port !== standard ? `${host}:${port}` : host;
	return {
		base: `${scheme}://${shown}${path.replace(/\/+$/, '')}`,
		origin: `${scheme}://${host}:${port ?? standard}`,
		host: shown,
		name: host,
		local: at.local
	};
}

/** Refuse a settings patch as the backend would, before anything of it is kept. */
export function checkHarnessProvider(patch: SettingsPatch) {
	const anthropic = patch.agent_model?.trim();
	if (anthropic && !/^[A-Za-z0-9._:-]{1,80}$/.test(anthropic)) throw new Error('a model id is letters, digits and - . _ : only (claude-sonnet-5-6)');
	for (const id of [patch.agent_openai_model, patch.agent_custom_model]) {
		if (id?.trim() && !/^[A-Za-z0-9._:/@+-]{1,200}$/.test(id.trim())) throw new Error('a model id is letters, digits and - . _ : / @ + only, without spaces (qwen3:4b)');
	}
	if (patch.agent_custom_url?.trim()) harnessAddress(patch.agent_custom_url);
}

export function setHarnessProvider(patch: SettingsPatch) {
	const next = harnessProvider();
	if (patch.agent_provider !== undefined) next.agent_provider = patch.agent_provider;
	if (patch.agent_openai_model !== undefined) next.agent_openai_model = patch.agent_openai_model.trim() || HARNESS_DEFAULT_OPENAI_MODEL;
	if (patch.agent_custom_url !== undefined) next.agent_custom_url = patch.agent_custom_url.trim() ? harnessAddress(patch.agent_custom_url).base : '';
	if (patch.agent_custom_format !== undefined) next.agent_custom_format = patch.agent_custom_format;
	if (patch.agent_custom_model !== undefined) next.agent_custom_model = patch.agent_custom_model.trim();
	providers = next;
	try {
		localStorage.setItem(PROVIDER_KEY, JSON.stringify(next));
	} catch {
		// A private window with storage blocked keeps it for the page's life.
	}
}

function address(): Address | null {
	try {
		return harnessAddress(harnessProvider().agent_custom_url);
	} catch {
		return null;
	}
}

class HarnessChat {
	state: ChatState = emptyChat();
	/** The providers with a key, and the origin a custom server's was saved for. */
	#keys = new Set<AgentProvider>(flag('agentkey') ? ['anthropic', 'openai'] : []);
	#ownKeyFor: string | null | undefined = flag('agentkey') ? undefined : null;
	#listeners = new Set<(event: ChatEvent) => void>();
	#stopped = false;
	#turns = 0;
	#madeWith: string | null = null;

	/** Whether a key is stored for the provider in use. */
	get keySet(): boolean {
		const { agent_provider: kind } = harnessProvider();
		if (kind !== 'custom') return this.#keys.has(kind);
		const origin = address()?.origin;
		// `undefined`: the key `?agentkey=1` gave, saved for whatever address is set first.
		if (origin && this.#ownKeyFor === undefined) this.#ownKeyFor = origin;
		return !!origin && this.#ownKeyFor === origin;
	}

	provider(): ChatProvider {
		const settings = harnessProvider();
		const kind = settings.agent_provider;
		const server = kind === 'custom' ? address() : null;
		let missing: ChatMissing | null = null;
		if (kind === 'custom') missing = !server ? 'url' : !settings.agent_custom_model ? 'model' : null;
		else if (!this.keySet) missing = 'key';
		if (kind === 'anthropic') return { kind, name: 'Anthropic', host: 'api.anthropic.com', local: false, missing };
		if (kind === 'openai') return { kind, name: 'OpenAI', host: 'api.openai.com', local: false, missing };
		return { kind, name: server?.name ?? 'Custom server', host: server?.host ?? '', local: server?.local ?? false, missing };
	}

	#model(): string {
		const settings = harnessProvider();
		if (settings.agent_provider === 'openai') return settings.agent_openai_model;
		if (settings.agent_provider === 'custom') return settings.agent_custom_model;
		return harnessAgentModel();
	}

	#builtIn(): ModelChoice[] {
		const { agent_provider: kind } = harnessProvider();
		return kind === 'anthropic' ? HARNESS_MODELS : kind === 'openai' ? HARNESS_OPENAI_MODELS : [];
	}

	snapshot(): ChatSnapshot {
		const { seq, running, items, usage, status } = this.state;
		return { seq, running, items, usage, status, key_set: this.keySet, model: this.#model(), models: this.#builtIn(), provider: this.provider() };
	}

	async models(): Promise<AgentModels> {
		const { kind, host } = this.provider();
		if (kind === 'anthropic') return { models: HARNESS_MODELS };
		if (kind === 'openai' && !this.keySet) return { models: HARNESS_OPENAI_MODELS, error: 'Add your OpenAI API key in Settings > Agent first.' };
		if (kind === 'custom' && !host) return { models: [], error: 'Set the server URL in Settings > Agent first.' };
		await sleep(300);
		if (kind === 'openai') return { models: [...HARNESS_OPENAI_MODELS, { id: 'gpt-5.5', label: 'gpt-5.5' }] };
		if (flag('agentserver', 'refused')) return { models: [], error: `Nothing is listening at ${host}. Start the server, then try again.` };
		return { models: flag('agentserver', 'many') ? GATEWAY_MODELS : SERVER_MODELS };
	}

	listen(cb: (event: ChatEvent) => void): () => void {
		this.#listeners.add(cb);
		return () => void this.#listeners.delete(cb);
	}

	setKey(kind: AgentProvider, key: string, url?: string): boolean {
		if (kind === 'custom') {
			const origin = address()?.origin;
			let shown: string | undefined;
			try {
				shown = url === undefined ? undefined : harnessAddress(url).origin;
			} catch {
				/* not an address: refused below, like one of another server */
			}
			if (!origin || shown !== origin) throw new Error("Save the server's address first: its key is saved for that server alone.");
			if (!OWN_KEY_PATTERN.test(key.trim())) throw new Error('that does not look like an API key (one line, no spaces)');
			this.#ownKeyFor = origin;
			return true;
		}
		if (!KEY_PATTERN.test(key.trim())) {
			const hint = kind === 'anthropic' ? 'an Anthropic API key (one line, no spaces; they start with sk-ant-)' : 'an OpenAI API key (one line, no spaces; they start with sk-)';
			throw new Error(`that does not look like ${hint}`);
		}
		this.#keys.add(kind);
		return true;
	}

	clearKey(kind: AgentProvider): boolean {
		if (kind === 'custom') this.#ownKeyFor = null;
		else this.#keys.delete(kind);
		return false;
	}

	stop() {
		this.#stopped = true;
	}

	reset() {
		if (this.state.running) throw new Error('Stop the assistant first.');
		this.#madeWith = null;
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
		const { missing, name, kind, host } = this.provider();
		if (missing === 'url') throw new Error('Set the server URL in Settings > Agent first.');
		if (missing === 'model') throw new Error('Choose a model in Settings > Agent first.');
		if (missing === 'key') throw new Error(`Add your ${name} API key in Settings > Agent first.`);
		if (this.state.running) throw new Error('The assistant is still working. Stop it, or wait for it to finish.');
		if (!text.trim()) throw new Error('Type what you want done.');
		this.#stopped = false;
		const madeWith = `${kind} ${host} ${kind === 'custom' ? harnessProvider().agent_custom_format : ''}`;
		if (this.#madeWith !== null && this.#madeWith !== madeWith && this.state.items.length > 0) {
			this.#notice('info', `${name} answers from here on. It does not know what was said above.`);
		}
		this.#madeWith = madeWith;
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
		const { kind, name, host } = this.provider();
		await sleep(300);
		if (kind === 'custom' && flag('agentserver', 'refused')) {
			this.#notice('error', `Nothing is listening at ${host}. Start the server, then try again.`);
			return;
		}
		if (stopped() || !(await this.#say("I'll look at the timeline first, then make the cut. "))) return void stopped();
		if (flag('agentchat', 'error')) {
			this.#emit({ type: 'status', seq: this.#next(), text: 'Rate limited. Retrying in 4 s (attempt 2 of 5)' });
			await sleep(1200);
			this.#emit({ type: 'status', seq: this.#next(), text: null });
			this.#notice('error', `${name} is overloaded right now. Try again in a moment.`);
			return;
		}
		if (!(await this.#call('timeline_summary', 'Timeline summary', '{}', '{"total_duration_secs":24.0,"track_count":2,"total_clip_count":3}'))) return void stopped();
		this.#item({
			kind: 'tool',
			id: this.#id('srvtoolu_'),
			// Anthropic searches on its side; the others call Kerf's own `find_tools`.
			name: kind === 'anthropic' ? 'tool_search' : 'find_tools',
			title: 'Searching the tools',
			input: kind === 'anthropic' ? 'skim_asset|split_at' : '{"query":"skim_asset|split_at"}',
			status: 'done',
			output:
				kind === 'anthropic'
					? 'skim_asset, split_at'
					: 'Found, and yours to call from your next step on:\nskim_asset: A contact sheet of an asset\nsplit_at: Split a clip at a time',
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

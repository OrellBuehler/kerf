// The in-app agent's conversation (Svelte 5 runes): the snapshot the backend gave, the `agent-chat` events folded
// over it (`agent-chat.ts`), and the actions of the chat in the Agent panel. The API key is never here — only
// whether one is set. What the snapshot says about the provider is never shown for another one: a settings write
// forgets it (`reconfigure`) and a read that is older than the last is dropped.

import { agentChatReset, agentChatSend, agentChatState, agentChatStop, onAgentChat } from './api';
import { applyChatEvent, canSend, emptyChat, fromSnapshot, snapshotIsNewer, type ChatState } from './agent-chat';
import { ReadOrder } from './generation';
import type { ChatProvider, ChatSnapshot, ModelChoice } from './types';

/** Which half of the Agent panel is showing: the chat with Kerf's own assistant, or the task queue an external agent works. */
export type AgentMode = 'chat' | 'queue';

/** A provider and the model asked of it: where a message goes. */
export interface Destination {
	provider: ChatProvider;
	model: string;
}

class AgentChatStore {
	state = $state<ChatState>(emptyChat());
	/** The provider the next message goes to, or `null` until read (and while its settings are being written). */
	provider = $state<ChatProvider | null>(null);
	keySet = $state(false);
	model = $state('');
	models = $state<ModelChoice[]>([]);
	/** Whether a message could be sent when last read; which half of the panel shows goes by it. */
	ready = $state(false);
	loaded = $state(false);
	/** Why the last send did not go (no key, a run already going). */
	error = $state<string | null>(null);
	/** What the user typed and has not sent. */
	draft = $state('');
	/** The half the user picked, or null to follow the situation (`modeFor`). */
	choice = $state<AgentMode | null>(null);
	#off: (() => void) | null = null;
	#subscribing: Promise<void> | null = null;
	#reads = new ReadOrder();
	/** Where the run in progress was sent: the backend fixes it at the send, whatever the settings say since. */
	#sent = $state.raw<Destination | null>(null);
	/** Provider settings being written: what the backend answers meanwhile may be the old provider's. */
	#writing = 0;

	get running(): boolean {
		return this.state.running;
	}

	/** Where the run in progress goes, else where a message would go now (`null` while that is unknown). */
	get destination(): Destination | null {
		if (this.running && this.#sent) return this.#sent;
		return this.provider ? { provider: this.provider, model: this.model } : null;
	}

	get canSend(): boolean {
		return canSend(this.draft, this.state, this.provider);
	}

	/** The half to show: the user's pick, else the chat when it can be sent to or there is no external agent to hand
	 *  tasks to. */
	modeFor(externalAgentConnected: boolean): AgentMode {
		return this.choice ?? (this.ready || !externalAgentConnected ? 'chat' : 'queue');
	}

	#adopt(s: ChatSnapshot) {
		this.provider = s.provider;
		this.keySet = s.key_set;
		this.model = s.model;
		this.models = s.models;
		this.ready = s.provider.missing === null;
		if (snapshotIsNewer(this.state, s)) this.state = fromSnapshot(s);
		this.loaded = true;
	}

	/** Read the conversation and start hearing its events. Safe to call again: a second call is a re-read. */
	async load() {
		this.#subscribing ??= onAgentChat((event) => (this.state = applyChatEvent(this.state, event))).then(
			(off) => void (this.#off = off),
			() => void (this.#subscribing = null)
		);
		await this.#subscribing;
		const ticket = this.#reads.begin();
		try {
			const snapshot = await agentChatState();
			if (this.#writing === 0 && this.#reads.land(ticket)) this.#adopt(snapshot);
		} catch {
			/* the chat is part of the app; a failed read leaves the panel as it was */
		}
	}

	/** Read again after something that changes what a snapshot says (a key): no read begun before it may land after. */
	async reload() {
		this.#reads.invalidate();
		await this.load();
	}

	/** Write a setting that changes whose snapshot this is (the provider, the server's address): what is held is forgotten
	 *  at once, so nothing of the old one is shown as the new one's, and read again when the write is done. */
	async reconfigure<T>(write: () => Promise<T>): Promise<T> {
		this.#writing++;
		this.provider = null;
		this.keySet = false;
		this.model = '';
		this.models = [];
		this.error = null;
		try {
			return await write();
		} finally {
			this.#writing--;
			if (this.#writing === 0) await this.reload();
		}
	}

	/** After the project was replaced or a setting changed: re-read, unless a run is streaming (its events are the news). */
	async sync() {
		if (!this.loaded || this.state.running) return;
		await this.load();
	}

	/** Send what the user typed, and clear it once the backend has taken it. */
	async send(): Promise<boolean> {
		const sent = await this.sendText(this.draft);
		if (sent) this.draft = '';
		return sent;
	}

	/** Send `text` (a quick action's, say) and leave the draft alone: it may be a message the user has not finished. */
	async sendText(text: string): Promise<boolean> {
		const body = text.trim();
		if (!body) return false;
		this.error = null;
		// Taken before the send, so a switch made while it is on its way does not rename it. A send tried while a run is
		// going (and refused) leaves that run's.
		const going = this.running ? null : this.destination;
		if (going) this.#sent = going;
		try {
			await agentChatSend(body);
			return true;
		} catch (e) {
			if (going) this.#sent = null;
			this.error = e instanceof Error ? e.message : String(e);
			return false;
		}
	}

	async stop() {
		try {
			await agentChatStop();
		} catch {
			/* nothing running */
		}
	}

	async reset(): Promise<boolean> {
		this.error = null;
		try {
			await agentChatReset();
			return true;
		} catch (e) {
			this.error = e instanceof Error ? e.message : String(e);
			return false;
		}
	}

	dispose() {
		this.#off?.();
		this.#off = null;
		this.#subscribing = null;
	}
}

export const chat = new AgentChatStore();

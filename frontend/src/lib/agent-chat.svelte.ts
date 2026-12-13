// The in-app agent's conversation (Svelte 5 runes): the snapshot the backend gave, the `agent-chat` events folded
// over it (`agent-chat.ts`), and the actions of the chat in the Agent panel. The API key is never here — only
// whether one is set.

import { agentChatReset, agentChatSend, agentChatState, agentChatStop, onAgentChat } from './api';
import { applyChatEvent, canSend, emptyChat, fromSnapshot, snapshotIsNewer, type ChatState } from './agent-chat';
import type { ChatSnapshot, ModelChoice } from './types';

/** Which half of the Agent panel is showing: the chat with Kerf's own assistant, or the task queue an external agent works. */
export type AgentMode = 'chat' | 'queue';

class AgentChatStore {
	state = $state<ChatState>(emptyChat());
	keySet = $state(false);
	model = $state('');
	models = $state<ModelChoice[]>([]);
	loaded = $state(false);
	/** Why the last send did not go (no key, a run already going). */
	error = $state<string | null>(null);
	/** What the user typed and has not sent. */
	draft = $state('');
	/** The half the user picked, or null to follow the situation (`modeFor`). */
	choice = $state<AgentMode | null>(null);
	#off: (() => void) | null = null;
	#subscribing: Promise<void> | null = null;

	get running(): boolean {
		return this.state.running;
	}

	get canSend(): boolean {
		return canSend(this.draft, this.state, this.keySet);
	}

	/** The half to show: the user's pick, else the chat when there is a key to run it with or no external agent to hand
	 *  tasks to. */
	modeFor(externalAgentConnected: boolean): AgentMode {
		return this.choice ?? (this.keySet || !externalAgentConnected ? 'chat' : 'queue');
	}

	#adopt(s: ChatSnapshot) {
		this.keySet = s.key_set;
		this.model = s.model;
		this.models = s.models;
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
		try {
			this.#adopt(await agentChatState());
		} catch {
			/* the chat is part of the app; a failed read leaves the panel as it was */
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
		try {
			await agentChatSend(body);
			return true;
		} catch (e) {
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

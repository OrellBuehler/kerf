// The in-app agent's conversation as the page holds it: a snapshot the backend gave and the `agent-chat` events
// since, folded one by one. Pure, so the order rules are tested (`agent-chat.test.ts`) apart from the panel.

import { missingCopy, modelAt } from './agent-provider';
import type { ChatEvent, ChatItem, ChatProvider, ChatSnapshot, ChatUsage } from './types';

export interface ChatState {
	/** The last event folded in; an event numbered at or below it is one this state already includes. */
	seq: number;
	running: boolean;
	items: ChatItem[];
	usage: ChatUsage;
	/** What the loop is waiting for ("Retrying in 4 s"), or null. */
	status: string | null;
}

export const NO_USAGE: ChatUsage = {
	requests: 0,
	total: { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
	context_tokens: 0
};

export function emptyChat(): ChatState {
	return { seq: 0, running: false, items: [], usage: NO_USAGE, status: null };
}

export function fromSnapshot(s: ChatSnapshot): ChatState {
	return { seq: s.seq, running: s.running, items: s.items, usage: s.usage, status: s.status };
}

/** Whether a snapshot is newer than the state, so adopting it loses nothing. */
export function snapshotIsNewer(state: ChatState, s: ChatSnapshot): boolean {
	return s.seq >= state.seq;
}

/** Fold one event in. An event the state already includes (its snapshot was taken after it) changes nothing. */
export function applyChatEvent(state: ChatState, event: ChatEvent): ChatState {
	if (event.seq <= state.seq) return state;
	const next = { ...state, seq: event.seq };
	switch (event.type) {
		case 'item': {
			const at = state.items.findIndex((i) => i.id === event.item.id);
			next.items = at < 0 ? [...state.items, event.item] : state.items.map((i, k) => (k === at ? event.item : i));
			return next;
		}
		case 'delta':
			next.items = state.items.map((i) => (i.id === event.id && i.kind === 'assistant' ? { ...i, text: i.text + event.text } : i));
			return next;
		case 'remove':
			next.items = state.items.filter((i) => i.id !== event.id);
			return next;
		case 'running':
			next.running = event.running;
			return next;
		case 'status':
			next.status = event.text;
			return next;
		case 'usage':
			next.usage = event.usage;
			return next;
		case 'reset':
			return { ...emptyChat(), seq: event.seq };
	}
}

/** The tool rows that belong after the last thing the user said, newest turn only: what is "in flight" for the
 *  panel's summary line. */
export function activeTools(state: ChatState): ChatItem[] {
	return state.items.filter((i) => i.kind === 'tool' && i.status === 'running');
}

/** A tool row's one-line summary: its title, or its name made readable. */
export function toolLabel(item: Extract<ChatItem, { kind: 'tool' }>): string {
	return item.title ?? item.name.replace(/_/g, ' ');
}

/** How full the conversation is, as a short phrase ("12.4k tokens"), or null before the first answer. */
export function contextLabel(usage: ChatUsage): string | null {
	const n = usage.context_tokens;
	if (n <= 0) return null;
	return `${n >= 1000 ? `${(n / 1000).toFixed(n >= 100_000 ? 0 : 1)}k` : n} tokens`;
}

/** Whether the composer may send: something typed, no run going, and nothing left to fill in for the provider (which is
 *  unknown while its settings are being read). */
export function canSend(text: string, state: ChatState, provider: ChatProvider | null): boolean {
	return text.trim().length > 0 && !state.running && provider !== null && provider.missing === null;
}

/** Things to ask, offered while the conversation is empty. */
export const EXAMPLE_PROMPTS: readonly string[] = ['Cut out the silences', 'Find the best 30 seconds', 'Caption the cut'];

/** The panel's status line while the chat half is showing. It says nothing about an external agent: the endpoint's "last
 *  call" is stamped by the assistant's own tool calls too. */
export function chatLine(o: { provider: ChatProvider | null; running: boolean; model: string; status: string | null }): {
	text: string;
	detail: string | null;
	tone: 'agent' | 'muted';
	working: boolean;
} {
	if (o.running) return { text: 'Assistant working', detail: o.status, tone: 'agent', working: true };
	const { provider } = o;
	if (!provider) return { text: 'Assistant', detail: null, tone: 'muted', working: false };
	if (provider.missing) return { text: missingCopy(provider.missing, provider).status, detail: null, tone: 'muted', working: false };
	return { text: 'Assistant ready', detail: o.model ? modelAt(o.model, provider) : null, tone: 'agent', working: false };
}

/** What a tool row opens to. Kerf's own search (`find_tools`, for a provider without one) reads like the built-in
 *  provider's: the words asked and the names found, not a call's JSON and a paragraph. */
export function toolDetail(item: Extract<ChatItem, { kind: 'tool' }>): { input: string; output: string } {
	const plain = { input: item.input, output: item.output };
	if (item.name !== 'find_tools') return plain;
	let input = item.input;
	try {
		const query = (JSON.parse(item.input) as { query?: unknown }).query;
		if (typeof query === 'string') input = query;
	} catch {
		// Cut short, or not an object: shown as it came.
	}
	const [first, ...rest] = item.output.split('\n');
	const names = rest.flatMap((line) => /^([a-z0-9_]+):/.exec(line)?.[1] ?? []);
	return { input, output: first.startsWith('Found') && names.length ? names.join(', ') : item.output };
}

/** Whether a tool row's input / output has anything to open. */
export function hasDetail(item: Extract<ChatItem, { kind: 'tool' }>): boolean {
	return item.input.length > 0 || item.output.length > 0 || item.images > 0;
}

/** What a tool's pictures are, said under its output: they went to the model, not to the page. */
export function picturesNote(n: number): string | null {
	return n <= 0 ? null : `${n} ${n === 1 ? 'picture' : 'pictures'} went to the model`;
}

/** The Quick edits legend for a chip that asks the assistant: where its work ends up (the queued chip's twin, `queuedChipLegend`). */
export function assistantChipLegend(review: boolean): string {
	return review ? 'asks the assistant, whose proposal you review before it lands' : 'asks the assistant, whose edits land as it makes them';
}

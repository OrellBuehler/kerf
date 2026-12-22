// What the page says about the in-app assistant's providers: the choices, where footage goes, what is still to be filled
// in and where, and the list of a server's models. Pure, so the words and the filtering are tested
// (`agent-provider.test.ts`). Which of them is in force is the backend's to say (`ChatSnapshot.provider`).

import type { AgentFormat, AgentProvider, ChatMissing, ChatProvider, ModelChoice } from './types';

export const PROVIDERS: readonly { value: AgentProvider; label: string }[] = [
	{ value: 'anthropic', label: 'Anthropic' },
	{ value: 'openai', label: 'OpenAI' },
	{ value: 'custom', label: 'Custom server' }
];

export const FORMATS: readonly { value: AgentFormat; label: string }[] = [
	{ value: 'chat_completions', label: 'OpenAI Chat Completions' },
	{ value: 'responses', label: 'OpenAI Responses' },
	{ value: 'messages', label: 'Anthropic Messages' }
];

const SENT = 'Messages, project details and the frames the assistant looks at';

/** Where the footage goes, from the backend's word on the server (`host`, `local`). `local` says only where the server
 *  is: a gateway, or a cloud model behind a local server, passes on what it is sent. */
export function destinationLine(p: Pick<ChatProvider, 'host' | 'local'>): string {
	if (!p.host) return 'Nothing is sent until you set the server’s address.';
	return p.local ? `${SENT} are sent to the server on this computer (${p.host}). What it passes on is up to it.` : `${SENT} are sent to ${p.host}.`;
}

/** Said beside the destination while a run still goes elsewhere: a run keeps the server it was sent to. */
export function runningNote(run: Pick<ChatProvider, 'host'>, next: Pick<ChatProvider, 'host'>): string {
	return run.host && run.host !== next.host ? `The run in progress still sends to ${run.host}.` : '';
}

/** What leaves the computer, said where the chat starts. */
export function privacyNote(p: ChatProvider): string {
	if (p.kind === 'custom') return destinationLine(p);
	return `The assistant runs on your own ${p.name} account. Frames and transcripts of your footage are sent to ${p.name} as it looks at them; your API key is stored on this computer and sent only to ${p.name}.`;
}

/** The composer's line while a message can be sent: anything but Anthropic is named by the host requests go to. */
export function composerNote(p: ChatProvider): string {
	const footage = 'Frames and transcripts of your footage';
	if (p.kind === 'anthropic') return `${footage} are sent to ${p.name} while it works.`;
	return `${footage} are sent to ${p.local ? `the server on this computer (${p.host})` : p.host} while it works.`;
}

/** A model, with the server it runs on for anything but Anthropic. */
export function modelAt(model: string, p: ChatProvider): string {
	return p.kind === 'anthropic' || !p.host ? model : `${model} on ${p.host}`;
}

/** The hint of the Agent panel's *Kerf’s assistant* choice. */
export function workWithHint(p: ChatProvider | null): string {
	if (!p) return 'Chat here; Kerf runs the model for you';
	if (p.kind !== 'custom') return `Chat here; Kerf runs the model with your own ${p.name} API key`;
	return `Chat here; Kerf runs the model on ${p.host || 'your own server'}`;
}

export interface MissingCopy {
	/** The panel's status line. */
	status: string;
	/** The empty chat's sentence, and its button. */
	ask: string;
	button: string;
	/** The composer's placeholder, and the words under it that end in the link to the settings. */
	placeholder: string;
	hint: string;
	/** The settings row that answers it (`settings-index.ts`). */
	row: 'assistant-key' | 'assistant-url' | 'assistant-model';
}

/** What the user still has to fill in before a message can be sent, in words that name it and lead to it. */
export function missingCopy(missing: ChatMissing, p: ChatProvider): MissingCopy {
	const then = 'and describe what you want here, or connect an agent you already use.';
	switch (missing) {
		case 'key':
			return {
				status: 'No API key set',
				ask: `Add your ${p.name} API key ${then}`,
				button: 'Add an API key',
				placeholder: 'Add an API key to start',
				hint: `Add your ${p.name} API key to talk to the assistant here, in`,
				row: 'assistant-key'
			};
		case 'url':
			return {
				status: 'No server address',
				ask: `Set the address of your server ${then}`,
				button: 'Set the address',
				placeholder: 'Set an address to start',
				hint: 'Set the address of your server to talk to the assistant here, in',
				row: 'assistant-url'
			};
		case 'model':
			return {
				status: 'No model chosen',
				ask: `Choose a model on ${p.host} ${then}`,
				button: 'Choose a model',
				placeholder: 'Choose a model to start',
				hint: 'Choose a model to talk to the assistant here, in',
				row: 'assistant-model'
			};
	}
}

/** How many models of a list are drawn; the rest are reached by typing. */
export const MODELS_SHOWN = 100;

/** The models that answer to every word of `query` (in the id or the label). With no query the chosen one comes first,
 *  so it is on screen however long the list is. */
export function filterModels(
	models: readonly ModelChoice[],
	query: string,
	chosen: string,
	cap = MODELS_SHOWN
): { shown: ModelChoice[]; matched: number } {
	const words = query.toLowerCase().split(/\s+/).filter(Boolean);
	let found = words.length
		? models.filter((m) => {
				const hay = `${m.id} ${m.label}`.toLowerCase();
				return words.every((w) => hay.includes(w));
			})
		: [...models];
	const at = words.length ? -1 : found.findIndex((m) => m.id === chosen);
	if (at > 0) found = [found[at], ...found.slice(0, at), ...found.slice(at + 1)];
	return { shown: found.slice(0, cap), matched: found.length };
}

/** The quiet line over a server's list of models. */
export function listStatus(o: {
	kind: AgentProvider;
	host: string;
	models: number;
	loading: boolean;
	error: string | null;
	answered: boolean;
}): string {
	const server = o.kind === 'openai' ? 'OpenAI' : o.host || 'the server';
	if (o.loading) return `Asking ${server} for its models…`;
	if (o.error) return o.error;
	if (o.models === 0) return o.answered ? `${server} lists no models. Type the id of one.` : '';
	const count = `${o.models} ${o.models === 1 ? 'model' : 'models'} on ${server}`;
	return o.kind === 'openai' ? `${count}; not every one can chat.` : `${count}.`;
}

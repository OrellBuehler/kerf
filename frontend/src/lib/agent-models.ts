// A provider's list of models as the settings page holds it. The list is asked of a server, so an answer can come after
// the page moved on (another provider, another address, a newer refresh): only the latest ask is shown.

import type { AgentModels, ModelChoice } from './types';

export interface ModelListState {
	models: ModelChoice[];
	error: string | null;
	loading: boolean;
	/** The server has been asked and has answered: only then does an empty list mean it lists nothing. */
	answered: boolean;
}

export const NO_LIST: ModelListState = { models: [], error: null, loading: false, answered: false };

export class ModelList {
	#asked = 0;
	#state = NO_LIST;

	constructor(
		private readonly ask: () => Promise<AgentModels>,
		private readonly show: (state: ModelListState) => void,
		/** Resolves once the settings the server is to be asked with are written. */
		private readonly written: () => Promise<unknown> = () => Promise.resolve()
	) {}

	#set(state: ModelListState) {
		this.#state = state;
		this.show(state);
	}

	/** What was listed, and any answer still on its way, is for something else now. */
	reset() {
		this.#asked++;
		this.#set(NO_LIST);
	}

	/** Ask for the list; what was listed stays on screen until the answer is in. */
	async load() {
		const mine = ++this.#asked;
		this.#set({ ...this.#state, error: null, loading: true });
		let next: ModelListState;
		try {
			await this.written();
			if (mine !== this.#asked) return;
			const answer = await this.ask();
			next = { models: answer.models, error: answer.error ?? null, loading: false, answered: true };
		} catch (e) {
			next = { models: [], error: e instanceof Error ? e.message : String(e), loading: false, answered: true };
		}
		if (mine === this.#asked) this.#set(next);
	}
}

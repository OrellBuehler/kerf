// A provider's API key as it is being entered (Settings › Agent). A custom server's key is for the server the address
// field named when it was typed: an edit of the address takes it away, and it is sent only once that address is saved.
// Its refusal and *Replace* are that server's too, and are not shown for another.

import { AddressField } from './agent-address.svelte';

export const ADDRESS_FIRST = 'Save the server address first.';

export class KeyEntry {
	busy = $state(false);
	#error = $state<string | null>(null);
	#replacing = $state(false);
	#text = $state('');
	/** The spellings of the address it was typed for. */
	#for = $state.raw<string[]>([]);
	#cleared = 0;

	/** `shown` is the address the page names, for a key that belongs to one. */
	constructor(private readonly shown: () => string = () => '') {}

	/** Whether the page still names the server that what is held here is for. */
	#here() {
		return this.#for.includes(this.shown().trim());
	}

	get draft(): string {
		return this.#here() ? this.#text : '';
	}

	get error(): string | null {
		return this.#here() ? this.#error : null;
	}

	/** A key is saved and another is being typed over it. */
	get replacing(): boolean {
		return this.#here() && this.#replacing;
	}

	set replacing(on: boolean) {
		if (on && !this.#here()) this.type('');
		this.#replacing = on;
	}

	type(text: string) {
		if (!this.#here()) this.#replacing = false;
		this.#text = text;
		this.#for = [this.shown().trim()];
		this.#error = null;
	}

	/** Nothing is typed, and a save still waiting does not go. */
	clear() {
		this.#cleared++;
		this.#text = '';
		this.#error = null;
		this.#replacing = false;
	}

	/** The address it was typed for was saved as `to` (a trailing slash dropped, the host in lower case). */
	follow(from: string, to: string) {
		if (this.#for.includes(from)) this.#for = [...this.#for, to];
	}

	/** Send what is typed, after `settle` has saved the address it is for. Resolves to whether it was saved. */
	async save(settle: () => Promise<boolean>, send: (key: string) => Promise<unknown>): Promise<boolean> {
		const key = this.draft.trim();
		if (!key || this.busy) return false;
		this.busy = true;
		this.#error = null;
		const cleared = this.#cleared;
		try {
			const saved = await settle();
			if (cleared !== this.#cleared) return false;
			if (!saved) throw new Error(ADDRESS_FIRST);
			if (this.draft.trim() !== key) return false;
			await send(key);
			this.#text = '';
			this.#replacing = false;
			return true;
		} catch (e) {
			if (cleared === this.#cleared) this.#error = e instanceof Error ? e.message : String(e);
			return false;
		} finally {
			this.busy = false;
		}
	}
}

/** The address and key fields of a server of the user's own, tied together. */
export class CustomServer {
	readonly address: AddressField;
	readonly key: KeyEntry;

	constructor(
		private readonly saved: () => string,
		/** Save an address; resolves to it as saved, rejects with why not. */
		write: (url: string) => Promise<string>,
		/** The user changed the address field. */
		edited: () => void = () => {}
	) {
		this.key = new KeyEntry(() => this.address.value);
		this.address = new AddressField(
			saved,
			async (url) => this.key.follow(url, await write(url)),
			() => {
				this.key.clear();
				edited();
			}
		);
	}

	/** Save the typed key for the address on screen, saving that first. */
	saveKey(send: (key: string, url: string) => Promise<unknown>): Promise<boolean> {
		return this.key.save(
			() => this.address.settle(),
			(key) => send(key, this.saved())
		);
	}
}

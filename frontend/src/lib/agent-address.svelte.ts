// The custom server's address field (Settings › Agent): what is typed until it is saved, why a save was refused, and the
// save on its way. A key, a model or a format is for the server the address names, so none of them is sent before
// `settle` says the field and the saved address agree.

export class AddressField {
	/** What is typed and not saved, or `null` while the field shows the saved address. */
	draft = $state<string | null>(null);
	/** Why the typed address was refused. */
	error = $state<string | null>(null);
	#saving: { url: string; done: Promise<void> } | null = null;

	constructor(
		private readonly saved: () => string,
		/** Save an address; rejects with why not. */
		private readonly write: (url: string) => Promise<unknown>,
		/** The user changed what the field names (typed, or gave it up): what was entered for the old one is not for it. */
		private readonly edited: () => void = () => {}
	) {}

	get value(): string {
		return this.draft ?? this.saved();
	}

	/** The field names another address than the one in force (typed, on its way, or refused). */
	get unsaved(): boolean {
		return this.draft !== null && this.draft.trim() !== this.saved();
	}

	type(text: string) {
		this.draft = text;
		this.error = null;
		this.edited();
	}

	/** Back to the saved address, dropping what was typed. */
	restore() {
		this.#clear();
		this.edited();
	}

	#clear() {
		this.draft = null;
		this.error = null;
	}

	/** Save what is typed, once: a save of the same words already on its way is the same save. */
	save(): Promise<void> {
		const wanted = this.draft?.trim();
		if (wanted === undefined) return this.#saving?.done ?? Promise.resolve();
		if (this.#saving?.url === wanted) return this.#saving.done;
		if (wanted === this.saved() && !this.#saving) {
			this.#clear();
			return Promise.resolve();
		}
		const saving = { url: wanted, done: Promise.resolve() };
		this.#saving = saving;
		saving.done = this.#send(saving);
		return saving.done;
	}

	/** Only the latest save speaks for the field: an earlier one of the same words may answer while it is on its way. */
	async #send(saving: { url: string }) {
		const latest = () => this.#saving === saving && this.draft?.trim() === saving.url;
		try {
			await this.write(saving.url);
			if (latest()) this.#clear();
		} catch (e) {
			if (latest()) this.error = e instanceof Error ? e.message : String(e);
		} finally {
			if (this.#saving === saving) this.#saving = null;
		}
	}

	/** Save what is due and wait for what is on its way; whether the field then shows the address in force. */
	async settle(): Promise<boolean> {
		await this.save();
		while (this.#saving) await this.#saving.done;
		return !this.unsaved;
	}
}

// Writes one at a time, in the order they were asked for. Unlike `single-flight.ts` every one runs and answers its
// caller: the assistant's settings and keys are separate writes, and a key is saved for the address in force when it runs.

export class SerialQueue {
	#tail: Promise<unknown> = Promise.resolve();
	#pending = 0;

	/** Whether any job is running or waiting to. */
	get busy(): boolean {
		return this.#pending > 0;
	}

	run<T>(job: () => Promise<T>): Promise<T> {
		this.#pending++;
		const done = this.#tail.then(job).finally(() => this.#pending--);
		this.#tail = done.catch(() => {});
		return done;
	}

	/** Resolves once everything asked for so far has run. */
	idle(): Promise<unknown> {
		return this.#tail;
	}
}

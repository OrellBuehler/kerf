import { describe, expect, test } from 'bun:test';
import { ModelList, NO_LIST, type ModelListState } from './agent-models';
import { SerialQueue } from './serial-queue';
import type { AgentModels } from './types';

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const answer = (...ids: string[]): AgentModels => ({ models: ids.map((id) => ({ id, label: id })) });

function asked(written?: () => Promise<unknown>) {
	const pending: ((a: AgentModels | Error) => void)[] = [];
	let state: ModelListState = NO_LIST;
	const list = new ModelList(
		() =>
			new Promise<AgentModels>((resolve, reject) => {
				pending.push((a) => (a instanceof Error ? reject(a) : resolve(a)));
			}),
		(next) => (state = next),
		written
	);
	return { list, pending, state: () => state, ids: () => state.models.map((m) => m.id) };
}

describe('the list of a server’s models', () => {
	test('is loading until the answer is in, and only then answered', async () => {
		const { list, pending, state, ids } = asked();
		void list.load();
		expect(state()).toMatchObject({ loading: true, answered: false });
		await tick();
		pending[0](answer('a'));
		await tick();
		expect(state()).toMatchObject({ loading: false, answered: true, error: null });
		expect(ids()).toEqual(['a']);
	});

	test('an answer for an older ask is dropped, whichever comes first', async () => {
		const { list, pending, state, ids } = asked();
		void list.load();
		await tick();
		void list.load();
		await tick();
		pending[1](answer('new'));
		pending[0](answer('old'));
		await tick();
		expect(ids()).toEqual(['new']);
		expect(state().loading).toBe(false);
	});

	test('an answer that arrives after the provider or the address changed is dropped, failures too', async () => {
		const { list, pending, state } = asked();
		void list.load();
		await tick();
		list.reset();
		pending[0](answer('old'));
		await tick();
		expect(state()).toEqual(NO_LIST);
		void list.load();
		await tick();
		list.reset();
		pending[1](new Error('refused'));
		await tick();
		expect(state()).toEqual(NO_LIST);
	});

	test('the server is asked only after what names it is written, and not at all when the page moved on meanwhile', async () => {
		let written = () => {};
		const { list, pending } = asked(() => new Promise<void>((resolve) => (written = resolve)));
		void list.load();
		await tick();
		expect(pending).toHaveLength(0);
		written();
		await tick();
		expect(pending).toHaveLength(1);
		void list.load();
		await tick();
		list.reset();
		written();
		await tick();
		expect(pending).toHaveLength(1);
	});

	test('a failure is its reason, and nothing is listed', async () => {
		const { list, pending, state } = asked();
		void list.load();
		await tick();
		pending[0](new Error('Nothing is listening.'));
		await tick();
		expect(state()).toEqual({ models: [], error: 'Nothing is listening.', loading: false, answered: true });
	});
});

describe('writes one at a time', () => {
	test('in the order asked, each answering its own caller, and a failure does not stop the next', async () => {
		const queue = new SerialQueue();
		const ran: string[] = [];
		let release = () => {};
		const first = queue.run(async () => {
			await new Promise<void>((resolve) => (release = resolve));
			ran.push('first');
			return 1;
		});
		const second = queue.run(async () => {
			ran.push('second');
			throw new Error('no');
		});
		const third = queue.run(async () => {
			ran.push('third');
			return 3;
		});
		expect(queue.busy).toBe(true);
		await tick();
		expect(ran).toEqual([]);
		release();
		expect(await first).toBe(1);
		await expect(second).rejects.toThrow('no');
		expect(await third).toBe(3);
		await queue.idle();
		expect(ran).toEqual(['first', 'second', 'third']);
		expect(queue.busy).toBe(false);
	});
});

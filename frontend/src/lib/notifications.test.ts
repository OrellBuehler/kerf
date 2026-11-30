import { afterAll, describe, expect, mock, test } from 'bun:test';
import './test-runes';

// svelte-sonner cannot load under bun; the wrapper only needs something that records what it was
// asked to show.
const shown: { type: string; message: string; opts?: Record<string, unknown> }[] = [];
const sonner = Object.assign((message: string, opts?: Record<string, unknown>) => shown.push({ type: 'default', message, opts }), {
	success: (message: string, opts?: Record<string, unknown>) => shown.push({ type: 'success', message, opts }),
	error: (message: string, opts?: Record<string, unknown>) => shown.push({ type: 'error', message, opts }),
	warning: (message: string, opts?: Record<string, unknown>) => shown.push({ type: 'warning', message, opts }),
	info: (message: string, opts?: Record<string, unknown>) => shown.push({ type: 'info', message, opts }),
	dismiss: () => {}
});
mock.module('svelte-sonner', () => ({ toast: sonner }));

// The query keeps this the real module: other test files `mock.module('./notifications.svelte')`,
// and a mock outlives its file in bun.
const { notifications, toast, useAgentGlyph } = (await import('./notifications.svelte?actual' as string)) as typeof import('./notifications.svelte');

describe('the notification log keeps the reason', () => {
	test('a toast’s description is recorded with its line', () => {
		notifications.clear();
		toast.error("Couldn't save the theme", { description: 'permission denied (os error 13)' });
		expect(notifications.items[0]).toMatchObject({
			kind: 'error',
			text: "Couldn't save the theme",
			description: 'permission denied (os error 13)',
			read: false
		});
		expect(shown.at(-1)).toMatchObject({ type: 'error', message: "Couldn't save the theme" });
	});

	test('a toast with no description records none', () => {
		notifications.clear();
		toast.success('Saved my-cut.kerf');
		expect('description' in notifications.items[0]).toBe(false);
	});

	test('a description that is not text is not kept, and does not break the toast', () => {
		notifications.clear();
		toast.info('Kerf 0.99.0', { description: (() => {}) as never });
		expect(notifications.items[0].description).toBeUndefined();
		expect(shown.at(-1)).toMatchObject({ type: 'info' });
	});

	test('every kind is recorded under its own name, newest first', () => {
		notifications.clear();
		toast('a');
		toast.success('b');
		toast.error('c');
		toast.warning('d');
		toast.info('e');
		expect(notifications.items.map((i) => i.kind)).toEqual(['info', 'warning', 'error', 'success', 'note']);
	});

	test('what the agent did is its own kind: a toast with the agent’s class and the glyph the toaster handed over', () => {
		notifications.clear();
		const glyph = (() => {}) as never;
		toast.agent('The agent proposed 3 changes', { id: 'proposal-arrived' });
		expect(notifications.items[0]).toMatchObject({ kind: 'agent', text: 'The agent proposed 3 changes' });
		expect(shown.at(-1)).toMatchObject({ type: 'default', opts: { class: 'k-agent-toast', id: 'proposal-arrived' } });
		expect(shown.at(-1)!.opts!.icon).toBeUndefined();
		useAgentGlyph(glyph);
		toast.agent('Ripple mode turned on by the agent');
		expect(shown.at(-1)!.opts!.icon).toBe(glyph);
		expect(notifications.unreadProblem).toBe(false);
	});

	test('only a failure that is unread makes the badge shout', () => {
		notifications.clear();
		toast.success('fine');
		expect(notifications.unreadProblem).toBe(false);
		toast.warning('hm');
		expect(notifications.unreadProblem).toBe(true);
		notifications.markAllRead();
		expect(notifications.unreadProblem).toBe(false);
	});

	test('errors and warnings linger on screen longer than the default', () => {
		toast.error('slow');
		expect((shown.at(-1)!.opts as { duration: number }).duration).toBeGreaterThan(8_000);
		toast.success('quick');
		expect(shown.at(-1)!.opts?.duration).toBeUndefined();
	});
});

describe('a notice about a file keeps where it is', () => {
	test('the path is recorded with the line, as data, and is not handed to the toast', () => {
		notifications.clear();
		toast.success('Exported cut.mp4', { reveal: '/home/me/Videos/cut.mp4', duration: 10_000 });
		expect(notifications.items[0]).toMatchObject({ kind: 'success', text: 'Exported cut.mp4', reveal: '/home/me/Videos/cut.mp4' });
		const sent = shown.at(-1)!;
		expect(sent.opts).toEqual({ duration: 10_000 });
	});

	test('a notice with no path records none, and an empty one is none', () => {
		notifications.clear();
		toast.success('Saved my-cut.kerf');
		toast.success('Saved other.kerf', { reveal: '' });
		expect('reveal' in notifications.items[0]).toBe(false);
		expect('reveal' in notifications.items[1]).toBe(false);
	});

	test('an action is still not kept: only the path is', () => {
		notifications.clear();
		toast.success('Exported cut.mp4', { reveal: '/v/cut.mp4', action: { label: 'Show in folder', onClick: () => {} } });
		expect('action' in notifications.items[0]).toBe(false);
		expect(shown.at(-1)!.opts).toHaveProperty('action');
	});
});

describe('the long part of a reason is for the log, not the toast', () => {
	test('`detail` is recorded as the description and is not handed to the toast', () => {
		notifications.clear();
		toast.error('Export failed — FFmpeg exited with status 1', { detail: 'Stream mapping:\n  Error opening output file' });
		expect(notifications.items[0]).toMatchObject({ text: 'Export failed — FFmpeg exited with status 1', description: 'Stream mapping:\n  Error opening output file' });
		expect(shown.at(-1)!.opts).not.toHaveProperty('detail');
		expect(shown.at(-1)!.opts).not.toHaveProperty('description');
	});

	test('a description of its own wins, and an empty detail is none', () => {
		notifications.clear();
		toast.error('x', { description: 'the reason', detail: 'the tail' });
		toast.error('y', { detail: '' });
		expect(notifications.items[1].description).toBe('the reason');
		expect('description' in notifications.items[0]).toBe(false);
	});
});

describe('a toast shown again under its own id is one log entry', () => {
	// The log is a singleton: leave it as the next test finds it.
	afterAll(() => notifications.clear());

	test('updated in place, it rewrites its entry instead of adding one', () => {
		notifications.clear();
		toast('Undid: Split clip', { id: 'undo' });
		toast('Undid 2 edits, back to before Import', { id: 'undo' });
		toast('Undid 3 edits, back to before Add title', { id: 'undo' });
		expect(notifications.items.map((i) => i.text)).toEqual(['Undid 3 edits, back to before Add title']);
		expect(shown.at(-1)).toMatchObject({ message: 'Undid 3 edits, back to before Add title' });
	});

	test('a notice written since is not reordered: the toast starts a new entry after it', () => {
		notifications.clear();
		toast('Undid: Split clip', { id: 'undo' });
		toast.error("Couldn't save");
		toast('Undid: Trim', { id: 'undo' });
		expect(notifications.items.map((i) => i.text)).toEqual(['Undid: Trim', "Couldn't save", 'Undid: Split clip']);
	});

	test('a toast with no id is always its own entry, and its description comes and goes with the update', () => {
		notifications.clear();
		toast('Copied');
		toast('Copied');
		expect(notifications.items.length).toBe(2);
		notifications.clear();
		toast('Waiting', { id: 'sync', description: 'queued behind export' });
		toast('Syncing', { id: 'sync' });
		expect(notifications.items).toHaveLength(1);
		expect(notifications.items[0].text).toBe('Syncing');
		expect(notifications.items[0].description).toBeUndefined();
	});
});

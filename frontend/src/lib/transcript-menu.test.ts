import { describe, expect, test } from 'bun:test';
import type { MenuItem } from './context-menu.svelte';
import { transcriptMenu, type TranscriptMenuActions, type TranscriptMenuInput } from './transcript-menu';
import { PREVIEW_READ_ONLY_REASON } from './proposal-ui';

const input = (over: Partial<TranscriptMenuInput> = {}): TranscriptMenuInput => ({
	cutWords: 3,
	cutRefused: null,
	restoreWords: 0,
	restoreRefused: null,
	copyable: true,
	key: (id) => `K:${id}`,
	...over
});
const calls: string[] = [];
const actions: TranscriptMenuActions = {
	cut: () => calls.push('cut'),
	restore: () => calls.push('restore'),
	copy: () => calls.push('copy')
};
type Row = Extract<MenuItem, { action: () => void }>;
const rows = (items: MenuItem[]) => items.filter((i): i is Row => i.type === undefined || i.type === 'item');
const row = (items: MenuItem[], start: string) => rows(items).find((r) => r.label.startsWith(start))!;

describe('the transcript menu', () => {
	test('words on the timeline can be cut, with the registry’s key, and there is nothing to restore', () => {
		const items = transcriptMenu(input(), actions);
		expect(rows(items).map((r) => [r.label, r.shortcut, !!r.disabled])).toEqual([
			['Cut 3 words', 'K:edit.delete', false],
			['Restore', 'K:edit.restoreWords', true],
			['Copy text', 'K:edit.copy', false]
		]);
		expect(row(items, 'Restore').reason).toBe('Nothing selected is cut from the timeline');
	});

	test('cut words can be restored, and say how many', () => {
		const items = transcriptMenu(input({ cutWords: 0, restoreWords: 1 }), actions);
		expect(row(items, 'Cut')).toMatchObject({ disabled: true, reason: 'Everything selected is cut from the timeline already' });
		expect(row(items, 'Restore')).toMatchObject({ label: 'Restore 1 word', disabled: false });
	});

	test('a mixed selection offers both', () => {
		const items = transcriptMenu(input({ cutWords: 2, restoreWords: 4 }), actions);
		expect(rows(items).map((r) => [r.label, !!r.disabled])).toEqual([
			['Cut 2 words', false],
			['Restore 4 words', false],
			['Copy text', false]
		]);
	});

	test('an edit the engine would refuse is off with its reason', () => {
		const items = transcriptMenu(input({ cutRefused: 'V1 is locked', restoreWords: 2, restoreRefused: 'Restore from the first or the last cut word' }), actions);
		expect(row(items, 'Cut')).toMatchObject({ disabled: true, reason: 'V1 is locked' });
		expect(row(items, 'Restore')).toMatchObject({ disabled: true, reason: 'Restore from the first or the last cut word' });
	});

	test('with the agent’s proposal on screen both edits are held and the copy is not', () => {
		const items = transcriptMenu(input({ restoreWords: 2, previewing: true }), actions);
		expect(row(items, 'Cut')).toMatchObject({ disabled: true, reason: PREVIEW_READ_ONLY_REASON });
		expect(row(items, 'Restore')).toMatchObject({ disabled: true, reason: PREVIEW_READ_ONLY_REASON });
		expect(row(items, 'Copy')).toMatchObject({ disabled: false });
	});

	test('nothing to copy says why, and an unbound action shows no key', () => {
		const items = transcriptMenu(input({ copyable: false, key: () => '' }), actions);
		expect(row(items, 'Copy')).toMatchObject({ disabled: true, reason: 'Nothing is selected' });
		expect(rows(items).every((r) => r.shortcut === undefined)).toBe(true);
	});

	test('the rows run what they name', () => {
		calls.length = 0;
		for (const r of rows(transcriptMenu(input({ restoreWords: 1 }), actions))) r.action();
		expect(calls).toEqual(['cut', 'restore', 'copy']);
	});
});

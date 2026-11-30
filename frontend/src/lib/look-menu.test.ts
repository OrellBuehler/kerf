import { describe, expect, test } from 'bun:test';
import type { MenuItem } from './context-menu.svelte';
import { clipMenu, menuHeight, type ClipMenuActions, type ClipMenuInput } from './clip-menu';
import { lookRows, pasteLookOffer, type LookMenuActions, type LookMenuInput } from './look-menu';
import { tidyMenu } from './menu-items';
import { PREVIEW_READ_ONLY_REASON } from './proposal-ui';

const input = (over: Partial<LookMenuInput> = {}): LookMenuInput => ({
	picture: true,
	sound: false,
	audioEffects: 0,
	lookHeld: true,
	chainHeld: false,
	lookTargets: 1,
	lookChanges: true,
	soundTargets: 0,
	chainChanges: false,
	key: (id) => `K:${id}`,
	...over
});
const calls: string[] = [];
const actions: LookMenuActions = {
	copyLook: () => calls.push('copyLook'),
	pasteLook: () => calls.push('pasteLook'),
	copyAudioEffects: () => calls.push('copyAudioEffects'),
	pasteAudioEffects: () => calls.push('pasteAudioEffects')
};
type Row = Extract<MenuItem, { action: () => void }>;
const rowsOf = (items: MenuItem[]) => items.filter((i): i is Row => i.type === undefined || i.type === 'item');
const row = (items: MenuItem[], label: string) => rowsOf(items).find((r) => r.label === label);

describe('the look rows', () => {
	test('a picture offers Copy look and Paste look, with the registry’s keys, and no audio rows', () => {
		const { look, audio } = lookRows(input(), actions);
		expect(rowsOf(look).map((r) => [r.label, r.shortcut, !!r.disabled])).toEqual([
			['Copy look', 'K:edit.copyLook', false],
			['Paste look', 'K:edit.pasteLook', false]
		]);
		expect(audio).toEqual([]);
	});

	test('Paste look says how many clips it goes on, and each reason it is off', () => {
		expect(row(lookRows(input({ lookTargets: 3 }), actions).look, 'Paste look onto 3 clips')).toBeDefined();
		expect(pasteLookOffer(input({ lookHeld: false }))).toEqual({ disabled: true, reason: 'Copy the look of a clip first' });
		expect(pasteLookOffer(input({ lookTargets: 0 }))).toEqual({ disabled: true, reason: 'None of the selected clips has a picture' });
		expect(pasteLookOffer(input({ lookChanges: false }))).toEqual({ disabled: true, reason: 'This clip has this look already' });
		expect(pasteLookOffer(input({ lookTargets: 2, lookChanges: false })).reason).toBe('They have this look already');
	});

	test('a sound in a selection with pictures can paste onto them but has no look to copy', () => {
		const { look } = lookRows(input({ picture: false, sound: true, lookTargets: 1 }), actions);
		expect(row(look, 'Copy look')).toMatchObject({ disabled: true, reason: 'A sound has no look to copy' });
		expect(row(look, 'Paste look')?.disabled).toBe(false);
	});

	test('a sound alone has no look rows, and its own audio pair', () => {
		const { look, audio } = lookRows(input({ picture: false, lookTargets: 0, sound: true, audioEffects: 2, soundTargets: 1, chainHeld: true, chainChanges: true }), actions);
		expect(look).toEqual([]);
		expect(rowsOf(audio).map((r) => [r.label, !!r.disabled])).toEqual([
			['Copy audio effects', false],
			['Paste audio effects', false]
		]);
	});

	test('the audio rows say why they are off', () => {
		const off = (over: Partial<LookMenuInput>) => {
			const { audio } = lookRows(input({ sound: true, soundTargets: 1, ...over }), actions);
			return rowsOf(audio).map((r) => r.reason);
		};
		expect(off({ audioEffects: 0 })).toEqual(['This clip has no audio effects', 'Copy the audio effects of a clip first']);
		expect(off({ audioEffects: 1, chainHeld: true, chainChanges: false })).toEqual([undefined, 'This clip has these effects already']);
		expect(off({ audioEffects: 1, chainHeld: true, chainChanges: false, soundTargets: 2 })[1]).toBe('They have these effects already');
		const detached = lookRows(input({ sound: false, soundTargets: 1, chainHeld: true, chainChanges: true }), actions).audio;
		expect(row(detached, 'Copy audio effects')?.reason).toBe('This clip plays no sound of its own');
		expect(row(lookRows(input({ sound: true, soundTargets: 4, chainHeld: true, chainChanges: true }), actions).audio, 'Paste audio effects onto 4 clips')).toBeDefined();
	});

	test('each row runs its own action', () => {
		calls.length = 0;
		const { look, audio } = lookRows(input({ sound: true, audioEffects: 1, soundTargets: 1, chainHeld: true, chainChanges: true }), actions);
		for (const r of [...rowsOf(look), ...rowsOf(audio)]) r.action();
		expect(calls).toEqual(['copyLook', 'pasteLook', 'copyAudioEffects', 'pasteAudioEffects']);
	});
});

describe('in the clip menu', () => {
	const plan = (label: string) => ({ ids: ['c1'], label, show: true, reason: null });
	const menuInput = (over: Partial<ClipMenuInput> = {}): ClipMenuInput => ({
		count: 1,
		kind: 'video',
		trackName: 'V1',
		locked: false,
		playheadIn: true,
		cutAll: { ok: true },
		enabled: true,
		dupWhy: null,
		linked: true,
		detach: plan('Detach audio'),
		reattach: { ...plan('Reattach audio'), show: false },
		link: plan('Link clips'),
		unlink: plan('Unlink clips'),
		sync: { show: true, reason: 'Select exactly two clips' },
		fit: { show: true, reason: null },
		stems: { show: true, reason: null },
		compose: { show: true, reason: null },
		keyframes: { copy: { disabled: false }, paste: { disabled: false } },
		fadeIn: false,
		fadeOut: false,
		previewing: false,
		key: () => '',
		analysis: [{ type: 'info', label: 'Analyzed', value: '5/5' }],
		look: lookRows(input({ sound: true, audioEffects: 1, soundTargets: 1, chainHeld: true, chainChanges: true }), actions),
		...over
	});
	const none = new Proxy({} as ClipMenuActions, { get: () => () => {} });

	test('the look is a group after Keyframes, the audio pair the end of the Audio group', () => {
		const menu = tidyMenu(clipMenu(menuInput(), none));
		const top = menu.filter((i) => i.type === 'submenu').map((i) => i.label);
		expect(top.indexOf('Look')).toBe(top.indexOf('Keyframes') + 1);
		const look = menu.find((i) => i.type === 'submenu' && i.label === 'Look');
		expect(look?.type === 'submenu' && rowsOf(look.items).map((r) => r.label)).toEqual(['Copy look', 'Paste look']);
		const audio = menu.find((i) => i.type === 'submenu' && i.label === 'Audio');
		const labels = audio?.type === 'submenu' ? audio.items.map((i) => (i.type === 'separator' ? '—' : 'label' in i ? i.label : '')) : [];
		expect(labels.slice(-3)).toEqual(['—', 'Copy audio effects', 'Paste audio effects']);
	});

	test('the longest menu still fits a 768 px window', () => {
		expect(menuHeight(tidyMenu(clipMenu(menuInput(), none)))).toBeLessThan(640);
	});

	test('while the proposal is on screen the pastes are off with the reason and the copies, which only read, stay on', () => {
		const look = lookRows(input({ sound: true, audioEffects: 1, soundTargets: 1, chainHeld: true, chainChanges: true, previewing: true }), actions);
		const menu = tidyMenu(clipMenu(menuInput({ previewing: true, look }), none));
		const seen: string[] = [];
		for (const label of ['Look', 'Audio']) {
			const group = menu.find((i) => i.type === 'submenu' && i.label === label);
			for (const r of group?.type === 'submenu' ? rowsOf(group.items) : []) {
				if (/^Paste/.test(r.label)) expect([r.label, r.disabled, r.reason]).toEqual([r.label, true, PREVIEW_READ_ONLY_REASON]);
				else if (/^Copy (look|audio effects)/.test(r.label)) expect([r.label, !!r.disabled]).toEqual([r.label, false]);
				else continue;
				seen.push(r.label);
			}
		}
		expect(seen).toEqual(['Copy look', 'Paste look', 'Copy audio effects', 'Paste audio effects']);
	});
});

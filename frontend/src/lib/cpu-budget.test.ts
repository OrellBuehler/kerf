import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { MIN_CPU_PERCENT, snapPercent, threadsFor } from './cpu-budget';

describe('the CPU limit, as the engine counts it', () => {
	test('threads scale with the budget (threads_scale_with_the_budget)', () => {
		expect(threadsFor(16, 100)).toBe(16);
		expect(threadsFor(16, 75)).toBe(12);
		expect(threadsFor(16, 50)).toBe(8);
		expect(threadsFor(12, 75)).toBe(9);
	});

	test('threads never reach zero or exceed the machine (threads_never_reach_zero_or_exceed_the_machine)', () => {
		expect(threadsFor(4, 10)).toBe(1);
		expect(threadsFor(1, 10)).toBe(1);
		expect(threadsFor(8, 200)).toBe(8);
		expect(threadsFor(0, 100)).toBe(1);
	});

	test('the least share is the engine’s', () => {
		const rust = readFileSync(join(import.meta.dir, '../../../crates/kerf-core/src/engine/cpu.rs'), 'utf8');
		expect(rust).toContain(`pub const MIN_CPU_PERCENT: u8 = ${MIN_CPU_PERCENT};`);
	});
});

describe('a share as the row writes it', () => {
	test('is on the 5 % steps the presets are on, and inside the range', () => {
		expect(snapPercent(33)).toBe(35);
		expect(snapPercent(32)).toBe(30);
		expect(snapPercent(3)).toBe(MIN_CPU_PERCENT);
		expect(snapPercent(140)).toBe(100);
		// The presets, read off the source (the settings module pulls in the whole app): each is a step.
		const settings = readFileSync(join(import.meta.dir, 'settings.svelte.ts'), 'utf8');
		const block = settings.slice(settings.indexOf('export const CPU_PRESETS'), settings.indexOf('] as const;'));
		const presets = [...block.matchAll(/percent: (\d+)/g)].map((m) => Number(m[1]));
		expect(presets).toEqual([25, 75, 100]);
		for (const p of presets) expect(snapPercent(p)).toBe(p);
	});
});

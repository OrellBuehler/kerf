import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

// What the shot search does that only its components can: who keeps focus, what names a row and who runs the cue's
// rules. Read off the source, as `proxy-queue-wiring.test.ts` does; the rules are tested where they live
// (`shot-search`, `shot-cue`).

const read = (path: string) => readFileSync(join(import.meta.dir, path), 'utf8');
const results = read('components/editor/ShotResults.svelte');

describe('the Shots section', () => {
	test('a pointer click gives focus back (a focused button swallows Space), and a key press keeps it', () => {
		expect(results).toContain('if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();');
		const clicks = results.split('onclick=').slice(1);
		expect(clicks).toHaveLength(4);
		for (const handler of clicks) expect(handler.slice(0, 60)).toContain('release(e)');
	});

	test('a row is named by all it shows, not by its tooltip', () => {
		// The tip action's own marker: with it on an element, the action replaces the element's name.
		expect(results).not.toContain('data-tip-named');
	});

	test('the page drops a stale cue and the preview takes a live one', () => {
		expect(read('../routes/+page.svelte')).toContain('$effect(() => ui.dropStaleCue());');
		expect(read('components/editor/AssetPreview.svelte')).toContain('ui.takeCue(id)');
	});
});

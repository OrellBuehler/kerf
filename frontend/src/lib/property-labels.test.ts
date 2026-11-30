import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { PROPERTIES, STRETCH_PROPERTIES } from './channels';
import { PANEL_ORDER, PROPERTY_NAMES, clipProperties, inspectorLabel, rowName } from './property-labels';

const INSPECTOR = readFileSync(join(import.meta.dir, 'components/editor/Inspector.svelte'), 'utf8');

/** The rows the Inspector draws: label -> the quoted words of the `rangeRow(...)` call that follows it (the number it
 *  keys is one of them). */
function inspectorRows(): { label: string; words: Set<string> }[] {
	return INSPECTOR.split('{@render rangeRow(')
		.slice(1)
		.flatMap((chunk) => {
			const label = /^\s*'([^']+)'/.exec(chunk)?.[1];
			if (!label) return [];
			const body = chunk.split(/\n\s*\{@render |\{\/snippet\}|\n\s*<\//)[0];
			return [{ label, words: new Set([...body.matchAll(/'([a-z_]+)'/g)].map((m) => m[1])) }];
		});
}

describe('property labels', () => {
	test('every keyable number has a name', () => {
		expect(Object.keys(PROPERTY_NAMES).sort()).toEqual([...PROPERTIES].sort());
	});

	test('the Inspector calls each number what the table says', () => {
		const rows = inspectorRows();
		expect(rows.length).toBeGreaterThan(15);
		// (The stretch's rows are not in the Inspector yet: the engine and the Keyframes panel key it, the Inspector's rows
		// come with its controls. Take this out when they do.)
		for (const p of PROPERTIES.filter((q) => !STRETCH_PROPERTIES.includes(q))) {
			const want = inspectorLabel(p);
			const row = rows.find((r) => r.label === want && r.words.has(p));
			expect(row, `${p} should be the Inspector's "${want}" row`).toBeDefined();
		}
	});

	test('the panel says the section only where the label alone would not', () => {
		expect(rowName('scale')).toBe('Scale');
		expect(rowName('pos_x')).toBe('Position X');
		expect(rowName('temperature')).toBe('Warmth');
		expect(rowName('volume')).toBe('Volume');
		expect(rowName('mask_width')).toBe('Mask · Width');
		expect(rowName('crop_x')).toBe('Crop · Pan X');
	});

	test('no two rows share a name', () => {
		const names = PROPERTIES.map(rowName);
		expect(new Set(names).size).toBe(names.length);
	});
});

describe('the numbers a clip has', () => {
	test('a picture has the transform, colour, mask and crop numbers, and the volume only with sound of its own', () => {
		const withSound = clipProperties({ picture: true, hasAudio: true, soundDetached: false });
		expect(withSound).toHaveLength(PROPERTIES.length);
		const silent = clipProperties({ picture: true, hasAudio: false, soundDetached: false });
		expect(silent).not.toContain('volume');
		expect(silent).toHaveLength(PROPERTIES.length - 1);
		// the sound of a picture that was detached lives on the audio clip
		expect(clipProperties({ picture: true, hasAudio: true, soundDetached: true })).not.toContain('volume');
	});

	test('a sound clip has the volume and nothing a picture draws', () => {
		expect(clipProperties({ picture: false, hasAudio: true, soundDetached: false })).toEqual(['volume']);
		expect(clipProperties({ picture: false, hasAudio: false, soundDetached: false })).toEqual([]);
	});

	test('is in the Inspector’s order', () => {
		const all = clipProperties({ picture: true, hasAudio: true, soundDetached: false });
		expect(all).toEqual([...PANEL_ORDER]);
		// Every number once, kerf-core's order but for the stretch, which follows the zoom it multiplies.
		expect([...PANEL_ORDER].sort()).toEqual([...PROPERTIES].sort());
		expect(PANEL_ORDER.slice(0, 4)).toEqual(['scale', 'scale_x', 'scale_y', 'pos_x']);
		expect(PANEL_ORDER.filter((p) => !STRETCH_PROPERTIES.includes(p))).toEqual(PROPERTIES.filter((p) => !STRETCH_PROPERTIES.includes(p)));
	});
});

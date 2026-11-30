import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { CURRENT_LINE, downloadingNote, errorView, installNote, releaseDate, updateTitle, versionLine } from './update-copy';

const found = { version: '0.25.0' };

describe('updateTitle', () => {
	test('a failed check is not "up to date"', () => {
		expect(updateTitle('error', null)).toBe("Couldn't check for updates");
		expect(updateTitle('error', null)).not.toMatch(/up to date/);
	});

	test('a failed install still names the update that failed', () => {
		expect(updateTitle('error', found)).toBe('Kerf 0.25.0 is available');
	});

	test('the quiet states', () => {
		expect(updateTitle('current', null)).toBe('Kerf is up to date');
		expect(updateTitle('idle', null)).toBe('Kerf is up to date');
		expect(updateTitle('checking', null)).toBe('Checking for updates');
		expect(updateTitle('available', found)).toBe('Kerf 0.25.0 is available');
		expect(updateTitle('downloading', found)).toBe('Downloading update');
		expect(updateTitle('ready', found)).toBe('Update installed');
	});
});

describe('errorView', () => {
	const raw = 'error sending request for url (https://example.test/latest.json): dns error';

	test('a failed check says what happened, with the raw error under Details', () => {
		const v = errorView('check', raw);
		expect(v.headline).toBe("Couldn't reach the update server. Check your connection and try again.");
		expect(v.details).toBe("Error sending request for url (https://example.test/latest.json): dns error");
	});

	test('any other error is the headline itself, capitalised, with nothing to disclose', () => {
		expect(errorView('install', 'permission denied (os error 13)')).toEqual({
			headline: 'Permission denied (os error 13)',
			details: null
		});
		expect(errorView(null, "Couldn't open https://example.test — no browser")).toEqual({
			headline: "Couldn't open https://example.test — no browser",
			details: null
		});
	});

	test('a message already capitalised, or empty, survives', () => {
		expect(errorView('install', 'Failed to install').headline).toBe('Failed to install');
		expect(errorView('install', '').headline).toBe('');
	});
});

describe('installNote', () => {
	test('the AppImage note is for a failed install on Linux', () => {
		expect(installNote('install', true)).toMatch(/AppImage/);
	});

	test('no other platform is told about the AppImage', () => {
		expect(installNote('install', false)).toBeNull();
	});

	test('a failed check has no install to fall back from', () => {
		expect(installNote('check', true)).toBeNull();
		expect(installNote(null, true)).toBeNull();
	});
});

describe('the version line', () => {
	test('says what is running and what is on offer, with the date as people write it', () => {
		expect(versionLine('0.24.0', { version: '0.25.0', date: '2026-10-01T09:30:00Z' })).toBe('Current 0.24.0 → 0.25.0 · 1 Oct 2026');
		expect(versionLine('0.24.0', { version: '0.25.0', date: '2026-12-25' })).toBe('Current 0.24.0 → 0.25.0 · 25 Dec 2026');
	});

	test('it never says Installed, which reads as though the new version were in', () => {
		expect(versionLine('dev', { version: '0.99.0' })).toBe('Current dev → 0.99.0');
		expect(versionLine('dev', { version: '0.99.0' })).not.toContain('Installed');
	});

	test('with nothing on offer it is just what is running; before the version is known, an ellipsis', () => {
		expect(versionLine('0.24.0', null)).toBe('Current 0.24.0');
		expect(versionLine('', null)).toBe('Current …');
	});

	test('a date that is not one is left out', () => {
		expect(releaseDate('yesterday')).toBeNull();
		expect(releaseDate('2026-13-01')).toBeNull();
		expect(releaseDate(null)).toBeNull();
		expect(versionLine('1', { version: '2', date: 'soon' })).toBe('Current 1 → 2');
	});
});

describe('what the dialog says while it works', () => {
	test('the quiet and the busy lines', () => {
		expect(CURRENT_LINE).toBe("You're on the latest version.");
		expect(downloadingNote(true)).toBe('Kerf may close when the download is done, to install it.');
		for (const windows of [true, false]) expect(downloadingNote(windows) ?? '').not.toMatch(/background/);
	});
	test('"Kerf may close" is said only where the installer really closes it, and nothing repeats the title', () => {
		expect(downloadingNote(false)).toBeNull();
		expect(downloadingNote(true)).not.toMatch(/^Downloading/);
		expect(updateTitle('downloading', found)).toBe('Downloading update');
	});
});

describe('the dialog holds still', () => {
	const dialog = readFileSync(join(import.meta.dir, 'components/editor/UpdateDialog.svelte'), 'utf8');

	test('its body keeps its tallest height while an update is on offer, read unrounded so the floor never grows it', () => {
		expect(dialog).toContain('borderBoxSize');
		expect(dialog).not.toMatch(/\.offsetHeight/);
		expect(dialog).toContain("const bodyMin = $derived(u.update ? `max(${BODY_MIN_PX}px,${floor}px)` : '0');");
		expect(dialog).toContain('min-height:{bodyMin}');
		// The floor rises only while an update is on offer, so a tall failed check leaves nothing behind.
		expect(dialog).toMatch(/if \(!u\.update\) return;\s*const h = entries/);
	});

	test('the warnings are icons, not a typed glyph', () => {
		expect(dialog).not.toContain('⚠');
		expect(dialog).toContain('<Icon n="alert-triangle"');
	});
});

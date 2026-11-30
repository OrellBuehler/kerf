import { describe, expect, test } from 'bun:test';
import {
	PREVIEW_SOURCES,
	PROXY_WAIT_PREFIX,
	fmtBytes,
	isProxyWaitMessage,
	previewSourceNote,
	previewSourceWidth,
	proxyActions,
	proxyBadge,
	previewMode,
	proxyFallback,
	proxyNoWait,
	proxyFacts
} from './proxy-info';
import type { Asset, ProxyStatus, Timeline } from './types';

const st = (state: ProxyStatus['state'], extra: Partial<ProxyStatus> = {}): ProxyStatus => ({ asset_id: 'a', state, ...extra });

describe('the badge on a bin row', () => {
	test('building says how far, with the time left once there is a guess', () => {
		const b = proxyBadge(st('building', { fraction: 0.426, eta_secs: 83 }))!;
		expect(b.text).toBe('proxy 43%');
		// Working for the person, not for the agent: cyan is the agent's, amber Kerf's own.
		expect(b.tone).toBe('kerf');
		expect(b.title).toContain('43%');
		expect(b.title).toContain('about 1 min left');
		// the sentence under it says what a proxy is, that nothing waits for it and what plays meanwhile
		expect(b.detail).toContain('light copy of the video');
		expect(b.detail).toContain('Editing never waits');
		expect(b.detail).toContain('play the original');
		// No guess yet: no time claimed.
		expect(proxyBadge(st('building', { fraction: 0 }))!.title).not.toContain('left');
	});

	test('ready, queued, failed and off each have their own', () => {
		expect(proxyBadge(st('ready', { width: 1280, bytes: 38_400_000 }))).toMatchObject({ text: 'proxy ready', tone: 'success' });
		expect(proxyBadge(st('ready', { width: 1280, bytes: 38_400_000 }))!.title).toContain('1280 px · 36.6 MB');
		expect(proxyBadge(st('queued'))).toMatchObject({ text: 'proxy queued', tone: 'neutral' });
		const failed = proxyBadge(st('failed', { reason: 'could not generate preview proxy: Invalid data' }))!;
		expect(failed).toMatchObject({ text: 'proxy failed', tone: 'danger' });
		expect(failed.title).toContain('Invalid data');
		// a failure says what failed (the title), what happens meanwhile and what to do (the detail)
		expect(failed.title).toMatch(/^Couldn’t build the preview proxy/);
		expect(failed.detail).toContain('press Try again');
		expect(proxyBadge(st('off', { reason: 'previews are set to always use the original' }))!.title).toContain('always use the original');
		expect(proxyBadge(st('missing'))!.text).toBe('proxy not built');
	});

	test('a still or an audio file, and an asset with no status yet, wear nothing', () => {
		expect(proxyBadge(st('not_needed', { reason: 'a still image decodes in one step' }))).toBeNull();
		expect(proxyBadge(undefined)).toBeNull();
	});
});

describe('the words follow Settings › Preview', () => {
	test('the source in force: proxies off means the original', () => {
		expect(previewMode('auto', 1280)).toBe('auto');
		expect(previewMode('proxy_only', 1280)).toBe('proxy_only');
		expect(previewMode('proxy_only', 0)).toBe('original');
	});

	test('"previews play the original" is said only where it is true', () => {
		expect(proxyNoWait('auto')).toContain('Previews play the original');
		expect(proxyNoWait('original')).toContain('Previews play the original');
		expect(proxyNoWait('proxy_only')).not.toContain('play the original');
		expect(proxyNoWait('proxy_only')).toContain('preview waits for it');
		expect(proxyNoWait('proxy_only')).toContain('Editing does not');
		expect(proxyFallback('proxy_only')).not.toContain('original');
		expect(proxyFallback('auto')).toBe('Previews play the original instead.');
	});

	test('the bin badge’s detail agrees, for a building, queued, failed, missing and off proxy', () => {
		for (const state of ['building', 'queued', 'failed', 'missing', 'off'] as const) {
			const auto = proxyBadge(st(state, { fraction: 0.2 }), 'auto')!;
			const only = proxyBadge(st(state, { fraction: 0.2 }), 'proxy_only')!;
			expect(auto.detail, state).toContain('original');
			expect(only.detail, state).toContain('Proxy only');
			expect(only.detail, state).not.toContain('play the original');
		}
		// a ready proxy has nothing to wait for
		expect(proxyBadge(st('ready'), 'proxy_only')!.detail).toBe('Previews play it; export reads the original.');
	});

	test('the failed badge names the button the strip shows', () => {
		expect(proxyBadge(st('failed'))!.detail).toContain('press Try again');
		expect(proxyBadge(st('failed'))!.detail).not.toContain('Retry proxy');
	});

	test('the status bar already says the preview waits, under Proxy only', () => {
		const note = previewSourceNote(
			{ tracks: [{ kind: 'video', clips: [{ asset_id: 'g', source_in: 0, source_out: 10, timeline_start: 0 }] }] } as unknown as Timeline,
			[{ id: 'g', path: '/g.mp4', name: 'g.mp4', duration: 60, imported_at: '', streams: [{ index: 0, kind: 'video', codec: 'h264', width: 1920, height: 1080, fps: 30 }] } as Asset],
			{ g: st('building', { fraction: 0.4 }) },
			'proxy_only',
			1280,
			1
		)!;
		expect(note.text).toBe('preview waiting for proxy (40%)');
		expect(note.title).not.toContain('decoded from the original');
	});
});

describe('the context menu', () => {
	test('facts: progress, size on disk, and the reason for a failure', () => {
		expect(proxyFacts(st('building', { fraction: 0.5, eta_secs: 30 }))).toEqual([{ label: 'Proxy', value: 'building 50% · about 30 s left' }]);
		expect(proxyFacts(st('ready', { width: 720, bytes: 2 * 1024 * 1024 }))).toEqual([{ label: 'Proxy', value: 'ready · 720 px · 2.0 MB' }]);
		const failed = proxyFacts(st('failed', { reason: 'x'.repeat(200) }));
		expect(failed.map((f) => f.label)).toEqual(['Proxy', 'Reason']);
		expect(failed[1].value.length).toBeLessThanOrEqual(56);
		expect(failed[1].title).toHaveLength(200);
		expect(proxyFacts(undefined)).toEqual([]);
	});

	test('rebuild and delete say what they will do, and why not', () => {
		expect(proxyActions(st('ready', { bytes: 10 })).rebuild.label).toBe('Rebuild proxy');
		expect(proxyActions(st('ready', { bytes: 10 })).remove).toMatchObject({ label: 'Delete proxy', disabled: false });
		expect(proxyActions(st('building')).rebuild.label).toBe('Restart proxy');
		expect(proxyActions(st('building')).remove).toMatchObject({ label: 'Cancel proxy', disabled: false });
		expect(proxyActions(st('missing')).rebuild.label).toBe('Build proxy');
		expect(proxyActions(st('missing')).remove).toMatchObject({ disabled: true, reason: 'there is no proxy to delete' });
		expect(proxyActions(st('failed')).remove.disabled).toBe(false);
		expect(proxyActions(st('failed')).rebuild.label).toBe('Retry proxy');
		expect(proxyActions(st('not_needed')).rebuild).toMatchObject({ disabled: true, reason: 'this file needs no proxy' });
	});

	test('sizes read as bytes', () => {
		expect(fmtBytes(500)).toBe('1 KB');
		expect(fmtBytes(3 * 1024 * 1024)).toBe('3.0 MB');
		expect(fmtBytes(1.5 * 1024 ** 3)).toBe('1.50 GB');
	});
});

describe('the status bar line: which file is this frame from', () => {
	const video = (id: string, name: string): Asset => ({
		id,
		path: `/m/${name}`,
		name,
		duration: 60,
		imported_at: '',
		streams: [{ index: 0, kind: 'video', codec: 'hevc', width: 5312, height: 2988, fps: 30 }]
	});
	const gopro = video('g', 'GOPR0042.MP4');
	const still: Asset = { ...video('s', 'title.png'), streams: [{ index: 0, kind: 'video', codec: 'png', width: 10, height: 10, image: true }] };
	const timeline = {
		tracks: [
			{ kind: 'video', clips: [{ asset_id: 'g', source_in: 0, source_out: 10, timeline_start: 0 }] },
			{ kind: 'audio', clips: [{ asset_id: 'g', source_in: 0, source_out: 10, timeline_start: 20 }] }
		]
	} as unknown as Timeline;
	const note = (statuses: Record<string, ProxyStatus>, source: 'auto' | 'original' | 'proxy_only', size: 0 | 720 | 1080 | 1280, t = 5) =>
		previewSourceNote(timeline, [gopro, still], statuses, source, size, t);

	test('a ready proxy is named with its width', () => {
		const n = note({ g: st('ready', { width: 1280 }) }, 'auto', 1280)!;
		expect(n.text).toBe('preview from proxy (1280 px)');
		expect(n.tone).toBe('proxy');
	});

	test('a note about a proxy that is building or waiting is a way into the queue; no other is', () => {
		expect(note({ g: st('building', { fraction: 0.42 }) }, 'auto', 1280)!.queue).toBe(true);
		expect(note({ g: st('queued') }, 'auto', 1280)!.queue).toBe(true);
		expect(note({ g: st('queued') }, 'proxy_only', 1280)!.queue).toBe(true);
		for (const state of ['failed', 'missing', 'off'] as const) expect(note({ g: st(state) }, 'auto', 1280)!.queue, state).toBe(false);
		expect(note({ g: st('ready', { width: 1280 }) }, 'auto', 1280)!.queue).toBe(false);
		expect(note({ g: st('queued') }, 'original', 1280)!.queue).toBe(false);
	});

	test('until it is ready the original is decoded, and the line says how far the proxy is', () => {
		expect(note({ g: st('building', { fraction: 0.42 }) }, 'auto', 1280)!.text).toBe('preview from original (proxy 42%)');
		expect(note({ g: st('queued') }, 'auto', 1280)!.text).toBe('preview from original (proxy queued)');
		const failed = note({ g: st('failed', { reason: 'broken' }) }, 'auto', 1280)!;
		expect(failed.text).toBe('preview from original (proxy failed)');
		expect(failed.tone).toBe('failed');
		expect(failed.title).toContain('GOPR0042.MP4');
		expect(failed.title).toContain('broken');
		expect(failed.title).toContain('press Try again');
		expect(note({ g: st('missing') }, 'auto', 1280)!.text).toBe('preview from original (proxy not built)');
	});

	test('the settings override: always original, proxies off, proxy only', () => {
		expect(note({ g: st('ready', { width: 1280 }) }, 'original', 1280)!.text).toBe('preview from original (full resolution)');
		expect(note({ g: st('off') }, 'auto', 0)!.text).toBe('preview from original (proxies off)');
		const waiting = note({ g: st('building', { fraction: 0.42 }) }, 'proxy_only', 1280)!;
		expect(waiting.text).toBe('preview waiting for proxy (42%)');
		expect(waiting.tone).toBe('waiting');
		// Ready under proxy-only is just the proxy.
		expect(note({ g: st('ready', { width: 1280 }) }, 'proxy_only', 1280)!.tone).toBe('proxy');
	});

	test('nothing to say over a gap, an audio clip or a still', () => {
		expect(note({ g: st('ready') }, 'auto', 1280, 15)).toBeNull();
		expect(note({ g: st('ready') }, 'auto', 1280, 25)).toBeNull();
		const onlyStill = { tracks: [{ kind: 'video', clips: [{ asset_id: 's', source_in: 0, source_out: 5, timeline_start: 0 }] }] } as unknown as Timeline;
		expect(previewSourceNote(onlyStill, [still], {}, 'auto', 1280, 1)).toBeNull();
	});
});

describe('the widest picture the preview reads', () => {
	const mk = (id: string, width: number | undefined): Asset => ({
		id,
		path: `/m/${id}`,
		name: id,
		duration: 60,
		imported_at: '',
		streams: [{ index: 0, kind: 'video', codec: 'hevc', width, height: 2988, fps: 30 }]
	});
	const big = mk('g', 5312);
	const small = mk('h', 1920);
	const tl = (...ids: string[]) =>
		({
			tracks: ids.map((id) => ({ kind: 'video', clips: [{ asset_id: id, source_in: 0, source_out: 10, timeline_start: 0 }] }))
		}) as unknown as Timeline;
	const width = (ids: string[], assets: Asset[], statuses: Record<string, ProxyStatus>, source: 'auto' | 'original' | 'proxy_only', size: 0 | 720 | 1080 | 1280 = 1280) =>
		previewSourceWidth(tl(...ids), assets, statuses, source, size, 5);

	test('a ready proxy is what is decoded, so its width is all there is to see', () => {
		expect(width(['g'], [big], { g: st('ready', { width: 1280 }) }, 'auto')).toBe(1280);
		expect(width(['g'], [big], { g: st('ready', { width: 1280 }) }, 'proxy_only')).toBe(1280);
	});

	test('until it is ready, with the original forced, or with proxies off, the original is read', () => {
		expect(width(['g'], [big], { g: st('building', { fraction: 0.4 }) }, 'auto')).toBe(5312);
		expect(width(['g'], [big], { g: st('ready', { width: 1280 }) }, 'original')).toBe(5312);
		expect(width(['g'], [big], { g: st('ready', { width: 1280 }) }, 'auto', 0)).toBe(5312);
		expect(width(['g'], [big], {}, 'auto')).toBe(5312);
	});

	test('with several clips under the playhead it is the widest of them', () => {
		const s = { g: st('ready', { width: 1280 }), h: st('missing') };
		expect(width(['g', 'h'], [big, small], s, 'auto')).toBe(1920);
	});

	test('nothing is known for a gap, an audio clip or a source with no stated width', () => {
		expect(previewSourceWidth(tl('g'), [big], {}, 'auto', 1280, 99)).toBeNull();
		expect(width(['x'], [mk('x', undefined)], {}, 'auto')).toBeNull();
		expect(width(['g', 'x'], [big, mk('x', undefined)], {}, 'auto')).toBeNull();
		const sound: Asset = { ...big, id: 'a', streams: [{ index: 0, kind: 'audio', codec: 'aac' }] };
		expect(width(['a'], [sound], {}, 'auto')).toBeNull();
	});
});

describe('the proxy-only refusal', () => {
	test('is recognized by the prefix the backend writes, as an Error or a string, and nothing else is', () => {
		const said = `${PROXY_WAIT_PREFIX} of GOPR0042.MP4 and 2 more — building it (42%)`;
		expect(isProxyWaitMessage(new Error(said))).toBe(true);
		expect(isProxyWaitMessage(said)).toBe(true);
		expect(isProxyWaitMessage(new Error('the GPU path panicked'))).toBe(false);
		expect(isProxyWaitMessage('Playback preview failed: ffmpeg died')).toBe(false);
		expect(isProxyWaitMessage(null)).toBe(false);
		expect(isProxyWaitMessage(undefined)).toBe(false);
	});

	test('the source hint says what Proxy only really governs', () => {
		const hint = PREVIEW_SOURCES.find((p) => p.source === 'proxy_only')!.hint;
		expect(hint).toMatch(/Preview panel and playback/);
		expect(hint).toMatch(/Thumbnails|thumbnails/);
		expect(hint).toMatch(/zoom/);
		// It is the Preview & playback row's words when it is chosen: two lines, as every row's are (`settings-index.test.ts`).
		for (const p of PREVIEW_SOURCES) expect(p.hint.length, p.source).toBeLessThanOrEqual(190);
	});
});

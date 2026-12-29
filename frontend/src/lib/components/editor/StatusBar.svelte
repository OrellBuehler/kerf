<script lang="ts">
	import { fromAction } from 'svelte/attachments';
	import Icon from './Icon.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { editor } from '#lib/state.svelte';
	import { gpuPreview } from '#lib/gpu-preview.svelte';
	import { settings } from '#lib/settings.svelte';
	import { mediaStatus } from '#lib/media-status.svelte';
	import { previewSourceNote } from '#lib/proxy-info';
	import { OPEN_QUEUE_HINT } from '#lib/proxy-queue';
	import { workspace } from '#lib/workspace.svelte';
	import { popout } from '#lib/popout.svelte';
	import { detachedNote } from '#lib/popouts';
	import { inTauri, revealLogs } from '#lib/api';
	import { toast } from '#lib/notifications.svelte';
	import { tip } from '#lib/tip';
	import { timeDisplay } from '#lib/time-display.svelte';
	import { assetLine, projectFrame, projectLine } from '#lib/status-facts';
	import { jobLine } from '#lib/job-line';
	import { ANALYSIS_WHAT, NO_WAIT, analysisStatusLine } from '#lib/analysis-steps';
	import { statusText as exportStatusText } from '#lib/export-progress';

	const showLogs = inTauri();

	/** The project: the rate and frame the cut plays and exports at. */
	const project = $derived(projectLine(editor.fps, projectFrame(editor.liveTimeline, editor.assets)));

	/** The library asset that is selected, named — its own rate and size are not the project's. */
	const picked = $derived.by(() => {
		const a = editor.selectedAsset;
		const line = a ? assetLine(a) : null;
		return a && line ? { name: a.name, line } : null;
	});

	const clipCount = $derived(
		editor.timeline.tracks.reduce((n, t) => n + t.clips.length, 0)
	);

	/** A job the user started on purpose and may stop: framing the shots, a cover frame, a model download, an import. */
	const job = $derived(
		jobLine({
			smartCrop: editor.smartCropping ? { fraction: editor.smartCropProgress, stopping: editor.stoppingSmartCrop } : null,
			cover: editor.coverRun ? { stopping: editor.coverRun.cancelling } : null,
			model: ui.downloadingModel ? { name: ui.downloadingModel, fraction: ui.modelFraction, stopping: ui.cancellingModel } : null,
			importing: editor.importing ? { fraction: editor.importProgress, stopping: editor.stoppingImport } : null
		})
	);
	function stopJob() {
		if (!job) return;
		if (job.id === 'smart-crop') void editor.stopSmartCrop();
		else if (job.id === 'cover') void editor.stopCover();
		else if (job.id === 'model') void ui.stopModelDownload();
		else void editor.stopImport();
	}

	/** Which file the frame under the playhead comes from — the proxy or the original, and why. */
	const sourceNote = $derived(
		previewSourceNote(
			editor.timeline,
			editor.assets,
			mediaStatus.proxies,
			settings.previewSource,
			settings.proxySize,
			ui.time
		)
	);

	const noteColor = $derived(
		sourceNote?.tone === 'proxy'
			? 'var(--kerf-300)'
			: sourceNote?.tone === 'waiting'
				? 'var(--orange-400)'
				: sourceNote?.tone === 'failed'
					? 'var(--red-400)'
					: 'var(--text-muted)'
	);

	/** The analysis run — the page's own, or one an agent started — with its file named: the Preview's own chip names the clip under the playhead, which is often another. */
	const run = $derived(ui.activeRun);
	const analysisLine = $derived(
		run
			? analysisStatusLine({
					name: editor.assets.find((a) => a.id === run.id)?.name,
					label: run.own ? run.label : `${run.label} · started by an agent`,
					queued: run.queued
				})
			: ''
	);

	/** The panels in windows of their own: named here, so a panel that left the dock is not simply missing from it, with a
	 *  way to raise their windows and one to give them back. */
	const detached = $derived(detachedNote(popout.detached, popout.count));
	function raiseDetached(e: MouseEvent) {
		popout.revealAll();
		if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
	}
	/** Give them back. A pointer click does not leave focus on the button (a focused button swallows Space, the transport's
	 *  key); from the keyboard, focus goes to the tab of the first panel given back once it is in the dock, since the button
	 *  goes with the note. */
	function returnDetached(e: MouseEvent) {
		const ids = [...popout.detached];
		const [only, ...rest] = ids;
		const button = e.currentTarget as HTMLElement | null;
		if (e.detail > 0) button?.blur();
		if (only && rest.length === 0) popout.dockBack(only);
		else popout.dockAll();
		if (e.detail === 0 && only) void popout.focusWhenBack(only, button);
	}

	/** A note about a proxy that is building or waiting is a way into the queue of them. */
	function openQueue(e: MouseEvent) {
		workspace.show('proxyQueue');
		// A pointer click does not leave focus on the note: a focused button swallows Space, the transport's key.
		if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
	}
</script>

<div
	style="height:var(--statusbar-h);min-height:calc(24px + var(--line-width));flex:none;display:flex;align-items:center;gap:12px;padding:0 12px;white-space:nowrap;overflow:hidden;background:var(--surface-app);border-top:var(--line-width) solid var(--border-default);font-variant-numeric:tabular-nums"
>
	<span
		data-status-project
		{@attach fromAction(tip, () => ({ text: 'The project: the frame rate and size the cut plays and exports at', detail: 'Project frame, else the first picture on the cut.' }))}
		style="font-size:var(--text-xs);color:var(--text-muted)">{project}</span
	>
	<span {@attach fromAction(tip, () => 'Length of the cut')} style="font-size:var(--text-xs);color:var(--text-muted)">Cut {timeDisplay.fmt(editor.duration)}</span>
	{#if picked}
		<span style="width:1px;height:12px;background:var(--border-default)"></span>
		<span
			data-status-selected
			{@attach fromAction(tip, () => ({ text: `Selected in the library: ${picked.name}`, detail: 'Its own frame rate, size and codec — not the project’s.' }))}
			style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:var(--text-xs);color:var(--text-muted)"
			>Selected {picked.name} · {picked.line}</span
		>
	{/if}
	<div style="flex:1"></div>
	{#if detached}
		<!-- Where the panels that left the dock went: a press raises their windows, Return gives them back. -->
		<button
			type="button"
			data-testid="detached-note"
			{@attach fromAction(tip, () => detached.tip)}
			onclick={raiseDetached}
			style="min-width:0;display:inline-flex;align-items:center;gap:5px;overflow:hidden;white-space:nowrap;font-family:inherit;font-size:var(--text-xs);color:var(--text-secondary);background:none;border:none;border-radius:var(--radius-sm);cursor:pointer;height:24px;padding:0 6px"
		>
			<Icon n="app-window" s={11} />
			<span style="min-width:0;overflow:hidden;text-overflow:ellipsis">{detached.text}</span>
		</button>
		<button
			type="button"
			data-testid="detached-return"
			{@attach fromAction(tip, () => detached.backTip)}
			onclick={returnDetached}
			style="flex:none;background:none;border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);cursor:pointer;color:var(--text-secondary);font-size:var(--text-xs);height:24px;padding:0 8px"
		>
			{detached.back}
		</button>
		<span style="width:1px;height:12px;background:var(--border-default)"></span>
	{/if}
	{#if sourceNote}
		<!-- Which file this frame was decoded from: the preview proxy, or the original and why. While that proxy is building
		     or waiting, the note is a button to the queue it is in. -->
		{#if sourceNote.queue}
			<button
				type="button"
				data-testid="preview-source"
				data-source={sourceNote.tone}
				data-queue
				{@attach fromAction(tip, () => ({ text: sourceNote.title, detail: OPEN_QUEUE_HINT }))}
				onclick={openQueue}
				style="max-width:46%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-family:inherit;font-size:var(--text-xs);color:{noteColor};background:none;border:none;border-radius:var(--radius-sm);cursor:pointer;height:24px;padding:0 6px;text-decoration:underline dotted;text-underline-offset:3px"
			>
				{sourceNote.text}
			</button>
		{:else}
			<span
				data-testid="preview-source"
				data-source={sourceNote.tone}
				{@attach fromAction(tip, () => sourceNote.title)}
				style="max-width:46%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:var(--text-xs);color:{noteColor}"
			>
				{sourceNote.text}
			</span>
		{/if}
		<span style="width:1px;height:12px;background:var(--border-default)"></span>
	{/if}
	{#if settings.gpuPreview && gpuPreview.label}
		<!-- Which renderer made the frame on screen (a dev aid; only with the GPU preview on). -->
		<span
			data-testid="preview-renderer"
			{@attach fromAction(tip, () => gpuPreview.reasons.length ? gpuPreview.reasons.join('\n') : 'Drawn by the GPU compositor')}
			style="max-width:46%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:var(--text-xs);color:{gpuPreview.renderer === 'gpu' ? 'var(--kerf-300)' : 'var(--text-muted)'}"
		>
			{gpuPreview.label}
		</span>
		<span style="width:1px;height:12px;background:var(--border-default)"></span>
	{/if}
	{#if editor.loading}
		<span style="display:inline-flex;align-items:center;gap:6px;font-size:var(--text-xs);color:var(--text-muted)">
			<span class="kerf-spin" style="width:9px;height:9px;border:1.5px solid var(--text-muted);border-top-color:transparent;border-radius:50%"></span>
			Loading project…
		</span>
	{:else if editor.exportRun}
		<!-- A render keeps going after its dialog is closed; this is where it stays
		     visible and stoppable. -->
		<span style="display:inline-flex;align-items:center;gap:6px;font-size:var(--text-xs);color:var(--kerf-300)">
			<span class="kerf-spin" style="width:9px;height:9px;border:1.5px solid var(--kerf-400);border-top-color:transparent;border-radius:50%"></span>
			{exportStatusText(editor.exportRun.progress)}
		</span>
		<button
			type="button"
			disabled={editor.exportRun.cancelling}
			{@attach fromAction(tip, () => editor.exportRun!.progress?.stage === 'measuring'
				? 'Stop reading the finished file back (the export is kept)'
				: 'Stop the export and delete the partial file')}
			onclick={() => void editor.stopExport()}
			style="background:none;border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);cursor:pointer;color:var(--text-secondary);font-size:var(--text-xs);height:24px;padding:0 8px"
		>
			{editor.exportRun.cancelling ? 'Stopping…' : 'Stop'}
		</button>
	{:else if job}
		<span data-testid="job-line" style="display:inline-flex;align-items:center;gap:6px;font-size:var(--text-xs);color:var(--kerf-300)">
			<span class="kerf-spin" style="width:9px;height:9px;border:1.5px solid var(--kerf-400);border-top-color:transparent;border-radius:50%"></span>
			{job.label}
		</span>
		<button
			type="button"
			disabled={job.stopping}
			{@attach fromAction(tip, () => job.tip)}
			onclick={stopJob}
			style="background:none;border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);cursor:pointer;color:var(--text-secondary);font-size:var(--text-xs);height:24px;padding:0 8px"
		>
			{job.stopping ? 'Stopping…' : 'Stop'}
		</button>
	{:else if run}
		<!-- Analysis is a long commitment (a speech model download, then minutes
		     of inference per asset), so say which step it is on, how much is
		     still queued behind it, and offer the way out. -->
		<span
			data-testid="analysis-status"
			{@attach fromAction(tip, () => ({ text: `Analyzing ${analysisLine}`, detail: `${ANALYSIS_WHAT} ${NO_WAIT}` }))}
			style="min-width:0;display:inline-flex;align-items:center;gap:6px;font-size:var(--text-xs);color:var(--kerf-300)"
		>
			<span class="kerf-spin" style="flex:none;width:9px;height:9px;border:1.5px solid var(--kerf-400);border-top-color:transparent;border-radius:50%"></span>
			<span style="min-width:0;overflow:hidden;text-overflow:ellipsis">Analyzing {analysisLine}</span>
		</span>
		{#if run.own}
			<button
				type="button"
				disabled={ui.stoppingAnalysis}
				{@attach fromAction(tip, () => 'Stop analyzing — it gives up between steps, and within about a second during transcription')}
				onclick={() => ui.stopAnalysis()}
				style="background:none;border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);cursor:pointer;color:var(--text-secondary);font-size:var(--text-xs);height:24px;padding:0 8px"
			>
				{ui.stoppingAnalysis ? 'Stopping…' : 'Stop'}
			</button>
		{/if}
	{:else}
		<span style="font-size:var(--text-xs);color:var(--text-muted)">
			{editor.assets.length} asset{editor.assets.length === 1 ? '' : 's'} · {clipCount} clip{clipCount ===
			1
				? ''
				: 's'}
		</span>
	{/if}
	<!-- Where the project lives; the title bar has its name. -->
	<span style="width:1px;height:12px;background:var(--border-default)"></span>
	<span
		{@attach fromAction(tip, () => editor.currentPath ?? 'In-memory project — not yet saved')}
		style="font-size:var(--text-xs);color:var(--text-muted);max-width:min(320px,40vw);min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
		>{editor.currentPath ?? 'local · in-memory'}</span
	>
	{#if showLogs}
		<span style="width:1px;height:12px;background:var(--border-default)"></span>
		<button
			type="button"
			{@attach fromAction(tip, () => 'Show log folder\nAttach kerf.<date>.log when reporting an issue.')}
			onclick={() =>
				revealLogs().catch((e) => toast.error(e instanceof Error ? e.message : String(e)))}
			style="display:inline-flex;align-items:center;gap:5px;background:none;border:none;cursor:pointer;color:var(--text-muted);font-size:var(--text-xs);height:24px;padding:0 6px"
		>
			<Icon n="folder-open" s={11} />
			Logs
		</button>
	{/if}
</div>

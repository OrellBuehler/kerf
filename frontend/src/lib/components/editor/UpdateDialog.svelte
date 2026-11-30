<script lang="ts">
	import Modal from './Modal.svelte';
	import Btn from './Btn.svelte';
	import Icon from './Icon.svelte';
	import ProgressBar from './ProgressBar.svelte';
	import { updater } from '#lib/updater.svelte';
	import { editor } from '#lib/state.svelte';
	import { askUnsaved, confirmAction } from '#lib/api';
	import { ui } from '#lib/editor-ui.svelte';
	import { saveProject } from '#lib/file-actions';
	import { CURRENT_LINE, downloadingNote, errorView, installNote, updateTitle, versionLine } from '#lib/update-copy';
	import { CONFIRM, UPDATE_UNSAVED_NOTE, installPrompt, proceedAfter } from '#lib/confirm-copy';
	import { isLinux, isWindows } from '#lib/keymap';

	const u = updater;

	/** The body's least height while an update is on offer: the tallest of "downloading" and "installed" (with the unsaved
	 *  warning on two lines), so the flow from one to the next does not move the card. Checking, up to date and a failed
	 *  check are not that flow, and keep the body their own height. */
	const BODY_MIN_PX = 140;

	function fmtBytes(n: number): string {
		if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
		return `${(n / 1024 / 1024).toFixed(1)} MB`;
	}

	const downloaded = $derived(u.progress?.downloaded ?? 0);
	const total = $derived(u.progress?.total ?? null);
	const pct = $derived(u.fraction === null ? null : Math.round(u.fraction * 100));

	// Restarting throws away an unsaved project, so say so before offering it.
	const unsaved = $derived(editor.hasUnsavedWork);

	async function restart() {
		if (unsaved && !(await confirmAction(CONFIRM.restart.message, CONFIRM.restart.title, CONFIRM.restart))) return;
		await u.restart();
	}

	/** Installing can take the app down when the download is done (on Windows the installer exits it past
	 *  every close guard), so what that would cost is asked about first, with named buttons. */
	async function install() {
		const prompt = installPrompt(
			{ unsaved, exporting: !!editor.exportRun, analyzing: ui.analyzing, importing: editor.importing },
			windows
		);
		if (prompt?.kind === 'unsaved') {
			if (!(await proceedAfter(await askUnsaved(prompt.copy), saveProject))) return;
		} else if (prompt && !(await confirmAction(prompt.copy.message, prompt.copy.title, prompt.copy))) return;
		await u.install();
	}

	const title = $derived(updateTitle(u.phase, u.update));
	const note = $derived(installNote(u.errorKind, isLinux()));
	const windows = isWindows();
	const failure = $derived(u.error ? errorView(u.errorKind, u.error) : null);
	const busyNote = downloadingNote(windows);

	// The card is centred, so a body that got shorter between "available", "downloading" and "installed" moved the whole
	// dialog under the pointer. While an update is on offer the body keeps the tallest height it has had: it can grow, never
	// shrink. The height is read unrounded (`borderBoxSize`): `offsetHeight` rounds, and a floor half a pixel over the body
	// grew it, which the observer then reported again ("ResizeObserver loop completed…", an error line in the log).
	let body = $state<HTMLDivElement | null>(null);
	let floor = $state(0);
	$effect(() => {
		const el = body;
		if (!el) return;
		const ro = new ResizeObserver((entries) => {
			// Only while an update is on offer: a tall failed check would otherwise leave an empty tall body after Check again.
			if (!u.update) return;
			const h = entries.at(-1)?.borderBoxSize?.[0]?.blockSize ?? el.getBoundingClientRect().height;
			if (h > floor) floor = h;
		});
		ro.observe(el);
		return () => ro.disconnect();
	});
	const bodyMin = $derived(u.update ? `max(${BODY_MIN_PX}px,${floor}px)` : '0');
</script>

<Modal title={title} icon="download" width={460} busy={u.phase === 'downloading'} rescue onClose={() => u.close()}>
	<div
		bind:this={body}
		data-update-body
		style="flex:1;overflow-y:auto;padding:14px 16px;display:flex;flex-direction:column;gap:10px;min-height:{bodyMin}"
	>
		<div style="font-family:var(--font-mono);font-size:12px;color:var(--text-muted)">
			{versionLine(u.version, u.update)}
		</div>

		{#if u.phase === 'current'}
			<div style="font-size:13px;color:var(--text-secondary)">{CURRENT_LINE}</div>
		{:else if u.phase === 'ready'}
			<div style="font-size:13px;color:var(--text-secondary)">
				The new version is installed. Restart Kerf to use it.
			</div>
			{#if unsaved}
				<div
					style="display:flex;align-items:flex-start;gap:6px;font-size:12px;color:var(--orange-400);background:var(--warning-surface);border-radius:var(--radius-sm);padding:8px 10px"
				>
					<span style="flex:none;margin-top:1px"><Icon n="alert-triangle" s={13} /></span>
					<span>{UPDATE_UNSAVED_NOTE}</span>
				</div>
			{/if}
		{:else if u.phase === 'downloading'}
			<div style="display:flex;align-items:center;gap:10px">
				<ProgressBar value={u.fraction} label="Downloading the update" />
				<span
					style="font-family:var(--font-mono);font-size:12px;color:var(--text-muted);min-width:110px;text-align:right"
				>
					{pct !== null ? `${pct}% · ` : ''}{fmtBytes(downloaded)}{total ? ` / ${fmtBytes(total)}` : ''}
				</span>
			</div>
			{#if busyNote}
				<div style="font-size:12px;color:var(--text-secondary)">{busyNote}</div>
			{/if}
		{:else if u.update?.notes}
			<div style="font-size:12px;color:var(--text-secondary);white-space:pre-wrap;max-height:220px;overflow-y:auto;background:var(--surface-inset);border-radius:var(--radius-sm);padding:10px 12px">{u.update.notes.trim()}</div>
		{/if}

		{#if failure}
			<div
				style="font-size:12px;color:var(--red-400);background:color-mix(in srgb,var(--red-600) 14%,transparent);border-radius:var(--radius-sm);padding:8px 10px"
			>
				<span style="display:flex;align-items:flex-start;gap:6px;overflow-wrap:anywhere"
					><span style="flex:none;margin-top:1px"><Icon n="alert-triangle" s={13} /></span><span>{failure.headline}</span></span
				>
				{#if failure.details}
					<details style="margin-top:4px">
						<summary style="cursor:pointer;color:var(--text-muted)">Details</summary>
						<div data-selectable style="margin-top:4px;font-family:var(--font-mono);color:var(--text-secondary);overflow-wrap:anywhere">
							{failure.details}
						</div>
					</details>
				{/if}
				{#if note}
					<div style="color:var(--text-muted);margin-top:4px">{note}</div>
				{/if}
			</div>
		{/if}
	</div>
	{#snippet footer()}
		<!-- As tall while the download runs, with nothing on the right, as with the buttons: the card does not move. -->
		<div style="display:flex;align-items:center;gap:8px;padding:12px 16px;min-height:calc(var(--control-md) + 24px)">
			<Btn variant="ghost" size="sm" icon="external-link" onclick={() => u.openReleasePage()}>Release notes</Btn>
			<div style="flex:1"></div>
			{#if u.phase === 'ready'}
				<Btn variant="ghost" size="md" onclick={() => u.close()}>Later</Btn>
				<Btn variant="primary" size="md" icon="refresh-cw" data-rescue onclick={restart}>Restart now</Btn>
			{:else if u.phase === 'downloading'}
				<!-- Nothing to press: the title says it is downloading, and the body what happens next. -->
			{:else if u.update}
				<Btn variant="ghost" size="md" onclick={() => u.close()}>Later</Btn>
				<Btn variant="primary" size="md" icon="download" data-rescue onclick={install}>
					{u.error ? 'Retry install' : 'Install update'}
				</Btn>
			{:else}
				<Btn
					variant="secondary"
					size="md"
					icon="refresh-cw"
					data-rescue
					disabled={u.phase === 'checking'}
					onclick={() => u.check(false)}
				>
					{u.phase === 'checking' ? 'Checking…' : 'Check again'}
				</Btn>
			{/if}
		</div>
	{/snippet}
</Modal>

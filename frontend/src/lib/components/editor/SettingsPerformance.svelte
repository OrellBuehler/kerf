<script lang="ts">
	import SettingRow from './SettingRow.svelte';
	import SliderRow from './SliderRow.svelte';
	import { settings, CPU_PRESETS } from '#lib/settings.svelte';
	import type { RowSpec } from '#lib/slider-row';
	import { CPU_STEP, snapPercent, threadsFor } from '#lib/cpu-budget';
	import { chip } from '#lib/settings-ui';
	import { tip } from '#lib/tip';

	const cores = $derived(settings.cpuCores);
	const percent = $derived(settings.cpuPercent);

	// While the slider is dragged (or stepped with the keys) the chips, the cores and the words follow it, as the engine will
	// count them (`threadsFor`); the backend's own answer takes over once the write lands.
	let live = $state<number | null>(null);
	const shown = $derived(live ?? percent);
	const threads = $derived(live === null ? settings.cpuThreads : threadsFor(cores, live, settings.cpuMinPercent));
	const preset = $derived(CPU_PRESETS.find((p) => p.percent === shown) ?? null);

	// What the number actually buys, in the terms the complaint arrives in:
	// how much of the machine is left for everything that is not Kerf.
	const spare = $derived(Math.max(0, cores - threads));

	// The kit's slider row, like the other numbers in the app: a field to type in, one write on release, a double-click back to
	// Balanced (the engine's default). Steps of 5 %, from the least the engine allows; a typed entry is snapped to the same
	// steps when it is written (`snapPercent`: 33 is 35), as the presets are on them.
	const BALANCED = CPU_PRESETS.find((p) => p.id === 'balanced')?.percent ?? 75;
	const spec = $derived<RowSpec>({ min: settings.cpuMinPercent, max: 100, step: CPU_STEP, neutral: BALANCED, digits: 0, unit: '%' });
</script>

<SettingRow id="cpu-limit" label="CPU limit" stacked>
	{#snippet hint()}
		Kerf runs one heavy job at a time — an analysis pass, a transcription, a proxy, an export — and this is how much of
		the machine that job may take. Left alone, FFmpeg takes all of it.
	{/snippet}
	{#snippet detail()}
		{#if shown < 100}
			Below 100%, background work also runs at lower scheduling priority, so the window you are looking at always wins a
			core when it wants one.
		{/if}
		A job already running keeps the cores it started with — FFmpeg cannot be told otherwise mid-render. The next one picks
		this up.
	{/snippet}
	<div role="group" aria-label="CPU budgets" style="display:flex;flex-wrap:wrap;gap:6px">
		{#each CPU_PRESETS as p (p.id)}
			<button
				type="button"
				use:tip={p.hint}
				aria-pressed={shown === p.percent}
				onclick={() => settings.setCpuPercent(p.percent)}
				style={chip(shown === p.percent)}
			>
				{p.label}
			</button>
		{/each}
	</div>

	<div style="margin-top:12px">
		<SliderRow
			label="Share"
			value={percent}
			{spec}
			reserve={false}
			onLive={(v) => (live = v)}
			onCommit={(v) => settings.setCpuPercent(snapPercent(v, settings.cpuMinPercent))}
		/>
	</div>

	<div
		data-selectable
		style="margin-top:12px;padding:9px 11px;border-radius:var(--radius-sm);background:var(--surface-inset);border:var(--line-width) solid var(--border-subtle);font-family:var(--font-mono);font-size:12px;color:var(--text-secondary);line-height:1.6"
	>
		{threads} of {cores}
		{cores === 1 ? 'core' : 'cores'} for Kerf · {spare === 0 ? 'nothing held back' : `${spare} left for everything else`}
	</div>

	<p style="margin:10px 0 0;font-size:12px;line-height:1.55;color:var(--text-secondary)">
		{#if preset}
			{preset.hint}
		{:else}
			Renders scale roughly with the share you allow; everything else on the machine gets the rest.
		{/if}
	</p>
</SettingRow>

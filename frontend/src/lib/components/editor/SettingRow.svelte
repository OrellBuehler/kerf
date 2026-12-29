<script lang="ts">
	// One setting: its name and what it does on the left, the control on the right (or underneath, for a wide
	// one). It shows only when the settings search lets its `id` through (`settings-index.ts` lists the id).
	// What it does is two lines at most; the rest is `detail`, behind a More button at the end of them — a button
	// (`aria-expanded`), not a tooltip a keyboard cannot reach, as the Inspector's notes do.
	import type { Snippet } from 'svelte';
	import { useFilter } from '#lib/settings-filter';

	let {
		id,
		label,
		hint = undefined,
		detail = undefined,
		now = undefined,
		stacked = false,
		for: control = undefined,
		children
	}: {
		id: string;
		label: string;
		hint?: Snippet | string;
		/** What else there is to know, shown on More. */
		detail?: Snippet | string;
		/** What the setting finds here and now (a check of this machine, the server's state), under the words and their More. */
		now?: Snippet;
		/** The control goes under the words and takes the row's whole width. */
		stacked?: boolean;
		/** The id of the switch in the row: pressing the name then toggles it. */
		for?: string;
		children?: Snippet;
	} = $props();

	const filter = useFilter();
	const labelId = $props.id();
	const detailId = `${labelId}-more`;
	let more = $state(false);
</script>

{#if filter.shows(id)}
	<div
		data-setting={id}
		role="group"
		aria-labelledby={labelId}
		style="padding:12px 0;border-bottom:var(--line-width) solid var(--border-subtle);display:flex;gap:{stacked ? '9px' : '18px'};{stacked
			? 'flex-direction:column'
			: 'align-items:flex-start;justify-content:space-between'}"
	>
		<div style="min-width:0;{stacked ? '' : 'flex:1'}">
			{#if control}
				<label id={labelId} for={control} style="display:block;font-size:13px;color:var(--text-primary);line-height:1.4;cursor:pointer">{label}</label>
			{:else}
				<div id={labelId} style="font-size:13px;color:var(--text-primary);line-height:1.4">{label}</div>
			{/if}
			{#if hint || detail}
				<div data-setting-hint style="margin-top:3px;font-size:12px;line-height:1.55;color:var(--text-secondary)">
					{#if typeof hint === 'string'}{hint}{:else if hint}{@render hint()}{/if}
					{#if detail}
						<button
							type="button"
							class="more"
							aria-expanded={more}
							aria-controls={detailId}
							aria-label="{more ? 'Less' : 'More'} about {label}"
							onclick={() => (more = !more)}>{more ? 'Less' : 'More'}</button
						>
					{/if}
				</div>
				{#if detail && more}
					<div id={detailId} data-setting-detail style="margin-top:4px;font-size:12px;line-height:1.55;color:var(--text-muted)">
						{#if typeof detail === 'string'}{detail}{:else}{@render detail()}{/if}
					</div>
				{/if}
			{/if}
			{#if now}
				<div data-setting-now style="margin-top:6px;font-size:12px;line-height:1.55;color:var(--text-secondary)">{@render now()}</div>
			{/if}
		</div>
		{#if children}
			<!-- A column of its own width for a lone button, so the buttons of a section line up down its right edge. -->
			<div class={['ctl', { side: !stacked }]} style="{stacked ? 'min-width:0' : 'flex:none;max-width:60%'}">{@render children()}</div>
		{/if}
	</div>
{/if}

<style>
	/* A note's "More": a button that reads as the text it is (the Inspector's). */
	.more {
		margin-left: 4px;
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		color: var(--text-secondary);
		text-decoration: underline;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	.more:hover {
		color: var(--text-primary);
	}
	.more:focus-visible {
		outline: var(--focus-outline);
		outline-offset: 1px;
	}
	/* One width for the action buttons on the right (Open logs, Show file, Reset layout…), so their left edges line up. */
	.ctl.side:has(> :global(.k-btn:only-child)) {
		display: flex;
		min-width: 128px;
	}
	.ctl.side > :global(.k-btn:only-child) {
		flex: 1;
		justify-content: center;
	}
</style>

<script lang="ts">
	// The models a server lists, to pick one from (Settings › Agent). One tab stop: the arrows move through the rows and
	// Enter or a press picks (moving picks nothing, a pick writes a setting). At most `MODELS_SHOWN` rows are drawn
	// whatever the server lists; `query`, what is being typed in the id field, narrows them.
	import { fromAction } from 'svelte/attachments';
	import Icon from './Icon.svelte';
	import { filterModels } from '#lib/agent-provider';
	import { tip } from '#lib/tip';
	import type { ModelChoice } from '#lib/types';

	let {
		models,
		value,
		query,
		id,
		onpick
	}: { models: ModelChoice[]; value: string; query: string; id: string; onpick: (model: string) => void } = $props();

	const view = $derived(filterModels(models, query, value));
	/** The row the keyboard was last on; it, else the chosen one, is the tab stop. */
	let on = $state<string | null>(null);
	const stop = $derived((view.shown.find((m) => m.id === on) ?? view.shown.find((m) => m.id === value) ?? view.shown[0])?.id);
	let list = $state<HTMLElement | null>(null);

	export function focusList() {
		list?.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
	}

	function onkeydown(e: KeyboardEvent) {
		const rows = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('[role="option"]')];
		const at = rows.indexOf(e.target as HTMLElement);
		const to =
			e.key === 'ArrowDown' ? at + 1 : e.key === 'ArrowUp' ? at - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? rows.length - 1 : null;
		if (to === null) return;
		e.preventDefault();
		rows[Math.max(0, Math.min(to, rows.length - 1))]?.focus();
	}
</script>

{#if view.shown.length > 0}
	<div bind:this={list} {id} role="listbox" tabindex="-1" aria-label="Models on the server" data-testid="assistant-models" {onkeydown} class="list">
		{#each view.shown as m (m.id)}
			<button
				type="button"
				role="option"
				class="opt"
				aria-selected={m.id === value}
				tabindex={m.id === stop ? 0 : -1}
				data-model={m.id}
				{@attach fromAction(tip, () => m.id)}
				onfocus={() => (on = m.id)}
				onclick={() => onpick(m.id)}
			>
				<span class="tick">{#if m.id === value}<Icon n="check" s={12} />{/if}</span>
				<span class="one-line" style="flex:1;min-width:0">{m.label}</span>
				{#if m.label !== m.id}<span class="one-line id">{m.id}</span>{/if}
			</button>
		{/each}
	</div>
{/if}
{#if view.matched > view.shown.length}
	<div data-testid="assistant-models-more" style="font-size:var(--text-xs);color:var(--text-muted)">
		Showing {view.shown.length} of {view.matched}. Type in the field above to narrow the list.
	</div>
{:else if view.matched === 0 && models.length > 0}
	<div data-testid="assistant-models-none" style="font-size:var(--text-xs);color:var(--text-muted)">
		No listed model matches. Press Enter to use what you typed.
	</div>
{/if}

<style>
	.list {
		max-height: 180px;
		overflow-y: auto;
		padding: 2px;
		display: flex;
		flex-direction: column;
		background: var(--surface-inset);
		border: var(--line-width) solid var(--border-default);
		border-radius: var(--radius-sm);
	}
	.opt {
		flex: none;
		display: flex;
		align-items: center;
		gap: 6px;
		min-height: 24px;
		padding: 2px 6px;
		background: none;
		border: none;
		border-radius: var(--radius-sm);
		color: var(--text-primary);
		font-family: var(--font-sans);
		font-size: 12px;
		text-align: left;
		cursor: pointer;
	}
	.opt[aria-selected='true'] {
		background: var(--surface-active);
	}
	.opt:focus-visible {
		outline: var(--focus-outline);
		outline-offset: -2px;
	}
	.tick {
		flex: none;
		display: inline-flex;
		width: 12px;
	}
	.one-line {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.id {
		flex: 0 1 auto;
		max-width: 55%;
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		color: var(--text-muted);
	}
</style>

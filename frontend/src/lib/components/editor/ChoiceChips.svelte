<script lang="ts" generics="T extends string | number">
	// A radio group drawn as chips: one tab stop, the arrows move through it (`roving`), the chosen chip is
	// `aria-checked`. `follow: false` is for a choice that is expensive to make (Proxy size rebuilds every
	// proxy): the arrows only move focus and Space / Enter choose. Each chip is the kit's `Chip` (`.k-chip`): one
	// height, one on look and one off look with every other chip in the panels; an option that cannot be chosen is
	// `disabled` (out of the tab order and the arrows' way), `pending` holds the whole row while an edit is in flight
	// without dropping focus.
	import { fromAction } from 'svelte/attachments';
	import Chip from './Chip.svelte';
	import { roving } from '#lib/roving';
	import { tabStop } from '#lib/menu-nav';

	let {
		label,
		options,
		value,
		onpick,
		follow = true,
		pending = false,
		testid = undefined,
		describedby = undefined
	}: {
		label: string;
		options: readonly { value: T; label: string; hint?: string; disabled?: boolean }[];
		value: T;
		onpick: (value: T) => void;
		follow?: boolean;
		/** An edit is in flight: the chips ignore a press but keep focus. */
		pending?: boolean;
		/** `data-testid` is `<testid>-<value>`. */
		testid?: string;
		/** The id of what else is said of the group (why a pick was refused). */
		describedby?: string;
	} = $props();

	const stop = $derived(tabStop(options.map((o) => ({ checked: o.value === value, enabled: !o.disabled }))));
</script>

<div role="radiogroup" aria-label={label} aria-describedby={describedby} {@attach fromAction(roving, () => ({ follow }))} style="display:flex;flex-wrap:wrap;gap:6px">
	{#each options as o, i (o.value)}
		<Chip
			role="radio"
			pressed={o.value === value}
			tabindex={i === stop ? 0 : -1}
			data-testid={testid ? `${testid}-${o.value}` : undefined}
			title={o.hint}
			disabled={o.disabled}
			{pending}
			onclick={() => onpick(o.value)}>{o.label}</Chip
		>
	{/each}
</div>

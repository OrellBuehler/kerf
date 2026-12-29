<script lang="ts">
	// The heading over a group of controls, in every panel and dialog: small caps in the muted ink, a rule out to the
	// edge, and whatever the heading carries at its end (a Reset, a count, a menu) as `children`. `rule={false}` in a
	// dense spot (a count in a bar, the group of a proposal card); `level` makes the label a real heading (`h3`) where
	// the page reads as an outline; `as="span"` puts it inside a button (a disclosure's whole row). One margin (12 px
	// above, 8 below; none above the first thing in its box, none below the last), the rule the theme's line width —
	// `.k-head` in `styles/controls.css`. `data-section-head` marks the label, for code that looks a section up by its
	// heading (`history-ui.ts`).
	import type { Snippet } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import Icon from './Icon.svelte';
	import { tip, type TipInput } from '#lib/tip';

	let {
		label,
		rule = true,
		level = undefined,
		as = 'div',
		id = undefined,
		title = undefined,
		icon = undefined,
		children = undefined,
		...rest
	}: {
		label: string;
		rule?: boolean;
		/** The label as an `h2` / `h3` / `h4`. */
		level?: 2 | 3 | 4;
		/** The element the heading is: a `span` inside a button. */
		as?: 'div' | 'span';
		/** The label's id, for an `aria-labelledby`. */
		id?: string;
		/** A tooltip on the label. */
		title?: TipInput;
		/** An icon before the label, in its ink (a search result names the Settings section it is from with the rail's icon). */
		icon?: string;
		/** What the heading carries at its end. */
		children?: Snippet;
		/** `data-*` hooks for the heading's row. */
		[key: `data-${string}`]: unknown;
	} = $props();
</script>

<svelte:element this={as} class="k-head" data-rule={rule ? '' : undefined} {...rest}>
	{#if icon}<Icon n={icon} s={12} color="var(--text-muted)" />{/if}
	<svelte:element this={level ? `h${level}` : 'span'} class="k-head-label" {id} data-section-head {@attach fromAction(tip, () => title)}
		>{label}</svelte:element
	>
	{#if rule}<span class="k-head-rule" aria-hidden="true"></span>{/if}
	{@render children?.()}
</svelte:element>

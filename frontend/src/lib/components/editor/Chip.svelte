<script lang="ts">
	import type { Snippet } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import { tip, type TipInput } from '#lib/tip';

	let {
		pressed,
		title = undefined,
		class: klass = '',
		pending = false,
		role = undefined,
		onclick = undefined,
		children,
		...rest
	}: {
		/** Whether it is the chosen one of its row; always given, so a chip never reads as an action. */
		pressed: boolean;
		title?: TipInput;
		class?: string;
		/** An edit is in flight: off to the eye and the click, but still focusable (see `Btn`). */
		pending?: boolean;
		/** `radio` for a chip of a radio group (`ChoiceChips`): it says it is chosen with `aria-checked`, not `aria-pressed`. */
		role?: 'radio';
		onclick?: unknown;
		children?: Snippet;
		[key: string]: unknown;
	} = $props();

	const radio = $derived(role === 'radio');
</script>

<!-- A toggle among choices. Colors, hover and the on look are `.k-chip` in `styles/controls.css`;
     an action is a `Btn`. -->
<button
	type="button"
	class={['k-chip', klass]}
	{role}
	aria-pressed={radio ? undefined : pressed}
	aria-checked={radio ? pressed : undefined}
	aria-disabled={pending ? 'true' : undefined}
	{@attach fromAction(tip, () => title)}
	onclick={(e: MouseEvent) => {
		if (pending) return;
		(onclick as ((e: MouseEvent) => void) | undefined)?.(e);
	}}
	{...rest}
>
	{@render children?.()}
</button>

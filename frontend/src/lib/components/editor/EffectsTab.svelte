<script lang="ts">
	// The library's Effects tab: color looks and video effects, put on the clips selected on the timeline — every one
	// of them with a picture, as one change (`look-ops.ts`). Nothing here owns a value: a look is a `Color` (or, for one
	// the user saved, a whole look: colour, grade and effects) the Inspector then shows, an effect is an entry in a
	// clip's chain the Inspector then tunes — so this is the quick way in, and the Inspector stays the place to adjust.
	import { tick } from 'svelte';
	import Icon from './Icon.svelte';
	import Btn from './Btn.svelte';
	import IconBtn from './IconBtn.svelte';
	import Chip from './Chip.svelte';
	import Tile from './Tile.svelte';
	import Hint from './Hint.svelte';
	import { editor } from '#lib/state.svelte';
	import { settings } from '#lib/settings.svelte';
	import { workspace } from '#lib/workspace.svelte';
	import { contextMenu } from '#lib/context-menu.svelte';
	import { toast } from '#lib/notifications.svelte';
	import { COLOR_LOOKS } from '#lib/style-presets';
	import { VIDEO_EFFECT_PRESETS, effectLabel, freshEffect } from '#lib/effect-presets';
	import { allHave, colorOf, lookOf, lookParts, resetChanges, sameColor, sameLook, selectionLine } from '#lib/looks';
	import { MAX_LOOK_NAME, type UserLook } from '#lib/user-looks';
	import {
		addVideoEffect,
		applyColorLook,
		applyUserLook,
		deleteLook,
		lookSelection,
		renameLook,
		resetLooks,
		saveLook,
		saveLookBlocked
	} from '#lib/look-ops';
	import { attempt } from '#lib/ops';
	import type { Action } from 'svelte/action';

	/** The clips a look or a tile goes on: every selected clip with a picture. */
	const targets = $derived(lookSelection());
	/** The one the list of effects is about: the selected clip when it has a picture, else the first that does. */
	const primary = $derived(targets.find((c) => c.id === editor.selectedClipId) ?? targets[0]);
	const effects = $derived(primary?.effects ?? []);
	const many = $derived(targets.length > 1);

	/** Why the controls are off, or null when they are on. */
	const reason = $derived(
		editor.selectedClipIds.length === 0
			? 'Select a clip on the timeline to apply a look or an effect.'
			: targets.length === 0
				? editor.selectedClipIds.length > 1
					? 'None of the selected clips has a picture — select a video clip.'
					: 'This clip has no picture — select a video clip.'
				: null
	);
	const off = $derived(reason !== null);
	/** An edit is in flight, or the proposal is on screen: the controls ignore a press but keep focus. */
	const hold = $derived(editor.locked);
	const canReset = $derived(resetChanges(targets));
	/** How many clips a look goes on, of how many selected, when it is more than one. */
	const scopeLine = $derived(selectionLine(targets.length, editor.selectedClipIds.length, 'look'));
	const saveWhy = $derived(saveLookBlocked());

	/** An effect added here puts its numbers in view: the Inspector is brought to the front of its group (when it is
	 *  open — a closed one is not opened — and not a tab beside the library), and it opens and scrolls to the effect once
	 *  it is on the clip. */
	function addEffect(p: (typeof VIDEO_EFFECT_PRESETS)[number]) {
		workspace.surface('inspector', 'library');
		void addVideoEffect(freshEffect(p), p.label);
	}

	// ---- the user's own looks ------------------------------------------------------------------------------------------

	/** The look being named (just saved, or Rename from its menu), and what is typed. */
	let renaming = $state<string | null>(null);
	let typed = $state('');

	function startRename(look: UserLook) {
		renaming = look.id;
		typed = look.name;
	}
	/** The name field takes the keyboard, with the name selected to be typed over, as it appears (once its value is in:
	 *  `bind:value` fills it after the element is made). */
	const takeFocus: Action<HTMLInputElement> = (field) => {
		void tick().then(() => {
			field.focus();
			field.select();
		});
	};

	/** Enter or the field losing focus names the look; Escape keeps the name it had. A name that cannot be used is said,
	 *  and Enter keeps the field open for another. */
	function endRename(commit: boolean, stay = false) {
		const id = renaming;
		if (!id) return;
		if (commit) {
			const why = renameLook(id, typed);
			if (why) {
				toast.info(why);
				if (stay) return;
			}
		}
		renaming = null;
	}

	function save() {
		const id = saveLook();
		const look = id ? settings.looks.find((l) => l.id === id) : undefined;
		if (look) startRename(look);
	}

	function lookMenu(e: MouseEvent, look: UserLook) {
		e.preventDefault();
		contextMenu.show(
			e,
			[
				{
					label: many ? `Apply to ${targets.length} clips` : 'Apply',
					icon: 'palette',
					disabled: off,
					reason: reason ?? undefined,
					action: () => void applyUserLook(look.id)
				},
				{ label: 'Rename', icon: 'pencil', action: () => startRename(look) },
				{ type: 'separator' },
				{ label: 'Delete', icon: 'trash', danger: true, action: () => deleteLook(look.id) }
			],
			e.currentTarget as Node
		);
	}
</script>

{#snippet head(label: string)}
	<div class="k-overline" style="margin:14px 0 7px">{label}</div>
{/snippet}

<div style="flex:1;min-height:0;overflow-y:auto;padding:12px">
	{#if reason}
		<div style="margin-bottom:14px"><Hint>{reason}</Hint></div>
	{/if}

	<div style="display:flex;align-items:center;gap:8px;margin:0 0 7px">
		<span class="k-overline" style="flex:1">Color looks</span>
		<Btn
			variant="ghost"
			size="sm"
			disabled={off || !canReset}
			pending={hold}
			title={reason ??
				(canReset
					? `Back to neutral color: brightness, contrast, saturation, warmth and gamma${many ? `, on each of the ${targets.length} clips` : ''} — curves, wheels, the LUT and the effects stay`
					: 'The color is neutral already (Reset leaves curves, wheels, the LUT and the effects as they are)')}
			onclick={() => void resetLooks()}>Reset</Btn
		>
	</div>
	{#if scopeLine}
		<div data-look-scope style="font:var(--type-caption);color:var(--text-muted);margin:-3px 0 8px">{scopeLine}</div>
	{/if}
	<div style="display:flex;gap:5px;flex-wrap:wrap;align-items:center">
		{#each COLOR_LOOKS as look (look.id)}
			<Chip
				pressed={allHave(targets, (c) => sameColor(colorOf(c), look.color))}
				disabled={off}
				pending={hold}
				title={reason ?? `${look.label} — sets brightness, contrast, saturation, warmth and gamma`}
				onclick={() => void applyColorLook(look.color, look.label)}>{look.label}</Chip
			>
		{/each}
		{#each settings.looks as look (look.id)}
			{#if renaming === look.id}
				<input
					type="text"
					data-look-name={look.id}
					use:takeFocus
					aria-label="Name of the look"
					maxlength={MAX_LOOK_NAME}
					autocomplete="off"
					spellcheck="false"
					bind:value={typed}
					onkeydown={(e) => {
						if (e.key === 'Enter') {
							e.preventDefault();
							endRename(true, true);
						} else if (e.key === 'Escape') {
							e.preventDefault();
							e.stopPropagation();
							endRename(false);
						}
					}}
					onblur={() => endRename(true)}
					style="width:min(100%,196px);height:var(--control-sm);padding:0 8px;background:var(--surface-inset);color:var(--text-primary);border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);font-size:12px"
				/>
			{:else}
				<!-- Never natively disabled: a disabled control may get no events at all (WebKit), and the chip's menu — Rename,
				     Delete — must be reachable with nothing selected. `pending` makes it off to the eye and the click instead. -->
				<Chip
					data-user-look={look.id}
					pressed={allHave(targets, (c) => sameLook(lookOf(c), look.look))}
					pending={hold || off}
					title={`${look.name} — your look: ${lookParts(look.look)}. ${reason ?? 'A click puts it on the selected clips.'} Right-click to rename or delete it.`}
					onclick={() => void applyUserLook(look.id)}
					oncontextmenu={(e: MouseEvent) => lookMenu(e, look)}
					style="max-width:100%"><span style="min-width:0;overflow:hidden;text-overflow:ellipsis">{look.name}</span></Chip
				>
			{/if}
		{/each}
		<Btn
			variant="ghost"
			size="sm"
			icon="plus"
			data-save-look
			disabled={!!saveWhy}
			title={saveWhy ?? `Keep the look of ${primary ? editor.assetName(primary.asset_id) : 'the selected clip'} (color, grade and effects) as a look of your own`}
			onclick={save}>Save look</Btn
		>
	</div>

	{@render head('Video effects')}
	<div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:6px">
		{#each VIDEO_EFFECT_PRESETS as p (p.key)}
			<Tile disabled={off} pending={hold} title={reason ?? (many ? `${p.hint} — on each of the ${targets.length} clips` : p.hint)} onclick={() => addEffect(p)}>
				{p.label}
			</Tile>
		{/each}
	</div>

	{#if primary}
		{@render head(`${many ? `On ${editor.assetName(primary.asset_id)}` : 'On this clip'} · ${effects.length}`)}
		{#if effects.length === 0}
			<div style="font-size:12px;color:var(--text-muted);line-height:1.4">No effects yet.</div>
		{/if}
		{#each effects as e, i (i)}
			<div style="display:flex;align-items:center;gap:6px;padding:2px 0">
				<span style="flex:1;min-width:0;font-size:12px;color:var(--text-secondary)">{effectLabel(e)}</span>
				<IconBtn
					size={28}
					data-tone="quiet"
					title={`Remove ${effectLabel(e)}`}
					pending={editor.locked}
					onclick={() => void attempt(() => editor.setVideoEffects(primary.id, effects.filter((_, j) => j !== i)))}
					><Icon n="x" s={14} /></IconBtn
				>
			</div>
		{/each}
		<div style="font-size:12px;color:var(--text-muted);line-height:1.4;margin-top:6px">
			Tune an effect's values in the Inspector's Video effects section.
		</div>
	{/if}
</div>

<script lang="ts">
	// The library's Audio tab: audio effects for the clips selected on the timeline — every one of them that plays sound
	// of its own, as one change (`look-ops.ts`) — and the voiceover entry point. Like the Effects tab it is the quick way
	// in — the Inspector's Audio effects section tunes what lands here.
	import Icon from './Icon.svelte';
	import Btn from './Btn.svelte';
	import IconBtn from './IconBtn.svelte';
	import Tile from './Tile.svelte';
	import Hint from './Hint.svelte';
	import { editor } from '#lib/state.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { workspace } from '#lib/workspace.svelte';
	import { AUDIO_EFFECT_PRESETS, effectLabel, freshEffect } from '#lib/effect-presets';
	import { addAudioEffect, soundSelection } from '#lib/look-ops';
	import { selectionLine } from '#lib/looks';
	import { attempt } from '#lib/ops';

	/** The clips a tile goes on: every selected clip that plays sound of its own (a picture whose sound was detached does
	 *  not; its audio clip does). */
	const targets = $derived(soundSelection());
	/** The one the list of effects is about: the selected clip when it plays sound, else the first that does. */
	const clip = $derived(targets.find((c) => c.id === editor.selectedClipId) ?? targets[0]);
	const effects = $derived(clip?.audio ?? []);
	const many = $derived(targets.length > 1);
	/** How many clips an effect goes on, of how many selected, when it is more than one. */
	const scopeLine = $derived(selectionLine(targets.length, editor.selectedClipIds.length, 'sound'));

	const reason = $derived(
		editor.selectedClipIds.length === 0
			? 'Select a clip on the timeline to apply an audio effect.'
			: targets.length === 0
				? 'No selected clip plays sound of its own — select a clip with audio (a picture whose sound was detached has it on its audio clip).'
				: null
	);
	const off = $derived(reason !== null);

	/** An effect added here puts its numbers in view: the Inspector comes to the front of its group when it is open (and
	 *  not a tab beside the library). */
	function addEffect(p: (typeof AUDIO_EFFECT_PRESETS)[number]) {
		workspace.surface('inspector', 'library');
		void addAudioEffect(freshEffect(p), p.label);
	}
</script>

<div style="flex:1;min-height:0;overflow-y:auto;padding:12px">
	{#if reason}
		<div style="margin-bottom:14px"><Hint>{reason}</Hint></div>
	{/if}

	<div class="k-overline" style="margin:0 0 7px">Audio effects</div>
	{#if scopeLine}
		<div data-look-scope style="font:var(--type-caption);color:var(--text-muted);margin:-3px 0 8px">{scopeLine}</div>
	{/if}
	<div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:6px">
		{#each AUDIO_EFFECT_PRESETS as p (p.key)}
			<Tile disabled={off} pending={editor.locked} title={reason ?? (many ? `${p.hint} — on each of the ${targets.length} clips` : p.hint)} onclick={() => addEffect(p)}>
				{p.label}
			</Tile>
		{/each}
	</div>

	{#if clip}
		<div class="k-overline" style="margin:14px 0 7px">{many ? `On ${editor.assetName(clip.asset_id)}` : 'On this clip'} · {effects.length}</div>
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
					onclick={() => void attempt(() => editor.setAudioEffects(clip.id, effects.filter((_, j) => j !== i)))}
					><Icon n="x" s={14} /></IconBtn
				>
			</div>
		{/each}
		<div style="font-size:12px;color:var(--text-muted);line-height:1.4;margin-top:6px">
			Tune an effect's values in the Inspector's Audio effects section.
		</div>
	{/if}

	<div class="k-overline" style="margin:14px 0 7px">Voiceover</div>
	<div style="font-size:12px;color:var(--text-muted);line-height:1.45;margin-bottom:8px">
		Write a script and Kerf speaks it onto the VO track — it can caption the cut in the same step.
	</div>
	<Btn size="sm" variant="secondary" icon="mic" pending={editor.locked} onclick={() => ui.openVoiceover()}>Write a voiceover…</Btn>

	<div class="k-overline" style="margin:14px 0 7px">Music</div>
	<div style="font-size:12px;color:var(--text-muted);line-height:1.45;margin-bottom:8px">
		Write a chord progression and Kerf plays it onto the M track — it can fit the tempo to the cuts in the same step.
	</div>
	<Btn size="sm" variant="secondary" icon="music" pending={editor.locked} onclick={() => ui.openCompose()}>Compose music…</Btn>

	<div class="k-overline" style="margin:14px 0 7px">Sound effects</div>
	<div style="font-size:12px;color:var(--text-muted);line-height:1.45;margin-bottom:8px">
		Whooshes, impacts, risers and UI sounds made on the spot — hear one, shape it and put its hit on the playhead, or let Kerf
		find the moments of the cut that want one.
	</div>
	<Btn size="sm" variant="secondary" icon="zap" data-testid="open-sound-fx" onclick={() => workspace.show('sfx')}
		>{workspace.isOpen('sfx') ? 'Show Sound FX' : 'Open Sound FX'}</Btn
	>
</div>

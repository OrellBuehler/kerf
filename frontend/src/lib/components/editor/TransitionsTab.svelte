<script lang="ts">
	// The library's Transitions tab: the grouped picker from `transitions.ts`,
	// applied to the clip selected on the timeline as the transition *into* it
	// (the same `transition_in` the Inspector's Transition section edits).
	import Chip from './Chip.svelte';
	import Hint from './Hint.svelte';
	import { editor } from '#lib/state.svelte';
	import { DEFAULT_TRANSITION_SECONDS, TRANSITION_GROUPS, needsSourceHandle, transitionLabel } from '#lib/transitions';
	import { attempt } from '#lib/ops';
	import type { TransitionKind } from '#lib/types';
	import NumberField from './NumberField.svelte';
	import SectionHead from './SectionHead.svelte';

	const clip = $derived(editor.selectedClip);
	const current = $derived(clip?.transition_in ?? null);
	const reason = $derived(clip ? null : 'Select a clip on the timeline to set the transition into it.');
	const off = $derived(reason !== null);
	/** An edit is in flight, or the proposal is on screen: the controls ignore a press but keep focus. */
	const hold = $derived(editor.locked);
	/** The shortest a transition is (`set_transition` keeps it at 0.05 s too): a typed length of no time (0, -1) is refused
	 *  and writes nothing, as it always did; a positive one shorter than this is held to it. */
	const MIN_LENGTH = 0.05;
	const clipById = (id: string | null) => editor.timeline.tracks.flatMap((t) => t.clips).find((c) => c.id === id);

	function pick(kind: TransitionKind) {
		const c = clip;
		if (!c) return;
		void attempt(() => editor.setTransition(c.id, { kind, duration: current?.duration ?? DEFAULT_TRANSITION_SECONDS }));
	}
</script>

<div style="flex:1;min-height:0;overflow-y:auto;padding:var(--panel-pad)">
	{#if reason}
		<div style="margin-bottom:14px"><Hint>{reason}</Hint></div>
	{:else}
		<div style="display:flex;align-items:center;gap:8px;margin-bottom:10px;font-size:12px;color:var(--text-secondary)">
			<span style="flex:1;min-width:0">
				Into this clip:
				<span style="color:var(--text-primary);font-weight:600"
					>{current ? transitionLabel(current.kind) : 'a hard cut'}</span
				>
			</span>
			{#if current}
				<!-- The length is written to the clip the box took focus on (`scope`): its blur comes after the click that selects
				     another clip has moved the selection. -->
				<label style="display:inline-flex;align-items:center;gap:6px;color:var(--text-secondary)">
					<span>Length</span>
					<NumberField
						size="xs"
						label="Transition length in seconds"
						value={current.duration}
						min={MIN_LENGTH}
						step={0.1}
						snap={false}
						outside="clamp"
						check={(v) => (v > 0 ? null : 'A transition takes some time.')}
						unit="s"
						pending={editor.locked}
						scope={editor.selectedClipId}
						onCommit={(v, id) => {
							const was = clipById(id)?.transition_in;
							if (v !== null && id && was) return attempt(() => editor.setTransition(id, { kind: was.kind, duration: v }));
						}}
					/>
				</label>
			{/if}
		</div>
	{/if}

	<div style="display:flex;gap:5px;flex-wrap:wrap;margin-bottom:4px">
		<Chip
			pressed={!!clip && !current}
			disabled={off}
					pending={hold}
			title={reason ?? 'A hard cut — no transition into this clip'}
			onclick={() => clip && void attempt(() => editor.setTransition(clip.id, null))}>None</Chip
		>
	</div>

	{#each TRANSITION_GROUPS as g (g.label)}
		<SectionHead label={g.label} />
		<div style="font-size:12px;color:var(--text-muted);margin-bottom:6px">{g.hint}</div>
		<div style="display:flex;gap:5px;flex-wrap:wrap">
			{#each g.options as o (o.id)}
				<Chip
					pressed={current?.kind === o.id}
					disabled={off}
					pending={hold}
					title={reason ?? o.label}
					onclick={() => pick(o.id)}>{o.label}</Chip
				>
			{/each}
		</div>
	{/each}

	{#if current && needsSourceHandle(current.kind)}
		<div style="font-size:12px;color:var(--text-muted);line-height:1.45;margin-top:14px">
			This transition plays both shots at once, so it borrows the unused footage after the previous clip's cut.
			A clip trimmed to the very end of its source has none to lend and cuts hard instead.
		</div>
	{/if}
</div>

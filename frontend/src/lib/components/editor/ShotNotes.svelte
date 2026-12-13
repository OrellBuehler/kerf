<script lang="ts">
	// The Inspector's Shots section: what has been written down about this footage, a description and tags for each
	// stretch of it. An agent writes them (`set_shot_notes`) and finds them again (`search_footage`); the section shows them
	// and takes them all off, and says how many shots are still undescribed. It is read from the backend, and read again
	// when an agent writes or when scene detection moves the stretches.
	import InspectorSection from './InspectorSection.svelte';
	import Btn from './Btn.svelte';
	import TagChip from './TagChip.svelte';
	import { clearShotNotes, confirmAction, listShots, onShotNotesChanged } from '#lib/api';
	import { clockRange } from '#lib/clock';
	import { clearShotNotesCopy } from '#lib/confirm-copy';
	import { editor } from '#lib/state.svelte';
	import { report } from '#lib/ops';
	import { toast } from '#lib/notifications.svelte';
	import { describedShots, shotsSummary } from '#lib/shot-notes';
	import type { Asset, ShotList } from '#lib/types';
	import { untrack } from 'svelte';

	let { asset }: { asset: Asset } = $props();

	let list = $state<ShotList | null>(null);
	/** Bumped when an agent (or the page) changed the notes: the list is read again. */
	let version = $state(0);
	const analysis = $derived(editor.analysisFor(asset.id));
	const listed = $derived(list ? describedShots(list) : null);

	$effect(() => {
		const id = asset.id;
		void version;
		void analysis;
		untrack(() => {
			if (list?.asset_id !== id) list = null;
		});
		let stale = false;
		listShots(id)
			.then((l) => {
				if (!stale) list = l;
			})
			.catch(() => {
				if (!stale) list = null;
			});
		return () => {
			stale = true;
		};
	});

	$effect(() => {
		let off: (() => void) | undefined;
		let gone = false;
		void onShotNotesChanged(() => version++)
			.then((unlisten) => {
				if (gone) unlisten();
				else off = unlisten;
			})
			.catch(() => {});
		return () => {
			gone = true;
			off?.();
		};
	});

	async function clear() {
		if (!list) return;
		const copy = clearShotNotesCopy(asset.name, list.described);
		if (!(await confirmAction(copy.message, copy.title, copy))) return;
		try {
			const removed = await clearShotNotes(asset.id);
			toast.success(`Cleared ${removed === 1 ? 'one shot note' : `${removed} shot notes`} of ${asset.name}`);
		} catch (e) {
			report(e);
		}
	}
</script>

<InspectorSection title="Shots" id="asset-shots" summary={shotsSummary(list)}>
	<div data-testid="asset-shots" style="display:flex;flex-direction:column;gap:6px">
		{#if list && listed && listed.shown.length > 0}
			{#each listed.shown as s (s.start)}
				<div data-testid="shot-note" style="display:flex;flex-direction:column;gap:3px;padding:3px 0">
					<span style="font-family:var(--font-mono);font-size:11px;color:var(--text-muted)">{clockRange(s.start, s.end)}</span>
					<span data-selectable style="font-size:12px;line-height:1.45;color:var(--text-secondary)">{s.description}</span>
					{#if s.tags?.length}
						<div style="display:flex;flex-wrap:wrap;gap:4px">
							{#each s.tags as t (t)}<TagChip tag={{ value: t }} compact />{/each}
						</div>
					{/if}
				</div>
			{/each}
			{#if listed.hidden > 0}
				<div data-testid="shots-more" style="font-size:12px;color:var(--text-muted)">and {listed.hidden} more</div>
			{/if}
			<div>
				<Btn size="sm" variant="destructive" data-quiet icon="trash" iconSize={12} title="Take every description off this asset" onclick={() => void clear()}
					>Clear shot notes</Btn
				>
			</div>
		{:else if list}
			<div data-testid="shots-none" style="font-size:12px;line-height:1.5;color:var(--text-muted)">
				No shot is described yet. An agent that looks at this footage can write down what each shot shows, and search the library
				for it later.
			</div>
		{/if}
	</div>
</InspectorSection>

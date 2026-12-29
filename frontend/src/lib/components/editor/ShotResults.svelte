<script lang="ts" module>
	import { limit } from '#lib/shot-search';

	/** Two shot thumbnails decode at a time, however many rows ask. */
	const decode = limit(2);
</script>

<script lang="ts">
	// The Media tab's Shots section: what the filter field's words find in the notes written about the footage
	// (`set_shot_notes`), ranked by the backend (`search_footage`). A row opens the asset in the Inspector with its preview
	// standing at the shot, or puts just that stretch on the timeline. The tiles answer to names, these rows to notes.
	import { fromAction } from 'svelte/attachments';
	import Btn from './Btn.svelte';
	import Icon from './Icon.svelte';
	import IconBtn from './IconBtn.svelte';
	import SectionHead from './SectionHead.svelte';
	import TagChip from './TagChip.svelte';
	import { VIDEO_THUMB_BG } from './data';
	import { getFrame, onShotNotesChanged, searchFootage } from '#lib/api';
	import { clockRange } from '#lib/clock';
	import { contextMenu } from '#lib/context-menu.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { heldForPreview } from '#lib/menu-items';
	import { toast } from '#lib/notifications.svelte';
	import { report } from '#lib/ops';
	import { PREVIEW_READ_ONLY_REASON } from '#lib/proposal-ui';
	import { intersectionObserverFor } from '#lib/realm';
	import {
		FIRST_SHOTS,
		NOTES_PROBE,
		SEARCH_DELAY_MS,
		addShot,
		hitKey,
		loadShots,
		newestOnly,
		noShotsLine,
		searchesShots,
		shotKey,
		shotMiddle,
		shotQuery,
		shotView,
		shotsFound,
		showAllLabel
	} from '#lib/shot-search';
	import { editor } from '#lib/state.svelte';
	import { rowChips } from '#lib/tag-ui';
	import { shotThumbnails } from '#lib/thumbnails';
	import { tip } from '#lib/tip';
	import { windows } from '#lib/windows.svelte';
	import { workspace } from '#lib/workspace.svelte';
	import type { FootageHit, FootageQuery, FootageSearch } from '#lib/types';

	/** The last answer and the query it was for. */
	let found = $state.raw<{ key: string; search: FootageSearch } | null>(null);
	let failed = $state(false);
	/** Bumped when an agent (or the page) changed the notes. */
	let version = $state(0);
	/** The query whose hits are all listed. */
	let expanded = $state('');
	let thumbs = $state<Record<string, string>>({});
	const runner = newestOnly();

	const query = $derived(searchesShots(ui.hasShotNotes, ui.binFilter.text) ? shotQuery(ui.binFilter.text, ui.shotAssetIds) : null);
	const key = $derived(query ? JSON.stringify(query) : '');
	const view = $derived(shotView({ searching: key !== '', found: found?.search ?? null, failed }));
	const hits = $derived(found?.search.hits ?? []);
	const total = $derived(found?.search.total ?? 0);
	const assets = $derived(new Map(editor.assets.map((a) => [a.id, a])));
	const stills = $derived(editor.assets.some((a) => a.streams.some((s) => s.image)));
	const line = $derived(
		view === 'failed' ? 'Couldn’t search the shot descriptions.' : noShotsLine(found?.search.assets_without_notes.count ?? 0, stills)
	);

	// Whether anybody has described anything, asked again after a change; an import of many files asks once.
	$effect(() => {
		void editor.assets;
		void version;
		let stale = false;
		const timer = setTimeout(() => {
			searchFootage(NOTES_PROBE)
				.then((f) => {
					if (!stale) ui.hasShotNotes = f.indexed_assets > 0;
				})
				.catch(() => {});
		}, SEARCH_DELAY_MS);
		return () => {
			stale = true;
			clearTimeout(timer);
		};
	});

	// Again when the words settle, the notes change, the library does, or the cut (`in_cut`).
	$effect(() => {
		const k = key;
		void version;
		void editor.assets;
		void editor.timeline;
		if (!k) {
			runner.drop();
			found = null;
			failed = false;
			return;
		}
		failed = false;
		const timer = setTimeout(() => {
			const want = expanded === k ? Infinity : FIRST_SHOTS;
			void ask(k, () => loadShots(searchFootage, JSON.parse(k) as FootageQuery, want));
		}, SEARCH_DELAY_MS);
		return () => clearTimeout(timer);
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

	async function ask(k: string, task: () => Promise<FootageSearch>) {
		try {
			const search = await runner.run(task);
			if (!search) return;
			found = { key: k, search };
			failed = false;
		} catch {
			found = null;
			failed = true;
		}
	}

	function showAll() {
		const k = key;
		if (!k) return;
		expanded = k;
		void ask(k, () => loadShots(searchFootage, JSON.parse(k) as FootageQuery, Infinity));
	}

	/** A pointer click must not leave focus on a button: a focused one swallows Space, the transport's key. */
	function release(e: MouseEvent) {
		if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
	}

	function open(hit: FootageHit) {
		ui.selectTemplate(null);
		editor.clearSelection();
		ui.sourceCue = { assetId: hit.asset_id, time: hit.start, epoch: editor.loadEpoch };
		void editor.select(hit.asset_id);
		workspace.surface('inspector', 'library');
	}

	function add(hit: FootageHit) {
		void addShot((...args) => editor.add(...args), hit, ui.time)
			.then(() => toast.success(`Added ${hit.asset_name}`))
			.catch(report);
	}

	function menu(e: MouseEvent, hit: FootageHit) {
		contextMenu.show(
			e,
			heldForPreview(
				[
					{ type: 'header', label: hit.asset_name, sub: clockRange(hit.start, hit.end) },
					{ label: 'Add at playhead', icon: 'plus', action: () => add(hit) }
				],
				editor.previewingStaged
			)
		);
	}

	/** Decode a row's picture once it is scrolled into view; `at` is its key, empty for an asset that is gone. */
	function thumbnail(at: string, assetId: string, time: number) {
		return (node: Element) => {
			// Popped out, the row is another window's: watch it with that window's observer.
			void windows.version;
			if (!at) return;
			const known = shotThumbnails.peek(at);
			if (known !== undefined) {
				if (known) thumbs[at] = known;
				return;
			}
			const watch = intersectionObserverFor(node, (entries) => {
				if (!entries.some((e) => e.isIntersecting)) return;
				watch.disconnect();
				void shotThumbnails.load(at, () => decode(() => getFrame(assetId, time, 160))).then((url) => {
					if (url) thumbs[at] = url;
				});
			});
			watch.observe(node);
			return () => watch.disconnect();
		};
	}

</script>

<span class="said" aria-live="polite">{view === 'hits' ? shotsFound(total) : view === 'hidden' ? '' : line}</span>

{#if view !== 'hidden'}
	<section aria-label="Shots" data-testid="bin-shots" class="shots">
		{#if view === 'hits'}
			<button
				type="button"
				class="head"
				aria-expanded={ui.shotsOpen}
				aria-controls={ui.shotsOpen ? 'bin-shot-list' : undefined}
				aria-label="Shots, {total} found"
				onclick={(e) => {
					release(e);
					ui.shotsOpen = !ui.shotsOpen;
				}}
			>
				<SectionHead label="Shots" as="span">
					<span class="count" data-testid="shots-count">{total}</span>
					<Icon n={ui.shotsOpen ? 'chevron-up' : 'chevron-down'} s={14} color="var(--text-muted)" />
				</SectionHead>
			</button>
			{#if ui.shotsOpen}
				<ul id="bin-shot-list">
					{#each hits as hit (hitKey(hit))}
						{const chips = $derived(rowChips(hit.tags.map((value) => ({ value }))))}
						{const assetId = $derived(hit.asset_id)}
						{const time = $derived(shotMiddle(hit))}
						{const path = $derived(assets.get(assetId)?.path)}
						{const at = $derived(path ? shotKey(path, hit) : '')}
						<li class="shot" oncontextmenu={(e) => menu(e, hit)}>
							<button
								type="button"
								class="row"
								data-testid="shot-hit"
								{@attach fromAction(tip, () => ({ text: hit.description, detail: 'Click to look at it in the Inspector · right-click for actions' }))}
								onclick={(e) => {
									release(e);
									open(hit);
								}}
							>
								<span class="thumb" style="background:{VIDEO_THUMB_BG}" {@attach thumbnail(at, assetId, time)}>
									{#if thumbs[at]}
										<img src={thumbs[at]} alt="" draggable="false" />
									{:else}
										<Icon n="video" s={14} />
									{/if}
								</span>
								<span class="desc">{hit.description}</span>
								<span class="meta">
									<span class="range">{clockRange(hit.start, hit.end)}</span>
									<span class="name">{hit.asset_name}</span>
								</span>
								{#if hit.in_cut.length > 0 || chips.shown.length > 0}
									<span class="foot">
										{#if hit.in_cut.length > 0}
											<span class="incut" data-testid="shot-in-cut"><Icon n="film" s={10} />in cut</span>
										{/if}
										{#each chips.shown as tag (tag.value)}
											<TagChip {tag} compact />
										{/each}
										{#if chips.hidden > 0}<span class="more">+{chips.hidden}</span>{/if}
									</span>
								{/if}
							</button>
							<IconBtn
								class="add"
								size={24}
								pending={editor.locked}
								title={editor.previewingStaged ? { text: 'Add at playhead', detail: PREVIEW_READ_ONLY_REASON } : 'Add at playhead'}
								aria-label="Add at playhead: {hit.asset_name} {clockRange(hit.start, hit.end)}"
								data-testid="shot-add"
								onclick={(e: MouseEvent) => {
									release(e);
									add(hit);
								}}><Icon n="plus" s={14} /></IconBtn
							>
						</li>
					{/each}
				</ul>
				{#if total > hits.length}
					<div>
						<Btn
							variant="ghost"
							size="sm"
							data-testid="shots-all"
							onclick={(e: MouseEvent) => {
								release(e);
								showAll();
							}}>{showAllLabel(total)}</Btn
						>
					</div>
				{/if}
			{/if}
		{:else}
			<div class="quiet" data-testid="shots-empty">{line}</div>
		{/if}
	</section>
{/if}

<style>
	.said {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	.shots {
		display: flex;
		flex-direction: column;
		gap: 8px;
		min-width: 0;
	}
	.head {
		display: grid;
		width: 100%;
		padding: 0;
		background: transparent;
		border: none;
		border-radius: var(--radius-sm);
		cursor: pointer;
		text-align: left;
	}
	.count {
		font-size: 11px;
		color: var(--text-muted);
		font-variant-numeric: tabular-nums;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	.shot {
		position: relative;
		min-width: 0;
		container: shotrow / inline-size;
	}
	.row {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		align-items: start;
		gap: 3px 9px;
		width: 100%;
		box-sizing: border-box;
		padding: 7px;
		text-align: left;
		background: var(--surface-raised);
		border: var(--line-width) solid var(--border-subtle);
		border-radius: var(--radius-sm);
		cursor: pointer;
	}
	.thumb {
		grid-row: 1 / span 3;
		display: grid;
		place-items: center;
		width: 56px;
		height: 36px;
		overflow: hidden;
		border-radius: var(--radius-sm);
		color: color-mix(in srgb, var(--text-on-video) 80%, transparent);
	}
	.thumb img {
		width: 100%;
		height: 100%;
		object-fit: cover;
		display: block;
	}
	.desc,
	.meta,
	.foot {
		grid-column: 2;
		min-width: 0;
	}
	.desc {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
		overflow-wrap: anywhere;
		font-size: 12px;
		line-height: 1.45;
		color: var(--text-primary);
	}
	.meta {
		display: flex;
		flex-wrap: wrap;
		column-gap: 8px;
		font-size: 11px;
		line-height: 1.4;
		color: var(--text-muted);
	}
	.range {
		flex: none;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
	}
	.name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.foot {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px;
	}
	/* Narrow: the time, the name and the tags take the whole row, under the picture. */
	@container shotrow (max-width: 239px) {
		.thumb {
			grid-row: 1;
		}
		.meta,
		.foot {
			grid-column: 1 / -1;
		}
	}
	.incut {
		display: inline-flex;
		align-items: center;
		gap: 3px;
		font-size: 10px;
		color: var(--text-muted);
	}
	.more {
		font-size: 10px;
		color: var(--text-muted);
	}
	.quiet {
		font-size: 12px;
		line-height: 1.5;
		color: var(--text-muted);
	}
	/* Over the thumbnail, out of its way until the row is looked at; always there where there is no hover to look with. */
	.shot :global(.add) {
		position: absolute;
		left: 23px;
		top: 13px;
		opacity: 0;
		background: color-mix(in srgb, var(--scrim) 60%, transparent);
		--k-ink: var(--text-on-video);
	}
	.shot:hover :global(.add),
	.shot:has(:global(:focus-visible)) :global(.add) {
		opacity: 1;
	}
	@media (hover: none) {
		.shot :global(.add) {
			opacity: 1;
		}
	}
</style>

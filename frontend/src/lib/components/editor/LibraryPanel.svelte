<script lang="ts">
	// The library: everything you pull *into* the cut, behind one icon rail —
	// Media, Titles, Effects, Transitions, Motion, Audio and the Transcript. It replaces
	// the old Media | Transcript tab group. Clicking the active icon folds the
	// content away and leaves the rail alone (the panel then gives its width
	// back); clicking any icon opens it again. Which tab and whether it is folded
	// are remembered (`settings.workspaces.library`), and shared by every
	// workspace — the rail is a tool, not part of any one arrangement.
	import { onMount, untrack } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import type { DockviewApi, DockviewPanelApi } from 'dockview';
	import Icon from './Icon.svelte';
	import IconBtn from './IconBtn.svelte';
	import MediaBin from './MediaBin.svelte';
	import TitlesControls from './TitlesControls.svelte';
	import EffectsTab from './EffectsTab.svelte';
	import TransitionsTab from './TransitionsTab.svelte';
	import MotionTab from './MotionTab.svelte';
	import AudioTab from './AudioTab.svelte';
	import TranscriptPanel from './TranscriptPanel.svelte';
	import { settings } from '#lib/settings.svelte';
	import { workspace } from '#lib/workspace.svelte';
	import { editor } from '#lib/state.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { importMedia } from '#lib/import-media';
	import { contextMenu } from '#lib/context-menu.svelte';
	import type { MenuItem } from '#lib/context-menu.svelte';
	import { countLabel, filterGroups, toggleTerm } from '#lib/tag-ui';
	import { LIBRARY_MIN_OPEN_WIDTH, LIBRARY_OPEN_WIDTH, LIBRARY_RAIL_WIDTH } from '#lib/layout';
	import { LIBRARY_TAB_SPECS, stepTab, type LibraryTab } from '#lib/workspaces';
	import { tip } from '#lib/tip';

	/** The dockview panel this is mounted in, and the dock around it; absent when
	 *  rendered on its own. */
	let { panelApi, dock }: { panelApi?: DockviewPanelApi; dock?: DockviewApi } = $props();

	const tab = $derived(settings.libraryTab);
	/** The Media tab's header carries the count and the two ways in once there is something in the bin. */
	const assetCount = $derived(tab === 'media' ? editor.assets.length : 0);
	/** The assets the bin's tag filter lets through, for `MEDIA · 3 of 12`. */
	const filtered = $derived(ui.binFiltered);
	const tagged = $derived(ui.tagFilter.length > 0);
	const matching = $derived(filtered ? ui.binAssets.length : assetCount);
	const spec = $derived(LIBRARY_TAB_SPECS.find((t) => t.id === tab) ?? LIBRARY_TAB_SPECS[0]);

	// The rail can only stand alone when the library has its group to itself — a
	// layout where the user tabbed another panel in beside it keeps the rail but
	// cannot give the group's width back.
	let solo = $state(true);
	const collapsed = $derived(settings.libraryCollapsed && solo);

	/** The roving-tabindex stop: arrows move focus along the rail, Enter / Space /
	 *  a click choose. */
	let focusTab = $state<LibraryTab>(untrack(() => settings.libraryTab));
	let rail = $state<HTMLElement | null>(null);

	function pick(id: LibraryTab, e?: MouseEvent) {
		focusTab = id;
		// A pointer click should not leave focus on the rail: a focused button
		// swallows Space, so the transport shortcut would stop working. Enter /
		// Space (whose click has `detail` 0) keep it, to be navigated on.
		if (e && e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
		if (collapsed) {
			settings.setLibraryTab(id);
			settings.setLibraryCollapsed(false);
		} else if (id === tab) {
			if (solo) settings.setLibraryCollapsed(true);
		} else {
			settings.setLibraryTab(id);
		}
	}

	/** The filter button: the library's vocabulary as a menu (a group per key, then the plain tags), each row a term to
	 *  add to the filter or, when it is in it, to take off. Every term must hold. */
	function openTagFilter(e: MouseEvent) {
		const button = e.currentTarget as HTMLElement;
		const r = button.getBoundingClientRect();
		const toggle = (term: Parameters<typeof toggleTerm>[1]) => () => ui.setTagFilter(toggleTerm(ui.tagFilter, term));
		const items: MenuItem[] = [{ type: 'header', label: 'Filter by tag', sub: 'An asset must have every tag you pick' }];
		const groups = filterGroups(editor.tagVocabulary, ui.tagFilter);
		if (groups.length === 0)
			items.push({
				label: 'No tags in the library yet',
				disabled: true,
				reason: 'Right-click an asset and choose Tag…',
				action: () => {}
			});
		for (const g of groups) {
			items.push({ type: 'separator' });
			items.push({ type: 'header', label: g.title, sub: g.assets === null ? undefined : `${g.assets} ${g.assets === 1 ? 'asset' : 'assets'}` });
			for (const row of g.rows)
				items.push({ label: row.label, icon: row.active ? 'check' : undefined, meta: String(row.assets), action: toggle(row.term) });
		}
		if (tagged) {
			items.push({ type: 'separator' });
			items.push({ label: 'Clear filter', icon: 'x', action: () => ui.setTagFilter([]) });
		}
		contextMenu.show(new MouseEvent('contextmenu', { clientX: r.left, clientY: r.bottom + 2 }), items, button);
	}

	/** The header's collapse button unmounts with the content it sits in, which
	 *  would drop keyboard focus on the page; hand it to the rail's active tab,
	 *  which is what is left. (A click leaves it nowhere, as every click does.) */
	function foldFromHeader(e: MouseEvent) {
		settings.setLibraryCollapsed(true);
		if (e.detail === 0) rail?.querySelector<HTMLElement>(`[data-library-tab="${tab}"]`)?.focus();
	}

	function onRailKey(e: KeyboardEvent) {
		const by = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0;
		const next =
			e.key === 'Home'
				? LIBRARY_TAB_SPECS[0].id
				: e.key === 'End'
					? LIBRARY_TAB_SPECS[LIBRARY_TAB_SPECS.length - 1].id
					: by
						? stepTab(focusTab, by)
						: null;
		if (!next) return;
		e.preventDefault();
		focusTab = next;
		rail?.querySelector<HTMLElement>(`[data-library-tab="${next}"]`)?.focus();
	}

	// ---- the panel's own width -----------------------------------------------
	//
	// Folded, the library is exactly its rail, and the freed width goes to the
	// panels beside it. Both bounds are pinned so the sash cannot be dragged
	// open onto an empty rail; open, the minimum comes back so the content has
	// room. The header (the tab strip) is only for an open library: a 40 px
	// column has nowhere to put a "Library" tab.
	let openWidth = LIBRARY_OPEN_WIDTH;
	let wasCollapsed: boolean | null = null;

	/** The group to the right of this one, side by side with it — the one the
	 *  width this group gives up (or takes) should come from (or go to). */
	function neighbour() {
		// A library in a window of its own has no row beside it to hand width to.
		if (panelApi?.group.api.location.type === 'popout') return null;
		const box = panelApi?.group.api.boundingBox;
		if (!box || !dock) return null;
		for (const g of dock.groups) {
			const b = g.api.boundingBox;
			if (!b || g === panelApi?.group) continue;
			const beside = Math.abs(b.left - (box.left + box.width)) < 3;
			const overlaps = b.top < box.top + box.height - 3 && b.top + b.height > box.top + 3;
			if (beside && overlaps) return g;
		}
		return null;
	}

	function applyGeometry(fold: boolean) {
		const group = panelApi?.group;
		if (!panelApi || !group) return;
		// Only a fold or an unfold *in front of the user* picks a width. At mount
		// the layout already carries one, and the constraints below clamp it.
		const moved = wasCollapsed !== null && wasCollapsed !== fold;
		wasCollapsed = fold;
		// Whatever the user changed before this is still on the workspace's debounce.
		if (moved) workspace.beforeLibraryMove();
		const next = neighbour();
		const nextWidth = next?.api.width ?? 0;
		const before = panelApi.width;
		if (fold) {
			if (before > LIBRARY_RAIL_WIDTH + 8) openWidth = before;
			group.header.hidden = true;
			group.api.setConstraints({ minimumWidth: LIBRARY_RAIL_WIDTH, maximumWidth: LIBRARY_RAIL_WIDTH });
			group.api.setSize({ width: LIBRARY_RAIL_WIDTH });
		} else {
			group.header.hidden = false;
			group.api.setConstraints({ minimumWidth: LIBRARY_MIN_OPEN_WIDTH, maximumWidth: Number.MAX_SAFE_INTEGER });
			// A layout saved while the rail was folded carries a rail's width; the new
			// minimum does not widen a group that is already narrower than it.
			if (moved || (before > 0 && before < LIBRARY_MIN_OPEN_WIDTH))
				group.api.setSize({ width: Math.max(openWidth, LIBRARY_MIN_OPEN_WIDTH) });
		}
		group.relayout();
		// dockview hands freed width to the last group in the row, and takes a
		// widened group's from there too; the panel next door is the one that
		// should move. (Also when a layout restored with the wrong width for the
		// rail's state — a workspace saved folded, opened unfolded — is corrected.)
		if (next) {
			const width = panelApi.width;
			const delta = before - width;
			if (delta !== 0) next.api.setSize({ width: nextWidth + delta });
		}
		// Folding is the `collapsed` setting at work, not the user rearranging the
		// workspace: do not let it be written down as one.
		if (moved) workspace.afterLibraryMove();
	}

	$effect(() => {
		const fold = collapsed;
		untrack(() => applyGeometry(fold));
	});

	onMount(() => {
		if (!panelApi) return;
		const subs: Array<{ dispose(): void }> = [];
		let watching: unknown = null;
		// A window of its own is its own width to fill: the rail cannot fold there, and a
		// workspace that remembers it folded must not show a 40 px rail in a big window.
		const alone = (group: DockviewPanelApi['group']) => group.panels.length <= 1 && group.api.location.type !== 'popout';
		const watch = () => {
			const group = panelApi.group;
			solo = alone(group);
			if (watching === group) return;
			watching = group;
			for (const s of subs.splice(0)) s.dispose();
			const recount = () => (solo = alone(group));
			subs.push(
				group.model.onDidAddPanel(recount),
				group.model.onDidRemovePanel(recount),
				group.api.onDidLocationChange(recount)
			);
		};
		watch();
		subs.push(panelApi.onDidGroupChange(() => watch()));
		return () => {
			for (const s of subs.splice(0)) s.dispose();
		};
	});
</script>

<div style="flex:1;min-width:0;min-height:0;display:flex;background:var(--surface-panel);overflow:hidden">
	<div
		bind:this={rail}
		role="tablist"
		aria-orientation="vertical"
		aria-label="Library"
		tabindex="-1"
		onkeydown={onRailKey}
		style="width:{LIBRARY_RAIL_WIDTH}px;flex:none;display:flex;flex-direction:column;align-items:center;gap:2px;padding:6px 0;background:var(--surface-app);border-right:var(--line-width) solid var(--border-default);overflow-y:auto;overflow-x:hidden"
	>
		{#each LIBRARY_TAB_SPECS as t (t.id)}
			{const open = $derived(!collapsed && t.id === tab)}
			<button
				class="k-ibtn"
				role="tab"
				id="library-tab-{t.id}"
				data-library-tab={t.id}
				data-tone="quiet"
				data-current={t.id === tab ? '' : undefined}
				aria-selected={open}
				aria-controls={open ? 'library-content' : undefined}
				aria-label={t.label}
				{@attach fromAction(tip, () => open && solo ? `${t.label} — click to collapse` : `${t.label} — ${t.hint}`)}
				tabindex={t.id === focusTab ? 0 : -1}
				onclick={(e) => pick(t.id, e)}
				onfocus={() => (focusTab = t.id)}
				style="position:relative;width:36px;height:36px;flex:none"
			>
				<Icon n={t.icon} s={18} />
			</button>
		{/each}
	</div>

	{#if !collapsed}
		<div
			id="library-content"
			role="tabpanel"
			aria-labelledby="library-tab-{tab}"
			style="flex:1;min-width:0;min-height:0;display:flex;flex-direction:column;overflow:hidden"
		>
			<div
				style="height:32px;flex:none;display:flex;align-items:center;gap:8px;padding:0 6px 0 var(--panel-pad);border-bottom:var(--line-width) solid var(--border-subtle)"
			>
				<span
					{@attach fromAction(tip, () => assetCount > 0
						? `${spec.hint}\n${filtered ? `${matching} of ${assetCount} assets match the filter` : `${assetCount} ${assetCount === 1 ? 'asset' : 'assets'} in the bin`}`
						: spec.hint)}
					style="flex:1;min-width:0;font:var(--type-overline);letter-spacing:var(--tracking-caps);text-transform:uppercase;color:var(--text-muted);white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
					>{spec.label}{#if assetCount > 0}<span data-testid="media-count" style="margin-left:6px;font-variant-numeric:tabular-nums;text-transform:none">· {countLabel(matching, assetCount, filtered)}</span>{/if}</span
				>
				{#if assetCount > 0}
					{#if editor.importing}
						<span style="display:inline-flex;align-items:center;gap:5px">
							{#if editor.importProgress !== null}
								<span
									style="font-family:var(--font-mono);font-size:var(--text-xs);color:var(--text-muted)"
									{@attach fromAction(tip, () => 'Stitching a 360 lens pair')}>{Math.round(editor.importProgress * 100)}%</span
								>
							{/if}
							<span class="kerf-spin" style="color:var(--kerf-400)"><Icon n="loader" s={14} /></span>
							<IconBtn
								title={editor.stoppingImport ? 'Stopping…' : 'Stop importing'}
								size={24}
								pending={editor.stoppingImport}
								onclick={() => void editor.stopImport()}><Icon n="x" s={14} /></IconBtn
							>
						</span>
					{:else}
						<IconBtn
							title={{ text: 'Filter by tag', detail: tagged ? `${ui.tagFilter.length === 1 ? 'One tag' : `${ui.tagFilter.length} tags`} in force` : 'Show only the assets with a tag.' }}
							size={24}
							data-on={tagged ? '' : undefined}
							data-testid="tag-filter-button"
							onclick={openTagFilter}><Icon n="tags" s={14} /></IconBtn
						>
						<IconBtn
							title={{ text: 'Compose music…', detail: 'Write a chord progression and Kerf plays it onto the timeline.' }}
							size={24}
							onclick={() => ui.openCompose()}><Icon n="music" s={14} /></IconBtn
						>
						<IconBtn
							title={{ text: 'Write a voiceover…', detail: 'Speak a script onto the timeline.' }}
							size={24}
							onclick={() => ui.openVoiceover()}><Icon n="mic" s={14} /></IconBtn
						>
						<IconBtn title={settings.tip('Import media…', 'file.import')} size={24} onclick={importMedia}
							><Icon n="plus" s={14} /></IconBtn
						>
					{/if}
				{/if}
				{#if solo}
					<IconBtn title="Collapse the library to its rail" size={24} onclick={foldFromHeader}>
						<Icon n="chevron-left" s={14} />
					</IconBtn>
				{/if}
			</div>
			{#if tab === 'media'}
				<MediaBin />
			{:else if tab === 'titles'}
				<div style="flex:1;min-height:0;overflow-y:auto;padding:var(--panel-pad)"><TitlesControls /></div>
			{:else if tab === 'effects'}
				<EffectsTab />
			{:else if tab === 'transitions'}
				<TransitionsTab />
			{:else if tab === 'motion'}
				<MotionTab />
			{:else if tab === 'audio'}
				<AudioTab />
			{:else}
				<TranscriptPanel />
			{/if}
		</div>
	{/if}
</div>

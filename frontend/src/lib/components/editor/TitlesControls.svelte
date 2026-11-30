<script lang="ts">
	// Titles, lower thirds and captions: style chips that add one at the playhead,
	// animated SVG titles (a picker of the presets, thumbnails drawn by the engine and shown as
	// images, and a custom one whose source is written in the Inspector), the library of motion
	// templates (`TemplatesSection`), the caption button (and which look it generates in), importing captions from
	// a subtitle file, and the lane's list of what is there. The library's Titles tab; the Inspector edits the
	// title that is selected and adds none.
	import Btn from './Btn.svelte';
	import IconBtn from './IconBtn.svelte';
	import Chip from './Chip.svelte';
	import CheckRow from './CheckRow.svelte';
	import Icon from './Icon.svelte';
	import Tile from './Tile.svelte';
	import TemplatesSection from './TemplatesSection.svelte';
	import { documentOf } from '#lib/realm';
	import { editor } from '#lib/state.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { CAPTION_LOOKS, TEXT_STYLES } from '#lib/style-presets';
	import {
		addAnimatedTitle,
		addCustomSvgTitle,
		addStyledTitle,
		addTextHere,
		dropCaptions,
		importCaptionFile,
		makeCaptions,
		pickSvgTitle,
		pickTitle,
		presetThumbnail
	} from '#lib/title-actions';
	import { SVG_PRESETS, svgDisplayName, svgFrame, svgTooltip } from '#lib/svg-titles';
	import {
		CAPTION_EXTENSIONS,
		CAPTION_HINT,
		IMPORT_BASES,
		NO_SOURCE_HINT,
		OFFSET_HINT,
		baseHint,
		clearHint,
		generatedCount,
		importableAssets,
		keepLinesHint,
		keepLinesOn,
		recaptionHint,
		resolveChoice
	} from '#lib/caption-import-ui';
	import { attempt } from '#lib/ops';
	import { timeDisplay } from '#lib/time-display.svelte';
	import { tip } from '#lib/tip';

	const uid = $props.id();
	/** The options row: where its window (the panel may be in a detached one) is read from. */
	let importEl = $state<HTMLElement | null>(null);

	// The list below is what is *shown* (a staged proposal while one is being
	// reviewed); every button here acts on the live cut, and so does the count of
	// captions an import or a recaption would replace.
	const overlays = $derived(editor.overlays);
	const svgOverlays = $derived(editor.svgOverlays);
	const captionCount = $derived(generatedCount(editor.liveTimeline.overlays));
	const hasCaptions = $derived(captionCount > 0);

	// ---- animated titles ---------------------------------------------------------------------
	// The picker opens under its button. A preset's thumbnail is the engine's own artwork for it, drawn for the
	// project's delivery frame and shown through an <img>: a data URL runs no script and loads nothing. It plays
	// its entrance when it appears and again when the pointer or the keyboard comes to it.
	let animatedOpen = $state(false);
	let thumbs = $state<Record<string, string>>({});
	let replays = $state<Record<string, number>>({});
	const thumbFrame = $derived(svgFrame(editor.timeline.format));

	$effect(() => {
		if (!animatedOpen) return;
		for (const p of SVG_PRESETS) {
			presetThumbnail(p.kind).then(
				(url) => (thumbs[p.kind] = url),
				() => {}
			);
		}
	});

	const replay = (kind: string) => (replays[kind] = (replays[kind] ?? 0) + 1);

	function addPreset(kind: (typeof SVG_PRESETS)[number]['kind']) {
		animatedOpen = false;
		void addAnimatedTitle(kind);
	}

	function addCustom() {
		animatedOpen = false;
		void addCustomSvgTitle();
	}

	// ---- importing captions from a subtitle file ----------------------------
	// The options row opens under the buttons; the file is picked from inside it, so
	// the timing is settled before the picker opens (the lane's menu, which has no
	// room for options, offers the same import with the timing in the label).
	let importOpen = $state(false);

	/** The assets a file can be timed to: those a clip of the cut shows. */
	const offered = $derived(importableAssets(editor.timeline, editor.assets));
	/** Until an asset is picked the selected clip's is the default. */
	const choice = $derived(
		resolveChoice(ui.captionImportBase, ui.captionImportAsset, offered, [editor.selectedClip?.asset_id])
	);
	const choiceAsset = $derived(offered.find((a) => a.id === choice.assetId));
	const lookLabel = $derived(CAPTION_LOOKS.find((c) => c.id === ui.captionStyle)?.label ?? ui.captionStyle);
	/** The delivery frame an import is laid out for: it decides whether keeping the
	 *  file's lines is on until the box is touched. */
	const frame = $derived(editor.liveTimeline.format);
	const keepLines = $derived(keepLinesOn(ui.captionImportKeepLines, ui.captionStyle, frame));

	// The tab scrolls: keep the options (and the Choose file button under them)
	// in view when they open, and when picking a clip makes them taller.
	$effect(() => {
		if (!importOpen) return;
		void choice.base;
		importEl?.scrollIntoView({ block: 'nearest' });
	});

	async function chooseFile() {
		if (await importCaptionFile(choice)) closeImport(true);
	}

	function closeImport(refocus: boolean) {
		const doc = documentOf(importEl);
		importOpen = false;
		if (refocus) doc.getElementById(`${uid}-toggle`)?.focus();
	}

	/** Escape folds the options away and hands focus back to the button that opened
	 *  them; the page's own Escape (clear the selection) does not also fire. */
	function onImportKey(e: KeyboardEvent) {
		if (e.key !== 'Escape') return;
		e.preventDefault();
		e.stopPropagation();
		closeImport(true);
	}

	/** What each plain style looks like and where it goes: the buttons draw no preview of their own. A plain title is one
	 *  line (drawtext draws a line break as a space), which the lower third's hint says, with the way to two lines. */
	const STYLE_HINTS: Record<string, string> = {
		title: 'Large bold words a little above the middle of the frame, fading in and out. One line.',
		lower_third: 'A name in a dark box at the bottom left, fading in and out. One line: for a name over a role, use the animated Lower third.',
		caption: 'A line at the bottom in a dark box, like a subtitle. One line.'
	};
	const TEXT_HINT = 'Plain words near the bottom of the frame, in the font Kerf ships. One line.';

	const fieldCss =
		'box-sizing:border-box;height:var(--control-sm);background:var(--surface-inset);border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);color:var(--text-primary);font-size:var(--text-sm);padding:0 8px';
	const fieldLabel = 'font-size:12px;color:var(--text-muted)';
</script>

<div style="font-size:12px;color:var(--text-muted);line-height:1.4;margin-bottom:10px">
	Titles sit on their own lane in the timeline, apart from the clips.
</div>
<div class="k-overline" style="margin-bottom:6px">Add text</div>
<div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(104px,1fr));gap:6px;margin-bottom:14px">
	{#each TEXT_STYLES as s (s.id)}
		<Btn size="sm" icon="plus" iconSize={12} pending={editor.locked} title={STYLE_HINTS[s.id]} onclick={() => void addStyledTitle(s)}>{s.label}</Btn>
	{/each}
	<Btn size="sm" icon="plus" iconSize={12} pending={editor.locked} title={TEXT_HINT} onclick={() => void addTextHere()}>Text</Btn>
</div>
<div class="k-overline" style="margin-bottom:6px">Animated</div>
<div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(104px,1fr));gap:6px;margin-bottom:{animatedOpen ? 6 : 14}px">
	<Btn
		size="sm"
		icon={animatedOpen ? 'chevron-up' : 'chevron-down'}
		iconSize={12}
		aria-expanded={animatedOpen}
		aria-controls="{uid}-animated"
		pending={editor.locked}
		title="Animated titles: ready-made motion, or your own SVG, drawn into the preview and the export"
		onclick={() => (animatedOpen = !animatedOpen)}>Animated</Btn
	>
</div>
{#if animatedOpen}
	<div
		id="{uid}-animated"
		role="group"
		aria-label="Animated titles"
		style="display:grid;grid-template-columns:repeat(auto-fill,minmax(104px,1fr));gap:6px;margin-bottom:14px"
	>
		{#each SVG_PRESETS as p (p.kind)}
			<Tile
				data-preset={p.kind}
				title={p.hint}
				aria-label="Add {p.label} at the playhead"
				pending={editor.locked}
				style="height:auto;flex-direction:column;align-items:stretch;gap:5px;padding:5px"
				onpointerenter={() => replay(p.kind)}
				onfocus={(e: FocusEvent) => (e.currentTarget as HTMLElement).matches(':focus-visible') && replay(p.kind)}
				onclick={() => addPreset(p.kind)}
			>
				<span
					style="display:grid;place-items:center;aspect-ratio:{thumbFrame.width} / {thumbFrame.height};overflow:hidden;border-radius:var(--radius-sm);background:var(--surface-void);pointer-events:none"
				>
					{#if thumbs[p.kind]}
						{#key replays[p.kind] ?? 0}
							<img src={thumbs[p.kind]} alt="" decoding="async" style="width:100%;height:100%;object-fit:contain;display:block" />
						{/key}
					{/if}
				</span>
				<span style="overflow:hidden;text-overflow:ellipsis">{p.label}</span>
			</Tile>
		{/each}
		<Tile
			data-preset="custom"
			title="Write your own animated SVG: starts from a small sample you edit in the Inspector"
			pending={editor.locked}
			style="height:auto;flex-direction:column;align-items:stretch;justify-content:center;gap:5px;padding:5px"
			onclick={addCustom}
		>
			<span
				style="display:grid;place-items:center;aspect-ratio:{thumbFrame.width} / {thumbFrame.height};overflow:hidden;border-radius:var(--radius-sm);border:var(--line-width) dashed var(--border-strong);color:var(--text-muted)"
			>
				<Icon n="code-xml" s={18} />
			</span>
			<span style="overflow:hidden;text-overflow:ellipsis">Custom SVG…</span>
		</Tile>
	</div>
{/if}
<TemplatesSection />
<div class="k-overline" style="margin-bottom:6px">Captions</div>
<div role="group" aria-label="Caption style" style="display:flex;align-items:center;flex-wrap:wrap;gap:5px;margin-bottom:6px">
	<span style="font-size:12px;color:var(--text-muted)">Style</span>
	{#each CAPTION_LOOKS as c (c.id)}
		<Chip pressed={ui.captionStyle === c.id} title={c.hint} onclick={() => (ui.captionStyle = c.id)}>{c.label}</Chip>
	{/each}
</div>
<div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(142px,1fr));gap:6px;margin-bottom:6px">
	<div style="display:flex;gap:4px;min-width:0">
		<Btn
			size="sm"
			pending={editor.locked}
			title={hasCaptions ? recaptionHint(captionCount) : CAPTION_HINT}
			style="flex:1;min-width:0"
			onclick={() => void makeCaptions()}
		>
			{hasCaptions ? 'Regenerate captions' : 'Generate captions'}
		</Btn>
		{#if hasCaptions}
			<IconBtn size={28} title={clearHint(captionCount)} pending={editor.locked} onclick={() => void dropCaptions()}>
				<Icon n="trash" s={14} />
			</IconBtn>
		{/if}
	</div>
	<Btn
		id="{uid}-toggle"
		size="sm"
		variant={importOpen ? 'primary' : 'secondary'}
		icon="file-text"
		aria-expanded={importOpen}
		aria-controls="{uid}-import"
		title="Caption the cut from a .srt or .ass subtitle file"
		onclick={() => (importOpen = !importOpen)}>Import</Btn
	>
</div>
<div style="margin-bottom:10px">
	<Btn size="sm" icon="mic" pending={editor.locked} title="Speak a script onto the timeline" style="width:100%" onclick={() => ui.openVoiceover()}
		>Write a voiceover…</Btn
	>
</div>
{#if importOpen}
	<!-- The Escape handler is a convenience for the fields inside; every control it
	     covers is a real button / select that Tab already reaches. -->
	<div role="presentation" onkeydown={onImportKey}>
		<div
			bind:this={importEl}
			id="{uid}-import"
			role="group"
			aria-label="Import captions"
			style="margin-bottom:8px;padding:9px 10px;border-radius:var(--radius-sm);border:var(--line-width) solid var(--border-strong);background:var(--surface-inset);display:flex;flex-direction:column;gap:7px"
		>
			<div style="font-size:12px;font-weight:600;color:var(--text-primary)">Import captions from a subtitle file</div>
			<div style="display:flex;flex-direction:column;gap:5px">
				<span style={fieldLabel}>Timing</span>
				<div role="group" aria-label="Timing" style="display:flex;gap:5px;flex-wrap:wrap">
					{#each IMPORT_BASES as b (b.id)}
						{@const unavailable = b.id === 'source' && offered.length === 0}
						<Chip pressed={choice.base === b.id} disabled={unavailable} onclick={() => (ui.captionImportBase = b.id)}>
							{b.label}
						</Chip>
					{/each}
				</div>
			</div>
			{#if choice.base === 'source'}
				<label style="display:flex;align-items:center;gap:8px">
					<span style="{fieldLabel};flex:none">Clip</span>
					<select
						class="k-select"
						value={choice.assetId ?? ''}
						onchange={(e) => (ui.captionImportAsset = e.currentTarget.value)}
						style="flex:1"
					>
						{#each offered as a (a.id)}
							<option value={a.id}>{a.label}{a.clips > 1 ? ` · ${a.clips} clips` : ''}</option>
						{/each}
					</select>
				</label>
			{/if}
			<div style="font-size:12px;color:var(--text-muted);line-height:1.4">
				{offered.length === 0 ? NO_SOURCE_HINT : baseHint(choice, choiceAsset?.label)}
			</div>
			<CheckRow
				checked={keepLines}
				disabled={ui.captionStyle !== 'lines'}
				onchange={(e) => (ui.captionImportKeepLines = e.currentTarget.checked)}
			>
				Keep the file's lines
			</CheckRow>
			<div style="font-size:12px;color:var(--text-muted);line-height:1.4;margin:-4px 0 0 24px">
				{keepLinesHint(ui.captionStyle, keepLines, frame)}
			</div>
			<label style="display:flex;align-items:center;gap:8px">
				<span style="{fieldLabel};flex:none">Shift times</span>
				<input
					type="number"
					step="0.1"
					bind:value={ui.captionImportOffset}
					placeholder="0"
					aria-label="Shift every time in the file by this many seconds"
					style="{fieldCss};width:84px;min-width:0"
				/>
				<span style={fieldLabel}>seconds</span>
			</label>
			<div style="font-size:12px;color:var(--text-muted);line-height:1.4">{OFFSET_HINT}</div>
			<div style="font-size:12px;color:var(--text-muted);line-height:1.4">
				Look: <span style="color:var(--text-secondary)">{lookLabel}</span>, from Caption style above. Fonts, colors and
				positions in the file are ignored. {captionCount > 0
					? `The ${captionCount} caption${captionCount === 1 ? '' : 's'} already on the cut will be replaced.`
					: ''}
			</div>
			<div style="display:flex;align-items:center;gap:7px;flex-wrap:wrap">
				<Btn size="sm" variant="primary" icon="file-text" pending={editor.locked} onclick={() => void chooseFile()}
					>Choose file…</Btn
				>
				<Btn size="sm" variant="ghost" onclick={() => closeImport(true)}>Cancel</Btn>
				<span style="font-size:12px;color:var(--text-muted)"
					>{CAPTION_EXTENSIONS.map((e) => `.${e}`).join(' ')}</span
				>
			</div>
		</div>
	</div>
{/if}
<div class="k-overline" style="margin:4px 0 6px">On the cut{overlays.length + svgOverlays.length > 0 ? ` · ${overlays.length + svgOverlays.length}` : ''}</div>
{#if overlays.length === 0 && svgOverlays.length === 0}
	<div style="font-size:12px;color:var(--text-muted);line-height:1.4">
		No titles or captions yet. Add text, caption the whole cut from the transcripts of the clips on
		the timeline (captions land on the words that survived your edit), or import a subtitle file.
	</div>
{/if}
{#each overlays as o (o.id)}
	<div style="display:flex;align-items:center;gap:6px;padding:3px 0">
		<button
			onclick={() => pickTitle(o)}
			aria-pressed={editor.selectedOverlayId === o.id}
			style="flex:1;min-width:0;display:flex;align-items:center;gap:8px;background:transparent;border:none;cursor:pointer;text-align:left;color:{editor.selectedOverlayId === o.id ? 'var(--kerf-300)' : 'var(--text-secondary)'};padding:4px 0"
		>
			<span style="flex:1;min-width:0;font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
				>{o.text || '(empty)'}</span
			>
			<span style="font-family:var(--font-mono);font-size:12px;color:var(--text-muted);font-variant-numeric:tabular-nums">{timeDisplay.fmt(o.start)}</span>
		</button>
		<IconBtn
			size={28}
			data-tone="quiet"
			title={`Remove ${o.text ? `“${o.text}”` : 'this title'}`}
			pending={editor.locked}
			onclick={() => void attempt(() => editor.removeOverlay(o.id))}><Icon n="x" s={14} /></IconBtn
		>
	</div>
{/each}
{#each svgOverlays as o (o.id)}
	{@const picked = editor.selectedSvgOverlayId === o.id}
	<div data-kind="svg" style="display:flex;align-items:center;gap:6px;padding:3px 0">
		<button
			onclick={() => pickSvgTitle(o)}
			aria-pressed={picked}
			use:tip={svgTooltip(o)}
			style="flex:1;min-width:0;display:flex;align-items:center;gap:8px;background:transparent;border:none;cursor:pointer;text-align:left;color:{picked ? 'var(--kerf-300)' : 'var(--text-secondary)'};padding:4px 0"
		>
			<Icon n="orbit" s={12} />
			<span style="flex:1;min-width:0;font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{svgDisplayName(o)}</span>
			<span style="font-family:var(--font-mono);font-size:12px;color:var(--text-muted);font-variant-numeric:tabular-nums">{timeDisplay.fmt(o.start)}</span>
		</button>
		<IconBtn
			size={28}
			data-tone="quiet"
			title={`Remove ${svgDisplayName(o) ? `“${svgDisplayName(o)}”` : 'this animated title'}`}
			pending={editor.locked}
			onclick={() => void attempt(() => editor.removeSvgOverlay(o.id))}><Icon n="x" s={14} /></IconBtn
		>
	</div>
{/each}

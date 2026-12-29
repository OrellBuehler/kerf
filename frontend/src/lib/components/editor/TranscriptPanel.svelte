<script lang="ts">
	// The transcript as text you edit. Click a word to move the playhead to it; drag, or Shift-click, to select a run of
	// words (a line without word times is one piece); Delete or × cuts the selection from the timeline as one revision,
	// and a stretch that is gone reads struck through; Restore (or its key) puts the selection's cut words back where they
	// were cut, as one revision too — the cut's toast and Undo bring a cut back as well. A restore is told the track a cut
	// made here was made on (the engine cannot always tell it, and a cut made elsewhere that it cannot tell is refused with
	// a sentence on the button), and says so when a linked clip at the cut's edge grew by more than it had.
	// The list is one tab stop: the arrows move through it (Shift extends), Enter moves the playhead to the selection,
	// Escape lets go. A filter narrows the lines, speakers label and filter
	// them, and the selection is drawn on the timeline (`ui.transcriptSpans`). Empty, it says which of five reasons
	// applies. The rules are `transcript-select.ts`; this draws them.
	import { tick } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import Icon from './Icon.svelte';
	import Btn from './Btn.svelte';
	import SectionHead from './SectionHead.svelte';
	import EmptyState from './EmptyState.svelte';
	import ProgressBar from './ProgressBar.svelte';
	import IconBtn from './IconBtn.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { settings } from '#lib/settings.svelte';
	import { contextMenu } from '#lib/context-menu.svelte';
	import { transcriptMenu } from '#lib/transcript-menu';
	import { sourceLimits } from '#lib/trim-tools';
	import type { Timeline } from '#lib/types';
	import { editor, PreviewReadOnly } from '#lib/state.svelte';
	import { mediaStatus } from '#lib/media-status.svelte';
	import { toast } from '#lib/notifications.svelte';
	import { exportTranscriptSrt, holdForPreview, report } from '#lib/ops';
	import { failure } from '#lib/failure-copy';
	import { copyText } from '#lib/clipboard';
	import { undoAction } from '#lib/undo-guard';
	import { beginDrag } from '#lib/drag';
	import { documentOf } from '#lib/realm';
	import { MAX_EDITS } from '#lib/batch-edits';
	import { activeLineIndex, fmtClock, speakersOf, transcriptLines } from '#lib/transcript';
	import {
		batchReason,
		cutTrack,
		filterTranscript,
		goneTokens,
		indexClips,
		layoutTranscript,
		listIntent,
		moveSelection,
		onTimeline,
		planCut,
		planRestoreWords,
		quoted,
		rememberCuts,
		restoreReason,
		revisionStamp,
		selectedTokens,
		tokenText,
		wholeLine,
		type TxCursor,
		type TxSelection
	} from '#lib/transcript-select';
	import { tip } from '#lib/tip';

	const segments = $derived(editor.selectedMetadata?.analysis?.transcript ?? []);
	const assetId = $derived(editor.selectedAssetId);
	const tracks = $derived(editor.timeline.tracks);
	const txLines = $derived(transcriptLines(segments, assetId, tracks));
	const layout = $derived(layoutTranscript(segments));
	/** The asset's clips, read once per timeline for everything below that looks them up. */
	const clipIndex = $derived(indexClips(assetId, tracks));
	const gone = $derived(goneTokens(layout, clipIndex));
	const activeTx = $derived(activeLineIndex(txLines, ui.time));
	const speakers = $derived(speakersOf(segments));
	let speakerFilter = $state<string | null>(null);
	$effect(() => {
		if (speakerFilter && !speakers.includes(speakerFilter)) speakerFilter = null;
	});
	let query = $state('');
	const filter = $derived(filterTranscript(segments, query));
	/** The lines on screen, in order. */
	const shown = $derived(
		txLines.flatMap((l, i) => ((!speakerFilter || l.speaker === speakerFilter) && (!filter || filter.lines.has(i)) ? [i] : []))
	);
	const shownSet = $derived(new Set(shown));

	let sel = $state<TxSelection | null>(null);
	/** The line the keyboard is on: the list's one tab stop. */
	let cursor = $state<number | null>(null);
	const picked = $derived(selectedTokens(sel, layout, shownSet));
	/** The selection's ends: a token on a line shown is selected when it lies between them. */
	const selLo = $derived(sel ? Math.min(sel.anchor, sel.focus) : -1);
	const selHi = $derived(sel ? Math.max(sel.anchor, sel.focus) : -2);
	/** The project's current revision (`revisionStamp`: its number is reused after an undo): a cut made here is remembered
	 *  against the revision it left (`CutMemo`). */
	const currentRev = () => revisionStamp(editor.history);
	/** The track a stretch was cut on, when a cut made here took it and nothing has been edited since. */
	const trackOf = (from: number, to: number) => (assetId ? cutTrack(ui.transcriptCuts, currentRev(), assetId, from, to) : undefined);
	const plan = $derived(picked.length ? planCut(layout, picked, gone, clipIndex) : null);
	/** The cut words of the selection and what putting them back takes, worked out cheaply (no question to the engine). */
	const restorable = $derived(picked.length ? planRestoreWords(layout, picked, gone, clipIndex, assetId, undefined, trackOf) : null);
	/** The selection once it has stopped changing: the engine is asked about it only then, not at every move of a drag
	 *  (each question is a whole edit of a copy of the cut). */
	let settled = $state<readonly number[]>([]);
	$effect(() => {
		const now = picked;
		if (now.length === 0) {
			settled = now;
			return;
		}
		const timer = setTimeout(() => (settled = now), 150);
		return () => clearTimeout(timer);
	});
	const settledNow = $derived(settled.length === picked.length && settled.every((t, i) => t === picked[i]));
	/** The restore with every op tried on a copy of the cut: `refused` is the engine's own reason, in time for the button
	 *  to say it before it is pressed. */
	const restoreChecked = $derived.by(() =>
		settledNow && restorable && restorable.ops.length > 0 ? planRestoreWords(layout, picked, gone, clipIndex, assetId, restoreCheck(), trackOf) : null
	);
	const restoreOffer = $derived(restoreChecked ?? restorable);
	const restoreWhy = $derived(
		restoreOffer?.tooMany ? `One edit restores at most ${MAX_EDITS} stretches of the cut: select less` : (restoreChecked?.refused ?? null)
	);
	/** What the engine would refuse a struck line's ↺ with, asked when the pointer or the focus reaches it — not of every
	 *  struck line at every change of the cut (each is a whole edit of a copy of it). */
	let asked = $state<{ line: number; rev: string | null; why: string | null } | null>(null);
	function askLine(line: number, [t0, t1]: [number, number]) {
		const rev = currentRev();
		if (asked && asked.line === line && asked.rev === rev) return;
		const p = planRestoreWords(layout, range([t0, t1]), gone, clipIndex, assetId, restoreCheck(), trackOf);
		asked = { line, rev, why: p.tooMany ? `One edit restores at most ${MAX_EDITS} stretches of the cut: select less` : p.refused };
	}
	const lineWhy = (line: number) => (asked && asked.line === line && asked.rev === currentRev() ? asked.why : null);
	const lineGone = $derived(layout.lines.map(([a, b]) => gone.slice(a, b + 1).every(Boolean)));
	const tabLine = $derived(
		cursor !== null && shownSet.has(cursor) ? cursor : activeTx >= 0 && shownSet.has(activeTx) ? activeTx : (shown[0] ?? null)
	);

	// A new transcript (another asset, or its words re-timed) is new text: what was selected in the old one goes.
	$effect(() => {
		void layout;
		void assetId;
		sel = null;
		cursor = null;
	});
	// The timeline draws the selection; when it goes, or this panel does, so does the drawing.
	$effect(() => {
		ui.transcriptSpans = plan?.spans ?? [];
	});
	$effect(() => () => {
		ui.transcriptSpans = [];
	});

	const uid = $props.id();
	const cutSelectionTip = $derived(settings.tip('Cut the selection', 'edit.delete'));
	const restoreSelectionTip = $derived(settings.tip('Restore the cut words', 'edit.restoreWords', 'One edit; the cut closes again, its linked sound with it'));
	/** A struck line: cut from the timeline, and put back with Restore (a trim is not the cut undone) or with Undo while
	 *  the cut is the last edit. */
	const struckTip = $derived.by(() => {
		const keys = settings.shortcut('edit.undo');
		return { text: 'Not on the timeline', detail: `Restore puts it back; so does Undo${keys ? ` (${keys})` : ''}, right after a cut` };
	});

	let list = $state<HTMLElement | null>(null);
	let scroller = $state<HTMLElement | null>(null);
	let refining = $state(false);

	async function labelSpeakers() {
		const id = editor.selectedAssetId;
		if (!id || ui.analyzing) return;
		refining = true;
		try {
			const n = await ui.refineTranscript(id);
			if (n !== null) toast(n > 1 ? `${n} speakers labelled` : 'One speaker found');
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		} finally {
			refining = false;
		}
	}

	// ---- playing and cutting -----------------------------------------------------------------------------------

	/** Move the playhead to a token: the start of the part of it the timeline shows. */
	function seekToken(t: number) {
		const at = onTimeline(layout.tokens[t], assetId, tracks);
		if (at) ui.seek(at.at, { snap: 'up', end: Math.max(at.at, at.end) });
	}

	/** The line element the keyboard is on (or `line`). */
	const lineEl = (line: number | null) => (line === null ? null : (list?.querySelector<HTMLElement>(`[data-line="${line}"]`) ?? null));

	/** The panel's buttons never take the focus from a press: the list keeps it, so Space still plays and Delete still cuts
	 *  what is selected — a button that kept it would be pressed again by Space, also after a press slid off it (no click),
	 *  and one that gave it up would hand the next Delete or arrow to the timeline. */
	function keepFocusInList(e: MouseEvent) {
		e.preventDefault();
		((e.currentTarget as Element).closest<HTMLElement>('[role="option"]') ?? lineEl(tabLine))?.focus({ preventScroll: true });
	}

	/** After the bar's button was pressed from the keys (the bar goes with the selection, and the focus with it), the list
	 *  has the focus again — unless the user went elsewhere while the edit ran (the filter, say). */
	async function backToList(e: MouseEvent) {
		if (e.detail !== 0) return;
		await tick();
		const at = list ? documentOf(list).activeElement : null;
		if (at && at !== documentOf(list).body) return;
		lineEl(tabLine)?.focus({ preventScroll: true });
	}

	/** Enter: the playhead to the start of the selection that is still on the timeline, or of the keyboard's line. */
	function seekSelection() {
		const from = picked.length ? picked : tabLine !== null ? range(layout.lines[tabLine]) : [];
		const t = from.find((t) => !gone[t]);
		if (t !== undefined) seekToken(t);
	}

	const range = ([a, b]: [number, number]) => Array.from({ length: b - a + 1 }, (_, i) => a + i);
	const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

	/** Cut `tokens` from the timeline: one revision, whatever it touches. */
	async function cut(tokens: readonly number[]) {
		if (holdForPreview() || editor.busy) return;
		const p = planCut(layout, tokens, gone, clipIndex);
		if (p.ops.length === 0) {
			toast.info(tokens.length ? 'That is already cut from the timeline' : 'Select words to cut them', { id: 'transcript-cut', duration: 1800 });
			return;
		}
		if (p.locked.length) {
			report(new Error(`Cutting the selection failed — ${p.locked.join(', ')} ${p.locked.length === 1 ? 'is' : 'are'} locked`));
			return;
		}
		if (p.tooMany) {
			report(
				new Error(`Cutting the selection failed — it runs over ${p.ops.length} pieces of the cut and one edit cuts at most ${MAX_EDITS}: select less`)
			);
			return;
		}
		try {
			const before = currentRev();
			await editor.applyEdits(p.ops, p.label);
			ui.transcriptCuts = rememberCuts(ui.transcriptCuts, before, currentRev(), assetId, p.cuts);
			sel = null;
			toast(`Cut ${plural(p.words, 'word')} from the timeline`, { action: undoAction() });
		} catch (e) {
			report(e instanceof PreviewReadOnly ? e : new Error(failure('Cutting the selection failed', batchReason(e))));
		}
	}

	/** What the engine is asked about a restore: a copy of the cut as it is now, and how far each asset's footage reaches. */
	const restoreCheck = () => ({ timeline: $state.snapshot(editor.timeline) as Timeline, footage: sourceLimits(editor.assets) });

	/** Put the cut words of `tokens` back on the timeline: one revision, whatever it touches. */
	async function restore(tokens: readonly number[]) {
		if (holdForPreview() || editor.busy) return;
		const p = planRestoreWords(layout, tokens, gone, clipIndex, assetId, restoreCheck(), trackOf);
		if (p.ops.length === 0) {
			toast.info(tokens.length ? 'None of that is cut from the timeline' : 'Select cut words to restore them', { id: 'transcript-restore', duration: 1800 });
			return;
		}
		if (p.tooMany) {
			report(
				new Error(`Restoring the selection failed — it runs over ${p.ops.length} stretches of the cut and one edit restores at most ${MAX_EDITS}: select less`)
			);
			return;
		}
		if (p.refused) {
			report(new Error(failure('Restoring the selection failed', p.refused)));
			return;
		}
		try {
			const before = currentRev();
			const results = await editor.applyEdits(p.ops, p.label);
			ui.transcriptCuts = rememberCuts(ui.transcriptCuts, before, currentRev(), assetId, []);
			sel = null;
			// A linked clip that was shorter than the clip at the cut's edge grew by as much as the clip did: the
			// engine cannot know how much it had, so it says so, once.
			const grown = results.some((r) => ((r as { edge_partners?: unknown[] } | null)?.edge_partners?.length ?? 0) > 0);
			toast(
				grown
					? `Restored ${plural(p.words, 'word')} to the timeline — a linked clip at the cut's edge grew by the same amount, which may be more than it had`
					: `Restored ${plural(p.words, 'word')} to the timeline`,
				{ action: undoAction() }
			);
		} catch (e) {
			report(e instanceof PreviewReadOnly ? e : new Error(failure('Restoring the selection failed', restoreReason(e))));
		}
	}

	// The key reaches the panel from the timeline too, where the selection is drawn (`edit.restoreWords`).
	$effect(() => {
		const mine = () => void restore(picked);
		ui.restoreTranscriptWords = mine;
		return () => {
			if (ui.restoreTranscriptWords === mine) ui.restoreTranscriptWords = null;
		};
	});

	// ---- the keyboard ------------------------------------------------------------------------------------------

	async function moveTo(next: TxCursor) {
		sel = next.sel;
		cursor = next.line;
		await tick();
		if (next.line === null || !list) return;
		list.querySelector<HTMLElement>(`[data-line="${next.line}"]`)?.focus({ preventScroll: true });
		const end = next.sel ? list.querySelector<HTMLElement>(`[data-tok="${next.sel.focus}"]`) : null;
		(end ?? list.querySelector<HTMLElement>(`[data-line="${next.line}"]`))?.scrollIntoView({ block: 'nearest' });
	}

	function onListKey(e: KeyboardEvent) {
		if (e.defaultPrevented) return;
		const intent = listIntent(e, settings.actionFor(e));
		if (!intent) return;
		switch (intent.kind) {
			case 'clear':
				if (!sel) return;
				sel = null;
				break;
			case 'cut':
				if (!e.repeat) void cut(picked);
				break;
			case 'restore':
				if (!e.repeat) void restore(picked);
				break;
			case 'copy': {
				// With nothing selected there is nothing to copy — and the key is still the list's, not the timeline's.
				const text = tokenText(layout, picked);
				if (text) copyText(text, 'Transcript text');
				break;
			}
			case 'seek':
				seekSelection();
				break;
			default:
				void moveTo(moveSelection({ sel, line: tabLine }, intent, layout, shown));
		}
		e.preventDefault();
		e.stopPropagation();
	}

	function onFilterKey(e: KeyboardEvent) {
		if (e.key === 'Escape' && query) {
			e.preventDefault();
			e.stopPropagation();
			setQuery('');
		} else if (e.key === 'ArrowDown' && tabLine !== null) {
			// Down from the filter goes to the lines it left.
			e.preventDefault();
			void moveTo({ sel, line: tabLine });
		}
	}

	function setQuery(q: string) {
		query = q;
		sel = null;
	}

	// ---- the pointer -------------------------------------------------------------------------------------------

	type Hit = { tok: number } | { line: number };

	function hitOf(el: Element | null): Hit | null {
		if (!list || !el || !list.contains(el)) return null;
		const tok = el.closest<HTMLElement>('[data-tok]');
		if (tok) return { tok: Number(tok.dataset.tok) };
		const line = el.closest<HTMLElement>('[data-line]');
		return line ? { line: Number(line.dataset.line) } : null;
	}

	const hitAt = (x: number, y: number) => (list ? hitOf(documentOf(list).elementFromPoint(x, y)) : null);

	/** A drag near the top or bottom of the list scrolls it. */
	function edgeScroll(y: number) {
		if (!scroller) return;
		const r = scroller.getBoundingClientRect();
		if (y < r.top + 24) scroller.scrollTop -= 16;
		else if (y > r.bottom - 24) scroller.scrollTop += 16;
	}

	/** Press a word to select it (and move the playhead to it, if the press is a click), a line's time to select the line; drag to
	 *  run the selection to where the pointer goes, Shift to extend it. Escape, a cancelled pointer or the window losing
	 *  focus put back the selection there was (`beginDrag`); nothing is edited until Delete. */
	function onPointerDown(e: PointerEvent) {
		if (e.button !== 0 || !(e.target instanceof Element) || e.target.closest('button')) return;
		const hit = hitOf(e.target);
		if (!hit) return;
		const before = sel;
		const byLine = 'line' in hit;
		const line = byLine ? hit.line : layout.tokens[hit.tok].line;
		const [first, last] = layout.lines[line];
		const extending = e.shiftKey && sel !== null;
		let anchor = extending ? sel!.anchor : byLine ? first : hit.tok;
		const pressed = byLine ? (extending && first < anchor ? first : last) : hit.tok;
		sel = { anchor, focus: pressed };
		cursor = line;
		let moved = false;
		beginDrag(e, {
			move(ev) {
				edgeScroll(ev.clientY);
				const h = hitAt(ev.clientX, ev.clientY);
				if (!h) return;
				const l = 'tok' in h ? layout.tokens[h.tok].line : h.line;
				if (!shownSet.has(l)) return;
				const t = 'tok' in h ? h.tok : l >= line ? layout.lines[l][1] : layout.lines[l][0];
				// A line pressed by its time stays whole whichever way the drag goes.
				if (byLine && !extending) anchor = t < first ? last : first;
				if (sel && t === sel.focus && anchor === sel.anchor) return;
				moved = true;
				sel = { anchor, focus: t };
				cursor = l;
			},
			commit() {
				if (!moved && !extending) seekToken(byLine ? (range([first, last]).find((t) => !gone[t]) ?? first) : pressed);
			},
			abandon() {
				sel = before;
			}
		});
	}

	/** The menu of the selection: a right-click inside it keeps it, one outside takes the word (or the line's time) under
	 *  the pointer first, as a click would. */
	function onContextMenu(e: MouseEvent) {
		if (!(e.target instanceof Element) || e.target.closest('button')) return;
		const hit = hitOf(e.target);
		if (!hit) return;
		let tokens: readonly number[] = picked;
		const line = 'tok' in hit ? layout.tokens[hit.tok].line : hit.line;
		if ('tok' in hit ? !picked.includes(hit.tok) : !picked.some((t) => layout.tokens[t].line === line)) {
			const next = 'tok' in hit ? { anchor: hit.tok, focus: hit.tok } : wholeLine(layout, line);
			sel = next;
			tokens = selectedTokens(next, layout, shownSet);
		}
		cursor = line;
		const cutPlan = planCut(layout, tokens, gone, clipIndex);
		const put = planRestoreWords(layout, tokens, gone, clipIndex, assetId, restoreCheck(), trackOf);
		const cutRefused = cutPlan.locked.length
			? `${cutPlan.locked.join(', ')} ${cutPlan.locked.length === 1 ? 'is' : 'are'} locked`
			: cutPlan.tooMany
				? `One edit cuts at most ${MAX_EDITS} pieces: select less`
				: null;
		const restoreRefused = put.tooMany ? `One edit restores at most ${MAX_EDITS} stretches of the cut: select less` : put.refused;
		contextMenu.show(
			e,
			transcriptMenu(
				{
					cutWords: cutPlan.ops.length > 0 ? cutPlan.words : 0,
					cutRefused,
					restoreWords: put.ops.length > 0 ? put.words : 0,
					restoreRefused,
					copyable: tokenText(layout, tokens) !== '',
					key: (id) => settings.shortcut(id as Parameters<typeof settings.shortcut>[0]),
					previewing: editor.previewingStaged
				},
				{
					cut: () => void cut(tokens),
					restore: () => void restore(tokens),
					copy: () => copyText(tokenText(layout, tokens), 'Transcript text')
				}
			)
		);
	}

	function onDoubleClick(e: MouseEvent) {
		const hit = hitAt(e.clientX, e.clientY);
		if (!hit) return;
		const line = 'tok' in hit ? layout.tokens[hit.tok].line : hit.line;
		sel = wholeLine(layout, line);
		cursor = line;
	}

	function onFocusIn(e: FocusEvent) {
		const line = (e.target as Element | null)?.closest<HTMLElement>('[data-line]');
		if (line) cursor = Number(line.dataset.line);
	}

	// ---- what the panel says -----------------------------------------------------------------------------------

	const countLabel = $derived(
		shown.length === txLines.length ? plural(txLines.length, 'line') : `${shown.length} of ${plural(txLines.length, 'line')}`
	);
	const selectionLabel = $derived.by(() => {
		if (!picked.length) return '';
		const words = picked.reduce((n, t) => n + layout.tokens[t].to - layout.tokens[t].from, 0);
		if (!plan || plan.words === 0) return `${plural(words, 'word')}, cut`;
		const back = restorable && restorable.words > 0 ? ` · ${restorable.words} cut` : '';
		return `${plural(plan.words, 'word')} · ${plan.seconds.toFixed(1)} s${back}`;
	});

	/** What the empty transcript panel should say and offer. An empty transcript
	 * has several quite different causes — nothing selected, no speech-to-text
	 * backend, a model still to download, analysis not run, or genuinely no
	 * speech — and telling them apart is the difference between a dead end and
	 * one click. */
	const tx = $derived.by<{ title: string; body?: string; action?: 'download' | 'analyze' | 'settings' }>(() => {
		const st = ui.transcription;
		const mb = (b?: number | null) => (b ? `${Math.round(b / 1024 / 1024)} MB` : 'a few hundred MB');
		if (ui.analyzing) {
			return { title: ui.analysisLabel ?? 'analyzing', body: ui.analysisStage?.detail ?? undefined };
		}
		if (!editor.selectedAssetId) {
			return { title: 'No media selected', body: 'Pick a clip in the Media tab of the Library to see its transcript.' };
		}
		if (st && !st.available) {
			return { title: 'Transcription unavailable', body: st.reason ?? undefined };
		}
		const transcribed = mediaStatus.done(editor.selectedAssetId, 'transcript');
		if (st && !st.enabled && !transcribed) {
			return {
				title: 'Speech-to-text is off for new imports',
				body: 'Turn it on in Settings › Analysis, or transcribe this clip by hand.',
				action: 'analyze'
			};
		}
		if (st && !st.model_ready) {
			return {
				title: 'Speech model not downloaded',
				body: `Transcription needs a speech model (${mb(st.approx_download_bytes)}). It downloads on first use, or fetch it now.`,
				action: 'download'
			};
		}
		if (!transcribed) {
			return { title: 'Not transcribed yet', body: 'Transcribe this clip to read its speech.', action: 'analyze' };
		}
		return { title: 'No speech found', body: 'This media was analyzed but no speech was detected in it.' };
	});

	const FIELD =
		'display:flex;align-items:center;gap:6px;height:26px;padding:0 6px 0 8px;background:var(--surface-inset);border:var(--line-width) solid var(--input);border-radius:var(--radius-sm)';
	const BARE = 'min-width:0;background:none;border:none;outline:none;color:var(--text-primary);font-size:12px';
</script>

<div style="flex:1;min-height:0;background:var(--surface-panel);display:flex;flex-direction:column;overflow:hidden">
	{#if txLines.length === 0}
		<div style="flex:1;overflow-y:auto;padding:var(--panel-pad)">
			<EmptyState icon="captions" title={tx.title} hint={tx.body}>
				{#if ui.analyzing}
					<div style="width:200px">
						<ProgressBar value={ui.analysisStage?.fraction ?? null} label="Transcribing" height={3} />
					</div>
				{:else if tx.action === 'download'}
					<div style="display:flex;flex-direction:column;gap:8px;align-items:center">
						<select
							value={ui.transcription?.model ?? ''}
							onchange={(e) => void ui.chooseSpeechModel((e.currentTarget as HTMLSelectElement).value)}
							disabled={!!ui.downloadingModel}
							aria-label="Speech model"
							class="k-select"
							style="color:var(--text-secondary)"
						>
							{#each ui.transcription?.models ?? [] as m (m.name)}
								<option value={m.name}
									>{m.name} · {Math.round(m.approx_bytes / 1024 / 1024)} MB{m.multilingual
										? ''
										: ' · English'}</option
								>
							{/each}
						</select>
						{#if ui.downloadingModel}
							<div style="width:200px">
								<ProgressBar value={ui.modelFraction} label="Downloading the speech model" height={3} />
							</div>
						{:else}
							<Btn size="sm" onclick={() => void ui.fetchSpeechModel(ui.transcription?.model ?? 'base')}
								>Download model</Btn
							>
						{/if}
					</div>
				{:else if tx.action === 'settings'}
					<Btn size="sm" onclick={() => settings.toggle()}>Open Settings</Btn>
				{:else if tx.action === 'analyze' && editor.selectedAssetId}
					<Btn
						size="sm"
						onclick={() =>
							void ui
								.runAnalysis(editor.selectedAssetId!, ['transcript'])
								.catch((err) => toast.error(err instanceof Error ? err.message : String(err)))}>Transcribe</Btn
					>
				{/if}
			</EmptyState>
		</div>
	{:else}
		<!-- Find, as the media bin does: part of what was said narrows the lines and marks where it is said. -->
		<div
			data-testid="transcript-toolbar"
			style="flex:none;display:flex;align-items:center;gap:6px;padding:6px var(--panel-pad);border-bottom:var(--line-width) solid var(--border-subtle)"
		>
			<div class="k-field" style="{FIELD};flex:1;min-width:0">
				<Icon n="search" s={12} color="var(--text-muted)" />
				<input
					type="search"
					value={query}
					oninput={(e) => setQuery(e.currentTarget.value)}
					onkeydown={onFilterKey}
					placeholder="Filter lines"
					aria-label="Filter the transcript by what is said"
					data-testid="transcript-filter"
					spellcheck="false"
					autocomplete="off"
					style="{BARE};flex:1"
				/>
			</div>
			<IconBtn
				size={24}
				title={{ text: 'Export .srt', detail: 'Write the transcript as a subtitle file, in this media’s own time' }}
				onclick={() => editor.selectedAssetId && void exportTranscriptSrt(editor.selectedAssetId)}
				><Icon n="download" s={14} /></IconBtn
			>
		</div>
		<div style="flex:none;display:grid;align-items:center;min-height:30px;padding:4px var(--panel-pad) 2px calc(var(--panel-pad) + 6px)">
			<SectionHead label={countLabel} rule={false}>
				{#if speakers.length > 1}
					<select
						value={speakerFilter ?? ''}
						onchange={(e) => {
							speakerFilter = (e.currentTarget as HTMLSelectElement).value || null;
							sel = null;
						}}
						aria-label="Show speaker"
						class="k-select"
						style="color:var(--text-secondary)"
					>
						<option value="">All speakers</option>
						{#each speakers as sp (sp)}
							<option value={sp}>{sp}</option>
						{/each}
					</select>
				{:else if speakers.length === 0}
					<Btn size="sm" onclick={() => void labelSpeakers()} disabled={ui.analyzing}
						>{refining ? 'Labelling speakers…' : 'Label speakers'}</Btn
					>
				{/if}
			</SectionHead>
		</div>
		<div bind:this={scroller} style="flex:1;min-height:0;overflow-y:auto;padding:4px var(--panel-pad) var(--panel-pad)">
			{#if shown.length === 0}
				<div style="display:flex;align-items:center;gap:8px;padding:8px 6px;font-size:var(--text-sm);color:var(--text-muted)">
					<span style="flex:1;min-width:0">{filter ? `No line says ${quoted(query, 32)}` : 'No line by this speaker'}</span>
					<Btn size="sm" variant="ghost" onclick={() => (filter ? setQuery('') : (speakerFilter = null))}>Show all</Btn>
				</div>
			{/if}
			<div
				bind:this={list}
				class="list"
				role="listbox"
				aria-multiselectable="true"
				aria-label="Transcript"
				tabindex="-1"
				onkeydown={onListKey}
				onpointerdown={onPointerDown}
				ondblclick={onDoubleClick}
				oncontextmenu={onContextMenu}
				onfocusin={onFocusIn}
			>
				{#each shown as i, k (i)}
					{const l = $derived(txLines[i])}
					{const [t0, t1] = $derived(layout.lines[i])}
					{const struck = $derived(lineGone[i])}
					{const lit = $derived(filter?.words.get(i))}
					{const inSel = $derived(sel !== null && t0 <= selHi && t1 >= selLo)}
					{const why = $derived(struck ? (inSel ? restoreWhy : lineWhy(i)) : null)}
					{#if speakers.length > 1 && l.speaker && (k === 0 || txLines[shown[k - 1]].speaker !== l.speaker)}
						<div class="speaker" role="presentation">{l.speaker}</div>
					{/if}
					<!-- The option is named by its time and words only: the pointer's × inside it is not part of it. -->
					<div
						class="line"
						role="option"
						aria-selected={inSel}
						aria-labelledby="{uid}-t{i} {uid}-w{i}"
						tabindex={i === tabLine ? 0 : -1}
						data-line={i}
						data-active={i === activeTx ? '' : undefined}
						data-gone={struck ? '' : undefined}
						{@attach fromAction(tip, () => struck ? struckTip : undefined)}
					>
						<span class="time" id="{uid}-t{i}">{fmtClock(l.start)}</span>
						<span class="words" id="{uid}-w{i}">
							{#each range([t0, t1]) as t (t)}
								{const tok = $derived(layout.tokens[t])}
								{const on = $derived(inSel && t >= selLo && t <= selHi)}
								<!-- The space after a word is the word's (a drag over it stays on it), and lit with it only when the
								     next word is selected too, so a selection reads as one run. -->
								<span class="tok" data-tok={t} data-sel={on ? '' : undefined} data-gone={gone[t] ? '' : undefined}
									>{#each layout.words[i].slice(tok.from, tok.to) as word, j (j)}{#if j > 0}<span class="sp" data-join=""
												>{' '}</span
											>{/if}<span class="w" data-hit={lit?.has(tok.from + j) ? '' : undefined}>{word}</span
										>{/each}{#if t < t1}<span class="sp" data-join={on && t + 1 <= selHi ? '' : undefined}>{' '}</span
										>{/if}</span
								>
							{/each}
						</span>
						{#if !struck}
							<IconBtn
								size={24}
								class="act"
								data-tone="quiet"
								tabindex={-1}
								title={inSel ? cutSelectionTip : 'Cut this line'}
								onmousedown={keepFocusInList}
								onclick={() => void cut(inSel ? picked : range([t0, t1]))}
								style="margin:-4px 0"><Icon n="x" s={12} /></IconBtn
							>
						{:else}
							<IconBtn
								size={24}
								class="act"
								data-tone="quiet"
								tabindex={-1}
								pending={editor.busy || why !== null}
								title={why ? { text: 'Cannot restore these words', detail: why } : inSel ? restoreSelectionTip : 'Restore this line'}
								onmousedown={keepFocusInList}
								onpointerenter={() => void (inSel || askLine(i, layout.lines[i]))}
								onfocus={() => void (inSel || askLine(i, layout.lines[i]))}
								onclick={() => void restore(inSel ? picked : range([t0, t1]))}
								style="margin:-4px 0"><Icon n="rotate-ccw" s={12} /></IconBtn
							>
						{/if}
					</div>
				{/each}
			</div>
		</div>
		<!-- Said as the selection changes: mounted all along, so its first words are announced too. -->
		<span class="vh" aria-live="polite" data-testid="transcript-selection-live">{selectionLabel}</span>
		{#if picked.length}
			<!-- What Delete would cut, and the ways to act on it without the keys. -->
			<div class="selbar" data-testid="transcript-selection" role="group" aria-label="Selection">
				<span style="flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{selectionLabel}</span>
				{#if plan && plan.words > 0}
					<Btn
						size="sm"
						pending={editor.busy}
						title={settings.tip('Cut the selection from the timeline', 'edit.delete', 'One edit, however many clips it runs over')}
						onmousedown={keepFocusInList}
						onclick={(e: MouseEvent) => void cut(picked).then(() => backToList(e))}>Cut</Btn
					>
				{/if}
				{#if restoreOffer && restoreOffer.ops.length > 0}
					<Btn
						size="sm"
						icon="rotate-ccw"
						pending={editor.busy || restoreWhy !== null}
						title={restoreWhy ? { text: 'Cannot restore these words', detail: restoreWhy } : restoreSelectionTip}
						onmousedown={keepFocusInList}
						onclick={(e: MouseEvent) => void restore(picked).then(() => backToList(e))}>Restore</Btn
					>
				{/if}
				<IconBtn
					size={24}
					data-tone="quiet"
					title={settings.tip('Clear the selection', 'edit.clearSelection')}
					onmousedown={keepFocusInList}
					onclick={(e: MouseEvent) => {
						sel = null;
						void backToList(e);
					}}><Icon n="x" s={12} /></IconBtn
				>
			</div>
		{/if}
	{/if}
</div>

<style>
	/* A line is lit by the pointer, and the one the playhead is in carries the accent bar: the old
	   darker block alone was easy to miss. Text on `surface-hover` is held to 4.5:1 by the contrast guard. */
	.speaker {
		font-family: var(--font-mono);
		font-size: var(--text-2xs);
		color: var(--text-muted);
		padding: 8px 8px 2px;
	}
	.list {
		display: flex;
		flex-direction: column;
		gap: 2px;
		/* The selection is the panel's own, drawn per word: the page's text selection would fight it. */
		user-select: none;
		-webkit-user-select: none;
	}
	.list:focus-visible {
		outline: none;
	}
	.line {
		display: flex;
		gap: 8px;
		align-items: flex-start;
		padding: 7px 8px 7px 6px;
		border-left: 2px solid transparent;
		border-radius: var(--radius-sm);
		cursor: pointer;
	}
	.line:hover {
		background: color-mix(in srgb, var(--surface-hover) 60%, transparent);
	}
	.line[data-active] {
		background: var(--surface-hover);
		border-left-color: var(--kerf-500);
	}
	.line:focus-visible {
		outline: var(--focus-outline);
		outline-offset: -2px;
	}
	.time {
		font-family: var(--font-mono);
		font-size: var(--text-2xs);
		color: var(--text-muted);
		flex: none;
		padding-top: 1px;
	}
	.words {
		flex: 1;
		min-width: 0;
		font-size: var(--text-sm);
		line-height: 1.45;
		color: var(--text-secondary);
	}
	.line[data-active] .words {
		color: var(--text-primary);
	}
	.tok[data-sel] {
		color: var(--text-primary);
	}
	/* A text selection's wash (`--transcript-selection`, 28 %), stronger than the timeline's `--selection-fill` (16 %), which on
	   the playhead's line — on `surface-hover` — all but vanished in Kerf Light; the contrast guard holds it as a pair of its own. */
	.tok[data-sel] .w,
	.tok[data-sel] .sp[data-join] {
		background: var(--transcript-selection);
		box-shadow:
			0 1px 0 0 var(--transcript-selection),
			0 -1px 0 0 var(--transcript-selection);
	}
	/* What is no longer on the timeline is struck through, word by word (muted unless selected: the
	   selection's wash is held to 4.5:1 for primary text only). */
	.tok[data-gone] {
		text-decoration: line-through;
	}
	.tok[data-gone]:not([data-sel]) {
		color: var(--text-muted);
	}
	/* Where the filter's words are said. */
	.w[data-hit] {
		text-decoration-line: underline;
		text-decoration-color: var(--kerf-400);
		text-decoration-thickness: 2px;
		text-underline-offset: 3px;
	}
	.tok[data-gone] .w[data-hit] {
		text-decoration-line: underline line-through;
	}
	/* The pointer's way to cut one line; the keys and the selection bar are the way without it. */
	.line :global(.act) {
		visibility: hidden;
	}
	.line:hover :global(.act),
	.line[aria-selected='true'] :global(.act),
	.line:focus-visible :global(.act) {
		visibility: visible;
	}
	/* Said to a screen reader, not shown. */
	.vh {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	.selbar {
		flex: none;
		display: flex;
		align-items: center;
		gap: 6px;
		min-height: 38px;
		padding: 5px 8px 5px 18px;
		border-top: var(--line-width) solid var(--border-subtle);
		font-size: var(--text-sm);
		color: var(--text-secondary);
	}
</style>

/* Editor chrome + playback/transport state. The chrome reflects the real
   project: which media is imported, whether analysis is running, the playhead
   and zoom. `runAnalysis` performs real analysis via kerf-core (desktop) or the
   in-browser sample backend; there is no scripted demo workflow. */

import { untrack } from 'svelte';
import { editor } from './state.svelte';
import { EMPTY_SLOT, putDraft, type DraftSlot } from './preview-draft';
import {
	cancelAnalysis,
	cancelLevels,
	cancelModelDownload,
	downloadSpeechModel,
	getLevels,
	listFonts,
	setSpeechModel,
	transcriptionStatus
} from './api';
import { audio } from './audio';
import { windows, type FrameHandle } from './windows.svelte';
import { toast } from './notifications.svelte';
import { tidyReason } from './failure-copy';
import type {
	AnalysisKind,
	AnalysisProgress,
	AudioEffect,
	AutoAnalysis,
	CaptionStyle,
	CaptionTimeBase,
	Levels,
	ModelProgress,
	MotionMode,
	PreviewDraft,
	TagFilter,
	TemplateInfo,
	TranscriptionStatus
} from './types';
import { activeRun, counterKind, failureNotice, importJobs, kindInfo, kindOfStage, missingSteps, stepCounter, stepWords, type ActiveRun, type StepCounter } from './analysis-steps';
import type { CutMemo } from './transcript-select';
import { mediaStatus } from './media-status.svelte';
import { DEFAULT_SORT, NO_FILTER, binView, filterActive, type BinFilter, type BinSort } from './bin-view';
import { filterByTags } from './tag-ui';
import { heldCue, shotPool, type SourceCue } from './shot-search';
import { isLevelsCancelled, measureRange, type MeasureStamp } from './levels-view';
import type { ExportDraft } from './export-draft';
import { remember, type ExportOutcome } from './export-outcomes';
import type { VoiceoverPrefill } from './voiceover';
import type { ComposePrefill } from './compose-form';
import type { SfxDrag } from './sfx-panel';
import type { TrimMonitor, TrimTool } from './trim-tools';
import { clipDuration } from './types';
import { ZOOM_DEFAULT, stepZoom } from './zoom';
import type { Gap } from './gaps';
import { seekTime, stepPoint, type SeekOptions } from './frames';
import { playheadInside } from './playhead-park';
import type { Look } from './looks';
import { loadMotionPath, saveMotionPath } from './motion-path';
import {
	heightOf,
	heightPx,
	loadHeights,
	loadMinimap,
	saveHeights,
	saveMinimap,
	setAll,
	setTrack,
	type HeightPreset,
	type TrackHeights
} from './track-heights';

/** How long a reveal request waits for a timeline to take it, ms. */
export const REVEAL_MS = 300;

/** A stretch of a clip's footage the transcript has selected, on the lane it plays on (`UI.transcriptSpans`). */
export interface TranscriptSpan {
	clip_id: string;
	track_id: string;
	/** Timeline seconds. */
	start: number;
	end: number;
	/** The selection is removed here (drawn in the removal tint); else the same footage plays here too. */
	cut: boolean;
}

/** The timeline's tools: select and razor, then the three that move a boundary
 *  rather than a clip (`trim-tools.ts`). */
export type Tool = 'pointer' | 'razor' | TrimTool;

/** A loudness measurement and what it was a measurement *of*. */
export interface MeasureResult {
	levels: Levels;
	/** The span measured, or `null` for the whole cut. */
	range: { start: number; end: number } | null;
	/** The project state it was taken against — to say when it has gone out of date. */
	stamp: MeasureStamp;
}

class EditorUi {
	tool = $state<Tool>('pointer');
	snap = $state(true);
	/** The frames either side of a roll / slip / slide while one is being dragged —
	 *  the timeline writes it, the Preview shows it in place of the playhead's frame,
	 *  and it is `null` the moment the gesture ends however it ends. */
	trimMonitor = $state<TrimMonitor | null>(null);
	/** What the gesture under way would write (`preview-draft.ts`), for the GPU preview to draw before it
	 *  is written, with who wrote it; empty once the gesture's edit has landed or the gesture was abandoned. */
	#draft = $state.raw<DraftSlot>(EMPTY_SLOT);
	get previewDraft(): PreviewDraft | null {
		return this.#draft.draft;
	}
	/** `owner`'s gesture would write `draft`, or (`null`) is over: only its own draft is cleared, and the
	 *  same draft again changes nothing (`putDraft`). Reads nothing a caller's effect would depend on. */
	setDraft(owner: symbol, draft: PreviewDraft | null) {
		untrack(() => {
			this.#draft = putDraft(this.#draft, owner, draft);
		});
	}
	/** The draft names what the cut no longer holds (an undo took the clip away mid-gesture): drop it,
	 *  whoever wrote it. */
	dropDraft() {
		this.#draft = EMPTY_SLOT;
	}
	playing = $state(false);
	/** The asset being dragged from the media bin, while a drag is in flight. */
	dndAsset = $state<{ id: string; kind: 'video' | 'audio'; duration: number } | null>(null);
	/** Where that drag's pointer is (client pixels), for the timeline's drop ghost. */
	dndPoint = $state<{ x: number; y: number } | null>(null);
	/** The timeline's drop handler, set while one is mounted; the bin calls it on release. */
	assetDropTarget: ((asset: { id: string; kind: 'video' | 'audio'; duration: number }, x: number, y: number) => void) | null =
		null;
	/** The sound effect being dragged out of the Sound FX panel, while a drag is in flight (it shares `dndPoint`). */
	dndSfx = $state.raw<SfxDrag | null>(null);
	/** The timeline's drop handler for it, set while one is mounted; the panel calls it on release. */
	sfxDropTarget: ((drag: SfxDrag, x: number, y: number) => void) | null = null;
	/** Whether an analysis pass is currently running. */
	analyzing = $state(false);
	/** The asset currently being analyzed (so the bin badges the right one). */
	analyzingId = $state<string | null>(null);
	/** The step analysis is on, streamed from the backend. Analysis is no longer
	 *  a few seconds of ffmpeg: the first transcription downloads a speech model
	 *  and then runs inference for minutes, so the UI names the step and shows a
	 *  real percentage wherever the backend can produce one. */
	analysisStage = $state<AnalysisProgress | null>(null);
	/** The kinds the running pass was asked for, for "step 2 of 5" — `null` when the run was left to Settings'
	 *  switches and the plan is not known here. */
	analysisPlan = $state<readonly AnalysisKind[] | null>(null);
	/** Which speech-to-text backend is available, once probed. */
	transcription = $state<TranscriptionStatus | null>(null);
	/** Set while a speech model is being fetched deliberately (not mid-analysis). */
	downloadingModel = $state<string | null>(null);
	/** 0..1 for that download. */
	modelFraction = $state(0);
	/** The latest `model-progress` report: the bytes fetched of the model, for a line under the bar. */
	modelProgress = $state<ModelProgress | null>(null);
	/** A stop has been asked for and the download has not given up yet. */
	cancellingModel = $state(false);
	/** How many assets are still queued behind the one being analyzed, so the
	 *  UI can say "2 of 5" rather than spin at an unknown length. */
	analysisQueued = $state(0);
	/** Which assets those are, in the order they run: a bin row waiting its turn says so rather than "not analyzed". */
	analysisWaiting = $state<readonly string[]>([]);
	/** Set while a stop has been asked for but the pass hasn't given up yet. */
	stoppingAnalysis = $state(false);
	/** The voiceover dialog: `null` while closed, else what it opens with. */
	voiceoverDialog = $state<{ prefill: VoiceoverPrefill | null } | null>(null);
	/** The Compose-music dialog: `null` while closed, else the piece it edits again (none: a fresh one). */
	composeDialog = $state<{ prefill: ComposePrefill | null } | null>(null);
	/** The Separate-stems dialog: `null` while closed, else the asset whose sound it splits and,
	 *  when opened from a clip, the clip the stems are laid under. */
	stemsDialog = $state<{ assetId: string; clipId: string | null } | null>(null);
	/** The tag dialog: `null` while closed, else the assets it tags and why it opened (`import`: right after an import,
	 *  where Skip and "Don't ask again" are offered; `bulk`: the bin's selection). `id` is the dialog's own number, so a
	 *  second one shown right after the first starts afresh. Opening another while one is up queues it (`#tagQueue`). */
	tagDialog = $state<{ id: number; assetIds: string[]; mode: 'import' | 'bulk' } | null>(null);
	#tagQueue: { assetIds: string[]; mode: 'import' | 'bulk' }[] = [];
	#tagDialogs = 0;
	/** The bin's tag filter: every term must hold (`tagsMatch`). Empty: the bin shows everything. */
	tagFilter = $state<TagFilter[]>([]);
	/** The bin's own filter (a kind, a property, part of a name, a range of dates) and its order (`bin-view.ts`). */
	binFilter = $state<BinFilter>(NO_FILTER);
	binSort = $state<BinSort>(DEFAULT_SORT);
	/** The assets the bin shows, in the order it shows them: what both filters let through, sorted. Shift-click runs
	 *  across it, the header counts it and a selection is kept inside it. */
	binAssets = $derived.by(() => {
		const tagged = filterByTags(editor.assets, this.tagFilter);
		return binView(tagged, this.#factsOf(), this.binFilter, this.binSort);
	});
	#factsOf() {
		const uses = new Map<string, number>();
		for (const t of editor.timeline.tracks) for (const c of t.clips) uses.set(c.asset_id, (uses.get(c.asset_id) ?? 0) + 1);
		return (id: string) => ({ file: mediaStatus.files[id], uses: uses.get(id) ?? 0 });
	}
	/** Whether the bin shows less than the library holds. */
	get binFiltered(): boolean {
		return this.tagFilter.length > 0 || filterActive(this.binFilter);
	}
	/** What passes every filter but the name's, for the footage search (`shotPool`); `null` while none is in force. */
	shotAssetIds = $derived.by(() => shotPool(editor.assets, this.#factsOf(), this.tagFilter, this.binFilter));
	/** Somebody has described a shot of this project (`ShotResults` asks; the filter field says it searches them). */
	hasShotNotes = $state(false);
	shotsOpen = $state(true);
	/** A time the asset Inspector's preview is asked to stand at, taken once by the preview of that asset. */
	sourceCue = $state.raw<SourceCue | null>(null);
	/** The time cued for `assetId`, once; a cue for another asset is out of date and goes too. */
	takeCue(assetId: string): number | null {
		const cue = this.sourceCue;
		if (!cue) return null;
		this.sourceCue = null;
		return cue.assetId === assetId ? cue.time : null;
	}
	/** Drop a cue still waiting (the Inspector closed) once anything else is picked or another project loads. */
	dropStaleCue() {
		const other = this.selectedTemplate || editor.selectedClipId || editor.selectedOverlayId || editor.selectedSvgOverlayId;
		this.sourceCue = heldCue(this.sourceCue, other ? null : editor.selectedAssetId, editor.loadEpoch);
	}
	/** The motion template selected in the library's Titles tab: the Inspector's subject until something else is. */
	selectedTemplate = $state<TemplateInfo | null>(null);
	/** The Save-as-template dialog: `null` while closed, else the animated title being kept as a template. */
	saveTemplateDialog = $state<{ overlayId: string } | null>(null);
	/** The Fit-to-video dialog: `null` while closed, else the music clip it plans a fit for. */
	fitMusicDialog = $state<{ clipId: string } | null>(null);
	/** The export dialog. Opened from the toolbar, ⌘E and the Deliver panel. */
	exportDialog = $state(false);
	/** The About dialog (Help › About Kerf). */
	aboutDialog = $state(false);
	/** The Relink-media dialog: opens on its own when a project comes up with media whose file is gone. */
	relinkDialog = $state(false);
	/** The read-only shortcut cheat sheet (`?`, Help › Keyboard shortcuts). */
	shortcutSheet = $state(false);
	/** The options the export dialog was last closed on, for the session (`export-draft.ts`). */
	exportDraft = $state.raw<ExportDraft | null>(null);
	/** What this session's exports left behind, newest first: the files each wrote (where, how big, how long) or why it
	 *  failed (`export-outcomes.ts`). The Deliver panel and the export dialog show it, so the end of a multi-minute render
	 *  is not a four-second toast. Cleared when another project is opened (`projectReplaced`): the Deliver panel is about
	 *  this cut, and the notification log still has each file's folder. */
	exportOutcomes = $state.raw<ExportOutcome[]>([]);
	#exportSeq = 0;
	/** The delivery shapes (ids from `DELIVERY_PRESETS`) ticked for a multi-format
	 *  export, and whether each shot is framed for each of them first. Held here
	 *  rather than in the export dialog because the Deliver panel edits the same
	 *  choice — it would otherwise be lost on the way to the dialog. */
	deliverShapes = $state<string[]>([]);
	deliverSmartCrop = $state(true);
	/** The look the caption button generates in, and the one an imported subtitle
	 *  file is laid out in. Not derived from the captions
	 *  already on the timeline: a caption's style is not recoverable from the
	 *  text it carries, and guessing from the word count would flip the choice
	 *  every time a sentence happened to be short. Set in the library's Titles tab;
	 *  the titles lane's menu and Edit › Generate captions generate in it too. */
	captionStyle = $state<CaptionStyle>('lines');
	/** How the Motion tab and the clip menu write a motion preset: `add` keeps the clip's own animation outside the
	 *  preset's window, `replace` gives its numbers exactly the preset's keys; `motionLength` is the window in
	 *  seconds (`null`: the preset's own) and `motionIntensity` how far it departs from the clip's pose (0.25 to 2).
	 *  Held here so they outlive the tab. */
	motionMode = $state<MotionMode>('add');
	motionLength = $state<number | null>(null);
	motionIntensity = $state(1);
	/** The look last copied (Copy look: a clip's colour, grade and video effects, `looks.ts`), what Paste look puts on the
	 *  selection. A value, not a clip: it outlives the clip it was copied from and any edit of it, and another project. */
	lookClipboard = $state.raw<Look | null>(null);
	/** The audio effect chain last copied (Copy audio effects), what Paste audio effects puts on the selection. */
	audioFxClipboard = $state.raw<AudioEffect[] | null>(null);
	/** A look, a reset or an effect was just put on clips none of which the playhead is on — the Preview and the scopes
	 *  show another clip's frame, so nothing seen changed (`look-ops.ts` sets it; `epoch` makes the same clips again news).
	 *  For the Preview's "the playhead is outside it — Go to clip" chip (`goToClip`). */
	lookOffPlayhead = $state.raw<{ clipIds: string[]; epoch: number } | null>(null);
	#lookEpoch = 0;
	noteLookOffPlayhead(clipIds: readonly string[]) {
		this.lookOffPlayhead = clipIds.length ? { clipIds: [...clipIds], epoch: ++this.#lookEpoch } : null;
	}
	/** The animated SVG title whose source the Inspector should open and focus: set when *Custom SVG…* makes
	 *  one (or a lane menu asks to edit it), cleared by the Inspector once it has taken the focus. */
	svgSourceFocus = $state<string | null>(null);
	/** What the Titles controls' *Import captions* options say: whether a subtitle
	 *  file's times are the finished cut's (`timeline`) or one clip's own footage
	 *  (`source`, with the asset picked here). Held beside `captionStyle` so the two
	 *  copies of the controls agree. `caption-import-ui.ts` resolves them against
	 *  the cut — an asset it no longer shows, or no clip to time to, falls back. */
	captionImportBase = $state<CaptionTimeBase>('timeline');
	captionImportAsset = $state<string | null>(null);
	/** "Keep the file's lines": `null` until the box is touched, so it follows the
	 *  delivery frame (`keepLinesDefault`); true / false once the user has chosen. */
	captionImportKeepLines = $state<boolean | null>(null);
	/** Seconds the imported cues are shifted by, as typed (`null` = empty). */
	captionImportOffset = $state<number | null>(null);
	/** The Mixer's loudness measurement (`get_levels`): one metered pass over the
	 *  audio the export would render, which takes seconds on a long cut. Held here and
	 *  not in the panel because the panel is rebuilt whenever the workspace changes —
	 *  a measurement under way should survive a switch to Edit and back, and its
	 *  result should be there when the Mixer is. `stopMeasure` abandons the pass
	 *  (`stopping` until the backend has given up); a stopped one leaves the last
	 *  result in place and reports nothing. */
	measure = $state<{ running: boolean; stopping: boolean; result: MeasureResult | null; error: string | null }>({
		running: false,
		stopping: false,
		result: null,
		error: null
	});
	/** Playhead position, seconds. */
	time = $state(0);
	/** Shuttle rate while playing: 1 = normal, ±2/±4/±8 from J/L taps.
	 *  Audio is muted in reverse (the playhead falls back to wall-clock). */
	rate = $state(1);
	/** In/out marks (seconds) — set with I/O, cleared with Shift+I/O. They
	 *  bracket the working range; export can render just this span. */
	markIn = $state<number | null>(null);
	markOut = $state<number | null>(null);
	/** The gap the lane's menu is open on (`gaps.ts`): lit while the menu is, so what "Ripple delete gap" closes is plain. It
	 *  is no selection — a click on empty lane space seeks, as it always did — and it goes with the menu. */
	gap = $state<Gap | null>(null);
	/** The lane (track id) last pressed or focused in the timeline: where the keyboard's *Ripple delete gap* looks for the
	 *  gap under the playhead, and nowhere else. */
	activeLane = $state<string | null>(null);
	/** The transcript's selection drawn on the lanes: each span is a stretch of one clip's footage, on its track, in
	 *  timeline seconds. `cut` is that the selection is about to be (or has been) removed there; a span with `cut: false`
	 *  is another place the same footage plays. Published by the transcript panel; the timeline only draws it. */
	transcriptSpans = $state<readonly TranscriptSpan[]>([]);
	/** Put the transcript's selected words back (`edit.restoreWords`): set while the Transcript panel is mounted, so the
	 *  key reaches it from the timeline too, where the selection is drawn; `null` without the panel. */
	restoreTranscriptWords: (() => void) | null = null;
	/** The cuts the Transcript panel made, with the track of the clip each named: a restore needs the track the cut was made
	 *  on, which the cut no longer shows (`CutMemo`). Valid only against the revision a cut left, so an edit from anywhere
	 *  else ends it. */
	transcriptCuts = $state<readonly CutMemo[]>([]);
	/** A clip the keyboard has moved the selection to: the timeline scrolls it into view (and moves its own focus
	 *  along when it holds it). **One shot**: the timeline that handles it clears it, and one nobody handled (the
	 *  timeline is closed, or in another window) lapses after `REVEAL_MS` — a request that stayed would be replayed by
	 *  every timeline that mounts later (a workspace switch), scrolling and taking the focus for a key long gone.
	 *  `epoch` makes the same clip asked for twice a new request. */
	reveal = $state<{ clipId: string; epoch: number } | null>(null);
	revealClip(clipId: string) {
		const epoch = (this.reveal?.epoch ?? this.#revealEpoch) + 1;
		this.#revealEpoch = epoch;
		this.reveal = { clipId, epoch };
		setTimeout(() => {
			if (this.reveal?.epoch === epoch) this.reveal = null;
		}, REVEAL_MS);
	}
	#revealEpoch = 0;
	/** The timeline seconds on screen, written by the timeline as it scrolls and zooms (`null`
	 *  while it is not mounted) — part of the editor context an agent can read. */
	timelineView = $state<{ start: number; end: number } | null>(null);
	/** The dock panel last activated (dockview's active panel), for the same context. */
	focusedPanel = $state<string | null>(null);
	#zoom = $state(ZOOM_DEFAULT);
	/** Timeline zoom, pixels per second (`zoom.ts` owns the range and the maths). Setting it is a
	 *  person taking the zoom, so the timeline stops fitting the cut to its window
	 *  (`zoomFollowsCut`); the timeline's own fit goes through `fitZoomTo`. */
	get zoom(): number {
		return this.#zoom;
	}
	set zoom(z: number) {
		this.#zoom = z;
		this.zoomFollowsCut = false;
	}
	/** Whether the zoom is still the timeline's own: fitted to the cut when it opens and as it
	 *  outgrows the window (`followZoom`), until anyone sets `zoom`. A new project starts it again. */
	zoomFollowsCut = $state(true);
	/** The timeline following the cut (`followZoom`): not a person's choice, so it keeps following. An
	 *  explicit Fit (⇧Z, the button) is one, and goes through the setter. */
	fitZoomTo(z: number) {
		this.#zoom = z;
	}
	/** Bumped to ask the timeline to fit the whole cut in its window. Only the
	 *  timeline knows how wide that is, so the shortcut (which lives in the page's
	 *  key handler) asks rather than computes. A counter, like `seekEpoch`: a
	 *  repeated ask is a new event. */
	fitEpoch = $state(0);
	/** Track heights: a named preset per track (and the global one the titles lane
	 *  follows), remembered per track id in `localStorage` — a viewer's choice, not
	 *  part of the cut (`track-heights.ts` owns the shape and the storage). */
	heights = $state<TrackHeights>(loadHeights());
	/** Whether the minimap strip over the timeline is shown (also remembered). */
	minimap = $state(loadMinimap());
	/** Whether the selected clip's motion path is drawn over the Preview (on by default, also remembered). */
	motionPath = $state(loadMotionPath());
	/** Bumped when a preview proxy finishes generating, to nudge the preview into
	 *  re-decoding the current frame (now served from the fast all-intra proxy). */
	previewEpoch = $state(0);
	/** The width the Preview asks its frames at (`null` before it has a box): the render bar
	 *  judges the cut at it. */
	previewWidth = $state<number | null>(null);
	/** System font family names available for the text overlay font picker. */
	availableFonts = $state<string[]>([]);

	#raf: FrameHandle | null = null;

	/** Measure the cut's loudness — the whole of it, or the in / out range when both
	 *  marks are set (the export dialog's rule). A no-op while one is already running. */
	async measureLevels(): Promise<void> {
		if (this.measure.running) return;
		const range = measureRange(this.markIn, this.markOut);
		const stamp: MeasureStamp = {
			seq: editor.history.find((r) => r.current)?.seq ?? null,
			path: editor.currentPath
		};
		this.measure.running = true;
		this.measure.error = null;
		try {
			this.measure.result = { levels: await getLevels(range), range, stamp };
		} catch (e) {
			// A stop is the user's own doing, not a failure to report.
			if (!isLevelsCancelled(e)) {
				this.measure.error = message(e);
				toast.error(`Couldn't measure the loudness — ${this.measure.error}`);
			}
		} finally {
			this.measure.running = false;
			this.measure.stopping = false;
		}
	}

	/** Ask the running measurement to give up. It reads the whole mix, so on a long
	 *  cut that is minutes the user should not have to wait out. */
	stopMeasure() {
		if (!this.measure.running || this.measure.stopping) return;
		this.measure.stopping = true;
		void cancelLevels();
	}

	openVoiceover(prefill: VoiceoverPrefill | null = null) {
		this.voiceoverDialog = { prefill };
	}

	closeVoiceover() {
		this.voiceoverDialog = null;
	}

	openCompose(prefill: ComposePrefill | null = null) {
		this.composeDialog = { prefill };
	}

	closeCompose() {
		this.composeDialog = null;
	}

	openAbout() {
		this.aboutDialog = true;
	}

	closeAbout() {
		this.aboutDialog = false;
	}

	openRelink() {
		this.relinkDialog = true;
	}

	closeRelink() {
		this.relinkDialog = false;
	}

	openShortcuts() {
		this.shortcutSheet = true;
	}

	closeShortcuts() {
		this.shortcutSheet = false;
	}

	openStems(assetId: string, clipId: string | null = null) {
		this.stemsDialog = { assetId, clipId };
	}

	closeStems() {
		this.stemsDialog = null;
	}

	/** Ask for tags on these assets. One already open: this one waits its turn, so two imports that finish close together
	 *  each get their prompt. */
	openTagDialog(assetIds: readonly string[], mode: 'import' | 'bulk' = 'bulk') {
		if (assetIds.length === 0) return;
		const next = { assetIds: [...assetIds], mode };
		if (this.tagDialog) this.#tagQueue.push(next);
		else this.tagDialog = { id: ++this.#tagDialogs, ...next };
	}

	/** The dialog is done: the next one that was waiting, if any, takes its place. */
	closeTagDialog() {
		const next = this.#tagQueue.shift();
		this.tagDialog = next ? { id: ++this.#tagDialogs, ...next } : null;
	}

	/** Forget the prompts that wait ("Don't ask again" was ticked: the ones queued behind it are the same question). */
	dropQueuedTagDialogs(mode: 'import' | 'bulk') {
		this.#tagQueue = this.#tagQueue.filter((d) => d.mode !== mode);
	}

	/** Put `terms` in as the bin's tag filter (none: show everything again). */
	setTagFilter(terms: readonly TagFilter[]) {
		this.tagFilter = [...terms];
	}

	setBinFilter(filter: BinFilter) {
		this.binFilter = { ...filter, kinds: [...filter.kinds], props: [...filter.props] };
	}

	setBinSort(sort: BinSort) {
		this.binSort = { ...sort };
	}

	/** Show the whole library again: no tag filter and no file filter (the order stays). */
	clearBinFilters() {
		this.tagFilter = [];
		this.binFilter = NO_FILTER;
	}

	/** A click on a template of the library: the Inspector shows it, in place of whatever the timeline or the bin had
	 *  selected. */
	selectTemplate(info: TemplateInfo | null) {
		this.selectedTemplate = info;
		if (info) editor.clearSelection();
	}

	openSaveTemplate(overlayId: string) {
		this.saveTemplateDialog = { overlayId };
	}

	closeSaveTemplate() {
		this.saveTemplateDialog = null;
	}

	openFitMusic(clipId: string) {
		this.fitMusicDialog = { clipId };
	}

	closeFitMusic() {
		this.fitMusicDialog = null;
	}

	openExport() {
		this.exportDialog = true;
	}

	closeExport() {
		this.exportDialog = false;
	}

	/** Keep what an export left behind: `make` is handed the next id and the time. Answers the outcome. */
	noteExport(make: (id: number, at: number) => ExportOutcome): ExportOutcome {
		const outcome = make(++this.#exportSeq, Date.now());
		this.exportOutcomes = remember(this.exportOutcomes, outcome);
		return outcome;
	}

	/** A different project was opened or created: what the session remembered about the last one
	 *  (the export options — a title, a codec — and the exports it wrote are not the new project's) is forgotten. */
	projectReplaced() {
		this.exportDraft = null;
		this.exportOutcomes = [];
		this.svgSourceFocus = null;
		this.zoomFollowsCut = true;
		// The in and out marks are times in the last cut, and Lift and Extract act on them destructively: a new project
		// starts with none. The same for the lane the keyboard was on, a gap lit for a menu and a pending reveal.
		this.markIn = null;
		this.markOut = null;
		this.activeLane = null;
		this.gap = null;
		this.reveal = null;
	}

	toggleDeliverShape(id: string) {
		this.deliverShapes = this.deliverShapes.includes(id)
			? this.deliverShapes.filter((v) => v !== id)
			: [...this.deliverShapes, id];
	}

	/** The height preset of one track. */
	trackPreset(trackId: string): HeightPreset {
		return heightOf(this.heights, trackId);
	}

	/** The lane height of one track, px. */
	trackPx(trackId: string): number {
		return heightPx(this.heights, trackId);
	}

	/** Set one track's height. */
	setTrackHeight(trackId: string, preset: HeightPreset) {
		this.heights = setTrack(this.heights, trackId, preset);
		saveHeights(this.heights);
	}

	/** Set every track's height, and the titles lane's. */
	setAllHeights(preset: HeightPreset) {
		this.heights = setAll(this.heights, preset);
		saveHeights(this.heights);
	}

	toggleMinimap() {
		this.minimap = !this.minimap;
		saveMinimap(this.minimap);
	}

	toggleMotionPath() {
		this.motionPath = !this.motionPath;
		saveMotionPath(this.motionPath);
	}

	/** One step in (`1`) or out (`-1`) on the zoom; the timeline holds the playhead still. */
	zoomBy(dir: 1 | -1) {
		this.zoom = stepZoom(this.zoom, dir, editor.duration);
	}

	/** Zoom so the whole cut fits the timeline's width (⇧Z). */
	zoomToFit() {
		this.fitEpoch++;
	}

	/** Fetch the installed system fonts once at startup. */
	async loadFonts() {
		this.availableFonts = await listFonts();
	}

	/** Force the preview to re-fetch the frame under the playhead. Called when a
	 *  background proxy becomes ready so the still updates without a manual scrub. */
	refreshPreview() {
		this.previewEpoch++;
	}

	/** Fetch the speech-to-text backend status once at startup, so the transcript
	 *  tab can explain itself before anything is analyzed. */
	async loadTranscriptionStatus() {
		try {
			this.transcription = await transcriptionStatus();
		} catch {
			this.transcription = null;
		}
	}

	/** Record a step reported by the running analysis pass (the `analysis-progress`
	 *  Tauri event). Ignores events for an asset we're no longer waiting on. */
	noteAnalysisProgress(p: AnalysisProgress) {
		if (this.analyzingId && p.asset_id !== this.analyzingId) return;
		this.analysisStage = p;
	}

	/** The kind of analysis the running pass is on, once it has said (the chips show it spinning). */
	get analysisKind(): AnalysisKind | null {
		return this.analyzing ? kindOfStage(this.analysisStage?.stage) : null;
	}

	/** Where the running pass is in what it was asked for, once it has said which step it is on. */
	get analysisStep(): StepCounter | null {
		return this.analyzing ? stepCounter(this.analysisPlan, counterKind(this.analysisStage?.stage)) : null;
	}

	/** A short label for the step analysis is on, or null when idle: `step 2 of 5 · detecting scenes 40%`. */
	get analysisLabel(): string | null {
		if (!this.analyzing) return null;
		const words = stepWords(this.analysisStep);
		const named = this.#stageLabel();
		return words ? `${words} · ${named}` : named;
	}

	#stageLabel(): string {
		const p = this.analysisStage;
		if (!p) return 'analyzing';
		const kind = kindOfStage(p.stage);
		const name =
			(kind ? kindInfo(kind).doing : undefined) ??
			{
				waiting: p.detail ?? 'waiting its turn',
				download_model: 'downloading speech model',
				done: 'analyzing'
			}[p.stage] ??
			p.stage;
		const pct = p.fraction != null ? ` ${Math.round(p.fraction * 100)}%` : '';
		return `${name}${pct}`;
	}

	/** Pick which speech model transcription uses (remembered in the project). */
	async chooseSpeechModel(name: string) {
		this.transcription = await setSpeechModel(name);
	}

	/** Download a speech model up front, so the first transcription doesn't
	 *  stall on a few hundred megabytes. Refreshes the status when it lands. */
	async fetchSpeechModel(name: string) {
		this.downloadingModel = name;
		this.modelFraction = 0;
		this.modelProgress = null;
		this.cancellingModel = false;
		try {
			await downloadSpeechModel(name);
			await this.loadTranscriptionStatus();
		} catch (e) {
			// A stop the user asked for is not a failure.
			if (isModelCancelled(e)) toast.info(`Stopped downloading the ${name} speech model`);
			// A few hundred megabytes over someone else's CDN fails often enough
			// to be routine — offline, a proxy, a half-written cache file. It used
			// to reject into nothing, so the download simply stopped looking like
			// it was happening.
			else toast.error(`Couldn't download the ${name} speech model — ${message(e)}`);
		} finally {
			this.downloadingModel = null;
			this.modelFraction = 0;
			this.modelProgress = null;
			this.cancellingModel = false;
		}
	}

	/** A `model-progress` report from the backend (the user's download or an agent's). */
	noteModelProgress(p: ModelProgress) {
		this.modelProgress = p;
		this.modelFraction = p.fraction ?? 0;
	}

	/** Stop the speech model download in flight; it then rejects and `fetchSpeechModel` says so. */
	async stopModelDownload() {
		this.cancellingModel = true;
		try {
			await cancelModelDownload();
		} catch (e) {
			this.cancellingModel = false;
			toast.error(`Couldn't stop the download — ${message(e)}`);
		}
	}

	/** Analyze an asset, flagging `analyzing` while kerf-core works and following
	 *  the streamed step reports. `steps` names the kinds to run (only those, merged into what
	 *  is cached); without it the backend runs what Settings leaves switched on. Resolves
	 *  false when the pass was stopped; a step that failed is reported here, once, and the
	 *  others still landed. */
	async runAnalysis(assetId: string, steps?: readonly AnalysisKind[]): Promise<boolean> {
		this.analyzing = true;
		this.analyzingId = assetId;
		this.analysisStage = null;
		this.analysisPlan = steps ?? null;
		try {
			await editor.analyze(assetId, steps);
			// Transcription may have downloaded a model on the way.
			if (this.transcription && !this.transcription.model_ready) await this.loadTranscriptionStatus();
			return true;
		} catch (e) {
			// A stop is the user's own doing, not a failure to report.
			if (isCancelled(e)) return false;
			throw e;
		} finally {
			this.analyzing = false;
			this.analyzingId = null;
			this.analysisStage = null;
			this.analysisPlan = null;
			this.stoppingAnalysis = false;
			await mediaStatus.refresh();
			this.reportFailedSteps(assetId, steps);
		}
	}

	/** Re-time an asset's transcript words and label its speakers, shown and stoppable like an
	 *  analysis pass. Resolves the speaker count, or null when it was stopped. */
	async refineTranscript(assetId: string): Promise<number | null> {
		this.analyzing = true;
		this.analyzingId = assetId;
		this.analysisStage = null;
		try {
			const analysis = await editor.refineTranscript(assetId);
			return new Set(analysis.transcript.map((s) => s.speaker).filter(Boolean)).size;
		} catch (e) {
			if (isCancelled(e)) return null;
			throw e;
		} finally {
			this.analyzing = false;
			this.analyzingId = null;
			this.analysisStage = null;
			this.stoppingAnalysis = false;
		}
	}

	/** Say which steps of a run failed (the backend carries on without them, so the run itself
	 *  succeeded). Only the kinds this run asked for — an earlier failure is not news. */
	private reportFailedSteps(assetId: string, steps?: readonly AnalysisKind[]) {
		const failed = (mediaStatus.analysis(assetId)?.kinds ?? []).filter(
			(k) => k.state === 'failed' && (!steps || steps.includes(k.kind))
		);
		if (failed.length === 0) return;
		const name = editor.assets.find((a) => a.id === assetId)?.name ?? 'that clip';
		// One notice for the run, so its "Try again" runs the failed steps together (two buttons would be two runs).
		const n = failureNotice(name, failed, tidyReason);
		toast.error(n.text, {
			description: n.description,
			action: { label: 'Try again', onClick: () => void this.retryAnalysis(assetId, n.kinds) }
		});
	}

	/** Run steps again from a notice's "Try again" (the other places that start a run — the Analyze menu and the Inspector's
	 *  rows — are off while one is going). A toast's button cannot be disabled, so a press during a run starts nothing and
	 *  says why: the first press sets `analyzing` before it awaits anything, so a second press is that case too. Resolves
	 *  whether a run was started. */
	async retryAnalysis(assetId: string, kinds: readonly AnalysisKind[]): Promise<boolean> {
		if (this.analysisBusy) {
			toast.info(RETRY_BUSY);
			return false;
		}
		try {
			await this.runAnalysis(assetId, kinds);
			return true;
		} catch (e) {
			toast.error(message(e));
			return true;
		}
	}

	/** The run that is going, whoever started it (see `activeRun`). */
	get activeRun(): ActiveRun | null {
		return activeRun({
			own: this.analyzing ? { id: this.analyzingId, label: this.analysisLabel, queued: this.analysisQueued } : null,
			statuses: mediaStatus.analyses,
			stage: this.analysisStage
		});
	}

	/** Whether any analysis is going — the page's own or another's. One at a time: nothing else offers to start one. */
	get analysisBusy(): boolean {
		return this.activeRun !== null;
	}

	/** Make sure the `needed` kinds are done for an asset, running only the ones that are not —
	 *  what a quick edit does before it reads the result. */
	async ensureAnalysis(assetId: string, needed: readonly AnalysisKind[]): Promise<void> {
		const missing = missingSteps(mediaStatus.analysis(assetId), needed);
		if (missing.length > 0) await this.runAnalysis(assetId, missing);
	}

	/** Analyze a batch one at a time — each pass is ffmpeg-bound, so running
	 *  them together would only make every one of them slower. Stopping drops
	 *  the whole rest of the queue: importing ten clips must not be a
	 *  commitment to ten transcriptions. */
	async analyzeQueue(jobs: { id: string; steps?: readonly AnalysisKind[] }[]) {
		for (let i = 0; i < jobs.length; i++) {
			this.analysisQueued = jobs.length - i - 1;
			this.analysisWaiting = jobs.slice(i + 1).map((j) => j.id);
			try {
				if (!(await this.runAnalysis(jobs[i].id, jobs[i].steps))) break;
			} catch (e) {
				// One unanalyzable file shouldn't abandon the rest of the import;
				// its media is already in the bin either way. Say so, though —
				// swallowed, a failed transcription reads as one that found no
				// speech.
				const name = editor.assets.find((a) => a.id === jobs[i].id)?.name ?? 'that clip';
				toast.error(`Couldn't analyze ${name} — ${message(e)}`);
			}
		}
		this.analysisQueued = 0;
		this.analysisWaiting = [];
	}

	/** Analyze what just arrived, by the user's own rules (Settings › Analysis): nothing when
	 *  the master switch is off, otherwise only the kinds switched on that the asset has not
	 *  already had — importing a file the project holds again redoes nothing. */
	async analyzeImported(assetIds: string[], auto: AutoAnalysis) {
		if (!auto.enabled) return;
		await mediaStatus.refresh();
		const available = this.transcription?.available ?? false;
		const jobs = importJobs(
			assetIds.map((id) => editor.assets.find((a) => a.id === id) ?? { id }),
			auto,
			(id) => mediaStatus.analysis(id),
			available
		);
		await this.analyzeQueue(jobs);
	}

	/** Ask the running analysis pass to give up. It stops between steps, and
	 *  within about a second during transcription — the step long enough for
	 *  the wait to matter. */
	stopAnalysis() {
		if (!this.analyzing) return;
		this.stoppingAnalysis = true;
		this.analysisQueued = 0;
		this.analysisWaiting = [];
		void cancelAnalysis();
	}

	// ---- playback ----------------------------------------------------------

	/**
	 * Bumped on every *deliberate* move of the playhead — a seek or a fresh
	 * play — but never by playback advancing it, which writes `time` directly.
	 * Playback's streamed frame source keys off this: it has to restart when the
	 * user jumps somewhere, and must not restart 60 times a second just because
	 * time is passing.
	 */
	seekEpoch = $state(0);

	/** Move the playhead to the frame `t` falls on, clamped to the timeline so it can't park past
	 *  the end or before zero. A scrub or a click lands on a frame of the cut, so a step from it is
	 *  a whole frame and the timecode, the picture and the playhead agree; the end of the cut itself
	 *  is kept as it is. Pass `{ snap: 'up' }` to go to the *start* of something (a title, a changed clip,
	 *  a transcript line): the first frame at or after it, so the playhead is inside it, not before it.
	 *  Re-anchors audio when it lands mid-playback. */
	seek(t: number, o?: SeekOptions) {
		this.time = seekTime(t, editor.fps, editor.duration, o);
		this.seekEpoch++;
		if (this.playing) this.#startAudio();
	}

	/** Put the playhead back exactly where it was (a scrub given up): the time as it stood, not
	 *  re-rounded to a frame — it may be mid-frame after playback — held to the cut as it is now. */
	restoreTime(t: number) {
		this.time = Math.min(Math.max(0, Number.isFinite(t) ? t : 0), Math.max(0, editor.duration));
		this.seekEpoch++;
		if (this.playing) this.#startAudio();
	}

	/** The selected clip, when the playhead is not on it (what the Preview shows is another clip's frame), else null. */
	get selectionOffPlayhead(): string | null {
		const clip = editor.selectedClip;
		return clip && !playheadInside(clip, this.time) ? clip.id : null;
	}
	/** Put the playhead on a clip's first frame (Go to clip; a selection that parks the playhead, `playhead-park.ts`). */
	goToClip(clipId: string) {
		const clip = editor.timeline.tracks.flatMap((t) => t.clips).find((c) => c.id === clipId);
		if (clip) this.seek(clip.timeline_start, { snap: 'up', end: clip.timeline_start + clipDuration(clip) });
	}

	/** Jump to the nearest marker before (-1) or after (+1) the playhead. */
	gotoMarker(dir: 1 | -1) {
		// Compared where the playhead will stand on them (it lands on a frame): a marker between frames
		// is not still ahead of a playhead that has just gone to it.
		const at = stepPoint(editor.markers.map((m) => m.time), this.time, dir, editor.fps, editor.duration);
		if (at !== null) this.seek(at);
	}

	togglePlay() {
		this.playing ? this.pause() : this.play();
	}

	/** J/K/L shuttle: a tap in the current play direction doubles the rate
	 *  (capped at 8×), a tap the other way starts fresh at 1×. */
	shuttle(dir: 1 | -1) {
		const sameDir = this.playing && Math.sign(this.rate) === dir;
		const target = sameDir ? Math.min(8, Math.abs(this.rate) * 2) : 1;
		this.play(dir * target);
	}

	play(rate = 1) {
		if (this.playing && rate === this.rate) return;
		if (rate < 0 && this.time <= 0) return; // nothing to shuttle back into
		windows.cancelFrame(this.#raf);
		if (rate > 0 && this.time >= editor.duration) this.time = 0;
		this.playing = true;
		this.rate = rate;
		this.seekEpoch++;
		this.#startAudio();
		let last = performance.now();
		// Frames come from whichever window is showing (a detached preview may be the
		// only one that is), whose timestamps count from its own start — so the clock
		// read is this window's, always.
		const step = () => {
			if (!this.playing) return;
			const now = performance.now();
			// Follow the audio clock when it runs (either way: a reverse shuttle's counts
			// down), so picture chases sound rather than the other way around; wall-clock
			// otherwise (the browser demo).
			const ac = audio.clock();
			this.time = ac !== null ? ac : this.time + ((now - last) / 1000) * this.rate;
			last = now;
			if (this.rate > 0 && this.time >= editor.duration) {
				this.time = editor.duration;
				this.pause();
				return;
			}
			if (this.rate < 0 && this.time <= 0) {
				this.time = 0;
				this.pause();
				return;
			}
			this.#raf = windows.requestFrame(step);
		};
		this.#raf = windows.requestFrame(step);
	}

	pause() {
		this.playing = false;
		this.rate = 1;
		audio.stop();
		windows.cancelFrame(this.#raf);
		this.#raf = null;
	}

	/** Re-anchor audio playback after a timeline edit so what's heard matches
	 *  the new cut; a no-op when paused. */
	resync() {
		if (this.playing) this.#startAudio();
	}

	#startAudio() {
		const withAudio = new Set(editor.assets.filter((a) => a.streams.some((s) => s.kind === 'audio')).map((a) => a.id));
		audio.start(editor.timeline, withAudio, this.time, this.rate);
	}
}

/** What a press of a notice's "Try again" says when an analysis is already going. */
export const RETRY_BUSY = 'An analysis is already running. Try again when it has finished.';

/** The readable part of whatever the backend rejected with. */
/** The rejection of a download the user stopped (`cancel_model_download`). */
export function isModelCancelled(e: unknown): boolean {
	return /cancel+ed/i.test(e instanceof Error ? e.message : String(e));
}

function message(e: unknown): string {
	return e instanceof Error ? e.message : String(e);
}

/** Whether a rejected analysis was cancelled rather than broken. The backend
 *  reports a stop as an ordinary error string; this is the one it uses. */
function isCancelled(e: unknown): boolean {
	return String(e instanceof Error ? e.message : e).includes('analysis cancelled');
}

export const ui = new EditorUi();

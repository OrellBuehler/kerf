<script lang="ts" module>
	/** The look whose off-playhead chip was pressed (its `ui.lookOffPlayhead` epoch): held past the panel, which a
	 *  workspace switch builds again, so the same look does not ask twice. */
	const settled = $state<{ look: number | null }>({ look: null });
</script>

<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import type { DockviewPanelApi } from 'dockview';
	import Icon from './Icon.svelte';
	import PreviewEmpty from './PreviewEmpty.svelte';
	import TimecodeField from './TimecodeField.svelte';
	import { timeDisplay } from '#lib/time-display.svelte';
	import ScrubBar from './ScrubBar.svelte';
	import TrimMonitor from './TrimMonitor.svelte';
	import TransformHandles from './TransformHandles.svelte';
	import MotionPath from './MotionPath.svelte';
	import MaskHandles from './MaskHandles.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { settings } from '#lib/settings.svelte';
	import { editor } from '#lib/state.svelte';
	import { contextMenu } from '#lib/context-menu.svelte';
	import { onWindow } from '#lib/window-events';
	import { windows } from '#lib/windows.svelte';
	import { documentOf, resizeObserverFor, windowOf } from '#lib/realm';
	import { getPreviewFrame, getTimelineFrame, setPreviewBounds, startPlayback } from '#lib/api';
	import { saveCoverFrame } from '#lib/file-actions';
	import { gpuPreview } from '#lib/gpu-preview.svelte';
	import { mediaStatus } from '#lib/media-status.svelte';
	import { isProxyWaitMessage, previewSourceNote, previewSourceWidth } from '#lib/proxy-info';
	import { analysisStatusLine } from '#lib/analysis-steps';
	import { OPEN_QUEUE_HINT, hudLine, queueSentence } from '#lib/proxy-queue';
	import { proxyQueue } from '#lib/proxy-queue.svelte';
	import { workspace } from '#lib/workspace.svelte';
	import {
		anyCovered,
		boundsReport,
		describeWhy,
		holePolygon,
		nextSeq,
		parseCssColor,
		routePreview,
		sameReport,
		samplePoints,
		surfaceShowing
	} from '#lib/preview-bounds';
	import { createFramePump } from '#lib/frame-pump.svelte';
	import { picturePlays, pumpWidth, rendererNote } from '#lib/preview-shown';
	import { createPictureBuffer, type Slot } from '#lib/picture-buffer';
	import { singleFlight } from '#lib/single-flight';
	import { measuredWidth, transportParts } from '#lib/transport-bar';
	import { RESIZE_SETTLE_MS, capToSource, dprQuery, requestWidth } from '#lib/preview-size';
	import type { PlayAhead, PreviewBoundsReport, PreviewFrameResult } from '#lib/types';
	import { toast } from '#lib/notifications.svelte';
	import { holdForPreview, report } from '#lib/ops';
	import { createFrameGate, createLadder, playbackFps, restartsOnRetime, takeoverAhead } from '#lib/playback-sync';
	import { GpuPlayback, NO_PLAY, TakeBack, firstFrameCost, mayPlayOnGpu, nextSession, playSession, shownTime, type PlayRun } from '#lib/gpu-playback';
	import { audio } from '#lib/audio';
	import { CANVAS_PAINTER, createStreamPainter, jpegDataUrl } from '#lib/frame-transport';
	import { decodeJpeg, paintPicture } from '#lib/frame-canvas';
	import { renderedDuration, renderedFps, timecodeRate } from '#lib/timecode';
	import { logFrontend } from '#lib/log';
	import { clipDuration } from '#lib/types';
	import { timelineToSource } from '#lib/speed-ramp';
	import type { PreviewDraft, SvgOverlay, TextOverlay } from '#lib/types';
	import { dragRect, rectOf, rectPatch, roundRect, svgDisplayName, svgFrame, type Rect, type RectHandle } from '#lib/svg-titles';
	import { boxPadding, containRect, dragPosition, inkBox, isVisibleAt, linesBox, sampleOverlay, scaledSize, titleFamily } from '#lib/titles';
	import { tip } from '#lib/tip';
	import { draftHolds, draftTouches, titleMoveDraft, titleSizeDraft } from '#lib/preview-draft';
	import { offPlayheadChip, offPlayheadLine } from '#lib/off-playhead';
	import { shapeGuides } from '#lib/shape-guides';
	import { formatsFor } from '#lib/delivery-formats';
	import { renderCanvas } from '#lib/transform-handles';
	import { titleName, titleOf } from '#lib/title-clips';
	import { svgPresetInfos } from '#lib/title-actions';
	import {
		BOXED_TITLE_NOTE,
		PLAIN_TITLE_NOTE,
		artworkPoint,
		drawnTitleText,
		fitLines,
		plainTitleEdit,
		plainTitleRefusal,
		plainTitleText,
		presetEdit,
		presetLines,
		presetText,
		presetTextAnchor,
		titleHasBox
	} from '#lib/title-editor';
	import type { SvgPresetInfo } from '#lib/types';

	/** The dockview panel this is mounted in; absent when rendered on its own. */
	let { panelApi }: { panelApi?: DockviewPanelApi } = $props();

	// The panel is on show: the active tab of a group that is. Dockview takes the content of a tab that is not
	// showing out of the document, so a panel behind another tab has no frame to measure or to draw into; it is
	// still mounted, and what it asks of the backend (a frame per playhead move, a stream, a surface) would be
	// work for a picture nobody sees. Playback itself is not the panel's: the clock and the sound are `ui`'s and
	// go on, and a panel that is closed altogether is simply unmounted (its effects end the stream and hide the
	// surface). Not knowing (no `panelApi`) is shown.
	let shown = $state(true);
	$effect(() => {
		if (!panelApi) return;
		shown = panelApi.isVisible;
		const sub = panelApi.onDidVisibilityChange((e) => (shown = e.isVisible));
		return () => sub.dispose();
	});

	const duration = $derived(Math.max(editor.duration, 0.001));
	/** The transport bar's own width, or undefined until it has been measured (and while it
	 *  reads 0: hidden, mid-rebuild). What the bar can show depends on it, not on the window;
	 *  an unknown width shows all of it (`transportParts`). */
	let barEl = $state<HTMLElement | null>(null);
	let barWidth = $state<number | undefined>(undefined);
	const parts = $derived(transportParts(barWidth));
	const hasClips = $derived(editor.timeline.tracks.some((t) => t.clips.length > 0));
	const empty = $derived(!hasClips);

	/** The video clip under the playhead, and the matching source time. */
	const atPlayhead = $derived.by(() => {
		for (const t of editor.timeline.tracks) {
			if (t.kind !== 'video') continue;
			for (const c of t.clips) {
				const end = c.timeline_start + clipDuration(c);
				if (ui.time >= c.timeline_start && ui.time < end) {
					// Source advances by the speed magnitude per timeline second (through the
					// clip's ramp, and backwards for a reversed clip).
					return { assetId: c.asset_id, srcTime: timelineToSource(c, ui.time) };
				}
			}
		}
		return null;
	});

	// The asset actually shown in the preview is the clip's source under the
	// playhead — not the media-bin selection, which may be a different asset.
	const previewAsset = $derived(
		atPlayhead ? editor.assets.find((a) => a.id === atPlayhead.assetId) : undefined
	);

	// Under "Proxy only" a clip whose proxy is still building is not decoded from the original: the
	// last good frame stays, and this says what the preview is waiting for.
	const waitingOnProxy = $derived.by(() => {
		const note = previewSourceNote(
			editor.timeline,
			editor.assets,
			mediaStatus.proxies,
			settings.previewSource,
			settings.proxySize,
			ui.time
		);
		return note?.tone === 'waiting' ? note : null;
	});

	// Once the project has a delivery frame, that is the shape on screen — showing
	// the source's dimensions here would label the picture with a size it isn't.
	const resolution = $derived.by(() => {
		const d = editor.timeline.format;
		if (d) return `${d.width}×${d.height}`;
		const v = previewAsset?.streams.find((s) => s.kind === 'video');
		return v?.width && v?.height ? `${v.width}×${v.height}` : '—';
	});
	/** The rate the way the transport's reads (`30 fps`, `29.97 fps`), not `30.000`. */
	const fpsLabel = $derived.by(() => {
		const v = previewAsset?.streams.find((s) => s.kind === 'video');
		return v?.fps ? `${Number(v.fps.toFixed(3))} fps` : '';
	});

	function tc(s: number): string {
		return timeDisplay.fmt(s);
	}

	// The frame under the playhead: fetched one at a time (frame-pump.svelte.ts), as FFmpeg's JPEG
	// or — with the GPU preview on — drawn by the backend in the native surface, in which case
	// `gpuShown` is true and the pane paints nothing over it.
	const frames = createFramePump({
		time: () => ui.time,
		timeline: () => editor.timeline,
		previewEpoch: () => ui.previewEpoch,
		routeVia: () => routeVia,
		routeOverlays: () => routeOverlays,
		boundsEpoch: () => boundsEpoch,
		hasClips: () => hasClips,
		// While the GPU takes the play back from the stream, the stream still paints the pane and the pump asks the GPU.
		streaming: () => streaming && gpuPlay === null,
		// Nothing is asked for a picture that is not on show; the frame comes back with the panel.
		width: () => pumpWidth(shown, frameWidth),
		timelineFrame: (t, width) => getTimelineFrame(t, width),
		previewFrame: (t, overlays, width, order, play, draft) => getPreviewFrame(t, width, overlays, order, play, draft),
		draft: () => sentDraft,
		answered: (result) => gpuPreview.note(result),
		gpuFailed: (error) => {
			gpuPreview.noteJpeg(`the GPU preview failed: ${error instanceof Error ? error.message : String(error)}`);
			hideSurface();
		},
		workerStuck: (stuck) => {
			gpuPreview.noteStuck(stuck);
			if (stuck) hideSurface();
		},
		surfaceStale: () => hideSurface(),
		playback: () => gpuPlay,
		playClock: () => ({ clock: ui.time, latency: audio.outputLatency(), fps: playFps }),
		startup: () => ladder.expected ?? undefined,
		playHandover: (pb, ahead, now, why) => handOverToStream(pb, ahead, now, why),
		playWaiting: (pb, message) => {
			if (gpuPlay !== pb) return;
			pb.end();
			gpuPlay = null;
			playbackWaiting = message;
		}
	});
	/** The draft the frame is asked with: the gesture's, while the cut still holds what it names and it changes
	 *  the frame at the playhead (a clip moved on an audio track, or far from the playhead, draws the frame the
	 *  cut already draws). The same draft object while it says the same, so the pump asks once for it. A proposal
	 *  being previewed is read-only: no gesture runs, and the backend draws the user's cut. */
	const sentDraft = $derived.by((): PreviewDraft | null => {
		const draft = ui.previewDraft;
		if (!draft || editor.previewingStaged) return null;
		if (!draftHolds(draft, editor.timeline, editor.overlays)) return null;
		return draftTouches(draft, editor.timeline, editor.overlays, ui.time) ? draft : null;
	});
	// A draft that names a clip or a title the cut no longer holds (an undo mid-gesture) is dropped, whoever wrote it.
	$effect(() => {
		const draft = ui.previewDraft;
		if (draft && !draftHolds(draft, editor.timeline, editor.overlays)) ui.dropDraft();
	});
	const frameUrl = $derived(frames.frameUrl);
	const gpuShown = $derived(frames.gpuShown);

	// The JPEG route's picture (a streamed frame, a settled still) goes through two stacked `<img>`s that stay
	// mounted: the next one is decoded in the slot that is not on show and swapped in once it can be painted
	// (`picture-buffer.ts`), so a new `src` is never painted undecoded as the black matte, whatever the route
	// does around it. `pictureSlot` is the one on show; while a picture that replaced the GPU's decodes, the
	// older one is hidden and the frame is transparent, so the surface under it is what stays.
	let pictureEls = $state<[HTMLImageElement | null, HTMLImageElement | null]>([null, null]);
	let pictureSlot = $state<Slot | null>(null);
	let pictureCovered = $state(false);
	const pictures = createPictureBuffer({
		load: async (slot, url) => {
			const el = pictureEls[slot];
			if (!el) throw new Error('the picture is not mounted');
			el.src = url;
			await el.decode();
		},
		show: (slot, covered) => {
			pictureSlot = slot;
			pictureCovered = covered;
			const el = slot === null ? null : pictureEls[slot];
			if (el?.naturalWidth && el.naturalHeight) frames.pictureAspect(el.naturalWidth / el.naturalHeight);
		}
	});
	$effect(() => {
		void frames.frameSeq;
		const url = frames.frameUrl;
		const over = frames.frameCovers;
		untrack(() => (url === null ? pictures.reset() : pictures.push(url, over)));
	});
	const streamShown = $derived(frames.streamShown);
	const imgAspect = $derived(frames.imgAspect);

	// ---- playback: a streamed frame source instead of per-frame decodes -------
	//
	// While playing forward at 1×, one long-lived ffmpeg composites the timeline
	// from the playhead and pushes frames up as they render. Scrubbing, shuttle
	// and the paused frame keep the per-frame path below: that one is right when
	// you want *one* frame, and streaming is right when you want all of them.
	//
	// The stream plays at the cut's own frame rate (`renderedFps`: the cut as it renders, as the
	// engine reads it) and the width the pane asks for. Its frames are raw JPEG bytes; the ones
	// the gate lets through become a data URL for the pane's two stacked `<img>`s (`frame-transport.ts`: with
	// `CANVAS_PAINTER` on, a canvas decoded by `createImageBitmap` instead). A machine that cannot hold
	// the rate is not played behind the sound: the gate says so and the stream restarts from the
	// playhead one rung cheaper (`createLadder`, `playback-sync.ts`), halving the rate before it
	// narrows the picture.
	//
	// **With the GPU preview on, the GPU may play the session instead** (`gpu-playback.ts`): the frame
	// pump (`frame-pump.svelte.ts`) asks the backend for the picture of the time that is audible now,
	// once per animation frame, and the first answer decides the session — `gpu`, or `stream` with the
	// reasons, in which case the stream below starts as it always did. Once the GPU has the session it
	// keeps it until the engine says where it will stop drawing (`ahead`), and the stream is started
	// just early enough to carry on from there; the GPU's last frame stays on the surface until the
	// stream's first one is shown. A session given up on (a frame failed, the GPU fell behind or went silent)
	// stays the stream's until the playhead is moved on purpose or the cut is edited; one that stopped where the
	// engine said is taken back by the GPU once the play is past what was in its way (`TakeBack`, below).
	let streaming = $state(false);
	let stopStream: (() => void) | null = null;
	let canvasEl = $state<HTMLCanvasElement | null>(null);
	/** Bumped when the stream has fallen so far behind the clock that it is worth
	 *  restarting it from where playback has actually got to. */
	let resyncs = $state(0);
	/** How far down the ladder the stream is for this cut at this width, and where the next one starts.
	 *  Not reactive: it is read when the stream (re)starts, not watched. */
	const ladder = createLadder();
	/** The GPU's play session, being decided or played (null: the stream's, or not playing). The pump reads it. */
	let gpuPlay = $state.raw<GpuPlayback | null>(null);
	/** Starts the stream beside the GPU's session (`takeover`: that session stays on the screen until the
	 *  stream's first frame, from `handover.at` on, is shown); set by the playback effect while it runs. */
	let beginStream: ((handover: PlayAhead | null, takeover: boolean) => void) | null = null;
	/** The play the GPU was given up on in: not tried again until the playhead is moved on purpose or the
	 *  cut is edited (a restart of the stream for lag is neither). */
	let gpuBarred: { seek: number; timeline: unknown } | null = null;
	/** The rate the GPU's session was asked for at: the cut's own. */
	let playFps = 30;
	/** The output latency the stream that took a GPU session over reads the clock less (the audible time the GPU
	 *  drew in), for the restarts of that stream in the same play; 0 for a stream that never was one. */
	let takeoverLatency = 0;
	/** The GPU taking the play back from the stream that took it over (`TakeBack`): null when it does not (the play
	 *  is the GPU's, the GPU gave up, or nothing said where it stopped). Not reactive: the clock drives it. */
	let takeBack: TakeBack | null = null;
	/** The GPU's session that takes the play back is about to begin or has begun: the route is the surface's again
	 *  while the stream still paints the pane under it, until the GPU's first frame is on the screen. */
	let returning = $state(false);
	/** Stops the stream once the GPU has taken the play back; set by the playback effect while it runs. */
	let endStreamForGpu: (() => void) | null = null;
	/** What the first frame of a session that took a play back cost, as the last one measured it (null before any):
	 *  the next take-back's session begins this long before the time made ready, so its first frame is on the screen
	 *  when the play gets there. */
	let learnedLead: number | null = null;
	/** The steady round trip of the session the stream took over: the estimate before any take-back was measured. */
	let handoverTrip = 0;
	/** How long before the time made ready the GPU's session begins: the learned first frame, else the steady round
	 *  trip, else 50 ms, and never less than a frame. */
	const firstFrameLead = () => Math.max(learnedLead ?? (handoverTrip > 0 ? handoverTrip : 0.05), 1 / playFps);
	/** What the playback effect last saw of the play: an edit or a resize re-runs it mid-play (its GPU session is
	 *  rebuilt from the audible picture, no earlier than the playhead the play began at), a seek or a Play from rest
	 *  does not (`playSession`). */
	let playRun: PlayRun = NO_PLAY;

	// Every seek or edit restarts the stream, so a timeline that cannot render
	// would raise the same failure on each restart; say it once per spell.
	let lastPlaybackError = { message: '', at: 0 };
	/** Set while playback cannot start because "Proxy only" is waiting for a clip's proxy: the
	 *  message the backend gave (naming the clip and how far its proxy is). Not an error — it
	 *  clears when a proxy lands (the stream restarts then) and the picture on show stays. */
	let playbackWaiting = $state<string | null>(null);

	// What the waiting is for: while either chip is drawn the queue is read (and not otherwise), so the chip can say how many
	// proxies are ahead and how long they should take, and opens the panel that lists them.
	const waitingChip = $derived(playbackWaiting !== null || waitingOnProxy !== null);
	$effect(() => {
		if (!waitingChip) return;
		return proxyQueue.watch();
	});
	const queueLine = $derived(hudLine(proxyQueue.queue));
	const queueDetail = $derived(queueSentence(proxyQueue.queue, new Date(proxyQueue.readAt)));
	/** The tip of a waiting chip: what it is waiting for, the queue in a sentence, and that a click opens it. */
	const waitingTip = (what: string) => ({ text: what, detail: [queueDetail, OPEN_QUEUE_HINT].filter(Boolean).join(' ') });
	function openQueue(e: MouseEvent) {
		workspace.show('proxyQueue');
		// A pointer click does not leave focus on the chip: a focused button swallows Space, the transport's key.
		if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
	}
	function reportPlaybackError(message: string) {
		if (isProxyWaitMessage(message)) {
			playbackWaiting = message;
			return;
		}
		const now = Date.now();
		if (message === lastPlaybackError.message && now - lastPlaybackError.at < 15_000) return;
		lastPlaybackError = { message, at: now };
		toast.error(`Playback preview failed: ${message}`);
	}

	function endStream() {
		stopStream?.();
		stopStream = null;
		streaming = false;
	}

	/** The GPU's session goes to the stream: at once (`now`), or when the playhead has got to where the GPU stops. */
	function handOverToStream(pb: GpuPlayback, ahead: PlayAhead | null, now: boolean, why: string) {
		if (gpuPlay !== pb || !beginStream || pb.handingOver) return;
		// The session that was to take the play back from the stream did not draw: the stream, which never stopped, plays on.
		if (returning) {
			abandonTakeBack(pb, why);
			return;
		}
		logFrontend(
			'info',
			`GPU playback hands over to the stream${now ? ' at once' : ` at ${ahead?.handover.toFixed(2)} s`}: ${why}` +
				` (${pb.drawn} frames drawn, ${pb.repeated} repeated, round trip ${Math.round(pb.roundTrip * 1000)} ms)`,
			'playback'
		);
		gpuBarred = { seek: ui.seekEpoch, timeline: editor.timeline };
		// Past where the GPU stops it may take the play back, unless it failed, fell behind or stopped answering.
		takeBack = pb.resumable && ahead ? new TakeBack(ahead.at) : null;
		// What a session's first frame costs is more than its steady round trip (it opens the cursors): the take-back that
		// follows begins by that, until one has been measured.
		handoverTrip = firstFrameCost(pb, handoverTrip || null) ?? 0;
		// What the stream is told about where the GPU stops: an at-once hand-over has no use for a refusal that
		// is still ahead (the pane would hold the GPU's last picture until the stream got there).
		const stops = takeoverAhead(ahead, now, ui.time - pb.offsetAt(ui.time), pb.roundTrip, playFps);
		if (now) pb.end();
		pb.handOver();
		beginStream(stops, true);
	}

	$effect(() => {
		// Restart the stream whenever what it is rendering changes: play/pause,
		// shuttle rate, a deliberate seek, an edit to the timeline it composited
		// from, or the width the pane asks for. Deliberately *not* `ui.time` — that
		// ticks with every animation frame during playback, and depending on it would
		// tear down and respawn ffmpeg 60 times a second.
		// A stream (or a GPU session) is for a picture on show: behind another tab the sound plays on and no
		// frames are made; coming back to the front starts the picture again from where the sound is.
		const plays = picturePlays({ playing: ui.playing, rate: ui.rate, hasClips, shown });
		void ui.seekEpoch;
		void resyncs;
		const timeline = editor.timeline;
		const epoch = ui.previewEpoch;
		const box = boxWidth;
		playbackWaiting = null;
		if (!plays) {
			endStream();
			takeoverLatency = 0;
			playRun = NO_PLAY;
			takeBack = null;
			returning = false;
			return;
		}
		const session = untrack(() => playSession(playRun, ui.time, ui.seekEpoch, audio.outputLatency()));
		playRun = session.run;
		// Whether the GPU plays this session is decided here, once: the route as it is now (the setting, a
		// surface, nothing over the frame that the surface cannot show) and no earlier give-up of this play.
		const gpu = untrack(() => {
			const barred = gpuBarred !== null && gpuBarred.seek === ui.seekEpoch && gpuBarred.timeline === timeline;
			// A stream that is not the continuation of a takeover of this play reads the clock as it always did, and
			// a take-back belongs to the play it was for.
			if (!barred) {
				takeoverLatency = 0;
				takeBack = null;
			}
			returning = false;
			return mayPlayOnGpu({ enabled: settings.gpuPreview, via: route.via, barred, stuck: frames.gpuStuck });
		});
		let active = true;
		let stopped: (() => void) | null = null;

		/** Start the stream; returns what stops it. With `takeover` the GPU's session is still on the screen
		 *  and the stream does not take the pane until its first frame at or past where the GPU stops. */
		const startStream = (handover: PlayAhead | null, takeover: boolean): (() => void) => {
			// The width is the one the still is asked at, held to the source at the playhead; read
			// untracked, since that source changes as the playhead crosses clips and the stream
			// is not restarted for it.
			// A stream that takes a session over from the GPU carries on in the time the GPU draws: the audible
			// one (the clock less the sound's output latency), and from where the engine said it may start
			// (`handover`), or the fade or transition the refused frame sits in is cut off.
			const { rung, request, from, offset, lead, cheaper, heal, retime } = untrack(() =>
				ladder.start(
					{ timeline, epoch, width: box },
					{
						fps: renderedFps(editor.timeline, editor.assets),
						width: frameWidth,
						playhead: ui.time,
						duration: renderedDuration(editor.timeline),
						latency: takeover ? (gpuPlay?.settledOffsetAt(ui.time) ?? 0) : takeoverLatency,
						ahead: takeover ? handover : null,
						takeover
					}
				)
			);
			if (takeover) takeoverLatency = offset;
			let live = true;
			let taken = !takeover;
			// At the cheapest rung there is nothing to restart into, and a restart costs an ffmpeg spawn on a
			// machine that is already short: the frames are skipped to the resync, as they were before.
			// A stream a lag restart started a moment ago is not offered a restart for healing either: a stall that
			// comes with every start would be restarted over and over, paying itself again each time.
			const verdict = createFrameGate({
				fps: rung.fps,
				overloadAfter: cheaper ? undefined : Infinity,
				healWatch: heal ? undefined : Infinity,
				lead,
				retime
			});
			const painter = CANVAS_PAINTER
				? createStreamPainter({
						decode: decodeJpeg,
						paint: (picture) => {
							if (!canvasEl) return;
							paintPicture(canvasEl, picture);
							frames.streamDrawn(picture.width / picture.height);
						}
					})
				: null;
			let restarted = '';
			// A stream that takes the pane over from the GPU is not `streaming` (the route is still the
			// surface's) until its first frame is shown.
			streaming = !takeover;
			const stop = startPlayback(
				from,
				request,
				(f) => {
					if (!live) return;
					// The audio clock owns time; picture chases it.
					const call = verdict(ui.time - offset - f.time, performance.now() / 1000);
					// This stream was led by a guess at its start-up and the guess was wrong by more than a frame may
					// drift: the backend paces from its first frame, so it would stay that far from the sound. What it
					// took is this cut's start-up from now on. A takeover that has not taken the pane yet starts again,
					// led by that, as one (the GPU's session goes on drawing, so nothing older than the GPU's last picture
					// shows); one that is on the pane plays on, since a restart would freeze it and the next stream is led
					// right. Not restarted from inside the callback.
					if (call === 'retime') {
						const helps = ladder.retimed(verdict.floor());
						if (restartsOnRetime(taken, helps)) {
							live = false;
							restarted = call;
							queueMicrotask(() => {
								if (!active || !stopped) return;
								stopped();
								stopped = null;
								beginStream?.(handover, true);
							});
							return;
						}
					}
					switch (call) {
						case 'resync':
						case 'degrade': {
							// Compositing can't keep up with real time on this timeline. Playing
							// the backlog out would run the picture in slow motion against the
							// sound, and dropping it forever would freeze the pane — so jump the
							// stream forward to where playback has actually got to, and when it
							// is slow rather than stalled, at a cost the machine can carry.
							live = false;
							restarted = call;
							ladder.restarted(call, verdict.floor());
							resyncs++;
							return;
						}
						case 'skip':
							// A frame the clock has moved past would drag the picture behind the
							// sound, so wait for one that still applies.
							return;
						case 'retime':
						case 'show':
							if (!taken) {
								// The GPU draws up to where the engine said it stops: the stream's frames before that
								// are not the pane's, and the GPU's last one stays until one at or past it is here.
								if (handover && f.time < handover.at - 0.5 / rung.fps) return;
								taken = true;
								streaming = true;
								const pb = gpuPlay;
								gpuPlay = null;
								pb?.end();
							}
							// Only a frame that is shown is turned into anything: the data URL is built here, not
							// before the gate has had its say.
							if (painter) painter.push(f.jpeg);
							else frames.showStreamed(jpegDataUrl(f.jpeg));
					}
				},
				reportPlaybackError
			);
			stopStream = stop;
			return () => {
				live = false;
				painter?.stop();
				stop();
				if (stopStream === stop) stopStream = null;
				streaming = false;
				// What the gate dropped is the one number that says whether this stream was smooth, so a stream
				// that dropped anything leaves a line in the log (a clean one would only be noise).
				ladder.ended(verdict.floor());
				const seen = verdict.stats();
				const painted = painter?.stats();
				if (seen.skipped > 0 || restarted || (painted && painted.failed + painted.discarded + painted.replaced > 0)) {
					logFrontend(
						'info',
						`playback stream ended: ${rung.fps} fps at ${rung.width} px, shown ${seen.shown}, skipped ${seen.skipped}` +
							`${restarted ? `, restarted (${restarted})` : ''}${painted ? `, painter ${JSON.stringify(painted)}` : ''}`,
						'playback'
					);
				}
			};
		};

		beginStream = (handover, takeover) => {
			if (!active || stopped) return;
			stopped = startStream(handover, takeover);
		};
		endStreamForGpu = () => {
			stopped?.();
			stopped = null;
		};
		if (gpu) {
			// The pump takes it from here: its first request decides, and a `stream` answer comes back as `handOverToStream`.
			playFps = untrack(() => playbackFps(renderedFps(editor.timeline, editor.assets)));
			gpuPlay = new GpuPlayback(playFps, session.from, session.running);
		} else {
			beginStream(null, false);
		}
		return () => {
			active = false;
			beginStream = null;
			endStreamForGpu = null;
			const pb = gpuPlay;
			gpuPlay = null;
			pb?.end();
			stopped?.();
			stopped = null;
			if (pb && (pb.drawn > 0 || pb.repeated > 0) && !pb.handingOver) {
				logFrontend(
					'info',
					`GPU playback ended: ${pb.drawn} frames drawn, ${pb.repeated} repeated, round trip ${Math.round(pb.roundTrip * 1000)} ms`,
					'playback'
				);
			}
		};
	});

	// The GPU takes the play back from the stream (`TakeBack`): the clock asks the backend where, brings the surface's
	// route back a moment before, begins the GPU's session from the time made ready, and stops the stream once the
	// session's first frame is on the screen.
	$effect(() => {
		const clock = ui.time;
		if (!streaming || !ui.playing || !takeBack) return;
		untrack(() => tickTakeBack(clock));
	});
	$effect(() => {
		if (returning && frames.gpuShown) untrack(finishTakeBack);
	});

	/** The time the picture on the pane is in at `clock`: the stream reads the clock less `takeoverLatency` (the sound's
	 *  when it took a GPU session over, nothing when it never was the GPU's). */
	const shownAt = (clock: number) => shownTime(clock, takeoverLatency);

	function tickTakeBack(clock: number) {
		const tb = takeBack;
		if (!tb || tb.over || gpuPlay) return;
		const heard = shownAt(clock);
		if (tb.missed(heard)) {
			returning = false;
			tb.retry(heard);
		}
		const lead = firstFrameLead();
		const at = tb.ask(heard, lead);
		if (at !== null) {
			void askTakeBack(tb, at);
			return;
		}
		if (tb.showing(heard, lead)) returning = true;
		if (returning && tb.resume !== null && tb.due(heard, lead)) {
			// In the time the stream's picture is in: the sound's when the stream was the GPU's, the plain clock when it
			// never was, and the session eases from that into the sound's rather than stepping the picture back.
			gpuPlay = new GpuPlayback(playFps, tb.resume, true, takeoverLatency);
		}
	}

	/** Ask the backend where, from `at` on, the GPU takes the play back (it makes the play from there ready). A request
	 *  that fails is "not yet", as one a newer request replaced is: only the backend saying so ends the take-back. */
	async function askTakeBack(tb: TakeBack, at: number) {
		let result: PreviewFrameResult | null = null;
		const asked = performance.now();
		try {
			result = await frames.ready(at, route.overlays, frameWidth ?? 960, nextSession());
		} catch (error) {
			logFrontend('warn', `asking where the GPU takes the play back failed: ${error instanceof Error ? error.message : String(error)}`, 'playback');
		}
		if (tb.answer(result, (performance.now() - asked) / 1000) === 'never' && takeBack === tb) {
			logFrontend('info', `GPU playback will not take this play back: ${result?.reasons.join('; ') ?? ''}`, 'playback');
			takeBack = null;
		}
	}

	/** The GPU's session drew its first frame: the play is the GPU's again, and the stream under it stops. */
	function finishTakeBack() {
		const pb = gpuPlay;
		if (!pb || pb.drawn === 0) return;
		logFrontend('info', `GPU playback took the play back from the stream at ${pb.from.toFixed(2)} s`, 'playback');
		// What this first frame cost is how early the next take-back begins its session.
		learnedLead = firstFrameCost(pb, learnedLead);
		takeBack?.end();
		takeBack = null;
		returning = false;
		gpuBarred = null;
		endStreamForGpu?.();
	}

	/** The session that was to take the play back declined or failed before it drew: the stream plays on. A decline
	 *  (a refused frame ahead, bounds not delivered yet, something over the frame) is asked about again after the
	 *  take-back's wait; a failure (the request, a frame, the rate, a silent backend) ends it for the play. */
	function abandonTakeBack(pb: GpuPlayback, why: string) {
		logFrontend('info', `GPU playback did not take the play back from the stream: ${why}`, 'playback');
		pb.end();
		gpuPlay = null;
		returning = false;
		if (takeBack && !pb.failed) takeBack.retry(shownAt(ui.time));
		else {
			takeBack?.end();
			takeBack = null;
		}
	}

	// Keep the preview in step with the playhead *and* the edit state: re-render on every playhead
	// move, on every timeline change (an Inspector edit reassigns `editor.timeline`), when a proxy
	// becomes ready, on a change of route (the GPU takes a frame over, or hands it back for a title
	// box) and when the surface moved. Suspended while the stream is feeding frames, so the two
	// don't fight over the pane. What it depends on is what `run` reads, and nothing else.
	$effect(() => frames.run());
	// The panel going away takes the frame fetching's limits with it (a request in flight would otherwise answer a panel that is gone).
	$effect(() => () => frames.dispose());

	// Read the bar's width when it mounts (again after the next frame, once layout has
	// settled), when it resizes and when the window does. A read that finds no width
	// (a hidden dock tab, a rebuild) leaves it unknown rather than zero.
	$effect(() => {
		const el = barEl;
		if (!el) return;
		// In whichever window the panel is: measured again when it moves to another.
		void windows.version;
		const win = windowOf(el);
		const read = () => (barWidth = measuredWidth(el.clientWidth));
		read();
		const settled = win.requestAnimationFrame(read);
		const observer = resizeObserverFor(el, read);
		observer.observe(el);
		win.addEventListener('resize', read);
		return () => {
			win.cancelAnimationFrame(settled);
			observer.disconnect();
			win.removeEventListener('resize', read);
		};
	});

	// The preview pane is the delivery frame, not a fixed 16:9 window: cutting a
	// Reel against a landscape box would hide the very crop that decides the shot.
	const delivery = $derived(editor.timeline.format ?? null);
	const aspect = $derived(delivery ? delivery.width / delivery.height : 16 / 9);
	// Which axis binds depends on the pane's shape as much as the frame's — a 1:1
	// frame is height-bound in a wide pane, and choosing by `aspect < 1` alone
	// squashed it to the pane's height at full width. `100cqh` reads the pane's
	// own height (it declares `container-type:size`), so one rule covers every
	// orientation: never wider than the pane, never taller than the pane. (A 720 px cap used to sit
	// here: 62 % of the pane at 1920×1080, a postage stamp at 2560×1440.)
	const frameBox = $derived(`width:min(100%, calc(100cqh * ${aspect}))`);

	// Roughly where a phone's UI covers a vertical video: the top status strip,
	// the caption / button rail along the bottom, and the action column on the
	// right. Percentages of the frame, deliberately generous — every app differs,
	// so this is "keep the subject out of here", not a pixel contract.
	const CHROME = { top: 0.08, bottom: 0.2, right: 0.14 };
	const showGuides = $derived(settings.safeAreas && !!delivery && aspect < 1.2);

	// The shapes an export will also write (Deliver › Shapes to write, `ui.deliverShapes`, as `formatsFor` hands them to
	// the export, each with its own fit): a Fill & crop shape's centred window on the picture the cut renders, a Fit
	// shape's label that it keeps the whole frame (`shape-guides.ts`). Drawn over the frame's own picture area (the canvas,
	// letterboxed in the pane as the transform handles' is), and only while paused: during a play they are not drawn, so
	// they never send the GPU preview or GPU playback to the JPEG.
	const canvas = $derived(renderCanvas(editor.timeline, editor.assets));
	const canvasRect = $derived(containRect(canvas.width / canvas.height, aspect));
	const shapes = $derived(empty || ui.playing || streaming ? [] : shapeGuides(canvas, formatsFor(ui.deliverShapes)));
	/** The line each window is drawn in (and its label shows a sample of), in the order the windows come. */
	const GUIDE_LINES = ['dashed', 'dotted', 'solid'] as const;
	/** The HUD's height as drawn (its chips wrap onto more rows in a narrow pane): the shape labels start under it. */
	let hudHeight = $state(19);

	// "Playhead is outside <clip> — Go to clip" (`off-playhead.ts` says when): the Preview shows the frame under the
	// playhead, and a look put on a clip it is not on changes nothing to be seen. Pressing it puts the playhead on the clip.
	// Not while playing: the playhead is passing over clips, and the chip would flicker as it went.
	const offPlayhead = $derived(
		ui.playing
			? null
			: offPlayheadChip({
					timeline: editor.timeline,
					workspace: workspace.shown,
					playhead: ui.time,
					selected: editor.selectedClipId,
					selection: editor.selectedSet,
					look: ui.lookOffPlayhead,
					settled: settled.look
				})
	);
	const offPlayheadName = $derived.by(() => {
		const id = offPlayhead?.clipId;
		const c = id ? editor.timeline.tracks.flatMap((t) => t.clips).find((x) => x.id === id) : undefined;
		if (!c) return '';
		const title = titleOf(c);
		return title ? titleName(title) : editor.assetName(c.asset_id);
	});
	function goToOffPlayhead(e: MouseEvent) {
		const chip = offPlayhead;
		if (!chip) return;
		settled.look = ui.lookOffPlayhead?.epoch ?? settled.look;
		ui.goToClip(chip.clipId);
		// A pointer click does not leave focus on the chip: a focused button swallows Space, the transport's key.
		if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
	}


	// ---- titles: move and resize them where they are drawn -----------------------
	//
	// A title is centred on (pos_x, pos_y), both fractions of the frame, and its
	// font is `size` of the frame's height — so the box is laid out in the same
	// units: `cqh` against this layer (a size container, exactly the frame the
	// engine draws into), with the browser's own text metrics standing in for
	// drawtext's. The layer covers the picture rather than the pane, because a
	// source that is not the frame's shape is letterboxed inside it and the
	// fractions are of what is drawn.

	const layerBox = $derived.by(() => {
		if ((!frameUrl && !gpuShown && !streamShown) || !imgAspect) return 'inset:0';
		const r = containRect(imgAspect, aspect);
		return `left:${r.left}%;top:${r.top}%;width:${r.width}%;height:${r.height}%`;
	});

	const titlesHere = $derived.by(() => {
		if (ui.playing || empty || editor.previewingStaged) return [];
		const here = editor.overlays.filter((o) => isVisibleAt(o, ui.time));
		return here.sort((a, b) => Number(a.id === editor.selectedOverlayId) - Number(b.id === editor.selectedOverlayId));
	});

	// The selected animated SVG title, as a placement box over the rectangle the engine fits its artwork into
	// (fractions of the same frame the titles are laid out in). The artwork itself is in the picture the engine
	// rendered: the page draws only the box, never the SVG. Like the title boxes it is out of the way while playing, and while a proposal is previewed (read-only).
	const svgBox = $derived.by(() => {
		const o = editor.selectedSvgOverlay;
		return o && !ui.playing && !empty && !editor.previewingStaged && isVisibleAt(o, ui.time) ? o : null;
	});

	// ---- titles: typed where they are drawn ----------------------------------------------------------
	//
	// A double-click on a title's box (or Enter on the selected box) opens a field over it (`title-editor.ts` says what it
	// may hold: a plain title its lines, or one line when it has a box; an animated preset title its text and, where it draws
	// one, a subtitle). Keys typed there are the field's (the page leaves a text field alone: Space types a space, the
	// undo key undoes typing). It writes ONE edit when it is left — Enter, or focus going elsewhere in the window — and
	// none on Escape. A window that loses focus keeps the field open. Only while the box is on screen: paused, no proposal
	// previewed; the field goes, unwritten, with its box.
	/** `from` is what the field opened on (the text as it is drawn); `refused` the engine's reason the last try to leave
	 *  it could not be written — the field stays open with what was typed. */
	type TextEdit = { kind: 'title' | 'svg'; id: string; lines: 1 | 2; many?: boolean; value: string; from: string; refused: string | null };
	let textEdit = $state<TextEdit | null>(null);
	/** What each preset takes (`list_svg_presets`, read once): whether its field has a second line. */
	let presetInfos = $state<SvgPresetInfo[] | null>(null);
	$effect(() => {
		void svgPresetInfos().then(
			(list) => (presetInfos = list),
			() => {}
		);
	});
	const infoOf = (kind: string) => presetInfos?.find((i) => i.kind === kind);
	/** Lines a field over this animated title has: 0 when its text is not the page's to set (custom, template). */
	const svgLines = (o: SvgOverlay) => presetLines(o, o.preset ? infoOf(o.preset.kind) : undefined);

	function openTitleEditor(o: TextOverlay) {
		if (textEdit || tdrag || sdrag || ui.playing || holdForPreview()) return;
		editor.selectOverlay(o.id);
		// The text as it is drawn: the lines of a title with no box (an agent's `Name\nRole`), the one line of one with a box.
		const value = plainTitleText(o);
		textEdit = { kind: 'title', id: o.id, lines: 1, many: !titleHasBox(o), value, from: value, refused: null };
	}
	function openSvgEditor(o: SvgOverlay) {
		const lines = svgLines(o);
		if (lines === 0 || textEdit || tdrag || sdrag || ui.playing || holdForPreview()) return;
		const value = presetText(o, lines);
		textEdit = { kind: 'svg', id: o.id, lines, value, from: value, refused: null };
	}
	/** The field takes the keyboard as it opens, everything selected (typing replaces it). */
	const focusField = (el: HTMLInputElement | HTMLTextAreaElement) => {
		el.focus({ preventScroll: true });
		el.select();
	};
	/** Give the keyboard back to the box the field was over (after Enter or Escape, so Enter opens it again). */
	function refocusBox(t: TextEdit) {
		void tick().then(() => {
			const box = layerEl?.querySelector<HTMLElement>(`[data-${t.kind === 'title' ? 'title' : 'svg'}-box][data-overlay-id="${CSS.escape(t.id)}"]`);
			box?.focus({ preventScroll: true });
		});
	}
	/** What leaving the field would write, worked out before it closes: an edit, nothing (it draws what the title draws),
	 *  or the engine's refusal. */
	function planTextEdit(t: TextEdit): { run: () => Promise<unknown> } | { refused: string } | null {
		if (t.value === t.from) return null;
		if (t.kind === 'title') {
			const o = editor.overlays.find((x) => x.id === t.id);
			if (!o) return null;
			const text = plainTitleEdit(o, t.value);
			if (text === null) return null;
			const refused = plainTitleRefusal(o, t.value);
			return refused ? { refused } : { run: () => editor.updateOverlay(o.id, { text }) };
		}
		const o = editor.svgOverlays.find((x) => x.id === t.id);
		const got = o ? presetEdit(o, t.value, t.lines) : null;
		if (!o || !got) return null;
		return 'refused' in got ? got : { run: () => editor.updateSvgOverlay(o.id, got.patch) };
	}
	/** Leave the field: with `write`, ONE edit if what it holds draws differently from the title; without, nothing. What
	 *  the engine would refuse (a preset with no text, a line over its limit) keeps the field open with the reason. */
	async function closeTextEdit(write: boolean, refocus = false, refused?: () => void) {
		const t = textEdit;
		if (!t) return;
		const planned = write ? planTextEdit(t) : null;
		if (planned && 'refused' in planned) {
			textEdit = { ...t, refused: planned.refused };
			refused?.();
			return;
		}
		textEdit = null;
		if (refocus) refocusBox(t);
		if (!planned || holdForPreview()) return;
		try {
			await planned.run();
		} catch (err) {
			report(err);
		}
	}
	/** The note under a field: why it could not be written, else what it holds. */
	const fieldNote = (t: TextEdit, note: string) =>
		t.refused ? `Not written: ${t.refused}. Escape puts the title back.` : note;
	function onFieldInput(e: Event) {
		const el = e.currentTarget as HTMLInputElement | HTMLTextAreaElement;
		if (!textEdit) return;
		// A title with no box holds its lines; the others are folded where they were pasted.
		const value = textEdit.many ? el.value : fitLines(el.value, textEdit.lines);
		if (value !== el.value) {
			// A paste of more lines than the field has: folded where it was put, the caret after it.
			const at = el.selectionStart ?? value.length;
			el.value = value;
			el.setSelectionRange(Math.min(at, value.length), Math.min(at, value.length));
		}
		textEdit = { ...textEdit, value, refused: null };
	}
	function onFieldKey(e: KeyboardEvent) {
		const t = textEdit;
		// A key that is part of an input method's composition (Enter choosing a candidate, Escape dropping it) is the IME's.
		if (!t || e.isComposing || e.keyCode === 229) return;
		if (e.key === 'Escape') {
			e.preventDefault();
			e.stopPropagation();
			void closeTextEdit(false, true);
		} else if (e.key === 'Enter') {
			// A second line is typed with Enter while there is room for one (a title's with Shift+Enter, its field being all
			// lines); otherwise Enter keeps what was typed.
			const room = t.many ? e.shiftKey : t.lines === 2 && !t.value.includes('\n') && !(e.ctrlKey || e.metaKey);
			if (room) return;
			e.preventDefault();
			void closeTextEdit(true, true);
		}
	}
	function onFieldBlur(e: FocusEvent) {
		const field = e.currentTarget as HTMLInputElement | HTMLTextAreaElement;
		// The window lost focus (another app, a native dialog): the field stays as it is, and is still focused on return.
		if (!documentOf(field).hasFocus()) return;
		// Left for something that is not another text field, a refusal takes the keyboard back to the field, so its note
		// ("Escape puts the title back") is true; one typed into elsewhere keeps its keyboard.
		const to = e.relatedTarget instanceof Element ? e.relatedTarget : null;
		const typing = !!to?.closest('input:not([type="range"]):not([type="checkbox"]):not([type="radio"]), textarea, select, [contenteditable="true"]');
		void closeTextEdit(true, false, () => {
			if (!typing) void tick().then(() => field.isConnected && field.focus({ preventScroll: true }));
		});
	}
	// The field goes, unwritten, with its box (playback started, the title left the playhead or was removed).
	$effect(() => {
		const t = textEdit;
		if (!t) return;
		const here = t.kind === 'title' ? titlesHere.some((o) => o.id === t.id) : svgBox?.id === t.id;
		if (!here) untrack(() => void closeTextEdit(false));
	});
	function onBoxKey(e: KeyboardEvent, open: () => void) {
		if (e.key !== 'Enter' || e.repeat || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
		e.preventDefault();
		open();
	}

	// The selected clip's transform handles (`TransformHandles.svelte`): out of the way like the title boxes while
	// playing, while a proposal is previewed and while the trim monitor stands in for the picture.
	const handlesActive = $derived(!empty && !ui.playing && !streaming && !editor.previewingStaged && !ui.trimMonitor);
	let handlesShown = $state(false);
	let pathShown = $state(false);
	let maskShown = $state(false);

	// ---- the GPU preview: how the frame is produced, and where the surface is ------------
	//
	// With the setting off none of this runs: the route is the JPEG path, nothing is observed and
	// no command is sent. With it on, the backend is asked for each frame and says which renderer
	// made it; the surface it draws into sits behind (or, on X11, over) the frame below.

	/** Something of the page is on top of the frame (a dialog, a menu): only the poll below can
	 *  know, since the DOM does not say. Only a surface above the page is hurt by it. */
	let covered = $state(false);
	let rootEl = $state<HTMLElement | null>(null);
	/** The panel is in a window of its own. The surface and the bounds it is told are the editor
	 *  window's, so there the frame is the JPEG, as it is with the setting off. */
	const detached = $derived.by(() => {
		void windows.version;
		return rootEl ? windowOf(rootEl) !== window : false;
	});
	const route = $derived(
		routePreview({
			enabled: settings.gpuPreview,
			supported: gpuPreview.status?.supported ?? false,
			detached,
			overlaysCapable: gpuPreview.status?.overlays ?? false,
			streaming: streaming && !returning,
			empty,
			titlesShown: titlesHere.length > 0 || svgBox !== null,
			handles: handlesShown || pathShown || maskShown || textEdit !== null,
			trimMonitor: !!ui.trimMonitor,
			guides: showGuides || shapes.length > 0,
			covered
		})
	);
	// The route is a fresh object whenever any input is recomputed (the titles under the playhead
	// are a new array each tick); what an effect may depend on is its primitives, which only
	// notify when they change.
	const routeVia = $derived(route.via);
	const routeOverlays = $derived(route.overlays);
	const routeWhy = $derived(route.why);
	const technique = $derived(gpuPreview.status?.technique ?? null);
	/** The native surface is what is on show in the frame. */
	const onSurface = $derived(routeVia === 'gpu' && surfaceShowing(route, gpuPreview.renderer) && gpuShown);

	let frameEl = $state<HTMLElement | null>(null);
	let matteEl = $state<HTMLElement | null>(null);
	let backdropEl = $state<HTMLElement | null>(null);
	let surroundEl = $state<HTMLElement | null>(null);

	// How wide a frame to ask for: the picture's box as it is drawn (CSS px, at this window's pixel
	// ratio — a detached window may be on another screen), in the steps of `preview-size.ts`. Null
	// until the box has been measured, so the pump asks nothing at a guess; a box with no width (the
	// panel is in a hidden tab) is not a measurement, and keeps the last one or waits. A change settles
	// first (`RESIZE_SETTLE_MS`): dragging a panel edge is a stream of sizes, and each width asked for
	// is an FFmpeg composite. A window moved to a monitor of another pixel ratio fires neither the
	// observer nor `resize`, so the ratio is watched through its own media query.
	let boxWidth = $state<number | null>(null);
	$effect(() => {
		const el = frameEl;
		if (!el) return;
		void windows.version;
		const win = windowOf(el);
		const measure = () => {
			if (el.clientWidth > 0) boxWidth = requestWidth(el.clientWidth, win.devicePixelRatio);
		};
		measure();
		let timer: ReturnType<typeof setTimeout> | undefined;
		const settle = () => {
			clearTimeout(timer);
			timer = setTimeout(measure, RESIZE_SETTLE_MS);
		};
		const observer = resizeObserverFor(el, settle);
		observer.observe(el);
		win.addEventListener('resize', settle);
		let ratio: MediaQueryList | null = null;
		const onRatio = () => {
			settle();
			watchRatio();
		};
		const watchRatio = () => {
			ratio?.removeEventListener('change', onRatio);
			ratio = win.matchMedia(dprQuery(win.devicePixelRatio));
			ratio.addEventListener('change', onRatio);
		};
		watchRatio();
		return () => {
			clearTimeout(timer);
			observer.disconnect();
			win.removeEventListener('resize', settle);
			ratio?.removeEventListener('change', onRatio);
		};
	});
	// What is asked is the box's width, held to the widest source the preview actually reads: the default
	// proxy is 1280 px wide, and a 1440 or 1920 px frame composited from it is the same picture upscaled, at
	// several times the decode cost on every scrub frame. With a delivery frame set the canvas is not the
	// source's shape (a 16:9 proxy under a 9:16 canvas is cropped and scaled by the fit), so the source's
	// width says nothing about the canvas's and the box's is asked as it is — the backend never goes past
	// the frame's own width.
	const sourceWidth = $derived(
		editor.timeline.format
			? null
			: previewSourceWidth(editor.timeline, editor.assets, mediaStatus.proxies, settings.previewSource, settings.proxySize, ui.time)
	);
	const frameWidth = $derived(boxWidth === null ? null : capToSource(boxWidth, sourceWidth));
	$effect(() => {
		ui.previewWidth = frameWidth;
	});
	// The status bar names the renderer of the frame on screen; the panel closed leaves none on screen (the surface was
	// hidden by the bounds below). Behind another tab it is the effect further down that says nothing.
	$effect(() => () =>
		untrack(() => {
			frames.surfaceGone();
			gpuPreview.clear();
		})
	);
	/** Bumped when the backend has taken a new place for the surface: the frame is drawn again. */
	let boundsEpoch = $state(0);
	let wantedBounds: PreviewBoundsReport | null = null;
	let sentBounds: PreviewBoundsReport | null = null;
	const sendBounds = singleFlight(async () => {
		const next = wantedBounds;
		if (!next || sameReport(sentBounds, next)) return;
		await setPreviewBounds(next);
		const moved = !sentBounds || next.x !== sentBounds.x || next.y !== sentBounds.y || next.width !== sentBounds.width || next.height !== sentBounds.height;
		sentBounds = next;
		if (next.visible && moved) boundsEpoch++;
	});

	/** The frame's content box (inside its border) in CSS pixels, or null when it is not laid out. */
	function frameRect() {
		const el = frameEl;
		if (!el || !el.isConnected) return null;
		const r = el.getBoundingClientRect();
		const w = el.clientWidth;
		const h = el.clientHeight;
		return w > 0 && h > 0 ? { left: r.left + el.clientLeft, top: r.top + el.clientTop, width: w, height: h } : null;
	}

	/** Whether anything but the frame (and what it holds) is the topmost thing at the frame's points. */
	function frameCovered(): boolean {
		const el = frameEl;
		const rect = frameRect();
		if (!el || !rect) return false;
		return anyCovered(samplePoints(rect), (x, y) => {
			const hit = document.elementFromPoint(x, y);
			return hit ? el.contains(hit) : null;
		});
	}

	function measure(wantSurface: boolean): PreviewBoundsReport {
		return boundsReport({
			rect: frameRect(),
			dpr: window.devicePixelRatio,
			viewport: { width: window.innerWidth, height: window.innerHeight },
			visible: wantSurface && document.visibilityState === 'visible',
			matte: matteEl ? parseCssColor(getComputedStyle(matteEl).backgroundColor) : null,
			backdrop: backdropEl ? parseCssColor(getComputedStyle(backdropEl).backgroundColor) : null,
			seq: nextSeq()
		});
	}

	/** The surface must not be on show (the GPU path failed outright): hide it now, whatever the route says. */
	function hideSurface() {
		if (!settings.gpuPreview || !frameEl || detached) return;
		wantedBounds = measure(false);
		sendBounds.request();
	}

	/** Measure the frame and tell the backend (newest wins). */
	function pushBounds() {
		if (!settings.gpuPreview || !frameEl || detached) return;
		covered = frameCovered();
		wantedBounds = measure(route.via === 'gpu');
		sendBounds.request();
	}

	// The observers live as long as the frame does and the setting is on; what they report is read
	// when they fire, so a change of route or theme does not tear them down.
	$effect(() => {
		// In a window of its own there is no surface to place; the run before this one, if there
		// was one, reported the panel gone.
		if (!settings.gpuPreview || !frameEl || detached) return;
		const el = frameEl;
		const update = () => pushBounds();
		// Size changes are observed; position changes (a dock move, a scrolled pane, a window move,
		// a different monitor's ratio) are caught by the window events and a slow poll.
		const observer = new ResizeObserver(update);
		observer.observe(el);
		if (rootEl) observer.observe(rootEl);
		observer.observe(document.documentElement);
		window.addEventListener('resize', update);
		// A scroll event fires per wheel tick in every scrollable ancestor (capture phase): measure at
		// most once a frame.
		let scrollFrame = 0;
		const onScroll = () => {
			if (scrollFrame) return;
			scrollFrame = requestAnimationFrame(() => {
				scrollFrame = 0;
				update();
			});
		};
		window.addEventListener('scroll', onScroll, true);
		document.addEventListener('visibilitychange', update);
		// A dialog or a menu opening is not an event the frame hears about: look often, and straight
		// after a click, a right-click or a key.
		const poll = setInterval(update, 150);
		const soon = () => requestAnimationFrame(() => requestAnimationFrame(update));
		for (const type of ['pointerup', 'contextmenu', 'keyup']) window.addEventListener(type, soon, true);
		untrack(update);
		return () => {
			observer.disconnect();
			window.removeEventListener('resize', update);
			window.removeEventListener('scroll', onScroll, true);
			if (scrollFrame) cancelAnimationFrame(scrollFrame);
			document.removeEventListener('visibilitychange', update);
			for (const type of ['pointerup', 'contextmenu', 'keyup']) window.removeEventListener(type, soon, true);
			clearInterval(poll);
			covered = false;
			// The panel is gone (a workspace switch, the setting turned off): the surface must not
			// stay over whatever is there now.
			wantedBounds = boundsReport({
				rect: null,
				dpr: 1,
				viewport: { width: 0, height: 0 },
				visible: false,
				matte: null,
				backdrop: null,
				seq: nextSeq()
			});
			sendBounds.request();
		};
	});

	// A different route, theme or technique changes what is reported (visible, the colours) at once.
	$effect(() => {
		void routeVia;
		void settings.theme;
		void technique;
		untrack(pushBounds);
	});

	// Turning the setting off forgets the renderer, so the status bar goes quiet; while it is on, a
	// frame that is the JPEG by the page's own choice (playback, a dialog over the frame) says so.
	// A panel that is not on show has no frame on screen to name, whatever the route would say for it (`preview-shown.ts`).
	$effect(() => {
		const note = rendererNote({ enabled: settings.gpuPreview, shown, via: routeVia, why: routeWhy ? describeWhy(routeWhy) : null });
		if (note.kind === 'clear') {
			frames.surfaceGone();
			// The next request after it is the first of a backend that is made again: the long limit is its.
			frames.coldStart();
			gpuPreview.clear();
		} else if (note.kind === 'jpeg') {
			gpuPreview.noteJpeg(note.why);
		}
	});

	// Under a transparent webview (technique `window`) the surface is seen through the page: every
	// element that paints behind the frame is made transparent, and the pane's own surround is
	// painted by a layer with a hole where the frame is. Nothing else on the page changes.
	$effect(() => {
		if (!onSurface || technique !== 'window' || !rootEl || !frameEl || !surroundEl) return;
		const tagged: HTMLElement[] = [];
		for (let el = rootEl.parentElement; el; el = el.parentElement) {
			el.setAttribute('data-surface-hole', '');
			tagged.push(el);
		}
		const surround = surroundEl;
		const cut = () => {
			const outer = surround.getBoundingClientRect();
			const frame = frameRect();
			surround.style.clipPath = frame
				? holePolygon(outer, { x: frame.left - outer.left, y: frame.top - outer.top, width: frame.width, height: frame.height })
				: '';
		};
		cut();
		const observer = new ResizeObserver(cut);
		observer.observe(surround);
		observer.observe(frameEl);
		return () => {
			observer.disconnect();
			for (const el of tagged) el.removeAttribute('data-surface-hole');
			surround.style.clipPath = '';
		};
	});

	type TitleDrag = {
		id: string;
		mode: 'move' | 'resize';
		at: number;
		startX: number;
		startY: number;
		w: number;
		h: number;
		from: { x: number; y: number };
		startSize: number;
		cx: number;
		cy: number;
		startDist: number;
		x: number;
		y: number;
		size: number;
		moved: boolean;
		committing: boolean;
	};
	let tdrag = $state<TitleDrag | null>(null);
	type SvgDrag = {
		id: string;
		handle: RectHandle;
		startX: number;
		startY: number;
		w: number;
		h: number;
		from: Rect;
		rect: Rect;
		moved: boolean;
		committing: boolean;
	};
	let sdrag = $state<SvgDrag | null>(null);
	let layerEl = $state<HTMLElement | null>(null);
	let capture: { el: Element; id: number } | null = null;

	function releaseTitleCapture() {
		if (capture) {
			try {
				capture.el.releasePointerCapture(capture.id);
			} catch {
				// already released
			}
		}
		capture = null;
	}

	/** Abandon the gesture without writing anything: the pointer is gone (cancel,
	 *  Escape, a window blur) and wherever it last reported is not to be trusted. */
	function cancelTitleDrag() {
		if (!tdrag || tdrag.committing) return;
		tdrag = null;
		ui.setDraft(titleOwner, null);
		releaseTitleCapture();
	}

	/** The title box's drafts are its own (`ui.setDraft`). */
	const titleOwner = Symbol('title-box');
	/** The drafts of the title drag under way: a frame drawn from one of them shows the title where the drag is. */
	let titleDrafts = $state.raw(new WeakSet<PreviewDraft>());
	/** The title as the drag would write it, for the GPU preview to draw while the drag runs. */
	function draftTitle(d: TitleDrag) {
		if (!d.moved) return;
		ui.setDraft(
			titleOwner,
			d.mode === 'move'
				? titleMoveDraft(editor.overlays, d.id, round4(d.x), round4(d.y), d.at)
				: titleSizeDraft(editor.overlays, d.id, round4(d.size))
		);
		if (ui.previewDraft) titleDrafts.add(ui.previewDraft);
	}
	/** The GPU has presented a frame of this drag's draft: the title is in the picture where it is going, and
	 *  the box carries no ghost of it. Until then (a round trip) the ghost shows where the title goes. */
	const draftDrawn = $derived(gpuShown && frames.drawnDraft !== null && titleDrafts.has(frames.drawnDraft));

	/** Abandon an animated title's box gesture without writing anything. */
	function cancelSvgDrag() {
		if (!sdrag || sdrag.committing) return;
		sdrag = null;
		releaseTitleCapture();
	}

	function onSvgDown(e: PointerEvent, o: SvgOverlay, handle: RectHandle) {
		if (e.button !== 0 || tdrag || sdrag || !layerEl) return;
		e.stopPropagation();
		e.preventDefault();
		ui.pause();
		const box = layerEl.getBoundingClientRect();
		const from = rectOf(o);
		sdrag = { id: o.id, handle, startX: e.clientX, startY: e.clientY, w: box.width, h: box.height, from, rect: from, moved: false, committing: false };
		try {
			(e.currentTarget as Element).setPointerCapture(e.pointerId);
			capture = { el: e.currentTarget as Element, id: e.pointerId };
		} catch {
			// best-effort: the window blur and buttons checks are the fallback
		}
	}

	function onSvgMove(e: PointerEvent) {
		const d = sdrag;
		if (!d || d.committing) return;
		if ((e.buttons & 1) === 0) {
			cancelSvgDrag();
			return;
		}
		const dx = e.clientX - d.startX;
		const dy = e.clientY - d.startY;
		sdrag = { ...d, rect: dragRect(d.from, d.handle, dx, dy, d.w, d.h), moved: d.moved || Math.hypot(dx, dy) >= 3 };
	}

	/** One backend edit per gesture, as for titles: the box keeps the pose it was let go at until the edit has landed. */
	async function onSvgUp() {
		const d = sdrag;
		if (!d || d.committing) return;
		const held = capture?.el;
		releaseTitleCapture();
		const patch = d.moved ? rectPatch(d.from, roundRect(d.rect)) : {};
		if (Object.keys(patch).length === 0) {
			sdrag = null;
			// A click leaves the keyboard on the box, so Enter types its text.
			if (!d.moved) held?.closest<HTMLElement>('[data-svg-box]')?.focus({ preventScroll: true });
			return;
		}
		sdrag = { ...d, committing: true };
		try {
			await editor.updateSvgOverlay(d.id, patch);
		} catch (err) {
			report(err);
		} finally {
			sdrag = null;
		}
	}

	function onSvgLostCapture() {
		if (sdrag && !sdrag.committing) cancelSvgDrag();
	}

	function cancelDrags() {
		cancelTitleDrag();
		cancelSvgDrag();
	}

	function onTitleDown(e: PointerEvent, o: TextOverlay, mode: 'move' | 'resize') {
		if (e.button !== 0 || tdrag || sdrag || !layerEl) return;
		e.stopPropagation();
		e.preventDefault();
		editor.selectOverlay(o.id);
		ui.pause();
		const rect = layerEl.getBoundingClientRect();
		const box = (e.currentTarget as HTMLElement).closest('[data-title-box]')!.getBoundingClientRect();
		const cx = box.left + box.width / 2;
		const cy = box.top + box.height / 2;
		const pose = sampleOverlay(o, ui.time);
		titleDrafts = new WeakSet();
		tdrag = {
			id: o.id,
			mode,
			at: ui.time,
			startX: e.clientX,
			startY: e.clientY,
			w: rect.width,
			h: rect.height,
			from: { x: pose.x, y: pose.y },
			startSize: o.size,
			cx,
			cy,
			startDist: Math.hypot(e.clientX - cx, e.clientY - cy),
			x: pose.x,
			y: pose.y,
			size: o.size,
			moved: false,
			committing: false
		};
		try {
			(e.currentTarget as Element).setPointerCapture(e.pointerId);
			capture = { el: e.currentTarget as Element, id: e.pointerId };
		} catch {
			// best-effort: the window blur and buttons checks below are the fallback
		}
	}

	function onTitleMove(e: PointerEvent) {
		const d = tdrag;
		if (!d || d.committing) return;
		if ((e.buttons & 1) === 0) {
			cancelTitleDrag();
			return;
		}
		if (d.mode === 'move') {
			const p = dragPosition(d.from, e.clientX - d.startX, e.clientY - d.startY, d.w, d.h);
			tdrag = { ...d, ...p, moved: d.moved || Math.hypot(e.clientX - d.startX, e.clientY - d.startY) >= 3 };
		} else {
			const dist = Math.hypot(e.clientX - d.cx, e.clientY - d.cy);
			tdrag = { ...d, size: scaledSize(d.startSize, d.startDist, dist), moved: d.moved || Math.abs(dist - d.startDist) >= 2 };
		}
		draftTitle(tdrag);
	}

	const round4 = (v: number) => Math.round(v * 10000) / 10000;

	/** One backend edit per gesture, so undo steps over the whole drag. The local
	 *  pose is kept until the edit has landed so the box never snaps back first. */
	async function onTitleUp() {
		const d = tdrag;
		if (!d || d.committing) return;
		const held = capture?.el;
		releaseTitleCapture();
		if (!d.moved) {
			tdrag = null;
			// A click leaves the keyboard on the box, so Enter types its text.
			held?.closest<HTMLElement>('[data-title-box]')?.focus({ preventScroll: true });
			return;
		}
		tdrag = { ...d, committing: true };
		try {
			if (d.mode === 'move') await editor.moveOverlay(d.id, round4(d.x), round4(d.y), d.at);
			else await editor.updateOverlay(d.id, { size: round4(d.size) });
		} catch (err) {
			report(err);
		} finally {
			tdrag = null;
			ui.setDraft(titleOwner, null);
		}
	}

	function onTitleLostCapture() {
		if (tdrag && !tdrag.committing) cancelTitleDrag();
	}

	/** An ffmpeg colour is not always a CSS one (`yellow@0.9`); the drag ghost
	 *  falls back to white rather than to invisible. */
	const ghostColor = (c: string) =>
		typeof CSS !== 'undefined' && CSS.supports('color', c) ? c : 'var(--text-on-video)';

	const HANDLES = [
		{ at: 'left:0;top:0', cursor: 'nwse-resize', corner: 'nw' as const },
		{ at: 'left:100%;top:0', cursor: 'nesw-resize', corner: 'ne' as const },
		{ at: 'left:0;top:100%', cursor: 'nesw-resize', corner: 'sw' as const },
		{ at: 'left:100%;top:100%', cursor: 'nwse-resize', corner: 'se' as const }
	];

	function onPreviewContextMenu(e: MouseEvent) {
		contextMenu.show(e, [
			{
				label: ui.playing ? 'Pause' : 'Play',
				icon: ui.playing ? 'pause' : 'play',
				shortcut: settings.shortcut('playback.toggle'),
				disabled: empty,
				action: () => ui.togglePlay()
			},
			{ type: 'separator' },
			{ label: 'Go to start', icon: 'skip-back', shortcut: settings.shortcut('playback.toStart'), disabled: empty, action: () => ui.seek(0) },
			{
				label: 'Go to end',
				icon: 'skip-forward',
				shortcut: settings.shortcut('playback.toEnd'),
				disabled: empty,
				action: () => ui.seek(editor.duration)
			},
			{ type: 'separator' },
			{
				label: settings.safeAreas ? 'Hide safe areas' : 'Show safe areas',
				icon: 'crop',
				disabled: !delivery,
				action: () => void settings.setSafeAreas(!settings.safeAreas)
			},
			{ type: 'separator' },
			{
				label: 'Save cover frame…',
				icon: 'image',
				disabled: empty,
				action: () => void saveCoverFrame()
			}
		]);
	}
</script>

<div
	bind:this={rootEl}
	data-editor-surface
	{@attach onWindow({
		// Abandoning a drag is all Escape does then — not also "clear the selection". These
		// listen to the window the panel is in, which is a detached window's when it is in one.
		keydowncapture: (e: KeyboardEvent) => {
			if (e.key === 'Escape' && ((tdrag && !tdrag.committing) || (sdrag && !sdrag.committing))) {
				cancelDrags();
				e.stopPropagation();
			}
		},
		blur: cancelDrags
	})}
	style="flex:1;min-height:0;display:flex;flex-direction:column;background:{onSurface && technique === 'window' ? 'transparent' : 'var(--surface-void)'}"
>
	<div
		role="presentation"
		oncontextmenu={onPreviewContextMenu}
		style="flex:1;min-height:0;display:grid;place-items:center;padding:20px;position:relative;container-type:size"
	>
		{#if onSurface && technique === 'window'}
			<!-- The pane's surround, with a hole where the frame is: the surface shows through
			     there. It covers the pane and nothing else: a positioned layer paints above the
			     unpositioned transport bar, so one spanning this whole root hid every control in
			     the bar but the scrub dot. -->
			<div bind:this={surroundEl} aria-hidden="true" style="position:absolute;inset:0;background:var(--surface-void);pointer-events:none"></div>
		{/if}
		{#if empty}
			<PreviewEmpty />
		{:else}
			<div
				bind:this={frameEl}
				data-gpu-frame={onSurface ? 'surface' : undefined}
				data-request-width={frameWidth ?? undefined}
				style="position:relative;aspect-ratio:{aspect};{frameBox};border-radius:4px;background:{gpuShown || pictureCovered ? 'transparent' : 'radial-gradient(120% 120% at 30% 20%, var(--surface-active) 0%, var(--surface-raised) 55%, var(--surface-void) 100%)'};border:var(--line-width) solid var(--border-strong);box-shadow:var(--shadow-md)"
			>
				{#if settings.gpuPreview}
					<!-- Colour probes: what the backend paints around the picture and behind the page. -->
					<div bind:this={matteEl} aria-hidden="true" style="position:absolute;width:0;height:0;background:var(--frame-matte)"></div>
					<div bind:this={backdropEl} aria-hidden="true" style="position:absolute;width:0;height:0;background:var(--surface-app)"></div>
				{/if}
				<!-- With `CANVAS_PAINTER` on: the playback stream's frames, drawn here as they are decoded.
				     Mounted from the start, so the first frame has somewhere to land; shown while it holds the
				     last one played, until a fetched frame (the settled still, the GPU's surface) takes the
				     pane back. Off, the stream goes through the `<img>` below, which is the pane's one picture
				     and so never swaps for the still. -->
				{#if CANVAS_PAINTER}
					<canvas
						bind:this={canvasEl}
						aria-label="playback frame"
						style="position:absolute;inset:0;width:100%;height:100%;object-fit:contain;background:var(--frame-matte);border-radius:3px;display:{streamShown && !gpuShown ? 'block' : 'none'}"
					></canvas>
				{/if}
				<!-- The JPEG route's picture: two stacked images that stay mounted (see `pictures`). One is on show
				     unless the surface or the canvas is the picture, and the one that is not is decoding the next. -->
				{#each [0, 1] as const as slot (slot)}
					<img
						bind:this={pictureEls[slot]}
						decoding="async"
						alt="preview frame"
						style="position:absolute;inset:0;width:100%;height:100%;object-fit:contain;background:var(--frame-matte);border-radius:3px;visibility:{pictureSlot === slot && !gpuShown && !streamShown ? 'visible' : 'hidden'}"
					/>
				{/each}
				{#if gpuShown}
					<!-- Drawn by the GPU in the native surface: nothing here covers it. -->
				{:else if streamShown}
					<!-- The canvas above is the picture. -->
				{:else if !frameUrl}
					<div style="position:absolute;inset:0;background:linear-gradient(115deg, transparent 40%, color-mix(in srgb,var(--kerf-500) 6%,transparent) 60%)"></div>
					<div style="position:absolute;inset:0;display:grid;place-items:center;color:color-mix(in srgb,var(--text-on-video) 22%,transparent)">
						<Icon n={ui.playing ? 'pause' : 'play'} s={44} />
					</div>
				{/if}
				{#if showGuides}
					<!-- Where the platform's own UI sits over the picture. Shaded, not
					     cropped: the pixels still render, they are just not yours to
					     put a face or a caption in. -->
					<div style="position:absolute;inset:0;pointer-events:none">
						<div style="position:absolute;left:0;right:0;top:0;height:{CHROME.top * 100}%;background:color-mix(in srgb,var(--scrim) 34%,transparent);border-bottom:1px dashed color-mix(in srgb,var(--text-on-video) 28%,transparent)"></div>
						<div style="position:absolute;left:0;right:0;bottom:0;height:{CHROME.bottom * 100}%;background:color-mix(in srgb,var(--scrim) 34%,transparent);border-top:1px dashed color-mix(in srgb,var(--text-on-video) 28%,transparent)"></div>
						<div
							style="position:absolute;right:0;top:{CHROME.top * 100}%;bottom:{CHROME.bottom * 100}%;width:{CHROME.right * 100}%;background:color-mix(in srgb,var(--scrim) 24%,transparent);border-left:1px dashed color-mix(in srgb,var(--text-on-video) 20%,transparent)"
						></div>
						<div
							style="position:absolute;left:5%;right:5%;top:5%;bottom:5%;border:var(--line-width) solid color-mix(in srgb,var(--text-on-video) 14%,transparent);border-radius:2px"
						></div>
					</div>
				{/if}
				{#if shapes.length}
					<!-- Each shape the export will also write: the window of it a Fill & crop file keeps of a shot filling the
					     frame (centred; smart crop moves it per shot, and titles are laid out again for it), or only a label for a
					     Fit file, which keeps the whole frame. A guide, not a crop. The labels are one column at the top right,
					     under the HUD as it is measured (its chips wrap), each window's carrying a sample of its line. -->
					<div
						data-shape-guides
						aria-hidden="true"
						style="position:absolute;left:{canvasRect.left}%;top:{canvasRect.top}%;width:{canvasRect.width}%;height:{canvasRect.height}%;pointer-events:none"
					>
						{#each shapes.filter((g) => g.window) as g, i (g.id)}
							<div
								data-shape-guide={g.id}
								style="position:absolute;left:{g.window!.left * 100}%;top:{g.window!.top * 100}%;width:{g.window!.width * 100}%;height:{g.window!.height * 100}%;box-sizing:border-box;border:1px {GUIDE_LINES[i % GUIDE_LINES.length]} color-mix(in srgb,var(--text-on-video) 75%,transparent);box-shadow:0 0 0 1px color-mix(in srgb,var(--scrim) 30%,transparent)"
							></div>
						{/each}
					</div>
					<div
						data-shape-labels
						aria-hidden="true"
						style="position:absolute;right:12px;top:{10 + hudHeight + 6}px;display:flex;flex-direction:column;align-items:flex-end;gap:4px;pointer-events:none"
					>
						{#each shapes as g (g.id)}
							{const line = $derived(g.window ? GUIDE_LINES[shapes.filter((x) => x.window).indexOf(g) % GUIDE_LINES.length] : null)}
							<span data-shape-label={g.id} data-whole={g.window ? undefined : ''} class="hud" style="font-family:var(--font-mono)"
								>{#if line}<i class="line" style="border-top-style:{line}"></i>{/if}{g.label}</span
							>
						{/each}
					</div>
				{/if}
				<TransformHandles active={handlesActive} frameAspect={aspect} chrome={showGuides ? CHROME : null} bind:shown={handlesShown} />
				<MotionPath active={handlesActive} frameAspect={aspect} chrome={showGuides ? CHROME : null} bind:shown={pathShown} />
				<MaskHandles active={handlesActive} frameAspect={aspect} bind:shown={maskShown} />
				<!-- Titles under the playhead, as boxes over where the engine draws them.
				     The text is transparent (the picture already has it) except while
				     it is being dragged, when the box carries a ghost of it. -->
				{#if titlesHere.length || svgBox}
					<div
						bind:this={layerEl}
						style="position:absolute;{layerBox};container-type:size;pointer-events:none"
					>
						{#if svgBox}
							<!-- The selected animated title's placement rectangle: the engine fits the artwork into it, centred.
							     Drag it to move, a corner to resize; one edit on release, Escape abandons. -->
							{const r = $derived(sdrag?.id === svgBox.id ? sdrag.rect : rectOf(svgBox))}
							{const live = $derived(sdrag?.id === svgBox.id ? sdrag : null)}
							{const typable = $derived(svgLines(svgBox) > 0)}
							<div
								role="button"
								tabindex="0"
								aria-label="Animated title “{svgDisplayName(svgBox)}”{typable ? ': Enter to type its text' : ''}"
								data-svg-box
								data-overlay-id={svgBox.id}
								{@attach fromAction(tip, () => typable
									? 'Double-click to type the text; drag to move the animated title, a corner to resize it'
									: 'Drag to move the animated title, a corner to resize it')}
								ondblclick={() => openSvgEditor(svgBox)}
								onkeydown={(e) => onBoxKey(e, () => openSvgEditor(svgBox))}
								onpointerdown={(e) => onSvgDown(e, svgBox, 'move')}
								onpointermove={onSvgMove}
								onpointerup={onSvgUp}
								onpointercancel={cancelSvgDrag}
								onlostpointercapture={onSvgLostCapture}
								style="position:absolute;left:{r.x * 100}%;top:{r.y * 100}%;width:{r.width * 100}%;height:{r.height * 100}%;box-sizing:border-box;pointer-events:auto;touch-action:none;cursor:{live ? 'grabbing' : 'move'};user-select:none;outline:1.5px solid var(--kerf-400);outline-offset:0;background:{live?.moved ? 'color-mix(in srgb,var(--kerf-400) 14%,transparent)' : 'color-mix(in srgb,var(--kerf-400) 6%,transparent)'}"
							>
								<span
									style="position:absolute;left:0;bottom:0;max-width:100%;padding:1px 6px;box-sizing:border-box;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:10px;font-weight:600;color:var(--text-on-video);background:color-mix(in srgb,var(--scrim) 55%,transparent);pointer-events:none"
									>{svgDisplayName(svgBox)}</span
								>
								{#each HANDLES as h (h.at)}
									<span
										role="presentation"
										onpointerdown={(e) => onSvgDown(e, svgBox, h.corner)}
										style="position:absolute;{h.at};width:10px;height:10px;transform:translate(-50%,-50%);background:var(--kerf-400);border:1.5px solid var(--surface-app);border-radius:2px;cursor:{h.cursor};touch-action:none;font-size:0"
									></span>
								{/each}
							</div>
							{#if textEdit?.kind === 'svg' && textEdit.id === svgBox.id}
								<!-- The animated title's words, where the preset draws them (its own layout, the artwork fitted into the
								     box): the text, and the subtitle on a second line where the preset draws one. -->
								{const anchor = $derived(svgBox.preset ? presetTextAnchor(svgBox.preset.kind) : null)}
								{const at = $derived(anchor ? artworkPoint(r, canvas, svgFrame(editor.timeline.format), anchor) : { x: r.x + r.width / 2, y: r.y + r.height / 2 })}
								{const start = $derived(anchor?.align === 'start')}
								<div
									data-svg-editor
									style="position:absolute;left:{at.x * 100}%;top:{at.y * 100}%;width:{(start ? Math.max(0.3, Math.min(0.6, 0.97 - at.x)) : 0.7) * 100}%;transform:{start ? 'none' : 'translate(-50%,-50%)'};pointer-events:auto"
								>
									<textarea
										aria-label={textEdit.lines === 2 ? 'Animated title text, then its subtitle' : 'Animated title text'}
										rows={textEdit.lines}
										spellcheck="false"
										placeholder={textEdit.lines === 2 ? 'Text\nSubtitle' : 'Text'}
										value={textEdit.value}
										{@attach focusField}
										oninput={onFieldInput}
										onkeydown={onFieldKey}
										onblur={onFieldBlur}
										style="display:block;width:100%;box-sizing:border-box;resize:none;overflow:hidden;margin:0;padding:0.4em 0.6em;border:1.5px solid var(--kerf-400);border-radius:2px;background:color-mix(in srgb,var(--scrim) 78%,transparent);color:var(--text-on-video);font-family:{titleFamily({ font: svgBox.preset?.params.font })};font-size:max(12px,4cqh);font-weight:600;line-height:1.3;white-space:pre"
									></textarea>
									<span class="edit-note" data-refused={textEdit.refused ? '' : undefined}
										>{fieldNote(textEdit, textEdit.lines === 2 ? 'The second line is the subtitle; each is one line.' : 'One line.')}</span
									>
								</div>
							{/if}
						{/if}
						{#each titlesHere as o (o.id)}
							{const live = $derived(tdrag?.id === o.id ? tdrag : null)}
							{const pose = $derived(sampleOverlay(o, ui.time))}
							{const selected = $derived(editor.selectedOverlayId === o.id)}
							{const pad = $derived(boxPadding(o, delivery?.height) * 100)}
							{const ink = $derived(inkBox(o))}
							{const lines = $derived(linesBox({ ...o, size: live?.size ?? o.size }, delivery?.height))}
							{#if textEdit?.kind === 'title' && textEdit.id === o.id}
								<!-- The title's words, typed where it is drawn: its lines (one when it has a box), in its font and size, over its
								     place. The field is as big as the widest line and the lines it has: a hidden copy of the text gives it its size. -->
								<div
									data-title-editor
									data-overlay-id={o.id}
									style="position:absolute;left:{pose.x * 100}%;top:{pose.y * 100}%;transform:translate(-50%,-50%);padding:{Math.max(pad, 0.5)}cqh;font-size:{o.size * 100}cqh;line-height:{textEdit.many ? 1.2 : 1.25};font-weight:{o.bold ? 700 : 400};font-family:{titleFamily(o)};white-space:pre;pointer-events:auto;outline:1.5px solid var(--kerf-400);outline-offset:0;border-radius:2px;background:color-mix(in srgb,var(--scrim) 72%,transparent)"
								>
									<span style="position:relative;display:inline-block;min-width:1ch;text-align:{textEdit.many ? 'center' : 'start'}">
										<span aria-hidden="true" style="visibility:hidden;padding-right:0.1em">{textEdit.value || ' '}{textEdit.many ? '\n' : ''}</span>
										{#if textEdit.many}
											<textarea
												aria-label="Title text"
												spellcheck="false"
												value={textEdit.value}
												{@attach focusField}
												oninput={onFieldInput}
												onkeydown={onFieldKey}
												onblur={onFieldBlur}
												style="position:absolute;inset:0;width:100%;height:100%;box-sizing:border-box;margin:0;padding:0;border:0;resize:none;overflow:hidden;background:transparent;font:inherit;line-height:inherit;text-align:center;white-space:pre;color:{ghostColor(o.color)}"
											></textarea>
										{:else}
											<input
												type="text"
												aria-label="Title text"
												spellcheck="false"
												value={textEdit.value}
												{@attach focusField}
												oninput={onFieldInput}
												onkeydown={onFieldKey}
												onblur={onFieldBlur}
												style="position:absolute;inset:0;width:100%;box-sizing:border-box;margin:0;padding:0;border:0;background:transparent;font:inherit;color:{ghostColor(o.color)}"
											/>
										{/if}
									</span>
									<span class="edit-note" data-refused={textEdit.refused ? '' : undefined}>{fieldNote(textEdit, textEdit.many ? PLAIN_TITLE_NOTE : BOXED_TITLE_NOTE)}</span>
								</div>
							{:else}
							<div
								role="button"
								tabindex={selected ? 0 : -1}
								aria-label="Title “{drawnTitleText(o.text)}”{selected ? ': Enter to type its text' : ''}"
								data-title-box
								data-overlay-id={o.id}
								{@attach fromAction(tip, () => selected ? 'Double-click to type the text; drag to move the title, a corner to resize it' : `Select “${drawnTitleText(o.text)}”`)}
								ondblclick={() => openTitleEditor(o)}
								onkeydown={(e) => onBoxKey(e, () => openTitleEditor(o))}
								onpointerdown={(e) => onTitleDown(e, o, 'move')}
								onpointermove={onTitleMove}
								onpointerup={onTitleUp}
								onpointercancel={cancelTitleDrag}
								onlostpointercapture={onTitleLostCapture}
								style="position:absolute;left:{(live?.x ?? pose.x) * 100}%;top:{lines ? `calc(${(live?.y ?? pose.y) * 100}% + ${lines.top * (live?.size ?? o.size) * 100}cqh)` : `${(live?.y ?? pose.y) * 100}%`};transform:{lines ? 'translateX(-50%)' : 'translate(-50%,-50%)'};padding:{pad}cqh;font-size:{(live?.size ?? o.size) * 100}cqh;line-height:{lines ? 'normal' : ink.height};font-weight:{o.bold ? 700 : 400};font-family:{titleFamily(o)};white-space:nowrap;color:{live?.moved && !draftDrawn ? ghostColor(o.color) : 'transparent'};pointer-events:auto;touch-action:none;cursor:{live ? 'grabbing' : 'move'};user-select:none;outline:{selected ? '1.5px solid var(--kerf-400)' : '1px dashed color-mix(in srgb,var(--text-on-video) 35%,transparent)'};outline-offset:0;background:{live?.moved ? 'color-mix(in srgb,var(--scrim) 25%,transparent)' : 'transparent'}"
							>
								{#if lines}
									<!-- Several lines: each is its ink where the engine puts its baseline, centred on the title's position. -->
									{#each lines.lines as l, i (i)}
										{const above = $derived(i > 0 ? lines.lines[i - 1].top + lines.lines[i - 1].height : lines.top)}
										<div style="height:{l.height}em;margin-top:{l.top - above}em;line-height:{l.height};text-align:center"><span style="position:relative;top:{l.shift}em">{l.text}</span></div>
									{/each}
								{:else}
									<span style="position:relative;top:{ink.shift}em">{o.text}</span>
								{/if}
								{#if selected}
									{#each HANDLES as h (h.at)}
										<span
											role="presentation"
											onpointerdown={(e) => onTitleDown(e, o, 'resize')}
											style="position:absolute;{h.at};width:10px;height:10px;transform:translate(-50%,-50%);background:var(--kerf-400);border:1.5px solid var(--surface-app);border-radius:2px;cursor:{h.cursor};touch-action:none;font-size:0"
										></span>
									{/each}
								{/if}
							</div>
							{/if}
						{/each}
					</div>
				{/if}
				<!-- A roll, slip or slide being dragged: the frames either side of the edit
				     stand in for the playhead's frame until it is let go. -->
				{#if ui.trimMonitor}
					<TrimMonitor monitor={ui.trimMonitor} />
				{/if}
				<!-- The HUD: what is on screen and where it is decoded from. Every chip is on a scrim with the
				     on-video text colour, never bare text on the picture (a snow scene or the Light theme's pale
				     placeholder swallowed it), and the timecode is the transport's, not a second copy here. -->
				<div
					bind:clientHeight={hudHeight}
					style="position:absolute;left:12px;right:12px;top:10px;display:flex;align-items:flex-start;justify-content:space-between;gap:8px;pointer-events:none"
				>
					<div style="display:flex;flex-wrap:wrap;gap:6px;min-width:0;max-width:62%">
						<span data-hud="name" class="hud" style="pointer-events:auto" {@attach fromAction(tip, () => previewAsset?.name)}>{previewAsset?.name ?? 'preview'}</span>
						{#if offPlayhead}<button
								type="button"
								class="hud"
								style="pointer-events:auto"
								data-testid="off-playhead"
								aria-label="{offPlayheadLine(offPlayheadName, offPlayhead.more)}. Go to clip"
								{@attach fromAction(tip, () => ({
									text: offPlayheadLine(offPlayheadName, offPlayhead.more),
									detail: 'The Preview and the scopes show the frame under the playhead. Go to clip puts the playhead on its first frame.'
								}))}
								onclick={goToOffPlayhead}
								><i class="dot" style="background:var(--kerf-400)"></i><span style="min-width:0;overflow:hidden;text-overflow:ellipsis"
									>{offPlayheadLine(offPlayheadName, offPlayhead.more)}</span
								><span style="flex:none;text-decoration:underline">Go to clip</span></button
							>{/if}
						{#if playbackWaiting}<button
								type="button"
								class="hud"
								style="pointer-events:auto"
								{@attach fromAction(tip, () => waitingTip(playbackWaiting!))}
								data-testid="playback-waiting"
								onclick={openQueue}
								><i class="dot" style="background:var(--orange-500)"></i>playback waits for the proxy{waitingOnProxy || !queueLine ? '' : ` · ${queueLine}`}</button
							>{/if}
						{#if waitingOnProxy}<button
								type="button"
								class="hud"
								style="pointer-events:auto"
								{@attach fromAction(tip, () => waitingTip(waitingOnProxy.title))}
								data-testid="proxy-waiting"
								onclick={openQueue}
								><i class="dot" style="background:var(--orange-500)"></i>{waitingOnProxy.text.replace(/^preview /, '')}{queueLine ? ` · ${queueLine}` : ''}</button
							>{/if}
						{#if ui.activeRun}{const run = $derived(ui.activeRun)}<span class="hud" data-testid="analysis-hud"><i class="dot" style="background:var(--kerf-400)"></i>{analysisStatusLine({ name: editor.assets.find((a) => a.id === run.id)?.name, label: run.label, queued: 0 })}</span>{/if}
					</div>
					<span data-hud="format" class="hud" style="flex:none;font-family:var(--font-mono);font-weight:500"
						>{resolution}{fpsLabel ? ` · ${fpsLabel}` : ''}</span
					>
				</div>
			</div>
		{/if}
	</div>
	<!-- Transport: go to start, play / pause, go to end, the timecode with the
	     timeline's rate, and the scrub bar. J / K / L stay on the keyboard. It narrows
	     gracefully: below ~380 px of a measured width the duration and the rate go and
	     the gaps close — the controls themselves always stay (`transport-bar.ts`). A stacking context of its own, above
	     the pane: nothing the pane's overlays draw past the frame (a handle, a mask's puck, a motion path's dot) can sit
	     over it or take its clicks. -->
	<div
		bind:this={barEl}
		data-transport
		style="position:relative;z-index:1;height:40px;flex:none;display:flex;align-items:center;gap:{parts.tight ? 6 : 10}px;padding:0 {parts.tight ? 8 : 14}px;border-top:var(--line-width) solid var(--border-default);background:var(--surface-app)"
	>
		<button
			{@attach fromAction(tip, () => settings.tip('Go to start', 'playback.toStart'))}
			aria-label="Go to start"
			disabled={empty}
			onclick={() => ui.seek(0)}
			style="background:none;border:none;cursor:{empty ? 'default' : 'pointer'};color:var(--text-secondary);opacity:{empty ? 0.4 : 1};display:grid;place-items:center;padding:3px"
		>
			<Icon n="skip-back" s={14} />
		</button>
		<button
			{@attach fromAction(tip, () => settings.tip(ui.playing ? 'Pause' : 'Play', 'playback.toggle'))}
			aria-label={ui.playing ? 'Pause' : 'Play'}
			onclick={() => ui.togglePlay()}
			style="background:var(--surface-hover);border:none;border-radius:var(--radius-sm);cursor:pointer;color:var(--text-primary);display:grid;place-items:center;padding:4px 6px"
		>
			<Icon n={ui.playing ? 'pause' : 'play'} s={16} />
		</button>
		<button
			{@attach fromAction(tip, () => settings.tip('Go to end', 'playback.toEnd'))}
			aria-label="Go to end"
			disabled={empty}
			onclick={() => ui.seek(editor.duration)}
			style="background:none;border:none;cursor:{empty ? 'default' : 'pointer'};color:var(--text-secondary);opacity:{empty ? 0.4 : 1};display:grid;place-items:center;padding:3px"
		>
			<Icon n="skip-forward" s={14} />
		</button>
		<TimecodeField entry="preview" weight={500} />
		<ScrubBar {duration} {empty} />
		{#if parts.duration}
			<span style="font-family:var(--font-mono);font-size:11px;color:var(--text-muted);white-space:nowrap">{tc(duration)}</span>
		{/if}
		{#if parts.rate}
			<span
				{@attach fromAction(tip, () => timeDisplay.mode === 'seconds'
					? 'Timeline frame rate'
					: `Timeline frame rate; ${timecodeRate(editor.fps).drop > 0 ? 'drop-frame' : 'non-drop'} timecode`)}
				style="font-size:11px;color:var(--text-muted);white-space:nowrap">{Number(editor.fps.toFixed(3))} fps</span
			>
		{/if}
	</div>
</div>

<style>
	/* A HUD chip: on the picture, so on a scrim with the on-video text — legible over a snow field and
	   over the Light theme's pale placeholder alike. */
	.hud {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		min-width: 0;
		max-width: 100%;
		height: 19px;
		padding: 0 7px;
		box-sizing: border-box;
		border-radius: var(--radius-sm);
		font-size: 10px;
		font-weight: 600;
		line-height: 1;
		letter-spacing: 0.02em;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
		color: var(--text-on-video);
		background: color-mix(in srgb, var(--scrim) 60%, transparent);
	}
	/* A chip that is a link to the proxy queue: a button, drawn as the chip it is. */
	button.hud {
		border: 0;
		font-family: inherit;
		cursor: pointer;
	}
	/* What a title field says under it: on a scrim, in the interface's own small type whatever the title's size. */
	.edit-note {
		position: absolute;
		left: 0;
		top: calc(100% + 4px);
		padding: 2px 6px;
		border-radius: var(--radius-sm);
		font-family: var(--font-sans);
		font-size: 10px;
		font-weight: 600;
		line-height: 1.3;
		white-space: nowrap;
		color: var(--text-on-video);
		background: color-mix(in srgb, var(--scrim) 70%, transparent);
		pointer-events: none;
	}
	.edit-note[data-refused] {
		box-shadow: inset 0 0 0 1.5px var(--orange-500);
	}
	/* A sample of the line a shape guide's window is drawn in, in its label. */
	.hud .line {
		flex: none;
		width: 14px;
		border-top-width: 1.5px;
		border-top-color: var(--text-on-video);
	}
	.hud .dot {
		flex: none;
		width: 5px;
		height: 5px;
		border-radius: 50%;
	}
</style>

<script lang="ts">
	import Icon from './Icon.svelte';
	import InspectorSection, { revealSection } from './InspectorSection.svelte';
	import { VIDEO_THUMB_BG } from './data';
	import Badge from './Badge.svelte';
	import Btn from './Btn.svelte';
	import IconBtn from './IconBtn.svelte';
	import Chip from './Chip.svelte';
	import EmptyState from './EmptyState.svelte';
	import CheckRow from './CheckRow.svelte';
	import SliderRow from './SliderRow.svelte';
	import NumberField from './NumberField.svelte';
	import SectionHead from './SectionHead.svelte';
	import GradeSections from './GradeSections.svelte';
	import SpeedRamp from './SpeedRamp.svelte';
	import StabilizeSection from './StabilizeSection.svelte';
	import BehaviorsSection from './BehaviorsSection.svelte';
	import TemplateSection from './TemplateSection.svelte';
	import TextSection from './TextSection.svelte';
	import MediaChips from './MediaChips.svelte';
	import AnalysisRun from './AnalysisRun.svelte';
	import AssetInspector from './AssetInspector.svelte';
	import TemplateInspector from './TemplateInspector.svelte';
	import { analyzeMenuItems } from '#lib/analyze-menu';
	import { editor } from '#lib/state.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { contextMenu } from '#lib/context-menu.svelte';
	import type { MenuItem } from '#lib/context-menu.svelte';
	import { GENERATED_TITLE_FILL, MIN_TITLE, SVG_TITLE_FILL, TITLE_SIZE_MAX, TITLE_SIZE_MIN, sampleOverlay } from '#lib/titles';
	import type { SvgOverlay, SvgOverlayPatch, SvgPresetInfo, SvgPresetParams, TextOverlay } from '#lib/types';
	import { clipDuration, DEFAULT_COLOR, DEFAULT_MASK, DEFAULT_REFRAME, DEFAULT_TRANSFORM } from '#lib/types';
	import { MAX_GAIN } from '#lib/mixer';
	import { AUDIO_FX, VIDEO_FX } from '#lib/effect-presets';
	import { applySvgSource, changePreset, convertToCustom, svgPresetInfos } from '#lib/title-actions';
	import { BOXED_TITLE_NOTE, drawnPresetLine, plainTitleEdit, plainTitleText, titleHasBox } from '#lib/title-editor';
	import { MAX_TITLE_LINES, splitTitleLines } from '#lib/title-lines';
	import { copyKeyframesOf, pasteKeyframesOnto, report } from '#lib/ops';
	import { keyframeOffer } from '#lib/keyframe-copy';
	import { copyLook, lookSelection, pasteLook } from '#lib/look-ops';
	import { pasteLookLabel, pasteLookOffer } from '#lib/look-menu';
	import { planLook } from '#lib/looks';
	import { SVG_PRESETS, svgDisplayName, takesParam } from '#lib/svg-titles';
	import { tick, untrack } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import { framedAspect, framingStretchOf, needsCrop } from '#lib/smart-crop';
	import { EASING_CHOICES, easingId } from '#lib/easing';
	import {
		channelOf,
		colorAnimated,
		cropAnimated,
		CROP_PROPERTIES,
		colorAt,
		baseAt,
		baseTransformAt,
		isKeyed,
		maskAt,
		MAX_CROP_ZOOM,
		keyTime,
		propertyAt,
		propertyKeys,
		transformKeyed,
		upsertKey,
		volumeAnimated
	} from '#lib/channels';
	import { DEFAULT_TRANSITION_SECONDS, TRANSITION_GROUPS } from '#lib/transitions';
	import { BLEND_MODES, blendModeOf } from '#lib/blend-modes';
	import type { BlendMode, Clip, Color, Mask, Projection, Property, Reframe, Transform, TransitionKind } from '#lib/types';
	import { toast } from '#lib/notifications.svelte';
	import { colorDraft, fadeDraft, maskDraft, titleMoveDraft, titleSizeDraft, transformDraft } from '#lib/preview-draft';
	import type { PreviewDraft } from '#lib/types';
	import { settings } from '#lib/settings.svelte';
	import { linkBadge, selectionUnits } from '#lib/link-ui';
	import { timeDisplay } from '#lib/time-display.svelte';
	import { workspace } from '#lib/workspace.svelte';
	import { mediaStatus } from '#lib/media-status.svelte';
	import { analysisChips, analysisMeter, chipsFor } from '#lib/analysis-steps';
	import { proxyBadge } from '#lib/proxy-info';
	import { clipBlocks, inspectorMemory, orderBlocks, type BlockId, type Subject } from '#lib/inspector-state';
	import { colorHandlers, colorText, heldColor, opacityPercent, parseColor, swatchHex, withPicked } from '#lib/title-color';
	import { commitTitleField } from '#lib/title-field-edit';
	import {
		analysisPill,
		colorSummary,
		keyLabel,
		keyNeighbours,
		keyframeOf,
		OFF_CLIP,
		OFF_CLIP_EDIT,
		editWritesKey,
		keyHere,
		keyRefusal,
		keyRemoval,
		onClipAt,
		stretchNote,
		stretchWords,
		transformKeyRows,
		transformSummary,
		type TransformKeyRow,
		svgPlacementSummary,
		svgSourceSummary,
		timingSummary
	} from '#lib/inspector-summary';
	import { renderCanvas, stretchStartsInRows } from '#lib/transform-handles';
	import { fitOffer, musicSummary } from '#lib/music-ui';
	import { isRamped } from '#lib/speed-ramp';
	import { rampSummary } from '#lib/speed-ramp-edit';
	import MusicStructure from './MusicStructure.svelte';
	import { DEGREES, PERCENT, ROW_GRID, SECONDS, STRETCH_ROW, TIMES, readout, type RowSpec } from '#lib/slider-row';
	import { FieldEdits } from '#lib/field-edit';
	import { tip } from '#lib/tip';
	import ComposedMusic from './ComposedMusic.svelte';
	import SoundEffectSection from './SoundEffectSection.svelte';
	import { scoreTitle } from '#lib/music-score';
	import { shapeSummary } from '#lib/sfx-panel';
	import { titleName, titleOf } from '#lib/title-clips';
	import { isOutlined, textForm } from '#lib/title-text';

	const clip = $derived(editor.selectedClip);
	/** The widest the Inspector's form is drawn, whatever width the panel has. */
	const FORM_MAX = 480;
	let scroller = $state<HTMLElement | null>(null);
	/** Whether the longer explanation under a one-line note is showing (the selection's, the detached sound's). */
	let showSelectionWhy = $state(false);
	let showDetachedWhy = $state(false);
	let showStretchWhy = $state(false);
	/** Rename the title clip the name field took focus on (one edit; an unchanged name writes nothing). */
	function renameTitle({ scope: at, text }: { scope: Edit; text: string }) {
		const c = clipOf(at);
		const title = c ? titleOf(c) : null;
		if (!c || !title || title.name === text.trim()) return;
		void run(() => editor.updateTitleClip(c.id, { name: text }));
	}
	/** What a number row is editing: the clip or title and the playhead, as they are when an edit
	 *  *begins* (`SliderRow` hands this back with the value). A typed entry is written by the click that
	 *  selects another clip, and a run of arrow keys when focus leaves, so what is selected then is not
	 *  where the edit goes. */
	interface Edit {
		clipId: string | null;
		overlayId: string | null;
		svgId: string | null;
		time: number;
	}
	const scope = $derived<Edit>({
		clipId: editor.selectedClipId,
		overlayId: editor.selectedOverlayId,
		svgId: editor.selectedSvgOverlayId,
		time: ui.time
	});
	/** Two scopes edit the same thing: the same clip and title, wherever the playhead is (a number box shows its write in
	 *  flight only while it is still on what that goes to). */
	const sameEdit = (a: Edit, b: Edit) => a.clipId === b.clipId && a.overlayId === b.overlayId && a.svgId === b.svgId;
	/** A fade of the clip the edit began on, held to that clip's length. */
	function setFade(at: Edit, to: { fade_in?: number; fade_out?: number }) {
		const c = clipOf(at);
		if (!c) return;
		const len = clipDuration(c);
		return run(() =>
			editor.setFade(
				c.id,
				to.fade_in === undefined ? undefined : Math.min(to.fade_in, len),
				to.fade_out === undefined ? undefined : Math.min(to.fade_out, len)
			)
		);
	}
	/** What a slider drag would write, for the GPU preview to draw while it runs (`preview-draft.ts`); each
	 *  says nothing where the edit's outcome is not known exactly (a keyed number). */
	type Live = (v: number, at: Edit) => PreviewDraft | null;
	const liveTf =
		(patch: (v: number) => Partial<Transform>): Live =>
		(v, at) =>
			at.clipId ? transformDraft(editor.timeline, at.clipId, patch(v)) : null;
	const liveCol =
		(patch: (v: number) => Partial<Color>): Live =>
		(v, at) =>
			at.clipId ? colorDraft(editor.timeline, at.clipId, patch(v)) : null;
	const liveMask =
		(patch: (v: number) => Partial<Mask>): Live =>
		(v, at) =>
			at.clipId ? maskDraft(editor.timeline, at.clipId, patch(v)) : null;
	const liveFade =
		(to: (v: number) => { fade_in?: number; fade_out?: number }): Live =>
		(v, at) =>
			at.clipId ? fadeDraft(editor.timeline, at.clipId, to(v)) : null;
	const liveTitle =
		(to: (v: number) => { x?: number; y?: number }): Live =>
		(v, at) => {
			const ov = overlayOf(at);
			if (!ov) return null;
			const pose = sampleOverlay(ov, at.time);
			const { x, y } = to(v);
			return titleMoveDraft(editor.overlays, ov.id, x ?? pose.x, y ?? pose.y, at.time);
		};
	const liveTitleSize: Live = (v, at) => (at.overlayId ? titleSizeDraft(editor.overlays, at.overlayId, v) : null);
	/** The row's live value as the preview's draft, as that row's; cleared when its gesture is over. */
	const toPreview = (live: Live) => (v: number | null, at: Edit, owner: symbol) => {
		ui.setDraft(owner, v === null ? null : live(v, at));
	};

	/** Move a title to `x` / `y`, the other coordinate as it was sampled when the edit began. */
	function moveTitle(at: Edit, to: { x?: number; y?: number }) {
		const ov = overlayOf(at);
		if (!ov) return;
		const pose = sampleOverlay(ov, at.time);
		return run(() => editor.moveOverlay(ov.id, to.x ?? pose.x, to.y ?? pose.y, at.time));
	}
	/** What the plain fields (a number, a title's text, an effect's parameter) are editing: the scope when each took
	 *  focus and what was typed into it. Its `change` comes with the blur, after the click that selects another clip has
	 *  moved the selection and the field has been re-rendered with that clip's value. */
	const fields = new FieldEdits<Edit>();
	const noteFocus = (e: { currentTarget: HTMLElement }) => fields.focus(e.currentTarget, scope);
	const noteTyped = (e: { currentTarget: HTMLInputElement | HTMLTextAreaElement }) => fields.input(e.currentTarget, e.currentTarget.value);
	const endEdit = (el: HTMLInputElement | HTMLSelectElement) => fields.end(el, { scope, text: el.value });
	const clipOf = (at: Edit): Clip | undefined => {
		for (const t of editor.timeline.tracks) {
			const c = t.clips.find((c) => c.id === at.clipId);
			if (c) return c;
		}
		return undefined;
	};
	const overlayOf = (at: Edit): TextOverlay | undefined => editor.overlays.find((o) => o.id === at.overlayId);
	const svgOf = (at: Edit): SvgOverlay | undefined => editor.svgOverlays.find((o) => o.id === at.svgId);
	/** Write a title field to the title it took focus on (see `fields`), with what was typed into it. */
	function patchTitle(
		el: HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement,
		patch: (typed: string, title: TextOverlay) => Partial<Omit<TextOverlay, 'id' | 'keyframes'>> | null,
		shown?: (o: TextOverlay) => string
	) {
		// What is written is built from the title the edit began on, and a field with nothing to write goes back to the row it is
		// drawn from now (`title-field-edit.ts`, which has the tests). A select changed from the keyboard while an edit is in
		// flight or the proposal is on screen: its press is swallowed but its keys are not, so nothing is written either.
		const write = commitTitleField(
			{ edits: fields, titleOf: overlayOf, shownTitle: () => overlayOf(scope), locked: () => editor.locked },
			el,
			{ scope, text: el.value },
			patch,
			shown
		);
		if (write) void run(() => editor.updateOverlay(write.id, write.patch));
	}
	const asset = $derived(clip ? editor.assets.find((a) => a.id === clip.asset_id) : undefined);
	/** The title a title clip draws (a generated clip on a video track): a picture with no asset. */
	const titleClip = $derived(clip ? titleOf(clip) : null);
	const kind = $derived(titleClip || asset?.streams.some((s) => s.kind === 'video') ? 'video' : 'audio');
	const hasAudio = $derived(asset?.streams.some((s) => s.kind === 'audio') ?? false);
	/** The rate the clip's footage counts frames at — the In and Out are positions in *it*, not in the cut. */
	const sourceFps = $derived(asset?.streams.find((s) => s.kind === 'video')?.fps || editor.fps);
	/** A picture whose sound was detached plays none of its own: the audio clip linked to it
	 *  does, and that is where the level, the fades of the *sound* and the effects belong. */
	const soundDetached = $derived(clip?.source_audio === false);
	const soundLivesOn = $derived(
		clip && soundDetached
			? (linkBadge(editor.timeline, clip, (id) => editor.assetName(id))?.partners.filter((p) => p.kind === 'audio').map((p) => p.track) ?? [])
			: []
	);
	const track = $derived(
		clip ? editor.timeline.tracks.find((t) => t.clips.some((c) => c.id === clip.id)) : undefined
	);
	/** Why the clip's speed, direction and place on the cut are off: its track is locked (the backend refuses
	 *  those; its look and sound stay editable). */
	const lockedWhy = $derived(track?.locked ? `Track ${track.name} is locked` : undefined);
	/** Something is drawn from this clip: its footage has a picture *and* it sits on a picture track.
	 *  The sound half of a linked pair has the picture's asset but plays no picture of its own. */
	const picture = $derived(kind === 'video' && track?.kind !== 'audio');
	const linkInfo = $derived(clip ? linkBadge(editor.timeline, clip, (id) => editor.assetName(id)) : null);
	const linkedTo = $derived(linkInfo?.partners.map((p) => p.track) ?? []);
	/** Music with a fitted bar grid offers *Fit to video*: the section only exists for a clip that does. */
	const music = $derived(clip ? editor.analysisFor(clip.asset_id)?.music : undefined);
	/** The clip's media as the one analysis pill of its header: the same statuses as the bin's chips (`mediaStatus`). */
	const meter = $derived(
		asset
			? analysisMeter(
					chipsFor(analysisChips(mediaStatus.analysis(asset.id), ui.analyzingId === asset.id ? ui.analysisKind : null), {
						audio: asset.streams.some((st) => st.kind === 'audio'),
						image: asset.streams.some((st) => st.image),
						video: asset.streams.some((st) => st.kind === 'video')
					})
				)
			: null
	);
	const pill = $derived(analysisPill(meter));
	/** A proxy that could not be built: the one state of it the header says (the status bar, the bin and the asset's own
	 *  Inspector say the rest). */
	const proxyFailed = $derived(asset ? proxyBadge(mediaStatus.proxy(asset.id))?.tone === 'danger' : false);
	const musicOffer = $derived(clip ? fitOffer(track, clip, editor.analysisFor(clip.asset_id)) : { show: false, reason: null });
	// While the clip is animated the Transform panel shows the *sampled* pose at
	// the playhead (so the sliders track the motion) and editing a channel adds a
	// keyframe there; otherwise it edits the static transform.
	function lerp(points: [number, number][], at: number): number | undefined {
		if (points.length === 0) return undefined;
		if (points.length === 1) return points[0][1];
		if (at <= points[0][0]) return points[0][1];
		for (let i = 0; i < points.length - 1; i++) {
			const [t0, v0] = points[i];
			const [t1, v1] = points[i + 1];
			if (at < t1) return t1 <= t0 ? v0 : v0 + ((v1 - v0) * (at - t0)) / (t1 - t0);
		}
		return points[points.length - 1][1];
	}
	/** Seconds into the selected clip at the playhead (clip-local, what keys are in). */
	const localTime = $derived(clip ? keyTime(clip, ui.time) : 0);
	/** The playhead is on the selected clip: the only place a key can be put. A key before its start or past its end would be a
	 *  moment the clip does not have. */
	const onClip = $derived(clip ? onClipAt(clip, ui.time) : false);
	/** Refuse a key the playhead is not on the clip for: what every writer of a key at the playhead asks first, so a typed entry
	 *  or a drag on a keyed number does not put a key at the clip's first frame or past its end. The row is off while it holds
	 *  (`rangeRow`), and says why. */
	function refuseOffClip(c: Clip, playhead: number) {
		if (keyRefusal(c, playhead)) throw new Error(OFF_CLIP_EDIT);
	}
	/** Every moment the pose is keyed at, whichever way (the bundle's *Keyframe at playhead*, a number's own ◇, the stretch's
	 *  keys from the Keyframes panel). */
	const keyRows = $derived(clip ? transformKeyRows(clip) : []);
	/** The one line the Transform section says of the stretch (Scale X / Scale Y), above their rows, with the way to take it all
	 *  off: null without one. */
	const stretch = $derived(clip ? stretchNote(clip) : null);
	/** Under a Fill & crop frame that cuts the picture, an unstretched clip has no edge in the Preview to stretch it by: its first
	 *  stretch is set here (`stretchStartsInRows`). */
	const stretchHere = $derived(clip ? stretchStartsInRows(clip, editor.assets, renderCanvas(editor.timeline, editor.assets)) : false);
	// Every keyed number as the eased polyline the export draws, whichever of the legacy bundle and
	// the numbers' own tracks drives it (`baseTransformAt`). The pose **without** the live behaviours: they ride on
	// top (the Behaviours section), and what these sliders write is the pose, so a sway does not make the numbers
	// swim, and a keyed number's value is not written back with the wobble added a second time.
	const tf = $derived(clip ? baseTransformAt(clip, localTime) : { ...DEFAULT_TRANSFORM });
	const ANIM_KEYS = new Set(['scale', 'pos_x', 'pos_y', 'rotation', 'opacity']);
	/** Route a transform edit: a keyframe at the playhead when animated, else the
	 *  static transform. Crop (not animatable) always edits the static transform. */
	function setTf(patch: Partial<Transform>, at: Edit = scope) {
		const c = clipOf(at);
		if (!c) return;
		const animatable = Object.keys(patch).every((k) => ANIM_KEYS.has(k));
		if (c.keyframes?.length && animatable) {
			return run(() => {
				refuseOffClip(c, at.time);
				return editor.addKeyframe(c.id, keyTime(c, at.time), patch as Record<string, number>);
			});
		} else if (animatable && transformKeyed(c)) {
			// Numbers keyed on their own (no whole-transform keys): a key at the playhead for each
			// of those, the static transform for the rest.
			const keyed = (Object.keys(patch) as (keyof Transform)[]).filter((k) => isKeyed(c, k as Property));
			const rest = Object.fromEntries(Object.entries(patch).filter(([k]) => !keyed.includes(k as keyof Transform)));
			return run(async () => {
				for (const k of keyed) await keyAtPlayhead(c, k as Property, patch[k] as number, at.time);
				if (Object.keys(rest).length) await editor.setTransform(c.id, rest);
			});
		} else {
			return run(() => editor.setTransform(c.id, patch));
		}
	}
	/** Scale X / Scale Y: a key at the playhead for an axis that is keyed, else the static transform. The stretch is never in
	 *  the whole-transform bundle (its keys are a track of their own), so a clip keyed with *Keyframe at playhead* still has
	 *  it static, and `setTf`, which routes by the bundle, is not its way in. */
	function setStretch(prop: 'scale_x' | 'scale_y', v: number, at: Edit = scope) {
		const c = clipOf(at);
		if (!c) return;
		return isKeyed(c, prop) ? run(() => keyAtPlayhead(c, prop, v, at.time)) : run(() => editor.setTransform(c.id, { [prop]: v }));
	}
	/** A key for `prop` at the playhead ([`keyTime`]), put in as the backend does:
	 *  re-keying a moment keeps how it leaves, a key inside a segment splits it. */
	function keyAtPlayhead(c: Clip, prop: Property, value: number, playhead: number = ui.time) {
		refuseOffClip(c, playhead);
		return editor.setPropertyKeyframes(c.id, prop, upsertKey(propertyKeys(c, prop), { time: keyTime(c, playhead), value }));
	}
	/** The ◆ beside a number: key it at the playhead at the value it has there, or — a key already
	 *  sits there — take that key out (the last one makes the number static again). */
	function toggleKey(prop: Property) {
		const c = clip;
		// Off the clip there is no key to take out and none to put in: `localTime` is clamped to the first frame, so a key there
		// would otherwise read as under the playhead.
		if (!c || !onClip) return;
		const keys = propertyKeys(c, prop);
		if (keyHere(c, ui.time, keys.map((k) => k.time))) {
			void run(() => editor.setPropertyKeyframes(c.id, prop, keys.filter((k) => Math.abs(k.time - localTime) > 0.02)));
		} else {
			void run(() => keyAtPlayhead(c, prop, baseAt(c, prop, localTime)));
		}
	}
	/** Right-click on a ◇: step to the previous or next key of that number, key it here, or take its keys out. */
	function keyMenu(e: MouseEvent, prop: Property) {
		const c = clip;
		if (!c) return;
		e.preventDefault();
		e.stopPropagation();
		const keys = propertyKeys(c, prop);
		const near = { ...keyNeighbours(keys.map((k) => k.time), localTime) };
		near.here = keyHere(c, ui.time, keys.map((k) => k.time));
		const go = (t: number) => ui.seek(c.timeline_start + t);
		const items: MenuItem[] = [
			{ label: 'Previous key', icon: 'skip-back', disabled: near.prev === null, reason: near.prev === null ? 'no earlier key' : undefined, action: () => go(near.prev!) },
			{ label: 'Next key', icon: 'skip-forward', disabled: near.next === null, reason: near.next === null ? 'no later key' : undefined, action: () => go(near.next!) },
			{ type: 'separator' },
			{
				label: near.here ? 'Remove the key here' : 'Key at the playhead',
				icon: 'diamond',
				disabled: !near.here && !onClip,
				reason: !near.here && !onClip ? 'the playhead is not on this clip' : undefined,
				action: () => toggleKey(prop)
			}
		];
		if (keys.length > 0)
			items.push({
				label: `Remove all ${keyLabel(prop)} keys`,
				icon: 'trash',
				danger: true,
				action: () => void run(() => editor.setPropertyKeyframes(c.id, prop, []))
			});
		contextMenu.show(e, items);
	}
	/** Route a colour edit: a key at the playhead for each number that is keyed, the static
	 *  colour for the rest. */
	function setCol(patch: Partial<Color>, at: Edit = scope) {
		const c = clipOf(at);
		if (!c) return;
		if (!colorAnimated(c)) return run(() => editor.setColor(c.id, patch));
		const keyed = (Object.keys(patch) as (keyof Color)[]).filter((k) => isKeyed(c, k));
		const rest = Object.fromEntries(Object.entries(patch).filter(([k]) => !keyed.includes(k as keyof Color)));
		return run(async () => {
			for (const k of keyed) await keyAtPlayhead(c, k, patch[k] as number, at.time);
			if (Object.keys(rest).length) await editor.setColor(c.id, rest);
		});
	}
	/** The volume the slider shows and edits: the curve at the playhead while it is keyed. */
	const gain = $derived(clip ? propertyAt(clip, 'volume', localTime) : 1);
	function setGain(v: number, at: Edit = scope) {
		const c = clipOf(at);
		if (!c) return;
		return volumeAnimated(c) ? run(() => keyAtPlayhead(c, 'volume', v, at.time)) : run(() => editor.setVolume(c.id, v));
	}
	// ---- 360 reframe --------------------------------------------------------
	const reframe = $derived(clip?.reframe ?? null);
	const reframeKeys = $derived(reframe?.keyframes ?? []);
	const sourceProjection = $derived(asset?.streams.find((s) => s.projection)?.projection ?? null);
	/** What the clip has an Inspector section for, as the active workspace places them: the blocks of its task first, the
	 *  rest as they always came (`inspector-state.ts`). A workspace the user made up is Edit's order. */
	const blocks = $derived(
		clip
			? orderBlocks(
					workspace.shown,
					clipBlocks({
						picture,
						hasAudio,
						soundDetached,
						titleClip: !!titleClip,
						soundEffect: !!asset?.sound_effect,
						composedMusic: !!asset?.music_score,
						musicOffer: musicOffer.show && !!music,
						has360: !!clip.reframe || !!sourceProjection
					})
				)
			: []
	);
	// Detection is deliberately conservative — a `Spherical Mapping` tag or an
	// Insta360 file packed as two squares, never a bare 2:1 guess. Footage that
	// carries neither signal (a stripped remux, a per-lens .insv, an unflagged
	// equirect export) would otherwise be unreachable from the GUI, so the panel
	// always offers the same `input` override the MCP `set_reframe` tool has.
	let manualProjection = $state<Projection>('equirect');
	/** Angular lerp along the shortest arc, matching the engine so the sliders
	 *  agree with what renders. The plain `lerp` above would read a 170° → -170°
	 *  pan as a 340° swing backwards. */
	function lerpAngle(points: [number, number][], at: number): number | undefined {
		if (points.length === 0) return undefined;
		const wrap = (d: number) => ((((d + 180) % 360) + 360) % 360) - 180;
		let prev = wrap(points[0][1]);
		const unwrapped: [number, number][] = [[points[0][0], prev]];
		for (const [t, v] of points.slice(1)) {
			prev += wrap(v - prev);
			unwrapped.push([t, prev]);
		}
		const v = lerp(unwrapped, at);
		return v === undefined ? undefined : wrap(v);
	}
	// Like the Transform panel: while animated the sliders show the camera
	// sampled at the playhead, and editing a channel keyframes it there.
	const cam = $derived.by(() => {
		const base = { ...DEFAULT_REFRAME, ...(reframe ?? {}) };
		if (clip && reframeKeys.length) {
			const lt = Math.max(0, ui.time - clip.timeline_start);
			const ks = [...reframeKeys].sort((a, b) => a.time - b.time);
			base.yaw = lerpAngle(ks.map((k) => [k.time, k.yaw]), lt) ?? base.yaw;
			base.pitch = lerp(ks.map((k) => [k.time, k.pitch]), lt) ?? base.pitch;
			base.roll = lerpAngle(ks.map((k) => [k.time, k.roll]), lt) ?? base.roll;
			base.fov = lerp(ks.map((k) => [k.time, k.fov]), lt) ?? base.fov;
		}
		return base;
	});
	/** Route a camera edit: a keyframe at the playhead when animated, else the
	 *  static pose. `lens_fov` / `input` / `output` are not animatable. */
	function setCam(patch: Partial<Reframe>, at: Edit = scope) {
		const c = clipOf(at);
		if (!c) return;
		const animatable = Object.keys(patch).every((k) => CAM_KEYS.has(k));
		if (c.reframe?.keyframes?.length && animatable) {
			return run(() => {
				refuseOffClip(c, at.time);
				return editor.addReframeKeyframe(c.id, keyTime(c, at.time), patch as Record<string, number>);
			});
		} else {
			return run(() => editor.setReframe(c.id, patch));
		}
	}
	const CAM_KEYS = new Set(['yaw', 'pitch', 'roll', 'fov']);

	const col = $derived(clip ? colorAt(clip, localTime) : DEFAULT_COLOR);
	const speed = $derived(clip?.speed ?? 1);
	const ramped = $derived(clip ? isRamped(clip) : false);
	const transition = $derived(clip?.transition_in ?? null);
	const mask = $derived(clip?.mask ?? null);
	/** The mask the sliders show: every keyed number its curve at the playhead. */
	const maskNow = $derived(clip ? maskAt(clip, localTime) : undefined);
	/** Patch the clip's mask, starting from the default when there is none. */
	const patchMask = (patch: Partial<Mask>, at: Edit = scope) => {
		const c = clipOf(at);
		if (c) return run(() => editor.setMask(c.id, { ...DEFAULT_MASK, ...(c.mask ?? {}), ...patch }));
	};
	/** A mask number: a key at the playhead while it is keyed, else the static mask. */
	function setMaskNumber(prop: Property, patch: Partial<Mask>, v: number, at: Edit) {
		const c = clipOf(at);
		if (!c) return;
		return isKeyed(c, prop) ? run(() => keyAtPlayhead(c, prop, v, at.time)) : patchMask(patch, at);
	}
	/** The animated crop has no static value: an edit is a key at the playhead. */
	function setCropNumber(prop: Property, v: number, at: Edit) {
		const c = clipOf(at);
		if (c) return run(() => keyAtPlayhead(c, prop, v, at.time));
	}
	const effects = $derived(clip?.effects ?? []);
	const audioFx = $derived(clip?.audio ?? []);
	const overlay = $derived(editor.selectedOverlay);
	const svgTitle = $derived(editor.selectedSvgOverlay);

	// ---- what the panel remembers -----------------------------------------------------------------------
	// The panel is rebuilt with every workspace switch (and a selection of another kind swaps its whole content), so
	// how far it was scrolled is kept per workspace and per kind of subject (`inspector-state.ts`); which sections are
	// open is kept by `InspectorSection`.
	const subject = $derived<Subject>(
		overlay ? 'title' : svgTitle ? 'animated-title' : clip ? 'clip' : ui.selectedTemplate ? 'template' : editor.selectedAsset ? 'asset' : 'empty'
	);
	$effect(() => {
		const el = scroller;
		const top = inspectorMemory.scroll(workspace.shown, subject);
		if (!el) return;
		// The content is drawn and the panel laid out a frame or two after this runs (a dock that is still being built has
		// no height to scroll in), so ask again until it takes.
		let tries = 0;
		let frame = 0;
		const apply = () => {
			if (Math.abs(el.scrollTop - top) > 1) el.scrollTop = top;
			if (Math.abs(el.scrollTop - top) > 1 && ++tries < 12) frame = requestAnimationFrame(apply);
		};
		frame = requestAnimationFrame(apply);
		return () => cancelAnimationFrame(frame);
	});

	// An effect that was just added puts its parameters where they can be seen: the library's tiles add to the clip
	// and the numbers are here, in a section that is closed and, in the Color workspace, below the fold.
	let fxSeen = { clip: null as string | null, video: 0, audio: 0 };
	$effect(() => {
		const id = clip?.id ?? null;
		const video = effects.length;
		const audio = audioFx.length;
		untrack(() => {
			const was = fxSeen;
			fxSeen = { clip: id, video, audio };
			if (!id || was.clip !== id || editor.previewingStaged) return;
			if (video > was.video) reveal('video-effects');
			else if (audio > was.audio) reveal('audio-effects');
		});
	});
	/** Open a section of the clip's Inspector and bring it into view — down to its last effect, the one just added, when
	 *  the section is taller than the panel. */
	function reveal(id: string) {
		void tick().then(() => {
			const section = scroller?.querySelector<HTMLDetailsElement>(`details[data-section="${id}"]`);
			if (!section) return;
			revealSection(section);
			section.scrollIntoView({ block: 'nearest' });
			const rows = section.querySelectorAll<HTMLElement>('[data-fx-row]');
			rows[rows.length - 1]?.scrollIntoView({ block: 'nearest' });
		});
	}

	// Copy look / Paste look, at the head of the Color section: the same as the clip menu's (`look-ops.ts`) — a paste goes
	// on every selected clip with a picture, as one change.
	const lookPaste = $derived.by(() => {
		const targets = lookSelection();
		const held = ui.lookClipboard;
		const offer = pasteLookOffer({ lookHeld: !!held, lookTargets: targets.length, lookChanges: !!held && planLook(held, targets).edits.length > 0 });
		return { ...offer, label: pasteLookLabel(targets.length) };
	});

	// ---- animated SVG titles ---------------------------------------------------------------
	// The artwork is the engine's; this edits the title around it (timing, placement, a preset's
	// parameters) and, for custom artwork, its source. The page never draws the SVG itself.
	let presetInfos = $state<SvgPresetInfo[]>([]);
	$effect(() => {
		if (!svgTitle?.preset || presetInfos.length) return;
		svgPresetInfos().then(
			(infos) => (presetInfos = infos),
			() => {}
		);
	});
	const presetInfo = $derived(svgTitle?.preset ? presetInfos.find((i) => i.kind === svgTitle.preset?.kind) : undefined);

	/** A change to a title field written to the title it took focus on (see `fields`), with what was typed into it. A
	 *  refusal is a toast, and the field goes back to what the title has (it would otherwise keep showing what was refused). */
	async function patchSvg(
		el: HTMLInputElement | HTMLSelectElement,
		patch: (typed: string, o: SvgOverlay) => SvgOverlayPatch | null,
		shown: (o: SvgOverlay) => string
	) {
		const { scope: at, text } = endEdit(el);
		const o = svgOf(at);
		if (!o) return;
		// Nothing written: the field goes back to the title it is drawn from now, which the click that blurred it may have changed.
		const back = () => {
			const showing = svgOf(scope);
			if (showing && el.isConnected) el.value = shown(showing);
		};
		const next = editor.locked ? null : patch(text, o);
		if (!next) return back();
		try {
			await editor.updateSvgOverlay(o.id, next);
		} catch (e) {
			report(e);
			back();
		}
	}
	/** Whether the playhead is inside the title, where the preview draws its placement box. */
	const isVisibleNow = (o: SvgOverlay) => ui.time >= o.start && ui.time <= o.end;
	/** A preset's parameters with one changed; a patch always carries all of them, since the backend fills what is left out
	 *  with defaults. */
	const presetPatch = (o: SvgOverlay, change: Partial<SvgPresetParams>): SvgOverlayPatch =>
		o.preset ? { preset_params: { ...o.preset.params, ...change } } : {};

	// The source box of a custom title: a draft that follows the title until it is edited, applied with Apply.
	let draft = $state('');
	let seeded = $state<{ id: string; text: string } | null>(null);
	let sourceEl = $state<HTMLTextAreaElement | null>(null);
	let sourceError = $state<string | null>(null);
	let sourceWarnings = $state<string[]>([]);
	let sourceRuns = $state<number | null>(null);
	let applying = $state(false);
	// A title whose text is glyph outlines shows it as the `<text>` it was: the paths are the engine's.
	const shownSource = $derived(svgTitle ? textForm(svgTitle.svg) : '');
	const sourceOutlined = $derived(svgTitle ? isOutlined(svgTitle.svg) : false);
	const draftDirty = $derived(svgTitle ? draft !== shownSource : false);

	$effect(() => {
		const id = svgTitle?.id ?? null;
		const text = shownSource;
		untrack(() => {
			if (!id) {
				seeded = null;
				return;
			}
			// Another title, or the same one changed underneath an untouched draft (an undo, an agent): take its source.
			if (seeded === null || seeded.id !== id || draft === seeded.text) {
				draft = text;
				if (seeded?.id !== id) {
					sourceError = null;
					sourceWarnings = [];
					sourceRuns = null;
				}
			}
			seeded = { id, text };
		});
	});

	// *Custom SVG…* and the lane menu's *Edit SVG source* ask for the source box: open its section and put the caret in it.
	$effect(() => {
		const id = ui.svgSourceFocus;
		const el = sourceEl;
		if (!id || !el || svgTitle?.id !== id || svgTitle.preset) return;
		const section = el.closest('details');
		if (section) revealSection(section);
		el.focus();
		el.scrollIntoView({ block: 'nearest' });
		ui.svgSourceFocus = null;
	});

	async function applySource() {
		const o = svgTitle;
		if (!o || applying) return;
		applying = true;
		sourceError = null;
		try {
			const check = await applySvgSource(o.id, draft);
			sourceWarnings = check.warnings;
			sourceRuns = check.natural_duration;
			draft = check.svg;
		} catch (e) {
			sourceError = e instanceof Error ? e.message : String(e);
			sourceWarnings = [];
		} finally {
			applying = false;
		}
	}
	function revertSource() {
		if (svgTitle) draft = shownSource;
		sourceError = null;
	}

	function addVideoFx(kindKey: string) {
		const c = clip;
		if (!c || !kindKey) return;
		void run(() => editor.setVideoEffects(c.id, [...effects, structuredClone(VIDEO_FX[kindKey])]));
	}
	/** An effect's parameter on the clip the edit began on (see `fields`), read from that clip's chain as it is now. */
	function setVideoFxParam(i: number, key: string, value: unknown, at: Edit = scope) {
		const c = clipOf(at);
		const chain = c?.effects ?? [];
		if (!c || !chain[i]) return;
		void run(() => editor.setVideoEffects(c.id, chain.map((e, j) => (j === i ? { ...e, [key]: value } : e))));
	}
	function removeVideoFx(i: number) {
		const c = clip;
		if (!c) return;
		void run(() => editor.setVideoEffects(c.id, effects.filter((_, j) => j !== i)));
	}
	function addAudioFx(kindKey: string) {
		const c = clip;
		if (!c || !kindKey) return;
		void run(() => editor.setAudioEffects(c.id, [...audioFx, structuredClone(AUDIO_FX[kindKey])]));
	}
	function setAudioFxParam(i: number, key: string, value: unknown, at: Edit = scope) {
		const c = clipOf(at);
		const chain = c?.audio ?? [];
		if (!c || !chain[i]) return;
		void run(() => editor.setAudioEffects(c.id, chain.map((e, j) => (j === i ? { ...e, [key]: value } : e))));
	}
	function removeAudioFx(i: number) {
		const c = clip;
		if (!c) return;
		void run(() => editor.setAudioEffects(c.id, audioFx.filter((_, j) => j !== i)));
	}
	function addKeyframeHere() {
		const c = clip;
		if (!c || !onClip) return;
		void run(() => editor.addKeyframe(c.id, keyTime(c, ui.time)));
	}
	function setEasing(el: HTMLSelectElement, k: { time: number }, was: string) {
		// Pending, not disabled, so the keys still reach the select: nothing is written, and it goes back.
		if (editor.locked) {
			el.value = was;
			return;
		}
		const c = clip;
		const choice = EASING_CHOICES.find((e) => e.id === el.value);
		if (!c || !choice) return;
		void run(() => editor.setKeyframeEasing(c.id, k.time, choice.easing));
	}
	/** Take a moment out of the pose's keys, wherever they are kept: every key that merged into the row, in the numbers' own
	 *  tracks and in the bundle (`keyRemoval`). One edit when one store holds it, or when it is all the pose has keyed
	 *  (`clear_keyframes` takes both). When both hold it and something else is keyed, it is **two** edits, so two undo steps:
	 *  the tracks (`set_property_tracks`), then the bundle (`set_keyframes`). No call the page has takes a key out of both —
	 *  what is missing is a Tauri command over `Project::batch` (kerf-core `project/batch.rs`, which only the MCP `batch` tool
	 *  reaches), or one core op that takes a moment out of the bundle and every transform track in one `edit_timeline`. */
	function removeKeyRow(row: TransformKeyRow) {
		const c = clip;
		if (!c) return;
		const removal = keyRemoval(c, row, keyRows);
		void run(async () => {
			if (removal.clears) return editor.clearKeyframes(c.id);
			if (removal.tracks.length) await editor.setPropertyTracks(c.id, removal.tracks);
			if (removal.bundle) await editor.setKeyframes(c.id, removal.bundle);
		});
	}
	function removeOverlayKeyframe(o: TextOverlay, i: number) {
		const left = (o.keyframes ?? []).filter((_, j) => j !== i).map((k) => ({ ...k }));
		void run(() => editor.setOverlayKeyframes(o.id, left));
	}

	// Smart crop only has a decision to make when the shot and the delivery frame
	// are different shapes — a 16:9 interview headed for a 9:16 Reel loses most
	// of its width, and which half survives is the whole question. When they
	// already match there is nothing to choose, so say so instead of offering a
	// button that would refuse. The shape is the one the shot lands on: a held
	// stretch changes it (`framedAspect`, the core's `FramingStretch`), so a 16:9
	// shot stretched 1.33 wide in a 16:9 cut has a 4:3 window to choose, and a
	// 4:3 anamorphic shot stretched back to 16:9 has none.
	const deliveryAspect = $derived.by(() => {
		const fmt = editor.timeline.format;
		if (fmt?.width && fmt?.height) return fmt.width / fmt.height;
		const first = editor.assets
			.flatMap((a) => a.streams)
			.find((st) => st.kind === 'video' && st.width && st.height);
		return first?.width && first?.height ? first.width / first.height : 16 / 9;
	});
	const shotAspect = $derived.by(() => {
		const v = asset?.streams.find((st) => st.kind === 'video');
		return v?.width && v?.height ? { w: v.width, h: v.height } : null;
	});
	const reframable = $derived(
		!!clip &&
			!!shotAspect &&
			!clip.reframe &&
			needsCrop(shotAspect.w, shotAspect.h, framedAspect(clip, deliveryAspect, editor.timeline.format?.fit ?? 'contain'))
	);
	/** The clip is framed for a stretch it holds: "already matches" is then the shape it lands on, not its own. */
	const framedStretched = $derived(!!clip && framingStretchOf(clip).stretch.some((s) => s !== 1));
	const hasCrop = $derived(
		tf.crop_left > 0 || tf.crop_right > 0 || tf.crop_top > 0 || tf.crop_bottom > 0
	);

	async function run(op: () => Promise<unknown>) {
		try {
			await op();
		} catch (e) {
			report(e);
		}
	}

	/** A typed In / Out, asked of the port of the backend's own rules first (`trimRefusal`): footage the file does
	 *  not have, a negative start, a lane it would land on — said at once, with the fields named as the Inspector names them. */
	async function trimChecked(clipId: string, sourceIn?: number, sourceOut?: number) {
		const why = editor.trimRefusal(clipId, sourceIn, sourceOut);
		if (why) throw new Error(why);
		await editor.trim(clipId, sourceIn, sourceOut);
	}

	// Right-click anywhere on the panel that isn't an editable field (those keep
	// the native menu for copy / paste). Adapts to whether a clip is selected.
	function onInspectorContextMenu(e: MouseEvent) {
		const t = e.target as Element | null;
		if (t?.closest('input, textarea, select, [contenteditable="true"], [data-selectable]')) return;
		// What is selected is what this menu acts on; adding a title or captioning the cut is the Titles tab's,
		// the titles lane's and the Edit menu's.
		const c = clip;
		if (!c) return;
		const items: MenuItem[] = [];
		if (picture) {
			items.push(
				{ label: 'Reset transform', icon: 'rotate-ccw', action: () => run(() => editor.setTransform(c.id, DEFAULT_TRANSFORM)) },
				{ label: 'Reset color', icon: 'rotate-ccw', action: () => run(() => editor.setColor(c.id, DEFAULT_COLOR)) },
				{ type: 'separator' }
			);
		}
		const why = lockedWhy;
		items.push(
			{ label: 'Remove clip', icon: 'trash', danger: true, disabled: !!why, reason: why, action: () => runUndoable('Clip removed', () => editor.remove(c.id)) },
			{
				label: 'Ripple delete',
				icon: 'trash',
				danger: true,
				disabled: !!why,
				reason: why,
				action: () => runUndoable('Clip ripple-deleted', () => editor.rippleDelete(c.id))
			}
		);
		contextMenu.show(e, items);
	}

	/** Run a destructive op, then surface an Undo affordance (the edit is in the
	 *  history, so Undo restores it). */
	async function runUndoable(message: string, op: () => Promise<unknown>) {
		try {
			await op();
			toast(message, { action: { label: 'Undo', onClick: () => void editor.undo() } });
		} catch (e) {
			report(e);
		}
	}

	/** A field that is off while an edit is in flight or the proposal is on screen. It is read-only and `aria-disabled`,
	 *  never `disabled`: a disabled field drops the keyboard focus the edit that is being written began in, and the
	 *  next key goes nowhere. (`Btn`, `Chip`, `CheckRow`, `SliderRow` do the same through their `pending` / `disabled`.) */
	const off = $derived(editor.locked ? { readonly: true, 'aria-disabled': true } : {});
	/** The same for a `<select>` and a colour box, which have no read-only: the press that would open them is swallowed
	 *  and `aria-disabled` says why. (While the proposal is on screen the whole panel is `inert`.) */
	const swallow = (e: Event) => {
		if (editor.locked) e.preventDefault();
	};

	// One height for every field in the panel (`--control-sm`), so a number, a text and a select sit on one line.
	const FIELD = 'box-sizing:border-box;height:var(--control-sm);background:var(--surface-inset);border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);color:var(--text-primary);font-size:var(--text-sm)';
	/** Words — a title's text, an effect's string parameter — are set in the sans, not the number face. */
	const textCss = `${FIELD};padding:0 8px`;
	const fxNum = `${FIELD};width:58px;font-family:var(--font-mono);padding:0 5px;text-align:right`;
	const fxTxt = `${FIELD};width:70px;padding:0 5px`;
	/** A fade is a second or two: the slider covers the first FADE_TRAVEL seconds and a typed entry the whole clip. */
	const FADE_TRAVEL = 5;
	const fadeSpec = (c: Clip): RowSpec => ({
		min: 0,
		max: Math.min(Math.max(clipDuration(c), 0.1), FADE_TRAVEL),
		step: 0.1,
		neutral: 0,
		...SECONDS,
		limit: { max: clipDuration(c) }
	});
	/** The shortest a transition can be, and how its length reads: a length of time is seconds on a slider, as a fade is
	 *  (a place in time is timecode, in a field). The slider covers the first few seconds and a typed entry the clip. */
	const MIN_TRANSITION = 0.05;
	const transitionSpec = (c: Clip): RowSpec => ({
		min: MIN_TRANSITION,
		max: Math.min(Math.max(clipDuration(c), 0.1), FADE_TRAVEL),
		step: 0.05,
		neutral: DEFAULT_TRANSITION_SECONDS,
		...SECONDS,
		limit: { min: MIN_TRANSITION, max: Math.max(clipDuration(c), MIN_TRANSITION) }
	});
	/** What a fade reads as in its row, so the section's summary says the same. */
	const SECONDS_SPEC: RowSpec = { min: 0, max: 0, step: 0.1, ...SECONDS };
	const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? '' : 's'}`;
</script>

{#snippet readRow(label: string, value: string)}
	<div style={ROW_GRID}>
		<span style="font-size:12px;color:var(--text-secondary);white-space:nowrap">{label}</span>
		<span data-selectable style="grid-column:2 / 5;justify-self:end;padding-right:8px;white-space:nowrap;font-family:var(--font-mono);font-size:12px;color:var(--text-secondary)">{value}</span>
	</div>
{/snippet}

{#snippet timeRow(label: string, value: number, fps: number, onCommit: (v: number, at: Edit) => void)}
	<!-- A time is typed as timecode or as seconds (`parseTime` takes either) and shown on a frame, in the kit's number box at
	     its time width: the arrows step a frame (Shift ten), Enter or leaving writes once, to the clip or title the field
	     took focus on (`scope`); what is not a time is refused with the spellings that are. The box runs to the row's end, as
	     the text fields above and below it do, its unit (seconds) inside it. -->
	<label style={ROW_GRID}>
		<span style="font-size:12px;color:var(--text-secondary);white-space:nowrap">{label}</span>
		<span style="grid-column:2 / 5;justify-self:end;display:flex">
			<NumberField
				size="tc"
				label={`${label}, as ${timeDisplay.mode === 'seconds' ? 'seconds' : 'timecode or seconds'}`}
				{value}
				step={1 / fps}
				snap={false}
				unit={timeDisplay.mode === 'seconds' ? 's' : undefined}
				read={(text) => timeDisplay.parseFrame(text, fps)}
				show={(v) => timeDisplay.field(v, fps)}
				pending={editor.locked}
				{scope}
				sameTarget={sameEdit}
				onRefuse={(text) => toast.error(`“${text.trim()}” is not a time — ${timeDisplay.hint()}`)}
				onCommit={(v, at) => {
					if (v !== null) onCommit(v, at);
				}}
			/>
		</span>
	</label>
{/snippet}

{#snippet keyToggle(prop: Property)}
	{const c = $derived(clip)}
	{const keyed = $derived(c ? isKeyed(c, prop) : false)}
	{const here = $derived(c ? keyHere(c, ui.time, propertyKeys(c, prop).map((k) => k.time)) : false)}
	<IconBtn
		size={24}
		active={here}
		pending={editor.locked || (!here && !onClip)}
		title={here
			? `Remove the ${keyLabel(prop)} keyframe at the playhead`
			: !onClip
				? { text: OFF_CLIP, detail: 'Right-click to step to this number’s keys.' }
				: keyed
					? { text: `Add ${keyframeOf(prop)} at the playhead`, detail: 'Right-click to step to the previous or next key.' }
					: `Animate ${keyLabel(prop)}: key it at the playhead`}
		aria-label={`${here ? 'Remove' : 'Add'} ${keyframeOf(prop)} at the playhead`}
		onclick={(e: MouseEvent) => {
			e.preventDefault();
			toggleKey(prop);
		}}
		oncontextmenu={(e: MouseEvent) => keyMenu(e, prop)}
		style="--k-ink:{keyed ? 'var(--playhead)' : 'var(--text-muted)'};--k-on-ink:var(--playhead)"
	>
		<Icon n="diamond" s={12} style={here ? 'fill:currentColor' : ''} />
	</IconBtn>
{/snippet}

{#snippet rangeRow(
	label: string,
	value: number,
	spec: RowSpec,
	onCommit: (v: number, at: Edit) => unknown,
	animate?: Property,
	live?: Live,
	blocked?: boolean,
	writesKey?: boolean
)}
	<!-- A number whose edit is a key (it is keyed, the pose has bundle keys, it is the animated crop, the camera has keys) is off
	     while the playhead is not on the clip, with the reason as the row's tooltip: a change would put a key at the clip's first
	     frame or past its end. -->
	{const refused = $derived(!onClip && !!clip && (writesKey ?? (animate !== undefined && editWritesKey(clip, animate))))}
	<div {@attach fromAction(tip, () => refused ? OFF_CLIP_EDIT : undefined)} data-key-refused={refused ? '' : undefined}>
		<SliderRow {label} {value} {spec} {scope} disabled={editor.locked || !!blocked || refused} {onCommit} onLive={live ? toPreview(live) : undefined}>
			{#snippet keyframe()}
				{#if animate}{@render keyToggle(animate)}{/if}
			{/snippet}
		</SliderRow>
	</div>
{/snippet}

{#snippet fxBlock(
	title: string,
	items: Array<Record<string, unknown>>,
	presets: Record<string, unknown>,
	onAdd: (k: string) => void,
	onParam: (i: number, key: string, value: unknown, at: Edit) => void,
	onRemove: (i: number) => void
)}
	<InspectorSection title={title} summary={count(items.length, 'effect')}>
	{#each items as e, i (i)}
		<div data-fx-row style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;padding:3px 0">
			<span
				style="font-size:12px;color:var(--text-secondary);text-transform:capitalize;width:70px;flex:none"
				>{String(e.type).replace('_', ' ')}</span
			>
			{#each Object.entries(e).filter(([k]) => k !== 'type') as [k, v] (k)}
				{#if typeof v === 'string'}
					<input
						type="text"
						value={v}
						{@attach fromAction(tip, () => k)}
						{...off}
						onfocus={noteFocus}
						oninput={noteTyped}
						oncompositionend={noteTyped}
						onchange={(ev) => {
							const { scope: at, text } = endEdit(ev.currentTarget);
							onParam(i, k, text, at);
						}}
						style={fxTxt}
					/>
				{:else if typeof v === 'boolean'}
					<CheckRow checked={v} pending={editor.locked} onchange={(ev) => onParam(i, k, ev.currentTarget.checked, scope)}>
						{k.replaceAll('_', ' ')}
					</CheckRow>
				{:else}
					<NumberField
						size="xs"
						label={k.replaceAll('_', ' ')}
						title={k}
						value={v as number}
						step={0.1}
						snap={false}
						pending={editor.locked}
						{scope}
						sameTarget={sameEdit}
						onCommit={(n, at) => {
							if (n !== null) onParam(i, k, n, at);
						}}
					/>
				{/if}
			{/each}
			<IconBtn
				size={28}
				data-tone="quiet"
				title={`Remove ${String(e.type).replace('_', ' ')}`}
				pending={editor.locked}
				onclick={() => onRemove(i)}
				style="margin-left:auto"><Icon n="x" s={14} /></IconBtn
			>
		</div>
	{/each}
	<select
		class="k-select"
		aria-disabled={editor.locked || undefined}
		onmousedown={swallow}
		onchange={(ev) => {
			const v = ev.currentTarget.value;
			ev.currentTarget.value = '';
			if (v && !editor.locked) onAdd(v);
		}}
		style="width:100%;margin-top:4px"
	>
		<option value="">+ Add effect…</option>
		{#each Object.keys(presets) as k (k)}
			<option value={k}>{k.replace('_', ' ')}</option>
		{/each}
	</select>
	</InspectorSection>

{/snippet}

{#snippet colorField(overlayId: string, field: 'color' | 'bg', label: string, empty: string, name: string)}
	<!-- A colour is a swatch and the `#rrggbb` it is, with its opacity beside it: what the engine spells `black@0.55` is two
	     things here. What is typed may still be any spelling it takes (`typedColor`). The title shown is what this *draws*:
	     what a change writes is built from the title the edit began on (`patchTitle` hands it in), never from this one, since
	     the click that blurs a field is often the click that selects another title. -->
	{const shownValue = $derived(heldColor(editor.overlays.find((o) => o.id === overlayId), field))}
	{const h = $derived(colorHandlers(field))}
	{const parsed = $derived(parseColor(shownValue))}
	{const percent = $derived(opacityPercent(shownValue))}
	<div class="color-row">
		<span style="font-size:12px;color:var(--text-secondary)">{label}</span>
		<div class="pick">
			<input
				type="color"
				class="k-swatch"
				value={swatchHex(shownValue)}
				data-empty={parsed ? undefined : ''}
				aria-disabled={editor.locked || undefined}
				onclick={swallow}
				aria-label="{name}: pick a color"
				onfocus={noteFocus}
				oninput={noteTyped}
				onchange={(e) => patchTitle(e.currentTarget, h.pick.patch, h.pick.shown)}
			/>
			<input
				type="text"
				spellcheck="false"
				autocomplete="off"
				value={colorText(shownValue)}
				placeholder={empty}
				{...off}
				aria-label={name}
				onfocus={noteFocus}
				oninput={noteTyped}
				oncompositionend={noteTyped}
				onchange={(e) => patchTitle(e.currentTarget, h.text.patch, h.text.shown)}
				style="{textCss};flex:1;min-width:72px;font-family:var(--font-mono)"
			/>
		</div>
		<input
			class="opacity"
			type="text"
			inputmode="numeric"
			spellcheck="false"
			autocomplete="off"
			value={percent === null ? '' : `${percent}%`}
			placeholder="—"
			{...off}
			aria-label="{name}, opacity in percent"
			aria-disabled={editor.locked || percent === null ? true : undefined}
			readonly={editor.locked || percent === null}
			onfocus={noteFocus}
			oninput={noteTyped}
			oncompositionend={noteTyped}
			onchange={(e) => patchTitle(e.currentTarget, h.opacity.patch, h.opacity.shown)}
			style="{fxNum};width:100%"
		/>
		{#if field === 'bg' && shownValue}
			<span class="clear">
				<IconBtn size={24} data-tone="quiet" title={`No ${label.toLowerCase()}`} aria-label="No {label.toLowerCase()}" pending={editor.locked} onclick={() => run(() => editor.updateOverlay(overlayId, { bg: '' }))}>
					<Icon n="x" s={12} />
				</IconBtn>
			</span>
		{/if}
	</div>
{/snippet}

{#snippet overlayEditor(o: TextOverlay)}
	{const pose = $derived(sampleOverlay(o, ui.time))}
	{const keys = $derived(o.keyframes ?? [])}
	<div style="display:flex;gap:9px;align-items:center">
		<div
			style="width:40px;height:28px;border-radius:var(--radius-sm);flex:none;background:{o.generated
				? GENERATED_TITLE_FILL
				: 'var(--track-text)'};border:var(--line-width) solid var(--track-text-edge);display:grid;place-items:center;color:var(--text-on-video)"
		>
			<Icon n="captions" s={14} />
		</div>
		<div style="flex:1;min-width:0">
			<div
				style="font-size:13px;font-weight:500;color:var(--text-primary);white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
				{@attach fromAction(tip, () => o.text)}
			>
				{o.text || '(empty)'}
			</div>
			<div style="margin-top:3px"><Badge tone="neutral">{o.generated ? 'Caption' : 'Title'} · titles lane</Badge></div>
		</div>
	</div>
	<div style="font-size:12px;color:var(--text-muted);line-height:1.4;margin-top:8px">
		On its own lane, independent of the clips beneath it. Drag it in the preview to move it, or a corner to resize.
	</div>

	<InspectorSection title="Text" id="title-text" summary={timeDisplay.range(o.start, o.end)} open>
		<label style={ROW_GRID}>
			<span style="font-size:12px;color:var(--text-secondary)">Text</span>
			<!-- A title is its lines (`title-lines.ts`): a field with several, written when it is left (Enter is a new line). A title with a
			     box is one line, as drawtext always drew it, in an input that drops a stored break for the space it is drawn as. -->
			{#if titleHasBox(o)}
				<input
					type="text"
					value={plainTitleText(o)}
					{...off}
					onfocus={noteFocus}
					oninput={noteTyped}
					oncompositionend={noteTyped}
					onchange={(e) =>
						patchTitle(e.currentTarget, (typed, t) => {
							const text = plainTitleEdit(t, typed);
							return text === null ? null : { text };
						}, (t) => plainTitleText(t))}
					style="{textCss};grid-column:2 / 5;min-width:0"
				/>
			{:else}
				<textarea
					rows={Math.min(MAX_TITLE_LINES, Math.max(2, splitTitleLines(o.text).length))}
					spellcheck="false"
					value={plainTitleText(o)}
					{...off}
					onfocus={noteFocus}
					oninput={noteTyped}
					oncompositionend={noteTyped}
					onchange={(e) =>
						patchTitle(e.currentTarget, (typed, t) => {
							const text = plainTitleEdit(t, typed);
							return text === null ? null : { text };
						}, (t) => plainTitleText(t))}
					style="{textCss};grid-column:2 / 5;min-width:0;height:auto;padding:4px 8px;line-height:1.35;resize:vertical;font-family:inherit"
				></textarea>
			{/if}
		</label>
		{#if titleHasBox(o) && splitTitleLines(o.text).length > 1}
			<div style="font-size:11px;color:var(--text-muted);line-height:1.35;margin:-2px 0 2px">{BOXED_TITLE_NOTE}</div>
		{/if}
		{@render timeRow('Start', o.start, editor.fps, (v, at) => {
			const ov = overlayOf(at);
			if (ov) void run(() => editor.retimeOverlay(ov.id, Math.min(v, Math.max(0, ov.end - MIN_TITLE)), ov.end));
		})}
		{@render timeRow('End', o.end, editor.fps, (v, at) => {
			const ov = overlayOf(at);
			if (ov) void run(() => editor.retimeOverlay(ov.id, ov.start, Math.max(v, ov.start + MIN_TITLE)));
		})}
		{@render rangeRow('Position X', pose.x, { min: 0, max: 1, step: 0.01 }, (v, at) => moveTitle(at, { x: v }), undefined, liveTitle((v) => ({ x: v })))}
		{@render rangeRow('Position Y', pose.y, { min: 0, max: 1, step: 0.01 }, (v, at) => moveTitle(at, { y: v }), undefined, liveTitle((v) => ({ y: v })))}
		{@render rangeRow('Size', o.size, { min: TITLE_SIZE_MIN, max: Math.max(0.2, TITLE_SIZE_MAX, o.size), step: 0.005, ...PERCENT, digits: 1 }, (v, at) => {
			const ov = overlayOf(at);
			if (ov) return run(() => editor.updateOverlay(ov.id, { size: v }));
		}, undefined, liveTitleSize)}
		{@render colorField(o.id, 'color', 'Color', 'white', 'Title color')}
		{@render colorField(o.id, 'bg', 'Box', 'none', 'Box behind the title')}
		<label style={ROW_GRID}>
			<span style="font-size:12px;color:var(--text-secondary)">Font</span>
			<select
				class="k-select"
				value={o.font ?? ''}
				aria-disabled={editor.locked || undefined}
				onmousedown={swallow}
				onfocus={noteFocus}
				onchange={(e) => patchTitle(e.currentTarget, (typed) => ({ font: typed }), (t) => t.font ?? '')}
				style="grid-column:2 / 5"
			>
				<option value="">Default</option>
				{#each ui.availableFonts as f (f)}
					<option value={f}>{f}</option>
				{/each}
			</select>
		</label>
		<CheckRow
			checked={o.bold}
			pending={editor.locked}
			onfocus={noteFocus}
			onchange={(e) => patchTitle(e.currentTarget, () => ({ bold: e.currentTarget.checked }))}
		>
			Bold
		</CheckRow>
	</InspectorSection>

	<InspectorSection title="Animation" id="title-animation" summary={count(keys.length, 'keyframe')}>
		{#if keys.length}
			{#each keys as k, i (i)}
				<div
					style="display:flex;align-items:center;gap:8px;padding:2px 0;font-family:var(--font-mono);font-size:12px;color:var(--text-secondary)"
				>
					<span style="color:var(--text-muted);width:84px;flex:none">{timeDisplay.fmt(k.time)}</span>
					<span style="flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
						>({k.pos_x.toFixed(2)},{k.pos_y.toFixed(2)}) · {Math.round(k.opacity * 100)}%</span
					>
					<IconBtn
						size={28}
						data-tone="quiet"
						title={`Remove the keyframe at ${timeDisplay.fmt(k.time)}`}
						pending={editor.locked}
						onclick={() => removeOverlayKeyframe(o, i)}><Icon n="x" s={14} /></IconBtn
					>
				</div>
			{/each}
			<Btn
				size="sm"
				style="margin-top:4px"
				pending={editor.locked}
				onclick={() => run(() => editor.setOverlayKeyframes(o.id, []))}>Clear keyframes</Btn
			>
			<div style="font-size:12px;color:var(--text-muted);margin-top:4px;line-height:1.4">
				This title is animated: moving it in the preview or with Position X / Position Y keyframes the position at the playhead.
			</div>
		{:else}
			<div style="font-size:12px;color:var(--text-muted);line-height:1.4">
				Still title. Fade presets add opacity keyframes; once there are keyframes, moving the title at the playhead adds position keyframes.
			</div>
		{/if}
	</InspectorSection>

	<div style="margin-top:18px">
		<Btn
			variant="destructive"
			data-quiet
			size="sm"
			icon="trash"
			iconSize={13}
			style="width:100%"
			pending={editor.locked}
			onclick={() => run(() => editor.removeOverlay(o.id))}>Remove {o.generated ? 'caption' : 'title'}</Btn
		>
	</div>
{/snippet}

{#snippet presetColor(label: string, o: SvgOverlay, key: 'color' | 'accent')}
	{const value = $derived(o.preset?.params[key] ?? '')}
	{const parsed = $derived(parseColor(value))}
	<div style={ROW_GRID}>
		<span style="font-size:12px;color:var(--text-secondary)">{label}</span>
		<div style="grid-column:2 / 5;display:flex;align-items:center;gap:6px;min-width:0">
			<input
				type="color"
				class="k-swatch"
				value={swatchHex(value)}
				data-empty={parsed ? undefined : ''}
				aria-disabled={editor.locked || undefined}
				onclick={swallow}
				aria-label="{label}: pick a color"
				onfocus={noteFocus}
				oninput={noteTyped}
				onchange={(e) =>
					patchSvg(
						e.currentTarget,
						(picked, t) => presetPatch(t, { [key]: withPicked(t.preset?.params[key], picked) }),
						(t) => t.preset?.params[key] ?? ''
					)}
			/>
			<input
				type="text"
				{value}
				{...off}
				aria-label={label}
				onfocus={noteFocus}
				oninput={noteTyped}
				oncompositionend={noteTyped}
				onchange={(e) => patchSvg(e.currentTarget, (typed, t) => presetPatch(t, { [key]: typed }), (t) => t.preset?.params[key] ?? '')}
				style="{textCss};flex:1;min-width:0;font-family:var(--font-mono)"
			/>
		</div>
	</div>
{/snippet}

{#snippet svgEditor(o: SvgOverlay)}
	<div style="display:flex;gap:9px;align-items:center">
		<div
			style="width:40px;height:28px;border-radius:var(--radius-sm);flex:none;background:{SVG_TITLE_FILL};border:var(--line-width) solid var(--track-video-edge);display:grid;place-items:center;color:var(--text-on-video)"
		>
			<Icon n="orbit" s={14} />
		</div>
		<div style="flex:1;min-width:0">
			<div
				style="font-size:13px;font-weight:500;color:var(--text-primary);white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
				{@attach fromAction(tip, () => svgDisplayName(o))}
			>
				{svgDisplayName(o)}
			</div>
			<div style="margin-top:3px"><Badge tone="neutral">Animated title · {svgSourceSummary(o)}</Badge></div>
		</div>
	</div>
	<div style="font-size:12px;color:var(--text-muted);line-height:1.4;margin-top:8px">
		On the titles lane, drawn over the clips and under the text titles. {isVisibleNow(o)
			? 'Drag its box in the preview to move it, or a corner to resize.'
			: 'Move the playhead into it to place it in the preview.'}
	</div>

	{#if o.template}<TemplateSection {o} />{/if}

	<InspectorSection title="Timing" id="animated-title-timing" summary={timingSummary(o.start, o.end - o.start, (s) => timeDisplay.fmt(s))} open>
		<label style={ROW_GRID}>
			<span style="font-size:12px;color:var(--text-secondary)">Name</span>
			<input
				type="text"
				value={o.name}
				placeholder={svgDisplayName({ name: '', preset: o.preset })}
				{...off}
				onfocus={noteFocus}
				oninput={noteTyped}
				oncompositionend={noteTyped}
				onchange={(e) => patchSvg(e.currentTarget, (typed) => ({ name: typed }), (t) => t.name)}
				style="{textCss};grid-column:2 / 5;min-width:0"
			/>
		</label>
		{@render timeRow('Start', o.start, editor.fps, (v, at) => {
			const t = svgOf(at);
			if (t) void run(() => editor.updateSvgOverlay(t.id, { start: Math.min(v, Math.max(0, t.end - MIN_TITLE)) }));
		})}
		{@render timeRow('End', o.end, editor.fps, (v, at) => {
			const t = svgOf(at);
			if (t) void run(() => editor.updateSvgOverlay(t.id, { end: Math.max(v, t.start + MIN_TITLE) }));
		})}
	</InspectorSection>

	<InspectorSection title="Placement" id="animated-title-placement" summary={svgPlacementSummary(o)} open>
		{@render rangeRow('X', o.x, { min: 0, max: 1, step: 0.01, neutral: 0, ...PERCENT, limit: { min: -5, max: 5 } }, (v, at) => {
			const t = svgOf(at);
			if (t) return run(() => editor.updateSvgOverlay(t.id, { x: v }));
		})}
		{@render rangeRow('Y', o.y, { min: 0, max: 1, step: 0.01, neutral: 0, ...PERCENT, limit: { min: -5, max: 5 } }, (v, at) => {
			const t = svgOf(at);
			if (t) return run(() => editor.updateSvgOverlay(t.id, { y: v }));
		})}
		{@render rangeRow('Width', o.width, { min: 0.02, max: 1, step: 0.01, neutral: 1, ...PERCENT, limit: { min: 0.01, max: 10 } }, (v, at) => {
			const t = svgOf(at);
			if (t) return run(() => editor.updateSvgOverlay(t.id, { width: v }));
		})}
		{@render rangeRow('Height', o.height, { min: 0.02, max: 1, step: 0.01, neutral: 1, ...PERCENT, limit: { min: 0.01, max: 10 } }, (v, at) => {
			const t = svgOf(at);
			if (t) return run(() => editor.updateSvgOverlay(t.id, { height: v }));
		})}
		{@render rangeRow('Opacity', o.opacity, { min: 0, max: 1, step: 0.01, neutral: 1, ...PERCENT }, (v, at) => {
			const t = svgOf(at);
			if (t) return run(() => editor.updateSvgOverlay(t.id, { opacity: v }));
		})}
		<div style="font-size:12px;color:var(--text-muted);margin-top:4px;line-height:1.4">
			The artwork is fitted inside this rectangle, centred, keeping its shape.
		</div>
	</InspectorSection>

	{#if o.preset}
		{const preset = $derived(o.preset)}
		<InspectorSection title="Preset" id="animated-title-preset" summary={svgSourceSummary(o)} open>
			<div role="group" aria-label="Preset" style="display:flex;flex-wrap:wrap;gap:5px;margin-bottom:6px">
				{#each SVG_PRESETS as p (p.kind)}
					<Chip
						pressed={preset.kind === p.kind}
						title={p.hint}
						pending={editor.locked}
						onclick={() => void changePreset(o, p.kind)}>{p.label}</Chip
					>
				{/each}
			</div>
			<label style={ROW_GRID}>
				<span style="font-size:12px;color:var(--text-secondary)">Text</span>
				<input
					type="text"
					value={drawnPresetLine(preset.params.text)}
					{...off}
					onfocus={noteFocus}
					oninput={noteTyped}
					oncompositionend={noteTyped}
					onchange={(e) =>
						patchSvg(
							e.currentTarget,
							(typed, t) => (drawnPresetLine(typed) === drawnPresetLine(t.preset?.params.text ?? '') ? null : presetPatch(t, { text: typed })),
							(t) => drawnPresetLine(t.preset?.params.text ?? '')
						)}
					style="{textCss};grid-column:2 / 5;min-width:0"
				/>
			</label>
			{#if takesParam(presetInfo, 'subtitle')}
				<label style={ROW_GRID}>
					<span style="font-size:12px;color:var(--text-secondary)">Subtitle</span>
					<input
						type="text"
						value={drawnPresetLine(preset.params.subtitle ?? '')}
						placeholder="none"
						{...off}
						onfocus={noteFocus}
						oninput={noteTyped}
						oncompositionend={noteTyped}
						onchange={(e) =>
							patchSvg(
								e.currentTarget,
								(typed, t) =>
									drawnPresetLine(typed) === drawnPresetLine(t.preset?.params.subtitle ?? '')
										? null
										: presetPatch(t, { subtitle: typed.trim() === '' ? null : typed }),
								(t) => drawnPresetLine(t.preset?.params.subtitle ?? '')
							)}
						style="{textCss};grid-column:2 / 5;min-width:0"
					/>
				</label>
			{/if}
			{#if takesParam(presetInfo, 'color')}{@render presetColor('Color', o, 'color')}{/if}
			{#if takesParam(presetInfo, 'accent')}{@render presetColor('Accent', o, 'accent')}{/if}
			{#if takesParam(presetInfo, 'font')}
				<label style={ROW_GRID}>
					<span style="font-size:12px;color:var(--text-secondary)">Font</span>
					<select
						class="k-select"
						value={preset.params.font ?? ''}
						aria-disabled={editor.locked || undefined}
						onmousedown={swallow}
						onfocus={noteFocus}
						onchange={(e) =>
							patchSvg(e.currentTarget, (typed, t) => presetPatch(t, { font: typed === '' ? null : typed }), (t) => t.preset?.params.font ?? '')}
						style="grid-column:2 / 5"
					>
						<option value="">Default</option>
						{#each ui.availableFonts as f (f)}
							<option value={f}>{f}</option>
						{/each}
						{#if preset.params.font && !ui.availableFonts.includes(preset.params.font)}
							<option value={preset.params.font}>{preset.params.font}</option>
						{/if}
					</select>
				</label>
			{/if}
			<div style="font-size:12px;color:var(--text-muted);margin:6px 0;line-height:1.4">
				Changing the preset makes a new title with the same text, timing and placement. Convert to custom to write the SVG yourself.
			</div>
			<Btn size="sm" icon="code-xml" pending={editor.locked} onclick={() => void convertToCustom(o)}>Convert to custom</Btn>
		</InspectorSection>
	{:else}
		<InspectorSection title="SVG source" id="animated-title-source" summary={draftDirty ? 'Edited' : o.template ? 'Template' : 'Custom'} open={!o.template}>
			<textarea
				bind:this={sourceEl}
				bind:value={draft}
				spellcheck="false"
				autocomplete="off"
				aria-label="SVG source"
				rows="12"
				style="{FIELD};display:block;width:100%;height:auto;min-height:160px;resize:vertical;padding:8px 10px;font-family:var(--font-mono);font-size:11px;line-height:1.5;white-space:pre;overflow:auto"
			></textarea>
			<div style="display:flex;align-items:center;gap:7px;flex-wrap:wrap;margin-top:6px">
				<Btn size="sm" variant="primary" disabled={!draftDirty || applying || editor.busy} onclick={() => void applySource()}>Apply</Btn>
				<Btn size="sm" variant="ghost" disabled={!draftDirty || applying} onclick={revertSource}>Revert</Btn>
				{#if draftDirty}<span style="font-size:12px;color:var(--text-muted)">Not applied yet</span>{/if}
			</div>
			{#if sourceError}
				<div
					role="alert"
					data-svg-error
					style="margin-top:6px;font-size:12px;line-height:1.4;color:var(--red-400);background:color-mix(in srgb,var(--red-600) 14%,transparent);border-radius:var(--radius-sm);padding:6px 8px"
				>
					{sourceError}
				</div>
			{/if}
			{#if sourceWarnings.length}
				<ul
					data-svg-warnings
					style="margin:6px 0 0;padding:6px 8px 6px 22px;font-size:12px;line-height:1.4;color:var(--orange-400);background:var(--warning-surface);border-radius:var(--radius-sm)"
				>
					{#each sourceWarnings as w, i (i)}<li>{w}</li>{/each}
				</ul>
			{/if}
			{#if sourceRuns !== null}
				<div style="font-size:12px;color:var(--text-muted);margin-top:6px;line-height:1.4">
					The animation runs {sourceRuns.toFixed(1)} s; this title lasts {(o.end - o.start).toFixed(1)} s.
				</div>
			{/if}
			<div style="font-size:12px;color:var(--text-muted);margin-top:6px;line-height:1.4">
				SMIL animation (animate, set, animateTransform) is drawn; scripts, external images and CSS animations are not. Make the
				viewBox the frame. Times count from the start of the title.
			</div>
			{#if sourceOutlined && !o.template}
				<div data-source-outlined style="font-size:12px;color:var(--text-muted);margin-top:6px;line-height:1.4">
					Its text is drawn as outlines and shown here as text. Applying a change draws it with its fonts until you draw it as
					outlines again (Text, below).
				</div>
			{/if}
		</InspectorSection>
	{/if}

	{#if !o.template && !o.preset}<TemplateSection {o} />{/if}
	{#if !o.preset}<TextSection o={{ id: o.id, name: svgDisplayName(o), svg: o.svg, template: o.template }} />{/if}

	<div style="margin-top:18px">
		<Btn
			variant="destructive"
			data-quiet
			size="sm"
			icon="trash"
			iconSize={13}
			style="width:100%"
			pending={editor.locked}
			onclick={() => run(() => editor.removeSvgOverlay(o.id))}>Remove animated title</Btn
		>
	</div>
{/snippet}

{#snippet clipBlock(id: BlockId, clip: Clip)}
	{#if id === 'timing'}
			<InspectorSection title="Timing" summary={timingSummary(clip.timeline_start, clipDuration(clip), (s) => timeDisplay.fmt(s))} open>
			{@render readRow('Start', timeDisplay.fmt(clip.timeline_start))}
			{@render readRow('Duration', timeDisplay.fmt(clipDuration(clip)))}

			<SectionHead label="Trim source" />
			{@render timeRow('In', clip.source_in, sourceFps, (v, at) => {
				const c = clipOf(at);
				if (c) void run(() => trimChecked(c.id, v, undefined));
			})}
			{@render timeRow('Out', clip.source_out, sourceFps, (v, at) => {
				const c = clipOf(at);
				if (c) void run(() => trimChecked(c.id, undefined, v));
			})}
			</InspectorSection>
	{:else if id === 'sound-effect'}
		{#if asset?.sound_effect}
				<InspectorSection title="Sound effect" summary={shapeSummary(asset.sound_effect)} open>
				<SoundEffectSection {asset} {clip} />
				</InspectorSection>
		{/if}
	{:else if id === 'composed-music'}
		{#if asset?.music_score}
				<InspectorSection title="Composed music" summary={scoreTitle(asset.music_score)} open>
				<ComposedMusic {asset} {clip} {track} />
				</InspectorSection>
		{/if}
	{:else if id === 'volume'}
			{#if hasAudio && soundDetached}
				<InspectorSection title="Volume" summary="Sound detached" open>
					<!-- One line; what belongs where is behind More, a button (`aria-expanded`), not a tooltip a keyboard cannot reach. -->
					<p data-sound-detached-note style="font-size:12px;line-height:1.45;color:var(--text-muted);margin:2px 0 0">
						{#if soundLivesOn.length > 0}
							Its sound plays from {soundLivesOn.join(', ')}: set the level there.
						{:else}
							Its audio clip is gone, so it plays silent.
						{/if}
						<button type="button" class="more" aria-expanded={showDetachedWhy} aria-controls="detached-why" onclick={() => (showDetachedWhy = !showDetachedWhy)}
							>{showDetachedWhy ? 'Less' : 'More'}</button
						>
					</p>
					{#if showDetachedWhy}
						<p id="detached-why" style="font-size:12px;line-height:1.45;color:var(--text-muted);margin:4px 0 0">
							{#if soundLivesOn.length > 0}
								Set the level, the sound's own effects and the track fader on its audio clip. The picture's fades below apply to the picture only.
							{:else}
								Reattach audio from the clip menu to hear it again.
							{/if}
						</p>
					{/if}
				</InspectorSection>
			{:else if hasAudio}
				<InspectorSection
					title="Volume"
					summary={volumeAnimated(clip) ? `Animated · ${Math.round(gain * 100)}%` : `${Math.round(clip.volume * 100)}%`}
					open
				>
				{@render rangeRow('Level', gain, { min: 0, max: MAX_GAIN, step: 0.05, neutral: 1, ...PERCENT }, setGain, 'volume')}
				</InspectorSection>

			{/if}
	{:else if id === 'music'}
			{#if musicOffer.show && music}
				<InspectorSection title="Music" summary={musicSummary(music)}>
				<div style="margin-bottom:6px">
					<Btn
						size="sm"
						icon="film"
						pending={editor.locked} disabled={musicOffer.reason !== null}
						title={'Make this music last as long as the picture, repeating or dropping whole phrases'}
						onclick={() => ui.openFitMusic(clip.id)}>Fit to video…</Btn
					>
				</div>
				<div style="font:var(--type-caption);color:var(--text-muted)">
					{musicOffer.reason ??
						'Repeats or drops whole phrases on bar lines, keeping the intro and the ending, until the music lasts as long as the picture.'}
				</div>
				<div style="margin-top:10px"><MusicStructure assetId={clip.asset_id} {music} /></div>
				</InspectorSection>
			{/if}
	{:else if id === 'fades'}
			<InspectorSection title="Fades" summary={`${readout(clip.fade_in, SECONDS_SPEC)} in · ${readout(clip.fade_out, SECONDS_SPEC)} out`}>
			{@render rangeRow('Fade in', clip.fade_in, fadeSpec(clip), (v, at) => setFade(at, { fade_in: v }), undefined, liveFade((v) => ({ fade_in: v })))}
			{@render rangeRow('Fade out', clip.fade_out, fadeSpec(clip), (v, at) => setFade(at, { fade_out: v }), undefined, liveFade((v) => ({ fade_out: v })))}
			</InspectorSection>
	{:else if id === 'title' && titleClip}
				<!-- A title on a track: its name, then its template's controls (or, for custom artwork, a way to keep it as a
				     template). Its timing, fades, transition and transform are the clip's own sections. -->
				<InspectorSection title="Title" summary={titleClip.template ? 'Template' : 'Custom SVG'} open>
					<div style="display:flex;align-items:center;gap:8px">
						<span style="font-size:12px;color:var(--text-secondary);width:44px">Name</span>
						<input
							type="text"
							value={titleClip.name}
							aria-label="Title name"
							readonly={editor.locked}
							onfocus={noteFocus}
							oninput={noteTyped}
							oncompositionend={noteTyped}
							onchange={(e) => renameTitle(endEdit(e.currentTarget))}
							style="flex:1;min-width:0;box-sizing:border-box;height:var(--control-sm);background:var(--surface-inset);border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-sm);color:var(--text-primary);font-size:var(--text-sm);padding:0 8px"
						/>
					</div>
					<div style="font-size:12px;line-height:1.4;color:var(--text-muted);margin-top:6px">
						A title on a track takes transitions and fades, and holds its last frame when you extend it.
					</div>
				</InspectorSection>
				<TemplateSection o={{ id: clip.id, svg: titleClip.svg, template: titleClip.template }} />
				<TextSection o={{ id: clip.id, name: titleName(titleClip), svg: titleClip.svg, template: titleClip.template }} />
	{:else if id === 'speed'}
			<InspectorSection title="Speed" summary={`${ramped ? rampSummary(clip) : `${Math.abs(speed).toFixed(2)}×`}${speed < 0 ? ' · reverse' : ''}`}>
			{@render rangeRow('Rate', Math.abs(speed), { min: 0.25, max: 4, step: 0.25, neutral: 1, ...TIMES }, (v, at) => {
				const c = clipOf(at);
				if (c) return run(() => editor.setSpeed(c.id, (c.speed ?? 1) < 0 ? -v : v));
			}, undefined, undefined, !!lockedWhy || ramped)}
			<CheckRow checked={speed < 0} pending={editor.locked} disabled={!!lockedWhy || ramped} onchange={() => run(() => editor.setSpeed(clip.id, -speed))}>
				Reverse
			</CheckRow>
			{#if ramped}
				<div data-ramp-note style="font-size:12px;line-height:1.4;color:var(--text-muted);margin-top:6px">
					A ramp sets the speed, so Rate and Reverse are off. Clear the ramp below to set a constant rate.
				</div>
			{/if}
			{#if lockedWhy}
				<div data-locked-note style="font-size:12px;line-height:1.4;color:var(--text-muted);margin-top:6px">{lockedWhy} — unlock it to change the speed.</div>
			{/if}
			<SpeedRamp {clip} {lockedWhy} />
			</InspectorSection>
	{:else if id === '360-reframe'}
				<InspectorSection title="360 reframe" summary={reframe ? (reframeKeys.length ? `Animated · ${count(reframeKeys.length, 'key')}` : 'On') : 'Off'}>
				{#if reframe}
					{@render rangeRow('Yaw', cam.yaw, { min: -180, max: 180, step: 1, neutral: DEFAULT_REFRAME.yaw, ...DEGREES }, (v, at) =>
						setCam({ yaw: v }, at), undefined, undefined, undefined, reframeKeys.length > 0)}
					{@render rangeRow('Pitch', cam.pitch, { min: -90, max: 90, step: 1, neutral: DEFAULT_REFRAME.pitch, ...DEGREES }, (v, at) =>
						setCam({ pitch: v }, at), undefined, undefined, undefined, reframeKeys.length > 0)}
					{@render rangeRow('Roll', cam.roll, { min: -180, max: 180, step: 1, neutral: DEFAULT_REFRAME.roll, ...DEGREES }, (v, at) =>
						setCam({ roll: v }, at), undefined, undefined, undefined, reframeKeys.length > 0)}
					{@render rangeRow('FOV', cam.fov, { min: 20, max: 180, step: 1, neutral: DEFAULT_REFRAME.fov, ...DEGREES }, (v, at) =>
						setCam({ fov: v }, at), undefined, undefined, undefined, reframeKeys.length > 0)}
					{#if reframe.input === 'dual_fisheye'}
						{@render rangeRow('Lens FOV', cam.lens_fov, { min: 170, max: 220, step: 1, neutral: DEFAULT_REFRAME.lens_fov, ...DEGREES }, (v, at) => {
							const c = clipOf(at);
							if (c) return run(() => editor.setReframe(c.id, { lens_fov: v }));
						})}
						<p style="font-size:12px;color:var(--text-muted);margin:4px 0 0;line-height:1.4">
							Approximate stitch — the seam is a hard blend, not Insta360's optical-flow
							one. Tune Lens FOV to move it, or use a Studio equirect export for a clean
							join.
						</p>
					{/if}
					<div style="display:flex;flex-wrap:wrap;gap:6px;padding:6px 0 0">
						<Btn
							size="sm"
							icon="diamond"
							iconSize={12}
							pending={editor.locked || !onClip}
							title={onClip ? undefined : OFF_CLIP}
							onclick={() =>
								run(() =>
									editor.addReframeKeyframe(
										clip.id,
										keyTime(clip, ui.time)
									)
								)}>Camera key</Btn
						>
						{#if reframeKeys.length}
							<Btn
								size="sm"
								pending={editor.locked}
								onclick={() => run(() => editor.setReframeKeyframes(clip.id, []))}
								>Clear {reframeKeys.length} key{reframeKeys.length === 1 ? '' : 's'}</Btn
							>
						{/if}
						<Btn size="sm" pending={editor.locked} onclick={() => run(() => editor.clearReframe(clip.id))}>Stop reframing</Btn>
					</div>
				{:else if sourceProjection}
					<p style="font-size:12px;color:var(--text-muted);margin:0 0 6px;line-height:1.4">
						360 source ({sourceProjection === 'dual_fisheye' ? 'dual fisheye' : sourceProjection}),
						shown raw.
					</p>
					<Btn
						size="sm"
						pending={editor.locked}
						onclick={() => run(() => editor.setReframe(clip.id, { input: sourceProjection! }))}
						>Reframe to flat</Btn
					>
				{/if}
				</InspectorSection>
	{:else if id === 'transform'}
				<InspectorSection title="Transform" summary={transformSummary(clip, tf)}>
				<!-- A line above the rows, for every picture: a stretch says so and offers to take it all off (both axes and their keys), a
				     picture without one says how to stretch it; how it is drawn and changed in the Preview is behind More, a button
				     (`aria-expanded`), not a tooltip a keyboard cannot reach. -->
				<div data-stretch-note={stretch ? '' : undefined} data-stretch-hint={stretch ? undefined : ''} style="display:flex;align-items:flex-start;gap:8px;margin:0 0 6px">
					<p style="flex:1;min-width:0;font-size:12px;line-height:1.45;color:var(--text-muted);margin:2px 0 0">
						{stretch ?? (stretchHere ? 'Stretch it with Scale X and Scale Y.' : `${settings.modLabel('primary')}-drag an edge in the Preview to stretch it.`)}
						<button type="button" class="more" aria-expanded={showStretchWhy} aria-controls="stretch-why" onclick={() => (showStretchWhy = !showStretchWhy)}
							>{showStretchWhy ? 'Less' : 'More'}</button
						>
					</p>
					{#if stretch}
						<Btn size="sm" pending={editor.locked} onclick={() => run(() => editor.resetStretch(clip.id))}>Reset stretch</Btn
						>
					{/if}
				</div>
				{#if showStretchWhy}
					<p id="stretch-why" style="font-size:12px;line-height:1.45;color:var(--text-muted);margin:0 0 6px">
						Scale X and Scale Y scale the picture's width and height apart, on top of Scale.
						{#if stretch}Reset stretch puts both back to 1 and takes out their keys.{/if}
						In the Preview, {settings.modLabel('primary')}-drag an edge of the picture's box to stretch it along that edge's own axis (an edge
						that cannot crop stretches without it); a corner, the box and the knob never change the stretch.
						{#if stretch}Only a stretch that changes over the clip, on a picture of odd height, gets no box; set that one's position,
							scale, rotation and opacity here.{/if}
						{#if stretchHere}Under a Fill &amp; crop frame that cuts this picture the Preview has no edge to stretch it by until it has a
							stretch: set the first one here.{/if}
					</p>
				{/if}
				{@render rangeRow('Scale', tf.scale, { min: 0.1, max: 2, step: 0.05, neutral: DEFAULT_TRANSFORM.scale, ...PERCENT }, (v, at) =>
					setTf({ scale: v }, at), 'scale', liveTf((v) => ({ scale: v })))}
				{@render rangeRow('Scale X', tf.scale_x ?? 1, STRETCH_ROW, (v, at) => setStretch('scale_x', v, at), 'scale_x', liveTf((v) => ({ scale_x: v })))}
				{@render rangeRow('Scale Y', tf.scale_y ?? 1, STRETCH_ROW, (v, at) => setStretch('scale_y', v, at), 'scale_y', liveTf((v) => ({ scale_y: v })))}
				{@render rangeRow('Position X', tf.pos_x, { min: -0.5, max: 0.5, step: 0.01, neutral: DEFAULT_TRANSFORM.pos_x }, (v, at) =>
					setTf({ pos_x: v }, at), 'pos_x', liveTf((v) => ({ pos_x: v })))}
				{@render rangeRow('Position Y', tf.pos_y, { min: -0.5, max: 0.5, step: 0.01, neutral: DEFAULT_TRANSFORM.pos_y }, (v, at) =>
					setTf({ pos_y: v }, at), 'pos_y', liveTf((v) => ({ pos_y: v })))}
				{@render rangeRow('Rotation', tf.rotation, { min: -180, max: 180, step: 1, neutral: DEFAULT_TRANSFORM.rotation, ...DEGREES }, (v, at) =>
					setTf({ rotation: v }, at), 'rotation', liveTf((v) => ({ rotation: v })))}
				{@render rangeRow('Opacity', tf.opacity, { min: 0, max: 1, step: 0.05, neutral: DEFAULT_TRANSFORM.opacity, ...PERCENT }, (v, at) =>
					setTf({ opacity: v }, at), 'opacity', liveTf((v) => ({ opacity: v })))}
				<label style={ROW_GRID}>
					<span style="font-size:12px;color:var(--text-secondary);white-space:nowrap">Blend</span>
					<select
						class="k-select"
						value={blendModeOf(clip)}
						{@attach fromAction(tip, () => BLEND_MODES.find((m) => m.id === blendModeOf(clip))?.hint)}
						aria-label="Blend mode"
						aria-disabled={editor.locked || undefined}
						onmousedown={swallow}
						onchange={(e) => {
							if (editor.locked) return;
							const mode = e.currentTarget.value as BlendMode;
							if (mode !== blendModeOf(clip)) void run(() => editor.setBlendMode(clip.id, mode));
						}}
						style="grid-column:2 / 5"
					>
						{#each BLEND_MODES as m (m.id)}
							<option value={m.id}>{m.label}</option>
						{/each}
					</select>
				</label>
				</InspectorSection>
	{:else if id === 'behaviours'}
				<BehaviorsSection {clip} />
	{:else if id === 'framing'}
				<InspectorSection title="Framing" summary={[hasCrop && 'Cropped', cropAnimated(clip) && 'Crop motion'].filter(Boolean).join(' · ') || 'Full frame'}>
				<div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center;margin-bottom:6px">
					<Btn
						size="sm"
						icon="crop"
						iconSize={12}
						pending={editor.locked} disabled={!reframable}
						title={"Sample where this shot's content is and crop to the project frame around it"}
						onclick={() =>
							runUndoable('Framed for the project frame', () => editor.smartCrop(clip.id))}
						>Smart crop</Btn
					>
					<Btn
						size="sm"
						pending={editor.locked} disabled={!hasCrop}
						title={'Clear the crop'}
						onclick={() =>
							run(() =>
								editor.setTransform(clip.id, {
									crop_left: 0,
									crop_right: 0,
									crop_top: 0,
									crop_bottom: 0
								})
							)}>Reset crop</Btn
					>
				</div>
				{#if !reframable}
					<div style="font:var(--type-caption);color:var(--text-muted);margin:-2px 0 6px">
						{clip.reframe
							? 'A 360 clip is framed by its virtual camera, above.'
							: framedStretched
								? 'Stretched as it is, this shot already lands on the project frame.'
								: 'This shot already matches the project frame.'}
					</div>
				{/if}
				{@render rangeRow('Left', tf.crop_left, { min: 0, max: 0.9, step: 0.01, neutral: DEFAULT_TRANSFORM.crop_left }, (v, at) => setTf({ crop_left: v }, at), undefined, liveTf((v) => ({ crop_left: v })))}
				{@render rangeRow('Right', tf.crop_right, { min: 0, max: 0.9, step: 0.01, neutral: DEFAULT_TRANSFORM.crop_right }, (v, at) => setTf({ crop_right: v }, at), undefined, liveTf((v) => ({ crop_right: v })))}
				{@render rangeRow('Top', tf.crop_top, { min: 0, max: 0.9, step: 0.01, neutral: DEFAULT_TRANSFORM.crop_top }, (v, at) => setTf({ crop_top: v }, at), undefined, liveTf((v) => ({ crop_top: v })))}
				{@render rangeRow('Bottom', tf.crop_bottom, { min: 0, max: 0.9, step: 0.01, neutral: DEFAULT_TRANSFORM.crop_bottom }, (v, at) => setTf({ crop_bottom: v }, at), undefined, liveTf((v) => ({ crop_bottom: v })))}
				<SectionHead label="Crop motion">
					<Btn
						size="sm"
						pending={editor.locked}
						disabled={!CROP_PROPERTIES.some((p) => isKeyed(clip, p))}
						title={'Take out every Crop motion key (the crop above stays)'}
						onclick={() =>
							run(() => editor.setPropertyTracks(clip.id, CROP_PROPERTIES.filter((p) => isKeyed(clip, p)).map((prop) => ({ prop, keys: [] }))))}
						>Clear keys</Btn
					>
				</SectionHead>
				<div style="font:var(--type-caption);color:var(--text-muted);margin:0 0 4px">
					A push-in or a pan inside the picture (and inside the crop above). It is always keyed: a change keys it at the playhead.
				</div>
				{@render rangeRow('Zoom', propertyAt(clip, 'crop_zoom', localTime), { min: 1, max: MAX_CROP_ZOOM, step: 0.05, neutral: 1, ...TIMES }, (v, at) => setCropNumber('crop_zoom', v, at), 'crop_zoom')}
				{@render rangeRow('Pan X', propertyAt(clip, 'crop_x', localTime), { min: -1, max: 1, step: 0.01, neutral: 0, bipolar: true }, (v, at) => setCropNumber('crop_x', v, at), 'crop_x')}
				{@render rangeRow('Pan Y', propertyAt(clip, 'crop_y', localTime), { min: -1, max: 1, step: 0.01, neutral: 0, bipolar: true }, (v, at) => setCropNumber('crop_y', v, at), 'crop_y')}
				</InspectorSection>
	{:else if id === 'color'}
				<InspectorSection title="Color" summary={colorSummary(clip, col)}>
				<SectionHead label="Look" data-look-actions>
					<Btn size="sm" icon="palette" title={settings.tip('Copy look', 'edit.copyLook', 'This clip’s color, grade and video effects, to paste onto other clips')} onclick={() => copyLook(clip.id)}
						>Copy look</Btn
					>
					<Btn
						size="sm"
						icon="clipboard"
						disabled={lookPaste.disabled}
						pending={editor.locked}
						title={lookPaste.reason ?? settings.tip(lookPaste.label, 'edit.pasteLook', 'The copied color, grade and video effects, as one change')}
						onclick={() => void pasteLook()}>{lookPaste.label}</Btn
					>
				</SectionHead>
				{@render rangeRow('Brightness', col.brightness, { min: -1, max: 1, step: 0.05, neutral: DEFAULT_COLOR.brightness }, (v, at) => setCol({ brightness: v }, at), 'brightness', liveCol((v) => ({ brightness: v })))}
				{@render rangeRow('Contrast', col.contrast, { min: 0, max: 4, step: 0.05, neutral: DEFAULT_COLOR.contrast }, (v, at) => setCol({ contrast: v }, at), 'contrast', liveCol((v) => ({ contrast: v })))}
				{@render rangeRow('Saturation', col.saturation, { min: 0, max: 3, step: 0.05, neutral: DEFAULT_COLOR.saturation }, (v, at) => setCol({ saturation: v }, at), 'saturation', liveCol((v) => ({ saturation: v })))}
				{@render rangeRow('Warmth', col.temperature ?? 0, { min: -1, max: 1, step: 0.05, neutral: DEFAULT_COLOR.temperature ?? 0 }, (v, at) => setCol({ temperature: v }, at), 'temperature', liveCol((v) => ({ temperature: v })))}
				{@render rangeRow('Gamma', col.gamma, { min: 0.1, max: 3, step: 0.05, neutral: DEFAULT_COLOR.gamma }, (v, at) => setCol({ gamma: v }, at), 'gamma', liveCol((v) => ({ gamma: v })))}
				<div style="display:flex;justify-content:flex-end;margin-top:4px">
					<Btn size="sm" pending={editor.locked} title={'Back to the ungraded picture'} onclick={() => setCol(DEFAULT_COLOR)}>Reset color</Btn>
				</div>
				</InspectorSection>
	{:else if id === 'grade'}
				<GradeSections {clip} />
	{:else if id === 'stabilize'}
				<StabilizeSection {clip} {track} {asset} />
	{:else if id === 'mask'}
			<InspectorSection title="Mask" summary={mask ? (mask.shape === 'rect' ? 'Rectangle' : 'Ellipse') : 'None'}>
			<div style="display:flex;gap:5px;flex-wrap:wrap;align-items:center;margin-bottom:6px">
				<Chip
					pressed={!mask}
					pending={editor.locked}
					title={'No mask — the whole frame'}
					onclick={() => run(() => editor.setMask(clip.id, null))}>None</Chip
				>
				<Chip
					pressed={mask?.shape === 'rect'}
					pending={editor.locked}
					title={'Cut this clip to a rectangle'}
					onclick={() => patchMask({ shape: 'rect' })}>Rectangle</Chip
				>
				<Chip
					pressed={mask?.shape === 'ellipse'}
					pending={editor.locked}
					title={'Cut this clip to an ellipse'}
					onclick={() => patchMask({ shape: 'ellipse' })}>Ellipse</Chip
				>
			</div>
			{#if mask && maskNow}
				{@render rangeRow('Center X', maskNow.x, { min: 0, max: 1, step: 0.01, neutral: DEFAULT_MASK.x, bipolar: true }, (v, at) => setMaskNumber('mask_x', { x: v }, v, at), 'mask_x', liveMask((v) => ({ x: v })))}
				{@render rangeRow('Center Y', maskNow.y, { min: 0, max: 1, step: 0.01, neutral: DEFAULT_MASK.y, bipolar: true }, (v, at) => setMaskNumber('mask_y', { y: v }, v, at), 'mask_y', liveMask((v) => ({ y: v })))}
				{@render rangeRow('Width', maskNow.width, { min: 0.02, max: 1.5, step: 0.01, neutral: DEFAULT_MASK.width }, (v, at) =>
					setMaskNumber('mask_width', { width: v }, v, at), 'mask_width', liveMask((v) => ({ width: v })))}
				{@render rangeRow('Height', maskNow.height, { min: 0.02, max: 1.5, step: 0.01, neutral: DEFAULT_MASK.height }, (v, at) =>
					setMaskNumber('mask_height', { height: v }, v, at), 'mask_height', liveMask((v) => ({ height: v })))}
				{@render rangeRow('Feather', maskNow.feather, { min: 0, max: 1, step: 0.01, neutral: DEFAULT_MASK.feather }, (v, at) =>
					setMaskNumber('mask_feather', { feather: v }, v, at), 'mask_feather', liveMask((v) => ({ feather: v })))}
				<CheckRow checked={!!mask.inverted} pending={editor.locked} onchange={(e) => patchMask({ inverted: e.currentTarget.checked })}>
					Invert
				</CheckRow>
				<div style="font:var(--type-caption);color:var(--text-muted);margin:2px 0 6px">
					Outside the shape this clip is transparent, so a lower track shows through. To blur a
					face: duplicate the shot onto the track above, blur the copy, mask the copy.
				</div>
			{/if}
			</InspectorSection>
	{:else if id === 'transition'}
			<InspectorSection title="Transition" summary={transition ? `${transition.kind.replaceAll('_', ' ')} · ${readout(transition.duration, SECONDS_SPEC)}` : 'None'}>
			<label style={ROW_GRID}>
				<span style="font-size:12px;color:var(--text-secondary);white-space:nowrap">Into clip</span>
				<select
					class="k-select"
					value={transition?.kind ?? ''}
					aria-disabled={editor.locked || undefined}
					onmousedown={swallow}
						onchange={(e) => {
						if (editor.locked) return;
						const k = e.currentTarget.value as '' | TransitionKind;
						if (!k) void run(() => editor.setTransition(clip.id, null));
						else void run(() => editor.setTransition(clip.id, { kind: k, duration: transition?.duration ?? DEFAULT_TRANSITION_SECONDS }));
					}}
					style="grid-column:2 / 5"
				>
					<option value="">None</option>
					{#each TRANSITION_GROUPS as g (g.label)}
						<optgroup label="{g.label} — {g.hint}">
							{#each g.options as o (o.id)}
								<option value={o.id}>{o.label}</option>
							{/each}
						</optgroup>
					{/each}
				</select>
			</label>
			{#if transition}
				{@render rangeRow('Duration', transition.duration, transitionSpec(clip), (v, at) => {
					const c = clipOf(at);
					const was = c?.transition_in;
					if (c && was) return run(() => editor.setTransition(c.id, { kind: was.kind, duration: Math.max(MIN_TRANSITION, v) }));
				})}
			{/if}
			</InspectorSection>
	{:else if id === 'audio-effects'}
					{@render fxBlock('Audio effects', audioFx, AUDIO_FX, addAudioFx, setAudioFxParam, removeAudioFx)}
	{:else if id === 'video-effects'}
					{@render fxBlock('Video effects', effects, VIDEO_FX, addVideoFx, setVideoFxParam, removeVideoFx)}
	{:else if id === 'animation'}
					<InspectorSection title="Animation" summary={count(keyRows.length, 'keyframe')}>
					{const offer = $derived(keyframeOffer(editor.timeline, editor.keyframeSource, clip.id))}
					<div style="display:flex;gap:7px;margin-bottom:6px">
						<Btn
							size="sm"
							icon="copy"
							iconSize={12}
							style="flex:1"
							pending={editor.locked || offer.copy.disabled}
							title={offer.copy.reason ?? 'Remember this clip’s animation, to paste onto another clip'}
							onclick={() => {
								if (!offer.copy.disabled) copyKeyframesOf(clip.id);
							}}>Copy keyframes</Btn
						>
						<Btn
							size="sm"
							icon="clipboard"
							iconSize={12}
							style="flex:1"
							pending={editor.locked || offer.paste.disabled}
							title={offer.paste.reason ?? 'Give this clip the copied clip’s animation (replaces the numbers it keys)'}
							onclick={() => {
								if (!offer.paste.disabled) void pasteKeyframesOnto(clip.id);
							}}>Paste keyframes</Btn
						>
					</div>
					<div style="display:flex;gap:7px;margin-bottom:4px">
						<Btn
							size="sm"
							icon="diamond"
							iconSize={12}
							style="flex:1"
							pending={editor.locked || !onClip}
							title={onClip ? 'Key the pose at the playhead: scale, position, rotation and opacity together' : OFF_CLIP}
							onclick={addKeyframeHere}>Keyframe at playhead</Btn
						>
						{#if keyRows.length}
							<Btn
								size="sm"
								pending={editor.locked}
								onclick={() => run(() => editor.clearKeyframes(clip.id))}>Clear keyframes</Btn
							>
						{/if}
					</div>
					{#if keyRows.length}
						{#each keyRows as k, i (k.time)}
							<div
								style="display:flex;align-items:center;flex-wrap:wrap;gap:4px 8px;padding:2px 0;font-family:var(--font-mono);font-size:12px;color:var(--text-secondary)"
							>
								<span style="color:var(--text-muted);width:84px;flex:none">{timeDisplay.fmt(k.time)}</span>
								<span style="flex:1 1 96px;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
									>{Math.round(k.scale * 100)}% · ({k.pos_x.toFixed(2)},{k.pos_y.toFixed(2)}) · {Math.round(
										k.rotation
									)}° · {Math.round(k.opacity * 100)}%{k.stretch ? ` · stretch ${stretchWords(k.stretch)}` : ''}</span
								>
								{#if i < keyRows.length - 1}
									{const current = $derived(easingId(k.easing))}
									<select
										class="k-select"
										value={current}
										aria-disabled={editor.locked || undefined}
										onmousedown={swallow}
																{@attach fromAction(tip, () => 'How the clip moves from this keyframe to the next')}
										aria-label={`Easing after the keyframe at ${timeDisplay.fmt(k.time)}`}
										onchange={(e) => setEasing(e.currentTarget, k, current)}
										style="flex:1 1 104px;min-width:0;max-width:140px"
									>
										{#each EASING_CHOICES as e (e.id)}
											<option value={e.id}>{e.label}</option>
										{/each}
										{#if current === 'custom'}
											<option value="custom" disabled>Custom</option>
										{/if}
									</select>
								{/if}
								<IconBtn
									size={28}
									data-tone="quiet"
									title={`Remove the keyframe at ${timeDisplay.fmt(k.time)}`}
									pending={editor.locked}
									onclick={() => removeKeyRow(k)}><Icon n="x" s={14} /></IconBtn
								>
							</div>
						{/each}
						<div style="font-size:12px;color:var(--text-muted);margin-top:4px;line-height:1.4">
							Move the playhead and adjust Transform above to keyframe scale / position / rotation / opacity over time.
						</div>
					{/if}
					</InspectorSection>
	{:else if id === 'advanced'}
						<!-- Kerf detects 360 footage from its tags, so a flat clip has nothing to say about it. The
						     override for footage it missed (a remux that lost the tag) is here, out of the way. -->
						<InspectorSection title="Advanced" summary="Not 360">
						<p style="font-size:12px;color:var(--text-muted);margin:0 0 6px;line-height:1.4">
							Kerf did not detect this as 360 footage. If it really is spherical, pick how the source is
							packed — the whole asset is marked, so every clip cut from it reframes.
						</p>
						<label style={ROW_GRID}>
							<span style="font-size:12px;color:var(--text-secondary);white-space:nowrap">Source is</span>
							<select
								class="k-select"
								value={manualProjection}
								aria-disabled={editor.locked || undefined}
								onmousedown={swallow}
						onchange={(e) => {
							if (editor.locked) e.currentTarget.value = manualProjection;
							else manualProjection = e.currentTarget.value as Projection;
						}}
								style="grid-column:2 / 5"
							>
								<option value="equirect">Equirectangular</option>
								<option value="dual_fisheye">Dual fisheye</option>
								<option value="fisheye">Fisheye</option>
							</select>
						</label>
						<div style="margin-top:6px">
							<Btn
								size="sm"
								icon="globe"
								pending={editor.locked}
								onclick={() =>
									run(async () => {
										await editor.setAssetProjection(clip.asset_id, manualProjection);
										await editor.setReframe(clip.id, { input: manualProjection });
									})}>This is 360 footage</Btn
							>
						</div>
						</InspectorSection>
	{/if}
{/snippet}

<div
	role="presentation"
	oncontextmenu={onInspectorContextMenu}
	style="flex:1;min-height:0;background:var(--surface-panel);display:flex;flex-direction:column;overflow:hidden"
>

	<!-- While the agent's proposal is previewed the cut on screen is not the project's, so what is selected here is
	     the proposal's clip and nothing in this panel may edit it: it is `inert` (not reachable by pointer or key),
	     and says why. -->
	<div
		bind:this={scroller}
		onscroll={() => scroller && inspectorMemory.setScroll(workspace.shown, subject, scroller.scrollTop)}
		inert={editor.previewingStaged}
		style="flex:1;overflow-y:auto;padding:var(--panel-pad)"
	>
		<!-- A wide Inspector (a window of its own, a workspace that gives it room) keeps its form at a readable width
		     instead of drawing a label at one edge and its value at the other. -->
		<div style="max-width:{FORM_MAX}px;margin:0 auto;container:insp / inline-size">
		{#if editor.previewingStaged && (overlay || svgTitle || clip)}
			<div
				data-preview-readonly
				style="margin-bottom:10px;padding:6px 9px;border-radius:var(--radius-sm);border:var(--line-width) solid var(--agent-border);background:var(--agent-surface);font-size:11px;line-height:1.4;color:var(--agent-300)"
			>
				Previewing the agent's proposal — this is its clip, so the Inspector is read-only. Exit the preview to edit.
			</div>
		{/if}
		{#if overlay}
			{@render overlayEditor(overlay)}
		{:else if svgTitle}
			{@render svgEditor(svgTitle)}
		{:else if clip}
			{#if selectionUnits(editor.timeline, editor.selectedClipIds) > 1}
				<!-- Several clips are selected but an edit here acts on one. Say which, rather than let a fader look like
				     it moves them all. A picture and its linked sound are one selection: that is what a click on either
				     gives. One line; how to move or remove them all is behind More, a button, so a keyboard and a screen
				     reader reach it as the pointer does. -->
				<div class="notice" data-selection-notice>
					<div style="display:flex;align-items:center;gap:8px;min-width:0">
						<span style="flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">
							<strong style="color:var(--kerf-300);font-weight:600">{editor.selectedClips.length} clips selected</strong>
							· settings edit {asset?.name ?? 'the highlighted clip'} only
						</span>
						<button type="button" class="more" aria-expanded={showSelectionWhy} aria-controls="selection-why" onclick={() => (showSelectionWhy = !showSelectionWhy)}
							>{showSelectionWhy ? 'Less' : 'More'}</button
						>
					</div>
					{#if showSelectionWhy}
						<div id="selection-why" style="margin-top:4px">
							Drag any selected clip to move them all{settings.shortcut('edit.delete') ? `; ${settings.shortcut('edit.delete')} removes them all` : ''}.
						</div>
					{/if}
				</div>
			{/if}
			<div data-inspector-subject class="subject">
				<!-- The name has a width of its own it is never squeezed below; the facts (track, link, analysis) are one group that
				     wraps under it when the panel is too narrow for both. -->
				<div class="who">
					<div
						style="width:26px;height:22px;border-radius:var(--radius-sm);flex:none;background:{picture
							? VIDEO_THUMB_BG
							: 'var(--track-audio)'};display:grid;place-items:center;color:color-mix(in srgb,var(--text-on-video) 80%,transparent)"
					>
						<Icon n={titleClip ? 'layout-template' : picture ? 'video' : 'audio-waveform'} s={13} />
					</div>
					<div class="name" {@attach fromAction(tip, () => titleClip ? titleName(titleClip) : (asset?.name ?? 'clip'))}>
						{titleClip ? titleName(titleClip) : (asset?.name ?? 'clip')}
					</div>
				</div>
				<div class="facts">
					<span class="fact" {@attach fromAction(tip, () => `Track ${track?.name ?? (picture ? 'video' : 'audio')}`)}>
						<Badge tone="neutral" style="min-width:0;max-width:100%"
							><span class="ell">{track?.name ?? (picture ? 'video' : 'audio')}</span></Badge
						>
					</span>
					{#if linkedTo.length > 0}
						<span class="fact" {@attach fromAction(tip, () => linkInfo?.title)}>
							<Badge tone="neutral" style="min-width:0;max-width:100%"
								><Icon n="link" s={10} /><span class="sr-only">Linked to&nbsp;</span><span class="ell">{linkedTo.join(', ')}</span></Badge
							>
						</span>
					{/if}
					{#if asset && proxyFailed}<MediaChips assetId={asset.id} analysis={false} />{/if}
					{#if asset && meter && pill}
						<button
							type="button"
							class="analysis-pill"
							data-testid="analysis-pill"
							data-state={meter.tone}
							{@attach fromAction(tip, () => ({ text: meter.title, detail: 'Opens the Analyze menu.' }))}
							aria-label="Analysis, {meter.text}. Open the Analyze menu."
							onclick={(e: MouseEvent) => {
								const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
								contextMenu.show(new MouseEvent('contextmenu', { clientX: r.left, clientY: r.bottom + 2 }), analyzeMenuItems(asset));
							}}
						>
							<Badge tone={pill.tone}>
								{#if meter.tone === 'running'}<span class="kerf-spin" style="width:7px;height:7px;border:1.5px solid currentColor;border-top-color:transparent;border-radius:50%"></span>{:else}<Icon n="scan-line" s={10} />{/if}
								{pill.text}
								<Icon n="chevron-down" s={10} />
							</Badge>
						</button>
					{:else if asset}
						<Btn
							size="sm"
							variant="secondary"
							icon="scan-line"
							onclick={(e: MouseEvent) => {
								const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
								contextMenu.show(new MouseEvent('contextmenu', { clientX: r.left, clientY: r.bottom + 2 }), analyzeMenuItems(asset));
							}}>Analyze</Btn
						>
					{/if}
				</div>
			</div>
			{#if asset && ui.analyzing && ui.analyzingId === asset.id}
				<div style="margin-top:6px"><AnalysisRun /></div>
			{/if}

				{#each blocks as id (id)}
					{@render clipBlock(id, clip)}
				{/each}

				<div style="margin-top:18px;display:grid;grid-template-columns:1fr 1fr;gap:6px">
				<Btn
					variant="destructive"
					data-quiet
					size="sm"
					icon="trash"
					iconSize={13}
					pending={editor.locked}
					disabled={!!lockedWhy}
					title={lockedWhy}
					onclick={() => runUndoable('Clip removed', () => editor.remove(clip.id))}>Remove clip</Btn
				>
				<Btn
					size="sm"
					pending={editor.locked}
					disabled={!!lockedWhy}
					title={lockedWhy ?? 'Remove the clip and close the gap it leaves'}
					onclick={() => runUndoable('Clip ripple-deleted', () => editor.rippleDelete(clip.id))}
					>Ripple delete</Btn
				>
			</div>
		{:else if ui.selectedTemplate}
			<TemplateInspector info={ui.selectedTemplate} />
		{:else if editor.selectedAsset}
			<!-- Nothing on the timeline is selected, but the library has an asset: its facts are here, not in the
			     bin's right-click menu. -->
			<AssetInspector asset={editor.selectedAsset} />
		{:else}
			<EmptyState
				icon="sliders-horizontal"
				pad={40}
				title="Select a clip, a title or a file to inspect it"
				hint="Titles are added from the library’s Titles tab or the timeline’s titles lane."
			/>
		{/if}
		</div>
	</div>
</div>

<style>
	/* The colour swatch of a title or a template control: the picker's own box at a field's height, in the panel's edge
	   and radius (global, because the sections that draw one are components of their own). A colour the swatch cannot
	   draw (none at all, a name that is not in its list) shows a checker instead of the black the picker would start
	   from. */
	:global(.k-swatch) {
		box-sizing: border-box;
		flex: none;
		width: 36px;
		height: var(--control-sm);
		padding: 2px;
		background: var(--surface-inset);
		border: var(--line-width) solid var(--border-strong);
		border-radius: var(--radius-sm);
		cursor: pointer;
	}
	:global(.k-swatch)::-webkit-color-swatch-wrapper {
		padding: 0;
	}
	:global(.k-swatch)::-webkit-color-swatch {
		border: 0;
		border-radius: calc(var(--radius-sm) - 1px);
	}
	:global(.k-swatch)::-moz-color-swatch {
		border: 0;
		border-radius: calc(var(--radius-sm) - 1px);
	}
	:global(.k-swatch[data-empty]) {
		background: repeating-conic-gradient(var(--border-strong) 0 25%, var(--surface-inset) 0 50%) 0 0 / 8px 8px;
	}
	:global(.k-swatch[data-empty])::-webkit-color-swatch {
		opacity: 0;
	}
	:global(.k-swatch[data-empty])::-moz-color-swatch {
		opacity: 0;
	}
	:global(.k-swatch:focus-visible) {
		outline: var(--focus-outline);
		outline-offset: 1px;
	}
	/* A colour row: the label, the swatch and the hex, the opacity in the number column, and the x that takes a box away. In a
	   narrow Inspector the opacity drops under the hex, so `#ffffff` is always whole (the hex keeps 72 px). */
	.color-row {
		display: grid;
		grid-template-columns: 72px minmax(0, 1fr) 60px 24px;
		align-items: center;
		column-gap: 8px;
		row-gap: 4px;
		padding: 3px 0;
	}
	.color-row .pick {
		display: flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
	}
	@container insp (max-width: 295px) {
		.color-row {
			grid-template-columns: 72px minmax(0, 1fr) 24px;
		}
		.color-row .opacity {
			grid-column: 2;
			grid-row: 2;
			width: 72px !important;
		}
		.color-row .clear {
			grid-column: 3;
			grid-row: 1;
		}
	}
	/* A note's "More": a button that reads as the text it is. */
	.more {
		flex: none;
		margin-left: 4px;
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		color: var(--text-secondary);
		text-decoration: underline;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	.more:hover {
		color: var(--text-primary);
	}
	.more:focus-visible {
		outline: var(--focus-outline);
		outline-offset: 1px;
	}
	.notice {
		margin-bottom: 8px;
		padding: 5px 9px;
		border-radius: var(--radius-sm);
		border: var(--line-width) solid var(--border-strong);
		background: var(--surface-inset);
		font-size: var(--text-sm);
		line-height: 1.3;
		color: var(--text-secondary);
	}
	/* The subject line: the name (never under 120 px: it is what says which clip this is) and, beside it when there is room
	   and under it when there is not, the track, the link and the analysis. */
	.subject {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 6px;
		min-width: 0;
		min-height: 28px;
	}
	.who {
		display: flex;
		align-items: center;
		gap: 6px;
		flex: 1 1 120px;
		min-width: 120px;
	}
	.name {
		flex: 1 1 0;
		min-width: 0;
		font-size: 13px;
		font-weight: 500;
		color: var(--text-primary);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.facts {
		display: flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
		max-width: 100%;
		margin-left: auto;
	}
	.fact {
		display: flex;
		min-width: 0;
		flex: 0 1 auto;
	}
	.ell {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	/* The analysis pill is a button with nothing of a button's own, so it reads as the badge it is. */
	.analysis-pill {
		display: inline-flex;
		flex: none;
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		border-radius: var(--radius-sm);
		cursor: pointer;
	}
	.analysis-pill:hover {
		filter: brightness(1.15);
	}
	.analysis-pill:focus-visible {
		outline: var(--focus-outline);
		outline-offset: 1px;
	}
</style>

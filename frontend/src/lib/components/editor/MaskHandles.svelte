<script lang="ts">
	import { fromAction } from 'svelte/attachments';
	import { ui } from '#lib/editor-ui.svelte';
	import { editor } from '#lib/state.svelte';
	import { settings } from '#lib/settings.svelte';
	import { beginDrag } from '#lib/drag';
	import { report } from '#lib/ops';
	import { tip } from '#lib/tip';
	import { containRect } from '#lib/titles';
	import { maskAt } from '#lib/channels';
	import { maskDraft } from '#lib/preview-draft';
	import { layersAt, renderCanvas, resizeCursor, type Layer } from '#lib/transform-handles';
	import {
		featherKnobOffset,
		MaskGesture,
		edgeMask,
		featherKnob,
		featherMask,
		maskFrame,
		maskGeometry,
		maskReadout,
		maskRefusal,
		maskWrite,
		moveMask,
		toFraction,
		type MaskEdge,
		type MaskGuide,
		type MaskHandle,
		type MaskWrite
	} from '#lib/mask-handles';
	import type { Mask } from '#lib/types';

	// The selected clip's mask over the Preview, where the export cuts it: the shape's outline and the inner edge of its
	// feather, drawn in the picture's own frame (`mask-handles.ts`), so it moves, scales, crops and turns with the clip.
	// Its centre puck moves it, the four edge handles size it (the opposite edge stays; Shift sizes about the centre),
	// the knob on the feather's inner edge, along the mask's vertical, softens it (drawn beside its point).
	// Where the export and the paused picture cut the mask on different pictures, or the page cannot place the one the
	// export uses, no handle is drawn, only a note (`maskRefusal`). Nothing is written while the pointer is down — the outline is a ghost of the
	// numbers, the part the mask cuts away shaded — and one edit lands on release: the static mask for the numbers that
	// are not keyed, a key at the playhead for those that are (both together as one revision). Escape, pointercancel, a
	// lost capture or a blur abandon the gesture (`beginDrag`).
	//
	// Precedence: these handles sit above the transform handles (drawn after them) and below the title boxes; only the
	// puck, the edge handles and the knob take the pointer, so a drag anywhere else on the picture still moves the clip.

	let {
		active,
		frameAspect,
		shown = $bindable(false)
	}: {
		/** Paused, not streaming, nothing standing in for the picture, not a previewed proposal. */
		active: boolean;
		frameAspect: number;
		/** Something is drawn over the picture (the GPU surface cannot sit above it). */
		shown?: boolean;
	} = $props();

	/** Pointer travel (CSS px) before a press is a drag. */
	const TRAVEL = 3;
	/** How near (CSS px) a snap target takes the mask, as the transform handles' snapping. */
	const SNAP_PX = 6;

	const canvas = $derived(renderCanvas(editor.timeline, editor.assets));
	const rect = $derived(containRect(canvas.width / canvas.height, frameAspect));
	const layers = $derived(active ? layersAt(editor.timeline, editor.assets, canvas, ui.time) : []);
	const lockedTrack = (clipId: string) => editor.timeline.tracks.some((t) => t.locked && t.clips.some((c) => c.id === clipId));
	/** The selected picture under the playhead, when it has a mask and is not on a locked track. */
	const layer = $derived(layers.find((l) => l.clip.id === editor.selectedClipId && !!l.clip.mask && !lockedTrack(l.clip.id)) ?? null);
	const refusal = $derived(layer ? maskRefusal(layer.clip, layer.src, canvas) : null);
	/** The picture the mask is cut on, placed as the scrubbed still places the clip (`maskGeometry`), not the transform box's. */
	const geometry = $derived(layer && !refusal ? maskGeometry(layer, canvas) : null);
	const frame = $derived(geometry ? maskFrame(geometry) : null);
	/** The mask at the playhead: every keyed number its curve there. */
	const here = $derived(layer ? (maskAt(layer.clip, layer.local) ?? null) : null);

	type Drag = {
		clipId: string;
		handle: MaskHandle;
		start: Mask;
		patch: Partial<Mask>;
		guides: MaskGuide[];
		/** CSS px from the layer's corner, for the readout. */
		pointer: [number, number];
		moved: boolean;
		committing: boolean;
	};
	let drag = $state<Drag | null>(null);
	let rootEl = $state<HTMLElement | null>(null);
	/** The layer's width on screen (CSS px): how wide the mask is drawn, which decides where the feather knob goes. */
	let rootWidth = $state(0);
	/** Gives the gesture under way up (`beginDrag`'s way out), or null. */
	let abandonDrag: (() => void) | null = null;
	/** The mask handles' drafts are their own (`ui.setDraft`). */
	const owner = Symbol('mask-handles');

	const live = $derived(drag && layer && drag.clipId === layer.clip.id ? drag : null);
	/** The mask as drawn: as the edit under the pointer would leave it, else as it is at the playhead. */
	const m = $derived(here ? { ...here, ...(live?.patch ?? {}) } : null);
	const keyedHere = $derived(live && layer ? (maskWrite(layer.clip, live.start, live.patch, layer.local)?.tracks.length ?? 0) > 0 : false);

	$effect(() => {
		shown = frame !== null || refusal !== null;
	});
	// The clip went from under the gesture (an undo, an agent's edit, the playhead moved off it): give it up.
	$effect(() => {
		const d = drag;
		if (d && !d.committing && (!layer || layer.clip.id !== d.clipId)) abandonDrag?.();
	});
	// The Preview going away mid-drag (a workspace switch, the panel closed): the gesture is given up and its draft cleared.
	$effect(() => () => abandonDrag?.());

	function end() {
		drag = null;
		abandonDrag = null;
		ui.setDraft(owner, null);
	}

	/** One backend edit per gesture: the ghost keeps the numbers it was let go at until the edit has landed. */
	async function commit(d: Drag, l: Layer, w: MaskWrite | null) {
		if (!w) return end();
		drag = { ...d, committing: true };
		const id = l.clip.id;
		try {
			if (w.mask && w.tracks.length > 0) {
				const { shape, x, y, width, height, feather, inverted } = w.mask;
				await editor.applyEdits(
					[
						{ tool: 'set_mask', args: { clip_id: id, shape, x, y, width, height, feather, inverted: !!inverted } },
						{ tool: 'set_property_tracks', args: { clip_id: id, tracks: w.tracks } }
					],
					'Edit mask'
				);
			} else if (w.mask) {
				await editor.setMask(id, w.mask);
			} else {
				await editor.setPropertyTracks(id, w.tracks);
			}
		} catch (err) {
			report(err);
		} finally {
			end();
		}
	}

	function begin(e: PointerEvent, handle: MaskHandle) {
		const l = layer;
		const f = frame;
		const start = here;
		if (e.button !== 0 || drag || !rootEl || editor.locked || !l || !f || !start) return;
		const r = rootEl.getBoundingClientRect();
		if (r.width <= 0 || f.w <= 0 || f.h <= 0) return;
		e.stopPropagation();
		e.preventDefault();
		ui.pause();
		/** Canvas px per CSS px. */
		const k = canvas.width / r.width;
		const at = (ev: PointerEvent) => toFraction(f, (ev.clientX - r.left) * k, (ev.clientY - r.top) * k);
		const from = at(e);
		const press: [number, number] = [e.clientX, e.clientY];
		const threshold: [number, number] = [(SNAP_PX * k) / f.w, (SNAP_PX * k) / f.h];
		let d: Drag = { clipId: l.clip.id, handle, start, patch: {}, guides: [], pointer: [e.clientX - r.left, e.clientY - r.top], moved: false, committing: false };
		drag = d;
		// The GPU preview draws the drag (a keyed number is not drafted: its keys, not the static mask, are drawn).
		const gesture = new MaskGesture(l.clip, start, l.local, (statics) =>
			ui.setDraft(owner, statics ? maskDraft(editor.timeline, l.clip.id, statics) : null)
		);
		abandonDrag = beginDrag(e, {
			move(ev) {
				const moved = d.moved || Math.hypot(ev.clientX - press[0], ev.clientY - press[1]) >= TRAVEL;
				if (!moved) return;
				const p = at(ev);
				const snap = { on: ui.snap !== ev.altKey, threshold };
				const got =
					handle === 'move'
						? moveMask(start, p[0] - from[0], p[1] - from[1], snap, ev.shiftKey)
						: handle === 'feather'
							? featherMask(start, from, p, snap)
							: edgeMask(start, handle, p, snap, ev.shiftKey);
				d = { ...d, patch: got.patch, guides: got.guides, pointer: [ev.clientX - r.left, ev.clientY - r.top], moved: true };
				drag = d;
				gesture.update(got.patch);
			},
			commit() {
				abandonDrag = null;
				void commit(d, l, gesture.release());
			},
			abandon() {
				gesture.abandon();
				end();
			}
		});
	}

	const pct = (v: number) => `${v * 100}%`;
	const EDGES: { edge: MaskEdge; base: number }[] = [
		{ edge: 'right', base: 0 },
		{ edge: 'bottom', base: 90 },
		{ edge: 'left', base: 180 },
		{ edge: 'top', base: 270 }
	];
	const edgeAt = (mm: Mask, edge: MaskEdge): [number, number] =>
		edge === 'left'
			? [mm.x - mm.width / 2, mm.y]
			: edge === 'right'
				? [mm.x + mm.width / 2, mm.y]
				: edge === 'top'
					? [mm.x, mm.y - mm.height / 2]
					: [mm.x, mm.y + mm.height / 2];
	/** The shape as an SVG path in the frame's fractions (the `viewBox` is the frame, 0..1 both ways). */
	function shapePath(mm: Pick<Mask, 'shape' | 'x' | 'y' | 'width' | 'height'>, scale = 1): string {
		const hw = (mm.width / 2) * scale;
		const hh = (mm.height / 2) * scale;
		if (mm.shape === 'ellipse') {
			return `M${mm.x - hw} ${mm.y}A${hw} ${hh} 0 1 0 ${mm.x + hw} ${mm.y}A${hw} ${hh} 0 1 0 ${mm.x - hw} ${mm.y}Z`;
		}
		return `M${mm.x - hw} ${mm.y - hh}H${mm.x + hw}V${mm.y + hh}H${mm.x - hw}Z`;
	}
	const hint = $derived({
		text: 'Mask',
		detail: `Drag the centre to move it, a side to size it, the inner knob to soften its edge. ${settings.modLabel('shift')} keeps a move to one axis or sizes about the centre; ${settings.modLabel('alt')} ${ui.snap ? 'stops' : 'starts'} snapping. Elsewhere on the picture a drag moves the clip.`
	});
	const handleCss =
		'position:absolute;width:10px;height:10px;box-sizing:border-box;transform:translate(-50%,-50%);border-radius:50%;pointer-events:auto;touch-action:none;';
</script>

{#if layer && (frame || refusal)}
	<div
		bind:this={rootEl}
		bind:clientWidth={rootWidth}
		role="presentation"
		data-mask-layer
		style="position:absolute;left:{rect.left}%;top:{rect.top}%;width:{rect.width}%;height:{rect.height}%;pointer-events:none"
	>
		{#if refusal}
			<!-- A picture the transform handles draw no box on has their note too, where this one goes: this one sits above it. -->
			<span data-mask-refused class="note" style:bottom={layer.unplaced ? '31px' : undefined} {@attach fromAction(tip, () => refusal)}>Mask: set it in the Inspector</span>
		{:else if frame && m}
			{const [ku, kv] = $derived(featherKnob(m))}
			<div
				data-mask-frame
				data-inverted={m.inverted ? '' : undefined}
				style="position:absolute;left:{pct((frame.cx - frame.w / 2) / canvas.width)};top:{pct((frame.cy - frame.h / 2) / canvas.height)};width:{pct(frame.w / canvas.width)};height:{pct(frame.h / canvas.height)};transform:rotate({frame.angle}rad);pointer-events:none"
			>
				<svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true" style="position:absolute;inset:0;width:100%;height:100%;overflow:visible;pointer-events:none">
					{#if live?.moved}
						<!-- What the mask cuts away, shaded while the gesture is held: outside the shape, or inside it when inverted. -->
						<path
							data-mask-cut
							d={m.inverted ? shapePath(m) : `M0 0H1V1H0Z${shapePath(m)}`}
							fill-rule="evenodd"
							fill="color-mix(in srgb,var(--scrim) 38%,transparent)"
						/>
					{/if}
					<path d={shapePath(m)} fill="none" stroke="color-mix(in srgb,var(--scrim) 60%,transparent)" stroke-width="3.5" vector-effect="non-scaling-stroke" />
					<path data-mask-outline d={shapePath(m)} fill="none" stroke="var(--text-on-video)" stroke-width="1.5" vector-effect="non-scaling-stroke" />
					{#if m.feather > 0.001}
						<path
							data-mask-feather
							d={shapePath(m, 1 - m.feather)}
							fill="none"
							stroke="var(--text-on-video)"
							stroke-opacity="0.8"
							stroke-width="1"
							stroke-dasharray="4 3"
							vector-effect="non-scaling-stroke"
						/>
					{/if}
				</svg>
				{#if live}
					{#each live.guides as g (`${g.axis}${g.at}`)}
						<div
							aria-hidden="true"
							data-snap-guide={g.axis}
							style="position:absolute;pointer-events:none;{g.axis === 'x'
								? `left:${pct(g.at)};top:0;bottom:0;border-left:1px dashed`
								: `top:${pct(g.at)};left:0;right:0;border-top:1px dashed`} color-mix(in srgb,var(--text-on-video) 85%,transparent)"
						></div>
					{/each}
				{/if}
				{#each EDGES as h (h.edge)}
					{const [u, v] = $derived(edgeAt(m, h.edge))}
					<span
						role="presentation"
						data-mask-handle={h.edge}
						{@attach fromAction(tip, () => live ? undefined : hint)}
						onpointerdown={(e) => begin(e, h.edge)}
						style="{handleCss}left:{pct(u)};top:{pct(v)};background:var(--text-on-video);border:1.5px solid var(--scrim);cursor:{resizeCursor(h.base, frame.angle)}"
					></span>
				{/each}
				<span
					role="presentation"
					data-mask-handle="feather"
					{@attach fromAction(tip, () => live ? undefined : hint)}
					onpointerdown={(e) => begin(e, 'feather')}
					style="{handleCss}left:calc({pct(ku)} + {featherKnobOffset((m.width * frame.w * rootWidth) / canvas.width / 2)}px);top:{pct(kv)};background:var(--scrim);border:2px solid var(--text-on-video);cursor:{resizeCursor(90, frame.angle)}"
				></span>
				<span
					role="presentation"
					data-mask-handle="move"
					{@attach fromAction(tip, () => live ? undefined : hint)}
					onpointerdown={(e) => begin(e, 'move')}
					style="{handleCss}left:{pct(m.x)};top:{pct(m.y)};width:16px;height:16px;background:color-mix(in srgb,var(--scrim) 45%,transparent);border:2px solid var(--text-on-video);cursor:{live ? 'grabbing' : 'move'}"
				>
					<span aria-hidden="true" class="cross" style="width:8px;height:1.5px"></span>
					<span aria-hidden="true" class="cross" style="width:1.5px;height:8px"></span>
				</span>
			</div>
			{#if live?.moved}
				<span
					data-mask-readout
					style="position:absolute;left:{live.pointer[0] + 14}px;top:{live.pointer[1] + 14}px;padding:1px 6px;border-radius:var(--radius-sm);font-size:10px;font-weight:600;font-family:var(--font-mono);white-space:nowrap;pointer-events:none;color:var(--text-on-video);background:color-mix(in srgb,var(--scrim) 70%,transparent)"
					>{maskReadout(live.handle, m)}{keyedHere ? ' · key' : ''}</span
				>
			{/if}
		{/if}
	</div>
{/if}

<style>
	.cross {
		position: absolute;
		left: 50%;
		top: 50%;
		transform: translate(-50%, -50%);
		background: var(--text-on-video);
		pointer-events: none;
	}
	.note {
		position: absolute;
		left: 8px;
		bottom: 8px;
		height: 19px;
		padding: 0 7px;
		display: inline-flex;
		align-items: center;
		border-radius: var(--radius-sm);
		font-size: 10px;
		font-weight: 600;
		white-space: nowrap;
		color: var(--text-on-video);
		background: color-mix(in srgb, var(--scrim) 60%, transparent);
		pointer-events: auto;
	}
</style>

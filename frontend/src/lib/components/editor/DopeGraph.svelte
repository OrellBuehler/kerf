<script lang="ts">
	// The dope sheet's graph view: each keyed number's curve on the sheet's time axis, the active row's
	// in full on its own value axis with a handle at each control point of the segments it eases, the
	// others faint, each on its own range. Dragging a handle reshapes that segment's bezier (held inside
	// the segment's box: no overshoot) and writes one edit on release, shown as its ghost until then;
	// Escape, pointercancel or the window losing focus abandon it; a focused handle's arrows nudge it.
	// Handles are painted above keys, so one sitting on its key (an ease-in's arrival, a handle pushed
	// into a corner) is still the one a press takes. A flat segment has none. Keys select (and seek) as
	// in the sheet. The pure half is `graph-editor.ts`.
	import { fromAction } from 'svelte/attachments';
	import { beginDrag } from '#lib/drag';
	import { resizeObserverFor } from '#lib/realm';
	import { tip } from '#lib/tip';
	import { timeDisplay } from '#lib/time-display.svelte';
	import { timeAt, xOf, isSelected, keyIds, easingName, rowLabel, type Axis, type DopeEdit, type DopeRow, type KeyRef } from '#lib/dope-sheet';
	import {
		curvePath,
		dragHandle,
		handleEdit,
		handlePoint,
		isFlat,
		nudgeHandle,
		segments,
		tickText,
		valueAt,
		valueRange,
		valueTicks,
		yOf,
		type Handle,
		type Segment,
		type ValueAxis
	} from '#lib/graph-editor';
	import type { Clip, Easing, Property } from '#lib/types';

	let {
		clip,
		rows,
		axis,
		active,
		selection,
		duration,
		hue,
		onpress,
		onpick,
		onclear,
		onwrite
	}: {
		clip: Clip;
		/** The rows as the sheet shows them (its pending edit folded in). */
		rows: DopeRow[];
		axis: Axis;
		/** The row drawn with its handles. */
		active: Property | null;
		selection: KeyRef[];
		/** The clip's own length: past it the axis is shaded. */
		duration: number;
		/** The colour a number's curve is drawn in (a theme token), the one its row's dot in the sheet has. */
		hue: (prop: Property) => string;
		/** Any press: the panel takes the keys. */
		onpress: () => void;
		/** A key clicked: select it (`additive` toggles it) and, alone, seek to it. */
		onpick: (prop: Property, time: number, additive: boolean) => void;
		/** A press on empty space. */
		onclear: (additive: boolean) => void;
		/** A gesture's edit, on release: `make` is given the clip as it is then (and is not called when
		 *  the clip is gone); null writes nothing. */
		onwrite: (clipId: string, make: (now: Clip) => DopeEdit | null) => void;
	} = $props();

	const PAD = 12;
	/** The hit box of a key or a handle, px: the 8 px glyph is drawn in the middle of it. */
	const HIT = 24;
	const HANDLES: Handle[] = [1, 2];
	/** Pointer travel that makes a press on a handle a drag, px. */
	const TRAVEL_PX = 2;
	/** How near a key's centre a press is on its glyph (the 8 px diamond and a pixel or two of slack), px. */
	const GLYPH_PX = 6;

	let height = $state(0);
	let plot = $state<HTMLDivElement | null>(null);
	$effect(() => {
		if (!plot) return;
		const el = plot;
		const ro = resizeObserverFor(el, (entries) => (height = entries.at(-1)?.contentRect.height ?? el.clientHeight));
		ro.observe(el);
		return () => ro.disconnect();
	});

	type Drag = { seg: Segment; which: Handle; easing: Easing; moved: boolean };
	let drag = $state<Drag | null>(null);

	/** The rows with the handle drag's ghost on the active one. */
	const drawn = $derived.by((): DopeRow[] => {
		const d = drag;
		if (!d?.moved) return rows;
		const edit = handleEdit(clip, d.seg, d.easing);
		if (!edit) return rows;
		return rows.map((r) => {
			const t = edit.tracks.find((x) => x.prop === r.prop);
			return t ? { ...r, keys: t.keys } : r;
		});
	});
	const shaped = $derived(drawn.find((r) => r.prop === active) ?? null);
	const vaOf = (r: DopeRow): ValueAxis => {
		const [lo, hi] = valueRange(r.keys);
		return { lo, hi, height, pad: PAD };
	};
	// The value axis follows the row as it is, not the ghost (a handle cannot move a key's value).
	const va = $derived.by((): ValueAxis | null => {
		const r = rows.find((x) => x.prop === active);
		return r ? vaOf(r) : null;
	});
	const ticks = $derived(va && height > 0 ? valueTicks(va.lo, va.hi, Math.max(2, Math.floor(height / 40))) : { step: 0, values: [] });
	const segs = $derived(shaped ? segments(shaped.prop, shaped.keys) : []);
	const end = $derived(axis.duration);
	const x = (t: number) => xOf(axis, t);

	const xIn = (e: { clientX: number }) => e.clientX - (plot?.getBoundingClientRect().left ?? 0);
	const yIn = (e: { clientY: number }) => e.clientY - (plot?.getBoundingClientRect().top ?? 0);

	/** The key whose glyph a press is on, and how far its centre is, or null. A handle sits exactly on its key at an ease-out's
	 *  arrival and an ease-in's start, and its 24 px box covers any key within 12 px: the press has to be sorted out by where
	 *  it is, not by which box is on top. */
	function keyUnder(x: number, y: number): { prop: Property; time: number; d: number } | null {
		let best: { prop: Property; time: number; d: number } | null = null;
		for (const el of plot?.querySelectorAll<HTMLElement>('button.key') ?? []) {
			const r = el.getBoundingClientRect();
			const d = Math.hypot(x - (r.x + r.width / 2), y - (r.y + r.height / 2));
			if (d <= GLYPH_PX && (!best || d < best.d)) best = { prop: el.dataset.prop as Property, time: Number(el.dataset.time), d };
		}
		return best;
	}

	function handleDown(e: PointerEvent, seg: Segment, which: Handle, tap: { prop: Property; time: number } | null, additive: boolean) {
		if (!va) return;
		const v = va;
		const clipId = clip.id;
		const keep = [...selection];
		const x0 = e.clientX;
		const y0 = e.clientY;
		let d: Drag = { seg, which, easing: seg.easing, moved: false };
		drag = d;
		beginDrag(e, {
			move(ev) {
				if (!d.moved && Math.hypot(ev.clientX - x0, ev.clientY - y0) < TRAVEL_PX) return;
				d = { ...d, moved: true, easing: dragHandle(seg, which, timeAt(axis, xIn(ev)), valueAt(v, yIn(ev))) };
				drag = d;
			},
			commit() {
				drag = null;
				if (d.moved) onwrite(clipId, (now) => handleEdit(now, seg, d.easing, keep));
				// A press on a handle that went nowhere is a press on the key under it, if there is one.
				else if (tap) onpick(tap.prop, tap.time, additive);
			},
			abandon() {
				drag = null;
			}
		});
	}

	/** A focused handle's plain arrows (`nudgeHandle`), one edit a press; a held key does not repeat.
	 *  A modified arrow is not taken here. */
	function handleKey(e: KeyboardEvent, seg: Segment, which: Handle) {
		const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key];
		if (!step || e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return;
		e.preventDefault();
		e.stopPropagation();
		if (e.repeat) return;
		const keep = [...selection];
		const easing = nudgeHandle(seg, which, step[0], step[1]);
		onwrite(clip.id, (now) => handleEdit(now, seg, easing, keep));
	}

	function plotDown(e: PointerEvent) {
		if (e.button !== 0) return;
		e.preventDefault();
		onpress();
		const additive = e.shiftKey || e.ctrlKey || e.metaKey;
		const el = e.target instanceof Element ? e.target : null;
		const h = el?.closest<HTMLElement>('[data-handle]');
		if (h) {
			const seg = segs[Number(h.dataset.seg)];
			const under = keyUnder(e.clientX, e.clientY);
			const hr = h.getBoundingClientRect();
			const toHandle = Math.hypot(e.clientX - (hr.x + hr.width / 2), e.clientY - (hr.y + hr.height / 2));
			// A key whose glyph the press is on, and nearer than the handle's centre, is the press's: its glyph wins over the
			// handle's outer ring. Where the handle is on the key (or as near), the handle takes the press and a tap
			// that does not move it selects the key.
			if (under && under.d < toHandle - 0.5) {
				onpick(under.prop, under.time, additive);
				return;
			}
			if (seg) handleDown(e, seg, Number(h.dataset.handle) as Handle, under, additive);
			return;
		}
		const key = el?.closest<HTMLElement>('[data-prop]');
		if (key) {
			onpick(key.dataset.prop as Property, Number(key.dataset.time), additive);
			return;
		}
		onclear(additive);
	}

	const keyName = (label: string, t: number, easing?: Easing) => {
		const how = easingName(easing);
		return `${label} key at ${timeDisplay.fmt(clip.timeline_start + t)}${how ? `, ${how}` : ''}`;
	};
	const handleName = (seg: Segment, which: Handle) =>
		`${rowLabel(seg.prop)}: ${which === 1 ? 'leaving' : 'arriving'} handle of the segment from ${timeDisplay.fmt(clip.timeline_start + seg.t0)}`;
	const NUDGE_HINT = 'Drag to shape the segment, or nudge it with the arrow keys';
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="plot" bind:this={plot} onpointerdown={plotDown}>
	{#if va && height > 0}
		{#if end > duration}
			<span class="past" style="left:{x(duration)}px" aria-hidden="true"></span>
		{/if}
		<svg class="lines" aria-hidden="true">
			{#each ticks.values as v (v)}
				<line class="grid" x1="0" x2="100%" y1={yOf(va, v)} y2={yOf(va, v)} />
			{/each}
			{#each drawn as r (r.prop)}
				{#if r.prop !== active}
					{const rva = $derived(vaOf(r))}
					<path class="curve other" style="--hue:{hue(r.prop)}" d={curvePath(r.keys, x, (v) => yOf(rva, v), 0, end)} />
				{/if}
			{/each}
			{#if shaped}
				{#each segs as seg, i (`${seg.t0}/${seg.t1}`)}
					{#each HANDLES as which (which)}
						{const p = $derived(isFlat(seg) ? undefined : handlePoint(seg, which, seg.easing))}
						{#if p}
							{const from = $derived(which === 1 ? [seg.t0, seg.v0] : [seg.t1, seg.v1])}
							<line class="arm" x1={x(from[0])} y1={yOf(va, from[1])} x2={x(p[0])} y2={yOf(va, p[1])} />
						{/if}
					{/each}
				{/each}
				<path class="curve" style="--hue:{hue(shaped.prop)}" d={curvePath(shaped.keys, x, (v) => yOf(va, v), 0, end)} />
			{/if}
		</svg>
		{#each ticks.values as v (v)}
			<span class="vlabel" style="top:{yOf(va, v)}px" aria-hidden="true">{tickText(v, ticks.step)}</span>
		{/each}
		{#if shaped}
			{const ids = $derived(keyIds(shaped.keys))}
			{#each shaped.keys as k, j (ids[j])}
				{const on = $derived(isSelected(selection, shaped.prop, k.time))}
				<button
					type="button"
					class={['key', { on }]}
					style="left:{x(k.time) - HIT / 2}px;top:{yOf(va, k.value) - HIT / 2}px"
					aria-label={keyName(shaped.label, k.time, k.easing)}
					aria-pressed={on}
					{@attach fromAction(tip, () => keyName(shaped.label, k.time, k.easing))}
					data-prop={shaped.prop}
					data-time={String(k.time)}
					onclick={(e) => {
						if (e.detail === 0) onpick(shaped.prop, k.time, true);
					}}
				></button>
			{/each}
			{#each segs as seg, i (i)}
				{#each HANDLES as which (which)}
					{const p = $derived(isFlat(seg) ? undefined : handlePoint(seg, which, seg.easing))}
					{#if p}
						<button
							type="button"
							class={['handle', { on: drag?.seg.t0 === seg.t0 && drag.which === which }]}
							style="left:{x(p[0]) - HIT / 2}px;top:{yOf(va, p[1]) - HIT / 2}px"
							aria-label={`${handleName(seg, which)}. ${NUDGE_HINT}`}
							{@attach fromAction(tip, () => handleName(seg, which))}
							data-seg={i}
							data-handle={which}
							data-focus-prop={shaped.prop}
							data-focus-time={String(seg.t0)}
							onkeydown={(e) => handleKey(e, seg, which)}
						></button>
					{/if}
				{/each}
			{/each}
		{/if}
	{/if}
</div>

<style>
	.plot {
		position: relative;
		flex: 1;
		min-height: 120px;
		overflow: hidden;
		touch-action: none;
	}
	.past {
		position: absolute;
		top: 0;
		bottom: 0;
		right: 0;
		background: var(--surface-inset);
		pointer-events: none;
	}
	.lines {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		pointer-events: none;
		overflow: visible;
	}
	.grid {
		stroke: var(--timeline-grid);
		stroke-width: 1;
	}
	.curve {
		fill: none;
		stroke: var(--hue, var(--clip-accent));
		stroke-width: calc(var(--line-emphasis) + 0.5px);
		stroke-linejoin: round;
	}
	.curve.other {
		stroke-width: var(--line-width);
		opacity: 0.8;
	}
	.arm {
		stroke: var(--text-secondary);
		stroke-width: 1;
	}
	/* Above the playhead, with the panel's colour behind them, so its line never strikes through a number. */
	.vlabel {
		position: absolute;
		z-index: 3;
		right: 4px;
		margin-top: -12px;
		padding: 0 3px;
		border-radius: var(--radius-sm);
		background: color-mix(in srgb, var(--surface-panel) 80%, transparent);
		font-family: var(--font-mono);
		font-size: var(--text-2xs);
		color: var(--text-muted);
		pointer-events: none;
	}
	.key,
	.handle {
		position: absolute;
		width: 24px;
		height: 24px;
		padding: 0;
		border: none;
		background: none;
		touch-action: none;
	}
	.key::before,
	.handle::before {
		content: '';
		position: absolute;
		left: 8px;
		top: 8px;
		width: 8px;
		height: 8px;
		box-sizing: border-box;
	}
	.key {
		z-index: 1;
		cursor: pointer;
	}
	.key::before {
		transform: rotate(45deg);
		background: var(--text-secondary);
		border: var(--line-width) solid var(--surface-panel);
	}
	.key:hover::before {
		background: var(--text-primary);
	}
	.key.on::before {
		background: var(--clip-accent);
		border-color: var(--kerf-400);
	}
	.handle {
		z-index: 2;
		cursor: move;
	}
	.handle::before {
		border-radius: 50%;
		background: var(--surface-panel);
		border: var(--line-emphasis) solid var(--kerf-400);
	}
	.handle:hover::before,
	.handle.on::before {
		background: var(--kerf-400);
	}
	.key:focus-visible,
	.handle:focus-visible {
		outline: var(--focus-outline);
		outline-offset: -6px;
	}
</style>

<script lang="ts">
	// The Inspector's Text section for an animated SVG title, floating or on a track (not a preset, which is drawn from its
	// parameters). Each `<text>` with an id can be given a box: a width its lines wrap to, or that it shrinks to fit on one
	// line (`set_title_text_box`, one edit when a field commits, never per keystroke), and an animation: a preset picked
	// from the engine's list, its delay and its duration, and the curve its movement, scale and rotation travel on (a
	// spring, an overshoot, an ease: `set_title_text_animation` again, one edit each; the curves are the engine's too). A
	// box is drawn and an animation played only when the text is glyph outlines, which a template title's always is; a custom title's text can be
	// set as outlines or drawn with its fonts again (`convert_title_text`). The artwork stays the engine's: nothing here draws it.
	import InspectorSection from './InspectorSection.svelte';
	import Btn from './Btn.svelte';
	import NumberField from './NumberField.svelte';
	import { onMount } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import { editor } from '#lib/state.svelte';
	import { listTextAnimationCurves, listTextAnimationPresets } from '#lib/api';
	import { tip } from '#lib/tip';
	import {
		CURVE_PRESETS,
		MAX_DELAY,
		MAX_DURATION,
		MIN_DURATION,
		TEXT_ANIMATION_PRESETS,
		checkAnimation,
		curveIdOf,
		hasMotion,
		presetOf,
		withMotionCurve
	} from '#lib/text-animation';
	import { holdForPreview, report } from '#lib/ops';
	import { say } from '#lib/template-actions';
	import { appliedLine } from '#lib/template-ui';
	import { boxWidthRefusal, isOutlined, titleTexts, type TitleText } from '#lib/title-text';
	import type {
		AnimationCurvePreset,
		TemplateInstance,
		TextAnimation,
		TextAnimationPreset,
		TextBox,
		TextFit,
		TitleTextForm
	} from '#lib/types';

	/** A title, floating or on a track: its id, name, artwork and template. */
	let { o }: { o: { id: string; name: string; svg: string; template?: TemplateInstance | null } } = $props();

	const texts = $derived(titleTexts(o.svg));
	// The engine's list; the page's own copy (replayed against it by a test) stands in until it answers.
	let presets = $state<TextAnimationPreset[]>([...TEXT_ANIMATION_PRESETS]);
	let curves = $state<AnimationCurvePreset[]>([...CURVE_PRESETS]);
	onMount(() => {
		void listTextAnimationPresets()
			.then((list) => {
				if (list.length) presets = list;
			})
			.catch(() => {});
		void listTextAnimationCurves()
			.then((list) => {
				if (list.length) curves = list;
			})
			.catch(() => {});
	});
	const outlined = $derived(isOutlined(o.svg));
	let converting = $state(false);

	/** What a text is called here: the label of a template control that sets it, else its id. */
	const labelOf = (t: TitleText): string =>
		o.template?.controls.find((c) => c.kind === 'text' && c.targets.some((x) => x.element === t.id))?.label ?? `#${t.id}`;

	/** A box field committed: one edit when the box changed, else the field shows the box again (a number box puts itself
	 *  back; the select is given). */
	async function commit(t: TitleText, change: Partial<TextBox>, el?: HTMLSelectElement) {
		const id = o.id;
		const name = o.name;
		const back = () => {
			if (el?.isConnected) el.value = t.box.fit;
		};
		const next: TextBox = { ...t.box, ...change };
		if (next.width === t.box.width && (next.fit === t.box.fit || next.width === null)) return back();
		if (editor.locked || editor.busy || holdForPreview()) return back();
		try {
			const edit = await editor.setTitleTextBox(id, t.id, next);
			const line = appliedLine(name, edit.warnings);
			if (line) say(line);
		} catch (e) {
			report(e);
			back();
		}
	}

	/** What the animation select shows for a text: a preset's id, `custom` for one of its own, `` for none. */
	const choiceOf = (t: TitleText): string => (t.animation ? (presetOf(t.animation) ?? 'custom') : '');

	/** An animation (or none) stored as one edit; `back` puts the field back to the cut when it is refused. */
	async function setAnimation(t: TitleText, next: TextAnimation | null, back: () => void) {
		if (editor.locked || editor.busy || holdForPreview()) return back();
		const id = o.id;
		const name = o.name;
		try {
			const edit = await editor.setTitleTextAnimation(id, t.id, next);
			const line = appliedLine(name, edit.warnings);
			if (line) say(line);
		} catch (e) {
			report(e);
			back();
		}
	}

	function chooseAnimation(el: HTMLSelectElement, t: TitleText) {
		const back = () => {
			if (el.isConnected) el.value = choiceOf(t);
		};
		const picked = el.value;
		if (picked === choiceOf(t) || picked === 'custom') return back();
		const next = picked === '' ? null : (presets.find((p) => p.id === picked)?.animation ?? null);
		if (picked !== '' && !next) return back();
		void setAnimation(t, next, back);
	}

	/** What the curve select shows for a text: a curve preset's id, `custom` for one of its own or a mix. */
	const curveChoice = (t: TitleText): string => (t.animation ? (curveIdOf(t.animation) ?? 'custom') : 'linear');

	/** A curve picked: one edit that puts it on the properties the animation moves (or takes it off). */
	function chooseCurve(el: HTMLSelectElement, t: TitleText) {
		const current = t.animation;
		const back = () => {
			if (el.isConnected) el.value = curveChoice(t);
		};
		const found = curves.find((c) => c.id === el.value);
		if (!current || !found || found.id === curveChoice(t)) return back();
		let next: TextAnimation;
		try {
			next = withMotionCurve(current, found.curve);
		} catch (e) {
			report(e);
			return back();
		}
		void setAnimation(t, next, back);
	}

	/** Why a typed delay or duration is not one an animation may have, or `null`. The number boxes read by it, so a
	 *  refused one writes nothing and says this. */
	function timingRefusal(t: TitleText, key: 'delay' | 'duration', typed: string): string | null {
		const current = t.animation;
		if (!current) return 'no animation';
		return typed.trim() === '' ? 'enter a number of seconds' : checkAnimation({ ...current, [key]: Number(typed) });
	}
	const readTiming = (t: TitleText, key: 'delay' | 'duration') => (typed: string) =>
		timingRefusal(t, key, typed) === null ? Number(typed) : null;

	/** The delay or the duration committed: one edit when it changed (the box writes nothing for no change). */
	function commitTiming(t: TitleText, key: 'delay' | 'duration', n: number | null) {
		const current = t.animation;
		if (!current || n === null) return;
		return setAnimation(t, { ...current, [key]: n }, () => {});
	}

	/** A box's width as typed: a number a box may be, or nothing for no box (`boxWidthRefusal` says why not). */
	const readWidth = (typed: string) => (boxWidthRefusal(typed) === null ? Number(typed) : null);

	async function convert(form: TitleTextForm) {
		if (editor.locked || converting || holdForPreview()) return;
		converting = true;
		try {
			const edit = await editor.convertTitleText(o.id, form);
			const line = appliedLine(o.name, edit.warnings);
			if (line) say(line);
		} catch (e) {
			report(e);
		} finally {
			converting = false;
		}
	}

	const caption = 'font-size:12px;color:var(--text-muted);line-height:1.4';
	const FITS: { value: TextFit; label: string }[] = [
		{ value: 'wrap', label: 'Wrap lines' },
		{ value: 'shrink', label: 'Shrink to fit' }
	];
</script>

<InspectorSection title="Text" summary={outlined ? 'Outlines' : 'Fonts'}>
	{#each texts as t (t.id)}
		<div data-title-text={t.id} style="display:flex;flex-direction:column;gap:3px;padding:4px 0">
			<span style="{caption};overflow:hidden;text-overflow:ellipsis;white-space:nowrap">{labelOf(t)}</span>
			<div style="display:flex;align-items:center;gap:6px;min-width:0">
				<NumberField
					label="{labelOf(t)}: box width"
					value={t.box.width}
					step={1}
					snap={false}
					optional
					read={readWidth}
					placeholder="No box"
					pending={editor.locked}
					onRefuse={(typed) => report(new Error(`${labelOf(t)}: ${boxWidthRefusal(typed)}`))}
					onCommit={(width) => commit(t, { width })}
				/>
				<select
					class="k-select"
					value={t.box.fit}
					aria-label="{labelOf(t)}: fit"
					disabled={t.box.width === null}
					aria-disabled={editor.locked || undefined}
					onchange={(e) => void commit(t, { fit: e.currentTarget.value as TextFit }, e.currentTarget)}
				>
					{#each FITS as f (f.value)}
						<option value={f.value}>{f.label}</option>
					{/each}
				</select>
			</div>
			{#if t.box.width !== null && !t.outlined}
				<div style={caption}>Drawn with its font, so it does not keep to its box.</div>
			{/if}
			<div style="display:flex;align-items:center;gap:6px;min-width:0;margin-top:2px">
				<select
					class="k-select"
					value={choiceOf(t)}
					aria-label="{labelOf(t)}: animation"
					aria-disabled={editor.locked || undefined}
					{@attach fromAction(tip, () => presets.find((p) => p.id === choiceOf(t))?.description)}
					onchange={(e) => chooseAnimation(e.currentTarget, t)}
				>
					<option value="">No animation</option>
					{#each presets as p (p.id)}
						<option value={p.id}>{p.name}</option>
					{/each}
					{#if choiceOf(t) === 'custom'}
						<option value="custom" disabled>Custom</option>
					{/if}
				</select>
				{#if t.animation}
					<NumberField
						size="xs"
						label="{labelOf(t)}: animation delay in seconds"
						title="Delay (s)"
						value={t.animation.delay}
						min={0}
						max={MAX_DELAY}
						step={0.1}
						snap={false}
						read={readTiming(t, 'delay')}
						pending={editor.locked}
						onRefuse={(typed) => report(new Error(`${labelOf(t)}: ${timingRefusal(t, 'delay', typed)}`))}
						onCommit={(n) => commitTiming(t, 'delay', n)}
					/>
					<NumberField
						size="xs"
						label="{labelOf(t)}: animation duration in seconds"
						title="Duration (s)"
						value={t.animation.duration}
						min={MIN_DURATION}
						max={MAX_DURATION}
						step={0.1}
						snap={false}
						read={readTiming(t, 'duration')}
						pending={editor.locked}
						onRefuse={(typed) => report(new Error(`${labelOf(t)}: ${timingRefusal(t, 'duration', typed)}`))}
						onCommit={(n) => commitTiming(t, 'duration', n)}
					/>
				{/if}
			</div>
			{#if t.animation && hasMotion(t.animation)}
				<select
					class="k-select"
					value={curveChoice(t)}
					aria-label="{labelOf(t)}: motion curve"
					aria-disabled={editor.locked || undefined}
					{@attach fromAction(tip, () => curves.find((c) => c.id === curveChoice(t))?.description ?? 'Curve of the movement, scale and rotation')}
					onchange={(e) => chooseCurve(e.currentTarget, t)}
				>
					{#each curves as c (c.id)}
						<option value={c.id}>{c.name}</option>
					{/each}
					{#if curveChoice(t) === 'custom'}
						<option value="custom" disabled>Custom curve</option>
					{/if}
				</select>
			{/if}
			{#if t.animation && !t.outlined}
				<div style={caption}>Drawn with its font, so it does not play.</div>
			{/if}
		</div>
	{:else}
		<div style={caption}>Give a text an <code>id</code> in the SVG source to give it a box or an animation.</div>
	{/each}
	{#if texts.length}
		<div style="{caption};margin-top:4px">
			The width is in the artwork's units, from where the text is anchored. Shrink to fit keeps it on one line, made smaller
			until it fits. An animation moves each character, word or line in turn; its delay and duration are in seconds from
			the start of the title. Its curve shapes how what moves, turns or scales gets into place: an overshoot or a spring
			goes past it and comes back.
		</div>
	{/if}
	<div style="{caption};margin-top:8px">
		{#if o.template}
			A template title's text is drawn as outlines: the same on every machine, whatever fonts it has.
		{:else if outlined}
			The text is drawn as outlines: the same on every machine, whatever fonts it has.
		{:else}
			The text is drawn with its fonts. As outlines it looks the same on every machine, and a box wraps or shrinks it.
		{/if}
	</div>
	{#if !o.template}
		<div style="margin-top:6px">
			{#if outlined}
				<Btn size="sm" icon="type" pending={editor.locked || converting} onclick={() => void convert('text')}>Draw with fonts</Btn>
			{:else}
				<Btn size="sm" icon="pen-tool" pending={editor.locked || converting} onclick={() => void convert('outlines')}
					>Draw as outlines</Btn
				>
			{/if}
		</div>
	{/if}
</InspectorSection>

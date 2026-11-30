<script lang="ts" generics="S = undefined">
	// A number typed into a box: the one number field of the panels and dialogs (`.k-num` in `styles/controls.css`).
	// 28 px, the digits in the mono face, the unit inside the box after them, three widths (`xs` 58, `sm` 90, `tc` 110).
	// Typing changes the text; Up / Down step it (Shift ten steps); Enter writes; leaving the field writes; Escape
	// puts the text back. One write per edit — a run of arrows and Enter is one — and only of a number: held to `min` /
	// `max`, on the `step` grid when the field snaps, never NaN, nothing when it did not change (`number-field.ts`,
	// which has the tests). A write goes to what the field was on when it took focus (`scope`): the click that selects
	// another clip blurs the field after the selection has moved. The box keeps showing the written value until
	// `onCommit`'s promise settles, so it does not flick back for a round trip.
	import { tip, type TipInput } from '#lib/tip';
	import { NumberEdit, format, type NumberSpec } from '#lib/number-field';

	let {
		label,
		value,
		min = undefined,
		max = undefined,
		step = 1,
		digits = undefined,
		snap = true,
		optional = false,
		unit = undefined,
		size = 'sm',
		placeholder = undefined,
		disabled = false,
		pending = false,
		id = undefined,
		testid = undefined,
		title = undefined,
		scope = undefined,
		read = undefined,
		show = undefined,
		onRefuse = undefined,
		onCommit
	}: {
		/** The accessible name. */
		label: string;
		/** The committed value; `null` is none (an empty optional field). */
		value: number | null;
		min?: number;
		max?: number;
		/** What an arrow press moves, and the grid a typed entry lands on when `snap`. */
		step?: number;
		/** Decimals shown and kept; omitted, the number as it is. */
		digits?: number;
		/** A typed entry lands on the step grid. */
		snap?: boolean;
		/** An empty box writes `null` (the field's default) instead of being put back. */
		optional?: boolean;
		unit?: string;
		/** `xs` 58 px, `sm` 90 px, `tc` 110 px (a time). */
		size?: 'xs' | 'sm' | 'tc';
		placeholder?: string;
		/** Off for a reason (nothing to edit): native `disabled`. */
		disabled?: boolean;
		/** An edit is in flight: read-only and `aria-disabled`, but it keeps keyboard focus (see `Btn`). */
		pending?: boolean;
		id?: string;
		testid?: string;
		title?: TipInput;
		/** What the field is editing as it is now; handed back, as it was when the edit began, with the value. */
		scope?: S;
		/** A number not written as digits (a time: timecode or seconds): how the text is read (`null`: not one) and shown. */
		read?: (text: string) => number | null;
		show?: (v: number) => string;
		/** What was typed was not a number at all (the box has gone back): say what to type. */
		onRefuse?: (typed: string) => void;
		/** The value an edit ended on, to `scope`: once per edit. */
		onCommit: (v: number | null, scope: S) => unknown;
	} = $props();

	const spec = $derived<NumberSpec>({ min, max, step, digits, snap, optional, unit, read, show });
	const edit = new NumberEdit<S>();
	let editing = $state(false);
	let text = $state('');
	/** The value let go of and not landed yet, shown meanwhile. */
	let preview = $state<{ v: number | null } | null>(null);
	let writing = 0;
	const shown = $derived(preview ? preview.v : value);
	const off = $derived(pending || disabled);
	/** The unit is beside a number; an empty box showing its placeholder ("default") has none. */
	const withUnit = $derived(!!unit && (editing || shown !== null));

	async function write(v: number | null, at: S) {
		preview = { v };
		writing += 1;
		try {
			await onCommit(v, at);
		} finally {
			writing -= 1;
			if (writing === 0) preview = null;
		}
	}

	const now = () => ({ scope: scope as S, value });

	function enter(e: FocusEvent & { currentTarget: HTMLInputElement }) {
		editing = true;
		text = edit.focus(scope as S, shown, spec);
		e.currentTarget.value = text;
		e.currentTarget.select();
	}
	function leave() {
		editing = false;
		const { write: w, refused } = edit.blur(spec, now());
		if (refused !== null) onRefuse?.(refused);
		if (w) void write(w.value, w.scope);
	}
	function typed(e: Event & { currentTarget: HTMLInputElement }) {
		if (pending) return;
		edit.type(e.currentTarget.value);
		text = edit.text;
	}
	function onkeydown(e: KeyboardEvent & { currentTarget: HTMLInputElement }) {
		const el = e.currentTarget;
		if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && !e.altKey && !e.ctrlKey && !e.metaKey) {
			// The arrows are the field's: a run of them is the text stepping, written once.
			e.preventDefault();
			e.stopPropagation();
			if (off) return;
			text = edit.step(e.key === 'ArrowUp' ? 1 : -1, e.shiftKey, spec);
			el.value = text;
			el.select();
		} else if (e.key === 'Enter') {
			const { write: w, text: t, refused } = edit.commit(spec, now());
			text = t;
			el.value = t;
			el.select();
			if (refused !== null) onRefuse?.(refused);
			if (w) void write(w.value, w.scope);
		} else if (e.key === 'Escape') {
			if (!edit.escape(spec)) return;
			// Something was put back: the Escape was the field's, not the dialog's around it.
			e.preventDefault();
			e.stopPropagation();
			text = edit.text;
			el.value = text;
			el.select();
		}
	}
</script>

<span
	class="k-num"
	data-size={size}
	data-number-field
	data-pending={pending ? '' : undefined}
	style={withUnit ? `--k-unit:${unit!.length + 0.5}ch` : undefined}
>
	<input
		{id}
		type="text"
		role="spinbutton"
		inputmode="decimal"
		autocomplete="off"
		spellcheck="false"
		aria-label={label}
		aria-valuemin={min}
		aria-valuemax={max}
		aria-valuenow={shown === null ? undefined : shown}
		aria-valuetext={shown === null ? (placeholder ?? 'none') : `${format(shown, spec)}${unit ? ` ${unit}` : ''}`}
		data-testid={testid}
		value={editing ? text : format(shown, spec)}
		{placeholder}
		{disabled}
		readonly={pending}
		aria-disabled={pending || undefined}
		use:tip={title}
		onfocus={enter}
		onblur={leave}
		oninput={typed}
		oncompositionend={typed}
		{onkeydown}
	/>
	{#if withUnit}<span class="k-num-unit" aria-hidden="true">{unit}</span>{/if}
</span>

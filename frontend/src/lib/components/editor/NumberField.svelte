<script lang="ts" generics="S = undefined">
	// A number typed into a box: the one number field of the panels and dialogs (`.k-num` in `styles/controls.css`).
	// 28 px, the digits in the mono face, the unit inside the box after them, three widths (`xs` 58, `sm` 90, `tc` 110).
	// Typing changes the text; Up / Down step it (Shift ten steps); Enter writes; leaving the field writes; Escape
	// puts the text back. One write per edit — a run of arrows and Enter is one — and only of a number the field takes:
	// one past `min` / `max` is refused (the box goes back, `onRefuse` says why) unless the field holds it to the end
	// (`outside="clamp"`, where the field always did), on the `step` grid when the field snaps, never NaN, nothing when it
	// did not change (`number-field.ts`, which has the tests). A write goes to what the field was on when it took focus
	// (`scope`): the click that selects another clip blurs the field after the selection has moved. The box keeps
	// showing the written value until `onCommit`'s promise settles, while it is still on what that went to. While an
	// edit is in flight (`pending`) Enter and leaving write nothing, unless the host takes such a change to make it
	// later (`whilePending="hand"`: a template's number is held until the edit in flight is done).
	import { fromAction } from 'svelte/attachments';
	import { tip, type TipInput } from '#lib/tip';
	import { NumberEdit, format, refusalText, sameScope, type NumberSpec } from '#lib/number-field';

	let {
		label,
		value,
		min = undefined,
		max = undefined,
		step = 1,
		digits = undefined,
		snap = true,
		optional = false,
		outside = 'refuse',
		check = undefined,
		unit = undefined,
		size = 'sm',
		placeholder = undefined,
		disabled = false,
		pending = false,
		whilePending = 'drop',
		id = undefined,
		testid = undefined,
		title = undefined,
		scope = undefined,
		sameTarget = sameScope,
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
		/** A typed number past an end: refused (the default), or held to the end where the field always did that. */
		outside?: 'refuse' | 'clamp';
		/** A number the field never takes: why, or `null`. */
		check?: (v: number) => string | null;
		unit?: string;
		/** `xs` 58 px, `sm` 90 px, `tc` 110 px (a time). */
		size?: 'xs' | 'sm' | 'tc';
		placeholder?: string;
		/** Off for a reason (nothing to edit): native `disabled`. */
		disabled?: boolean;
		/** An edit is in flight: read-only and `aria-disabled`, but it keeps keyboard focus (see `Btn`). */
		pending?: boolean;
		/** What Enter or leaving does with a number typed before the edit in flight began: `drop` it (the box goes back), or
		 *  `hand` it to `onCommit` as any other, for a host that holds a change and makes it when that edit is done. */
		whilePending?: 'drop' | 'hand';
		id?: string;
		testid?: string;
		title?: TipInput;
		/** What the field is editing as it is now; handed back, as it was when the edit began, with the value. */
		scope?: S;
		/** Whether two scopes are the same thing (a write in flight is shown only on the thing it goes to). */
		sameTarget?: (a: S, b: S) => boolean;
		/** A number read by rules of its own (a time as timecode or seconds, a template's number): how the text is read
		 *  (`null`: not one it takes) and shown. What it reads is written exactly. */
		read?: (text: string) => number | null;
		show?: (v: number) => string;
		/** What was typed was refused (the box has gone back, nothing was written): say why. `why` is the kit's words. */
		onRefuse?: (typed: string, why: string) => void;
		/** The value an edit ended on, to `scope`: once per edit. */
		onCommit: (v: number | null, scope: S) => unknown;
	} = $props();

	const spec = $derived<NumberSpec>({ min, max, step, digits, snap, optional, unit, outside, check, read, show });
	const edit = new NumberEdit<S>();
	let editing = $state(false);
	let text = $state('');
	/** The value let go of and not landed yet, and what it goes to: shown meanwhile, and only while the field is still on
	 *  that (a click on another clip during the round trip shows that clip's own number). */
	let preview = $state<{ v: number | null; at: S } | null>(null);
	let writing = 0;
	const shown = $derived(preview && sameTarget(preview.at, scope as S) ? preview.v : value);
	const off = $derived(pending || disabled);
	/** The unit is beside a number, or beside what is being typed; an empty box (its placeholder, "default") has none. */
	const withUnit = $derived(!!unit && (editing ? text.trim() !== '' : shown !== null));

	async function write(v: number | null, at: S) {
		preview = { v, at };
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
	/** A refusal said, by the field's own words if it has them. */
	const refuse = (r: { typed: string; why: Parameters<typeof refusalText>[0] } | null) => {
		if (r) onRefuse?.(r.typed, refusalText(r.why));
	};
	function leave() {
		editing = false;
		// An edit in flight holds the field: what was typed before it began is dropped, unless the host holds it for later.
		if (pending && whilePending === 'drop') {
			text = edit.drop(spec);
			return;
		}
		const { write: w, refused } = edit.blur(spec, now());
		refuse(refused);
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
			if (pending && whilePending === 'drop') {
				text = edit.abandon(spec);
				el.value = text;
				el.select();
				return;
			}
			const { write: w, text: t, refused } = edit.commit(spec, now());
			text = t;
			el.value = t;
			el.select();
			refuse(refused);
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
		{@attach fromAction(tip, () => title)}
		onfocus={enter}
		onblur={leave}
		oninput={typed}
		oncompositionend={typed}
		{onkeydown}
	/>
	{#if withUnit}<span class="k-num-unit" aria-hidden="true">{unit}</span>{/if}
</span>

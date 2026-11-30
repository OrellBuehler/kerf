/* What a number field does with what is typed into it — pure, so `NumberField.svelte` only wires events and the
 * tests can drive a whole edit. A field shows a value in the property's own units with a unit beside it; typing
 * changes only the text, the arrows step the text (Shift ten steps), and the edit is written once: on Enter or
 * when the field is left, to what the field was on when it took focus. Escape puts the text back. Nothing that is
 * not a finite number is ever written: a word, an empty box (unless the field may be empty) or a value that does
 * not change the number puts the field back and writes nothing. */

export interface NumberSpec {
	min?: number;
	max?: number;
	/** What one arrow press moves; Shift is ten of them. */
	step: number;
	/** Decimals shown, and what a typed entry is rounded to. Omitted, the number is shown as it is (`72.5`, `0.125`). */
	digits?: number;
	/** A typed entry lands on the step grid (counted from `min`, else from 0). Off for a field whose step is only how
	 *  far an arrow goes (a template's number, an export size the engine evens itself). */
	snap?: boolean;
	/** An empty box is a value (`null`: "use the default"), not a mistake. */
	optional?: boolean;
	/** The unit shown after the digits; typed after the digits it is accepted and ignored. */
	unit?: string;
	/** A field whose number is not written as digits (a time, as timecode or seconds): how it is read and shown. `read`
	 *  gives `null` for what it cannot read; `show` is what the box shows. Steps and the ends still apply. */
	read?: (text: string) => number | null;
	show?: (v: number) => string;
}

/** Float noise off a computed value: 0.30000000000000004 is 0.3. */
const clean = (v: number): number => Number(v.toPrecision(12));

const same = (a: number | null, b: number | null): boolean =>
	a === null || b === null ? a === b : Math.abs(a - b) < 1e-9;

/** `v` held to the field: inside `min..max`, on the step grid when the field snaps, to the digits it shows. */
export function hold(v: number, s: NumberSpec): number {
	let out = v;
	if (s.snap !== false && s.step > 0) {
		const from = s.min ?? 0;
		out = from + Math.round((out - from) / s.step) * s.step;
	}
	// Held to the ends after the grid: an end that is off the grid (0.5 steps up to 60.2) is still the end.
	if (s.max !== undefined) out = Math.min(s.max, out);
	if (s.min !== undefined) out = Math.max(s.min, out);
	if (s.digits !== undefined) out = Math.round(out * 10 ** s.digits) / 10 ** s.digits;
	out = clean(out);
	return Object.is(out, -0) ? 0 : out;
}

/** The value as the box shows it: `digits` decimals, or as it is; empty for none. */
export function format(v: number | null, s: Partial<NumberSpec>): string {
	if (v === null || !Number.isFinite(v)) return '';
	if (s.show) return s.show(v);
	const n = s.digits !== undefined ? Number(v.toFixed(s.digits)) : clean(v);
	const shown = Object.is(n, -0) ? 0 : n;
	return s.digits !== undefined ? shown.toFixed(s.digits) : plain(shown);
}

/** A number without an exponent: `0.0000001`, not `1e-7`. */
function plain(v: number): string {
	const t = String(v);
	if (!/e/i.test(t)) return t;
	return v.toFixed(20).replace(/\.?0+$/, '');
}

const NUMBER = /^[+-]?(?:\d+\.?\d*|\.\d+)$/;

/** What a typed text means: a number (not yet held to the field), `'blank'` for an empty box, or `null` for anything
 *  that is not a number. Full-width digits are read (NFKC), a comma is a decimal point, and the field's own unit may
 *  follow the digits. */
export function parse(text: string, s: Partial<NumberSpec>): number | 'blank' | null {
	let t = text.normalize('NFKC').trim().replace(',', '.');
	if (t === '') return 'blank';
	const unit = s.unit?.trim();
	if (unit && t.toLowerCase().endsWith(unit.toLowerCase())) t = t.slice(0, -unit.length).trim();
	if (s.read) {
		const n = s.read(t);
		return n !== null && Number.isFinite(n) ? n : null;
	}
	if (!NUMBER.test(t)) return null;
	const n = Number(t);
	return Number.isFinite(n) ? n : null;
}

/** What ending an edit does: write `value` (a number, or `null` for an emptied optional field), or put the text back —
 *  `refused` when what was typed is not a number at all (a field may say so; the same value is no refusal). */
export type NumberEntry = { kind: 'commit'; value: number | null } | { kind: 'revert'; refused?: true };

/** The text typed over `current`: what to write, if anything. */
export function entryFor(text: string, current: number | null, s: NumberSpec): NumberEntry {
	const read = parse(text, s);
	if (read === null) return { kind: 'revert', refused: true };
	if (read === 'blank') return s.optional && current !== null ? { kind: 'commit', value: null } : { kind: 'revert' };
	const value = hold(read, s);
	return same(value, current) ? { kind: 'revert' } : { kind: 'commit', value };
}

/** The value an arrow press makes of the text in the box (else of `current`; an empty optional field steps from 0): a
 *  step up or down, ten with Shift, held to the field. A field that snaps lands on its grid first, so 0.7 steps up to
 *  1.0, not 1.2. */
export function stepped(text: string, current: number | null, dir: 1 | -1, coarse: boolean, s: NumberSpec): number {
	const read = parse(text, s);
	const base = typeof read === 'number' ? read : (current ?? 0);
	const by = s.step * (coarse ? 10 : 1);
	if (s.snap !== false && s.step > 0) {
		const from = s.min ?? 0;
		const k = (base - from) / s.step;
		const onGrid = Math.abs(k - Math.round(k)) < 1e-9;
		// Off the grid, the first press goes to the grid line on its side; on it, a whole step (or ten).
		const start = onGrid ? Math.round(k) : dir > 0 ? Math.ceil(k) : Math.floor(k);
		const moved = onGrid ? start + dir * (coarse ? 10 : 1) : start + (coarse ? dir * 9 : 0);
		return hold(from + moved * s.step, s);
	}
	return hold(base + dir * by, s);
}

/** A write an edit ends in: the value, to what the edit began on. */
export interface NumberWrite<S> {
	value: number | null;
	scope: S;
}

/** What Enter or leaving the field comes to: the write (or none), the text the box shows, and what was typed if it
 *  was refused as not a number. */
export interface NumberCommit<S> {
	write: NumberWrite<S> | null;
	text: string;
	refused: string | null;
}

/** One edit of a field, from focus to the write: what it began on (the scope and the value it had then), the text in
 *  the box, and whether the user changed it. The component keeps one and turns events into calls; each call says
 *  what the box shows now and, at most once per edit, what to write. A write ends the edit and starts the next one
 *  from the written value, so Enter, more arrows and Enter again are two writes, and Enter then leaving is one. */
export class NumberEdit<S> {
	#began: { scope: S; value: number | null } | null = null;
	text = '';
	dirty = false;

	/** The field took focus on `scope`, showing `value`: a fresh edit (one left over by a field that never blurred is
	 *  not this one's). */
	focus(scope: S, value: number | null, s: NumberSpec): string {
		this.#began = { scope, value };
		this.dirty = false;
		this.text = format(value, s);
		return this.text;
	}

	/** Something was typed. */
	type(text: string): void {
		this.text = text;
		this.dirty = true;
	}

	/** An arrow press: the text steps; nothing is written. */
	step(dir: 1 | -1, coarse: boolean, s: NumberSpec): string {
		const from = this.#began?.value ?? null;
		const next = stepped(this.text, from, dir, coarse, s);
		this.text = format(next, s);
		this.dirty = true;
		return this.text;
	}

	/** Escape: the text goes back to what the edit began on. `false` when there was nothing to put back, so the key
	 *  is left to whatever is around the field (a dialog's Escape). */
	escape(s: NumberSpec): boolean {
		if (!this.dirty) return false;
		this.dirty = false;
		this.text = format(this.#began?.value ?? null, s);
		return true;
	}

	/** Enter, or the field is left: what to write, if anything; the text is what the box shows after, and `refused`
	 *  what was typed when it was not a number at all. `now` is the field as it is, for an edit that never began (a blur
	 *  with no focus). */
	commit(s: NumberSpec, now: { scope: S; value: number | null }): NumberCommit<S> {
		const began = this.#began ?? now;
		const typed = this.text;
		const entry: NumberEntry = this.dirty ? entryFor(typed, began.value, s) : { kind: 'revert' };
		this.dirty = false;
		if (entry.kind === 'revert') {
			this.text = format(began.value, s);
			return { write: null, text: this.text, refused: entry.refused ? typed : null };
		}
		this.#began = { scope: began.scope, value: entry.value };
		this.text = format(entry.value, s);
		return { write: { value: entry.value, scope: began.scope }, text: this.text, refused: null };
	}

	/** The field lost focus: the edit is written (if it changed anything) and is over. */
	blur(s: NumberSpec, now: { scope: S; value: number | null }): NumberCommit<S> {
		const out = this.commit(s, now);
		this.#began = null;
		return out;
	}

	/** What the edit under way began on, if one is. */
	get scope(): S | undefined {
		return this.#began?.scope;
	}
}

/* What a number field does with what is typed into it — pure, so `NumberField.svelte` only wires events and the
 * tests can drive a whole edit. A field shows a value in the property's own units with a unit beside it; typing
 * changes only the text, the arrows step the text (Shift ten steps), and the edit is written once: on Enter or
 * when the field is left, to what the field was on when it took focus. Escape puts the text back. Nothing that is
 * not a finite number is ever written: a word, an empty box (unless the field may be empty), a number the field does
 * not take, or a value that does not change the number puts the field back and writes nothing. A field *refuses* a
 * number outside its ends (the default: nothing is written and it says why) unless it is one that always held a
 * typed number to its ends (`outside: 'clamp'`). */

export interface NumberSpec {
	min?: number;
	max?: number;
	/** What one arrow press moves; Shift is ten of them. The arrows never go past an end. */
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
	/** What a typed number past an end does: refused (the default) or held to the end, for the fields that always held
	 *  one there (the editing lengths in Settings, a transition's floor). */
	outside?: 'refuse' | 'clamp';
	/** A number the field never takes, whatever its ends (a transition of no length): why, or `null`. */
	check?: (v: number) => string | null;
	/** A field whose number is not written as plain digits, or is read by rules of its own (a time as timecode or
	 *  seconds, a template's number): how the typed text is read (`null`: not one it takes) and how a value is shown.
	 *  Its rules decide what is taken — the ends only hold the arrows — and what `read` gives is written exactly as it
	 *  is: no grid, no rounding. */
	read?: (text: string) => number | null;
	show?: (v: number) => string;
}

/** Float noise off a computed value: 0.30000000000000004 is 0.3. Only for what this module computed (a grid, a
 *  rounding), never for what was read. */
const clean = (v: number): number => Number(v.toPrecision(12));

/** Two values are the same number, give or take float noise *relative to their size*: an hour in, a frame is 3e-2 and
 *  noise 1e-12, so a fixed 1e-9 read a re-typed 01:00:00:01 as a change. */
export const same = (a: number | null, b: number | null): boolean =>
	a === null || b === null ? a === b : Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(a), Math.abs(b));

const noMinusZero = (v: number): number => (Object.is(v, -0) ? 0 : v);

/** `v` inside `min..max`. */
const ends = (v: number, s: Pick<NumberSpec, 'min' | 'max'>): number => {
	let out = v;
	if (s.max !== undefined) out = Math.min(s.max, out);
	if (s.min !== undefined) out = Math.max(s.min, out);
	return out;
};

/** `v` held to the field: on the step grid when the field snaps, inside `min..max`, to the digits it shows. */
export function hold(v: number, s: NumberSpec): number {
	let out = v;
	if (s.snap !== false && s.step > 0) {
		const from = s.min ?? 0;
		out = clean(from + Math.round((out - from) / s.step) * s.step);
	}
	// Held to the ends after the grid: an end that is off the grid (0.5 steps up to 60.2) is still the end.
	out = ends(out, s);
	if (s.digits !== undefined) out = clean(Math.round(out * 10 ** s.digits) / 10 ** s.digits);
	return noMinusZero(out);
}

/** The value as the box shows it: `show`'s, else `digits` decimals, else as it is; empty for none. */
export function format(v: number | null, s: Partial<NumberSpec>): string {
	if (v === null || !Number.isFinite(v)) return '';
	if (s.show) return s.show(v);
	const n = noMinusZero(s.digits !== undefined ? Number(v.toFixed(s.digits)) : clean(v));
	return s.digits !== undefined ? n.toFixed(s.digits) : plain(n);
}

/** A number without an exponent: `0.0000001`, not `1e-7`. */
function plain(v: number): string {
	const t = String(v);
	if (!/e/i.test(t)) return t;
	return v.toFixed(20).replace(/\.?0+$/, '');
}

const NUMBER = /^[+-]?(?:\d+\.?\d*|\.\d+)$/;

/** What a typed text means: a number (not yet held to the field), `'blank'` for an empty box, or `null` for anything
 *  that is not a number the field reads. Plain digits: full-width digits are read (NFKC), a comma is a decimal point,
 *  and the field's own unit may follow the digits. A field with `read` reads the text as typed, by its own rules. */
export function parse(text: string, s: Partial<NumberSpec>): number | 'blank' | null {
	if (text.trim() === '') return 'blank';
	if (s.read) {
		const n = s.read(text);
		return n !== null && Number.isFinite(n) ? n : null;
	}
	let t = text.normalize('NFKC').trim().replace(',', '.');
	const unit = s.unit?.trim();
	if (unit && t.toLowerCase().endsWith(unit.toLowerCase())) t = t.slice(0, -unit.length).trim();
	if (!NUMBER.test(t)) return null;
	const n = Number(t);
	return Number.isFinite(n) ? n : null;
}

/** Why a typed text was not written. */
export type Refusal =
	| { kind: 'blank' }
	| { kind: 'word' }
	| { kind: 'range'; min?: number; max?: number }
	| { kind: 'check'; reason: string };

/** A refusal in words, for a field that says it in a toast (`Width: Between 2 and 65535.`); a field with rules of its
 *  own (`read`) says its own. */
export function refusalText(r: Refusal): string {
	switch (r.kind) {
		case 'blank':
			return 'Enter a number.';
		case 'word':
			return 'Not a number.';
		case 'range':
			return r.min !== undefined && r.max !== undefined
				? `Between ${r.min} and ${r.max}.`
				: r.min !== undefined
					? `At least ${r.min}.`
					: `At most ${r.max}.`;
		case 'check':
			return r.reason;
	}
}

/** What ending an edit does: write `value` (a number, or `null` for an emptied optional field), or put the text back —
 *  with the reason when what was typed is refused (no change is no refusal). */
export type NumberEntry = { kind: 'commit'; value: number | null } | { kind: 'revert'; refused?: Refusal };

/** The text typed over `current`: what to write, if anything. */
export function entryFor(text: string, current: number | null, s: NumberSpec): NumberEntry {
	const read = parse(text, s);
	if (read === null) return { kind: 'revert', refused: { kind: 'word' } };
	if (read === 'blank') {
		if (!s.optional) return { kind: 'revert', refused: { kind: 'blank' } };
		return current !== null ? { kind: 'commit', value: null } : { kind: 'revert' };
	}
	const why = s.check?.(read) ?? null;
	if (why !== null) return { kind: 'revert', refused: { kind: 'check', reason: why } };
	// What a field's own rules read is theirs to take or refuse, and is written exactly — unless the box would show what
	// it already showed: a stored time off its frame (a title's 3.0 s end at 29.97 fps reads as 00;00;03;00) typed back,
	// or stepped up and down again, is the stored time, not the frame the text names.
	if (s.read) {
		const unchanged = same(read, current) || (s.show !== undefined && current !== null && s.show(read) === s.show(current));
		return unchanged ? { kind: 'revert' } : { kind: 'commit', value: read };
	}
	const past = (s.min !== undefined && read < s.min) || (s.max !== undefined && read > s.max);
	if (past && (s.outside ?? 'refuse') === 'refuse') return { kind: 'revert', refused: { kind: 'range', min: s.min, max: s.max } };
	// Plain digits land on the field's grid and digits.
	const value = hold(read, s);
	return same(value, current) ? { kind: 'revert' } : { kind: 'commit', value };
}

/** The value an arrow press makes of the text in the box (else of `current`; an empty optional field steps from 0): a
 *  step up or down, ten with Shift, held to the field's ends whatever it does with a typed number. A field that snaps
 *  lands on its grid first, so 0.7 steps up to 1.0, not 1.2. */
export function stepped(text: string, current: number | null, dir: 1 | -1, coarse: boolean, s: NumberSpec): number {
	const read = parse(text, s);
	const base = typeof read === 'number' ? read : (current ?? 0);
	if (s.snap !== false && s.step > 0) {
		const from = s.min ?? 0;
		const k = (base - from) / s.step;
		const onGrid = Math.abs(k - Math.round(k)) < 1e-9;
		// Off the grid, the first press goes to the grid line on its side; on it, a whole step (or ten).
		const start = onGrid ? Math.round(k) : dir > 0 ? Math.ceil(k) : Math.floor(k);
		const moved = onGrid ? start + dir * (coarse ? 10 : 1) : start + (coarse ? dir * 9 : 0);
		return hold(from + moved * s.step, s);
	}
	const next = base + dir * s.step * (coarse ? 10 : 1);
	return s.read ? ends(next, s) : hold(next, s);
}

/** A write an edit ends in: the value, to what the edit began on. */
export interface NumberWrite<S> {
	value: number | null;
	scope: S;
}

/** What Enter or leaving the field comes to: the write (or none), the text the box shows, and what was typed and why,
 *  when it was refused. */
export interface NumberCommit<S> {
	write: NumberWrite<S> | null;
	text: string;
	refused: { typed: string; why: Refusal } | null;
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
		this.abandon(s);
		return true;
	}

	/** What was typed is dropped and the text goes back (an edit in flight holds the field: what was typed before it
	 *  began is not written into it). */
	abandon(s: NumberSpec): string {
		this.dirty = false;
		this.text = format(this.#began?.value ?? null, s);
		return this.text;
	}

	/** Enter, or the field is left: what to write, if anything. `now` is the field as it is, for an edit that never
	 *  began (a blur with no focus). */
	commit(s: NumberSpec, now: { scope: S; value: number | null }): NumberCommit<S> {
		const began = this.#began ?? now;
		const typed = this.text;
		const entry: NumberEntry = this.dirty ? entryFor(typed, began.value, s) : { kind: 'revert' };
		this.dirty = false;
		if (entry.kind === 'revert') {
			this.text = format(began.value, s);
			return { write: null, text: this.text, refused: entry.refused ? { typed, why: entry.refused } : null };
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

	/** The field lost focus while it was held: nothing is written and the edit is over. */
	drop(s: NumberSpec): string {
		const text = this.abandon(s);
		this.#began = null;
		return text;
	}

	/** What the edit under way began on, if one is. */
	get scope(): S | undefined {
		return this.#began?.scope;
	}
}

/** Whether two scopes are the same thing being edited: the same value, or two plain objects with the same fields
 *  (a scope is often rebuilt on every change of what it is made of). */
export function sameScope<S>(a: S, b: S): boolean {
	if (Object.is(a, b)) return true;
	if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return false;
	const ka = Object.keys(a as object);
	const kb = Object.keys(b as object);
	return ka.length === kb.length && ka.every((k) => Object.is((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}

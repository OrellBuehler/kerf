import { describe, expect, test } from 'bun:test';
import { NumberEdit, entryFor, format, hold, parse, stepped, type NumberSpec } from './number-field';

const SECONDS: NumberSpec = { min: 0.5, max: 60, step: 0.5, digits: 1, unit: 's' };
const SIZE: NumberSpec = { min: 2, step: 2, snap: false };
const FREE: NumberSpec = { step: 0.1 };

describe('reading what was typed', () => {
	test('a number, a decimal comma, full-width digits and the field’s own unit after the digits', () => {
		expect(parse('12.5', SECONDS)).toBe(12.5);
		expect(parse(' 12,5 ', SECONDS)).toBe(12.5);
		expect(parse('１２．５', SECONDS)).toBe(12.5);
		expect(parse('4s', SECONDS)).toBe(4);
		expect(parse('4 S', SECONDS)).toBe(4);
		expect(parse('-.5', FREE)).toBe(-0.5);
	});

	test('an empty box is blank; a word, a unit alone, two numbers or an exponent are not numbers', () => {
		expect(parse('', SECONDS)).toBe('blank');
		expect(parse('   ', SECONDS)).toBe('blank');
		for (const t of ['abc', 's', '1.2.3', '1e3', 'NaN', 'Infinity', '4 px', '--1']) expect(parse(t, SECONDS), t).toBeNull();
	});
});

describe('holding a value to the field', () => {
	test('inside its ends, on its step grid counted from the low end, to its digits', () => {
		expect(hold(0, SECONDS)).toBe(0.5);
		expect(hold(99, SECONDS)).toBe(60);
		expect(hold(2.74, SECONDS)).toBe(2.5);
		expect(hold(2.76, SECONDS)).toBe(3);
		expect(hold(0.1 + 0.2, FREE)).toBe(0.3);
	});

	test('a field that does not snap keeps what was typed, and its low end', () => {
		expect(hold(1081, SIZE)).toBe(1081);
		expect(hold(-5, SIZE)).toBe(2);
		expect(hold(72.5, { step: 1, snap: false, min: 10, max: 200 })).toBe(72.5);
	});

	test('the grid counts from the low end: a 2 px step from 1 lands on odd numbers', () => {
		expect(hold(10, { min: 1, step: 2 })).toBe(11);
	});

	test('never minus zero', () => {
		expect(Object.is(hold(-0.0001, { step: 0.01, digits: 2 }), 0)).toBe(true);
		expect(format(-0.0001, { digits: 2 })).toBe('0.00');
	});
});

describe('showing a value', () => {
	test('to its digits, or as it is without an exponent; nothing for none', () => {
		expect(format(5, SECONDS)).toBe('5.0');
		expect(format(72.5, {})).toBe('72.5');
		expect(format(0.0000001, {})).toBe('0.0000001');
		expect(format(null, SECONDS)).toBe('');
		expect(format(Number.NaN, SECONDS)).toBe('');
	});
});

describe('ending an entry', () => {
	test('a changed number is written, held to the field', () => {
		expect(entryFor('7', 5, SECONDS)).toEqual({ kind: 'commit', value: 7 });
		expect(entryFor('7.3', 5, SECONDS)).toEqual({ kind: 'commit', value: 7.5 });
		expect(entryFor('500', 5, SECONDS)).toEqual({ kind: 'commit', value: 60 });
	});

	test('nothing is written for the same value, a word or an empty box: never NaN; only the word is refused', () => {
		expect(entryFor('5', 5, SECONDS)).toEqual({ kind: 'revert' });
		expect(entryFor('5.1', 5, SECONDS)).toEqual({ kind: 'revert' });
		expect(entryFor('abc', 5, SECONDS)).toEqual({ kind: 'revert', refused: true });
		expect(entryFor('', 5, SECONDS)).toEqual({ kind: 'revert' });
	});

	test('an optional field emptied writes none, once', () => {
		const opt = { ...SECONDS, optional: true };
		expect(entryFor('', 5, opt)).toEqual({ kind: 'commit', value: null });
		expect(entryFor('', null, opt)).toEqual({ kind: 'revert' });
		expect(entryFor('3', null, opt)).toEqual({ kind: 'commit', value: 3 });
	});
});

describe('the arrows', () => {
	test('a step, Shift ten, held to the ends', () => {
		expect(stepped('5', 5, 1, false, SECONDS)).toBe(5.5);
		expect(stepped('5', 5, -1, true, SECONDS)).toBe(0.5);
		expect(stepped('59', 59, 1, true, SECONDS)).toBe(60);
	});

	test('from what is in the box, else the value; an empty optional box from 0, held to the field', () => {
		expect(stepped('8', 5, 1, false, SECONDS)).toBe(8.5);
		expect(stepped('x', 5, 1, false, SECONDS)).toBe(5.5);
		expect(stepped('', null, 1, false, { ...SECONDS, optional: true })).toBe(0.5);
		const motion: NumberSpec = { min: 0.01, step: 0.1, snap: false, optional: true };
		expect(stepped('', null, 1, false, motion)).toBe(0.1);
		expect(stepped('', null, -1, false, motion)).toBe(0.01);
	});

	test('off the grid, the first press goes to the grid line on its side', () => {
		expect(stepped('2.7', 5, 1, false, SECONDS)).toBe(3);
		expect(stepped('2.7', 5, -1, false, SECONDS)).toBe(2.5);
		expect(stepped('2.7', 5, 1, true, SECONDS)).toBe(7.5);
	});

	test('a field that does not snap moves by the step from where it is', () => {
		expect(stepped('1081', 1080, 1, false, SIZE)).toBe(1083);
		expect(stepped('1081', 1080, -1, true, SIZE)).toBe(1061);
	});
});

describe('one edit, from focus to the write', () => {
	const run = (spec: NumberSpec, value: number | null, keys: (e: NumberEdit<string>) => void) => {
		const writes: { value: number | null; scope: string }[] = [];
		const e = new NumberEdit<string>();
		e.focus('clip-a', value, spec);
		keys(e);
		const { write: w } = e.blur(spec, { scope: 'now', value });
		if (w) writes.push(w);
		return writes;
	};

	test('a run of arrows and a blur is one write, to what the field took focus on', () => {
		const writes = run(SECONDS, 5, (e) => {
			e.step(1, false, SECONDS);
			e.step(1, false, SECONDS);
			e.step(1, true, SECONDS);
		});
		expect(writes).toEqual([{ value: 11, scope: 'clip-a' }]);
	});

	test('Enter writes and starts again from what it wrote: Enter then leaving is one write, two Enters with a change between two', () => {
		const e = new NumberEdit<string>();
		e.focus('clip-a', 5, SECONDS);
		e.type('6');
		expect(e.commit(SECONDS, { scope: 'x', value: 5 }).write).toEqual({ value: 6, scope: 'clip-a' });
		expect(e.blur(SECONDS, { scope: 'x', value: 6 }).write).toBeNull();

		e.focus('clip-a', 5, SECONDS);
		e.type('6');
		expect(e.commit(SECONDS, { scope: 'x', value: 5 }).write?.value).toBe(6);
		e.step(1, false, SECONDS);
		expect(e.commit(SECONDS, { scope: 'x', value: 6 }).write?.value).toBe(6.5);
		expect(e.blur(SECONDS, { scope: 'x', value: 6.5 }).write).toBeNull();
	});

	test('Escape puts the text back and writes nothing; with nothing to put back it is left to the dialog', () => {
		const e = new NumberEdit<string>();
		e.focus('clip-a', 5, SECONDS);
		expect(e.escape(SECONDS)).toBe(false);
		e.type('9');
		expect(e.escape(SECONDS)).toBe(true);
		expect(e.text).toBe('5.0');
		expect(e.blur(SECONDS, { scope: 'x', value: 5 }).write).toBeNull();
	});

	test('a field only looked at, or typed back to where it was, writes nothing', () => {
		expect(run(SECONDS, 5, () => {})).toEqual([]);
		expect(run(SECONDS, 5, (e) => e.type('5.0'))).toEqual([]);
		expect(run(SECONDS, 5, (e) => e.type('nonsense'))).toEqual([]);
	});

	test('a blur with no focus behind it reads the field as it is now', () => {
		const e = new NumberEdit<string>();
		e.type('7');
		expect(e.blur(SECONDS, { scope: 'now', value: 5 }).write).toEqual({ value: 7, scope: 'now' });
	});

	test('a word typed is refused once, with what was typed, and the box goes back', () => {
		const e = new NumberEdit<string>();
		e.focus('clip-a', 5, SECONDS);
		e.type('five');
		expect(e.commit(SECONDS, { scope: 'x', value: 5 })).toEqual({ write: null, text: '5.0', refused: 'five' });
		expect(e.blur(SECONDS, { scope: 'x', value: 5 }).refused).toBeNull();
	});

	test('a field that reads and shows its own way (a time) still steps, holds and writes once', () => {
		const fps = 25;
		const tc: NumberSpec = {
			step: 1 / fps,
			snap: false,
			min: 0,
			read: (t) => (/^\d+:\d\d$/.test(t) ? Number(t.split(':')[0]) + Number(t.split(':')[1]) / fps : null),
			show: (v) => `${Math.floor(v)}:${String(Math.round((v % 1) * fps)).padStart(2, '0')}`
		};
		const e = new NumberEdit<string>();
		expect(e.focus('t', 2, tc)).toBe('2:00');
		expect(e.step(1, false, tc)).toBe('2:01');
		expect(e.step(-1, true, tc)).toBe('1:16');
		expect(e.blur(tc, { scope: 't', value: 2 }).write).toEqual({ value: 1.64, scope: 't' });
		e.focus('t', 2, tc);
		e.type('2.5');
		expect(e.blur(tc, { scope: 't', value: 2 })).toEqual({ write: null, text: '2:00', refused: '2.5' });
	});

	test('a fresh focus drops an edit left behind', () => {
		const e = new NumberEdit<string>();
		e.focus('clip-a', 5, SECONDS);
		e.type('9');
		e.focus('clip-b', 3, SECONDS);
		expect(e.dirty).toBe(false);
		e.type('4');
		expect(e.blur(SECONDS, { scope: 'x', value: 3 }).write).toEqual({ value: 4, scope: 'clip-b' });
	});
});

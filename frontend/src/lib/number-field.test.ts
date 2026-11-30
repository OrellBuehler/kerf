import { describe, expect, test } from 'bun:test';
import { NumberEdit, entryFor, format, hold, parse, refusalText, same, sameScope, stepped, type NumberSpec } from './number-field';
import { formatField, parseFrameTime } from './time-format';

/** The editing lengths in Settings: a typed length was always held to the range and the half second. */
const SECONDS: NumberSpec = { min: 0.5, max: 60, step: 0.5, digits: 1, unit: 's', outside: 'clamp' };
/** The export's size: whole pixels from 2 to 65535, refused outside, not snapped (the engine evens a size). */
const SIZE: NumberSpec = { min: 2, max: 65535, step: 2, snap: false, digits: 0, check: (v) => (Number.isInteger(v) ? null : 'Whole pixels.') };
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

	test('a field with rules of its own reads the text as typed', () => {
		const seen: string[] = [];
		const own: NumberSpec = { step: 1, unit: 's', read: (t) => (seen.push(t), t === ' 7 s' ? 7 : null) };
		expect(parse(' 7 s', own)).toBe(7);
		expect(parse('7', own)).toBeNull();
		expect(seen).toEqual([' 7 s', '7']);
	});
});

describe('holding a value to the field', () => {
	test('inside its ends, on its step grid counted from the low end, to its digits', () => {
		expect(hold(0, SECONDS)).toBe(0.5);
		expect(hold(99, SECONDS)).toBe(60);
		expect(hold(2.74, SECONDS)).toBe(2.5);
		expect(hold(2.76, SECONDS)).toBe(3);
		expect(hold(0.1 + 0.2, { step: 0.1, min: 0 })).toBe(0.3);
	});

	test('a field that does not snap keeps what was typed', () => {
		expect(hold(1081, SIZE)).toBe(1081);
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
	test('to its digits, or as it is without an exponent, or its own way; nothing for none', () => {
		expect(format(5, SECONDS)).toBe('5.0');
		expect(format(72.5, {})).toBe('72.5');
		expect(format(0.0000001, {})).toBe('0.0000001');
		expect(format(1 / 3, { show: (v) => v.toFixed(3) })).toBe('0.333');
		expect(format(null, SECONDS)).toBe('');
		expect(format(Number.NaN, SECONDS)).toBe('');
	});
});

describe('the same number', () => {
	test('give or take noise relative to its size, so an hour in is no looser than a second in', () => {
		expect(same(0.3, 0.1 + 0.2)).toBe(true);
		expect(same(1200.0333333333333, 1200.03333333)).toBe(true);
		expect(same(36000.033333333333, 36000.0333333)).toBe(true);
		expect(same(36000, 36000 + 1 / 30)).toBe(false);
		expect(same(0, 1e-12)).toBe(true);
		expect(same(0, 1e-6)).toBe(false);
		expect(same(null, null)).toBe(true);
		expect(same(null, 0)).toBe(false);
	});
});

describe('ending an entry', () => {
	test('a field that always held a typed number to its ends still does', () => {
		expect(entryFor('7', 5, SECONDS)).toEqual({ kind: 'commit', value: 7 });
		expect(entryFor('7.3', 5, SECONDS)).toEqual({ kind: 'commit', value: 7.5 });
		expect(entryFor('500', 5, SECONDS)).toEqual({ kind: 'commit', value: 60 });
		expect(entryFor('0', 5, SECONDS)).toEqual({ kind: 'commit', value: 0.5 });
	});

	test('any other field refuses a number past an end, and writes nothing', () => {
		expect(entryFor('0', 1920, SIZE)).toEqual({ kind: 'revert', refused: { kind: 'range', min: 2, max: 65535 } });
		expect(entryFor('99999999999', 1920, SIZE)).toEqual({ kind: 'revert', refused: { kind: 'range', min: 2, max: 65535 } });
		expect(entryFor('1280', 1920, SIZE)).toEqual({ kind: 'commit', value: 1280 });
		expect(entryFor('1281', 1920, SIZE)).toEqual({ kind: 'commit', value: 1281 });
		expect(entryFor('1280.5', 1920, SIZE)).toEqual({ kind: 'revert', refused: { kind: 'check', reason: 'Whole pixels.' } });
	});

	test('a check runs before the ends: a transition of no length is refused, a short one held to the floor', () => {
		const transition: NumberSpec = { min: 0.05, step: 0.1, snap: false, outside: 'clamp', check: (v) => (v > 0 ? null : 'A transition takes some time.') };
		expect(entryFor('0', 0.5, transition)).toEqual({ kind: 'revert', refused: { kind: 'check', reason: 'A transition takes some time.' } });
		expect(entryFor('-1', 0.5, transition).kind).toBe('revert');
		expect(entryFor('0.01', 0.5, transition)).toEqual({ kind: 'commit', value: 0.05 });
		expect(entryFor('2', 0.5, transition)).toEqual({ kind: 'commit', value: 2 });
	});

	test('nothing is written for the same value, a word or an empty box: never NaN; the word and the empty box are refused', () => {
		expect(entryFor('5', 5, SECONDS)).toEqual({ kind: 'revert' });
		expect(entryFor('5.1', 5, SECONDS)).toEqual({ kind: 'revert' });
		expect(entryFor('abc', 5, SECONDS)).toEqual({ kind: 'revert', refused: { kind: 'word' } });
		expect(entryFor('', 5, SECONDS)).toEqual({ kind: 'revert', refused: { kind: 'blank' } });
	});

	test('an optional field emptied writes none, once', () => {
		const opt = { ...SECONDS, optional: true };
		expect(entryFor('', 5, opt)).toEqual({ kind: 'commit', value: null });
		expect(entryFor('', null, opt)).toEqual({ kind: 'revert' });
		expect(entryFor('3', null, opt)).toEqual({ kind: 'commit', value: 3 });
	});

	test('what a field’s own rules read is theirs to take, and is written exactly: no grid, no rounding, no ends', () => {
		const own: NumberSpec = { step: 1, min: 0, max: 1, read: (t) => (t === 'third' ? 1 / 3 : t === 'big' ? 7 : null) };
		expect(entryFor('third', 0, own)).toEqual({ kind: 'commit', value: 1 / 3 });
		expect(entryFor('big', 0, own)).toEqual({ kind: 'commit', value: 7 });
		expect(entryFor('nope', 0, own)).toEqual({ kind: 'revert', refused: { kind: 'word' } });
		// the ends still hold the arrows
		expect(stepped('third', 0, 1, true, own)).toBe(1);
	});

	test('a refusal in words', () => {
		expect(refusalText({ kind: 'blank' })).toBe('Enter a number.');
		expect(refusalText({ kind: 'word' })).toBe('Not a number.');
		expect(refusalText({ kind: 'range', min: 2, max: 65535 })).toBe('Between 2 and 65535.');
		expect(refusalText({ kind: 'range', min: 0.01 })).toBe('At least 0.01.');
		expect(refusalText({ kind: 'range', max: 9 })).toBe('At most 9.');
		expect(refusalText({ kind: 'check', reason: 'Whole pixels.' })).toBe('Whole pixels.');
	});
});

describe('the arrows', () => {
	test('a step, Shift ten, held to the ends whatever the field does with a typed number', () => {
		expect(stepped('5', 5, 1, false, SECONDS)).toBe(5.5);
		expect(stepped('5', 5, -1, true, SECONDS)).toBe(0.5);
		expect(stepped('59', 59, 1, true, SECONDS)).toBe(60);
		expect(stepped('65534', 65534, 1, true, SIZE)).toBe(65535);
		expect(stepped('3', 3, -1, true, SIZE)).toBe(2);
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

	test('a field held by an edit in flight drops what was typed before it began', () => {
		const e = new NumberEdit<string>();
		e.focus('clip-a', 5, SECONDS);
		e.type('9');
		expect(e.drop(SECONDS)).toBe('5.0');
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

	test('a refused entry is said once, with what was typed and why, and the box goes back', () => {
		const e = new NumberEdit<string>();
		e.focus('clip-a', 1920, SIZE);
		e.type('0');
		expect(e.commit(SIZE, { scope: 'x', value: 1920 })).toEqual({
			write: null,
			text: '1920',
			refused: { typed: '0', why: { kind: 'range', min: 2, max: 65535 } }
		});
		expect(e.blur(SIZE, { scope: 'x', value: 1920 }).refused).toBeNull();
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

describe('a time field: timecode read and shown on frames, the arrows a frame', () => {
	// The Inspector's `timeRow`: `read` / `show` are `timeDisplay`'s `parseFrame` / `field` (`time-format.ts`).
	for (const fps of [30, 29.97, 25]) {
		const tc: NumberSpec = { step: 1 / fps, snap: false, read: (t) => parseFrameTime(t, fps, 'timecode'), show: (v) => formatField(v, fps, 'timecode') };
		const at = (frame: number) => parseFrameTime(formatField(frame / fps, fps, 'timecode'), fps, 'timecode')!;

		for (const [name, frame] of [
			['20 minutes', Math.round(1200 * fps) + 1],
			['an hour', Math.round(3600 * fps) + 1],
			['ten hours', Math.round(36000 * fps) + 1]
		] as const) {
			const start = at(frame);
			const edit = (keys: (e: NumberEdit<string>) => void) => {
				const e = new NumberEdit<string>();
				e.focus('title', start, tc);
				keys(e);
				return e.blur(tc, { scope: 'title', value: start }).write;
			};

			test(`${fps} fps, ${name} in: the same timecode typed again writes nothing`, () => {
				expect(edit((e) => e.type(formatField(start, fps, 'timecode')))).toBeNull();
			});

			test(`${fps} fps, ${name} in: up then down writes nothing`, () => {
				expect(
					edit((e) => {
						e.step(1, false, tc);
						e.step(-1, false, tc);
					})
				).toBeNull();
				expect(
					edit((e) => {
						e.step(1, true, tc);
						e.step(-1, false, tc);
						e.step(-1, true, tc);
						e.step(1, false, tc);
					})
				).toBeNull();
			});

			test(`${fps} fps, ${name} in: a real change writes the parsed frame time exactly`, () => {
				const w = edit((e) => {
					e.step(1, false, tc);
					e.step(1, false, tc);
				});
				expect(w).toEqual({ value: at(frame + 2), scope: 'title' });
				const typed = formatField(at(frame + 5), fps, 'timecode');
				expect(edit((e) => e.type(typed))).toEqual({ value: parseFrameTime(typed, fps, 'timecode')!, scope: 'title' });
			});

			test(`${fps} fps, ${name} in: a stored time off its frame, typed back as its timecode, writes nothing`, () => {
				const e = new NumberEdit<string>();
				const off = Number(start.toPrecision(12));
				e.focus('title', off, tc);
				e.type(formatField(off, fps, 'timecode'));
				expect(e.blur(tc, { scope: 'title', value: off }).write).toBeNull();
			});
		}
	}
});

describe('a time stored off its frame', () => {
	// A new Text title at 29.97 fps ends at 3.0 s, which is no frame of that rate; a 25 fps clip on a 30 fps cut has its In
	// at 1/30 s, no frame of 25. Each reads as the frame it is nearest; typed back or stepped up and down again it is the
	// stored time, and nothing is written. A step that changes what the box shows writes that frame exactly.
	const cases = [
		{ name: 'a title’s end at 29.97 fps', fps: 29.97, stored: 3.0, mode: 'timecode' as const },
		{ name: 'an In of 1/30 s on a 25 fps clip', fps: 25, stored: 1 / 30, mode: 'timecode' as const },
		{ name: 'a title’s end at 29.97 fps, in seconds', fps: 29.97, stored: 3.0, mode: 'seconds' as const }
	];
	for (const { name, fps, stored, mode } of cases) {
		const tc: NumberSpec = { step: 1 / fps, snap: false, read: (t) => parseFrameTime(t, fps, mode), show: (v) => formatField(v, fps, mode) };
		const edit = (keys: (e: NumberEdit<string>) => void) => {
			const e = new NumberEdit<string>();
			e.focus('x', stored, tc);
			keys(e);
			return e.blur(tc, { scope: 'x', value: stored }).write;
		};

		test(`${name}: it is off its frame, and reads as a frame`, () => {
			const shown = formatField(stored, fps, mode);
			expect(parseFrameTime(shown, fps, mode)).not.toBe(stored);
		});

		test(`${name}: typed back, nothing is written`, () => {
			expect(edit((e) => e.type(formatField(stored, fps, mode)))).toBeNull();
		});

		test(`${name}: up then down, nothing is written`, () => {
			expect(
				edit((e) => {
					e.step(1, false, tc);
					e.step(-1, false, tc);
				})
			).toBeNull();
			expect(
				edit((e) => {
					e.step(1, true, tc);
					e.step(1, false, tc);
					e.step(-1, false, tc);
					e.step(-1, true, tc);
				})
			).toBeNull();
		});

		test(`${name}: up writes the next frame's time exactly`, () => {
			const w = edit((e) => e.step(1, false, tc));
			const next = formatField(parseFrameTime(formatField(stored, fps, mode), fps, mode)! + 1 / fps, fps, mode);
			expect(next).not.toBe(formatField(stored, fps, mode));
			expect(w).toEqual({ value: parseFrameTime(next, fps, mode)!, scope: 'x' });
		});
	}
});

describe('which scope a write in flight is shown on', () => {
	test('the same value, or a scope rebuilt with the same fields', () => {
		expect(sameScope('clip-a', 'clip-a')).toBe(true);
		expect(sameScope('clip-a', 'clip-b')).toBe(false);
		expect(sameScope({ clipId: 'a', time: 1 }, { clipId: 'a', time: 1 })).toBe(true);
		expect(sameScope({ clipId: 'a', time: 1 }, { clipId: 'b', time: 1 })).toBe(false);
		expect(sameScope({ clipId: 'a' }, { clipId: 'a', time: 1 })).toBe(false);
		expect(sameScope<unknown>(undefined, undefined)).toBe(true);
		expect(sameScope<unknown>(null, {})).toBe(false);
	});
});

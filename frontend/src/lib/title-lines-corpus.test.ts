import { describe, expect, test } from 'bun:test';
import corpus from './fixtures/title-lines-corpus.json';
import { plainTitleEdit, plainTitleRefusal, plainTitleText, titleHasBox } from './title-editor';
import { boxPadding } from './titles';
import { lineOffset, linePitch, MAX_TITLE_LINES, splitTitleLines, textPx, titleDraws, titleDrawsBox, titleLines, titleLinesRefusal } from './title-lines';
import type { TextOverlay } from './types';

// The differential test for `title-lines.ts`, a port of kerf-core's `model/title_lines.rs`: the engine writes down texts,
// what each draws as (with a box and without), what an edit may leave it as, and the baselines of every count at several
// font sizes (`fixtures/title-lines-corpus.json`), and every one is replayed here. Regenerate with
// `KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- title_lines_corpus` after an intended change.

type Verdict = { ok: true } | { err: string };
interface TextCase {
	text: string;
	split: string[];
	held: string[];
	plain: { text: string; line: { index: number; count: number } | null }[];
	boxed: { text: string; line: { index: number; count: number } | null }[];
	check: Verdict;
	check_boxed: Verdict;
	check_unreadable_box: Verdict;
}
interface Baselines {
	px: number;
	count: number;
	pitch: number;
	offsets: number[];
}
interface BoxCase {
	bg: string;
	draws_box: boolean;
	draws: { text: string; line: { index: number; count: number } | null }[];
	check: Verdict;
}
interface Sizes {
	frame_h: number;
	size: number;
	px: number;
}
const data = corpus as { max_lines: number; boxes: BoxCase[]; texts: TextCase[]; baselines: Baselines[]; sizes: Sizes[] };

/** The refusal the page gives for a text, as the engine's verdict says it (`ok` is `null`). */
const verdict = (v: Verdict) => ('err' in v ? v.err : null);

describe('the title lines corpus', () => {
	test('is the same cap', () => {
		expect(data.max_lines).toBe(MAX_TITLE_LINES);
	});

	test('has texts and every count', () => {
		expect(data.texts.length).toBeGreaterThanOrEqual(15);
		expect(data.baselines.length).toBe(8 * MAX_TITLE_LINES);
	});

	for (const c of data.texts) {
		test(`draws ${JSON.stringify(c.text)}`, () => {
			expect(splitTitleLines(c.text)).toEqual(c.split);
			expect(titleLines(c.text)).toEqual(c.held);
			expect(titleDraws(c.text, false)).toEqual(c.plain);
			expect(titleDraws(c.text, true)).toEqual(c.boxed);
		});
		test(`is refused as the engine refuses ${JSON.stringify(c.text)}`, () => {
			expect(titleLinesRefusal(c.text, false)).toBe(verdict(c.check));
			expect(titleLinesRefusal(c.text, true)).toBe(verdict(c.check_boxed));
			// A box FFmpeg cannot read is not drawn: the page reads the colour as the engine does, so it is the same verdict.
			expect(titleLinesRefusal(c.text, titleDrawsBox('not a colour'))).toBe(verdict(c.check_unreadable_box));
		});
	}

	// A title has a box only in a colour the engine reads (`TextOverlay::draws_box`): the page decides the title's lines, its
	// field and its handle's padding by the same answer, in both directions (a box it takes for none draws no lines of its own).
	for (const c of data.boxes) {
		test(`takes ${JSON.stringify(c.bg)} as ${c.draws_box ? 'a box' : 'no box'} as the engine does`, () => {
			expect(titleDrawsBox(c.bg)).toBe(c.draws_box);
			expect(titleHasBox({ bg: c.bg })).toBe(c.draws_box);
			const o = { text: 'Name\nRole', bg: c.bg } as TextOverlay;
			expect(titleDraws(o.text, titleHasBox(o))).toEqual(c.draws);
			expect(titleLinesRefusal(o.text, titleHasBox(o))).toBe(verdict(c.check));
			// What the field opens on, and what an edit of it is: the lines when there is no box, one line when there is.
			expect(plainTitleText(o)).toBe(c.draws_box ? 'Name Role' : 'Name\nRole');
			expect(plainTitleRefusal(o, 'a\nb')).toBeNull();
			expect(plainTitleRefusal(o, '1\n2\n3\n4\n5\n6\n7\n8\n9') === null).toBe(c.draws_box);
			expect(plainTitleEdit(o, 'Name\nRole')).toBeNull();
			expect(plainTitleEdit(o, 'Name\nRole\nMore')).toBe(c.draws_box ? 'Name Role More' : 'Name\nRole\nMore');
			expect(boxPadding({ ...o, size: 0.05 } as TextOverlay, 1000) > 0).toBe(c.draws_box);
		});
	}

	test('has boxes of both kinds', () => {
		expect(data.boxes.some((c) => c.draws_box)).toBe(true);
		expect(data.boxes.some((c) => !c.draws_box && c.bg !== '')).toBe(true);
		expect(data.boxes.some((c) => !c.draws_box && c.draws.length > 1)).toBe(true);
	});

	for (const b of data.baselines) {
		test(`puts ${b.count} lines of ${b.px} px on the engine's baselines`, () => {
			expect(linePitch(b.px)).toBe(b.pitch);
			const offsets = Array.from({ length: b.count }, (_, index) => lineOffset({ index, count: b.count }, b.px));
			expect(offsets).toEqual(b.offsets);
		});
	}

	for (const s of data.sizes) {
		test(`sizes a ${s.size} font on a ${s.frame_h} px frame as ${s.px} px`, () => {
			expect(textPx(s.frame_h, s.size)).toBe(s.px);
		});
	}
});

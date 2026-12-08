import { describe, expect, test } from 'bun:test';
import corpus from './fixtures/title-lines-corpus.json';
import { lineOffset, linePitch, MAX_TITLE_LINES, splitTitleLines, textPx, titleDraws, titleLines, titleLinesRefusal } from './title-lines';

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
interface Sizes {
	frame_h: number;
	size: number;
	px: number;
}
const data = corpus as { max_lines: number; texts: TextCase[]; baselines: Baselines[]; sizes: Sizes[] };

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
			// A box FFmpeg cannot read is not drawn; the page only knows a box is set, so it is the stricter of the two.
			if ('ok' in c.check_unreadable_box) expect(titleLinesRefusal(c.text, false)).toBeNull();
		});
	}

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

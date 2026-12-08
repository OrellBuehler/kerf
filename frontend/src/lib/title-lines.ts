// A plain title's lines — pure, a port of kerf-core's `model/title_lines.rs`, replayed by `title-lines-corpus.test.ts`
// against what the engine writes (`fixtures/title-lines-corpus.json`).
//
// A title is several lines when its text has a line break: each is drawn by its own `drawtext`, centred on the title's
// position, at a pitch Kerf sets itself (FFmpeg's own line pitch differs between builds). A title with a box stays one
// line: its breaks are the spaces they always were.

import { validColor } from './title-color';

/** Most lines a title draws (`MAX_TITLE_LINES`): an edit of more is refused, a stored one folds into the last line. */
export const MAX_TITLE_LINES = 8;

/** The distance between two baselines, in font sizes (`LINE_PITCH_EM`). */
export const LINE_PITCH_EM = 1.2;

/** How far below the middle of a line's slot its baseline sits, in font sizes (`LINE_BASELINE_EM`). */
export const LINE_BASELINE_EM = 0.35;

/** Whether a title with this `bg` is drawn with a box (`TextOverlay::draws_box`): it has one, in a colour FFmpeg reads. One it
 *  cannot read is no box (`drawtext` is never given it), so a title with one is as many lines as its text says. */
export const titleDrawsBox = (bg: string | null | undefined): boolean => !!bg && validColor(bg);

/** Which slot of a title of several lines a line is: `index` of `count` (blank lines in the middle count, draw nothing). */
export interface TextLine {
	index: number;
	count: number;
}

/** What `drawtext` is asked to draw for a title's text: the text, and its slot when the title is several lines. */
export interface TitleDraw {
	text: string;
	line: TextLine | null;
}

/** Rust's `char::is_whitespace` (the Unicode `White_Space` property), as the lines' blank test and `trim` read it. Not
 *  JS `\s`, which also takes U+FEFF. */
const WHITE = '\\u0009-\\u000d\\u0020\\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000';
const BLANK = new RegExp(`^[${WHITE}]*$`);
const TRIM = new RegExp(`^[${WHITE}]+|[${WHITE}]+$`, 'g');
const BREAK = /[\r\n\u2028\u2029]/;

/** Rust's `char::is_control`: the Unicode `Cc` category. */
const isControl = (c: string) => {
	const n = c.codePointAt(0) ?? 0;
	return n <= 0x1f || (n >= 0x7f && n <= 0x9f);
};

/** Whether `text` has a line break in it: LF, CR (CRLF is one break), U+2028 or U+2029. */
export const hasLineBreak = (text: string): boolean => BREAK.test(text);

/** The lines of a title as written, each as `drawtext` draws it (control characters but the tab dropped), with the blank
 *  lines at either end gone. A blank line between two others stays, for it holds its place. There may be more than
 *  `MAX_TITLE_LINES`. */
export function splitTitleLines(text: string): string[] {
	const lines: string[] = [];
	let line = '';
	const chars = [...text];
	for (let i = 0; i < chars.length; i++) {
		const c = chars[i];
		if (c === '\r') {
			if (chars[i + 1] === '\n') i++;
			lines.push(line);
			line = '';
		} else if (c === '\n' || c === '\u2028' || c === '\u2029') {
			lines.push(line);
			line = '';
		} else if (isControl(c) && c !== '\t') {
			// dropped
		} else {
			line += c;
		}
	}
	lines.push(line);
	while (lines.length && BLANK.test(lines[lines.length - 1])) lines.pop();
	let lead = 0;
	while (lead < lines.length && BLANK.test(lines[lead])) lead++;
	lines.splice(0, lead);
	return lines;
}

/** `splitTitleLines` held to `MAX_TITLE_LINES`: what is over joins the last line with a space. */
export function titleLines(text: string): string[] {
	const lines = splitTitleLines(text);
	if (lines.length > MAX_TITLE_LINES) {
		const tail = lines.splice(MAX_TITLE_LINES - 1);
		lines.push(
			tail
				.map((l) => l.replace(TRIM, ''))
				.filter((l) => l !== '')
				.join(' ')
		);
	}
	return lines;
}

/** What a title's text is drawn as: one draw with no slot, or one per non-blank line of two or more. A text with no break
 *  and a title with a `boxed` box are drawn whole, as they always were (the text passed on unchanged). */
export function titleDraws(text: string, boxed: boolean): TitleDraw[] {
	const whole = (): TitleDraw[] => [{ text, line: null }];
	if (boxed || !hasLineBreak(text)) return whole();
	const lines = titleLines(text);
	if (lines.length === 0) return whole();
	if (lines.length === 1) return [{ text: lines[0], line: null }];
	const count = lines.length;
	return lines.flatMap((l, index) => (BLANK.test(l) ? [] : [{ text: l, line: { index, count } }]));
}

/** Rust's `f64::round`: halves away from zero (`Math.round` takes them up). */
const round = (x: number) => Math.sign(x) * Math.round(Math.abs(x));

/** The pixel size of the font a title is drawn in on a frame `frameH` high (`text_px`): `drawtext`'s `fontsize`. */
export const textPx = (frameH: number, size: number): number => Math.max(1, round(frameH * size));

/** The distance between two baselines of a title in a font of `px` pixels (`line_pitch`). */
export const linePitch = (px: number): number => Math.max(1, round(px * LINE_PITCH_EM));

/** How many pixels below the title's position the baseline of `line` sits, in a font of `px` pixels (`line_offset`), to the
 *  quarter pixel. */
export function lineOffset(line: TextLine, px: number): number {
	const offset = ((2 * line.index - (line.count - 1)) * linePitch(px)) / 2 + LINE_BASELINE_EM * px;
	return round(offset * 4) / 4;
}

/** Why a text could not be the text of a title that has (`boxed`) a box or has not, in the engine's words (`check_lines`);
 *  `null` when it can. */
export function titleLinesRefusal(text: string, boxed: boolean): string | null {
	const lines = splitTitleLines(text).length;
	if (lines > MAX_TITLE_LINES) return `a title has at most ${MAX_TITLE_LINES} lines; this one has ${lines}`;
	if (lines > 1 && boxed) return 'a title with a box is one line: clear its box (bg) to put the text on several lines';
	return null;
}

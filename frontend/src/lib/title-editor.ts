// What the Preview's in-place title editor offers and writes — pure.
//
// A title is typed where it is drawn: a double-click on its box in the Preview (or Enter on the selected box) opens a
// field over it, one edit when the field is left (Enter, or focus going elsewhere in the window), none on Escape. What
// the field may hold is what the engine can draw, and it opens on the text as it is drawn:
//  - a plain title (`TextOverlay`) is FFmpeg's `drawtext`, which draws one line: the engine turns a line break into a
//    space (`clean_drawtext`), and the GPU preview's text path takes the same text (`text_as_drawn`). So the field is one
//    line, opens on the stored text with each break a space (an agent may have written `Name\nRole`), and a pasted break
//    is the space the render would draw.
//  - an animated preset title takes a second line only as its subtitle (`fade_up`, `typewriter`, `lower_third`; not
//    `word_pop`): each of the two is drawn on one line (`clean_text` collapses whitespace), so the field is two lines —
//    the text, then the subtitle, each flattened as drawn — and no more.
//  - a custom or template title's text is in its source or its template's controls (the Inspector): no field here.

import { takesParam } from './svg-titles';
import type { SvgOverlay, SvgOverlayPatch, SvgPresetInfo, SvgPresetKind, TextOverlay } from './types';

/** What the field under a plain title says about its one line. */
export const PLAIN_TITLE_NOTE = 'One line. For a name over a role, use the animated Lower third.';

/** Every line break `clean_drawtext` turns into a space: LF, CR, CRLF (once), U+2028, U+2029. */
const BREAK = /\r\n|[\r\n\u2028\u2029]/g;

/** The control characters `clean_drawtext` drops (`c if c.is_control() && !blank(c) => {}`): Rust's `is_control` is the
 *  Unicode `Cc` category, U+0000–001F and U+007F–009F (U+0085 among them), and `blank` keeps the tab (the space is no
 *  control). LF and CR are spaces by then. */
const DRAWTEXT_DROPS = /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]/g;

/** A plain title's text as drawtext draws it (`clean_drawtext`): each line break one space, the other control characters
 *  but the tab gone. What the field opens on. */
export const drawnTitleText = (text: string): string => text.replace(BREAK, ' ').replace(DRAWTEXT_DROPS, '');

/** A plain title's typed text as it is written: one line, a break the space the render draws. `null` when it draws
 *  what the title already draws (nothing typed, or only a break turned into the space it was drawn as). */
export function plainTitleEdit(o: Pick<TextOverlay, 'text'>, typed: string): string | null {
	const text = drawnTitleText(typed);
	return text === drawnTitleText(o.text) ? null : text;
}

/** Whether a preset draws a subtitle (its listing, else what kerf-core's presets take: all but Word pop). */
export function presetTakesSubtitle(kind: SvgPresetKind, info: SvgPresetInfo | undefined): boolean {
	return info ? takesParam(info, 'subtitle') : kind !== 'word_pop';
}

/** How many lines the field over an animated title has: 2 (text, subtitle), 1, or 0 for a title with no preset (its
 *  text is not one the page sets). */
export function presetLines(o: Pick<SvgOverlay, 'preset'>, info: SvgPresetInfo | undefined): 0 | 1 | 2 {
	if (!o.preset) return 0;
	return presetTakesSubtitle(o.preset.kind, info) ? 2 : 1;
}

/** Rust's `char::is_whitespace`, what `split_whitespace` splits on: the Unicode `White_Space` property. Not JS `\s`,
 *  which also takes U+FEFF (a byte-order mark the engine draws as a character, not a gap). */
const RUST_WHITESPACE = /[\u0009-\u000d\u0020\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+/;

/** A preset line as `presets.rs`' `clean_text` draws it: control characters (`Cc`, a break among them) are spaces, runs of
 *  white space (Rust's set) one space, none at either end. (It also keeps 200 characters; a longer one is refused before
 *  that.) */
export const drawnPresetLine = (s: string): string =>
	s
		.replace(/[\u0000-\u001f\u007f-\u009f]/g, ' ')
		.split(RUST_WHITESPACE)
		.filter(Boolean)
		.join(' ');

/** What the field opens with: the text, and the subtitle on the second line when there is room for one, each as it is
 *  drawn — so a break stored inside the text stays in the text. */
export function presetText(o: Pick<SvgOverlay, 'preset'>, lines: 0 | 1 | 2): string {
	const p = o.preset?.params;
	if (!p) return '';
	const text = drawnPresetLine(p.text);
	const subtitle = p.subtitle ? drawnPresetLine(p.subtitle) : '';
	return lines === 2 && subtitle ? `${text}\n${subtitle}` : text;
}

/** A field of `lines` lines holds no more: a paste of more is folded into the last one, a break as a space. */
export function fitLines(value: string, lines: 1 | 2): string {
	const parts = value.split(BREAK);
	if (parts.length <= lines) return value;
	return lines === 1 ? parts.join(' ') : `${parts[0]}\n${parts.slice(1).join(' ')}`;
}

/** The most characters a preset's text or subtitle may have (`MAX_TEXT_CHARS` in `presets.rs`). */
export const MAX_PRESET_CHARS = 200;

/** What the field writes on an animated preset title: every parameter (the backend defaults a missing one), the first
 *  line as the text and — with room for it — the second as the subtitle (none when empty). `null` when it draws what the
 *  title draws already; a refusal in the engine's words (`check_params`) when there is no text or a line is too long —
 *  known before the field is left, so it can stay open with what was typed. */
export function presetEdit(o: Pick<SvgOverlay, 'preset'>, typed: string, lines: 1 | 2): { patch: SvgOverlayPatch } | { refused: string } | null {
	const p = o.preset?.params;
	if (!p) return null;
	const fitted = fitLines(typed, lines).split(BREAK);
	const text = fitted[0] ?? '';
	const subtitle = lines === 2 ? (drawnPresetLine(fitted[1] ?? '') ? fitted[1] : null) : (p.subtitle ?? null);
	if (!drawnPresetLine(text)) return { refused: 'a preset needs some text' };
	for (const [what, line] of [['text', text], ['subtitle', subtitle]] as const) {
		if (line && [...line].length > MAX_PRESET_CHARS) return { refused: `${what} is limited to ${MAX_PRESET_CHARS} characters` };
	}
	const drawn = (s: string | null | undefined) => (s ? drawnPresetLine(s) : '');
	if (drawn(text) === drawn(p.text) && drawn(subtitle) === drawn(p.subtitle)) return null;
	return { patch: { preset_params: { ...p, text, subtitle } } };
}

/** Where a preset draws its text, in fractions of the artwork (its `viewBox` is the frame it was drawn for), from
 *  `presets.rs`' own layout: the lower third starts at 6 % across, its bar at 74 % down, the name and the subtitle under
 *  it; the others centre theirs on the middle of the frame. The field opens there, not in the middle of a box that is
 *  usually the whole frame. */
export function presetTextAnchor(kind: SvgPresetKind): { x: number; y: number; align: 'start' | 'middle'; valign: 'top' | 'middle' } {
	return kind === 'lower_third' ? { x: 0.06, y: 0.74, align: 'start', valign: 'top' } : { x: 0.5, y: 0.5, align: 'middle', valign: 'middle' };
}

/** A point of the artwork (fractions of its `art` frame) as fractions of the delivery frame (`frame`), the artwork being
 *  fitted "contain", centred, into the title's placement rectangle (`rect`, fractions of the delivery frame). */
export function artworkPoint(
	rect: { x: number; y: number; width: number; height: number },
	frame: { width: number; height: number },
	art: { width: number; height: number },
	at: { x: number; y: number }
): { x: number; y: number } {
	const rw = rect.width * frame.width;
	const rh = rect.height * frame.height;
	const s = Math.min(rw / art.width, rh / art.height);
	const left = rect.x * frame.width + (rw - art.width * s) / 2;
	const top = rect.y * frame.height + (rh - art.height * s) / 2;
	return { x: (left + at.x * art.width * s) / frame.width, y: (top + at.y * art.height * s) / frame.height };
}

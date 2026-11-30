// What the Preview's in-place title editor offers and writes — pure.
//
// A title is typed where it is drawn: a double-click on its box in the Preview (or Enter on the selected box) opens a
// field over it, one edit when the field is left (Enter, or focus going elsewhere in the window), none on Escape. What
// the field may hold is what the engine can draw:
//  - a plain title (`TextOverlay`) is FFmpeg's `drawtext`, which draws one line: the engine turns a line break into a
//    space (`clean_drawtext`), and the GPU preview's text path takes the same text (`text_as_drawn`). So the field is one
//    line, and a pasted break is the space the render would draw.
//  - an animated preset title takes a second line only as its subtitle (`fade_up`, `typewriter`, `lower_third`; not
//    `word_pop`): each of the two is drawn on one line (`clean_text` collapses whitespace), so the field is two lines —
//    the text, then the subtitle — and no more.
//  - a custom or template title's text is in its source or its template's controls (the Inspector): no field here.

import { takesParam } from './svg-titles';
import type { SvgOverlay, SvgOverlayPatch, SvgPresetInfo, SvgPresetKind, TextOverlay } from './types';

/** What the field under a plain title says about its one line. */
export const PLAIN_TITLE_NOTE = 'One line. For a name over a role, use the animated Lower third.';

/** Every line break a field or a paste can bring (CRLF counts once). */
const BREAK = /\r\n|[\r\n\u2028\u2029]/g;

/** A plain title's typed text as it is written: one line, a break the space the render draws. `null` when it is what
 *  the title already says. */
export function plainTitleEdit(o: Pick<TextOverlay, 'text'>, typed: string): string | null {
	const text = typed.replace(BREAK, ' ');
	return text === o.text ? null : text;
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

/** What the field opens with: the text, and the subtitle on the second line when there is room for one. */
export function presetText(o: Pick<SvgOverlay, 'preset'>, lines: 0 | 1 | 2): string {
	const p = o.preset?.params;
	if (!p) return '';
	return lines === 2 && p.subtitle ? `${p.text}\n${p.subtitle}` : p.text;
}

/** A field of `lines` lines holds no more: a paste of more is folded into the last one, a break as a space. */
export function fitLines(value: string, lines: 1 | 2): string {
	const parts = value.split(BREAK);
	if (parts.length <= lines) return value;
	return lines === 1 ? parts.join(' ') : `${parts[0]}\n${parts.slice(1).join(' ')}`;
}

/** What the field writes on an animated preset title: every parameter (the backend defaults a missing one), the first
 *  line as the text and — with room for it — the second as the subtitle (none when empty). `null` when nothing changed;
 *  a refusal in the engine's words when there is no text. */
export function presetEdit(o: Pick<SvgOverlay, 'preset'>, typed: string, lines: 1 | 2): { patch: SvgOverlayPatch } | { refused: string } | null {
	const p = o.preset?.params;
	if (!p) return null;
	const fitted = fitLines(typed, lines).split(BREAK);
	const text = fitted[0] ?? '';
	const subtitle = lines === 2 ? (fitted[1]?.trim() ? fitted[1] : null) : (p.subtitle ?? null);
	if (!text.trim()) return { refused: 'a preset needs some text' };
	if (text === p.text && subtitle === (p.subtitle ?? null)) return null;
	return { patch: { preset_params: { ...p, text, subtitle } } };
}

import { lineOffset, textPx, titleDraws, titleDrawsBox } from './title-lines';
import type { TextKeyframe, TextOverlay } from './types';

/** Shortest a title may be made by dragging or typing its edges, seconds. */
export const MIN_TITLE = 0.1;
/** Bounds a title's font height may be dragged between (the Inspector slider's range, widened). */
export const TITLE_SIZE_MIN = 0.02;
export const TITLE_SIZE_MAX = 0.3;
/** The family the engine draws a title with when it names none, or names one that is not installed. */
export const DEFAULT_TITLE_FONT = "'Geist Variable'";
/** The CSS family list a title is drawn in: its own family, then the shipped default. */
export function titleFamily(o: Pick<TextOverlay, 'font'>): string {
	const own = o.font?.replace(/['\\]/g, '');
	return `${own ? `'${own}', ` : ''}${DEFAULT_TITLE_FONT}, sans-serif`;
}

/** How tall a title's handle is, as a multiple of its font size, when the text cannot be measured. */
export const FALLBACK_INK = 0.9;
/** The ink of a string in em: how far its glyphs reach above and below the baseline, and the font's own
 *  ascent and descent (absent in engines without `fontBoundingBox*`). */
export interface InkMetrics {
	ascent: number;
	descent: number;
	fontAscent?: number;
	fontDescent?: number;
}
export type MeasureInk = (text: string, bold: boolean, family: string) => InkMetrics | null;

/** The size the canvas measures at: large enough that its rounding does not show. */
const MEASURE_PX = 100;
interface InkContext {
	font: string;
	measureText(text: string): {
		actualBoundingBoxAscent: number;
		actualBoundingBoxDescent: number;
		fontBoundingBoxAscent?: number;
		fontBoundingBoxDescent?: number;
	};
}

/** [`InkMetrics`] of `text` from a 2D context, or null when it cannot say. */
export function inkFromContext(ctx: InkContext, text: string, bold: boolean, family: string): InkMetrics | null {
	ctx.font = `${bold ? 700 : 400} ${MEASURE_PX}px ${family}`;
	const m = ctx.measureText(text);
	const em = (v: number | undefined) => (v !== undefined && Number.isFinite(v) ? v / MEASURE_PX : undefined);
	const [ascent, descent] = [em(m.actualBoundingBoxAscent), em(m.actualBoundingBoxDescent)];
	if (ascent === undefined || descent === undefined) return null;
	return { ascent, descent, fontAscent: em(m.fontBoundingBoxAscent), fontDescent: em(m.fontBoundingBoxDescent) };
}

const inkCache = new Map<string, InkMetrics | null>();
let inkContext: InkContext | null | undefined;

/** [`inkFromContext`] on the page's own canvas, cached; null where there is no canvas (tests, SSR). */
export const measureInk: MeasureInk = (text, bold, family) => {
	if (inkContext === undefined) {
		inkContext =
			typeof document !== 'undefined' && typeof document.createElement === 'function'
				? (document.createElement('canvas').getContext?.('2d') as InkContext | null | undefined) ?? null
				: null;
	}
	if (!inkContext) return null;
	const key = `${bold ? 1 : 0}|${family}|${text}`;
	const hit = inkCache.get(key);
	if (hit !== undefined) return hit;
	const ink = inkFromContext(inkContext, text, bold, family);
	// A face that has not loaded yet measures as its fallback: do not remember that.
	if (document.fonts?.check(`${bold ? 700 : 400} ${MEASURE_PX}px ${family}`, text) !== false) {
		if (inkCache.size >= 512) inkCache.clear();
		inkCache.set(key, ink);
	}
	return ink;
};

/**
 * The box the engine draws a title in, for its handle, in em of the font size. `drawtext`'s `text_h`
 * is the **ink** of the string (`H` is 0.71 of the font size in Geist, `x` 0.53, `Hxg` 0.87, a full stop
 * 0.11), not the font's line height (1.30 for Geist), so the handle is as tall as the glyphs reach
 * above and below the baseline, measured in the family the engine draws. `shift` moves the glyphs
 * (em, down is positive) from where a line box of that height puts them to where the engine centres the
 * ink. A string that cannot be measured is [`FALLBACK_INK`] tall.
 */
export function inkBox(
	o: Pick<TextOverlay, 'text' | 'font' | 'bold'>,
	measure: MeasureInk = measureInk
): { height: number; shift: number } {
	const ink = measure(o.text, !!o.bold, titleFamily(o));
	if (!ink || !(ink.ascent + ink.descent > 0.05)) return { height: FALLBACK_INK, shift: 0 };
	const inkMid = (ink.ascent - ink.descent) / 2;
	const lineMid = ink.fontAscent !== undefined && ink.fontDescent !== undefined ? (ink.fontAscent - ink.fontDescent) / 2 : inkMid;
	return { height: ink.ascent + ink.descent, shift: inkMid - lineMid };
}
/** One line of a title of several, as the handle draws it: `top` and `height` are the line's ink (em of the font size,
 *  `top` below the title's position, which is where the engine puts the line's baseline less its ascent), `shift` moves the
 *  glyphs from where a line box of that height puts them to the ink (as [`inkBox`]'s). */
export interface LineInk {
	text: string;
	top: number;
	height: number;
	shift: number;
}

/**
 * The handle of a title of several lines: each line's ink where the engine draws it (`lineOffset`, from the font's pixel
 * size on a frame `frameH` high), and the block they span. The block is not centred on the title's position: the lines
 * are, by their slots, and a baseline sits 0.35 em below the middle of its slot. Null for a title of one line (a text with no
 * break, one with a box, one that is one line once its blank edges are gone), whose handle is [`inkBox`]'s.
 */
export function linesBox(
	o: Pick<TextOverlay, 'text' | 'font' | 'bold' | 'size' | 'bg'>,
	frameH: number | undefined,
	measure: MeasureInk = measureInk
): { top: number; height: number; lines: LineInk[] } | null {
	const draws = titleDraws(o.text, titleDrawsBox(o.bg));
	if (!draws[0]?.line) return null;
	const px = textPx(frameH && frameH > 0 ? frameH : DEFAULT_FRAME_H, o.size);
	const family = titleFamily(o);
	const lines = draws.map((d): LineInk => {
		const ink = measure(d.text, !!o.bold, family);
		const known = ink && ink.ascent + ink.descent > 0.05;
		const [ascent, descent] = known ? [ink.ascent, ink.descent] : [FALLBACK_INK * 0.8, FALLBACK_INK * 0.2];
		const inkMid = (ascent - descent) / 2;
		const lineMid = known && ink.fontAscent !== undefined && ink.fontDescent !== undefined ? (ink.fontAscent - ink.fontDescent) / 2 : inkMid;
		return { text: d.text, top: lineOffset(d.line!, px) / px - ascent, height: ascent + descent, shift: inkMid - lineMid };
	});
	const top = Math.min(...lines.map((l) => l.top));
	const bottom = Math.max(...lines.map((l) => l.top + l.height));
	return { top, height: bottom - top, lines };
}

/** `drawtext`'s `boxborderw`, in output pixels, drawn around the text when a box colour is set. */
export const BOX_BORDER_PX = 12;
/** Height the box padding is taken against when the project has no delivery frame. */
export const DEFAULT_FRAME_H = 1080;

/** The block fill of a *generated* caption in the titles lane and the Inspector's
 *  swatch: the title color, dimmed toward the scrim so it reads as the quieter of
 *  the two next to a typed title (it is also dashed). Dimmed toward darkness rather
 *  than toward the panel, because the label on it is `--text-on-video` — light in
 *  every theme — and a fill washed toward a light panel (Kerf Light) leaves it
 *  unreadable. The theme guard computes this exact mix per preset. */
export const GENERATED_TITLE_FILL = 'color-mix(in srgb,var(--track-text) 70%,var(--scrim))';

/** The block fill of an animated SVG title in the titles lane: the title colour drawn toward the video track's,
 *  so it reads as neither a text title nor a clip. Both are dark under the light `--text-on-video` label in every
 *  theme, and a mix of two such colours is darker than the lighter of them, so the label keeps its contrast (the theme
 *  guard computes this exact mix per preset). */
export const SVG_TITLE_FILL = 'color-mix(in srgb,var(--track-text) 50%,var(--track-video))';

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);
const round3 = (v: number) => Math.round(v * 1000) / 1000;

export const isVisibleAt = (o: Pick<TextOverlay, 'start' | 'end'>, t: number) => t >= o.start && t <= o.end;

function lerp(points: [number, number][], at: number): number | undefined {
	if (points.length === 0) return undefined;
	if (points.length === 1 || at <= points[0][0]) return points[0][1];
	for (let i = 0; i < points.length - 1; i++) {
		const [t0, v0] = points[i];
		const [t1, v1] = points[i + 1];
		if (at < t1) return t1 <= t0 ? v0 : v0 + ((v1 - v0) * (at - t0)) / (t1 - t0);
	}
	return points[points.length - 1][1];
}

/** Mirror of `TextOverlay::sample`: where the text is drawn and how opaque it is at timeline time `t`. */
export function sampleOverlay(o: TextOverlay, t: number): { x: number; y: number; opacity: number } {
	const ks = [...(o.keyframes ?? [])].sort((a, b) => a.time - b.time);
	if (ks.length === 0) return { x: o.pos_x, y: o.pos_y, opacity: 1 };
	const local = t - o.start;
	return {
		x: lerp(ks.map((k) => [k.time, k.pos_x]), local) ?? o.pos_x,
		y: lerp(ks.map((k) => [k.time, k.pos_y]), local) ?? o.pos_y,
		opacity: lerp(ks.map((k) => [k.time, k.opacity]), local) ?? 1
	};
}

/** Padding the engine's text box adds around the line, as a fraction of frame height. */
export function boxPadding(o: TextOverlay, frameH?: number): number {
	return titleDrawsBox(o.bg) ? BOX_BORDER_PX / (frameH && frameH > 0 ? frameH : DEFAULT_FRAME_H) : 0;
}

/** The centre of a title after the pointer travelled `dx`, `dy` pixels across a `w` x `h` frame. */
export function dragPosition(
	from: { x: number; y: number },
	dx: number,
	dy: number,
	w: number,
	h: number
): { x: number; y: number } {
	return {
		x: clamp(from.x + (w > 0 ? dx / w : 0), 0, 1),
		y: clamp(from.y + (h > 0 ? dy / h : 0), 0, 1)
	};
}

/** The font height after dragging a corner from `startDist` to `dist` pixels away from the box centre. */
export function scaledSize(startSize: number, startDist: number, dist: number): number {
	if (!(startDist > 0) || !Number.isFinite(dist)) return startSize;
	return clamp(startSize * (dist / startDist), TITLE_SIZE_MIN, Math.max(TITLE_SIZE_MAX, startSize));
}

/** An animated title's keyframes with the pose at timeline time `t` set to `(x, y)`: a keyframe
 *  within a frame of `t` is moved, otherwise one is added carrying the opacity already in force. */
export function withKeyframeAt(o: TextOverlay, t: number, x: number, y: number): TextKeyframe[] {
	const local = round3(Math.max(0, t - o.start));
	const keep = (o.keyframes ?? []).filter((k) => Math.abs(k.time - local) >= 0.02).map((k) => ({ ...k }));
	const existing = (o.keyframes ?? []).find((k) => Math.abs(k.time - local) < 0.02);
	const opacity = existing?.opacity ?? sampleOverlay(o, t).opacity;
	return [...keep, { time: local, pos_x: x, pos_y: y, opacity }].sort((a, b) => a.time - b.time);
}

/** Row index per item so that overlapping ones stack instead of covering each other. The titles lane packs
 *  its text overlays and its animated SVG titles together, so this takes anything with an id and a span;
 *  items that tie on both ends keep the order they were given in. */
export function packRows<T extends { id: string; start: number; end: number }>(items: readonly T[]): Map<string, number> {
	const rows = new Map<string, number>();
	const ends: number[] = [];
	for (const o of [...items].sort((a, b) => a.start - b.start || a.end - b.end)) {
		let r = ends.findIndex((end) => end <= o.start + 1e-6);
		if (r < 0) r = ends.length;
		ends[r] = o.end;
		rows.set(o.id, r);
	}
	return rows;
}

/** The candidate within `threshold` of `time`, else `time`. */
export function snapTime(time: number, candidates: number[], threshold: number): number {
	let best = time;
	let bestD = threshold;
	for (const c of candidates) {
		const d = Math.abs(c - time);
		if (d < bestD) {
			bestD = d;
			best = c;
		}
	}
	return best;
}

/** A span of length `dur` starting at `start`, with whichever edge is nearer a candidate landed on it. */
export function snapSpanStart(start: number, dur: number, candidates: number[], threshold: number): number {
	const head = snapTime(start, candidates, threshold);
	const tail = snapTime(start + dur, candidates, threshold) - dur;
	const headMoved = head !== start;
	const tailMoved = Math.abs(tail - start) > 1e-9;
	const best = headMoved && (!tailMoved || Math.abs(head - start) <= Math.abs(tail - start)) ? head : tailMoved ? tail : start;
	return Math.max(0, best);
}

/** Move one edge of a span to `to`, keeping the span at least `MIN_TITLE` long and inside `[0, ∞)`. */
export function trimSpan(
	start: number,
	end: number,
	edge: 'l' | 'r',
	to: number
): { start: number; end: number } {
	if (edge === 'l') return { start: clamp(to, 0, end - MIN_TITLE), end };
	return { start, end: Math.max(to, start + MIN_TITLE) };
}

/** Where a picture of `imgAspect` lands, as percentages of a frame of `frameAspect`, when it is
 *  fitted with `object-fit: contain` — the area title fractions are measured against. */
export function containRect(imgAspect: number, frameAspect: number): { left: number; top: number; width: number; height: number } {
	if (!(imgAspect > 0) || !(frameAspect > 0)) return { left: 0, top: 0, width: 100, height: 100 };
	if (imgAspect > frameAspect) {
		const h = (frameAspect / imgAspect) * 100;
		return { left: 0, top: (100 - h) / 2, width: 100, height: h };
	}
	const w = (imgAspect / frameAspect) * 100;
	return { left: (100 - w) / 2, top: 0, width: w, height: 100 };
}

/** Keep an animation's fade-in and fade-out when the title's length changes. Keyframe times are
 *  relative to `start`: those in the first half stay anchored to the start, those in the second
 *  half move with the end, so a preset title still fades in and out at any length. */
export function retimeKeyframes(
	keyframes: TextKeyframe[],
	oldDur: number,
	newDur: number
): TextKeyframe[] {
	if (keyframes.length === 0 || Math.abs(newDur - oldDur) < 1e-9) return keyframes.map((k) => ({ ...k }));
	const delta = newDur - oldDur;
	const sorted = [...keyframes].sort((a, b) => a.time - b.time);
	let floor = 0;
	return sorted.map((k) => {
		const tail = k.time > oldDur / 2;
		const time = round3(clamp(tail ? k.time + delta : k.time, floor, Math.max(newDur, floor)));
		floor = time;
		return { ...k, time };
	});
}

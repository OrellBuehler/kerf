// The shapes an export will also write, drawn as guides over the Preview — pure.
//
// "Shapes to write" (`ui.deliverShapes`, ticked in the Deliver panel or the export dialog) makes one file per shape
// instead of the single file: the cut delivered again at that frame, with that frame's own fit (`formatsFor`, what the
// export is handed; `Timeline::for_delivery` keeps the fit). So what a file keeps depends on the fit:
//  - a **Fill & crop** shape (`cover`) keeps the centred window of that shape of a shot that fills the project frame —
//    unless the shot has a framing of its own for it (smart crop moves the window per shot, kept on the clip as a
//    `Framing`), and titles and captions are laid out again for the shape, not cropped. The guide is that centred
//    window: where to keep a face or a caption so it survives the file, not a promise of each shot's crop;
//  - a **Fit** shape (`contain`, or a blurred fill) keeps the whole picture with bars (or a blurred copy) around it:
//    nothing is cut, so there is no window, only a label that says so.

import { ASPECT_TOLERANCE } from './smart-crop';
import type { Delivery } from './types';

export interface ShapeGuide {
	id: string;
	/** `9:16 · cropped` or `16:9 · whole frame, with bars`. */
	label: string;
	/** The window a Fill & crop file keeps, as fractions of the frame; `null` for a file that keeps the whole frame. */
	window: { left: number; top: number; width: number; height: number } | null;
}

const gcd = (a: number, b: number): number => (b ? gcd(b, a % b) : a);
/** `9:16` for 1080×1920. */
const ratio = (w: number, h: number) => {
	const g = gcd(Math.round(w), Math.round(h)) || 1;
	return `${Math.round(w) / g}:${Math.round(h) / g}`;
};

/** A guide per shape the export writes (`shapes`, as the export is handed them) on a `frame`-shaped picture, in the
 *  order given; a shape that is the frame's own (it keeps everything, as it is) has none. */
export function shapeGuides(frame: { width: number; height: number }, shapes: readonly Pick<Delivery, 'width' | 'height' | 'fit'>[]): ShapeGuide[] {
	const aspect = frame.width / frame.height;
	if (!(aspect > 0) || !Number.isFinite(aspect)) return [];
	const out: ShapeGuide[] = [];
	for (const s of shapes) {
		if (!(s.width > 0) || !(s.height > 0)) continue;
		const target = s.width / s.height;
		if (Math.abs((target - aspect) / aspect) <= ASPECT_TOLERANCE) continue;
		const name = ratio(s.width, s.height);
		const id = `${s.width}x${s.height}`;
		if (s.fit !== 'cover') {
			out.push({ id, label: `${name} · whole frame, ${s.fit === 'blur' ? 'on a blurred fill' : 'with bars'}`, window: null });
			continue;
		}
		const width = target < aspect ? target / aspect : 1;
		const height = target < aspect ? 1 : aspect / target;
		out.push({ id, label: `${name} · cropped`, window: { left: (1 - width) / 2, top: (1 - height) / 2, width, height } });
	}
	return out;
}

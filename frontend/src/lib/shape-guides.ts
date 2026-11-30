// The shapes an export will also write, drawn as guides over the Preview — pure.
//
// "Shapes to write" (`ui.deliverShapes`, ticked in the Deliver panel or the export dialog) makes one file per shape
// instead of the single file: the cut delivered again at that frame (`Timeline::for_delivery`), each clip filling it.
// What a file of another shape keeps of a shot that fills the project frame is the centred window of that shape — unless
// the shot has a framing of its own for it (smart crop moves the window per shot, kept on the clip as a `Framing`), and
// titles and captions are laid out again for the shape, not cropped. So a guide is the centred window: where to keep a
// face or a caption so it survives every shape, not a promise of the exact crop of every shot.

import { ASPECT_TOLERANCE } from './smart-crop';
import type { Delivery } from './types';

export interface ShapeGuide {
	id: string;
	/** `9:16`, as the shape chips say it. */
	label: string;
	/** The window, as fractions of the frame. */
	left: number;
	top: number;
	width: number;
	height: number;
}

/** The centred window of each shape on a `frame`-shaped picture, in the order given; a shape that is the frame's own (it
 *  would keep everything) has none. */
export function shapeGuides(
	frame: { width: number; height: number },
	shapes: readonly { id: string; label: string; format: Pick<Delivery, 'width' | 'height'> | null }[]
): ShapeGuide[] {
	const aspect = frame.width / frame.height;
	if (!(aspect > 0) || !Number.isFinite(aspect)) return [];
	const out: ShapeGuide[] = [];
	for (const s of shapes) {
		if (!s.format || !(s.format.width > 0) || !(s.format.height > 0)) continue;
		const target = s.format.width / s.format.height;
		if (Math.abs((target - aspect) / aspect) <= ASPECT_TOLERANCE) continue;
		const width = target < aspect ? target / aspect : 1;
		const height = target < aspect ? 1 : aspect / target;
		out.push({ id: s.id, label: s.label, left: (1 - width) / 2, top: (1 - height) / 2, width, height });
	}
	return out;
}

//! A clip's stretch — its width and height scaled apart ([`Transform::scale_x`] / `scale_y`) — as
//! filters (pure).
//!
//! The stretch is applied in the picture's own axes, **before** any rotation (a stretched picture is
//! turned whole, as an editor's non-uniform scale is), and on top of the uniform zoom. A stretch
//! that holds still is part of the zoom's `scale` ([`stretch_scale`]): the one after the fit, or a
//! stage of its own right after the fit's when the zoom is taken in the fit's own resample
//! ([`crate::model::FitOrder`]). A stretch that moves cannot be a `scale`: almost nothing after a
//! picture that changes size per frame can follow it (the reason a moving zoom is the chain's last
//! stage), and the rotation that must come after the stretch reads its size once. So it is drawn on
//! a frame of a fixed size instead ([`stretch_box`]): the picture padded with transparency to its
//! greatest stretch, and one `perspective` per frame that stretches it about its centre inside that
//! frame, as the placement draws a moving zoom. The scrubbed still runs the same filters with the
//! numbers of its moment. Neither is written for a clip whose stretch is 1, 1, so every graph
//! without one is byte-identical.

use super::*;

/// The `scale` of a stretch that holds still: the picture's width times `stretch.0` and its height
/// times `stretch.1`, each also times the uniform zoom `zoom` (its text, and whether it is an
/// expression re-evaluated per frame) when one is in the same stage. `tiny` keeps both sides at a
/// pixel or more and `even` (a tone-map follows) rounds them down to even numbers, as [`zoom_scale`]
/// does; neither is written when it is not needed. A factor of 1 is left out of its side.
pub(super) fn stretch_scale(zoom: Option<(&str, bool)>, stretch: (f64, f64), tiny: bool, even: bool, sf: &str) -> String {
    let side = |axis: &str, s: f64| {
        let mut e = match zoom {
            Some((f, true)) => format!("{axis}*({f})"),
            Some((f, false)) => format!("{axis}*{f}"),
            None => axis.to_string(),
        };
        if s != 1.0 {
            e = format!("{e}*{}", fnum(s));
        }
        match (even, tiny) {
            (true, _) => format!("max(2,2*trunc(({e})/2))"),
            (false, true) => format!("max(1,{e})"),
            (false, false) => e,
        }
    };
    let (w, h) = (side("iw", stretch.0), side("ih", stretch.1));
    if matches!(zoom, Some((_, true))) {
        format!("scale=w='{w}':h='{h}':eval=frame{sf}")
    } else if even || tiny {
        format!("scale=w='{w}':h='{h}'{sf}")
    } else {
        format!("scale={w}:{h}{sf}")
    }
}

/// Whether a stretch of `stretch` on a zoom whose smallest value is `zoom` can bring a side under
/// [`TINY_SCALE`] (where `scale` would read 0 as "unset" and keep the input's size).
pub(super) fn stretch_tiny(zoom: f64, stretch: (f64, f64)) -> bool {
    zoom * stretch.0.min(stretch.1) < TINY_SCALE
}

/// What bounds the frame a stretch that moves is drawn on, per axis: the most the picture is ever magnified
/// on it (the zoom's greatest value, a breath's most and the stretch's reach, as the factors the `pad`
/// multiplies by, ones left out) and the window, centred on the picture, that holds all a canvas can
/// show of it ([`window_need`]: half the canvas plus the position's reach, turned with the picture, and
/// [`FRAME_MARGIN`] on every side). The frame is the picture's own size and the 2 px of transparency
/// past it at the least, and grows with the magnification only as far as that window: the stretch, the
/// zoom and a turn after it can never make it more than the canvas (and the pan) shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct StretchBound {
    /// The factors of each axis's greatest magnification, as text (`"1"` for none).
    pub most: (String, String),
    /// Whether the axis is ever magnified past the picture's own size (else the frame is the picture and its margin).
    pub grows: (bool, bool),
    /// The window a canvas can show, in pixels.
    pub cap: (u64, u64),
}

/// The pixels kept round the window a canvas shows: what a bilinear read takes past a visible pixel, and
/// the transparent edge a read past the picture clamps to.
const FRAME_MARGIN: f64 = 4.0;

/// The [`StretchBound`] of `clip` (whose stretch moves) on a `canvas`-sized frame; `timing` is its timing
/// in the cut, which a slide or push's travel adds to the position's reach.
pub(super) fn stretch_bound(clip: &Clip, timing: &ClipTiming, canvas: (u32, u32)) -> StretchBound {
    let (most, cap) = stretch_most(clip, timing, canvas);
    let axis = |factors: &[f64]| {
        let product: f64 = factors.iter().product();
        let text = if factors.is_empty() {
            "1".to_string()
        } else {
            factors.iter().map(|f| fnum(*f)).collect::<Vec<_>>().join("*")
        };
        (text, product > 1.0 + 1e-9)
    };
    let ((mx, gx), (my, gy)) = (axis(&most.0), axis(&most.1));
    StretchBound {
        most: (mx, my),
        grows: (gx, gy),
        cap,
    }
}

/// The same bound as the geometry reads it ([`crate::layer_geometry::Placement::stretch`]): the frame a moment of
/// `clip`'s moving stretch is drawn on, its factors kept apart as the `pad` writes them, for `clip` on its own (no
/// transition's travel, nor a tail it is drawn on past its end): what the Preview's port works out
/// (`clip-placement.ts`' `stretchFrameOf`, replayed over the layer-geometry corpus).
pub fn stretch_frame(clip: &Clip, canvas: (u32, u32)) -> crate::layer_geometry::StretchFrame {
    stretch_frame_in(clip, &ClipTiming::new(clip, &ClipFx::default()), canvas)
}

/// [`stretch_frame`] for `clip` with its `timing` in the cut.
pub(super) fn stretch_frame_in(clip: &Clip, timing: &ClipTiming, canvas: (u32, u32)) -> crate::layer_geometry::StretchFrame {
    use crate::layer_geometry::{Magnification, StretchFrame};
    let (most, cap) = stretch_most(clip, timing, canvas);
    StretchFrame {
        most: (Magnification::of(&most.0), Magnification::of(&most.1)),
        cap,
    }
}

/// Each axis's greatest magnification as the factors the frame's `pad` multiplies by (the zoom's greatest value, a
/// breath's most, the stretch's reach; ones left out), and the window a canvas can show ([`StretchBound`]).
fn stretch_most(clip: &Clip, timing: &ClipTiming, canvas: (u32, u32)) -> ((Vec<f64>, Vec<f64>), (u64, u64)) {
    let zoom = if clip.is_keyed(Property::Scale) {
        clip.property_keys(Property::Scale)
            .iter()
            .map(|k| k.value)
            .fold(f64::MIN_POSITIVE, f64::max)
    } else {
        Property::Scale.clamp(clip.transform.scale)
    };
    let breaths: Vec<f64> = clip
        .live_behaviors()
        .iter()
        .filter_map(|b| match b {
            crate::model::Behavior::Breathe { amount, .. } => Some(1.0 + amount),
            _ => None,
        })
        .collect();
    let (rx, ry) = clip.stretch_reach();
    let axis = |reach: f64| -> Vec<f64> {
        std::iter::once(zoom)
            .chain(breaths.iter().copied())
            .chain([reach])
            .filter(|f| *f != 1.0)
            .collect()
    };
    (
        (axis(rx), axis(ry)),
        window_need(canvas, pan_reach(clip, timing), turned(clip), FRAME_MARGIN),
    )
}

/// The filters that draw a stretch that moves (the export's, `per_frame`) or the one a moment of it has
/// (the scrubbed still's, with numbers) on a frame of its own: the picture padded with transparency,
/// centred, to its greatest magnification on each axis and two pixels more on every side, but never to more
/// than the window a canvas can show of it ([`StretchBound`]), then stretched about the centre of that frame
/// by `factor` — the text of each axis's factor, the zoom's included — in one bilinear `perspective`. The
/// frame keeps its size whatever the factor, so the rotation, the fades and a moving position's placement after
/// it read one size, and the overlay's `(W-w)/2` centres it where it centres the picture. Its alpha plane is the
/// caller's to establish (`format=yuva420p`).
///
/// The frame always holds the whole picture and 2 px of transparency past it, so a read past the picture (a
/// squash) is transparent; it grows only where the picture is magnified past itself, and its growth is cut at
/// the window, which holds every pixel the canvas shows. The pad's offsets are even whole numbers
/// (`2*ceil(..)+2`), so `pad` does not round them; a picture of odd size loses the pad's last column or row to
/// the 4:2:0 grid, which puts its centre half a pixel off the frame's, as the placement's is. Output pixel `X`
/// reads the padded picture at `(X + 0.5 - W/2) / s + W/2 - 0.5` (pixel centres).
pub(super) fn stretch_box(factor: (&str, &str), bound: &StretchBound, per_frame: bool) -> Vec<String> {
    let margin = |dim: &str, most: &str, grows: bool, cap: u64| {
        if grows {
            let m = format!("max(0,min({dim}*{most},{cap})-{dim})");
            (format!("{dim}+4*ceil({m}/4)+4"), format!("2*ceil({m}/4)+2"))
        } else {
            (format!("{dim}+4"), "2".to_string())
        }
    };
    let (w, x) = margin("iw", &bound.most.0, bound.grows.0, bound.cap.0);
    let (h, y) = margin("ih", &bound.most.1, bound.grows.1, bound.cap.1);
    let corner = |edge: &str, dim: &str, s: &str| format!("({edge}+0.5-{dim}/2)/({s})+{dim}/2-0.5");
    let (x0, x1) = (corner("0", "W", factor.0), corner("W", "W", factor.0));
    let (y0, y1) = (corner("0", "H", factor.1), corner("H", "H", factor.1));
    vec![
        format!("pad=w='{w}':h='{h}':x='{x}':y='{y}':color=black@0"),
        format!(
            "perspective=x0='{x0}':y0='{y0}':x1='{x1}':y1='{y0}':x2='{x0}':y2='{y1}':x3='{x1}':y3='{y1}':interpolation=linear{}",
            if per_frame { ":eval=frame" } else { "" }
        ),
    ]
}

/// The factor of one axis of a moving stretch's frame: the stretch's `s`, times the zoom's `zoom` (the whole
/// zoom is drawn in the frame, so nothing magnifies it after: `None` when it is 1).
pub(super) fn frame_factor(zoom: Option<&str>, s: &str) -> String {
    match zoom {
        Some(z) => format!("({z})*({s})"),
        None => s.to_string(),
    }
}

/// The export's [`stretch_box`] for `clip`, whose stretch moves, on a `canvas`-sized frame: each axis's curve
/// (or its static value) times the zoom's (its curve and breath, `driven_expr`, or its static value: the zoom of
/// such a clip is drawn here, not by a `scale` before nor a placement after) over the time of the frame
/// `perspective` counts (output frame `first + in - 1`, the `fps` ahead of it pinned: [`keyed_crop_fps`]),
/// re-evaluated every frame.
pub(super) fn stretch_box_filters(
    clip: &Clip,
    timing: &ClipTiming,
    canvas: (u32, u32),
    rate: Rational,
    first: i64,
) -> Vec<String> {
    let t = perspective_time(rate, first);
    let (sx, sy) = clip.transform.stretch();
    let axis = |p: Property, s: f64| {
        if clip.is_keyed(p) {
            keyframe_expr(&clip.property_curve(p), &t, clip.timeline_start)
        } else {
            fnum(s)
        }
    };
    let zoom = if clip.is_driven(Property::Scale) {
        Some(driven_expr(clip, Property::Scale, &t))
    } else {
        Some(Property::Scale.clamp(clip.transform.scale))
            .filter(|z| *z != 1.0)
            .map(fnum)
    };
    let fx = frame_factor(zoom.as_deref(), &axis(Property::ScaleX, sx));
    let fy = frame_factor(zoom.as_deref(), &axis(Property::ScaleY, sy));
    stretch_box((&fx, &fy), &stretch_bound(clip, timing, canvas), true)
}

#[cfg(test)]
mod tests {
    use super::super::sweep::eval;
    use super::*;
    use crate::engine::test_support::{make_clip, test_asset, video_stream};
    use crate::model::{FitOrder, PropertyKey};

    fn format(w: u32, h: u32, fit: Fit) -> ExportFormat {
        ExportFormat {
            width: w,
            height: h,
            fit,
            ..ExportFormat::default()
        }
    }

    fn clip() -> Clip {
        let asset = test_asset(vec![video_stream(1920, 1080, 30.0)]);
        make_clip(asset.id, 0.0, 4.0, 0.0)
    }

    fn chain(c: &Clip, fmt: &ExportFormat) -> String {
        video_clip_chain_of(c, fmt, &ClipFx::default(), false, Some((1920, 1080)), "c0")
    }

    fn scales(chain: &str) -> Vec<&str> {
        chain.split(',').filter(|f| f.starts_with("scale=")).collect()
    }

    #[test]
    fn a_stretch_that_holds_still_is_one_scale_with_the_zoom_and_one_of_each_side() {
        assert_eq!(stretch_scale(None, (1.5, 0.8), false, false, ""), "scale=iw*1.5:ih*0.8");
        assert_eq!(stretch_scale(None, (1.0, 0.5), false, false, ""), "scale=iw:ih*0.5");
        assert_eq!(
            stretch_scale(Some(("0.5", false)), (2.0, 1.0), false, false, ":flags=lanczos"),
            "scale=iw*0.5*2:ih*0.5:flags=lanczos"
        );
        assert_eq!(
            stretch_scale(Some(("if(lt((t-0),1),0.5,0.6)", true)), (1.25, 1.0), false, false, ""),
            "scale=w='iw*(if(lt((t-0),1),0.5,0.6))*1.25':h='ih*(if(lt((t-0),1),0.5,0.6))':eval=frame"
        );
        // A side that could reach 0 keeps a pixel; ahead of a tone-map both are even.
        assert_eq!(
            stretch_scale(Some(("0.002", false)), (2.0, 0.5), true, false, ""),
            "scale=w='max(1,iw*0.002*2)':h='max(1,ih*0.002*0.5)'"
        );
        assert_eq!(
            stretch_scale(None, (1.5, 0.8), false, true, ""),
            "scale=w='max(2,2*trunc((iw*1.5)/2))':h='max(2,2*trunc((ih*0.8)/2))'"
        );
        assert!(stretch_tiny(0.01, (0.5, 3.0)) && !stretch_tiny(0.02, (0.5, 3.0)));
    }

    #[test]
    fn a_static_stretch_rides_on_the_zoom_after_the_fit_and_on_its_own_after_a_folded_fit() {
        let fmt = format(1920, 1080, Fit::Contain);
        // A stretch alone: the fit, then the stretch.
        let mut c = clip();
        c.transform.scale_x = 1.5;
        assert_eq!(c.fit_order(Fit::Contain, true), FitOrder::Fitted);
        let ch = chain(&c, &fmt);
        assert_eq!(
            scales(&ch),
            ["scale=1920:1080:force_original_aspect_ratio=decrease", "scale=iw*1.5:ih"],
            "{ch}"
        );
        assert!(!ch.contains("pad="), "a stretched clip is centred by the overlay: {ch}");
        // With a zoom out, in the same stage.
        c.transform.scale = 0.5;
        assert!(chain(&c, &fmt).contains("decrease,scale=iw*0.5*1.5:ih*0.5,setsar=1"));
        // A zoom in under Contain is the fit's own; the stretch follows it.
        c.transform.scale = 2.0;
        assert_eq!(c.fit_order(Fit::Contain, true), FitOrder::Folded);
        let ch = chain(&c, &fmt);
        assert!(
            ch.contains("scale=1920*2:1080*2:force_original_aspect_ratio=decrease,scale=iw*1.5:ih,setsar=1"),
            "{ch}"
        );
        // A Cover clip whose cover hangs over the frame is not cropped to it first: the squash shows
        // the picture past the frame, and the window kept is cut after the stretch.
        let tall = format(1080, 1920, Fit::Cover);
        let mut squashed = clip();
        squashed.transform.scale_x = 0.5;
        assert_eq!(squashed.fit_order(Fit::Cover, true), FitOrder::Uncropped);
        let ch = chain(&squashed, &tall);
        assert!(
            ch.contains("scale=1080:1920:force_original_aspect_ratio=increase,scale=iw*0.5:ih,crop=w='iw-4*floor("),
            "{ch}"
        );
        // Of the frame's own shape, nothing past it: cropped as it was, then stretched.
        assert_eq!(squashed.fit_order(Fit::Cover, false), FitOrder::Fitted);
    }

    #[test]
    fn a_keyed_stretch_that_holds_still_is_the_held_value_and_one_at_one_draws_nothing() {
        let fmt = format(1920, 1080, Fit::Contain);
        let mut c = clip();
        c.set_property_keys(
            Property::ScaleY,
            vec![PropertyKey::new(0.0, 0.75), PropertyKey::new(2.0, 0.75)],
        );
        assert!(!c.stretch_moves() && c.is_stretched() && c.is_animated());
        assert_eq!(c.held_stretch(), Some((1.0, 0.75)));
        assert!(chain(&c, &fmt).contains("decrease,scale=iw:ih*0.75,setsar=1"));
        // A keyed zoom held still beside it: the zoom's expression and the stretch, one scale.
        c.set_property_keys(Property::Scale, vec![PropertyKey::new(0.0, 0.6), PropertyKey::new(2.0, 0.6)]);
        let ch = chain(&c, &fmt);
        let zoom = driven_expr(&c, Property::Scale, "t");
        assert!(
            ch.contains(&format!("scale=w='iw*({zoom})':h='ih*({zoom})*0.75':eval=frame,setsar=1")),
            "{ch}"
        );
        // Keys at 1 throughout: no stretch, no stage.
        let mut one = clip();
        one.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(1.0, 1.0)]);
        assert!(!one.is_stretched());
        assert_eq!(scales(&chain(&one, &fmt)).len(), 1);
    }

    #[test]
    fn a_moving_stretch_is_drawn_on_a_frame_of_its_own_before_the_rotation() {
        let fmt = format(1920, 1080, Fit::Contain);
        let mut c = clip();
        c.transform.rotation = 10.0;
        c.transform.scale_y = 0.8;
        c.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 2.5)]);
        assert!(c.stretch_moves() && c.held_stretch().is_none());
        assert_eq!(c.stretch_reach(), (2.5, 0.8));
        assert_eq!(c.fit_order(Fit::Contain, true), FitOrder::Fitted);
        let ch = chain(&c, &fmt);
        // The frame: up to 2.5 times the width, but never past what a 1920x1080 canvas shows of the picture turned
        // 10 degrees (2 * (960 cos 10 + 540 sin 10) + 8 = 2087); nothing more of the height (the squash stays inside it).
        let pad = "pad=w='iw+4*ceil(max(0,min(iw*2.5,2087)-iw)/4)+4':h='ih+4':x='2*ceil(max(0,min(iw*2.5,2087)-iw)/4)+2':y='2':color=black@0";
        let at = ch.find(pad).unwrap_or_else(|| panic!("{ch}"));
        assert!(
            ch[..at].ends_with("format=yuva420p,") && !ch.contains("format=yuva420p,format=yuva420p"),
            "{ch}"
        );
        assert!(
            at < ch.find("rotate=").unwrap(),
            "the stretch is the picture's own, ahead of the turn: {ch}"
        );
        assert!(ch.contains(":interpolation=linear:eval=frame"), "{ch}");
        // Its frames are counted from a pinned `fps`, and the only `scale` is the fit.
        assert!(ch.contains("fps=fps=30:start_time=0"), "{ch}");
        assert_eq!(scales(&ch).len(), 1, "{ch}");
        // The height is held at 0.8 inside the same `perspective`.
        assert!(ch.contains("y0='(0+0.5-H/2)/(0.8)+H/2-0.5'"), "{ch}");
    }

    /// The stretch's place among the rest of the chain: after the static crop and a 360 reprojection (both cut the
    /// picture it stretches), on the picture a mask is laid over (a mask is fractions of the picture, so it is stretched
    /// with it either way round), and in the playback stream's graph as in the export's.
    #[test]
    fn the_stretch_follows_the_crop_and_the_reprojection_and_the_stream_draws_it() {
        use crate::model::{Mask, Projection, Reframe};
        let fmt = format(1920, 1080, Fit::Contain);
        let mut c = clip();
        c.transform.crop_left = 0.1;
        c.transform.scale_x = 1.25;
        c.mask = Some(Mask::default());
        let ch = chain(&c, &fmt);
        let (crop, stretch, mask) = (
            ch.find("crop=w=iw*").unwrap(),
            ch.find("scale=iw*1.25:ih").unwrap(),
            ch.find("geq=").unwrap(),
        );
        assert!(crop < stretch && stretch < mask, "{ch}");
        // A reprojected picture is the frame's size: stretched after the `v360` and its crop.
        let mut r = clip();
        r.reframe = Some(Reframe::new(Projection::Equirect));
        r.set_property_keys(Property::ScaleY, vec![PropertyKey::new(0.0, 0.5), PropertyKey::new(2.0, 1.0)]);
        let ch = chain(&r, &fmt);
        let (fps, v360, frame) = (
            ch.find("fps=fps=30:start_time=").unwrap(),
            ch.find("v360@c0=").unwrap(),
            ch.find("perspective=x0='(0+0.5-W/2)/(").unwrap(),
        );
        assert!(
            fps < v360 && v360 < frame,
            "the frames counted are the ones reprojected: {ch}"
        );
        assert!(ch.matches("fps=fps=").count() == 1 && !ch.contains(",fps=30,"), "{ch}");
        // The playback stream composites through the same chain.
        let asset = test_asset(vec![video_stream(1920, 1080, 30.0)]);
        let mut moving = make_clip(asset.id, 0.0, 4.0, 0.0);
        moving.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 0.5), PropertyKey::new(4.0, 2.0)]);
        let tl = crate::engine::test_support::single(vec![moving]);
        let args = build_preview_args_with(&tl, std::slice::from_ref(&asset), 1.0, 30.0, 640, 5, None).unwrap();
        let graph = &args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1];
        assert!(
            graph.contains("pad=w='iw+4*ceil(max(0,min(iw*2,648)-iw)/4)+4'")
                && graph.contains(":interpolation=linear:eval=frame"),
            "{graph}"
        );
    }

    /// The frame a moving stretch is drawn on, evaluated as FFmpeg evaluates its `pad`: never more than what the canvas
    /// shows of the picture, whatever the stretch, the zoom and the turn. The worst case is both axes stretched 1 to 10
    /// on a static zoom of 10 under a keyed rotation, at 4K: before the bound the frame was 38404x21604 (the zoom's
    /// 38400x21600 picture stretched again) and the rotation's square 43982 a side; it is now the circle a 3840x2160
    /// canvas sweeps when it turns, 4420 a side, and the rotation's 6251.
    #[test]
    fn a_moving_stretch_frame_is_never_more_than_the_canvas_shows() {
        let worst = |w: u32, h: u32, both: bool, zoom: f64| {
            let asset = test_asset(vec![video_stream(w, h, 30.0)]);
            let mut c = make_clip(asset.id, 0.0, 4.0, 0.0);
            c.transform.scale = zoom;
            let ten = vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 10.0)];
            c.set_property_keys(Property::ScaleX, ten.clone());
            if both {
                c.set_property_keys(Property::ScaleY, ten);
            }
            c.set_property_keys(
                Property::Rotation,
                vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 90.0)],
            );
            let ch = video_clip_chain_of(&c, &format(w, h, Fit::Contain), &ClipFx::default(), false, Some((w, h)), "c0");
            // The zoom is the frame's: the one `scale` is the fit, so the picture entering the pad is the canvas.
            assert_eq!(scales(&ch).len(), 1, "{ch}");
            let at = ch.find("pad=w=").unwrap();
            let pad = &ch[at..at + ch[at..].find(",perspective=").unwrap()];
            let arg = |key: &str| {
                let at = pad.find(&format!("{key}='")).unwrap() + key.len() + 2;
                pad[at..at + pad[at..].find('\'').unwrap()].to_string()
            };
            let vars = [("iw", f64::from(w)), ("ih", f64::from(h))];
            let (fw, fh) = (eval(&arg("w"), &vars), eval(&arg("h"), &vars));
            assert!(ch.contains("rotate=a='") && ch.contains(":ow='hypot(iw,ih)'"), "{ch}");
            (fw, fh, fw.hypot(fh).ceil())
        };
        let budget = |w: u32, h: u32| f64::from(w).hypot(f64::from(h)) + 20.0;
        // 4K, both axes, a zoom of 10, keyed rotation.
        let (fw, fh, turned) = worst(3840, 2160, true, 10.0);
        assert_eq!((fw, fh, turned), (4420.0, 4420.0, 6251.0));
        assert!(fw <= budget(3840, 2160) && fh <= budget(3840, 2160));
        assert!(
            fw * fh <= 20e6 && turned * turned <= 40e6,
            "under 20 Mpx, the turn under 40 Mpx"
        );
        // 1080p, the width alone, keyed rotation: the case measured at 19204x1084 and a 19234 square.
        let (fw, fh, turned) = worst(1920, 1080, false, 1.0);
        assert_eq!((fw, fh, turned), (2216.0, 1084.0, 2467.0));
        // Without a turn each axis is held to the canvas itself.
        let asset = test_asset(vec![video_stream(3840, 2160, 30.0)]);
        let mut c = make_clip(asset.id, 0.0, 4.0, 0.0);
        let ten = vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 10.0)];
        c.set_property_keys(Property::ScaleX, ten.clone());
        c.set_property_keys(Property::ScaleY, ten);
        let ch = video_clip_chain_of(
            &c,
            &format(3840, 2160, Fit::Contain),
            &ClipFx::default(),
            false,
            Some((3840, 2160)),
            "c0",
        );
        assert!(
            ch.contains("pad=w='iw+4*ceil(max(0,min(iw*10,3848)-iw)/4)+4':h='ih+4*ceil(max(0,min(ih*10,2168)-ih)/4)+4'"),
            "{ch}"
        );
    }

    /// A hand-edited file (the edits refuse these) never hands a filter a size it refuses: a static stretch that is
    /// no number is none, one at or under 0 keeps a pixel, a huge one is held to [`MAX_STRETCH`]; keys are held alike.
    #[test]
    fn a_hand_edited_stretch_never_hands_a_filter_a_size_it_refuses() {
        use crate::model::{PropertyTrack, MAX_STRETCH};
        let fmt = format(1920, 1080, Fit::Contain);
        for (x, want) in [
            (f64::NAN, None),
            (f64::INFINITY, None),
            (0.0, Some("scale=w='max(1,iw*0.000001)':h='max(1,ih)'")),
            (-3.0, Some("scale=w='max(1,iw*0.000001)':h='max(1,ih)'")),
            (1e300, Some("scale=iw*10:ih")),
        ] {
            let mut c = clip();
            c.transform.scale_x = x;
            let ch = chain(&c, &fmt);
            assert!(!ch.contains("NaN") && !ch.contains("inf") && !ch.contains("e+"), "{x}: {ch}");
            match want {
                None => assert_eq!(scales(&ch).len(), 1, "{x}: {ch}"),
                Some(stage) => assert!(ch.contains(stage), "{x}: {ch}"),
            }
        }
        let mut c = clip();
        c.channels.push(PropertyTrack {
            prop: Property::ScaleY,
            keys: vec![
                PropertyKey::new(0.0, f64::NAN),
                PropertyKey::new(1.0, 1e300),
                PropertyKey::new(2.0, -1.0),
            ],
        });
        assert_eq!(c.stretch_reach(), (1.0, MAX_STRETCH));
        let ch = chain(&c, &fmt);
        assert!(!ch.contains("NaN") && !ch.contains("inf") && !ch.contains("e+"), "{ch}");
        assert!(
            ch.contains("h='ih+4*ceil(max(0,min(ih*10,1088)-ih)/4)+4'"),
            "the frame is held to the most it may stretch: {ch}"
        );
    }

    /// The box's corners, evaluated as FFmpeg evaluates them, stretch the padded picture about its centre
    /// by the curve's value at the time of the frame `perspective` counts.
    #[test]
    fn the_corners_of_the_frame_are_the_curve_at_the_frames_time() {
        let mut c = clip();
        c.timeline_start = 2.0;
        c.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 0.5), PropertyKey::new(1.0, 2.0)]);
        let rate = Rational { num: 25, den: 1 };
        let (_, _, first) = keyed_crop_fps(25.0, c.timeline_start);
        let filters = stretch_box_filters(&c, &ClipTiming::new(&c, &ClipFx::default()), (1920, 1080), rate, first);
        let persp = &filters[1];
        let corner = |key: &str| {
            let at = persp.find(&format!("{key}='")).unwrap() + key.len() + 2;
            let end = at + persp[at..].find('\'').unwrap();
            persp[at..end].to_string()
        };
        let (w, h) = (1004.0, 604.0);
        for frame in 1..=30 {
            let vars = [("in", f64::from(frame)), ("W", w), ("H", h)];
            let local = f64::from(frame - 1 + first as i32) / 25.0 - c.timeline_start;
            let s = c.property_at(Property::ScaleX, local);
            let x0 = eval(&corner("x0"), &vars);
            let x1 = eval(&corner("x1"), &vars);
            // Pixel X reads (X + 0.5 - W/2) / s + W/2 - 0.5: the window is W / s wide about the centre.
            assert!(((x1 - x0) - w / s).abs() < 1e-9, "frame {frame}: {x0}..{x1} for {s}");
            assert!((x0 - ((0.5 - w / 2.0) / s + w / 2.0 - 0.5)).abs() < 1e-9);
            // The height is untouched.
            assert!(eval(&corner("y0"), &vars).abs() < 1e-9 && (eval(&corner("y2"), &vars) - h).abs() < 1e-9);
        }
    }
}

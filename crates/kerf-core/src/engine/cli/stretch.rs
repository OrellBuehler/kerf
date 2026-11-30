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

/// The filters that draw a stretch that moves (the export's, `per_frame`) or the one a moment of it has
/// (the scrubbed still's, with numbers): the picture padded with transparency, centred, to `reach`
/// times its own size on each axis (the most it is ever stretched, at least 1) and two pixels more on
/// every side, then stretched about the centre of that frame by `factor` — the text of each axis's
/// factor — in one bilinear `perspective`. The frame keeps its size whatever the factor, so the
/// rotation, the fades and a moving zoom's placement after it read one size, and the overlay's `(W-w)/2`
/// centres it where it centres the picture.
///
/// The pad's offsets are even whole numbers (`2*ceil(..)+2`), so `pad` does not round them; a picture
/// of odd size loses the pad's last column or row to the 4:2:0 grid, which puts its centre half a pixel
/// off the frame's, as the placement's is. Output pixel `X` reads the padded picture at
/// `(X + 0.5 - W/2) / s + W/2 - 0.5` (pixel centres).
pub(super) fn stretch_box(factor: (&str, &str), reach: (f64, f64), per_frame: bool) -> Vec<String> {
    let margin = |dim: &str, r: f64| {
        let k = r.max(1.0) - 1.0;
        if k < 1e-9 {
            (format!("{dim}+4"), "2".to_string())
        } else {
            let k = fnum(k);
            (format!("{dim}+4*ceil({dim}*{k}/4)+4"), format!("2*ceil({dim}*{k}/4)+2"))
        }
    };
    let ((w, x), (h, y)) = (margin("iw", reach.0), margin("ih", reach.1));
    let corner = |edge: &str, dim: &str, s: &str| format!("({edge}+0.5-{dim}/2)/({s})+{dim}/2-0.5");
    let (x0, x1) = (corner("0", "W", factor.0), corner("W", "W", factor.0));
    let (y0, y1) = (corner("0", "H", factor.1), corner("H", "H", factor.1));
    vec![
        "format=yuva420p".to_string(),
        format!("pad=w='{w}':h='{h}':x='{x}':y='{y}':color=black@0"),
        format!(
            "perspective=x0='{x0}':y0='{y0}':x1='{x1}':y1='{y0}':x2='{x0}':y2='{y1}':x3='{x1}':y3='{y1}':interpolation=linear{}",
            if per_frame { ":eval=frame" } else { "" }
        ),
    ]
}

/// The export's [`stretch_box`] for `clip`, whose stretch moves: each axis's curve (or its static
/// value) over the time of the frame `perspective` counts (output frame `first + in - 1`, the `fps`
/// ahead of it pinned: [`keyed_crop_fps`]), re-evaluated every frame.
pub(super) fn stretch_box_filters(clip: &Clip, rate: Rational, first: i64) -> Vec<String> {
    let t = perspective_time(rate, first);
    let (sx, sy) = clip.transform.stretch();
    let axis = |p: Property, s: f64| {
        if clip.is_keyed(p) {
            keyframe_expr(&clip.property_curve(p), &t, clip.timeline_start)
        } else {
            fnum(s)
        }
    };
    let (fx, fy) = (axis(Property::ScaleX, sx), axis(Property::ScaleY, sy));
    stretch_box((&fx, &fy), clip.stretch_reach(), true)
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
        // The frame: 1.5 more of the width, nothing more of the height (the squash stays inside it).
        let pad = "pad=w='iw+4*ceil(iw*1.5/4)+4':h='ih+4':x='2*ceil(iw*1.5/4)+2':y='2':color=black@0";
        let at = ch.find(pad).unwrap_or_else(|| panic!("{ch}"));
        assert!(ch[..at].ends_with("format=yuva420p,"), "{ch}");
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
            graph.contains("pad=w='iw+4*ceil(iw*1/4)+4'") && graph.contains(":interpolation=linear:eval=frame"),
            "{graph}"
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
            ch.contains("h='ih+4*ceil(ih*9/4)+4'"),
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
        let filters = stretch_box_filters(&c, rate, first);
        let persp = &filters[2];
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

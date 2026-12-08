//! The differential corpus for the frontend's port of [`LayerGeometry`]
//! (`frontend/src/lib/layer-geometry.ts`), which the Preview's transform handles draw from.
//! Every case is a picture, a canvas, a fit, a transform, a chroma grid and a placement, and
//! what this module answered for it — the geometry, or the exact refusal. The port replays the
//! file (`layer-geometry.test.ts`), so a rounding rule changed here without the port following
//! fails there, naming the case. A stretched picture's cases (its order, a moving stretch's frame)
//! are appended after the rest, which stay as they were, and `stretch_frames` pins the port of the
//! frame's bound (`clip-placement.ts`' `stretchFrameOf`) against [`crate::stretch_frame`].
//!
//! Regenerate after an intended change:
//! `KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus`

use serde_json::{json, Value};

use super::*;
use crate::model::pix_fmt_subsampling;

const CORPUS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../frontend/src/lib/fixtures/layer-geometry-corpus.json"
);

const RANDOM_CASES: usize = 400;

/// Every this many random cases is replayed again with a blurred fill, which places the picture
/// as Contain does (only what is behind it differs), appended so the earlier cases keep their place.
const BLUR_EVERY: usize = 8;

/// xorshift64*: the corpus must not move between runs.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub(super) fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }

    /// A value in `-r..=r` with four decimals.
    fn frac(&mut self, r: f64) -> f64 {
        let steps = (r * 10_000.0) as u64;
        (self.below(2 * steps + 1) as f64 - steps as f64) / 10_000.0
    }
}

pub(super) struct Case {
    pub(super) src: (u32, u32),
    pub(super) canvas: (u32, u32),
    pub(super) fit: Fit,
    pub(super) tf: Transform,
    pub(super) sub: Option<Subsampling>,
    pub(super) placement: Placement,
}

fn rect(r: Rect) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

fn geometry(g: &LayerGeometry) -> Value {
    let mut v = json!({
        "stages": g.stages.iter().map(|s| json!({ "src": rect(s.src), "scaled": [s.scaled.0, s.scaled.1], "keep": rect(s.keep) })).collect::<Vec<_>>(),
        "picture": [g.picture.0, g.picture.1],
        "rotation": g.rotation.map(|r| json!({ "angle": r.angle, "out": [r.out.0, r.out.1] })),
        "layer": [g.layer.0, g.layer.1],
        "picture_at": [g.picture_at.0, g.picture_at.1],
        "picture_shows": [g.picture_shows.0, g.picture_shows.1],
        "matte": g.matte,
        "origin": [g.origin.0, g.origin.1],
        "opacity": f64::from(g.opacity),
        "translucent": g.translucent,
    });
    // (Written only for a stretch that moves, so every case without one reads as it always did.)
    if let Some(s) = g.stretch {
        v["stretch"] = json!({
            "frame": [s.frame.0, s.frame.1],
            "factor": [s.factor.0, s.factor.1],
            "size": [s.size.0, s.size.1],
        });
    }
    v
}

pub(super) fn order_json(o: FitOrder) -> &'static str {
    match o {
        FitOrder::Fitted => "fitted",
        FitOrder::Folded => "folded",
        FitOrder::Uncropped => "uncropped",
    }
}

fn frame_json(f: &StretchFrame) -> Value {
    json!({
        "most": [f.most.0.factors(), f.most.1.factors()],
        "cap": [f.cap.0, f.cap.1],
    })
}

fn sub_json(s: Subsampling) -> Value {
    json!([s.log2_w, s.log2_h])
}

fn hand_made() -> Vec<Case> {
    let t = Transform::default;
    let still = Placement::STILL;
    let c = |src, canvas, fit, tf, sub| Case {
        src,
        canvas,
        fit,
        tf,
        sub: Some(sub),
        placement: still,
    };
    let s420 = Subsampling::YUV420;
    vec![
        c((640, 360), (640, 360), Fit::Contain, t(), s420),
        c((640, 360), (360, 640), Fit::Contain, t(), s420),
        c((640, 360), (360, 640), Fit::Cover, t(), s420),
        c((1000, 1650), (1080, 1080), Fit::Contain, t(), s420),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                scale: 0.5,
                pos_x: 0.1,
                ..t()
            },
            s420,
        ),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform { rotation: 30.0, ..t() },
            s420,
        ),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                crop_left: 11.0 / 640.0,
                crop_top: 7.0 / 360.0,
                crop_right: 6.0 / 640.0,
                crop_bottom: 6.0 / 360.0,
                ..t()
            },
            Subsampling::NONE,
        ),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                crop_left: 0.6,
                crop_right: 0.6,
                ..t()
            },
            s420,
        ),
        c(
            (641, 361),
            (640, 360),
            Fit::Contain,
            Transform {
                opacity: 0.5,
                scale: 0.999,
                ..t()
            },
            s420,
        ),
        c((640, 360), (640, 360), Fit::Contain, Transform { scale: 0.004, ..t() }, s420),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                pos_x: 1e12,
                pos_y: -0.3333,
                ..t()
            },
            s420,
        ),
        c((0, 360), (640, 360), Fit::Contain, t(), s420),
        c((640, 360), (640, 360), Fit::Contain, Transform { scale: -1.0, ..t() }, s420),
        Case {
            src: (640, 360),
            canvas: (640, 360),
            fit: Fit::Contain,
            tf: Transform {
                crop_left: 0.0123,
                ..t()
            },
            sub: None,
            placement: still,
        },
        Case {
            src: (640, 360),
            canvas: (640, 360),
            fit: Fit::Contain,
            tf: Transform { rotation: 10.0, ..t() },
            sub: Some(s420),
            placement: Placement {
                keyframed: Some(Keyed::all(true)),
                offset: (0.25, -0.1),
                placed: None,
                ..Placement::STILL
            },
        },
        c((640, 360), (360, 640), Fit::Blur, t(), s420),
        c((1000, 1650), (1080, 1080), Fit::Blur, t(), s420),
        c(
            (640, 360),
            (360, 640),
            Fit::Blur,
            Transform {
                scale: 0.5,
                pos_x: 0.1,
                ..t()
            },
            s420,
        ),
        c((640, 360), (360, 640), Fit::Blur, Transform { rotation: 30.0, ..t() }, s420),
        c(
            (640, 360),
            (360, 640),
            Fit::Blur,
            Transform {
                crop_left: 11.0 / 640.0,
                crop_top: 7.0 / 360.0,
                ..t()
            },
            Subsampling::NONE,
        ),
        Case {
            src: (640, 360),
            canvas: (360, 640),
            fit: Fit::Blur,
            tf: t(),
            sub: Some(s420),
            placement: Placement {
                keyframed: Some(Keyed::all(true)),
                offset: (0.25, -0.1),
                placed: None,
                ..Placement::STILL
            },
        },
        // `pad` and the odd last row: kept when `scale` forwarded a 4:2:0 picture of the frame's width untouched (at the origin, one row
        // short; off it), dropped when it resampled the picture or the native format is not 4:2:0 (it converts into `pad`'s buffer).
        c((64, 35), (64, 36), Fit::Contain, t(), s420),
        c((64, 31), (64, 36), Fit::Contain, t(), s420),
        c((64, 5), (64, 36), Fit::Contain, t(), s420),
        c((64, 33), (64, 40), Fit::Contain, t(), s420),
        c((63, 31), (64, 36), Fit::Contain, t(), s420),
        c((62, 35), (64, 36), Fit::Contain, t(), s420),
        c((64, 31), (64, 36), Fit::Contain, t(), Subsampling::NONE),
        c((64, 31), (64, 36), Fit::Contain, t(), Subsampling { log2_w: 1, log2_h: 0 }),
        c((64, 31), (64, 36), Fit::Blur, t(), s420),
        c((640, 359), (640, 360), Fit::Contain, t(), s420),
        c((640, 359), (360, 640), Fit::Contain, t(), s420),
    ]
}

fn random(rng: &mut Rng) -> Case {
    let src = match rng.below(4) {
        0 => rng.pick(&[(1920, 1080), (1080, 1920), (3840, 2160), (1280, 720), (720, 1280), (640, 480)]),
        _ => (2 + rng.below(2400) as u32, 2 + rng.below(2400) as u32),
    };
    let canvas = match rng.below(5) {
        0 => (2 + rng.below(2000) as u32, 2 + rng.below(2000) as u32),
        _ => rng.pick(&[
            (1920, 1080),
            (1080, 1920),
            (1080, 1080),
            (1080, 1350),
            (1280, 720),
            (640, 360),
        ]),
    };
    let mut tf = Transform::default();
    if rng.below(5) > 0 {
        tf.scale = rng.pick(&[1.0, 0.5, 1.0 / 3.0, 0.75, 1.7, 2.5, 0.005, 0.0123]);
        tf.pos_x = if rng.below(3) == 0 { 0.0 } else { rng.frac(0.7) };
        tf.pos_y = if rng.below(3) == 0 { 0.0 } else { rng.frac(0.7) };
        tf.rotation = rng.pick(&[0.0, 0.0, 15.0, 90.0, -45.0, 180.0, 33.3, -270.0, 7.5]);
        tf.opacity = rng.pick(&[1.0, 1.0, 1.0, 0.5, 0.999, 0.25]);
        for edge in [&mut tf.crop_left, &mut tf.crop_right, &mut tf.crop_top, &mut tf.crop_bottom] {
            if rng.below(3) == 0 {
                *edge = rng.below(3500) as f64 / 10_000.0;
            }
        }
    }
    let sub = if rng.below(8) == 0 {
        None
    } else {
        Some(rng.pick(&Subsampling::ALL))
    };
    let placement = if rng.below(4) == 0 {
        let rotates = rng.below(2) == 0;
        Placement {
            keyframed: Some(Keyed {
                scale: rng.below(2) == 0,
                rotation: rng.below(2) == 0,
                rotates,
                opacity: rng.below(2) == 0,
            }),
            offset: if rng.below(2) == 0 {
                (0.0, 0.0)
            } else {
                (rng.frac(1.0), rng.frac(1.0))
            },
            placed: None,
            ..Placement::STILL
        }
    } else {
        Placement::STILL
    };
    Case {
        src,
        canvas,
        fit: if rng.below(3) == 0 { Fit::Cover } else { Fit::Contain },
        tf,
        sub,
        placement,
    }
}

/// How many stretched cases the second generator appends, and how many clips pin the moving stretch's frame.
const STRETCHED_CASES: usize = 240;
const ORDERED_CASES: usize = 160;
const STRETCH_FRAME_CASES: usize = 160;

/// The window a `w`x`h` canvas shows of an unmoved, unturned picture (`window_need`), for the hand-made frames.
fn cap(w: u32, h: u32) -> (u64, u64) {
    (u64::from(w) + 8, u64::from(h) + 8)
}

fn grows(factors: &[f64]) -> Magnification {
    Magnification::of(factors)
}

/// The stretch by hand: a held one in every fit and order (the zoom's `scale`, its own stage after a fit that takes the
/// zoom, a Cover picture not cut to the frame, a crop on the native grid, a pixel kept, a side that is "unset"), under a
/// keyed zoom, and a moving one on its frame (turned, keyed turn, odd picture, Cover, sampled to 1, keyed, a frame bound
/// by the canvas and hanging off it).
fn stretched_by_hand() -> Vec<Case> {
    let t = Transform::default;
    let s420 = Subsampling::YUV420;
    let c = |src, canvas, fit, tf, order, stretch: Option<StretchFrame>| Case {
        src,
        canvas,
        fit,
        tf,
        sub: Some(s420),
        placement: Placement {
            order,
            stretch,
            ..Placement::STILL
        },
    };
    let fitted = FitOrder::Fitted;
    let frame = |x: &[f64], y: &[f64], cap: (u64, u64)| {
        Some(StretchFrame {
            most: (grows(x), grows(y)),
            cap,
        })
    };
    let wide = Transform { scale_x: 1.5, ..t() };
    vec![
        c((640, 360), (640, 360), Fit::Contain, wide, fitted, None),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                scale: 0.5,
                scale_x: 1.5,
                scale_y: 0.8,
                pos_x: 0.1,
                pos_y: -0.05,
                ..t()
            },
            fitted,
            None,
        ),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                scale: 0.6,
                scale_x: 1.5,
                rotation: 20.0,
                ..t()
            },
            fitted,
            None,
        ),
        c(
            (640, 360),
            (320, 180),
            Fit::Contain,
            Transform {
                scale: 1.25,
                scale_x: 0.4,
                scale_y: 0.5,
                ..t()
            },
            FitOrder::Folded,
            None,
        ),
        c(
            (640, 360),
            (360, 640),
            Fit::Blur,
            Transform {
                scale: 1.25,
                scale_x: 0.4,
                scale_y: 0.5,
                ..t()
            },
            FitOrder::Folded,
            None,
        ),
        c(
            (640, 360),
            (180, 320),
            Fit::Cover,
            Transform { scale_x: 0.25, ..t() },
            FitOrder::Uncropped,
            None,
        ),
        c(
            (640, 360),
            (360, 640),
            Fit::Cover,
            Transform {
                scale: 1.2,
                scale_y: 0.7,
                pos_x: 0.2,
                rotation: 10.0,
                ..t()
            },
            FitOrder::Uncropped,
            None,
        ),
        c(
            (640, 360),
            (320, 180),
            Fit::Cover,
            Transform { scale_x: 0.5, ..t() },
            fitted,
            None,
        ),
        Case {
            sub: Some(Subsampling::NONE),
            ..c(
                (640, 360),
                (178, 324),
                Fit::Cover,
                Transform {
                    scale_x: 1.2,
                    crop_left: 11.0 / 640.0,
                    crop_top: 7.0 / 360.0,
                    ..t()
                },
                fitted,
                None,
            )
        },
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                scale: 0.005,
                scale_x: 0.5,
                ..t()
            },
            fitted,
            None,
        ),
        c(
            (60, 40),
            (60, 40),
            Fit::Contain,
            Transform { scale_x: 0.012, ..t() },
            fitted,
            None,
        ),
        c(
            (640, 360),
            (180, 320),
            Fit::Cover,
            Transform {
                scale: 0.004,
                scale_x: 2.0,
                ..t()
            },
            FitOrder::Uncropped,
            None,
        ),
        Case {
            placement: Placement {
                keyframed: Some(Keyed {
                    scale: true,
                    rotation: false,
                    rotates: false,
                    opacity: false,
                }),
                ..Placement::STILL
            },
            ..c(
                (640, 360),
                (360, 640),
                Fit::Contain,
                Transform {
                    scale: 0.6,
                    scale_y: 0.5,
                    ..t()
                },
                fitted,
                None,
            )
        },
        Case {
            placement: Placement {
                keyframed: Some(Keyed::all(false)),
                ..Placement::STILL
            },
            ..c(
                (640, 360),
                (640, 360),
                Fit::Contain,
                Transform {
                    scale: 0.7,
                    scale_x: 0.5,
                    ..t()
                },
                fitted,
                None,
            )
        },
        // A stretch that moves.
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform { scale_x: 1.2, ..t() },
            fitted,
            frame(&[1.5], &[], cap(640, 360)),
        ),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                scale: 0.5,
                scale_x: 0.8,
                rotation: 30.0,
                pos_x: 0.15,
                ..t()
            },
            fitted,
            frame(&[0.5, 2.5], &[0.5], (700, 520)),
        ),
        Case {
            placement: Placement {
                keyframed: Some(Keyed::all(true)),
                stretch: frame(&[2.0], &[], (1300, 1300)),
                ..Placement::STILL
            },
            ..c(
                (640, 360),
                (640, 360),
                Fit::Contain,
                Transform {
                    scale_x: 1.7,
                    rotation: 45.0,
                    ..t()
                },
                fitted,
                None,
            )
        },
        c(
            (640, 360),
            (360, 640),
            Fit::Contain,
            Transform { scale_y: 1.6, ..t() },
            fitted,
            frame(&[], &[2.0], cap(360, 640)),
        ),
        c(
            (640, 360),
            (360, 640),
            Fit::Cover,
            Transform { scale_x: 0.5, ..t() },
            fitted,
            frame(&[], &[], cap(360, 640)),
        ),
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            t(),
            fitted,
            frame(&[3.0], &[], cap(640, 360)),
        ),
        Case {
            placement: Placement {
                keyframed: Some(Keyed {
                    scale: false,
                    rotation: false,
                    rotates: false,
                    opacity: false,
                }),
                stretch: frame(&[1.5], &[1.5], (900, 500)),
                ..Placement::STILL
            },
            ..c(
                (640, 360),
                (640, 360),
                Fit::Contain,
                Transform {
                    scale_x: 1.4,
                    scale_y: 0.9,
                    pos_x: 0.3,
                    ..t()
                },
                fitted,
                None,
            )
        },
        c(
            (640, 360),
            (640, 360),
            Fit::Contain,
            Transform {
                scale_x: 6.0,
                pos_x: 0.0023,
                ..t()
            },
            fitted,
            frame(&[10.0], &[], cap(640, 360)),
        ),
        c(
            (641, 361),
            (640, 360),
            Fit::Contain,
            Transform {
                scale_x: 1.3,
                scale_y: 0.7,
                crop_right: 0.1,
                ..t()
            },
            fitted,
            frame(&[1.25, 1.3], &[1.1], cap(640, 360)),
        ),
        // A picture of odd width (101x180): its last column under the frame's margin, its mask's frame past it.
        c(
            (180, 320),
            (320, 180),
            Fit::Contain,
            Transform { scale_x: 1.3, ..t() },
            fitted,
            frame(&[2.6], &[], cap(320, 180)),
        ),
        c(
            (180, 320),
            (320, 180),
            Fit::Contain,
            Transform {
                scale: 0.8,
                scale_x: 1.9,
                rotation: 30.0,
                pos_y: 0.05,
                ..t()
            },
            fitted,
            frame(&[0.8, 2.6], &[0.8], (330, 250)),
        ),
    ]
}

/// A random case with a stretch on top: the first generator's picture, canvas, pose, grid and placement, a stretch,
/// an order its fit can have, sometimes the frame of a stretch that moves. (No placement: the port has none, the Preview
/// places a still.)
fn random_stretched(rng: &mut Rng) -> Case {
    let mut c = random(rng);
    if rng.below(6) == 0 && c.fit == Fit::Contain {
        c.fit = Fit::Blur;
    }
    c.tf.scale_x = rng.pick(&[1.0, 1.5, 0.5, 0.25, 2.0, 0.8, 3.3, 0.05, 1.0 / 3.0]);
    c.tf.scale_y = rng.pick(&[1.0, 1.25, 0.6, 0.004, 4.0, 0.75]);
    c.placement.order = match (c.fit, rng.below(2)) {
        (_, 0) => FitOrder::Fitted,
        (Fit::Cover, _) => FitOrder::Uncropped,
        _ => FitOrder::Folded,
    };
    if rng.below(3) == 0 {
        let axis = |rng: &mut Rng| {
            let factors = [
                rng.pick(&[1.0, 1.0, 0.5, 2.0, 1.25, 0.3]),
                rng.pick(&[1.0, 1.0, 1.0, 1.1, 1.35]),
                rng.pick(&[1.0, 1.5, 2.5, 10.0, 0.8, 3.3]),
            ];
            Magnification::of(&factors)
        };
        let most = (axis(rng), axis(rng));
        let reach = |rng: &mut Rng, side: u32| match rng.below(4) {
            0 => 1_000_000_000,
            _ => u64::from(side) + 8 + rng.below(1200),
        };
        let cap = (reach(rng, c.canvas.0), reach(rng, c.canvas.1));
        c.placement.stretch = Some(StretchFrame { most, cap });
        c.placement.order = FitOrder::Fitted;
    }
    c
}

/// A random case with no stretch in a fit order that takes the zoom: the first generator's picture, canvas, pose, grid
/// and placement, `Uncropped` under Cover and `Folded` (zoomed in) under Contain or a blurred fill.
fn random_ordered(rng: &mut Rng) -> Case {
    let mut c = random(rng);
    if rng.below(5) == 0 && c.fit == Fit::Contain {
        c.fit = Fit::Blur;
    }
    if c.fit == Fit::Cover {
        c.placement.order = FitOrder::Uncropped;
    } else {
        c.tf.scale = rng.pick(&[1.25, 1.7, 2.5, 1.0001, 3.3]);
        c.placement.order = FitOrder::Folded;
    }
    c
}

/// The clips whose moving stretch's frame the port works out (`stretchFrameOf`), with what the engine answers
/// ([`crate::stretch_frame`]): the zoom's keys or static value, breaths and other behaviours, each axis's keys, the
/// position's reach (keys eased or not, a drift over the clip, a shake), a static, keyed or spun turn.
fn stretch_frames() -> Value {
    use crate::engine::test_support::make_clip;
    use crate::model::{Behavior, Easing, Property, PropertyKey};
    let mut rng = Rng(0x6672_616d_6573);
    let cases: Vec<Value> = (0..STRETCH_FRAME_CASES)
        .map(|_| {
            let dur = rng.pick(&[1.0, 2.0, 3.5, 10.0]);
            let start = rng.pick(&[0.0, 1.25, 7.0]);
            let mut clip = make_clip(uuid::Uuid::nil(), 0.0, dur, start);
            // (Its own id is a fresh one: the file must not move between runs.)
            clip.id = uuid::Uuid::nil();
            let keys = |rng: &mut Rng, values: &[f64]| -> Vec<PropertyKey> {
                let n = 2 + rng.below(3) as usize;
                (0..n)
                    .map(|i| PropertyKey {
                        time: dur * i as f64 / (n - 1) as f64,
                        value: rng.pick(values),
                        easing: rng.pick(&[Easing::Linear, Easing::Linear, Easing::EaseInOut, Easing::Hold]),
                    })
                    .collect()
            };
            // The stretch moves on one axis at least.
            let stretch = [0.25, 0.5, 1.0, 1.5, 2.0, 4.0, 10.0];
            if rng.below(2) == 0 {
                clip.set_property_keys(Property::ScaleY, keys(&mut rng, &stretch));
            } else {
                clip.transform.scale_y = rng.pick(&[1.0, 0.5, 3.0]);
            }
            clip.set_property_keys(Property::ScaleX, keys(&mut rng, &stretch));
            if !clip.stretch_moves() {
                clip.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 0.5), PropertyKey::new(dur, 2.0)]);
            }
            clip.transform.scale = rng.pick(&[1.0, 0.5, 2.0, 1.25]);
            if rng.below(3) == 0 {
                clip.set_property_keys(Property::Scale, keys(&mut rng, &[0.5, 1.0, 1.5, 3.0]));
            }
            clip.transform.pos_x = rng.pick(&[0.0, 0.2, -0.35]);
            clip.transform.pos_y = rng.pick(&[0.0, 0.1]);
            if rng.below(3) == 0 {
                clip.set_property_keys(Property::PosX, keys(&mut rng, &[-0.4, 0.0, 0.3, 0.9]));
            }
            if rng.below(4) == 0 {
                clip.set_property_keys(Property::PosY, keys(&mut rng, &[-0.2, 0.0, 0.6]));
            }
            clip.transform.rotation = rng.pick(&[0.0, 0.0, 30.0, 90.0, -15.0]);
            if rng.below(5) == 0 {
                clip.set_property_keys(Property::Rotation, keys(&mut rng, &[0.0, 0.0, 45.0]));
            }
            let mut behaviors = Vec::new();
            for _ in 0..rng.below(4) {
                behaviors.push(match rng.below(5) {
                    0 => Behavior::Breathe {
                        amount: rng.pick(&[0.05, 0.2, 0.0]),
                        speed: rng.pick(&[0.5, 1.0]),
                        phase: 0.0,
                    },
                    1 => Behavior::Drift {
                        speed: rng.pick(&[0.05, -0.1]),
                        angle: rng.pick(&[0.0, 90.0, 180.0]),
                        phase: rng.pick(&[0.0, 0.5]),
                    },
                    2 => Behavior::Shake {
                        amount: rng.pick(&[0.01, 0.03]),
                        speed: 2.0,
                        seed: 7,
                        phase: 0.0,
                    },
                    3 => Behavior::Sway {
                        amount: 5.0,
                        speed: 0.5,
                        phase: 0.0,
                    },
                    _ => Behavior::Spin { speed: 0.25, phase: 0.0 },
                });
            }
            clip.behaviors = behaviors;
            let canvas = rng.pick(&[(1920u32, 1080u32), (1080, 1920), (640, 360), (1080, 1080)]);
            assert!(clip.stretch_moves());
            json!({
                "clip": serde_json::to_value(&clip).expect("serializes"),
                "canvas": [canvas.0, canvas.1],
                "expect": frame_json(&crate::stretch_frame(&clip, canvas)),
            })
        })
        .collect();
    json!(cases)
}

pub(super) fn resolved(c: &Case) -> Result<LayerGeometry, GeometryError> {
    match c.sub {
        Some(sub) => LayerGeometry::resolve_with(c.src, c.canvas, c.fit, &c.tf, sub, c.placement),
        None => LayerGeometry::resolve_any_grid_with(c.src, c.canvas, c.fit, &c.tf, c.placement),
    }
}

pub(super) fn answer(c: &Case) -> Value {
    match resolved(c) {
        Ok(g) => json!({ "ok": geometry(&g) }),
        Err(e) => json!({ "err": e.0 }),
    }
}

pub(super) fn picture_box_json(b: PictureBox) -> Value {
    json!({ "cx": b.cx, "cy": b.cy, "w": b.w, "h": b.h, "angle": b.angle })
}

/// Whether a case is one the Preview's placement makes beyond the plain still (a stretch, a fit order): its boxes are
/// written too, so the port's `pictureBox` / `maskFrame` are held to [`LayerGeometry::picture_box`] / `mask_box`. (The
/// cases before them stay as they were.)
fn writes_boxes(c: &Case) -> bool {
    c.placement.order != FitOrder::Fitted || c.placement.stretch.is_some() || c.tf.is_stretched()
}

const PIX_FMTS: [&str; 22] = [
    "yuv420p",
    "yuvj420p",
    "yuv420p10le",
    "nv12",
    "p010le",
    "p210be",
    "p416le",
    "yuv422p",
    "yuv422p10",
    "nv16",
    "yuv440p",
    "yuv411p",
    "yuv410p",
    "yuv444p12le",
    "gray",
    "gray16le",
    "gbrp10le",
    "rgb24",
    "bgr0",
    "yuva420p",
    "YUV420P",
    "rgb565le",
];

fn corpus() -> Value {
    let mut rng = Rng(0x6b65_7266_6236);
    let mut cases = hand_made();
    let random: Vec<Case> = (0..RANDOM_CASES).map(|_| random(&mut rng)).collect();
    let blurred: Vec<Case> = random
        .iter()
        .step_by(BLUR_EVERY)
        .map(|c| Case { fit: Fit::Blur, ..*c })
        .collect();
    cases.extend(random);
    cases.extend(blurred);
    // The stretch, appended so every case before it keeps its place and its answer: by hand, then from a generator of
    // its own (the first one's sequence is the cases above).
    cases.extend(stretched_by_hand());
    let mut rng = Rng(0x0073_7472_6574_6368);
    cases.extend((0..STRETCHED_CASES).map(|_| random_stretched(&mut rng)));
    // The fit orders without a stretch (the geometry places any picture in the order it is told), from a third generator.
    let mut rng = Rng(0x006f_7264_6572_6564);
    cases.extend((0..ORDERED_CASES).map(|_| random_ordered(&mut rng)));
    json!({
        "about": "Written by kerf-core (layer_geometry/corpus.rs); replayed by layer-geometry.test.ts. Regenerate: KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus",
        "cases": cases.iter().map(|c| {
            let mut v = json!({
                "src": [c.src.0, c.src.1],
                "canvas": [c.canvas.0, c.canvas.1],
                "fit": c.fit,
                "tf": serde_json::to_value(c.tf).expect("serializes"),
                "sub": c.sub.map(sub_json),
                "keyed": c.placement.keyframed.map(|k| json!({ "scale": k.scale, "rotation": k.rotation, "rotates": k.rotates, "opacity": k.opacity })),
                "offset": [c.placement.offset.0, c.placement.offset.1],
                "expect": answer(c),
            });
            // (A case placed as it always was writes neither, so the cases before the stretch read as they did.)
            if c.placement.order != FitOrder::Fitted {
                v["order"] = json!(order_json(c.placement.order));
            }
            if let Some(f) = &c.placement.stretch {
                v["stretch"] = frame_json(f);
            }
            if let (true, Ok(g)) = (writes_boxes(c), resolved(c)) {
                v["boxes"] = json!({ "picture": picture_box_json(g.picture_box()), "mask": picture_box_json(g.mask_box()) });
            }
            v
        }).collect::<Vec<_>>(),
        "pix_fmts": PIX_FMTS.iter().map(|n| json!({ "name": n, "sub": pix_fmt_subsampling(n).map(sub_json) })).collect::<Vec<_>>(),
        "stretch_frames": stretch_frames(),
    })
}

#[test]
fn layer_geometry_corpus_is_what_this_engine_does() {
    let fresh = format!("{}\n", serde_json::to_string(&corpus()).expect("serializes"));
    if std::env::var_os("KERF_BLESS_CORPUS").is_some() {
        std::fs::write(CORPUS_PATH, &fresh).expect("writes the corpus");
        return;
    }
    let on_disk = std::fs::read_to_string(CORPUS_PATH)
        .expect("frontend/src/lib/fixtures/layer-geometry-corpus.json — generate it with KERF_BLESS_CORPUS=1")
        .replace("\r\n", "\n");
    assert!(
        on_disk == fresh,
        "the layer geometry corpus is stale: the engine now places a layer where the checked-in answers do not say. \
         Regenerate with KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus, \
         then run `bun test` — the replay says what the port has to follow."
    );
}

#[test]
fn the_corpus_has_answers_of_every_kind() {
    let c = corpus();
    let cases = c["cases"].as_array().expect("cases");
    let count = |f: &dyn Fn(&Value) -> bool| cases.iter().filter(|x| f(x)).count();
    // The stretch: held in every order, and moving, turned (by a number and by keys) and placed.
    let held = |x: &Value| x["tf"].get("scale_x").is_some() || x["tf"].get("scale_y").is_some();
    let ok = |x: &Value| x["expect"].get("ok").is_some();
    assert!(count(&|x| held(x) && ok(x) && x.get("stretch").is_none() && x.get("order").is_none()) >= 60);
    assert!(count(&|x| ok(x) && x["order"] == "folded") >= 30);
    assert!(count(&|x| ok(x) && x["order"] == "uncropped") >= 20);
    assert!(count(&|x| ok(x) && x.get("stretch").is_some()) >= 60);
    assert!(count(&|x| !x["expect"]["ok"]["stretch"].is_null() && !x["expect"]["ok"]["rotation"].is_null()) >= 15);
    assert!(count(&|x| !x["expect"]["ok"]["stretch"].is_null() && !x["keyed"].is_null()) >= 10);
    assert!(c["stretch_frames"].as_array().expect("frames").len() == STRETCH_FRAME_CASES);
    // The fit orders with no stretch, and the boxes of every case the Preview places beyond the plain still, an odd
    // picture's (whose mask frame reaches past the drawn box) included.
    assert!(count(&|x| ok(x) && x.get("order").is_some() && !held(x) && x.get("stretch").is_none()) >= 100);
    assert!(count(&|x| x.get("boxes").is_some()) >= 350);
    let odd = |x: &Value, i: usize| x["expect"]["ok"]["picture"][i].as_u64().is_some_and(|v| v % 2 == 1);
    assert!(count(&|x| !x["expect"]["ok"]["stretch"].is_null() && odd(x, 0)) >= 2);
    assert!(count(&|x| !x["expect"]["ok"]["stretch"].is_null() && odd(x, 1)) >= 2);
    assert!(count(&|x| x["expect"].get("err").is_some()) >= 5);
    assert!(count(&|x| x["expect"]["ok"]["matte"] == true) >= 3);
    assert!(count(&|x| !x["expect"]["ok"]["rotation"].is_null() && x["expect"].get("ok").is_some()) >= 40);
    assert!(count(&|x| x["expect"]["ok"]["translucent"] == true) >= 10);
    assert!(count(&|x| !x["keyed"].is_null() && x["expect"].get("ok").is_some()) >= 40);
    assert!(count(&|x| x["fit"] == "blur" && x["expect"]["ok"]["matte"] == true) >= 2);
    assert!(count(&|x| x["fit"] == "blur" && x["expect"].get("ok").is_some()) >= 40);
}

//! The differential corpus for the Preview's placement of a clip as the scrubbed still places it
//! (`frontend/src/lib/clip-placement.ts`' `placementOf` / `stillPlacementOf`), which the mask handles are
//! drawn from. A clip whose transform is animated is placed from the pose sampled at the playhead, **never padded to the
//! frame** whatever that pose is ([`Keyed::SAMPLED`], a keyed opacity kept keyed), in the order its chain fits and zooms
//! in ([`crate::model::Clip::fit_order`]), a stretch that moves on the frame the engine bounds for it; the planner
//! decides all of that from the clip, and this corpus asks it.
//!
//! Each case is a clip, a picture, a project frame and a moment, and what the planner answered: the pose it samples
//! (every keyed number and live behaviour at the playhead), the keyed numbers it gives the layer, the fit order, and the
//! geometry [`LayerGeometry::resolve_with`] makes of those — the one `stretch_rendered.rs` and `still_pad_rendered.rs`
//! hold to FFmpeg's own still — with its picture and mask boxes. The port replays the file
//! (`sampled-placement.test.ts`) from the clip alone, so a rule changed here without the port following fails there,
//! naming the case. (The geometry is the integer one: a clip whose zoom or position moves is also placed by the
//! export's sub-pixel `perspective`, which this does not model, as `Placed` is no part of the page's geometry.)
//!
//! Regenerate after an intended change:
//! `KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus`

use serde_json::{json, Value};

use super::corpus::{answer, order_json, picture_box_json, resolved, Case, Rng};
use super::*;
use crate::model::{Clip, Mask};

const CORPUS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../frontend/src/lib/fixtures/sampled-placement-corpus.json"
);

/// A picture's or a frame's width and height.
type Size = (u32, u32);

/// How many clips the random generator writes, after the ones made by hand.
const RANDOM_CASES: usize = 220;

/// The pictures the clips are placed on: pillarboxes, letterboxes, odd sides, a picture of the frame's own shape and a
/// tiny one.
const SOURCES: [(u32, u32); 14] = [
    (720, 540),
    (480, 360),
    (203, 360),
    (1920, 1080),
    (1080, 1920),
    (640, 360),
    (641, 361),
    (1440, 1080),
    (360, 640),
    (1000, 1650),
    (3840, 2160),
    (180, 320),
    (1999, 1001),
    (64, 35),
];

/// The project frames, which a preview or an export draws at: the frame's size is the one thing the geometry rounds by.
const FRAMES: [(u32, u32); 12] = [
    (640, 360),
    (1920, 1080),
    (1280, 720),
    (960, 540),
    (360, 640),
    (1080, 1920),
    (1080, 1080),
    (1080, 1350),
    (480, 270),
    (3840, 2160),
    (320, 180),
    (64, 36),
];

/// One animated clip as the Preview meets it (`dur` seconds of source, on the timeline from `start`, at a speed of its own): some numbers of its transform keyed (in a channel of their own, or in the
/// legacy bundle), a live behaviour, a static pose under them, a crop, a stretch, a mask or a vignette, and the keys' first
/// value at the rest pose most of the time, so that the moment asked for often samples to the identity.
fn random_clip(rng: &mut Rng, dur: f64, start: f64) -> Clip {
    use crate::engine::test_support::make_clip;
    use crate::model::{Behavior, Easing, Keyframe, MaskShape, PropertyKey, VideoEffect};
    let mut clip = make_clip(uuid::Uuid::nil(), 0.0, dur, start);
    clip.id = uuid::Uuid::nil();
    // A retimed clip is as long on the timeline as its speed makes it; its numbers are keyed on that clock, and so are
    // its behaviours, whatever the source plays at.
    clip.speed = rng.pick(&[1.0, 1.0, 1.0, 2.0, 0.5, -1.0]);
    let dur = clip.duration();
    let keys = |rng: &mut Rng, rest: f64, values: &[f64]| -> Vec<PropertyKey> {
        let n = 2 + rng.below(2) as usize;
        (0..n)
            .map(|i| PropertyKey {
                time: dur * i as f64 / (n - 1) as f64,
                value: if i == 0 && rng.below(10) < 6 { rest } else { rng.pick(values) },
                easing: rng.pick(&[Easing::Linear, Easing::Linear, Easing::EaseInOut, Easing::Hold]),
            })
            .collect()
    };
    // The static pose under the keys.
    if rng.below(2) == 0 {
        clip.transform.scale = rng.pick(&[0.5, 1.5, 2.0, 0.8, 1.25]);
        clip.transform.pos_x = rng.pick(&[0.1, -0.2, 0.0]);
        clip.transform.pos_y = rng.pick(&[0.05, 0.0]);
        clip.transform.rotation = rng.pick(&[0.0, 30.0, 90.0, -15.0]);
    }
    if rng.below(4) == 0 {
        clip.transform.scale_x = rng.pick(&[1.5, 0.5, 2.0]);
    }
    if rng.below(6) == 0 {
        clip.transform.scale_y = rng.pick(&[0.8, 1.25]);
    }
    if rng.below(5) == 0 {
        clip.transform.crop_left = rng.pick(&[0.05, 0.2, 0.0123]);
        clip.transform.crop_top = rng.pick(&[0.0, 0.11]);
        clip.transform.crop_right = rng.pick(&[0.03, 0.0]);
        clip.transform.crop_bottom = rng.pick(&[0.0, 0.07]);
    }
    if rng.below(40) == 0 {
        // A crop that leaves nothing: the geometry is refused, and the Preview draws no box.
        clip.transform.crop_left = 0.6;
        clip.transform.crop_right = 0.6;
    }
    if rng.below(6) == 0 {
        // The legacy bundle keys every number at once.
        let n = 2 + rng.below(2) as usize;
        clip.keyframes = (0..n)
            .map(|i| Keyframe {
                time: dur * i as f64 / (n - 1) as f64,
                scale: if i == 0 { 1.0 } else { rng.pick(&[1.0, 1.5, 0.7]) },
                pos_x: if i == 0 { 0.0 } else { rng.pick(&[0.0, 0.2, -0.1]) },
                pos_y: 0.0,
                rotation: if i == 0 { 0.0 } else { rng.pick(&[0.0, 30.0]) },
                opacity: if i == 0 { 1.0 } else { rng.pick(&[1.0, 0.5]) },
                easing: Easing::Linear,
            })
            .collect();
    } else {
        for (prop, rest, values) in [
            (Property::Scale, 1.0, &[0.5, 1.0, 1.5, 2.0, 0.75][..]),
            (Property::PosX, 0.0, &[-0.3, 0.0, 0.15, 0.4][..]),
            (Property::PosY, 0.0, &[-0.2, 0.0, 0.3][..]),
            (Property::Rotation, 0.0, &[0.0, 15.0, -30.0, 90.0, 180.0][..]),
            (Property::Opacity, 1.0, &[0.0, 0.5, 1.0][..]),
            (Property::ScaleX, 1.0, &[0.5, 1.0, 1.5, 2.0][..]),
            (Property::ScaleY, 1.0, &[0.6, 1.0, 1.4][..]),
        ] {
            // (A stretch is keyed less often than the rest: most clips here have none.)
            let odds = if matches!(prop, Property::ScaleX | Property::ScaleY) {
                8
            } else {
                4
            };
            if rng.below(odds) == 0 {
                clip.set_property_keys(prop, keys(rng, rest, values));
            }
        }
    }
    if rng.below(7) == 0 {
        clip.behaviors = vec![match rng.below(5) {
            0 => Behavior::Sway {
                amount: 5.0,
                speed: 0.5,
                phase: 0.0,
            },
            1 => Behavior::Breathe {
                amount: 0.1,
                speed: 0.5,
                phase: 0.0,
            },
            2 => Behavior::Drift {
                speed: 0.05,
                angle: rng.pick(&[0.0, 90.0, 45.0]),
                phase: 0.0,
            },
            3 => Behavior::Shake {
                amount: 0.01,
                speed: 2.0,
                seed: 7,
                phase: 0.0,
            },
            _ => Behavior::Spin { speed: 0.25, phase: 0.0 },
        }];
    }
    if rng.below(4) > 0 {
        clip.mask = Some(Mask {
            shape: rng.pick(&[MaskShape::Rect, MaskShape::Ellipse]),
            x: rng.pick(&[0.5, 0.3]),
            y: 0.5,
            width: rng.pick(&[0.5, 0.8]),
            height: 0.5,
            feather: rng.pick(&[0.15, 0.0]),
            inverted: false,
        });
    }
    if rng.below(10) == 0 {
        clip.effects.push(VideoEffect::Vignette);
    }
    clip
}

/// What a case is placed on: the picture's size and pixel format, the project frame and its fit, and the playhead.
#[derive(Clone, Copy)]
struct Setup {
    src: (u32, u32),
    pix_fmt: Option<&'static str>,
    canvas: (u32, u32),
    fit: Fit,
    at: f64,
}

/// One case: `clip` asked of the planner on `s`, and what it answered, as the geometry resolves it.
fn case_of(clip: &Clip, s: &Setup) -> Value {
    use crate::engine::test_support::{test_asset, timeline_of, video_stream, video_track};
    use crate::model::Delivery;
    use crate::render_plan::{CompositeColorPolicy, RenderPlan};
    let Setup {
        src,
        pix_fmt,
        canvas,
        fit,
        at,
    } = *s;
    let mut stream = video_stream(src.0, src.1, 30.0);
    stream.pix_fmt = pix_fmt.map(String::from);
    let mut asset = test_asset(vec![stream]);
    asset.id = uuid::Uuid::nil();
    let mut tl = timeline_of(vec![video_track(vec![clip.clone()])]);
    tl.format = Some(Delivery::new(canvas.0, canvas.1, fit));
    let plan = RenderPlan::at(
        &tl,
        std::slice::from_ref(&asset),
        &crate::ExportOptions::default(),
        at,
        CompositeColorPolicy::FixedBt601,
    )
    .expect("a plan");
    let layer = plan.layers.last().expect("the clip is on screen");
    assert_eq!(
        (plan.canvas.width, plan.canvas.height, plan.canvas.fit),
        (canvas.0, canvas.1, fit)
    );
    // The planner keys a layer exactly when its clip's transform is animated, and a still gives it the sampled numbers.
    let keyed = plan.placement(layer).keyframed;
    assert_eq!(keyed.is_some(), clip.is_animated());
    if let Some(k) = keyed {
        assert_eq!(
            k,
            Keyed {
                opacity: clip.is_keyed(Property::Opacity),
                ..Keyed::SAMPLED
            }
        );
    }
    let case = Case {
        src,
        canvas,
        fit,
        tf: layer.transform,
        sub: layer.stream.subsampling(),
        placement: Placement {
            keyframed: keyed,
            order: layer.fit_order,
            stretch: clip.stretch_moves().then(|| crate::stretch_frame(clip, canvas)),
            ..Placement::STILL
        },
    };
    let mut v = json!({
        "clip": serde_json::to_value(clip).expect("serializes"),
        "src": [src.0, src.1],
        "pix_fmt": pix_fmt,
        "canvas": [canvas.0, canvas.1],
        "fit": fit,
        "at": at,
        "pose": serde_json::to_value(layer.transform).expect("serializes"),
        "keyed": keyed.map(|k| json!({ "scale": k.scale, "rotation": k.rotation, "rotates": k.rotates, "opacity": k.opacity })),
        "order": order_json(layer.fit_order),
        "expect": answer(&case),
    });
    if let Ok(g) = resolved(&case) {
        v["boxes"] = json!({ "picture": picture_box_json(g.picture_box()), "mask": picture_box_json(g.mask_box()) });
    }
    v
}

/// The clips of the engine's own tests of the sampled placement (`still_pad_rendered.rs`, `parity.rs`'s `checker_sp_*`:
/// a 4:3 picture letterboxed in a 16:9 frame, a 203x360 one, 16:9 in a tall frame) at the moments they sample to the identity
/// — the push-in at its first key, an opacity ramp at its end, a position, a turn and a stretch at rest, a sway at its
/// zero — and a pose away from it; and the same clips unkeyed, which stay the padded letterbox.
fn by_hand() -> Vec<Value> {
    use crate::engine::test_support::make_clip;
    use crate::model::{Behavior, PropertyKey};
    let key = |prop: Property, keys: &[(f64, f64)]| (prop, keys.iter().map(|k| PropertyKey::new(k.0, k.1)).collect::<Vec<_>>());
    let clip_with = |edit: &dyn Fn(&mut Clip)| {
        let mut clip = make_clip(uuid::Uuid::nil(), 0.0, 2.0, 0.0);
        clip.id = uuid::Uuid::nil();
        clip.mask = Some(Mask::default());
        edit(&mut clip);
        clip
    };
    let keyed = |k: (Property, Vec<PropertyKey>)| {
        clip_with(&move |c: &mut Clip| {
            c.set_property_keys(k.0, k.1.clone());
        })
    };
    let retimed = |start: f64, source: f64, speed: f64, edit: &dyn Fn(&mut Clip)| {
        clip_with(&|c: &mut Clip| {
            c.timeline_start = start;
            c.source_out = source;
            c.speed = speed;
            assert!((c.duration() - 2.0).abs() < 1e-9, "every clip here is two seconds long");
            edit(c);
        })
    };
    let clips = [
        ("plain", clip_with(&|_| {})),
        ("push-in", keyed(key(Property::Scale, &[(0.0, 1.0), (1.5, 1.5)]))),
        ("opacity ramp", keyed(key(Property::Opacity, &[(0.0, 0.0), (1.0, 1.0)]))),
        ("position", keyed(key(Property::PosX, &[(0.0, 0.0), (2.0, 0.2)]))),
        ("turn", keyed(key(Property::Rotation, &[(0.0, 0.0), (2.0, 45.0)]))),
        ("stretch moves", keyed(key(Property::ScaleX, &[(0.0, 1.0), (2.0, 1.5)]))),
        ("stretch keyed at 1", keyed(key(Property::ScaleX, &[(0.0, 1.0), (2.0, 1.0)]))),
        (
            "sway",
            clip_with(&|c| {
                c.behaviors = vec![Behavior::Sway {
                    amount: 6.0,
                    speed: 0.5,
                    phase: 0.0,
                }];
            }),
        ),
        (
            "held zoom",
            clip_with(&|c| {
                c.transform.scale = 1.5;
            }),
        ),
        (
            "held zoom, position keyed",
            clip_with(&|c| {
                c.transform.scale = 1.5;
                c.set_property_keys(Property::PosX, vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 0.1)]);
            }),
        ),
        (
            "held stretch, position keyed",
            clip_with(&|c| {
                c.transform.scale_x = 1.4;
                c.transform.scale_y = 0.9;
                c.set_property_keys(Property::PosY, vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 0.1)]);
            }),
        ),
        (
            "cropped, opacity keyed",
            clip_with(&|c| {
                c.transform.crop_left = 0.1;
                c.transform.crop_right = 0.05;
                c.set_property_keys(
                    Property::Opacity,
                    vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 0.5)],
                );
            }),
        ),
        // Keys and behaviours are on the clip's own clock: a clip that starts at 5 s is at its first key at 5 s, whatever it plays at.
        (
            "late start, push-in",
            retimed(5.0, 2.0, 1.0, &|c| {
                c.set_property_keys(Property::Scale, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(1.5, 1.5)]);
            }),
        ),
        (
            "late start, twice the speed, position and opacity",
            retimed(3.5, 4.0, 2.0, &|c| {
                c.set_property_keys(Property::PosX, vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 0.2)]);
                c.set_property_keys(
                    Property::Opacity,
                    vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 0.5)],
                );
            }),
        ),
        (
            "late start, half speed, reversed, sway",
            retimed(7.0, 1.0, -0.5, &|c| {
                c.behaviors = vec![Behavior::Sway {
                    amount: 6.0,
                    speed: 0.5,
                    phase: 0.0,
                }];
            }),
        ),
    ];
    let pictures: [(Size, Size, Fit); 10] = [
        ((720, 540), (640, 360), Fit::Contain),
        ((720, 540), (1920, 1080), Fit::Contain),
        ((203, 360), (640, 360), Fit::Contain),
        ((640, 360), (360, 640), Fit::Contain),
        ((640, 360), (360, 640), Fit::Blur),
        ((720, 540), (640, 360), Fit::Cover),
        ((1920, 1080), (1920, 1080), Fit::Contain),
        ((641, 361), (1280, 720), Fit::Contain),
        // A picture of the frame's own shape, which a zoom in under Cover does not cut to the frame first.
        ((1920, 1080), (1920, 1080), Fit::Cover),
        ((640, 360), (1280, 720), Fit::Cover),
    ];
    let mut out = Vec::new();
    for (i, (src, canvas, fit)) in pictures.into_iter().enumerate() {
        for (_, clip) in &clips {
            // (A picture whose pixel format is not told is placed where every grid agrees: half of them.)
            for (j, at) in [0.0, 1.0, 1.99].into_iter().enumerate() {
                let at = clip.timeline_start + at;
                let pix_fmt = [Some("yuv420p"), None][(i + j) % 2];
                out.push(case_of(
                    clip,
                    &Setup {
                        src,
                        pix_fmt,
                        canvas,
                        fit,
                        at,
                    },
                ));
            }
        }
    }
    out
}

fn random_cases() -> Vec<Value> {
    let mut rng = Rng(0x0073_616d_706c_6564);
    let mut out = Vec::new();
    while out.len() < RANDOM_CASES {
        let dur = rng.pick(&[2.0, 4.0]);
        let start = rng.pick(&[0.0, 1.25, 7.0]);
        let clip = random_clip(&mut rng, dur, start);
        let src = if rng.below(3) == 0 {
            rng.pick(&[(720, 540), (480, 360), (203, 360)])
        } else {
            rng.pick(&SOURCES)
        };
        let canvas = if rng.below(2) == 0 { (1920, 1080) } else { rng.pick(&FRAMES) };
        // The moments: the clip's first, its keys' (at its start and end, in the middle), and between.
        let end = clip.duration();
        let local = rng.pick(&[0.0, 0.0, 0.25, end / 2.0, end * 0.35, end - 0.04, end * 0.7]);
        let s = Setup {
            src,
            pix_fmt: rng.pick(&[None, None, Some("yuv420p"), Some("yuv444p"), Some("yuv422p"), Some("nv12")]),
            canvas,
            fit: rng.pick(&[Fit::Contain, Fit::Contain, Fit::Cover, Fit::Blur]),
            at: start + local,
        };
        out.push(case_of(&clip, &s));
    }
    out
}

fn corpus() -> Value {
    let mut cases = by_hand();
    cases.extend(random_cases());
    json!({
        "about": "Written by kerf-core (layer_geometry/sampled_corpus.rs); replayed by sampled-placement.test.ts. Regenerate: KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus",
        "cases": cases,
    })
}

/// Where two corpora differ, or `None`: the same shape and the same strings and integers, and numbers within `1e-9` of
/// each other (relative to the larger, or to 1 below that), as the behaviours corpus is read (`model/behavior.rs`). The
/// poses in this one carry the platform libm's `sin` / `cos` (a sway, a breath, a spin, easings), which glibc, macOS,
/// Windows and arm answer a unit in the last place apart, and the angles and the factors made of them.
fn first_difference(path: &str, a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.is_f64() || y.is_f64() => {
            let (x, y) = (x.as_f64()?, y.as_f64()?);
            ((x - y).abs() > 1e-9 * x.abs().max(y.abs()).max(1.0)).then(|| format!("{path}: {x} against {y}"))
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path}: {} entries against {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (x, y))| first_difference(&format!("{path}[{i}]"), x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            if x.keys().ne(y.keys()) {
                return Some(format!(
                    "{path}: keys {:?} against {:?}",
                    x.keys().collect::<Vec<_>>(),
                    y.keys().collect::<Vec<_>>()
                ));
            }
            x.iter().find_map(|(k, x)| first_difference(&format!("{path}.{k}"), x, &y[k]))
        }
        _ => (a != b).then(|| format!("{path}: {a} against {b}")),
    }
}

#[test]
fn layer_geometry_corpus_of_the_sampled_placement_is_what_this_engine_does() {
    let fresh = format!("{}\n", serde_json::to_string(&corpus()).expect("serializes"));
    if std::env::var_os("KERF_BLESS_CORPUS").is_some() {
        std::fs::write(CORPUS_PATH, &fresh).expect("writes the corpus");
        return;
    }
    let on_disk = std::fs::read_to_string(CORPUS_PATH)
        .expect("frontend/src/lib/fixtures/sampled-placement-corpus.json — generate it with KERF_BLESS_CORPUS=1")
        .replace("\r\n", "\n");
    let blessed: Value = serde_json::from_str(&on_disk).expect("the corpus is JSON");
    // Numerically, not byte for byte: the poses in it are the blessing machine's libm's.
    if let Some(at) = first_difference("corpus", &blessed, &corpus()) {
        panic!(
            "the sampled placement corpus is stale ({at}): the engine now places an animated clip where the checked-in answers do not say. \
             Regenerate with KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- layer_geometry_corpus, \
             then run `bun test` — the replay says what the port has to follow."
        );
    }
}

#[test]
fn the_sampled_corpus_freshness_test_reads_numbers_to_a_tolerance_and_nothing_else_loosely() {
    let blessed = corpus();
    // Another libm: every sin / cos of a behaviour a few units in the last place off. The same corpus: no integer in it,
    // no box, no order, no refusal reads that digit.
    for ulps in [1, -1, 4] {
        let other = crate::model::with_libm_ulps(ulps, corpus);
        assert_ne!(other, blessed, "the sines are in the corpus ({ulps:+} ulp)");
        assert_eq!(first_difference("corpus", &blessed, &other), None, "{ulps:+} ulp");
    }
    // A real change is seen: a number off by a millionth, an integer, a name, a missing key, a missing case.
    let moved = |edit: &dyn Fn(&mut Value)| {
        let mut v = blessed.clone();
        edit(&mut v);
        first_difference("corpus", &blessed, &v)
    };
    assert!(moved(&|v| v["cases"][0]["at"] = json!(0.000001)).is_some());
    assert!(moved(&|v| v["cases"][0]["src"][0] = json!(721)).is_some());
    assert!(moved(&|v| v["cases"][0]["fit"] = json!("cover")).is_some());
    assert!(moved(&|v| v["cases"][0]["expect"]["ok"]["picture"][0] = json!(2)).is_some());
    assert!(moved(&|v| v["cases"][0]["expect"] = json!({ "err": "none" })).is_some());
    assert!(moved(&|v| {
        v["cases"].as_array_mut().expect("cases").pop();
    })
    .is_some());
    // And the blessed file is deterministic: written twice, the same text.
    assert_eq!(
        serde_json::to_string(&corpus()).expect("serializes"),
        serde_json::to_string(&blessed).expect("serializes")
    );
}

#[test]
fn layer_geometry_corpus_of_the_sampled_placement_has_answers_of_every_kind() {
    let c = corpus();
    let cases = c["cases"].as_array().expect("cases");
    let count = |f: &dyn Fn(&Value) -> bool| cases.iter().filter(|x| f(x)).count();
    let ok = |x: &Value| x["expect"].get("ok").is_some();
    let identity = |x: &Value| {
        let p = &x["pose"];
        let at = |k: &str, d: f64| p.get(k).and_then(Value::as_f64).unwrap_or(d);
        [
            ("scale", 1.0),
            ("scale_x", 1.0),
            ("scale_y", 1.0),
            ("pos_x", 0.0),
            ("pos_y", 0.0),
            ("rotation", 0.0),
            ("opacity", 1.0),
        ]
        .iter()
        .all(|(k, d)| at(k, *d) == *d)
    };
    // An animated clip sampled to the identity pose, on a picture that does not fill the frame: bare, never the matte.
    let letterboxed = |x: &Value| ok(x) && x["expect"]["ok"]["picture"] != json!(x["canvas"]);
    assert!(count(&|x| !x["keyed"].is_null() && identity(x) && letterboxed(x) && x["expect"]["ok"]["matte"] == false) >= 60);
    // ...and nothing animated is ever a matte, while the same clips unkeyed at the identity still are.
    assert_eq!(count(&|x| !x["keyed"].is_null() && x["expect"]["ok"]["matte"] == true), 0);
    assert!(count(&|x| x["keyed"].is_null() && identity(x) && x["expect"]["ok"]["matte"] == true) >= 20);
    // The order and the stretch it carries, a refusal, a turn, a crop, a keyed opacity.
    assert!(count(&|x| ok(x) && x["order"] == "folded") >= 20);
    assert!(count(&|x| ok(x) && x["order"] == "uncropped") >= 5);
    assert!(count(&|x| !x["expect"]["ok"]["stretch"].is_null()) >= 20);
    assert!(count(&|x| x["expect"].get("err").is_some()) >= 3);
    assert!(count(&|x| !x["keyed"].is_null() && !x["expect"]["ok"]["rotation"].is_null()) >= 30);
    assert!(count(&|x| !x["keyed"].is_null() && x["keyed"]["opacity"] == true && ok(x)) >= 30);
    assert!(count(&|x| x["clip"]["keyframes"].as_array().is_some_and(|k| !k.is_empty()) && ok(x)) >= 20);
    assert!(count(&|x| x["clip"]["behaviors"].as_array().is_some_and(|k| !k.is_empty()) && ok(x)) >= 20);
    // Every size the cases are placed on, odd pictures and tiny frames among them.
    assert!(
        count(&|x| ok(x)
            && x["expect"]["ok"]["picture"]
                .as_array()
                .is_some_and(|p| p.iter().any(|v| v.as_u64().unwrap_or(0) % 2 == 1)))
            >= 40
    );
    assert!(count(&|x| x["canvas"] != json!([1920, 1080])) >= 100);
    assert!(count(&|x| x.get("boxes").is_some()) >= 400);
}

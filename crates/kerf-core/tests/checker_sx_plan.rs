//! `checker/sx/plan`: what the plan carries for a held per-axis stretch against what the export's graph is built from, with no FFmpeg.
//!
//! The graph's one `scale` for a stretch that holds still takes the FIRST key's value on each axis (`Clip::held_stretch`); the plan's layer
//! carries the pose it samples at the frame. Keys that differ by no more than `Clip::stretch_moves`' tolerance (1e-9) are "held", and a value
//! a hair under a factor that makes `iw*sx` whole truncates a pixel away: the plan then draws a picture one pixel narrower (or wider)
//! than the export's, on every frame the sampled key has crossed the integer, and the frame is not refused.
//!
//! ```text
//! cargo test -p kerf-core --no-default-features --test checker_sx_plan -- --ignored --nocapture
//! ```
//!
//! `motion_parity`'s `checker_sx_motion_a_keyed_stretch_inside_the_tolerance_is_what_the_graph_holds` measures it against FFmpeg (frames 4 to 29 of
//! a 30 frame export differ by up to 146 levels on 9.0.2).

#![allow(clippy::print_stderr)]

use chrono::Utc;
use kerf_core::{
    Asset, Clip, CompositeColorPolicy, ExportOptions, PlanRequest, Planner, Property, PropertyKey, StreamInfo, StreamKind,
    Timeline, Track,
};
use uuid::Uuid;

fn asset(w: u32, h: u32) -> Asset {
    Asset {
        id: Uuid::new_v4(),
        path: "/media/a.mp4".into(),
        name: "a".into(),
        duration: 20.0,
        streams: vec![StreamInfo {
            index: 0,
            kind: StreamKind::Video,
            codec: "h264".into(),
            width: Some(w),
            height: Some(h),
            fps: Some(30.0),
            sample_rate: None,
            channels: None,
            image: false,
            projection: None,
            rotation: 0,
            color_transfer: None,
            color_primaries: None,
            pix_fmt: Some("yuv420p".into()),
            color_space: None,
            color_range: Some("tv".into()),
            lead: 0.0,
            time_base: None,
        }],
        imported_at: Utc::now(),
        source_paths: Vec::new(),
        voiceover: None,
        music_score: None,
        sound_effect: None,
        tags: Vec::new(),
    }
}

/// The stretch the plan's layer carries at output frames `0..30` of a one second clip, and the stretch the graph is built from.
fn carried(edit: &dyn Fn(&mut Clip)) -> (Vec<(f64, f64)>, Option<(f64, f64)>) {
    let a = asset(640, 360);
    let mut clip = Clip::new(a.id, 0.0, 1.0, 0.0);
    edit(&mut clip);
    let held = clip.held_stretch();
    let timeline = Timeline {
        tracks: vec![Track {
            clips: vec![clip],
            ..Track::new(StreamKind::Video, "V1")
        }],
        ..Timeline::new()
    };
    let opts = ExportOptions {
        fps: Some(30.0),
        ..ExportOptions::default()
    };
    let planner = Planner::new(
        &timeline,
        std::slice::from_ref(&a),
        &opts,
        PlanRequest::motion(CompositeColorPolicy::BottomLayerTag),
    )
    .expect("planner");
    let poses = (0..30)
        .map(|k| {
            let plan = planner.at_frame(k).expect("plan");
            let t = &plan.layers[0].transform;
            (t.scale_x, t.scale_y)
        })
        .collect();
    (poses, held)
}

#[test]
#[ignore = "fails on gpu/stretch: the plan carries the sampled stretch, the graph the first key's (see the module docs)"]
fn a_keyed_stretch_inside_the_tolerance_is_carried_as_the_graph_holds_it() {
    let keyed = |p: Property, a: f64, b: f64| {
        move |c: &mut Clip| c.set_property_keys(p, vec![PropertyKey::new(0.0, a), PropertyKey::new(1.0, b)])
    };
    let mut wrong = Vec::new();
    for (name, p, a, b) in [
        ("x starts below 0.5, ends above", Property::ScaleX, 0.5 - 1e-10, 0.5 + 8e-10),
        ("x starts above 0.5, ends below", Property::ScaleX, 0.5 + 8e-10, 0.5 - 1e-10),
        (
            "y starts below 0.75, ends above",
            Property::ScaleY,
            0.75 - 1e-10,
            0.75 + 8e-10,
        ),
        (
            "x starts at 1 and ends below (no stretch at all)",
            Property::ScaleX,
            1.0,
            1.0 - 5e-10,
        ),
    ] {
        let (poses, held) = carried(&keyed(p, a, b));
        let (hx, hy) = held.expect("keys inside the tolerance are held");
        // What the stretch makes of the 640x360 picture: each side truncated, as `scale` reads `iw*sx:ih*sy`.
        let sides = |x: f64, y: f64| ((640.0 * x) as i64, (360.0 * y) as i64);
        let off = poses.iter().filter(|&&(x, y)| sides(x, y) != sides(hx, hy)).count();
        eprintln!(
            "{name}: the graph holds ({hx}, {hy}), a picture of {:?}; the plan carries another size on {off} of 30 frames",
            sides(hx, hy)
        );
        if off > 0 {
            wrong.push(format!("{name}: {off} of 30 frames"));
        }
    }
    assert!(wrong.is_empty(), "the plan's stretch is not the graph's: {wrong:?}");
}

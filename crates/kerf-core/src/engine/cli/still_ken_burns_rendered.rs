//! The scrubbed still of a still image on a Ken Burns move, held to the export's frame at the same moment
//! (`#[ignore]`d: they drive the real `ffmpeg`).
//!
//! The export scales the picture once, ahead of the `loop`, to the smallest size with a pixel for every frame pixel at the clip's
//! *greatest* magnification (`StillMotion::build` over every frame of the clip), cuts the window any frame reads and draws each
//! frame with one `perspective` out of that copy. The still used to make the copy for the one moment it draws: another size, so
//! another resample (Lanczos at two sizes differs on any detail), and every frame it shows differed from the file's by 20 to 50
//! levels on a busy picture.
//!
//! A busy 2400x1600 picture (fine colour detail and noise: a smooth one hides the difference) goes through both on the move cases
//! below; the frames are compared pixel by pixel after the same conversion to `rgb24`, at the delivery's size and at half of it
//! (the still at a preview's width against the export rendered at that resolution).
//!
//! `KERF_STILL_VERBOSE=1` prints every frame, `KERF_STILL_GRAPHS=1` also the export's and the still's graphs.
//!
//! `cargo test -p kerf-core --no-default-features -- --ignored still_ken_burns_rendered`
//! (`KERF_FFMPEG` / `KERF_FFPROBE` pick the build). The one test that is not `#[ignore]`d reads the graphs only: the copy the still
//! makes is the export's text, at every moment.

use std::path::Path;

use super::still_compare::{distance, export_frame, graph_of, off_where, scratch, still_frame};
use super::*;
use crate::engine::test_support::{image_stream, make_clip, moving_copy_in, test_asset, timeline_of, video_track, StatusBounded};
use crate::model::{Asset, Clip, Delivery, Easing, Keyframe, PropertyKey, Transition, TransitionKind};

const FPS: f64 = 25.0;
const FRAME: (u32, u32) = (640, 360);
const SECS: f64 = 3.5;

/// The picture: 3:2, busy.
fn photo(dir: &Path) -> Asset {
    let (w, h) = (2400, 1600);
    let path = dir.join("photo.png");
    if !path.exists() {
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("testsrc2=s={w}x{h}:r=1:d=1,noise=alls=40:allf=t+u,format=rgb24"))
            .args(["-frames:v", "1"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success(), "made the picture");
    }
    let mut asset = test_asset(vec![image_stream(w, h)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.name = "photo.png".into();
    asset.duration = 0.04;
    asset
}

fn key(time: f64, scale: f64, pos_x: f64, pos_y: f64) -> Keyframe {
    Keyframe {
        time,
        scale,
        pos_x,
        pos_y,
        rotation: 0.0,
        opacity: 1.0,
        easing: Easing::EaseInOut,
    }
}

fn eased(time: f64, value: f64) -> PropertyKey {
    PropertyKey {
        time,
        value,
        easing: Easing::EaseInOut,
    }
}

struct Case {
    name: &'static str,
    fit: Fit,
    /// Where the clip starts on the timeline.
    start: f64,
    edit: fn(&mut Clip),
    /// A crossfade of this length into a clip right after, under which the move plays on (the graph-only test reads it; the rendered
    /// ones are not given a case that has one).
    transition: Option<f64>,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "zoom-in-pan",
            fit: Fit::Cover,
            start: 0.0,
            transition: None,
            edit: |c| c.keyframes = vec![key(0.0, 1.10, 0.02, 0.0), key(SECS, 1.17, -0.02, 0.0)],
        },
        Case {
            name: "zoom-out-pan",
            fit: Fit::Cover,
            start: 0.0,
            transition: None,
            edit: |c| c.keyframes = vec![key(0.0, 1.25, 0.0, -0.02), key(SECS, 1.05, 0.0, 0.02)],
        },
        Case {
            name: "held-zoom-pan",
            fit: Fit::Cover,
            start: 0.0,
            transition: None,
            edit: |c| c.keyframes = vec![key(0.0, 1.12, -0.025, 0.0), key(SECS, 1.12, 0.025, 0.0)],
        },
        Case {
            name: "crop-in",
            fit: Fit::Cover,
            start: 0.0,
            transition: None,
            edit: |c| {
                c.set_property_keys(Property::CropZoom, vec![eased(0.0, 1.06), eased(SECS, 1.14)]);
                c.set_property_keys(Property::CropX, vec![eased(0.0, -0.4), eased(SECS, 0.4)]);
            },
        },
        Case {
            name: "late-start",
            fit: Fit::Cover,
            start: 2.0,
            transition: None,
            edit: |c| c.keyframes = vec![key(0.0, 1.10, 0.02, 0.0), key(SECS, 1.30, -0.02, 0.01)],
        },
        Case {
            // 3:2 in a 16:9 frame under Contain: covered only from 1.19 on.
            name: "contain-zoomed",
            fit: Fit::Contain,
            start: 0.0,
            transition: None,
            edit: |c| c.keyframes = vec![key(0.0, 1.30, 0.0, 0.0), key(SECS, 1.45, 0.0, 0.0)],
        },
        Case {
            name: "sped-up",
            fit: Fit::Cover,
            start: 0.0,
            transition: None,
            edit: |c| {
                c.keyframes = vec![key(0.0, 1.10, 0.02, 0.0), key(SECS / 2.0, 1.17, -0.02, 0.0)];
                c.speed = 2.0;
            },
        },
        Case {
            name: "reversed",
            fit: Fit::Cover,
            start: 0.0,
            transition: None,
            edit: |c| {
                c.keyframes = vec![key(0.0, 1.25, 0.0, -0.02), key(SECS, 1.05, 0.0, 0.02)];
                c.speed = -1.0;
            },
        },
        Case {
            name: "crossfade-tail",
            fit: Fit::Cover,
            start: 0.0,
            transition: Some(1.0),
            edit: |c| c.keyframes = vec![key(0.0, 1.25, 0.0, -0.02), key(SECS, 1.05, 0.0, 0.02)],
        },
    ]
}

/// The frames of the clip compared: its first, a quarter in, the middle and the last.
fn frames(case: &Case) -> Vec<usize> {
    let n = (SECS * FPS).round() as usize;
    let first = (case.start * FPS).round() as usize;
    [0, n / 4, n / 2, n - 1].into_iter().map(|k| first + k).collect()
}

struct Off {
    label: String,
    worst: u8,
    mean: f64,
    where_: String,
}

fn run(dir: &Path, case: &Case, scale: u32) -> Vec<Off> {
    let photo = photo(dir);
    let mut clip = make_clip(photo.id, 0.0, SECS, case.start);
    (case.edit)(&mut clip);
    let size = (FRAME.0 / scale, FRAME.1 / scale);
    let mut tl = timeline_of(vec![video_track(vec![clip])]);
    tl.format = Some(Delivery::new(FRAME.0, FRAME.1, case.fit));
    let assets = [photo];
    let opts = ExportOptions {
        resolution: Some(FRAME),
        fps: Some(FPS),
        fit: case.fit,
        ..ExportOptions::default()
    };
    // The export at the size the still is drawn at: the delivery's own, or the preview's resolution.
    let (export_tl, export_opts) = if scale == 1 {
        (tl.clone(), opts.clone())
    } else {
        let mut t = tl.clone();
        t.format = Some(Delivery::new(size.0, size.1, case.fit));
        (
            t,
            ExportOptions {
                resolution: Some(size),
                ..opts.clone()
            },
        )
    };
    let mut out = Vec::new();
    for k in frames(case) {
        let t = k as f64 / FPS;
        let tag = format!("{}-{scale}-{k}", case.name);
        let exported = export_frame(&export_tl, &assets, &export_opts, dir, &tag, k, size);
        let still = still_frame(&tl, &assets, &opts, t, size.0);
        let (worst, mean) = distance(&exported, &still);
        if std::env::var_os("KERF_STILL_GRAPHS").is_some() && out.is_empty() {
            #[allow(clippy::print_stderr)]
            {
                eprintln!(
                    "{}\n  export graph: {}\n  still graph: {}",
                    tag,
                    graph_of(&build_export_args(&export_tl, &assets, "unused.mkv", &export_opts).unwrap()),
                    graph_of(&build_still_args(&tl, &assets, &opts, t, size.0, None, &StillOutput::RgbPipe).unwrap())
                );
            }
        }
        out.push(Off {
            label: format!("{} at {size:?}, frame {k}", case.name),
            worst,
            mean,
            where_: off_where(&exported, &still, size, 1).unwrap_or_else(|| "none".into()),
        });
    }
    out
}

#[allow(clippy::print_stderr)]
fn check(tag: &str, names: &[&str], scales: &[u32]) {
    let dir = scratch(tag);
    let verbose = std::env::var_os("KERF_STILL_VERBOSE").is_some();
    let mut failures = Vec::new();
    for case in cases().iter().filter(|c| names.contains(&c.name)) {
        for &scale in scales {
            for off in run(&dir, case, scale) {
                if verbose {
                    eprintln!("{:<44} worst {:>3}, mean {:>6.3}", off.label, off.worst, off.mean);
                }
                if off.worst > 1 || off.mean > 0.1 {
                    failures.push(format!(
                        "{}: the still is {} levels off the export (mean {:.3}): {}",
                        off.label, off.worst, off.mean, off.where_
                    ));
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_still_of_a_ken_burns_move_is_the_exports_frame() {
    check(
        "ken-burns-delivery",
        &[
            "zoom-in-pan",
            "zoom-out-pan",
            "held-zoom-pan",
            "crop-in",
            "late-start",
            "contain-zoomed",
        ],
        &[1],
    );
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_still_of_a_ken_burns_move_at_a_previews_size_is_the_exports_frame_at_that_resolution() {
    check(
        "ken-burns-preview",
        &["zoom-in-pan", "zoom-out-pan", "crop-in", "late-start"],
        &[2],
    );
}

#[test]
fn the_still_makes_the_copy_the_export_makes_at_every_moment_of_the_clip() {
    let mut photo = test_asset(vec![image_stream(2400, 1600)]);
    photo.path = "/nowhere/photo.png".into();
    photo.name = "photo.png".into();
    photo.duration = 0.04;
    for case in cases() {
        for scale in [1, 2] {
            let size = (FRAME.0 / scale, FRAME.1 / scale);
            let mut clip = make_clip(photo.id, 0.0, SECS, case.start);
            (case.edit)(&mut clip);
            // Where the move is on screen: its own length, and the tail it keeps under the clip that replaces it.
            let on_screen = clip.duration() + case.transition.unwrap_or(0.0);
            let mut clips = vec![clip];
            if let Some(duration) = case.transition {
                let mut next = make_clip(photo.id, 0.0, 1.0, clips[0].timeline_end());
                next.transition_in = Some(Transition {
                    kind: TransitionKind::Crossfade,
                    duration,
                });
                clips.push(next);
            }
            let mut tl = timeline_of(vec![video_track(clips)]);
            tl.format = Some(Delivery::new(size.0, size.1, case.fit));
            let opts = ExportOptions {
                resolution: Some(size),
                fps: Some(FPS),
                fit: case.fit,
                ..ExportOptions::default()
            };
            let assets = std::slice::from_ref(&photo);
            let export = moving_copy_in(&graph_of(&build_export_args(&tl, assets, "unused.mkv", &opts).unwrap()));
            let mut delivery = tl;
            delivery.format = Some(Delivery::new(FRAME.0, FRAME.1, case.fit));
            let delivery_opts = ExportOptions {
                resolution: Some(FRAME),
                ..opts
            };
            let moments = [0.0, on_screen / 4.0, on_screen / 2.0, on_screen - 1.0 / FPS].map(|t| t + case.start);
            for t in moments {
                let args = build_still_args(&delivery, assets, &delivery_opts, t, size.0, None, &StillOutput::RgbPipe).unwrap();
                assert_eq!(moving_copy_in(&graph_of(&args)), export, "{} at {size:?}, {t}s", case.name);
            }
        }
    }
}

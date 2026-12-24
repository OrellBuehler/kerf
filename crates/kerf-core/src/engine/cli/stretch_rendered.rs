//! A clip's stretch — its width and height scaled apart — pinned against rendered pixels (`#[ignore]`d:
//! they drive the real `ffmpeg`).
//!
//! A white picture over the black canvas: the box it is drawn in is measured on the export's frames
//! and on the scrubbed still of the same moments, against the size the transform says (the fit times
//! the zoom times each axis's stretch). A stretch that holds still (a `scale` after the fit, after a
//! zoom in taken in the fit's own resample, and squashing a `Cover` picture that hangs over the frame),
//! one that moves (its frame of its own and the `perspective`), the same under a quarter turn (the
//! stretch is the picture's own, ahead of the turn) and a moving zoom on top of a held stretch.
//!
//! A picture of four coloured quadrants then shows the stretch is the picture's own axes, turned the
//! way the rotation goes and never mirrored (each quadrant's centroid where the transform puts it,
//! held and moving, a quarter turn and 30 degrees), and that a moving stretch's frame, bounded by what
//! the canvas shows, draws what the unbounded frame would.
//!
//! The layer geometry places a stretched picture where these draw it ([`crate::layer_geometry`]): the box it works out,
//! and a mask's box on the stretched picture, against the export's frames and the scrubbed still's, in every fit and
//! order, held and moving.
//!
//! `cargo test -p kerf-core --no-default-features -- --ignored stretch_rendered`
//! (`KERF_FFMPEG` / `KERF_FFPROBE` pick the build).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::*;
use crate::engine::test_support::{image_stream, make_clip, single, test_asset, video_stream, StatusBounded};
use crate::model::{Delivery, PropertyKey};

const FPS: f64 = 10.0;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kerf-stretch-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A lossless 2 s white 320x180 picture.
fn white(dir: &Path) -> Asset {
    let path = dir.join("white.mp4");
    if !path.exists() {
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=white:s=320x180:r=10:d=2")
            .args(["-c:v", "libx264", "-crf", "0", "-g", "1", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success());
    }
    let mut asset = test_asset(vec![video_stream(320, 180, FPS)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.duration = 2.0;
    asset
}

/// The same picture as a still image (a PNG, decoded once and held by `loop`).
fn white_still(dir: &Path) -> Asset {
    let path = dir.join("white.png");
    if !path.exists() {
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=white:s=320x180:r=1:d=1")
            .args(["-frames:v", "1"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success());
    }
    let mut asset = test_asset(vec![image_stream(320, 180)]);
    asset.path = path.to_string_lossy().into_owned();
    asset
}

fn options(frame: (u32, u32), fit: Fit) -> ExportOptions {
    ExportOptions {
        resolution: Some(frame),
        fps: Some(FPS),
        fit,
        ..ExportOptions::default()
    }
}

/// The export of `tl` as raw rgb24 frames of `frame`'s size.
fn export_frames(tl: &Timeline, assets: &[Asset], opts: &ExportOptions, dir: &Path, tag: &str) -> Vec<Vec<u8>> {
    export_frames_with(tl, assets, opts, dir, tag, str::to_string)
}

/// [`export_frames`] with the graph passed through `edit` first.
fn export_frames_with(
    tl: &Timeline,
    assets: &[Asset],
    opts: &ExportOptions,
    dir: &Path,
    tag: &str,
    edit: impl Fn(&str) -> String,
) -> Vec<Vec<u8>> {
    let (w, h) = opts.resolution.unwrap();
    let out = dir.join(format!("{tag}.rgb"));
    let mut args = build_export_args(tl, assets, "unused.mkv", opts).unwrap();
    let graph = args.iter().position(|a| a == "-filter_complex").unwrap() + 1;
    args[graph] = edit(&args[graph]);
    args.truncate(graph + 1);
    args.extend(
        [
            "-map",
            "[outv]",
            fps_mode_flag(),
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-y",
        ]
        .map(String::from),
    );
    args.push(out.to_string_lossy().into_owned());
    let _script = externalize_filter_complex(&mut args, tag).unwrap();
    let run = command(&ffmpeg_bin()).args(&args).stdin(Stdio::null()).output().unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        args.join(" "),
        String::from_utf8_lossy(&run.stderr)
    );
    let raw = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    raw.chunks((w * h * 3) as usize).map(<[u8]>::to_vec).collect()
}

/// The scrubbed still of `tl` at `t`, at the delivery's size.
fn still_frame(tl: &Timeline, assets: &[Asset], opts: &ExportOptions, t: f64) -> Vec<u8> {
    let (w, h) = opts.resolution.unwrap();
    let args = build_still_args(tl, assets, opts, t, w, None, &StillOutput::RgbPipe).unwrap();
    let run = command(&ffmpeg_bin()).args(&args).stdin(Stdio::null()).output().unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        args.join(" "),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stdout.len(), (w * h * 3) as usize, "a still is one frame");
    run.stdout
}

/// The box the white picture is drawn in: `(x0, y0, x1, y1)`, edges (`x1`, `y1` exclusive), of the
/// pixels brighter than mid-grey.
fn drawn(frame: &[u8], (w, h): (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let lit = |x: u32, y: u32| {
        let i = ((y * w + x) * 3) as usize;
        frame[i..i + 3].iter().map(|v| u32::from(*v)).sum::<u32>() > 3 * 128
    };
    let (mut x0, mut y0, mut x1, mut y1, mut any) = (u32::MAX, u32::MAX, 0, 0, false);
    for y in 0..h {
        for x in 0..w {
            if lit(x, y) {
                any = true;
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    any.then_some((x0, y0, x1, y1))
}

/// How alike two frames are (PSNR over every sample, dB; 99 for identical ones).
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mse = a
        .iter()
        .zip(b)
        .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
        .sum::<f64>()
        / a.len() as f64;
    if mse == 0.0 {
        99.0
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    }
}

/// A box of `size` centred in `frame`, as edges.
fn centred((w, h): (f64, f64), frame: (u32, u32)) -> (f64, f64, f64, f64) {
    let (cx, cy) = (f64::from(frame.0) / 2.0, f64::from(frame.1) / 2.0);
    (cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0)
}

/// The largest disagreement between a measured box's edges and the expected ones (clipped to the frame).
fn off_by(got: (u32, u32, u32, u32), want: (f64, f64, f64, f64), frame: (u32, u32)) -> f64 {
    let (fw, fh) = (f64::from(frame.0), f64::from(frame.1));
    let want = [want.0.max(0.0), want.1.max(0.0), want.2.min(fw), want.3.min(fh)];
    let got = [got.0, got.1, got.2, got.3].map(f64::from);
    got.iter().zip(want).fold(0.0, |m: f64, (g, w)| m.max((g - w).abs()))
}

fn one_clip(asset: &Asset, frame: (u32, u32), fit: Fit, edit: &dyn Fn(&mut Clip)) -> Timeline {
    let mut c = make_clip(asset.id, 0.0, 2.0, 0.0);
    edit(&mut c);
    let mut tl = single(vec![c]);
    tl.format = Some(Delivery::new(frame.0, frame.1, fit));
    tl
}

/// Each case: its name, the frame, the fit, the clip's edit, and the size its picture is drawn at
/// (`width, height`) at clip-local time `t`.
type Case = (
    &'static str,
    (u32, u32),
    Fit,
    Box<dyn Fn(&mut Clip)>,
    Box<dyn Fn(f64) -> (f64, f64)>,
);

fn cases() -> Vec<Case> {
    let key = |t: f64, v: f64| PropertyKey::new(t, v);
    vec![
        (
            // The fit is the frame (16:9 in 16:9), zoomed out to half, the width 1.5 and the height 0.8 of that.
            "static",
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.5;
                c.transform.scale_x = 1.5;
                c.transform.scale_y = 0.8;
            }),
            Box::new(|_| (240.0, 72.0)),
        ),
        (
            // A zoom in under Contain is the fit's own resample; the stretch follows it.
            "folded",
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 1.25;
                c.transform.scale_x = 0.4;
                c.transform.scale_y = 0.5;
            }),
            Box::new(|_| (160.0, 112.5)),
        ),
        (
            // A 16:9 picture covering a 9:16 frame hangs 569 px wide over it: squashed to a quarter it is 142
            // px of the picture, where cropping to the frame first would have left 45 (and black bars).
            "cover-squash",
            (180, 320),
            Fit::Cover,
            Box::new(|c: &mut Clip| c.transform.scale_x = 0.25),
            Box::new(|_| (568.9 * 0.25, 320.0)),
        ),
        (
            // Keyed and held: the keys' value, a keyed zoom held beside it.
            "keyed-held",
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::Scale, vec![key(0.0, 0.6), key(2.0, 0.6)]);
                c.set_property_keys(Property::ScaleY, vec![key(0.0, 0.5), key(2.0, 0.5)]);
            }),
            Box::new(|_| (192.0, 54.0)),
        ),
        (
            // The width moves from 0.5 to 1.5 of a half-size picture over the clip.
            "moving",
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.scale = 0.5;
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.5), key(2.0, 1.5)]);
            }),
            Box::new(|t| (160.0 * (0.5 + 0.5 * t), 90.0)),
        ),
        (
            // The same, turned a quarter: the picture's own width is stretched, which on the frame is its height.
            "moving-turned",
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.scale = 0.5;
                c.transform.rotation = 90.0;
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.5), key(2.0, 1.5)]);
            }),
            Box::new(|t| (90.0, 160.0 * (0.5 + 0.5 * t))),
        ),
        (
            // A zoom that moves (the placement, last) over a stretch that holds still (with the fit).
            "moving-zoom-held-stretch",
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.scale_y = 0.5;
                c.set_property_keys(Property::Scale, vec![key(0.0, 0.4), key(2.0, 0.8)]);
            }),
            Box::new(|t| {
                let z = 0.4 + 0.2 * t;
                (320.0 * z, 180.0 * z * 0.5)
            }),
        ),
    ]
}

/// Every case's picture, on every output frame of the export and on the scrubbed still of a few of
/// them, is drawn at the size the transform says, centred, to two pixels (whole-pixel sizes, the
/// overlay's even offsets in 4:2:0, the bilinear edge); the still is the export's frame to a pixel.
#[test]
#[ignore = "needs the ffmpeg binary"]
#[allow(clippy::print_stderr)]
fn a_stretched_picture_is_drawn_at_its_width_and_height_in_the_export_and_the_still() {
    let dir = scratch("box");
    let asset = white(&dir);
    let assets = vec![asset.clone()];
    for (name, frame, fit, edit, size) in cases() {
        let tl = one_clip(&asset, frame, fit, &*edit);
        let opts = options(frame, fit);
        let frames = export_frames(&tl, &assets, &opts, &dir, name);
        assert_eq!(frames.len(), 20, "{name}: two seconds at 10 fps");
        let mut worst = 0.0_f64;
        for (k, f) in frames.iter().enumerate() {
            let t = k as f64 / FPS;
            let got = drawn(f, frame).unwrap_or_else(|| panic!("{name}: frame {k} is black"));
            let want = centred(size(t), frame);
            let off = off_by(got, want, frame);
            worst = worst.max(off);
            assert!(off <= 2.0, "{name}: frame {k} drew {got:?}, want {want:?} ({off} px off)");
        }
        let (mut apart, mut alike) = (0.0_f64, 99.0_f64);
        for k in [0, 7, 13, 19] {
            let t = k as f64 / FPS;
            let still = still_frame(&tl, &assets, &opts, t);
            let (s, e) = (drawn(&still, frame).unwrap(), drawn(&frames[k], frame).unwrap());
            let off = off_by(s, (f64::from(e.0), f64::from(e.1), f64::from(e.2), f64::from(e.3)), frame);
            apart = apart.max(off);
            alike = alike.min(psnr(&still, &frames[k]));
            assert!(off <= 1.0, "{name}: the still at frame {k} drew {s:?}, the export {e:?}");
        }
        assert!(alike > 35.0, "{name}: the still is not the export's frame ({alike:.1} dB)");
        eprintln!(
            "{name}: every frame within {worst} px of the transform's box; the stills within {apart} px of the export, {alike:.1} dB"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The width of a moving stretch is the curve's at every output frame, not a few frames late or a
/// frame size pinned at the first: measured frame by frame, it grows by the 8 px a frame the keys say.
#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_moving_stretch_grows_on_every_frame_as_its_keys_say() {
    let dir = scratch("grows");
    let asset = white(&dir);
    let assets = vec![asset.clone()];
    let (name, frame, fit, edit, _) = cases().into_iter().find(|c| c.0 == "moving").unwrap();
    let tl = one_clip(&asset, frame, fit, &*edit);
    let frames = export_frames(&tl, &assets, &options(frame, fit), &dir, name);
    let widths: Vec<u32> = frames.iter().map(|f| drawn(f, frame).map_or(0, |b| b.2 - b.0)).collect();
    for (k, pair) in widths.windows(2).enumerate() {
        let step = i64::from(pair[1]) - i64::from(pair[0]);
        assert!((6..=10).contains(&step), "frame {k} to {}: {widths:?}", k + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A still image whose stretch moves is not the moving-still route's (`StillStatic::of_clip`): the general chain draws it,
/// its one picture held by `loop`, on the frame of its own the footage gets, and the scrubbed still is the export's frame.
#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_still_image_whose_stretch_moves_is_drawn_by_the_general_chain() {
    let dir = scratch("image");
    let asset = white_still(&dir);
    let assets = vec![asset.clone()];
    let (name, frame, fit, edit, size) = cases().into_iter().find(|c| c.0 == "moving").unwrap();
    let mut tl = one_clip(&asset, frame, fit, &*edit);
    // (A moving zoom too: the route would have taken it without the stretch.)
    tl.tracks[0].clips[0].set_property_keys(
        Property::Scale,
        vec![PropertyKey::new(0.0, 0.5), PropertyKey::new(2.0, 0.5001)],
    );
    assert!(still_motion_for(
        &tl.tracks[0].clips[0],
        &assets,
        &export_format(&tl, &assets, &options(frame, fit)),
        &ClipFx::default()
    )
    .is_none());
    let opts = options(frame, fit);
    let frames = export_frames(&tl, &assets, &opts, &dir, name);
    assert_eq!(frames.len(), 20);
    for (k, f) in frames.iter().enumerate() {
        let want = centred(size(k as f64 / FPS), frame);
        let got = drawn(f, frame).unwrap();
        assert!(off_by(got, want, frame) <= 2.0, "frame {k}: {got:?} vs {want:?}");
    }
    for k in [3, 16] {
        let still = still_frame(&tl, &assets, &opts, k as f64 / FPS);
        assert!(psnr(&still, &frames[k]) > 35.0, "frame {k}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lossless 2 s 320x180 picture of four quadrants: red top left, green top right, blue bottom left, yellow
/// bottom right.
fn quadrants(dir: &Path) -> Asset {
    let path = dir.join("quadrants.mp4");
    if !path.exists() {
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(
                "color=c=red:s=320x180:r=10:d=2,\
                 drawbox=x=160:y=0:w=160:h=90:color=lime:t=fill,\
                 drawbox=x=0:y=90:w=160:h=90:color=blue:t=fill,\
                 drawbox=x=160:y=90:w=160:h=90:color=yellow:t=fill",
            )
            .args(["-c:v", "libx264", "-crf", "0", "-g", "1", "-pix_fmt", "yuv444p"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success());
    }
    let mut asset = test_asset(vec![video_stream(320, 180, FPS)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.duration = 2.0;
    asset
}

/// The quadrants' colours, as `(name, the picture's quadrant: -1 / 1 for left / right and top / bottom, test)`.
type Quadrant = (&'static str, (f64, f64), fn([i32; 3]) -> bool);

const QUADRANTS: [Quadrant; 4] = [
    ("red", (-1.0, -1.0), |p| p[0] > 150 && p[1] < 90 && p[2] < 90),
    ("green", (1.0, -1.0), |p| p[1] > 150 && p[0] < 90 && p[2] < 90),
    ("blue", (-1.0, 1.0), |p| p[2] > 150 && p[0] < 90 && p[1] < 90),
    ("yellow", (1.0, 1.0), |p| p[0] > 150 && p[1] > 150 && p[2] < 90),
];

/// The centroid of the pixels `hit` says yes to, in a frame of `size` (pixel centres).
fn centroid(frame: &[u8], (w, h): (u32, u32), hit: fn([i32; 3]) -> bool) -> Option<(f64, f64)> {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 3) as usize;
            if hit([i32::from(frame[i]), i32::from(frame[i + 1]), i32::from(frame[i + 2])]) {
                sx += f64::from(x) + 0.5;
                sy += f64::from(y) + 0.5;
                n += 1.0;
            }
        }
    }
    (n > 0.0).then_some((sx / n, sy / n))
}

/// The stretch is the picture's own: each quadrant's centroid is where the transform puts it — the picture's
/// quadrant centre `(±w/4, ±h/4)` stretched by `(scale * scale_x, scale * scale_y)`, turned clockwise by the
/// rotation, about the canvas' centre — on the export's frames and the scrubbed still's, a stretch that holds
/// still and one that moves, under a quarter turn and 30 degrees. A mirrored picture or a turn the wrong way
/// round puts every quadrant on the far side.
#[test]
#[ignore = "needs the ffmpeg binary"]
#[allow(clippy::print_stderr)]
fn a_stretch_is_the_pictures_own_turned_the_way_the_rotation_goes_and_never_mirrored() {
    let dir = scratch("quadrants");
    let asset = quadrants(&dir);
    let assets = vec![asset.clone()];
    let frame = (320, 180);
    let key = |t: f64, v: f64| PropertyKey::new(t, v);
    for degrees in [90.0, 30.0] {
        for moving in [false, true] {
            let name = format!("{}-{degrees}", if moving { "moving" } else { "held" });
            let tl = one_clip(&asset, frame, Fit::Contain, &|c: &mut Clip| {
                c.transform.scale = 0.3;
                c.transform.rotation = degrees;
                c.transform.scale_y = 0.8;
                if moving {
                    c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.6), key(2.0, 1.6)]);
                } else {
                    c.transform.scale_x = 1.6;
                }
            });
            let clip = tl.tracks[0].clips[0].clone();
            let opts = options(frame, Fit::Contain);
            let frames = export_frames(&tl, &assets, &opts, &dir, &name);
            let mut worst = 0.0_f64;
            for k in [0, 10, 19] {
                let t = k as f64 / FPS;
                let tf = clip.transform_at(t);
                let (sx, sy) = tf.stretch();
                let (a_sin, a_cos) = degrees.to_radians().sin_cos();
                let still = still_frame(&tl, &assets, &opts, t);
                for (colour, (qx, qy), hit) in QUADRANTS {
                    let (x, y) = (qx * 80.0 * tf.scale * sx, qy * 45.0 * tf.scale * sy);
                    let want = (160.0 + x * a_cos - y * a_sin, 90.0 + x * a_sin + y * a_cos);
                    for (what, f) in [("export", &frames[k]), ("still", &still)] {
                        let got = centroid(f, frame, hit).unwrap_or_else(|| panic!("{name} {what} frame {k}: no {colour}"));
                        let off = (got.0 - want.0).hypot(got.1 - want.1);
                        worst = worst.max(off);
                        // (Whole-pixel sizes and the overlay's even offsets: two pixels at most. The nearest wrong
                        // answer, a mirror or a turn the other way, is 21 px off in the smallest of these poses.)
                        assert!(off < 3.0, "{name} {what} frame {k}: {colour} at {got:?}, want {want:?}");
                    }
                }
                assert!(
                    psnr(&still, &frames[k]) > 35.0,
                    "{name}: the still is not the export's frame {k}"
                );
            }
            eprintln!("{name}: every quadrant within {worst:.2} px of where the transform puts it");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `graph` with every moving stretch's frame unbounded: `min(iw*most,cap)` read as `iw*most`, the frame the
/// whole magnification gives.
fn unbounded(graph: &str) -> String {
    let mut out = graph.to_string();
    for dim in ["iw", "ih"] {
        let open = format!("min({dim}*");
        while let Some(at) = out.find(&open) {
            let comma = at + out[at..].find(',').unwrap();
            let close = comma + out[comma..].find(')').unwrap();
            out = format!("{}({}){}", &out[..at], &out[at + 4..comma], &out[close + 1..]);
        }
    }
    out
}

/// The frame a moving stretch is drawn on is cut to what the canvas can show, and that changes nothing drawn: a
/// stretch to ten times the width draws the same frames as the same graph with the frame unbounded — exactly
/// without a turn, and under a keyed one to the half pixel the turned box's size moves its centre by (the
/// bounded Cover picture's own tolerance).
#[test]
#[ignore = "needs the ffmpeg binary"]
#[allow(clippy::print_stderr)]
fn the_bounded_frame_draws_what_the_whole_frame_would() {
    let dir = scratch("bounded");
    let asset = quadrants(&dir);
    let assets = vec![asset.clone()];
    let frame = (320, 180);
    let key = |t: f64, v: f64| PropertyKey::new(t, v);
    for turned in [false, true] {
        let name = if turned { "turned" } else { "upright" };
        let tl = one_clip(&asset, frame, Fit::Contain, &|c: &mut Clip| {
            c.set_property_keys(Property::ScaleX, vec![key(0.0, 1.0), key(2.0, 10.0)]);
            c.transform.pos_x = 0.1;
            if turned {
                c.set_property_keys(Property::Rotation, vec![key(0.0, 0.0), key(2.0, 40.0)]);
            }
        });
        let opts = options(frame, Fit::Contain);
        let bounded = export_frames(&tl, &assets, &opts, &dir, name);
        let whole = export_frames_with(&tl, &assets, &opts, &dir, &format!("{name}-whole"), |g| {
            let u = unbounded(g);
            assert_ne!(&u, g, "{name}: the graph has a bounded frame");
            u
        });
        let alike = bounded.iter().zip(&whole).map(|(a, b)| psnr(a, b)).fold(99.0_f64, f64::min);
        eprintln!("{name}: bounded against whole, worst frame {alike:.1} dB");
        if turned {
            assert!(alike > 40.0, "{name}: {alike}");
        } else {
            assert_eq!(bounded, whole, "{name}: the bound changed a pixel");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lossless 2 s white picture of `w`x`h` with its top left quarter yellow: bright all over (the box), and which way
/// round it is drawn shows (a mirror or a turn the wrong way puts the yellow elsewhere).
fn marked_of(dir: &Path, w: u32, h: u32) -> Asset {
    let path = dir.join(format!("marked-{w}x{h}.mp4"));
    if !path.exists() {
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!(
                "color=c=white:s={w}x{h}:r=10:d=2,drawbox=x=0:y=0:w={}:h={}:color=yellow:t=fill",
                w / 2,
                h / 2
            ))
            .args(["-c:v", "libx264", "-crf", "0", "-g", "1", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success());
    }
    let mut asset = test_asset(vec![video_stream(w, h, FPS)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.duration = 2.0;
    asset
}

/// The geometry of `clip` at clip-local `t` on a `frame`, as the still places it (`export: false`: a keyed clip's numbers
/// sampled, never padded, `Keyed::SAMPLED` with a keyed opacity kept keyed, its `geq` alpha, as `RenderPlan::placement` gives
/// it) or the export (`true`: the clip's keys make it a keyframed layer): its order, and the frame of a stretch that moves.
fn geometry_at(
    clip: &Clip,
    src: (u32, u32),
    frame: (u32, u32),
    fit: Fit,
    t: f64,
    export: bool,
) -> crate::layer_geometry::LayerGeometry {
    use crate::layer_geometry::{Keyed, LayerGeometry, Placement};
    let tf = clip.transform_at(t);
    let order = clip.fit_order(fit, crate::layer_geometry::cover_overflows(Some(src), frame, &tf));
    let placement = Placement {
        keyframed: clip.is_animated().then(|| {
            if export {
                Keyed {
                    scale: clip.is_driven(Property::Scale),
                    rotation: clip.is_driven(Property::Rotation),
                    rotates: clip.rotation_turns(),
                    opacity: clip.is_keyed(Property::Opacity),
                }
            } else {
                Keyed {
                    opacity: clip.is_keyed(Property::Opacity),
                    ..Keyed::SAMPLED
                }
            }
        }),
        order,
        stretch: clip.stretch_moves().then(|| crate::stretch_frame(clip, frame)),
        ..Placement::STILL
    };
    LayerGeometry::resolve_with(src, frame, fit, &tf, crate::model::Subsampling::YUV420, placement).expect("geometry")
}

/// The edges of the axis-aligned bounds of a box turned about its centre.
fn bounds(b: crate::layer_geometry::PictureBox) -> (f64, f64, f64, f64) {
    let (s, c) = (b.angle.sin().abs(), b.angle.cos().abs());
    let (hx, hy) = ((b.w * c + b.h * s) / 2.0, (b.w * s + b.h * c) / 2.0);
    (b.cx - hx, b.cy - hy, b.cx + hx, b.cy + hy)
}

/// A mask's own box inside its frame (`x`, `y`, `width`, `height` fractions of it), turned with it.
fn mask_in(frame: crate::layer_geometry::PictureBox, m: &crate::model::Mask) -> crate::layer_geometry::PictureBox {
    let (lx, ly) = ((m.x - 0.5) * frame.w, (m.y - 0.5) * frame.h);
    let (s, c) = frame.angle.sin_cos();
    crate::layer_geometry::PictureBox {
        cx: frame.cx + lx * c - ly * s,
        cy: frame.cy + lx * s + ly * c,
        w: m.width * frame.w,
        h: m.height * frame.h,
        angle: frame.angle,
    }
}

/// How far the pixels of a frame disagree with a turned box, per side of the box in the picture's own axes (left, top,
/// right, bottom): a bright pixel whose centre is outside it (`over`, overdraw) and a dark one whose centre is inside it
/// (`under`), each the distance to the box's edge that side. Measured per pixel, so a box turned the wrong way, or a
/// size, a position or an angle off, shows where a bounding box would not.
#[derive(Debug, Default, Clone, Copy)]
struct Sides {
    over: [f64; 4],
    under: [f64; 4],
    /// Whether some of that side of the box is on the frame: a side off it is measured by nothing.
    seen: [bool; 4],
}

impl Sides {
    /// The worst disagreement of the sides seen, or `None` when no side was.
    fn worst(&self) -> Option<f64> {
        (0..4)
            .filter(|i| self.seen[*i])
            .map(|i| self.over[i].max(self.under[i]))
            .reduce(f64::max)
    }

    fn join(&mut self, o: &Sides) {
        for i in 0..4 {
            self.over[i] = self.over[i].max(o.over[i]);
            self.under[i] = self.under[i].max(o.under[i]);
            self.seen[i] |= o.seen[i];
        }
    }

    /// Per side, left / top / right / bottom: over and under, or `skipped` for a side never on the frame.
    fn text(&self) -> String {
        let side = |i: usize| {
            if self.seen[i] {
                format!("{:.2}/{:.2}", self.over[i], self.under[i])
            } else {
                "skipped".to_string()
            }
        };
        format!("L {} T {} R {} B {}", side(0), side(1), side(2), side(3))
    }
}

fn sides_of(frame: &[u8], (w, h): (u32, u32), b: crate::layer_geometry::PictureBox) -> Sides {
    let (sin, cos) = b.angle.sin_cos();
    let mut out = Sides::default();
    // Which sides run across the frame: sampled along each, from corner to corner.
    let on = |lx: f64, ly: f64| {
        let (x, y) = (b.cx + lx * cos - ly * sin, b.cy + lx * sin + ly * cos);
        (0.0..f64::from(w)).contains(&x) && (0.0..f64::from(h)).contains(&y)
    };
    for k in 0..=64 {
        let u = f64::from(k) / 64.0 - 0.5;
        out.seen[0] |= on(-b.w / 2.0, u * b.h);
        out.seen[1] |= on(u * b.w, -b.h / 2.0);
        out.seen[2] |= on(b.w / 2.0, u * b.h);
        out.seen[3] |= on(u * b.w, b.h / 2.0);
    }
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 3) as usize;
            let lit = frame[i..i + 3].iter().map(|v| u32::from(*v)).sum::<u32>() > 3 * 128;
            let (dx, dy) = (f64::from(x) + 0.5 - b.cx, f64::from(y) + 0.5 - b.cy);
            // Into the box's own axes: turned back by its angle (clockwise on the screen).
            let (lx, ly) = (dx * cos + dy * sin, -dx * sin + dy * cos);
            let d = [-b.w / 2.0 - lx, -b.h / 2.0 - ly, lx - b.w / 2.0, ly - b.h / 2.0];
            let (side, far) = d
                .iter()
                .enumerate()
                .fold((0, f64::MIN), |m, (k, v)| if *v > m.1 { (k, *v) } else { m });
            if lit && far > 0.0 {
                out.over[side] = out.over[side].max(far);
            } else if !lit && far < 0.0 {
                out.under[side] = out.under[side].max(-far);
            }
        }
    }
    out
}

/// The centroid of the yellow pixels (pixel centres), if any.
fn yellow_at(frame: &[u8], (w, h): (u32, u32)) -> Option<(f64, f64)> {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 3) as usize;
            if frame[i] > 150 && frame[i + 1] > 150 && frame[i + 2] < 100 {
                sx += f64::from(x) + 0.5;
                sy += f64::from(y) + 0.5;
                n += 1.0;
            }
        }
    }
    (n > 0.0).then_some((sx / n, sy / n))
}

/// A stretched picture is drawn in the box the layer geometry works out for it: held (the zoom's `scale`, its own stage
/// after a fit that takes the zoom, a Cover picture squashed whole, cut to the frame first, a crop, a turn, a keyed
/// zoom) and moving (its frame, the zoom in it, turned, off the canvas, Cover, an odd picture), and a picture with no
/// stretch in the orders that take the zoom in the fit, on every frame of the export and on the scrubbed still of a few.
/// A white picture with a yellow top left quarter, on black: every pixel is held to the geometry's turned box, a bright
/// one outside it and a dark one inside it no further than 1 px from its edge (`Sides`), and under a turn that is not a
/// quarter `rotate`'s own overdraw on top, outside only: 0.5 px on the picture's left and top, 1.5 on its right and
/// bottom. The yellow's centroid lands where the box puts the picture's top left quarter (to 2 px: the nearest wrong
/// way round is a quarter of the picture off), for a picture wholly on the frame. A side off the frame and a centroid not
/// taken print `skipped`, and a case where neither check ran fails: every case measures what it claims. A mask cut on a stretched picture shows where the geometry's mask box
/// (`mask_box`) puts it, held (cut after the stretch) and moving (cut before it, stretched with the picture).
#[test]
#[ignore = "needs the ffmpeg binary"]
#[allow(clippy::print_stderr)]
fn the_layer_geometry_puts_a_stretched_picture_where_the_export_and_the_still_draw_it() {
    use crate::model::{Mask, MaskShape};
    let dir = scratch("geometry");
    let key = |t: f64, v: f64| PropertyKey::new(t, v);
    type Edit = Box<dyn Fn(&mut Clip)>;
    // A name, the source's size, the frame, the fit, the clip's edit, and a mask cut on it (the box is then the mask's).
    type GeometryCase = (&'static str, (u32, u32), (u32, u32), Fit, Edit, Option<Mask>);
    let mask = |x: f64, y: f64, w: f64, h: f64| Mask {
        shape: MaskShape::Rect,
        x,
        y,
        width: w,
        height: h,
        feather: 0.0,
        inverted: false,
    };
    let cases: Vec<GeometryCase> = vec![
        (
            "held",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.5;
                c.transform.scale_x = 1.5;
                c.transform.scale_y = 0.8;
                c.transform.pos_x = 0.1;
                c.transform.pos_y = -0.05;
            }),
            None,
        ),
        (
            "held-folded",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 1.25;
                c.transform.scale_x = 0.4;
                c.transform.scale_y = 0.5;
            }),
            None,
        ),
        (
            "held-folded-blur",
            (320, 180),
            (180, 320),
            Fit::Blur,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 1.3;
                c.transform.scale_x = 0.7;
                c.transform.pos_y = 0.1;
            }),
            None,
        ),
        (
            "held-cover-squash",
            (320, 180),
            (180, 320),
            Fit::Cover,
            Box::new(|c: &mut Clip| c.transform.scale_x = 0.25),
            None,
        ),
        (
            "held-cover-zoomed",
            (320, 180),
            (180, 320),
            Fit::Cover,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 1.2;
                c.transform.scale_x = 0.3;
                c.transform.scale_y = 0.7;
                c.transform.pos_x = 0.2;
            }),
            None,
        ),
        (
            "held-cover-same-shape",
            (320, 180),
            (320, 180),
            Fit::Cover,
            Box::new(|c: &mut Clip| c.transform.scale_x = 0.5),
            None,
        ),
        (
            "held-crop-turned",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.4;
                c.transform.scale_x = 1.4;
                c.transform.crop_left = 0.1;
                c.transform.crop_bottom = 0.15;
                c.transform.rotation = 20.0;
            }),
            None,
        ),
        (
            "held-keyed-zoom",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::Scale, vec![key(0.0, 0.6), key(2.0, 0.6)]);
                c.set_property_keys(Property::ScaleY, vec![key(0.0, 0.5), key(2.0, 0.5)]);
                c.transform.pos_x = -0.1;
            }),
            None,
        ),
        (
            "moving",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.scale = 0.5;
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.5), key(2.0, 1.5)]);
            }),
            None,
        ),
        (
            "moving-turned",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.scale = 0.4;
                c.transform.rotation = 30.0;
                c.transform.pos_x = 0.12;
                c.set_property_keys(Property::ScaleY, vec![key(0.0, 0.5), key(2.0, 1.8)]);
            }),
            None,
        ),
        (
            "moving-past-the-canvas",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.pos_x = 0.0123;
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.2), key(2.0, 4.0)]);
            }),
            None,
        ),
        (
            "moving-cover",
            (320, 180),
            (180, 320),
            Fit::Cover,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.3), key(2.0, 0.9)]);
            }),
            None,
        ),
        (
            "moving-odd",
            (320, 180),
            (180, 320),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::ScaleY, vec![key(0.0, 0.6), key(2.0, 2.2)]);
                c.transform.scale_x = 0.9;
                c.color.brightness = 0.05;
            }),
            None,
        ),
        (
            "moving-odd-copied",
            (320, 180),
            (180, 320),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::ScaleY, vec![key(0.0, 0.6), key(2.0, 2.2)]);
                c.transform.scale_x = 0.9;
            }),
            None,
        ),
        (
            "moving-odd-width",
            (180, 320),
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.7), key(2.0, 2.6)]);
                c.transform.pos_y = 0.05;
            }),
            None,
        ),
        (
            "held-turned-back",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.35;
                c.transform.scale_x = 1.4;
                c.transform.scale_y = 0.8;
                c.transform.rotation = -35.0;
                c.transform.pos_x = 0.05;
                c.transform.pos_y = 0.08;
            }),
            None,
        ),
        // No stretch, in the orders that take the zoom in the fit (the geometry places any picture in the order it is told).
        (
            "plain-folded",
            (180, 320),
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 1.4;
                c.transform.pos_x = 0.1;
            }),
            None,
        ),
        (
            "plain-uncropped",
            (320, 180),
            (180, 320),
            Fit::Cover,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.3;
                c.transform.pos_y = 0.1;
            }),
            None,
        ),
        (
            "plain-uncropped-turned",
            (320, 180),
            (180, 320),
            Fit::Cover,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.25;
                c.transform.rotation = 25.0;
            }),
            None,
        ),
        (
            "mask-held",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(|c: &mut Clip| {
                c.transform.scale = 0.7;
                c.transform.scale_x = 1.3;
                c.transform.scale_y = 0.6;
                c.transform.pos_x = -0.05;
            }),
            Some(mask(0.35, 0.6, 0.4, 0.5)),
        ),
        (
            "mask-moving",
            (320, 180),
            (320, 180),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.transform.scale = 0.6;
                c.set_property_keys(Property::ScaleX, vec![key(0.0, 0.5), key(2.0, 1.6)]);
            }),
            Some(mask(0.35, 0.6, 0.4, 0.5)),
        ),
        (
            "mask-moving-odd",
            (320, 180),
            (180, 320),
            Fit::Contain,
            Box::new(move |c: &mut Clip| {
                c.set_property_keys(Property::ScaleY, vec![key(0.0, 0.8), key(2.0, 1.9)]);
            }),
            Some(mask(0.5, 0.75, 0.6, 0.3)),
        ),
    ];
    let mut report = Vec::new();
    for (name, src, frame, fit, edit, cut) in &cases {
        let asset = marked_of(&dir, src.0, src.1);
        let assets = vec![asset.clone()];
        let tl = one_clip(&asset, *frame, *fit, &|c: &mut Clip| {
            edit(c);
            c.mask = *cut;
        });
        let clip = tl.tracks[0].clips[0].clone();
        let opts = options(*frame, *fit);
        let frames = export_frames(&tl, &assets, &opts, &dir, name);
        assert_eq!(frames.len(), 20, "{name}");
        let want_at = |t: f64, export: bool| {
            let g = geometry_at(&clip, *src, *frame, *fit, t, export);
            match (cut, g.stretch) {
                (Some(m), _) => mask_in(g.mask_box(), m),
                // A plain chain hands the frame's `pad` a picture it copies, odd last row and all (the geometry has the
                // row covered, as a chain that fills the frame in place leaves it): one row times the factor lower.
                (None, Some(s)) if name.ends_with("-copied") => {
                    let b = g.picture_box();
                    let (sin, cos) = b.angle.sin_cos();
                    crate::layer_geometry::PictureBox {
                        cx: b.cx - s.factor.1 / 2.0 * sin,
                        cy: b.cy + s.factor.1 / 2.0 * cos,
                        h: b.h + s.factor.1,
                        ..b
                    }
                }
                (None, _) => g.picture_box(),
            }
        };
        // `rotate`'s overdraw, allowed only where it turns the picture by other than a quarter.
        let allowed = |b: crate::layer_geometry::PictureBox| {
            let quarter = (b.angle / std::f64::consts::FRAC_PI_2 - (b.angle / std::f64::consts::FRAC_PI_2).round()).abs() < 1e-9;
            let turn = if quarter { [0.0; 4] } else { [0.5, 0.5, 1.5, 1.5] };
            (turn.map(|t| 1.0 + t), [1.0; 4])
        };
        // Where the box puts the yellow: the source's top left quarter, of the window the crop keeps (fractions of it).
        let tf = clip.transform;
        let quarter = (
            ((0.5 - tf.crop_left) / (1.0 - tf.crop_left - tf.crop_right)).clamp(0.0, 1.0) / 2.0,
            ((0.5 - tf.crop_top) / (1.0 - tf.crop_top - tf.crop_bottom)).clamp(0.0, 1.0) / 2.0,
        );
        let (fw, fh) = (f64::from(frame.0), f64::from(frame.1));
        let check = |what: &str,
                     k: usize,
                     f: &[u8],
                     b: crate::layer_geometry::PictureBox,
                     sides: &mut Sides,
                     centroid: &mut Option<f64>| {
            let got = sides_of(f, *frame, b);
            let (over, under) = allowed(b);
            for i in 0..4 {
                assert!(
                    got.over[i] <= over[i] && got.under[i] <= under[i],
                    "{name}: {what} frame {k}, side {i}: {got:?} against {b:?}"
                );
            }
            sides.join(&got);
            let (x0, y0, x1, y1) = bounds(b);
            if cut.is_none() && x0 >= 0.0 && y0 >= 0.0 && x1 <= fw && y1 <= fh {
                let (sin, cos) = b.angle.sin_cos();
                let (lx, ly) = ((quarter.0 - 0.5) * b.w, (quarter.1 - 0.5) * b.h);
                let want = (b.cx + lx * cos - ly * sin, b.cy + lx * sin + ly * cos);
                let at = yellow_at(f, *frame).unwrap_or_else(|| panic!("{name}: {what} frame {k} has no yellow"));
                let off = (at.0 - want.0).hypot(at.1 - want.1);
                *centroid = Some(centroid.map_or(off, |c: f64| c.max(off)));
                assert!(
                    off <= 2.0,
                    "{name}: {what} frame {k}: the yellow at {at:?}, the box puts it at {want:?}"
                );
            }
        };
        let (mut export_sides, mut still_sides) = (Sides::default(), Sides::default());
        let (mut export_centroid, mut still_centroid) = (None, None);
        for (k, f) in frames.iter().enumerate() {
            let t = k as f64 / FPS;
            check("export", k, f, want_at(t, true), &mut export_sides, &mut export_centroid);
        }
        for k in [0, 7, 13, 19] {
            let t = k as f64 / FPS;
            let still = still_frame(&tl, &assets, &opts, t);
            check("still", k, &still, want_at(t, false), &mut still_sides, &mut still_centroid);
        }
        // A case measures something: some side of its box on the frame, or the picture wholly on it.
        for (what, sides, centroid) in [
            ("export", &export_sides, export_centroid),
            ("still", &still_sides, still_centroid),
        ] {
            assert!(
                sides.worst().is_some() || centroid.is_some(),
                "{name}: the {what} measured nothing (no side of the box on the frame, the picture not wholly on it)"
            );
        }
        let worst = |s: &Sides| s.worst().map_or("skipped".to_string(), |v| format!("{v:.2} px"));
        let yellow = |c: Option<f64>| c.map_or("skipped".to_string(), |v| format!("{v:.2} px"));
        report.push(format!(
            "{name}: export worst {} ({}), yellow {}; still worst {} ({}), yellow {}",
            worst(&export_sides),
            export_sides.text(),
            yellow(export_centroid),
            worst(&still_sides),
            still_sides.text(),
            yellow(still_centroid)
        ));
    }
    for line in &report {
        eprintln!("{line}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

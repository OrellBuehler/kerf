//! The scrubbed still of a clip whose transform is animated but samples to the identity, and of a
//! `Cover` clip zoomed in taken through [`FitOrder::Uncropped`], held to the export's frame at the
//! same moment (`#[ignore]`d: they drive the real `ffmpeg`).
//!
//! The export decides a clip's chain from the clip: a clip with any transform number keyed (or
//! moved by a behaviour) is never padded to the frame, so its mask, its effects and the tracks
//! below it see the fitted picture, and an `Uncropped` cover is bounded by a centred `crop` before
//! the mask and the effects are laid over it. A still that decided from the pose it samples, or
//! left the cover unbounded, cut a mask (or a vignette) on another picture than the file's.
//!
//! A lossless picture of four coloured quadrants (4:3, or the frame's own 16:9) goes through both;
//! the frames are compared pixel by pixel after the same conversion to rgb24, and a hard-edged
//! mask's cut is measured along the middle row. `KERF_STILL_VERBOSE=1` prints every case, `KERF_STILL_GRAPHS=1` the export's
//! and the still's filter graphs of each (a failure prints them, with where the frames differ: pixels, box, channels).
//!
//! A title on a track is ordered as a picture of the frame's shape in both (its pictures are drawn at
//! the frame's size; the still read the size of an asset it has none of). And at a preview's size a
//! blurred, masked cover keeps its mask where the export cuts it, scaled: the window's margin, the blur's
//! three sigma included, is scaled with the canvas.
//!
//! `cargo test -p kerf-core --no-default-features -- --ignored still_pad_rendered`
//! (`KERF_FFMPEG` / `KERF_FFPROBE` pick the build).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::*;
use crate::engine::test_support::{make_clip, test_asset, timeline_of, video_stream, StatusBounded};
use crate::model::{Delivery, Mask, PropertyKey, Track};

const FPS: f64 = 10.0;
const FRAME: (u32, u32) = (640, 360);

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kerf-still-pad-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// The picture a case's clip shows.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// 720x540 (4:3): letterboxed into the 16:9 frame under `Contain`, hanging over it under `Cover`.
    Wide,
    /// 640x360: the frame's own shape.
    Same,
}

/// A lossless 4 s picture of four bright quadrants (each another colour, so a picture mirrored or
/// shifted shows), and a dark-blue 16:9 one for the track below.
fn picture(dir: &Path, name: &str, (w, h): (u32, u32), quadrants: bool) -> Asset {
    let path = dir.join(format!("{name}.mp4"));
    if !path.exists() {
        let chain = if quadrants {
            let (hw, hh) = (w / 2, h / 2);
            format!(
                "color=c=0xE04040:s={w}x{h}:r=10:d=4,\
                 drawbox=x={hw}:y=0:w={hw}:h={hh}:color=0x40D0D0:t=fill,\
                 drawbox=x=0:y={hh}:w={hw}:h={hh}:color=0xE0E040:t=fill,\
                 drawbox=x={hw}:y={hh}:w={hw}:h={hh}:color=0xF0F0F0:t=fill,\
                 drawbox=x={x}:y={y}:w={s}:h={s}:color=0x40E040:t=fill,format=yuv420p",
                x = w / 8,
                y = h / 8,
                s = w / 10,
            )
        } else {
            format!("color=c=0x203080:s={w}x{h}:r=10:d=4,format=yuv420p")
        };
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(chain)
            .args(["-c:v", "libx264", "-crf", "0", "-g", "1", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success());
    }
    let mut asset = test_asset(vec![video_stream(w, h, FPS)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.duration = 4.0;
    asset
}

fn options(fit: Fit) -> ExportOptions {
    ExportOptions {
        resolution: Some(FRAME),
        fps: Some(FPS),
        fit,
        ..ExportOptions::default()
    }
}

/// The export's frame `k` of `tl`, as raw rgb24 (its titles drawn first).
fn export_frame(tl: &Timeline, assets: &[Asset], opts: &ExportOptions, dir: &Path, tag: &str, k: usize) -> Vec<u8> {
    let (w, h) = FRAME;
    let _pins = svg_layer::prepare_export(tl, assets, opts, &mut |_| {}, &|| false)
        .unwrap()
        .expect("not cancelled");
    let out = dir.join(format!("{tag}.rgb"));
    let mut args = build_export_args(tl, assets, "unused.mkv", opts).unwrap();
    let graph = args.iter().position(|a| a == "-filter_complex").unwrap() + 1;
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
    let size = (w * h * 3) as usize;
    raw.chunks(size).nth(k).expect("the export has the frame").to_vec()
}

/// The scrubbed still of `tl` at `t`, `(w, h)` (the delivery's size, or a preview's smaller one).
fn still_frame(tl: &Timeline, assets: &[Asset], opts: &ExportOptions, t: f64, size: (u32, u32)) -> Vec<u8> {
    still_frame_with(tl, assets, opts, t, size, str::to_string)
}

/// [`still_frame`] with its graph passed through `edit` first (its titles drawn first).
fn still_frame_with(
    tl: &Timeline,
    assets: &[Asset],
    opts: &ExportOptions,
    t: f64,
    (w, h): (u32, u32),
    edit: impl Fn(&str) -> String,
) -> Vec<u8> {
    let _pins = still_titles(tl, assets, opts, t, w, None).unwrap();
    let mut args = build_still_args(tl, assets, opts, t, w, None, &StillOutput::RgbPipe).unwrap();
    let graph = args.iter().position(|a| a == "-filter_complex").unwrap() + 1;
    args[graph] = edit(&args[graph]);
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

/// How far two rgb24 frames are apart: the worst channel and the mean over all of them.
fn distance(a: &[u8], b: &[u8]) -> (u8, f64) {
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    let sum: u64 = a.iter().zip(b).map(|(x, y)| u64::from(x.abs_diff(*y))).sum();
    (worst, sum as f64 / a.len() as f64)
}

/// The first and last-plus-one column of the middle row of a `(w, h)` frame where the picture shows
/// (any channel over 64: the canvas is black, every quadrant is bright).
fn cut(frame: &[u8], (w, h): (u32, u32)) -> Option<(u32, u32)> {
    let y = h / 2;
    let lit = |x: u32| {
        let i = ((y * w + x) * 3) as usize;
        frame[i..i + 3].iter().any(|v| *v > 64)
    };
    let first = (0..w).find(|x| lit(*x))?;
    let last = (0..w).rev().find(|x| lit(*x))?;
    Some((first, last + 1))
}

/// [`cut`] down the middle column: the first and last-plus-one row where the picture shows.
fn cut_down(frame: &[u8], (w, h): (u32, u32)) -> Option<(u32, u32)> {
    let x = w / 2;
    let lit = |y: u32| {
        let i = ((y * w + x) * 3) as usize;
        frame[i..i + 3].iter().any(|v| *v > 64)
    };
    let first = (0..h).find(|y| lit(*y))?;
    let last = (0..h).rev().find(|y| lit(*y))?;
    Some((first, last + 1))
}

struct Case {
    name: &'static str,
    fit: Fit,
    source: Source,
    /// A dark-blue clip on a track below the case's.
    under: bool,
    edit: fn(&mut Clip),
    /// The moment compared, on the timeline (the clip starts at 0); a whole frame of the 10 fps grid.
    t: f64,
    /// The case has a hard-edged mask whose cut is measured.
    hard_mask: bool,
    /// The worst channel the still may be off the export, and the worst mean.
    tolerance: (u8, f64),
}

impl Case {
    /// A `vignette` dithers from a generator that runs on from one frame to the next, so the export's frame
    /// `k` is `k` frames into it and a still is always its first: a few levels apart however the picture is
    /// laid out (the clips with nothing animated, `vignette-control*`, measure it).
    fn dithered(self) -> Self {
        Self {
            tolerance: (6, 1.0),
            ..self
        }
    }
}

fn hard_mask(c: &mut Clip) {
    c.mask = Some(Mask {
        feather: 0.0,
        ..Mask::default()
    });
}

/// Opacity keyed from 0 to 1 over the first second: the pose is the identity from then on.
fn fades_up(c: &mut Clip) {
    c.set_property_keys(
        Property::Opacity,
        vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(1.0, 1.0)],
    );
}

fn cases() -> Vec<Case> {
    let case = |name, fit, source, under, edit: fn(&mut Clip), t, hard_mask| Case {
        name,
        fit,
        source,
        under,
        edit,
        t,
        hard_mask,
        tolerance: (1, 0.1),
    };
    vec![
        // A: a transform keyed somewhere, sampled where it is the identity.
        case(
            "animated-identity-mask",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                fades_up(c);
                hard_mask(c);
            },
            3.0,
            true,
        ),
        case(
            "animated-identity-soft-mask",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                fades_up(c);
                c.mask = Some(Mask::default());
            },
            3.0,
            false,
        ),
        case(
            "animated-identity-mask-blur-fit",
            Fit::Blur,
            Source::Wide,
            false,
            |c| {
                fades_up(c);
                hard_mask(c);
            },
            3.0,
            true,
        ),
        case(
            "animated-identity-plain",
            Fit::Contain,
            Source::Wide,
            false,
            fades_up,
            3.0,
            false,
        ),
        case(
            "animated-identity-over-a-track",
            Fit::Contain,
            Source::Wide,
            true,
            fades_up,
            3.0,
            false,
        ),
        case(
            "animated-identity-blur-fit",
            Fit::Blur,
            Source::Wide,
            false,
            fades_up,
            3.0,
            false,
        ),
        case(
            "animated-identity-blur-fit-over-a-track",
            Fit::Blur,
            Source::Wide,
            true,
            fades_up,
            3.0,
            false,
        ),
        case(
            "animated-identity-vignette",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                fades_up(c);
                c.effects = vec![VideoEffect::Vignette];
            },
            3.0,
            false,
        )
        .dithered(),
        case(
            "animated-identity-screen-over-a-track",
            Fit::Contain,
            Source::Wide,
            true,
            |c| {
                fades_up(c);
                c.blend_mode = crate::model::BlendMode::Screen;
            },
            3.0,
            false,
        ),
        case(
            // The position moves (the export places it with its `perspective`), at 0 for the first two seconds.
            "animated-identity-moving-position-mask",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                let keys = vec![
                    PropertyKey::new(0.0, 0.0),
                    PropertyKey::new(2.0, 0.0),
                    PropertyKey::new(4.0, 0.2),
                ];
                c.set_property_keys(Property::PosX, keys);
                hard_mask(c);
            },
            1.0,
            true,
        ),
        case(
            // The zoom moves (the placement, last in the chain), at 1 for the first two seconds.
            "animated-identity-moving-zoom-mask",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                let keys = vec![
                    PropertyKey::new(0.0, 1.0),
                    PropertyKey::new(2.0, 1.0),
                    PropertyKey::new(4.0, 1.5),
                ];
                c.set_property_keys(Property::Scale, keys);
                hard_mask(c);
            },
            1.0,
            true,
        ),
        case(
            // A Cover picture hanging over the frame whose position is keyed (the export's order is `Uncropped`).
            "animated-identity-cover-pan",
            Fit::Cover,
            Source::Wide,
            false,
            |c| {
                let keys = vec![
                    PropertyKey::new(0.0, 0.0),
                    PropertyKey::new(2.0, 0.0),
                    PropertyKey::new(4.0, 0.1),
                ];
                c.set_property_keys(Property::PosY, keys);
                c.effects = vec![VideoEffect::Blur { sigma: 3.0 }];
            },
            1.0,
            false,
        ),
        // A keyed opacity below 1, and one at 1 under a clip fade: the export's `geq` alpha in the still too (the old still took the
        // RGB round trip below 1, and ran its fades on `yuv420p` where the export's run on the alpha plane).
        case(
            "keyed-opacity-half-over-a-track",
            Fit::Contain,
            Source::Wide,
            true,
            fades_up,
            0.5,
            false,
        ),
        case(
            "keyed-opacity-half-in-a-fade-in",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                fades_up(c);
                c.fade_in = 2.0;
            },
            0.5,
            false,
        ),
        case(
            "keyed-opacity-at-1-in-a-fade-out",
            Fit::Contain,
            Source::Wide,
            false,
            |c| {
                fades_up(c);
                c.fade_out = 2.0;
            },
            3.0,
            false,
        ),
        case(
            "keyed-opacity-half-soft-mask",
            Fit::Contain,
            Source::Wide,
            true,
            |c| {
                fades_up(c);
                c.mask = Some(Mask::default());
            },
            0.5,
            false,
        ),
        case(
            "keyed-opacity-half-turned",
            Fit::Contain,
            Source::Wide,
            true,
            |c| {
                fades_up(c);
                c.transform.rotation = 30.0;
            },
            0.5,
            false,
        ),
        // The same vignette on clips with nothing animated and nothing uncropped: the dither alone.
        case(
            "vignette-control",
            Fit::Contain,
            Source::Wide,
            false,
            |c| c.effects = vec![VideoEffect::Vignette],
            3.0,
            false,
        )
        .dithered(),
        case(
            "vignette-control-cover",
            Fit::Cover,
            Source::Same,
            false,
            |c| c.effects = vec![VideoEffect::Vignette],
            1.0,
            false,
        )
        .dithered(),
        // B: Cover zoomed in, taken from the source in one resample and bounded round the centre.
        case(
            "uncropped-same-shape-mask",
            Fit::Cover,
            Source::Same,
            false,
            |c| {
                c.transform.scale = 2.0;
                hard_mask(c);
            },
            1.0,
            true,
        ),
        case(
            "uncropped-same-shape-vignette",
            Fit::Cover,
            Source::Same,
            false,
            |c| {
                c.transform.scale = 2.0;
                c.effects = vec![VideoEffect::Vignette];
            },
            1.0,
            false,
        )
        .dithered(),
        case(
            "uncropped-same-shape-plain",
            Fit::Cover,
            Source::Same,
            false,
            |c| c.transform.scale = 2.0,
            1.0,
            false,
        ),
        case(
            "uncropped-same-shape-blur",
            Fit::Cover,
            Source::Same,
            false,
            |c| {
                c.transform.scale = 2.0;
                c.effects = vec![VideoEffect::Blur { sigma: 3.0 }];
            },
            1.0,
            false,
        ),
        case(
            "uncropped-overhang-pan-blur",
            Fit::Cover,
            Source::Wide,
            false,
            |c| {
                c.transform.scale = 1.5;
                c.transform.pos_y = 0.1;
                c.effects = vec![VideoEffect::Blur { sigma: 3.0 }];
            },
            1.0,
            false,
        ),
    ]
}

/// What a case measured: the still against the export's frame.
struct Measured {
    worst: u8,
    mean: f64,
    export_cut: Option<(u32, u32)>,
    still_cut: Option<(u32, u32)>,
    /// The cut of the still at half the delivery's width, the size a preview asks for.
    half_cut: Option<(u32, u32)>,
    /// Where the still is off the export (`off_where`), and the two filter graphs, for a failure's message.
    off: String,
    graphs: (String, String),
}

/// Where two rgb24 frames of `FRAME` differ by more than `levels`: how many pixels, their bounding box (edges, the last
/// exclusive), and how many of those differ in each of R, G and B. `None` where none does.
fn off_where(a: &[u8], b: &[u8], levels: u8) -> Option<String> {
    let (w, _) = FRAME;
    let (mut n, mut channels) = (0usize, [0usize; 3]);
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (i, (p, q)) in a.chunks(3).zip(b.chunks(3)).enumerate() {
        let off: Vec<bool> = p.iter().zip(q).map(|(x, y)| x.abs_diff(*y) > levels).collect();
        if off.iter().any(|o| *o) {
            let (x, y) = (i as u32 % w, i as u32 / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            n += 1;
            for (c, o) in channels.iter_mut().zip(&off) {
                *c += usize::from(*o);
            }
        }
    }
    (n > 0).then(|| {
        format!(
            "{n} pixels in x {x0}..{x1}, y {y0}..{y1} (R {}, G {}, B {})",
            channels[0], channels[1], channels[2]
        )
    })
}

/// The `-filter_complex` of an argv.
fn graph_of(args: &[String]) -> String {
    let at = args.iter().position(|a| a == "-filter_complex").expect("a graph");
    args[at + 1].clone()
}

const HALF: (u32, u32) = (FRAME.0 / 2, FRAME.1 / 2);

fn run(dir: &Path, case: &Case) -> Measured {
    let wide = picture(dir, "wide", (720, 540), true);
    let same = picture(dir, "same", FRAME, true);
    let blue = picture(dir, "blue", FRAME, false);
    let source = match case.source {
        Source::Wide => &wide,
        Source::Same => &same,
    };
    let mut clip = make_clip(source.id, 0.0, 4.0, 0.0);
    (case.edit)(&mut clip);
    let mut tracks = Vec::new();
    if case.under {
        tracks.push(Track {
            clips: vec![make_clip(blue.id, 0.0, 4.0, 0.0)],
            ..Track::new(StreamKind::Video, "V1")
        });
    }
    tracks.push(Track {
        clips: vec![clip],
        ..Track::new(StreamKind::Video, "V2")
    });
    let mut tl = timeline_of(tracks);
    tl.format = Some(Delivery::new(FRAME.0, FRAME.1, case.fit));
    let assets = [wide, same, blue];
    let opts = options(case.fit);
    let k = (case.t * FPS).round() as usize;
    let exported = export_frame(&tl, &assets, &opts, dir, case.name, k);
    let still = still_frame(&tl, &assets, &opts, case.t, FRAME);
    let half = still_frame(&tl, &assets, &opts, case.t, HALF);
    if let Some(out) = std::env::var_os("KERF_STILL_DUMP").map(PathBuf::from) {
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join(format!("{}-export.rgb", case.name)), &exported).unwrap();
        std::fs::write(out.join(format!("{}-still.rgb", case.name)), &still).unwrap();
    }
    let (worst, mean) = distance(&exported, &still);
    let graphs = (
        graph_of(&build_export_args(&tl, &assets, "unused.mkv", &opts).unwrap()),
        graph_of(&build_still_args(&tl, &assets, &opts, case.t, FRAME.0, None, &StillOutput::RgbPipe).unwrap()),
    );
    Measured {
        worst,
        mean,
        export_cut: cut(&exported, FRAME),
        still_cut: cut(&still, FRAME),
        half_cut: cut(&half, HALF),
        off: off_where(&exported, &still, case.tolerance.0).unwrap_or_else(|| {
            let any = off_where(&exported, &still, 0).unwrap_or_else(|| "none".to_string());
            format!(
                "no pixel past {} levels, the mean is over; any difference at all: {any}",
                case.tolerance.0
            )
        }),
        graphs,
    }
}

#[allow(clippy::print_stderr)]
fn check(names: &[&str]) {
    let dir = scratch(names[0]);
    let verbose = std::env::var_os("KERF_STILL_VERBOSE").is_some();
    let mut failures = Vec::new();
    for case in cases().iter().filter(|c| names.contains(&c.name)) {
        let m = run(&dir, case);
        if verbose {
            eprintln!(
                "{:<42} worst {:>3}, mean {:>6.2}  cut: export {:?}, still {:?}, half-size still {:?}",
                case.name, m.worst, m.mean, m.export_cut, m.still_cut, m.half_cut
            );
        }
        // At a preview's size the mask lands where the file's does, to the pixel the halving leaves.
        let halved = m.export_cut.map(|(a, b)| (f64::from(a) / 2.0, f64::from(b) / 2.0));
        let near = match (halved, m.half_cut) {
            (Some((a, b)), Some((x, y))) => (a - f64::from(x)).abs() <= 1.0 && (b - f64::from(y)).abs() <= 1.0,
            (want, got) => want.is_none() && got.is_none(),
        };
        if case.hard_mask && !near {
            failures.push(format!(
                "{}: at half size the still's mask cuts the middle row at {:?}, the export's halved at {:?}",
                case.name, m.half_cut, halved
            ));
        }
        if case.hard_mask && m.export_cut != m.still_cut {
            failures.push(format!(
                "{}: the mask cuts the export's middle row at {:?} and the still's at {:?}",
                case.name, m.export_cut, m.still_cut
            ));
        }
        if m.worst > case.tolerance.0 || m.mean > case.tolerance.1 {
            failures.push(format!(
                "{}: the still is {} levels off the export (mean {:.2}): {}\n  export graph: {}\n  still graph: {}",
                case.name, m.worst, m.mean, m.off, m.graphs.0, m.graphs.1
            ));
        }
        if std::env::var_os("KERF_STILL_GRAPHS").is_some() {
            eprintln!("{}\n  export graph: {}\n  still graph: {}", case.name, m.graphs.0, m.graphs.1);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_still_of_an_animated_clip_at_the_identity_pose_is_the_exports_frame() {
    check(&[
        "animated-identity-mask",
        "animated-identity-soft-mask",
        "animated-identity-mask-blur-fit",
        "animated-identity-plain",
        "animated-identity-over-a-track",
        "animated-identity-blur-fit",
        "animated-identity-blur-fit-over-a-track",
        "animated-identity-vignette",
        "animated-identity-screen-over-a-track",
        "animated-identity-moving-position-mask",
        "animated-identity-moving-zoom-mask",
        "animated-identity-cover-pan",
        "vignette-control",
    ]);
}

/// A keyed opacity is the export's `geq` alpha in the still too, written with the sampled value: below 1 over a track, inside a
/// fade-in, at 1 inside a fade-out, under a soft mask and turned 30 degrees (before, 4 to 59 levels off on every build).
#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_still_of_a_keyed_opacity_is_the_exports_frame() {
    check(&[
        "keyed-opacity-half-over-a-track",
        "keyed-opacity-half-in-a-fade-in",
        "keyed-opacity-at-1-in-a-fade-out",
        "keyed-opacity-half-soft-mask",
        "keyed-opacity-half-turned",
    ]);
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_still_of_an_uncropped_cover_clip_is_the_exports_frame() {
    check(&[
        "uncropped-same-shape-mask",
        "uncropped-same-shape-vignette",
        "uncropped-same-shape-plain",
        "uncropped-same-shape-blur",
        "uncropped-overhang-pan-blur",
        "vignette-control-cover",
    ]);
}

/// The four quadrants as a title on a track, its document the frame's shape.
const QUADRANTS: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 640 360\">\
    <rect width=\"320\" height=\"180\" fill=\"#e04040\"/><rect x=\"320\" width=\"320\" height=\"180\" fill=\"#40d0d0\"/>\
    <rect y=\"180\" width=\"320\" height=\"180\" fill=\"#e0e040\"/><rect x=\"320\" y=\"180\" width=\"320\" height=\"180\" fill=\"#f0f0f0\"/>\
    <rect x=\"80\" y=\"45\" width=\"64\" height=\"64\" fill=\"#40e040\"/></svg>";

/// A title under Cover: its pictures are the frame's shape, so it is ordered as such in the export (`video_chain.rs`: a
/// title's picture is the frame) and the still. The still sized it by the asset it has none of (unknown: "hangs over"), so
/// zoomed in it was cropped to the frame and enlarged (`crop=640:360,scale=iw*2`) where the export takes the window of the
/// cover: a mask was cut on the whole enlarged frame. Zoomed out or moved, it was given a window the export lacks.
/// A title case: its name, its edit, and whether it carries the hard mask whose cut is measured.
type TitleCase = (&'static str, fn(&mut Clip), bool);

#[test]
#[ignore = "needs the ffmpeg binary"]
#[allow(clippy::print_stderr)]
fn a_still_of_a_title_under_cover_is_the_exports_frame() {
    let dir = scratch("title");
    let verbose = std::env::var_os("KERF_STILL_VERBOSE").is_some();
    let mut failures = Vec::new();
    crate::svg::raster::with_pinned_dir(dir.join("cache").to_str().unwrap(), || {
        let cases: [TitleCase; 3] = [
            (
                "title-zoomed-in-mask",
                |c| {
                    c.transform.scale = 2.0;
                    hard_mask(c);
                },
                true,
            ),
            ("title-zoomed-out", |c| c.transform.scale = 0.8, false),
            ("title-moved", |c| c.transform.pos_x = 0.2, false),
        ];
        for (name, edit, masked) in cases {
            let mut card = Clip::title(
                crate::model::TitleClip {
                    name: "Card".into(),
                    svg: QUADRANTS.into(),
                    template: None,
                },
                0.0,
                4.0,
            );
            edit(&mut card);
            let mut tl = timeline_of(vec![Track {
                clips: vec![card],
                ..Track::new(StreamKind::Video, "V1")
            }]);
            tl.format = Some(Delivery::new(FRAME.0, FRAME.1, Fit::Cover));
            let opts = options(Fit::Cover);
            let exported = export_frame(&tl, &[], &opts, &dir, name, 10);
            let still = still_frame(&tl, &[], &opts, 1.0, FRAME);
            let (worst, mean) = distance(&exported, &still);
            let (export_cut, still_cut) = (cut(&exported, FRAME), cut(&still, FRAME));
            if verbose {
                eprintln!("{name:<42} worst {worst:>3}, mean {mean:>6.2}  cut: export {export_cut:?}, still {still_cut:?}");
            }
            if masked && export_cut != still_cut {
                failures.push(format!(
                    "{name}: the mask cuts the export's middle row at {export_cut:?} and the still's at {still_cut:?}"
                ));
            }
            if worst > 1 || mean > 0.1 {
                failures.push(format!("{name}: the still is {worst} levels off the export (mean {mean:.2})"));
            }
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// A blurred Cover clip zoomed in, with a hard mask, at a preview's size: the mask is laid over the window the file lays it
/// over, every length of that window scaled with the canvas, the blur's margin too, so its cut is the export's scaled to the
/// still's canvas on both axes (within 2 px; within 1 at half the delivery's width) whatever the sigma. Footage of the frame's
/// shape at sigma 4 and 10, and a title at sigma 6.
#[test]
#[ignore = "needs the ffmpeg binary"]
#[allow(clippy::print_stderr)]
fn a_blurred_masked_cover_keeps_its_mask_where_the_export_cuts_it_at_a_previews_size() {
    let dir = scratch("blurred-mask");
    let verbose = std::env::var_os("KERF_STILL_VERBOSE").is_some();
    let mut failures = Vec::new();
    crate::svg::raster::with_pinned_dir(dir.join("cache").to_str().unwrap(), || {
        let same = picture(&dir, "same", FRAME, true);
        for (name, sigma, title) in [
            ("sigma-4", 4.0, false),
            ("sigma-10", 10.0, false),
            ("title-sigma-6", 6.0, true),
        ] {
            let mut clip = if title {
                Clip::title(
                    crate::model::TitleClip {
                        name: "Card".into(),
                        svg: QUADRANTS.into(),
                        template: None,
                    },
                    0.0,
                    4.0,
                )
            } else {
                make_clip(same.id, 0.0, 4.0, 0.0)
            };
            clip.transform.scale = 2.0;
            clip.effects = vec![VideoEffect::Blur { sigma }];
            hard_mask(&mut clip);
            let mut tl = timeline_of(vec![Track {
                clips: vec![clip],
                ..Track::new(StreamKind::Video, "V1")
            }]);
            tl.format = Some(Delivery::new(FRAME.0, FRAME.1, Fit::Cover));
            let opts = options(Fit::Cover);
            let assets = [same.clone()];
            let exported = export_frame(&tl, &assets, &opts, &dir, name, 10);
            let (across, down) = (cut(&exported, FRAME).unwrap(), cut_down(&exported, FRAME).unwrap());
            for width in [FRAME.0 / 2, FRAME.0 / 3] {
                let size = crate::render_plan::still_size(FRAME.0, FRAME.1, width);
                let still = still_frame(&tl, &assets, &opts, 1.0, size);
                let (sx, sy) = (f64::from(size.0) / f64::from(FRAME.0), f64::from(size.1) / f64::from(FRAME.1));
                let (a, d) = (cut(&still, size).unwrap(), cut_down(&still, size).unwrap());
                let off = [
                    f64::from(a.0) - f64::from(across.0) * sx,
                    f64::from(a.1) - f64::from(across.1) * sx,
                    f64::from(d.0) - f64::from(down.0) * sy,
                    f64::from(d.1) - f64::from(down.1) * sy,
                ];
                let worst = off.iter().fold(0.0_f64, |m, o| m.max(o.abs()));
                if verbose {
                    eprintln!(
                        "{name:<14} at {size:?}: still cuts {a:?} across, {d:?} down; the export's scaled {:.1}..{:.1}, {:.1}..{:.1}; worst {worst:.1} px",
                        f64::from(across.0) * sx,
                        f64::from(across.1) * sx,
                        f64::from(down.0) * sy,
                        f64::from(down.1) * sy
                    );
                }
                if worst > 2.0 {
                    failures.push(format!(
                        "{name} at {size:?}: the mask's cut is {worst:.1} px off the export's scaled ({off:?})"
                    ));
                }
            }
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

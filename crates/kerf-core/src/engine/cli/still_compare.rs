//! What the render tests that hold the scrubbed still to the export's frame share (test-only; every user is `#[ignore]`d,
//! since they drive the real `ffmpeg`): the export's frame `k` and the still at `t`, both as raw `rgb24`, and how far apart
//! two such frames are.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::*;

pub(super) fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kerf-still-compare-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// The export's frame `k` of `tl` at `opts`' size (`size`), as raw `rgb24` (its animated titles drawn first). Only the frames up to
/// `k` are rendered.
pub(super) fn export_frame(
    tl: &Timeline,
    assets: &[Asset],
    opts: &ExportOptions,
    dir: &Path,
    tag: &str,
    k: usize,
    (w, h): (u32, u32),
) -> Vec<u8> {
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
            "-frames:v",
            &(k + 1).to_string(),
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
    if std::env::var_os("KERF_STILL_GRAPHS").is_some() {
        #[allow(clippy::print_stderr)]
        {
            eprintln!("export {tag}: {}", args.join(" "));
        }
    }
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

/// The scrubbed still of `tl` at `t`, `max_width` wide (the delivery's own width, or a preview's smaller one), as raw `rgb24`.
pub(super) fn still_frame(tl: &Timeline, assets: &[Asset], opts: &ExportOptions, t: f64, max_width: u32) -> Vec<u8> {
    let rendered = tl.for_render();
    let fmt = export_format(&rendered, assets, opts);
    let (w, h) = still_size(fmt.width, fmt.height, max_width);
    let _pins = still_titles(tl, assets, opts, t, max_width, None).unwrap();
    let args = build_still_args(tl, assets, opts, t, max_width, None, &StillOutput::RgbPipe).unwrap();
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

/// The `-filter_complex` of an argv.
pub(super) fn graph_of(args: &[String]) -> String {
    let at = args.iter().position(|a| a == "-filter_complex").expect("a graph");
    args[at + 1].clone()
}

/// How far two rgb24 frames are apart: the worst channel and the mean over all of them.
pub(super) fn distance(a: &[u8], b: &[u8]) -> (u8, f64) {
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    let sum: u64 = a.iter().zip(b).map(|(x, y)| u64::from(x.abs_diff(*y))).sum();
    (worst, sum as f64 / a.len() as f64)
}

/// Where two rgb24 frames of `(w, h)` differ by more than `levels`: how many pixels, their bounding box (edges, the last exclusive)
/// and how many of those differ in each of R, G and B. `None` where none does.
pub(super) fn off_where(a: &[u8], b: &[u8], (w, _): (u32, u32), levels: u8) -> Option<String> {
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

//! `checker/ml/…`: an independent check of the multi-line plain title (`TextOverlay` text with line breaks: one `drawtext` per
//! line, each on its own baseline, `title_lines.rs`), written without the implementer's cases. Stills and export frames, both
//! held to the project's exact comparison with no bound anywhere: a Still frame is FFmpeg's own still (`timeline_frame_yuv_cancellable`,
//! 4:4:4 planes) against the compositor's 4:2:0 planes taken to 4:4:4 by FFmpeg; an export frame is the lossless export's `yuv420p`
//! planes against the compositor's planes. Every frame is `Exact` (and says how many luma samples the title changed: a case whose
//! title leaves no ink checks nothing and fails), `Off` (drawn and different: a failure), `Refused` (the plan or the render said
//! `Unsupported`: FFmpeg draws it) or `Failed` (the compositor or FFmpeg errored where it should have drawn). A case that must draw
//! and is refused is a failure too: the claim is that nothing is refused that could be drawn.
//!
//! ```text
//! cargo test -p kerf-gpu --no-default-features --features local-suites --test checker_ml -- --ignored --nocapture
//! KERF_FFMPEG=.../ffmpeg-<triple> KERF_FFPROBE=.../ffprobe-<triple> cargo test ...   # the pinned build
//! ```
//!
//! `KERF_ML_ANYWAY=1` is read by a scratch patch of `kerf_core::text_sequence_limit` (never committed) that lets the refusals the plan
//! can tell (a tab, over 160 characters) through, so that the cases marked `Refused` are drawn anyway and say whether the refusal was
//! needed (`NECESSARY`: off or refused by the render's own proof; `WIDER`: drawn exactly).

#![allow(
    clippy::print_stderr,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::too_many_lines
)]

mod common;

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

use kerf_core::{
    Asset, Clip, CompositeColorPolicy, Container, Delivery, ExportOptions, Fit, ImageFormat, OriginalMedia, PlanRequest, Planner,
    Project, RateControl, RenderPlan, StreamKind, TextKeyframe, TextOverlay, Timeline, Track, Transition, TransitionKind,
};
use kerf_gpu::{Compositor, FrameSource, FrameSourceConfig, Gpu, GpuOptions, MotionFrames, YuvFrame};

// ---- the machinery -------------------------------------------------------------------------------------------------

fn gpu() -> Arc<Gpu> {
    static GPU: OnceLock<Arc<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Gpu::new(GpuOptions::for_tests()).expect("a GPU adapter (install mesa-vulkan-drivers for lavapipe)"))
        .clone()
}

/// The compositor as an app has it after `prepare`: everything this FFmpeg's probes measured is in the caps.
fn compositor() -> &'static Compositor {
    static C: OnceLock<Compositor> = OnceLock::new();
    C.get_or_init(|| {
        let _ = kerf_gpu::grade::kernels();
        let _ = kerf_gpu::scaler::kernels();
        let _ = kerf_gpu::convert::kernels();
        let _ = kerf_core::geq_edge();
        let _ = kerf_gpu::conversion::conversion();
        let _ = kerf_gpu::placement_probe::placement();
        let _ = kerf_gpu::text::model();
        let _ = kerf_gpu::still_probe::kinds();
        let _ = kerf_gpu::blend::kernels();
        let _ = kerf_gpu::display_probe::display();
        Compositor::new(gpu()).expect("a compositor")
    })
}

fn frame_source() -> Arc<FrameSource> {
    static S: OnceLock<Arc<FrameSource>> = OnceLock::new();
    S.get_or_init(|| FrameSource::new(FrameSourceConfig::default())).clone()
}

fn policy() -> CompositeColorPolicy {
    let measured = kerf_core::composite_color_policy();
    assert_ne!(
        measured,
        CompositeColorPolicy::Unknown,
        "the composite colour probe could not read {}",
        kerf_core::ffmpeg_path()
    );
    measured
}

fn target_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("target/")
        .to_path_buf()
}

fn piped(args: &[&str], input: Vec<u8>) -> Vec<u8> {
    use std::io::Write;
    let mut child = Command::new(kerf_core::ffmpeg_path())
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run ffmpeg");
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().expect("ffmpeg output");
    let _ = writer.join();
    assert!(out.status.success(), "ffmpeg: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

fn slug(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn anyway() -> bool {
    std::env::var_os("KERF_ML_ANYWAY").is_some()
}

// ---- outcomes -------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Out {
    /// Drawn, and FFmpeg's to the sample; how many luma samples the title changed in the composite.
    Exact(usize),
    /// Drawn, and different.
    Off(String),
    /// Refused by the plan or the render: the kinds, and the text.
    Refused(String, String),
    /// Errored where it should have drawn or compared.
    Failed(String),
}

#[derive(Default, Clone)]
struct Tally {
    exact: usize,
    off: usize,
    refused: usize,
    failed: usize,
    why: BTreeMap<String, usize>,
}

fn tallies() -> &'static Mutex<BTreeMap<String, Tally>> {
    static T: OnceLock<Mutex<BTreeMap<String, Tally>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn count(family: &str, out: &Out) {
    let mut all = tallies().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let t = all.entry(family.to_string()).or_default();
    match out {
        Out::Exact(_) => t.exact += 1,
        Out::Off(_) => t.off += 1,
        Out::Refused(kinds, _) => {
            t.refused += 1;
            *t.why.entry(kinds.clone()).or_default() += 1;
        }
        Out::Failed(_) => t.failed += 1,
    }
}

fn report(prefix: &str) -> (usize, usize, usize, usize, usize) {
    let all = tallies().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (mut exact, mut off, mut refused, mut failed) = (0, 0, 0, 0);
    for (name, t) in all.iter().filter(|(n, _)| n.starts_with(prefix)) {
        let why: Vec<String> = t.why.iter().map(|(k, n)| format!("{k} x{n}")).collect();
        eprintln!(
            "ML FAMILY {name:<40} drawn {:>4}  exact {:>4}  off {:>3}  refused {:>4}  failed {:>2}  [{}]",
            t.exact + t.off,
            t.exact,
            t.off,
            t.refused,
            t.failed,
            why.join("; ")
        );
        exact += t.exact;
        off += t.off;
        refused += t.refused;
        failed += t.failed;
    }
    eprintln!(
        "ML TOTAL {prefix}: drawn {}  exact {exact}  off {off}  refused {refused}  failed {failed}",
        exact + off
    );
    (exact + off, exact, off, refused, failed)
}

fn reasons_of(plan: &RenderPlan, size: (u32, u32)) -> Vec<(String, String)> {
    plan.reasons(&compositor().caps(), size)
        .iter()
        .map(|u| (u.kind().to_string(), u.to_string()))
        .collect()
}

fn refused_with(why: &[(String, String)]) -> Out {
    let mut kinds: Vec<&str> = why.iter().map(|(k, _)| k.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    Out::Refused(
        kinds.join("+"),
        why.iter()
            .map(|(_, t)| t.chars().take(160).collect::<String>())
            .collect::<Vec<_>>()
            .join("; "),
    )
}

// ---- comparison -----------------------------------------------------------------------------------------------------

fn plane_diff(w: usize, want: &[u8], got: &[u8]) -> Option<(usize, i32, (usize, usize))> {
    let differing = want.iter().zip(got).filter(|(a, b)| a != b).count();
    if differing == 0 && want.len() == got.len() {
        return None;
    }
    let max = want
        .iter()
        .zip(got)
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
        .max()
        .unwrap_or(0);
    let first = want.iter().zip(got).position(|(a, b)| a != b).unwrap_or(0);
    Some((
        differing.max(want.len().abs_diff(got.len())),
        max,
        (first % w.max(1), first / w.max(1)),
    ))
}

/// The compositor's 4:2:0 planes as the 4:4:4 planes FFmpeg's own conversion makes of them.
fn to_444(frame: &YuvFrame) -> Vec<u8> {
    let (w, h) = (frame.width, frame.height);
    let data: Vec<u8> = [&frame.y, &frame.u, &frame.v].into_iter().flatten().copied().collect();
    piped(
        &[
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-s",
            &format!("{w}x{h}"),
            "-i",
            "pipe:0",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv444p",
            "pipe:1",
        ],
        data,
    )
}

/// `want | got | |want - got| x 8` side by side, as a PNG in `target/parity/`; returns the path.
fn montage(case: &str, tag: &str, (w, h): (usize, usize), pix: &str, want: &[u8], got: &[u8]) -> String {
    let rgb = |planes: &[u8]| {
        piped(
            &[
                "-f",
                "rawvideo",
                "-pix_fmt",
                pix,
                "-s",
                &format!("{w}x{h}"),
                "-i",
                "pipe:0",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ],
            planes.to_vec(),
        )
    };
    let (a, b) = (rgb(want), rgb(got));
    let mut strip = Vec::with_capacity(w * h * 9);
    for row in 0..h {
        strip.extend_from_slice(&a[row * w * 3..(row + 1) * w * 3]);
        strip.extend_from_slice(&b[row * w * 3..(row + 1) * w * 3]);
        for i in 0..w * 3 {
            let d = (i32::from(a[row * w * 3 + i]) - i32::from(b[row * w * 3 + i])).unsigned_abs();
            strip.push((d * 8).min(255) as u8);
        }
    }
    let dir = target_dir().join("parity");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("ml-{}-{}.png", slug(case), slug(tag)));
    let _ = piped(
        &[
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{}x{h}", w * 3),
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            path.to_str().unwrap(),
        ],
        strip,
    );
    path.display().to_string()
}

/// How many luma samples a title changed: the composite with and without its overlays.
fn ink_of(
    plan: &RenderPlan,
    frames: &[Option<Arc<YuvFrame>>],
    counts: Option<&[Option<u64>]>,
    size: (u32, u32),
    drawn: &YuvFrame,
) -> usize {
    let mut bare = plan.clone();
    bare.overlays.clear();
    let comp = compositor();
    let without = match counts {
        Some(counts) => comp.composite_yuv_counted(&bare, frames, counts, size),
        None => comp.composite_yuv_shared(&bare, frames, size),
    };
    match without {
        Ok(b) => drawn.y.iter().zip(&b.y).filter(|(a, b)| a != b).count(),
        Err(_) => usize::MAX,
    }
}

// ---- the timelines --------------------------------------------------------------------------------------------------

fn timeline(tracks: Vec<Vec<Clip>>, format: Option<Delivery>) -> Timeline {
    Timeline {
        tracks: tracks
            .into_iter()
            .enumerate()
            .map(|(i, clips)| Track {
                clips,
                ..Track::new(StreamKind::Video, format!("V{}", i + 1))
            })
            .collect(),
        overlays: Vec::new(),
        svg_overlays: Vec::new(),
        markers: Vec::new(),
        format,
        master: Default::default(),
        thumbnails: Vec::new(),
    }
}

fn with_text(mut tl: Timeline, overlays: Vec<TextOverlay>) -> Timeline {
    tl.overlays = overlays;
    tl
}

/// An overlay of `text` over `[start, end]`, `px` pixels high on a frame `frame_h` high, centred on `pos`.
fn title(text: &str, start: f64, end: f64, px: f64, frame_h: f64, pos: (f64, f64)) -> TextOverlay {
    let mut o = TextOverlay::new(text, start, end);
    (o.size, o.pos_x, o.pos_y) = (px / frame_h, pos.0, pos.1);
    o
}

fn key(time: f64, pos_x: f64, pos_y: f64, opacity: f64) -> TextKeyframe {
    TextKeyframe {
        time,
        pos_x,
        pos_y,
        opacity,
    }
}

// ---- the files ------------------------------------------------------------------------------------------------------

fn probed(path: &Path) -> Asset {
    Project::probe_asset(path).unwrap_or_else(|e| panic!("probe {}: {e}", path.display()))
}

/// Lossless H.264 of `testsrc2` at `w`x`h`, `secs` long at 30 fps, `vf` after it (a colour tag, a range), `extra` before the output
/// (container flags), `pix` the stream's pixel format. Made once per name.
fn footage(name: &str, w: u32, h: u32, secs: f64, vf: &str, pix: &str, extra: &[&str]) -> Asset {
    static MADE: OnceLock<Mutex<BTreeMap<String, Asset>>> = OnceLock::new();
    let made = MADE.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut made = made.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(a) = made.get(name) {
        return a.clone();
    }
    let path = common::media_dir("checker-ml-media").join(format!("{name}.mkv"));
    let lavfi = format!(
        "testsrc2=size={w}x{h}:rate=30:duration={secs}{}{vf}",
        if vf.is_empty() { "" } else { "," }
    );
    let mut args = vec!["-f", "lavfi", "-i", lavfi.as_str()];
    if pix == "yuvj420p" {
        args.extend(["-c:v", "mjpeg", "-qscale:v", "1"]);
    } else {
        args.extend(["-c:v", "libx264", "-preset", "ultrafast", "-qp", "0", "-g", "10"]);
    }
    args.extend_from_slice(extra);
    args.extend(["-pix_fmt", pix, path.to_str().unwrap()]);
    common::ffmpeg(&args);
    let asset = probed(&path);
    made.insert(name.to_string(), asset.clone());
    asset
}

const UNTAGGED: &str = "setparams=colorspace=unknown:color_primaries=unknown:color_trc=unknown";
const BT709: &str = "setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv";
const BT2020: &str = "setparams=colorspace=bt2020nc:color_primaries=bt2020:color_trc=bt709:range=tv";
const SMPTE170M: &str = "setparams=colorspace=smpte170m:color_primaries=smpte170m:color_trc=smpte170m:range=tv";

/// 640x360, untagged: the suite's usual picture.
fn src360() -> Asset {
    footage("t640x360", 640, 360, 3.0, UNTAGGED, "yuv420p", &[])
}

fn src720() -> Asset {
    footage("t1280x720", 1280, 720, 1.0, UNTAGGED, "yuv420p", &[])
}

fn src1080() -> Asset {
    footage("t1920x1080", 1920, 1080, 0.6, UNTAGGED, "yuv420p", &[])
}

fn src_portrait() -> Asset {
    footage("t360x640", 360, 640, 2.0, UNTAGGED, "yuv420p", &[])
}

fn src_square() -> Asset {
    footage("t480x480", 480, 480, 2.0, UNTAGGED, "yuv420p", &[])
}

fn src_tagged(which: &str) -> Asset {
    match which {
        "bt709" => footage(
            "t640x360-709",
            640,
            360,
            3.0,
            BT709,
            "yuv420p",
            &["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"],
        ),
        "bt2020" => footage(
            "t640x360-2020",
            640,
            360,
            3.0,
            BT2020,
            "yuv420p",
            &["-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", "bt709"],
        ),
        "170m" => footage(
            "t640x360-170m",
            640,
            360,
            3.0,
            SMPTE170M,
            "yuv420p",
            &[
                "-colorspace",
                "smpte170m",
                "-color_primaries",
                "smpte170m",
                "-color_trc",
                "smpte170m",
            ],
        ),
        "pc" => footage(
            "t640x360-pc",
            640,
            360,
            3.0,
            "setparams=range=pc",
            "yuv420p",
            &["-color_range", "pc"],
        ),
        "yuvj" => footage("t640x360-yuvj", 640, 360, 3.0, "", "yuvj420p", &[]),
        other => panic!("no such picture {other}"),
    }
}

fn clip(a: &Asset, source_in: f64, source_out: f64, start: f64) -> Clip {
    Clip::new(a.id, source_in, source_out, start)
}

/// One clip of the plain 640x360 picture, two seconds, no delivery: the frame is 640x360.
fn plain(overlays: Vec<TextOverlay>) -> (Timeline, Vec<Asset>) {
    let a = src360();
    (
        with_text(timeline(vec![vec![clip(&a, 0.0, 2.0, 0.0)]], None), overlays),
        vec![a],
    )
}

// ---- one Still frame ------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Expect {
    /// The plan accepts it and the compositor draws it: a refusal is a failure (a refusal wider than it has to be).
    Drawn,
    /// FFmpeg's by the plan's own rule (a tab, over 160 characters): a drawn frame is judged all the same.
    Refused,
}

#[derive(Clone)]
struct StillCase {
    family: String,
    name: String,
    tl: Timeline,
    assets: Vec<Asset>,
    times: Vec<f64>,
    width: u32,
    expect: Expect,
    /// Whether the title must leave ink in a drawn frame (not for one placed off the frame).
    ink: bool,
}

fn stills(family: &str, name: impl Into<String>, (tl, assets): (Timeline, Vec<Asset>), times: &[f64]) -> StillCase {
    StillCase {
        family: family.to_string(),
        name: name.into(),
        tl,
        assets,
        times: times.to_vec(),
        width: u32::MAX,
        expect: Expect::Drawn,
        ink: true,
    }
}

impl StillCase {
    fn at_width(mut self, width: u32) -> Self {
        self.width = width;
        self
    }

    fn refused(mut self) -> Self {
        self.expect = Expect::Refused;
        self
    }

    fn maybe_blank(mut self) -> Self {
        self.ink = false;
        self
    }
}

fn shared_frames(layers: &[kerf_core::PlanLayer]) -> Result<Vec<Option<Arc<YuvFrame>>>, kerf_gpu::GpuError> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        match frame_source().frames(layers, kerf_gpu::Hint::Scrub) {
            Err(kerf_gpu::GpuError::Busy(_)) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            other => return other,
        }
    }
}

fn still_frame(c: &StillCase, t: f64) -> Out {
    let opts = ExportOptions::default();
    let plan = match RenderPlan::at(&c.tl, &c.assets, &opts, t, policy()) {
        Ok(p) => p,
        Err(e) => return Out::Failed(format!("plan: {e}")),
    };
    let size = plan.size(c.width);
    let plan = plan.for_render(size);
    let why = reasons_of(&plan, size);
    if !why.is_empty() {
        return refused_with(&why);
    }
    let (w, h, want) = match kerf_core::timeline_frame_yuv_cancellable(&c.tl, &c.assets, &opts, t, c.width, &|| false) {
        Ok(r) => r,
        Err(e) => return Out::Failed(format!("FFmpeg's own still failed where the plan draws: {e}")),
    };
    if (w, h) != size {
        return Out::Failed(format!("FFmpeg's still is {w}x{h}, the plan's size is {size:?}"));
    }
    let frames = match shared_frames(&plan.layers) {
        Ok(f) => f,
        Err(kerf_gpu::GpuError::Unsupported(e)) => return Out::Refused("render".into(), format!("render: {e}")),
        Err(e) => return Out::Failed(format!("decode: {e}")),
    };
    let got = match compositor().composite_yuv_shared(&plan, &frames, size) {
        Ok(f) => f,
        Err(kerf_gpu::GpuError::Unsupported(e)) => return Out::Refused("render".into(), format!("render: {e}")),
        Err(e) => return Out::Failed(format!("composite: {e}")),
    };
    let got444 = to_444(&got);
    let (n, wu) = (w as usize * h as usize, w as usize);
    if got444.len() != want.len() || want.len() != 3 * n {
        return Out::Failed(format!("{} bytes of planes for {}", got444.len(), want.len()));
    }
    let mut lines = Vec::new();
    for (p, name) in ["Y", "U", "V"].into_iter().enumerate() {
        if let Some((count, max, (x, y))) = plane_diff(wu, &want[p * n..(p + 1) * n], &got444[p * n..(p + 1) * n]) {
            lines.push(format!("{name}: {count} samples differ, max {max}, first ({x}, {y})"));
        }
    }
    if lines.is_empty() {
        return Out::Exact(ink_of(&plan, &frames, None, size, &got));
    }
    let m = montage(&c.name, &format!("{t}"), (wu, h as usize), "yuv444p", &want, &got444);
    Out::Off(format!("{w}x{h}: {} (montage {m})", lines.join("; ")))
}

/// Run every case; the failures, as lines.
fn judge_stills(cases: &[StillCase]) -> Vec<String> {
    let mut fails = Vec::new();
    for c in cases {
        for &t in &c.times {
            let out = still_frame(c, t);
            count(&c.family, &out);
            let tag = match &out {
                Out::Exact(ink) => format!("exact (ink {ink})"),
                Out::Off(w) => format!("OFF {w}"),
                Out::Refused(k, w) => format!("refused [{k}] {}", w.chars().take(110).collect::<String>()),
                Out::Failed(w) => format!("FAILED {w}"),
            };
            eprintln!("ML still {:<22} {:<58} t={t:<6} {tag}", c.family, c.name);
            let line = |why: &str| format!("{} / {} @ {t}: {why}", c.family, c.name);
            match (&out, c.expect) {
                (Out::Off(w) | Out::Failed(w), Expect::Refused) if anyway() => {
                    eprintln!(
                        "ML NECESSARY {}: {} @ {t}: drawn anyway and not FFmpeg's: {}",
                        c.family,
                        c.name,
                        w.chars().take(120).collect::<String>()
                    );
                }
                (Out::Off(w) | Out::Failed(w), _) => fails.push(line(w)),
                (Out::Refused(k, w), Expect::Drawn) => fails.push(line(&format!("REFUSED [{k}] {w}"))),
                (Out::Refused(..), Expect::Refused) => {}
                (Out::Exact(0), Expect::Drawn) if c.ink => fails.push(line("the title left no ink: the case checks nothing")),
                (Out::Exact(_), Expect::Refused) => {
                    eprintln!(
                        "ML WIDER {}: {} @ {t} is drawn exactly although the case expected the plan to refuse it",
                        c.family, c.name
                    );
                }
                _ => {}
            }
        }
    }
    fails
}

fn finish(what: &str, prefix: &str, fails: Vec<String>, at_least_drawn: usize) {
    let (drawn, _, _, _, _) = report(prefix);
    eprintln!("ML {what}: failing cases {}", fails.len());
    for f in &fails {
        eprintln!("ML FAIL {f}");
    }
    assert!(
        fails.is_empty(),
        "{what}: {} failing case(s):\n{}",
        fails.len(),
        fails.join("\n")
    );
    assert!(
        drawn >= at_least_drawn,
        "{what}: only {drawn} frames were drawn, the family promises {at_least_drawn}"
    );
}

// ---- one export frame -----------------------------------------------------------------------------------------------

#[derive(Clone)]
struct ExportCase {
    family: String,
    name: String,
    tl: Timeline,
    assets: Vec<Asset>,
    fps: f64,
    /// The frames compared (the export is made whole).
    frames: Vec<u64>,
    /// Frames where the title must leave ink / must not (`None`: no claim).
    ink: Option<Range<u64>>,
    expect: Expect,
    /// Frames the plan refuses whatever the title (a gap in the cut: `composite_yuv` has no YUV planes for text over nothing).
    refused_frames: Range<u64>,
}

fn exports(
    family: &str,
    name: impl Into<String>,
    (tl, assets): (Timeline, Vec<Asset>),
    frames: Vec<u64>,
    ink: Option<Range<u64>>,
) -> ExportCase {
    ExportCase {
        family: family.to_string(),
        name: name.into(),
        tl,
        assets,
        fps: 30.0,
        frames,
        ink,
        expect: Expect::Drawn,
        refused_frames: 0..0,
    }
}

impl ExportCase {
    fn refused(mut self) -> Self {
        self.expect = Expect::Refused;
        self
    }

    fn at_fps(mut self, fps: f64) -> Self {
        self.fps = fps;
        self
    }

    fn refusing(mut self, frames: Range<u64>) -> Self {
        self.refused_frames = frames;
        self
    }
}

struct Played {
    w: usize,
    h: usize,
    yuv: Vec<u8>,
}

impl Played {
    fn frame_len(&self) -> usize {
        self.w * self.h * 3 / 2
    }

    fn count(&self) -> usize {
        self.yuv.len() / self.frame_len()
    }

    fn frame(&self, k: usize) -> &[u8] {
        &self.yuv[k * self.frame_len()..(k + 1) * self.frame_len()]
    }

    fn planes(&self, k: usize) -> [&[u8]; 3] {
        let f = self.frame(k);
        let (y, uv) = f.split_at(self.w * self.h);
        let (u, v) = uv.split_at(self.w * self.h / 4);
        [y, u, v]
    }
}

fn export(slug_: &str, tl: &Timeline, assets: &[Asset], opts: &ExportOptions) -> Result<Played, String> {
    let scratch = common::media_dir("checker-ml-ref");
    let file = scratch.join(format!("{slug_}.mkv"));
    let lossless = ExportOptions {
        container: Container::Mkv,
        video_codec: Some("libx264".into()),
        rate_control: RateControl::Lossless,
        ..opts.clone()
    };
    kerf_core::render_with(tl, assets, &file, &lossless).map_err(|e| format!("FFmpeg's export failed: {e}"))?;
    let out = Command::new(kerf_core::ffmpeg_path())
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(&file)
        .args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "pipe:1"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("read back: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let info = Project::probe_asset(&file).map_err(|e| format!("probe the export: {e}"))?;
    let video = info
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .ok_or("no video stream")?;
    let _ = std::fs::remove_file(&file);
    Ok(Played {
        w: video.width.unwrap() as usize,
        h: video.height.unwrap() as usize,
        yuv: out.stdout,
    })
}

fn export_frames(c: &ExportCase) -> Vec<(u64, Out)> {
    let slug_ = format!("{}-{}", slug(&c.family), slug(&c.name));
    let opts = ExportOptions {
        fps: Some(c.fps),
        ..ExportOptions::default()
    };
    let fail_all = |why: String| c.frames.iter().map(|k| (*k, Out::Failed(why.clone()))).collect::<Vec<_>>();
    let played = match export(&slug_, &c.tl, &c.assets, &opts) {
        Ok(p) => p,
        Err(e) => return fail_all(e),
    };
    let last = c.frames.iter().max().copied().unwrap_or(0);
    if (played.count() as u64) <= last {
        return fail_all(format!(
            "the export has {} frames, the case looks at frame {last}",
            played.count()
        ));
    }
    let planner = match Planner::new(
        &c.tl,
        &c.assets,
        &opts,
        PlanRequest::motion(policy()).with_media(&OriginalMedia),
    ) {
        Ok(p) => p,
        Err(e) => return fail_all(format!("planner: {e}")),
    };
    let size = (played.w as u32, played.h as u32);
    let mut motion = MotionFrames::new(frame_source());
    let mut out = Vec::new();
    for &k in &c.frames {
        let plan = match planner.at_frame(k) {
            Ok(p) => p,
            Err(e) => {
                out.push((k, Out::Failed(format!("plan: {e}"))));
                continue;
            }
        };
        let why = reasons_of(&plan, size);
        if !why.is_empty() {
            out.push((k, refused_with(&why)));
            continue;
        }
        let picture = match motion.frames(&plan) {
            Ok(p) => p,
            Err(kerf_gpu::GpuError::Unsupported(e)) => {
                out.push((k, Out::Refused("render".into(), format!("frames: {e}"))));
                continue;
            }
            Err(e) => {
                out.push((k, Out::Failed(format!("frames: {e}"))));
                continue;
            }
        };
        let drawn = match compositor().composite_yuv_counted(&plan, &picture, motion.counts(), size) {
            Ok(d) => d,
            Err(kerf_gpu::GpuError::Unsupported(e)) => {
                out.push((k, Out::Refused("render".into(), format!("composite: {e}"))));
                continue;
            }
            Err(e) => {
                out.push((k, Out::Failed(format!("composite: {e}"))));
                continue;
            }
        };
        let want = played.planes(k as usize);
        let got = [&drawn.y[..], &drawn.u[..], &drawn.v[..]];
        let mut lines = Vec::new();
        for (p, name) in ["Y", "U", "V"].into_iter().enumerate() {
            let w = if p == 0 { played.w } else { played.w / 2 };
            if let Some((count, max, (x, y))) = plane_diff(w, want[p], got[p]) {
                lines.push(format!("{name}: {count} samples differ, max {max}, first ({x}, {y})"));
            }
        }
        if lines.is_empty() {
            let ink = ink_of(&plan, &picture, Some(motion.counts()), size, &drawn);
            out.push((k, Out::Exact(ink)));
        } else {
            let mut got420 = drawn.y.clone();
            got420.extend_from_slice(&drawn.u);
            got420.extend_from_slice(&drawn.v);
            let m = montage(
                &c.name,
                &format!("f{k}"),
                (played.w, played.h),
                "yuv420p",
                played.frame(k as usize),
                &got420,
            );
            out.push((
                k,
                Out::Off(format!("{}x{}: {} (montage {m})", played.w, played.h, lines.join("; "))),
            ));
        }
    }
    out
}

fn judge_exports(cases: &[ExportCase]) -> Vec<String> {
    let mut fails = Vec::new();
    for c in cases {
        let rows = export_frames(c);
        let (mut exact, mut refused) = (0, 0);
        for (k, out) in &rows {
            count(&c.family, out);
            let line = |why: &str| format!("{} / {} frame {k}: {why}", c.family, c.name);
            match (out, c.expect) {
                (Out::Off(w) | Out::Failed(w), Expect::Refused) if anyway() => {
                    eprintln!(
                        "ML NECESSARY {}: {} frame {k}: drawn anyway and not FFmpeg's: {}",
                        c.family,
                        c.name,
                        w.chars().take(120).collect::<String>()
                    );
                }
                (Out::Exact(ink), expect) => {
                    exact += 1;
                    if let Some(on) = &c.ink {
                        if on.contains(k) && *ink == 0 && expect == Expect::Drawn {
                            fails.push(line("the title is on this frame and left no ink: the case checks nothing"));
                        }
                        if !on.contains(k) && *ink != 0 {
                            fails.push(line(&format!(
                                "the title is not on this frame but {ink} luma samples changed"
                            )));
                        }
                    }
                    if expect == Expect::Refused {
                        eprintln!(
                            "ML WIDER {}: {} frame {k} is drawn exactly although the case expected the plan to refuse it",
                            c.family, c.name
                        );
                    }
                }
                (Out::Off(w) | Out::Failed(w), _) => fails.push(line(w)),
                (Out::Refused(..), Expect::Drawn) if c.refused_frames.contains(k) => refused += 1,
                (Out::Refused(kind, w), Expect::Drawn) => fails.push(line(&format!("REFUSED [{kind}] {w}"))),
                (Out::Refused(..), Expect::Refused) => refused += 1,
            }
        }
        let first = rows.iter().find_map(|(_, o)| match o {
            Out::Off(w) | Out::Failed(w) => Some(format!(" | {}", w.chars().take(200).collect::<String>())),
            Out::Refused(k, w) => Some(format!(" | refused [{k}] {}", w.chars().take(110).collect::<String>())),
            Out::Exact(_) => None,
        });
        let inks: Vec<String> = rows
            .iter()
            .map(|(_, o)| match o {
                Out::Exact(i) => i.to_string(),
                _ => "-".to_string(),
            })
            .collect();
        eprintln!(
            "ML export {:<22} {:<52} {} frames: exact {exact}, refused {refused} ink {}{}",
            c.family,
            c.name,
            rows.len(),
            inks.join(","),
            first.unwrap_or_default()
        );
    }
    fails
}

// ---- the texts ------------------------------------------------------------------------------------------------------

/// Lines that differ in width and in what they reach above and below the baseline.
const POOL: [&str; 12] = [
    "Åg",
    "pqy",
    "ÉÈ",
    "0123456789",
    "...",
    "WWWWWWWW",
    "i",
    "Hello, World",
    "fi ffi Ay",
    "!?;:",
    "gjpqy,;",
    "ÅÄÖ ÉÈÊ",
];

fn lines_of(n: usize, from: usize) -> String {
    (0..n).map(|i| POOL[(from + i) % POOL.len()]).collect::<Vec<_>>().join("\n")
}

/// The family of an installed font that has a regular face and a bold one, and one that has only a regular one.
fn installed(name: &str) -> Option<String> {
    kerf_core::list_system_fonts().into_iter().find(|f| f == name)
}

fn regular_only_family() -> Option<String> {
    kerf_core::list_system_fonts()
        .into_iter()
        .find(|family| kerf_core::fonts::resolve_font_file(family, true).is_some_and(|(_, bold)| !bold))
}

// ==== the cases: Stills =====================================================================================================

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_counts_sizes_and_what_the_lines_hold() {
    let mut cases = Vec::new();
    // 2..8 lines of different widths and reach, at sizes whose px and pitch round both ways, the position off every grid.
    for n in 2..=8usize {
        for (px, from) in [(14.0, 0), (22.0, 3), (32.0, 7)] {
            let mut o = title(&lines_of(n, from), 0.0, 2.0, px, 360.0, (0.4137, 0.5821));
            if n == 8 && px > 24.0 {
                o.pos_y = 0.5; // 8 x 38 px fills the frame
            }
            cases.push(stills(
                "ml/counts/n",
                format!("{n} lines px {px} from {from}"),
                plain(vec![o]),
                &[0.5],
            ));
        }
    }
    // The title's own examples: descenders only, ascenders only, accents, digits, punctuation only.
    for (name, text) in [
        ("descenders", "gjpqy\npqy\ngg"),
        ("ascenders", "ABDEHKLT\nHIKM\nl1!|"),
        ("accents", "Åg\nÉÈ\nÅÉÈ ÀÂÔ\nÜß"),
        ("digits", "0123456789\n9876543210\n1\n007"),
        ("punctuation", "...\n---\n'''\n\"\"\n,;:!?\n()[]{}\n@#$%&*"),
        ("one-glyph-each", "A\nj\n.\n-\n_\n|"),
        ("leading-trailing-spaces", "  Name  \n   Role\nTrail   \n x"),
        ("wide-narrow", "WWWWWWWWWW\ni\nWWWWWWWWWW\nl"),
        ("combining", "e\u{301}a\u{308}\nHg\no\u{302}x"),
    ] {
        for px in [17.0, 29.0] {
            cases.push(stills(
                "ml/counts/content",
                format!("{name} px {px}"),
                plain(vec![title(text, 0.0, 2.0, px, 360.0, (0.5, 0.5))]),
                &[0.5],
            ));
        }
    }
    let fails = judge_stills(&cases);
    finish("counts, sizes and content", "ml/counts/n", fails.clone(), 21);
    finish("content", "ml/counts/content", fails, 10);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_every_pixel_size_and_every_quarter_pixel_phase() {
    // px 11..=40 (size = px / 360, so the engine's `round(360 * size)` is px), a title of three lines (odd count: the middle line
    // sits on the position, the others a pitch off) and two lines (an even count: half a pitch off), so that the offset takes
    // every fractional part and the pitch every parity; and a position whose fractional pixel takes every phase.
    let mut cases = Vec::new();
    for px in 11..=40u32 {
        let px = f64::from(px);
        cases.push(stills(
            "ml/px/size",
            format!("three px {px}"),
            plain(vec![title("Åg\npqy\nÉÈ H", 0.0, 2.0, px, 360.0, (0.5, 0.5))]),
            &[0.5],
        ));
        cases.push(stills(
            "ml/px/size",
            format!("two px {px}"),
            plain(vec![title("Hg\nHg", 0.0, 2.0, px, 360.0, (0.5, 0.5))]),
            &[0.5],
        ));
    }
    // h * pos_y lands on every quarter pixel and the neighbours of each (the baseline is truncated to 1/64 and the phase read from it).
    for (i, frac) in [
        0.0, 0.015625, 0.1, 0.2, 0.25, 0.3, 0.4999, 0.5, 0.6, 0.7499, 0.75, 0.8, 0.9, 0.984375, 0.999,
    ]
    .into_iter()
    .enumerate()
    {
        let y = (200.0 + frac) / 360.0;
        cases.push(stills(
            "ml/px/phase",
            format!("y {i} frac {frac}"),
            plain(vec![title("Åg\npqy\nÉÈ H", 0.0, 2.0, 22.0, 360.0, (0.5, y))]),
            &[0.5],
        ));
        let x = (320.0 + frac) / 640.0;
        cases.push(stills(
            "ml/px/phase",
            format!("x {i} frac {frac}"),
            plain(vec![title("Åg\npqy\nÉÈ H", 0.0, 2.0, 22.0, 360.0, (x, 0.5))]),
            &[0.5],
        ));
    }
    // The smallest and the largest sizes: px 1..=10 (pitch and offset in single pixels), and blocks bigger than the frame.
    for px in [
        1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 48.0, 60.0, 90.0, 120.0, 180.0,
    ] {
        for (name, text) in [("three", "Åg\npqy\nÉÈ H"), ("eight", "1\n2\n3\n4\n5\n6\n7\n8")] {
            cases.push(
                stills(
                    "ml/px/extreme",
                    format!("{name} px {px}"),
                    plain(vec![title(text, 0.0, 2.0, px, 360.0, (0.5, 0.5))]),
                    &[0.5],
                )
                .maybe_blank(),
            );
        }
    }
    let fails = judge_stills(&cases);
    finish("pixel sizes and phases", "ml/px/", fails, 90);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_blank_lines_edges_and_clipping() {
    let mut cases = Vec::new();
    // A blank middle line keeps its slot, however it is blank; blank edges move nothing.
    for (name, text) in [
        ("empty-between", "Top\n\nBottom"),
        ("space-between", "Top\n \nBottom"),
        ("tab-between", "Top\n\t\nBottom"),
        ("nbsp-between", "Top\n\u{a0}\nBottom"),
        ("ideographic-space-between", "Top\n\u{3000}\nBottom"),
        ("three-blank-between", "a\n\n\nb"),
        ("blank-then-blank", "a\n\nb\n\nc"),
        ("blank-slots-fill-eight", "a\n\n\nb\n\n\n\nc"),
        ("leading-blank-lines", "\n\n  \nName\nRole"),
        ("trailing-blank-lines", "Name\nRole\n\n \n"),
        ("both-edges", "\n\nName\n\nRole\n\n"),
        ("one-line-once-trimmed", "\nSolo\n\n"),
        ("only-blank-lines", "\n \n\t\n"),
        ("crlf-and-lf", "a\r\n\r\nb"),
        ("cr-cr", "a\r\rb"),
        ("separators", "a\u{2028}\u{2028}b\u{2029}c"),
        ("zero-width-between", "a\n\u{200b}\nb"),
    ] {
        for px in [16.0, 27.0] {
            let case = stills(
                "ml/blank/slots",
                format!("{name} px {px}"),
                plain(vec![title(text, 0.0, 2.0, px, 360.0, (0.43, 0.51))]),
                &[0.5],
            )
            .maybe_blank();
            // A title of nothing but blanks is drawn whole as it was (a tab in it is the plan's refusal) and a line of nothing but a
            // zero-width character is a line `drawtext` draws, with no extent to measure (the render's refusal): as one line they are
            // refused too (the controls below).
            let as_it_was = matches!(name, "only-blank-lines" | "zero-width-between");
            cases.push(if as_it_was { case.refused() } else { case });
        }
    }
    for (name, text) in [
        ("a lone tab", "\t"),
        ("a lone zero-width space", "\u{200b}"),
        ("a lone space", " "),
    ] {
        cases.push(
            stills(
                "ml/blank/control",
                format!("one line: {name}"),
                plain(vec![title(text, 0.0, 2.0, 20.0, 360.0, (0.43, 0.51))]),
                &[0.5],
            )
            .maybe_blank()
            .refused(),
        );
    }
    // Block against and past the edges: lines clipped by the frame on any side.
    for (name, pos) in [
        ("top", (0.5, 0.0)),
        ("just-below-top", (0.5, 0.03)),
        ("bottom", (0.5, 1.0)),
        ("just-above-bottom", (0.5, 0.97)),
        ("left", (0.0, 0.5)),
        ("right", (1.0, 0.5)),
        ("left-edge-plus", (0.02, 0.5)),
        ("right-edge-minus", (0.98, 0.5)),
        ("corner-tl", (0.0, 0.0)),
        ("corner-br", (1.0, 1.0)),
        ("outside-top", (0.5, -0.1)),
        ("outside-bottom", (0.5, 1.1)),
        ("outside-left", (-0.2, 0.5)),
        ("outside-right", (1.2, 0.5)),
        ("far-outside", (3.0, 3.0)),
    ] {
        for px in [14.0, 40.0] {
            cases.push(
                stills(
                    "ml/blank/edge",
                    format!("{name} px {px}"),
                    plain(vec![title("Name\nRole\nCompany Ltd", 0.0, 2.0, px, 360.0, pos)]),
                    &[0.5],
                )
                .maybe_blank(),
            );
        }
    }
    // A line wider than the frame, and one narrower than a glyph.
    cases.push(stills(
        "ml/blank/edge",
        "wider than the frame",
        plain(vec![title(
            "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWW\nshort\nWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
            0.0,
            2.0,
            40.0,
            360.0,
            (0.5, 0.5),
        )]),
        &[0.5],
    ));
    let fails = judge_stills(&cases);
    finish("blank lines, edges and clipping", "ml/blank/", fails, 60);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_delivery_shapes_and_preview_sizes() {
    let mut cases = Vec::new();
    let text = "Åg pqy\nÉÈ 0123\nWide line of text\nx";
    let (a, p, sq, big) = (src360(), src_portrait(), src_square(), src1080());
    // The delivery shapes of the app: 16:9 at three sizes, 9:16, 1:1.
    let shapes: Vec<(&str, Asset, Option<Delivery>, f64)> = vec![
        ("16x9 360", a.clone(), None, 360.0),
        ("16x9 720", src720(), None, 720.0),
        ("16x9 1080", big.clone(), None, 1080.0),
        ("9x16 640", p.clone(), None, 640.0),
        ("1x1 480", sq.clone(), None, 480.0),
        (
            "cover 9x16 from 16x9",
            a.clone(),
            Some(Delivery::new(360, 640, Fit::Cover)),
            640.0,
        ),
        (
            "cover 1x1 from 16x9",
            a.clone(),
            Some(Delivery::new(360, 360, Fit::Cover)),
            360.0,
        ),
        (
            "contain 1x1 from 16x9",
            a.clone(),
            Some(Delivery::new(360, 360, Fit::Contain)),
            360.0,
        ),
        (
            "contain 9x16 from 16x9",
            a.clone(),
            Some(Delivery::new(360, 640, Fit::Contain)),
            640.0,
        ),
    ];
    for (name, asset, format, h) in shapes {
        for size in [0.045, 0.0625, 0.081] {
            let tl = with_text(
                timeline(vec![vec![clip(&asset, 0.0, 0.5, 0.0)]], format.clone()),
                vec![title(text, 0.0, 2.0, (h * size).round(), h, (0.4137, 0.5821))],
            );
            cases.push(stills(
                "ml/shape/delivery",
                format!("{name} size {size}"),
                (tl, vec![asset.clone()]),
                &[0.2],
            ));
        }
    }
    // Previews of a 1920x1080 cut at the widths the page asks for: the frame is the delivery's aspect capped, even sides, and the
    // title is sized by the preview's height. 1002 and 962 give heights of 562 and 540; 854 gives 480; 258 a 145 clamped to 144.
    for width in [1920u32, 1280, 1002, 1000, 962, 854, 642, 640, 482, 480, 320, 258, 202] {
        let tl = with_text(
            timeline(vec![vec![clip(&big, 0.0, 0.5, 0.0)]], None),
            vec![title(
                "Åg pqy\nÉÈ 0123\nline three\nx",
                0.0,
                2.0,
                1.0,
                100.0,
                (0.4137, 0.5821),
            )],
        );
        // size = 0.047: a preview's px = round(h * 0.047) takes every rounding in turn
        let mut tl = tl;
        tl.overlays[0].size = 0.047;
        cases.push(
            stills(
                "ml/shape/preview",
                format!("1080p cut at width {width}"),
                (tl, vec![big.clone()]),
                &[0.2],
            )
            .at_width(width),
        );
    }
    // The same at preview widths of a portrait cut.
    for width in [360u32, 270, 202, 180, 100] {
        let mut tl = with_text(
            timeline(vec![vec![clip(&p, 0.0, 1.0, 0.0)]], None),
            vec![title("Åg pqy\nÉÈ 0123\nline three", 0.0, 2.0, 1.0, 100.0, (0.4137, 0.5821))],
        );
        tl.overlays[0].size = 0.05;
        cases.push(
            stills(
                "ml/shape/preview",
                format!("portrait cut at width {width}"),
                (tl, vec![p.clone()]),
                &[0.2],
            )
            .at_width(width),
        );
    }
    let fails = judge_stills(&cases);
    finish("shapes and previews", "ml/shape/", fails, 20);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_fonts_weight_colour_and_the_picture_under() {
    let mut cases = Vec::new();
    let text = "Åg pqy\nÉÈ 0123\nfi ffi Ay Te";
    // The shipped font, bold in it, installed families (regular and bold), a family with no bold (a thickened border), colours.
    let mut looks: Vec<(String, TextOverlay)> = Vec::new();
    let mut refused_faces: Vec<String> = Vec::new();
    for (name, bold, color, font) in [
        ("default", false, "white", None),
        ("default bold", true, "white", None),
        ("yellow", false, "yellow@0.9", None),
        ("hex bold", true, "#ff6a00", None),
        ("translucent red", false, "red@0.4", None),
        ("black", false, "black", None),
        ("0x with alpha", false, "0x00c0ffa0", None),
    ] {
        let mut o = title(text, 0.0, 2.0, 25.0, 360.0, (0.4137, 0.5821));
        (o.bold, o.color, o.font) = (bold, color.into(), font);
        looks.push((name.into(), o));
    }
    for family in [
        "DejaVu Sans",
        "Liberation Sans",
        "Inter",
        "DejaVu Serif",
        "DejaVu Sans Mono",
        "Gentium",
        "Carlito",
    ] {
        if installed(family).is_none() {
            eprintln!("ML note: {family} is not installed here");
            continue;
        }
        for bold in [false, true] {
            let mut o = title(text, 0.0, 2.0, 23.0, 360.0, (0.4137, 0.5821));
            (o.bold, o.font) = (bold, Some(family.to_string()));
            // The control: the same face, one line. A face the compositor refuses as one line is refused as lines.
            let mut one = o.clone();
            one.text = "Åg pqy ÉÈ 0123 fi ffi Ay Te".into();
            let control = stills(
                "ml/look/control",
                format!("{family} bold {bold} one line"),
                plain(vec![one]),
                &[0.5],
            );
            if matches!(still_frame(&control, 0.5), Out::Refused(..)) {
                eprintln!("ML note: {family} bold {bold} is refused as one line: its lines are refused with it");
                refused_faces.push(format!("{family} bold {bold}"));
            }
            looks.push((format!("{family} bold {bold}"), o));
        }
    }
    if let Some(family) = regular_only_family() {
        for px in [14.0, 26.0] {
            let mut o = title(text, 0.0, 2.0, px, 360.0, (0.5, 0.5));
            (o.bold, o.font) = (true, Some(family.clone()));
            looks.push((format!("{family} synthetic bold {px}"), o));
        }
    }
    for (name, o) in looks {
        let refused = refused_faces.contains(&name);
        let case = stills("ml/look/font", name, plain(vec![o]), &[0.5]);
        cases.push(if refused { case.refused() } else { case });
    }
    // Over every kind of picture the tag and the range can say (a negotiating FFmpeg composites in the picture's matrix; a full-range one
    // may be refused for a still: then it must be refused, and a drawn frame must be exact).
    for which in ["bt709", "bt2020", "170m", "pc", "yuvj"] {
        let a = src_tagged(which);
        let tl = with_text(
            timeline(vec![vec![clip(&a, 0.0, 2.0, 0.0)]], None),
            vec![{
                let mut o = title(text, 0.0, 2.0, 25.0, 360.0, (0.4137, 0.5821));
                o.color = "#ffcc00@0.85".into();
                o
            }],
        );
        let mut case = stills("ml/look/tag", format!("over {which}"), (tl, vec![a]), &[0.5]);
        if matches!(which, "pc" | "yuvj") && policy() != CompositeColorPolicy::FixedBt601 {
            case = case.refused();
        }
        cases.push(case);
    }
    let fails = judge_stills(&cases);
    finish("fonts, weight, colour and tags", "ml/look/", fails, 15);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_titles_over_fades_dissolves_tracks_and_each_other() {
    let mut cases = Vec::new();
    let (a, b, c) = (src360(), src_tagged("bt709"), src720());
    let text = "Åg pqy\nÉÈ 0123\nline three";
    let t3 = |start: f64, end: f64, pos: (f64, f64)| title(text, start, end, 24.0, 360.0, pos);
    // A fade in and out of one clip, at several moments of it.
    {
        let mut one = clip(&a, 0.0, 2.0, 0.0);
        one.fade_in = 0.8;
        one.fade_out = 0.8;
        cases.push(stills(
            "ml/over/clip",
            "fades",
            (
                with_text(timeline(vec![vec![one]], None), vec![t3(0.0, 2.0, (0.41, 0.58))]),
                vec![a.clone()],
            ),
            &[0.1, 0.4, 0.79, 1.0, 1.5, 1.9],
        ));
    }
    // A dissolve, and a dip, between two clips (one tagged BT.709), the title across the cut.
    for (name, kind) in [("dissolve", TransitionKind::Crossfade), ("dip", TransitionKind::DipToBlack)] {
        let out = clip(&a, 0.5, 1.5, 0.0);
        let mut inc = clip(&b, 0.5, 1.5, 1.0);
        inc.transition_in = Some(Transition { kind, duration: 0.6 });
        cases.push(stills(
            "ml/over/clip",
            name,
            (
                with_text(timeline(vec![vec![out, inc]], None), vec![t3(0.0, 2.0, (0.41, 0.58))]),
                vec![a.clone(), b.clone()],
            ),
            &[0.9, 1.1, 1.3, 1.5],
        ));
    }
    // Over a second track: a smaller clip over the first, the title over both.
    {
        let base = clip(&a, 0.0, 2.0, 0.0);
        let mut over = clip(&c, 0.0, 1.0, 0.0);
        over.transform.scale = 0.6;
        over.transform.pos_x = 0.2;
        cases.push(stills(
            "ml/over/clip",
            "second track",
            (
                with_text(timeline(vec![vec![base], vec![over]], None), vec![t3(0.0, 2.0, (0.55, 0.62))]),
                vec![a.clone(), c.clone()],
            ),
            &[0.4],
        ));
    }
    // Two titles at once: a title of lines over another (so that lines of the two overlap), and of different sizes and looks.
    {
        let mut front = title("Front\nof it\nall", 0.5, 2.0, 26.0, 360.0, (0.5, 0.5));
        front.color = "yellow@0.8".into();
        let mut single = title("one line only", 0.0, 2.0, 30.0, 360.0, (0.5, 0.5));
        single.bold = true;
        cases.push(stills(
            "ml/over/two",
            "overlapping blocks",
            plain(vec![
                title("Back\nground\nblock", 0.0, 2.0, 40.0, 360.0, (0.5, 0.5)),
                front.clone(),
            ]),
            &[0.2, 1.0],
        ));
        cases.push(stills(
            "ml/over/two",
            "line over a single",
            plain(vec![single.clone(), front.clone()]),
            &[1.0],
        ));
        cases.push(stills("ml/over/two", "single over lines", plain(vec![front, single]), &[1.0]));
        // Identical lines of two titles at one place (the second blends over the first, translucent).
        let (mut x, mut y) = (
            title("Same\nlines", 0.0, 2.0, 30.0, 360.0, (0.5, 0.5)),
            title("Same\nlines", 0.0, 2.0, 30.0, 360.0, (0.5, 0.5)),
        );
        (x.color, y.color) = ("white@0.5".into(), "red@0.5".into());
        cases.push(stills("ml/over/two", "the same lines twice", plain(vec![x, y]), &[0.5]));
    }
    // A title on the first frame, at the very end, and where it ends (a still takes `start <= t < end`).
    cases.push(stills(
        "ml/over/two",
        "start and end instants",
        plain(vec![title(text, 0.5, 1.0, 24.0, 360.0, (0.5, 0.5))]),
        &[0.5, 0.75, 0.9999],
    ));
    // Keyed position and opacity of a title of lines, sampled by a still.
    for (name, keys) in [
        ("slide and fade", vec![key(0.0, 0.2, 0.3, 0.1), key(1.5, 0.7, 0.6, 1.0)]),
        (
            "off and back",
            vec![key(0.0, 0.5, -0.1, 1.0), key(0.7, 0.5, 0.5, 0.5), key(1.5, 0.5, 1.1, 1.0)],
        ),
    ] {
        let mut o = t3(0.0, 2.0, (0.5, 0.5));
        o.keyframes = keys;
        cases.push(stills("ml/over/keyed", name, plain(vec![o]), &[0.0, 0.37, 0.8, 1.2345, 1.49]).maybe_blank());
    }
    // A title over nothing: a gap in the cut (the frame is RGB and the text is blended in it).
    let fails = judge_stills(&cases);
    finish("over fades, dissolves, tracks and titles", "ml/over/", fails, 25);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_boxed_titles_stay_one_flattened_line() {
    let mut cases = Vec::new();
    for (name, text) in [
        ("two", "Name\nRole"),
        ("crlf", "Name\r\nRole"),
        ("separators", "Name\u{2028}Role\u{2029}Company"),
        ("blank between", "Name\n\nRole"),
        ("edges", "\n\nName\nRole\n\n"),
        ("trailing newline", "Solo\n"),
        ("nine lines", "1\n2\n3\n4\n5\n6\n7\n8\n9"),
    ] {
        for bg in ["black@0.5", "yellow", "#102030@0.8"] {
            let mut o = title(text, 0.0, 2.0, 24.0, 360.0, (0.4137, 0.5821));
            o.bg = Some(bg.into());
            cases.push(stills("ml/box/x", format!("{name} on {bg}"), plain(vec![o]), &[0.5]));
        }
    }
    // A box FFmpeg cannot read is no box: the title is drawn as lines.
    for bg in ["bad:colour", "", "notacolour"] {
        let mut o = title("Name\nRole\nCompany", 0.0, 2.0, 24.0, 360.0, (0.4137, 0.5821));
        o.bg = Some(bg.into());
        cases.push(stills("ml/box/x", format!("unreadable box {bg:?}"), plain(vec![o]), &[0.5]));
    }
    let fails = judge_stills(&cases);
    finish("boxed titles", "ml/box/", fails, 15);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_the_cap_of_eight_lines_and_what_folds() {
    let mut cases = Vec::new();
    let numbered = |n: usize| (1..=n).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    for n in [7usize, 8, 9, 10, 12, 20] {
        for px in [14.0, 22.0] {
            let o = title(&numbered(n), 0.0, 2.0, px, 360.0, (0.5, 0.5));
            cases.push(stills("ml/cap/n", format!("{n} lines px {px}"), plain(vec![o]), &[0.5]).maybe_blank());
        }
    }
    // Folded tails: blanks and spaces in what folds, accents, and a tail that stays under or goes over the 160 characters one line holds.
    let tail = |lines: &str| format!("a\nb\nc\nd\ne\nf\ng\n{lines}");
    for (name, text) in [
        ("blank lines in the tail", tail("h\n\n \ni\n\nj")),
        ("blank at the cap", "a\nb\nc\nd\ne\nf\ng\n\nh\ni".to_string()),
        ("blank before the cap", "a\nb\nc\nd\ne\nf\n\ng\nh\ni".to_string()),
        ("tail with spaces", tail("  h  \n  i  \n  j  ")),
        ("tail of accents", tail("Å\nÉ\nÈ")),
        (
            "tail of 80 characters",
            tail(&format!("{}\n{}", "word ".repeat(8).trim(), "word ".repeat(8).trim())),
        ),
        (
            "tail over 160 characters",
            tail(&format!("{}\n{}", "word ".repeat(20), "word ".repeat(20))),
        ),
    ] {
        let o = title(&text, 0.0, 2.0, 16.0, 360.0, (0.5, 0.5));
        let mut case = stills("ml/cap/n", name, plain(vec![o]), &[0.5]).maybe_blank();
        if name == "tail over 160 characters" {
            case = case.refused();
        }
        cases.push(case);
    }
    // One line of 160 characters is drawn, one of 161 is the plan's refusal, in a title of lines as in a single.
    let l160 = "ab ".repeat(53) + "abc"; // 159 + 3 = 162? keep it exact below
    let exact = |n: usize| l160.chars().take(n).collect::<String>();
    assert!(l160.chars().count() >= 161);
    for (name, n, refused) in [("160", 160usize, false), ("161", 161, true)] {
        let o = title(&format!("{}\nshort", exact(n)), 0.0, 2.0, 5.0, 360.0, (0.5, 0.5));
        let mut case = stills("ml/cap/n", format!("line of {name} characters"), plain(vec![o]), &[0.5]).maybe_blank();
        if refused {
            case = case.refused();
        }
        cases.push(case);
    }
    // Tabs: a refusal the plan can tell; a tab-only line is a blank line and is no tab.
    for (name, text, refused) in [
        ("tab in a line", "Name\tRole\nSecond", true),
        ("tab at the start", "\tIndented\nSecond", true),
        ("tab in the last line", "First\nSecond\tx", true),
        ("tab only line", "First\n\t\nSecond", false),
        ("tabs only lines at the edges", "\t\nFirst\nSecond\n\t\t", false),
    ] {
        let o = title(text, 0.0, 2.0, 24.0, 360.0, (0.5, 0.5));
        let mut case = stills("ml/cap/tab", name, plain(vec![o]), &[0.5]).maybe_blank();
        if refused {
            case = case.refused();
        }
        cases.push(case);
    }
    let fails = judge_stills(&cases);
    finish("cap and folds", "ml/cap/", fails, 20);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_escaping_in_every_line() {
    // Each line goes through the three parsers of `drawtext` on its own: a percent sign, expansion syntax, quotes, colons, backslashes,
    // commas and an apostrophe, on the first, a middle and the last line.
    let mut cases = Vec::new();
    for (name, line) in [
        ("percent", "50% off"),
        ("expansion", "%{pts} and %{n}"),
        ("quotes", "it's \"quoted\""),
        ("colon-comma", "a:b, c;d"),
        ("backslash", "back\\slash \\n \\t"),
        ("brackets", "[x] {y} (z)"),
        ("equals", "a=b:c=d"),
    ] {
        for (where_, text) in [
            ("first", format!("{line}\nplain\nplain")),
            ("middle", format!("plain\n{line}\nplain")),
            ("last", format!("plain\nplain\n{line}")),
        ] {
            cases.push(stills(
                "ml/escape/x",
                format!("{name} {where_}"),
                plain(vec![title(&text, 0.0, 2.0, 22.0, 360.0, (0.5, 0.5))]),
                &[0.5],
            ));
        }
    }
    let fails = judge_stills(&cases);
    finish("escaping", "ml/escape/", fails, 20);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_stills_a_title_over_a_gap_is_blended_in_rgb() {
    // No layer under the title: FFmpeg hands the black base to `drawtext` and on to the PNG as RGB, and so does the compositor.
    let a = src360();
    let tl = with_text(
        timeline(vec![vec![clip(&a, 0.0, 1.0, 1.0)]], None),
        vec![
            title("Åg pqy\nÉÈ 0123\nline three", 0.0, 3.0, 25.0, 360.0, (0.4137, 0.5821)),
            {
                let mut o = title("Back\nup", 0.0, 3.0, 33.0, 360.0, (0.7, 0.3));
                o.color = "red@0.6".into();
                o
            },
        ],
    );
    let assets = vec![a];
    let opts = ExportOptions::default();
    let mut fails = Vec::new();
    for t in [0.2, 0.9] {
        let plan = RenderPlan::at(&tl, &assets, &opts, t, policy()).expect("plan");
        let size = plan.size(u32::MAX);
        let plan = plan.for_render(size);
        let why = reasons_of(&plan, size);
        assert!(why.is_empty(), "the plan refuses a title over a gap: {why:?}");
        let png = common::media_dir("checker-ml-ref").join(format!("gap-{t}.png"));
        kerf_core::export_still(&tl, &assets, &opts, t, &png, ImageFormat::Png, 0).expect("FFmpeg's still");
        let reference = common::ffmpeg(&["-i", png.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"]);
        let _ = std::fs::remove_file(&png);
        let (frame, _) = compositor().render_plan(&plan, size).expect("GPU render");
        let got: Vec<u8> = frame.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let differing = reference.iter().zip(&got).filter(|(a, b)| a != b).count();
        let lit = reference.iter().filter(|v| **v != 0).count();
        eprintln!("ML gap t={t}: {} samples differ of {}, ink {lit}", differing, reference.len());
        count(
            "ml/gap",
            &if differing == 0 {
                Out::Exact(lit)
            } else {
                Out::Off(String::new())
            },
        );
        if differing != 0 || reference.len() != got.len() {
            fails.push(format!("gap @ {t}: {differing} samples differ"));
        }
        if lit == 0 {
            fails.push(format!("gap @ {t}: no title ink"));
        }
    }
    finish("a title over a gap", "ml/gap", fails, 2);
}

// ==== the cases: export frames ==============================================================================================

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_export_static_and_enable_window() {
    let mut cases = Vec::new();
    let text = "Åg pqy\nÉÈ 0123\nline three";
    // Enabled on [0.4, 0.9] of a two second clip at 30 fps: frames 12..=27 (`between` includes the end). Looked at: before, the first,
    // inside, the last, after.
    let on = 12..28u64;
    let looked = vec![0, 11, 12, 13, 20, 26, 27, 28, 45];
    for (name, o) in [
        ("three lines", title(text, 0.4, 0.9, 24.0, 360.0, (0.4137, 0.5821))),
        ("two lines half pixels", title("Hg\nHg", 0.4, 0.9, 25.0, 360.0, (0.5, 0.5))),
        ("blank between", title("Top\n\nBottom", 0.4, 0.9, 27.0, 360.0, (0.5, 0.5))),
        ("eight lines", title(&lines_of(8, 2), 0.4, 0.9, 16.0, 360.0, (0.5, 0.5))),
        (
            "nine lines folded",
            title(
                &(1..=9).map(|i| format!("l{i}")).collect::<Vec<_>>().join("\n"),
                0.4,
                0.9,
                17.0,
                360.0,
                (0.5, 0.5),
            ),
        ),
        ("bold yellow", {
            let mut o = title(text, 0.4, 0.9, 26.0, 360.0, (0.3, 0.6));
            (o.bold, o.color) = (true, "yellow@0.9".into());
            o
        }),
        ("edge top", title(text, 0.4, 0.9, 30.0, 360.0, (0.5, 0.0)).clone()),
        ("edge right", title(text, 0.4, 0.9, 30.0, 360.0, (1.0, 0.5)).clone()),
    ] {
        let edge = name.starts_with("edge");
        cases.push(exports(
            "ml/xs",
            name,
            plain(vec![o]),
            looked.clone(),
            (!edge).then(|| on.clone()),
        ));
    }
    // Boxed: one flattened line.
    let mut boxed = title("Name\nRole", 0.4, 0.9, 24.0, 360.0, (0.5, 0.5));
    boxed.bg = Some("black@0.5".into());
    cases.push(exports(
        "ml/xs",
        "boxed",
        plain(vec![boxed]),
        looked.clone(),
        Some(on.clone()),
    ));
    // Two titles of lines at once with different windows.
    let mut b = title("Front\nof it\nall", 0.6, 1.4, 22.0, 360.0, (0.62, 0.45));
    b.color = "yellow@0.8".into();
    cases.push(exports(
        "ml/xs",
        "two titles",
        plain(vec![title("Back\nground\nblock", 0.2, 1.0, 36.0, 360.0, (0.5, 0.5)), b]),
        vec![5, 6, 17, 18, 25, 30, 41, 42],
        None,
    ));
    // The sizes of the app's shapes, in an export: 720p, 1080p, portrait, square and 25 fps.
    let (hd, fhd, p, sq) = (src720(), src1080(), src_portrait(), src_square());
    for (name, asset, h) in [
        ("720p", hd, 720.0),
        ("1080p", fhd, 1080.0),
        ("portrait", p, 640.0),
        ("square", sq, 480.0),
    ] {
        let secs = if h > 1000.0 { 0.5 } else { 1.0 };
        let tl = with_text(
            timeline(vec![vec![clip(&asset, 0.0, secs, 0.0)]], None),
            vec![title(text, 0.1, 0.4, (h * 0.052_f64).round(), h, (0.4137, 0.5821))],
        );
        cases.push(exports(
            "ml/xs",
            format!("shape {name}"),
            (tl, vec![asset]),
            vec![1, 3, 5, 9, 12, 13, 14],
            Some(3..13),
        ));
    }
    // 25 fps: `between(t,0.4,0.9)` at frames of 40 ms: 10..=22.
    cases.push(
        exports(
            "ml/xs",
            "25 fps",
            plain(vec![title(text, 0.4, 0.9, 24.0, 360.0, (0.4137, 0.5821))]),
            vec![9, 10, 11, 21, 22, 23],
            Some(10..23),
        )
        .at_fps(25.0),
    );
    let fails = judge_exports(&cases);
    finish("static export frames", "ml/xs", fails, 80);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_export_keyed_position_and_opacity() {
    let mut cases = Vec::new();
    let text = "Åg pqy\nÉÈ 0123\nline three";
    let every = |from: u64, to: u64, step: u64| (from..to).step_by(step as usize).collect::<Vec<_>>();
    // Position and opacity keyed on a title of lines: slide, fade, a move through every quarter-pixel phase, off the frame.
    let moves: Vec<(&str, Vec<TextKeyframe>)> = vec![
        ("slide and fade", vec![key(0.0, 0.2, 0.3, 0.1), key(1.2, 0.7, 0.6, 1.0)]),
        (
            "vertical creep",
            vec![key(0.0, 0.5, 0.5, 1.0), key(1.0, 0.5, 0.5 + 3.0 / 360.0, 1.0)],
        ),
        (
            "opacity only",
            vec![
                key(0.0, 0.41, 0.58, 0.0),
                key(0.6, 0.41, 0.58, 1.0),
                key(1.2, 0.41, 0.58, 0.25),
            ],
        ),
        ("through the top", vec![key(0.0, 0.5, -0.2, 1.0), key(1.2, 0.5, 0.5, 1.0)]),
        ("out of the bottom", vec![key(0.0, 0.5, 0.5, 1.0), key(1.2, 0.5, 1.2, 0.6)]),
        ("one key", vec![key(0.3, 0.3, 0.4, 0.5)]),
        (
            "keys at one time",
            vec![
                key(0.0, 0.2, 0.2, 1.0),
                key(0.5, 0.2, 0.2, 1.0),
                key(0.5, 0.8, 0.8, 0.5),
                key(1.2, 0.8, 0.8, 0.5),
            ],
        ),
    ];
    for (name, keys) in moves {
        let mut o = title(text, 0.2, 1.4, 22.0, 360.0, (0.5, 0.5));
        o.keyframes = keys;
        // Frames 6..=42 hold the title (`between(t,0.2,1.4)`); look every third and the edges.
        let mut looked = every(0, 48, 3);
        looked.extend([5, 6, 7, 41, 42, 43]);
        looked.sort_unstable();
        cases.push(exports("ml/xk", name, plain(vec![o]), looked, None));
    }
    // A keyed title with a box (one line) and the 8-line cap, keyed.
    let mut boxed = title("Name\nRole", 0.2, 1.4, 24.0, 360.0, (0.5, 0.5));
    boxed.bg = Some("black@0.5".into());
    boxed.keyframes = vec![key(0.0, 0.3, 0.3, 0.2), key(1.2, 0.6, 0.7, 1.0)];
    cases.push(exports("ml/xk", "boxed keyed", plain(vec![boxed]), every(6, 43, 5), None));
    let mut eight = title(&lines_of(8, 1), 0.2, 1.4, 15.0, 360.0, (0.5, 0.5));
    eight.keyframes = vec![key(0.0, 0.3, 0.4, 0.2), key(1.2, 0.6, 0.6, 1.0)];
    cases.push(exports(
        "ml/xk",
        "eight lines keyed",
        plain(vec![eight]),
        every(6, 43, 6),
        None,
    ));
    let fails = judge_exports(&cases);
    finish("keyed export frames", "ml/xk", fails, 90);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_export_walks_across_quarter_pixel_boundaries() {
    let mut cases = Vec::new();
    // A walk that puts `h * y` and `w * x` on a quarter-pixel boundary at every frame (1 px, a quarter pixel and 1/64 px a frame, at 30
    // fps: a step of `d` pixels a frame is `30 d` pixels a second): the baseline is `(int)(y * 64 + ...)`, so a last-bit difference between
    // FFmpeg's evaluation of the keyed expression and the plan's sample would flip a phase here. The same walk as one line is the control
    // (a flip there is not the lines'). Keyed over [0, 1] seconds from the title's start at 0.2: frames 6..=36.
    for (name, from, to) in [
        ("walk 1 px a frame", (320.0, 180.0), (350.0, 210.0)),
        ("walk a quarter pixel a frame", (320.0, 180.0), (327.5, 187.5)),
        ("walk 1/64 px a frame", (320.0, 180.0), (320.46875, 180.46875)),
        ("walk 3 px a frame", (320.0, 100.0), (410.0, 190.0)),
        ("walk back up 1 px a frame", (320.0, 250.0), (290.0, 220.0)),
    ] {
        for (kind, text) in [
            ("lines", "Åg pqy\nÉÈ 0123\nline three"),
            ("two lines", "Hg\nHg"),
            ("one line", "Åg pqy"),
        ] {
            if kind == "two lines" && !name.starts_with("walk 1 px") && !name.starts_with("walk a quarter") {
                continue;
            }
            let mut o = title(text, 0.2, 1.4, 22.0, 360.0, (0.5, 0.5));
            o.keyframes = vec![
                key(0.0, from.0 / 640.0, from.1 / 360.0, 1.0),
                key(1.0, to.0 / 640.0, to.1 / 360.0, 1.0),
                key(1.2, to.0 / 640.0, to.1 / 360.0, 1.0),
            ];
            let looked: Vec<u64> = (6..=42).step_by(2).collect();
            cases.push(exports(
                "ml/xw",
                format!("{name} ({kind})"),
                plain(vec![o]),
                looked,
                Some(6..43),
            ));
        }
    }
    let fails = judge_exports(&cases);
    finish("walks across quarter-pixel boundaries", "ml/xw", fails, 200);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_export_over_fades_dissolves_dips_and_the_second_track() {
    let mut cases = Vec::new();
    let (a, b, hd) = (src360(), src_tagged("bt709"), src720());
    let text = "Åg pqy\nÉÈ 0123\nline three";
    let t3 = |pos: (f64, f64)| title(text, 0.0, 2.0, 24.0, 360.0, pos);
    {
        let mut one = clip(&a, 0.0, 2.0, 0.0);
        one.fade_in = 0.5;
        one.fade_out = 0.5;
        cases.push(exports(
            "ml/xo",
            "fades",
            (
                with_text(timeline(vec![vec![one]], None), vec![t3((0.41, 0.58))]),
                vec![a.clone()],
            ),
            vec![0, 5, 10, 14, 15, 30, 45, 46, 50, 55, 59],
            Some(0..60),
        ));
    }
    for (name, kind, other) in [
        ("dissolve", TransitionKind::Crossfade, &a),
        ("dissolve to 709", TransitionKind::Crossfade, &b),
        ("dip", TransitionKind::DipToBlack, &a),
    ] {
        let out = clip(&a, 0.5, 1.5, 0.0);
        let mut inc = clip(other, 0.5, 1.5, 1.0);
        inc.transition_in = Some(Transition { kind, duration: 0.6 });
        let mut o = t3((0.41, 0.58));
        o.keyframes = vec![key(0.0, 0.3, 0.4, 1.0), key(2.0, 0.6, 0.6, 1.0)];
        cases.push(exports(
            "ml/xo",
            format!("{name} keyed title"),
            (
                with_text(timeline(vec![vec![out, inc]], None), vec![o]),
                vec![a.clone(), other.clone()],
            ),
            vec![0, 20, 29, 30, 33, 36, 40, 44, 47, 59],
            Some(0..60),
        ));
        let out = clip(&a, 0.5, 1.5, 0.0);
        let mut inc = clip(other, 0.5, 1.5, 1.0);
        inc.transition_in = Some(Transition { kind, duration: 0.6 });
        cases.push(exports(
            "ml/xo",
            format!("{name} static title"),
            (
                with_text(timeline(vec![vec![out, inc]], None), vec![t3((0.41, 0.58))]),
                vec![a.clone(), other.clone()],
            ),
            vec![0, 29, 30, 33, 36, 40, 44, 47, 59],
            Some(0..60),
        ));
    }
    {
        let base = clip(&a, 0.0, 2.0, 0.0);
        let mut over = clip(&hd, 0.0, 1.0, 0.0);
        over.transform.scale = 0.6;
        over.transform.pos_x = 0.2;
        cases.push(exports(
            "ml/xo",
            "second track",
            (
                with_text(timeline(vec![vec![base], vec![over]], None), vec![t3((0.55, 0.62))]),
                vec![a.clone(), hd.clone()],
            ),
            vec![0, 10, 20, 29, 30, 31, 40, 55],
            Some(0..60),
        ));
    }
    // A gap in the cut: the title over nothing in an export frame.
    {
        let first = clip(&a, 0.0, 0.5, 0.0);
        let second = clip(&a, 0.5, 1.0, 1.0);
        cases.push(
            exports(
                "ml/xo",
                "gap",
                (
                    with_text(timeline(vec![vec![first, second]], None), vec![t3((0.41, 0.58))]),
                    vec![a.clone()],
                ),
                vec![0, 10, 14, 15, 20, 29, 30, 35, 44],
                Some(0..45),
            )
            .refusing(15..30),
        );
    }
    let fails = judge_exports(&cases);
    finish("export frames over transitions", "ml/xo", fails, 60);
}

#[test]
#[ignore = "needs ffmpeg and a GPU adapter (lavapipe is enough)"]
fn checker_ml_export_refusals_drawn_as_the_plan_says() {
    // A tab, a long line: refused by the plan whatever else the title holds, in an export frame as in a still.
    let mut cases = Vec::new();
    for (name, text) in [
        ("tab", "Name\tRole\nSecond"),
        ("161", &format!("{}\nshort", "ab ".repeat(54) + "a")),
    ] {
        cases.push(
            exports(
                "ml/xr",
                name,
                plain(vec![title(text, 0.2, 1.0, 5.0, 360.0, (0.5, 0.5))]),
                vec![5, 6, 12, 30],
                None,
            )
            .refused(),
        );
    }
    let fails = judge_exports(&cases);
    finish("export refusals", "ml/xr", fails, 0);
}

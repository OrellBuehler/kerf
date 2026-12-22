//! Checker: files that differ only in the chroma location they are tagged with (the same samples, another `left` / `center`
//! / `topleft` in the VUI) come out alike on every path of the engine that draws a picture. FFmpeg 9.1 resamples chroma
//! from where the tag puts it and the builds before it do not; Kerf takes the tag off the frames ahead of anything that
//! converts them, so no path may show it. No tolerance. Needs the ffmpeg binaries (`--ignored`); `KERF_FFMPEG` /
//! `KERF_FFPROBE` choose the build.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use kerf_core::model::*;
use kerf_core::*;

fn ff(args: &[&str]) -> Vec<u8> {
    let out = Command::new(ffmpeg_path())
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .expect("run ffmpeg");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// A test's own directory for its sources, removed when it passes; the engine's caches are shared (the cache dir is set once).
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("checker-chroma-tags");
        static CACHE: OnceLock<()> = OnceLock::new();
        CACHE.get_or_init(|| {
            assert!(
                kerf_core::paths::set_cache_dir(root.join("cache")),
                "the cache dir was set already"
            );
        });
        let dir = root.join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: String) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn stem(path: &Path) -> &str {
    path.file_stem().unwrap().to_str().unwrap()
}

/// `samples` named `loc` (`chroma_sample_loc_type`) and turned by `degrees` without re-encoding it.
fn tagged(dir: &Scratch, samples: &Path, loc: u8, degrees: i32) -> PathBuf {
    let at = dir.file(format!("{}-at{loc}.mp4", stem(samples)));
    if !at.exists() {
        ff(&[
            "-i",
            text(samples),
            "-c",
            "copy",
            "-bsf:v",
            &format!("h264_metadata=chroma_sample_loc_type={loc}"),
            text(&at),
        ]);
    }
    if degrees == 0 {
        return at;
    }
    let turned = dir.file(format!("{}-turned{degrees}.mp4", stem(&at)));
    if !turned.exists() {
        ff(&[
            "-display_rotation",
            &degrees.to_string(),
            "-i",
            text(&at),
            "-c",
            "copy",
            text(&turned),
        ]);
    }
    turned
}

/// Lossless H.264 of `pix`, 128x72, 8 frames at 10 fps.
fn samples(dir: &Scratch, name: &str, pix: &str, lavfi: &str) -> PathBuf {
    let path = dir.file(format!("{name}-{pix}.mp4"));
    if !path.exists() {
        ff(&[
            "-f",
            "lavfi",
            "-i",
            lavfi,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-qp",
            "0",
            "-g",
            "4",
            "-pix_fmt",
            pix,
            text(&path),
        ]);
    }
    path
}

fn timeline(tracks: Vec<Vec<Clip>>) -> Timeline {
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
        format: None,
        master: Default::default(),
        thumbnails: Vec::new(),
    }
}

/// What the composite of `tl` looks like on each route: the still's planes, the still's JPEG, the export's frames, the stream's frames.
fn composite(dir: &Scratch, tl: &Timeline, assets: &[Asset]) -> Vec<(String, Vec<u8>)> {
    let opts = ExportOptions::default();
    let mut out = Vec::new();
    for t in [0.0, 0.3] {
        let (_, _, planes) = timeline_frame_yuv_cancellable(tl, assets, &opts, t, u32::MAX, &|| false).expect("still planes");
        out.push((format!("still planes @{t}"), planes));
    }
    let jpeg = Project::composite_timeline_frame(tl, assets, 0.3, u32::MAX, 2).expect("still JPEG");
    out.push(("still JPEG".into(), jpeg));

    let file = dir.file(format!("export-{}.mkv", uuid::Uuid::new_v4()));
    let lossless = ExportOptions {
        container: Container::Mkv,
        video_codec: Some("libx264".into()),
        rate_control: RateControl::Lossless,
        ..opts
    };
    render_with(tl, assets, &file, &lossless).expect("export");
    out.push(("export frames".into(), ff(&["-i", text(&file), "-f", "rawvideo", "pipe:1"])));
    std::fs::remove_file(&file).unwrap();

    let mut frames = Vec::new();
    let request = PlaybackRequest {
        fps: Some(10.0),
        max_width: None,
    };
    stream_preview_with(tl, assets, 0.0, request, &mut |f| {
        frames.extend(f.jpeg);
        true
    })
    .expect("stream");
    out.push(("stream JPEGs".into(), frames));
    out
}

/// Every picture the engine reads out of `path` alone, the proxy made of it included.
fn drawn(dir: &Scratch, path: &Path) -> Vec<(String, Vec<u8>)> {
    let asset = Project::probe_asset(path).expect("probe");
    let assets = std::slice::from_ref(&asset);
    let mut out = composite(dir, &timeline(vec![vec![Clip::new(asset.id, 0.0, 0.8, 0.0)]]), assets);

    let mut pip = Clip::new(asset.id, 0.0, 0.8, 0.0);
    pip.transform.scale = 0.5;
    pip.transform.pos_x = 0.25;
    let over = timeline(vec![vec![Clip::new(asset.id, 0.0, 0.8, 0.0)], vec![pip]]);
    out.extend(
        composite(dir, &over, assets)
            .into_iter()
            .map(|(n, b)| (format!("over itself: {n}"), b)),
    );

    out.push((
        "frame_jpeg".into(),
        Project::decode_preview_frame(&asset, 0.3, 640, 2, true).expect("frame"),
    ));
    let (sheet, _) = Project::decode_contact_sheet(&asset, None, None, 3, 1, 64, 4).expect("contact sheet");
    out.push(("contact sheet".into(), sheet));
    let strip = filmstrip_for(&asset, || None).expect("filmstrip");
    out.push((
        "filmstrip".into(),
        strip.sheets.iter().flat_map(|s| s.jpeg.iter().copied()).collect(),
    ));

    let proxy = generate_proxy(path, 960).expect("proxy");
    out.push(("proxy".into(), ff(&["-i", text(&proxy), "-f", "rawvideo", "pipe:1"])));
    out.push((
        "frame_jpeg of the proxy".into(),
        Project::decode_preview_frame(&asset, 0.3, 640, 2, true).expect("frame"),
    ));
    out
}

/// The paths of `b` that are not `a`'s, each with how many bytes differ.
fn differences(a: &[(String, Vec<u8>)], b: &[(String, Vec<u8>)]) -> Vec<String> {
    a.iter()
        .zip(b)
        .filter(|((_, x), (_, y))| x != y)
        .map(|((name, x), (_, y))| {
            let n = x.iter().zip(y).filter(|(p, q)| p != q).count();
            format!(
                "{name}: {n} of {} bytes (lengths {} and {})",
                x.len().min(y.len()),
                x.len(),
                y.len()
            )
        })
        .collect()
}

/// A plain conversion of a `left` file and a `center` one differs on a build the engine resets for, so the cases below can
/// fail; and it does not where the engine leaves the argv alone.
fn assert_the_build_reads_the_tag_as_the_engine_says(dir: &Scratch, samples: &Path) {
    let convert = |p: &Path| {
        ff(&[
            "-i",
            text(p),
            "-vf",
            "scale,format=yuv444p",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
    };
    let differ = convert(&tagged(dir, samples, 0, 0)) != convert(&tagged(dir, samples, 1, 0));
    assert_eq!(
        differ,
        !chroma_reset().is_empty(),
        "the tag is read by this build, and the engine's probe says otherwise"
    );
}

fn check(dir: &Scratch, pix: &str, turns: &[i32]) {
    let base = samples(dir, "card", pix, "testsrc2=size=128x72:rate=10:duration=0.8");
    let mut failures = Vec::new();
    for &degrees in turns {
        // `center` (1) is what every build before 9.1 takes any picture for.
        let reference = drawn(dir, &tagged(dir, &base, 1, degrees));
        for loc in [0u8, 2, 5] {
            let got = drawn(dir, &tagged(dir, &base, loc, degrees));
            for d in differences(&reference, &got) {
                failures.push(format!("{pix} turned {degrees}, chroma_sample_loc_type {loc} against 1: {d}"));
            }
        }
    }
    assert!(failures.is_empty(), "the tag shows:\n{}", failures.join("\n"));
}

#[test]
#[ignore = "needs ffmpeg"]
fn the_chroma_tag_of_420_footage_shows_on_no_path() {
    let dir = Scratch::new("420");
    let base = samples(&dir, "card", "yuv420p", "testsrc2=size=128x72:rate=10:duration=0.8");
    assert_the_build_reads_the_tag_as_the_engine_says(&dir, &base);
    check(&dir, "yuv420p", &[0, 90, 180]);
    check(&dir, "yuv420p10le", &[0, 270]);
}

#[test]
#[ignore = "needs ffmpeg"]
fn the_chroma_tag_of_unturned_422_and_444_footage_shows_on_no_path() {
    let dir = Scratch::new("422-444");
    check(&dir, "yuv422p", &[0, 180]);
    check(&dir, "yuv422p10le", &[0]);
    check(&dir, "yuv444p", &[0, 90]);
}

/// Holds the still of `asset` alone to the export's own frame at 0 and 0.3 s, to the sample of every plane.
fn assert_the_still_is_the_exports_frame(dir: &Scratch, asset: &Asset, name: &str) {
    let tl = timeline(vec![vec![Clip::new(asset.id, 0.0, 0.8, 0.0)]]);
    let assets = std::slice::from_ref(asset);
    let file = dir.file(format!("lossless-{}.mkv", uuid::Uuid::new_v4()));
    let lossless = ExportOptions {
        container: Container::Mkv,
        video_codec: Some("libx264".into()),
        rate_control: RateControl::Lossless,
        ..ExportOptions::default()
    };
    render_with(&tl, assets, &file, &lossless).expect("export");
    for (t, frame) in [(0.0, 0), (0.3, 3)] {
        let (_, _, still) =
            timeline_frame_yuv_cancellable(&tl, assets, &ExportOptions::default(), t, u32::MAX, &|| false).expect("still");
        // (The engine's own reset: an FFmpeg without the option would fail on the filter spelled out.)
        let vf = format!("select=eq(n\\,{frame}),{}scale,format=yuv444p", chroma_reset());
        let exported = ff(&["-i", text(&file), "-vf", &vf, "-frames:v", "1", "-f", "rawvideo", "pipe:1"]);
        let n = still.iter().zip(&exported).filter(|(a, b)| a != b).count();
        assert!(
            still.len() == exported.len() && n == 0,
            "{name} @{t}: {n} of {} samples differ (lengths {} and {})",
            still.len(),
            still.len(),
            exported.len()
        );
    }
    std::fs::remove_file(&file).unwrap();
}

/// FFmpeg's autorotate turns a quarter turn with `transpose`, which takes no 4:2:2: it converts the picture ahead of the
/// head of Kerf's chain, so a reset there is too late and a build that honours the tag draws `left` and `topleft` footage
/// otherwise than the builds before it (accepted). What holds on every build is that Kerf's own paths agree.
#[test]
#[ignore = "needs ffmpeg"]
fn the_still_of_turned_422_footage_is_the_exports_frame_whatever_the_tag() {
    let dir = Scratch::new("422-turned");
    for pix in ["yuv422p", "yuv422p10le"] {
        let base = samples(&dir, "card", pix, "testsrc2=size=128x72:rate=10:duration=0.8");
        for degrees in [90, 270] {
            for loc in [0u8, 1, 2] {
                let asset = Project::probe_asset(&tagged(&dir, &base, loc, degrees)).expect("probe");
                assert_the_still_is_the_exports_frame(&dir, &asset, &format!("{pix} turned {degrees}, loc {loc}"));
            }
        }
    }
    if chroma_reset().is_empty() {
        check(&dir, "yuv422p", &[90, 270]);
        check(&dir, "yuv422p10le", &[90, 270]);
    }
}

/// Two sources tagged differently in one graph (a crossfade, then the second alone) against the same pictures both `center`.
#[test]
#[ignore = "needs ffmpeg"]
fn sources_tagged_differently_in_one_graph_are_drawn_as_centred_ones() {
    let dir = Scratch::new("mixed");
    let a = samples(&dir, "card", "yuv420p", "testsrc2=size=128x72:rate=10:duration=0.8");
    let b = samples(&dir, "bars", "yuv420p", "smptehdbars=size=128x72:rate=10:duration=0.8");
    let graph = |locs: (u8, u8)| {
        let a = Project::probe_asset(&tagged(&dir, &a, locs.0, 0)).expect("probe");
        let b = Project::probe_asset(&tagged(&dir, &b, locs.1, 0)).expect("probe");
        let mut incoming = Clip::new(b.id, 0.0, 0.8, 0.4);
        incoming.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration: 0.4,
        });
        composite(&dir, &timeline(vec![vec![Clip::new(a.id, 0.0, 0.8, 0.0), incoming]]), &[a, b])
    };
    let centred = graph((1, 1));
    for locs in [(0, 2), (2, 0), (5, 0)] {
        let found = differences(&centred, &graph(locs));
        assert!(found.is_empty(), "locs {locs:?}:\n{}", found.join("\n"));
    }
}

/// A tone map (`zscale`) reads the tag on every build, and it sits behind the engine's reset: where the engine takes tags off
/// frames at all, the still of an HDR cut is the export's frame whatever the tag. (Where it does not, an HDR `center` or
/// `topleft` source is tone-mapped from the tag in the still and without it in the export: FFmpeg's `scale` drops it there.)
#[test]
#[ignore = "needs ffmpeg with zscale"]
fn the_still_of_an_hdr_cut_is_the_exports_frame_whatever_the_tag() {
    let dir = Scratch::new("hdr");
    let base = dir.file("hdr.mp4".into());
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=128x72:rate=10:duration=0.8",
        "-vf",
        "format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-qp",
        "0",
        "-pix_fmt",
        "yuv420p10le",
        text(&base),
    ]);
    let tags: &[u8] = if chroma_reset().is_empty() { &[0] } else { &[0, 1, 2] };
    for &loc in tags {
        let path = dir.file(format!("hdr-at{loc}.mp4"));
        let bsf = format!(
            "h264_metadata=chroma_sample_loc_type={loc}:colour_primaries=9:transfer_characteristics=18:matrix_coefficients=9"
        );
        ff(&["-i", text(&base), "-c", "copy", "-bsf:v", &bsf, text(&path)]);
        let asset = Project::probe_asset(&path).expect("probe");
        assert!(asset.hdr().is_some(), "the source is not HDR to the engine");
        assert_the_still_is_the_exports_frame(&dir, &asset, &format!("HDR loc {loc}"));
    }
}

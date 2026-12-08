//! A title of several lines in the graphs: the argv, and — the `#[ignore]`d half, which drives the real
//! `ffmpeg` — what that argv draws.
//!
//! `drawtext` draws one line, so a title of several is a chain of them, one per line, each placed by its
//! baseline from the font's pixel size (`model::title_lines`). The renders hold what no string can: that
//! the baselines land where the numbers say on whichever FFmpeg runs this (4.4 truncates a position, 6.1 and
//! 9.0 draw at quarter pixels), that the pitch between two lines is exactly the pitch, that the still and the
//! export draw the same picture of it at every preview size, and that a title with a box is the one line it was.
//!
//! `cargo test -p kerf-core --no-default-features -- --ignored title_lines`

use std::path::{Path, PathBuf};

use super::rendered::{export_frames_sized, scratch};
use super::*;
use crate::engine::test_support::{make_clip, single, test_asset, video_stream, StatusBounded};
use crate::model::{Asset, TextKeyframe, TextOverlay};
use crate::render_plan::{CompositeColorPolicy, RenderPlan};

fn title(text: &str) -> TextOverlay {
    TextOverlay::new(text, 0.0, 3.0)
}

/// The still's chain for `o` on a frame `h` high, with the font pinned so the string holds no machine's path.
fn still(o: &TextOverlay, h: u32) -> String {
    crate::fonts::with_pinned_default_font(|| drawtext_still(o, h, 1.0))
}

fn export(o: &TextOverlay, h: u32) -> String {
    let fmt = ExportFormat {
        height: h,
        ..ExportFormat::default()
    };
    crate::fonts::with_pinned_default_font(|| drawtext_export(o, &fmt))
}

/// The `y=` of each `drawtext` in a chain.
fn ys(chain: &str) -> Vec<String> {
    chain
        .split(",drawtext=")
        .map(|d| d.split(":y=").nth(1).unwrap().split(':').next().unwrap().to_string())
        .collect()
}

#[test]
fn a_title_of_one_line_is_the_drawtext_it_always_was() {
    for text in ["Hello", "  padded  ", "", "50% off: it's", "a\tb"] {
        let o = title(text);
        let chain = still(&o, 1080);
        assert_eq!(chain.matches("drawtext=").count(), 1, "{chain}");
        assert!(chain.contains(":x=(w*0.5-text_w/2):y=(h*0.82-text_h/2)"), "{chain}");
        assert!(!chain.contains("ascent"), "{chain}");
        assert!(export(&o, 1080).ends_with(":x=(w*0.5-text_w/2):y=(h*0.82-text_h/2):enable='between(t,0,3)'"));
    }
    // A break at either end leaves one line: it is that line.
    for text in ["Name\n", "\n\nName", "Name\r\n  \n"] {
        let chain = still(&title(text), 1080);
        assert_eq!(chain, still(&title("Name"), 1080), "{text:?}");
    }
}

#[test]
fn two_lines_are_two_drawtexts_in_one_chain_each_placed_by_its_baseline() {
    // 1080 high at 6 %: a 65 px font, a 78 px pitch, the baselines 39 px either side of the position and 0.35 em down.
    let chain = still(&title("Name\nRole"), 1080);
    assert_eq!(chain.matches("drawtext=").count(), 2, "{chain}");
    assert!(chain.contains("text='Name'") && chain.contains("text='Role'"), "{chain}");
    assert_eq!(ys(&chain), ["(h*0.82-16.25-ascent)", "(h*0.82+61.75-ascent)"], "{chain}");
    assert_eq!(
        chain.matches(":x=(w*0.5-text_w/2):").count(),
        2,
        "each line is centred on the position: {chain}"
    );
    // The export is the same chain, gated to the title's life.
    let exported = export(&title("Name\nRole"), 1080);
    assert_eq!(ys(&exported.replace(":enable='between(t,0,3)'", "")), ys(&chain));
    assert_eq!(exported.matches(":enable='between(t,0,3)'").count(), 2, "{exported}");
    // Three lines, a blank one between: the slots hold, the blank draws nothing.
    let chain = still(&title("A\n\nB"), 1080);
    assert_eq!(ys(&chain), ["(h*0.82-55.25-ascent)", "(h*0.82+100.75-ascent)"], "{chain}");
}

#[test]
fn every_break_is_a_break_and_the_slots_do_not_depend_on_which() {
    let want = still(&title("Name\nRole"), 540);
    for broken in [
        "Name\rRole",
        "Name\r\nRole",
        "Name\u{2028}Role",
        "Name\u{2029}Role",
        "\nName\nRole\n\n",
    ] {
        assert_eq!(still(&title(broken), 540), want, "{broken:?}");
    }
}

#[test]
fn a_title_with_a_box_is_one_line_with_its_breaks_the_spaces_they_were() {
    let mut boxed = title("Name\nRole");
    boxed.bg = Some("black@0.5".into());
    let mut flat = title("Name Role");
    flat.bg = Some("black@0.5".into());
    assert_eq!(still(&boxed, 1080), still(&flat, 1080));
    assert_eq!(export(&boxed, 1080), export(&flat, 1080));
    assert_eq!(still(&boxed, 1080).matches("drawtext=").count(), 1);
    // A box FFmpeg cannot read is no box: the title is lines.
    boxed.bg = Some("not a colour".into());
    assert_eq!(still(&boxed, 1080).matches("drawtext=").count(), 2);
}

#[test]
fn a_moving_title_repeats_its_quoted_expressions_on_every_line() {
    let mut o = title("Name\nRole");
    o.keyframes = vec![
        TextKeyframe {
            time: 0.0,
            pos_x: 0.2,
            pos_y: 0.3,
            opacity: 0.2,
        },
        TextKeyframe {
            time: 2.0,
            pos_x: 0.8,
            pos_y: 0.6,
            opacity: 1.0,
        },
    ];
    let chain = export(&o, 1080);
    let draws: Vec<&str> = chain.split(",drawtext=").collect();
    assert_eq!(draws.len(), 2, "{chain}");
    let (a, b) = (draws[0], draws[1]);
    for d in [a, b] {
        // Quoted: every one holds commas.
        assert!(
            d.contains(":x='(w*(") && d.contains(":y='(h*(") && d.contains(":alpha='"),
            "{d}"
        );
        assert!(d.contains("-ascent)'"), "{d}");
    }
    let alpha = |d: &str| d.split(":alpha='").nth(1).unwrap().split('\'').next().unwrap().to_string();
    assert_eq!(alpha(a), alpha(b), "one opacity for the title");
    assert!(a.contains("-16.25-ascent)'") && b.contains("+61.75-ascent)'"), "{chain}");
    // The still samples the same poses to numbers.
    let at = crate::fonts::with_pinned_default_font(|| drawtext_still(&o, 1080, 1.0));
    let at = ys(&at);
    assert!(at[0].starts_with("(h*0.4") && at[0].ends_with("-16.25-ascent)"), "{at:?}");
    assert!(at[1].starts_with("(h*0.4") && at[1].ends_with("+61.75-ascent)"), "{at:?}");
}

#[test]
fn more_lines_than_a_title_draws_fold_into_the_last_and_the_graph_stays_bounded() {
    let text = (1..=20).map(|i| format!("line{i}")).collect::<Vec<_>>().join("\n");
    let chain = still(&title(&text), 1080);
    assert_eq!(chain.matches("drawtext=").count(), crate::MAX_TITLE_LINES, "{chain}");
    assert!(
        chain.contains("text='line8 line9 line10"),
        "what is over is not lost: {chain}"
    );
}

#[test]
fn a_plan_holds_a_text_per_line_that_is_the_still_s_chain() {
    let asset = test_asset(vec![video_stream(1920, 1080, 30.0)]);
    let assets = vec![asset.clone()];
    let mut tl = single(vec![make_clip(asset.id, 0.0, 10.0, 0.0)]);
    let mut boxed = title("Name\nRole");
    boxed.bg = Some("black@0.5".into());
    tl.overlays = vec![title("A\nB\n\nD"), title("One"), boxed];
    let plan = crate::fonts::with_pinned_default_font(|| {
        RenderPlan::at(&tl, &assets, &ExportOptions::default(), 1.0, CompositeColorPolicy::FixedBt601).unwrap()
    });
    let slots: Vec<Option<(u32, u32)>> = plan.overlays.iter().map(|t| t.line.map(|l| (l.index, l.count))).collect();
    assert_eq!(
        slots,
        [Some((0, 4)), Some((1, 4)), Some((3, 4)), None, None],
        "a title with a box is one text"
    );
    assert_eq!(
        plan.overlays[4].text, "Name\nRole",
        "the plan holds the text; the draw flattens it"
    );
    for overlay in &tl.overlays {
        let chain: Vec<String> = plan
            .overlays
            .iter()
            .filter(|t| t.id == overlay.id)
            .map(|t| text_still_filter(t, 1080))
            .collect();
        assert_eq!(
            chain.join(","),
            crate::fonts::with_pinned_default_font(|| drawtext_still(overlay, 1080, 1.0))
        );
    }
    // The rasteriser draws a line where the still does.
    let graph = text_raster_graph(&plan.overlays[1], (1920, 1080));
    assert!(
        graph.filter_complex.contains(":y=(h*0.82-16.25-ascent)"),
        "{}",
        graph.filter_complex
    );
    assert!(graph.filter_complex.contains("-ascent)"), "{}", graph.filter_complex);
}

// ---- through the real ffmpeg ------------------------------------------------------------------------

const FPS: f64 = 30.0;
const CANVASES: [(u32, u32); 3] = [(160, 90), (256, 144), (384, 216)];

/// A lossless dark clip of `w` x `h`, three seconds long.
fn background(dir: &Path, w: u32, h: u32) -> Asset {
    let path: PathBuf = dir.join(format!("bg-{w}x{h}.mp4"));
    if !path.exists() {
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("color=c=0x303030:s={w}x{h}:r=30:d=3"))
            .args(["-c:v", "libx264", "-crf", "0", "-g", "1", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success());
    }
    let mut asset = test_asset(vec![video_stream(w, h, 30.0)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.duration = 3.0;
    asset
}

fn cut(bg: &Asset, overlays: Vec<TextOverlay>) -> Timeline {
    let mut tl = single(vec![make_clip(bg.id, 0.0, 3.0, 0.0)]);
    tl.overlays = overlays;
    tl
}

fn options((w, h): (u32, u32)) -> ExportOptions {
    ExportOptions {
        resolution: Some((w, h)),
        fps: Some(FPS),
        ..ExportOptions::default()
    }
}

/// The frame of the export at `t` seconds (rgb24).
fn export_at(tl: &Timeline, assets: &[Asset], (w, h): (u32, u32), t: f64, dir: &Path, tag: &str) -> Vec<u8> {
    let frames = export_frames_sized(tl, assets, FPS, (w, h), dir, tag);
    frames[(t * FPS).round() as usize].clone()
}

/// The scrubbed still of `tl` at `t` (rgb24), the way a preview draws it.
fn still_at(tl: &Timeline, assets: &[Asset], (w, h): (u32, u32), t: f64) -> Vec<u8> {
    let out = run_still(tl, assets, &options((w, h)), t, w, None, &StillOutput::RgbPipe, &|| false).unwrap();
    assert_eq!(out.len(), (w * h * 3) as usize);
    out
}

/// The rows a line of text is drawn on, from the top: `(first, last)` of each run of rows with something bright in it.
fn bands(frame: &[u8], w: u32, h: u32) -> Vec<(u32, u32)> {
    let bright = |y: u32| (0..w).any(|x| frame[((y * w + x) * 3) as usize] > 160);
    let mut out: Vec<(u32, u32)> = Vec::new();
    for y in 0..h {
        if bright(y) {
            match out.last_mut() {
                Some(last) if last.1 + 1 == y => last.1 = y,
                _ => out.push((y, y)),
            }
        }
    }
    out
}

/// The columns the bright pixels of rows `first..=last` span.
fn span(frame: &[u8], w: u32, (first, last): (u32, u32)) -> (u32, u32) {
    let cols: Vec<u32> = (0..w)
        .filter(|&x| (first..=last).any(|y| frame[((y * w + x) * 3) as usize] > 160))
        .collect();
    (*cols.first().unwrap(), *cols.last().unwrap())
}

/// A title drawn in the shipped font at a size every canvas rounds to a whole number of pixels.
fn made(text: &str, size: f64) -> TextOverlay {
    let mut o = title(text);
    o.size = size;
    o.pos_y = 0.5;
    o.bold = false;
    o
}

#[test]
#[ignore = "drives the real ffmpeg"]
fn title_lines_sit_on_the_baselines_the_numbers_say_at_the_pitch_whatever_the_build() {
    let dir = scratch("title-lines-baselines");
    for canvas in CANVASES {
        let (w, h) = canvas;
        let bg = background(&dir, w, h);
        for n in 1..=4u32 {
            // `H` has a flat top and a flat foot, no overshoot: the foot of its row is the baseline.
            let text = vec!["HHHH"; n as usize].join("\n");
            let o = made(&text, 0.12);
            let tl = cut(&bg, vec![o.clone()]);
            let frame = still_at(&tl, std::slice::from_ref(&bg), canvas, 1.0);
            let found = bands(&frame, w, h);
            assert_eq!(found.len(), n as usize, "{n} lines at {w}x{h}: {found:?}");
            let px = crate::text_px(f64::from(h), o.size);
            let pitch = crate::line_pitch(px);
            for (i, (first, last)) in found.iter().enumerate() {
                let baseline = f64::from(last + 1);
                if n > 1 {
                    let expected = f64::from(h) * o.pos_y
                        + crate::line_offset(
                            crate::TextLine {
                                index: i as u32,
                                count: n,
                            },
                            px,
                        );
                    // 4.4 truncates the position to a whole pixel, 6.1 and 9.0 draw at the quarter.
                    assert!(
                        (baseline - expected).abs() < 1.0,
                        "{n} lines at {w}x{h}, line {i}: baseline {baseline}, the numbers say {expected}"
                    );
                }
                if i > 0 {
                    let before = f64::from(found[i - 1].1 + 1);
                    assert_eq!(
                        baseline - before,
                        pitch,
                        "{n} lines at {w}x{h}: the pitch between lines {} and {i}",
                        i - 1
                    );
                }
                let (left, right) = span(&frame, w, (*first, *last));
                let middle = f64::from(left + right) / 2.0 + 0.5;
                assert!(
                    (middle - f64::from(w) / 2.0).abs() <= 1.5,
                    "line {i} of {n} at {w}x{h} is centred on x: {middle}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "drives the real ffmpeg"]
fn a_title_of_several_lines_is_the_same_picture_in_the_still_and_the_export_at_every_size() {
    let dir = scratch("title-lines-frames");
    let moving = |text: &str| {
        let mut o = made(text, 0.12);
        o.keyframes = vec![
            TextKeyframe {
                time: 0.0,
                pos_x: 0.25,
                pos_y: 0.25,
                opacity: 0.5,
            },
            TextKeyframe {
                time: 2.0,
                pos_x: 0.75,
                pos_y: 0.75,
                opacity: 1.0,
            },
        ];
        o
    };
    for canvas in CANVASES {
        let (w, h) = canvas;
        let bg = background(&dir, w, h);
        let assets = [bg.clone()];
        for (name, o) in [
            ("one", made("Name", 0.12)),
            ("two", made("Name\nRole", 0.12)),
            ("three", made("Name\nRole\nCompany", 0.12)),
            ("blank", made("Name\n\nCompany", 0.12)),
            // Text that is more than one byte a character. FFmpeg 6.1.1's `measure_text` is said to take a character
            // count for a byte length, so a line of it is where a build's own measure (`text_w` here centres it) and the
            // still and the export reading it alike are held to one picture.
            ("accents", made("\u{dc}n\u{ef}c\u{f6}d\u{e9}\n\u{c5}g", 0.12)),
            ("cjk", made("\u{65e5}\u{672c}\u{8a9e}\n\u{30c6}\u{30b9}\u{30c8}", 0.12)),
            (
                "mixed-scripts",
                made("Caf\u{e9}\n\u{65e5}\u{672c}\u{8a9e}\n\u{c5}g \u{434}\u{43f}", 0.12),
            ),
            ("two-moving", moving("Name\nRole")),
            ("two-bold", {
                let mut o = made("Name\nRole", 0.12);
                o.bold = true;
                o
            }),
        ] {
            let tl = cut(&bg, vec![o]);
            let t = 1.0;
            let exported = export_at(&tl, &assets, canvas, t, &dir, &format!("{name}-{w}"));
            let scrubbed = still_at(&tl, &assets, canvas, t);
            let wrong = exported.iter().zip(&scrubbed).filter(|(a, b)| a != b).count();
            assert_eq!(
                wrong, 0,
                "{name} at {w}x{h}: {wrong} samples of the still are not the export's"
            );
            // The title is drawn: it differs from the same cut without it.
            let plain = still_at(&cut(&bg, Vec::new()), &assets, canvas, t);
            assert_ne!(plain, scrubbed, "{name} at {w}x{h} drew nothing");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "drives the real ffmpeg"]
fn a_title_with_a_box_draws_the_one_line_it_always_did() {
    let dir = scratch("title-lines-boxed");
    let canvas = (256, 144);
    let bg = background(&dir, canvas.0, canvas.1);
    let assets = [bg.clone()];
    let boxed = |text: &str| {
        let mut o = made(text, 0.12);
        o.bg = Some("black@0.5".into());
        o
    };
    let broken = still_at(&cut(&bg, vec![boxed("Name\nRole")]), &assets, canvas, 1.0);
    let flat = still_at(&cut(&bg, vec![boxed("Name Role")]), &assets, canvas, 1.0);
    assert!(broken == flat, "a break in a boxed title is the space it always was");
    let rows = bands(&flat, canvas.0, canvas.1);
    assert_eq!(rows.len(), 1, "one line: {rows:?}");
    // The same words without a box are two lines.
    let lines = still_at(&cut(&bg, vec![made("Name\nRole", 0.12)]), &assets, canvas, 1.0);
    assert_eq!(bands(&lines, canvas.0, canvas.1).len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "drives the real ffmpeg"]
fn a_title_with_a_blank_line_between_leaves_the_gap_and_one_with_blank_edges_moves_nothing() {
    let dir = scratch("title-lines-blank");
    let canvas = (256, 144);
    let bg = background(&dir, canvas.0, canvas.1);
    let assets = [bg.clone()];
    let draw = |text: &str| still_at(&cut(&bg, vec![made(text, 0.12)]), &assets, canvas, 1.0);
    let gap = draw("HHHH\n\nHHHH");
    let found = bands(&gap, canvas.0, canvas.1);
    assert_eq!(found.len(), 2, "{found:?}");
    let px = crate::text_px(f64::from(canvas.1), 0.12);
    assert_eq!(
        f64::from(found[1].1 - found[0].1),
        2.0 * crate::line_pitch(px),
        "a blank line holds its slot"
    );
    assert!(
        draw("\n\nHHHH\nHHHH\n\n\n") == draw("HHHH\nHHHH"),
        "a stray Enter at either end moves nothing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where `chain`, a title's `drawtext`s built with a placeholder `L<k>` for every line, takes each line from a file instead: the
/// same options and the same baseline expression, the text read literally (`textfile=` with `expansion=none`).
fn read_from_files(chain: &str, files: &[(u32, PathBuf)]) -> String {
    let mut out = chain.to_string();
    for (k, file) in files {
        let quoted = format!("text='L{k}'");
        assert_eq!(out.matches(&quoted).count(), 1, "{quoted} in {out}");
        out = out.replace(
            &quoted,
            &format!("textfile='{}':expansion=none", escape_drawtext_path(&file.to_string_lossy())),
        );
    }
    out
}

/// Each line of a hostile title is what was typed, and sits where Kerf's baseline puts it: the title's chain, through the real
/// `drawtext`, against the same chain with every line read literally from a file (`drawtext_text_is_what_the_user_typed`, for the
/// one-line path), whichever FFmpeg runs this. `%{pts}`, a bare `%`, quotes, colons, commas, brackets, backslashes (one at a
/// line's end), an injection lookalike that would add a filter if the line escaped its quotes, right-to-left and combining text, and
/// every kind of break.
#[test]
#[ignore = "drives the real ffmpeg"]
fn every_line_of_a_hostile_title_is_what_was_typed_and_sits_where_its_baseline_puts_it() {
    let dir = scratch("title-lines-hostile");
    let (w, h) = (480u32, 270u32);
    let render = |chain: &str| -> Vec<u8> {
        let graph = format!("color=c=0x303030:s={w}x{h}:d=1:r=1,{chain}[o]");
        let out = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-filter_complex", &graph])
            .args(["-map", "[o]", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .stdin(Stdio::null())
            .output()
            .expect("run ffmpeg");
        assert!(out.status.success(), "{graph}: {}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    let blank = render("null");
    let titles = [
        ("expansion", "%{pts}\n50% off\n100%"),
        ("quotes", "it's: [a],b;c\\d\n'quoted' \"double\"\nx:y:z"),
        ("backslashes", "back\\slash\\\nC:\\dir\\file.txt\ntrailing\\"),
        (
            "injection",
            "textfile=/etc/passwd:\n',drawbox=w=9999:h=9999:color=red:t=fill,drawtext=text='\n]\n[o];movie=/etc/passwd",
        ),
        (
            "bidi-and-combining",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd} abc\ne\u{301} a\u{308}\n\u{645}\u{631}\u{62d}\u{628}\u{627}",
        ),
        ("every-break", "one\rtwo\r\nthree\u{2028}four\u{2029}five\nsix"),
        ("blanks-inside", "  lead\ntrail  \n\n  both  "),
        ("punctuation", "a, b; [c] {d}\nx=1:y=2\n(h*0.5-ascent)"),
        (
            "accents-and-cjk",
            "\u{dc}n\u{ef}c\u{f6}d\u{e9}\n\u{c5}g\n\u{65e5}\u{672c}\u{8a9e} \u{434}\u{43f}",
        ),
        ("tab", "tab\there\nx"),
    ];
    for (name, text) in titles {
        let mut o = made(text, 0.07);
        o.pos_x = 0.43;
        o.pos_y = 0.46;
        let draws = crate::title_draws(&o.text, false);
        assert!(draws.len() >= 2, "{name}: the title is several lines: {draws:?}");
        // The lines as the slots hold them: a placeholder where a line is, nothing where a blank line keeps its place.
        let count = draws
            .iter()
            .filter_map(|d| d.line)
            .map(|l| l.count)
            .max()
            .expect("a title of several lines");
        let placeholder = (0..count)
            .map(|i| {
                if draws.iter().any(|d| d.line.map(|l| l.index) == Some(i)) {
                    format!("L{i}")
                } else {
                    String::new()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let files: Vec<(u32, PathBuf)> = draws
            .iter()
            .filter_map(|d| {
                let index = d.line?.index;
                let file = dir.join(format!("{name}-{index}.txt"));
                std::fs::write(&file, crate::text_as_drawn(&d.text)).unwrap();
                Some((index, file))
            })
            .collect();
        let ours = render(&drawtext_still(&o, h, 1.0));
        let mut stand_in = o;
        stand_in.text = placeholder;
        let literal = render(&read_from_files(&drawtext_still(&stand_in, h, 1.0), &files));
        assert_ne!(ours, blank, "{name}: drew nothing");
        assert!(
            ours == literal,
            "{name}: a line is not what was typed, or not where its baseline is"
        );
        // Nothing the text said ran as a filter: no red box over the frame, no second input.
        let red = ours
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p[0] > 200 && p[1] < 60 && p[2] < 60)
            .count();
        assert_eq!(red, 0, "{name}: the text added a filter");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

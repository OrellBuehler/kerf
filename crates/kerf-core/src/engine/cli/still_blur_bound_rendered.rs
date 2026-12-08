//! The scrubbed still of a blurred `Cover` clip zoomed in, at the delivery's size and at preview sizes, held to the export
//! (`#[ignore]`d: they drive the real `ffmpeg`).
//!
//! A zoomed `Cover` picture is cut to the window any frame can show (`bound_crop`), and a mask or a vignette is laid over that
//! window, so the still scales the window's margin with its canvas (a preview's mask cuts where the delivery's does, scaled).
//! The blur is the clip's own sigma at every size (`video_effect_filter` does not scale it), so at a preview's size it reaches
//! further past the canvas than the scaled margin holds, and it read the window's clamped edge: a band of picture along the
//! canvas' edge whose blur is not the export's. Widening the window's margin by the blur's reach moved a blurred mask by 3.5 to
//! 11.4 px; the window is cut twice instead, wide before the blur (the export's own margin at the still's resolution) and to the
//! proportional margin right after it.
//!
//! Every case renders a busy picture (fine colour detail and noise at every edge, so a blur that reads the wrong neighbours
//! shows) and a flat one, zoomed under `Cover` (2, or 1.23 and 1.37 of a 4:3 picture in the odd-size cases, whose scaled width
//! is odd: 787 wide of 640 at 1.23) and blurred, and holds:
//!
//! * the blurred still to the export rendered **at the still's own resolution** (the blur's sigma and reach are the same there),
//!   whole frame, to the level;
//! * under each mask, wherever the mask keeps the picture (the flat picture's still is as bright as an unmasked one, two pixels
//!   clear of an edge: 4:2:0 chroma carries the alpha of four pixels) the masked still to that export's frame, and wherever it
//!   hides it, to black;
//! * the mask's edges along the middle row and column to where the export at the delivery's size cuts them, scaled (a flat
//!   picture, so the blur cannot move an edge): within 2 px, which the window's four-pixel steps leave at a third of the width.
//!
//! The odd-size cases hold the whole frame, the hidden pixels and the edges, not the kept pixels: a masked clip's window is cut
//! at its own lattice, which on an odd picture the export itself puts a pixel off an unmasked one, so a busy picture is not the
//! unmasked export's pixel for pixel under a mask (up to 39 levels, at the delivery's own width too, where the graph is the
//! export's text), and on 4.4 the flat picture under a mask is not the unmasked one's levels, so no pixel is "kept".
//!
//! The window is cut twice (the proportional crop after the blur) from a picture that may be odd: a 4:2:0 `crop` rounds its
//! width and height down to even, so the second crop's lattice is the first's and can leave the window a step (4 px) wider than
//! the one proportional crop would, never narrower. Against the export that is invisible to the picture (the canvas is cut from
//! the window's centre) and moves a mask laid over it by half a step at most, inside the 2 px held here. The single window
//! the still had before was 4 to 15 levels off the export at a third of the width on these sizes (the two-step: 0).
//!
//! **FFmpeg 4.4** (the distro's) leaves the whole comparison 2 levels off, mean up to 0.49, at the delivery's size and before any window
//! change: the still's `scale`, `gblur` and `overlay` negotiate `yuva420p`, the export's chain is held to `yuv420p` by its trailing
//! `format`, and a `format=yuv420p` behind the blur in the still makes it exact there. 9.0.2 is exact (0 levels). So a build
//! older than 9 is held to 2 levels and a mean of 0.6, 9 and later to 1 and 0.1 (a window bug is 11 to 29 levels, mean up to 0.9).
//!
//! `KERF_STILL_VERBOSE=1` prints every case, `KERF_STILL_GRAPHS=1` the still's graph of each.
//!
//! `cargo test -p kerf-core --no-default-features -- --ignored still_blur_bound_rendered`
//! (`KERF_FFMPEG` / `KERF_FFPROBE` pick the build).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::still_compare::{distance, export_frame, graph_of, off_where, scratch, still_frame};
use super::*;
use crate::engine::test_support::{image_stream, make_clip, test_asset, timeline_of, video_track, StatusBounded};
use crate::model::{Asset, Clip, Delivery, Mask, MaskShape};

const FPS: f64 = 10.0;
/// The frame compared: the clip's fifth, a whole frame of the grid.
const K: usize = 5;
/// The moment the still is asked for.
const T: f64 = K as f64 / FPS;

/// A PNG of `w`x`h`: `busy` is fine colour detail and noise, else flat bright.
fn picture(dir: &Path, name: &str, (w, h): (u32, u32), busy: bool) -> Asset {
    let path = dir.join(format!("{name}-{w}x{h}.png"));
    if !path.exists() {
        let chain = if busy {
            format!("testsrc2=s={w}x{h}:r=1:d=1,noise=alls=40:allf=t+u,format=rgb24")
        } else {
            format!("color=c=0xE0E0E0:s={w}x{h}:r=1:d=1,format=rgb24")
        };
        let made = command(&ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(chain)
            .args(["-frames:v", "1"])
            .arg(&path)
            .status_bounded()
            .expect("run ffmpeg");
        assert!(made.success(), "made the picture");
    }
    let mut asset = test_asset(vec![image_stream(w, h)]);
    asset.path = path.to_string_lossy().into_owned();
    asset.name = format!("{name}.png");
    asset.duration = 0.04;
    asset
}

/// A named mask, centred, and whether it keeps the picture along the canvas' edge (where the blur's band is).
struct MaskCase {
    name: &'static str,
    mask: Mask,
    keeps_the_edge: bool,
}

/// A mask of the clip's shape, centred, `size` of the picture the chain hands it (the window, wider than the canvas).
fn mask_case(name: &'static str, shape: MaskShape, size: f64, feather: f64, inverted: bool) -> MaskCase {
    MaskCase {
        name,
        mask: Mask {
            shape,
            x: 0.5,
            y: 0.5,
            width: size,
            height: size,
            feather,
            inverted,
        },
        keeps_the_edge: inverted,
    }
}

/// Edges inside the canvas, well clear of its edge, and two that keep the whole edge band.
fn masks() -> Vec<MaskCase> {
    vec![
        mask_case("rect", MaskShape::Rect, 0.7, 0.0, false),
        mask_case("ellipse", MaskShape::Ellipse, 0.7, 0.0, false),
        mask_case("feathered", MaskShape::Rect, 0.7, 0.3, false),
        mask_case("inverted", MaskShape::Rect, 0.5, 0.0, true),
        mask_case("inverted-feathered-ellipse", MaskShape::Ellipse, 0.6, 0.2, true),
    ]
}

/// What is asked of a clip: its blur, its pan, its zoom (over 1 under `Cover` the picture hangs over the frame: an `Uncropped`
/// window) and its mask.
#[derive(Clone, Copy)]
struct Cut {
    sigma: f64,
    pan: f64,
    zoom: f64,
    mask: Option<Mask>,
}

/// A clip of `asset` cut as `cut` says.
fn clip_of(asset: &Asset, cut: Cut) -> Clip {
    let mut clip = make_clip(asset.id, 0.0, 2.0, 0.0);
    clip.transform.scale = cut.zoom;
    clip.transform.pos_x = cut.pan;
    clip.effects = vec![VideoEffect::Blur { sigma: cut.sigma }];
    clip.mask = cut.mask;
    clip
}

/// The cut of `asset` in a frame of `delivery`, and the options it is exported with.
fn cut_of(asset: &Asset, delivery: (u32, u32), cut: Cut) -> (Timeline, ExportOptions) {
    let mut tl = timeline_of(vec![video_track(vec![clip_of(asset, cut)])]);
    tl.format = Some(Delivery::new(delivery.0, delivery.1, Fit::Cover));
    let opts = ExportOptions {
        resolution: Some(delivery),
        fps: Some(FPS),
        fit: Fit::Cover,
        ..ExportOptions::default()
    };
    (tl, opts)
}

/// The export of `asset`'s cut at `size`: the delivery's own, or a preview's resolution (the cut's frame is that size then).
fn export_at(dir: &Path, tag: &str, asset: &Asset, size: (u32, u32), cut: Cut) -> Vec<u8> {
    let (tl, opts) = cut_of(asset, size, cut);
    export_frame(&tl, std::slice::from_ref(asset), &opts, dir, tag, K, size)
}

/// The still of `asset`'s cut for a `delivery` frame, `width` wide.
fn still_at(asset: &Asset, delivery: (u32, u32), width: u32, cut: Cut) -> Vec<u8> {
    let (tl, opts) = cut_of(asset, delivery, cut);
    if std::env::var_os("KERF_STILL_GRAPHS").is_some() {
        let args = build_still_args(&tl, std::slice::from_ref(asset), &opts, T, width, None, &StillOutput::RgbPipe).unwrap();
        #[allow(clippy::print_stderr)]
        {
            eprintln!("still {width} wide of {delivery:?}, sigma {}: {}", cut.sigma, graph_of(&args));
        }
    }
    still_frame(&tl, std::slice::from_ref(asset), &opts, T, width)
}

/// Where the lit state of a line of a frame flips (the green channel is over half of a bright picture's), as the index of the
/// first pixel of the new state, along the middle row or the middle column.
fn flips(frame: &[u8], (w, h): (u32, u32), down: bool) -> Vec<f64> {
    let (len, at): (u32, Box<dyn Fn(u32) -> usize>) = if down {
        (h, Box::new(move |y| ((y * w + w / 2) * 3 + 1) as usize))
    } else {
        (w, Box::new(move |x| (((h / 2) * w + x) * 3 + 1) as usize))
    };
    let lit = |i: u32| frame[at(i)] >= 112;
    (1..len).filter(|&i| lit(i) != lit(i - 1)).map(f64::from).collect()
}

/// What each pixel of a masked frame of the flat picture is: kept (as bright as the unmasked frame), hidden (black), or between.
/// A pixel counts only where every pixel within two of it is the same: the chroma plane's alpha is four pixels' average.
fn settled(masked: &[u8], whole: &[u8], (w, h): (u32, u32)) -> Vec<Option<bool>> {
    let kind: Vec<u8> = masked
        .chunks(3)
        .zip(whole.chunks(3))
        .map(|(m, w)| match () {
            () if m == w => 1,
            () if m.iter().all(|v| *v == 0) => 0,
            () => 2,
        })
        .collect();
    (0..h as usize)
        .flat_map(|y| (0..w as usize).map(move |x| (x, y)))
        .map(|(x, y)| {
            let here = kind[y * w as usize + x];
            let same = (y.saturating_sub(2)..(y + 3).min(h as usize))
                .all(|j| (x.saturating_sub(2)..(x + 3).min(w as usize)).all(|i| kind[j * w as usize + i] == here));
            (same && here < 2).then_some(here == 1)
        })
        .collect()
}

/// What a run holds the still to, and what it caches.
struct Run {
    dir: PathBuf,
    /// The pictures' size (`None`: the delivery's own shape) and the zoom of every clip.
    picture: Option<(u32, u32)>,
    zoom: f64,
    verbose: bool,
    /// The worst level, and the mean, the still may be off the export at its resolution: 1 and 0.1 where the two renders agree to
    /// the level (FFmpeg 9), the measured floor on older builds, see the module docs.
    level: u8,
    mean: f64,
    /// The flat export at the delivery's size, per (sigma, pan, mask).
    delivered: HashMap<String, Vec<u8>>,
}

impl Run {
    fn new(tag: &str, picture: Option<(u32, u32)>, zoom: f64) -> Self {
        let (level, mean) = if export_size_rendered::ffmpeg_major() >= 9 {
            (1, 0.1)
        } else {
            (2, 0.6)
        };
        Run {
            dir: scratch(tag),
            picture,
            zoom,
            verbose: std::env::var_os("KERF_STILL_VERBOSE").is_some(),
            level,
            mean,
            delivered: HashMap::new(),
        }
    }

    /// A case's failures, one line each (empty where the still is the export's frame).
    fn blur_failures(&mut self, delivery: (u32, u32), width: u32, sigma: f64, pan: f64, label: &str) -> Vec<String> {
        let (dir, verbose, level) = (self.dir.as_path(), self.verbose, self.level);
        let shape = self.picture.unwrap_or(delivery);
        let cut = Cut {
            sigma,
            pan,
            zoom: self.zoom,
            mask: None,
        };
        let busy = picture(dir, "busy", shape, true);
        let size = still_size(delivery.0, delivery.1, width);
        let tag = format!("{}-{}-{sigma}-{pan}-{}", delivery.0, size.0, self.zoom);
        let reference = export_at(dir, &format!("ref-{tag}"), &busy, size, cut);
        let blurred = still_at(&busy, delivery, width, cut);
        let (worst, mean) = distance(&reference, &blurred);
        if verbose {
            let off = off_where(&reference, &blurred, size, 1).unwrap_or_else(|| "none".into());
            #[allow(clippy::print_stderr)]
            {
                eprintln!("{label}: blurred still worst {worst}, mean {mean:.3} ({off})");
            }
        }
        let mut failures = Vec::new();
        if worst > level || mean > self.mean {
            failures.push(format!(
                "{label}: the blurred still is {worst} levels off the export at its resolution (mean {mean:.3}): {}",
                off_where(&reference, &blurred, size, 1).unwrap_or_default()
            ));
        }
        let flat = picture(dir, "flat", shape, false);
        let whole = still_at(&flat, delivery, width, cut);
        for case in masks() {
            let label = format!("{label}, {} mask", case.name);
            let cut = Cut {
                mask: Some(case.mask),
                ..cut
            };
            let masked = still_at(&busy, delivery, width, cut);
            let flat_masked = still_at(&flat, delivery, width, cut);
            let (mut kept, mut kept_in_band, mut kept_worst, mut hidden_lit) = (0usize, 0usize, 0u8, 0usize);
            // (A masked clip's window is cut at its own lattice: on a picture of an odd size the export puts it a pixel off the
            // unmasked one, so a busy picture is not the unmasked export's pixel for pixel there, in the export as in the still,
            // and on 4.4 the masked flat picture is not the unmasked one's levels either: there is no kept set to hold.)
            let same_alignment = self.picture.is_none();
            for (i, ((state, m), r)) in settled(&flat_masked, &whole, size)
                .iter()
                .zip(masked.chunks(3))
                .zip(reference.chunks(3))
                .enumerate()
            {
                let (x, y) = (i as u32 % size.0, i as u32 / size.0);
                match state {
                    Some(true) => {
                        kept += 1;
                        kept_in_band += usize::from(x < 16 || y < 16 || x + 16 >= size.0 || y + 16 >= size.1);
                        if same_alignment {
                            kept_worst = kept_worst.max(m.iter().zip(r).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0));
                        }
                    }
                    Some(false) => hidden_lit += usize::from(m.iter().any(|v| *v > 1)),
                    None => {}
                }
            }
            // The mask's edges where the export at the delivery's size cuts them, scaled.
            let delivered = self
                .delivered
                .entry(format!("{sigma}-{pan}-{}", case.name))
                .or_insert_with(|| {
                    let tag = format!("flat-{sigma}-{pan}-{}", case.name);
                    export_at(dir, &tag, &flat, delivery, cut)
                });
            let (sx, sy) = (
                f64::from(size.0) / f64::from(delivery.0),
                f64::from(size.1) / f64::from(delivery.1),
            );
            let (mut edge, mut edges) = (0.0_f64, 0usize);
            for (down, s) in [(false, sx), (true, sy)] {
                let (got, want) = (flips(&flat_masked, size, down), flips(delivered, delivery, down));
                edges += want.len();
                if got.len() == want.len() {
                    edge = edge.max(got.iter().zip(&want).map(|(g, w)| (g - w * s).abs()).fold(0.0, f64::max));
                } else {
                    edge = f64::INFINITY;
                }
            }
            if verbose {
                #[allow(clippy::print_stderr)]
                {
                    eprintln!(
                        "{label}: kept {kept} ({kept_in_band} in the edge band) worst {kept_worst}, hidden lit {hidden_lit}, \
                     {edges} edges within {edge:.1} px"
                    );
                }
            }
            if edges < 4 {
                failures.push(format!(
                    "{label}: the export's mask has {edges} edges on the middle lines: nothing to hold"
                ));
            }
            if same_alignment && case.keeps_the_edge && kept_in_band < 100 {
                failures.push(format!(
                    "{label}: the mask keeps {kept_in_band} pixels of the edge band: the case does not see the blur"
                ));
            }
            if same_alignment && kept < 1000 {
                failures.push(format!("{label}: the mask keeps {kept} settled pixels: nothing to hold"));
            }
            if kept_worst > level {
                failures.push(format!(
                    "{label}: where the mask keeps the picture the still is {kept_worst} levels off the export at its resolution"
                ));
            }
            if hidden_lit > 0 {
                failures.push(format!("{label}: {hidden_lit} pixels the mask hides are lit"));
            }
            if edge > 2.0 {
                failures.push(format!("{label}: the mask's edge is {edge:.1} px off the export's, scaled"));
            }
        }
        failures
    }
}

/// The sizes of a delivery a still is asked for: its own width and smaller ones.
fn widths(delivery: (u32, u32)) -> Vec<u32> {
    [1, 2, 3, 6]
        .into_iter()
        .map(|d| delivery.0 / d)
        .filter(|w| *w >= 160)
        .collect()
}

fn check(tag: &str, delivery: (u32, u32), sigmas: &[f64], pan: f64) {
    check_shaped(tag, delivery, None, 2.0, sigmas, pan, &widths(delivery));
}

/// [`check`] for pictures of a size of their own (`None`: the delivery's) at `zoom`, and the still widths `widths`.
fn check_shaped(
    tag: &str,
    delivery: (u32, u32),
    picture: Option<(u32, u32)>,
    zoom: f64,
    sigmas: &[f64],
    pan: f64,
    widths: &[u32],
) {
    let mut run = Run::new(tag, picture, zoom);
    let mut failures = Vec::new();
    for &sigma in sigmas {
        for &width in widths {
            let label = format!(
                "{}x{} delivery, still {width} wide, sigma {sigma}, pan {pan}, zoom {zoom}",
                delivery.0, delivery.1
            );
            failures.extend(run.blur_failures(delivery, width, sigma, pan, &label));
        }
    }
    let _ = std::fs::remove_dir_all(&run.dir);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_blurred_cover_still_is_the_exports_frame_at_every_size_under_each_mask() {
    check("blur-bound-delivery", (1920, 1080), &[4.0, 10.0], 0.0);
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_blurred_cover_still_of_a_small_delivery_is_the_exports_frame_at_every_size() {
    check("blur-bound-small", (640, 360), &[4.0, 10.0], 0.0);
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_blurred_panned_cover_still_is_the_exports_frame_at_every_size() {
    check("blur-bound-pan", (1920, 1080), &[6.0], 0.05);
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_blurred_odd_sized_cover_still_is_the_exports_frame_at_every_size() {
    check_shaped(
        "blur-bound-odd-123",
        (1920, 1080),
        Some((1600, 1200)),
        1.23,
        &[2.5],
        0.0,
        &[1920, 960, 640, 320],
    );
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_blurred_odd_sized_cover_still_at_a_greater_zoom_is_the_exports_frame_at_every_size() {
    check_shaped(
        "blur-bound-odd-137",
        (1920, 1080),
        Some((1600, 1200)),
        1.37,
        &[2.5],
        0.0,
        &[1920, 960, 640, 320],
    );
}

#[test]
#[ignore = "needs the ffmpeg binary"]
fn a_blurred_odd_sized_cover_still_of_a_small_delivery_is_the_exports_frame_at_every_size() {
    check_shaped(
        "blur-bound-odd-small",
        (640, 360),
        Some((640, 480)),
        1.23,
        &[2.5],
        0.0,
        &[640, 320, 213],
    );
}

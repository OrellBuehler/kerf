//! The [`Planner`]: a cut prepared once, a [`RenderPlan`] asked for at any frame.
//!
//! `RenderPlan::at` works out a frame from scratch — the rendered timeline, the
//! asset facts, every clip's transitions — which is right for one still and wrong for
//! a playback loop that wants thirty plans a second. A `Planner` does the per-cut
//! work in [`Planner::new`] (`for_render`, `transition_fx`, geometry, the asset map,
//! each clip's source window, fades, motion keys and fonts) plus a
//! **per-track clip index** (sorted by start, with a running maximum of window ends), so
//! [`Planner::at`] and [`Planner::at_frame`] binary-search to the clips that have started
//! and walk back only while an earlier window could still reach the frame — `O(log n)` plus
//! the clips on screen for a cut whose clips follow one another, and `O(n)` for a track
//! with one very long clip under many short ones (the running maximum never lets the walk
//! stop early).
//!
//! **Still and Motion.** [`PlanMode::Still`] is A0's contract — which clips
//! `active_video_clips` returns, the transform sampled at `t`. [`PlanMode::Motion`]
//! is the export graph at output frame `k`, and differs from the still where the graph
//! does (every difference is in this file, none in the renderers):
//!
//! 1. every expression the graph evaluates — `enable`, keyframes, a fade, the overlay
//!    position, `drawtext` — is evaluated at FFmpeg's own frame time
//!    ([`Rational::frame_time`]: `k * (den / num)`, an ulp off `k / fps`), and every
//!    exact quantity (the slot boundary the source-frame pick works from) is
//!    [`Rational::exact_time`];
//! 2. an outgoing clip plays on its `tail`: its window and source reach past its end;
//! 3. fades, dips and the dissolve ramp are timed from the clip's start (a fade-in from its
//!    first picture, `picture_delay` later on a late-starting source), over a duration that
//!    includes the tail; slide and push offsets join the position;
//! 4. a keyframed clip is never padded and always runs `scale eval=frame`
//!    ([`Placement`](crate::layer_geometry::Placement));
//! 5. keyframed opacity is a `geq` alpha rather than the RGB round trip, its curve read at the
//!    frame's time (the still runs the same `geq`, with the value it samples), and a keyframed
//!    zoom is the **last** stage of the clip's chain, after `fps` and after every effect,
//!    mask and rotation ([`Animated`]);
//! 6. a text overlay is on `between(t,start,end)`, end included (so is a floating animated SVG
//!    title, on the output frames the export's own sequence holds it on, with the document's clock
//!    at that frame: [`RenderPlan::svg`]);
//! 7. the source frame is the `fps` filter's pick ([`Pick::Fps`], reproduced by
//!    [`fps_pick`](crate::frame_pick::fps_pick)): a Motion plan holds **candidates** at a
//!    clip's closing edge (the layers whose `enable` window contains the frame time), and
//!    the pick says which of them has a frame to draw at all;
//! 8. a reframe resamples with `cubic` (the still's is `line`);
//! 9. tone mapping follows the fit `scale` instead of preceding the geometry;
//! 10. the canvas carries the delivery's pixel format and gif.
//!
//! The delivery's `fps` is the rational FFmpeg makes of the text the graph prints.
//!
//! **Which file is decoded** is the request's [`MediaResolver`]: the plan's stream describes
//! that file (a proxy's size and format, not the original's), while the delivery canvas
//! still derives from the originals. [`Planner::span`] evaluates a stretch of the cut for
//! what a compositor draws, and [`SpanPlan::handover`] says where a stream that carries on
//! from the compositor has to start.

use std::borrow::Cow;
use std::collections::HashMap;

use uuid::Uuid;

use crate::clip_timing::{
    clip_seek, clip_source_window, clips_with_fx, ffmpeg_frame_time, graph_bt709_labels, picture_window, ClipFx, ClipTiming,
    FadeEdge, FadeStep, MotionKeys, Rational,
};
use crate::engine::{
    keyed_color_value, keyframe_value, render_geometry, safe_color, valid_color, Container, ExportOptions, StillRoutes,
};
use crate::error::{Error, Result};
use crate::frame_pick::{FpsPick, Pick};
use crate::layer_geometry::Keyed;
use crate::media::{MediaResolver, OriginalMedia, SourceMedia};
use crate::model::{bt709_labels, Asset, Hdr, Projection, Property, StreamInfo, StreamKind, TextOverlay, Timeline, VideoEffect};
use crate::plan_caps::{GpuCaps, LayerRef};
use crate::plan_svg::{PlanSvg, SvgTitle};
use crate::render_plan::{
    clip_source_time, composite_matrix, Animated, CompositeColorPolicy, LayerFx, PlanCanvas, PlanLayer, PlanMode, PlanReframe,
    PlanSource, PlanStream, PlanText, PlanTiming, ReframeInterp, RenderPlan, YuvMatrix,
};
use crate::still_motion::{StillMotion, StillSample, StillStatic};

fn frame_index(k: u64) -> i64 {
    i64::try_from(k).unwrap_or(i64::MAX)
}

/// What a [`Planner`] is asked to plan. Build one with [`PlanRequest::still`] or
/// [`PlanRequest::motion`], and [`PlanRequest::with_media`] to plan a proxy preview.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct PlanRequest<'a> {
    pub mode: PlanMode,
    /// The composite colour policy of the FFmpeg in use (`composite_color_policy()`): an
    /// input, so a test pins any of the three without an FFmpeg.
    pub color: CompositeColorPolicy,
    /// Which file each asset is decoded from ([`OriginalMedia`] unless asked otherwise).
    pub media: &'a dyn MediaResolver,
    /// The plan stands for an export that renders this delivery **alone** in its ffmpeg process ([`PlanRequest::alone`]). Not said by default.
    pub alone: bool,
    /// Whether the FFmpeg in use puts out the sole frame of a stream that ends where it starts
    /// ([`FpsPick::keeps_eof_frame`](crate::frame_pick::FpsPick)), for a Motion plan: `None` measures it
    /// (`fps_keeps_eof_frame()`, which blocks on its first call), a test pins it. One that cannot be measured
    /// leaves the picks not knowing ([`Pick::undecided`](crate::frame_pick::Pick::undecided)).
    pub keeps_eof_frame: Option<bool>,
}

impl PlanRequest<'static> {
    /// What `build_still_args` draws ([`PlanMode::Still`]).
    pub fn still(color: CompositeColorPolicy) -> Self {
        Self {
            mode: PlanMode::Still,
            color,
            media: &OriginalMedia,
            alone: false,
            keeps_eof_frame: None,
        }
    }

    /// What the export graph draws at an output frame ([`PlanMode::Motion`]).
    pub fn motion(color: CompositeColorPolicy) -> Self {
        Self {
            mode: PlanMode::Motion,
            color,
            media: &OriginalMedia,
            alone: false,
            keeps_eof_frame: None,
        }
    }
}

impl PlanRequest<'_> {
    /// The same request over another [`MediaResolver`].
    pub fn with_media(self, media: &dyn MediaResolver) -> PlanRequest<'_> {
        PlanRequest {
            mode: self.mode,
            color: self.color,
            media,
            alone: self.alone,
            keeps_eof_frame: self.keeps_eof_frame,
        }
    }

    /// The plan stands for an export that renders this delivery **alone** in its ffmpeg process (one file, or the formats one after another),
    /// which the caller knows and the cut does not. Something a frame depends on is a property of the process's graph: on FFmpeg 6.1 a 10-bit
    /// 4:2:0 frame's dither depends on the threads that graph runs on, and a multi-format export written in one run (`together`) has every
    /// variant's graph in it, so the threads are not those of one delivery's. A request that does not say it is alone is not drawn there.
    #[must_use]
    pub fn alone(self) -> Self {
        Self { alone: true, ..self }
    }
}

/// What a plan needs of an asset, taken once.
#[derive(Debug, Clone)]
struct AssetFacts {
    name: String,
    path: String,
    proxy: bool,
    is_image: bool,
    duration: f64,
    /// `None` when the asset has no video picture of a known size.
    stream: Option<PlanStream>,
    /// The original's first video stream, which the graph's BT.709 label is decided from: the
    /// graph builders see the original's metadata whichever file is decoded (a proxy may be
    /// smaller than HD, or tagged differently by the tone-map).
    original: Option<StreamInfo>,
    projection: Option<Projection>,
}

/// One video clip, with everything about it that does not change from frame to frame.
struct PlannedClip {
    /// Index of the clip's track in the rendered timeline, and of the clip in it.
    track: usize,
    index: usize,
    asset: Option<AssetFacts>,
    fx: ClipFx,
    /// The overlay's `enable` window, tail included.
    window: (f64, f64),
    source_window: (f64, f64),
    /// The window the clip's picture chain trims ([`picture_window`]): the export's `fps` pick reads it.
    picture_window: (f64, f64),
    hdr: Option<Hdr>,
    fades: Vec<FadeStep>,
    keys: Option<MotionKeys>,
    tail: bool,
    animated: Option<Animated>,
    /// The moving still's route ([`crate::still_motion`]), for a still the export takes through it.
    still: Option<PlannedStill>,
    effects: Vec<VideoEffect>,
}

/// What a moving still's route needs of the clip over all of its frames.
struct PlannedStill {
    stat: StillStatic,
    export: StillMotion,
    flags: String,
    /// The clip's numbers at every frame it is drawn on: what the scaled copy of a still is made for ([`StillLayer::samples`]).
    samples: std::sync::Arc<[StillSample]>,
}

/// The clips of one video track sorted by start, with the running maximum of their
/// window ends — enough to answer "which windows contain `t`" without a full scan.
struct TrackIndex {
    /// Indices into the planner's `clips`, in timeline order (ties in storage order).
    order: Vec<usize>,
    /// `max_end[i]` is the largest window end among `order[..=i]`.
    max_end: Vec<f64>,
}

/// A text overlay with the machine-dependent part (its font file) resolved once.
struct PlannedText {
    overlay: TextOverlay,
    color: String,
    bg: Option<String>,
    font_file: Option<std::path::PathBuf>,
    synthetic_bold: bool,
}

/// A cut prepared for planning: see the [module](self).
pub struct Planner {
    mode: PlanMode,
    canvas: PlanCanvas,
    rendered: Timeline,
    clips: Vec<PlannedClip>,
    tracks: Vec<TrackIndex>,
    overlays: Vec<PlannedText>,
    /// The floating animated SVG titles: their windows and what draws their pictures (`RenderPlan::svg`).
    svg: Vec<PlannedSvg>,
    /// What a Motion pick is made with ([`PlanRequest::keeps_eof_frame`]).
    keeps_eof_frame: Option<bool>,
}

/// A floating animated SVG title with what is worked out once for the cut: the fonts it is drawn with, and in an export the output
/// frames it is on and the document's clock at the first (`svg_layer::sequence_of`, the arithmetic of the export's own sequences).
struct PlannedSvg {
    id: Uuid,
    svg: std::sync::Arc<str>,
    fonts: std::sync::Arc<crate::fonts::FontSet>,
    place: [f64; 4],
    opacity: f64,
    start: f64,
    end: f64,
    offset: f64,
    /// `None`: the export leaves it out (it is on no frame).
    sequence: Option<crate::engine::svg_layer::Sequence>,
}

impl Planner {
    /// Prepare `timeline` for planning. Like the still and the export, it plans the cut as
    /// [`Timeline::for_render`] sees it (a muted or solo-shadowed track, or a disabled
    /// clip, is absent) — so a range, a slice or a delivery is applied by the caller first
    /// (`Timeline::slice`, `Timeline::for_delivery`), as the graph builders have it.
    ///
    /// A clip whose asset is not in `assets` is an error only when a frame asks for it,
    /// as for the still. `Err` for a frame rate FFmpeg would refuse, in either mode.
    pub fn new(timeline: &Timeline, assets: &[Asset], opts: &ExportOptions, req: PlanRequest<'_>) -> Result<Self> {
        let rendered = timeline.for_render();
        // The canvas is the frame the cut is made for: the originals' streams decide it.
        let geom = render_geometry(&rendered, assets, opts);
        // What decoding each asset yields: the original, or a proxy and *its* picture. The
        // clips' transitions, HDR flag and padded head follow the file that is opened.
        // Only what the cut shows is resolved: a resolver may read the disk, and a library holds
        // assets the timeline never uses.
        let shown: std::collections::HashSet<Uuid> = rendered
            .tracks
            .iter()
            .filter(|t| t.kind == StreamKind::Video)
            .flat_map(|t| t.clips.iter().map(|c| c.asset_id))
            .collect();
        let media: Vec<SourceMedia> = assets
            .iter()
            .map(|a| {
                if shown.contains(&a.id) {
                    req.media.resolve(a)
                } else {
                    SourceMedia::original(a)
                }
            })
            .collect();
        let decoded: Cow<[Asset]> = if media.iter().any(|m| m.proxy) {
            Cow::Owned(assets.iter().zip(&media).map(|(a, m)| m.decoded(a)).collect())
        } else {
            Cow::Borrowed(assets)
        };
        let originals = assets;
        let assets: &[Asset] = &decoded;
        // A rate FFmpeg would not parse is an error in either mode: nothing sensible can be
        // said about frames of a graph that does not build.
        let parse = |r: Option<Rational>| {
            r.ok_or_else(|| Error::InvalidArgument(format!("frame rate {} is not one FFmpeg parses", geom.fps)))
        };
        let (fps, pick_fps) = (
            parse(Rational::from_fps(geom.fps))?,
            parse(Rational::from_fps_filter(geom.fps))?,
        );
        let facts: HashMap<Uuid, AssetFacts> = assets
            .iter()
            .zip(&media)
            .zip(originals)
            .map(|((a, m), original)| {
                let stream = a
                    .streams
                    .iter()
                    .find(|s| s.kind == StreamKind::Video)
                    .and_then(PlanStream::of);
                let facts = AssetFacts {
                    name: a.name.clone(),
                    path: a.path.clone(),
                    proxy: m.proxy,
                    is_image: a.is_image(),
                    duration: a.duration,
                    stream,
                    original: original.streams.iter().find(|s| s.kind == StreamKind::Video).cloned(),
                    projection: a.projection(),
                };
                (a.id, facts)
            })
            .collect();

        let mut clips: Vec<PlannedClip> = Vec::new();
        let mut by_track: Vec<(usize, Vec<usize>)> = Vec::new();
        // The export labels an untagged HD input BT.709 when another input of its graph names a
        // matrix: over every clip of this cut, decided from the originals (a Still plan decides
        // over the layers on screen instead, in `plan`).
        let labels = graph_bt709_labels(&rendered, originals);
        let routes = StillRoutes::new(&rendered, originals, opts);
        // Per clip of the cut (in storage order), what its chain's end does to FFmpeg 9's colour negotiation (see `cut_matrix` below):
        // `Plain` (it ends in a format `overlay`'s second input does not take, so a converter `scale` is put before it), `Clean` (it
        // ends in `yuva420p` with nothing before that forcing a converter), `Unread` (on the alpha plane, but with something in the
        // chain — a colour correction, a grade, an effect, a fade the plane does not carry — that may put a converter in it), and
        // when it starts, which is the order the export visits a track's clips in.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Ends {
            Plain,
            Clean,
            Unread,
        }
        let mut ends: Vec<Ends> = Vec::new();
        let mut blended: Vec<bool> = Vec::new();
        let mut starts: Vec<f64> = Vec::new();
        for (flat, (ti, ci, clip, fx)) in clips_with_fx(&rendered, assets).enumerate() {
            if rendered.tracks[ti].kind != StreamKind::Video {
                continue;
            }
            let fx = ClipFx {
                label_bt709: labels[flat],
                ..fx
            };
            let timing = ClipTiming::new(clip, &fx);
            // The export takes a moving still image through its own route where it can draw what the general chain
            // would at every frame (judged on the originals, which the export reads; a still drawn from a proxy is
            // not planned through it).
            let still = facts
                .get(&clip.asset_id)
                .filter(|a| a.is_image && !a.proxy)
                .and_then(|_| routes.of(clip, originals, &fx))
                .map(|route| PlannedStill {
                    stat: route.stat,
                    export: route.motion,
                    flags: route.flags,
                    samples: route.samples,
                });
            starts.push(clip.timeline_start);
            // The engine's own conditions for a chain on an alpha plane (`video_clip_chain_stamped`: `transform_alpha`, a mask, a chroma
            // key, a crossfade, a keyed zoom or position's `placement`, a source with an alpha channel): a number keyed at 1 needs none.
            // A dissolve, a keyed placement and a source with an alpha channel are the routes measured to leave nothing in the chain that
            // may carry a converter (the rest — an opacity's RGB round trip, a rotation, a mask's `geq`, a chroma key —
            // are not: a clip so tied is `Unread`).
            let rotation_keyed = clip.is_driven(Property::Rotation);
            let opacity_keyed = clip.is_keyed(Property::Opacity);
            let unmeasured_route = (!rotation_keyed && clip.transform.rotation != 0.0)
                || (!opacity_keyed && clip.transform.opacity < 1.0)
                || clip.rotation_turns()
                || clip.property_keys(Property::Opacity).iter().any(|k| k.value < 1.0)
                || clip.effects.iter().any(VideoEffect::produces_alpha)
                || clip.mask.is_some()
                // (A stretch that moves is drawn on a padded `yuva420p` frame, a route nothing measured.)
                || clip.stretch_moves();
            let needs_alpha = unmeasured_route || fx.xfade_in > 0.0;
            // (A moving still the export takes through its own route is not placed: `perspective` draws it into the frame, and its chain
            // ends in the delivery's format like a plain clip's — the engine's `placed = placement_animated() && still_motion.is_none()`.)
            let placed = clip.placement_animated() && still.is_none();
            let tied = needs_alpha || placed || fx.alpha;
            // What may put a converter into a chain on the plane: the filters before `format=yuva420p` that take no alpha (`eq`, the
            // grade's RGB filters, an effect), a tone map, a reprojection, a fade a placed chain runs on `yuv420p` first, and a dip
            // to white on either side (`fade c=white` runs on RGB: measured on 9.0.2, an alpha-source or dissolving clip that dips
            // to white is not the one whose tag decides, and the cut's every sample moved).
            let extras = unmeasured_route
                || fx.white_in > 0.0
                || fx.white_out > 0.0
                || !clip.color.is_identity()
                || clip.color_animated()
                || !clip.grade.is_identity()
                || !clip.effects.is_empty()
                || fx.hdr.is_some()
                || clip.reframe.is_some()
                || clip.is_stabilized()
                || (placed && !needs_alpha && !timing.fades().is_empty());
            ends.push(match (tied, extras) {
                (false, _) => Ends::Plain,
                (true, false) => Ends::Clean,
                (true, true) => Ends::Unread,
            });
            blended.push(!clip.blend_mode.is_normal());
            let effects = clip
                .effects
                .iter()
                .map(|e| match e {
                    VideoEffect::ChromaKey {
                        color,
                        similarity,
                        blend,
                    } => VideoEffect::ChromaKey {
                        color: safe_color(color, "green").to_string(),
                        similarity: *similarity,
                        blend: *blend,
                    },
                    other => other.clone(),
                })
                .collect();
            if by_track.last().is_none_or(|(t, _)| *t != ti) {
                by_track.push((ti, Vec::new()));
            }
            if let Some((_, members)) = by_track.last_mut() {
                members.push(clips.len());
            }
            clips.push(PlannedClip {
                track: ti,
                index: ci,
                asset: facts.get(&clip.asset_id).cloned(),
                fx,
                window: timing.window(),
                source_window: clip_source_window(clip, &fx),
                picture_window: picture_window(clip, &fx, geom.fps),
                hdr: fx.hdr,
                fades: timing.fades(),
                keys: timing.motion_keys(),
                tail: fx.tail > 0.0,
                animated: (clip.is_animated() || clip.color_animated() || clip.mask_animated() || clip.crop_animated()).then(
                    || Animated {
                        keys: clip.is_animated().then(|| Keyed {
                            scale: clip.is_driven(Property::Scale),
                            rotation: clip.is_driven(Property::Rotation),
                            rotates: clip.rotation_turns(),
                            opacity: clip.is_keyed(Property::Opacity),
                        }),
                        rotates: clip.rotation_turns(),
                        opacity: clip.property_keys(Property::Opacity).iter().any(|k| k.value < 1.0),
                        zooms: clip.zoom_animated(),
                        color: clip.color_animated(),
                        mask: clip.mask_animated(),
                        crop: clip.crop_animated(),
                        still_motion: clip.picture_moves()
                            && facts.get(&clip.asset_id).is_some_and(|a| a.is_image)
                            && still.is_some(),
                        places: clip.placement_animated(),
                        behaves: clip.has_behaviors(),
                        stretches: clip.stretch_moves(),
                    },
                ),
                still,
                effects,
            });
        }
        let tracks = by_track
            .into_iter()
            .map(|(_, mut order)| {
                // Stable, as the export's own ordering is: a tie keeps storage order.
                order.sort_by(|&a, &b| clips[a].window.0.total_cmp(&clips[b].window.0));
                let mut running = f64::NEG_INFINITY;
                let max_end = order
                    .iter()
                    .map(|&c| {
                        running = running.max(clips[c].window.1);
                        running
                    })
                    .collect();
                TrackIndex { order, max_end }
            })
            .collect();

        let overlays = rendered
            .overlays
            .iter()
            .map(|o| {
                // The graph's own resolution (`drawtext_common`): the family it names, else the
                // shipped default. Naming a family loads the system font database; no family
                // does not.
                let font = crate::fonts::resolve_text_font(o.font.as_deref(), o.bold);
                PlannedText {
                    color: safe_color(&o.color, "white").to_string(),
                    bg: o.bg.clone().filter(|bg| valid_color(bg)),
                    synthetic_bold: o.bold && !font.as_ref().is_some_and(|f| f.bold),
                    font_file: font.map(|f| f.path),
                    overlay: o.clone(),
                }
            })
            .collect();

        // (What the export plans a title with: the registered fonts the artwork names, taken once, and the cut's own length.)
        let registered = crate::fonts::snapshot();
        let total = rendered.duration();
        let svg = rendered
            .svg_overlays
            .iter()
            .map(|o| PlannedSvg {
                id: o.id,
                svg: o.svg.as_str().into(),
                fonts: registered.named_by([o.svg.as_str()]),
                place: [o.x, o.y, o.width, o.height],
                opacity: crate::engine::svg_layer::clamped_opacity(o),
                start: o.start,
                end: o.end,
                offset: o.offset,
                sequence: crate::engine::svg_layer::sequence_of(o, fps, total),
            })
            .collect();

        let full_range_cut = clips.iter().any(|c| {
            c.asset
                .as_ref()
                .and_then(|a| a.stream.as_ref())
                .is_some_and(|s| s.maybe_full_range_in(req.color))
        });
        // The graph of an export holds every clip of the cut: FFmpeg 9 converts an input of another matrix than the
        // composite's into it wherever the two are on the timeline. (A still's graph is the layers on screen.)
        // What a clip's picture is: `None` with no picture, `Some(None)` an RGB one, `Some(Some(m))` a YCbCr one (`m`: its
        // matrix, `None` when unknown).
        let picture_of = |c: &PlannedClip| {
            let mut stream = c.asset.as_ref()?.stream.clone()?;
            stream.label_bt709 = c.fx.label_bt709;
            Some((!stream.is_rgb()).then(|| stream.matrix()))
        };
        let motion = req.mode == PlanMode::Motion;
        let yuv: Vec<Option<YuvMatrix>> = clips.iter().filter_map(|c| picture_of(c).flatten()).collect();
        let known: Vec<YuvMatrix> = yuv.iter().flatten().copied().collect();
        let unknown_yuv = yuv.iter().any(Option::is_none);
        let mixed_matrices_cut = motion && (known.windows(2).any(|w| w[0] != w[1]) || (unknown_yuv && !known.is_empty()));
        // An RGB picture is taken into YCbCr with the cut's matrix, wherever the video is on the timeline.
        let cut_non_601 = motion && known.iter().any(|m| *m != YuvMatrix::Bt601);
        // FFmpeg 9 negotiates the matrix of the whole overlay chain. Read from its format negotiation (`avfiltergraph.c`: lists
        // of colour spaces tied across every pad of an `overlay`, a `scale` between two separate ones, reduced to the single
        // value a filter's input holds in the order of the graph's filters) and measured on 9.0.2 with real files (three clips in
        // every combination of plain and dissolving, either matrix): a clip whose chain already ends in `yuva420p`, the format
        // `overlay`'s second input takes, needs no converter before it, so its post-scale pads are tied to the composite's list and
        // its fit `scale` makes the composite's matrix its own tag; a clip that ends in another format gets a converter `scale`
        // appended to the graph (after every filter written in it), whose input is the clip's tag and whose output is tied to the
        // composite's list. So the composite takes the tag of **the first clip on an alpha plane**, in the order the graph writes
        // its chains (a track's clips in start-time order, tracks in list order), else of the first clip; a clip tagged otherwise
        // is converted into it once: by its converter (after the chain) when it is plain, inside its fit `scale` when it
        // is on the alpha plane.
        let mut graph_order: Vec<usize> = (0..clips.len()).collect();
        graph_order.sort_by(|&a, &b| clips[a].track.cmp(&clips[b].track).then(starts[a].total_cmp(&starts[b])));
        let decider = graph_order
            .iter()
            .copied()
            .find(|&i| ends[i] == Ends::Clean)
            .or_else(|| graph_order.first().copied());
        let cut_matrix = (mixed_matrices_cut && req.color == CompositeColorPolicy::BottomLayerTag)
            .then(|| picture_of(&clips[decider?])??)
            .flatten();
        // A clip on the plane whose chain may hold a converter (`Ends::Unread`) is in the first set or in the second as the graph
        // is read, and a blend mode is another filter: which clip decides is not read for such a cut.
        let unread_decider_in_cut = ends.contains(&Ends::Unread) || blended.iter().any(|b| *b);
        // The matrix a blended clip's conversions name: the bottom layer's of the cut (the lowest video track's first
        // picture, as `build_filter_complex` picks it). A Still plan decides it over the layers on screen instead.
        let bottom = if req.mode == PlanMode::Motion {
            let has_picture = |c: &&PlannedClip| c.asset.as_ref().is_some_and(|a| a.stream.is_some());
            clips.iter().filter(has_picture).map(|c| c.track).min().and_then(|track| {
                clips.iter().filter(has_picture).filter(|c| c.track == track).min_by(|a, b| {
                    let start = |c: &PlannedClip| rendered.tracks[c.track].clips[c.index].timeline_start;
                    start(a).total_cmp(&start(b))
                })
            })
        } else {
            None
        };
        let blend_tag = bottom.and_then(|c| crate::engine::blend_composite_tag(c.fx.label_bt709, c.fx.frame_matrix));
        // (A tag the graph names nothing for, that is no tag: a stated one with no table, which the blend does not draw.)
        let blend_tag_unlisted = bottom.is_some_and(|c| {
            blend_tag.is_none()
                && c.asset
                    .as_ref()
                    .and_then(|a| a.stream.as_ref())
                    .is_some_and(|s| crate::model::matrix_tag_is_unlisted(s.color_space.as_deref(), s.pix_fmt.as_deref()))
        });
        // The runs the export spawns its graph in, for the one delivery whose frames depend on the threads of the graph a run holds (a 4:2:0 10-bit
        // export's dither on FFmpeg 6.1, `RenderPlan::ten_bit_thread_range`): built when a judgement first needs them, from the export's own builders.
        let export_runs = (motion && req.alone && geom.pix_fmt == "yuv420p10le")
            .then(|| crate::ExportRuns::lazy(timeline.clone(), originals.to_vec(), opts.clone()));
        Ok(Self {
            mode: req.mode,
            canvas: PlanCanvas {
                width: geom.width,
                height: geom.height,
                fit: geom.fit,
                scaler: geom.scaler,
                matrix: YuvMatrix::Bt601,
                policy: req.color,
                fps,
                pick_fps,
                pix_fmt: geom.pix_fmt,
                gif: opts.container == Container::Gif,
                full_range_cut,
                mixed_matrices_cut,
                cut_matrix,
                unread_decider_in_cut: motion && unread_decider_in_cut,
                cut_non_601,
                blend_tag,
                blend_tag_unlisted,
                export_runs,
            },
            rendered,
            clips,
            tracks,
            overlays,
            svg,
            keeps_eof_frame: req
                .keeps_eof_frame
                .or_else(|| motion.then(crate::engine::fps_keeps_eof_frame).flatten()),
        })
    }

    pub fn mode(&self) -> PlanMode {
        self.mode
    }

    pub fn canvas(&self) -> &PlanCanvas {
        &self.canvas
    }

    /// The plan for timeline time `t`: the output frame **on screen** at `t`, the one whose
    /// slot `[k/fps, (k+1)/fps)` holds it ([`Rational::frame_containing`]; a `t` that is
    /// `k / fps` in floating point is frame `k`). A still is planned at `t` itself, with that
    /// frame deciding how far into a fade it is; an export frame at the frame's own time.
    pub fn at(&self, t: f64) -> Result<RenderPlan> {
        let k = self.canvas.fps.frame_containing(t);
        match self.mode {
            PlanMode::Still => {
                let t = t.max(0.0);
                self.plan(t, t, frame_index(k))
            }
            PlanMode::Motion => self.at_frame(k),
        }
    }

    /// The plan for output frame `k`. [`PlanMode::Motion`] evaluates the graph's expressions
    /// at FFmpeg's time for the frame; a still takes the exact start of its slot.
    pub fn at_frame(&self, k: u64) -> Result<RenderPlan> {
        let fps = self.canvas.fps;
        let slot = fps.exact_time(k);
        let eval = match self.mode {
            PlanMode::Still => slot,
            PlanMode::Motion => ffmpeg_frame_time(k, fps.num, fps.den),
        };
        self.plan(slot, eval, frame_index(k))
    }

    /// Whether a compositor with `caps` draws output frame `k` exactly at `size`. A frame that
    /// cannot be planned (a clip whose asset is gone) is not drawn.
    fn draws(&self, k: u64, size: (u32, u32), caps: &GpuCaps) -> bool {
        self.at_frame(k).is_ok_and(|plan| plan.reasons(caps, size).is_empty())
    }

    /// The output frames of `[a, b)`: from the frame on screen at `a` to the last whose slot
    /// starts before `b`.
    fn frames_in(&self, a: f64, b: f64) -> std::ops::Range<u64> {
        let fps = self.canvas.fps;
        let first = fps.frame_containing(a);
        let end = (b.max(0.0) * f64::from(fps.num) / f64::from(fps.den) - 1e-6).ceil().max(0.0) as u64;
        first..end.max(first)
    }

    /// Whether a compositor with `caps` draws every frame of `[a, b)` at `size`, frame by frame,
    /// run-length encoded ([`SpanPlan`]): where a playback loop hands a stretch of the cut to
    /// the compositor and where to FFmpeg's stream. Every frame of the grid is evaluated, not
    /// breakpoints: support flips *inside* a keyframed span (opacity through 1.0, a scale
    /// through 40:1).
    pub fn span(&self, a: f64, b: f64, size: (u32, u32), caps: &GpuCaps) -> SpanPlan {
        let frames = self.frames_in(a, b);
        let mut runs: Vec<SpanRun> = Vec::new();
        for k in frames.clone() {
            let supported = self.draws(k, size, caps);
            match runs.last_mut() {
                Some(run) if run.supported == supported => run.frames.end = k + 1,
                _ => runs.push(SpanRun {
                    frames: k..k + 1,
                    supported,
                }),
            }
        }
        SpanPlan {
            fps: self.canvas.fps,
            frame: (self.canvas.width, self.canvas.height),
            first: frames.start,
            runs,
            windows: self.open_windows(),
        }
    }

    /// The time of the first frame, from the one on screen at `a` to the one `limit` seconds
    /// later, that a compositor with `caps` does not draw at `size` — evaluated **lazily**,
    /// stopping at the first one, so asking again every few frames of a playback costs the
    /// frames up to the answer and not the whole stretch. `None` when all of them are drawn.
    pub fn first_unsupported(&self, a: f64, limit: f64, size: (u32, u32), caps: &GpuCaps) -> Option<f64> {
        let fps = self.canvas.fps;
        let first = fps.frame_containing(a);
        // Both ends are in: the frame on screen at `a`, and the one on screen `limit` later.
        (first..=fps.frame_containing(a + limit.max(0.0)).max(first))
            .find(|&k| !self.draws(k, size, caps))
            .map(|k| fps.exact_time(k))
    }

    /// The windows `(lo, hi)` of the timeline in which a stream that **starts inside** them
    /// would not be the cut. `Timeline::slice` cuts the front off a clip it starts in the middle
    /// of, and that changes a transition from either side of it:
    ///
    /// * the clip that is cut loses its fade-in and its `transition_in`, so a stream started inside
    ///   a fade-in, a dissolve, a dip's second half or a slide has none of it;
    /// * the clip *before* the transition is shortened (or, from its end on, dropped), and the
    ///   transition is clamped to what is left of it: a dissolve shortens, a dip's fade-out
    ///   restarts from the cut, and with the outgoing clip gone the incoming one fades up from
    ///   black instead of crossing it.
    ///
    /// So a clip that fades in is in the way from its start to the end of the fade — from its
    /// start, not the fade's: a late-starting source's fade begins on its first picture
    /// (`picture_delay` in), and a stream started in the gap before it would lose the fade
    /// too — and one that
    /// transitions out is in the way from `lead` before its end (the transition's length on its
    /// side) to its end — closed at the end, since a stream starting *on* the cut has lost the
    /// outgoing clip altogether.
    fn open_windows(&self) -> Vec<(f64, f64)> {
        let mut windows = Vec::new();
        for clip in &self.clips {
            let (start, end) = (clip.window.0, clip.window.1 - clip.fx.tail);
            windows.extend(
                clip.fades
                    .iter()
                    .filter(|f| f.edge == FadeEdge::In)
                    .map(|f| (start, f.st + f.d)),
            );
            windows.extend(clip.fx.move_in.map(|(_, _, secs)| (start, start + secs)));
            let lead = clip.fx.tail.max(clip.fx.black_out).max(clip.fx.white_out);
            if lead > 0.0 {
                windows.push((end - lead, end + 1e-6));
            }
        }
        windows.retain(|w| w.1 > w.0);
        windows
    }

    /// The clips of `track` that could be on screen between `lo` and `hi` (`hi` is the time the graph
    /// is evaluated at, `lo` is also `hi` unless a still's tail window is judged earlier), bottom to top
    /// within the track: their window starts at or before `hi` and ends at or after `lo`.
    fn candidates_between(&self, track: &TrackIndex, lo: f64, hi: f64) -> Vec<usize> {
        let upto = track.order.partition_point(|&c| self.clips[c].window.0 <= hi);
        let mut found = Vec::new();
        let mut i = upto;
        // The prefix maximum bounds the scan: once no earlier window reaches `lo`, stop.
        while i > 0 && track.max_end[i - 1] >= lo {
            i -= 1;
            if self.clips[track.order[i]].window.1 >= lo {
                found.push(track.order[i]);
            }
        }
        found.reverse();
        found
    }

    /// `slot` is the plan's time (and the source-time map's), `eval` the time the graph's
    /// expressions are evaluated at, `frame` the output frame fades are counted in.
    fn plan(&self, slot: f64, eval: f64, frame: i64) -> Result<RenderPlan> {
        let motion = self.mode == PlanMode::Motion;
        // What the graph evaluates its expressions at for this output frame (a slide's travel is
        // read at it in a still too: the overlay truncates it to whole pixels, and a `t` an ulp off
        // the frame's own time can land two pixels away), and the instant a tail window is judged at:
        // the frames whose slot *starts* inside it have the tail, a window that closes inside a frame
        // is still open for that frame, and one that ends on a frame boundary is closed for the frame
        // that starts there (a nanosecond late), as the source has no picture to show then.
        let fps = self.canvas.fps;
        let graph_time = ffmpeg_frame_time(frame.max(0) as u64, fps.num, fps.den);
        let tail_at = fps.exact_time(frame.max(0) as u64) + 1e-9;
        let mut layers = Vec::new();
        let mut originals: Vec<Option<&StreamInfo>> = Vec::new();
        let mut pictureless = Vec::new();
        let mut titles: Vec<Uuid> = Vec::new();
        // A still's tail window is judged at the slot's start, which can be before `eval` (the `t`
        // it was asked for, inside the frame): look from there.
        let from = if motion { eval } else { eval.min(tail_at) };
        // The export's `enable` opens a frame early (`ClipTiming::enable_window`).
        let early = if motion {
            f64::from(fps.den) / f64::from(fps.num)
        } else {
            0.0
        };
        for track in &self.tracks {
            for ci in self.candidates_between(track, from, eval + early) {
                let planned = &self.clips[ci];
                let clip = &self.rendered.tracks[planned.track].clips[planned.index];
                // The index only narrows to windows that could hold `eval`. The export asks
                // the overlay's own `enable` (tail included, closed at the end, a frame early); a still shows
                // the clip's own span, half open, and its tail for the frames the tail window is open for.
                let on = if motion {
                    ClipTiming::new(clip, &planned.fx).enabled(eval, fps)
                } else {
                    eval < clip.timeline_end() || (planned.tail && tail_at < clip.timeline_end() + planned.fx.tail)
                };
                if !on {
                    continue;
                }
                // A title on a track is resvg's pictures in FFmpeg's graph, as a floating one is.
                if clip.is_generated() {
                    titles.push(clip.id);
                    continue;
                }
                let asset = planned.asset.as_ref().ok_or(Error::AssetNotFound(clip.asset_id))?;
                let Some(stream) = asset.stream.clone() else {
                    pictureless.push(LayerRef {
                        index: layers.len(),
                        name: asset.name.clone(),
                    });
                    continue;
                };
                originals.push(asset.original.as_ref());
                let stream = PlanStream {
                    label_bt709: motion && planned.fx.label_bt709,
                    ..stream
                };
                let local = (eval - clip.timeline_start).max(0.0);
                let reframe = clip.reframe_at(local).map(|pose| PlanReframe {
                    pose,
                    interp: if motion { ReframeInterp::Cubic } else { ReframeInterp::Line },
                });
                let source_time = clip_source_time(clip, asset.duration, slot);
                // A still plan asks for the frame `-ss` lands on (a still image has the one); the
                // export asks the `fps` filter, which needs the whole window and the rate — of a
                // still image too, whose `-loop` input is a run of frames like any other.
                //
                // A speed ramp has no `fps` pick modelled: its `speed` is infinite, which names no frame
                // (`run` refuses a speed that is not a positive number) where a constant one would
                // name a wrong one. The plan is refused for it (`Unsupported::SpeedRamp`) before any
                // frame is drawn, so this is a guard against a caller that skips the reasons.
                let pick = if motion {
                    Pick::Fps(FpsPick {
                        speed: if clip.is_ramped() { f64::INFINITY } else { clip.speed_mag() },
                        reverse: clip.is_reversed(),
                        window: planned.picture_window,
                        start: clip.timeline_start,
                        end: planned.window.1,
                        frame: u64::try_from(frame).unwrap_or(0),
                        fps: self.canvas.pick_fps,
                        drop_first: !asset.is_image
                            && planned.fx.head_pad
                            && clip_seek(planned.source_window.0, planned.fx.lead) == 0.0,
                        lead: planned.fx.lead,
                        image: asset.is_image.then_some(self.canvas.fps),
                        // The chain pins its `fps` to the clip's start for a moving zoom or position (the placement),
                        // a keyed crop and a moving still (`keyed_crop_fps`).
                        pinned: planned.animated.is_some_and(|a| a.places || a.crop || a.still_motion),
                        keeps_eof_frame: self.keeps_eof_frame,
                    })
                } else if asset.is_image {
                    Pick::AtOrAfter(0.0)
                } else {
                    Pick::AtOrAfter(source_time)
                };
                // The clip's own order, in a still as in the export: a still that samples a keyed pose to the
                // identity draws the export's chain for the clip (never the padded plain fit). Under Cover it
                // matters whether the cover of the frame hangs over it, judged from the picture as decoded (a
                // reprojection comes out at the frame's size).
                let canvas_size = (self.canvas.width, self.canvas.height);
                let picture = if reframe.is_some() {
                    Some(canvas_size)
                } else {
                    Some((stream.width, stream.height))
                };
                let fit_order = clip.fit_order(
                    self.canvas.fit,
                    crate::layer_geometry::cover_overflows(picture, canvas_size, &clip.transform),
                );
                let blur_fill = (self.canvas.fit == crate::model::Fit::Blur
                    && crate::engine::blur_fill_clip(clip, planned.fx.alpha))
                .then(|| {
                    asset
                        .original
                        .as_ref()
                        .and_then(|o| Some((o.width?, o.height?)))
                        .unwrap_or((stream.width, stream.height))
                });
                // A keyed opacity is a `geq` alpha in the export and the still alike: the export's curve evaluated at the
                // frame's time, the still's the value it samples (and writes, read back exactly).
                let keyed_opacity = planned.animated.is_some_and(|a| a.opacity).then(|| {
                    if motion {
                        let pick = self.canvas.pick_fps;
                        let t = ffmpeg_frame_time(u64::try_from(frame).unwrap_or(0), pick.num, pick.den);
                        keyframe_value(&clip.property_curve(Property::Opacity), t, clip.timeline_start)
                    } else {
                        clip.transform_at(local).opacity
                    }
                });
                // The export's one `scale` for a stretch that holds still is built from the value the clip holds (`held_stretch`, the first
                // key's), not from the pose sampled at this frame: keys within `stretch_moves`' tolerance of each other are held, and a
                // value a hair under a factor that makes a side whole truncates a pixel away. The still graph samples the pose, so a still's
                // plan carries it.
                let mut transform = clip.transform_at(local);
                if let Some((sx, sy)) = clip.held_stretch().filter(|_| motion) {
                    (transform.scale_x, transform.scale_y) = (sx, sy);
                }
                layers.push(PlanLayer {
                    clip_id: clip.id,
                    asset_id: clip.asset_id,
                    track: planned.track,
                    path: asset.path.clone(),
                    source: PlanSource { proxy: asset.proxy },
                    pick,
                    is_image: asset.is_image,
                    source_time,
                    clip_time: local,
                    stream,
                    transform,
                    color: if motion && planned.animated.is_some_and(|a| a.color) {
                        let pick = self.canvas.pick_fps;
                        keyed_color_value(clip, ffmpeg_frame_time(u64::try_from(frame).unwrap_or(0), pick.num, pick.den))
                    } else {
                        clip.color_at(local)
                    },
                    grade: clip.grade.clone(),
                    name: asset.name.clone(),
                    projection: asset.projection,
                    hdr: planned.hdr,
                    effects: planned.effects.clone(),
                    mask: clip.mask_at(local),
                    blend: clip.blend_mode,
                    reframe,
                    fx: LayerFx {
                        fades: planned.fades.clone(),
                        motion: planned
                            .keys
                            .as_ref()
                            .map_or((0.0, 0.0), |k| k.at(graph_time - clip.timeline_start)),
                        tail: planned.tail && eval >= clip.timeline_end(),
                    },
                    animated: planned.animated,
                    still: planned.still.as_ref().map(|p| crate::render_plan::StillLayer {
                        stat: p.stat.clone(),
                        pose: StillMotion::pose_at(clip, local),
                        flags: p.flags.clone(),
                        samples: p.samples.clone(),
                        export: motion.then(|| p.export.clone()),
                        clip_wide: motion,
                    }),
                    fit: None,
                    fit_order,
                    blur_fill,
                    wide_chroma: false,
                    keyed_alpha: keyed_opacity.map(|opacity| (opacity * 255.0) as u8),
                    keyed_opacity,
                    timing: PlanTiming {
                        window: planned.window,
                        source_window: planned.source_window,
                        speed: clip.mean_speed(),
                        reversed: clip.is_reversed(),
                        ramped: clip.is_ramped(),
                        stabilized: clip.is_stabilized(),
                    },
                });
            }
        }
        if !motion {
            for (layer, label) in layers.iter_mut().zip(bt709_labels(&originals)) {
                layer.stream.label_bt709 = label;
            }
        }
        let matrix = self
            .canvas
            .cut_matrix
            .unwrap_or_else(|| composite_matrix(&layers, self.canvas.policy).0);
        let overlays = self
            .overlays
            .iter()
            .filter(|p| {
                let o = &p.overlay;
                eval >= o.start && if motion { eval <= o.end } else { eval < o.end }
            })
            .flat_map(|p| {
                let o = &p.overlay;
                let (x, y, alpha) = o.sample(eval);
                // A title of several lines is a text per line (`title_draws`, the graph's own split); a title
                // with a box is one, as in the graph (`p.bg` is what it draws, an unreadable colour left out).
                crate::title_draws(&o.text, p.bg.is_some())
                    .into_iter()
                    .map(move |draw| PlanText {
                        id: o.id,
                        text: draw.text,
                        size: o.size,
                        pos: (x, y),
                        alpha,
                        color: p.color.clone(),
                        bg: p.bg.clone(),
                        font_file: p.font_file.clone(),
                        synthetic_bold: p.synthetic_bold,
                        line: draw.line,
                    })
            })
            .collect();
        // A floating title is on the output frames the export draws a picture for (`between(t,start,end)`, end included, on the
        // frames the cut has) in an export frame, and on `start <= t < end` in a still, as a text overlay is; its picture is the
        // document at the clock of its sequence there, and at `doc_time(t)` in a still.
        let k = u64::try_from(frame).unwrap_or(0);
        let svg = self
            .svg
            .iter()
            .filter_map(|s| {
                let doc_t = if motion {
                    let sequence = s.sequence.filter(|q| q.contains(k))?;
                    sequence.doc_t(fps, k)
                } else if eval >= s.start && eval < s.end {
                    (eval - s.start).max(0.0) + s.offset
                } else {
                    return None;
                };
                Some(PlanSvg {
                    id: s.id,
                    title: Some(SvgTitle {
                        svg: s.svg.clone(),
                        fonts: s.fonts.clone(),
                        place: s.place,
                        opacity: s.opacity,
                        doc_t,
                    }),
                })
            })
            .chain(titles.into_iter().map(|id| PlanSvg { id, title: None }))
            .collect();
        let plan = RenderPlan {
            time: slot,
            mode: self.mode,
            frame,
            canvas: PlanCanvas {
                matrix,
                // A still's graph is the layers on screen: its blends name the bottom one's tag.
                blend_tag: if motion {
                    self.canvas.blend_tag
                } else {
                    layers.first().and_then(|l| {
                        let tag = if l.hdr.is_some() {
                            Some("bt709")
                        } else {
                            crate::model::frame_matrix_tag(l.stream.color_space.as_deref(), l.stream.pix_fmt.as_deref())
                        };
                        crate::engine::blend_composite_tag(l.stream.label_bt709, tag)
                    })
                },
                blend_tag_unlisted: if motion {
                    self.canvas.blend_tag_unlisted
                } else {
                    layers.first().is_some_and(|l| {
                        l.hdr.is_none()
                            && !l.stream.label_bt709
                            && crate::model::matrix_tag_is_unlisted(l.stream.color_space.as_deref(), l.stream.pix_fmt.as_deref())
                    })
                },
                ..self.canvas.clone()
            },
            layers,
            overlays,
            svg,
            pictureless,
            ten_bit_threads: Default::default(),
        };
        // An export frame is the delivery's: the pictures FFmpeg makes for the compositor are made for that frame. (A still plan's are
        // made for the size it renders at, `RenderPlan::for_render`.)
        Ok(if motion {
            let size = (plan.canvas.width, plan.canvas.height);
            plan.for_render(size)
        } else {
            plan
        })
    }
}

/// A run of consecutive output frames a compositor draws (or does not).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanRun {
    pub frames: std::ops::Range<u64>,
    pub supported: bool,
}

/// Where a stream has to start so that it carries on from the compositor: see
/// [`SpanPlan::handover`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handover {
    /// The time to start the stream at: no fade-in or transition is open here, so the
    /// stream's own `Timeline::slice` is the cut.
    pub stream_start: f64,
    /// The first frame to show from it, the time the compositor stopped at; the frames the
    /// stream produces before it are dropped.
    pub first_shown: f64,
    /// The delivery frame of the **whole** cut. A stream plays a slice, and in a project with no
    /// delivery frame set the frame derives from the footage on the timeline: a slice that drops
    /// the clip that defined it (the first video clip) would be cut for another frame. The
    /// caller pins it — `ExportOptions::resolution` for the stream — so the stream draws the
    /// frame the compositor did.
    pub frame: (u32, u32),
}

/// What a compositor draws over a stretch of the cut ([`Planner::span`]).
#[derive(Debug, Clone, PartialEq)]
pub struct SpanPlan {
    fps: Rational,
    frame: (u32, u32),
    first: u64,
    runs: Vec<SpanRun>,
    windows: Vec<(f64, f64)>,
}

impl SpanPlan {
    /// The planned frames as runs, in order (the first frame of the first run is the frame
    /// on screen at the span's start).
    pub fn runs(&self) -> &[SpanRun] {
        &self.runs
    }

    /// The time of the first frame at or after `a` and within `limit` seconds of it that is
    /// not drawn, among the frames this span planned.
    pub fn first_unsupported(&self, a: f64, limit: f64) -> Option<f64> {
        let from = self.fps.frame_containing(a).max(self.first);
        let to = self.fps.frame_containing(a + limit.max(0.0));
        self.runs
            .iter()
            .filter(|r| !r.supported && r.frames.end > from && r.frames.start <= to)
            .map(|r| r.frames.start.max(from))
            .next()
            .map(|k| self.fps.exact_time(k))
    }

    /// Where a stream that takes over from the compositor at `a` has to start.
    ///
    /// `stream_preview` plays `Timeline::slice(start, end)`, which cuts the front off the clips it
    /// starts in the middle of: a fade-in is zeroed and a transition dropped or clamped, together
    /// with the tail the outgoing clip would play under it (see `open_windows`). A stream started
    /// inside a fade-in, a transition on either side of the cut or a slide would therefore cut
    /// where the cut fades. So it starts at the latest time at or before `a` that no such window
    /// is open at, and the caller drops the frames before `first_shown = a`.
    pub fn handover(&self, a: f64) -> Handover {
        let mut start = a;
        // A window is open strictly inside it: starting where a clip begins keeps its fade-in.
        while let Some(lo) = self
            .windows
            .iter()
            .filter(|w| w.0 < start && start < w.1)
            .map(|w| w.0)
            .reduce(f64::min)
        {
            start = lo;
        }
        Handover {
            stream_start: start,
            first_shown: a,
            frame: self.frame,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_timing::FadeTint;
    use crate::engine::test_support::{make_clip, single, test_asset, timeline_of, video_stream, video_track};
    use crate::model::{
        Clip, Color, Delivery, Fit, FitOrder, Framing, Keyframe, Mask, Track, Transform, Transition, TransitionKind,
    };
    use crate::plan_caps::{EffectKinds, GpuCaps, TenBitKinds, Unsupported};
    use crate::render_plan::active_video_clips;
    use crate::render_plan::RenderPlan;

    const FIXED: CompositeColorPolicy = CompositeColorPolicy::FixedBt601;

    fn asset() -> Asset {
        let mut a = test_asset(vec![video_stream(1920, 1080, 30.0)]);
        a.streams[0].pix_fmt = Some("yuv420p".into());
        a
    }

    fn opts(fps: f64) -> ExportOptions {
        ExportOptions {
            fps: Some(fps),
            ..ExportOptions::default()
        }
    }

    fn planner(tl: &Timeline, assets: &[Asset], mode: PlanMode, opts: &ExportOptions) -> Planner {
        Planner::new(
            tl,
            assets,
            opts,
            PlanRequest {
                mode,
                keeps_eof_frame: Some(false),
                ..PlanRequest::still(FIXED)
            },
        )
        .unwrap()
    }

    fn keyed(time: f64, scale: f64, pos_x: f64) -> Keyframe {
        Keyframe {
            time,
            scale,
            pos_x,
            pos_y: 0.0,
            rotation: 0.0,
            opacity: 1.0,
            easing: Default::default(),
        }
    }

    fn xorshift(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    type Gone = fn(&Unsupported) -> bool;

    fn has(why: &[Unsupported], pick: Gone) -> bool {
        why.iter().any(pick)
    }

    /// A stretch (width and height scaled apart) that moves is drawn by FFmpeg: every frame of such a layer is refused with
    /// its own reason, in a still and in an export frame, whatever the caps say they draw, a stretch that moves even at
    /// a frame where it samples to 1, 1; a stretch held (static, or keyed and not moving) is a second `scale` of the
    /// layer's own geometry, which the compositor draws: nothing size-free is refused for it; keys that hold it at 1
    /// throughout draw nothing and refuse nothing.
    #[test]
    fn a_stretch_that_moves_is_ffmpegs_with_a_reason_of_its_own_and_a_held_one_is_not_refused() {
        use crate::model::{Property, PropertyKey};
        let a = asset();
        let assets = std::slice::from_ref(&a);
        let generous = GpuCaps {
            motion: true,
            placement: true,
            keyed_zoom: true,
            ..GpuCaps::A0
        };
        let stretch = |why: &[Unsupported]| {
            why.iter()
                .filter(|u| matches!(u, Unsupported::Stretch(l, _) if l.index == 0))
                .count()
        };
        let reasons = |edit: &dyn Fn(&mut Clip), mode: PlanMode, t: f64, caps: &GpuCaps| {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            edit(&mut c);
            let tl = single(vec![c]);
            planner(&tl, assets, mode, &opts(30.0)).at(t).unwrap().size_free_reasons(caps)
        };
        let moving =
            |c: &mut Clip| c.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 2.0)]);
        type Edit<'a> = &'a dyn Fn(&mut Clip);
        let held: [(&str, Edit); 3] = [
            ("static", &|c: &mut Clip| c.transform.scale_y = 0.8),
            ("keyed and held", &|c: &mut Clip| {
                c.set_property_keys(Property::ScaleY, vec![PropertyKey::new(0.0, 1.5), PropertyKey::new(2.0, 1.5)]);
            }),
            ("static in both axes", &|c: &mut Clip| {
                c.transform.scale_x = 1.3;
                c.transform.scale_y = 0.6;
            }),
        ];
        for (name, edit) in held {
            for mode in [PlanMode::Still, PlanMode::Motion] {
                for caps in [&GpuCaps::A0, &generous] {
                    let why = reasons(edit, mode, 1.0, caps);
                    assert_eq!(stretch(&why), 0, "{name} {mode:?}: {why:?}");
                }
            }
        }
        for mode in [PlanMode::Still, PlanMode::Motion] {
            for caps in [&GpuCaps::A0, &generous] {
                let why = reasons(&moving, mode, 1.0, caps);
                assert_eq!(stretch(&why), 1, "moving {mode:?}: {why:?}");
            }
        }
        // At its first frame the moving stretch samples to 1, 1: still the export's frame and FFmpeg's.
        let why = reasons(&moving, PlanMode::Motion, 0.0, &generous);
        assert_eq!(stretch(&why), 1, "{why:?}");
        let refusal = why.iter().find(|u| u.kind() == "stretch").unwrap();
        assert_eq!(refusal.layer(), Some(0));
        assert!(!refusal.frame_wide());
        assert!(refusal.to_string().contains("non-uniform scale"), "{refusal}");
        assert!(refusal.to_string().contains("perspective"), "{refusal}");
        // Keys at 1 throughout, and the plain clip: nothing.
        let neutral =
            |c: &mut Clip| c.set_property_keys(Property::ScaleX, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 1.0)]);
        assert_eq!(stretch(&reasons(&neutral, PlanMode::Motion, 1.0, &generous)), 0);
        assert!(reasons(&|_| {}, PlanMode::Still, 1.0, &GpuCaps::A0).is_empty());
        // The sampled pose carries the stretch the still draws.
        let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
        moving(&mut c);
        let tl = single(vec![c]);
        let plan = planner(&tl, assets, PlanMode::Still, &opts(30.0)).at(1.0).unwrap();
        assert!((plan.layers[0].transform.scale_x - 1.5).abs() < 1e-9);
        assert!(plan.layers[0].animated.is_some_and(|a| a.stretches));
        // A held one is in the pose and not in `animated`'s moving set.
        let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
        c.transform.scale_x = 1.3;
        let tl = single(vec![c]);
        let plan = planner(&tl, assets, PlanMode::Still, &opts(30.0)).at(1.0).unwrap();
        assert!((plan.layers[0].transform.scale_x - 1.3).abs() < 1e-9);
        assert!(!plan.layers[0].animated.is_some_and(|a| a.stretches));
    }

    #[test]
    fn a_still_plan_is_what_active_video_clips_returns_across_a_busy_cut() {
        let (a, b) = (asset(), asset());
        let mut fast = make_clip(a.id, 10.0, 30.0, 2.0);
        fast.speed = 2.0;
        let mut back = make_clip(b.id, 5.0, 15.0, 4.0);
        back.speed = -1.5;
        let mut moving = make_clip(a.id, 0.0, 6.0, 7.5);
        moving.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(3.0, 0.5, 0.2)];
        let mut off = make_clip(a.id, 0.0, 3.0, 5.0);
        off.enabled = false;
        // Stored out of timeline order, one clip overlapping another on its track, a
        // disabled clip, and a muted track: none of which the plan may show or reorder.
        let tl = timeline_of(vec![
            video_track(vec![moving, fast, off]),
            video_track(vec![back.clone(), make_clip(a.id, 0.0, 4.0, 5.0)]),
            Track {
                muted: true,
                ..video_track(vec![make_clip(b.id, 0.0, 99.0, 0.0)])
            },
        ]);
        let assets = [a, b];
        let rendered = tl.for_render();
        let planner = planner(&tl, &assets, PlanMode::Still, &ExportOptions::default());
        let edges = [2.0, 4.0, 5.0, 7.5, 9.0, 12.0, 13.5, back.timeline_end()];
        for t in (0..=300).map(|i| f64::from(i) * 0.05).chain(edges) {
            let want = active_video_clips(&rendered, &assets, t);
            let plan = planner.at(t).unwrap();
            assert_eq!(plan.layers.len(), want.len(), "t = {t}");
            for (l, w) in plan.layers.iter().zip(&want) {
                assert_eq!(
                    (l.clip_id, l.source_time, l.clip_time, l.transform),
                    (w.clip.id, w.source_time, w.local_time, w.transform()),
                    "t = {t}"
                );
                assert!(rendered.tracks[l.track].clips.iter().any(|c| c.id == l.clip_id));
            }
        }
    }

    #[test]
    fn the_index_finds_what_a_scan_of_every_clip_finds_across_a_random_cut() {
        let a = asset();
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut clips_seen = 0;
        for fps in [24.0, 25.0, 29.97, 30.0, 60.0] {
            // Three tracks of overlapping clips off the frame grid, some retimed or reversed,
            // some dissolving in (which gives the one before them a tail).
            let tracks = (0..3)
                .map(|_| {
                    video_track(
                        (0..40)
                            .map(|_| {
                                let src_in = (xorshift(&mut rng) % 5000) as f64 / 100.0;
                                let len = 0.1 + (xorshift(&mut rng) % 800) as f64 / 100.0;
                                let mut c = make_clip(a.id, src_in, src_in + len, (xorshift(&mut rng) % 4000) as f64 / 100.0);
                                if xorshift(&mut rng).is_multiple_of(7) {
                                    c.speed = [0.5, 2.0, -1.0][(xorshift(&mut rng) % 3) as usize];
                                }
                                if xorshift(&mut rng).is_multiple_of(5) {
                                    c.transition_in = Some(Transition {
                                        kind: TransitionKind::Crossfade,
                                        duration: 0.3,
                                    });
                                }
                                c
                            })
                            .collect(),
                    )
                })
                .collect();
            let tl = timeline_of(tracks);
            let assets = [a.clone()];
            let planner = planner(&tl, &assets, PlanMode::Motion, &opts(fps));
            let rate = planner.canvas().fps;
            let rows: Vec<_> = clips_with_fx(&tl, &assets).collect();
            for k in 0..(48.0 * fps) as u64 {
                let t = ffmpeg_frame_time(k, rate.num, rate.den);
                let mut want = Vec::new();
                for ti in 0..3 {
                    let mut track: Vec<_> = rows.iter().filter(|r| r.0 == ti).collect();
                    track.sort_by(|x, y| x.2.timeline_start.total_cmp(&y.2.timeline_start));
                    want.extend(
                        track
                            .iter()
                            .filter(|r| ClipTiming::new(r.2, &r.3).enabled(t, rate))
                            .map(|r| r.2.id),
                    );
                }
                let got: Vec<_> = planner.at_frame(k).unwrap().layers.iter().map(|l| l.clip_id).collect();
                clips_seen += got.len();
                assert_eq!(got, want, "{fps} fps, frame {k}, t = {t:?}");
            }
        }
        assert!(clips_seen > 5_000, "the cut must keep clips on screen ({clips_seen})");
    }

    #[test]
    fn a_frame_aligned_clip_keeps_its_first_frame_where_ffmpeg_reads_the_time_just_under_it() {
        // `rendered.rs` pins that the export draws a clip on the frame it starts on when
        // `k * (den / num)` lands an ulp below the start (frame 5 of a 24 fps export): its enable
        // window opens a frame early, so the frame before is a candidate its pick leaves undrawn.
        let a = asset();
        let tl = single(vec![make_clip(a.id, 0.0, 1.0, 5.0 / 24.0)]);
        let m24 = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(24.0));
        assert!(m24.at_frame(3).unwrap().layers.is_empty());
        assert_eq!(m24.at_frame(5).unwrap().layers.len(), 1);
        assert_eq!(m24.at_frame(6).unwrap().layers.len(), 1);
        // 25 fps never drops one, and a still (which has no graph clock) shows it at 5/24.
        let tl = single(vec![make_clip(a.id, 0.0, 1.0, 0.2)]);
        let m25 = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(25.0));
        assert_eq!(m25.at_frame(5).unwrap().layers.len(), 1);
        let tl = single(vec![make_clip(a.id, 0.0, 1.0, 5.0 / 24.0)]);
        let still = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(24.0));
        assert_eq!(still.at_frame(5).unwrap().layers.len(), 1);
        // A candidate at the closing edge carries the window the pick needs.
        let layer = &m24.at_frame(6).unwrap().layers[0];
        assert_eq!(layer.timing.window, (5.0 / 24.0, 5.0 / 24.0 + 1.0));
        assert_eq!(
            (layer.timing.speed, layer.timing.reversed, layer.timing.source_window),
            (1.0, false, (0.0, 1.0))
        );
    }

    #[test]
    fn a_dissolve_is_two_layers_the_outgoing_on_its_tail_and_the_incoming_on_a_ramp() {
        let a = asset();
        let out = make_clip(a.id, 0.0, 2.0, 0.0);
        let mut inc = make_clip(a.id, 10.0, 14.0, 2.0);
        inc.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration: 1.0,
        });
        let tl = single(vec![out, inc]);
        let assets = [a];
        let fps = Rational::new(30, 1).unwrap();
        let motion = planner(&tl, &assets, PlanMode::Motion, &opts(30.0));
        let mid = motion.at_frame(75).unwrap();
        assert_eq!(mid.layers.len(), 2);
        let (outgoing, incoming) = (&mid.layers[0], &mid.layers[1]);
        // The outgoing clip plays on under the cut, from source past its out point.
        assert!(outgoing.fx.tail && outgoing.fx.fades.is_empty());
        assert!((outgoing.source_time - 2.5).abs() < 1e-9);
        assert_eq!(outgoing.timing.window, (0.0, 3.0));
        // The incoming one is on an alpha ramp that fades `d` frames in from frame 60.
        assert!(!incoming.fx.tail);
        assert_eq!(incoming.fx.strength(FadeTint::Alpha, mid.frame, fps), 0.5);
        assert_eq!(incoming.fx.strength(FadeTint::Black, mid.frame, fps), 1.0);
        // Before the cut there is only the outgoing clip, and not on its tail (on frame 59 the
        // incoming one is a candidate too: its enable window opens a frame early).
        let before = motion.at_frame(58).unwrap();
        assert_eq!((before.layers.len(), before.layers[0].fx.tail), (1, false));
        // A still at the same time holds the same two layers, the outgoing one on its tail and the
        // incoming one on the ramp, as the FFmpeg still draws them; the frame it is in counts the ramp.
        let still = planner(&tl, &assets, PlanMode::Still, &ExportOptions::default())
            .at(2.5)
            .unwrap();
        assert_eq!(still.layers.len(), 2);
        assert!(still.layers[0].fx.tail && !still.layers[1].fx.tail);
        assert_eq!(
            still.layers[1].fx.strength(FadeTint::Alpha, still.frame, still.canvas.fps),
            0.5
        );
        assert!((still.layers[0].source_time - 2.5).abs() < 1e-9);
    }

    #[test]
    fn a_still_holds_a_tail_for_as_long_as_its_window_is_open_even_after_the_ramp_is_over() {
        // 24 fps: A on 0..2 s, B from 2.0 s on a 0.6 s dissolve, B at half size so that A, which the
        // export keeps drawing until 2.6 s, shows around it. The ramp counts 14 frames from frame 48
        // and is over at frame 62, where A's window (read at 2.5833) is still open.
        let a = asset();
        let mut inc = make_clip(a.id, 10.0, 14.0, 2.0);
        inc.transform.scale = 0.5;
        inc.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration: 0.6,
        });
        let tl = single(vec![make_clip(a.id, 0.0, 2.0, 0.0), inc]);
        let assets = [a];
        let still = planner(&tl, &assets, PlanMode::Still, &opts(24.0));
        let why = |k: u64| {
            let plan = still.at(k as f64 / 24.0).unwrap();
            assert_eq!(plan.frame, k as i64);
            (plan.reasons(&GpuCaps::A0, plan.size(u32::MAX)), plan)
        };
        assert!(why(47).0.is_empty());
        for k in 48..=61 {
            let (reasons, plan) = why(k);
            assert!(has(&reasons, |u| matches!(u, Unsupported::Fade(..))), "frame {k}");
            assert!(has(&reasons, |u| matches!(u, Unsupported::Tail(..))), "frame {k}");
            assert_eq!(plan.layers.len(), 2, "frame {k}: the tail and the ramp");
        }
        // Frame 62: the ramp is over, the tail window is not; nothing but the tail says so.
        let (reasons, plan) = why(62);
        assert!(matches!(reasons.as_slice(), [Unsupported::Tail(_)]), "{reasons:?}");
        assert!(plan.layers[0].fx.tail && !plan.layers[1].fx.tail);
        // A compositor that draws fades and transitions draws every one of them.
        let all = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            ..GpuCaps::A0
        };
        for k in 40..=70 {
            let (_, plan) = why(k);
            assert!(plan.reasons(&all, plan.size(u32::MAX)).is_empty(), "frame {k}");
        }
        assert!(why(63).0.is_empty() && why(70).0.is_empty());
        // The export frame is the two layers, A on its tail and B all the way up.
        let motion = planner(&tl, &assets, PlanMode::Motion, &opts(24.0)).at_frame(62).unwrap();
        assert_eq!(motion.layers.len(), 2);
        assert!(motion.layers[0].fx.tail && !motion.layers[1].fx.tail);
        assert_eq!(motion.strength(&motion.layers[1], FadeTint::Alpha), 1.0);
    }

    #[test]
    fn a_stills_tail_is_judged_at_the_start_of_its_frame_and_a_window_closing_inside_one_is_open_for_it() {
        // 30 fps, a 0.61 s dissolve: the tail window closes at 2.61, inside frame 78 (2.6 to 2.6333).
        // A time late in that frame is past the window, and the frame still draws the tail, as the
        // FFmpeg still does (`still_fx`); frame 79 starts after the window and has none.
        let a = asset();
        let mut inc = make_clip(a.id, 10.0, 14.0, 2.0);
        inc.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration: 0.61,
        });
        let tl = single(vec![make_clip(a.id, 0.0, 2.0, 0.0), inc]);
        let still = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0));
        let layers = |t: f64| still.at(t).unwrap().layers.len();
        assert_eq!((layers(2.6), layers(2.6167), layers(2.6299)), (2, 2, 2));
        assert_eq!(layers(2.6334), 1);
        // On the grid the window ends on a frame boundary, and that frame has no tail.
        let grid = single(vec![make_clip(a.id, 0.0, 2.0, 0.0), {
            let mut c = make_clip(a.id, 10.0, 14.0, 2.0);
            c.transition_in = Some(Transition {
                kind: TransitionKind::Crossfade,
                duration: 0.5,
            });
            c
        }]);
        let still = planner(&grid, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0));
        let layers = |t: f64| still.at(t).unwrap().layers.len();
        assert_eq!((layers(2.0 + 14.0 / 30.0), layers(2.5), layers(2.5 + 0.5 / 30.0)), (2, 1, 1));
    }

    #[test]
    fn the_second_half_of_a_dip_is_an_ordinary_frame() {
        // A dip fades the outgoing clip out over the half second before the cut and the incoming
        // one in over the half second after it; it has no tail, and the frames after it are plain.
        let a = asset();
        let mut inc = make_clip(a.id, 10.0, 14.0, 2.0);
        inc.transition_in = Some(Transition {
            kind: TransitionKind::DipToBlack,
            duration: 1.0,
        });
        let tl = single(vec![make_clip(a.id, 0.0, 2.0, 0.0), inc]);
        let still = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(24.0));
        let refused = |k: u64| {
            let plan = still.at(k as f64 / 24.0).unwrap();
            assert!(plan.layers.iter().all(|l| !l.fx.tail), "a dip has no tail");
            !plan.reasons(&GpuCaps::A0, plan.size(u32::MAX)).is_empty()
        };
        // Out: frames 36 (full) to 48; in: 48 to 60 (full). Both ends are plain.
        let verdicts: Vec<_> = [35, 36, 37, 47, 48, 59, 60, 61, 72].into_iter().map(refused).collect();
        assert_eq!(verdicts, [false, false, true, true, true, true, false, false, false]);
    }

    #[test]
    fn a_time_is_the_frame_on_screen_and_a_rate_ffmpeg_refuses_is_an_error() {
        let a = asset();
        let tl = single(vec![make_clip(a.id, 0.0, 40.0, 0.0)]);
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let p = planner(&tl, std::slice::from_ref(&a), mode, &opts(24.0));
            for k in 0..500u64 {
                let t = k as f64 / 24.0;
                // On the boundary (however floating point spelled it), a hair short of it, and
                // most of the way to the next frame.
                for t in [t, t - 1e-9, t + 0.95 / 24.0] {
                    assert_eq!(p.at(t.max(0.0)).unwrap().frame, k as i64, "{mode:?} t = {t}");
                }
            }
            assert_eq!(p.at(-1.0).unwrap().frame, 0);
            let refused = Planner::new(
                &tl,
                std::slice::from_ref(&a),
                &opts(f64::INFINITY),
                PlanRequest {
                    mode,
                    ..PlanRequest::still(FIXED)
                },
            );
            assert!(matches!(refused, Err(Error::InvalidArgument(_))), "{mode:?}");
        }
    }

    #[test]
    fn an_export_frame_with_a_dip_to_white_or_a_full_range_clip_is_refused_where_it_is_not_drawn_exactly() {
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            ..GpuCaps::A0
        };
        let frame = |pix_fmt: &str, size: (u32, u32), fit: Fit, dip: TransitionKind, policy: CompositeColorPolicy| {
            let mut a = asset();
            a.streams[0].pix_fmt = Some(pix_fmt.into());
            a.streams[0].width = Some(size.0);
            a.streams[0].height = Some(size.1);
            let out = make_clip(a.id, 0.0, 4.0, 0.0);
            let mut inc = make_clip(a.id, 4.0, 8.0, 4.0);
            inc.transition_in = Some(Transition {
                kind: dip,
                duration: 1.0,
            });
            let mut tl = single(vec![out, inc]);
            tl.format = Some(Delivery::new(640, 360, fit));
            let plan = Planner::new(
                &tl,
                std::slice::from_ref(&a),
                &opts(30.0),
                PlanRequest {
                    mode: PlanMode::Motion,
                    ..PlanRequest::still(policy)
                },
            )
            .unwrap()
            .at_frame(30)
            .unwrap();
            plan.reasons(&caps, (640, 360))
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        let (white, black) = (TransitionKind::DipToWhite, TransitionKind::DipToBlack);
        let (plain, bt) = (CompositeColorPolicy::FixedBt601, CompositeColorPolicy::BottomLayerTag);
        // Before the dip's fade starts (frame 30 of a clip that dips from 4 s) the export's chain
        // still holds the round trip, so the letterbox is refused there too.
        assert!(frame("yuv420p", (640, 360), Fit::Contain, white, plain).is_empty());
        let why = frame("yuv420p", (1920, 1080), Fit::Contain, white, plain);
        assert!(why.iter().any(|w| w.contains("scaler resizes")), "{why:?}");
        assert!(frame("yuv420p", (1920, 1080), Fit::Contain, black, plain).is_empty());
        let why = frame("yuv420p", (360, 640), Fit::Contain, white, plain);
        assert!(why.iter().any(|w| w.contains("letterboxed")), "{why:?}");
        assert!(frame("yuv420p", (360, 640), Fit::Contain, black, plain).is_empty());
        let why = frame("yuv420p", (360, 640), Fit::Cover, white, plain);
        assert!(
            why.iter().any(|w| w.contains("scaler resizes")) && !why.iter().any(|w| w.contains("letterboxed")),
            "{why:?}"
        );
        let why = frame("rgb24", (640, 360), Fit::Contain, white, plain);
        assert!(why.iter().any(|w| w.contains("not 8-bit limited-range")), "{why:?}");
        assert!(frame("rgb24", (640, 360), Fit::Contain, black, plain).is_empty());
        // A full-range clip is the raw values FFmpeg 9 exports; FFmpeg 6 converts at the decode.
        assert!(frame("yuvj420p", (640, 360), Fit::Contain, black, plain).is_empty());
        let why = frame("yuvj420p", (640, 360), Fit::Contain, black, bt);
        assert!(why.iter().any(|w| w.contains("cut holds a full-range picture")), "{why:?}");
        assert!(frame("yuv420p", (1920, 1080), Fit::Contain, black, bt).is_empty());
        // A full-range clip the scaler resizes is refused in an export frame under FFmpeg 6 too.
        let why = frame("yuvj420p", (1920, 1080), Fit::Contain, black, plain);
        assert!(
            why.iter().any(|w| w.contains("scaler resizes") && w.contains("full-range")),
            "{why:?}"
        );
    }

    #[test]
    fn a_full_range_clip_anywhere_in_the_cut_refuses_every_export_frame_where_ffmpeg_9_flags_the_export_full_range() {
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            ..GpuCaps::A0
        };
        let limited = asset();
        let mut full = asset();
        full.streams[0].pix_fmt = Some("yuvj420p".into());
        let assets = [limited.clone(), full.clone()];
        let cut = |clips: Vec<Vec<Clip>>, policy: CompositeColorPolicy, k: u64| {
            let mut tl = single(Vec::new());
            tl.tracks = clips
                .into_iter()
                .map(|c| {
                    let mut t = Track::new(crate::model::StreamKind::Video, "V");
                    t.clips = c;
                    t
                })
                .collect();
            let plan = Planner::new(
                &tl,
                &assets,
                &opts(30.0),
                PlanRequest {
                    mode: PlanMode::Motion,
                    ..PlanRequest::still(policy)
                },
            )
            .unwrap()
            .at_frame(k)
            .unwrap();
            (plan.layers.len(), plan.reasons(&caps, plan.size(u32::MAX)))
        };
        let (plain, bt) = (CompositeColorPolicy::FixedBt601, CompositeColorPolicy::BottomLayerTag);
        let first = 30;
        let cases: [(&str, Vec<Vec<Clip>>, u64); 5] = [
            (
                "black, then the full-range clip: a frame of the black clip",
                vec![vec![make_clip(limited.id, 0.0, 4.0, 0.0), make_clip(full.id, 0.0, 4.0, 4.0)]],
                first,
            ),
            (
                "the full-range clip, then limited range: a frame of the limited clip",
                vec![vec![make_clip(full.id, 0.0, 4.0, 0.0), make_clip(limited.id, 0.0, 4.0, 4.0)]],
                30 * 6,
            ),
            (
                "a full-range clip on another track, later: a frame before it",
                vec![
                    vec![make_clip(limited.id, 0.0, 8.0, 0.0)],
                    vec![make_clip(full.id, 0.0, 2.0, 5.0)],
                ],
                first,
            ),
            (
                "a gap before the full-range clip",
                vec![vec![make_clip(full.id, 0.0, 2.0, 5.0)]],
                first,
            ),
            (
                "the full-range clip alone",
                vec![vec![make_clip(full.id, 0.0, 2.0, 0.0)]],
                first,
            ),
        ];
        for (name, clips, k) in cases {
            let (_, why) = cut(clips.clone(), bt, k);
            assert!(why.contains(&Unsupported::FullRangeCut), "{name}: {why:?}");
            assert!(
                !why.iter().any(|w| matches!(w, Unsupported::FullRangeNegotiated(_))),
                "{name}: a layer's own reason is a still's: {why:?}"
            );
            // FFmpeg 6 converts the range at the decode, as the compositor does.
            let (_, why) = cut(clips, plain, k);
            assert!(!why.contains(&Unsupported::FullRangeCut), "{name}: {why:?}");
        }
        // A cut of limited-range clips only is not the cut's business.
        let (_, why) = cut(vec![vec![make_clip(limited.id, 0.0, 4.0, 0.0)]], bt, first);
        assert!(!why.contains(&Unsupported::FullRangeCut), "{why:?}");
    }

    #[test]
    fn only_a_full_range_clip_the_export_would_hold_sets_the_cut_flag() {
        use crate::model::StreamKind;
        let limited = asset();
        let mut full = asset();
        full.streams[0].pix_fmt = Some("yuvj420p".into());
        let assets = [limited.clone(), full.clone()];
        let bt = CompositeColorPolicy::BottomLayerTag;
        let holds = |tracks: Vec<Track>, policy: CompositeColorPolicy| {
            let mut tl = single(Vec::new());
            tl.tracks = tracks;
            Planner::new(&tl, &assets, &opts(30.0), PlanRequest::motion(policy))
                .unwrap()
                .canvas()
                .full_range_cut
        };
        let track = |kind: StreamKind, clips: Vec<Clip>, edit: &dyn Fn(&mut Track)| {
            let mut t = Track::new(kind, "T");
            t.clips = clips;
            edit(&mut t);
            t
        };
        let base = || track(StreamKind::Video, vec![make_clip(limited.id, 0.0, 4.0, 0.0)], &|_| {});
        let none = |_: &mut Track| {};
        // The control: the full-range clip on a video track that renders.
        let on_top = || track(StreamKind::Video, vec![make_clip(full.id, 0.0, 2.0, 1.0)], &none);
        assert!(holds(vec![base(), on_top()], bt));
        // (A fact about the cut under any policy: FFmpeg 6, which converts the range at the decode, is
        // let off by the refusal's own policy check, not by the flag.)
        assert!(holds(vec![base(), on_top()], CompositeColorPolicy::FixedBt601));
        // A muted track is not in the graph.
        let muted = track(StreamKind::Video, vec![make_clip(full.id, 0.0, 2.0, 1.0)], &|t| {
            t.muted = true;
        });
        assert!(!holds(vec![base(), muted], bt), "muted");
        // Nor is a disabled clip.
        let mut off = make_clip(full.id, 0.0, 2.0, 1.0);
        off.enabled = false;
        assert!(
            !holds(vec![base(), track(StreamKind::Video, vec![off], &none)], bt),
            "disabled"
        );
        // Nor a track a soloed one shadows.
        let solo = track(StreamKind::Video, vec![make_clip(limited.id, 0.0, 4.0, 0.0)], &|t| {
            t.solo = true;
        });
        assert!(
            !holds(
                vec![solo, track(StreamKind::Video, vec![make_clip(full.id, 0.0, 2.0, 1.0)], &none)],
                bt
            ),
            "solo-shadowed"
        );
        // The soloed track itself is in it.
        let soloed_full = track(StreamKind::Video, vec![make_clip(full.id, 0.0, 2.0, 1.0)], &|t| t.solo = true);
        assert!(holds(vec![base(), soloed_full], bt), "soloed");
        // An audio track's use of the asset (its sound) is not a picture.
        let audio = track(StreamKind::Audio, vec![make_clip(full.id, 0.0, 2.0, 1.0)], &none);
        assert!(!holds(vec![base(), audio], bt), "audio-only use");
    }

    /// A mixed cut is drawn only by a compositor whose conversion (and with it the reading of the deciding clip) is measured: with
    /// none, **every** frame of the cut is refused, the deciding clip's own included (its matrix is the composite's, so nothing
    /// converts it, but the clip that decides is the plan's reading of the graph, which that compositor has not had checked).
    #[test]
    fn a_mixed_cut_is_refused_whole_by_a_compositor_with_no_measured_conversion() {
        let sd = |tag: Option<&str>| {
            let mut a = asset();
            (a.streams[0].width, a.streams[0].height) = (Some(640), Some(360));
            a.streams[0].color_space = tag.map(Into::into);
            a
        };
        let (bt709, untagged) = (sd(Some("bt709")), sd(None));
        let assets = [bt709.clone(), untagged.clone()];
        let plan_of = |clips: &[(&Asset, bool)], frame: u64| {
            let track: Vec<Clip> = clips
                .iter()
                .enumerate()
                .map(|(i, (a, dissolving))| {
                    let mut c = make_clip(a.id, 0.0, 1.0, i as f64);
                    if *dissolving {
                        c.transition_in = Some(Transition {
                            kind: TransitionKind::Crossfade,
                            duration: 0.4,
                        });
                    }
                    c
                })
                .collect();
            Planner::new(
                &single(track),
                &assets,
                &opts(30.0),
                PlanRequest::motion(CompositeColorPolicy::BottomLayerTag),
            )
            .unwrap()
            .at_frame(frame)
            .unwrap()
        };
        let measured = GpuCaps {
            motion: true,
            transitions: true,
            fades: true,
            matrix_convert: true,
            ..GpuCaps::A0
        };
        let unmeasured = GpuCaps {
            matrix_convert: false,
            ..measured
        };
        // The untagged clip dissolves in, so it decides: the first clip (BT.709) is the one that is converted, and frame 5 shows
        // only the first, frame 50 only the second (the deciding clip; the cut is 2 s, frames 0..59).
        for frame in [5, 50] {
            let plan = plan_of(&[(&bt709, false), (&untagged, true)], frame);
            assert!(plan.canvas.mixed_matrices_cut && plan.canvas.cut_matrix.is_some());
            // (The frame covers what it is named for: one layer, and at 50 it is the deciding clip, whose matrix is the composite's.)
            assert_eq!(plan.layers.len(), 1, "frame {frame}");
            assert_eq!(
                plan.layers[0].stream.matrix() == Some(plan.canvas.matrix),
                frame == 50,
                "frame {frame}"
            );
            let size = plan.size(u32::MAX);
            let refused = |caps: &GpuCaps| {
                plan.reasons(caps, size)
                    .iter()
                    .any(|u| matches!(u, Unsupported::MixedMatrices))
            };
            assert!(!refused(&measured), "frame {frame}");
            assert!(refused(&unmeasured), "frame {frame}");
        }
        // A cut of one matrix needs no conversion and no decider.
        let plan = plan_of(&[(&bt709, false), (&bt709, true)], 50);
        assert!(!plan.canvas.mixed_matrices_cut);
        assert!(!plan
            .reasons(&unmeasured, plan.size(u32::MAX))
            .iter()
            .any(|u| matches!(u, Unsupported::MixedMatrices)));
    }

    /// An export's graph holds every clip of the cut: one of another matrix than its neighbour's is converted into it
    /// (FFmpeg 9) on frames where the two are not on screen together too, so the cut says it
    /// (`mixed_matrices_cut`), and a grade (whose way back is that conversion) is refused in it under a
    /// negotiating policy.
    /// FFmpeg 9 makes the matrix of the first clip **on an alpha plane** the composite's for the whole cut (a clip entering
    /// through a dissolve is on one), the first clip's when there is none: the plan's `cut_matrix`, in every frame.
    #[test]
    fn the_cuts_matrix_is_the_first_dissolving_clips_else_the_first_clips() {
        use crate::model::{Transition, TransitionKind};
        let sd = |tag: Option<&str>| {
            let mut a = asset();
            (a.streams[0].width, a.streams[0].height) = (Some(640), Some(360));
            a.streams[0].color_space = tag.map(Into::into);
            a
        };
        let (bt709, untagged, bt2020) = (sd(Some("bt709")), sd(None), sd(Some("bt2020nc")));
        let assets = [bt709.clone(), untagged.clone(), bt2020.clone()];
        let matrix = |clips: &[(&Asset, bool)], frame: u64, policy: CompositeColorPolicy| {
            let track: Vec<Clip> = clips
                .iter()
                .enumerate()
                .map(|(i, (a, dissolving))| {
                    let mut c = make_clip(a.id, 0.0, 1.0, i as f64);
                    if *dissolving {
                        c.transition_in = Some(Transition {
                            kind: TransitionKind::Crossfade,
                            duration: 0.4,
                        });
                    }
                    c
                })
                .collect();
            let planner = Planner::new(&single(track), &assets, &opts(30.0), PlanRequest::motion(policy)).unwrap();
            let plan = planner.at_frame(frame).unwrap();
            (plan.canvas.cut_matrix, plan.canvas.matrix, plan.canvas.unread_decider_in_cut)
        };
        let bt = CompositeColorPolicy::BottomLayerTag;
        let (m709, m601) = (YuvMatrix::Bt709, YuvMatrix::Bt601);
        // No dissolve: the first clip's, in the frames of every clip (a lone later clip is converted into it).
        for frame in [5, 40, 70] {
            assert_eq!(
                matrix(&[(&bt709, false), (&untagged, false), (&bt709, false)], frame, bt),
                (Some(m709), m709, false)
            );
            assert_eq!(matrix(&[(&untagged, false), (&bt709, false)], frame, bt).0, Some(m601));
        }
        // A dissolving clip decides, wherever it is: the first one, whatever follows.
        for frame in [5, 40, 70] {
            assert_eq!(
                matrix(&[(&bt709, false), (&untagged, true), (&bt709, true)], frame, bt),
                (Some(m601), m601, false)
            );
            assert_eq!(
                matrix(&[(&untagged, false), (&bt709, true), (&bt2020, true)], frame, bt).1,
                m709
            );
            assert_eq!(
                matrix(&[(&bt709, false), (&bt709, true), (&untagged, false)], frame, bt).1,
                m709
            );
        }
        // A source with an alpha channel and a keyed zoom or position put a clip's chain on an alpha plane with nothing in it that may
        // carry a converter, so the clip decides as a dissolving one does, on screen or not (measured). An opacity below 1 (an RGB round
        // trip), a rotation, a mask and a chroma key are not measured: such a cut is not read.
        let mut alpha601 = sd(None);
        alpha601.streams[0].pix_fmt = Some("yuva420p".into());
        let assets = [bt709.clone(), untagged.clone(), bt2020, alpha601.clone()];
        let cut_of = |clips: &[(&Asset, bool)], edit: &dyn Fn(usize, &mut Clip), frame: u64| {
            let track: Vec<Clip> = clips
                .iter()
                .enumerate()
                .map(|(i, (a, _))| {
                    let mut c = make_clip(a.id, 0.0, 1.0, i as f64);
                    edit(i, &mut c);
                    c
                })
                .collect();
            let planner = Planner::new(&single(track), &assets, &opts(30.0), PlanRequest::motion(bt)).unwrap();
            let plan = planner.at_frame(frame).unwrap();
            (plan.canvas.cut_matrix, plan.canvas.unread_decider_in_cut)
        };
        let none = |_: usize, _: &mut Clip| {};
        for frame in [5, 40, 70] {
            // The plain 709 clip first, then an alpha source of 601: 601 decides, in the frames of the plain clip too.
            assert_eq!(
                cut_of(&[(&bt709, false), (&alpha601, false)], &none, frame),
                (Some(m601), false)
            );
            // ... and the other way round the alpha source is first.
            assert_eq!(
                cut_of(&[(&alpha601, false), (&bt709, false)], &none, frame),
                (Some(m601), false)
            );
            // A keyed zoom on the second of two plain clips puts it on the plane.
            let zooming = |i: usize, c: &mut Clip| {
                if i == 1 {
                    c.keyframes = [(0.0, 1.0), (0.7, 0.8)]
                        .into_iter()
                        .map(|(time, scale)| crate::model::Keyframe {
                            time,
                            scale,
                            pos_x: 0.0,
                            pos_y: 0.0,
                            rotation: 0.0,
                            opacity: 1.0,
                            easing: Default::default(),
                        })
                        .collect();
                }
            };
            assert_eq!(
                cut_of(&[(&bt709, false), (&untagged, false)], &zooming, frame),
                (Some(m601), false)
            );
            // An opacity below 1 (an RGB round trip in the chain) is not read.
            let faded = |i: usize, c: &mut Clip| {
                if i == 1 {
                    c.transform.opacity = 0.5;
                }
            };
            assert!(cut_of(&[(&bt709, false), (&untagged, false)], &faded, frame).1);
            // A blend mode is not read: the cut says so.
            let blended = |i: usize, c: &mut Clip| {
                if i == 1 {
                    c.blend_mode = crate::model::BlendMode::Screen;
                }
            };
            assert_eq!(
                cut_of(&[(&bt709, false), (&untagged, false)], &blended, frame),
                (Some(m709), true)
            );
        }
        // A number keyed at 1 is no plane: keyframes that hold the zoom still leave the clip as plain as it was.
        let held = |i: usize, c: &mut Clip| {
            if i == 1 {
                c.keyframes = vec![
                    crate::model::Keyframe {
                        time: 0.0,
                        scale: 0.9,
                        pos_x: 0.0,
                        pos_y: 0.0,
                        rotation: 0.0,
                        opacity: 1.0,
                        easing: Default::default(),
                    },
                    crate::model::Keyframe {
                        time: 0.7,
                        scale: 0.9,
                        pos_x: 0.0,
                        pos_y: 0.0,
                        rotation: 0.0,
                        opacity: 1.0,
                        easing: Default::default(),
                    },
                ];
            }
        };
        assert_eq!(cut_of(&[(&bt709, false), (&untagged, false)], &held, 5), (Some(m709), false));
        // A clip on the plane with a colour correction may have a converter in its chain (`eq` takes no alpha): not read.
        let corrected = |i: usize, c: &mut Clip| {
            if i == 1 {
                c.transform.opacity = 0.5;
                c.color.contrast = 1.2;
            }
        };
        assert!(cut_of(&[(&bt709, false), (&untagged, false)], &corrected, 5).1);
        // A dip to white runs `fade c=white` on RGB, so a converter sits in the chain of a clip on the plane that carries one (either
        // side of the cut): such a clip may not be the one whose tag decides, and the cut is not read. Plain clips dipping are unaffected.
        let dipping = |i: usize, c: &mut Clip| {
            if i == 1 {
                c.transition_in = Some(Transition {
                    kind: TransitionKind::DipToWhite,
                    duration: 0.4,
                });
            }
        };
        for frame in [5, 40, 70] {
            for clips in [
                [(&alpha601, false), (&untagged, false)],
                [(&untagged, false), (&alpha601, false)],
            ] {
                assert!(cut_of(&clips, &dipping, frame).1, "{frame}");
                assert!(!cut_of(&clips, &none, frame).1, "{frame}");
            }
            assert!(!cut_of(&[(&bt709, false), (&untagged, false)], &dipping, frame).1, "{frame}");
        }
        // A dissolving clip that dips to white on its way out is the same: it is tied and carries the fade.
        let dissolving_then_dipping = |i: usize, c: &mut Clip| {
            if i > 0 {
                c.transition_in = Some(Transition {
                    kind: if i == 1 {
                        TransitionKind::Crossfade
                    } else {
                        TransitionKind::DipToWhite
                    },
                    duration: 0.4,
                });
            }
        };
        let three = [(&bt709, false), (&untagged, false), (&bt709, false)];
        assert!(cut_of(&three, &dissolving_then_dipping, 5).1);
        // The export visits a track's clips in start-time order: stored later-first, the earlier clip decides.
        let swapped = |i: usize, c: &mut Clip| c.timeline_start = if i == 0 { 1.0 } else { 0.0 };
        for frame in [5, 40] {
            assert_eq!(cut_of(&[(&bt709, false), (&untagged, false)], &swapped, frame).0, Some(m601));
        }
        // One matrix, or FFmpeg 6: nothing to decide.
        assert_eq!(matrix(&[(&bt709, false), (&bt709, true)], 10, bt).0, None);
        assert_eq!(
            matrix(&[(&bt709, false), (&untagged, true)], 10, CompositeColorPolicy::FixedBt601).0,
            None
        );
    }

    #[test]
    fn a_cut_that_mixes_colour_matrices_refuses_a_grade_in_every_frame_of_it_under_ffmpeg_9() {
        use crate::model::{Grade, Wheel, Wheels};
        use crate::plan_caps::GradeKinds;
        let caps = GpuCaps {
            motion: true,
            grade: GradeKinds::ALL,
            ..GpuCaps::A0
        };
        // Standard definition, so that an untagged clip is read as BT.601 and not labelled BT.709 (an untagged HD
        // clip beside a matrix-naming one is, which makes them one matrix).
        let sd = || {
            let mut a = asset();
            (a.streams[0].width, a.streams[0].height) = (Some(640), Some(360));
            a
        };
        let untagged = sd();
        let mut phone = sd();
        phone.streams[0].color_space = Some("bt709".into());
        let mut pal = sd();
        pal.streams[0].color_space = Some("bt470bg".into());
        let hd = asset();
        let mut png = sd();
        png.streams[0].pix_fmt = Some("rgb24".into());
        let assets = [untagged.clone(), phone.clone(), pal.clone(), hd.clone(), png.clone()];
        let (plain, bt) = (CompositeColorPolicy::FixedBt601, CompositeColorPolicy::BottomLayerTag);
        let graded = Grade {
            wheels: Some(Wheels {
                midtones: Wheel {
                    x: 0.2,
                    y: 0.1,
                    lightness: 0.05,
                },
                ..Wheels::default()
            }),
            ..Grade::default()
        };
        // The cut: `first` for a second, then `second`; the graded clip is the one whose frame is asked.
        let cut = |first: &Asset, second: &Asset, policy: CompositeColorPolicy, mode_still: bool| {
            let mut a = make_clip(first.id, 0.0, 1.0, 0.0);
            a.grade = graded.clone();
            let b = make_clip(second.id, 0.0, 1.0, 1.0);
            let tl = single(vec![a, b]);
            let req = if mode_still {
                PlanRequest::still(policy)
            } else {
                PlanRequest::motion(policy)
            };
            let planner = Planner::new(&tl, &assets, &opts(30.0), req).unwrap();
            let plan = if mode_still {
                planner.at(0.5).unwrap()
            } else {
                planner.at_frame(10).unwrap()
            };
            let flag = plan.canvas.mixed_matrices_cut;
            (flag, plan.reasons(&caps, plan.size(u32::MAX)))
        };
        let mixes = |why: &[Unsupported]| {
            why.iter()
                .any(|w| matches!(w, Unsupported::GradeWith(_, m) if m.contains("mixes colour matrices")))
        };
        // BT.601 (untagged) beside BT.709, either way round: every frame of the graded clip, in an export.
        for (a, b) in [(&untagged, &phone), (&phone, &untagged), (&pal, &phone)] {
            let (flag, why) = cut(a, b, bt, false);
            assert!(flag && mixes(&why), "{why:?}");
            // FFmpeg 6 takes each layer as it is.
            let (flag, why) = cut(a, b, plain, false);
            assert!(flag && !mixes(&why), "{why:?}");
            // A still's graph is the layers on screen: the one clip.
            let (flag, why) = cut(a, b, bt, true);
            assert!(!flag && !mixes(&why), "{why:?}");
        }
        // One matrix is not a mix: untagged beside a BT.601 tag, the same clip twice, an untagged HD clip (which the
        // graph labels BT.709) beside a BT.709 one, and an RGB picture (its own business) beside anything.
        for (a, b) in [
            (&untagged, &pal),
            (&untagged, &untagged),
            (&phone, &phone),
            (&hd, &phone),
            (&untagged, &png),
        ] {
            let (flag, why) = cut(a, b, bt, false);
            assert!(
                !flag && !mixes(&why),
                "{:?} {why:?}",
                (&a.streams[0].color_space, &b.streams[0].color_space)
            );
        }
    }

    /// A `yuv420p` flagged `pc` is FFmpeg 9's flagged-export cut like a `yuvj` clip, and FFmpeg 6's raw
    /// fade (nothing converts its range ahead of the fade) in the frames the fade runs in, a plain frame of
    /// it being exact there.
    #[test]
    fn a_yuv420p_flagged_full_range_refuses_the_cut_under_ffmpeg_9_and_its_fade_under_both() {
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            ..GpuCaps::A0
        };
        let limited = asset();
        let mut flagged = asset();
        flagged.streams[0].color_range = Some("pc".into());
        let mut tv = asset();
        tv.streams[0].color_range = Some("tv".into());
        let (plain, bt) = (CompositeColorPolicy::FixedBt601, CompositeColorPolicy::BottomLayerTag);
        let at = |a: &Asset, fade: f64, policy: CompositeColorPolicy, k: u64| {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            c.fade_in = fade;
            let tl = single(vec![c]);
            let plan = Planner::new(&tl, std::slice::from_ref(a), &opts(30.0), PlanRequest::motion(policy))
                .unwrap()
                .at_frame(k)
                .unwrap();
            plan.reasons(&caps, plan.size(u32::MAX))
        };
        // Plain: FFmpeg 9 flags the export full range (the cut's reason); FFmpeg 6 draws it to the level.
        assert!(at(&flagged, 0.0, bt, 10).contains(&Unsupported::FullRangeCut));
        assert_eq!(at(&flagged, 0.0, plain, 10), vec![]);
        // Not flagged, or flagged limited: as before.
        for a in [&limited, &tv] {
            assert_eq!(at(a, 1.0, bt, 10), vec![]);
            assert_eq!(at(a, 1.0, plain, 10), vec![]);
        }
        // The fade: refused under FFmpeg 6 in the frames it runs in (frame 10 of a 1 s fade) and drawn after it.
        let why = at(&flagged, 1.0, plain, 10);
        assert!(matches!(why.as_slice(), [Unsupported::FullRangeNegotiated(_)]), "{why:?}");
        assert_eq!(at(&flagged, 1.0, plain, 60), vec![], "the fade is over");
        // Under FFmpeg 9 the cut is the reason, and a layer's own is a still's.
        let why = at(&flagged, 1.0, bt, 10);
        assert!(why.contains(&Unsupported::FullRangeCut), "{why:?}");
        assert!(
            !why.iter().any(|w| matches!(w, Unsupported::FullRangeNegotiated(_))),
            "{why:?}"
        );
        // ffprobe prints `pc` for an RGB picture and a gray one on every FFmpeg: not a flag, no cut.
        for fmt in ["rgb24", "bgr0", "gray"] {
            let mut flat = asset();
            flat.streams[0].pix_fmt = Some(fmt.into());
            flat.streams[0].color_range = Some("pc".into());
            let tl = single(vec![make_clip(flat.id, 0.0, 4.0, 0.0)]);
            let plan = Planner::new(&tl, std::slice::from_ref(&flat), &opts(30.0), PlanRequest::motion(bt))
                .unwrap()
                .at_frame(10)
                .unwrap();
            assert!(!plan.canvas.full_range_cut, "{fmt}");
        }
    }

    #[test]
    fn a_deeper_than_8_bit_picture_may_be_full_range_only_where_ffmpeg_9_handles_it_raw() {
        let mut limited = asset();
        limited.streams[0].pix_fmt = Some("yuv420p".into());
        let mut deep = asset();
        deep.streams[0].pix_fmt = Some("yuv420p10le".into());
        let assets = [limited.clone(), deep.clone()];
        let holds = |policy: CompositeColorPolicy| {
            let mut tl = single(Vec::new());
            let mut t = Track::new(crate::model::StreamKind::Video, "V");
            t.clips = vec![make_clip(limited.id, 0.0, 4.0, 0.0), make_clip(deep.id, 0.0, 2.0, 4.0)];
            tl.tracks = vec![t];
            Planner::new(&tl, &assets, &opts(30.0), PlanRequest::motion(policy))
                .unwrap()
                .canvas()
                .full_range_cut
        };
        // The file's range tag is not recorded, so a 10-bit picture is not known to be limited.
        assert!(holds(CompositeColorPolicy::BottomLayerTag));
        assert!(holds(CompositeColorPolicy::Unknown));
        assert!(!holds(CompositeColorPolicy::FixedBt601), "FFmpeg 6 draws 10-bit to the level");
        for (fmt, high) in [
            ("yuv420p10le", true),
            ("yuv420p12le", true),
            ("yuv444p10le", true),
            ("yuv422p16le", true),
            ("p010le", true),
            ("gray10le", true),
            ("yuv420p", false),
            ("gray", false),
            ("rgb24", false),
            ("gbrp10le", false),
            ("yuvj420p", false),
        ] {
            assert_eq!(crate::model::pix_fmt_is_high_bit(fmt), high, "{fmt}");
        }
    }

    #[test]
    fn a_slide_travels_the_whole_padded_frame_and_a_keyframed_clip_is_not_padded() {
        let a = asset();
        let out = make_clip(a.id, 0.0, 2.0, 0.0);
        let mut inc = make_clip(a.id, 10.0, 14.0, 2.0);
        inc.transition_in = Some(Transition {
            kind: TransitionKind::SlideLeft,
            duration: 2.0,
        });
        let tl = single(vec![out, inc]);
        let plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0))
            .at_frame(90)
            .unwrap();
        let layer = &plan.layers[1];
        assert_eq!(layer.fx.motion, (0.5, 0.0));
        let (w, h) = (plan.canvas.width, plan.canvas.height);
        let geom = plan.layer_geometry(layer, (w, h)).unwrap();
        // Half a frame to the right, truncated to the 4:2:0 grid; the matte travels with it.
        assert_eq!((geom.origin, geom.matte), ((960, 0), false));
        assert_eq!(geom.layer, (w, h));

        // A keyframed clip that happens to sit at identity is centred by the overlay rather
        // than padded, in the export and in the still alike; only the export's zoom is a second
        // `scale` (`eval=frame`), the still's sampled 1 none.
        let mut clip = make_clip(a.id, 0.0, 4.0, 0.0);
        clip.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(2.0, 1.0, 0.0)];
        let mut tl = single(vec![clip]);
        tl.format = Some(Delivery::new(1080, 1920, Fit::Contain));
        let geometry = |mode| {
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &opts(30.0))
                .at_frame(30)
                .unwrap();
            plan.layer_geometry(&plan.layers[0], (1080, 1920)).unwrap()
        };
        let (still, export) = (geometry(PlanMode::Still), geometry(PlanMode::Motion));
        assert!(!still.matte && still.stages.len() == 1);
        assert!(!export.matte && export.stages.len() == 2);
        assert_eq!((export.picture, export.origin), ((1080, 608), (0, 656)));
        assert_eq!((still.picture, still.origin), (export.picture, export.origin));
        // ... where an unkeyed clip at identity is padded in both.
        let mut tl = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
        tl.format = Some(Delivery::new(1080, 1920, Fit::Contain));
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &opts(30.0))
                .at_frame(30)
                .unwrap();
            let geom = plan.layer_geometry(&plan.layers[0], (1080, 1920)).unwrap();
            assert!(geom.matte && geom.stages.len() == 1, "{mode:?}");
        }
    }

    #[test]
    fn an_export_frame_carries_the_alpha_its_geq_writes_for_a_keyed_opacity() {
        use crate::model::PropertyKey;
        let a = asset();
        let mut clip = make_clip(a.id, 0.0, 4.0, 0.25);
        clip.set_property_keys(
            Property::Opacity,
            vec![
                PropertyKey::new(0.0, 1.0),
                PropertyKey::new(0.6, 0.3),
                PropertyKey::new(1.3, 0.75),
            ],
        );
        let curve = clip.property_curve(Property::Opacity);
        let tl = single(vec![clip]);
        for (fps, (num, den)) in [(30.0, (30, 1)), (30000.0 / 1001.0, (30000, 1001))] {
            let motion = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(fps));
            for k in 8..60u64 {
                let plan = motion.at_frame(k).unwrap();
                let want = (keyframe_value(&curve, ffmpeg_frame_time(k, num, den), 0.25) * 255.0) as u8;
                assert_eq!(plan.layers[0].keyed_alpha, Some(want), "{fps} fps frame {k}");
            }
        }
        // A still runs the same `geq` with the value it samples (the transform's, which it writes); a curve that never leaves
        // 1 has no `geq`.
        let still = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0))
            .at(1.0)
            .unwrap();
        let sampled = still.layers[0].transform.opacity;
        assert_eq!(still.layers[0].keyed_opacity, Some(sampled));
        assert_eq!(still.layers[0].keyed_alpha, Some((sampled * 255.0) as u8));
        let mut opaque = make_clip(a.id, 0.0, 4.0, 0.0);
        opaque.set_property_keys(
            Property::Opacity,
            vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(1.0, 1.0)],
        );
        let tl = single(vec![opaque]);
        let plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0))
            .at_frame(10)
            .unwrap();
        assert_eq!(plan.layers[0].keyed_alpha, None);
    }

    #[test]
    fn a_keyed_opacity_shares_its_geq_with_a_mask_and_a_chroma_key_alone_is_drawn_under_it() {
        use crate::model::{PropertyKey, VideoEffect};
        let a = asset();
        let assets = [a.clone()];
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            keyed_opacity: true,
            keyed_zoom: true,
            placement: false,
            placed_chroma: false,
            resize_444: false,
            file_range: false,
            behaviors: false,
            keyed_color: true,
            mask: true,
            text: true,
            svg: false,
            reframe: true,
            hdr: true,
            effects: EffectKinds::ALL,
            still_motion: crate::plan_caps::StillKinds::NONE,
            grade: crate::plan_caps::GradeKinds::NONE,
            exact_scaler: false,
            scalers: crate::plan_caps::ScalerKinds::NONE,
            blur_fill: false,
            matte_effects: false,
            matrix_convert: false,
            matrix_convert_scaled: false,
            matrix_convert_fill: false,
            scaler_approximate: false,
            translucent_approximate: false,
            translucent_odd: false,
            blur_lanes: 0,
            graph_threads: None,
            ten_bit: TenBitKinds::NONE,
            blend: crate::plan_caps::BlendKinds::NONE,
            blend_extras: crate::plan_caps::BlendExtras::NONE,
        };
        let holding = |edit: &dyn Fn(&mut Clip)| {
            let mut clip = make_clip(a.id, 0.0, 4.0, 0.0);
            clip.set_property_keys(
                Property::Opacity,
                vec![
                    PropertyKey::new(0.0, 1.0),
                    PropertyKey::new(1.0, 1.0),
                    PropertyKey::new(2.0, 0.3),
                ],
            );
            edit(&mut clip);
            planner(&single(vec![clip]), &assets, PlanMode::Motion, &opts(30.0))
        };
        let why = |p: &Planner, frame: u64| {
            let plan = p.at_frame(frame).unwrap();
            (plan.layers[0].keyed_alpha, plan.reasons(&caps, plan.size(u32::MAX)))
        };
        // Alone, on every frame.
        let bare = holding(&|_| {});
        for frame in [15, 45, 70] {
            assert!(why(&bare, frame).1.is_empty(), "frame {frame}");
        }
        // Under a mask one `geq` multiplies both, in `f64`: drawn where the curve holds 1 and once it falls (the plan carries the curve's value
        // the `u8` is the truncation of).
        let masked = holding(&|c| c.mask = Some(Mask::default()));
        assert_eq!(why(&masked, 15), (Some(255), vec![]));
        let (alpha, below) = why(&masked, 45);
        assert_eq!(alpha, Some(165));
        assert!(below.is_empty(), "{below:?}");
        let plan = masked.at_frame(45).unwrap();
        let curve = plan.layers[0].keyed_opacity.expect("the curve's value");
        assert_eq!((curve * 255.0) as u8, 165);
        assert!(curve > 0.0 && curve < 1.0, "{curve}");
        assert_eq!(masked.at_frame(15).unwrap().layers[0].keyed_opacity, Some(1.0));
        assert_eq!(
            bare.at_frame(45).unwrap().layers[0].keyed_opacity,
            plan.layers[0].keyed_opacity
        );
        // A blend mode on it is beyond the blend chain's probe.
        let blended = holding(&|c| {
            c.mask = Some(Mask::default());
            c.blend_mode = crate::BlendMode::Multiply;
        });
        let (_, why_blended) = why(&blended, 45);
        assert!(
            why_blended
                .iter()
                .any(|u| matches!(u, Unsupported::MaskWith(_, w) if w.contains("blended layer below full opacity"))),
            "{why_blended:?}"
        );
        // Under a chroma key `alpha(X,Y)` reads the key's plane (a plane's last column and row one in on some builds) and the one `geq`
        // multiplies the curve into its levels: drawn, on the frames where the curve holds 1 as on the others.
        let keyed = holding(&|c| {
            c.effects = vec![VideoEffect::ChromaKey {
                color: "green".into(),
                similarity: 0.15,
                blend: 0.1,
            }];
        });
        for frame in [15, 45, 70] {
            let (alpha, why) = why(&keyed, frame);
            assert!(alpha.is_some(), "frame {frame}");
            assert_eq!(why, vec![], "frame {frame}");
        }
        // A mask over the key is not (the compositor draws one alpha plane), nor is a blend mode on it below full opacity.
        let both = holding(&|c| {
            c.mask = Some(Mask::default());
            c.effects = vec![VideoEffect::ChromaKey {
                color: "green".into(),
                similarity: 0.15,
                blend: 0.1,
            }];
        });
        let (_, why_both) = why(&both, 45);
        assert!(
            why_both
                .iter()
                .any(|u| matches!(u, Unsupported::MaskWith(_, w) if w.contains("chroma key"))),
            "{why_both:?}"
        );
        let blended_key = holding(&|c| {
            c.blend_mode = crate::BlendMode::Multiply;
            c.effects = vec![VideoEffect::ChromaKey {
                color: "green".into(),
                similarity: 0.15,
                blend: 0.1,
            }];
        });
        let (_, why_blended_key) = why(&blended_key, 45);
        assert!(
            why_blended_key.iter().any(
                |u| matches!(u, Unsupported::Effects(_, w) if w.contains("chroma key on a blended layer below full opacity"))
            ),
            "{why_blended_key:?}"
        );
        // A still runs the export's `geq` too, with the value it samples: at 1 (alpha 255, the `geq` there all the same) and
        // fallen below it, a chroma key under it is drawn as under the export's.
        let mut sampled = make_clip(a.id, 0.0, 4.0, 0.0);
        sampled.effects = vec![VideoEffect::ChromaKey {
            color: "green".into(),
            similarity: 0.15,
            blend: 0.1,
        }];
        sampled.set_property_keys(
            Property::Opacity,
            vec![
                PropertyKey::new(0.0, 1.0),
                PropertyKey::new(1.0, 1.0),
                PropertyKey::new(2.0, 0.3),
            ],
        );
        let still = planner(&single(vec![sampled]), &assets, PlanMode::Still, &opts(30.0));
        let held = still.at(0.5).unwrap();
        assert_eq!(
            (held.layers[0].keyed_alpha, held.layers[0].keyed_opacity),
            (Some(255), Some(1.0))
        );
        assert!(held.reasons(&caps, held.size(u32::MAX)).is_empty());
        let falling = still.at(1.5).unwrap();
        assert_eq!(falling.layers[0].keyed_opacity, Some(falling.layers[0].transform.opacity));
        assert!(falling.layers[0].keyed_alpha.is_some_and(|a| a < 255));
        assert_eq!(falling.reasons(&caps, falling.size(u32::MAX)), vec![]);
    }

    /// A keyed opacity copies the picture's samples through its `geq`, so it neither adds a full-range reason
    /// nor hides one: a flagged `yuv420p` under a chroma key is refused for the key (naming the flag) alone,
    /// and under no effect it is drawn like a plain layer.
    #[test]
    fn a_keyed_opacity_on_a_flagged_full_range_picture_adds_nothing_to_its_reasons() {
        use crate::model::{PropertyKey, VideoEffect};
        let mut flagged = asset();
        flagged.streams[0].color_range = Some("pc".into());
        let caps = GpuCaps {
            motion: true,
            keyed_opacity: true,
            effects: EffectKinds::ALL,
            ..GpuCaps::A0
        };
        let why = |key: bool| {
            let mut clip = make_clip(flagged.id, 0.0, 4.0, 0.0);
            clip.set_property_keys(
                Property::Opacity,
                vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 0.3)],
            );
            if key {
                clip.effects = vec![VideoEffect::ChromaKey {
                    color: "green".into(),
                    similarity: 0.15,
                    blend: 0.1,
                }];
            }
            let plan = Planner::new(
                &single(vec![clip]),
                std::slice::from_ref(&flagged),
                &opts(30.0),
                PlanRequest::motion(FIXED),
            )
            .unwrap()
            .at_frame(30)
            .unwrap();
            assert!(plan.layers[0].keyed_alpha.is_some_and(|a| a < 255));
            plan.reasons(&caps, plan.size(u32::MAX))
        };
        assert_eq!(why(false), vec![]);
        let keyed = why(true);
        let effect = |what: &str| {
            keyed
                .iter()
                .any(|u| matches!(u, Unsupported::Effects(_, w) if w.contains(what)))
        };
        assert!(effect("flagged full range"), "{keyed:?}");
        assert!(!effect("keyed opacity"), "{keyed:?}");
        assert_eq!(keyed.len(), 1, "{keyed:?}");
    }

    #[test]
    fn what_the_compositor_may_not_draw_is_a_function_of_the_plan_and_its_caps() {
        let a = asset();
        let mut clip = make_clip(a.id, 0.0, 4.0, 0.0);
        clip.effects = vec![VideoEffect::Blur { sigma: 2.0 }, VideoEffect::Grayscale];
        clip.mask = Some(Mask::default());
        clip.fade_in = 2.0;
        let mut tl = single(vec![clip]);
        tl.overlays.push(TextOverlay::new("hi", 0.0, 4.0));
        let plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &ExportOptions::default())
            .at(0.5)
            .unwrap();
        let size = plan.size(u32::MAX);
        let why = plan.reasons(&GpuCaps::A0, size);
        assert!(has(&why, |u| matches!(u, Unsupported::Effects(..))));
        assert!(has(&why, |u| matches!(u, Unsupported::Mask(_))));
        assert!(has(&why, |u| matches!(u, Unsupported::Fade(_, _, false))));
        assert!(has(&why, |u| matches!(u, Unsupported::Text)));
        // A0's answer is the answer `unsupported_reasons_at` has always given, as text.
        assert_eq!(
            plan.unsupported_reasons_at(size),
            why.iter().map(ToString::to_string).collect::<Vec<_>>()
        );
        // Each ability removes its own reason and no other; effects one kind at a time.
        let blur = GpuCaps {
            effects: EffectKinds::BLUR,
            ..GpuCaps::A0
        };
        assert!(has(&plan.reasons(&blur, size), |u| matches!(u, Unsupported::Effects(..))));
        let both = EffectKinds::BLUR.union(EffectKinds::GRAYSCALE);
        let flips: [(GpuCaps, Gone); 3] = [
            (
                GpuCaps {
                    effects: both,
                    ..GpuCaps::A0
                },
                |u| matches!(u, Unsupported::Effects(..)),
            ),
            (
                GpuCaps {
                    mask: true,
                    ..GpuCaps::A0
                },
                |u| matches!(u, Unsupported::Mask(_)),
            ),
            (
                GpuCaps {
                    text: true,
                    ..GpuCaps::A0
                },
                |u| matches!(u, Unsupported::Text),
            ),
        ];
        for (caps, gone) in flips {
            let now = plan.reasons(&caps, size);
            assert!(!has(&now, gone), "{now:?}");
            assert_eq!(now.len(), why.len() - 1, "{now:?}");
        }
        // Fades are `caps.fades`' in a still plan (it holds the fades the FFmpeg still draws) and in a
        // Motion one (frame 15 of 30 fps is 0.5 s) alike.
        let fading = GpuCaps {
            fades: true,
            transitions: true,
            ..GpuCaps::A0
        };
        assert!(!has(&plan.reasons(&fading, size), |u| matches!(u, Unsupported::Fade(..))));
        let export = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0))
            .at_frame(15)
            .unwrap();
        let motion = GpuCaps {
            motion: true,
            ..GpuCaps::A0
        };
        assert!(has(&export.reasons(&motion, size), |u| matches!(u, Unsupported::Fade(..))));
        let now = export.reasons(&GpuCaps { fades: true, ..motion }, size);
        assert!(!has(&now, |u| matches!(u, Unsupported::Fade(..))), "{now:?}");
        let all = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            keyed_opacity: true,
            keyed_zoom: true,
            placement: false,
            placed_chroma: false,
            resize_444: false,
            file_range: false,
            behaviors: false,
            keyed_color: true,
            mask: true,
            text: true,
            svg: false,
            reframe: true,
            hdr: true,
            effects: EffectKinds::ALL,
            still_motion: crate::plan_caps::StillKinds::NONE,
            grade: crate::plan_caps::GradeKinds::NONE,
            exact_scaler: false,
            scalers: crate::plan_caps::ScalerKinds::NONE,
            blur_fill: false,
            matte_effects: false,
            matrix_convert: false,
            matrix_convert_scaled: false,
            matrix_convert_fill: false,
            scaler_approximate: false,
            translucent_approximate: false,
            translucent_odd: false,
            blur_lanes: 0,
            graph_threads: None,
            ten_bit: TenBitKinds::NONE,
            blend: crate::plan_caps::BlendKinds::NONE,
            blend_extras: crate::plan_caps::BlendExtras::NONE,
        };
        // (The overlay names the shipped default font, which a text pass can draw.)
        assert_eq!(plan.reasons(&all, size), vec![]);
        assert_eq!(export.reasons(&all, size), vec![]);
        // Without a file to name — the default could not be written — no text pass has anything to draw.
        let mut unnamed = export;
        unnamed.overlays[0].font_file = None;
        assert_eq!(unnamed.reasons(&all, size), vec![Unsupported::TextWithoutFont]);
    }

    /// The blurred fill is decided per layer, from the clip (placed by the plain fit, not see-through: the same answer
    /// as the graph's `takes_blur_fill`) and the render size (a picture that is the shape of the frame has no bars), and
    /// a compositor that draws it is asked for what it cannot: another pixel format, an HDR picture, a shrink into the
    /// thumbnail past what the scaler comparison reaches, a frame too small for the box blur.
    #[test]
    fn a_blurred_fill_is_judged_per_layer_and_by_the_render_size_and_refused_for_what_it_cannot_draw() {
        let caps = GpuCaps {
            blur_fill: true,
            exact_scaler: true,
            ..GpuCaps::A0
        };
        let blur = |w, h| ExportOptions {
            resolution: Some((w, h)),
            fit: Fit::Blur,
            ..opts(30.0)
        };
        let why = |tl: &Timeline, a: &Asset, o: &ExportOptions, size: Option<(u32, u32)>, caps: &GpuCaps| {
            let plan = planner(tl, std::slice::from_ref(a), PlanMode::Still, o).at_frame(15).unwrap();
            plan.reasons(caps, size.unwrap_or_else(|| plan.size(u32::MAX)))
        };
        let a = asset();
        let plain = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
        // The layer's own answer: the shape of the picture the graph judges the frame by, when the clip takes the fill.
        let plan = planner(&plain, std::slice::from_ref(&a), PlanMode::Still, &blur(1080, 1920))
            .at_frame(15)
            .unwrap();
        assert_eq!(plan.layers[0].blur_fill, Some((1920, 1080)));
        let plan = planner(&plain, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0))
            .at_frame(15)
            .unwrap();
        assert_eq!(plan.layers[0].blur_fill, None, "no fill unless the delivery fits over one");
        // ... a clip placed by a transform, keyed, masked or see-through does not take it.
        for (name, edit) in [
            (
                "zoomed",
                Box::new(|c: &mut Clip| c.transform.scale = 0.5) as Box<dyn Fn(&mut Clip)>,
            ),
            ("moved", Box::new(|c: &mut Clip| c.transform.pos_x = 0.1)),
            ("translucent", Box::new(|c: &mut Clip| c.transform.opacity = 0.5)),
            (
                "masked",
                Box::new(|c: &mut Clip| {
                    c.mask = Some(Mask {
                        shape: crate::model::MaskShape::Rect,
                        x: 0.5,
                        y: 0.5,
                        width: 0.5,
                        height: 0.5,
                        feather: 0.0,
                        inverted: false,
                    });
                }),
            ),
            (
                "keyed",
                Box::new(|c: &mut Clip| c.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(1.0, 1.2, 0.0)]),
            ),
        ] {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            edit(&mut c);
            let plan = planner(&single(vec![c]), std::slice::from_ref(&a), PlanMode::Still, &blur(1080, 1920))
                .at_frame(15)
                .unwrap();
            assert_eq!(plan.layers[0].blur_fill, None, "{name}");
        }
        // A colour keyed but no transform is still placed by the plain fit (the graph asks the clip's transform alone).
        // The shape is judged at the render size: 1920x1080 in a frame of its own shape has nothing to fill.
        let plan = planner(&plain, std::slice::from_ref(&a), PlanMode::Still, &blur(1920, 1080))
            .at_frame(15)
            .unwrap();
        assert_eq!(plan.layers[0].blur_fill, Some((1920, 1080)));
        assert!(plan.blur_fill(&plan.layers[0], (1920, 1080)).unwrap().is_none());
        assert!(plan.blur_fill(&plan.layers[0], (540, 960)).unwrap().is_some());
        assert!(!why(&plain, &a, &blur(1920, 1080), None, &GpuCaps::A0)
            .iter()
            .any(|u| matches!(u, Unsupported::BlurFill)));
        // Without the pass, or without the exact scaler under it, a frame with bars to fill is refused once.
        for caps in [
            GpuCaps::A0,
            GpuCaps {
                blur_fill: true,
                ..GpuCaps::A0
            },
            GpuCaps {
                exact_scaler: true,
                ..GpuCaps::A0
            },
        ] {
            let refused = why(&plain, &a, &blur(1080, 1920), None, &caps);
            assert_eq!(
                refused.iter().filter(|u| matches!(u, Unsupported::BlurFill)).count(),
                1,
                "{refused:?}"
            );
        }
        assert_eq!(why(&plain, &a, &blur(1080, 1920), None, &caps), vec![]);
        // What a compositor with the pass cannot draw, by layer.
        let layer_with = |pix: Option<&str>, edit: &dyn Fn(&mut Asset)| {
            let mut a = asset();
            a.streams[0].pix_fmt = pix.map(String::from);
            edit(&mut a);
            let tl = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
            why(&tl, &a, &blur(1080, 1920), None, &caps)
        };
        let detail = |reasons: &[Unsupported]| {
            reasons
                .iter()
                .filter_map(|u| match u {
                    Unsupported::BlurFillWith(_, d) => Some(*d),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(detail(&layer_with(Some("yuv420p"), &|_| {})), Vec::<&str>::new());
        for pix in [
            "yuv422p",
            "yuv444p",
            "yuv420p10le",
            "gray",
            "rgb24",
            "yuvj420p",
            "nv12",
            "yuv420p12le",
        ] {
            let d = detail(&layer_with(Some(pix), &|_| {}));
            assert_eq!(d.len(), 1, "{pix}: {d:?}");
            assert!(d[0].contains("not 8-bit `yuv420p`"), "{pix}: {d:?}");
        }
        assert_eq!(
            detail(&layer_with(None, &|_| {})).len(),
            1,
            "an unrecorded format is not known to be 4:2:0"
        );
        let pc = detail(&layer_with(Some("yuv420p"), &|a| {
            a.streams[0].color_range = Some("pc".into());
        }));
        assert!(pc.len() == 1 && pc[0].contains("full-range"), "{pc:?}");
        // A shrink into the thumbnail past 63:1: a 4000-wide picture into a 1080x1920 frame's 134x240 (a cover of 427x240
        // for a 16:9 picture: 9.4:1) is fine, a picture 63 times wider than its cover is not.
        let wide = |w: u32, h: u32| {
            let mut a = test_asset(vec![video_stream(w, h, 30.0)]);
            a.streams[0].pix_fmt = Some("yuv420p".into());
            let tl = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
            why(&tl, &a, &blur(1080, 1920), None, &caps)
        };
        assert_eq!(detail(&wide(3840, 2160)), Vec::<&str>::new());
        let steep = detail(&wide(40000, 22500));
        assert!(steep.len() == 1 && steep[0].contains("63:1"), "{steep:?}");
        // (20000 wide, 47:1 of its cover, is inside now.)
        assert_eq!(detail(&wide(20000, 11250)), Vec::<&str>::new());
        // A frame too small for the box blur: 32x32's 4x4 thumbnail has 2-sample chroma lines.
        let tiny = why(&plain, &a, &blur(32, 32), None, &caps);
        assert!(
            tiny.iter()
                .any(|u| matches!(u, Unsupported::BlurFillWith(_, d) if d.contains("too small"))),
            "{tiny:?}"
        );
        // An HDR picture is tone-mapped ahead of the fit and composes in 10 bits.
        let mut hdr = asset();
        hdr.streams[0].color_transfer = Some("arib-std-b67".into());
        hdr.streams[0].color_primaries = Some("bt2020".into());
        hdr.streams[0].color_space = Some("bt2020nc".into());
        let tl = single(vec![make_clip(hdr.id, 0.0, 4.0, 0.0)]);
        let reasons = why(&tl, &hdr, &blur(1080, 1920), None, &caps);
        assert!(
            reasons
                .iter()
                .any(|u| matches!(u, Unsupported::BlurFillWith(_, d) if d.contains("HDR"))),
            "{reasons:?}"
        );
    }

    #[test]
    fn an_export_frame_is_refused_for_what_only_the_export_graph_does() {
        let a = asset();
        let mut fade = make_clip(a.id, 0.0, 4.0, 0.0);
        fade.keyframes = vec![
            Keyframe {
                opacity: 0.2,
                ..keyed(0.0, 1.0, 0.0)
            },
            keyed(2.0, 1.0, 0.0),
        ];
        let tl = single(vec![fade]);
        let assets = [a];
        let at = |mode, o: &ExportOptions| {
            let plan = planner(&tl, &assets, mode, o).at_frame(15).unwrap();
            plan.reasons(&GpuCaps::A0, plan.size(u32::MAX))
        };
        // The still runs the export's `geq` alpha with the value it samples, which A0 does not draw (a compositor that knows
        // its FFmpeg's `geq` does); the export frame is a whole other plan besides.
        let still = at(PlanMode::Still, &opts(30.0));
        assert!(matches!(still.as_slice(), [Unsupported::KeyedOpacity(_)]), "{still:?}");
        let why = at(PlanMode::Motion, &opts(30.0));
        assert!(has(&why, |u| matches!(u, Unsupported::Motion)) && has(&why, |u| matches!(u, Unsupported::KeyedOpacity(_))));
        // ... and only an 8-bit 4:2:0 delivery that is not a gif is drawn at all.
        let prores = ExportOptions {
            video_codec: Some("prores_ks".into()),
            ..opts(30.0)
        };
        assert!(has(
            &at(PlanMode::Motion, &prores),
            |u| matches!(u, Unsupported::Delivery(f) if f == "yuv422p10le")
        ));
        assert!(!has(&at(PlanMode::Still, &prores), |u| matches!(u, Unsupported::Delivery(_))));
        let gif = ExportOptions {
            container: Container::Gif,
            ..opts(30.0)
        };
        assert!(has(&at(PlanMode::Motion, &gif), |u| matches!(u, Unsupported::Gif)));
        // A blurred fill is FFmpeg's until a compositor says it draws one (and has an exact scaler under it), in a still
        // as in an export frame: for a clip placed by the plain fit, whose picture leaves bars. A keyed clip is
        // placed with Contain's chain, whatever the delivery's fit, and is not refused for it.
        let blur = ExportOptions {
            resolution: Some((1080, 1920)),
            fit: Fit::Blur,
            ..opts(30.0)
        };
        let plain = single(vec![make_clip(assets[0].id, 0.0, 4.0, 0.0)]);
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let fill = |tl: &_, o: &ExportOptions, caps: &GpuCaps| {
                let plan = planner(tl, &assets, mode, o).at_frame(15).unwrap();
                plan.reasons(caps, plan.size(u32::MAX))
            };
            assert!(has(&fill(&plain, &blur, &GpuCaps::A0), |u| matches!(
                u,
                Unsupported::BlurFill
            )));
            assert!(!has(&fill(&plain, &opts(30.0), &GpuCaps::A0), |u| matches!(
                u,
                Unsupported::BlurFill
            )));
            assert!(
                !has(&at(mode, &blur), |u| matches!(u, Unsupported::BlurFill)),
                "a keyed clip is placed as Contain"
            );
            // With the pass and the exact scaler under it the fill is drawn (the export frame has its own reasons).
            let caps = GpuCaps {
                blur_fill: true,
                exact_scaler: true,
                ..GpuCaps::A0
            };
            let drawn = fill(&plain, &blur, &caps);
            assert!(
                !has(&drawn, |u| matches!(u, Unsupported::BlurFill | Unsupported::BlurFillWith(..))),
                "{drawn:?}"
            );
            // ... but not without the scaler being exact, nor for a fill that is not yet in the caps.
            for caps in [
                GpuCaps {
                    blur_fill: true,
                    ..GpuCaps::A0
                },
                GpuCaps {
                    exact_scaler: true,
                    ..GpuCaps::A0
                },
            ] {
                assert!(has(&fill(&plain, &blur, &caps), |u| matches!(u, Unsupported::BlurFill)));
            }
        }
        // A zoom that moves is the last stage of the export's chain (`keyed_zoom.rs`), which
        // the compositor does not order that way yet.
        let mut zoom = make_clip(assets[0].id, 0.0, 4.0, 0.0);
        zoom.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(2.0, 0.5, 0.0)];
        let zoomed = single(vec![zoom]);
        let plan = planner(&zoomed, &assets, PlanMode::Motion, &opts(30.0)).at_frame(15).unwrap();
        let animated = plan.layers[0].animated.unwrap();
        assert_eq!((animated.zooms, animated.rotates, animated.opacity), (true, false, false));
        assert!(has(&plan.reasons(&GpuCaps::A0, plan.size(u32::MAX)), |u| matches!(
            u,
            Unsupported::KeyedZoom(_)
        )));
        // A zoom or a position that moves is placed at sub-pixel positions by a `perspective` in the
        // export and the still, which a plan refuses (`KeyedPlacement`) unless the caps say the compositor draws
        // that; a position that holds is placed as ever.
        let placement = |u: &Unsupported| matches!(u, Unsupported::KeyedPlacement(_));
        let all = GpuCaps {
            keyed_zoom: true,
            ..GpuCaps::A0
        };
        assert!(animated.places);
        assert!(has(&plan.reasons(&all, plan.size(u32::MAX)), placement));
        let mut drifting = make_clip(assets[0].id, 0.0, 4.0, 0.0);
        drifting.keyframes = vec![keyed(0.0, 1.0, -0.2), keyed(2.0, 1.0, 0.2)];
        for (keys, mode, refused) in [
            (drifting.keyframes.clone(), PlanMode::Motion, true),
            (drifting.keyframes.clone(), PlanMode::Still, true),
            (vec![keyed(0.0, 1.0, 0.2), keyed(2.0, 1.0, 0.2)], PlanMode::Motion, false),
        ] {
            let mut clip = drifting.clone();
            clip.keyframes = keys;
            let plan = planner(&single(vec![clip]), &assets, mode, &opts(30.0)).at_frame(15).unwrap();
            assert_eq!(has(&plan.reasons(&all, plan.size(u32::MAX)), placement), refused, "{mode:?}");
        }
        // A still runs a moving zoom last too, so it is drawn when nothing is in front of the
        // zoom (the order is then the one the compositor has) and refused when a grade, a
        // rotation or a fade of opacity is: those act on the picture before it is zoomed.
        let still = |clip: crate::model::Clip, caps: &GpuCaps| {
            let plan = planner(&single(vec![clip]), &assets, PlanMode::Still, &opts(30.0))
                .at_frame(15)
                .unwrap();
            plan.reasons(caps, plan.size(u32::MAX))
        };
        let zoom = zoomed.tracks[0].clips[0].clone();
        let behind = |u: &Unsupported| matches!(u, Unsupported::ZoomBehind(..));
        assert!(!has(&still(zoom.clone(), &GpuCaps::A0), behind));
        let mut graded = zoom.clone();
        graded.color.contrast = 1.3;
        let mut turning = zoom.clone();
        turning.keyframes = vec![
            Keyframe {
                rotation: 10.0,
                ..keyed(0.0, 1.0, 0.0)
            },
            Keyframe {
                rotation: 10.0,
                ..keyed(2.0, 0.5, 0.0)
            },
        ];
        let mut fading = zoom;
        fading.keyframes = vec![
            Keyframe {
                opacity: 0.6,
                ..keyed(0.0, 1.0, 0.0)
            },
            Keyframe {
                opacity: 0.6,
                ..keyed(2.0, 0.5, 0.0)
            },
        ];
        let ordered = GpuCaps {
            keyed_zoom: true,
            ..GpuCaps::A0
        };
        for clip in [graded.clone(), turning.clone(), fading.clone()] {
            assert!(has(&still(clip, &GpuCaps::A0), behind));
        }
        // A compositor that zooms last draws a grade in front of the zoom; a rotation and an
        // opacity below 1 are the two it does not order that way, and are refused whatever it says.
        assert!(!has(&still(graded, &ordered), behind));
        for clip in [turning, fading] {
            assert!(has(&still(clip, &ordered), behind));
        }
        // A rotation or a grade with no zoom to move has nothing to be ordered against.
        let mut steady = tl.tracks[0].clips[0].clone();
        steady.color.contrast = 1.3;
        assert!(!has(&still(steady, &GpuCaps::A0), behind));
        // Keys that never change the scale have no zoom to flag.
        let plan = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(15).unwrap();
        assert!(!plan.layers[0].animated.unwrap().zooms);
        // Nothing else refuses a Motion frame once the compositor says it draws them.
        let caps = GpuCaps {
            motion: true,
            keyed_opacity: true,
            ..GpuCaps::A0
        };
        let plan = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(15).unwrap();
        assert!(plan.reasons(&caps, plan.size(u32::MAX)).is_empty());
    }

    /// A clip's live behaviours are part of the pose the plan carries (`transform_at`, the exact numbers the
    /// graph's expressions give at that frame), and the flags say what chain the pose is drawn by. Every frame of
    /// such a layer is refused (`Unsupported::Behavior`) until `GpuCaps::behaviors`, in a still and in an export frame,
    /// and a sway or a spin (a rotation) whatever the caps. A behaviour that moves nothing is not live: it flags nothing
    /// and refuses nothing.
    #[test]
    fn live_behaviours_are_the_pose_the_plan_carries_and_are_refused_until_a_compositor_says_it_draws_them() {
        use crate::model::Behavior;
        let a = asset();
        let assets = [a];
        let sway = Behavior::Sway {
            amount: 8.0,
            speed: 0.5,
            phase: 0.0,
        };
        let breathe = Behavior::Breathe {
            amount: 0.2,
            speed: 1.0,
            phase: 0.0,
        };
        let spin = Behavior::Spin { speed: 0.1, phase: 0.0 };
        let drift = Behavior::Drift {
            speed: 0.05,
            angle: 30.0,
            phase: 0.0,
        };
        let shake = Behavior::Shake {
            amount: 0.02,
            speed: 3.0,
            seed: 5,
            phase: 0.0,
        };
        // Everything a compositor can say it draws, so that only the behaviour (and the placement) is left.
        let everything = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            keyed_opacity: true,
            keyed_zoom: true,
            keyed_color: true,
            mask: true,
            ..GpuCaps::A0
        };
        let kinds = |plan: &RenderPlan, caps: &GpuCaps| -> Vec<&'static str> {
            plan.reasons(caps, plan.size(u32::MAX))
                .iter()
                .map(Unsupported::kind)
                .collect()
        };
        // (behaviour, scale driven, rotation driven, zoom moves, picture placed, what is left of the refusals)
        for (b, scale, rotation, zooms, places) in [
            (sway, false, true, false, false),
            (spin, false, true, false, false),
            (breathe, true, false, true, true),
            (drift, false, false, false, true),
            (shake, false, false, false, true),
        ] {
            let mut clip = make_clip(assets[0].id, 0.0, 4.0, 1.0);
            clip.behaviors = vec![b];
            let tl = single(vec![clip.clone()]);
            for mode in [PlanMode::Motion, PlanMode::Still] {
                let plan = planner(&tl, &assets, mode, &opts(30.0)).at_frame(48).unwrap();
                let t = plan.layers[0].clip_time;
                assert!(t > 0.4, "{t}");
                let layer = &plan.layers[0];
                assert_eq!(
                    layer.transform,
                    clip.transform_at(t),
                    "{b:?} {mode:?}: the pose is the behaviours'"
                );
                assert_ne!(layer.transform, clip.base_transform_at(t), "{b:?}: and not the keys' alone");
                let animated = layer.animated.expect("a behaviour animates the layer");
                assert!(animated.behaves, "{b:?}");
                let keys = animated.keys.expect("the transform is animated");
                assert_eq!(
                    (
                        keys.scale,
                        keys.rotation,
                        keys.rotates,
                        keys.opacity,
                        animated.zooms,
                        animated.places
                    ),
                    (scale, rotation, rotation, false, zooms, places),
                    "{b:?} {mode:?}"
                );
                let refused = kinds(&plan, &GpuCaps::A0);
                assert!(refused.contains(&"behavior"), "{b:?} {mode:?}: {refused:?}");
                let refused = kinds(&plan, &everything);
                assert!(
                    refused.contains(&"behavior"),
                    "{b:?} {mode:?}: no cap draws them yet: {refused:?}"
                );
                // With the bit set the pose is judged as any other: a sway and a spin turn the picture (a keyed rotation,
                // which no compositor draws to the sample) and stay refused whatever the caps, and the rest are placed
                // at sub-pixel positions, which the placement draws.
                let drawn = kinds(
                    &plan,
                    &GpuCaps {
                        behaviors: true,
                        ..everything
                    },
                );
                if rotation {
                    assert!(drawn.contains(&"behavior"), "{b:?} {mode:?}: {drawn:?}");
                    // (...and its turn is `rotation`'s too: a key or a behaviour that turns the picture is another box, and a still's
                    // sampled angle is not a quarter.)
                    assert!(drawn.contains(&"rotation"), "{b:?} {mode:?}: {drawn:?}");
                    let placed = kinds(
                        &plan,
                        &GpuCaps {
                            behaviors: true,
                            placement: true,
                            ..everything
                        },
                    );
                    assert!(
                        placed.contains(&"behavior") && placed.contains(&"rotation"),
                        "{b:?} {mode:?}: {placed:?}"
                    );
                } else {
                    assert!(!drawn.contains(&"behavior"), "{b:?} {mode:?}: {drawn:?}");
                    assert_eq!(drawn.contains(&"keyed_placement"), places, "{b:?} {mode:?}: {drawn:?}");
                    assert_eq!(drawn.len(), usize::from(places), "{b:?} {mode:?}: {drawn:?}");
                    let placed = kinds(
                        &plan,
                        &GpuCaps {
                            behaviors: true,
                            placement: true,
                            ..everything
                        },
                    );
                    assert!(placed.is_empty(), "{b:?} {mode:?}: {placed:?}");
                }
            }
        }
        // A behaviour that moves nothing is not live, and a clip without any is as it was.
        let mut idle = make_clip(assets[0].id, 0.0, 4.0, 1.0);
        idle.behaviors = vec![
            Behavior::Sway {
                amount: 0.0,
                speed: 1.0,
                phase: 0.0,
            },
            Behavior::Spin { speed: 0.0, phase: 2.0 },
        ];
        for clip in [idle, make_clip(assets[0].id, 0.0, 4.0, 1.0)] {
            let plan = planner(&single(vec![clip.clone()]), &assets, PlanMode::Motion, &opts(30.0))
                .at_frame(45)
                .unwrap();
            assert!(plan.layers[0].animated.is_none(), "nothing is animated");
            assert_eq!(plan.layers[0].transform, clip.transform);
            assert!(!kinds(&plan, &everything).contains(&"behavior"));
        }
    }

    /// The graph takes a zoom in from the source in the fit's own `scale` (`FitOrder::Folded`); the
    /// compositor fits the picture to the frame and scales that, which is another picture, so the
    /// plan refuses it (still and export frame alike, every cap) and draws every pose whose order
    /// has not changed.
    #[test]
    fn a_zoom_in_taken_in_the_fit_scale_is_refused_and_every_other_pose_is_not() {
        let a = asset();
        let assets = [a.clone()];
        let caps = GpuCaps {
            motion: true,
            keyed_zoom: true,
            ..GpuCaps::A0
        };
        let refused = |clip: crate::model::Clip, mode: PlanMode, ask: &GpuCaps| {
            let plan = planner(&single(vec![clip]), &assets, mode, &opts(30.0)).at_frame(15).unwrap();
            let folded = plan.layers.iter().any(|l| l.fit_order == FitOrder::Folded);
            (
                folded,
                has(&plan.reasons(ask, plan.size(u32::MAX)), |u| {
                    matches!(u, Unsupported::FoldedFit(..))
                }),
            )
        };
        let scaled = |scale: f64| {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            c.transform.scale = scale;
            c
        };
        for mode in [PlanMode::Still, PlanMode::Motion] {
            for ask in [&GpuCaps::A0, &caps] {
                assert_eq!(refused(scaled(1.5), mode, ask), (true, true), "{mode:?}");
                // A zoom out, no zoom and a move keep the fit-then-scale order.
                for fitted in [scaled(0.5), scaled(1.0), {
                    let mut moved = scaled(1.0);
                    moved.transform.pos_x = 0.2;
                    moved
                }] {
                    assert_eq!(refused(fitted, mode, ask), (false, false), "{mode:?}");
                }
                // A keyed zoom that holds still at 1.5 is the same single scale; one that moves is
                // the chain's last stage, at the fit size, as ever.
                let mut held = scaled(1.0);
                held.keyframes = vec![keyed(0.0, 1.5, 0.0), keyed(2.0, 1.5, 0.1)];
                assert!(refused(held, mode, ask).0, "{mode:?}");
                let mut moving = scaled(1.0);
                moving.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(2.0, 1.5, 0.0)];
                assert!(!refused(moving, mode, ask).0, "{mode:?}");
            }
        }
        // A still that samples a keyed clip to the identity draws the plain fit; the export's chain
        // for that clip is the clip's own, never padded.
        let mut settled = scaled(1.0);
        settled.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(2.0, 1.0, 0.1)];
        assert_eq!(refused(settled, PlanMode::Still, &GpuCaps::A0), (false, false));
        let message = {
            let plan = planner(&single(vec![scaled(1.5)]), &assets, PlanMode::Still, &opts(30.0))
                .at_frame(15)
                .unwrap();
            plan.unsupported_reasons_at(plan.size(u32::MAX)).join("; ")
        };
        assert!(
            message.contains("one resample") && message.contains("a zoom in under Contain"),
            "{message}"
        );
    }

    /// Under Cover a clip that zooms or pans is scaled to cover the frame times the zoom and cut by the
    /// canvas (`FitOrder::Uncropped`), where the compositor crops to the frame first: refused. A clip
    /// that shows no more than the frame (the identity, a turn, a fade, a crop, a mask) is cropped as ever.
    #[test]
    fn a_cover_clip_that_zooms_or_pans_is_refused_and_one_that_shows_the_frame_is_not() {
        let a = asset();
        let assets = [a.clone()];
        let cover = ExportOptions {
            resolution: Some((360, 640)),
            fit: Fit::Cover,
            ..opts(30.0)
        };
        let refused = |clip: crate::model::Clip, mode: PlanMode| {
            let plan = planner(&single(vec![clip]), &assets, mode, &cover).at_frame(15).unwrap();
            let order = plan.layers[0].fit_order;
            let why = plan.reasons(&GpuCaps::A0, plan.size(u32::MAX));
            (order, has(&why, |u| matches!(u, Unsupported::FoldedFit(..))))
        };
        let posed = |edit: &dyn Fn(&mut crate::model::Clip)| {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            edit(&mut c);
            c
        };
        for mode in [PlanMode::Still, PlanMode::Motion] {
            for (name, clip) in [
                ("zoom in", posed(&|c| c.transform.scale = 1.5)),
                ("zoom out", posed(&|c| c.transform.scale = 0.5)),
                ("pan", posed(&|c| c.transform.pos_x = 0.2)),
                (
                    "keyed pan",
                    posed(&|c| c.keyframes = vec![keyed(0.0, 1.0, -0.3), keyed(2.0, 1.0, 0.0)]),
                ),
            ] {
                assert_eq!(refused(clip, mode), (FitOrder::Uncropped, true), "{mode:?} {name}");
            }
            for (name, clip) in [
                ("identity", posed(&|_| {})),
                ("turn", posed(&|c| c.transform.rotation = 20.0)),
                ("opacity", posed(&|c| c.transform.opacity = 0.5)),
                ("crop", posed(&|c| c.transform.crop_left = 0.1)),
                (
                    "mask",
                    posed(&|c| {
                        c.transform.pos_x = 0.2;
                        c.mask = Some(crate::model::Mask::default());
                    }),
                ),
                (
                    "vignette",
                    posed(&|c| {
                        c.transform.scale = 2.0;
                        c.effects = vec![VideoEffect::Vignette];
                    }),
                ),
                // A zoom that moves is the chain's last stage, as under Contain.
                (
                    "moving zoom",
                    posed(&|c| c.keyframes = vec![keyed(0.0, 0.5, 0.0), keyed(2.0, 2.0, 0.0)]),
                ),
            ] {
                let (order, refused) = refused(clip, mode);
                assert_eq!((order, refused), (FitOrder::Fitted, false), "{mode:?} {name}");
            }
        }
    }

    /// A held stretch is a stage of the layer's geometry (the fit, then the stretch's own `scale`), still and export frame alike; a
    /// stretched Cover clip whose cover hangs over the frame is the export's `Uncropped` order, which the plan places as the graph does
    /// for a layer that is nothing else (no zoom, position, turn, translucency, key, effect or grade), and refuses (`FoldedFit`) for any
    /// other; an odd side of its picture that does not hang over the frame is a row or column the export's `crop` loses, refused as a
    /// `Geometry`.
    #[test]
    fn a_held_stretch_is_a_geometry_stage_and_a_stretched_cover_is_drawn_only_where_it_is_exactly_the_graphs_picture() {
        type Edit<'a> = &'a dyn Fn(&mut crate::model::Clip);
        let a = asset();
        let assets = [a.clone()];
        let cover = ExportOptions {
            resolution: Some((360, 640)),
            fit: Fit::Cover,
            ..opts(30.0)
        };
        let contain = ExportOptions {
            resolution: Some((640, 360)),
            fit: Fit::Contain,
            ..opts(30.0)
        };
        let caps = GpuCaps {
            motion: true,
            ..GpuCaps::A0
        };
        let judged = |o: &ExportOptions, edit: &dyn Fn(&mut crate::model::Clip), mode: PlanMode| {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            edit(&mut c);
            let plan = planner(&single(vec![c]), &assets, mode, o).at_frame(15).unwrap();
            let size = plan.size(u32::MAX);
            let why = plan.reasons(&caps, size);
            let geometry = plan.layer_geometry(&plan.layers[0], size).ok();
            (plan.layers[0].fit_order, plan.placement(&plan.layers[0]).order, why, geometry)
        };
        let stretched = |sx: f64, sy: f64| {
            move |c: &mut crate::model::Clip| {
                c.transform.scale_x = sx;
                c.transform.scale_y = sy;
            }
        };
        for mode in [PlanMode::Still, PlanMode::Motion] {
            // Contain: the fit, then the stretch's stage; nothing refused.
            let (order, placed, why, geometry) = judged(&contain, &stretched(0.5, 1.25), mode);
            assert_eq!((order, placed), (FitOrder::Fitted, FitOrder::Fitted), "{mode:?}");
            assert!(why.is_empty(), "{mode:?}: {why:?}");
            let geometry = geometry.unwrap();
            assert_eq!(geometry.stages.len(), 2, "{mode:?}: {geometry:?}");
            assert_eq!(
                geometry.picture,
                (320, 450),
                "{mode:?}: the fit's 640x360, half as wide and a quarter taller"
            );
            // The same clip unstretched is one stage.
            let (_, _, _, plain) = judged(&contain, &|_| {}, mode);
            assert_eq!(plain.unwrap().stages.len(), 1, "{mode:?}");
            // A stretch of a factor of 1 is no stage at all.
            let (_, _, why, geometry) = judged(&contain, &stretched(1.0, 1.0), mode);
            assert!(why.is_empty() && geometry.unwrap().stages.len() == 1, "{mode:?}");
            // Cover where the cover hangs over the frame: `Uncropped`, drawn as the graph does for a clip that is nothing else.
            let (order, placed, why, _) = judged(&cover, &stretched(0.5, 1.0), mode);
            assert_eq!((order, placed), (FitOrder::Uncropped, FitOrder::Uncropped), "{mode:?}");
            assert!(why.is_empty(), "{mode:?}: {why:?}");
            let (_, placed, why, _) = judged(&cover, &stretched(1.3, 0.6), mode);
            assert!(why.is_empty() && placed == FitOrder::Uncropped, "{mode:?}: {why:?}");
            // ... a fade to black and a colour correction are the order's own too.
            let drawn_too: [(&str, Edit); 2] = [
                ("fade", &|c: &mut crate::model::Clip| c.fade_in = 1.0),
                ("eq", &|c: &mut crate::model::Clip| c.color.contrast = 1.2),
            ];
            for (name, edit) in drawn_too {
                let (_, _, why, _) = judged(
                    &cover,
                    &|c| {
                        stretched(0.5, 1.0)(c);
                        edit(c);
                    },
                    mode,
                );
                // (A0 draws no fade: that is the caps' reason, not the geometry's.)
                let geometric = |u: &Unsupported| {
                    matches!(
                        u,
                        Unsupported::FoldedFit(..) | Unsupported::Geometry(..) | Unsupported::Stretch(..)
                    )
                };
                assert!(!has(&why, geometric), "{mode:?} {name}: {why:?}");
            }
            // A mask and a vignette are laid out over the picture the chain hands them, which under Cover is the frame's: where the
            // cover hangs over the frame the clip keeps the order it always had (`Fitted`: the cover is cut to the frame first), stretched
            // or not, and nothing is refused for the order.
            let picture_relative: [(&str, Edit); 2] = [
                ("mask", &|c: &mut crate::model::Clip| {
                    c.mask = Some(crate::model::Mask::default());
                }),
                ("vignette", &|c: &mut crate::model::Clip| {
                    c.effects = vec![VideoEffect::Vignette];
                }),
            ];
            for (name, edit) in picture_relative {
                let (order, placed, why, _) = judged(
                    &cover,
                    &|c| {
                        stretched(0.5, 1.0)(c);
                        edit(c);
                    },
                    mode,
                );
                assert_eq!((order, placed), (FitOrder::Fitted, FitOrder::Fitted), "{mode:?} {name}");
                assert!(
                    !has(&why, |u| matches!(u, Unsupported::FoldedFit(..))),
                    "{mode:?} {name}: {why:?}"
                );
            }
            // Anything else the order was not held to FFmpeg against stays refused (`FoldedFit`).
            let refused_still: [(&str, Edit); 7] = [
                ("opacity", &|c: &mut crate::model::Clip| c.transform.opacity = 0.6),
                ("zoom out", &|c: &mut crate::model::Clip| c.transform.scale = 0.8),
                ("zoom in", &|c: &mut crate::model::Clip| c.transform.scale = 1.5),
                ("position", &|c: &mut crate::model::Clip| c.transform.pos_x = 0.2),
                ("turn", &|c: &mut crate::model::Clip| c.transform.rotation = 90.0),
                ("blur", &|c: &mut crate::model::Clip| {
                    c.effects = vec![VideoEffect::Blur { sigma: 3.0 }];
                }),
                ("keyed and held stretch", &|c: &mut crate::model::Clip| {
                    c.set_property_keys(
                        crate::model::Property::ScaleX,
                        vec![
                            crate::model::PropertyKey::new(0.0, 0.5),
                            crate::model::PropertyKey::new(2.0, 0.5),
                        ],
                    );
                }),
            ];
            for (name, edit) in refused_still {
                let (order, placed, why, _) = judged(
                    &cover,
                    &|c| {
                        c.transform.scale_x = 0.5;
                        edit(c);
                    },
                    mode,
                );
                assert_eq!(order, FitOrder::Uncropped, "{mode:?} {name}");
                assert_eq!(placed, FitOrder::Fitted, "{mode:?} {name}");
                assert!(
                    has(&why, |u| matches!(u, Unsupported::FoldedFit(..))),
                    "{mode:?} {name}: {why:?}"
                );
                // (The reason names the stretch where it alone makes the order, the zoom or the pan where one is on the clip.)
                let said = why.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ");
                let by_the_stretch = !["zoom out", "zoom in", "position"].contains(&name);
                assert_eq!(
                    said.contains("more on it than the stretch"),
                    by_the_stretch,
                    "{mode:?} {name}: {said}"
                );
            }
            // An odd side that hangs over the frame is the graph's (a 569x640 picture in a 360x640 frame: the column the `crop` loses
            // is past it); one that does not (a 321-row picture in 640 rows) is a row the picture keeps and the graph does not.
            let (_, _, why, geometry) = judged(&cover, &stretched(0.5, 1.0), mode);
            assert_eq!(geometry.unwrap().picture, (569, 640), "{mode:?}");
            assert!(why.is_empty(), "{mode:?}: {why:?}");
            let (_, _, why, geometry) = judged(&cover, &stretched(0.7734, 0.5028), mode);
            assert_eq!(geometry.unwrap().picture, (880, 321), "{mode:?}");
            assert!(has(&why, |u| matches!(u, Unsupported::Geometry(..))), "{mode:?}: {why:?}");
            assert!(!has(&why, |u| matches!(u, Unsupported::FoldedFit(..))), "{mode:?}: {why:?}");
        }
    }

    /// Each thing a stretched Cover clip can carry that its order was not held to FFmpeg against keeps the order's refusal
    /// (`FoldedFit`, with the clip still `Uncropped` and the plan placing it `Fitted`), in a still and in an export frame, by its own
    /// clause of [`RenderPlan::stretch_uncovers`]: a slide, a push, a dissolve, a dip to white, a grade, a blend mode, a keyed
    /// opacity, a live behaviour, HDR. (A reframe's picture is the frame's own shape, so no clip with one is `Uncropped` by its
    /// stretch: its clause is a guard, held here on a plan whose layer is given one.) The caps say the compositor draws all else,
    /// so that nothing but the order is left to refuse.
    #[test]
    fn a_stretched_cover_with_anything_the_order_was_not_held_against_is_refused_by_the_order() {
        use crate::model::{Behavior, BlendMode, ClipLut, Grade, Property, PropertyKey};
        type Edit<'a> = &'a dyn Fn(&mut crate::model::Clip);
        let a = asset();
        let mut hdr = asset();
        hdr.streams[0].color_transfer = Some("smpte2084".into());
        let cover = ExportOptions {
            resolution: Some((360, 640)),
            fit: Fit::Cover,
            ..opts(30.0)
        };
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            keyed_opacity: true,
            keyed_zoom: true,
            keyed_color: true,
            placement: true,
            behaviors: true,
            blend: crate::plan_caps::BlendKinds::ALL,
            hdr: true,
            ..GpuCaps::A0
        };
        let stretch = |c: &mut crate::model::Clip| {
            c.transform.scale_x = 0.5;
            c.transform.scale_y = 1.0;
        };
        // (What the layer carries, the clip it is on, the picture it is of: the second layer is the clip with the transition in.)
        let on_its_own = |asset: &Asset, mode: PlanMode, edit: Edit| {
            let mut c = make_clip(asset.id, 0.0, 4.0, 0.0);
            stretch(&mut c);
            edit(&mut c);
            let assets = [asset.clone()];
            let plan = planner(&single(vec![c]), &assets, mode, &cover).at_frame(15).unwrap();
            (plan, 0)
        };
        let in_a_transition = |kind: TransitionKind, mode: PlanMode| {
            let mut inc = make_clip(a.id, 10.0, 14.0, 2.0);
            stretch(&mut inc);
            inc.transition_in = Some(Transition { kind, duration: 1.0 });
            let inc_id = inc.id;
            let tl = single(vec![make_clip(a.id, 0.0, 2.0, 0.0), inc]);
            // (The middle of the transition: the dissolve's ramp is half way, a slide's travel is under way.)
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &cover).at_frame(75).unwrap();
            // (The incoming clip is the last layer; a dip has no tail, so the outgoing one is not there in the middle of it.)
            let n = plan.layers.len() - 1;
            assert_eq!(plan.layers[n].clip_id, inc_id, "{kind:?}");
            (plan, n)
        };
        let judged = |(plan, n): (RenderPlan, usize), what: &str| {
            let layer = &plan.layers[n];
            let placed = plan.placement(layer).order;
            let why = plan.reasons(&caps, plan.size(u32::MAX));
            assert_eq!(layer.fit_order, FitOrder::Uncropped, "{what}");
            assert!(!plan.stretch_uncovers(layer), "{what}");
            assert_eq!(placed, FitOrder::Fitted, "{what}");
            assert!(has(&why, |u| matches!(u, Unsupported::FoldedFit(..))), "{what}: {why:?}");
            why
        };
        let lut = Grade {
            lut: Some(ClipLut {
                path: "/missing/look.cube".into(),
                intensity: 1.0,
            }),
            ..Grade::default()
        };
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let edits: [(&str, Edit); 4] = [
                ("a grade", &|c: &mut crate::model::Clip| c.grade = lut.clone()),
                ("a blend mode", &|c: &mut crate::model::Clip| {
                    c.blend_mode = BlendMode::Multiply;
                }),
                ("a drift", &|c: &mut crate::model::Clip| {
                    c.behaviors = vec![Behavior::Drift {
                        speed: 0.05,
                        angle: 30.0,
                        phase: 0.0,
                    }];
                }),
                ("a keyed opacity", &|c: &mut crate::model::Clip| {
                    c.set_property_keys(
                        Property::Opacity,
                        vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(3.0, 0.4)],
                    );
                }),
            ];
            for (what, edit) in edits {
                judged(on_its_own(&a, mode, edit), &format!("{mode:?} {what}"));
            }
            // HDR is tone-mapped between the scales: the footage's, not the clip's.
            judged(on_its_own(&hdr, mode, &|_| {}), &format!("{mode:?} HDR"));
            // Each transition holds the incoming clip to a travel or a ramp that is not the order's own.
            for kind in [
                TransitionKind::SlideLeft,
                TransitionKind::SlideDown,
                TransitionKind::PushRight,
                TransitionKind::PushUp,
            ] {
                let plan = in_a_transition(kind, mode);
                assert!(plan.0.layers[plan.1].fx.travels(), "{mode:?} {kind:?}");
                judged(plan, &format!("{mode:?} {kind:?}"));
            }
            for kind in [TransitionKind::Crossfade, TransitionKind::DipToWhite] {
                let why = judged(in_a_transition(kind, mode), &format!("{mode:?} {kind:?}"));
                // (Nothing but the order refuses a dissolve on a stretched Cover, in a still or in an export frame: the fade clause of
                // `stretch_uncovers` is what keeps it FFmpeg's. A dip to white is refused for its round trip as well, wherever it runs.)
                if kind == TransitionKind::Crossfade {
                    assert!(
                        why.iter().all(|u| matches!(u, Unsupported::FoldedFit(..))),
                        "{mode:?} {kind:?}: {why:?}"
                    );
                }
            }
            // A dip to black is a fade to black (the order's own), at a frame where it is not over the picture.
            let (plan, n) = in_a_transition(TransitionKind::DipToBlack, mode);
            let why = plan.reasons(&caps, plan.size(u32::MAX));
            assert!(
                plan.stretch_uncovers(&plan.layers[n]) && !has(&why, |u| matches!(u, Unsupported::FoldedFit(..))),
                "{mode:?} a dip to black: {why:?}"
            );
            // A reframe: no clip is `Uncropped` by its stretch with one, so the guard is held on a layer given one.
            let (mut plan, n) = on_its_own(&a, mode, &|_| {});
            assert!(plan.stretch_uncovers(&plan.layers[n]), "{mode:?}");
            plan.layers[n].reframe = Some(crate::render_plan::PlanReframe {
                pose: crate::model::Reframe::new(crate::model::Projection::Equirect).pose(),
                interp: crate::render_plan::ReframeInterp::Cubic,
            });
            assert!(!plan.stretch_uncovers(&plan.layers[n]), "{mode:?} a reframe");
        }
    }

    /// A stage of a layer's geometry is a texture of the compositor's, which no device makes larger than 8192 px a side: a stretch
    /// (or a zoom) that takes a stage past it is refused by the plan (`Geometry`), in a still and in an export frame, where the draw
    /// would only have refused it on the device's own limit. A stage of exactly 8192 is drawn.
    #[test]
    fn a_stage_over_the_texture_limit_every_device_has_is_refused_by_the_plan() {
        let a = asset();
        let assets = [a.clone()];
        let contain = ExportOptions {
            resolution: Some((1920, 1080)),
            fit: Fit::Contain,
            ..opts(30.0)
        };
        let caps = GpuCaps {
            motion: true,
            ..GpuCaps::A0
        };
        for mode in [PlanMode::Still, PlanMode::Motion] {
            for (scale_x, scale_y, side) in [
                (4.5, 1.0, Some(8640)),
                (4.27, 1.0, Some(8198)),
                (1.0, 8.0, Some(8640)),
                (4.26, 1.0, None),
                (1.0, 7.5, None),
                (2.0, 2.0, None),
            ] {
                let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
                c.transform.scale_x = scale_x;
                c.transform.scale_y = scale_y;
                let plan = planner(&single(vec![c]), &assets, mode, &contain).at_frame(15).unwrap();
                let why = plan.reasons(&caps, plan.size(u32::MAX));
                let over = why.iter().find_map(|u| match u {
                    Unsupported::Geometry(_, m) if m.contains("the compositor's textures") => Some(m.clone()),
                    _ => None,
                });
                match side {
                    Some(side) => {
                        let m = over.unwrap_or_else(|| panic!("{mode:?} {scale_x}x{scale_y}: {why:?}"));
                        assert!(m.contains(&format!("{side} px")), "{mode:?} {scale_x}x{scale_y}: {m}");
                    }
                    None => assert!(over.is_none(), "{mode:?} {scale_x}x{scale_y}: {why:?}"),
                }
            }
            // Exactly the limit is drawn: 1920 x 4.2666... truncates to 8192.
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            c.transform.scale_x = 8192.0 / 1920.0 + 1e-6;
            let plan = planner(&single(vec![c]), &assets, mode, &contain).at_frame(15).unwrap();
            let geometry = plan.layer_geometry(&plan.layers[0], plan.size(u32::MAX)).unwrap();
            assert_eq!(geometry.picture.0, 8192, "{mode:?}");
            let why = plan.reasons(&caps, plan.size(u32::MAX));
            assert!(!has(&why, |u| matches!(u, Unsupported::Geometry(..))), "{mode:?}: {why:?}");
        }
    }

    #[test]
    fn curves_wheels_and_a_lut_are_refused_whatever_the_caps() {
        use crate::model::{ClipLut, CurvePoint, Curves, Grade, Wheel, Wheels};
        let a = asset();
        let assets = [a.clone()];
        let curves = Grade {
            curves: Some(Curves {
                master: vec![CurvePoint { x: 0.0, y: 1.0 }, CurvePoint { x: 1.0, y: 0.0 }],
                ..Curves::default()
            }),
            ..Grade::default()
        };
        let wheels = Grade {
            wheels: Some(Wheels {
                shadows: Wheel {
                    x: 0.3,
                    y: 0.0,
                    lightness: 0.0,
                },
                ..Wheels::default()
            }),
            ..Grade::default()
        };
        let lut = |intensity| Grade {
            lut: Some(ClipLut {
                path: "/missing/look.cube".into(),
                intensity,
            }),
            ..Grade::default()
        };
        let all = GpuCaps {
            motion: true,
            keyed_opacity: true,
            keyed_color: true,
            ..GpuCaps::A0
        };
        for (grade, what) in [
            (curves, Some("curves")),
            (wheels, Some("colour wheels")),
            (lut(1.0), Some("a 3D LUT")),
            (lut(0.0), None),
        ] {
            let mut clip = make_clip(a.id, 0.0, 4.0, 0.0);
            clip.grade = grade;
            let tl = single(vec![clip]);
            for mode in [PlanMode::Still, PlanMode::Motion] {
                let plan = planner(&tl, &assets, mode, &opts(30.0)).at_frame(15).unwrap();
                let why = plan.reasons(&all, plan.size(u32::MAX));
                let found = why.iter().find_map(|u| match u {
                    Unsupported::Grade(_, w) => Some(*w),
                    _ => None,
                });
                assert_eq!(found, what, "{why:?}");
            }
        }
    }

    #[test]
    fn a_keyed_colour_is_sampled_per_frame_and_only_an_export_frame_is_refused_it() {
        use crate::model::{Property, PropertyKey};
        let a = asset();
        let assets = [a.clone()];
        let mut clip = make_clip(a.id, 0.0, 4.0, 1.0);
        clip.color.contrast = 1.25;
        clip.set_property_keys(
            Property::Brightness,
            vec![PropertyKey::new(0.0, -0.4), PropertyKey::new(2.0, 0.4)],
        );
        let tl = single(vec![clip.clone()]);
        // Frame 60 of 30 fps is t = 2.0, a second into the clip: halfway along the ramp.
        let still = planner(&tl, &assets, PlanMode::Still, &opts(30.0)).at_frame(60).unwrap();
        let motion = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(60).unwrap();
        for plan in [&still, &motion] {
            let c = plan.layers[0].color;
            assert!((c.brightness - 0.0).abs() < 1e-9 && c.contrast == 1.25, "{c:?}");
            // Only the colour is animated: the picture is placed as a static clip's is.
            let animated = plan.layers[0].animated.unwrap();
            assert!(animated.color && animated.keys.is_none() && !animated.zooms && !animated.rotates && !animated.opacity);
        }
        // The sample follows the frame.
        let later = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(90).unwrap();
        assert!(
            (later.layers[0].color.brightness - 0.4).abs() < 1e-9,
            "held after the last key"
        );
        // Refusals: a still draws a sampled colour like a static one; an export frame has an `eq`
        // written per frame that no pass draws yet, until the compositor says it does.
        let why = |plan: &RenderPlan, caps: &GpuCaps| plan.reasons(caps, plan.size(u32::MAX));
        assert!(!has(&why(&still, &GpuCaps::A0), |u| matches!(u, Unsupported::KeyedColor(_))));
        assert!(has(&why(&motion, &GpuCaps::A0), |u| matches!(u, Unsupported::KeyedColor(_))));
        let drawn = GpuCaps {
            motion: true,
            ..GpuCaps::A0
        };
        let left = why(&motion, &drawn);
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(left[0].to_string().contains("keyframed colour"), "{}", left[0]);
        assert!(why(
            &motion,
            &GpuCaps {
                keyed_color: true,
                ..drawn
            }
        )
        .is_empty());
        // A static clip has no such flag, and neither does one animated in volume alone.
        let mut quiet = make_clip(a.id, 0.0, 4.0, 1.0);
        quiet.set_property_keys(Property::Volume, vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 1.0)]);
        let plan = planner(&single(vec![quiet]), &assets, PlanMode::Motion, &opts(30.0))
            .at_frame(60)
            .unwrap();
        assert!(plan.layers[0].animated.is_none());
    }

    #[test]
    fn an_export_frame_carries_the_colour_its_eq_evaluates_to_and_a_still_the_models() {
        use crate::model::{Easing, Property, PropertyKey};
        let a = asset();
        let assets = [a.clone()];
        let mut clip = make_clip(a.id, 0.0, 4.0, 0.7);
        clip.color.contrast = 1.25;
        clip.color.saturation = 0.9;
        clip.set_property_keys(
            Property::Brightness,
            vec![
                PropertyKey {
                    time: 0.0,
                    value: -0.3,
                    easing: Easing::EaseInOut,
                },
                PropertyKey::new(1.7, 0.4),
                PropertyKey::new(2.9, -0.1),
            ],
        );
        clip.set_property_keys(
            Property::Temperature,
            vec![PropertyKey::new(0.4, -1.0), PropertyKey::new(1.9, 1.0)],
        );
        let curve = |p: Property| clip.property_curve(p);
        let tl = single(vec![clip.clone()]);
        for (fps, (num, den)) in [(30.0, (30, 1)), (30000.0 / 1001.0, (30000, 1001)), (24.0, (24, 1))] {
            let motion = planner(&tl, &assets, PlanMode::Motion, &opts(fps));
            let still = planner(&tl, &assets, PlanMode::Still, &opts(fps));
            for k in 22..100u64 {
                let t = ffmpeg_frame_time(k, num, den);
                let c = motion.at_frame(k).unwrap().layers[0].color;
                // The numbers the expressions evaluate to, in their arithmetic ...
                assert_eq!(
                    c.brightness,
                    keyframe_value(&curve(Property::Brightness), t, 0.7),
                    "{fps} fps frame {k}"
                );
                assert_eq!(
                    c.temperature,
                    keyframe_value(&curve(Property::Temperature), t, 0.7),
                    "{fps} fps frame {k}"
                );
                // ... the model's value of the same curve to a rounding, and the numbers that are not keyed are the clip's own.
                let model = clip.color_at((t - 0.7).max(0.0));
                assert!((c.brightness - model.brightness).abs() < 1e-9 && (c.temperature - model.temperature).abs() < 1e-9);
                assert_eq!((c.contrast, c.saturation, c.gamma), (1.25, 0.9, 1.0));
                // A still keeps drawing the model's sample.
                let s = still.at_frame(k).unwrap();
                assert_eq!(s.layers[0].color, clip.color_at(s.layers[0].clip_time), "{fps} fps still {k}");
            }
        }
        // A clip with a static grade is drawn with it, bit for bit, in an export frame as ever.
        let mut graded = make_clip(a.id, 0.0, 4.0, 0.7);
        graded.color = Color {
            brightness: 0.1,
            contrast: 1.2,
            saturation: 1.3,
            gamma: 0.9,
            temperature: -0.2,
        };
        let plan = planner(&single(vec![graded.clone()]), &assets, PlanMode::Motion, &opts(30.0))
            .at_frame(40)
            .unwrap();
        assert_eq!(plan.layers[0].color, graded.color);
        assert!(plan.layers[0].animated.is_none());
    }

    #[test]
    fn a_keyed_colour_is_graded_on_every_frame_of_its_clip_for_the_refusals_about_grading() {
        use crate::model::{Property, PropertyKey};
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            dip_white: true,
            keyed_opacity: true,
            keyed_zoom: true,
            placement: false,
            placed_chroma: false,
            resize_444: false,
            file_range: false,
            behaviors: false,
            keyed_color: true,
            mask: true,
            text: true,
            svg: false,
            reframe: true,
            hdr: true,
            effects: EffectKinds::ALL,
            still_motion: crate::plan_caps::StillKinds::NONE,
            grade: crate::plan_caps::GradeKinds::NONE,
            exact_scaler: false,
            scalers: crate::plan_caps::ScalerKinds::NONE,
            blur_fill: false,
            matte_effects: false,
            matrix_convert: false,
            matrix_convert_scaled: false,
            matrix_convert_fill: false,
            scaler_approximate: false,
            translucent_approximate: false,
            translucent_odd: false,
            blur_lanes: 0,
            graph_threads: None,
            ten_bit: TenBitKinds::NONE,
            blend: crate::plan_caps::BlendKinds::NONE,
            blend_extras: crate::plan_caps::BlendExtras::NONE,
        };
        let keyed_clip = |a: &Asset| {
            let mut clip = make_clip(a.id, 0.0, 4.0, 1.0);
            // Neutral at the clip's first frame (brightness 0), away from it after.
            clip.set_property_keys(
                Property::Brightness,
                vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(1.0, 0.3)],
            );
            clip
        };
        let judged = |fmt: &str, mode: PlanMode, frame: u64| {
            let mut a = asset();
            a.streams[0].pix_fmt = Some(fmt.into());
            let tl = single(vec![keyed_clip(&a)]);
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &opts(30.0))
                .at_frame(frame)
                .unwrap();
            let neutral = plan.layers[0].color.is_identity();
            let why = plan.reasons(&caps, plan.size(u32::MAX));
            (neutral, has(&why, |u| matches!(u, Unsupported::GradedFullRange(..))))
        };
        // Frame 30 is the clip's first (neutral); frame 45 is half way along the ramp.
        assert_eq!(
            judged("yuvj420p", PlanMode::Motion, 30),
            (true, true),
            "refused while the numbers are neutral too"
        );
        assert_eq!(judged("yuvj420p", PlanMode::Motion, 45), (false, true));
        assert_eq!(judged("yuv420p", PlanMode::Motion, 30), (true, false));
        assert_eq!(judged("yuv420p", PlanMode::Motion, 45), (false, false));
        // A still draws the sampled colour like a static one: nothing to grade where it is neutral.
        assert_eq!(judged("yuvj420p", PlanMode::Still, 30), (true, false));
        assert_eq!(judged("yuvj420p", PlanMode::Still, 45), (false, true));
        // Where range is negotiated, the same of the limited-range layer above a full-range one.
        let stacked = |frame: u64| {
            let mut full = asset();
            full.streams[0].pix_fmt = Some("yuvj420p".into());
            let limited = asset();
            let tl = timeline_of(vec![
                video_track(vec![make_clip(full.id, 0.0, 4.0, 0.0)]),
                video_track(vec![keyed_clip(&limited)]),
            ]);
            let request = PlanRequest {
                mode: PlanMode::Motion,
                ..PlanRequest::still(CompositeColorPolicy::BottomLayerTag)
            };
            let assets = [full, limited];
            let plan = Planner::new(&tl, &assets, &opts(30.0), request)
                .unwrap()
                .at_frame(frame)
                .unwrap();
            has(&plan.reasons(&caps, plan.size(u32::MAX)), |u| {
                matches!(u, Unsupported::GradedInFullRangeStack(_))
            })
        };
        assert!(stacked(30) && stacked(45));
    }

    #[test]
    fn a_keyed_colour_is_judged_by_the_steps_of_each_frames_tables_on_a_layer_the_scaler_resizes() {
        use crate::eq::table_steps;
        use crate::model::{Property, PropertyKey};
        let caps = GpuCaps {
            motion: true,
            keyed_color: true,
            ..GpuCaps::A0
        };
        let a = asset();
        let assets = [a.clone()];
        // Gamma climbs from 1 to 2 over a second: the tables' dark end steepens with it (a first entry that is
        // not 0 is a step of its own), and the frames are judged one by one, drawn while the steepest step is two.
        let ramp = |scale: f64| {
            let mut clip = make_clip(a.id, 0.0, 4.0, 1.0);
            clip.transform.scale = scale;
            clip.set_property_keys(Property::Gamma, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(1.0, 2.0)]);
            clip
        };
        let judged = |scale: f64| -> Vec<(u32, bool)> {
            let tl = single(vec![ramp(scale)]);
            let p = planner(&tl, &assets, PlanMode::Motion, &opts(30.0));
            (30..60)
                .map(|k| {
                    let plan = p.at_frame(k).unwrap();
                    let why = plan.reasons(&caps, plan.size(u32::MAX));
                    let steepest = table_steps(&plan.layers[0].color).into_iter().max().unwrap();
                    let refused = why.iter().find_map(|u| match u {
                        Unsupported::GradeSteep(_, n) => Some(*n),
                        _ => None,
                    });
                    assert_eq!(
                        refused,
                        (scale < 1.0 && steepest > 2).then_some(steepest),
                        "frame {k}: {why:?}"
                    );
                    assert_eq!(why.len(), usize::from(refused.is_some()), "frame {k}: {why:?}");
                    (steepest, refused.is_some())
                })
                .collect()
        };
        // A pip: the first frames (gamma 1) are drawn, the last (gamma 2) refused, and the steps never fall back as
        // the gamma goes up.
        let pip = judged(0.6);
        assert!(!pip[0].1 && pip[29].1, "{pip:?}");
        assert!(pip.windows(2).all(|w| w[0].0 <= w[1].0), "{pip:?}");
        let drawn = pip.iter().filter(|(_, refused)| !refused).count();
        assert!((1..29).contains(&drawn), "{drawn} of 30 frames drawn: {pip:?}");
        // At the picture's size the tables are exact, whatever they step by.
        let plain = judged(1.0);
        assert!(plain.iter().all(|(_, refused)| !refused), "{plain:?}");
        assert_eq!(plain, pip.iter().map(|(n, _)| (*n, false)).collect::<Vec<_>>());
    }

    #[test]
    fn a_keyed_mask_is_sampled_per_frame_and_a_keyed_crop_is_refused_in_every_frame() {
        use crate::model::{Mask, Property, PropertyKey};
        let a = asset();
        let assets = [a.clone()];
        let mut clip = make_clip(a.id, 0.0, 4.0, 1.0);
        clip.mask = Some(Mask::default());
        clip.transform.crop_left = 0.2;
        clip.set_property_keys(Property::MaskX, vec![PropertyKey::new(0.0, 0.2), PropertyKey::new(2.0, 0.8)]);
        clip.set_property_keys(
            Property::CropZoom,
            vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 3.0)],
        );
        let tl = single(vec![clip.clone()]);
        // Frame 60 of 30 fps is t = 2.0, a second into the clip: halfway along both ramps.
        let still = planner(&tl, &assets, PlanMode::Still, &opts(30.0)).at_frame(60).unwrap();
        let motion = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(60).unwrap();
        for plan in [&still, &motion] {
            let layer = &plan.layers[0];
            assert!((layer.mask.unwrap().x - 0.5).abs() < 1e-9, "{:?}", layer.mask);
            // The static crop is the layer's; the keyed window is not folded into it.
            assert_eq!(layer.transform, clip.transform);
            let animated = layer.animated.unwrap();
            assert!(animated.mask && animated.crop && animated.keys.is_none() && !animated.color);
        }
        // A still draws the sampled mask like a static one; the crop is FFmpeg's `perspective` in a
        // still too, so it is refused in both.
        let why = |plan: &RenderPlan| plan.reasons(&GpuCaps::A0, plan.size(u32::MAX));
        let still_why = why(&still);
        assert!(!has(&still_why, |u| matches!(u, Unsupported::KeyedMask(_))));
        assert!(has(&still_why, |u| matches!(u, Unsupported::KeyedCrop(_))));
        let motion_why = why(&motion);
        assert!(has(&motion_why, |u| matches!(u, Unsupported::KeyedMask(_))));
        assert!(has(&motion_why, |u| matches!(u, Unsupported::KeyedCrop(_))));
        // A crop whose zoom never leaves 1 is no keyed crop.
        let mut held = clip.clone();
        held.mask = None;
        held.channels.clear();
        held.set_property_keys(Property::CropZoom, vec![PropertyKey::new(0.0, 1.0)]);
        held.set_property_keys(Property::CropX, vec![PropertyKey::new(0.0, 0.5)]);
        let plan = planner(&single(vec![held]), &assets, PlanMode::Motion, &opts(30.0))
            .at_frame(60)
            .unwrap();
        assert!(plan.layers[0].animated.is_none());
        // A mask's keys without a mask key nothing, and a static mask is no keyed one.
        let mut bare = make_clip(a.id, 0.0, 4.0, 1.0);
        bare.set_property_keys(Property::MaskX, vec![PropertyKey::new(0.0, 0.2), PropertyKey::new(2.0, 0.8)]);
        let plan = planner(&single(vec![bare]), &assets, PlanMode::Motion, &opts(30.0))
            .at_frame(60)
            .unwrap();
        assert!(plan.layers[0].animated.is_none() && plan.layers[0].mask.is_none());
    }

    #[test]
    fn a_transform_keyed_in_part_is_placed_as_the_graph_places_it() {
        use crate::model::{Property, PropertyKey};
        let a = asset();
        let assets = [a.clone()];
        let mut fading = make_clip(a.id, 0.0, 4.0, 0.0);
        fading.transform.scale = 1.5;
        fading.transform.rotation = 20.0;
        fading.set_property_keys(
            Property::Opacity,
            vec![PropertyKey::new(0.0, 0.2), PropertyKey::new(2.0, 1.0)],
        );
        let plan = planner(&single(vec![fading.clone()]), &assets, PlanMode::Motion, &opts(30.0))
            .at_frame(30)
            .unwrap();
        let layer = &plan.layers[0];
        let animated = layer.animated.unwrap();
        let keys = animated.keys.unwrap();
        // Only the opacity is keyed (and it is below full somewhere): the turn is the static one.
        assert_eq!((keys.scale, keys.rotation, keys.opacity), (false, false, true));
        assert!(animated.opacity && !animated.rotates && !animated.zooms && !animated.color);
        assert!((layer.transform.opacity - 0.6).abs() < 1e-9);
        assert_eq!((layer.transform.scale, layer.transform.rotation), (1.5, 20.0));
        // The geometry has the constant zoom and the constant `rotate` box, and the alpha is a `geq`.
        let geom = plan.layer_geometry(layer, (plan.canvas.width, plan.canvas.height)).unwrap();
        assert!(!geom.translucent && geom.rotation.is_some_and(|r| r.out != (geom.picture.0, geom.picture.0)));
        let key_rotates = Some(Keyed::all(true));
        assert_ne!(plan.placement(layer).keyframed, key_rotates);
        // The same clip with the opacity static is a static clip; keyed in part it is never identity.
        let mut still_pose = make_clip(a.id, 0.0, 4.0, 0.0);
        still_pose.set_property_keys(Property::PosX, vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 0.0)]);
        let plan = planner(&single(vec![still_pose]), &assets, PlanMode::Motion, &opts(30.0))
            .at_frame(30)
            .unwrap();
        let geom = plan
            .layer_geometry(&plan.layers[0], (plan.canvas.width, plan.canvas.height))
            .unwrap();
        assert!(
            !geom.matte,
            "the overlay centres the bare picture: it is not padded to the frame"
        );
        assert_eq!(geom.stages.len(), 1, "no zoom is keyed, so no second scale");
    }

    #[test]
    fn only_a_keyed_opacity_skips_the_matrix_a_translucent_layer_needs() {
        use crate::model::{Property, PropertyKey};
        // The pixel format was never recorded, so the layer's matrix is unknown.
        let mut a = asset();
        a.streams[0].pix_fmt = None;
        let assets = [a.clone()];
        let caps = GpuCaps {
            motion: true,
            keyed_opacity: true,
            keyed_zoom: true,
            ..GpuCaps::A0
        };
        let refused = |clip: crate::model::Clip| {
            let plan = planner(&single(vec![clip]), &assets, PlanMode::Motion, &opts(30.0))
                .at_frame(30)
                .unwrap();
            has(&plan.reasons(&caps, plan.size(u32::MAX)), |u| {
                matches!(u, Unsupported::TranslucentMatrix(..))
            })
        };
        let slide = || {
            let mut c = make_clip(a.id, 0.0, 4.0, 0.0);
            c.transform.opacity = 0.5;
            c
        };
        // Static opacity, nothing keyed: the RGB round trip, which needs the matrix.
        assert!(refused(slide()));
        // Static opacity with a *position* keyed: the graph still takes the round trip (the keyed
        // position changes nothing about the alpha), so the matrix is still needed. It used to
        // pass because "something is keyed" was read as "the opacity is a `geq`".
        let mut moving = slide();
        moving.set_property_keys(Property::PosX, vec![PropertyKey::new(0.0, 0.0), PropertyKey::new(2.0, 0.2)]);
        assert!(refused(moving));
        let mut zooming = slide();
        zooming.set_property_keys(Property::Scale, vec![PropertyKey::new(0.0, 1.0), PropertyKey::new(2.0, 1.5)]);
        assert!(refused(zooming));
        // A keyed opacity is a `geq` alpha: no round trip, no matrix.
        let mut fading = slide();
        fading.set_property_keys(
            Property::Opacity,
            vec![PropertyKey::new(0.0, 0.2), PropertyKey::new(2.0, 0.9)],
        );
        assert!(!refused(fading));
        // The legacy bundle keys every number, the opacity included.
        let mut bundle = slide();
        let half = |k: Keyframe| Keyframe { opacity: 0.5, ..k };
        bundle.keyframes = vec![half(keyed(0.0, 1.0, 0.0)), half(keyed(4.0, 1.5, 0.0))];
        assert!(!refused(bundle));
    }

    fn floating_title(start: f64, end: f64) -> crate::model::SvgOverlay {
        crate::model::SvgOverlay {
            id: Uuid::new_v4(),
            name: String::new(),
            svg: "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"/>".to_string(),
            start,
            end,
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            opacity: 1.0,
            offset: 0.0,
            preset: None,
            template: None,
        }
    }

    fn ids(plan: &RenderPlan) -> Vec<Uuid> {
        plan.svg.iter().map(|s| s.id).collect()
    }

    #[test]
    fn a_floating_title_is_on_the_frames_the_export_draws_it_on_with_the_clock_of_its_picture() {
        let a = asset();
        let mut tl = single(vec![make_clip(a.id, 0.0, 5.0, 0.0)]);
        let assets = [a];
        // Without one nothing is named and nothing is refused on its account.
        let none = planner(&tl, &assets, PlanMode::Motion, &opts(25.0)).at_frame(30).unwrap();
        assert!(none.svg.is_empty() && !has(&none.reasons(&GpuCaps::A0, (1920, 1080)), |u| matches!(u, Unsupported::Svg)));
        let rate = planner(&tl, &assets, PlanMode::Motion, &opts(25.0)).canvas().fps;
        let mut title = floating_title(1.0, rate.frame_time(50));
        title.offset = 0.5;
        title.opacity = 0.75;
        let id = title.id;
        tl.svg_overlays.push(title);
        let export = planner(&tl, &assets, PlanMode::Motion, &opts(25.0));
        let still = planner(&tl, &assets, PlanMode::Still, &opts(25.0));
        // As a text overlay is: through its end in an export frame, up to it in a still.
        assert!(export.at_frame(24).unwrap().svg.is_empty());
        assert_eq!(ids(&export.at_frame(25).unwrap()), vec![id]);
        assert_eq!(ids(&export.at_frame(50).unwrap()), vec![id]);
        assert!(export.at_frame(51).unwrap().svg.is_empty());
        assert_eq!(ids(&still.at(rate.frame_time(30)).unwrap()), vec![id]);
        assert!(still.at(rate.frame_time(50)).unwrap().svg.is_empty());
        // The picture is the document at the clock of its sequence: what a slice cut off the front plus the frames since the first one
        // (the export's `svg_sequences`: `doc_t0 + exact_time(j)`), and in a still the title's own `doc_time(t)`.
        let clock = |plan: &RenderPlan| plan.svg[0].title.as_ref().expect("a floating title").doc_t;
        assert_eq!(clock(&export.at_frame(25).unwrap()), 0.5);
        assert_eq!(clock(&export.at_frame(30).unwrap()), 0.5 + rate.exact_time(5));
        let t = rate.frame_time(30);
        assert_eq!(clock(&still.at(t).unwrap()), (t - 1.0) + 0.5);
        let live = export.at_frame(30).unwrap();
        let title = live.svg[0].title.as_ref().unwrap();
        assert_eq!((title.opacity, title.place), (0.75, [0.0, 0.0, 1.0, 1.0]));
        // Its rectangle is the export's, at the size the frame is judged at.
        assert_eq!(
            live.svg[0].rect((1920, 1080)),
            Some(crate::SvgRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080
            })
        );
    }

    #[test]
    fn a_floating_title_is_drawn_only_where_the_overlay_is_measured_and_a_title_clip_by_no_one() {
        let a = asset();
        let mut tl = single(vec![make_clip(a.id, 0.0, 5.0, 0.0)]);
        tl.svg_overlays.push(floating_title(1.0, 2.0));
        let assets = [a];
        let size = (1920, 1080);
        let export = planner(&tl, &assets, PlanMode::Motion, &opts(25.0));
        let live = export.at_frame(30).unwrap();
        let everything = GpuCaps {
            motion: true,
            text: true,
            fades: true,
            transitions: true,
            dip_white: true,
            keyed_opacity: true,
            keyed_zoom: true,
            keyed_color: true,
            mask: true,
            reframe: true,
            hdr: true,
            ..GpuCaps::A0
        };
        // Without the measurement it is the compositor's refusal, once, and the probe moves it.
        for caps in [GpuCaps::A0, everything] {
            let titles: Vec<_> = live
                .reasons(&caps, size)
                .into_iter()
                .filter(|u| matches!(u, Unsupported::SvgOverlay(_)))
                .collect();
            assert_eq!(titles, vec![Unsupported::SvgOverlay(crate::SvgWhy::Unmeasured)], "{caps:?}");
        }
        assert_eq!(
            live.reasons(&everything, size),
            vec![Unsupported::SvgOverlay(crate::SvgWhy::Unmeasured)],
            "and nothing else is in the way"
        );
        assert!(!Unsupported::SvgOverlay(crate::SvgWhy::Unmeasured).frame_wide());
        assert_eq!(Unsupported::SvgOverlay(crate::SvgWhy::Unmeasured).kind(), "svg_overlay");
        let measured = GpuCaps { svg: true, ..everything };
        assert!(live.reasons(&measured, size).is_empty());
        assert!(live.gpu_supported_at(size) || !live.reasons(&GpuCaps::A0, size).is_empty());
        // ... but not over a frame with no clip, nor a composite that is not BT.601.
        let mut bare = live.clone();
        bare.layers.clear();
        assert_eq!(
            bare.reasons(&measured, size),
            vec![Unsupported::SvgOverlay(crate::SvgWhy::NoLayer)]
        );
        let mut bright = live;
        bright.canvas.matrix = YuvMatrix::Bt709;
        assert_eq!(
            bright.reasons(&measured, size),
            vec![Unsupported::SvgOverlay(crate::SvgWhy::Matrix(YuvMatrix::Bt709))]
        );
        // The frames around it are drawn as ever.
        assert!(export.at_frame(24).unwrap().reasons(&everything, size).is_empty());
        // A span says where it starts and stops being drawn.
        let refused: Vec<_> = export
            .span(0.0, 4.0, size, &everything)
            .runs()
            .iter()
            .filter(|r| !r.supported)
            .map(|r| r.frames.clone())
            .collect();
        assert_eq!(refused, vec![25..51]);
        let refused: Vec<_> = export
            .span(0.0, 4.0, size, &measured)
            .runs()
            .iter()
            .filter(|r| !r.supported)
            .map(|r| r.frames.clone())
            .collect();
        assert!(refused.is_empty(), "{refused:?}");

        // A title clip is a clip chain, not an overlay: named without a picture, refused whatever the caps.
        let mut clips = single(vec![make_clip(assets[0].id, 0.0, 5.0, 0.0)]);
        clips.tracks.push(crate::model::Track {
            clips: vec![crate::model::Clip::title(
                crate::model::TitleClip {
                    name: "Intro".into(),
                    svg: "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"/>".into(),
                    template: None,
                },
                1.0,
                2.0,
            )],
            ..crate::model::Track::new(StreamKind::Video, "V2")
        });
        let titled = planner(&clips, &assets, PlanMode::Motion, &opts(25.0)).at_frame(30).unwrap();
        assert_eq!(titled.svg.len(), 1);
        assert!(titled.svg[0].title.is_none() && titled.svg[0].rect(size).is_none());
        assert!(has(&titled.reasons(&measured, size), |u| matches!(u, Unsupported::Svg)));
        assert_eq!(Unsupported::Svg.kind(), "svg");
        assert!(Unsupported::Svg.frame_wide());
    }

    #[test]
    fn a_text_overlay_is_live_to_its_end_in_an_export_frame_and_not_in_a_still() {
        let a = asset();
        let mut title = TextOverlay::new("Fish:chips", 1.0, 2.0);
        title.bold = true;
        title.color = "not a colour".into();
        title.bg = Some("also;bad".into());
        title.keyframes = vec![
            crate::model::TextKeyframe {
                time: 0.0,
                pos_x: 0.2,
                pos_y: 0.8,
                opacity: 0.0,
            },
            crate::model::TextKeyframe {
                time: 1.0,
                pos_x: 0.8,
                pos_y: 0.8,
                opacity: 1.0,
            },
        ];
        let mut tl = single(vec![make_clip(a.id, 0.0, 5.0, 0.0)]);
        tl.overlays.push(title.clone());
        let assets = [a];
        let export = planner(&tl, &assets, PlanMode::Motion, &opts(25.0));
        let rate = export.canvas().fps;
        // Frame 50 is read as `2.0` or an ulp after it; make the overlay end exactly there.
        tl.overlays[0].end = rate.frame_time(50);
        let export = planner(&tl, &assets, PlanMode::Motion, &opts(25.0));
        let still = planner(&tl, &assets, PlanMode::Still, &opts(25.0));
        assert_eq!(export.at_frame(50).unwrap().overlays.len(), 1);
        assert!(export.at_frame(51).unwrap().overlays.is_empty());
        assert!(still.at(rate.frame_time(50)).unwrap().overlays.is_empty());
        // The text is sampled where the graph evaluates it, and what is free-form is made safe.
        let text = &export.at_frame(30).unwrap().overlays[0];
        let t = rate.frame_time(30);
        assert_eq!(
            (text.pos, text.alpha),
            ((title.sample(t).0, title.sample(t).1), title.sample(t).2)
        );
        assert_eq!((text.color.as_str(), text.bg.as_deref()), ("white", None));
        assert_eq!(text.font_file, crate::fonts::default_font_file(true));
        assert!(
            !text.synthetic_bold,
            "the shipped default has a bold face, so nothing is thickened"
        );
        // A family with no bold face is: the plan thickens what the graph thickens.
        tl.overlays[0].font = Some(crate::fonts::PINNED_FAMILY.into());
        let named = crate::fonts::with_pinned_default_font(|| {
            let export = planner(&tl, &assets, PlanMode::Motion, &opts(25.0));
            export.at_frame(30).unwrap().overlays[0].clone()
        });
        assert_eq!(
            named.font_file.as_deref(),
            Some(std::path::Path::new("/kerf-test/fonts/PinnedSans-Regular.ttf"))
        );
        assert!(named.synthetic_bold);
        // ...which a text pass that blends the glyph bitmaps in turn, as `drawtext` does, draws: a thickened border
        // and print under 12 px included (one mask of their sum is not their blends).
        let mut thick = export.at_frame(30).unwrap();
        thick.overlays[0] = named;
        let drawn = GpuCaps {
            motion: true,
            text: true,
            ..GpuCaps::A0
        };
        let size = thick.size(u32::MAX);
        assert!(thick.reasons(&drawn, size).is_empty(), "{:?}", thick.reasons(&drawn, size));
        let mut small = export.at_frame(30).unwrap();
        let (_, h) = small.size(u32::MAX);
        small.overlays[0].size = 4.4 / f64::from(h);
        assert!(small.reasons(&drawn, size).is_empty(), "{:?}", small.reasons(&drawn, size));
        // Without it no text is drawn at all.
        let none = GpuCaps { text: false, ..drawn };
        assert_eq!(small.reasons(&none, size), vec![Unsupported::Text]);
        // What the plan can tell cannot be taken apart: a tab, a text of over 160 characters, one too wide to
        // measure.
        let mut odd = export.at_frame(30).unwrap();
        odd.overlays[0].text = "a\tb".into();
        assert_eq!(
            odd.reasons(&drawn, size),
            vec![Unsupported::TextSequence("a tab in the text".into())]
        );
        odd.overlays[0].text = "x".repeat(161);
        assert_eq!(
            odd.reasons(&drawn, size),
            vec![Unsupported::TextSequence("161 characters of text (over 160)".into())]
        );
        odd.overlays[0].text = "x".repeat(160);
        odd.overlays[0].size = 0.03;
        assert!(odd.reasons(&drawn, size).is_empty(), "160 characters at 16 px");
        odd.overlays[0].size = 0.2;
        let why = odd.reasons(&drawn, size);
        assert!(
            matches!(why.as_slice(), [Unsupported::TextSequence(w)] if w.contains("too wide to measure")),
            "{why:?}"
        );
    }

    #[test]
    fn a_slice_plans_like_the_cut_it_was_taken_from() {
        let a = asset();
        let mut moving = make_clip(a.id, 5.0, 25.0, 2.0);
        moving.speed = 2.0;
        moving.keyframes = vec![keyed(0.0, 1.0, 0.0), keyed(4.0, 0.5, 0.25), keyed(10.0, 2.0, -0.1)];
        let mut back = make_clip(a.id, 30.0, 40.0, 6.0);
        back.speed = -1.0;
        let tl = timeline_of(vec![video_track(vec![moving]), video_track(vec![back])]);
        let assets = [a];
        let full = planner(&tl, &assets, PlanMode::Still, &ExportOptions::default());
        // A slice cuts clips at both edges: the front one has its source and its keyframes moved.
        let (from, to) = (4.0, 9.5);
        let part = planner(&tl.slice(from, to), &assets, PlanMode::Still, &ExportOptions::default());
        let mut compared = 0;
        for i in 0..110 {
            let t = f64::from(i) * 0.05;
            let (p, f) = (part.at(t).unwrap(), full.at(from + t).unwrap());
            assert_eq!(p.layers.len(), f.layers.len(), "t = {t}");
            compared += p.layers.len();
            for (pl, fl) in p.layers.iter().zip(&f.layers) {
                let (a, b) = (pl.transform, fl.transform);
                assert_eq!(pl.asset_id, fl.asset_id);
                assert!((pl.source_time - fl.source_time).abs() < 1e-9, "t = {t}");
                for (x, y) in [
                    (a.scale, b.scale),
                    (a.pos_x, b.pos_x),
                    (a.rotation, b.rotation),
                    (a.opacity, b.opacity),
                ] {
                    assert!((x - y).abs() < 1e-9, "t = {t}: {a:?} vs {b:?}");
                }
            }
        }
        assert!(compared > 150, "the slice must keep clips on screen ({compared})");
    }

    #[test]
    fn a_delivery_plans_its_own_canvas_and_the_crop_the_clips_carry_for_it() {
        let a = asset();
        let mut clip = make_clip(a.id, 0.0, 4.0, 0.0);
        clip.framings = vec![Framing {
            aspect_w: 9,
            aspect_h: 16,
            crop_left: 0.2,
            crop_right: 0.3,
            crop_top: 0.0,
            crop_bottom: 0.0,
        }];
        let tl = single(vec![clip]);
        let assets = [a];
        let vertical = Delivery::new(1080, 1920, Fit::Cover);
        let plan = |tl: &Timeline| {
            planner(tl, &assets, PlanMode::Still, &ExportOptions::default())
                .at(1.0)
                .unwrap()
        };
        let (landscape, delivered) = (plan(&tl), plan(&tl.for_delivery(vertical)));
        assert_eq!((landscape.canvas.width, landscape.canvas.fit), (1920, Fit::Contain));
        assert_eq!(
            (delivered.canvas.width, delivered.canvas.height, delivered.canvas.fit),
            (1080, 1920, Fit::Cover)
        );
        let crop = |t: Transform| (t.crop_left, t.crop_right);
        assert_eq!(crop(landscape.layers[0].transform), (0.0, 0.0));
        assert_eq!(crop(delivered.layers[0].transform), (0.2, 0.3));
    }

    // ---- picks, the media a plan describes, spans and the hand-over ----------------------

    #[test]
    fn an_export_pick_carries_the_end_of_stream_answer_the_probe_gave() {
        let assets = [asset()];
        let tl = single(vec![make_clip(assets[0].id, 0.0, 2.0, 0.0)]);
        for answer in [None, Some(false), Some(true)] {
            let plan = crate::engine::with_fps_eof(answer, || {
                Planner::new(&tl, &assets, &opts(30.0), PlanRequest::motion(FIXED))
                    .unwrap()
                    .at_frame(0)
                    .unwrap()
            });
            assert!(
                matches!(plan.layers[0].pick, Pick::Fps(p) if p.keeps_eof_frame == answer),
                "{answer:?}: {:?}",
                plan.layers[0].pick
            );
        }
    }

    #[test]
    fn a_still_asks_for_the_frame_ss_lands_on_and_an_export_frame_carries_the_fps_pick() {
        let (a, img) = (asset(), crate::engine::test_support::img_asset(Uuid::new_v4()));
        let mut back = make_clip(a.id, 2.0, 6.0, 1.0);
        back.speed = -2.0;
        let tl = timeline_of(vec![
            video_track(vec![back]),
            video_track(vec![make_clip(img.id, 0.0, 3.0, 0.0)]),
        ]);
        let assets = [a, img];
        let still = planner(&tl, &assets, PlanMode::Still, &opts(30.0)).at(1.5).unwrap();
        // The still decodes where `-ss` goes; a still image has its one frame.
        assert_eq!(still.layers[0].pick, Pick::AtOrAfter(still.layers[0].source_time));
        assert_eq!(still.layers[1].pick, Pick::AtOrAfter(0.0));
        let export = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(45).unwrap();
        let want = FpsPick {
            speed: 2.0,
            reverse: true,
            window: (2.0, 6.0),
            start: 1.0,
            end: 3.0,
            frame: 45,
            fps: Rational::new(30, 1).unwrap(),
            drop_first: false,
            lead: 0.0,
            image: None,
            pinned: false,
            keeps_eof_frame: Some(false),
        };
        assert_eq!(export.layers[0].pick, Pick::Fps(want));
        // A still image is a run of frames made up from the delivery rate (`-loop 1 -framerate`).
        assert!(matches!(export.layers[1].pick, Pick::Fps(p) if p.image == Some(Rational::new(30, 1).unwrap()) && !p.drop_first));
        // A transition's tail is in the pick's window, as it is in the chain's trim, and so is the
        // read past the clip's end (a frame of the 30 fps source and an output frame), which the
        // pick's `end` cuts off again.
        let (out, mut inc) = (
            make_clip(assets[0].id, 0.0, 2.0, 0.0),
            make_clip(assets[0].id, 10.0, 14.0, 2.0),
        );
        inc.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration: 1.0,
        });
        let tl = single(vec![out, inc]);
        let plan = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).at_frame(75).unwrap();
        assert!(matches!(plan.layers[0].pick, Pick::Fps(p) if p.window == (0.0, 3.0 + 1.0 / 30.0 + 1.0 / 30.0) && p.end == 3.0));
    }

    #[test]
    fn a_ramped_clip_plans_the_source_time_of_its_map_and_the_compositor_refuses_it() {
        use crate::model::{RampEasing, SpeedKey};
        let a = asset();
        // 1x to 3x over 2 s, then 3x: source 10..20 is 2 s of ramp (4 source seconds) and 2 more at 3x.
        let mut ramped = make_clip(a.id, 10.0, 20.0, 5.0);
        ramped.speed_ramp = vec![SpeedKey::new(0.0, 1.0), SpeedKey::new(2.0, 3.0)];
        assert!((ramped.duration() - 4.0).abs() < 1e-9);
        let tl = single(vec![ramped]);
        let caps = crate::plan_caps::GpuCaps::A0;
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let planner = planner(&tl, std::slice::from_ref(&a), mode, &opts(30.0));
            // At 6 s (1 s in) the clip has travelled 1.5 source seconds, not 1 or 3.
            let plan = planner.at(6.0).unwrap();
            let layer = &plan.layers[0];
            assert!((layer.source_time - 11.5).abs() < 1e-9, "{mode:?}: {}", layer.source_time);
            assert!((layer.clip_time - 1.0).abs() < 1e-9);
            assert!(layer.timing.ramped && (layer.timing.speed - 2.5).abs() < 1e-9);
            // Refused whole, in a still as in an export frame.
            let why: Vec<_> = plan.size_free_reasons(&caps).iter().map(|u| u.kind()).collect();
            assert!(why.contains(&"speed_ramp"), "{mode:?}: {why:?}");
            assert!(!plan.gpu_supported());
        }
        // The export's pick names no frame rather than the wrong one a constant speed would.
        let plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0))
            .at_frame(6 * 30)
            .unwrap();
        let Pick::Fps(pick) = plan.layers[0].pick else {
            panic!("{:?}", plan.layers[0].pick)
        };
        let frames = crate::frame_pick::SourceFrames {
            pts: &(0..600).map(|i| i * 512).collect::<Vec<i64>>(),
            time_base: Rational::new(1, 15360).unwrap(),
            start_us: 0,
            last_duration: 512,
        };
        assert_eq!(Pick::Fps(pick).select(&frames), None);
        // A clip without a ramp is not refused, whatever its constant speed.
        let mut fast = make_clip(a.id, 10.0, 20.0, 5.0);
        fast.speed = 3.0;
        let plan = planner(&single(vec![fast]), std::slice::from_ref(&a), PlanMode::Still, &opts(30.0))
            .at(6.0)
            .unwrap();
        assert!(!plan.layers[0].timing.ramped);
        assert!(!plan.size_free_reasons(&caps).iter().any(|u| u.kind() == "speed_ramp"));
        // A hold keeps its speed to the next key: the second after it is 1.5 source seconds at 1.5x.
        let mut held = make_clip(a.id, 10.0, 20.0, 0.0);
        held.speed_ramp = vec![
            SpeedKey {
                time: 0.0,
                speed: 1.5,
                easing: RampEasing::Hold,
            },
            SpeedKey::new(2.0, 4.0),
        ];
        let plan = planner(&single(vec![held]), std::slice::from_ref(&a), PlanMode::Still, &opts(30.0))
            .at(1.0)
            .unwrap();
        assert!((plan.layers[0].source_time - 11.5).abs() < 1e-9);
    }

    #[test]
    fn a_stabilized_clip_is_refused_in_a_still_and_an_export_frame() {
        let a = asset();
        let mut steady = make_clip(a.id, 10.0, 20.0, 0.0);
        steady.stabilize = Some(crate::model::Stabilize::default());
        let caps = crate::plan_caps::GpuCaps::A0;
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let plan = planner(&single(vec![steady.clone()]), std::slice::from_ref(&a), mode, &opts(30.0))
                .at(2.0)
                .unwrap();
            assert!(plan.layers[0].timing.stabilized);
            let why: Vec<_> = plan.size_free_reasons(&caps).iter().map(|u| u.kind()).collect();
            assert!(why.contains(&"stabilized"), "{mode:?}: {why:?}");
            assert!(!plan.gpu_supported());
        }
        let plain = make_clip(a.id, 10.0, 20.0, 0.0);
        let plan = planner(&single(vec![plain]), std::slice::from_ref(&a), PlanMode::Still, &opts(30.0))
            .at(2.0)
            .unwrap();
        assert!(!plan.layers[0].timing.stabilized);
        assert!(!plan.size_free_reasons(&caps).iter().any(|u| u.kind() == "stabilized"));
    }

    #[test]
    fn a_stabilized_and_blended_clip_is_refused_for_both() {
        use crate::model::BlendMode;
        let a = asset();
        let mut both = make_clip(a.id, 0.0, 4.0, 0.0);
        both.blend_mode = BlendMode::Screen;
        both.stabilize = Some(crate::model::Stabilize::default());
        let tl = timeline_of(vec![
            video_track(vec![make_clip(a.id, 0.0, 4.0, 0.0)]),
            video_track(vec![both]),
        ]);
        let caps = crate::plan_caps::GpuCaps::A0;
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &opts(30.0)).at(1.0).unwrap();
            let why: Vec<_> = plan.size_free_reasons(&caps).iter().map(|u| u.kind()).collect();
            assert!(
                why.contains(&"stabilized") && why.contains(&"blend_mode"),
                "{mode:?}: {why:?}"
            );
        }
    }

    #[test]
    fn a_blended_clip_is_planned_with_its_mode_and_the_compositor_refuses_it_alone() {
        use crate::model::BlendMode;
        let a = asset();
        let mut screened = make_clip(a.id, 0.0, 4.0, 0.0);
        screened.blend_mode = BlendMode::Screen;
        let tl = timeline_of(vec![
            video_track(vec![make_clip(a.id, 0.0, 4.0, 0.0)]),
            video_track(vec![screened]),
        ]);
        let caps = crate::plan_caps::GpuCaps::A0;
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &opts(30.0)).at(1.0).unwrap();
            let blends: Vec<_> = plan.layers.iter().map(|l| l.blend).collect();
            assert_eq!(blends, [BlendMode::Normal, BlendMode::Screen], "{mode:?}");
            let why = plan.size_free_reasons(&caps);
            let refused: Vec<_> = why.iter().filter(|u| u.kind() == "blend_mode").collect();
            assert_eq!(refused.len(), 1, "{mode:?}: {why:?}");
            assert!(
                refused[0].to_string().starts_with("layer 1 "),
                "the top layer: {}",
                refused[0]
            );
            assert!(!plan.gpu_supported());
        }
        // Normal is the plain composite and refuses nothing.
        let plan = planner(
            &single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]),
            std::slice::from_ref(&a),
            PlanMode::Still,
            &opts(30.0),
        )
        .at(1.0)
        .unwrap();
        assert!(!plan.size_free_reasons(&caps).iter().any(|u| u.kind() == "blend_mode"));
    }

    #[test]
    fn a_blend_is_drawn_where_the_chain_is_exact_and_each_cause_that_it_is_not_is_listed() {
        use crate::model::BlendMode;
        use crate::plan_caps::{BlendExtras, BlendKinds, GpuCaps};
        let a = asset();
        let caps = GpuCaps {
            blend: BlendKinds::ALL,
            ..GpuCaps::A0
        };
        let translucent_caps = GpuCaps {
            blend_extras: BlendExtras::TRANSLUCENT,
            ..caps
        };
        let why_in = |caps: &GpuCaps, edit: &dyn Fn(&mut Clip), assets: &[Asset], size: (u32, u32)| {
            let mut top = make_clip(a.id, 0.0, 4.0, 0.0);
            top.blend_mode = BlendMode::HardLight;
            edit(&mut top);
            let tl = timeline_of(vec![
                video_track(vec![make_clip(a.id, 0.0, 4.0, 0.0)]),
                video_track(vec![top]),
            ]);
            let plan = planner(&tl, assets, PlanMode::Still, &opts(30.0)).at(1.0).unwrap();
            plan.reasons(caps, size)
                .into_iter()
                .filter(|u| u.kind() == "blend_mode")
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
        };
        let why_for = |edit: &dyn Fn(&mut Clip), assets: &[Asset], size: (u32, u32)| why_in(&caps, edit, assets, size);
        let one = std::slice::from_ref(&a);
        let size = (1920, 1080);
        // A clip at its own size, upright and opaque, over an even frame: drawn, every mode in the caps.
        assert_eq!(why_for(&|_| {}, one, size), Vec::<String>::new());
        // Its own alpha (keyed opacity, a mask) is no cause: the alpha plane is what the last overlay weighs the mix by.
        assert!(why_for(&|c| c.mask = Some(crate::model::Mask::default()), one, size).is_empty());
        // A resize is the fit pass's (its scaler is `ScalerApproximate`'s to refuse, not the blend's), and an opacity below 1 is the round trip's
        // layer where the blend chain was measured to carry it (`BlendExtras::TRANSLUCENT`).
        assert!(why_for(&|c| c.transform.scale = 0.6, one, size).is_empty());
        let translucent = |c: &mut Clip| c.transform.opacity = 0.5;
        assert!(why_in(&translucent_caps, &translucent, one, size).is_empty());
        assert!(why_in(
            &translucent_caps,
            &|c| {
                c.transform.scale = 0.6;
                c.transform.opacity = 0.5;
            },
            one,
            size
        )
        .is_empty());
        assert!(why_for(&translucent, one, size)
            .iter()
            .any(|w| w.contains("below full opacity") && w.contains("not measured")));
        // Each of what the chain is not exact for names itself.
        let has = |why: &[String], cause: &str| why.iter().any(|w| w.contains(cause));
        assert!(has(&why_for(&|c| c.transform.rotation = 10.0, one, size), "rotated layer"));
        // A quarter turn lands on whole samples and is drawn; any other angle is a fixed-point edge.
        for turn in [90.0, 180.0, 270.0, -90.0] {
            assert!(why_for(&|c| c.transform.rotation = turn, one, size).is_empty(), "{turn}");
        }
        assert!(has(&why_for(&|c| c.transform.rotation = 91.0, one, size), "rotated layer"));
        // A grade runs its RGB round trip on `yuva420p` under a blend, which the grade's model is not.
        let graded = |c: &mut Clip| {
            c.grade = crate::model::Grade {
                wheels: Some(crate::model::Wheels {
                    shadows: crate::model::Wheel {
                        x: 0.3,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }
        };
        assert!(has(&why_for(&graded, one, size), "a grade under a blend"));
        // A mode that is not in the caps (the probe did not match this FFmpeg) is refused by the plan alone.
        let mut top = make_clip(a.id, 0.0, 4.0, 0.0);
        top.blend_mode = BlendMode::Screen;
        let tl = timeline_of(vec![
            video_track(vec![make_clip(a.id, 0.0, 4.0, 0.0)]),
            video_track(vec![top]),
        ]);
        let plan = planner(&tl, one, PlanMode::Still, &opts(30.0)).at(1.0).unwrap();
        let without = GpuCaps {
            blend: BlendKinds::ALL.without(BlendKinds::of(BlendMode::Screen)),
            ..caps
        };
        assert!(plan.reasons(&caps, size).iter().all(|u| u.kind() != "blend_mode"));
        assert!(plan
            .reasons(&without, size)
            .iter()
            .any(|u| u.to_string().contains("no compositor pass draws this mode")));
        // An RGB picture is converted by the graph where the compositor has the decode's 4:2:0.
        let mut rgb = asset();
        rgb.streams[0].pix_fmt = Some("rgb24".into());
        let both = [a.clone(), rgb.clone()];
        let mut top = make_clip(rgb.id, 0.0, 4.0, 0.0);
        top.blend_mode = BlendMode::Screen;
        let tl = timeline_of(vec![
            video_track(vec![make_clip(a.id, 0.0, 4.0, 0.0)]),
            video_track(vec![top]),
        ]);
        let plan = planner(&tl, &both, PlanMode::Still, &opts(30.0)).at(1.0).unwrap();
        assert!(plan
            .size_free_reasons(&caps)
            .iter()
            .any(|u| u.to_string().contains("an RGB picture")));
    }

    #[test]
    fn the_matrix_a_blend_is_drawn_in_is_the_graphs_and_fcc_and_240m_have_no_tables() {
        use crate::render_plan::YuvMatrix;
        let a = asset();
        let tl = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
        let mut plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0))
            .at(1.0)
            .unwrap();
        for (tag, matrix) in [
            (None, Some(YuvMatrix::Bt601)),
            (Some("smpte170m"), Some(YuvMatrix::Bt601)),
            (Some("bt470bg"), Some(YuvMatrix::Bt601)),
            (Some("bt709"), Some(YuvMatrix::Bt709)),
            (Some("bt2020nc"), Some(YuvMatrix::Bt2020)),
            (Some("smpte240m"), None),
            (Some("fcc"), None),
        ] {
            plan.canvas.blend_tag = tag;
            assert_eq!(plan.blend_matrix(), matrix, "{tag:?}");
        }
    }

    /// A blend is drawn for the matrix tags that were proven (an allow-list), not for the ones nothing refuses: a bottom layer, or a blended
    /// clip, stating `bt2020c`, `ycgco`, `ictcp`, ... is refused whatever the composite policy says (FFmpeg 9 cannot export it, FFmpeg 6 reads it
    /// as untagged), in a still and an export frame alike.
    #[test]
    fn a_blend_over_a_matrix_tag_with_no_proven_table_is_refused_under_every_policy() {
        use crate::model::BlendMode;
        use crate::plan_caps::{BlendExtras, BlendKinds, GpuCaps};
        let caps = GpuCaps {
            blend: BlendKinds::ALL,
            blend_extras: BlendExtras::BT2020,
            motion: true,
            ..GpuCaps::A0
        };
        let tagged = |tag: Option<&str>| {
            let mut a = asset();
            a.streams[0].color_space = tag.map(str::to_string);
            a
        };
        let blend_why = |bottom: &Asset, top: &Asset, mode: PlanMode, policy| {
            let mut c = make_clip(top.id, 0.0, 4.0, 0.0);
            c.blend_mode = BlendMode::Multiply;
            let tl = timeline_of(vec![
                video_track(vec![make_clip(bottom.id, 0.0, 4.0, 0.0)]),
                video_track(vec![c]),
            ]);
            let assets = [bottom.clone(), top.clone()];
            let planner = Planner::new(
                &tl,
                &assets,
                &opts(30.0),
                PlanRequest {
                    mode,
                    ..PlanRequest::still(policy)
                },
            )
            .unwrap();
            let plan = if mode == PlanMode::Motion {
                planner.at_frame(15).unwrap()
            } else {
                planner.at(0.5).unwrap()
            };
            let size = (plan.canvas.width, plan.canvas.height);
            plan.reasons(&caps, size)
                .into_iter()
                .filter(|u| u.kind() == "blend_mode")
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
        };
        let listed = [None, Some("smpte170m"), Some("bt470bg")];
        let unlisted = [
            "bt2020c",
            "ycgco",
            "ictcp",
            "chroma-derived-nc",
            "chroma-derived-c",
            "smpte2085",
            "gbr",
        ];
        for mode in [PlanMode::Still, PlanMode::Motion] {
            for policy in [FIXED, CompositeColorPolicy::BottomLayerTag, CompositeColorPolicy::Unknown] {
                for tag in listed {
                    let (bottom, top) = (tagged(tag), tagged(tag));
                    assert!(
                        blend_why(&bottom, &top, mode, policy).is_empty(),
                        "{tag:?} {mode:?} {policy:?}: {:?}",
                        blend_why(&bottom, &top, mode, policy)
                    );
                }
                for tag in unlisted {
                    let (odd, plain) = (tagged(Some(tag)), tagged(None));
                    for (bottom, top, what) in [(&odd, &plain, "bottom"), (&plain, &odd, "top"), (&odd, &odd, "both")] {
                        let why = blend_why(bottom, top, mode, policy);
                        assert!(!why.is_empty(), "{tag} on the {what} {mode:?} {policy:?} is refused");
                    }
                }
            }
        }
    }

    #[test]
    fn a_padded_proxy_read_from_the_start_drops_the_clone_and_a_seek_skips_it() {
        let mut a = asset();
        a.path = "/home/u/.cache/kerf/proxies/0123456789abcdef.lead.mp4".into();
        let tl = timeline_of(vec![
            video_track(vec![make_clip(a.id, 0.0, 2.0, 0.0)]),
            video_track(vec![make_clip(a.id, 1.0, 3.0, 0.0)]),
            video_track(vec![make_clip(a.id, 0.0005, 2.0, 0.0)]),
        ]);
        let plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0))
            .at_frame(3)
            .unwrap();
        let drops: Vec<_> = plan
            .layers
            .iter()
            .map(|l| matches!(l.pick, Pick::Fps(p) if p.drop_first))
            .collect();
        // From the very head (and within a millisecond of it, which the chain does not seek)
        // the clone goes; from a second in, `-ss` has skipped it.
        assert_eq!(drops, [true, false, true]);
        let plain = asset();
        let tl = single(vec![make_clip(plain.id, 0.0, 2.0, 0.0)]);
        let plan = planner(&tl, &[plain], PlanMode::Motion, &opts(30.0)).at_frame(3).unwrap();
        assert!(matches!(plan.layers[0].pick, Pick::Fps(p) if !p.drop_first));
    }

    /// Every asset decodes from a 1280x720 4:2:0 proxy of its own, as `ProxyMedia` finds one.
    #[derive(Debug)]
    struct Proxied;

    impl MediaResolver for Proxied {
        fn resolve(&self, asset: &Asset) -> SourceMedia {
            let mut video = asset.streams[0].clone();
            (video.width, video.height) = (Some(1280), Some(720));
            (video.pix_fmt, video.color_transfer, video.color_primaries) = (Some("yuv420p".into()), None, None);
            SourceMedia {
                path: "/home/u/.cache/kerf/proxies/0123456789abcdef.lead.mp4".into(),
                proxy: true,
                video: Some(video),
            }
        }
    }

    #[test]
    fn a_late_starting_sources_lead_reaches_the_pick_of_the_original_and_of_its_padded_proxy() {
        let mut a = asset();
        a.streams[0].lead = 0.5;
        let fps_of = |clip: Clip, request: PlanRequest| {
            let tl = single(vec![clip]);
            let plan = Planner::new(&tl, std::slice::from_ref(&a), &opts(30.0), request)
                .unwrap()
                .at_frame(3)
                .unwrap();
            match plan.layers[0].pick {
                Pick::Fps(f) => f,
                other => panic!("{other:?}"),
            }
        };
        // From inside the lead: the lead rides along, the window is not seeked, and a padded
        // proxy (which keeps the original's times) drops its clone as for a head clip.
        let head = fps_of(make_clip(a.id, 0.2, 4.0, 0.0), PlanRequest::motion(FIXED));
        assert_eq!((head.lead, head.seek(), head.drop_first), (0.5, Some(0.0), false));
        let proxied = fps_of(
            make_clip(a.id, 0.2, 4.0, 0.0),
            PlanRequest::motion(FIXED).with_media(&Proxied),
        );
        assert_eq!((proxied.lead, proxied.seek(), proxied.drop_first), (0.5, Some(0.0), true));
        // Past it: seeked as ever, so the seek skips the clone.
        let past = fps_of(
            make_clip(a.id, 1.0, 4.0, 0.0),
            PlanRequest::motion(FIXED).with_media(&Proxied),
        );
        assert_eq!((past.lead, past.seek(), past.drop_first), (0.5, Some(1.0), false));
    }

    #[test]
    fn a_plan_over_a_proxy_describes_the_proxy_and_keeps_the_originals_canvas() {
        let mut a = asset();
        a.streams[0].pix_fmt = Some("yuv422p10le".into());
        a.streams[0].color_transfer = Some("arib-std-b67".into());
        let tl = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
        let assets = std::slice::from_ref(&a);
        let layer_of = |request: PlanRequest| Planner::new(&tl, assets, &opts(30.0), request).unwrap().at_frame(3).unwrap();
        let original = layer_of(PlanRequest::motion(FIXED));
        let (l, proxied) = (&original.layers[0], layer_of(PlanRequest::motion(FIXED).with_media(&Proxied)));
        // The file itself: its size and format, and an HDR flag the chain tone-maps.
        assert!(!l.source.proxy && l.path == a.path);
        assert_eq!((l.stream.width, l.stream.pix_fmt.as_deref()), (1920, Some("yuv422p10le")));
        assert!(l.hdr.is_some());
        // The proxy: the 4:2:0 picture it is (so nothing is refused for the format of the
        // original), already SDR, its path, and the pad's clone to drop.
        let p = &proxied.layers[0];
        assert!(p.source.proxy && p.path.ends_with("0123456789abcdef.lead.mp4"));
        assert_eq!(
            (p.stream.width, p.stream.height, p.stream.pix_fmt.as_deref()),
            (1280, 720, Some("yuv420p"))
        );
        assert!(p.hdr.is_none() && matches!(p.pick, Pick::Fps(f) if f.drop_first));
        // The delivery frame is the cut's, whatever is decoded; the geometry starts from the picture
        // that arrives.
        assert_eq!(
            (proxied.canvas.width, proxied.canvas.height),
            (original.canvas.width, original.canvas.height)
        );
        let size = (proxied.canvas.width, proxied.canvas.height);
        let stage = proxied.layer_geometry(p, size).unwrap().stages[0].src;
        assert_eq!((stage.w, stage.h), (1280, 720));
        // The default request is the original, and says so.
        assert_eq!(PlanRequest::still(FIXED).media.resolve(&a), SourceMedia::original(&a));
    }

    /// Counts how often it is asked.
    #[derive(Debug, Default)]
    struct Counting(std::sync::atomic::AtomicUsize);

    impl MediaResolver for Counting {
        fn resolve(&self, asset: &Asset) -> SourceMedia {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            SourceMedia::original(asset)
        }
    }

    #[test]
    fn only_the_assets_a_cut_shows_are_resolved() {
        // A resolver may read the disk, and a library holds assets the timeline never uses.
        let (shown, unused, audio) = (asset(), asset(), crate::engine::test_support::av_asset(Uuid::new_v4(), 5.0));
        let tl = timeline_of(vec![
            video_track(vec![make_clip(shown.id, 0.0, 2.0, 0.0)]),
            crate::engine::test_support::audio_track(vec![make_clip(audio.id, 0.0, 2.0, 0.0)]),
        ]);
        let counting = Counting::default();
        let request = PlanRequest::motion(FIXED).with_media(&counting);
        Planner::new(&tl, &[shown, unused, audio], &opts(30.0), request).unwrap();
        assert_eq!(counting.0.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn a_rate_the_canvas_and_the_clips_parse_differently_is_refused_in_an_export_frame() {
        let a = asset();
        let tl = single(vec![make_clip(a.id, 0.0, 4.0, 0.0)]);
        let refused = |fps: f64, mode| {
            let plan = planner(&tl, std::slice::from_ref(&a), mode, &opts(fps)).at_frame(5).unwrap();
            let caps = GpuCaps {
                motion: true,
                ..GpuCaps::A0
            };
            plan.reasons(&caps, plan.size(u32::MAX))
                .iter()
                .any(|r| matches!(r, Unsupported::PickRate { .. }))
        };
        // 29.970029 is 92997/3103 on the canvas and 29970029/1000000 on a clip: two frame grids.
        assert!(refused(29.970029, PlanMode::Motion));
        assert!(!refused(29.97, PlanMode::Motion) && !refused(30.0, PlanMode::Motion));
        // A still counts its fades on the canvas's rate and the still's `fade` runs on the clip's:
        // different frame grids refuse a still too, while one is running and not otherwise.
        assert!(!refused(29.970029, PlanMode::Still));
        let mut fading = make_clip(a.id, 0.0, 4.0, 0.0);
        fading.fade_in = 2.0;
        let tl = single(vec![fading]);
        let still_refused = |fps: f64, frame: u64| {
            let plan = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(fps))
                .at_frame(frame)
                .unwrap();
            let caps = GpuCaps {
                fades: true,
                ..GpuCaps::A0
            };
            plan.reasons(&caps, plan.size(u32::MAX))
                .iter()
                .any(|r| matches!(r, Unsupported::PickRate { .. }))
        };
        assert!(still_refused(29.970029, 5), "inside the fade");
        assert!(!still_refused(29.970029, 90), "after it");
        assert!(!still_refused(29.97, 5) && !still_refused(30.0, 5));
    }

    /// A 30 fps export of a cut with a fade-in over the first second and a dissolve into a second
    /// clip at 4 s (1 s long), the second also fading in.
    fn fading_cut() -> (Timeline, Vec<Asset>) {
        let a = asset();
        let mut first = make_clip(a.id, 0.0, 4.0, 0.0);
        first.fade_in = 1.0;
        let mut second = make_clip(a.id, 10.0, 16.0, 4.0);
        second.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration: 1.0,
        });
        (single(vec![first, second]), vec![a])
    }

    #[test]
    fn a_span_says_where_the_compositor_draws_and_the_first_frame_it_does_not() {
        let (tl, assets) = fading_cut();
        let p = planner(&tl, &assets, PlanMode::Motion, &opts(30.0));
        let size = (1920, 1080);
        let motion = GpuCaps {
            motion: true,
            ..GpuCaps::A0
        };
        // Frames 0..30 are inside the fade-in, 120..151 inside the dissolve (the outgoing clip
        // on its tail, the incoming on its ramp): runs of refusals either side of what is drawn.
        let span = p.span(0.0, 6.0, size, &motion);
        let runs: Vec<_> = span.runs().iter().map(|r| (r.frames.clone(), r.supported)).collect();
        // (Frame 119 holds the incoming clip as a candidate, its enable window opened a frame
        // early, and frame 150 is the cut's closing frame, a candidate of the outgoing one.)
        assert_eq!(runs, [(0..30, false), (30..119, true), (119..151, false), (151..180, true)]);
        // Asking for the next refusal is asking for the first frame of a run.
        let at = |k: u64| Rational::new(30, 1).unwrap().exact_time(k);
        assert_eq!(span.first_unsupported(0.0, 5.0), Some(0.0));
        assert_eq!(span.first_unsupported(1.5, 5.0), Some(at(119)));
        assert_eq!(span.first_unsupported(1.5, 2.0), None);
        assert_eq!(span.first_unsupported(4.5, 5.0), Some(4.5));
        assert_eq!(span.first_unsupported(5.0, 5.0), Some(5.0));
        assert_eq!(span.first_unsupported(5.1, 5.0), None);
        // The lazy scan stops at the first one and agrees with the span's answer everywhere.
        for a in [0.0, 0.5, 1.0, 1.5, 3.9, 4.2, 5.0, 5.9] {
            for limit in [0.0, 0.5, 2.0, 5.0] {
                let planned = span.first_unsupported(a, limit);
                let lazy = p.first_unsupported(a, limit, size, &motion);
                // The span planned frames up to 6 s: a scan that runs past it has more to say.
                assert!(
                    a + limit > 6.0 || planned == lazy,
                    "from {a}, {limit} s: {planned:?} vs {lazy:?}"
                );
            }
        }
        // The compositor that draws fades and transitions draws all of it.
        let all = GpuCaps {
            fades: true,
            transitions: true,
            ..motion
        };
        assert!(p.span(0.0, 6.0, size, &all).runs().iter().all(|r| r.supported));
        assert_eq!(p.first_unsupported(0.0, 6.0, size, &all), None);
        // An unplannable frame is not drawn: a clip whose asset is not there.
        let broken = planner(&tl, &[], PlanMode::Motion, &opts(30.0));
        assert_eq!(broken.first_unsupported(0.0, 1.0, size, &all), Some(0.0));
    }

    #[test]
    fn a_stream_that_takes_over_starts_where_no_fade_or_transition_is_open() {
        let (tl, assets) = fading_cut();
        let p = planner(&tl, &assets, PlanMode::Motion, &opts(30.0));
        let span = p.span(0.0, 6.0, (1920, 1080), &GpuCaps::A0);
        let start = |a: f64| {
            let h = span.handover(a);
            assert_eq!(h.first_shown, a);
            h.stream_start
        };
        // Inside the fade-in it starts where the clip does. A dissolve is in the way from the last
        // second of the outgoing clip to the end of the ramp: the slice would shorten it, or drop
        // the outgoing clip altogether. On the edges, or in the clear, it starts where asked.
        assert_eq!((start(0.5), start(1.0), start(2.0), start(3.0)), (0.0, 1.0, 2.0, 3.0));
        assert_eq!((start(3.5), start(4.0), start(4.5)), (3.0, 3.0, 3.0));
        assert_eq!((start(5.0), start(5.5)), (5.0, 5.5));
        // Windows chain: a second track's fade-in that starts before the dissolve pulls it back again.
        let a = assets[0].clone();
        let mut over = make_clip(a.id, 0.0, 3.0, 2.5);
        over.fade_in = 1.0;
        let mut tl = tl;
        tl.tracks.push(video_track(vec![over]));
        let span = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).span(0.0, 6.0, (1920, 1080), &GpuCaps::A0);
        assert_eq!(span.handover(4.2).stream_start, 2.5);
        // A late-starting source's fade-in starts on its first picture, half a second in; the gap
        // before it is in the way as well, or the slice would drop the fade.
        let mut late = asset();
        late.streams[0].lead = 0.5;
        let mut faded = make_clip(late.id, 0.0, 3.0, 10.0);
        faded.fade_in = 0.4;
        let tl = single(vec![faded]);
        let assets = [late];
        let span = planner(&tl, &assets, PlanMode::Motion, &opts(30.0)).span(10.0, 13.0, (1920, 1080), &GpuCaps::A0);
        assert_eq!(
            (
                span.handover(10.3).stream_start,
                span.handover(10.8).stream_start,
                span.handover(11.0).stream_start
            ),
            (10.0, 10.0, 11.0)
        );
    }

    #[test]
    fn a_hand_over_carries_the_frame_of_the_whole_cut_for_a_slice_that_drops_the_clip_defining_it() {
        // No delivery frame is set, so the frame is the footage's: the first clip's. A stream
        // started past it plays a slice without that clip, and would be cut for the other's.
        let mut big = asset();
        big.streams[0] = video_stream(1920, 1080, 30.0);
        let mut small = asset();
        small.streams[0] = video_stream(1280, 720, 30.0);
        let tl = single(vec![make_clip(big.id, 0.0, 2.0, 0.0), make_clip(small.id, 0.0, 2.0, 2.0)]);
        let assets = [big, small];
        let full = planner(&tl, &assets, PlanMode::Motion, &opts(30.0));
        let handover = full.span(0.0, 4.0, (1920, 1080), &GpuCaps::A0).handover(2.5);
        assert_eq!(handover.frame, (1920, 1080));
        let frame_of = |tl: &Timeline, pin: Option<(u32, u32)>| {
            let opts = ExportOptions {
                resolution: pin,
                ..opts(30.0)
            };
            let p = Planner::new(tl, &assets, &opts, PlanRequest::motion(FIXED)).unwrap();
            (p.canvas().width, p.canvas().height)
        };
        let slice = tl.slice(handover.stream_start, 4.0);
        assert_eq!(frame_of(&slice, None), (1280, 720));
        assert_eq!(frame_of(&slice, Some(handover.frame)), (1920, 1080));
    }

    /// What a layer shows of its fades, travel and tail: the plan's per-frame state. A layer on
    /// the frame its window closes on is only a *candidate* (the pick decides, and an ulp of
    /// floating point in a shifted slice can add or drop it), so it is left out.
    fn fx_state(plan: &RenderPlan) -> Vec<(Vec<f64>, bool, (f64, f64))> {
        plan.layers
            .iter()
            .filter(|l| plan.time < l.timing.window.1 - 1e-6)
            .map(|l| {
                let fades = [FadeTint::Black, FadeTint::White, FadeTint::Alpha]
                    .map(|t| plan.strength(l, t))
                    .to_vec();
                (fades, l.fx.tail, l.fx.motion)
            })
            .collect()
    }

    /// The claim behind [`SpanPlan::handover`]: a slice started at `stream_start` is the cut from
    /// `first_shown` on, and one started inside a transition is not.
    #[test]
    fn a_slice_started_at_the_handover_is_the_cut_and_one_started_inside_a_dissolve_is_not() {
        let (tl, assets) = fading_cut();
        let fps = 30.0;
        let full = planner(&tl, &assets, PlanMode::Motion, &opts(fps));
        let span = full.span(0.0, 6.0, (1920, 1080), &GpuCaps::A0);
        let rate = full.canvas().fps;
        let mut compared = 0;
        for a in [0.5, 1.0, 3.5, 4.0, 4.5, 4.9, 5.2] {
            let stream_start = span.handover(a).stream_start;
            let sliced = planner(&tl.slice(stream_start, 6.0), &assets, PlanMode::Motion, &opts(fps));
            let offset = (stream_start * fps).round() as u64;
            for k in (a * fps).round() as u64..170 {
                let (whole, part) = (full.at_frame(k).unwrap(), sliced.at_frame(k - offset).unwrap());
                assert_eq!(
                    fx_state(&whole),
                    fx_state(&part),
                    "from {a} (stream {stream_start}), frame {k}"
                );
                compared += whole.layers.len();
            }
        }
        assert!(compared > 500);
        // Started inside the dissolve with no hand-over, the stream has no ramp and no tail.
        let naive = planner(&tl.slice(4.5, 6.0), &assets, PlanMode::Motion, &opts(fps));
        let (whole, part) = (full.at_frame(rate.frame_at(4.5)).unwrap(), naive.at_frame(0).unwrap());
        assert_eq!(whole.layers.len(), 2);
        assert_eq!(part.layers.len(), 1);
        assert_eq!(part.strength(&part.layers[0], FadeTint::Alpha), 1.0);
        assert!(whole.strength(&whole.layers[1], FadeTint::Alpha) < 1.0);
    }

    /// The same for the other families — a dip to black, a slide, a push, a dip to white — from
    /// every eighth of a second across a 15 s cut: the slice at the hand-over is the cut, and a
    /// slice started where the stream was asked for (inside a transition, or just before one,
    /// where the outgoing clip is cut short) is not, for some of them. (32 fps and eighths of a
    /// second: every time is exact in binary, so no ulp of a shifted clip start moves a frame.)
    #[test]
    fn a_slice_started_at_the_handover_keeps_dips_slides_and_pushes_too() {
        let a = asset();
        let clips: Vec<_> = [
            None,
            Some(TransitionKind::DipToBlack),
            Some(TransitionKind::SlideLeft),
            Some(TransitionKind::PushLeft),
            Some(TransitionKind::DipToWhite),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, kind)| {
            let mut c = make_clip(a.id, 10.0 * i as f64, 10.0 * i as f64 + 3.0, 3.0 * i as f64);
            c.transition_in = kind.map(|kind| Transition {
                kind,
                duration: if kind == TransitionKind::DipToWhite { 0.625 } else { 1.0 },
            });
            c
        })
        .collect();
        let tl = single(clips);
        let assets = [a];
        let fps = 32.0;
        let full = planner(&tl, &assets, PlanMode::Motion, &opts(fps));
        let span = full.span(0.0, 15.0, (1920, 1080), &GpuCaps::A0);
        let (mut compared, mut naive_wrong, mut moved) = (0, 0, 0);
        for i in 1..=112u64 {
            let at = i as f64 / 8.0;
            let first = i * 4;
            let stream_start = span.handover(at).stream_start;
            let from = |start: f64| {
                let sliced = planner(&tl.slice(start, 15.0), &assets, PlanMode::Motion, &opts(fps));
                let offset = (start * fps).round() as u64;
                move |k: u64| sliced.at_frame(k - offset).unwrap()
            };
            let (handed, naive) = (from(stream_start), from(at));
            for k in first..first + 64 {
                let whole = fx_state(&full.at_frame(k).unwrap());
                assert_eq!(whole, fx_state(&handed(k)), "from {at} (stream {stream_start}), frame {k}");
                naive_wrong += usize::from(whole != fx_state(&naive(k)));
                moved += usize::from(whole.iter().any(|l| l.2 != (0.0, 0.0)));
                compared += whole.len();
            }
        }
        assert!(
            compared > 4000 && moved > 100,
            "{compared} layers, {moved} frames with travel"
        );
        assert!(naive_wrong > 500, "a slice started in the way must differ ({naive_wrong})");
    }

    /// `KERF_BENCH=1 cargo test -p kerf-core --no-default-features --release -- --ignored --nocapture
    /// planner::tests::bench`: what planning a 500-clip cut costs. Print-only (a wall-clock limit
    /// on a shared machine measures the machine); `a_500_clip_cut_...` guards the shape instead.
    #[test]
    #[ignore = "benchmark: set KERF_BENCH=1"]
    #[allow(clippy::print_stderr)]
    fn bench_planning_a_500_clip_cut() {
        if std::env::var_os("KERF_BENCH").is_none() {
            eprintln!("skipped: set KERF_BENCH=1 to run the benchmark");
            return;
        }
        let (tl, assets) = five_hundred_clips();
        let time = |what: &str, n: usize, f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            let dt = t.elapsed();
            eprintln!("{what}: {dt:?} ({:?} each over {n})", dt / n.max(1) as u32);
        };
        let mut p = None;
        time("Planner::new, 500 clips on 5 tracks", 1, &mut || {
            p = Some(planner(&tl, &assets, PlanMode::Motion, &opts(30.0)));
        });
        let p = p.unwrap();
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            ..GpuCaps::A0
        };
        time("at_frame (5 layers on screen)", 3000, &mut || {
            for k in 0..3000u64 {
                std::hint::black_box(p.at_frame((k * 7) % 7000).unwrap());
            }
        });
        time("span, 10 s (300 frames)", 300, &mut || {
            std::hint::black_box(p.span(60.0, 70.0, (1920, 1080), &caps));
        });
        time("first_unsupported over 5 s, nothing unsupported", 150, &mut || {
            std::hint::black_box(p.first_unsupported(60.0, 5.0, (1920, 1080), &caps));
        });
    }

    /// 5 tracks of 100 clips of 2 to 3 s, every fifth dissolving in.
    fn five_hundred_clips() -> (Timeline, Vec<Asset>) {
        let a = asset();
        let mut rng = 0xC0FF_EE00_1234_5678u64;
        let tracks = (0..5)
            .map(|_| {
                let mut t = 0.0;
                video_track(
                    (0..100)
                        .map(|i| {
                            let len = 2.0 + (xorshift(&mut rng) % 100) as f64 / 100.0;
                            let mut c = make_clip(a.id, 10.0, 10.0 + len, t);
                            if i % 5 == 4 {
                                c.transition_in = Some(Transition {
                                    kind: TransitionKind::Crossfade,
                                    duration: 0.5,
                                });
                            }
                            t += len;
                            c
                        })
                        .collect(),
                )
            })
            .collect();
        (timeline_of(tracks), vec![a])
    }

    #[test]
    fn a_500_clip_cut_plans_and_spans_in_time_proportional_to_what_is_on_screen() {
        // Not a benchmark: a guard on the shape. Planning a frame walks the clips on screen, not
        // the 500; the limits are generous (a busy machine runs the suite in parallel) and sized
        // to catch an algorithm that scans every clip per frame *and* per plan.
        let (tl, assets) = five_hundred_clips();
        let p = planner(&tl, &assets, PlanMode::Motion, &opts(30.0));
        let started = std::time::Instant::now();
        let mut layers = 0;
        for k in 0..1500u64 {
            layers += p.at_frame(k * 5).unwrap().layers.len();
        }
        assert!(layers > 5000, "{layers}");
        let caps = GpuCaps {
            motion: true,
            fades: true,
            transitions: true,
            ..GpuCaps::A0
        };
        let span = p.span(100.0, 104.0, (1920, 1080), &caps);
        assert_eq!(span.runs().iter().map(|r| r.frames.end - r.frames.start).sum::<u64>(), 120);
        assert_eq!(p.first_unsupported(100.0, 4.0, (1920, 1080), &caps), None);
        assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
    }

    // ---- a still image on a Ken Burns move -------------------------------------------------------------

    fn photo(fmt: &str) -> Asset {
        let mut a = test_asset(vec![crate::engine::test_support::image_stream(1920, 1080)]);
        a.streams[0].pix_fmt = Some(fmt.into());
        a.path = "/x.png".into();
        a
    }

    fn drifting(a: &Asset, from: (f64, f64, f64), to: (f64, f64, f64)) -> Timeline {
        let mut c = make_clip(a.id, 0.0, 2.0, 0.0);
        c.keyframes = vec![
            Keyframe {
                time: 0.0,
                scale: from.0,
                pos_x: from.1,
                pos_y: from.2,
                ..keyed(0.0, 1.0, 0.0)
            },
            Keyframe {
                time: 2.0,
                scale: to.0,
                pos_x: to.1,
                pos_y: to.2,
                ..keyed(2.0, 1.0, 0.0)
            },
        ];
        let mut tl = single(vec![c]);
        tl.format = Delivery::new(1920, 1080, Fit::Cover).with_fps(Some(30.0)).ok();
        tl
    }

    #[test]
    fn a_move_inside_the_frame_takes_the_moving_still_route_and_one_off_the_picture_does_not() {
        let a = photo("rgb24");
        let inside = drifting(&a, (1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let off = drifting(&a, (1.0, -0.03, 0.0), (1.18, 0.03, -0.02));
        for mode in [PlanMode::Still, PlanMode::Motion] {
            let p = planner(&inside, std::slice::from_ref(&a), mode, &opts(30.0));
            let plan = p.at_frame(10).unwrap();
            let layer = &plan.layers[0];
            assert!(plan.takes_still_route(layer), "{mode:?}");
            assert!(layer.fit.is_none() && !plan.fits_by_ffmpeg(layer), "{mode:?}");
            let p = planner(&off, std::slice::from_ref(&a), mode, &opts(30.0));
            let plan = p.at_frame(10).unwrap();
            let layer = &plan.layers[0];
            assert!(!plan.takes_still_route(layer) && layer.still.is_none(), "{mode:?}");
            assert!(plan.fits_by_ffmpeg(layer), "{mode:?}");
            // An export frame's fit picture is made for the delivery's frame; a still plan's once it is worked out for a size.
            assert_eq!(layer.fit.is_some(), mode == PlanMode::Motion, "{mode:?}");
            let plan = plan.for_render((960, 540));
            let fit = plan.layers[0].fit.as_ref().expect("a fit picture");
            assert_eq!(fit.size, if mode == PlanMode::Still { (960, 540) } else { (1920, 1080) });
            assert!(fit.filters.contains("scale="), "{}", fit.filters);
        }
    }

    #[test]
    fn a_moving_still_on_the_route_is_not_on_the_alpha_plane_so_it_never_decides_the_cuts_matrix() {
        let mut footage = asset();
        footage.streams[0].color_space = Some("bt709".into());
        let mut still = photo("yuv420p");
        (still.streams[0].width, still.streams[0].height) = (Some(640), Some(360));
        let assets = [footage.clone(), still.clone()];
        let cut = |from: (f64, f64, f64), to: (f64, f64, f64)| {
            let moving = drifting(&still, from, to).tracks.remove(0);
            let mut tl = timeline_of(vec![video_track(vec![make_clip(footage.id, 0.0, 2.0, 0.0)]), moving]);
            tl.format = Delivery::new(1920, 1080, Fit::Cover).with_fps(Some(30.0)).ok();
            let request = PlanRequest::motion(CompositeColorPolicy::BottomLayerTag);
            let plan = Planner::new(&tl, &assets, &opts(30.0), request)
                .unwrap()
                .at_frame(10)
                .unwrap();
            let route = plan
                .layers
                .iter()
                .find(|l| l.is_image)
                .is_some_and(|l| plan.takes_still_route(l));
            (route, plan.canvas.mixed_matrices_cut, plan.canvas.cut_matrix)
        };
        // A move inside the frame is the export's own route (nothing on the alpha plane: the chain ends in the delivery's format), so the
        // 709 footage on the track below decides, as the first clip of the cut does when none is on the plane.
        assert_eq!(
            cut((1.2, 0.04, 0.03), (1.0, 0.0, 0.0)),
            (true, true, Some(YuvMatrix::Bt709)),
            "a moving still on the route"
        );
        // A move off the picture is placed by the general chain, which ends on the alpha plane: the still decides, in every frame.
        assert_eq!(
            cut((1.0, -0.03, 0.0), (1.18, 0.03, -0.02)),
            (false, true, Some(YuvMatrix::Bt601)),
            "a placed still"
        );
    }

    #[test]
    fn a_moving_still_is_drawn_only_for_the_kinds_measured_and_at_the_size_it_was_made_for() {
        let a = photo("rgb24");
        let tl = drifting(&a, (1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let caps = |kinds| GpuCaps {
            motion: true,
            fades: true,
            placement: true,
            keyed_zoom: true,
            still_motion: kinds,
            ..GpuCaps::A0
        };
        let named = |why: &[Unsupported]| why.iter().any(|u| matches!(u, Unsupported::StillMotion(..)));
        // An export frame, at the delivery's frame.
        let p = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0));
        let plan = p.at_frame(10).unwrap();
        assert!(!named(
            &plan.reasons(&caps(crate::plan_caps::StillKinds::RGB24), (1920, 1080))
        ));
        assert!(named(&plan.reasons(&caps(crate::plan_caps::StillKinds::NONE), (1920, 1080))));
        assert!(named(&plan.reasons(&caps(crate::plan_caps::StillKinds::RGB24), (960, 540))));
        // A still plan is judged at any size, and at the size it was worked out for once it has been.
        let p = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0));
        let plan = p.at_frame(10).unwrap();
        assert!(!named(&plan.reasons(&caps(crate::plan_caps::StillKinds::RGB24), (960, 540))));
        let worked = plan.for_render((960, 540));
        assert!(!named(
            &worked.reasons(&caps(crate::plan_caps::StillKinds::RGB24), (960, 540))
        ));
        assert!(named(
            &worked.reasons(&caps(crate::plan_caps::StillKinds::RGB24), (1920, 1080))
        ));
        // Kinds the compositor has no chain for, and a layer something follows the move on.
        let alpha = photo("rgba");
        let tl = drifting(&alpha, (1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let p = planner(&tl, std::slice::from_ref(&alpha), PlanMode::Motion, &opts(30.0));
        let plan = p.at_frame(10).unwrap();
        assert!(named(&plan.reasons(&caps(crate::plan_caps::StillKinds::ALL), (1920, 1080))));
        let mut graded = drifting(&a, (1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        graded.tracks[0].clips[0].color = Color {
            contrast: 1.2,
            ..Color::default()
        };
        let p = planner(&graded, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0));
        let plan = p.at_frame(10).unwrap();
        assert!(named(&plan.reasons(&caps(crate::plan_caps::StillKinds::ALL), (1920, 1080))));
    }

    #[test]
    fn a_still_plan_makes_the_scaled_copy_the_export_makes_whatever_moment_it_is_planned_for() {
        use crate::engine::test_support::moving_copy_in;
        let a = photo("rgb24");
        let assets = std::slice::from_ref(&a);
        // A zoom out: the picture is magnified most at the first moment, so a copy made for the last one alone is another size.
        let tl = drifting(&a, (1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let p = planner(&tl, assets, PlanMode::Still, &opts(30.0));
        let copy_at = |frame: u64, size: (u32, u32)| {
            let plan = p.at_frame(frame).unwrap().for_render(size);
            let still = plan.layers[0].still.as_ref().expect("a moving still on the route");
            still.once(&still.geometry(size).expect("worked out for the size"))
        };
        for size in [(1920, 1080), (960, 540), (640, 360)] {
            // The export of that resolution makes this copy once, for the whole clip.
            let mut at_size = tl.clone();
            at_size.format = Delivery::new(size.0, size.1, Fit::Cover).with_fps(Some(30.0)).ok();
            let export_opts = ExportOptions {
                resolution: Some(size),
                ..opts(30.0)
            };
            let export = crate::export_graph(&at_size, assets, &export_opts).unwrap().unwrap();
            let want = moving_copy_in(&export);
            for frame in [0, 1, 29, 58, 59] {
                assert_eq!(copy_at(frame, size), want, "frame {frame} at {size:?}");
            }
        }
        // ... and the FFmpeg still of the delivery's size, at both ends of the clip, draws from it.
        for t in [0.0, 1.0, 1.95] {
            let graph = crate::still_graph(&tl, assets, &opts(30.0), t).unwrap().unwrap();
            assert_eq!(moving_copy_in(&graph), copy_at(0, (1920, 1080)), "still at {t}");
        }
    }

    /// A compositor with every chain of every kind measured, and the passes a moving still is laid by.
    fn still_caps(kinds: crate::plan_caps::StillKinds) -> GpuCaps {
        GpuCaps {
            motion: true,
            fades: true,
            placement: true,
            keyed_zoom: true,
            still_motion: kinds,
            blend: crate::plan_caps::BlendKinds::ALL,
            blend_extras: crate::plan_caps::BlendExtras::ALL,
            ..GpuCaps::A0
        }
    }

    #[test]
    fn a_blended_moving_still_is_refused_on_the_route_as_it_is_placed() {
        let a = photo("rgb24");
        let caps = still_caps(crate::plan_caps::StillKinds::ALL);
        let blend = |from: (f64, f64, f64), to: (f64, f64, f64), mode: crate::model::BlendMode| {
            let mut tl = drifting(&a, from, to);
            tl.tracks[0].clips[0].blend_mode = mode;
            let p = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0));
            let plan = p.at_frame(10).unwrap();
            let route = plan.takes_still_route(&plan.layers[0]);
            let why: Vec<String> = plan
                .reasons(&caps, (1920, 1080))
                .into_iter()
                .filter(|u| u.kind() == "blend_mode")
                .map(|u| u.to_string())
                .collect();
            (route, why)
        };
        let inside = ((1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let off = ((1.0, -0.03, 0.0), (1.18, 0.03, -0.02));
        for (what, (from, to), route) in [("on the route", inside, true), ("placed", off, false)] {
            let (took, why) = blend(from, to, crate::model::BlendMode::Multiply);
            assert_eq!(took, route, "{what}");
            assert!(why.iter().any(|w| w.contains("a moving zoom or position")), "{what}: {why:?}");
            // ... and the same move without the mode is not a blend's reason.
            assert!(blend(from, to, crate::model::BlendMode::Normal).1.is_empty(), "{what}");
        }
    }

    #[test]
    fn a_keyed_colour_on_a_moving_still_is_refused_in_every_frame_of_an_export_even_where_it_passes_through_neutral() {
        let a = photo("rgb24");
        let caps = still_caps(crate::plan_caps::StillKinds::ALL);
        let keyed = |from: (f64, f64, f64), to: (f64, f64, f64)| {
            let mut tl = drifting(&a, from, to);
            // Brightness from -0.3 to 0.3 over the first second: the numbers are neutral at 0.5 s, frame 15, and the engine's `eq` is in
            // the chain of every frame of the clip all the same.
            tl.tracks[0].clips[0].set_property_keys(
                crate::model::Property::Brightness,
                vec![
                    crate::model::PropertyKey::new(0.0, -0.3),
                    crate::model::PropertyKey::new(1.0, 0.3),
                ],
            );
            tl
        };
        let moving = |plan: &RenderPlan| {
            plan.reasons(&caps, (1920, 1080))
                .iter()
                .any(|u| matches!(u, Unsupported::StillMotion(..)))
        };
        for (what, (from, to)) in [
            ("on the route", ((1.2, 0.04, 0.03), (1.0, 0.0, 0.0))),
            ("placed from the fit picture", ((1.0, -0.03, 0.0), (1.18, 0.03, -0.02))),
        ] {
            let tl = keyed(from, to);
            let p = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0));
            for frame in [0, 14, 15, 16, 30, 45] {
                let plan = p.at_frame(frame).unwrap();
                assert!(
                    moving(&plan),
                    "{what}: frame {frame} (colour {:?}) was not refused",
                    plan.layers[0].color
                );
            }
            assert!(
                p.at_frame(15).unwrap().layers[0].color.is_identity(),
                "{what}: the control frame is neutral"
            );
            // A still plan samples the colour and draws it as a static one: neutral there is no `eq` in the still's graph.
            let p = planner(&tl, std::slice::from_ref(&a), PlanMode::Still, &opts(30.0));
            let plan = p.at(0.5).unwrap().for_render((1920, 1080));
            assert!(plan.layers[0].color.is_identity());
            assert!(!moving(&plan), "{what}: a still at a neutral instant is the plain move");
            let plan = p.at(0.25).unwrap().for_render((1920, 1080));
            assert!(moving(&plan), "{what}: a still at a coloured instant has the `eq`");
        }
    }

    /// A held zoom out over a picture taller than the frame: the cover hangs over it, and its first scale is cut to the frame before the second.
    fn held_in_a_taller_picture(photo: &Asset) -> (Timeline, Asset) {
        let mut tall = photo.clone();
        tall.streams[0].height = Some(1280);
        let tl = drifting(&tall, (0.9, -0.03, 0.0), (0.9, 0.03, -0.02));
        (tl, tall)
    }

    #[test]
    fn a_moving_still_is_drawn_for_the_chain_its_text_is_and_for_no_other() {
        use crate::plan_caps::{FitShape, StillChain, StillKinds};
        let a = photo("rgb24");
        let chain_of = |tl: &Timeline, scaler: Option<&str>| {
            let mut o = opts(30.0);
            o.scaler = scaler.map(Into::into);
            let p = planner(tl, std::slice::from_ref(&a), PlanMode::Motion, &o);
            let plan = p.at_frame(10).unwrap();
            let chain = plan.still_chain(&plan.layers[0], (1920, 1080));
            (chain, plan)
        };
        let inside = drifting(&a, (1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let off = drifting(&a, (1.0, -0.03, 0.0), (1.18, 0.03, -0.02));
        assert_eq!(chain_of(&inside, None).0, Some(StillChain::inside(false)));
        assert_eq!(chain_of(&inside, Some("bicubic")).0, Some(StillChain::inside(true)));
        assert_eq!(chain_of(&off, None).0, Some(StillChain::edge(FitShape::Engine, false)));
        assert_eq!(
            chain_of(&off, Some("bicubic")).0,
            Some(StillChain::edge(FitShape::Engine, true))
        );
        let mut cropped = off.clone();
        cropped.tracks[0].clips[0].transform.crop_left = 0.1;
        assert_eq!(
            chain_of(&cropped, None).0,
            Some(StillChain::edge(FitShape::EngineCrop, false))
        );
        let held = drifting(&a, (0.9, -0.03, 0.0), (0.9, 0.03, -0.02));
        assert_eq!(chain_of(&held, None).0, Some(StillChain::edge(FitShape::Staged, false)));
        let mut contain = off.clone();
        contain.format = Delivery::new(1280, 1280, Fit::Contain).with_fps(Some(30.0)).ok();
        let (chain, plan) = chain_of(&contain, None);
        assert_eq!(chain, None, "a frame the plan was not worked out for has no chain");
        let plan = plan.for_render((1280, 1280));
        assert_eq!(
            plan.still_chain(&plan.layers[0], (1280, 1280)),
            Some(StillChain::edge(FitShape::Staged, false))
        );

        // Caps hold a chain by itself: the kind's base chains do not draw a crop's, a staged fit or a named scaler.
        let named = |plan: &RenderPlan, size, kinds| {
            plan.reasons(&still_caps(kinds), size)
                .iter()
                .any(|u| matches!(u, Unsupported::StillMotion(..)))
        };
        let rgb = StillKinds::RGB24;
        for (what, tl, scaler, chain) in [
            ("inside", &inside, None, StillChain::inside(false)),
            ("inside, bicubic named", &inside, Some("bicubic"), StillChain::inside(true)),
            ("engine fit", &off, None, StillChain::edge(FitShape::Engine, false)),
            (
                "engine fit, bicubic named",
                &off,
                Some("bicubic"),
                StillChain::edge(FitShape::Engine, true),
            ),
            (
                "engine fit behind a crop",
                &cropped,
                None,
                StillChain::edge(FitShape::EngineCrop, false),
            ),
            ("staged fit", &held, None, StillChain::edge(FitShape::Staged, false)),
        ] {
            let (_, plan) = chain_of(tl, scaler);
            let size = (1920, 1080);
            // (A kind with every chain but this one measured is refused; with this one, drawn.)
            let all_but = StillKinds::ALL.minus_chain(rgb, chain);
            assert!(named(&plan, size, all_but), "{what}: drawn with its own chain not measured");
            assert!(
                !named(&plan, size, StillKinds::ALL),
                "{what}: refused with every chain measured"
            );
            // (The kind's base chains are measured first, whatever a plan needs, and a chain is drawn only beside them.)
            let only = rgb.union(rgb.chain(chain));
            assert!(
                !named(&plan, size, only),
                "{what}: refused with just its own chain and the base: {:?}",
                plan.reasons(&still_caps(only), size)
            );
            assert!(
                named(&plan, size, rgb.chain(chain)),
                "{what}: drawn with no base chains measured"
            );
        }
        // A text with a `crop` of its own besides the guard (a Contain frame behind the clip's static crop, the Cover overhang cut after a
        // second scale) is no chain a toy cut takes: it can be measured by none, and is FFmpeg's whatever the caps hold.
        let mut boxed = contain;
        boxed.tracks[0].clips[0].transform.crop_left = 0.1;
        let (_, plan) = chain_of(&boxed, None);
        let plan = plan.for_render((1280, 1280));
        let chain = plan.still_chain(&plan.layers[0], (1280, 1280)).expect("a chain");
        assert_eq!(chain, StillChain::edge(FitShape::Cropped, false));
        assert!(!chain.measurable());
        let text = plan.fit_copy(&plan.layers[0], (1280, 1280)).unwrap().filters;
        assert!(text.matches("crop=").count() >= 2, "a crop besides the guard: {text}");
        assert_eq!(rgb.chain(chain), StillKinds::NONE);
        assert!(named(&plan, (1280, 1280), StillKinds::ALL), "a text no toy takes was drawn");
        let (tl, tall) = held_in_a_taller_picture(&a);
        let plan = planner(&tl, std::slice::from_ref(&tall), PlanMode::Motion, &opts(30.0))
            .at_frame(10)
            .unwrap();
        let chain = plan.still_chain(&plan.layers[0], (1920, 1080)).expect("a chain");
        assert_eq!(
            chain,
            StillChain::edge(FitShape::Cropped, false),
            "the overhang cut after the first scale"
        );
        assert!(named(&plan, (1920, 1080), StillKinds::ALL));

        // The scaler is named as the engine spells it: a name in its own list (`Bicubic` is none) writes the flags.
        for scaler in ["Bicubic", "BICUBIC"] {
            let (chain, _) = chain_of(&inside, Some(scaler));
            assert_eq!(chain, Some(StillChain::inside(false)), "{scaler}");
            let (chain, _) = chain_of(&off, Some(scaler));
            assert_eq!(chain, Some(StillChain::edge(FitShape::Engine, false)), "{scaler}");
        }
        // ... and a name besides `bicubic` is a chain nothing measured for a fit picture: the plan gives it none, and refuses the still,
        // whatever the caps hold.
        for scaler in ["lanczos", "bilinear", "neighbor", "spline"] {
            for tl in [&off, &held, &cropped] {
                let (chain, plan) = chain_of(tl, Some(scaler));
                assert_eq!(chain, None, "{scaler}");
                assert_eq!(
                    plan.still_route_scaler(&plan.layers[0]),
                    None,
                    "{scaler}: a fit picture is no route"
                );
                let mut caps = still_caps(crate::plan_caps::StillKinds::ALL);
                caps.scalers = crate::plan_caps::ScalerKinds::ALL;
                let why: Vec<_> = plan
                    .reasons(&caps, (1920, 1080))
                    .into_iter()
                    .filter(|u| matches!(u, Unsupported::StillMotion(..)))
                    .collect();
                assert!(!why.is_empty(), "{scaler}: a moving still with the scaler named was drawn");
                assert!(why.iter().all(|u| u.to_string().contains(scaler)), "{scaler}: {why:?}");
            }
            // The move inside the frame has no chain either, but a route of its own under the name: drawn where the caps hold it for the
            // kind and the name, and for no other pair.
            let name = crate::plan_caps::ScalerKinds::of_name(scaler).unwrap();
            let (chain, plan) = chain_of(&inside, Some(scaler));
            assert_eq!(chain, None, "{scaler}");
            assert_eq!(plan.still_route_scaler(&plan.layers[0]), Some(name), "{scaler}");
            let refusals = |kinds| {
                let mut caps = still_caps(kinds);
                caps.scalers = crate::plan_caps::ScalerKinds::ALL;
                plan.reasons(&caps, (1920, 1080))
                    .into_iter()
                    .filter(|u| matches!(u, Unsupported::StillMotion(..)))
                    .collect::<Vec<_>>()
            };
            assert!(
                refusals(StillKinds::ALL).is_empty(),
                "{scaler}: refused with its route measured"
            );
            let why = refusals(StillKinds::ALL.minus_named_route(rgb, name));
            assert!(!why.is_empty(), "{scaler}: drawn with its own route not measured");
            assert!(why.iter().all(|u| u.to_string().contains(scaler)), "{scaler}: {why:?}");
            // (The base chains do not draw it, nor does another name's route, nor the default's or bicubic's chain of the same kind.)
            assert!(!refusals(rgb).is_empty(), "{scaler}: drawn on the base chains");
            for other in ["lanczos", "bilinear", "neighbor", "spline"]
                .into_iter()
                .filter(|o| *o != scaler)
            {
                let other = crate::plan_caps::ScalerKinds::of_name(other).unwrap();
                assert!(
                    !refusals(rgb.union(rgb.named_route(other))).is_empty(),
                    "{scaler}: drawn on another name's route"
                );
            }
            assert!(!refusals(rgb.union(rgb.chain(StillChain::inside(true)))).is_empty());
            // ... and a kind of picture is measured on its own.
            assert!(!refusals(StillKinds::ALL.minus_named_route(rgb, name)).is_empty());
            assert!(!refusals(StillKinds::YUVJ420P.union(StillKinds::YUVJ420P.named_route(name))).is_empty());
            // The base chains of the kind and its route are drawn together.
            assert!(
                refusals(rgb.union(rgb.named_route(name))).is_empty(),
                "{scaler}: refused with its route and the base"
            );
            assert!(
                !refusals(rgb.named_route(name)).is_empty(),
                "{scaler}: drawn with no base chains measured"
            );
        }
        // No other delivery has a route under a name.
        for scaler in [None, Some("bicubic"), Some("Bicubic"), Some("area")] {
            let (_, plan) = chain_of(&inside, scaler);
            assert_eq!(plan.still_route_scaler(&plan.layers[0]), None, "{scaler:?}");
        }

        // The base chains alone: a plain slideshow is drawn, anything else is FFmpeg's.
        let (_, plan) = chain_of(&inside, None);
        assert!(!named(&plan, (1920, 1080), rgb));
        let (_, plan) = chain_of(&cropped, None);
        assert!(named(&plan, (1920, 1080), rgb));
        let (_, plan) = chain_of(&held, None);
        assert!(named(&plan, (1920, 1080), rgb));
        let (_, plan) = chain_of(&inside, Some("bicubic"));
        assert!(named(&plan, (1920, 1080), rgb));
    }

    #[test]
    fn what_the_draw_would_refuse_of_a_moving_stills_copy_and_move_is_refused_in_the_plan() {
        let a = photo("rgb24");
        let caps = still_caps(crate::plan_caps::StillKinds::ALL);
        let why_at = |tl: &Timeline, size: (u32, u32)| {
            let p = planner(tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0));
            let plan = p.at_frame(10).unwrap();
            plan.reasons(&caps, size)
                .into_iter()
                .filter_map(|u| match u {
                    Unsupported::StillMotion(_, why) => Some(why),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let in_frame = |w: u32, h: u32, from: (f64, f64, f64), to: (f64, f64, f64)| {
            let mut tl = drifting(&a, from, to);
            tl.format = Delivery::new(w, h, Fit::Cover).with_fps(Some(30.0)).ok();
            tl
        };
        let inside = ((1.2, 0.04, 0.03), (1.0, 0.0, 0.0));
        let off = ((1.0, -0.03, 0.0), (1.18, 0.03, -0.02));
        // The sizes of a frame the compositor takes are drawn.
        for (from, to) in [inside, off] {
            let tl = in_frame(1920, 1080, from, to);
            assert_eq!(why_at(&tl, (1920, 1080)), Vec::<String>::new());
        }
        // The route's tables are the per-axis ones while every rounding is the same along a column and the filter's per-pixel table (`cw * ch`
        // entries) when one is not, which the plan cannot tell in constant time: it bounds the frame by the 128 MiB storage buffer every
        // device has instead, as the draw's check of the table does. (A pan of a 16:10 picture in a wide frame, the copy a little over the
        // frame's width and the picture's height, inside the compositor's 8192: a 8000 x 4096 frame's per-pixel table is 125 MiB, an 8000 x 4224 one 129.)
        let mut tall = a.clone();
        tall.streams[0].height = Some(1200);
        let pan_at = |h: u32| {
            let mut tl = drifting(&tall, (1.0, 0.0, -0.03), (1.0, 0.0, 0.03));
            tl.format = Delivery::new(8000, h, Fit::Cover).with_fps(Some(30.0)).ok();
            let plan = planner(&tl, std::slice::from_ref(&tall), PlanMode::Motion, &opts(30.0))
                .at_frame(10)
                .unwrap();
            assert!(
                plan.takes_still_route(&plan.layers[0]),
                "a pan inside the picture takes the route"
            );
            plan.reasons(&caps, (8000, h))
                .into_iter()
                .filter_map(|u| match u {
                    Unsupported::StillMotion(_, why) => Some(why),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(pan_at(4096), Vec::<String>::new());
        let why = pan_at(4224);
        assert!(why.iter().any(|w| w.contains("per-pixel placement table")), "{why:?}");
        // A copy over the compositor's 8192 px a side is FFmpeg's, in the plan and not at the draw.
        for (from, to) in [inside, off] {
            let tl = in_frame(8200, 4600, from, to);
            let why = why_at(&tl, (8200, 4600));
            assert!(why.iter().any(|w| w.contains("copy") && w.contains("8192")), "{why:?}");
        }
    }

    #[test]
    fn the_fit_picture_ffmpeg_makes_is_the_engines_own_fit_for_a_cover_frame_and_the_geometry_stages_after_a_guard_otherwise() {
        let off = |w: u32, h: u32, fmt: &str, from: (f64, f64, f64), to: (f64, f64, f64), crop: bool| {
            let mut a = photo(fmt);
            a.streams[0].width = Some(w);
            a.streams[0].height = Some(h);
            let mut tl = drifting(&a, from, to);
            if crop {
                tl.tracks[0].clips[0].transform.crop_left = 0.1;
                tl.tracks[0].clips[0].transform.crop_top = 0.05;
            }
            let p = planner(&tl, std::slice::from_ref(&a), PlanMode::Motion, &opts(30.0));
            p.at_frame(3).unwrap().layers[0].fit.clone().expect("a fit picture")
        };
        let panning = ((1.0, -0.03, 0.0), (1.18, 0.03, -0.02));
        // A Cover frame is fitted by the graph's own `scale` and `crop`, whatever the picture: the text names no size of the picture's, so a file
        // that is not the size it was probed as (replaced, or turned) is fitted as the graph fits it.
        let own = "scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080";
        for (w, h, fmt) in [
            (1920, 1280, "yuvj420p"),
            (1280, 1920, "yuvj420p"),
            (1920, 1080, "rgb24"),
            (1501, 1003, "yuvj420p"),
        ] {
            let fit = off(w, h, fmt, panning.0, panning.1, false);
            assert_eq!(fit.filters, own, "{w}x{h}");
            assert_eq!((fit.size, fit.frame), ((1920, 1080), (1920, 1080)));
        }
        // ... a static crop first, as the engine writes it.
        let fit = off(1920, 1280, "yuvj420p", panning.0, panning.1, true);
        assert_eq!(fit.filters, format!("crop=w=iw*0.9:h=ih*0.95:x=iw*0.1:y=ih*0.05,{own}"));
        // Anything else is the geometry's stages written out at the probed sizes, behind a guard that fails on a picture of another size
        // (smaller or larger) and keeps an odd picture whole (`exact`): a held zoom out is a second stage.
        let fit = off(1920, 1280, "yuvj420p", (0.9, -0.03, 0.0), (0.9, 0.03, -0.02), false);
        assert!(
            fit.filters
                .starts_with("crop=w='if(eq(iw,1920)*eq(ih,1280),1920,0)':h=1280:x=0:y=0:exact=1,scale=1920:1280,"),
            "{}",
            fit.filters
        );
        // ... and a text with a `crop` of its own besides the guard (here the overhang the first scale leaves) is a shape no toy takes.
        assert_eq!(fit.shape, crate::plan_caps::FitShape::Cropped);
    }
}

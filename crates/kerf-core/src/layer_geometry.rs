//! The integer geometry of one layer, worked out the way FFmpeg's filters work
//! it out — shared by [`crate::render_plan::RenderPlan`] (which refuses what the
//! sizes make unrenderable) and the GPU compositor (which draws it).
//!
//! The still graph hands a clip to `crop → scale → (pad | scale) → rotate →
//! overlay`, and each of those rounds differently: `crop` rounds with `lrint` and
//! then rounds down to a whole chroma sample **of the picture's own format** (even
//! for 4:2:0, even columns only for 4:2:2, nothing for 4:4:4, gray or RGB; see
//! [`Subsampling`]). Every filter after it sees the picture in whatever format the
//! chain still has, and the chain converts to 4:2:0 — the one format the overlay at
//! the end accepts — in its **last** `scale`: so with only one `scale` (the
//! identity transform, or a transform that does not resize) the Cover crop and `pad`
//! after it are on the 4:2:0 grid whatever the source was, and with the transform's
//! own `scale` after them the Cover crop is still on the native one. `scale`'s
//! aspect-preserving mode uses `av_rescale` (round half away), the second `scale`
//! truncates, `overlay` truncates and rounds down to even, `rotate` rounds its box
//! half-up. None of it is hard, but a layer that lands one pixel off from//! compositor does not place things "where they should be" — it places them
//! where FFmpeg does, and that arithmetic lives here, pure and testable.
//!
//! The output is a recipe for the GPU: up to two resample stages (the fit scale,
//! the transform's own scale), an optional rotation, and where the result lands
//! on the canvas.
//!
//! A stretch (`Transform::scale_x` / `scale_y`, the picture's width and height scaled apart in its own
//! axes, ahead of the rotation) is placed as `engine::cli::stretch` draws it: one that holds still is
//! part of the zoom's `scale` (or a stage of its own after a fit that takes the zoom,
//! [`Placement::order`]), one that moves is drawn on a frame of its own ([`Placement::stretch`],
//! [`StretchDrawn`]). A layer with no stretch is placed as it always was.

use crate::model::{Fit, FitOrder, Property, Subsampling, Transform};

/// A pixel rectangle in some picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn whole(w: u32, h: u32) -> Self {
        Self { x: 0, y: 0, w, h }
    }
}

/// One `swscale` resample of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScaleStage {
    /// The window of the input picture read (a `crop` is folded in here: the
    /// scaler clamps at the crop's edges, not at the picture's).
    pub src: Rect,
    /// The full size the window is scaled to — what the kernel's ratio comes from.
    pub scaled: (u32, u32),
    /// The part of the scaled picture that is kept: all of it, or the centre
    /// window a `Fit::Cover` crop keeps. The stage's output is this size.
    pub keep: Rect,
}

impl ScaleStage {
    /// Whether this resample, when FFmpeg 9 also takes the picture from one YCbCr matrix to another in it (a `scale` with different
    /// matrices in and out), is the **cascade** the compositor reproduces: swscale then converts `yuv420p -> bgr24` at the smaller of
    /// the two sizes in one scaler and `bgr24 -> yuv420p` back, which for a picture that shrinks is the destination's size
    /// (`kerf_gpu::convert::scaled_to_rgb24`). A picture that does not shrink has the scaler in the second half instead
    /// (not reproduced), and so has a window or a result with an odd side (an RGB destination with odd width is a scaler of its
    /// own), a Cover crop of the result (the model draws the whole scaled picture) and luma rows that are not scaled (a single-tap
    /// luma table: swscale hands that to other output functions).
    pub fn cascade_refusal(&self) -> Option<&'static str> {
        let (sw, sh) = (self.src.w, self.src.h);
        let (dw, dh) = self.scaled;
        if ![sw, sh, dw, dh, self.src.x, self.src.y].iter().all(|v| v.is_multiple_of(2)) {
            Some("a layer whose last scale resizes it and converts the matrix at once, on a picture or a window of odd size")
        } else if self.keep != Rect::whole(dw, dh) {
            Some("a layer whose last scale resizes it and converts the matrix at once, with the result cropped (a Cover fit)")
        } else if u64::from(sw) * u64::from(sh) <= u64::from(dw) * u64::from(dh) {
            Some("a layer whose last scale resizes it and converts the matrix at once, on a picture that does not shrink (the cascade scales its second half then)")
        } else if sh <= 4 || dh <= 4 || sh == dh {
            Some("a layer whose last scale resizes it and converts the matrix at once, with the luma rows not scaled (swscale's other output functions)")
        } else {
            None
        }
    }

    /// Whether this resample is the one swscale makes of an 8-bit planar 4:4:4 picture straight into 4:2:0 -- the fit `scale` of a chain
    /// that ends in `format=yuv420p` -- which a compositor with [`crate::GpuCaps::resize_444`] draws from the full-resolution chroma:
    /// the luma `w x h -> W x H` and each chroma plane `w x h -> W/2 x H/2`, from the same window of the picture. The result is the
    /// model of `kerf_gpu::scaler::scale_plane` for sizes where every side is a whole 4:2:0 block: an odd window, result or Cover
    /// crop is another route through swscale (the chroma size is `ceil(W/2)`, the last row and column are paired by the converter) that
    /// was not measured.
    pub fn chroma_444_refusal(&self) -> Option<&'static str> {
        let even = |v: u32| v.is_multiple_of(2);
        let kept = self.keep;
        if ![self.src.x, self.src.y, self.src.w, self.src.h, self.scaled.0, self.scaled.1]
            .into_iter()
            .all(even)
        {
            Some("a 4:4:4 picture, window or result of odd size")
        } else if ![kept.x, kept.y, kept.w, kept.h].into_iter().all(even) {
            Some("a 4:4:4 picture whose Cover crop starts or ends between two 4:2:0 chroma samples")
        } else {
            None
        }
    }
}

/// A `rotate` filter's output box and angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotation {
    /// Clockwise radians.
    pub angle: f64,
    /// The rotated layer's size (`rotw` / `roth`, rounded half-up).
    pub out: (u32, u32),
}

/// Everything the compositor needs to draw one layer where FFmpeg would.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerGeometry {
    /// Resample stages, in order (one or two).
    pub stages: Vec<ScaleStage>,
    /// The picture after the stages.
    pub picture: (u32, u32),
    pub rotation: Option<Rotation>,
    /// The layer as it is overlaid: the rotated box, else the picture — except
    /// for a letterboxed identity layer, which is the whole canvas (see
    /// [`LayerGeometry::matte`]).
    pub layer: (u32, u32),
    /// Where the picture sits inside the layer (nonzero only with a matte).
    pub picture_at: (u32, u32),
    /// The part of the picture that shows. Smaller than the picture by an odd
    /// last row / column when a matte is added: `pad` drops those.
    pub picture_shows: (u32, u32),
    /// `pad` hands `overlay` a **full-canvas frame**: the letterboxed picture on
    /// opaque black bars, and the `eq` table has already run over the bars too.
    /// So an identity layer that does not fill the frame covers whatever is on
    /// the tracks below with that matte — drawing only the picture lets them show
    /// through the bars.
    pub matte: bool,
    /// Where the layer's top-left lands on the canvas (may be off-canvas).
    pub origin: (i32, i32),
    /// The layer's alpha, 0..1, as FFmpeg's alpha plane ends up holding it (see
    /// [`ffmpeg_alpha`]).
    pub opacity: f32,
    /// The clip is translucent (`opacity < 1`): FFmpeg takes such a layer through
    /// RGB (`colorchannelmixer` has no YUV mode), which the compositor reproduces.
    /// Decided on the raw opacity, like the graph builder does: 0.999 still goes
    /// through RGB even though its alpha plane rounds to opaque.
    pub translucent: bool,
    /// A stretch that moves, drawn on a frame of its own ([`Placement::stretch`]): `None` for every other layer.
    /// The [`LayerGeometry::picture`] is then what the chain hands the frame (the mask's picture), and the frame,
    /// not the picture, is what is turned and overlaid.
    pub stretch: Option<StretchDrawn>,
}

/// A stretch that moves as the chain draws one moment of it (`engine::cli::stretch_box`): the picture padded with
/// transparency to a frame of a fixed size, then stretched about the frame's centre by one bilinear `perspective`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchDrawn {
    /// The frame, on the 4:2:0 grid (`pad` rounds its size down to even): the picture and 2 px past it at the least,
    /// grown with its greatest magnification only as far as the canvas can show.
    pub frame: (u32, u32),
    /// What each axis is magnified by at this moment: the zoom times the stretch (the whole zoom is drawn here).
    pub factor: (f64, f64),
    /// The picture as drawn, in canvas pixels, centred on the frame: its whole 4:2:0 blocks times the factor. Sub-pixel:
    /// the `perspective` resamples it. `pad` fills its right margin from the even-rounded width, so an odd last column
    /// always goes; an odd last **row** goes where it fills the frame in place (an `eq`, a mask, an opacity before it) and
    /// stays where it copies the picture (a plain chain, a chroma key; a grayscale differs between export and still):
    /// the chain's buffers decide, as for a letterbox (`RenderPlan::odd_pad`), and this has it gone. Measured on 4.4.2
    /// and 9.0.2 (`stretch_rendered`); a caller that must be exact refuses an odd-height picture.
    pub size: (f64, f64),
}

/// Where a layer's picture is drawn on the canvas, in pixels (the edges of the pixels it covers, not their centres):
/// what a box drawn over it, a click on it and its mask's fractions are measured against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureBox {
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    /// Clockwise radians.
    pub angle: f64,
}

impl LayerGeometry {
    /// The picture as it is drawn: the letterboxed picture of an identity layer (its matte is the canvas), else the
    /// picture centred in the overlaid (turned) layer, a moving stretch's at the size it is drawn this moment.
    pub fn picture_box(&self) -> PictureBox {
        if self.matte {
            return PictureBox {
                cx: f64::from(self.picture_at.0) + f64::from(self.picture_shows.0) / 2.0,
                cy: f64::from(self.picture_at.1) + f64::from(self.picture_shows.1) / 2.0,
                w: f64::from(self.picture_shows.0),
                h: f64::from(self.picture_shows.1),
                angle: 0.0,
            };
        }
        let (w, h) = self
            .stretch
            .map_or((f64::from(self.picture.0), f64::from(self.picture.1)), |s| s.size);
        PictureBox {
            cx: f64::from(self.origin.0) + f64::from(self.layer.0) / 2.0,
            cy: f64::from(self.origin.1) + f64::from(self.layer.1) / 2.0,
            w,
            h,
            angle: self.rotation.map_or(0.0, |r| r.angle),
        }
    }

    /// The box a mask's fractions are of, on the canvas: the picture the mask's `geq` is handed, where it is drawn. A
    /// letterboxed identity layer is padded to the canvas before the mask (the layer); a held stretch is the picture's
    /// own (it comes before the mask); a moving one is laid over the masked picture, so the mask's frame is that whole
    /// picture times the factor, an odd last column or row the frame's `pad` covers included (one pixel of the picture,
    /// times the factor, past the right or bottom edge of [`StretchDrawn::size`], the left and top edges the same): exact
    /// whichever way `pad` treats that row, since the mask is cut before it.
    pub fn mask_box(&self) -> PictureBox {
        if self.matte {
            return PictureBox {
                cx: f64::from(self.origin.0) + f64::from(self.layer.0) / 2.0,
                cy: f64::from(self.origin.1) + f64::from(self.layer.1) / 2.0,
                w: f64::from(self.layer.0),
                h: f64::from(self.layer.1),
                angle: 0.0,
            };
        }
        let b = self.picture_box();
        let Some(s) = self.stretch else {
            return b;
        };
        // The covered last column / row sits on the right / bottom of the picture: the mask's frame reaches past the
        // drawn picture there by half a pixel of the picture, times the factor, on each odd axis.
        let (dx, dy) = (
            f64::from(self.picture.0 % 2) * s.factor.0 / 2.0,
            f64::from(self.picture.1 % 2) * s.factor.1 / 2.0,
        );
        let (sin, cos) = b.angle.sin_cos();
        PictureBox {
            cx: b.cx + dx * cos - dy * sin,
            cy: b.cy + dx * sin + dy * cos,
            w: f64::from(self.picture.0) * s.factor.0,
            h: f64::from(self.picture.1) * s.factor.1,
            angle: b.angle,
        }
    }
}

/// The shortest side of a picture of odd size that a compositor draws below full opacity. The vertical chroma filter of the round trip
/// degenerates for a handful of rows (a 4:7 enlargement is two taps, which swscale's output functions take another way: 7 rows read
/// 138 luma samples off on 6.1.1), and the model has been held to FFmpeg's from 16.
pub const TRANSLUCENT_ODD_MIN_SIDE: u32 = 16;

impl LayerGeometry {
    /// The size of the picture the RGB round trip works on, when a side of it is odd and the layer is below full opacity: what a
    /// compositor that reproduces the round trip of odd sizes (`GpuCaps::translucent_odd`) is asked about, and the plan refuses
    /// without it. (A constant opacity only: a keyed one is a `geq` alpha with no round trip.)
    pub fn translucent_odd(&self) -> Option<(u32, u32)> {
        (self.translucent && (self.picture.0 % 2 == 1 || self.picture.1 % 2 == 1)).then_some(self.picture)
    }
}

/// A layer FFmpeg would fail to build (zero-sized crop, absurd transform): the
/// compositor refuses it so the frame goes through FFmpeg and fails the same way.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct GeometryError(pub String);

/// How the **export** graph places a layer beyond what its sampled transform says.
///
/// The still graph sees a clip through the transform sampled at one instant, and
/// [`Placement::STILL`] (the default) is exactly that — every A0 call. The export
/// graph is built per clip from its static transform, so a few decisions are the
/// *clip's*, not the frame's:
///
/// * a **keyframed** clip is never identity, whatever its sampled pose: it is not
///   padded to the full frame but centred by the overlay, its zoom is a
///   `scale eval=frame` that runs on every frame (so there is always a second
///   resample, which is also what puts the Cover crop on the picture's native chroma
///   grid), and when its keys rotate the `rotate` box is `hypot(iw,ih)` square rather
///   than the tight `rotw`/`roth` one;
/// * its opacity is a `geq` alpha, not the RGB round trip — other arithmetic, which
///   [`LayerGeometry::translucent`] says nothing about;
/// * a slide or push adds `offset` (frame widths and heights) to the overlay's
///   position in every branch, the identity one included: the padded full frame
///   itself travels.
///
/// The still draws a keyframed clip from its sampled numbers but pads it no more than the
/// export does ([`Keyed::SAMPLED`]): a pose that samples to the identity is centred bare.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Placement {
    /// `Some` for a clip with any keyed transform number: which of them are ([`Keyed`]; none of them
    /// in a still, [`Keyed::SAMPLED`]).
    pub keyframed: Option<Keyed>,
    /// The transition's travel, in frame fractions.
    pub offset: (f64, f64),
    /// `Some` for a clip whose zoom or position moves ([`Clip::placement_animated`]): the chain ends
    /// in the placement, a sub-pixel `perspective` on a canvas-sized frame ([`Placed`]).
    pub placed: Option<Placed>,
    /// The order the clip's chain fits and zooms its picture in ([`Clip::fit_order`](crate::model::Clip::fit_order)):
    /// `Fitted` is fit then zoom, and what every caller passes but the Preview (a stretched clip's own order) and the
    /// plan (`Uncropped` for the one layer [`RenderPlan::stretch_uncovers`](crate::render_plan::RenderPlan::stretch_uncovers)
    /// names, a stretched Cover clip with nothing else on it, which it draws as the graph does; every other `Folded` or
    /// `Uncropped` layer it refuses, `FoldedFit`); `Folded` and `Uncropped` take the zoom in the fit's own `scale`
    /// (`fit_scale`), Cover not cut to the frame, a held stretch a stage of its own after it. (The export and the scrubbed still both cut an `Uncropped` picture to what its frames can show,
    /// `bound_crop`, the still on its own canvas; this does not model that window: it moves nothing for an upright
    /// picture and, for a turned one, the box by up to 1.5 px, the same in the export and the still, `stretch_rendered`'s
    /// `plain-uncropped-turned`.)
    pub order: FitOrder,
    /// `Some` for a clip whose stretch moves ([`Clip::stretch_moves`](crate::model::Clip::stretch_moves)): what bounds
    /// the frame it is drawn on. The sampled transform's stretch and zoom are then drawn there, after the mask and
    /// before the turn, and no `scale` zooms the picture ([`StretchDrawn`]). `None`: the sampled stretch holds still.
    pub stretch: Option<StretchFrame>,
}

/// What bounds the frame a stretch that moves is drawn on (`engine::cli::StretchBound`), per axis: the factors of
/// the greatest magnification the frame's `pad` multiplies the picture's side by, and the window a canvas can show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchFrame {
    pub most: (Magnification, Magnification),
    pub cap: (u64, u64),
}

/// One axis's greatest magnification as the frame's `pad` writes it, `iw*a*b*...`: the factors in the graph's order,
/// ones left out. FFmpeg evaluates the text left to right, so they are kept apart rather than multiplied first (the two
/// round differently).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Magnification {
    factors: [f64; Magnification::MAX],
    len: usize,
}

impl Magnification {
    /// The most a frame is written with: the zoom, a breath per behaviour, the stretch's reach.
    pub const MAX: usize = 2 + crate::model::MAX_BEHAVIORS;
    /// Never magnified past the picture's own size.
    pub const NONE: Self = Self {
        factors: [1.0; Self::MAX],
        len: 0,
    };

    /// The factors, in order, ones left out. (Past [`Magnification::MAX`] — a hand-edited file with more behaviours than a
    /// clip may carry — the rest are folded into the last.)
    pub fn of(factors: &[f64]) -> Self {
        let mut m = Self::NONE;
        for f in factors.iter().copied().filter(|f| *f != 1.0) {
            if m.len == Self::MAX {
                m.factors[Self::MAX - 1] *= f;
            } else {
                m.factors[m.len] = f;
                m.len += 1;
            }
        }
        m
    }

    pub fn factors(&self) -> &[f64] {
        &self.factors[..self.len]
    }

    /// Whether the axis is ever magnified past the picture: the factors' product, as the graph decides it.
    pub fn grows(&self) -> bool {
        self.factors().iter().product::<f64>() > 1.0 + 1e-9
    }

    /// `side*a*b*...` as FFmpeg evaluates it.
    fn on(&self, side: f64) -> f64 {
        self.factors().iter().fold(side, |v, f| v * f)
    }

    /// The frame's side for a picture side `d`: `d+4*ceil(max(0,min(d*M,cap)-d)/4)+4`, `d+4` on an axis that never
    /// grows (`stretch_box`'s `pad`), before `pad` rounds it to the 4:2:0 grid.
    fn frame_side(&self, d: u32, cap: u64) -> u64 {
        let d = f64::from(d);
        let side = if self.grows() {
            let m = (self.on(d).min(cap as f64) - d).max(0.0);
            d + 4.0 * (m / 4.0).ceil() + 4.0
        } else {
            d + 4.0
        };
        side.clamp(0.0, f64::from(u32::MAX)) as u64
    }
}

/// A clip the graph ends in the placement: the picture it hands on is the one the chain made **before**
/// the placement, and the placement (not an `overlay` offset, not a `scale`) puts it on the canvas at the
/// zoom and position of the frame. So the geometry of such a layer stops at the picture: [`LayerGeometry::origin`]
/// is `(0, 0)` and [`LayerGeometry::layer`] the picture, which the compositor lays on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// The zoom moves ([`Clip::zoom_animated`]): the placement scales the picture, there is no `scale`
    /// stage for it. A zoom that holds still (a position that moves) keeps its `scale`, ahead of the placement.
    pub zoom: bool,
}

/// Which numbers of a keyframed clip's transform are keyed. A clip animated through the
/// legacy bundle has all of them ([`Keyed::all`]); a clip with per-property channels can
/// key one (an opacity ramp on a still-framed shot), and the numbers it does not key are
/// built from its static transform as an unkeyed clip's are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyed {
    /// The zoom is keyed: a `scale eval=frame` that is always there, even when it lands on 1.
    pub scale: bool,
    /// The rotation is keyed, and `rotates` says whether any key turns the picture (else
    /// there is no `rotate` at all). Unkeyed, the rotation is the static one.
    pub rotation: bool,
    pub rotates: bool,
    /// The opacity is keyed: a `geq` alpha, not the RGB round trip a static one takes.
    pub opacity: bool,
}

impl Keyed {
    /// Every number keyed, `rotates` of them turning the picture: the legacy bundle.
    pub const fn all(rotates: bool) -> Self {
        Self {
            scale: true,
            rotation: true,
            rotates,
            opacity: true,
        }
    }

    /// A keyframed clip in a still: every number sampled at the still's moment and drawn as a static one (one
    /// `scale`, the tight `rotw` box), and, as in the export, never padded to the frame, whatever the moment samples
    /// to. (The plan keeps a keyed opacity keyed, `opacity: true`: the still draws it with the export's `geq` alpha.)
    pub const SAMPLED: Self = Self {
        scale: false,
        rotation: false,
        rotates: false,
        opacity: false,
    };
}

impl Placement {
    /// A0's placement: the sampled transform decides, nothing travels.
    pub const STILL: Self = Self {
        keyframed: None,
        offset: (0.0, 0.0),
        placed: None,
        order: FitOrder::Fitted,
        stretch: None,
    };
}

/// `stretch_scale`'s `tiny` (`engine::cli::stretch_tiny`): whether a stretch of `stretch` on a zoom of `zoom` can bring a side under
/// [`TINY_SCALE`], where the graph keeps a pixel (`max(1,...)`).
fn stretch_tiny(zoom: f64, stretch: (f64, f64)) -> bool {
    zoom * stretch.0.min(stretch.1) < TINY_SCALE
}

/// A side of the box `fit_scale` fits a picture in when the fit takes the zoom (`W*z`, truncated; under
/// [`TINY_SCALE`] at least a pixel), and `whole` (the input's) where it evaluates to nothing.
fn fold_side(n: u32, zoom: f64, whole: u32) -> i64 {
    let zoomed = (zoom - 1.0).abs() > 1e-9;
    let v = if zoomed { f64::from(n) * zoom } else { f64::from(n) };
    let v = if zoomed && zoom < TINY_SCALE { v.max(1.0) } else { v };
    match v.clamp(0.0, 1e12) as i64 {
        0 => i64::from(whole),
        v => v,
    }
}

/// One side of a `scale` to `side*factor` (truncated, as `scale` reads a size): a pixel at least where the graph says
/// `max(1,...)` (`tiny`), else the input's side where it evaluates to nothing.
fn scaled_side(v: f64, whole: u32, tiny: bool) -> u32 {
    match (v.clamp(0.0, 1e12) as i64, tiny) {
        (0, true) => 1,
        (0, false) => whole,
        (v, _) => v.min(i64::from(u16::MAX) * 4) as u32,
    }
}

/// A scale below this is one a picture can be truncated to nothing by: `scale` reads a width or
/// height that evaluates to 0 as "unset" and keeps the *input's* size, so the graph writes
/// `max(1, ...)` for it (`engine::cli::zoom_scale`) and the picture keeps a pixel.
pub(crate) const TINY_SCALE: f64 = 0.01;

pub(crate) fn lrint(d: f64) -> i64 {
    d.round_ties_even() as i64
}

/// The alpha plane FFmpeg's still hands `overlay` for a clip of opacity `op`
/// (below 1): `colorchannelmixer` writes `lrint(255 * op)`, and the conversion
/// back to `yuva420p` that follows it scales alpha by 256/255, rounded and
/// clipped at 255 — so 50% is 129, not 128. Verified for every alpha value
/// 0..=255 on FFmpeg 6.1 and 9.0.
pub fn ffmpeg_alpha(op: f64) -> u8 {
    ffmpeg_alpha_ramped(op, crate::clip_timing::FADE_FULL)
}

/// [`ffmpeg_alpha`] with a dissolve's ramp running on the alpha `colorchannelmixer` wrote (`ramp` out of
/// [`FADE_FULL`](crate::clip_timing::FADE_FULL), which is not running): the ramp multiplies the mixed alpha ahead of the conversion's
/// 256/255 scale, rounded at bit 15. The one rule the compositor and the plan's geometry share.
pub fn ffmpeg_alpha_ramped(op: f64, ramp: u32) -> u8 {
    ffmpeg_alpha_ramps(op, &[ramp])
}

/// [`ffmpeg_alpha_ramped`] for several `fade alpha=1` steps, in the order the chain runs them (a blended clip's fades are all alpha
/// fades, each a step of its own with its own rounding): every step runs on the alpha `colorchannelmixer` wrote, ahead of the
/// conversion's 256/255 scale, and a step that is not running is [`FADE_FULL`](crate::clip_timing::FADE_FULL).
pub fn ffmpeg_alpha_ramps(op: f64, ramps: &[u32]) -> u8 {
    ffmpeg_alpha_of(255, op, ramps)
}

/// [`ffmpeg_alpha_ramps`] for a layer whose alpha plane is not the opaque one `format=yuva420p` gives a picture: a sample of level `level` (a
/// mask's, written by the `geq` ahead of the opacity) goes through the same chain as the opaque one. `colorchannelmixer` writes
/// `lrint(level * op)` (its table for the alpha channel, `av_clip_uint8(lut[A][A][a])` with the other three terms 0), each `fade alpha=1`
/// step runs on that, and the conversion back to `yuva420p` scales it by 256/255. A level of 255 is [`ffmpeg_alpha_ramps`]'s.
pub fn ffmpeg_alpha_of(level: u8, op: f64, ramps: &[u32]) -> u8 {
    let mut alpha = lrint(f64::from(level) * op.clamp(0.0, 1.0)).clamp(0, 255) as u32;
    for ramp in ramps.iter().filter(|r| **r < crate::clip_timing::FADE_FULL) {
        alpha = (alpha * ramp + 32768) >> 16;
    }
    ((alpha * 256 + 127) / 255).min(255) as u8
}

/// `av_rescale` for positive operands (`AV_ROUND_NEAR_INF`).
pub(crate) fn av_rescale(a: i64, b: i64, c: i64) -> i64 {
    (a * b + c / 2) / c
}

/// Round down to a multiple of two — what 4:2:0 chroma makes `pad` and `overlay`
/// do to a position: `pad` only runs when there is one `scale`, which has converted
/// the picture to 4:2:0 whatever format it started in, and `overlay` works on the
/// 4:2:0 canvas.
pub(crate) fn even(v: i64) -> i64 {
    v & !1
}

/// `overlay`'s `normalize_xy`: truncate toward zero, then round down to even.
fn overlay_coord(d: f64) -> i32 {
    // Far past any canvas the position is "off it" either way; clamping first
    // keeps the `i32` below from wrapping a huge offset back on-screen.
    ((d.clamp(-1e9, 1e9) as i64) & !1) as i32
}

fn crop_window(iw: u32, ih: u32, tf: &Transform, sub: Subsampling) -> Result<Rect, GeometryError> {
    if !tf.has_crop() {
        return Ok(Rect::whole(iw, ih));
    }
    let (iwf, ihf) = (f64::from(iw), f64::from(ih));
    let cw = (1.0 - tf.crop_left - tf.crop_right).max(0.0);
    let ch = (1.0 - tf.crop_top - tf.crop_bottom).max(0.0);
    let (w, h) = (sub.round_w(lrint(iwf * cw)), sub.round_h(lrint(ihf * ch)));
    if w <= 0 || h <= 0 || w > i64::from(iw) || h > i64::from(ih) {
        return Err(GeometryError(format!("the crop leaves {w}x{h} of {iw}x{ih}")));
    }
    let mut x = lrint(iwf * tf.crop_left).max(0);
    let mut y = lrint(ihf * tf.crop_top).max(0);
    if x + w > i64::from(iw) {
        x = i64::from(iw) - w;
    }
    if y + h > i64::from(ih) {
        y = i64::from(ih) - h;
    }
    Ok(Rect {
        x: sub.round_w(x) as u32,
        y: sub.round_h(y) as u32,
        w: w as u32,
        h: h as u32,
    })
}

/// `rotw` / `roth`: the bounding box of a `iw x ih` picture turned by `angle`.
/// FFmpeg takes the sine and cosine as `float`, then does the rest in `double`.
fn rotated_box(iw: u32, ih: u32, angle: f64) -> (u32, u32) {
    let (s, c) = (f64::from(angle.sin() as f32), f64::from(angle.cos() as f32));
    let (iwf, ihf) = (f64::from(iw), f64::from(ih));
    let w = (ihf * s).abs() + (iwf * c).abs();
    let h = (iwf * s).abs() + (ihf * c).abs();
    // `outw = res + 0.5` into an int.
    (((w + 0.5) as u32).max(1), ((h + 0.5) as u32).max(1))
}

/// Whether the cover of the `frame` — the picture `src` (cropped by `tf`'s crop) scaled to fill it —
/// hangs over the frame by more than rounding: the picture has more to show than the frame holds,
/// which a zoom out or a move can reveal. A picture of the frame's own shape does not (its cover is the
/// frame, give or take a pixel), and neither does one whose size is not known (`None`) or whose crop
/// leaves nothing: those answer `true`, which is the cautious answer ([`crate::model::Clip::fit_order`]).
pub fn cover_overflows(src: Option<(u32, u32)>, frame: (u32, u32), tf: &Transform) -> bool {
    let Some((iw, ih)) = src else {
        return true;
    };
    let (ow, oh) = (i64::from(frame.0), i64::from(frame.1));
    let Ok(win) = crop_window(iw, ih, tf, Subsampling::YUV420) else {
        return true;
    };
    if win.w == 0 || win.h == 0 || ow == 0 || oh == 0 {
        return true;
    }
    let fw = av_rescale(oh, i64::from(win.w), i64::from(win.h)).max(ow);
    let fh = av_rescale(ow, i64::from(win.h), i64::from(win.w)).max(oh);
    fw >= ow + 2 || fh >= oh + 2
}

impl LayerGeometry {
    /// [`LayerGeometry::resolve`] for a picture whose native chroma grid is not
    /// known — a format that was never recorded, or one whose rounding was not
    /// measured ([`crate::model::pix_fmt_subsampling`]). The geometry is returned
    /// only if every grid a format could have gives the same one (no crop to round);
    /// otherwise it is refused, because whichever grid was picked, one of the
    /// formats it stands for would land a pixel off.
    pub fn resolve_any_grid(src: (u32, u32), canvas: (u32, u32), fit: Fit, tf: &Transform) -> Result<Self, GeometryError> {
        Self::resolve_any_grid_with(src, canvas, fit, tf, Placement::STILL)
    }

    /// [`LayerGeometry::resolve_any_grid`] for a layer the export graph places.
    pub fn resolve_any_grid_with(
        src: (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
        tf: &Transform,
        placement: Placement,
    ) -> Result<Self, GeometryError> {
        let first = Self::resolve_with(src, canvas, fit, tf, Subsampling::YUV420, placement)?;
        for sub in Subsampling::ALL {
            if Self::resolve_with(src, canvas, fit, tf, sub, placement)? != first {
                return Err(GeometryError(
                    "its crop rounds differently for 4:2:0 and for other pixel formats, and this one is not known well enough to say which"
                        .into(),
                ));
            }
        }
        Ok(first)
    }

    /// Resolve a `src`-sized picture onto a `canvas`-sized frame: exactly what
    /// `still_clip_chain` + `still_overlay` build for the same inputs. `sub` is the
    /// chroma grid of the picture's **native** format, which the first `crop` rounds
    /// to ([`Subsampling`]) and the Cover crop too when the transform scales the
    /// picture again afterwards; `pad` and the rest are on the 4:2:0 grid.
    pub fn resolve(
        src: (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
        tf: &Transform,
        sub: Subsampling,
    ) -> Result<Self, GeometryError> {
        Self::resolve_with(src, canvas, fit, tf, sub, Placement::STILL)
    }

    /// [`LayerGeometry::resolve`] for a layer the **export** graph places: see
    /// [`Placement`]. `Placement::STILL` reproduces `resolve` bit for bit.
    pub fn resolve_with(
        src: (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
        tf: &Transform,
        sub: Subsampling,
        placement: Placement,
    ) -> Result<Self, GeometryError> {
        let (iw, ih) = src;
        let keyed = placement.keyframed;
        let (mx, my) = placement.offset;
        let (ow, oh) = canvas;
        if iw == 0 || ih == 0 || ow == 0 || oh == 0 {
            return Err(GeometryError("an empty picture or canvas".into()));
        }
        if !tf.scale.is_finite()
            || tf.scale <= 0.0
            || ![tf.pos_x, tf.pos_y, tf.rotation, tf.opacity, mx, my]
                .iter()
                .all(|v| v.is_finite())
        {
            return Err(GeometryError("a non-finite transform".into()));
        }

        // The stretch: one that moves is drawn on a frame of its own after everything that acts on the picture
        // (below); one that holds still is a `scale` (the sampled pose's, `Transform::stretch`).
        let moving = placement.stretch;
        let held = Some(tf.stretch()).filter(|s| moving.is_none() && *s != (1.0, 1.0));
        // A pose sampled to the identity is the plain fit, whatever the clip's order (a stretch that moves never is).
        let order = if keyed.is_none() && moving.is_none() && tf.is_identity() {
            FitOrder::Fitted
        } else {
            placement.order
        };
        let folded = order != FitOrder::Fitted;

        // 1. crop, 2. the fit scale (`force_original_aspect_ratio`), into the frame or, where the fit takes the zoom
        // (`fit_scale`), the frame times the zoom.
        let win = crop_window(iw, ih, tf, sub)?;
        let (bw, bh) = if folded {
            (fold_side(ow, tf.scale, win.w), fold_side(oh, tf.scale, win.h))
        } else {
            (i64::from(ow), i64::from(oh))
        };
        let (tmp_w, tmp_h) = (
            av_rescale(bh, i64::from(win.w), i64::from(win.h)),
            av_rescale(bw, i64::from(win.h), i64::from(win.w)),
        );
        let (fw, fh) = match fit {
            Fit::Contain | Fit::Blur => (tmp_w.min(bw), tmp_h.min(bh)),
            Fit::Cover => (tmp_w.max(bw), tmp_h.max(bh)),
        };
        if fw <= 0 || fh <= 0 {
            return Err(GeometryError(format!("the fit scale leaves {fw}x{fh}")));
        }
        let (fw, fh) = (fw as u32, fh as u32);
        // Cover then crops the overhang: `crop=ow:oh`, centred by `(iw-ow)/2`. It
        // sits between the first `scale` and whatever comes next, and the picture is
        // converted to 4:2:0 by the **last** `scale` of the chain: with the
        // transform's own scale after it (below) the crop still sees the native
        // format and rounds to its grid; without one the first scale has already
        // converted, and it is on the 4:2:0 grid whatever the source was.
        // (A zoom the placement draws is no `scale`: the chain has none after the fit. A held stretch is one,
        // whether or not the zoom is in it; a stretch that moves draws the zoom on its frame, with no `scale`.)
        // A fit that takes the zoom is not cut to the frame.
        let placed = placement.placed;
        let zoom_placed = placed.is_some_and(|p| p.zoom);
        let zoom_keyed = keyed.is_some_and(|k| k.scale);
        let zoom_stage =
            !folded && moving.is_none() && !zoom_placed && (zoom_keyed || (!tf.is_identity() && (tf.scale - 1.0).abs() > 1e-9));
        let second_scale = zoom_stage || (held.is_some() && !folded);
        let cover_grid = if second_scale { sub } else { Subsampling::YUV420 };
        let keep = match fit {
            Fit::Contain | Fit::Blur => Rect::whole(fw, fh),
            Fit::Cover if folded => Rect::whole(fw, fh),
            Fit::Cover => Rect {
                x: cover_grid.round_w(lrint(f64::from(fw - ow) / 2.0)) as u32,
                y: cover_grid.round_h(lrint(f64::from(fh - oh) / 2.0)) as u32,
                w: cover_grid.round_w(i64::from(ow)) as u32,
                h: cover_grid.round_h(i64::from(oh)) as u32,
            },
        };
        let mut stages = vec![ScaleStage {
            src: win,
            scaled: (fw, fh),
            keep,
        }];
        let mut picture = (keep.w, keep.h);

        // 3. identity: Contain pads, Cover already fills the frame. A keyframed clip
        // is never identity (see [`Placement`]), nor is one whose stretch moves.
        if keyed.is_none() && moving.is_none() && tf.is_identity() {
            let origin = match fit {
                Fit::Contain | Fit::Blur => (
                    even(((i64::from(ow) - i64::from(fw)) as f64 / 2.0) as i64) as i32,
                    even(((i64::from(oh) - i64::from(fh)) as f64 / 2.0) as i64) as i32,
                ),
                Fit::Cover => (0, 0),
            };
            // `pad` copies the picture in at a size rounded *down* to even (it
            // hands 4:2:0 chroma whole blocks — the picture is 4:2:0 by now, from
            // any source), so a scaled picture with an odd side loses its last row
            // or column to the padding — measured: a 203-row fit in a 640-row frame
            // is 202 rows in FFmpeg's still, for 4:4:4 and RGB sources too — and
            // what it emits is the whole canvas, bars included.
            // (Measured on 9.0.2 against FFmpeg's own `pad`: the odd last **column** is always dropped, and the odd last **row** is
            // dropped when `scale` resampled the picture — it then wrote into the buffer `pad` handed it and `pad` fills the bottom
            // bar in place, from the chroma block's first row — and kept when `scale` forwarded the decoder's frame untouched
            // (the picture is already the frame's width and 4:2:0), which `pad` copies whole. A 1 to 13 row picture at the frame's
            // width keeps every row.) That is the export's graph. A still's `scale` converts the picture to the `yuva420p` its
            // overlay takes, into `pad`'s buffer, and drops the row too: `RenderPlan::layer_geometry` settles it (`odd_pad`).
            let resampled = (fw, fh) != (win.w, win.h) || sub != Subsampling::YUV420;
            let (layer, picture_at, picture_shows, matte) = match fit {
                Fit::Contain | Fit::Blur => {
                    let shows = (picture.0 & !1, if resampled { picture.1 & !1 } else { picture.1 });
                    (
                        (ow, oh),
                        (origin.0.max(0) as u32, origin.1.max(0) as u32),
                        shows,
                        shows != (ow, oh),
                    )
                }
                Fit::Cover => (picture, (0, 0), picture, false),
            };
            let origin = if matte { (0, 0) } else { origin };
            // A letterboxed picture padded to the whole canvas before the placement takes it: no graph
            // builds that (a clip the placement takes is keyframed, which neither the export nor the still
            // pads), and the placement would have to lay a frame whose bars are opaque, which the
            // compositor's matte is not. Refused for a caller that asks anyway.
            if placed.is_some() && matte {
                return Err(GeometryError(
                    "a letterboxed picture at the identity pose under a placement (FFmpeg pads it to the whole frame first)"
                        .into(),
                ));
            }
            // A transition's travel moves the whole padded frame: the overlay's own
            // `x` / `y`, which is centred on a layer that is the canvas.
            let origin = if (mx, my) == (0.0, 0.0) || placed.is_some() {
                origin
            } else {
                (
                    overlay_coord((f64::from(ow) - f64::from(layer.0)) / 2.0 + mx * f64::from(ow)),
                    overlay_coord((f64::from(oh) - f64::from(layer.1)) / 2.0 + my * f64::from(oh)),
                )
            };
            return Ok(Self {
                stages,
                picture,
                rotation: None,
                layer,
                picture_at,
                picture_shows,
                matte,
                origin,
                opacity: 1.0,
                translucent: false,
                stretch: None,
            });
        }

        // 3'. otherwise the transform's own scale: `scale=iw*sc:ih*sc`, truncated
        // (and a result of 0 means "keep the input size"). A keyframed clip's is the
        // per-frame `scale eval=frame`, always present, even when it lands on 1.
        // A stretch that holds still is that `scale` with a factor per side (`stretch_scale`, `iw*sc*sx`, the zoom left
        // out where the graph has none there: a moving one is the placement's), and a stage of its own (`iw*sx`) after a
        // fit that took the zoom; it keeps a pixel where the zoom times the smaller factor is under `TINY_SCALE`.
        if let Some(s) = held {
            let z = if zoom_stage { tf.scale } else { 1.0 };
            let tiny = stretch_tiny(z, s);
            let (w, h) = (
                scaled_side(f64::from(picture.0) * z * s.0, picture.0, tiny),
                scaled_side(f64::from(picture.1) * z * s.1, picture.1, tiny),
            );
            stages.push(ScaleStage {
                src: Rect::whole(picture.0, picture.1),
                scaled: (w, h),
                keep: Rect::whole(w, h),
            });
            picture = (w, h);
        } else if zoom_stage {
            let w = (f64::from(picture.0) * tf.scale) as i64;
            let h = (f64::from(picture.1) * tf.scale) as i64;
            // A side that evaluates to 0 is "unset" to `scale`, which keeps the input's — except below
            // `TINY_SCALE`, where the graph says `max(1, ...)` and the picture keeps a pixel.
            let tiny = tf.scale < TINY_SCALE;
            let side = |v: i64, whole: u32| -> u32 {
                match (v, tiny) {
                    (0, true) => 1,
                    (0, false) => whole,
                    (v, _) => v.min(i64::from(u16::MAX) * 4) as u32,
                }
            };
            let (w, h) = (side(w, picture.0), side(h, picture.1));
            stages.push(ScaleStage {
                src: Rect::whole(picture.0, picture.1),
                scaled: (w, h),
                keep: Rect::whole(w, h),
            });
            picture = (w, h);
        }

        // (A translucent layer goes through FFmpeg's RGB round trip, which treats a picture with an odd side differently: that is the
        // render's to say, `translucent_odd`, not a geometry FFmpeg would fail to build.)
        let opacity_keyed = keyed.is_some_and(|k| k.opacity);

        // 3''. a stretch that moves: the picture padded with transparency to its frame (`stretch_box`'s `pad`, its size
        // rounded down to the 4:2:0 grid, the picture's odd last column / row under its margin) and stretched about the
        // frame's centre by the zoom times the stretch of this moment, which is what the rest of the chain turns.
        let stretch = moving.map(|frame| {
            let (sx, sy) = tf.stretch();
            let z = Property::Scale.clamp(tf.scale);
            let factor = (z * sx, z * sy);
            let side = |d: u32, most: &Magnification, cap: u64| (most.frame_side(d, cap) as u32) & !1;
            StretchDrawn {
                frame: (
                    side(picture.0, &frame.most.0, frame.cap.0),
                    side(picture.1, &frame.most.1, frame.cap.1),
                ),
                factor,
                size: (f64::from(picture.0 & !1) * factor.0, f64::from(picture.1 & !1) * factor.1),
            }
        });
        let body = stretch.map_or(picture, |s| s.frame);

        // 4. rotate (clockwise radians, box grown to hold the corners). Keyframed
        // rotation uses a fixed `hypot(iw,ih)` square, however far it is turned this
        // frame; a keyframed clip whose keys do not turn has no `rotate` at all.
        let rotation = match keyed.filter(|k| k.rotation) {
            Some(k) if !k.rotates => None,
            Some(_) => {
                let side = ((f64::from(body.0).hypot(f64::from(body.1)) + 0.5) as u32).max(1);
                Some(Rotation {
                    angle: tf.rotation.to_radians(),
                    out: (side, side),
                })
            }
            None => (tf.rotation != 0.0).then(|| {
                let angle = tf.rotation.to_radians();
                Rotation {
                    angle,
                    out: rotated_box(body.0, body.1, angle),
                }
            }),
        };
        let layer = rotation.map_or(body, |r| r.out);

        // 5. overlay at `(W-w)/2 + (pos + travel)*W`; a placed layer is laid on the canvas by the
        // placement instead, and its geometry ends at the picture.
        let origin = if placed.is_some() {
            (0, 0)
        } else {
            (
                overlay_coord((f64::from(ow) - f64::from(layer.0)) / 2.0 + (tf.pos_x + mx) * f64::from(ow)),
                overlay_coord((f64::from(oh) - f64::from(layer.1)) / 2.0 + (tf.pos_y + my) * f64::from(oh)),
            )
        };
        Ok(Self {
            stages,
            picture,
            rotation,
            layer,
            picture_at: (0, 0),
            picture_shows: layer,
            matte: false,
            origin,
            opacity: if opacity_keyed {
                // A `geq` alpha, whose rounding is not modelled (the plan refuses it).
                tf.opacity.clamp(0.0, 1.0) as f32
            } else if tf.opacity < 1.0 {
                f32::from(ffmpeg_alpha(tf.opacity)) / 255.0
            } else {
                1.0
            },
            translucent: !opacity_keyed && tf.opacity < 1.0,
            stretch,
        })
    }
}

#[cfg(test)]
mod corpus;

#[cfg(test)]
mod sampled_corpus;

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Transform {
        Transform::default()
    }

    /// The 4:4:4 resize is one swscale call for stages whose every side is a whole 4:2:0 block: the window, the result and the Cover crop's
    /// offset and size. An odd one is refused, and a Cover crop that starts or ends between two chroma samples says so on its own.
    #[test]
    fn a_444_stage_is_drawn_from_its_planes_only_where_every_side_is_even() {
        let stage = |src: Rect, scaled: (u32, u32), keep: Rect| ScaleStage { src, scaled, keep };
        let whole = |w: u32, h: u32| Rect::whole(w, h);
        // A Cover fit: 640x360 scaled to 480x270, the crop keeping a 400x270 window from x = 40.
        let cover = |keep: Rect| stage(whole(640, 360), (480, 270), keep);
        let kept = |x: u32, y: u32, w: u32, h: u32| Rect { x, y, w, h };
        assert_eq!(stage(whole(640, 360), (320, 180), whole(320, 180)).chroma_444_refusal(), None);
        assert_eq!(cover(kept(40, 0, 400, 270)).chroma_444_refusal(), None);
        // The crop's offset or size on a chroma sample's half: refused for the crop, whatever the rest.
        for keep in [
            kept(41, 0, 400, 270),
            kept(40, 1, 400, 270),
            kept(40, 0, 399, 270),
            kept(40, 0, 400, 269),
        ] {
            let why = cover(keep).chroma_444_refusal().expect("refused");
            assert!(why.contains("Cover crop"), "{keep:?}: {why}");
        }
        // An odd window, result or offset is refused first, as the picture's own.
        for odd in [
            stage(whole(641, 360), (320, 180), whole(320, 180)),
            stage(whole(640, 361), (320, 180), whole(320, 180)),
            stage(whole(640, 360), (321, 180), whole(321, 180)),
            stage(whole(640, 360), (320, 179), whole(320, 179)),
            stage(kept(1, 0, 320, 180), (320, 180), whole(320, 180)),
            stage(kept(0, 1, 320, 180), (320, 180), whole(320, 180)),
        ] {
            let why = odd.chroma_444_refusal().expect("refused");
            assert!(why.contains("odd size"), "{odd:?}: {why}");
        }
    }

    /// A scale that also takes the picture to another matrix is swscale's cascade, reproduced for a picture that shrinks whole: the
    /// plan refuses the rest, each for its own reason.
    #[test]
    fn a_scale_is_the_cascade_only_where_it_shrinks_a_whole_even_picture_with_its_rows_scaled() {
        let stage = |src: (u32, u32), dst: (u32, u32)| ScaleStage {
            src: Rect::whole(src.0, src.1),
            scaled: dst,
            keep: Rect::whole(dst.0, dst.1),
        };
        for (src, dst) in [
            ((640, 360), (320, 180)),
            ((1080, 1920), (170, 302)),
            ((640, 360), (640, 100)),
            ((64, 48), (62, 46)),
        ] {
            assert_eq!(stage(src, dst).cascade_refusal(), None, "{src:?} -> {dst:?}");
        }
        let why = |s: ScaleStage| s.cascade_refusal().expect("refused");
        // Odd sides: the source's, the result's, and a window that starts off the 4:2:0 grid.
        assert!(why(stage((641, 360), (320, 180))).contains("odd size"));
        assert!(why(stage((640, 361), (320, 180))).contains("odd size"));
        assert!(why(stage((640, 360), (321, 180))).contains("odd size"));
        assert!(why(stage((640, 360), (320, 181))).contains("odd size"));
        let off_grid = ScaleStage {
            src: Rect {
                x: 1,
                y: 0,
                w: 640,
                h: 360,
            },
            ..stage((640, 360), (320, 180))
        };
        assert!(why(off_grid).contains("odd size"));
        // A Cover fit keeps a window of the scaled picture.
        let cover = ScaleStage {
            keep: Rect {
                x: 0,
                y: 2,
                w: 320,
                h: 176,
            },
            ..stage((640, 360), (320, 180))
        };
        assert!(why(cover).contains("Cover"));
        // A picture that does not shrink: the same area (a turn of the shape), more, and a scale that grows one axis only by shrinking the other.
        assert!(why(stage((1080, 1920), (1920, 1080))).contains("does not shrink"));
        assert!(why(stage((640, 360), (960, 540))).contains("does not shrink"));
        assert!(why(stage((640, 360), (640, 360))).contains("does not shrink"));
        // The rows not scaled (a one-tap luma table), and tiny pictures.
        assert!(why(stage((640, 360), (100, 360))).contains("luma rows not scaled"));
        assert!(why(stage((640, 4), (100, 2))).contains("luma rows not scaled"));
    }

    /// The geometry of a 4:2:0 picture, which is what most of these assert.
    fn r420(src: (u32, u32), canvas: (u32, u32), fit: Fit, tf: &Transform) -> Result<LayerGeometry, GeometryError> {
        LayerGeometry::resolve(src, canvas, fit, tf, Subsampling::YUV420)
    }

    const S422: Subsampling = Subsampling { log2_w: 1, log2_h: 0 };

    /// An odd 623x347 window at an odd (11, 7) origin of a 640x360 picture.
    fn odd_crop() -> Transform {
        Transform {
            crop_left: 11.0 / 640.0,
            crop_top: 7.0 / 360.0,
            crop_right: 6.0 / 640.0,
            crop_bottom: 6.0 / 360.0,
            ..t()
        }
    }

    #[test]
    fn identity_same_shape_is_a_copy_at_the_origin() {
        let g = r420((640, 360), (640, 360), Fit::Contain, &t()).unwrap();
        assert_eq!(g.picture, (640, 360));
        assert_eq!(g.origin, (0, 0));
        assert!(!g.matte, "a picture that fills the frame has no bars");
        assert_eq!(g.stages.len(), 1);
        assert_eq!(g.stages[0].scaled, (640, 360));
        assert!(g.rotation.is_none());
    }

    #[test]
    fn contain_letterboxes_with_ffmpegs_rounding_and_even_padding() {
        // 16:9 into 9:16: scaled to 360x203 (202.5 rounds away from zero), then
        // padded at y = 218.5 -> 218 (truncate, already even).
        let g = r420((640, 360), (360, 640), Fit::Contain, &t()).unwrap();
        assert_eq!(g.picture, (360, 203));
        // The layer is the whole canvas — `pad` emits black bars — with the
        // picture at y = 218 showing an even 202 of its rows.
        assert!(g.matte);
        assert_eq!((g.layer, g.origin), ((360, 640), (0, 0)));
        assert_eq!((g.picture_at, g.picture_shows), ((0, 218), (360, 202)));
        // An odd gap rounds down to even: 1080-607 = 473 / 2 = 236.5 -> 236.
        let g = r420((1000, 1650), (1080, 1080), Fit::Contain, &t()).unwrap();
        assert_eq!(g.picture.1, 1080);
        assert_eq!(g.picture_at.0 % 2, 0);
    }

    /// `pad` drops the odd last row only of a picture `scale` resampled: a picture that is already the frame's width and 4:2:0 is
    /// forwarded as the decoder made it, and `pad` copies it whole (measured on 9.0.2: a 3 row picture shows 3 rows, a 360x203
    /// one made by `scale` shows 202). The odd last column goes either way.
    #[test]
    fn an_odd_picture_keeps_its_last_row_when_scale_left_it_alone() {
        for h in [1u32, 3, 5, 9, 13] {
            let g = r420((64, h), (64, 36), Fit::Contain, &t()).unwrap();
            assert_eq!((g.picture, g.picture_shows), ((64, h), (64, h)), "{h}");
            assert!(g.matte);
        }
        // Its width goes odd to even: 3 wide shows 2.
        let g = r420((3, 64), (36, 64), Fit::Contain, &t()).unwrap();
        assert_eq!((g.picture, g.picture_shows), ((3, 64), (2, 64)));
        // Resampled, the row goes: 360x203 shows 202 (the picture of a 16:9 source in a 9:16 frame).
        let g = r420((640, 360), (360, 640), Fit::Contain, &t()).unwrap();
        assert_eq!((g.picture, g.picture_shows), ((360, 203), (360, 202)));
        // A picture that is not 4:2:0 is converted by `scale`: it was resampled.
        let g = LayerGeometry::resolve((64, 5), (64, 36), Fit::Contain, &t(), S422).unwrap();
        assert_eq!((g.picture, g.picture_shows), ((64, 5), (64, 4)));
    }

    #[test]
    fn cover_scales_up_and_crops_the_centre() {
        // 16:9 into 9:16: scaled to cover (1138x640), then the middle 360 columns
        // are kept, at x = (1138 - 360) / 2 = 389 -> 388.
        let g = r420((640, 360), (360, 640), Fit::Cover, &t()).unwrap();
        assert_eq!(g.stages[0].scaled, (1138, 640));
        assert_eq!(
            g.stages[0].keep,
            Rect {
                x: 388,
                y: 0,
                w: 360,
                h: 640
            }
        );
        assert_eq!(g.picture, (360, 640));
        assert_eq!(g.origin, (0, 0));
    }

    #[test]
    fn a_crop_is_even_and_folds_into_the_first_stage() {
        let tf = Transform {
            crop_left: 0.1,
            crop_top: 0.05,
            ..t()
        };
        let g = r420((640, 360), (640, 360), Fit::Contain, &tf).unwrap();
        // w = 640 * 0.9 = 576, h = 360 * 0.95 = 342; x = 64, y = lrint(18) = 18.
        assert_eq!(
            g.stages[0].src,
            Rect {
                x: 64,
                y: 18,
                w: 576,
                h: 342
            }
        );
        // Not the identity, so there is no pad: the layer is centred by overlay.
        assert_eq!(g.picture, (g.stages[0].scaled.0, g.stages[0].scaled.1));
        assert_eq!(g.origin.0 % 2, 0);
    }

    #[test]
    fn a_crop_that_leaves_nothing_is_refused() {
        let tf = Transform {
            crop_left: 0.6,
            crop_right: 0.6,
            ..t()
        };
        assert!(r420((640, 360), (640, 360), Fit::Contain, &tf).is_err());
    }

    #[test]
    fn scale_and_offset_follow_overlay_truncation() {
        let tf = Transform {
            scale: 0.5,
            pos_x: 0.25,
            pos_y: -0.1,
            ..t()
        };
        let g = r420((640, 360), (640, 360), Fit::Contain, &tf).unwrap();
        assert_eq!(g.stages.len(), 2);
        assert_eq!(g.picture, (320, 180));
        // x = (640-320)/2 + 0.25*640 = 320 ; y = (360-180)/2 - 36 = 54.
        assert_eq!(g.origin, (320, 54));
        // An odd position is rounded down to even: 1/3 of 640 = 213.33 + 160 = 373.
        let tf = Transform {
            scale: 0.5,
            pos_x: 1.0 / 3.0,
            ..t()
        };
        let g = r420((640, 360), (640, 360), Fit::Contain, &tf).unwrap();
        assert_eq!(g.origin.0, 372);
    }

    #[test]
    fn an_absurd_offset_stays_off_canvas_instead_of_wrapping() {
        assert!(overlay_coord(1e18) > 100_000);
        assert!(overlay_coord(-1e18) < -100_000);
        assert_eq!(overlay_coord(f64::INFINITY) % 2, 0);
    }

    #[test]
    fn a_negative_position_truncates_toward_zero_before_rounding_down() {
        // (640-320)/2 - 0.6*640 = -224 exactly; -224.5 would truncate to -224.
        assert_eq!(overlay_coord(-224.5), -224);
        // -3 (truncated from -3.5) rounds down to -4.
        assert_eq!(overlay_coord(-3.5), -4);
    }

    #[test]
    fn rotation_grows_the_box_and_recentres() {
        let tf = Transform { rotation: 90.0, ..t() };
        let g = r420((640, 360), (640, 360), Fit::Contain, &tf).unwrap();
        let r = g.rotation.unwrap();
        assert_eq!(r.out, (360, 640));
        assert_eq!(g.layer, (360, 640));
        assert_eq!(g.origin, (140, -140));
        // 45 degrees of a square: side * sqrt(2) = 141.42, rounded half-up.
        let tf = Transform { rotation: 45.0, ..t() };
        let g = r420((100, 100), (100, 100), Fit::Contain, &tf).unwrap();
        assert_eq!(g.rotation.unwrap().out, (141, 141));
    }

    #[test]
    fn opacity_is_the_alpha_ffmpegs_round_trip_leaves() {
        let tf = Transform { opacity: 0.5, ..t() };
        let g = r420((640, 360), (640, 360), Fit::Contain, &tf).unwrap();
        // 0.5 * 255 = 127.5 -> lrint 128, then the conversion's 256/255: 129
        // (measured on FFmpeg 6.1 and 9.0, for all 256 alpha values).
        assert!((g.opacity - 129.0 / 255.0).abs() < 1e-6);
        assert!(g.translucent);
        assert!(g.rotation.is_none() && g.stages.len() == 1);
        // Opaque is untouched and not translucent; 0.999 is translucent (it takes
        // the RGB round trip) with an opaque alpha plane.
        let opaque = r420((640, 360), (640, 360), Fit::Contain, &t()).unwrap();
        assert!(!opaque.translucent && opaque.opacity == 1.0);
        let almost = Transform { opacity: 0.999, ..t() };
        let g = r420((640, 360), (640, 360), Fit::Contain, &almost).unwrap();
        assert!(g.translucent && g.opacity == 1.0);
    }

    #[test]
    fn a_translucent_layer_of_odd_size_is_resolved_and_says_so() {
        // 640x360 at 0.5 scale is 320x180: even. 0.33 is 211x118: an odd width.
        let even = Transform {
            scale: 0.5,
            opacity: 0.5,
            ..t()
        };
        let g = r420((640, 360), (640, 360), Fit::Contain, &even).unwrap();
        assert!(g.translucent && g.translucent_odd().is_none());
        let odd = Transform {
            scale: 0.33,
            opacity: 0.5,
            ..t()
        };
        let g = r420((640, 360), (640, 360), Fit::Contain, &odd).unwrap();
        assert_eq!(g.translucent_odd(), Some((211, 118)));
        // An odd height alone, and both.
        let tall = Transform {
            scale: 0.47,
            opacity: 0.5,
            ..t()
        };
        assert_eq!(
            r420((640, 360), (640, 360), Fit::Contain, &tall).unwrap().translucent_odd(),
            Some((300, 169))
        );
        // (A picture of 1280x720 at 0.37 is 473x266: odd width.) Opaque, it is the plain geometry.
        let opaque = Transform { scale: 0.33, ..t() };
        let g = r420((640, 360), (640, 360), Fit::Contain, &opaque).unwrap();
        assert!(!g.translucent && g.translucent_odd().is_none());
        // Rotation after the scale does not matter: the picture is what is judged.
        let turned = Transform {
            scale: 0.5,
            rotation: 33.0,
            opacity: 0.5,
            ..t()
        };
        assert!(r420((640, 360), (640, 360), Fit::Contain, &turned).is_ok());
        // A keyed opacity is a `geq`, not the round trip.
        let keyed = Placement {
            keyframed: Some(Keyed::all(false)),
            ..Placement::STILL
        };
        let g = LayerGeometry::resolve_with((640, 360), (640, 360), Fit::Contain, &odd, Subsampling::YUV420, keyed).unwrap();
        assert!(!g.translucent && g.translucent_odd().is_none());
    }

    #[test]
    fn the_alpha_table_matches_what_ffmpeg_was_measured_to_write() {
        // `colorchannelmixer=aa=<op>` then `yuva420p`, FFmpeg 6.1 and 9.0.
        for (op, alpha) in [
            (0.1, 26),
            (0.2, 51),
            (0.3, 76),
            (0.5, 129),
            (0.65, 167),
            (0.8, 205),
            (0.9, 231),
            (0.99, 253),
        ] {
            assert_eq!(ffmpeg_alpha(op), alpha, "opacity {op}");
        }
        assert_eq!(ffmpeg_alpha(0.0), 0);
        assert_eq!(ffmpeg_alpha(1.0), 255);
        assert_eq!(ffmpeg_alpha(-3.0), 0);
    }

    /// The ramped alpha is the same rule with a dissolve's ramp ahead of the 256/255 scale: not running is `ffmpeg_alpha`, for every
    /// level `lrint(255 * op)` can take, and a ramp scales the mixed alpha (rounded at bit 15) before the scale.
    #[test]
    fn the_ramped_alpha_is_the_one_rule_and_a_ramp_comes_before_the_scale() {
        use crate::clip_timing::FADE_FULL;
        for level in 0..=255u32 {
            let op = f64::from(level) / 255.0;
            assert_eq!(ffmpeg_alpha_ramped(op, FADE_FULL), ffmpeg_alpha(op), "level {level}");
        }
        for (level, ramp, want) in [
            (255u32, FADE_FULL / 2, 127u32),
            (255, 0, 0),
            (100, FADE_FULL / 4, 25),
            (3, FADE_FULL / 2, 1),
        ] {
            let ramped = (level * ramp + 32768) >> 16;
            assert_eq!(ramped, want, "level {level} ramp {ramp}");
            let alpha = ffmpeg_alpha_ramped(f64::from(level) / 255.0, ramp);
            assert_eq!(
                u32::from(alpha),
                ((want * 256 + 127) / 255).min(255),
                "level {level} ramp {ramp}"
            );
        }
    }

    /// Several `fade alpha=1` steps (a blended clip's fades and a dissolve's ramp) each round on their own, in the chain's order, ahead of
    /// the 256/255 scale: none running is `ffmpeg_alpha`, one is `ffmpeg_alpha_ramped`, and two are not one product (the rounding of the
    /// first step shows in the second).
    #[test]
    fn several_ramps_round_one_after_the_other_ahead_of_the_scale() {
        use crate::clip_timing::FADE_FULL;
        for level in 0..=255u32 {
            let op = f64::from(level) / 255.0;
            assert_eq!(ffmpeg_alpha_ramps(op, &[]), ffmpeg_alpha(op));
            assert_eq!(ffmpeg_alpha_ramps(op, &[FADE_FULL, FADE_FULL]), ffmpeg_alpha(op));
            for ramp in [0, 1, 777, FADE_FULL / 3, FADE_FULL / 2, FADE_FULL - 1] {
                assert_eq!(
                    ffmpeg_alpha_ramps(op, &[ramp]),
                    ffmpeg_alpha_ramped(op, ramp),
                    "level {level} ramp {ramp}"
                );
                assert_eq!(
                    ffmpeg_alpha_ramps(op, &[FADE_FULL, ramp, FADE_FULL]),
                    ffmpeg_alpha_ramped(op, ramp)
                );
            }
        }
        // Level 5 through a ramp of 20000 twice: 2, then 1 (the product of the two ramps, 6103 of 65536, would give 0).
        let step = |level: u32, ramp: u32| (level * ramp + 32768) >> 16;
        let (first, second) = (step(5, 20000), step(step(5, 20000), 20000));
        assert_eq!((first, second, step(5, (20000 * 20000 + 32768) >> 16)), (2, 1, 0));
        assert_eq!(
            u32::from(ffmpeg_alpha_ramps(5.0 / 255.0, &[20000, 20000])),
            (second * 256 + 127) / 255
        );
    }

    /// The map of a mask's alpha level through `colorchannelmixer`, the clip's ramps and the conversion's scale, without FFmpeg: level 255 is the
    /// opaque layer's rule over any opacity and ramps, `lrint` goes to even on a tie (level 1 at 0.5 is `lrint(0.5) = 0`, level 3 at 0.5 is
    /// `lrint(1.5) = 2`), a level of 0 is 0 whatever the opacity, and the map never falls as the level rises. (FFmpeg's own is held to this over
    /// every level at every tie by `kerf-gpu`'s `roundtrip_probe`.)
    #[test]
    fn a_levels_alpha_through_the_mix_is_the_opaque_rule_at_255_rounds_ties_to_even_and_keeps_zero() {
        use crate::clip_timing::FADE_FULL;
        let mut ops: Vec<f64> = vec![
            -1.0, 0.0, 1e-9, 0.003, 0.04, 0.1, 0.25, 0.3, 0.5, 0.6, 0.75, 0.85, 0.999, 1.0, 7.0,
        ];
        ops.extend((0..255).map(|k| (f64::from(k) + 0.5) / 255.0));
        let ramp_sets: [&[u32]; 9] = [
            &[],
            &[FADE_FULL],
            &[0],
            &[1],
            &[777],
            &[FADE_FULL / 2],
            &[FADE_FULL - 1],
            &[20000, 20000],
            &[FADE_FULL / 3, FADE_FULL, 50000],
        ];
        for &op in &ops {
            for ramps in ramp_sets {
                assert_eq!(
                    ffmpeg_alpha_of(255, op, ramps),
                    ffmpeg_alpha_ramps(op, ramps),
                    "opacity {op} ramps {ramps:?}"
                );
                assert_eq!(ffmpeg_alpha_of(0, op, ramps), 0, "level 0 at opacity {op} ramps {ramps:?}");
                let mut last = 0;
                for level in 0..=255u8 {
                    let alpha = ffmpeg_alpha_of(level, op, ramps);
                    assert!(
                        alpha >= last,
                        "level {level} at opacity {op} ramps {ramps:?}: {alpha} after {last}"
                    );
                    last = alpha;
                }
            }
            for level in 0..=255u8 {
                assert_eq!(ffmpeg_alpha_of(level, op, &[]), ffmpeg_alpha_of(level, op, &[FADE_FULL]));
            }
        }
        assert_eq!(ffmpeg_alpha_of(1, 0.5, &[]), 0);
        assert_eq!(ffmpeg_alpha_of(3, 0.5, &[]), 2);
        // The ties go to the even neighbour at every odd level of 0.5, and the scale (256/255, rounded) follows: 0, 1, 2, 2, 4, ...
        let halves: Vec<u8> = (0..8u8).map(|l| ffmpeg_alpha_of(l, 0.5, &[])).collect();
        let rint: Vec<u32> = (0..8u32).map(|l| (f64::from(l) * 0.5).round_ties_even() as u32).collect();
        assert_eq!(rint, [0, 0, 1, 2, 2, 2, 3, 4]);
        assert_eq!(
            halves.iter().map(|a| u32::from(*a)).collect::<Vec<_>>(),
            rint.iter().map(|r| (r * 256 + 127) / 255).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_tiny_scale_keeps_a_pixel_and_a_larger_one_that_truncates_to_nothing_keeps_the_picture() {
        // 0.0004 of 640x360 is 0.26 x 0.14 px: the graph clamps to 1 px.
        let tiny = Transform { scale: 0.0004, ..t() };
        let g = r420((640, 360), (640, 360), Fit::Contain, &tiny).unwrap();
        assert_eq!(g.picture, (1, 1));
        // Above the threshold a side that still truncates to 0 is "unset": the input's size (a 60 px
        // wide picture at 0.015 is 0.9 px).
        let small = Transform { scale: 0.015, ..t() };
        let g = r420((60, 40), (60, 40), Fit::Contain, &small).unwrap();
        assert_eq!(g.picture, (60, 40));
    }

    #[test]
    fn nonsense_transforms_are_refused_not_drawn() {
        let tf = Transform { scale: f64::NAN, ..t() };
        assert!(r420((640, 360), (640, 360), Fit::Contain, &tf).is_err());
        let tf = Transform { scale: -1.0, ..t() };
        assert!(r420((640, 360), (640, 360), Fit::Contain, &tf).is_err());
    }

    #[test]
    fn a_crop_rounds_to_the_native_chroma_grid_of_the_picture() {
        let at = |sub| {
            LayerGeometry::resolve((640, 360), (320, 180), Fit::Contain, &odd_crop(), sub)
                .unwrap()
                .stages[0]
                .src
        };
        // 4:2:0: even window, even origin.
        assert_eq!(
            at(Subsampling::YUV420),
            Rect {
                x: 10,
                y: 6,
                w: 622,
                h: 346
            }
        );
        // 4:2:2: the columns are paired, the rows are not.
        assert_eq!(
            at(S422),
            Rect {
                x: 10,
                y: 7,
                w: 622,
                h: 347
            }
        );
        // 4:4:4, gray and RGB: exactly the window that was asked for.
        assert_eq!(
            at(Subsampling::NONE),
            Rect {
                x: 11,
                y: 7,
                w: 623,
                h: 347
            }
        );
    }

    #[test]
    fn the_cover_crop_and_the_letterbox_are_on_the_420_grid_whatever_the_source() {
        // With a single `scale` in the chain it has converted the picture to 4:2:0
        // before they run: only the first `crop` sees the native format. Cover 16:9
        // into 178x324: scaled to 576x324, the overhang (576-178)/2 = 199 — odd,
        // kept from 198 for every source.
        for sub in Subsampling::ALL {
            let g = LayerGeometry::resolve((640, 360), (178, 324), Fit::Cover, &t(), sub).unwrap();
            assert_eq!(g.stages[0].keep.x, 198, "{sub:?}");
            // 402x200 scales to 402x226 and (226-200)/2 = 13 rows go: 12 kept.
            let g = LayerGeometry::resolve((640, 360), (402, 200), Fit::Cover, &t(), sub).unwrap();
            assert_eq!(g.stages[0].keep.y, 12, "{sub:?}");
            // A letterbox in a 640x366 frame: a 3-row gap above, placed at row 2...
            let g = LayerGeometry::resolve((640, 360), (640, 366), Fit::Contain, &t(), sub).unwrap();
            assert_eq!(g.picture_at.1, 2, "{sub:?}");
            // ...and 360x203 shows 202 rows, 4:4:4 and RGB sources included.
            let g = LayerGeometry::resolve((640, 360), (360, 640), Fit::Contain, &t(), sub).unwrap();
            assert_eq!(g.picture_shows.1, 202, "{sub:?}");
        }
    }

    #[test]
    fn a_second_scale_leaves_the_cover_crop_on_the_native_grid() {
        // The transform's own `scale` converts to 4:2:0, so the Cover crop before
        // it still sees the picture as decoded: 199 columns, not 198, on 4:4:4 and
        // gray — and the letterbox gap and the identity case stay on 4:2:0's.
        let scaled = Transform { scale: 1.2, ..t() };
        let keep = |tf: &Transform, sub| {
            LayerGeometry::resolve((640, 360), (178, 324), Fit::Cover, tf, sub)
                .unwrap()
                .stages[0]
                .keep
        };
        assert_eq!(keep(&scaled, Subsampling::NONE).x, 199);
        assert_eq!(keep(&scaled, S422).x, 198);
        assert_eq!(keep(&scaled, Subsampling::YUV420).x, 198);
        // A transform that moves the picture without resizing it has one scale only.
        let moved = Transform { pos_x: 0.1, ..t() };
        assert_eq!(keep(&moved, Subsampling::NONE).x, 198);
        // The vertical overhang: 402x200 keeps 13 rows (not 12) on a native grid.
        let y = |tf: &Transform, sub| {
            LayerGeometry::resolve((640, 360), (402, 200), Fit::Cover, tf, sub)
                .unwrap()
                .stages[0]
                .keep
                .y
        };
        assert_eq!(
            (
                y(&scaled, Subsampling::NONE),
                y(&scaled, S422),
                y(&scaled, Subsampling::YUV420)
            ),
            (13, 13, 12)
        );
    }

    #[test]
    fn a_picture_of_unknown_grid_is_refused_only_where_the_grids_disagree() {
        let any = |canvas, fit, tf: &Transform| LayerGeometry::resolve_any_grid((640, 360), canvas, fit, tf);
        // Nothing odd to round: every grid agrees, and the geometry is the plain one.
        let g = any((640, 360), Fit::Contain, &t()).unwrap();
        assert_eq!(g, r420((640, 360), (640, 360), Fit::Contain, &t()).unwrap());
        assert!(any((320, 180), Fit::Contain, &t()).is_ok());
        // An odd crop is where the grids disagree. An odd gap or Cover overhang is
        // not: those are on the 4:2:0 grid for every source.
        let err = any((320, 180), Fit::Contain, &odd_crop()).unwrap_err();
        assert!(err.0.contains("rounds differently"), "{err}");
        for (canvas, fit) in [((640, 366), Fit::Contain), ((178, 324), Fit::Cover), ((402, 200), Fit::Cover)] {
            assert!(any(canvas, fit, &t()).is_ok(), "{canvas:?}");
        }
        // A crop that lands on a multiple of four (every grid, 4:1:1 included, rounds
        // it to itself) is the same on all of them.
        let even_crop = Transform {
            crop_left: 0.05,
            crop_right: 0.05,
            crop_top: 0.1,
            crop_bottom: 0.1,
            ..t()
        };
        assert!(any((320, 180), Fit::Contain, &even_crop).is_ok());
    }

    // ---- how the export graph places a layer ------------------------------------

    fn keyed(rotates: bool, offset: (f64, f64)) -> Placement {
        Placement {
            keyframed: Some(Keyed::all(rotates)),
            offset,
            placed: None,
            ..Placement::STILL
        }
    }

    #[test]
    fn a_still_placement_is_resolve_itself() {
        for tf in [
            t(),
            Transform {
                scale: 0.5,
                pos_x: 0.1,
                rotation: 20.0,
                ..t()
            },
            odd_crop(),
        ] {
            for fit in [Fit::Contain, Fit::Cover] {
                let a = LayerGeometry::resolve((640, 360), (360, 640), fit, &tf, Subsampling::YUV420);
                let b = LayerGeometry::resolve_with((640, 360), (360, 640), fit, &tf, Subsampling::YUV420, Placement::STILL);
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn a_keyframed_clip_is_never_padded_and_always_scales_again() {
        // An unkeyed clip at identity is the letterbox padded into a full frame; a keyed one sitting
        // at identity this frame is not: the export's overlay centres the bare picture, and the zoom's
        // `scale eval=frame` is a second stage even at 1. The still draws it from the sampled numbers,
        // a zoom of 1 no stage, and pads it no more than the export does.
        let unkeyed = r420((640, 360), (360, 640), Fit::Contain, &t()).unwrap();
        assert!(unkeyed.matte && unkeyed.stages.len() == 1);
        let sampled = Placement {
            keyframed: Some(Keyed::SAMPLED),
            ..Placement::STILL
        };
        let still =
            LayerGeometry::resolve_with((640, 360), (360, 640), Fit::Contain, &t(), Subsampling::YUV420, sampled).unwrap();
        assert!(!still.matte && still.stages.len() == 1 && still.rotation.is_none());
        assert_eq!((still.picture, still.layer, still.origin), ((360, 203), (360, 203), (0, 218)));
        let g = LayerGeometry::resolve_with(
            (640, 360),
            (360, 640),
            Fit::Contain,
            &t(),
            Subsampling::YUV420,
            keyed(false, (0.0, 0.0)),
        )
        .unwrap();
        assert!(!g.matte && g.stages.len() == 2 && g.rotation.is_none());
        assert_eq!((g.picture, g.layer, g.origin), ((360, 203), (360, 203), (0, 218)));
        // The zoom follows the sampled pose, truncated.
        let zoomed = Transform { scale: 1.5, ..t() };
        let g = LayerGeometry::resolve_with(
            (640, 360),
            (360, 640),
            Fit::Contain,
            &zoomed,
            Subsampling::YUV420,
            keyed(false, (0.0, 0.0)),
        )
        .unwrap();
        assert_eq!(g.picture, (540, 304));
        // Keys that turn the picture box it in a hypot(iw,ih) square, whatever this frame's angle.
        let g = LayerGeometry::resolve_with(
            (640, 360),
            (360, 640),
            Fit::Contain,
            &t(),
            Subsampling::YUV420,
            keyed(true, (0.0, 0.0)),
        )
        .unwrap();
        assert_eq!(g.rotation.map(|r| r.out), Some((413, 413)));
        assert_eq!(g.origin, (-26, 112));
        // The Cover crop of a picture the second scale then resizes is on its native grid.
        let cover_y = |sub, placement| {
            LayerGeometry::resolve_with((360, 640), (640, 360), Fit::Cover, &t(), sub, placement)
                .unwrap()
                .stages[0]
                .keep
                .y
        };
        assert_eq!(
            (
                cover_y(S422, Placement::STILL),
                cover_y(Subsampling::YUV420, Placement::STILL)
            ),
            (388, 388)
        );
        assert_eq!(
            (
                cover_y(S422, keyed(false, (0.0, 0.0))),
                cover_y(Subsampling::YUV420, keyed(false, (0.0, 0.0)))
            ),
            (389, 388)
        );
    }

    #[test]
    fn a_clip_keyed_in_part_builds_what_is_not_keyed_from_its_static_transform() {
        let nothing_but_the_position = Placement {
            keyframed: Some(Keyed {
                scale: false,
                rotation: false,
                rotates: false,
                opacity: false,
            }),
            offset: (0.0, 0.0),
            placed: None,
            ..Placement::STILL
        };
        let try_place = |tf: &Transform, placement| {
            LayerGeometry::resolve_with((640, 360), (360, 640), Fit::Contain, tf, Subsampling::YUV420, placement)
        };
        let place = |tf: &Transform, placement| try_place(tf, placement).unwrap();
        // Never identity (the overlay centres the bare picture), but nothing else is keyed: one
        // scale, no `rotate`, and the opacity is the static one.
        let g = place(&t(), nothing_but_the_position);
        assert!(!g.matte && g.stages.len() == 1 && g.rotation.is_none() && !g.translucent);
        assert_eq!(g.opacity, 1.0);
        // The static turn is the tight box a static clip has, not the keyed `hypot` square.
        let turned = Transform { rotation: 20.0, ..t() };
        let g = place(&turned, nothing_but_the_position);
        let tight = place(&turned, Placement::STILL);
        assert_eq!(g.rotation, tight.rotation);
        assert_ne!(
            g.rotation.map(|r| r.out),
            place(&t(), keyed(true, (0.0, 0.0))).rotation.map(|r| r.out)
        );
        // A static see-through picture takes the RGB round trip, which treats this 360x203 one's odd height by another route of swscale's
        // (the render's to judge: `translucent_odd`); a keyed one is a `geq` alpha, which has no round trip at all.
        let faint = Transform { opacity: 0.5, ..t() };
        let g = try_place(&faint, nothing_but_the_position).unwrap();
        assert!(g.translucent && g.translucent_odd() == Some((360, 203)));
        let even = Transform { crop_top: 0.0, ..faint };
        let g = LayerGeometry::resolve_with(
            (640, 360),
            (640, 360),
            Fit::Contain,
            &even,
            Subsampling::YUV420,
            nothing_but_the_position,
        )
        .unwrap();
        assert!(g.translucent && (g.opacity - f32::from(ffmpeg_alpha(0.5)) / 255.0).abs() < 1e-6);
        let g = place(
            &faint,
            Placement {
                keyframed: Some(Keyed {
                    opacity: true,
                    ..Keyed::all(false)
                }),
                offset: (0.0, 0.0),
                placed: None,
                ..Placement::STILL
            },
        );
        assert!(!g.translucent && g.opacity == 0.5);
        // A static zoom is the one second scale; a keyed one is there even at 1.
        let zoomed = Transform { scale: 1.5, ..t() };
        assert_eq!(place(&zoomed, nothing_but_the_position).stages.len(), 2);
        assert_eq!(place(&t(), keyed(false, (0.0, 0.0))).stages.len(), 2);
    }

    #[test]
    fn the_cover_of_a_frame_hangs_over_it_only_where_the_picture_is_another_shape() {
        let tf = t();
        // A picture of the frame's own shape, at any size, and one a pixel off it from rounding.
        assert!(!cover_overflows(Some((640, 360)), (640, 360), &tf));
        assert!(!cover_overflows(Some((4096, 2160)), (1920, 1012), &tf));
        assert!(!cover_overflows(Some((1001, 563)), (1920, 1080), &tf));
        assert!(!cover_overflows(Some((2160, 3840)), (1080, 1920), &tf));
        // Another shape: 16:9 into 9:16, 9:16 into 16:9, 4:3 into 16:9, a square into either.
        assert!(cover_overflows(Some((1920, 1080)), (1080, 1920), &tf));
        assert!(cover_overflows(Some((1080, 1920)), (1920, 1080), &tf));
        assert!(cover_overflows(Some((1440, 1080)), (1920, 1080), &tf));
        assert!(cover_overflows(Some((1000, 1000)), (1920, 1080), &tf));
        // A crop changes the picture's shape: 16:9 cropped to 9:16 fills a vertical frame, a vertical
        // one cropped wide overhangs it.
        let tall = Transform {
            crop_left: 0.341_666_7,
            crop_right: 0.341_666_7,
            ..tf
        };
        assert!(!cover_overflows(Some((1920, 1080)), (1080, 1920), &tall));
        let wide = Transform {
            crop_top: 0.3,
            crop_bottom: 0.3,
            ..tf
        };
        assert!(cover_overflows(Some((1080, 1920)), (1080, 1920), &wide));
        // Not known, or cropped to nothing: the cautious answer.
        assert!(cover_overflows(None, (1080, 1920), &tf));
        let nothing = Transform {
            crop_left: 0.6,
            crop_right: 0.6,
            ..tf
        };
        assert!(cover_overflows(Some((640, 360)), (640, 360), &nothing));
    }

    #[test]
    fn a_transitions_travel_joins_the_position_in_every_branch() {
        let place = |tf: &Transform, fit, travel| {
            LayerGeometry::resolve_with(
                (640, 360),
                (640, 360),
                fit,
                tf,
                Subsampling::YUV420,
                Placement {
                    keyframed: None,
                    offset: travel,
                    placed: None,
                    ..Placement::STILL
                },
            )
            .unwrap()
            .origin
        };
        // An identity clip's padded frame travels: half a 640 px frame, truncated to even.
        assert_eq!(place(&t(), Fit::Contain, (0.5, 0.0)), (320, 0));
        assert_eq!(place(&t(), Fit::Cover, (-0.25, 0.1)), (-160, 36));
        // A static offset and the travel add before they are scaled by the frame.
        let moved = Transform {
            scale: 0.5,
            pos_x: 0.1,
            ..t()
        };
        assert_eq!(place(&moved, Fit::Contain, (0.0, 0.0)), (224, 90));
        assert_eq!(place(&moved, Fit::Contain, (0.15, 0.0)), (320, 90));
        // No travel is no change.
        assert_eq!(place(&t(), Fit::Contain, (0.0, 0.0)), (0, 0));
    }

    // ---- the stretch ------------------------------------------------------------------

    fn ordered(order: FitOrder, stretch: Option<StretchFrame>) -> Placement {
        Placement {
            order,
            stretch,
            ..Placement::STILL
        }
    }

    fn stretched(src: (u32, u32), canvas: (u32, u32), fit: Fit, tf: &Transform, placement: Placement) -> LayerGeometry {
        LayerGeometry::resolve_with(src, canvas, fit, tf, Subsampling::YUV420, placement).unwrap()
    }

    /// A stretch that holds still is the zoom's own `scale` with a factor per side (`scale=iw*0.5*1.5:ih*0.5*0.8`,
    /// truncated), or a `scale` of its own without a zoom: the box is the picture times both, centred by the overlay.
    #[test]
    fn a_held_stretch_is_the_zooms_scale_with_a_factor_per_side() {
        let tf = Transform {
            scale: 0.5,
            scale_x: 1.5,
            scale_y: 0.8,
            ..t()
        };
        let g = stretched((640, 360), (640, 360), Fit::Contain, &tf, Placement::STILL);
        assert_eq!(g.stages.len(), 2);
        assert_eq!((g.stages[1].scaled, g.picture, g.origin), ((480, 144), (480, 144), (80, 108)));
        assert!(g.stretch.is_none());
        let b = g.picture_box();
        assert_eq!((b.cx, b.cy, b.w, b.h), (320.0, 180.0, 480.0, 144.0));
        // No zoom: the stretch alone, a second scale all the same (the letterbox's identity is gone).
        let wide = Transform { scale_x: 1.5, ..t() };
        let g = stretched((640, 360), (640, 360), Fit::Contain, &wide, Placement::STILL);
        assert_eq!((g.stages.len(), g.picture, g.matte), (2, (960, 360), false));
        // Turned, the stretched picture is what turns: the box of a 960x360 picture.
        let turned = Transform { rotation: 90.0, ..wide };
        let g = stretched((640, 360), (640, 360), Fit::Contain, &turned, Placement::STILL);
        assert_eq!((g.picture, g.layer), ((960, 360), (360, 960)));
        // A side under a pixel keeps one when the zoom times the stretch is tiny, else it is "unset" and keeps the input's.
        let tiny = Transform {
            scale: 0.005,
            scale_x: 0.5,
            ..t()
        };
        assert_eq!(
            stretched((640, 360), (640, 360), Fit::Contain, &tiny, Placement::STILL).picture,
            (1, 1)
        );
        let unset = Transform { scale_x: 0.012, ..t() };
        assert_eq!(
            stretched((60, 40), (60, 40), Fit::Contain, &unset, Placement::STILL).picture,
            (60, 40)
        );
    }

    /// Under a moving zoom (the placement's) a held stretch is a stage of its own; under a keyed zoom that holds, the
    /// zoom's `scale eval=frame` carries it.
    #[test]
    fn a_held_stretch_under_a_keyed_or_placed_zoom() {
        let tf = Transform {
            scale: 0.6,
            scale_y: 0.5,
            ..t()
        };
        let keyed = Placement {
            keyframed: Some(Keyed {
                scale: true,
                rotation: false,
                rotates: false,
                opacity: false,
            }),
            ..Placement::STILL
        };
        let g = stretched((640, 360), (640, 360), Fit::Contain, &tf, keyed);
        assert_eq!(g.picture, (384, 108));
        let placed = Placement {
            keyframed: Some(Keyed::all(false)),
            placed: Some(Placed { zoom: true }),
            ..Placement::STILL
        };
        let g = stretched((640, 360), (640, 360), Fit::Contain, &tf, placed);
        assert_eq!((g.stages.len(), g.picture, g.origin), (2, (640, 180), (0, 0)));
    }

    /// A zoom in under Contain is the fit's own resample (`scale=320*1.25:180*1.25:force_original_aspect_ratio=decrease`),
    /// and the stretch a stage after it: 400x225, then 160x112.
    #[test]
    fn a_folded_fit_takes_the_zoom_and_the_stretch_follows() {
        let tf = Transform {
            scale: 1.25,
            scale_x: 0.4,
            scale_y: 0.5,
            ..t()
        };
        for fit in [Fit::Contain, Fit::Blur] {
            let g = stretched((640, 360), (320, 180), fit, &tf, ordered(FitOrder::Folded, None));
            assert_eq!(g.stages[0].scaled, (400, 225));
            assert_eq!(g.stages[0].keep, Rect::whole(400, 225));
            assert_eq!((g.stages.len(), g.picture), (2, (160, 112)));
            // Fitted, it is the fit to the frame and then one `scale` of the zoom and the stretch.
            let fitted = stretched((640, 360), (320, 180), fit, &tf, Placement::STILL);
            assert_eq!((fitted.stages[0].scaled, fitted.stages[1].scaled), ((320, 180), (160, 112)));
        }
        // Without a stretch the folded fit is one stage.
        let zoomed = Transform { scale: 1.25, ..t() };
        let g = stretched((640, 360), (320, 180), Fit::Contain, &zoomed, ordered(FitOrder::Folded, None));
        assert_eq!((g.stages.len(), g.picture), (1, (400, 225)));
    }

    /// A Cover picture that hangs over the frame is not cut to it before the stretch (`Uncropped`): the 569x320 cover of a
    /// 9:16 frame squashed to a quarter is 142 wide, where cut first it would have been 45.
    #[test]
    fn an_uncropped_cover_picture_is_squashed_whole() {
        let tf = Transform { scale_x: 0.25, ..t() };
        let g = stretched((640, 360), (180, 320), Fit::Cover, &tf, ordered(FitOrder::Uncropped, None));
        assert_eq!((g.stages[0].scaled, g.stages[0].keep), ((569, 320), Rect::whole(569, 320)));
        assert_eq!((g.picture, g.origin), ((142, 320), (18, 0)));
        let cut = stretched((640, 360), (180, 320), Fit::Cover, &tf, Placement::STILL);
        assert_eq!(cut.picture, (45, 320));
        // A zoom is taken in the fit: the cover of 216x384.
        let zoomed = Transform { scale: 1.2, ..tf };
        let g = stretched(
            (640, 360),
            (180, 320),
            Fit::Cover,
            &zoomed,
            ordered(FitOrder::Uncropped, None),
        );
        assert_eq!((g.stages[0].scaled, g.picture), ((683, 384), (170, 384)));
    }

    /// Fitted under Cover, a held stretch is a second `scale` after the crop, so the crop is on the picture's native grid.
    #[test]
    fn a_held_stretch_leaves_the_cover_crop_on_the_native_grid() {
        let tf = Transform { scale_x: 1.5, ..t() };
        let keep = |sub| {
            LayerGeometry::resolve_with((640, 360), (178, 324), Fit::Cover, &tf, sub, Placement::STILL)
                .unwrap()
                .stages[0]
                .keep
                .x
        };
        assert_eq!((keep(Subsampling::NONE), keep(Subsampling::YUV420)), (199, 198));
    }

    /// A stretch that moves is drawn on a frame of its own: the picture and 2 px past it, grown with its greatest
    /// magnification only as far as the canvas shows (`iw+4*ceil(max(0,min(iw*1.5,648)-iw)/4)+4`), stretched about the
    /// frame's centre by this moment's zoom times stretch; the frame is what is turned and overlaid.
    #[test]
    fn a_moving_stretch_is_drawn_on_its_frame() {
        let frame = |x: &[f64], y: &[f64], cap: (u64, u64)| {
            Some(StretchFrame {
                most: (Magnification::of(x), Magnification::of(y)),
                cap,
            })
        };
        let tf = Transform { scale_x: 1.2, ..t() };
        let g = stretched(
            (640, 360),
            (640, 360),
            Fit::Contain,
            &tf,
            ordered(FitOrder::Fitted, frame(&[1.5], &[], (648, 368))),
        );
        let s = g.stretch.expect("a frame");
        assert_eq!((g.stages.len(), g.picture), (1, (640, 360)));
        assert_eq!((s.frame, s.factor, s.size), ((652, 364), (1.2, 1.0), (768.0, 360.0)));
        assert_eq!((g.layer, g.origin), ((652, 364), (-6, -2)));
        let b = g.picture_box();
        assert_eq!((b.cx, b.cy, b.w, b.h), (320.0, 180.0, 768.0, 360.0));
        assert_eq!(g.mask_box(), b);
        // The zoom is the frame's too (no `scale` before it), and the frame is what turns.
        let turned = Transform {
            scale: 0.5,
            rotation: 90.0,
            ..tf
        };
        let g = stretched(
            (640, 360),
            (640, 360),
            Fit::Contain,
            &turned,
            ordered(FitOrder::Fitted, frame(&[0.5, 2.5], &[0.5], (700, 520))),
        );
        let s = g.stretch.unwrap();
        assert_eq!((g.stages.len(), s.frame, s.factor), (1, (704, 364), (0.6, 0.5)));
        assert_eq!(g.rotation.map(|r| r.out), Some((364, 704)));
        // Keyed turns box the frame in a `hypot(iw,ih)` square.
        let keyed = Placement {
            keyframed: Some(Keyed::all(true)),
            ..ordered(FitOrder::Fitted, frame(&[], &[], (648, 368)))
        };
        let g = stretched((640, 360), (640, 360), Fit::Contain, &tf, keyed);
        assert_eq!(
            (g.stretch.unwrap().frame, g.rotation.map(|r| r.out)),
            ((644, 364), Some((740, 740)))
        );
        // Sampled to no stretch at all this moment, it is still drawn on its frame: never the letterboxed identity.
        let g = stretched(
            (640, 360),
            (360, 640),
            Fit::Contain,
            &t(),
            ordered(FitOrder::Fitted, frame(&[3.0], &[], (368, 648))),
        );
        assert!(!g.matte && g.stretch.is_some());
        // An odd picture loses its last row under the frame's margin (360x203 in a 410-row frame: 202 rows drawn), and its
        // mask's frame is the whole picture, half a row lower.
        let tall = Transform { scale_y: 1.6, ..t() };
        let g = stretched(
            (640, 360),
            (360, 640),
            Fit::Contain,
            &tall,
            ordered(FitOrder::Fitted, frame(&[], &[2.0], (368, 648))),
        );
        let s = g.stretch.unwrap();
        assert_eq!((g.picture, s.frame, s.size), ((360, 203), (364, 410), (360.0, 202.0 * 1.6)));
        let (b, m) = (g.picture_box(), g.mask_box());
        assert!((m.cy - b.cy - 0.8).abs() < 1e-9 && (m.h - 203.0 * 1.6).abs() < 1e-9 && m.cx == b.cx);
        // An odd width (101x180): the last column is covered, so the drawn picture is 100 columns wide and the mask's
        // frame the whole 101, half a column (times the factor) to the right; turned, along the picture's own axis.
        let narrow = Transform { scale_x: 1.3, ..t() };
        let g = stretched(
            (180, 320),
            (320, 180),
            Fit::Contain,
            &narrow,
            ordered(FitOrder::Fitted, frame(&[2.6], &[], (328, 188))),
        );
        let (b, m) = (g.picture_box(), g.mask_box());
        assert_eq!((g.picture, b.w), ((101, 180), 130.0));
        assert!((m.cx - b.cx - 0.65).abs() < 1e-9 && (m.w - 131.3).abs() < 1e-9 && m.cy == b.cy && m.h == b.h);
        let turned = Transform {
            rotation: 90.0,
            ..narrow
        };
        let g = stretched(
            (180, 320),
            (320, 180),
            Fit::Contain,
            &turned,
            ordered(FitOrder::Fitted, frame(&[2.6], &[], (188, 328))),
        );
        let (b, m) = (g.picture_box(), g.mask_box());
        assert!((m.cy - b.cy - 0.65).abs() < 1e-9 && (m.cx - b.cx).abs() < 1e-9, "{b:?} {m:?}");
    }

    /// The frame grows only on an axis whose factors' product passes 1, and only to the cap; a factor of one is left out.
    #[test]
    fn a_frames_side_is_the_pads_arithmetic() {
        let m = Magnification::of(&[1.0, 2.5, 1.0]);
        assert_eq!(m.factors(), &[2.5]);
        assert_eq!(m.frame_side(320, 2087), 320 + 480 + 4);
        assert_eq!(m.frame_side(1920, 2087), 1920 + 168 + 4);
        assert_eq!(Magnification::of(&[0.5, 1.5]).frame_side(320, 10_000), 324);
        assert_eq!(Magnification::NONE.frame_side(203, 10_000), 207);
        // Past the most factors a clip can have, the rest are folded into the last.
        let many: Vec<f64> = (0..Magnification::MAX + 3).map(|_| 1.1).collect();
        assert_eq!(Magnification::of(&many).factors().len(), Magnification::MAX);
    }
}

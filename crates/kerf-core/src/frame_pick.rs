//! Which frame of its source a layer shows: [`Pick`], and [`fps_pick`], the export's own
//! choice reproduced.
//!
//! A still asks for the first frame at or after a time (`-ss`), and that is what
//! [`Pick::AtOrAfter`] says. The export asks nothing of the sort: it puts every source
//! frame on the timeline (`trim`, `setpts`) and lets the `fps` filter pick, per output
//! frame, **the last frame whose rounded slot is not after it**. That is not "the frame
//! containing the time" (wrong for reverse, speed != 1 and any phase of half a frame or
//! more), and it is decided by integer arithmetic, so [`fps_pick`] does the arithmetic
//! rather than a formula for it:
//!
//! 1. `-ss S` shifts the file's timestamps by `S` (plus the container's start), in
//!    microseconds rescaled to the stream's ticks, **rounded to nearest**; the frames left
//!    of the shift are dropped. A head-padded proxy opened without a seek then drops its
//!    clone of the first frame (`trim=start_frame=1`). A window that starts inside a
//!    late-starting source's lead is not seeked at all (`clip_seek`).
//! 2. `trim=start:end` keeps the window, both ends truncated to whole microseconds as
//!    `av_parse_time` reads the printed number, then rescaled to ticks and rounded.
//! 3. `reverse` outputs the kept frames last first **with the timestamps in forward order**
//!    (so a constant rate is mirrored over the window, and a variable one is not).
//! 4. `setpts=(PTS-STARTPTS)/speed+start/TB` evaluates in doubles over ticks of the stream's
//!    time base and **truncates** to a tick (`D2TS` is an `(int64_t)` cast, not a rounding).
//!    For a window inside a late-starting source's lead `start` is `(start+delay)`, the
//!    clip's start plus its `picture_delay`.
//! 5. `fps` rescales that to its own ticks, `1/fps`, rounded half away from zero: the
//!    **slot** of a frame. Output frame `k` is the last frame whose slot is `<= k`. There is
//!    none before the first frame's slot, and none from the **end** on: the stream ends where
//!    the frame `trim` dropped (the first one past the window) would have landed, retimed and
//!    rounded the same way, or, for a window that runs to the end of the file, the last
//!    frame's own **duration** past the last frame (not the gap before it: a matroska
//!    clip's gaps alternate 33 and 34 ms and its last frame lasts 33). From there
//!    `overlay=eof_action=pass` shows nothing under it. That end is what holds a slowed clip's last frame for its whole share of the
//!    window, and what drops the last frame of a sped-up or reversed one whose slot lies past
//!    it: at a clip's closing edge **the clip is drawn or not by this rule**, not by the
//!    overlay's `enable`. From FFmpeg 9.1 one stream is not dropped: one that ends on the very slot it starts
//!    on still puts that frame out ([`FpsPick::keeps_eof_frame`]).
//!
//! **A clip whose chain pins its `fps`** (`fps=fps=R:start_time=S`: a moving zoom or position, a keyed crop, a moving
//! still: [`FpsPick::pinned`]) is another rounding. With `start_time` the filter rounds each input time **relative to
//! the start** — `slot = round_us(S, fps) + round((pts - round_us(S, tb)) * rate)`, both offsets rounded half away from
//! zero from the whole microseconds `S` truncates to — which is not `round(pts * rate)` wherever the two
//! roundings fall on different sides of a tie (a 30 fps clip at 24, 25, 48, 50 or 12 fps; a start that is not on a
//! tick of the stream). The first frame is also shown from the offset on, whatever its own slot (`next_pts` starts
//! there, and a frame is put out for each slot from it), and the stream's **end** is not offset at all (`update_eof_pts`
//! rounds the status's pts on its own).
//!
//! The time base matters — `start/TB` truncates to a tick, which turns the exact tie of a
//! frame-aligned clip at speed 2 (a source frame precisely half a slot away) into one side
//! or the other — so a [`SourceFrames`] carries it. What the rule leaves out is the part of
//! the real time outside [`SourceFrames`]: the pick says which of the frames it was *given*,
//! and the caller (a decoder with an index) gives it the ones near the window. It was found
//! by rendering clips whose frames number themselves and is held to them on FFmpeg 6.1 and
//! 9.0 (`engine/cli/picked.rs`): speeds 0.5 to 4, forward and reverse, every phase of the
//! output grid, NTSC rates, a seek off the grid, other time bases, a variable rate, a window
//! to the end of the file and of a single frame.
//!
//! **A still image is a stream like any other**: the export reads it as `-loop 1 -framerate
//! <fps> -t <end>`, so it is a run of frames `0, 1, 2, ...` on a `1/<fps>` time base cut off
//! by `-t` (an automatic `trim` ahead of the chain's own, and a frame past the cut that is the
//! one that ended it), with no seek and the chain's own `trim` absolute — a still cut from
//! `source_in` 0.25 starts on the first frame at or after a quarter second. [`FpsPick::image`]
//! says so, and [`fps_pick`] makes that run up itself (it needs no [`SourceFrames`]), so a
//! still's closing edge is decided by the same rule as a video's: it is *not* always drawn on
//! the frame its window closes on.
//!
//! Pure: no I/O.

use crate::clip_timing::{clip_seek, end_frame, parse_micros, parse_micros_text, picture_delay, Rational};
use crate::engine::{export_seek_arg, seek_arg};

/// The frames of one decoded file as ffprobe or `showinfo` state them.
#[derive(Debug, Clone, Copy)]
pub struct SourceFrames<'a> {
    /// Presentation timestamps in stream ticks, ascending (presentation order).
    pub pts: &'a [i64],
    /// Seconds per tick, `num / den` (`1/90000`, `1001/30000`).
    pub time_base: Rational,
    /// The container's start time in microseconds (`0` for nearly every file): `-ss` is
    /// relative to it. Timestamps that are already relative to the start (`showinfo` under
    /// `-copyts -start_at_zero`) are given with `0`.
    pub start_us: i64,
    /// The last frame's own duration in ticks (ffprobe's frame `duration`, `showinfo`'s
    /// `duration:`): where a window that runs to the end of the file ends. `0` when unknown,
    /// and the last gap between frames stands in.
    pub last_duration: i64,
}

impl SourceFrames<'static> {
    /// No frames: what a still image's pick is given (it makes its own up).
    pub const NONE: Self = Self {
        pts: &[],
        time_base: Rational { num: 1, den: 1 },
        start_us: 0,
        last_duration: 0,
    };
}

/// Which frame of its decoded file a layer shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pick {
    /// The first frame at or after a source time: what `-ss` returns, and the still's pick.
    /// Also `0.0` for a still image in a still plan, which has the one frame (a Motion plan
    /// gives it an [`FpsPick`] with `image` set).
    AtOrAfter(f64),
    /// The last frame before a source time: the frame preceding [`Pick::AtOrAfter`]'s.
    Before(f64),
    /// What the export draws at an output frame: the `fps` filter's pick.
    Fps(FpsPick),
}

/// Everything the export's `fps` pick of one clip at one output frame depends on besides the
/// frames themselves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpsPick {
    /// The clip's speed magnitude.
    pub speed: f64,
    /// Played backwards.
    pub reverse: bool,
    /// The source window the chain trims (`picture_window`: tail included, read on past the
    /// clip's end): its start is also the input-side seek (`clip_seek`).
    pub window: (f64, f64),
    /// The clip's `timeline_start`.
    pub start: f64,
    /// Where the clip's picture ends on the timeline, tail included (`ClipTiming::window`): the
    /// chain cuts its stream at the first output frame at or after it (`end_frame`).
    pub end: f64,
    /// The output frame.
    pub frame: u64,
    /// The rate as the clip's `fps=` filter parses it (`PlanCanvas::pick_fps`).
    pub fps: Rational,
    /// The input is a head-padded proxy read without a seek: its first frame is the pad's
    /// clone, which the chain drops.
    pub drop_first: bool,
    /// Seconds between the start of the file and its first picture (`ClipFx::lead`): a window
    /// that starts inside it is not seeked, and its first frame plays `picture_delay` into
    /// the clip.
    pub lead: f64,
    /// A still image, read as `-loop 1 -framerate <this>`: the frames are made up (see the
    /// [module](self)) and the chain does not seek. This is the `color=r=` parse of the
    /// delivery rate (`PlanCanvas::fps`), which `-framerate` shares.
    pub image: Option<Rational>,
    /// The chain pins its `fps` to the clip's start (`fps=...:start_time=S`, `S` the clip's start plus the
    /// [`picture_delay`] of a late first picture): a moving zoom or position (the placement), a keyed crop and a
    /// moving still. See the [module](self).
    pub pinned: bool,
    /// This ffmpeg's `fps` puts out a frame for a stream that ends on the slot it starts on, unless its last frame
    /// ends at or before the pinned start (FFmpeg 9.1, `vf_fps.c`'s `first_output_due`; the builds before drop
    /// it). Measured, `engine::fps_keeps_eof_frame`; `None` where it could not be, which is read as the builds
    /// before until [`Pick::undecided`] says the frame depends on it.
    pub keeps_eof_frame: Option<bool>,
}

impl Pick {
    /// The index in `src` of the frame this picks, or `None` for no frame (before the first,
    /// past the last, or — for [`Pick::Fps`] — a slot the clip's stream does not fill). A
    /// still image's [`FpsPick`] ignores `src` and answers `Some(0)` for every frame it draws:
    /// the one frame its loop shows.
    pub fn select(&self, src: &SourceFrames) -> Option<usize> {
        match *self {
            Pick::AtOrAfter(t) => {
                let at = src.pts.partition_point(|&p| p < still_shift(t, src));
                (at < src.pts.len()).then_some(at)
            }
            Pick::Before(t) => src.pts.partition_point(|&p| p < still_shift(t, src)).checked_sub(1),
            Pick::Fps(p) => fps_pick(&p, src),
        }
    }
}

/// `av_rescale_rnd(a, b, c, AV_ROUND_NEAR_INF)` for `c > 0`: `a * b / c`, halves away from zero.
pub(crate) fn rescale_near(a: i128, b: i128, c: i128) -> i128 {
    let n = a * b;
    if n >= 0 {
        (n + c / 2) / c
    } else {
        -((-n + c / 2) / c)
    }
}

/// Microseconds to ticks of a time base (`av_rescale_q` from `1/1000000`).
fn ticks(us: i64, tb: Rational) -> i64 {
    ticks_wide(i128::from(us), tb)
}

/// [`ticks`] of a count of microseconds that may be more than an `i64` holds (a seek and the container's start, summed).
fn ticks_wide(us: i128, tb: Rational) -> i64 {
    clamp(rescale_near(us, i128::from(tb.den), 1_000_000 * i128::from(tb.num)))
}

/// Where a seek to `micros` leaves the file's own timestamps: the tick that becomes zero. (The sum is exact, in the wider
/// integer: a seek that saturates and a start of the container past it are not a wrapped tick.)
fn seek_shift(micros: i64, tb: Rational, start_us: i64) -> i64 {
    ticks_wide(i128::from(micros) + i128::from(start_us), tb)
}

/// The tick the still's `-ss {:.6}` of `seconds` becomes on a stream of `time_base` whose
/// timestamps are relative to the container's start (`showinfo` under `-copyts
/// -start_at_zero`): the first frame `-ss` returns is the first whose pts is at or after it.
/// What a frame source keys a [`Pick::AtOrAfter`] by once it knows the stream's time base.
pub fn seek_ticks(seconds: f64, time_base: Rational) -> i64 {
    seek_shift(parse_micros_text(&seek_arg(seconds)), time_base, 0)
}

/// The shift of the still's `-ss {:.6}`.
fn still_shift(seconds: f64, src: &SourceFrames) -> i64 {
    seek_shift(parse_micros_text(&seek_arg(seconds)), src.time_base, src.start_us)
}

/// The frames a pick is made over: a file's, or the run a still image's loop makes up.
enum Frames<'a> {
    File(&'a SourceFrames<'a>),
    /// `len` frames, pts `0..len`, on `time_base` — the last of them is the one `-t` cut at.
    Still {
        len: usize,
        time_base: Rational,
    },
}

impl Frames<'_> {
    fn len(&self) -> usize {
        match self {
            Frames::File(f) => f.pts.len(),
            Frames::Still { len, .. } => *len,
        }
    }

    fn pts(&self, i: usize) -> i64 {
        match self {
            Frames::File(f) => f.pts[i],
            Frames::Still { .. } => i as i64,
        }
    }

    fn time_base(&self) -> Rational {
        match self {
            Frames::File(f) => f.time_base,
            Frames::Still { time_base, .. } => *time_base,
        }
    }

    fn start_us(&self) -> i64 {
        match self {
            Frames::File(f) => f.start_us,
            Frames::Still { .. } => 0,
        }
    }

    /// The first index whose pts is not `before`.
    fn partition(&self, before: impl Fn(i64) -> bool) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if before(self.pts(mid)) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// How long the last frame lasts, in ticks: its own duration if known, else the gap
    /// before it, else a tick.
    fn last_duration(&self) -> i64 {
        match self {
            Frames::File(f) if f.last_duration > 0 => f.last_duration,
            Frames::File(f) if f.pts.len() >= 2 => diff(f.pts[f.pts.len() - 1], f.pts[f.pts.len() - 2]),
            _ => 1,
        }
    }
}

/// `a - b` in ticks, at the end of the integers rather than past it (`checked_sub`: a debug build panics on the overflow, a
/// release one wraps to a tick of the other end of time). Every difference and sum of timestamps in this module goes through
/// this or [`sum`] (or the wider integer of [`rescale_near`]), so that none can wrap or panic and, where nothing overflows, none
/// differs from the plain operator.
fn diff(a: i64, b: i64) -> i64 {
    a.checked_sub(b).unwrap_or(if b > 0 { i64::MIN } else { i64::MAX })
}

/// `a + b` in ticks, at the end of the integers rather than past it (see [`diff`]).
fn sum(a: i64, b: i64) -> i64 {
    a.saturating_add(b)
}

/// `ticks` as an `i64`, at the end of the integers when it is more than one holds.
fn clamp(ticks: i128) -> i64 {
    i64::try_from(ticks).unwrap_or(if ticks < 0 { i64::MIN } else { i64::MAX })
}

/// What the chain does with one clip's frames, up to the `fps` filter's output.
struct Run {
    /// The frames the chain keeps, as a range of indices into the file's.
    kept: std::ops::Range<usize>,
    /// The tick the seek makes zero: a file timestamp less this is the chain's own.
    shift: i64,
    /// `setpts`'s `STARTPTS` (the first kept frame, relative to the seek) and `start / TB`.
    first: i64,
    offset: f64,
    speed: f64,
    /// The speed is 1: the chain divides by nothing.
    unit: bool,
    time_base: Rational,
    fps: Rational,
    /// `fps`'s `start_time` offsets, `(in_pts_off, out_pts_off)`, when the chain pins it.
    pin: Option<(i64, i64)>,
    /// The slot the stream ends at: where the end of the trimmed window lands, retimed, or the
    /// chain's cut at the clip's end ([`end_frame`]), whichever is first. No output frame is at
    /// or past it.
    end: i64,
}

impl Run {
    /// `setpts`'s result for the frame at `rel` ticks (relative to the seek): in doubles, truncated
    /// (`D2TS` is an `(int64_t)` cast).
    fn stamp(&self, rel: i64) -> i64 {
        let d = diff(rel, self.first) as f64;
        let t = if self.unit {
            d + self.offset
        } else {
            d / self.speed + self.offset
        };
        t.trunc() as i64
    }

    /// `fps`'s rounding of `ticks` of the stream's time base to its own ticks, half away from zero.
    fn to_slots(&self, ticks: i64) -> i64 {
        let (tb, fps) = (self.time_base, self.fps);
        clamp(rescale_near(
            i128::from(ticks),
            i128::from(tb.num) * i128::from(fps.num),
            i128::from(tb.den) * i128::from(fps.den),
        ))
    }

    /// The slot of the frame at `rel` ticks (relative to the seek): `setpts`, then `fps`'s rounding to its own
    /// ticks — relative to the pinned start when the chain pins it (`out_off + round(pts - in_off)`).
    fn slot(&self, rel: i64) -> i64 {
        let t = self.stamp(rel);
        match self.pin {
            // (Checked: a start past about 1e12 seconds pins `in_off` at the end of the integers, and the difference and
            // the sum of two of those is no slot of any frame, only a number that must not wrap or panic.)
            Some((in_off, out_off)) => match self.to_slots(diff(t, in_off)).checked_add(out_off) {
                Some(slot) => slot,
                None if out_off < 0 => i64::MIN,
                None => i64::MAX,
            },
            None => self.to_slots(t),
        }
    }

    /// The slot of the frame at `rel` ticks as the stream's **end** reads it: `fps` rounds the status's pts on its
    /// own (`update_eof_pts`), with no offset, pinned or not.
    fn end_slot(&self, rel: i64) -> i64 {
        self.to_slots(self.stamp(rel))
    }

    /// The first output frame: the pinned start, else the first frame's own slot. (A pinned `fps` shows its first frame
    /// from `out_off` on, whatever that frame's slot.)
    fn first_slot(&self, first_frame_rel: i64) -> i64 {
        match self.pin {
            Some((_, out_off)) => out_off,
            None => self.slot(first_frame_rel),
        }
    }
}

/// Which frames of the file the chain keeps (`from..to`, indices into the file's frames) and
/// the tick the seek makes zero.
struct Window {
    shift: i64,
    from: usize,
    to: usize,
}

fn window(pick: &FpsPick, frames: &Frames) -> Window {
    let tb = frames.time_base();
    // A still image is never seeked (its trim is absolute).
    let seek = if pick.image.is_some() {
        0.0
    } else {
        clip_seek(pick.window.0, pick.lead)
    };
    let shift = seek_shift(
        if seek > 0.0 {
            parse_micros_text(&export_seek_arg(seek))
        } else {
            0
        },
        tb,
        frames.start_us(),
    );
    // What the chain's `trim` keeps, in ticks relative to the seek: `[lo, hi)`.
    let lo = ticks(parse_micros(pick.window.0 - seek), tb);
    let hi = ticks(parse_micros(pick.window.1 - seek), tb);
    let len = frames.len();
    // The accurate seek drops what is left of it; the pad's clone goes next.
    let mut from = if seek > 0.0 {
        frames.partition(|p| diff(p, shift) < 0)
    } else {
        0
    };
    if pick.drop_first {
        from += 1;
    }
    let from = from.max(frames.partition(|p| diff(p, shift) < lo)).min(len);
    let to = frames.partition(|p| diff(p, shift) < hi);
    Window { shift, from, to }
}

fn run(pick: &FpsPick, frames: &Frames) -> Option<Run> {
    if !(pick.speed > 0.0 && pick.speed.is_finite()) {
        return None;
    }
    let tb = frames.time_base();
    let Window { shift, from, to } = window(pick, frames);
    if from >= to {
        return None;
    }
    let len = frames.len();
    // The stream ends where the frame that ended it would have been: the first frame past the
    // trim, or, when the file ends first, the last frame's own duration past the last frame.
    let beyond = if to < len {
        diff(frames.pts(to), shift)
    } else {
        sum(diff(frames.pts(len - 1), shift), frames.last_duration())
    };
    let mut run = Run {
        kept: from..to,
        shift,
        first: diff(frames.pts(from), shift),
        offset: start(pick) / (f64::from(tb.num) / f64::from(tb.den)),
        speed: pick.speed,
        unit: (pick.speed - 1.0).abs() < 1e-9,
        time_base: tb,
        fps: pick.fps,
        pin: None,
        end: 0,
    };
    if pick.pinned {
        // `first_pts = start_time * AV_TIME_BASE`, truncated to whole microseconds, rescaled to each side's ticks.
        let micros = (start(pick) * 1e6) as i64;
        // (Clamped: a start whose microseconds fill an `i64`, in a finer time base, is more ticks than an `i64` holds.)
        let to = |num: i128, den: i128| clamp(rescale_near(i128::from(micros), num, den));
        run.pin = Some((
            to(i128::from(tb.den), 1_000_000 * i128::from(tb.num)),
            to(i128::from(pick.fps.num), 1_000_000 * i128::from(pick.fps.den)),
        ));
    }
    // The status ends the stream at `end_slot`, unoffset; the last frame's own slot, which a pinned `fps` has offset, can
    // lie past it (the filter acknowledges the status only with one frame left buffered, so the frame before the last
    // is put out until the last one's slot has come, and that one ends the stream). An unpinned frame's slot never does.
    let last_rel = diff(frames.pts(to - 1), shift);
    let (last, status) = (run.slot(last_rel), run.end_slot(beyond));
    let mut end = status.max(last);
    // A stream that ends on the slot it starts on (every frame of it in that one slot) is empty, but from FFmpeg 9.1:
    // there the filter still puts the last of them out, unless it ends at or before the pinned start.
    let first = run.first_slot(run.first);
    if pick.keeps_eof_frame == Some(true) && status == first && last == first {
        let trimmed = run
            .pin
            .is_some_and(|(in_off, _)| run.stamp(last_rel) < in_off && run.stamp(beyond) <= in_off);
        if !trimmed {
            end = first.saturating_add(1);
        }
    }
    run.end = end.min(end_frame(pick.end, pick.fps));
    Some(run)
}

/// The `start` of `setpts=...+start/TB`: the clip's, or that plus the [`picture_delay`] of a
/// window that starts inside a late-starting source's lead, added in the same order the graph
/// spells it (`(start+delay)`).
fn start(pick: &FpsPick) -> f64 {
    match picture_delay(pick.window.0, pick.lead, pick.speed, pick.reverse) {
        d if d > 0.0 => pick.start + d,
        _ => pick.start,
    }
}

/// How many of `n` frames have a slot at or before `k` (slots never decrease): the last of
/// them is the one shown at output frame `k`.
fn slots_through(n: usize, k: i64, slot: impl Fn(usize) -> i64) -> usize {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if slot(mid) <= k {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The frame the export's `fps` filter shows at `pick.frame`, as an index into `src`
/// (see the [module](self) for the chain it reproduces); `None` where the clip's stream
/// has no frame for that slot, which is how a clip is **not drawn** on the frame at its
/// closing edge (an equal-rate source has no slot there; a slower one can).
///
/// Binary searches only: `O(log n)` in the frames of the file, whatever the window.
pub fn fps_pick(pick: &FpsPick, src: &SourceFrames) -> Option<usize> {
    let frames = frames_of(pick, src);
    let run = run(pick, &frames)?;
    match place(pick, &frames, &run) {
        // A still has one picture, whichever of its copies it is.
        Placed::At(i) => Some(if pick.image.is_some() { 0 } else { i }),
        Placed::Early | Placed::Late => None,
    }
}

/// The slots a clip's stream fills, `(first, end)`: the slot of its first frame and the slot the
/// stream ends at (no output frame is at or past it), or `None` for a clip with no stream. What a
/// run that picks the clip up part-way (an export in parts, restarting a still at a cut) has to
/// reproduce: [`fps_pick`] is `Some` for exactly the output frames in `first..end`.
pub fn fps_span(pick: &FpsPick, src: &SourceFrames) -> Option<(i64, i64)> {
    let frames = frames_of(pick, src);
    let run = run(pick, &frames)?;
    let first = run.first_slot(diff(frames.pts(run.kept.start), run.shift));
    Some((first, run.end))
}

/// The frames a pick is made over: `src`, or, for a still image, its loop: `-t` keeps the frames
/// before `end` (at least one), and the next one is the frame that ended the input.
fn frames_of<'a>(pick: &FpsPick, src: &'a SourceFrames<'a>) -> Frames<'a> {
    match pick.image {
        Some(rate) => {
            let time_base = Rational {
                num: rate.den,
                den: rate.num,
            };
            let secs = pick.window.1.max(f64::from(rate.den) / f64::from(rate.num));
            Frames::Still {
                len: usize::try_from(ticks(parse_micros(secs), time_base)).unwrap_or(0) + 1,
                time_base,
            }
        }
        None => Frames::File(src),
    }
}

/// How many frames the clip's chain has passed on from its `fps` filter before output frame
/// `pick.frame`: the frame's index in the clip's own output, counted from the first frame's slot
/// (`fps` puts out a frame for every slot from there on). What a filter after `fps` that keeps a
/// count across frames (`vignette`'s dither) has seen of the clip. `None` before the first frame's
/// slot, and where the pick has no stream (a speed that is not a positive number).
fn fps_output_index(pick: &FpsPick, src: &SourceFrames) -> Option<u64> {
    let frames = frames_of(pick, src);
    let run = run(pick, &frames)?;
    let first = run.first_slot(diff(frames.pts(run.kept.start), run.shift));
    let k = i64::try_from(pick.frame).ok()?;
    u64::try_from(k.checked_sub(first)?).ok()
}

/// Where an output frame falls in a run's stream.
enum Placed {
    /// Before the first frame's slot.
    Early,
    /// From the end of the stream on.
    Late,
    /// On this frame (an index into the file's).
    At(usize),
}

fn place(pick: &FpsPick, frames: &Frames, run: &Run) -> Placed {
    let Ok(k) = i64::try_from(pick.frame) else {
        return Placed::Late;
    };
    let n = run.kept.len();
    let slot = |j: usize| run.slot(diff(frames.pts(run.kept.start + j), run.shift));
    // Output order is file order, or the reverse of it carrying the forward timestamps.
    if k < run.first_slot(diff(frames.pts(run.kept.start), run.shift)) {
        return Placed::Early;
    }
    if k >= run.end {
        return Placed::Late;
    }
    // (A pinned `fps` shows the first frame from its start on, even where that frame's own slot is later.)
    let j = slots_through(n, k, slot).max(1) - 1;
    Placed::At(run.kept.start + if pick.reverse { n - 1 - j } else { j })
}

/// How far a streaming cursor has got with a pick: see [`Pick::progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickProgress {
    /// The frames read so far cannot decide it. Read at least one more frame (the
    /// lookahead that shows no later frame belongs to this output frame, or the first
    /// frame past the window), or, when the file has no more, say so (`eof`).
    NeedMore,
    /// A `Before` pick whose answer lies before the **first** frame read: the run began at
    /// or after the time asked for. If it began at the start of the file the answer is
    /// "nothing" ([`Pick::select`] says `None`); otherwise the frame is there, and only a
    /// run started earlier can read it. The cursor knows which; this does not.
    NeedEarlier,
    /// Decided, and final: reading on cannot change it.
    Ready {
        /// The frame shown, an index into the frames read (`None`: nothing is drawn).
        shown: Option<usize>,
        /// The first frame whose **pixels** are still needed: everything before it can be
        /// dropped, and a cursor that keeps `keep_from..` holds the shown frame and the
        /// lookahead. A forward pick needs its own frame onwards; a reverse one its whole
        /// window (it is played backwards); a clip whose first slot has not come needs the
        /// first frame of its window; a clip that is over, nothing (the number of frames
        /// read). Only pixels are dropped: the **timestamps** stay, as indices are positions
        /// in the whole run.
        keep_from: usize,
    },
}

impl Pick {
    /// What a streaming cursor still needs to answer this pick, over the frames it has
    /// **read so far** (`read`: a run's `showinfo` timestamps in order, `start_us = 0` since
    /// they are already relative to the container's start). The reference is
    /// [`Pick::select`] over the whole file: whenever this says [`PickProgress::Ready`], the
    /// answer is `select`'s, and it says so as soon as it can — one frame past the shown one
    /// (the **lookahead**: slots never decrease, so the last frame at or before the output
    /// frame is known only when a later one is not) or at the window's end, whichever is first.
    ///
    /// What a cursor must have read, per kind of pick:
    /// * `AtOrAfter` / `Before`: the first frame at or after the time.
    /// * `Fps`, forward: `STARTPTS` (the window's first frame), the shown frame, one frame of
    ///   lookahead — and, where the window runs out first, the first frame past the window,
    ///   or the end of the file, whose `last_duration` (the last frame's own duration, valid
    ///   only when `eof`) fixes where the stream ends (finding 17 of the design note).
    /// * `Fps`, reverse: **every** frame of the window and the one past it (or the end of the
    ///   file): the forward timestamps are re-stamped onto the reversed frames, and `STARTPTS`
    ///   is the first of them.
    /// * a still image: its one frame — the rest is made up.
    ///
    /// `read` must start where the pick needs it: a run begun with the clip's own seek
    /// ([`FpsPick::seek`]) or earlier. A frame before the first one read is not there, so
    /// `Before` of a time the first frame is past answers [`PickProgress::NeedEarlier`].
    pub fn progress(&self, read: &SourceFrames, eof: bool) -> PickProgress {
        let len = read.pts.len();
        let ready = |shown, keep_from| PickProgress::Ready { shown, keep_from };
        match *self {
            Pick::AtOrAfter(t) => {
                let at = read.pts.partition_point(|&p| p < still_shift(t, read));
                match (at < len, eof) {
                    (true, _) => ready(Some(at), at),
                    (false, true) => ready(None, len),
                    (false, false) => PickProgress::NeedMore,
                }
            }
            Pick::Before(t) => {
                let at = read.pts.partition_point(|&p| p < still_shift(t, read));
                if at == 0 && len > 0 {
                    PickProgress::NeedEarlier
                } else if at < len || eof {
                    ready(at.checked_sub(1), at.saturating_sub(1))
                } else {
                    PickProgress::NeedMore
                }
            }
            Pick::Fps(p) => fps_progress(&p, read, eof),
        }
    }

    /// Whether the frame this picks over `read` depends on [`FpsPick::keeps_eof_frame`], and that is not known.
    pub fn undecided(&self, read: &SourceFrames) -> bool {
        let Pick::Fps(p) = *self else { return false };
        let picked = |keeps| {
            fps_pick(
                &FpsPick {
                    keeps_eof_frame: Some(keeps),
                    ..p
                },
                read,
            )
        };
        p.keeps_eof_frame.is_none() && picked(true) != picked(false)
    }

    /// How many frames of the clip the layer's chain has passed on before the one this pick shows,
    /// over the frames `read` (a cursor's, or the file's): for an export frame ([`Pick::Fps`]) its
    /// index in the clip's `fps` output, counted from the slot of the window's first frame, which
    /// `read` must hold (a cursor reads it before anything is decided, `STARTPTS`); for a still's
    /// pick 0, as the still graph runs the one frame it shows through the chain. `None` where the
    /// clip has put out nothing by then (no frame is shown).
    pub fn output_index(&self, read: &SourceFrames) -> Option<u64> {
        match self {
            Pick::AtOrAfter(_) | Pick::Before(_) => Some(0),
            Pick::Fps(p) => fps_output_index(p, read),
        }
    }
}

fn fps_progress(pick: &FpsPick, read: &SourceFrames, eof: bool) -> PickProgress {
    let len = read.pts.len();
    let ready = |shown, keep_from| PickProgress::Ready { shown, keep_from };
    if pick.image.is_some() {
        // Asked before it starts (its overlay opens a frame early), it keeps its one frame.
        let frames = frames_of(pick, read);
        return match run(pick, &frames).map(|r| place(pick, &frames, &r)) {
            None | Some(Placed::Late) => ready(None, len),
            Some(Placed::Early) => ready(None, 0),
            Some(Placed::At(_)) if len > 0 => ready(Some(0), 0),
            Some(Placed::At(_)) if eof => ready(None, 0),
            Some(Placed::At(_)) => PickProgress::NeedMore,
        };
    }
    if !(pick.speed > 0.0 && pick.speed.is_finite()) {
        return ready(None, len);
    }
    let frames = Frames::File(read);
    let w = window(pick, &frames);
    // The window is complete once a frame at or past its end has been read, or the file ended.
    let complete = w.to < len || eof;
    if !complete && (w.from >= len || pick.reverse) {
        return PickProgress::NeedMore;
    }
    let Some(run) = run(pick, &frames) else {
        return ready(None, len);
    };
    let first = run.kept.start;
    match place(pick, &frames, &run) {
        Placed::Early => ready(None, first),
        Placed::Late if complete => ready(None, len),
        Placed::At(i) if complete => ready(Some(i), if pick.reverse { first } else { i }),
        // A forward stream still open: the shown frame is final only with a frame after it.
        Placed::At(i) if i + 1 < len => ready(Some(i), i),
        Placed::At(_) | Placed::Late => PickProgress::NeedMore,
    }
}

impl FpsPick {
    /// The `-ss` the clip's input is opened with, in seconds: where a run that serves this pick
    /// must begin (`None` for a still image, which is never seeked).
    pub fn seek(&self) -> Option<f64> {
        self.image.is_none().then(|| clip_seek(self.window.0, self.lead))
    }

    /// The text of that `-ss` as the export spells it ([`export_seek_arg`], which FFmpeg
    /// truncates to whole microseconds — not the still's `{:.6}`), or `None` where the export
    /// passes none: a still image, and a window that starts at the head of the file.
    pub fn seek_arg(&self) -> Option<String> {
        self.seek().filter(|&s| s > 0.0).map(export_seek_arg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TB10: Rational = Rational { num: 1, den: 10_240 };

    /// `n` frames of a constant `fps` clip in a 1/10240 time base: pts `1024 * i` at 10 fps.
    fn frames(n: usize, step: i64) -> Vec<i64> {
        (0..n as i64).map(|i| i * step).collect()
    }

    fn pick(window: (f64, f64), start: f64, speed: f64, reverse: bool, fps: (u32, u32), k: u64) -> FpsPick {
        FpsPick {
            speed,
            reverse,
            window,
            start,
            end: f64::INFINITY,
            frame: k,
            fps: Rational::new(fps.0, fps.1).unwrap(),
            drop_first: false,
            lead: 0.0,
            image: None,
            pinned: false,
            keeps_eof_frame: Some(false),
        }
    }

    fn shown(pts: &[i64], p: &FpsPick) -> Vec<Option<usize>> {
        let src = SourceFrames {
            pts,
            time_base: TB10,
            start_us: 0,
            last_duration: 0,
        };
        (0..16).map(|k| fps_pick(&FpsPick { frame: k, ..*p }, &src)).collect()
    }

    /// `vf_fps.c`'s state machine, step by step (`config_props`, `read_frame`, `write_frame`, `update_eof_pts`), over frames
    /// already stamped by `setpts` (`stamps`, in the input's time base `tb`): what each output tick shows, as an index
    /// into `stamps`, from the first tick put out through the last. No offsets unless `start_us` (the whole microseconds
    /// `start_time * 1e6` truncates to) is given: `next_pts` starts at the first frame's slot then. `keeps` is FFmpeg 9.1's
    /// `first_output_due`.
    fn simulate_fps(
        stamps: &[i64],
        tb: Rational,
        fps: Rational,
        start_us: Option<i64>,
        status: i64,
        keeps: bool,
    ) -> (i64, Vec<usize>) {
        let near = |a: i64, b: i128, c: i128| rescale_near(i128::from(a), b, c) as i64;
        let (to_out, to_us) = (
            |a: i64| {
                near(
                    a,
                    i128::from(tb.num) * i128::from(fps.num),
                    i128::from(tb.den) * i128::from(fps.den),
                )
            },
            |a: i64| near(a, i128::from(tb.den), 1_000_000 * i128::from(tb.num)),
        );
        let _ = to_us;
        let (in_off, out_off) = match start_us {
            Some(us) => (
                near(us, i128::from(tb.den), 1_000_000 * i128::from(tb.num)),
                near(us, i128::from(fps.num), 1_000_000 * i128::from(fps.den)),
            ),
            None => (0, 0),
        };
        let slots: Vec<i64> = stamps.iter().map(|&p| out_off + to_out(p - in_off)).collect();
        // (No `eof_action=pass`: the status is rounded like any frame, and carries no offsets.)
        let status_pts = to_out(status);
        let trimmed = start_us.is_some() && stamps[stamps.len() - 1] < in_off && status <= in_off;
        let mut next = if start_us.is_some() { out_off } else { slots[0] };
        let first = next;
        let (mut cur, mut out) = (0usize, Vec::new());
        loop {
            let last = cur + 1 == slots.len();
            if !last && slots[cur + 1] <= next {
                cur += 1;
            } else if last
                && status_pts <= next
                && !(keeps && out.is_empty() && !trimmed && slots[cur] == next && status_pts == next)
            {
                break;
            } else {
                out.push(cur);
                next += 1;
            }
        }
        (first, out)
    }

    /// A pinned `fps` (`fps=R:start_time=S`) rounds relative to the start, shows its first frame from the start on and ends
    /// where the stream's status says: held to a step-by-step run of `vf_fps.c` over rates, starts and speeds that fall on
    /// ties (30 fps footage at 24, 25, 48, 50 and 12; starts off the tick), and unlike the plain pick wherever they differ.
    #[test]
    fn a_pinned_fps_is_the_filter_with_start_time_and_not_the_plain_pick() {
        let mut differs = 0;
        let mut compared = 0;
        for (tb, step) in [
            (Rational { num: 1, den: 15_360 }, 512i64),
            (Rational { num: 1, den: 90_000 }, 3000),
            (Rational { num: 1, den: 1000 }, 33),
            (Rational { num: 1, den: 30 }, 1),
        ] {
            let pts: Vec<i64> = (0..60).map(|i| i * step).collect();
            for fps in [
                (24, 1),
                (25, 1),
                (48, 1),
                (50, 1),
                (12, 1),
                (24_000, 1001),
                (30_000, 1001),
                (30, 1),
                (60, 1),
            ] {
                for start in [0.0, 0.37, 1.013, 0.52, 2.0, 0.0333] {
                    for speed in [1.0, 2.0, 0.5, 1.5] {
                        let rate = Rational::new(fps.0, fps.1).unwrap();
                        let base = FpsPick {
                            pinned: true,
                            ..pick((0.0, 100.0), start, speed, false, fps, 0)
                        };
                        let src = SourceFrames {
                            pts: &pts,
                            time_base: tb,
                            start_us: 0,
                            last_duration: step,
                        };
                        let frames = frames_of(&base, &src);
                        let r = run(&base, &frames).expect("a run");
                        // The stamps `setpts` writes and the status the stream ends with, as the pick reads them.
                        let stamps: Vec<i64> = pts.iter().map(|&p| r.stamp(p)).collect();
                        let beyond = pts[pts.len() - 1] + step;
                        let status = r.stamp(beyond);
                        let micros = (start * 1e6) as i64;
                        let (first, shows) = simulate_fps(&stamps, tb, rate, Some(micros), status, false);
                        let plain = FpsPick { pinned: false, ..base };
                        for (k, want) in shows.iter().enumerate() {
                            let frame = u64::try_from(first).unwrap() + k as u64;
                            let got = fps_pick(&FpsPick { frame, ..base }, &src);
                            assert_eq!(
                                got,
                                Some(*want),
                                "tb {tb:?} step {step} @{fps:?} start {start} speed {speed}: output {frame}"
                            );
                            compared += 1;
                            if fps_pick(&FpsPick { frame, ..plain }, &src) != got {
                                differs += 1;
                            }
                        }
                        // Nothing before the start, nothing from the end on.
                        if first > 0 {
                            assert_eq!(
                                fps_pick(
                                    &FpsPick {
                                        frame: first as u64 - 1,
                                        ..base
                                    },
                                    &src
                                ),
                                None
                            );
                        }
                        let end = first + shows.len() as i64;
                        assert_eq!(
                            fps_pick(
                                &FpsPick {
                                    frame: end as u64,
                                    ..base
                                },
                                &src
                            ),
                            None
                        );
                        assert_eq!(fps_span(&base, &src), Some((first, end)));
                    }
                }
            }
        }
        // (The end cut `end_frame(pick.end)` is out of reach here: `end` is infinite.)
        assert!(compared > 10_000, "{compared}");
        assert!(
            differs > 100,
            "the plain pick must be the wrong one somewhere: {differs} of {compared}"
        );
    }

    /// Where the end-of-stream probe could not tell, only the frame the two answers differ on is undecided.
    #[test]
    fn an_unmeasured_end_of_stream_leaves_only_the_frame_it_decides_undecided() {
        let tb = Rational { num: 1, den: 15_360 };
        let long: Vec<i64> = (0..90).map(|i| i * 512).collect();
        let over = |pts| SourceFrames {
            pts,
            time_base: tb,
            start_us: 0,
            last_duration: 512,
        };
        let at = |k, keeps_eof_frame| {
            Pick::Fps(FpsPick {
                keeps_eof_frame,
                ..pick((0.0, 100.0), 0.0, 1.0, false, (1, 1), k)
            })
        };
        // One frame of 1/30 s at 1 fps ends on the slot it starts on: output 0 is that frame, or nothing.
        let sole = over(&long[..1]);
        assert_eq!(at(0, Some(true)).select(&sole), Some(0));
        assert_eq!(at(0, Some(false)).select(&sole), None);
        assert!(at(0, None).undecided(&sole));
        assert!(!at(1, None).undecided(&sole));
        assert!(!at(0, Some(false)).undecided(&sole));
        assert!(!at(0, Some(true)).undecided(&sole));
        // A stream that reaches a second slot reads the same either way.
        assert!((0..5).all(|k| !at(k, None).undecided(&over(&long))));
        assert!(!Pick::AtOrAfter(0.0).undecided(&sole));
    }

    /// From 9.1 a stream that ends on the slot it starts on puts its last frame out there; before, nothing. Held to the state
    /// machine with that rule and without it, over streams of one to four frames, pinned and not.
    #[test]
    fn a_stream_that_ends_where_it_starts_puts_one_frame_out_only_where_the_filter_keeps_it() {
        let tb = Rational { num: 1, den: 15_360 };
        let (mut sole, mut compared) = (0, 0);
        for n in 1..=4i64 {
            for step in [1i64, 256, 512] {
                let pts: Vec<i64> = (0..n).map(|i| i * step).collect();
                for fps in [(1, 1), (10, 1), (24, 1), (30_000, 1001), (30, 1), (60, 1)] {
                    for start in [0.0, 0.37, 0.52, 1.013, 2.0] {
                        for (speed, pinned, last_duration) in
                            [(1.0, false, step), (2.0, false, 1), (0.5, true, step), (1.0, true, 1)]
                        {
                            let base = FpsPick {
                                pinned,
                                ..pick((0.0, 100.0), start, speed, false, fps, 0)
                            };
                            let src = SourceFrames {
                                pts: &pts,
                                time_base: tb,
                                start_us: 0,
                                last_duration,
                            };
                            let r = run(&base, &frames_of(&base, &src)).expect("a run");
                            let stamps: Vec<i64> = pts.iter().map(|&p| r.stamp(p)).collect();
                            let status = r.stamp(pts[pts.len() - 1] + last_duration);
                            let micros = pinned.then_some((start * 1e6) as i64);
                            let rate = Rational::new(fps.0, fps.1).unwrap();
                            for keeps_eof_frame in [false, true] {
                                let p = FpsPick {
                                    keeps_eof_frame: Some(keeps_eof_frame),
                                    ..base
                                };
                                let (first, shows) = simulate_fps(&stamps, tb, rate, micros, status, keeps_eof_frame);
                                let at = format!("n {n} step {step} @{fps:?} start {start} speed {speed} pinned {pinned} keeps {keeps_eof_frame}");
                                let (got_first, end) = fps_span(&p, &src).expect("a span");
                                assert_eq!((got_first, end.max(got_first)), (first, first + shows.len() as i64), "{at}");
                                for k in (first - 2).max(0)..first + shows.len() as i64 + 2 {
                                    let want = k
                                        .checked_sub(first)
                                        .and_then(|i| shows.get(usize::try_from(i).ok()?).copied());
                                    assert_eq!(fps_pick(&FpsPick { frame: k as u64, ..p }, &src), want, "{at}: output {k}");
                                    compared += 1;
                                }
                                let without = simulate_fps(&stamps, tb, rate, micros, status, false).1;
                                sole += usize::from(without.is_empty() && !shows.is_empty());
                            }
                        }
                    }
                }
            }
        }
        assert!(sole > 100 && compared > 1000, "{sole} sole frames of {compared}");
    }

    /// A difference or a slot at the end of the integers stays there: no wrap in a release build, no panic in a debug one.
    #[test]
    fn ticks_at_the_end_of_the_integers_saturate_rather_than_overflow() {
        assert_eq!(diff(5, 3), 2);
        assert_eq!(diff(i64::MIN, 1), i64::MIN);
        assert_eq!(diff(i64::MAX, -1), i64::MAX);
        assert_eq!(diff(-1, i64::MAX), i64::MIN);
        assert_eq!(diff(0, i64::MIN), i64::MAX);
        assert_eq!(clamp(7), 7);
        assert_eq!(clamp(i128::MAX), i64::MAX);
        assert_eq!(clamp(i128::MIN), i64::MIN);
        let run = |pin: Option<(i64, i64)>| Run {
            kept: 0..0,
            shift: 0,
            first: 0,
            offset: 0.0,
            speed: 1.0,
            unit: true,
            time_base: Rational { num: 1, den: 1 },
            fps: Rational { num: 1, den: 1 },
            pin,
            end: 0,
        };
        assert_eq!(run(Some((i64::MAX, i64::MAX))).slot(i64::MIN), i64::MIN + i64::MAX);
        assert_eq!(run(Some((i64::MIN, i64::MAX))).slot(i64::MAX), i64::MAX);
        assert_eq!(run(Some((i64::MAX, i64::MIN))).slot(i64::MIN), i64::MIN);
        assert_eq!(run(Some((10, 100))).slot(15), 105);
        assert_eq!(run(None).slot(15), 15);
        assert_eq!(sum(2, 3), 5);
        assert_eq!(sum(i64::MAX, 1), i64::MAX);
        assert_eq!(sum(i64::MIN, -1), i64::MIN);
    }

    /// The seek and the container's start are summed exactly and then saturated, never wrapped; a pick over timestamps at the ends
    /// of the integers answers without a panic, and over ones that overflow nothing it is what the plain operators gave.
    #[test]
    fn a_seek_and_a_start_past_the_integers_saturate_and_ordinary_ones_are_summed_as_before() {
        let tb = Rational { num: 1, den: 1_000_000 };
        assert_eq!(seek_shift(1_500_000, tb, 250_000), 1_750_000);
        assert_eq!(seek_shift(-1_500_000, tb, 250_000), -1_250_000);
        assert_eq!(seek_shift(i64::MAX, tb, i64::MAX), i64::MAX);
        assert_eq!(seek_shift(i64::MIN, tb, i64::MIN), i64::MIN);
        assert_eq!(
            seek_shift(i64::MAX, tb, i64::MIN),
            -1,
            "a sum that fits is exact, whatever its parts"
        );
        let ends = [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX];
        for last_duration in [0, 1, i64::MAX, i64::MIN] {
            for start_us in [i64::MIN, 0, i64::MAX] {
                let src = SourceFrames {
                    pts: &ends,
                    time_base: TB10,
                    start_us,
                    last_duration,
                };
                for window in [(0.0, 1.0), (1.5, 3.0), (9.2e12, 9.3e12), (0.0, f64::MAX)] {
                    for frame in [0, 1, u64::MAX] {
                        let p = FpsPick {
                            frame,
                            ..pick(window, 0.5, 1.0, false, (30, 1), 0)
                        };
                        let shown = fps_pick(&p, &src);
                        assert!(shown.is_none_or(|i| i < ends.len()));
                        assert_eq!(Pick::Fps(p).select(&src), shown);
                        let _ = fps_span(&p, &src);
                    }
                }
            }
        }
        let src = SourceFrames {
            pts: &frames(8, 1024),
            time_base: TB10,
            start_us: 0,
            last_duration: 0,
        };
        let p = pick((0.0, 100.0), 0.0, 1.0, false, (10, 1), 3);
        assert_eq!(fps_pick(&p, &src), Some(3));
    }

    /// A start no clip has (past the 9.2e12 seconds whose microseconds fit an `i64`, or not a number) pins `fps` at the
    /// end of the integers, in a time base fine enough for that to be more ticks than an `i64` holds: the pick is some frame
    /// or none, and never an overflow.
    #[test]
    fn a_hostile_start_pins_the_pick_without_overflowing() {
        // Footage whose timestamps start below zero too, in time bases from the coarse to the nanosecond.
        for (den, first) in [(90_000u32, 0i64), (1_000_000, -5), (1_000_000_000, -3), (1_000_000_000, 7)] {
            let step = i64::from(den / 30);
            let pts: Vec<i64> = (0..60).map(|i| first + i * step).collect();
            let src = SourceFrames {
                pts: &pts,
                time_base: Rational { num: 1, den },
                start_us: 0,
                last_duration: step,
            };
            for start in [
                1e12,
                9.2e12,
                1e13,
                1e15,
                1e300,
                f64::MAX,
                f64::INFINITY,
                f64::NAN,
                -1e13,
                f64::NEG_INFINITY,
            ] {
                for frame in [0, 1, 29, 59, 1000] {
                    let p = FpsPick {
                        frame,
                        pinned: true,
                        ..pick((0.0, 100.0), start, 1.0, false, (30, 1), 0)
                    };
                    let _ = fps_pick(&p, &src);
                    let _ = fps_span(&p, &src);
                }
            }
        }
    }

    #[test]
    fn a_window_inside_a_late_starting_sources_lead_waits_for_its_first_picture() {
        // 10 fps from 0.5 s (tick 5120): the file's sound starts at 0, its picture half a second on.
        let late: Vec<i64> = (0..30).map(|i| 5120 + 1024 * i).collect();
        let p = FpsPick {
            lead: 0.5,
            ..pick((0.0, 3.0), 0.0, 1.0, false, (10, 1), 0)
        };
        // The first picture plays half a second into the clip; nothing is drawn before it.
        let mut want = vec![None; 5];
        want.extend((0..11).map(Some));
        assert_eq!(shown(&late, &p), want);
        // Without the lead the picture is put at the clip's start: what the export used to do.
        assert_eq!(shown(&late, &FpsPick { lead: 0.0, ..p })[0], Some(0));
        // A window from 0.2 s is read without a seek; its picture plays 0.3 s in, and at speed 2
        // the gap is half as long (0.25 s: the first two frames share slot 3, the later one shows).
        let inside = FpsPick { window: (0.2, 3.0), ..p };
        assert_eq!((inside.seek(), inside.seek_arg()), (Some(0.0), None));
        assert_eq!(&shown(&late, &inside)[..5], &[None, None, None, Some(0), Some(1)]);
        let fast = FpsPick { speed: 2.0, ..p };
        assert_eq!(&shown(&late, &fast)[..4], &[None, None, None, Some(1)]);
        // Past the lead the window is seeked as ever and starts on the clip's start.
        let past = FpsPick { window: (1.0, 3.0), ..p };
        assert_eq!(past.seek(), Some(1.0));
        assert_eq!(shown(&late, &past)[0], Some(5));
        // Reversed, the window's end plays first and on time: the gap is at the clip's end.
        let back = FpsPick { reverse: true, ..p };
        assert_eq!(shown(&late, &back)[0], Some(24));
    }

    #[test]
    fn seek_ticks_is_the_tick_at_or_after_which_the_still_pick_lands() {
        // 30000/1001 frames on 1/30000: frame k at 1001 * k.
        let tb = Rational { num: 1, den: 30_000 };
        let pts: Vec<i64> = (0..40).map(|k| 1001 * k).collect();
        let src = SourceFrames {
            pts: &pts,
            time_base: tb,
            start_us: 0,
            last_duration: 0,
        };
        for t in [0.0, 0.0333, 0.033_366_7, 0.5, 1.0006, 1.234_567_8] {
            let at = pts.partition_point(|&p| p < seek_ticks(t, tb));
            assert_eq!(Pick::AtOrAfter(t).select(&src), (at < pts.len()).then_some(at), "t = {t}");
        }
        // The six-decimal spelling decides, not the f64: 1/30 s is 33333 us, 999.99 ticks.
        assert_eq!(seek_ticks(1.0 / 30.0, tb), 1000);
    }

    #[test]
    fn a_clips_seek_is_spelled_as_the_export_spells_it_not_as_the_still_does() {
        let p = pick((2.0 / 30.0, 1.0), 0.0, 1.0, false, (30, 1), 0);
        // FFmpeg truncates `-ss` to whole microseconds: 66666, where the still's `{:.6}` is 66667
        // and would drop a frame at 66666 that the export keeps.
        assert_eq!(p.seek_arg().as_deref(), Some("0.06666666666666667"));
        assert_eq!(parse_micros_text(&p.seek_arg().unwrap()), 66_666);
        assert_eq!(parse_micros_text(&seek_arg(2.0 / 30.0)), 66_667);
        // The export passes no `-ss` for a window at the head of the file, nor for a still image.
        assert_eq!(pick((0.0005, 1.0), 0.0, 1.0, false, (30, 1), 0).seek_arg(), None);
        assert_eq!(pick((0.0, 1.0), 0.0, 1.0, false, (30, 1), 0).seek_arg(), None);
        let image = FpsPick {
            image: Some(Rational::new(30, 1).unwrap()),
            pinned: false,
            ..pick((2.0, 3.0), 0.0, 1.0, false, (30, 1), 0)
        };
        assert_eq!(image.seek_arg(), None);
        // The pick's own model of the seek is that text: a frame at 66666 is kept.
        let pts = [0, 33_333, 66_666, 100_000, 133_333];
        let src = SourceFrames {
            pts: &pts,
            time_base: Rational { num: 1, den: 1_000_000 },
            start_us: 0,
            last_duration: 33_333,
        };
        assert_eq!(Pick::Fps(p).select(&src), Some(2));
    }

    #[test]
    fn an_equal_rate_clip_fills_its_own_slots_and_not_the_one_after() {
        // Frames 2..7 of a 10 fps clip, placed at 0.4 s in a 10 fps export: slots 4..=9.
        let pts = frames(12, 1024);
        let shown = shown(&pts, &pick((0.2, 0.8), 0.4, 1.0, false, (10, 1), 0));
        let drawn: Vec<_> = shown.iter().map(|s| s.map(|i| i as i64)).collect();
        assert_eq!(&drawn[..4], &[None; 4]);
        assert_eq!(&drawn[4..10], &[Some(2), Some(3), Some(4), Some(5), Some(6), Some(7)]);
        assert_eq!(&drawn[10..], &[None; 6]);
    }

    #[test]
    fn a_clips_output_is_counted_from_its_first_frames_slot_whatever_the_speed_and_direction() {
        let pts = frames(12, 1024);
        let src = SourceFrames {
            pts: &pts,
            time_base: TB10,
            start_us: 0,
            last_duration: 0,
        };
        let index = |p: &FpsPick| -> Vec<Option<u64>> {
            (0..16)
                .map(|k| Pick::Fps(FpsPick { frame: k, ..*p }).output_index(&src))
                .collect()
        };
        // Placed at 0.4 s: slots 4..=9 are its frames 0..=5, and nothing before its first slot.
        let placed = index(&pick((0.2, 0.8), 0.4, 1.0, false, (10, 1), 0));
        assert_eq!(&placed[..4], &[None; 4]);
        assert_eq!(placed[4..10], [0, 1, 2, 3, 4, 5].map(Some));
        // Every slot from the first is a frame of the clip's output, held, dropped or reversed alike
        // (`fps` repeats or skips source frames to fill them).
        for p in [
            pick((0.2, 0.8), 0.0, 0.5, false, (10, 1), 0),
            pick((0.2, 0.8), 0.0, 2.0, false, (10, 1), 0),
            pick((0.2, 0.8), 0.0, 1.0, true, (10, 1), 0),
        ] {
            let got = index(&p);
            assert_eq!(&got[..4], [0, 1, 2, 3].map(Some), "{p:?}");
        }
        // A still image's loop is counted the same way, from the first slot it draws (0.3 s / tick is
        // truncated to 2 by `setpts`).
        let mut image = pick((0.0, 1.0), 0.3, 1.0, false, (10, 1), 0);
        image.image = Some(Rational::new(10, 1).unwrap());
        let first = (0..16)
            .find(|&k| fps_pick(&FpsPick { frame: k, ..image }, &src).is_some())
            .expect("drawn");
        let still = index(&image);
        assert!(still[..first as usize].iter().all(Option::is_none));
        assert_eq!(still[first as usize..first as usize + 3], [0, 1, 2].map(Some));
        // What a cursor has read is enough once it holds the window's first frame.
        let read = SourceFrames {
            pts: &pts[..5],
            time_base: TB10,
            start_us: 0,
            last_duration: 0,
        };
        let p = Pick::Fps(pick((0.2, 0.8), 0.4, 1.0, false, (10, 1), 6));
        assert_eq!(p.output_index(&read), p.output_index(&src));
        assert_eq!(p.output_index(&src), Some(2));
        // A still's pick runs one frame through its graph.
        assert_eq!(Pick::AtOrAfter(1.5).output_index(&src), Some(0));
    }

    #[test]
    fn a_slower_export_holds_frames_and_a_faster_one_drops_them() {
        let pts = frames(12, 1024);
        // Speed 0.5: each source frame lasts two slots, the last one through the end of the window.
        let slow = shown(&pts, &pick((0.2, 0.8), 0.0, 0.5, false, (10, 1), 0));
        let slow: Vec<_> = slow.into_iter().flatten().collect();
        assert_eq!(slow, [2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7]);
        // Speed 2, 10 fps in: a frame's slot is round(i / 2), halves up — frames 1, 3, 5 of the
        // window land in the slot after the one they are half way to, and the in-between ones
        // are dropped, as is the last, whose slot (3) is the end.
        let fast = shown(&pts, &pick((0.2, 0.8), 0.0, 2.0, false, (10, 1), 0));
        assert_eq!(fast.into_iter().flatten().collect::<Vec<_>>(), [2, 4, 6]);
    }

    #[test]
    fn the_stream_ends_where_the_dropped_frame_would_have_landed_so_the_edge_is_decided_by_rounding() {
        // 24 fps footage in a 30 fps export, a window of 8 export frames (0.2667 s) from a clip
        // placed at frame 44: seven source frames fit (pts 0..=6 of 1/24), slots 44, 45, 47, 48,
        // 49, 50, 52 — and the end is the slot of the *next* frame, 31 / 24 s on, which is 53.
        // The last source frame is drawn on the frame at the clip's end, 52 = 44 + 8.
        let tb = Rational { num: 1, den: 12_288 };
        let pts: Vec<i64> = (0..96).map(|i| i * 512).collect();
        let src = SourceFrames {
            pts: &pts,
            time_base: tb,
            start_us: 0,
            last_duration: 0,
        };
        let at = |k| fps_pick(&pick((1.0, 1.0 + 8.0 / 30.0), 44.0 / 30.0, 1.0, false, (30, 1), k), &src);
        assert_eq!(at(44), Some(24));
        assert_eq!(at(52), Some(30));
        assert_eq!(at(53), None);
        // The same window played backwards: the first frame to come out is the window's last, so
        // the stream is the same length — and the frame at slot 52 is now the *first* source frame.
        let back = |k| fps_pick(&pick((1.0, 1.0 + 8.0 / 30.0), 44.0 / 30.0, 1.0, true, (30, 1), k), &src);
        assert_eq!((back(44), back(52), back(53)), (Some(30), Some(24), None));
    }

    #[test]
    fn a_clip_read_past_its_window_and_cut_at_its_end_fills_every_frame_that_starts_before_it() {
        // 24 fps footage, slowed to 0.77, in a 30 fps export: clips of 7.5 export frames placed at
        // frame 44, cut from points all over one source frame. Trimmed at the window the stream ended
        // up to a source frame short of the clip's end, and `fps` rounding that end lost frame 51,
        // the last that starts before the clip's end (51.5 frames in): `missing`. Read a source
        // frame and an output frame on and cut at `end_frame` (52), every frame from the first to
        // 51 is drawn and 52 is not.
        let tb = Rational { num: 1, den: 12_288 };
        let pts: Vec<i64> = (0..96).map(|i| i * 512).collect();
        let src = SourceFrames {
            pts: &pts,
            time_base: tb,
            start_us: 0,
            last_duration: 0,
        };
        let (speed, start, len) = (0.77, 44.0 / 30.0, 7.5 / 30.0);
        let mut missing = 0;
        for i in 0..40 {
            let from = 1.0 + f64::from(i) / 960.0;
            let window = (from, from + len * speed);
            let old = |k| fps_pick(&pick(window, start, speed, false, (30, 1), k), &src);
            missing += usize::from(old(51).is_none());
            let read = (from, window.1 + 1.0 / 24.0 + speed / 30.0);
            let new = |k| {
                fps_pick(
                    &FpsPick {
                        end: start + len,
                        ..pick(read, start, speed, false, (30, 1), k)
                    },
                    &src,
                )
            };
            assert!((44..=51).all(|k| new(k).is_some()), "from {from}");
            assert_eq!(new(52), None, "from {from}");
            // What it shows on its last frame is no later than the clip's length past the first
            // frame it shows (which `setpts` put on its start).
            let first = (from * 24.0).ceil() / 24.0;
            assert!(new(51).is_some_and(|f| (f as f64) / 24.0 <= first + len * speed + 1e-9));
        }
        assert!(missing > 0, "the window's own end never lost a frame");
    }

    #[test]
    fn a_window_to_the_end_of_the_file_ends_a_last_frame_duration_after_its_last_frame() {
        // Ticks of a tenth of a second, a frame at 0, 4, 7 and 11: the last gap is 4 but the last
        // frame lasts 3 (a matroska file's gaps alternate 33 and 34 ms and its last frame is 33).
        let (tb, fps) = (Rational { num: 1, den: 10 }, (10, 1));
        let pts = [0, 4, 7, 11];
        let held = |last_duration, k| {
            let src = SourceFrames {
                pts: &pts,
                time_base: tb,
                start_us: 0,
                last_duration,
            };
            fps_pick(&pick((0.0, 100.0), 0.0, 1.0, false, fps, k), &src)
        };
        assert_eq!((held(3, 13), held(3, 14)), (Some(3), None));
        // Without a duration the last gap stands in.
        assert_eq!((held(0, 14), held(0, 15)), (Some(3), None));
    }

    #[test]
    fn a_still_image_is_a_run_of_frames_its_window_ends() {
        let rate = Rational::new(30, 1).unwrap();
        let still = |window: (f64, f64), start: f64, speed: f64, k: u64| {
            let p = FpsPick {
                image: Some(rate),
                pinned: false,
                ..pick(window, start, speed, false, (30, 1), k)
            };
            fps_pick(&p, &SourceFrames::NONE)
        };
        // A second of it is thirty frames, 0 to 29: the loop's next frame is the one that ended
        // it, so the frame at the window's end — slot 30 — is not drawn.
        let drawn = |window, start, speed| {
            (0..120)
                .filter(|&k| still(window, start, speed, k).is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(drawn((0.0, 1.0), 0.0, 1.0), (0..30).collect::<Vec<_>>());
        assert_eq!(drawn((0.0, 1.0), 5.0 / 30.0, 1.0), (5..35).collect::<Vec<_>>());
        // Cut from a quarter second the first frame at or after it is 8 (7.5 rounds up), and it
        // plays the same thirty frames.
        assert_eq!(drawn((0.25, 1.25), 0.0, 1.0), (0..30).collect::<Vec<_>>());
        // At twice the speed fifteen slots; at half, sixty.
        assert_eq!(drawn((0.0, 1.0), 0.0, 2.0), (0..15).collect::<Vec<_>>());
        assert_eq!(drawn((0.0, 1.0), 0.0, 0.5), (0..60).collect::<Vec<_>>());
        // Every drawn frame is the one picture.
        assert_eq!(still((0.0, 1.0), 0.0, 1.0, 7), Some(0));
        // A window shorter than a frame period keeps no frame.
        assert!(drawn((0.0, 0.01), 0.0, 1.0).is_empty());
    }

    #[test]
    fn a_window_to_the_end_of_the_file_ends_one_frame_interval_after_its_last_frame() {
        let pts = frames(12, 1024);
        let src = SourceFrames {
            pts: &pts,
            time_base: TB10,
            start_us: 0,
            last_duration: 0,
        };
        // Frames 9, 10 and 11 are the last; the window is longer than the file.
        let tail = |k| fps_pick(&pick((0.9, 5.0), 0.0, 1.0, false, (10, 1), k), &src);
        assert_eq!((tail(0), tail(2), tail(3)), (Some(9), Some(11), None));
        // A window of the very last frame is one interval too, the file's own.
        let one = |k| fps_pick(&pick((1.1, 5.0), 0.0, 1.0, false, (10, 1), k), &src);
        assert_eq!((one(0), one(1)), (Some(11), None));
    }

    #[test]
    fn reverse_plays_the_window_last_frame_first_on_the_forward_timestamps() {
        let pts = frames(12, 1024);
        let back = shown(&pts, &pick((0.2, 0.8), 0.0, 1.0, true, (10, 1), 0));
        assert_eq!(back.into_iter().flatten().collect::<Vec<_>>(), [7, 6, 5, 4, 3, 2]);
        // A variable rate keeps its timestamps in forward order: the gap does not mirror.
        let vfr = vec![0, 1024, 2048, 3072, 6144, 7168, 8192];
        let back = shown(&vfr, &pick((0.0, 0.9), 0.0, 1.0, true, (10, 1), 0));
        assert_eq!(back[..9].iter().map(|s| s.map(|i| i as i64)).collect::<Vec<_>>(), {
            // Output j is source 6 - j, on the pts of source j: slots 0, 1, 2, 3, 6, 7, 8.
            [
                Some(6),
                Some(5),
                Some(4),
                Some(3),
                Some(3),
                Some(3),
                Some(2),
                Some(1),
                Some(0),
            ]
            .to_vec()
        });
    }

    #[test]
    fn the_time_bases_rounding_decides_a_tie_the_exact_arithmetic_leaves_open() {
        // Speed 2 from 10 fps into 30 fps, a clip at 1/30: frame 1's slot is `1.5 i + 1` = 2.5,
        // a tie exact arithmetic breaks upward (slot 3). `start / TB` is 341.33 ticks, rounded to
        // 341, which puts frame 1 just *under* the tie, in slot 2.
        let pts = frames(12, 1024);
        let at = |tb_start: f64| {
            let src = SourceFrames {
                pts: &pts,
                time_base: TB10,
                start_us: 0,
                last_duration: 0,
            };
            (0..8)
                .map(|k| fps_pick(&pick((0.0, 0.8), tb_start, 2.0, false, (30, 1), k), &src).map(|i| i as i64))
                .collect::<Vec<_>>()
        };
        // On an exact tick (0.1 s = 1024 ticks) the slots are 3, 5, 6, ...: frame 1 is at the
        // tie rounded up.
        assert_eq!(at(0.1)[..6], [None, None, None, Some(0), Some(0), Some(1)]);
        // At 1/30 the rounded tick gives 1, 2, 4, 5, 7: frame 1 is one slot *earlier*.
        let rounded = at(1.0 / 30.0);
        assert_eq!(
            rounded[..6],
            [None, Some(0), Some(1), Some(1), Some(2), Some(3)],
            "{rounded:?}"
        );
    }

    #[test]
    fn a_seek_rounds_to_a_tick_and_a_padded_head_loses_its_clone() {
        // A frame every 1/24 s on a 1/24 time base: `-ss 1.02` is tick 24.48, which rounds to
        // the frame at 1.0 — the finding the pick has to share with `-ss`.
        let tb = Rational { num: 1, den: 24 };
        let pts: Vec<i64> = (0..60).collect();
        let src = SourceFrames {
            pts: &pts,
            time_base: tb,
            start_us: 0,
            last_duration: 0,
        };
        assert_eq!(Pick::AtOrAfter(1.02).select(&src), Some(24));
        assert_eq!(Pick::AtOrAfter(1.03).select(&src), Some(25));
        assert_eq!(Pick::Before(1.02).select(&src), Some(23));
        assert_eq!(Pick::AtOrAfter(99.0).select(&src), None);
        assert_eq!(Pick::Before(0.0).select(&src), None);
        // A padded proxy: the clone of frame 0 at pts 0, the footage from tick 3.
        let padded = [0i64, 3, 4, 5, 6];
        let src = SourceFrames {
            pts: &padded,
            time_base: tb,
            start_us: 0,
            last_duration: 0,
        };
        let p = |drop_first| FpsPick {
            drop_first,
            ..pick((0.0, 1.0), 0.0, 1.0, false, (24, 1), 0)
        };
        // Kept as a whole the clone is frame 0, which `trim=start_frame=1` removes.
        assert_eq!(fps_pick(&p(false), &src), Some(0));
        assert_eq!(fps_pick(&p(true), &src), Some(1));
    }

    /// What a cursor has read of `pts` after `m` frames: the file ends there only when `m` is all
    /// of them, and the last frame's duration is only known (and only trusted) then.
    fn read_of(pts: &[i64], m: usize, tb: Rational, last_duration: i64) -> (SourceFrames<'_>, bool) {
        let eof = m == pts.len();
        let src = SourceFrames {
            pts: &pts[..m],
            time_base: tb,
            start_us: 0,
            // Garbage while the file goes on: it must be ignored until then.
            last_duration: if eof { last_duration } else { 7777 },
        };
        (src, eof)
    }

    #[test]
    fn a_forward_pick_is_decided_one_frame_of_lookahead_after_the_frame_it_shows() {
        let pts = frames(12, 1024);
        // Output frame 3 of an equal-rate clip showing frames from 0: it is frame 3, and that is
        // only known once frame 4 is read (a frame 3 *alone* could be followed by another whose
        // slot is not after output frame 3).
        let p = Pick::Fps(pick((0.0, 5.0), 0.0, 1.0, false, (10, 1), 3));
        let at = |m| {
            let (src, eof) = read_of(&pts, m, TB10, 1024);
            p.progress(&src, eof)
        };
        assert_eq!(at(0), PickProgress::NeedMore);
        assert_eq!(at(3), PickProgress::NeedMore);
        assert_eq!(
            at(4),
            PickProgress::NeedMore,
            "frame 3 is the last read: nothing says it is the last at or before slot 3"
        );
        assert_eq!(
            at(5),
            PickProgress::Ready {
                shown: Some(3),
                keep_from: 3
            }
        );
        assert_eq!(
            at(12),
            PickProgress::Ready {
                shown: Some(3),
                keep_from: 3
            }
        );
        // Before the clip's first slot nothing is shown, and the first frame is the one to keep.
        let early = Pick::Fps(pick((0.2, 0.8), 0.5, 1.0, false, (10, 1), 1));
        let (src, eof) = read_of(&pts, 3, TB10, 1024);
        assert_eq!(
            early.progress(&src, eof),
            PickProgress::Ready {
                shown: None,
                keep_from: 2
            }
        );
        // ...and a window with nothing in it is decided as soon as a frame past it is read.
        let hole = Pick::Fps(pick((0.31, 0.39), 0.0, 1.0, false, (10, 1), 0));
        let (src, eof) = read_of(&pts, 5, TB10, 1024);
        assert_eq!(
            hole.progress(&src, eof),
            PickProgress::Ready {
                shown: None,
                keep_from: 5
            }
        );
    }

    #[test]
    fn the_end_of_the_window_and_of_the_file_are_what_close_a_clip() {
        let pts = frames(12, 1024);
        // The window ends at 0.6 s: frame 6 is the first past it, and a clip whose last frame is
        // 5 is over from slot 6 on. Reading frames 0..=6 is enough to say frame 6's slot draws nothing.
        let end = Pick::Fps(pick((0.0, 0.6), 0.0, 1.0, false, (10, 1), 6));
        let at = |m| {
            let (src, eof) = read_of(&pts, m, TB10, 1024);
            end.progress(&src, eof)
        };
        assert_eq!(at(6), PickProgress::NeedMore);
        assert_eq!(
            at(7),
            PickProgress::Ready {
                shown: None,
                keep_from: 7
            }
        );
        // To the end of the file: the slot after the last frame is empty only once the file is
        // known to be over, and then the last frame's own duration says how long it lasts.
        let tail = |k| Pick::Fps(pick((0.0, 100.0), 0.0, 1.0, false, (10, 1), k));
        let (open, ended) = read_of(&pts, 11, TB10, 1024);
        assert!(!ended);
        assert_eq!(tail(11).progress(&open, false), PickProgress::NeedMore);
        let (whole, ended) = read_of(&pts, 12, TB10, 1024);
        assert!(ended);
        assert_eq!(
            tail(11).progress(&whole, true),
            PickProgress::Ready {
                shown: Some(11),
                keep_from: 11
            }
        );
        assert_eq!(
            tail(12).progress(&whole, true),
            PickProgress::Ready {
                shown: None,
                keep_from: 12
            }
        );
        // A longer last frame holds the picture through the slot after it.
        let (long, _) = read_of(&pts, 12, TB10, 2048);
        assert_eq!(
            tail(12).progress(&long, true),
            PickProgress::Ready {
                shown: Some(11),
                keep_from: 11
            }
        );
    }

    #[test]
    fn a_reverse_pick_needs_every_frame_of_its_window() {
        let pts = frames(12, 1024);
        let back = Pick::Fps(pick((0.2, 0.8), 0.0, 1.0, true, (10, 1), 0));
        // Output frame 0 is the window's *last* frame, so nothing is decided until frame 8 (the
        // first past the window) has been read, and the whole window is to be kept.
        let at = |m| {
            let (src, eof) = read_of(&pts, m, TB10, 1024);
            back.progress(&src, eof)
        };
        assert_eq!(at(8), PickProgress::NeedMore);
        assert_eq!(
            at(9),
            PickProgress::Ready {
                shown: Some(7),
                keep_from: 2
            }
        );
    }

    #[test]
    fn a_still_image_needs_only_its_one_frame_and_a_still_image_pick_reads_stills() {
        let rate = Rational::new(30, 1).unwrap();
        let still = |k| {
            Pick::Fps(FpsPick {
                image: Some(rate),
                pinned: false,
                ..pick((0.0, 1.0), 0.0, 1.0, false, (30, 1), k)
            })
        };
        let pts = [0];
        let (one, _) = read_of(&pts, 1, Rational { num: 1, den: 30 }, 1);
        let (none, _) = read_of(&pts, 0, Rational { num: 1, den: 30 }, 1);
        assert_eq!(still(7).progress(&none, false), PickProgress::NeedMore);
        assert_eq!(
            still(7).progress(&none, true),
            PickProgress::Ready {
                shown: None,
                keep_from: 0
            }
        );
        assert_eq!(
            still(7).progress(&one, false),
            PickProgress::Ready {
                shown: Some(0),
                keep_from: 0
            }
        );
        // Before its first slot it shows nothing and keeps its frame for the next.
        let late = |k| {
            Pick::Fps(FpsPick {
                image: Some(rate),
                pinned: false,
                ..pick((0.0, 1.0), 1.0, 1.0, false, (30, 1), k)
            })
        };
        assert_eq!(
            late(29).progress(&one, false),
            PickProgress::Ready {
                shown: None,
                keep_from: 0
            }
        );
        assert_eq!(
            late(30).progress(&one, false),
            PickProgress::Ready {
                shown: Some(0),
                keep_from: 0
            }
        );
        // Past the loop the still is over, whatever was read.
        assert_eq!(
            still(30).progress(&one, false),
            PickProgress::Ready {
                shown: None,
                keep_from: 1
            }
        );
        assert_eq!(
            FpsPick {
                image: Some(rate),
                pinned: false,
                ..pick((0.0, 1.0), 0.0, 1.0, false, (30, 1), 0)
            }
            .seek(),
            None
        );
        assert_eq!(pick((2.0, 3.0), 0.0, 1.0, false, (30, 1), 0).seek(), Some(2.0));
        assert_eq!(pick((0.0, 3.0), 0.0, 1.0, false, (30, 1), 0).seek(), Some(0.0));
    }

    #[test]
    fn the_still_picks_are_decided_by_the_first_frame_at_or_after_the_time() {
        let tb = Rational { num: 1, den: 24 };
        let pts: Vec<i64> = (0..60).collect();
        let at = |p: Pick, m| {
            let (src, eof) = read_of(&pts, m, tb, 1);
            p.progress(&src, eof)
        };
        let ready = |shown, keep_from| PickProgress::Ready { shown, keep_from };
        assert_eq!(at(Pick::AtOrAfter(1.02), 24), PickProgress::NeedMore);
        assert_eq!(at(Pick::AtOrAfter(1.02), 25), ready(Some(24), 24));
        assert_eq!(at(Pick::Before(1.02), 24), PickProgress::NeedMore);
        assert_eq!(at(Pick::Before(1.02), 25), ready(Some(23), 23));
        // Past the end of the file there is no frame at or after, and the last one is before.
        assert_eq!(at(Pick::AtOrAfter(99.0), 60), ready(None, 60));
        assert_eq!(at(Pick::Before(99.0), 60), ready(Some(59), 59));
        assert_eq!(at(Pick::AtOrAfter(99.0), 59), PickProgress::NeedMore);
        // Before the first frame read: only the cursor knows whether the run began at the
        // file's start (nothing there) or later (restart earlier).
        assert_eq!(at(Pick::Before(0.0), 3), PickProgress::NeedEarlier);
        assert_eq!(at(Pick::Before(0.0), 1), PickProgress::NeedEarlier);
        // An empty file has nothing before anything.
        assert_eq!(at(Pick::Before(0.0), 0), PickProgress::NeedMore);
    }

    /// The property that makes the helper safe to stream with: fed the file a frame at a time, it
    /// never answers differently from `fps_pick` over the whole file, it answers by the end, it
    /// keeps answering the same, and a forward pick is answered a frame after the one it shows.
    #[test]
    fn a_streaming_cursor_is_never_decided_differently_from_the_whole_file() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut rnd = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let (mut ready_early, mut decided) = (0, 0);
        for case in 0..4000 {
            let tb = [(1, 12_288), (1, 1000), (1, 90_000), (1, 24)][rnd(4) as usize];
            let tb = Rational { num: tb.0, den: tb.1 };
            let fps = [(24, 1), (25, 1), (30_000, 1001), (30, 1)][rnd(4) as usize];
            let step = (i64::from(tb.den) * i64::from(fps.1) / i64::from(fps.0)).max(1);
            let n = 4 + rnd(30) as usize;
            // A variable rate on a third of the cases, a late start on a few.
            let mut at = if rnd(5) == 0 { rnd(40) as i64 * step / 7 } else { 0 };
            let pts: Vec<i64> = (0..n)
                .map(|_| {
                    let here = at;
                    at += if case % 3 == 0 {
                        1 + rnd(2 * step as u64) as i64
                    } else {
                        step
                    };
                    here
                })
                .collect();
            let last_duration = if rnd(2) == 0 { 0 } else { step + rnd(3) as i64 - 1 };
            let dur = pts[n - 1] as f64 * f64::from(tb.num) / f64::from(tb.den);
            let a = if rnd(3) == 0 { 0.0 } else { dur * rnd(70) as f64 / 100.0 };
            let b = a + 0.02 + dur * rnd(100) as f64 / 100.0;
            let p = FpsPick {
                speed: [0.5, 1.0, 1.5, 2.0, 4.0][rnd(5) as usize],
                reverse: rnd(3) == 0,
                window: (a, b),
                start: rnd(100) as f64 / 100.0,
                end: f64::INFINITY,
                frame: rnd(70),
                fps: Rational::new(fps.0, fps.1).unwrap(),
                drop_first: rnd(6) == 0,
                lead: 0.0,
                image: None,
                pinned: rnd(2) == 0,
                keeps_eof_frame: Some(rnd(2) == 0),
            };
            let full = SourceFrames {
                pts: &pts,
                time_base: tb,
                start_us: 0,
                last_duration,
            };
            let want = fps_pick(&p, &full);
            let mut first = None;
            for m in 0..=n {
                let (read, eof) = read_of(&pts, m, tb, last_duration);
                match Pick::Fps(p).progress(&read, eof) {
                    PickProgress::NeedMore => assert!(first.is_none(), "case {case}: undecided again at {m} frames: {p:?}"),
                    PickProgress::NeedEarlier => panic!("case {case}: an fps pick never needs an earlier run: {p:?}"),
                    PickProgress::Ready { shown, keep_from } => {
                        assert_eq!(
                            shown, want,
                            "case {case}: decided {shown:?} at {m} of {n} frames, the file says {want:?}: {p:?}"
                        );
                        assert!(
                            keep_from <= m && shown.is_none_or(|i| keep_from <= i),
                            "case {case}: keep {keep_from} of {m}, shown {shown:?}"
                        );
                        first = first.or(Some(m));
                    }
                }
            }
            let first = first.unwrap_or_else(|| panic!("case {case}: never decided: {p:?}"));
            if let (Some(i), false) = (want, p.reverse) {
                decided += 1;
                assert!(
                    first <= i + 2,
                    "case {case}: decided after {first} frames for frame {i}: {p:?}"
                );
                ready_early += usize::from(first < n);
            }
        }
        // The sweep has to have exercised the interesting case: most forward picks are decided
        // before the file's last frame.
        assert!(ready_early * 2 > decided, "{ready_early} of {decided}");
    }
}

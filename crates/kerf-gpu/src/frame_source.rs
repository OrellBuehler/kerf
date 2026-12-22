//! `FrameSource`: decoded frames for a plan's layers from **long-lived `ffmpeg` runs** and a
//! frame cache, instead of one spawn per frame (A1b-2; design `.claude/plans/a1-design.md` §1).
//!
//! A **run** is one `ffmpeg` decoding a file forward from a seek ([`run_args`]): every frame it
//! writes to its `yuv4mpegpipe` stdout is paired, by number, with the timestamp `showinfo` prints
//! for it on stderr, and goes into the [`FrameCache`] under `(file identity, pts in ticks)`. A
//! request is answered from the cache when the cache can *prove* the answer (`covers_from`), and
//! otherwise [`route`]d: read an existing run forward, start one, restart one, or decode a
//! one-shot frame — the pure rules are `router`'s, this module only does what they say:
//!
//! * **Picks.** `Pick::AtOrAfter(t)` is the first frame at or after [`seek_ticks`]`(t, tb)` —
//!   what the still's `-ss` returns, so a frame from a run is the frame [`decode_layer`] would
//!   have decoded, byte for byte (the parity harness checks every case both ways) **for the files
//!   a run can be proved equal for** (below). `Before` and `Fps` are a cursor's (A1b-3) and come
//!   back `Unsupported`; a still image is decoded once, without a seek, and cached. The time base
//!   is learned from a file's first run; until then a request can only start one.
//! * **Where a run cannot be proved equal to the one-shot, the file is decoded one-shot**
//!   (`State::distrusted`, from the first thing that shows it): a container that is not MP4 /
//!   Matroska and a file whose sync samples are not keyframes (intra refresh), both before any
//!   run; then a B frame (a seek into the frames a keyframe leads returns the keyframe, where a
//!   run that read through has the frame itself), a first frame a whole interval or more past its
//!   seek, and a file that contradicts itself (see `run_reader`).
//! * **A run's first frame covers from its seek tick** (within a frame interval of it; a frame
//!   that landed later marks the file instead and claims nothing before itself); every later
//!   frame covers from the tick after the one before it. A run that ends cleanly records the file's end
//!   ([`FrameCache::mark_end`]), so a time past the last frame is `Ok(None)` without a decode, as
//!   FFmpeg's still draws nothing there; a clean run that wrote **no** frame is a seek past the
//!   end (`mark_end(seek_tick - 1)`), and a run that exits non-zero without a frame is a failed
//!   start, never an end.
//! * **The file identity is captured at spawn** and carried by the run, so frames decoded from a
//!   file replaced mid-run are never filed under the new file's identity.
//! * **Nothing waits forever.** The reaper thread kills a run that is wanted but silent for
//!   [`FrameSourceConfig::first_frame_timeout`] (no frame yet) or
//!   [`FrameSourceConfig::frame_timeout`] (between frames, counted from when the run was last
//!   asked for more) and one idle for [`FrameSourceConfig::idle_kill`]; a run that closes its
//!   output and does not exit is killed after `EXIT_GRACE`; no process is started or waited
//!   for with the state lock held (`spawn`, `stop`); a request gives up after
//!   [`FrameSourceConfig::request_timeout`] (`Exact`: the one-shot's own 30 s). A run reads
//!   ahead only as far as it was asked (plus a byte-bounded read-ahead for `Forward`): past that
//!   it blocks, the pipe fills and `ffmpeg` idles.
//! * **Runs decode in software, as the one-shot does** (no `-hwaccel`): a hardware decoder is
//!   not always the software one (a ProRes 4:2:2 10-bit frame through FFmpeg's Vulkan decoder
//!   differed on 79 of 80 times, by up to 24 levels), and the one-shot is the contract.
//! * **The path can be off.** The first use runs a **self-test** ([`self_test`]): a tiny file on
//!   a fine time base made with `ffmpeg`'s own encoder, decoded with the production flags, every
//!   pts expected exactly. If it fails (a build whose `showinfo`, `-ss` or time base behave
//!   otherwise than the two measured, 6.1.1 and 9.0.2; `passthrough` is spelled with the engine's
//!   `fps_mode_flag()`, so an FFmpeg before 5.1 is judged on what it does, not on a flag it
//!   lacks) the whole process falls back to [`decode_layer`] — one spawn per frame, A0's path —
//!   rather than trust timestamps it cannot read. `KERF_FRAME_SOURCE=oneshot` does the same on
//!   purpose.
//! * **Errors are per frame**: `Unsupported`, `Decode`, a timeout or `Busy` (the thrash guard)
//!   mean the caller renders *that* frame through FFmpeg; `Ok(None)` is "no frame".
//!
//! Interactive role only (A2–A6): normal priority, no `cpu::lease`, the CPU budget's thread cap
//! divided among the runs alive at spawn. The export role (A7) is a `FrameCursor`'s.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdout, Stdio};
use std::sync::atomic::{self, AtomicU64};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use kerf_core::{seek_ticks, Pick, PlanLayer, Rational};

use crate::frame_cache::{CacheStats, DecodeFormat, FrameCache, FrameKey, Lookup, SourceId, DEFAULT_CAP_BYTES};
use crate::gpu::GpuError;
use crate::router::{route, Intent, Request, Route, RunId, RunState, StartOutcome, ThrashGuard, Ticket};
use crate::showinfo::{plain_log_env, ShowFrame, ShowinfoParser};
use crate::source::{decode_layer, YuvFrame, DECODE_TIMEOUT, MAX_SIDE};
use crate::y4m::{Y4mError, Y4mReader};

/// How a frame is wanted (the router's [`Intent`], from the caller's point of view).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hint {
    /// One frame to look at (an agent's `preview_timeline`): never takes a run from anyone.
    Exact,
    /// The playhead is being dragged.
    Scrub,
    /// Playback at `fps`: frame after frame, read ahead.
    Forward { fps: f64 },
    /// The frame will be wanted soon (the first of the next clip, past a cut): have a run
    /// waiting for it. **Draws nothing and waits for nothing**: a call is `Ok(None)` per layer
    /// whatever became of the frame. It only ever uses a spare slot (never stops a run anyone
    /// may be reading), does nothing for a frame the cache or a run already covers, and opens the
    /// file's two probes (its container, its seek points: 50 ms between them, once a file) so the
    /// request that follows pays for neither. Not a hint a compositor can render with: asking
    /// for a frame with it is `Unsupported`.
    Prefetch,
}

impl Hint {
    fn intent(self) -> Intent {
        match self {
            Hint::Exact => Intent::Exact,
            Hint::Scrub => Intent::Scrub,
            Hint::Forward { .. } => Intent::Forward,
            Hint::Prefetch => Intent::Prefetch,
        }
    }
}

/// Limits and deadlines. [`Default`] is the design's numbers (and `KERF_FRAME_CACHE_MB`).
#[derive(Debug, Clone)]
pub struct FrameSourceConfig {
    /// The frame cache's cap in bytes.
    pub cache_bytes: usize,
    /// A run nobody has used for this long is stopped.
    pub idle_kill: Duration,
    /// A run that is wanted and has produced no frame for this long is killed.
    pub first_frame_timeout: Duration,
    /// The same between frames.
    pub frame_timeout: Duration,
    /// How long a `Scrub` / `Forward` request waits before the caller falls back.
    pub request_timeout: Duration,
    /// How far ahead a `Forward` run may read, in bytes of frames.
    pub read_ahead_bytes: usize,
    /// One-shot decodes (`Exact` requests no run can serve) at once.
    pub max_oneshots: usize,
}

impl Default for FrameSourceConfig {
    fn default() -> Self {
        let cache_bytes = std::env::var("KERF_FRAME_CACHE_MB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&mb| mb > 0)
            .map_or(DEFAULT_CAP_BYTES, |mb| mb.saturating_mul(1 << 20));
        Self {
            cache_bytes,
            idle_kill: Duration::from_secs(20),
            first_frame_timeout: Duration::from_secs(30),
            frame_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(5),
            read_ahead_bytes: 48 << 20,
            max_oneshots: 2,
        }
    }
}

/// What the source has done, for logs and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceStats {
    pub cache: CacheStats,
    /// Runs alive now.
    pub runs: usize,
    /// Runs started, in all.
    pub spawned: u64,
    /// Starts that stopped a live run to take its place.
    pub replaced: u64,
    /// Requests served by reading a run forward.
    pub reused: u64,
    /// One-shot decodes (an `Exact` no run could serve, a disabled path, an unprobed format).
    pub oneshots: u64,
    /// Requests that gave up on runs and decoded one-shot after repeated misses.
    pub fallbacks: u64,
    /// Runs started by a [`Hint::Prefetch`] (they are in `spawned` too).
    pub prefetched: u64,
    /// Files decoded one-shot because a run found something no run could be proved equal to it
    /// on (see `run_reader`).
    pub distrusted: usize,
}

/// What became of a run.
#[derive(Debug, Clone, PartialEq)]
enum Life {
    /// Spawned, no frame yet.
    Starting,
    Streaming,
    /// Its stdout ended and it exited 0.
    Ended,
    /// It died, was killed, or could not be read.
    Failed(String),
}

struct Run {
    id: RunId,
    /// The identity of the file when the run was spawned.
    file: SourceId,
    /// The seek, in seconds, and its tick once the time base is known.
    seek: f64,
    seek_tick: Option<i64>,
    /// The tick just past the last frame produced (the seek tick before the first).
    head: i64,
    /// Produce frames until one at or past this tick has been read.
    want: i64,
    /// Frames before this tick were only passed: they go in cold.
    warm_from: i64,
    life: Life,
    frames: u64,
    waiters: u32,
    last_used: Instant,
    last_progress: Instant,
    ticket: Option<Ticket>,
    /// `None` while the process is being started (off the lock).
    child: Option<Arc<Mutex<Child>>>,
    ended_at: Option<Instant>,
}

impl Run {
    fn alive(&self) -> bool {
        matches!(self.life, Life::Starting | Life::Streaming)
    }

    /// Somebody is waiting for this run to produce more: it has not made its first frame, or it
    /// has not reached the tick it was asked for.
    fn wanted(&self) -> bool {
        self.head <= self.want || self.frames == 0
    }

    /// Ask the run to read on to `tick`. A run parked at what it was asked for has made no
    /// progress for as long as it was parked, and the reaper's silence clock must not count
    /// that: it starts when the run is wanted again.
    fn want_to(&mut self, tick: i64) {
        let was_wanted = self.wanted();
        self.want = self.want.max(tick);
        if !was_wanted && self.wanted() {
            self.last_progress = Instant::now();
        }
    }
}

/// What a file's runs taught: its time base and the ticks in one frame.
#[derive(Debug, Clone, Copy)]
struct FileInfo {
    time_base: Rational,
    frame_ticks: i64,
}

struct State {
    cache: FrameCache,
    runs: Vec<Run>,
    files: HashMap<SourceId, FileInfo>,
    /// Files whose frames come from A0's one-shot decode from now on, and why: a fact about the
    /// file that no run of it will change (its seeks land late, it shows frames out of decode
    /// order, its timestamps cannot be read, its pictures differ from run to run). The
    /// one-shot is the contract and these are the files a run cannot be proved equal to it for.
    distrusted: HashMap<SourceId, &'static str>,
    guard: ThrashGuard,
    next_id: u64,
    oneshots: usize,
    stats: SourceStats,
    closed: bool,
    /// Which files were released, and when: a request fails on a file released after it began,
    /// instead of routing to a fresh run of it as it does when a *router* stopped its run.
    released: Releases,
}

/// When each file was last released: the number of releases so far including that one
/// (`Shared::releases`), and the time (to forget it once no request that began before it can still
/// be waiting).
#[derive(Default)]
struct Releases(HashMap<SourceId, (u64, Instant)>);

impl Releases {
    fn note(&mut self, source: SourceId, count: u64, at: Instant) {
        self.0.insert(source, (count, at));
    }

    /// Whether `source` was released after a request began, which read `born` releases then: a
    /// request that began after the release (`born` is its count or more) is an ordinary one.
    fn since(&self, source: SourceId, born: u64) -> bool {
        self.0.get(&source).is_some_and(|&(count, _)| count > born)
    }

    /// Forget the releases `memory` or more before `now`.
    fn forget(&mut self, now: Instant, memory: Duration) {
        self.0.retain(|_, (_, at)| now.saturating_duration_since(*at) < memory);
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    config: FrameSourceConfig,
    epoch: Instant,
    /// The calls of [`FrameSource::release`] so far. A request reads it before anything else it
    /// does (the probes that come before its first lock take seconds on a loaded machine), and
    /// `release` bumps it under the state lock.
    releases: AtomicU64,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }
}

/// Decoded frames for plan layers. See the [module](self). Create one per process with
/// [`FrameSource::new`] and share the `Arc`; every call blocks, so make them from blocking-pool
/// threads, never under the project lock.
pub struct FrameSource {
    shared: Arc<Shared>,
}

/// The `ffmpeg` argv of a run of `path` (before the CPU cap): the production flags the self-test
/// checks. `seek` is the text of the input `-ss` as the caller spells it (a still's
/// `kerf_core::seek_arg`, the export's `FpsPick::seek_arg`), `None` for a run from the head with
/// no `-ss`. `passthrough` is spelled with the engine's `fps_mode_flag()`. `hwaccel` is `None` for
/// the router's runs: they decode in software, as the one-shot does.
///
/// The trailing `setpts=N/TB` follows `showinfo` (which prints the file's own pts) and only keeps
/// the muxer quiet: for a file with repeated timestamps its "Non-monotonic DTS" warning is logged
/// from another thread in the middle of a `showinfo` line (the log is locked a call at a time, so
/// the line loses its prefix and the frame is not found) — 5 runs in 200 on a repeated-pts mkv.
pub fn run_args(path: &str, seek: Option<&str>, hwaccel: Option<&str>) -> Vec<String> {
    run_args_in(path, seek, hwaccel, DecodeFormat::Yuv420p8)
}

/// [`run_args`] for a run that hands the frames over in `format`. A 4:4:4 run (a layer drawn from its full-resolution chroma,
/// [`kerf_core::PlanLayer::wide_chroma`]) converts nothing: the planes are the decoder's, as the export's chain receives them.
pub fn run_args_in(path: &str, seek: Option<&str>, hwaccel: Option<&str>, format: DecodeFormat) -> Vec<String> {
    run_args_full(
        path,
        seek,
        hwaccel,
        kerf_core::fps_mode_flag(),
        format,
        kerf_core::chroma_reset(),
    )
}

#[cfg(test)]
fn run_args_with(path: &str, seek: Option<&str>, hwaccel: Option<&str>, fps_mode: &str) -> Vec<String> {
    run_args_full(path, seek, hwaccel, fps_mode, DecodeFormat::Yuv420p8, "")
}

fn run_args_full(
    path: &str,
    seek: Option<&str>,
    hwaccel: Option<&str>,
    fps_mode: &str,
    format: DecodeFormat,
    reset: &str,
) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-nostats", "-nostdin", "-loglevel", "info"]
        .map(String::from)
        .into();
    if let Some(h) = hwaccel {
        args.extend(["-hwaccel".to_string(), h.to_string()]);
    }
    args.extend(["-copyts", "-start_at_zero"].map(String::from));
    if let Some(seek) = seek {
        args.extend(["-ss".to_string(), seek.to_string()]);
    }
    args.extend(["-i".to_string(), path.to_string()]);
    let chain = match format {
        DecodeFormat::Yuv420p8 => "showinfo=checksum=0,scale=out_range=tv,setpts=N/TB",
        DecodeFormat::Yuv444p8 => "showinfo=checksum=0,setpts=N/TB",
    };
    args.extend(
        [
            "-an",
            "-sn",
            "-dn",
            "-map",
            "0:v:0",
            "-vf",
            &format!("{reset}{chain}"),
            fps_mode,
            "passthrough",
            "-f",
            "yuv4mpegpipe",
            "-pix_fmt",
            format.pix_fmt(),
            "pipe:1",
        ]
        .map(String::from),
    );
    args
}

/// Ticks in one frame at `fps` on `tb`, at least one (one tick when the rate is unknown).
fn frame_ticks(fps: Option<f64>, tb: Rational) -> i64 {
    fps.filter(|f| f.is_finite() && *f > 0.0)
        .map_or(1, |f| (f64::from(tb.den) / (f64::from(tb.num) * f)).round() as i64)
        .max(1)
}

/// How many ticks past a seek the first frame of a run may be before the landing counts as late:
/// a whole frame interval or more, **allowing for the ticks the interval is rounded to**. A frame
/// is `x` ticks (33.33 for 30 fps on a millisecond time base) and the frames are `floor(x)` and
/// `ceil(x)` apart, so the first frame at or after a seek is up to `ceil(x) - 1` ticks away
/// without anything having been skipped; `ceil(x)` is the first distance that cannot be a gap's
/// remainder (a rounded `x` marked healthy 30, 29.97 and 120 fps files whenever a seek fell just
/// after a 34 ms gap's start). The tiny factor keeps float noise in `x` (an exact 1001 that prints
/// as 1001.0000000000001) from rounding up a tick. One tick when the rate is unknown.
fn late_ticks(fps: Option<f64>, tb: Rational) -> i64 {
    fps.filter(|f| f.is_finite() && *f > 0.0)
        .map_or(1, |f| {
            (f64::from(tb.den) / (f64::from(tb.num) * f) * (1.0 - 1e-5)).ceil() as i64
        })
        .max(1)
}

/// Whether the path is on: `KERF_FRAME_SOURCE=oneshot` turns it off, and so does a failed
/// [`self_test`] (once per process).
pub(crate) fn path_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        if std::env::var("KERF_FRAME_SOURCE").is_ok_and(|v| v.eq_ignore_ascii_case("oneshot")) {
            tracing::info!("frame source: one-shot decodes (KERF_FRAME_SOURCE)");
            return false;
        }
        match self_test() {
            Ok(()) => true,
            Err(why) => {
                tracing::warn!("frame source: the run self-test failed, decoding one frame per spawn: {why}");
                false
            }
        }
    })
}

/// Make a tiny clip on a fine time base (`mpeg4` at 30000/1001 in mp4, 1/30000: frame `k` at
/// pts `1001 * k`), decode it with the production [`run_args`] from frame 5 and check that the
/// frames and the timestamps are exactly the ones expected. `Err` names what was wrong.
pub fn self_test() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("kerf-frame-source-{}-{}", std::process::id(), unique()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("a scratch directory: {e}"))?;
    // Every caller of the first frame waits behind this: an ffmpeg that hangs must not hang it.
    let deadline = Instant::now() + SELF_TEST_TIMEOUT;
    let result = (|| {
        let clip = dir.join("selftest.mp4");
        let status = kerf_core::ffmpeg_command()
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=64x48:rate=30000/1001")
            .args([
                "-frames:v",
                "12",
                "-c:v",
                "mpeg4",
                "-video_track_timescale",
                "30000",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&clip)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not run ffmpeg: {e}"))
            .and_then(|c| wait_until(&Mutex::new(c), deadline))?;
        if !status.success() {
            return Err(format!("making the test clip: {status}"));
        }
        let mut cmd = kerf_core::ffmpeg_command();
        cmd.args(run_args(
            &clip.to_string_lossy(),
            Some(&kerf_core::seek_arg(5.0 * 1001.0 / 30000.0)),
            None,
        ));
        let mut child = plain_log_env(&mut cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not run ffmpeg: {e}"))?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("the pipes were not captured".into());
        };
        let child = Arc::new(Mutex::new(child));
        // Reading blocks until the pipes close: the watchdog closes them at the deadline.
        let watched = Arc::clone(&child);
        let watchdog = std::thread::spawn(move || wait_until(&watched, deadline));
        let err = std::thread::spawn(move || {
            let mut parser = ShowinfoParser::new();
            let mut shown = Vec::new();
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                match parser.line_lossy(&line) {
                    Ok(Some(f)) => shown.push(f),
                    Ok(None) => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            Ok(shown)
        });
        let mut reader = Y4mReader::new(stdout, (64, 48));
        let mut frames = 0;
        let read = loop {
            match reader.next_frame() {
                Ok(Some(_)) => frames += 1,
                Ok(None) => break Ok(()),
                Err(e) => break Err(e.to_string()),
            }
        };
        let status = watchdog.join().map_err(|_| "the self-test watchdog panicked".to_string())??;
        let shown = err.join().map_err(|_| "the stderr reader panicked".to_string())??;
        read?;
        if !status.success() {
            return Err(format!("the run exited {status}"));
        }
        if let Some(odd) = shown.iter().find(|f| !f.in_decode_order()) {
            // `mpeg4` without B-frames makes I and P pictures only: a build that does not print
            // the picture type would put every file's B-frames past the check in `run_reader`.
            return Err(format!(
                "frame {} reported as a {:?} picture, expected I or P",
                odd.n, odd.pict
            ));
        }
        let pts: Vec<i64> = shown.iter().map(|f| f.pts).collect();
        let expected: Vec<i64> = (5..12).map(|k| 1001 * k).collect();
        let tb = shown.first().map(|f| f.time_base);
        if frames != 7 || pts != expected || tb != Some(Rational { num: 1, den: 30000 }) {
            return Err(format!(
                "{frames} frames with pts {pts:?} on {tb:?}, expected 7 with {expected:?} on 1/30000"
            ));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// How long the self-test may take, both of its ffmpegs together.
const SELF_TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Wait for `child` to exit, killing it (and reaping it) at `deadline`. The lock is held only for
/// each poll, so a watchdog's `kill` is never kept out by a wait.
pub(crate) fn wait_until(child: &Mutex<Child>, deadline: Instant) -> Result<std::process::ExitStatus, String> {
    loop {
        let mut c = child.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match c.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = c.kill();
                let _ = c.wait();
                return Err("ffmpeg did not exit in time".into());
            }
            Ok(None) => {}
            Err(e) => return Err(format!("waiting for ffmpeg: {e}")),
        }
        drop(c);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// Make sure the cache holds the file's range flag for a layer whose placement may need it: an asset that did not record its
/// range, where the composite's range is negotiated, is judged by the file ([`kerf_core::source_is_full_range`]), and the
/// compositor only ever *reads* that answer (`source_is_full_range_known`: a render never spawns a process). The decode is
/// where the file is looked at — a session's check, a scrubbed frame, a cursor's frame — so it is where an answer is made
/// to exist, for a file seen for the first time **and for one replaced since** (the cache is keyed by the file's size and
/// modified time). One `ffprobe` then, a cache hit (a `stat`) after; the same probe as the file's other traits, so on a
/// file the decode has looked at it costs nothing. Call it from a thread that is not drawing: it may block on that probe.
pub(crate) fn warm_range(layer: &PlanLayer) {
    if layer.stream.color_range.is_none() && layer.animated.is_some_and(|a| a.places) {
        let _ = kerf_core::source_is_full_range(Path::new(&layer.path));
    }
}

/// The filters that make a still's copy (`None` for any other layer, and for a still whose copy is not worked out).
fn copy_filters(layer: &PlanLayer) -> Option<String> {
    crate::source::copy_of(layer).ok().flatten().map(|c| c.filters)
}

/// Why runs are not trusted on the file at `path` before one has started, or `None`. Runs are
/// proved against the one-shot decode on MP4 / Matroska only (a transport stream seeks to a later
/// keyframe, and a run from 0 would not; AVI and the rest guess their timestamps), and only where
/// a seek decodes from a keyframe (`kerf_core::source_seek_points_are_keyframes`; with intra
/// refresh it starts late, and a run that read through has the frames the seek skipped).
fn unproven_for_runs(path: &Path) -> Option<&'static str> {
    if !kerf_core::source_is_indexed_container(path) {
        return Some("not an MP4 / Matroska file (its seeks and timestamps are not the ones a run is checked against)");
    }
    if !kerf_core::source_seek_points_are_keyframes(path) {
        return Some("a seek into it does not decode from a keyframe (intra refresh), where a run reads the frames it skips");
    }
    None
}

impl FrameSource {
    pub fn new(config: FrameSourceConfig) -> Arc<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                cache: FrameCache::new(config.cache_bytes),
                runs: Vec::new(),
                files: HashMap::new(),
                distrusted: HashMap::new(),
                guard: ThrashGuard::new(),
                next_id: 0,
                oneshots: 0,
                stats: SourceStats::default(),
                closed: false,
                released: Releases::default(),
            }),
            changed: Condvar::new(),
            config,
            epoch: Instant::now(),
            releases: AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new()
            .name("kerf-frame-reaper".into())
            .spawn(move || reaper(&weak));
        Arc::new(Self { shared })
    }

    /// Whether frames come from runs (`false`: one spawn per frame, see [`self_test`]).
    pub fn runs_enabled(&self) -> bool {
        path_enabled()
    }

    /// The frame each layer shows, decoded side by side; `None` where the source has no frame.
    /// Layers asking for the same frame of the same file share one decode.
    pub fn frames(&self, layers: &[PlanLayer], hint: Hint) -> Result<Vec<Option<Arc<YuvFrame>>>, GpuError> {
        // One request per distinct frame: two layers of one shot are one decode.
        let mut distinct: Vec<usize> = Vec::new();
        let mut of: Vec<usize> = Vec::with_capacity(layers.len());
        for l in layers {
            let same = distinct.iter().position(|&d| {
                layers[d].path == l.path
                    && layers[d].pick == l.pick
                    && layers[d].is_image == l.is_image
                    && layers[d].wide_chroma == l.wide_chroma
                    && copy_filters(&layers[d]) == copy_filters(l)
            });
            of.push(same.unwrap_or_else(|| {
                distinct.push(of.len());
                distinct.len() - 1
            }));
        }
        let decoded: Vec<Result<Option<Arc<YuvFrame>>, GpuError>> = if let [only] = distinct[..] {
            vec![self.frame(&layers[only], hint)]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = distinct
                    .iter()
                    .map(|&d| scope.spawn(move || self.frame(&layers[d], hint)))
                    .collect();
                handles
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .unwrap_or_else(|_| Err(GpuError::Decode("a decode thread panicked".into())))
                    })
                    .collect()
            })
        };
        let decoded: Vec<Option<Arc<YuvFrame>>> = decoded.into_iter().collect::<Result<_, _>>()?;
        // (The last thing before the composite, so that a file replaced while the decode waited is the one asked about.)
        for layer in layers {
            warm_range(layer);
        }
        Ok(of.into_iter().map(|i| decoded[i].clone()).collect())
    }

    /// A still's copy: the scaled copy its graph makes of the file or the fit picture ahead of its placement
    /// ([`crate::source::copy_of`]), made by FFmpeg once and kept apart from the frames ([`crate::copies`]). An export frame's pick is the `fps`
    /// filter's, which a still's single picture does not change, so this does not look at it: the caller has decided the frame is drawn.
    /// `wait` says what to do about a copy that is not made yet (see [`crate::copies::Wait`]).
    pub fn still_copy(&self, layer: &PlanLayer, wait: crate::copies::Wait) -> Result<Option<Arc<YuvFrame>>, GpuError> {
        crate::copies::copy(layer, wait)
    }

    /// The frame one layer shows.
    pub fn frame(&self, layer: &PlanLayer, hint: Hint) -> Result<Option<Arc<YuvFrame>>, GpuError> {
        let born = self.shared.releases.load(atomic::Ordering::Acquire);
        let (w, h) = (layer.stream.width, layer.stream.height);
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(GpuError::Unsupported(format!(
                "{}: a {w}x{h} picture (the compositor takes 1 to {MAX_SIDE} px a side)",
                layer.path
            )));
        }
        let Pick::AtOrAfter(t) = layer.pick else {
            return Err(GpuError::Unsupported(format!(
                "{}: a {:?} pick (a cursor's; the frame source answers AtOrAfter)",
                layer.path, layer.pick
            )));
        };
        if hint == Hint::Prefetch {
            return self.prefetch(layer, t).map(|()| None);
        }
        // A still's copy is FFmpeg's picture of the file, kept apart from the frames. A caller that is not settled on the frame (a drag, playback)
        // is not made to wait for the child that makes it: it is started and the caller told `Busy`, as a run that cannot keep up is.
        if crate::source::copy_of(layer)?.is_some() {
            let wait = if hint == Hint::Exact {
                crate::copies::Wait::Decode
            } else {
                crate::copies::Wait::Never
            };
            return crate::copies::copy(layer, wait);
        }
        // A disabled path, and an asset that never recorded its pixel format (whose alpha only
        // A0's second decode can rule out), decode one-shot.
        if !path_enabled() || layer.stream.pix_fmt.is_none() {
            return self.oneshot(layer);
        }
        if let Some(fmt) = layer.stream.pix_fmt.as_deref() {
            if kerf_core::model::pix_fmt_layout(fmt).is_none() {
                return Err(GpuError::Unsupported(format!(
                    "{}: the pixel format {fmt} is not one known to be opaque (it may carry alpha)",
                    layer.path
                )));
            }
        }
        let source = SourceId::of_layer(layer);
        if layer.is_image {
            return self.image(layer, source);
        }
        if unproven_for_runs(Path::new(&layer.path)).is_some() {
            return self.oneshot(layer);
        }
        let frame_bytes = source.format.frame_len(w, h).unwrap_or(0);
        let deadline = Instant::now()
            + if hint == Hint::Exact {
                DECODE_TIMEOUT
            } else {
                self.shared.config.request_timeout
            };
        let mut st = self.shared.lock();
        let mut starts = 0;
        // The run this request started or is reading, to read its outcome.
        let mut mine: Option<RunId> = None;
        // Waiting on another request's starting run before the time base was known: once it is,
        // route this target properly instead of reading that run forward however far it is.
        let mut joined_blind = false;
        loop {
            if st.closed {
                return Err(GpuError::Decode("the frame source was released".into()));
            }
            if st.released.since(source, born) {
                return Err(GpuError::Decode(format!("{}: the file was released", layer.path)));
            }
            let info = st.files.get(&source).copied();
            if st.distrusted.contains_key(&source) {
                drop(st);
                return self.oneshot(layer);
            }
            let target = info.map(|i| seek_ticks(t, i.time_base));
            if joined_blind && target.is_some() {
                joined_blind = false;
                mine = None;
            }
            if let Some(target) = target {
                match st.cache.at_or_after(source, target) {
                    Lookup::Hit(hit) => {
                        touch(&mut st, mine);
                        return Ok(Some(hit.frame));
                    }
                    Lookup::PastEnd => return Ok(None),
                    Lookup::Miss => {}
                }
            }
            // What became of the run this request is waiting on.
            if let Some(id) = mine {
                match st.runs.iter().find(|r| r.id == id).map(|r| (r.life.clone(), r.frames)) {
                    // A run joined before the file's time base was known is another request's, at
                    // a seek that is not known to be anywhere near this one's target: that it ended
                    // (or failed) with no frame says nothing about this one. Route it afresh.
                    Some((Life::Ended | Life::Failed(_), 0)) if joined_blind => {
                        mine = None;
                        joined_blind = false;
                    }
                    Some((Life::Ended, 0)) => return Ok(None),
                    Some((Life::Failed(why), _)) => {
                        return Err(GpuError::Decode(format!("{}: {why}", layer.path)));
                    }
                    Some((Life::Ended, _)) | None => mine = None,
                    Some((Life::Starting | Life::Streaming, _)) => {
                        // It read past the target and the cache still cannot prove the frame
                        // (a seek that landed late, or a passed frame not kept): this run will
                        // not answer, so route again — an earlier start, or after two, A0's
                        // decode.
                        let passed = target.is_some_and(|tg| st.runs.iter().any(|r| r.id == id && r.frames > 0 && r.head > tg));
                        if passed {
                            mine = None;
                        }
                    }
                }
            }
            if mine.is_none() {
                // A run of this file already heading for the frame (another request's): wait on it.
                let heading = st
                    .runs
                    .iter()
                    .find(|r| {
                        r.file == source
                            && r.alive()
                            && match target {
                                Some(tg) => r.head <= tg && r.want >= tg,
                                None => r.life == Life::Starting,
                            }
                    })
                    .map(|r| r.id);
                if let Some(id) = heading {
                    mine = Some(id);
                    joined_blind = target.is_none();
                } else if starts >= 2 {
                    // Two runs and still no proof (a seek that lands late on every try):
                    // A0's decode is the reference anyway.
                    st.stats.fallbacks += 1;
                    drop(st);
                    return self.oneshot(layer);
                } else {
                    let req = Request {
                        file: source,
                        target: target.unwrap_or(0),
                        frame_ticks: info.map_or(1, |i| i.frame_ticks),
                        proxy: layer.source.proxy,
                        intent: hint.intent(),
                        frame_bytes,
                        cache_cap: self.shared.config.cache_bytes,
                    };
                    let states = run_states(&st);
                    let route = route(&states, &req);
                    let now = self.shared.now();
                    let ticket = st.guard.check(req.intent, &route, now)?;
                    let fps = layer.stream.fps.filter(|f| f.is_finite() && *f > 0.0);
                    let lead_secs = |lead: u32| fps.map_or(0.0, |f| f64::from(lead) / f);
                    let ahead = read_ahead(hint, &self.shared.config, frame_bytes, req.frame_ticks);
                    match route {
                        Route::Reuse(id) => {
                            st.stats.reused += 1;
                            if let (Some(run), Some(tg)) = (st.runs.iter_mut().find(|r| r.id == id), target) {
                                run.want_to(tg.saturating_add(ahead));
                                run.warm_from = run.warm_from.min(tg);
                            }
                            mine = Some(id);
                            self.shared.changed.notify_all();
                        }
                        Route::Start { evict, lead } => {
                            if let Some(e) = evict {
                                st.stats.replaced += 1;
                                stop(&mut st, e.run);
                            }
                            let warm = target.map(|tg| req.warm_from(&route).min(tg));
                            let seek = t - lead_secs(lead);
                            let (back, spawned) = self.spawn(st, layer, source, seek, ticket, info, warm);
                            st = back;
                            mine = Some(spawned?);
                            want_ahead(&mut st, mine, target, ahead);
                            starts += 1;
                        }
                        Route::Restart { run, lead } => {
                            st.stats.replaced += 1;
                            stop(&mut st, run);
                            let warm = target.map(|tg| req.warm_from(&route).min(tg));
                            let seek = t - lead_secs(lead);
                            let (back, spawned) = self.spawn(st, layer, source, seek, ticket, info, warm);
                            st = back;
                            mine = Some(spawned?);
                            want_ahead(&mut st, mine, target, ahead);
                            starts += 1;
                        }
                        Route::OneShot => {
                            drop(st);
                            return self.oneshot(layer);
                        }
                        Route::Skip | Route::Busy => {
                            return Err(GpuError::Busy(format!("{}: every decode run is in use", layer.path)))
                        }
                    }
                }
            }
            // Wait for the run to move, holding it against eviction meanwhile.
            let now = Instant::now();
            if now >= deadline {
                return Err(GpuError::Decode(format!(
                    "{}: no frame at {t:.6} s within {:.1} s",
                    layer.path,
                    self.shared.config.request_timeout.as_secs_f64()
                )));
            }
            set_waiting(&mut st, mine, 1);
            if let (Some(id), Some(tg)) = (mine, target) {
                if let Some(run) = st.runs.iter_mut().find(|r| r.id == id) {
                    run.want_to(tg);
                }
            }
            let (back, _) = self
                .shared
                .changed
                .wait_timeout(st, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st = back;
            set_waiting(&mut st, mine, -1);
        }
    }

    /// [`Hint::Prefetch`] for one layer at `t`: have a run waiting at its frame, if a run can be
    /// had for it. Nothing here waits for a frame or decodes one on its own; the probes it runs
    /// (container, seek points) are the ones the request that follows would run, cached, so it
    /// belongs on a thread that may block for them, never under a lock.
    ///
    /// A file the runs cannot be proved equal to the one-shot for (the probes say, or a run found
    /// out) is left alone: a one-shot decode is not worth doing for a frame nobody asked for yet. A
    /// still image is decoded and cached (it is one cheap decode, and the frame is the file).
    fn prefetch(&self, layer: &PlanLayer, t: f64) -> Result<(), GpuError> {
        // A still's copy is made on a thread of its own, one at a time, if it is not made (`Busy` is the answer to a caller that waits
        // for nothing, and there is none here).
        // (A moving still whose copy is not worked out for a render size is drawn from that copy once it is: its original is not decoded for nothing.)
        match crate::source::copy_of(layer) {
            Ok(Some(_)) => {
                let _ = crate::copies::copy(layer, crate::copies::Wait::Never);
                return Ok(());
            }
            Err(_) => return Ok(()),
            Ok(None) => {}
        }
        let Some(fmt) = layer.stream.pix_fmt.as_deref() else {
            return Ok(());
        };
        if !path_enabled() || kerf_core::model::pix_fmt_layout(fmt).is_none() {
            return Ok(());
        }
        let source = SourceId::of_layer(layer);
        if layer.is_image {
            // A failed decode is the request's to report, if there is one.
            let _ = self.image(layer, source);
            return Ok(());
        }
        if unproven_for_runs(Path::new(&layer.path)).is_some() {
            return Ok(());
        }
        let frame_bytes = source.format.frame_len(layer.stream.width, layer.stream.height).unwrap_or(0);
        let mut st = self.shared.lock();
        if st.closed || st.distrusted.contains_key(&source) {
            return Ok(());
        }
        let info = st.files.get(&source).copied();
        let target = info.map(|i| seek_ticks(t, i.time_base));
        if let Some(target) = target {
            if !matches!(st.cache.at_or_after(source, target), Lookup::Miss) {
                return Ok(());
            }
        }
        // A run already on its way to the frame, or one starting before the time base is known
        // (whatever it reads first is what the request would have started for).
        let heading = st.runs.iter().any(|r| {
            r.file == source
                && r.alive()
                && match target {
                    Some(tg) => r.head <= tg && r.want >= tg,
                    None => r.life == Life::Starting,
                }
        });
        if heading {
            return Ok(());
        }
        let req = Request {
            file: source,
            target: target.unwrap_or(0),
            frame_ticks: info.map_or(1, |i| i.frame_ticks),
            proxy: layer.source.proxy,
            intent: Intent::Prefetch,
            frame_bytes,
            cache_cap: self.shared.config.cache_bytes,
        };
        if !matches!(route(&run_states(&st), &req), Route::Start { evict: None, lead: 0 }) {
            return Ok(());
        }
        st.stats.prefetched += 1;
        let (mut st, spawned) = self.spawn(st, layer, source, t, None, info, target);
        if let Ok(id) = spawned {
            // The run reads to the frame and parks there; `spawn` counted this call as its first
            // waiter and `attach` gave that back, so it is idle to the router from here on.
            want_ahead(&mut st, Some(id), target, 0);
        }
        drop(st);
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Start a run of `layer`'s file at `seek` seconds and register it. `info` is the file's
    /// time base when known; `warm` the tick from which frames are kept warm.
    ///
    /// **The process is started off the lock**: the run is entered in the table first (no child
    /// yet, so the router and other requests see it starting), the lock is released for the
    /// `spawn` (which can take long where an anti-virus hook sits on process creation), and taken
    /// again to give the run its child. A run stopped meanwhile (released, evicted, killed by the
    /// reaper) has its fresh child killed instead. Returns the guard back, as it was handed in.
    #[allow(clippy::too_many_arguments)]
    fn spawn<'a>(
        &'a self,
        mut st: MutexGuard<'a, State>,
        layer: &PlanLayer,
        source: SourceId,
        seek: f64,
        ticket: Option<Ticket>,
        info: Option<FileInfo>,
        warm: Option<i64>,
    ) -> (MutexGuard<'a, State>, Result<RunId, GpuError>) {
        let seek = seek.max(0.0);
        let mut args = run_args_in(&layer.path, Some(&kerf_core::seek_arg(seek)), None, source.format);
        let live = st.runs.iter().filter(|r| r.alive()).count();
        kerf_core::limit_ffmpeg_args(&mut args, live + 1);
        st.next_id += 1;
        let id = RunId(st.next_id);
        st.stats.spawned += 1;
        let seek_tick = info.map(|i| seek_ticks(seek, i.time_base));
        let now = Instant::now();
        st.runs.push(Run {
            id,
            file: source,
            seek,
            seek_tick,
            head: seek_tick.unwrap_or(i64::MIN),
            want: warm.unwrap_or(i64::MIN),
            warm_from: warm.unwrap_or(i64::MIN),
            life: Life::Starting,
            frames: 0,
            // The request starting it is its first waiter, so that nobody takes the run (it is
            // idle to the router, and the least recently used) while the lock is released below.
            waiters: 1,
            last_used: now,
            last_progress: now,
            ticket,
            child: None,
            ended_at: None,
        });
        drop(st);

        let mut cmd = kerf_core::ffmpeg_command();
        cmd.args(&args);
        let started = plain_log_env(&mut cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not run ffmpeg: {e}"))
            .and_then(|mut child| match (child.stdout.take(), child.stderr.take()) {
                (Some(stdout), Some(stderr)) => Ok((child, stdout, stderr)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err("ffmpeg's pipes were not captured".to_string())
                }
            });

        let st = self.shared.lock();
        self.attach(
            st,
            id,
            source,
            (layer.stream.width, layer.stream.height),
            layer.stream.fps,
            started,
        )
    }

    /// Give the run `id`, entered by [`spawn`](Self::spawn) with no child, the process that was
    /// started for it, and start its reader. A run that did not start, however it failed to
    /// (the process, its pipes, a thread, or the run was stopped or reaped meanwhile), leaves
    /// the table through [`abandon`](Self::abandon).
    fn attach<'a>(
        &'a self,
        mut st: MutexGuard<'a, State>,
        id: RunId,
        source: SourceId,
        expected: (u32, u32),
        fps: Option<f64>,
        started: Result<(Child, ChildStdout, ChildStderr), String>,
    ) -> (MutexGuard<'a, State>, Result<RunId, GpuError>) {
        let (child, stdout, stderr) = match started {
            Ok(parts) => parts,
            Err(why) => {
                let now = self.shared.now();
                let ticket = st.runs.iter_mut().find(|r| r.id == id).and_then(|r| r.ticket.take());
                st.guard.finished(ticket, now, StartOutcome::Failed);
                return self.abandon(st, id, why);
            }
        };
        let child = Arc::new(Mutex::new(child));
        let closed = st.closed;
        match st.runs.iter_mut().find(|r| r.id == id) {
            Some(run) if run.alive() && !closed => {
                run.child = Some(Arc::clone(&child));
                // Handed back to the caller, which counts itself as a waiter under this same hold
                // of the lock.
                run.waiters = run.waiters.saturating_sub(1);
            }
            _ => {
                // Stopped while the process was being started (or reaped: it was wanted and
                // silent, with no child yet to kill, for the whole of a slow start).
                reap_later(child);
                return self.abandon(st, id, "the run was stopped as it started".into());
            }
        }
        let (tx, rx) = mpsc::channel();
        let tail = Arc::new(Mutex::new(String::new()));
        let err_tail = Arc::clone(&tail);
        let _ = std::thread::Builder::new()
            .name("kerf-frame-stderr".into())
            .spawn(move || read_stderr(stderr, &tx, &err_tail, ShowinfoParser::new()));
        let weak = Arc::downgrade(&self.shared);
        let reading = Arc::clone(&child);
        let reader = std::thread::Builder::new()
            .name("kerf-frame-run".into())
            .spawn(move || run_reader(&weak, id, source, stdout, &rx, &tail, expected, fps, &reading));
        if reader.is_err() {
            return self.abandon(st, id, "could not start a decode thread".into());
        }
        (st, Ok(id))
    }

    /// A run that could not start: out of the table, with the starter's claim on it and its
    /// child if it has one (`stop`), and everybody waiting on the source told, so a request
    /// that joined the starting run routes afresh instead of sleeping out its deadline.
    fn abandon<'a>(
        &'a self,
        mut st: MutexGuard<'a, State>,
        id: RunId,
        why: String,
    ) -> (MutexGuard<'a, State>, Result<RunId, GpuError>) {
        stop(&mut st, id);
        self.shared.changed.notify_all();
        (st, Err(GpuError::Decode(why)))
    }

    /// A still image: decoded once without a seek, kept under its file.
    fn image(&self, layer: &PlanLayer, source: SourceId) -> Result<Option<Arc<YuvFrame>>, GpuError> {
        let key = FrameKey { source, pts: i64::MIN };
        if let Some(frame) = self.shared.lock().cache.get(key) {
            return Ok(Some(frame));
        }
        let frame = self.oneshot(layer)?;
        if let Some(f) = &frame {
            self.shared.lock().cache.insert(key, Arc::clone(f), i64::MIN);
        }
        Ok(frame)
    }

    /// A0's decode of the one frame, bounded in how many run at once.
    fn oneshot(&self, layer: &PlanLayer) -> Result<Option<Arc<YuvFrame>>, GpuError> {
        {
            let mut st = self.shared.lock();
            while st.oneshots >= self.shared.config.max_oneshots.max(1) {
                st = self
                    .shared
                    .changed
                    .wait(st)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            st.oneshots += 1;
            st.stats.oneshots += 1;
        }
        let decoded = decode_layer(layer);
        self.shared.lock().oneshots -= 1;
        self.shared.changed.notify_all();
        Ok(decoded?.map(Arc::new))
    }

    /// A [`FrameCursor`](crate::FrameCursor) for `layer`'s clip: an exclusive run from where its
    /// pick needs it, for the export's picks (`Pick::Fps`) output frame after output frame. It is
    /// not registered with the router and shares no cache: an export reads every frame once.
    /// `Unsupported` where frames from runs are not trusted ([`FrameSource::check_cursor`]).
    pub fn cursor(&self, layer: &PlanLayer, config: crate::CursorConfig) -> Result<crate::FrameCursor, GpuError> {
        self.check_cursor(layer)?;
        crate::FrameCursor::for_layer(layer, config)
    }

    /// Whether [`FrameSource::cursor`] would open a cursor for `layer`, without opening one:
    /// `Unsupported` where frames from runs are not trusted (the self-test failed, the pixel format
    /// was never recorded or is not known to be opaque, the file's container is not indexed, its
    /// seeks do not land on keyframes or a run has marked it). It answers from what is cached about
    /// the file, and for a file not seen yet runs its two probes (`ffprobe`, tens of milliseconds
    /// each, once a file): a caller that is drawing a frame asks it from another thread first.
    pub fn check_cursor(&self, layer: &PlanLayer) -> Result<(), GpuError> {
        if !path_enabled() {
            return Err(GpuError::Unsupported(
                "decode runs are off in this process (the self-test failed)".into(),
            ));
        }
        match layer.stream.pix_fmt.as_deref() {
            None => {
                return Err(GpuError::Unsupported(format!(
                    "{}: the pixel format was never recorded (it may carry alpha)",
                    layer.path
                )))
            }
            Some(fmt) if kerf_core::model::pix_fmt_layout(fmt).is_none() => {
                return Err(GpuError::Unsupported(format!(
                    "{}: the pixel format {fmt} is not one known to be opaque (it may carry alpha)",
                    layer.path
                )))
            }
            Some(_) => {}
        }
        // A still image has no container to be indexed (it probes as `png_pipe`), as in `frame`.
        if !layer.is_image {
            if let Some(why) = unproven_for_runs(Path::new(&layer.path)) {
                return Err(GpuError::Unsupported(format!("{}: {why}", layer.path)));
            }
            let source = SourceId::of_layer(layer);
            if let Some(why) = self.shared.lock().distrusted.get(&source) {
                return Err(GpuError::Unsupported(format!("{}: {why}", layer.path)));
            }
        }
        warm_range(layer);
        Ok(())
    }

    /// Stop every run of `source`'s file, **in every format it is decoded in**, and forget its frames (and what was learned about the
    /// file). A request for the file that is waiting on a run fails (`GpuError::Decode`): it would
    /// otherwise start a new run of a file nobody wants any more as soon as this one's was stopped.
    pub fn release(&self, source: SourceId) {
        let mut st = self.shared.lock();
        let count = self.shared.releases.fetch_add(1, atomic::Ordering::AcqRel) + 1;
        for format in DecodeFormat::ALL {
            let source = SourceId { format, ..source };
            if !st.closed {
                st.released.note(source, count, Instant::now());
            }
            let ids: Vec<RunId> = st.runs.iter().filter(|r| r.file == source).map(|r| r.id).collect();
            for id in ids {
                stop(&mut st, id);
            }
            st.cache.purge(source);
            st.files.remove(&source);
            st.distrusted.remove(&source);
        }
        self.shared.changed.notify_all();
    }

    /// Stop every run and forget every frame.
    pub fn release_all(&self) {
        let children = {
            let mut st = self.shared.lock();
            st.closed = true;
            let children: Vec<_> = st.runs.drain(..).filter_map(|r| r.child).collect();
            st.cache.clear();
            st.files.clear();
            st.distrusted.clear();
            children
        };
        self.shared.changed.notify_all();
        for child in children {
            kill(&child);
        }
    }

    pub fn stats(&self) -> SourceStats {
        let st = self.shared.lock();
        SourceStats {
            cache: st.cache.stats(),
            runs: st.runs.iter().filter(|r| r.alive()).count(),
            distrusted: st.distrusted.len(),
            ..st.stats
        }
    }
}

impl Drop for FrameSource {
    fn drop(&mut self) {
        self.release_all();
    }
}

/// The frames a `Forward` run reads beyond the target: `read_ahead_bytes` worth, at most 24.
fn read_ahead(hint: Hint, config: &FrameSourceConfig, frame_bytes: usize, frame_ticks: i64) -> i64 {
    match hint {
        Hint::Forward { .. } if frame_bytes > 0 => {
            let frames = (config.read_ahead_bytes / frame_bytes).clamp(1, 24) as i64;
            frames.saturating_mul(frame_ticks.max(1))
        }
        _ => 0,
    }
}

fn run_states(st: &State) -> Vec<RunState> {
    st.runs
        .iter()
        .filter(|r| r.alive())
        .map(|r| RunState {
            id: r.id,
            file: r.file,
            head: r.head,
            idle: r.last_used.elapsed().as_secs_f64(),
            busy: r.waiters > 0,
        })
        .collect()
}

/// A fresh run reads `ahead` ticks past the target (a `Forward` request's read-ahead).
fn want_ahead(st: &mut State, run: Option<RunId>, target: Option<i64>, ahead: i64) {
    if let (Some(r), Some(tg)) = (run.and_then(|id| st.runs.iter_mut().find(|r| r.id == id)), target) {
        r.want_to(tg.saturating_add(ahead));
    }
}

fn touch(st: &mut State, run: Option<RunId>) {
    if let Some(r) = run.and_then(|id| st.runs.iter_mut().find(|r| r.id == id)) {
        r.last_used = Instant::now();
    }
}

fn set_waiting(st: &mut State, run: Option<RunId>, by: i32) {
    if let Some(r) = run.and_then(|id| st.runs.iter_mut().find(|r| r.id == id)) {
        r.waiters = r.waiters.saturating_add_signed(by);
        r.last_used = Instant::now();
    }
}

/// Drop a run from the table and kill its child, which is not waited for here (see
/// [`reap_later`]); its reader sees the pipe close and exits.
fn stop(st: &mut State, id: RunId) {
    if let Some(at) = st.runs.iter().position(|r| r.id == id) {
        if let Some(child) = st.runs.remove(at).child {
            reap_later(child);
        }
    }
}

/// Kill and reap a child **off this thread**: `kill` waits for the process to be gone, which a
/// process stuck in a driver call (a hardware decoder) can take its time over, and the callers
/// of this hold the source's lock.
fn reap_later(child: Arc<Mutex<Child>>) {
    let killer = Arc::clone(&child);
    let started = std::thread::Builder::new()
        .name("kerf-frame-kill".into())
        .spawn(move || kill(&killer));
    if started.is_err() {
        if let Ok(mut c) = child.try_lock() {
            let _ = c.kill();
        }
    }
}

pub(crate) fn kill(child: &Mutex<Child>) {
    let mut c = child.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = c.kill();
    let _ = c.wait();
}

/// How long ffmpeg may take to exit after it closed its stdout: past it the child is killed (a
/// run's `wait` must never be unbounded, and under the child's lock it would keep the reaper's
/// `kill` out too).
const EXIT_GRACE: Duration = Duration::from_secs(5);

/// How much of a run's stderr is kept for its error message.
const STDERR_TAIL: usize = 4096;

/// Parse a run's stderr into `showinfo` frames, keeping a tail of the rest for errors. A line
/// `parser` rejects ends the stream of frames with the error (the cache's runs read with the
/// strict [`ShowinfoParser::new`], a cursor's with [`ShowinfoParser::allowing_repeats`]); the pipe
/// is drained regardless, so `ffmpeg` never blocks on it.
pub(crate) fn read_stderr(
    stderr: ChildStderr,
    tx: &Sender<Result<ShowFrame, String>>,
    tail: &Mutex<String>,
    mut parser: ShowinfoParser,
) {
    let mut broken = false;
    for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
        if !broken {
            match parser.line_lossy(&line) {
                Ok(Some(f)) => {
                    if tx.send(Ok(f)).is_err() {
                        broken = true;
                    }
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    broken = true;
                }
            }
        }
        let mut t = tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        t.push_str(&String::from_utf8_lossy(&line));
        t.push('\n');
        if t.len() > STDERR_TAIL {
            let cut = t.len() - STDERR_TAIL;
            let cut = (cut..t.len()).find(|&i| t.is_char_boundary(i)).unwrap_or(t.len());
            t.drain(..cut);
        }
    }
}

/// Record that `source` is decoded one-shot from now on, and why (see `State::distrusted`).
fn note_distrust(st: &mut State, source: SourceId, why: &'static str) {
    if st.distrusted.insert(source, why).is_none() {
        tracing::debug!("frame source: decoding one-shot from now on, {why}");
    }
}

/// [`note_distrust`], for a reader that does not hold the lock, and wakes whoever waits on it.
fn distrust(shared: &Weak<Shared>, source: SourceId, why: &'static str) {
    if let Some(sh) = shared.upgrade() {
        note_distrust(&mut sh.lock(), source, why);
        sh.changed.notify_all();
    }
}

/// The body of a run's reader thread: frames off stdout, timestamps off the stderr channel,
/// both into the cache; then the run's end.
///
/// What a run finds out about the **file** (as opposed to about itself) ends it and is kept: the
/// file is decoded one-shot from then on (`State::distrusted`), because no run of it will be
/// equal to the one-shot decode, or readable at all. That is a first frame that came later than
/// its seek (the demuxer landed on a later keyframe), a picture that is not an I or P frame (B
/// frames are shown out of decode order, and a seek into the frames a keyframe leads returns the
/// keyframe, not the frame at that time — which a run that started earlier would have returned
/// right), a time base or frame count that does not hold together, timestamps that cannot be
/// read, a size or format other than probed, and a picture that differs from one an earlier
/// run cached under the same pts.
#[allow(clippy::too_many_arguments)]
fn run_reader(
    shared: &Weak<Shared>,
    id: RunId,
    source: SourceId,
    stdout: ChildStdout,
    shown: &Receiver<Result<ShowFrame, String>>,
    tail: &Mutex<String>,
    expected: (u32, u32),
    fps: Option<f64>,
    child: &Mutex<Child>,
) {
    let mut reader = Y4mReader::of_format(stdout, expected, source.format);
    let mut prev_pts: Option<i64> = None;
    let mut last: Option<ShowFrame> = None;
    let outcome: Result<(), String> = loop {
        // Block while nobody wants more of this run (the pipe fills and ffmpeg idles).
        {
            let Some(sh) = shared.upgrade() else { return };
            let mut st = sh.lock();
            loop {
                let Some(run) = st.runs.iter().find(|r| r.id == id) else {
                    return;
                };
                if !run.alive() {
                    return;
                }
                if run.wanted() {
                    break;
                }
                st = sh
                    .changed
                    .wait_timeout(st, Duration::from_millis(500))
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
        }
        let frame = match reader.next_frame() {
            Ok(Some(f)) => f,
            Ok(None) => break Ok(()),
            Err(e) => {
                if matches!(e, Y4mError::Size { .. } | Y4mError::Format(_)) {
                    distrust(shared, source, "it decodes to another picture size or format than probed");
                }
                break Err(e.to_string());
            }
        };
        // Its timestamp: printed before the frame reached the pipe, so it is there or coming.
        let info = match shown.recv_timeout(Duration::from_secs(15)) {
            Ok(Ok(f)) => f,
            Ok(Err(e)) => {
                distrust(shared, source, "its timestamps cannot be read");
                break Err(format!("showinfo: {e}"));
            }
            Err(RecvTimeoutError::Timeout) => break Err("no timestamp for a frame within 15 s".into()),
            Err(RecvTimeoutError::Disconnected) => break Err("stderr ended before a frame's timestamp".into()),
        };
        if info.n + 1 != reader.frames_read() {
            distrust(shared, source, "its timestamps cannot be paired with its frames");
            break Err(format!(
                "frame {} of the stream was reported as frame {}",
                reader.frames_read() - 1,
                info.n
            ));
        }
        if !info.in_decode_order() {
            distrust(shared, source, "it has frames shown out of decode order (B frames)");
            break Err(format!("frame {} is a {:?} picture", info.n, info.pict));
        }
        let Some(sh) = shared.upgrade() else { return };
        let mut st = sh.lock();
        let tb = info.time_base;
        let known = st.files.entry(source).or_insert(FileInfo {
            time_base: tb,
            frame_ticks: frame_ticks(fps, tb),
        });
        if known.time_base != tb {
            let said = known.time_base;
            note_distrust(&mut st, source, "its runs disagree about the time base");
            break Err(format!(
                "the time base is {}/{}, a run of the same file said {}/{}",
                tb.num, tb.den, said.num, said.den
            ));
        }
        let now = sh.now();
        let Some(at) = st.runs.iter().position(|r| r.id == id) else {
            return;
        };
        let (covers_from, warm, ticket, late) = {
            let run = &mut st.runs[at];
            let seek = run.seek;
            let seek_tick = *run.seek_tick.get_or_insert_with(|| seek_ticks(seek, tb));
            // The first frame of a seeked run is the first at or after the seek tick, which is
            // less than one frame interval away; a whole interval or more (`late_ticks`) means
            // the demuxer landed later than asked (the frame the one-shot decode returns is then
            // not a function of the timestamps), and that frame vouches for nothing before itself.
            let late = prev_pts.is_none() && seek > 0.0 && info.pts.saturating_sub(seek_tick) >= late_ticks(fps, tb);
            let covers_from = match prev_pts {
                Some(p) => p.saturating_add(1),
                // A run from the start of the file: nothing comes before its first frame, however
                // late the picture starts.
                None if seek <= 0.0 => i64::MIN,
                None if late => info.pts,
                // The first frame, from the seek tick (within a frame interval of it).
                None => seek_tick,
            };
            if run.warm_from == i64::MIN {
                run.warm_from = seek_tick;
            }
            if run.want == i64::MIN {
                run.want = seek_tick;
            }
            run.frames += 1;
            run.head = info.pts.saturating_add(1);
            run.life = Life::Streaming;
            run.last_progress = Instant::now();
            (covers_from, info.pts >= run.warm_from, run.ticket.take(), late)
        };
        st.guard.finished(ticket, now, StartOutcome::Frame);
        if late {
            note_distrust(&mut st, source, "its seeks land later than asked");
            break Err(format!("the first frame, at {}, came after the seek tick", info.pts));
        }
        let key = FrameKey { source, pts: info.pts };
        let frame = Arc::new(frame);
        if st.cache.conflicts_with(key, &frame) {
            note_distrust(&mut st, source, "its pictures differ from run to run");
            break Err(format!("a different picture than the cache holds at pts {}", info.pts));
        }
        if warm {
            st.cache.insert(key, frame, covers_from);
        } else {
            st.cache.insert_cold(key, frame, covers_from);
        }
        prev_pts = Some(info.pts);
        last = Some(info);
        drop(st);
        sh.changed.notify_all();
    };
    // The end: how the child exited decides what the run's last frame means.
    if outcome.is_err() {
        kill(child);
    }
    let status = wait_until(child, Instant::now() + EXIT_GRACE);
    // Let the stderr reader finish (it drops its sender at the end of the pipe), so the error
    // carries what ffmpeg said last.
    let until = Instant::now() + Duration::from_secs(1);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match shown.recv_timeout(left) {
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let Some(sh) = shared.upgrade() else { return };
    let mut st = sh.lock();
    let Some(at) = st.runs.iter().position(|r| r.id == id) else {
        return;
    };
    let clean = outcome.is_ok() && status.as_ref().is_ok_and(std::process::ExitStatus::success);
    let frames = st.runs[at].frames;
    let ticket = st.runs[at].ticket.take();
    if clean {
        // A clean end: no frame after the last one (or, with none, after the seek).
        let end = match last {
            Some(f) => Some(f.pts),
            None => st.runs[at].seek_tick.map(|s| s - 1),
        };
        if let Some(end) = end {
            st.cache.mark_end(source, end);
        }
        st.runs[at].life = Life::Ended;
    } else {
        let why = match (&outcome, &status) {
            (Err(e), _) => e.clone(),
            (Ok(()), Ok(s)) => format!(
                "ffmpeg exited {s}: {}",
                tail.lock().map(|t| t.trim().to_string()).unwrap_or_default()
            ),
            (Ok(()), Err(e)) => e.clone(),
        };
        st.runs[at].life = Life::Failed(why);
    }
    if frames == 0 {
        let outcome = if clean { StartOutcome::Frame } else { StartOutcome::Failed };
        st.guard.finished(ticket, sh.now(), outcome);
    }
    st.runs[at].ended_at = Some(Instant::now());
    drop(st);
    sh.changed.notify_all();
}

/// Kill runs that are wanted but silent past their deadline and runs idle too long; drop the
/// records of runs that ended a while ago; meet the cache's cap once pins have gone.
fn reaper(shared: &Weak<Shared>) {
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let Some(sh) = shared.upgrade() else { return };
        let mut doomed = Vec::new();
        {
            let mut st = sh.lock();
            if st.closed {
                return;
            }
            let cfg = &sh.config;
            for run in &mut st.runs {
                if run.alive() {
                    let wanted = run.wanted();
                    let limit = if run.frames == 0 {
                        cfg.first_frame_timeout
                    } else {
                        cfg.frame_timeout
                    };
                    if wanted && run.last_progress.elapsed() > limit {
                        run.life = Life::Failed(format!(
                            "no frame for {:.0} s (killed)",
                            run.last_progress.elapsed().as_secs_f64()
                        ));
                        run.ended_at = Some(Instant::now());
                        doomed.extend(run.child.clone());
                    } else if !wanted && run.waiters == 0 && run.last_used.elapsed() > cfg.idle_kill {
                        run.life = Life::Ended;
                        run.ended_at = Some(Instant::now());
                        doomed.extend(run.child.clone());
                    }
                }
            }
            // A finished run's record is kept a moment for the requests reading its outcome.
            st.runs
                .retain(|r| r.alive() || r.waiters > 0 || r.ended_at.is_none_or(|e| e.elapsed() < Duration::from_secs(5)));
            // A release matters to the requests that began before it, and none outlives its
            // deadline (the longest of them, twice over).
            st.released
                .forget(Instant::now(), cfg.request_timeout.max(DECODE_TIMEOUT).saturating_mul(2));
            st.cache.trim();
        }
        if !doomed.is_empty() {
            sh.changed.notify_all();
        }
        drop(sh);
        for child in doomed {
            kill(&child);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_flags_are_the_designs() {
        let args = run_args_with("/m/a.mp4", Some("1.500000"), Some("auto"), "-fps_mode");
        assert_eq!(
            args.join(" "),
            "-hide_banner -nostats -nostdin -loglevel info -hwaccel auto -copyts -start_at_zero \
             -ss 1.500000 -i /m/a.mp4 -an -sn -dn -map 0:v:0 -vf showinfo=checksum=0,scale=out_range=tv,setpts=N/TB \
             -fps_mode passthrough -f yuv4mpegpipe -pix_fmt yuv420p pipe:1"
        );
        // No seek is no `-ss` (the export passes none at the head of a file).
        let head = run_args_with("/m/a.mp4", None, None, "-fps_mode");
        assert!(!head.iter().any(|a| a == "-ss" || a == "-hwaccel"));
        assert!(head.join(" ").contains("-start_at_zero -i /m/a.mp4"));
        // An FFmpeg before 5.1 spells the same option `-vsync`.
        let old = run_args_with("/m/a.mp4", None, None, "-vsync").join(" ");
        assert!(old.contains("-vsync passthrough") && !old.contains("-fps_mode"), "{old}");
        // Where the tag is honoured, the reset comes ahead of everything that reads the frames.
        for format in [DecodeFormat::Yuv420p8, DecodeFormat::Yuv444p8] {
            let reset = run_args_full(
                "/m/a.mp4",
                None,
                None,
                "-fps_mode",
                format,
                "setparams=chroma_location=unspecified,",
            );
            let chain = &reset[reset.iter().position(|a| a == "-vf").unwrap() + 1];
            assert!(chain.starts_with("setparams=chroma_location=unspecified,showinfo"), "{chain}");
        }
        // The probed spelling is one of the two.
        let probed = run_args("/m/a.mp4", None, None).join(" ");
        assert!(probed.contains("-fps_mode passthrough") || probed.contains("-vsync passthrough"));
    }

    /// A child that does not exit is killed at the deadline (and reaped), one that exits is not.
    #[cfg(unix)]
    #[test]
    fn waiting_for_a_child_is_bounded() {
        let spawn = |prog: &str, arg: &str| {
            Mutex::new(
                std::process::Command::new(prog)
                    .arg(arg)
                    .stdin(Stdio::null())
                    .spawn()
                    .expect("spawn"),
            )
        };
        let quick = spawn("true", "");
        let status = wait_until(&quick, Instant::now() + Duration::from_secs(10)).expect("exits");
        assert!(status.success());
        let hung = spawn("sleep", "600");
        let t0 = Instant::now();
        let err = wait_until(&hung, t0 + Duration::from_millis(150)).expect_err("killed at the deadline");
        assert!(err.contains("did not exit"), "{err}");
        assert!(t0.elapsed() < Duration::from_secs(5));
        let killed = hung.lock().unwrap().try_wait().expect("reaped");
        assert!(killed.is_some_and(|s| !s.success()), "the child is gone: {killed:?}");
    }

    /// A run in `src`'s table as `spawn` enters it (no child, its starter counted as a waiter), in
    /// the life given.
    #[cfg(unix)]
    fn entered(src: &FrameSource, life: Life) -> RunId {
        let mut st = src.shared.lock();
        st.next_id += 1;
        let id = RunId(st.next_id);
        let now = Instant::now();
        st.runs.push(Run {
            id,
            file: SourceId::of(Path::new("/media/a.mp4")),
            seek: 2.0,
            seek_tick: None,
            head: i64::MIN,
            want: i64::MIN,
            warm_from: i64::MIN,
            life,
            frames: 0,
            waiters: 1,
            last_used: now,
            last_progress: now,
            ticket: None,
            child: None,
            ended_at: None,
        });
        id
    }

    /// A run that did not start (the process, or the run was reaped while it started — a slow
    /// start is silence the reaper kills a wanted run for, with no child yet to kill) is out of the
    /// table, with its starter's claim on it, and a request asleep on the source is woken to route
    /// afresh instead of sleeping out its deadline. The reaped run's record used to stay for good
    /// (a waiter that was never released) and nothing was woken.
    #[cfg(unix)]
    #[test]
    fn a_run_that_did_not_start_leaves_the_table_and_wakes_its_waiters() {
        let reaped = |src: &FrameSource| {
            let id = entered(src, Life::Failed("no frame for 31 s (killed)".into()));
            let child = std::process::Command::new("sleep")
                .arg("30")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("sleep");
            (id, Some(child))
        };
        let refused = |src: &FrameSource| (entered(src, Life::Starting), None);
        for (name, make) in [("reaped", &reaped as &dyn Fn(&FrameSource) -> _), ("refused", &refused)] {
            let src = FrameSource::new(FrameSourceConfig::default());
            let (id, mut child) = make(&src);
            let pid = child.as_ref().map(std::process::Child::id);
            let started = match child.as_mut() {
                Some(c) => Ok((c.stdout.take().unwrap(), c.stderr.take().unwrap())),
                None => Err("could not run ffmpeg: no such file".to_string()),
            };
            let shared = &src.shared;
            let (ready_tx, ready_rx) = mpsc::channel();
            let woken = std::thread::scope(|scope| {
                let waiter = scope.spawn(|| {
                    let st = shared.lock();
                    ready_tx.send(()).unwrap();
                    // Releases the lock as it sleeps.
                    let (_st, timeout) = shared.changed.wait_timeout(st, Duration::from_secs(5)).unwrap();
                    !timeout.timed_out()
                });
                ready_rx.recv().unwrap();
                // Only gets the lock once the waiter sleeps.
                let st = shared.lock();
                let started = started.map(|(stdout, stderr)| (child.take().unwrap(), stdout, stderr));
                let (st, result) = src.attach(st, id, SourceId::of(Path::new("/media/a.mp4")), (64, 48), None, started);
                assert!(matches!(result, Err(GpuError::Decode(_))), "{name}: {result:?}");
                assert!(st.runs.is_empty(), "{name}: the run is still in the table");
                drop(st);
                waiter.join().unwrap()
            });
            assert!(woken, "{name}: nobody was woken");
            if let Some(pid) = pid {
                // Killed and reaped on its own thread.
                let gone = (0..100).any(|_| {
                    std::thread::sleep(Duration::from_millis(50));
                    !std::process::Command::new("kill")
                        .args(["-0", &pid.to_string()])
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success())
                });
                assert!(gone, "{name}: the child process {pid} was left running");
            }
        }
    }

    #[test]
    fn a_landing_is_late_from_the_first_distance_a_gap_cannot_leave() {
        let ms = Rational { num: 1, den: 1000 };
        // 33.33 ticks a frame: frames 33 and 34 ticks apart, so 33 is a gap's remainder.
        assert_eq!(late_ticks(Some(30.0), ms), 34);
        assert_eq!(late_ticks(Some(30000.0 / 1001.0), ms), 34);
        // 8.33: 8 and 9. 41.67 (24 fps): 41 and 42, so 41 is the largest remainder.
        assert_eq!(late_ticks(Some(120.0), ms), 9);
        assert_eq!(late_ticks(Some(24.0), ms), 42);
        // Exact intervals: a whole one is late.
        assert_eq!(late_ticks(Some(25.0), ms), 40);
        assert_eq!(late_ticks(Some(25.0), Rational { num: 1, den: 12800 }), 512);
        // 30000/1001 on 1/30000 is 1001 ticks, however the float prints, and so is 29.97.
        let tb = Rational { num: 1, den: 30000 };
        assert_eq!(late_ticks(Some(30000.0 / 1001.0), tb), 1001);
        assert_eq!(late_ticks(Some(29.97), tb), 1001);
        assert_eq!(late_ticks(Some(25.0), Rational { num: 1, den: 90000 }), 3600);
        // Unknown rate: any distance.
        assert_eq!(late_ticks(None, tb), 1);
        assert_eq!(late_ticks(Some(0.0), tb), 1);
        assert_eq!(late_ticks(Some(1e9), tb), 1);
        // Never less than a frame is `frame_ticks`', never more than it plus one is this.
        for fps in [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0, 119.88, 120.0, 12.0, 15.0] {
            let (late, frame) = (late_ticks(Some(fps), ms), frame_ticks(Some(fps), ms));
            assert!(late == frame || late == frame + 1, "{fps}: {late} against {frame}");
        }
    }

    fn file(n: u64) -> SourceId {
        SourceId {
            file: n,
            format: crate::frame_cache::DecodeFormat::Yuv420p8,
        }
    }

    /// A request is failed by a release of its file that came after it began: `since` is true for
    /// a `born` below the release's count, and only for it, so a request that began at the count
    /// (after the release) is an ordinary one, and so is every later one.
    #[test]
    fn a_release_is_seen_by_the_requests_that_began_before_it_and_only_by_them() {
        let (a, b) = (file(1), file(2));
        let t0 = Instant::now();
        let mut released = Releases::default();
        assert!(!released.since(a, 0), "nothing was released");
        released.note(a, 3, t0);
        for (born, seen) in [(0, true), (2, true), (3, false), (4, false)] {
            assert_eq!(released.since(a, born), seen, "a request that read {born} releases");
        }
        assert!(!released.since(b, 0), "another file");
        released.note(a, 5, t0);
        assert!(released.since(a, 4), "released again since");
        assert!(!released.since(a, 5));
    }

    #[test]
    fn a_release_is_forgotten_when_no_request_can_have_begun_before_it() {
        let (a, b) = (file(1), file(2));
        let memory = Duration::from_secs(60);
        let t0 = Instant::now();
        let mut released = Releases::default();
        released.note(a, 1, t0);
        released.note(b, 2, t0 + Duration::from_secs(30));
        released.forget(t0 + memory - Duration::from_millis(1), memory);
        assert!(
            released.since(a, 0) && released.since(b, 0),
            "both are younger than the memory"
        );
        released.forget(t0 + memory, memory);
        assert!(!released.since(a, 0), "a memory old");
        assert!(released.since(b, 0));
        released.forget(t0, memory);
        assert!(released.since(b, 0), "a clock behind the release forgets nothing");
        released.forget(t0 + memory + Duration::from_secs(30), memory);
        assert!(!released.since(b, 0));
    }

    /// `release` counts itself before the file is noted, so a request that read the count earlier
    /// is failed by it and one that read it after is not; a closed source notes nothing.
    #[test]
    fn release_notes_the_file_under_its_own_count() {
        let src = FrameSource::new(FrameSourceConfig::default());
        let a = file(1);
        let born = src.shared.releases.load(atomic::Ordering::Acquire);
        src.release(a);
        let after = src.shared.releases.load(atomic::Ordering::Acquire);
        assert_eq!(after, born + 1);
        assert!(src.shared.lock().released.since(a, born));
        assert!(!src.shared.lock().released.since(a, after));
        src.release_all();
        src.release(file(2));
        assert_eq!(src.shared.releases.load(atomic::Ordering::Acquire), after + 1);
        assert!(
            !src.shared.lock().released.since(file(2), 0),
            "a closed source remembers nothing"
        );
    }

    #[test]
    fn a_frame_is_the_rate_in_ticks_and_never_less_than_one() {
        let tb = Rational { num: 1, den: 30000 };
        assert_eq!(frame_ticks(Some(30000.0 / 1001.0), tb), 1001);
        assert_eq!(frame_ticks(Some(25.0), Rational { num: 1, den: 1000 }), 40);
        assert_eq!(frame_ticks(None, tb), 1);
        assert_eq!(frame_ticks(Some(0.0), tb), 1);
        assert_eq!(frame_ticks(Some(1e9), tb), 1);
    }

    #[test]
    fn forward_reads_ahead_a_bounded_number_of_frames_and_the_rest_do_not() {
        let cfg = FrameSourceConfig::default();
        let fwd = Hint::Forward { fps: 30.0 };
        // 720p: 1.3 MB a frame, 48 MiB is 36 frames, held to 24.
        assert_eq!(read_ahead(fwd, &cfg, 1280 * 720 * 3 / 2, 100), 2400);
        // 4K: 12 MB a frame, four of them.
        assert_eq!(read_ahead(fwd, &cfg, 3840 * 2160 * 3 / 2, 100), 400);
        assert_eq!(read_ahead(Hint::Scrub, &cfg, 1280 * 720 * 3 / 2, 100), 0);
        assert_eq!(read_ahead(Hint::Exact, &cfg, 1280 * 720 * 3 / 2, 100), 0);
        assert_eq!(
            read_ahead(Hint::Prefetch, &cfg, 1280 * 720 * 3 / 2, 100),
            0,
            "it reads to the frame and parks"
        );
    }

    #[test]
    fn every_hint_is_the_routers_intent_of_the_same_name() {
        assert_eq!(Hint::Exact.intent(), Intent::Exact);
        assert_eq!(Hint::Scrub.intent(), Intent::Scrub);
        assert_eq!(Hint::Forward { fps: 24.0 }.intent(), Intent::Forward);
        assert_eq!(Hint::Prefetch.intent(), Intent::Prefetch);
    }
}

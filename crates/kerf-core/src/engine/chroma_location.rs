//! Whether this ffmpeg's scaler honours the chroma location a frame is tagged with.
//!
//! FFmpeg 9.1 resamples chroma from where the frame says it sits (`left` on H.264 and HEVC, `center` on a
//! JPEG); the builds before it ignore the tag and read every picture as `center`. Kerf's output is the
//! latter's, so where the tag is honoured every chain over a video or picture input takes it off the frames
//! first ([`chroma_reset`]); elsewhere the argv is exactly what it was. (Honouring the tag, which would draw
//! the chroma where the file put it, is an open improvement: the GPU compositor's conversions would have to
//! follow.) Which a build does is measured, not read off a version string: the same samples tagged `left`
//! and `center` are converted to 4:4:4 by one run, once per process, and differ only where the tag is read.
//! A build whose `setparams` has no `chroma_location` option is one there is nothing to clear on. A probe
//! that cannot tell (it would not run, or timed out) answers "not honoured" and is retried after a backoff.
//!
//! **The first call blocks** for the length of two short ffmpeg runs (tens of milliseconds, bounded by
//! [`PROBE_TIMEOUT`]) and holds no lock while it does.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::cli::{command, ffmpeg_bin, run_piped_until};

/// The filter the reset adds: it rewrites a frame's metadata and no sample of it.
pub(crate) const RESET_FILTER: &str = "setparams=chroma_location=unspecified";

/// The filter, with the comma that joins it to the chain it opens.
const RESET: &str = "setparams=chroma_location=unspecified,";

/// The longest the probe may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// The probe picture's side.
const PROBE_SIZE: usize = 8;

/// The probe's graph: the picture twice, tagged `left` and `center`, converted to 4:4:4, one above the other.
const PROBE_GRAPH: &str = "[0:v]split[a][b];[a]setparams=chroma_location=left,scale,format=yuv444p[l];\
                           [b]setparams=chroma_location=center,scale,format=yuv444p[c];[l][c]vstack[v]";

/// What the process knows: the measured answer once there is one (kept for good), else how many
/// probes failed and when the next may run.
struct State {
    measured: Option<bool>,
    failures: u32,
    retry_at: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    measured: None,
    failures: 0,
    retry_at: None,
});

#[cfg(test)]
thread_local! {
    static OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// This thread's builders act as for an ffmpeg that does (or does not) honour the tag, until the pin is
/// dropped. A test that states an argv pins it: what the machine's ffmpeg does is not its subject.
#[cfg(test)]
pub(crate) fn pin_chroma_reset(honoured: bool) -> impl Drop {
    struct Pin(Option<bool>);
    impl Drop for Pin {
        fn drop(&mut self) {
            OVERRIDE.with(|c| c.set(self.0));
        }
    }
    Pin(OVERRIDE.with(|c| c.replace(Some(honoured))))
}

/// Run `f` under [`pin_chroma_reset`].
#[cfg(test)]
pub(crate) fn with_chroma_reset<R>(honoured: bool, f: impl FnOnce() -> R) -> R {
    let _pin = pin_chroma_reset(honoured);
    f()
}

/// What goes at the head of a chain over a video or picture input, before the first filter that could
/// convert it: `setparams=chroma_location=unspecified,` on an ffmpeg that honours the tag, else nothing.
pub fn chroma_reset() -> &'static str {
    #[cfg(test)]
    if let Some(forced) = OVERRIDE.with(std::cell::Cell::get) {
        return if forced { RESET } else { "" };
    }
    if cached(&STATE, Instant::now(), || measure(&ffmpeg_bin(), PROBE_TIMEOUT)) {
        RESET
    } else {
        ""
    }
}

fn backoff(failures: u32) -> Duration {
    Duration::from_secs((5u64 << failures.saturating_sub(1).min(6)).min(300))
}

fn cached(state: &Mutex<State>, now: Instant, measure: impl FnOnce() -> Option<bool>) -> bool {
    {
        let s = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(honoured) = s.measured {
            return honoured;
        }
        if s.retry_at.is_some_and(|t| now < t) {
            return false;
        }
    }
    // Measured with no lock held; the first answer stored wins.
    let measured = measure();
    let mut s = state.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(honoured) = s.measured {
        return honoured;
    }
    match measured {
        Some(honoured) => {
            tracing::debug!(honoured, "probed whether ffmpeg's scaler honours a frame's chroma location");
            s.measured = Some(honoured);
            honoured
        }
        // (A failure another caller recorded while this probe ran is this one, not another.)
        None if s.retry_at.is_some_and(|t| t > now) => false,
        None => {
            s.failures += 1;
            let wait = backoff(s.failures);
            s.retry_at = Some(Instant::now() + wait);
            tracing::warn!(
                failures = s.failures,
                retry_in_secs = wait.as_secs(),
                "could not measure whether ffmpeg honours a frame's chroma location; it is taken not to until it can be"
            );
            false
        }
    }
}

/// The probe picture, raw `yuv420p`: chroma that changes from every sample to the next, both ways.
fn probe_picture() -> Vec<u8> {
    let c = PROBE_SIZE / 2;
    let mut raw: Vec<u8> = (0..PROBE_SIZE * PROBE_SIZE).map(|i| 16 + 3 * i as u8).collect();
    raw.extend((0..c * c).map(|i| 40 + 13 * i as u8));
    raw.extend((0..c * c).map(|i| 230 - 11 * i as u8));
    raw
}

/// Whether the two halves of the probe's output (two 4:4:4 pictures stacked) differ.
fn classify(output: &[u8]) -> Option<bool> {
    let plane = 2 * PROBE_SIZE * PROBE_SIZE;
    (output.len() == 3 * plane).then(|| output.chunks(plane).any(|p| p[..plane / 2] != p[plane / 2..]))
}

fn measure(ffmpeg: &str, timeout: Duration) -> Option<bool> {
    let deadline = Instant::now() + timeout;
    let mut help = command(ffmpeg);
    help.args(["-hide_banner", "-h", "filter=setparams"]);
    let help = run_piped_until(&mut help, Vec::new(), deadline)?;
    if !String::from_utf8_lossy(&help).contains("chroma_location") {
        return Some(false);
    }
    let size = format!("{PROBE_SIZE}x{PROBE_SIZE}");
    let mut run = command(ffmpeg);
    run.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv420p",
        "-s",
        &size,
    ])
    .args(["-i", "pipe:0", "-filter_complex", PROBE_GRAPH, "-map", "[v]"])
    .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "yuv444p", "pipe:1"]);
    classify(&run_piped_until(&mut run, probe_picture(), deadline)?)
}

/// The video and picture inputs of `args` whose frames reach a filter, or the encoder, still tagged: what a builder
/// that left [`chroma_reset`] out leaves behind. (`lavfi` and `rawvideo` inputs, and the side files, carry no tag.)
#[cfg(test)]
pub(crate) fn unreset_inputs(args: &[String]) -> Vec<String> {
    const FIRST: &str = "setparams=chroma_location=unspecified";
    let (mut tagged, mut format) = (Vec::new(), None);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-f" => format = words.next().map(String::as_str),
            "-i" => {
                words.next();
                tagged.push(!matches!(format.take(), Some("lavfi" | "rawvideo" | "srt" | "ffmetadata")));
            }
            _ => {}
        }
    }
    let value = |flag: &str| args.iter().position(|a| a == flag).map(|at| args[at + 1].as_str());
    let mut missed = Vec::new();
    if !tagged.contains(&true) {
        return missed;
    }
    match (value("-filter_complex"), value("-vf")) {
        (Some(graph), _) => {
            for (n, _) in tagged.iter().enumerate().filter(|(_, tagged)| **tagged) {
                for pad in [format!("[{n}:v]"), format!("[{n}:v:0]"), format!("[{n}:0]")] {
                    for (at, _) in graph.match_indices(&pad) {
                        if !graph[at + pad.len()..].starts_with(FIRST) {
                            let tail: String = graph[at..].chars().take(80).collect();
                            missed.push(tail);
                        }
                    }
                }
            }
        }
        (None, Some(chain)) => {
            if !chain.starts_with(FIRST) {
                missed.push(format!("-vf {chain}"));
            }
        }
        (None, None) => {
            if !args.iter().any(|a| a == "-vn") {
                missed.push(format!("no video filter: {}", args.join(" ")));
            }
        }
    }
    missed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Mutex<State> {
        Mutex::new(State {
            measured: None,
            failures: 0,
            retry_at: None,
        })
    }

    #[test]
    fn an_input_that_reaches_a_chain_tagged_is_found() {
        let args = |line: &str| unreset_inputs(&line.split(' ').map(String::from).collect::<Vec<_>>());
        const R: &str = "setparams=chroma_location=unspecified";
        assert!(args(&format!("-i a.mp4 -vf {R},scale=2:2 o.png")).is_empty());
        assert!(args(&format!(
            "-i a.mp4 -i b.png -filter_complex [0:v]{R},null[a];[1:v]{R}[b];[a][b]overlay o.png"
        ))
        .is_empty());
        // A lavfi picture, raw frames and a side file carry no tag; audio is not a picture.
        assert!(args("-f lavfi -i color -f rawvideo -i pipe:0 -vf scale=2:2 o.png").is_empty());
        assert!(args("-i a.mp4 -vn -f null -").is_empty());
        for wrong in [
            "-i a.mp4 -vf scale=2:2 o.png".to_string(),
            "-i a.mp4 -frames:v 1 o.png".to_string(),
            "-i a.mp4 -filter_complex [0:v]scale=2:2[o] o.png".to_string(),
            format!("-i a.mp4 -i b.mp4 -filter_complex [0:v]{R},null[a];[a][1:v]overlay o.png"),
            format!("-i a.mp4 -i b.mp4 -filter_complex [0:v][1:v]{R},hstack o.png"),
            format!("-i a.mp4 -filter_complex [0:v]{R},null[a];[0:v:0]null[b] o.png"),
        ] {
            assert_eq!(args(&wrong).len(), 1, "{wrong}");
        }
    }

    #[test]
    fn the_halves_are_compared_plane_by_plane() {
        let plane = 2 * PROBE_SIZE * PROBE_SIZE;
        let same = vec![7u8; 3 * plane];
        assert_eq!(classify(&same), Some(false));
        for at in [plane - 1, 2 * plane - 1, 3 * plane - 1] {
            let mut moved = same.clone();
            moved[at] = 8;
            assert_eq!(classify(&moved), Some(true), "{at}");
        }
        assert_eq!(classify(&same[1..]), None);
    }

    #[test]
    fn a_probe_that_cannot_tell_is_not_honoured_and_is_retried() {
        let state = fresh();
        let t0 = Instant::now();
        assert!(!cached(&state, t0, || None));
        assert!(!cached(&state, t0, || panic!("probed again inside the backoff")));
        let later = t0 + Duration::from_secs(60);
        assert!(cached(&state, later, || Some(true)));
        assert!(cached(&state, later, || panic!("a measured answer is kept")));
        // The probe runs with no lock held, and the first answer stored wins.
        let state = fresh();
        let got = cached(&state, t0, || {
            assert!(state.try_lock().is_ok(), "the state is locked while the probe runs");
            assert!(cached(&state, t0, || Some(true)));
            Some(false)
        });
        assert!(got);
    }

    #[test]
    fn a_binary_that_is_not_there_answers_nothing() {
        assert_eq!(measure("/nonexistent/ffmpeg", Duration::from_secs(2)), None);
    }

    #[test]
    #[ignore = "needs ffmpeg"]
    fn the_real_ffmpeg_answers_the_probe() {
        let honoured = measure(&ffmpeg_bin(), PROBE_TIMEOUT).expect("an answer");
        assert_eq!(chroma_reset(), if honoured { RESET } else { "" });
        if !honoured {
            return;
        }
        // Where the tag is honoured, the reset takes it off: a `left` picture then converts as a `center` one.
        let graph = PROBE_GRAPH
            .replace("chroma_location=left,", &format!("chroma_location=left,{RESET}"))
            .replace("chroma_location=center,", &format!("chroma_location=center,{RESET}"));
        let mut run = command(&ffmpeg_bin());
        run.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-s",
            "8x8",
        ])
        .args(["-i", "pipe:0", "-filter_complex", &graph, "-map", "[v]"])
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "yuv444p", "pipe:1"]);
        let out = run_piped_until(&mut run, probe_picture(), Instant::now() + PROBE_TIMEOUT).expect("a run");
        assert_eq!(classify(&out), Some(false));
    }
}

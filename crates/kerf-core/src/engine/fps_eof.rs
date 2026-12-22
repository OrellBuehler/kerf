//! Whether this ffmpeg's `fps` filter puts out a frame for a stream that ends on the slot it starts on.
//!
//! From FFmpeg 9.1 (upstream 361174e5ea) a stream too short to reach a second slot still gets its first output
//! frame, unless its last frame ends at or before a pinned start; the builds before drop it. The export's
//! frame picks are reproduced ([`crate::frame_pick`]), so the planner asks which this is. Measured, not read off
//! a version string: one frame of 1/100 s through `fps=1` is no output frame or one.
//!
//! **The first call blocks** for one short ffmpeg run (bounded by [`PROBE_TIMEOUT`]) and holds no lock while
//! it does.

use std::time::{Duration, Instant};

use super::cli::{command, ffmpeg_bin, run_piped_until};
use super::probed::Probed;

/// The longest the probe may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

static STATE: Probed = Probed::new();

/// Whether a stream that ends on its first output slot still gets that frame from `fps`.
pub fn fps_keeps_eof_frame() -> bool {
    STATE.get(Instant::now(), "whether ffmpeg's fps keeps a stream's sole frame", || {
        measure(&ffmpeg_bin(), PROBE_TIMEOUT)
    })
}

fn measure(ffmpeg: &str, timeout: Duration) -> Option<bool> {
    let mut run = command(ffmpeg);
    run.args(["-hide_banner", "-loglevel", "error"])
        .args([
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-s",
            "2x2",
            "-framerate",
            "100",
            "-i",
            "pipe:0",
        ])
        .args(["-vf", "fps=fps=1", "-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"]);
    classify(&run_piped_until(&mut run, vec![128; 4], Instant::now() + timeout)?)
}

/// The probe's output is nothing or its one 2x2 frame.
fn classify(output: &[u8]) -> Option<bool> {
    match output.len() {
        0 => Some(false),
        4 => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_or_none_is_the_answer_and_anything_else_is_not_one() {
        assert_eq!(classify(&[]), Some(false));
        assert_eq!(classify(&[1; 4]), Some(true));
        assert_eq!(classify(&[1; 3]), None);
        assert_eq!(classify(&[1; 8]), None);
        assert_eq!(measure("/nonexistent/ffmpeg", Duration::from_secs(2)), None);
    }

    #[test]
    #[ignore = "needs ffmpeg"]
    fn the_real_ffmpeg_answers_the_probe() {
        let keeps = measure(&ffmpeg_bin(), PROBE_TIMEOUT).expect("an answer");
        assert_eq!(fps_keeps_eof_frame(), keeps);
    }
}

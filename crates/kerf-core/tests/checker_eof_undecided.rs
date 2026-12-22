//! Checker: where this FFmpeg's answer about a stream's sole frame is unknown (`keeps_eof_frame: None`), a cursor that decides a
//! pick from the frames it has read so far must judge `undecided` as the whole file would: it refuses exactly the output frames
//! the two answers pick differently, and shows the frame both pick everywhere else. Random files, windows, speeds and rates.

#![allow(clippy::print_stderr)]

use kerf_core::{FpsPick, Pick, PickProgress, Rational, SourceFrames};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize]
    }
}

#[test]
fn a_streaming_cursor_refuses_exactly_the_frames_the_two_answers_differ_on() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut judged, mut decided_apart) = (0u64, 0u64);
    let mut failures = Vec::new();
    for case in 0..30_000 {
        let (num, den) = rng.pick(&[(1, 15_360), (1, 1000), (1, 90_000), (1001, 30_000)]);
        let time_base = Rational { num, den };
        let second = f64::from(time_base.den) / f64::from(time_base.num);
        let step = (second / rng.pick(&[10.0, 25.0, 29.97, 30.0, 60.0])) as i64;
        let n = 1 + rng.below(8) as usize;
        let mut at = rng.pick(&[0i64, 0, 1, 7]) * step / 8;
        let pts: Vec<i64> = (0..n)
            .map(|_| {
                let here = at;
                at += step.max(1) + rng.pick(&[0i64, 0, 0, 1, -1]);
                here
            })
            .collect();
        let secs = |t: i64| t as f64 / second;
        let i = rng.below(n as u64) as usize;
        let from = (secs(pts[i]) + rng.pick(&[0.0, 0.0, -0.001, 0.001])).max(0.0);
        let len = rng.pick(&[1.0, 1.0, 2.0, 3.0, 8.0]) * secs(step) + rng.pick(&[0.0, 0.0, -0.001, 0.001]);
        let mut fps = FpsPick {
            speed: rng.pick(&[0.25, 0.5, 1.0, 1.0, 2.0, 3.0, 4.0, 8.0]),
            reverse: rng.below(4) == 0,
            window: (from, from + len),
            start: rng.below(2000) as f64 / 997.0 * rng.pick(&[0.0, 1.0, 1.0]),
            end: f64::INFINITY,
            frame: 0,
            fps: {
                let (num, den) = rng.pick(&[(5, 1), (10, 1), (24, 1), (25, 1), (30_000, 1001), (60, 1)]);
                Rational { num, den }
            },
            drop_first: false,
            lead: 0.0,
            image: None,
            pinned: rng.below(3) == 0,
            keeps_eof_frame: None,
        };
        let rate = f64::from(fps.fps.num) / f64::from(fps.fps.den);
        if rng.below(5) == 0 {
            fps.end = fps.start + rng.pick(&[0.5, 1.0, 3.0]) / rate;
        }
        let slot = (fps.start * rate).floor() as i64;
        for k in (slot - 1).max(0)..slot + 5 {
            let pick = |keeps| {
                Pick::Fps(FpsPick {
                    frame: k as u64,
                    keeps_eof_frame: keeps,
                    ..fps
                })
            };
            let last_duration = step;
            let whole = SourceFrames {
                pts: &pts,
                time_base,
                start_us: 0,
                last_duration,
            };
            let (kept, dropped) = (pick(Some(true)).select(&whole), pick(Some(false)).select(&whole));
            for m in 0..=n {
                let eof = m == n;
                let read = SourceFrames {
                    pts: &pts[..m],
                    time_base,
                    start_us: 0,
                    last_duration: if eof { last_duration } else { 0 },
                };
                let unknown = pick(None);
                let shown = match unknown.progress(&read, eof) {
                    PickProgress::Ready { shown, .. } => shown,
                    PickProgress::NeedMore if !eof => continue,
                    other => {
                        failures.push(format!(
                            "case {case} k {k} read {m}/{n}: {other:?} for {unknown:?} over {pts:?}"
                        ));
                        continue;
                    }
                };
                judged += 1;
                decided_apart += u64::from(kept != dropped);
                let refused = unknown.undecided(&read);
                if refused != (kept != dropped) || (!refused && shown != kept) {
                    failures.push(format!(
                        "case {case} k {k} read {m}/{n}: refused {refused}, shown {shown:?}; kept {kept:?}, dropped {dropped:?}; {unknown:?} over {pts:?} at {time_base:?}"
                    ));
                }
            }
        }
        if failures.len() > 20 {
            break;
        }
    }
    eprintln!("{judged} decisions judged, {decided_apart} on frames the two answers differ on");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(decided_apart > 1000, "too few frames the answer decides: {decided_apart}");
}

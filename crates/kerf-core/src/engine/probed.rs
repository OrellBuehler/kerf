//! A yes/no fact about the ffmpeg this process runs, measured by behaviour once and kept. A probe that cannot
//! tell (it would not run, or timed out) answers `false` and is retried after a backoff.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What the process knows: the measured answer once there is one (kept for good), else how many probes failed
/// and when the next may run.
struct State {
    measured: Option<bool>,
    failures: u32,
    retry_at: Option<Instant>,
}

pub(super) struct Probed(Mutex<State>);

impl Probed {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(State {
            measured: None,
            failures: 0,
            retry_at: None,
        }))
    }

    /// The answer, `measure`d by the first caller with no lock held (callers that arrive meanwhile measure
    /// too, and the first answer stored wins). `what` names the fact in the log.
    pub(super) fn get(&self, now: Instant, what: &str, measure: impl FnOnce() -> Option<bool>) -> bool {
        {
            let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(answer) = s.measured {
                return answer;
            }
            if s.retry_at.is_some_and(|t| now < t) {
                return false;
            }
        }
        let measured = measure();
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(answer) = s.measured {
            return answer;
        }
        match measured {
            Some(answer) => {
                tracing::debug!(answer, "probed {what}");
                s.measured = Some(answer);
                answer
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
                    "could not measure {what}; it is taken not to be so until it can be"
                );
                false
            }
        }
    }
}

fn backoff(failures: u32) -> Duration {
    Duration::from_secs((5u64 << failures.saturating_sub(1).min(6)).min(300))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_that_cannot_tell_is_false_and_is_retried() {
        let state = Probed::new();
        let t0 = Instant::now();
        assert!(!state.get(t0, "x", || None));
        assert!(!state.get(t0, "x", || panic!("probed again inside the backoff")));
        let later = t0 + Duration::from_secs(60);
        assert!(state.get(later, "x", || Some(true)));
        assert!(state.get(later, "x", || panic!("a measured answer is kept")));
        // The probe runs with no lock held, and the first answer stored wins.
        let state = Probed::new();
        let got = state.get(t0, "x", || {
            assert!(state.0.try_lock().is_ok(), "the state is locked while the probe runs");
            assert!(state.get(t0, "x", || Some(true)));
            Some(false)
        });
        assert!(got);
    }
}

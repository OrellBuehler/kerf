//! FFmpeg 9.1 takes a picture under 16 px wide to RGB with another converter than the compositor's, which refuses such a frame there.
//! A check that sweeps those widths opens a [`Scope`]: inside it that refusal, and no other, leaves a frame to FFmpeg, on a build whose
//! probe says its conversion differs and below 16 px. Everything drawn is held to 0 differences as before, and the check says how much
//! of itself must still be drawn.

#![allow(dead_code)]

use std::cell::Cell;

use kerf_gpu::display_probe::{narrow, Display};

/// Written out rather than `display_probe::NARROW_WIDTH`: a bound the compositor raises must fail these checks, not widen them.
const UNDER: usize = 16;

thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
    static DRAWN: Cell<usize> = const { Cell::new(0) };
    static LEFT: Cell<usize> = const { Cell::new(0) };
}

#[must_use]
pub struct Scope(());

impl Scope {
    pub fn open() -> Self {
        OPEN.set(true);
        DRAWN.set(0);
        LEFT.set(0);
        Self(())
    }

    /// At least `floor` frames were drawn and held, and more of them than were left to FFmpeg.
    pub fn close(self, family: &str, floor: usize) {
        let (drawn, left) = (DRAWN.get(), LEFT.get());
        eprintln!(
            "NARROW {family}: {drawn} drawn and held, {left} left to FFmpeg for being narrow ({:?})",
            narrow()
        );
        assert!(
            drawn >= floor && drawn > left,
            "{family}: {drawn} frames drawn and {left} left to FFmpeg, expected at least {floor} drawn"
        );
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        OPEN.set(false);
    }
}

pub fn drew() {
    DRAWN.set(DRAWN.get() + 1);
}

pub fn left() {
    LEFT.set(LEFT.get() + 1);
}

/// Whether a picture `width` wide may be left to FFmpeg as narrow here.
pub fn may_leave(width: usize) -> bool {
    OPEN.get() && width < UNDER && matches!(narrow(), Display::Differs(_))
}

/// [`may_leave`] of the width the compositor's own narrow refusal names; any other error is none.
pub fn refusal(error: &str) -> bool {
    error
        .split_once("a picture ")
        .and_then(|(_, rest)| rest.split_once(" px wide taken to RGB"))
        .and_then(|(width, _)| width.parse().ok())
        .is_some_and(may_leave)
}

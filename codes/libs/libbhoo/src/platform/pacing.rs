//! How often an open window may draw.
//!
//! Wayland compositors tell a client when to draw its next frame. X11 and Windows do not: there
//! an animation draws as fast as the machine can unless something holds it back. Buffer swaps
//! normally wait for the display, but not on every driver, and a driver setting can turn the wait
//! off. This module makes sure a window never draws more often than its display can show.
use std::time::{Duration, Instant};

/// Frames in a row that must come too quickly before swaps are no longer trusted to wait.
/// Drivers queue a few frames before the first swap blocks.
const QUICK_FRAMES: u8 = 8;
const DEFAULT_MILLIHERTZ: u32 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pace {
    /// The compositor asks for each frame (Wayland).
    Compositor,
    /// Each buffer swap waits for the display. Changes to `Timer` when that proves untrue.
    #[cfg_attr(not(windows), allow(dead_code))]
    Swap,
    /// Nothing else holds frames back, so they are spaced by time.
    #[cfg_attr(not(feature = "desktop"), allow(dead_code))]
    Timer,
}

#[derive(Debug)]
pub(super) struct Pacer {
    pace: Pace,
    interval: Duration,
    last: Option<Instant>,
    due: Option<Instant>,
    quick: u8,
}

impl Pacer {
    pub(super) fn new(pace: Pace) -> Self {
        Self {
            pace,
            interval: interval(None),
            last: None,
            due: None,
            quick: 0,
        }
    }

    /// Follow the display the window is on. `None` when its rate is unknown.
    pub(super) fn set_refresh_rate(&mut self, millihertz: Option<u32>) {
        self.interval = interval(millihertz);
    }

    /// Whether a frame wanted now may be requested now. Otherwise it becomes due later.
    pub(super) fn may_draw(&mut self, now: Instant) -> bool {
        if self.pace != Pace::Timer {
            return true;
        }
        // Slightly early, so that a swap which does wait never misses the display's next turn.
        let gap = self.interval * 9 / 10;
        match self.last.map(|last| last + gap) {
            Some(at) if now < at => {
                self.due = Some(at);
                false
            }
            _ => true,
        }
    }

    /// Note that a frame starts now. It also serves any frame that was still due.
    pub(super) fn frame_started(&mut self, now: Instant) {
        if self.pace == Pace::Swap {
            let early = self
                .last
                .is_some_and(|last| now.saturating_duration_since(last) < self.interval / 2);
            self.quick = if early { self.quick + 1 } else { 0 };
            if self.quick >= QUICK_FRAMES {
                self.pace = Pace::Timer;
            }
        }
        self.last = Some(now);
        self.due = None;
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Forget the frame that was due, such as when the window is hidden.
    pub(super) fn cancel(&mut self) {
        self.due = None;
    }
}

fn interval(millihertz: Option<u32>) -> Duration {
    let rate = millihertz
        .filter(|rate| *rate > 0)
        .unwrap_or(DEFAULT_MILLIHERTZ)
        .clamp(24_000, 500_000);
    Duration::from_nanos(1_000_000_000_000 / u64::from(rate))
}

#[cfg(test)]
#[path = "pacing.spec.rs"]
mod tests;

//! Times the frames of one animation, for the debug log.

use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Frames {
    last: Option<Instant>,
    gaps: u32,
    total: Duration,
    worst: Duration,
}

impl Frames {
    /// Call for every frame drawn while the animation runs.
    pub fn drawn(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.add(now - last);
        }
    }

    fn add(&mut self, gap: Duration) {
        self.gaps += 1;
        self.total += gap;
        self.worst = self.worst.max(gap);
    }

    /// Call once it is over; says nothing if nothing was animated.
    pub fn finished(&mut self, animation: &str) {
        if self.gaps > 0 {
            let milliseconds = |time: Duration| time.as_secs_f32() * 1000.0;
            tracing::debug!(
                animation,
                frames = self.gaps + 1,
                average_ms = milliseconds(self.total) / self.gaps as f32,
                worst_ms = milliseconds(self.worst),
                "animation finished"
            );
        }
        *self = Self::default();
    }
}

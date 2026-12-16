//! Moving and fading a shell window in step with the screen. The frames are
//! made on a thread of their own, so the UI thread is never held up; a new
//! movement of a window takes over from where the last one has got to.

use std::collections::HashMap;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dwm::DwmFlush;

use crate::window_style::SurfaceHandle;

/// Where a window is and how opaque: logical pixels and 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub alpha: f32,
    pub x: f32,
    pub y: f32,
}

/// The pose `t` (0 to 1) of the way from `start` to `end`: fast at first, then
/// settling.
pub fn pose_at(start: Pose, end: Pose, t: f32) -> Pose {
    let t = t.clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    let mix = |from: f32, to: f32| from + (to - from) * eased;
    Pose {
        alpha: mix(start.alpha, end.alpha),
        x: mix(start.x, end.x),
        y: mix(start.y, end.y),
    }
}

struct Running {
    generation: u64,
    pose: Pose,
}

static RUNNING: Mutex<Option<HashMap<isize, Running>>> = Mutex::new(None);

/// Where the movement of this window has got to, if one is on.
fn current(window: SurfaceHandle) -> Option<Pose> {
    let running = RUNNING.lock().ok()?;
    running.as_ref()?.get(&window.key()).map(|run| run.pose)
}

/// Whether a movement of this window is on.
pub fn busy(window: SurfaceHandle) -> bool {
    current(window).is_some()
}

/// Plays a window from `start` to `end`. A movement that is already on is
/// interrupted, and this one begins where it was. `done` runs on the thread of
/// the movement when it has played to the end, not when it was interrupted.
/// `leaving` lets clicks through for as long as it lasts.
pub fn play(
    window: SurfaceHandle,
    start: Pose,
    end: Pose,
    duration: Duration,
    leaving: bool,
    done: impl FnOnce() + Send + 'static,
) {
    let start = current(window).unwrap_or(start);
    let generation = {
        let Ok(mut running) = RUNNING.lock() else {
            done();
            return;
        };
        let running = running.get_or_insert_with(HashMap::new);
        let generation = running
            .get(&window.key())
            .map_or(1, |run| run.generation + 1);
        running.insert(
            window.key(),
            Running {
                generation,
                pose: start,
            },
        );
        generation
    };
    let spawned = thread::Builder::new().name("motion".into()).spawn(move || {
        window.set_click_through(leaving);
        let began = Instant::now();
        let mut shown = None;
        loop {
            let t = if duration.is_zero() {
                1.0
            } else {
                began.elapsed().as_secs_f32() / duration.as_secs_f32()
            };
            let pose = pose_at(start, end, t);
            {
                let Ok(mut running) = RUNNING.lock() else {
                    return;
                };
                match running.as_mut().and_then(|all| all.get_mut(&window.key())) {
                    Some(run) if run.generation == generation => run.pose = pose,
                    // Another movement has taken the window over.
                    _ => return,
                }
            }
            if shown != Some(pose) {
                if shown.is_none_or(|last: Pose| last.alpha != pose.alpha) {
                    window.set_alpha(pose.alpha);
                }
                if shown.is_none_or(|last: Pose| (last.x, last.y) != (pose.x, pose.y)) {
                    window.move_to(pose.x, pose.y);
                }
                shown = Some(pose);
            }
            if t >= 1.0 {
                break;
            }
            // Until the next frame of the screen.
            // SAFETY: no preconditions; it fails harmlessly without composition.
            if unsafe { DwmFlush() }.is_err() {
                thread::sleep(Duration::from_millis(8));
            }
        }
        if let Ok(mut running) = RUNNING.lock()
            && let Some(all) = running.as_mut()
            && all
                .get(&window.key())
                .is_some_and(|run| run.generation == generation)
        {
            all.remove(&window.key());
        }
        done();
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "cannot animate a window");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Pose = Pose {
        alpha: 0.0,
        x: 100.0,
        y: 50.0,
    };
    const END: Pose = Pose {
        alpha: 1.0,
        x: 100.0,
        y: 58.0,
    };

    #[test]
    fn a_movement_begins_and_ends_where_it_is_told() {
        assert_eq!(pose_at(START, END, 0.0), START);
        assert_eq!(pose_at(START, END, 1.0), END);
        // Outside the range it holds.
        assert_eq!(pose_at(START, END, 2.0), END);
        assert_eq!(pose_at(START, END, -1.0), START);
    }

    #[test]
    fn a_movement_is_fast_at_first_and_settles() {
        let early = pose_at(START, END, 0.25);
        let late = pose_at(START, END, 0.75);
        assert!(early.alpha > 0.25, "{}", early.alpha);
        assert!(late.alpha - early.alpha < early.alpha);
        // Position and opacity keep step.
        assert!(((early.y - 50.0) / 8.0 - early.alpha).abs() < 1e-5);
    }
}

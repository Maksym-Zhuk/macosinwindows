//! What the touchpad gestures do (`SPEC.md` §11.1). The recognition runs on the
//! touchpad's thread; only its events come to the UI.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use config::{GestureAction, GestureActions};
use gestures::{Direction, Event, Gesture, Recognizer, commits};
use gpui::{App, Entity};

use crate::desktop::Desktop;
use crate::surfaces::Resources;
use crate::{launcher, notifications, overview, quick_settings, search, shell, switcher};

/// How far a gesture goes before it acts, for those that do not follow the
/// fingers.
const TRIGGER: f32 = 0.35;

/// The gesture in progress and what it drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Driving {
    /// The desktops; -1 turns the swipe's direction into the desktops'.
    Desktops {
        towards: i32,
    },
    Overview,
    /// Acts once, when far enough.
    Once(GestureAction),
    Done,
}

/// How much sooner than usual a gesture completes, as `f32` bits.
static SENSITIVITY: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Takes over how far the fingers have to go.
pub fn set_sensitivity(factor: f32) {
    SENSITIVITY.store(factor.to_bits(), Ordering::Relaxed);
}

/// Whether gestures act; the watcher itself keeps running once started.
static ENABLED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Turns the gestures on or off, starting the touchpad the first time.
pub fn set_enabled(enabled: bool, desktop: Entity<Desktop>, cx: &mut App) {
    ENABLED.store(enabled, Ordering::Relaxed);
    if enabled && !STARTED.swap(true, Ordering::Relaxed) {
        watch(desktop, cx);
    }
}

/// Follows the touchpad for as long as the application runs.
fn watch(desktop: Entity<Desktop>, cx: &mut App) {
    let (sender, events) = async_channel::unbounded();
    let mut recognizer = Recognizer::default();
    platform::touchpad::start(move |frame| {
        recognizer.set_sensitivity(f32::from_bits(SENSITIVITY.load(Ordering::Relaxed)));
        for event in recognizer.feed(frame) {
            // Unbounded, so this never blocks.
            let _ = sender.try_send(event);
        }
    });
    cx.spawn(async move |cx| {
        let mut driving = Driving::Done;
        while let Ok(first) = events.recv().await {
            // Of several positions waiting only the last one is drawn.
            let mut batch = vec![first];
            while let Ok(next) = events.try_recv() {
                if matches!(next, Event::Update { .. })
                    && matches!(batch.last(), Some(Event::Update { .. }))
                {
                    batch.pop();
                }
                batch.push(next);
            }
            cx.update(|cx| {
                for event in batch {
                    // A gesture under way is finished even if just turned off.
                    if ENABLED.load(Ordering::Relaxed) || driving != Driving::Done {
                        driving = handle(event, driving, &desktop, cx);
                    }
                }
            });
        }
    })
    .detach();
}

fn handle(event: Event, driving: Driving, desktop: &Entity<Desktop>, cx: &mut App) -> Driving {
    match event {
        Event::Begin(gesture) => begin(gesture, desktop, cx),
        Event::Update { progress, .. } => update(progress, driving, desktop, cx),
        Event::End { progress, velocity } => {
            tracing::info!(progress, velocity, "gesture ended");
            end(progress, velocity, driving, desktop, cx);
            Driving::Done
        }
        Event::Cancel => {
            match driving {
                Driving::Desktops { .. } => switcher::cancel(cx),
                Driving::Overview => overview::gesture_end(false, cx),
                Driving::Once(_) | Driving::Done => {}
            }
            Driving::Done
        }
    }
}

/// What the settings make a gesture do.
fn action_of(gesture: Gesture, actions: &GestureActions) -> GestureAction {
    match gesture {
        Gesture::Swipe { fingers, direction } => match (fingers >= 4, direction) {
            (false, Direction::Up) => actions.swipe3_up,
            (false, Direction::Down) => actions.swipe3_down,
            (true, Direction::Up) => actions.swipe4_up,
            (true, Direction::Down) => actions.swipe4_down,
            (false, _) => actions.swipe3_sideways,
            (true, _) => actions.swipe4_sideways,
        },
        Gesture::Pinch => actions.pinch,
        Gesture::Spread => actions.spread,
        Gesture::EdgeSwipe => actions.edge_swipe,
    }
}

/// What the shell does as the gesture begins.
fn driving_for(gesture: Gesture, action: GestureAction) -> Driving {
    match (gesture, action) {
        (_, GestureAction::None) => Driving::Done,
        (
            Gesture::Swipe {
                direction: direction @ (Direction::Left | Direction::Right),
                ..
            },
            GestureAction::Desktops,
        ) => {
            // Fingers to the left bring the next desktop.
            let towards = if direction == Direction::Left { 1 } else { -1 };
            Driving::Desktops { towards }
        }
        // Desktops are only for the sideways swipes.
        (_, GestureAction::Desktops) => Driving::Done,
        (
            Gesture::Swipe {
                direction: Direction::Up | Direction::Down,
                ..
            },
            GestureAction::Overview | GestureAction::AppWindows,
        ) => Driving::Overview,
        (_, action) => Driving::Once(action),
    }
}

fn begin(gesture: Gesture, desktop: &Entity<Desktop>, cx: &mut App) -> Driving {
    let action = action_of(gesture, &cx.global::<Resources>().config.gestures.actions);
    tracing::info!(?gesture, ?action, "gesture began");
    let driving = driving_for(gesture, action);
    match driving {
        Driving::Desktops { .. } => switcher::begin(cx),
        // The overview follows the fingers; the windows of the program need one.
        Driving::Overview => {
            overview::gesture_begin(desktop, action == GestureAction::Overview, cx)
        }
        _ => {}
    }
    driving
}

fn update(progress: f32, driving: Driving, desktop: &Entity<Desktop>, cx: &mut App) -> Driving {
    match driving {
        Driving::Desktops { towards } => switcher::follow(progress * towards as f32, cx),
        Driving::Overview => overview::gesture_update(progress, cx),
        Driving::Once(action) if progress >= TRIGGER => {
            act(action, desktop, cx);
            return Driving::Done;
        }
        Driving::Once(_) | Driving::Done => {}
    }
    driving
}

fn end(progress: f32, velocity: f32, driving: Driving, desktop: &Entity<Desktop>, cx: &mut App) {
    match driving {
        Driving::Desktops { towards } => {
            let towards = towards as f32;
            switcher::release(progress * towards, velocity * towards, cx);
        }
        Driving::Overview => overview::gesture_end(commits(progress, velocity), cx),
        // A flick too short to have triggered on the way.
        Driving::Once(action) if commits(progress, velocity) => act(action, desktop, cx),
        Driving::Once(_) | Driving::Done => {}
    }
}

fn act(action: GestureAction, desktop: &Entity<Desktop>, cx: &mut App) {
    match action {
        GestureAction::Launcher => {
            if !shell::launcher_visible(cx) {
                launcher::toggle(cx);
            }
        }
        GestureAction::ShowDesktop => {
            if shell::launcher_visible(cx) {
                launcher::hide(true, cx);
            } else {
                overview::hide(cx);
                in_background(cx, || {
                    if let Err(error) = platform::window_ops::toggle_desktop() {
                        tracing::warn!(%error, "cannot show the desktop");
                    }
                });
            }
        }
        GestureAction::Notifications => notifications::toggle(cx),
        GestureAction::QuickSettings => quick_settings::toggle(cx),
        GestureAction::Search => search::toggle(cx),
        GestureAction::Overview => overview::toggle(cx),
        GestureAction::AppWindows => overview::toggle_program(desktop, cx),
        // Followed with the fingers, or nothing to do.
        GestureAction::Desktops | GestureAction::None => {}
    }
}

fn in_background(cx: &App, work: impl FnOnce() + Send + 'static) {
    cx.background_executor()
        .spawn(async move { work() })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swipe(fingers: u8, direction: Direction) -> Gesture {
        Gesture::Swipe { fingers, direction }
    }

    #[test]
    fn the_default_settings_do_what_the_gestures_always_did() {
        let actions = GestureActions::default();
        let drive = |gesture| driving_for(gesture, action_of(gesture, &actions));
        assert_eq!(drive(swipe(3, Direction::Up)), Driving::Overview);
        assert_eq!(drive(swipe(3, Direction::Down)), Driving::Overview);
        assert_eq!(
            drive(swipe(3, Direction::Left)),
            Driving::Desktops { towards: 1 }
        );
        assert_eq!(
            drive(swipe(4, Direction::Right)),
            Driving::Desktops { towards: -1 }
        );
        // Four fingers up and down did nothing.
        assert_eq!(drive(swipe(4, Direction::Up)), Driving::Done);
        assert_eq!(
            drive(Gesture::Pinch),
            Driving::Once(GestureAction::Launcher)
        );
        assert_eq!(
            drive(Gesture::Spread),
            Driving::Once(GestureAction::ShowDesktop)
        );
        assert_eq!(
            drive(Gesture::EdgeSwipe),
            Driving::Once(GestureAction::Notifications)
        );
    }

    #[test]
    fn a_gesture_can_be_given_another_action_or_none() {
        let actions = GestureActions {
            swipe4_up: GestureAction::QuickSettings,
            swipe3_sideways: GestureAction::None,
            pinch: GestureAction::Overview,
            ..GestureActions::default()
        };
        let drive = |gesture| driving_for(gesture, action_of(gesture, &actions));
        assert_eq!(
            drive(swipe(4, Direction::Up)),
            Driving::Once(GestureAction::QuickSettings)
        );
        assert_eq!(drive(swipe(3, Direction::Left)), Driving::Done);
        // A pinch cannot follow the fingers: it opens the overview once.
        assert_eq!(
            drive(Gesture::Pinch),
            Driving::Once(GestureAction::Overview)
        );
        // Moving desktops makes no sense for a swipe up.
        assert_eq!(
            driving_for(swipe(3, Direction::Up), GestureAction::Desktops),
            Driving::Done
        );
    }
}

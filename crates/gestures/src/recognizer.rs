//! The state machine that turns frames into gestures.

use std::collections::VecDeque;

use crate::{Contact, Frame};

/// Distances are fractions of the pad's width.
const SWIPE_START: f32 = 0.035;
/// Two fingers must travel further: they also scroll.
const EDGE_START: f32 = 0.05;
/// How far a swipe goes for progress 1, sideways and up or down. The pad is
/// wider than it is tall.
const SWIPE_FULL_X: f32 = 0.30;
const SWIPE_FULL_Y: f32 = 0.20;
const EDGE_FULL: f32 = 0.25;
/// A change of the distance between fingers, relative to where it started.
const PINCH_START: f32 = 0.18;
const PINCH_FULL: f32 = 0.55;
/// An edge swipe starts with one finger this close to the right edge and the
/// other not far from it.
const EDGE: f32 = 0.05;
const EDGE_NEAR: f32 = 0.22;
/// Speed is measured over this long.
const VELOCITY_WINDOW_MS: u64 = 90;

/// Progress from which a released gesture is completed.
const COMMIT_PROGRESS: f32 = 0.35;
/// Progress per second of a flick that completes it anyway, or takes it back.
const COMMIT_VELOCITY: f32 = 1.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// Three or four fingers moving together.
    Swipe { fingers: u8, direction: Direction },
    /// Four fingers drawing together.
    Pinch,
    /// Four fingers moving apart.
    Spread,
    /// Two fingers coming in from the right edge.
    EdgeSwipe,
}

/// Progress 0 is where the gesture began and 1 is a full one; it goes below 0
/// when the fingers go back past their start. Velocity is progress per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Begin(Gesture),
    Update { progress: f32, velocity: f32 },
    End { progress: f32, velocity: f32 },
    Cancel,
}

/// Whether a released gesture is carried through rather than taken back.
pub fn commits(progress: f32, velocity: f32) -> bool {
    if velocity <= -COMMIT_VELOCITY {
        false
    } else {
        progress >= COMMIT_PROGRESS || (velocity >= COMMIT_VELOCITY && progress > 0.05)
    }
}

/// Where the fingers were when their number settled.
#[derive(Debug, Clone, Copy)]
struct Origin {
    center: (f32, f32),
    spread: f32,
    rightmost: f32,
    leftmost: f32,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Idle,
    /// Fingers are down and may become a gesture.
    Watching { fingers: usize, origin: Origin },
    Active {
        gesture: Gesture,
        fingers: usize,
        origin: Origin,
        history: VecDeque<(u64, f32)>,
    },
    /// Nothing more until the fingers that were down have left.
    Spent { fingers: usize },
}

#[derive(Debug)]
pub struct Recognizer {
    state: State,
    /// How much sooner than usual a gesture reaches its end.
    scale: f32,
}

impl Default for Recognizer {
    fn default() -> Self {
        Self {
            state: State::Idle,
            scale: 1.0,
        }
    }
}

fn center(contacts: &[Contact]) -> (f32, f32) {
    let count = contacts.len().max(1) as f32;
    let (x, y) = contacts
        .iter()
        .fold((0.0, 0.0), |(x, y), contact| (x + contact.x, y + contact.y));
    (x / count, y / count)
}

/// Mean distance of the fingers from their centre.
fn spread(contacts: &[Contact]) -> f32 {
    let (cx, cy) = center(contacts);
    let count = contacts.len().max(1) as f32;
    contacts
        .iter()
        .map(|contact| (contact.x - cx).hypot(contact.y - cy))
        .sum::<f32>()
        / count
}

fn origin(contacts: &[Contact]) -> Origin {
    Origin {
        center: center(contacts),
        spread: spread(contacts),
        rightmost: contacts.iter().map(|c| c.x).fold(0.0, f32::max),
        leftmost: contacts.iter().map(|c| c.x).fold(1.0, f32::min),
    }
}

/// The gesture the movement since `origin` amounts to, if it is one yet.
/// `Err` when it never will be.
fn classify(fingers: usize, origin: &Origin, contacts: &[Contact]) -> Result<Option<Gesture>, ()> {
    let now = center(contacts);
    let (dx, dy) = (now.0 - origin.center.0, now.1 - origin.center.1);
    let moved = dx.hypot(dy);
    let stretched = if origin.spread > 0.0 {
        spread(contacts) / origin.spread - 1.0
    } else {
        0.0
    };

    match fingers {
        2 => {
            if moved < EDGE_START {
                return Ok(None);
            }
            let from_edge = origin.rightmost >= 1.0 - EDGE && origin.leftmost >= 1.0 - EDGE_NEAR;
            if from_edge && -dx > dy.abs() {
                Ok(Some(Gesture::EdgeSwipe))
            } else {
                // An ordinary scroll.
                Err(())
            }
        }
        3 | 4 => {
            // Fingers drawing together move their centre too, so the change of
            // shape is weighed against the movement.
            if fingers == 4
                && stretched.abs() >= PINCH_START
                && stretched.abs() * origin.spread > moved * 0.7
            {
                return Ok(Some(if stretched < 0.0 {
                    Gesture::Pinch
                } else {
                    Gesture::Spread
                }));
            }
            if moved < SWIPE_START {
                return Ok(None);
            }
            // A pinch in the making also moves the centre a little.
            if fingers == 4 && stretched.abs() * origin.spread > moved * 0.7 {
                return Ok(None);
            }
            let direction = if dx.abs() >= dy.abs() {
                if dx < 0.0 {
                    Direction::Left
                } else {
                    Direction::Right
                }
            } else if dy < 0.0 {
                Direction::Up
            } else {
                Direction::Down
            };
            Ok(Some(Gesture::Swipe {
                fingers: fingers as u8,
                direction,
            }))
        }
        _ => Err(()),
    }
}

fn progress(gesture: Gesture, origin: &Origin, contacts: &[Contact]) -> f32 {
    let now = center(contacts);
    let (dx, dy) = (now.0 - origin.center.0, now.1 - origin.center.1);
    let stretched = || spread(contacts) / origin.spread - 1.0;
    match gesture {
        Gesture::Swipe { direction, .. } => match direction {
            Direction::Left => -dx / SWIPE_FULL_X,
            Direction::Right => dx / SWIPE_FULL_X,
            Direction::Up => -dy / SWIPE_FULL_Y,
            Direction::Down => dy / SWIPE_FULL_Y,
        },
        Gesture::Pinch => -stretched() / PINCH_FULL,
        Gesture::Spread => stretched() / PINCH_FULL,
        Gesture::EdgeSwipe => -dx / EDGE_FULL,
    }
}

fn velocity(history: &VecDeque<(u64, f32)>) -> f32 {
    let (Some(&(start, from)), Some(&(end, to))) = (history.front(), history.back()) else {
        return 0.0;
    };
    if end == start {
        return 0.0;
    }
    (to - from) * 1000.0 / (end - start) as f32
}

impl Recognizer {
    /// A gesture with 2.0 is complete after half the distance. A change takes
    /// effect from the next gesture.
    pub fn set_sensitivity(&mut self, scale: f32) {
        if matches!(self.state, State::Idle) {
            self.scale = scale.clamp(0.25, 4.0);
        }
    }

    /// Takes the next frame and returns what happened.
    pub fn feed(&mut self, frame: &Frame) -> Vec<Event> {
        let scale = self.scale;
        let contacts = &frame.contacts;
        let count = contacts.len();
        let mut events = Vec::new();

        self.state = match std::mem::take(&mut self.state) {
            State::Idle => Self::watch(contacts),
            State::Watching { fingers, origin } => {
                if count > fingers {
                    // Fingers land one after another: start over with them all.
                    Self::watch(contacts)
                } else if count == 0 {
                    State::Idle
                } else if count < fingers {
                    State::Spent { fingers: count }
                } else {
                    match classify(fingers, &origin, contacts) {
                        Ok(None) => State::Watching { fingers, origin },
                        Err(()) => State::Spent { fingers },
                        Ok(Some(gesture)) => {
                            let value = progress(gesture, &origin, contacts) * scale;
                            events.push(Event::Begin(gesture));
                            events.push(Event::Update {
                                progress: value,
                                velocity: 0.0,
                            });
                            State::Active {
                                gesture,
                                fingers,
                                origin,
                                history: VecDeque::from([(frame.time_ms, value)]),
                            }
                        }
                    }
                }
            }
            State::Active {
                gesture,
                fingers,
                origin,
                mut history,
            } => {
                if count > fingers {
                    events.push(Event::Cancel);
                    State::Spent { fingers: count }
                } else if count < fingers {
                    // The last position and speed with all fingers count.
                    let value = history.back().map_or(0.0, |&(_, value)| value);
                    events.push(Event::End {
                        progress: value,
                        velocity: velocity(&history),
                    });
                    Self::spent(count)
                } else {
                    let value = progress(gesture, &origin, contacts) * scale;
                    history.push_back((frame.time_ms, value));
                    while history.len() > 2
                        && history.front().is_some_and(|&(time, _)| {
                            frame.time_ms.saturating_sub(time) > VELOCITY_WINDOW_MS
                        })
                    {
                        history.pop_front();
                    }
                    events.push(Event::Update {
                        progress: value,
                        velocity: velocity(&history),
                    });
                    State::Active {
                        gesture,
                        fingers,
                        origin,
                        history,
                    }
                }
            }
            State::Spent { fingers } => {
                if count > fingers && fingers < 3 {
                    // A scroll that gains fingers may still become a swipe.
                    Self::watch(contacts)
                } else {
                    Self::spent(count)
                }
            }
        };
        events
    }

    fn watch(contacts: &[Contact]) -> State {
        match contacts.len() {
            0 | 1 => State::Idle,
            fingers => State::Watching {
                fingers,
                origin: origin(contacts),
            },
        }
    }

    fn spent(count: usize) -> State {
        if count == 0 {
            State::Idle
        } else {
            State::Spent {
                fingers: count.max(3),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fingers side by side around `(x, y)`, `apart` from one another.
    fn fingers(count: u32, x: f32, y: f32, apart: f32) -> Vec<Contact> {
        let middle = (count - 1) as f32 / 2.0;
        (0..count)
            .map(|id| Contact {
                id,
                x: x + (id as f32 - middle) * apart,
                y: y + if id % 2 == 0 {
                    apart / 3.0
                } else {
                    -apart / 3.0
                },
            })
            .collect()
    }

    /// Plays `steps` positions from `from` to `to`, 10 ms apart, then lifts.
    fn play(from: Vec<Contact>, to: Vec<Contact>, steps: u32) -> Vec<Event> {
        play_scaled(1.0, from, to, steps)
    }

    fn play_scaled(scale: f32, from: Vec<Contact>, to: Vec<Contact>, steps: u32) -> Vec<Event> {
        let mut recognizer = Recognizer::default();
        recognizer.set_sensitivity(scale);
        let mut events = Vec::new();
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let contacts = from
                .iter()
                .zip(&to)
                .map(|(a, b)| Contact {
                    id: a.id,
                    x: a.x + (b.x - a.x) * t,
                    y: a.y + (b.y - a.y) * t,
                })
                .collect();
            events.extend(recognizer.feed(&Frame {
                time_ms: u64::from(step) * 10,
                contacts,
            }));
        }
        events.extend(recognizer.feed(&Frame {
            time_ms: u64::from(steps + 1) * 10,
            contacts: Vec::new(),
        }));
        events
    }

    fn begun(events: &[Event]) -> Option<Gesture> {
        events.iter().find_map(|event| match event {
            Event::Begin(gesture) => Some(*gesture),
            _ => None,
        })
    }

    fn ended(events: &[Event]) -> (f32, f32) {
        match events.last() {
            Some(&Event::End { progress, velocity }) => (progress, velocity),
            other => panic!("not ended: {other:?}"),
        }
    }

    fn swipe(fingers: u8, direction: Direction) -> Option<Gesture> {
        Some(Gesture::Swipe { fingers, direction })
    }

    #[test]
    fn three_and_four_fingers_swipe_every_way() {
        for count in [3, 4] {
            let start = || fingers(count, 0.5, 0.35, 0.1);
            for (x, y, direction) in [
                (0.2, 0.35, Direction::Left),
                (0.8, 0.35, Direction::Right),
                (0.5, 0.1, Direction::Up),
                (0.5, 0.6, Direction::Down),
            ] {
                let events = play(start(), fingers(count, x, y, 0.1), 20);
                assert_eq!(begun(&events), swipe(count as u8, direction));
                assert!(ended(&events).0 > 0.9, "{direction:?}");
            }
        }
    }

    #[test]
    fn sensitivity_changes_how_far_a_gesture_has_to_go() {
        let (from, to) = (fingers(3, 0.5, 0.35, 0.1), fingers(3, 0.4, 0.35, 0.1));
        let usual = ended(&play_scaled(1.0, from.clone(), to.clone(), 60)).0;
        let high = ended(&play_scaled(1.4, from.clone(), to.clone(), 60)).0;
        let low = ended(&play_scaled(0.7, from, to, 60)).0;
        assert!(low < usual && usual < high, "{low} {usual} {high}");
        assert!((high / usual - 1.4).abs() < 0.01);
    }

    #[test]
    fn a_gesture_under_way_keeps_its_sensitivity() {
        let mut recognizer = Recognizer::default();
        for (step, x) in [0.5, 0.45, 0.4].into_iter().enumerate() {
            recognizer.feed(&Frame {
                time_ms: step as u64 * 10,
                contacts: fingers(3, x, 0.35, 0.1),
            });
            // Changed in the middle of the swipe.
            recognizer.set_sensitivity(3.0);
        }
        assert_eq!(recognizer.scale, 1.0);
    }

    #[test]
    fn a_short_slow_swipe_is_taken_back() {
        let events = play(fingers(3, 0.5, 0.35, 0.1), fingers(3, 0.44, 0.35, 0.1), 60);
        let (progress, velocity) = ended(&events);
        assert!(progress > 0.1 && progress < 0.3, "{progress}");
        assert!(!commits(progress, velocity));
    }

    #[test]
    fn a_short_quick_flick_completes() {
        let events = play(fingers(3, 0.5, 0.35, 0.1), fingers(3, 0.42, 0.35, 0.1), 5);
        let (progress, velocity) = ended(&events);
        assert!(progress < 0.35 && velocity > 1.2, "{progress} {velocity}");
        assert!(commits(progress, velocity));
    }

    #[test]
    fn a_flick_back_takes_a_long_swipe_back() {
        assert!(commits(0.6, 0.0));
        assert!(!commits(0.6, -2.0));
        assert!(!commits(0.0, 3.0));
    }

    #[test]
    fn four_fingers_pinch_and_spread() {
        let together = fingers(4, 0.5, 0.35, 0.06);
        let apart = fingers(4, 0.5, 0.35, 0.18);
        let pinch = play(apart.clone(), together.clone(), 20);
        assert_eq!(begun(&pinch), Some(Gesture::Pinch));
        assert!(ended(&pinch).0 > 0.9);
        let spread = play(together, apart, 20);
        assert_eq!(begun(&spread), Some(Gesture::Spread));
    }

    #[test]
    fn two_fingers_from_the_right_edge() {
        let events = play(fingers(2, 0.93, 0.35, 0.1), fingers(2, 0.6, 0.35, 0.1), 20);
        assert_eq!(begun(&events), Some(Gesture::EdgeSwipe));
        assert!(ended(&events).0 > 0.9);
    }

    #[test]
    fn scrolling_with_two_fingers_is_not_a_gesture() {
        for (x, y) in [(0.5, 0.1), (0.2, 0.35), (0.8, 0.35)] {
            assert_eq!(
                play(fingers(2, 0.5, 0.35, 0.1), fingers(2, x, y, 0.1), 20),
                []
            );
        }
        // Down along the right edge.
        assert_eq!(
            play(fingers(2, 0.93, 0.1, 0.1), fingers(2, 0.93, 0.6, 0.1), 20),
            []
        );
    }

    #[test]
    fn taps_and_one_finger_do_nothing() {
        let still = fingers(4, 0.5, 0.35, 0.1);
        assert_eq!(play(still.clone(), still, 3), []);
        assert_eq!(
            play(fingers(1, 0.1, 0.1, 0.1), fingers(1, 0.9, 0.5, 0.1), 20),
            []
        );
        assert_eq!(
            play(fingers(5, 0.8, 0.35, 0.08), fingers(5, 0.2, 0.35, 0.08), 20),
            []
        );
    }

    #[test]
    fn fingers_may_land_one_by_one() {
        let mut recognizer = Recognizer::default();
        let all = fingers(3, 0.7, 0.35, 0.1);
        let mut events = Vec::new();
        for (step, count) in [1, 2, 3, 3].into_iter().enumerate() {
            events.extend(recognizer.feed(&Frame {
                time_ms: step as u64 * 10,
                contacts: all[..count].to_vec(),
            }));
        }
        assert_eq!(events, []);
        for step in 1..=10 {
            let contacts = all
                .iter()
                .map(|c| Contact {
                    x: c.x - step as f32 * 0.02,
                    ..*c
                })
                .collect();
            events.extend(recognizer.feed(&Frame {
                time_ms: 40 + step * 10,
                contacts,
            }));
        }
        assert_eq!(begun(&events), swipe(3, Direction::Left));
    }

    #[test]
    fn one_gesture_lasts_until_every_finger_is_up() {
        let mut recognizer = Recognizer::default();
        let mut time_ms = 0;
        let mut feed = |contacts: Vec<Contact>| {
            time_ms += 10;
            recognizer.feed(&Frame { time_ms, contacts })
        };
        feed(fingers(3, 0.5, 0.35, 0.1));
        assert!(!feed(fingers(3, 0.3, 0.35, 0.1)).is_empty());
        // One finger leaves early: that ends it, and the others do nothing.
        assert!(matches!(
            feed(fingers(2, 0.3, 0.35, 0.1))[..],
            [Event::End { .. }]
        ));
        assert_eq!(feed(fingers(2, 0.6, 0.35, 0.1)), []);
        assert_eq!(feed(fingers(3, 0.6, 0.35, 0.1)), []);
        assert_eq!(feed(fingers(3, 0.2, 0.35, 0.1)), []);
        feed(Vec::new());
        feed(fingers(3, 0.5, 0.35, 0.1));
        assert!(!feed(fingers(3, 0.3, 0.35, 0.1)).is_empty());
    }

    #[test]
    fn an_extra_finger_cancels() {
        let mut recognizer = Recognizer::default();
        let mut feed = |time_ms, contacts| recognizer.feed(&Frame { time_ms, contacts });
        feed(10, fingers(3, 0.5, 0.35, 0.1));
        feed(20, fingers(3, 0.3, 0.35, 0.1));
        assert_eq!(feed(30, fingers(4, 0.3, 0.35, 0.1)), [Event::Cancel]);
        assert_eq!(feed(40, fingers(4, 0.1, 0.35, 0.1)), []);
    }
}

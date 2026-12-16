//! Recognises touchpad gestures from raw contacts. No Windows, no UI: the
//! platform feeds it frames and the shell acts on the events.

pub mod assemble;
pub mod recognizer;
pub mod replay;

pub use recognizer::{Direction, Event, Gesture, Recognizer, commits};

/// A finger on the pad. Both coordinates are fractions of the pad's width, with
/// the origin at the top left, so distances mean the same in every direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// Everything touching the pad at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub time_ms: u64,
    pub contacts: Vec<Contact>,
}

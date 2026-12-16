//! Puts frames together from input reports.
//!
//! A touchpad with fewer finger slots in a report than fingers on it sends one
//! moment as several reports ("hybrid mode"): the first carries the number of
//! contacts, the following ones carry zero.

use crate::{Contact, Frame};

/// One finger slot of a report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub contact: Contact,
    /// The finger touches the pad; a lifted one is reported once more.
    pub touching: bool,
}

#[derive(Debug, Default)]
pub struct Assembler {
    /// Slots the current moment still misses.
    missing: usize,
    collected: Vec<Slot>,
}

impl Assembler {
    /// Takes one report and returns the frame it completes, if any. `count` is
    /// the report's contact count; `slots` are all finger slots it has room
    /// for, the unused ones included.
    pub fn feed(&mut self, time_ms: u64, count: usize, slots: &[Slot]) -> Option<Frame> {
        if count > 0 {
            self.missing = count;
            self.collected.clear();
        }
        let used = slots.len().min(self.missing);
        self.collected.extend_from_slice(&slots[..used]);
        self.missing -= used;
        if self.missing > 0 {
            return None;
        }
        let contacts = self
            .collected
            .drain(..)
            .filter(|slot| slot.touching)
            .map(|slot| slot.contact)
            .collect();
        Some(Frame { time_ms, contacts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(id: u32, touching: bool) -> Slot {
        Slot {
            contact: Contact { id, x: 0.5, y: 0.3 },
            touching,
        }
    }

    fn ids(frame: Option<Frame>) -> Vec<u32> {
        frame
            .expect("a frame")
            .contacts
            .iter()
            .map(|contact| contact.id)
            .collect()
    }

    #[test]
    fn a_report_with_room_for_everyone_is_a_frame() {
        let mut assembler = Assembler::default();
        let frame = assembler.feed(1, 2, &[slot(1, true), slot(2, true), slot(0, false)]);
        assert_eq!(ids(frame), [1, 2]);
    }

    #[test]
    fn several_reports_make_one_frame() {
        let mut assembler = Assembler::default();
        assert_eq!(assembler.feed(1, 3, &[slot(1, true), slot(2, true)]), None);
        // The second slot of this report is left over from before.
        let frame = assembler.feed(1, 0, &[slot(3, true), slot(2, true)]);
        assert_eq!(ids(frame), [1, 2, 3]);
    }

    #[test]
    fn a_lifted_finger_is_not_in_the_frame() {
        let mut assembler = Assembler::default();
        let frame = assembler.feed(1, 2, &[slot(1, false), slot(2, true)]);
        assert_eq!(ids(frame), [2]);
        let frame = assembler.feed(2, 1, &[slot(2, false), slot(0, false)]);
        assert_eq!(ids(frame), [] as [u32; 0]);
    }

    #[test]
    fn a_report_of_nobody_is_an_empty_frame() {
        let mut assembler = Assembler::default();
        assert_eq!(ids(assembler.feed(1, 0, &[slot(0, false)])), [] as [u32; 0]);
    }

    #[test]
    fn an_unfinished_moment_is_dropped_by_the_next_one() {
        let mut assembler = Assembler::default();
        assert_eq!(assembler.feed(1, 3, &[slot(1, true), slot(2, true)]), None);
        let frame = assembler.feed(2, 1, &[slot(4, true), slot(0, false)]);
        assert_eq!(ids(frame), [4]);
    }
}

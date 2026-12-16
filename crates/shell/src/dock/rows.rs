//! The order of what the dock shows: the launcher button, the entries with a
//! line between the pinned and the other running programs, then the bin. Pure
//! logic; the view and the layout both read it.

use super::apps::{Entry, Kind};
use super::layout::Cell;

/// Something in the dock a pointer can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Launcher,
    /// The entry with this index: a program, a folder or a line of the user's.
    App(usize),
    Bin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rows {
    /// The automatic line stands before this entry.
    pub auto_before: Option<usize>,
    entries: usize,
    bin: bool,
}

impl Rows {
    pub fn of(entries: &[Entry], bin: bool) -> Self {
        let first_running = entries.iter().position(|entry| !entry.pinned);
        let pinned_icons = entries
            .iter()
            .any(|entry| entry.pinned && entry.kind != Kind::Separator);
        let auto_before = first_running.filter(|&index| {
            pinned_icons && index > 0 && entries[index - 1].kind != Kind::Separator
        });
        Self {
            auto_before,
            entries: entries.len(),
            bin,
        }
    }

    /// The cells of the layout, in order.
    pub fn cells(&self, entries: &[Entry]) -> Vec<Cell> {
        let mut cells = vec![Cell::Icon];
        for (index, entry) in entries.iter().enumerate() {
            if self.auto_before == Some(index) {
                cells.push(Cell::Line);
            }
            cells.push(if entry.kind == Kind::Separator {
                Cell::Line
            } else {
                Cell::Icon
            });
        }
        if self.bin {
            cells.push(Cell::Line);
            cells.push(Cell::Icon);
        }
        cells
    }

    /// The cell a slot is drawn in.
    pub fn cell_of(&self, slot: Slot) -> usize {
        let auto = usize::from(self.auto_before.is_some());
        match slot {
            Slot::Launcher => 0,
            Slot::App(index) => {
                1 + index + usize::from(self.auto_before.is_some_and(|a| a <= index))
            }
            Slot::Bin => 2 + self.entries + auto,
        }
    }

    /// What is in a cell; `None` for a line that belongs to no entry.
    pub fn slot_at(&self, cell: usize) -> Option<Slot> {
        let auto = usize::from(self.auto_before.is_some());
        if cell == 0 {
            return Some(Slot::Launcher);
        }
        if self.bin && cell == 2 + self.entries + auto {
            return Some(Slot::Bin);
        }
        let inside = cell - 1;
        if let Some(before) = self.auto_before {
            if inside == before {
                return None;
            }
            if inside > before {
                return (inside - 1 < self.entries).then_some(Slot::App(inside - 1));
            }
        }
        (inside < self.entries).then_some(Slot::App(inside))
    }
}

#[cfg(test)]
mod tests {
    use config::AppTarget;

    use super::*;

    fn entry(pinned: bool, kind: Kind) -> Entry {
        Entry {
            key: String::new(),
            target: AppTarget::Uri { uri: String::new() },
            pinned,
            windows: Vec::new(),
            kind,
        }
    }

    #[test]
    fn a_line_stands_between_the_pinned_and_the_running() {
        let entries = [
            entry(true, Kind::App),
            entry(true, Kind::App),
            entry(false, Kind::App),
        ];
        let rows = Rows::of(&entries, true);
        assert_eq!(rows.auto_before, Some(2));
        assert_eq!(
            rows.cells(&entries),
            [
                Cell::Icon,
                Cell::Icon,
                Cell::Icon,
                Cell::Line,
                Cell::Icon,
                Cell::Line,
                Cell::Icon
            ]
        );
        assert_eq!(rows.cell_of(Slot::App(1)), 2);
        assert_eq!(rows.cell_of(Slot::App(2)), 4);
        assert_eq!(rows.cell_of(Slot::Bin), 6);
        assert_eq!(rows.slot_at(3), None);
        assert_eq!(rows.slot_at(4), Some(Slot::App(2)));
        assert_eq!(rows.slot_at(6), Some(Slot::Bin));
    }

    #[test]
    fn there_is_no_line_without_running_programs_or_pins() {
        let pinned = [entry(true, Kind::App)];
        assert_eq!(Rows::of(&pinned, false).auto_before, None);
        let running = [entry(false, Kind::App)];
        assert_eq!(Rows::of(&running, false).auto_before, None);
        assert_eq!(Rows::of(&[], false).cells(&[]), [Cell::Icon]);
    }

    #[test]
    fn a_line_of_the_users_stands_in_for_the_automatic_one() {
        let entries = [
            entry(true, Kind::App),
            entry(true, Kind::Separator),
            entry(false, Kind::App),
        ];
        let rows = Rows::of(&entries, false);
        assert_eq!(rows.auto_before, None);
        assert_eq!(
            rows.cells(&entries),
            [Cell::Icon, Cell::Icon, Cell::Line, Cell::Icon]
        );
        assert_eq!(rows.slot_at(2), Some(Slot::App(1)));
    }

    #[test]
    fn slots_and_cells_map_both_ways() {
        let entries = [
            entry(true, Kind::App),
            entry(false, Kind::App),
            entry(false, Kind::App),
        ];
        let rows = Rows::of(&entries, true);
        for slot in [
            Slot::Launcher,
            Slot::App(0),
            Slot::App(1),
            Slot::App(2),
            Slot::Bin,
        ] {
            assert_eq!(rows.slot_at(rows.cell_of(slot)), Some(slot));
        }
    }
}

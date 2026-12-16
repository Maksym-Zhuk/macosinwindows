//! Moving the selection around sections of a grid. Pure logic.
//!
//! Items are numbered through all sections; each section starts its own row.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Item numbers of every row, top to bottom.
pub fn rows(sections: &[usize], columns: usize) -> Vec<Range<usize>> {
    let columns = columns.max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    for &length in sections {
        let end = start + length;
        rows.extend(
            (start..end)
                .step_by(columns)
                .map(|first| first..(first + columns).min(end)),
        );
        start = end;
    }
    rows
}

/// Where the selection goes from `selected`; it stays put at the edges.
pub fn step(rows: &[Range<usize>], selected: usize, direction: Direction) -> usize {
    let Some(row) = rows.iter().position(|row| row.contains(&selected)) else {
        return 0;
    };
    let last = rows.last().map_or(0, |row| row.end - 1);
    let column = selected - rows[row].start;
    let in_row = |row: &Range<usize>| (row.start + column).min(row.end - 1);
    match direction {
        Direction::Left => selected.saturating_sub(1),
        Direction::Right => (selected + 1).min(last),
        Direction::Up => row
            .checked_sub(1)
            .map_or(selected, |above| in_row(&rows[above])),
        Direction::Down => rows.get(row + 1).map_or(selected, in_row),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_start_new_rows() {
        assert_eq!(rows(&[5, 3], 3), [0..3, 3..5, 5..8]);
        assert_eq!(rows(&[0, 2], 3), vec![Range { start: 0, end: 2 }]);
        assert!(rows(&[0, 0], 3).is_empty());
    }

    #[test]
    fn arrows_cross_sections_and_stop_at_the_edges() {
        let rows = rows(&[5, 3], 3);
        assert_eq!(step(&rows, 0, Direction::Left), 0);
        assert_eq!(step(&rows, 2, Direction::Right), 3);
        assert_eq!(step(&rows, 2, Direction::Down), 4, "a shorter row");
        assert_eq!(step(&rows, 4, Direction::Down), 6);
        assert_eq!(step(&rows, 6, Direction::Up), 4);
        assert_eq!(step(&rows, 7, Direction::Down), 7);
        assert_eq!(step(&rows, 7, Direction::Right), 7);
        assert_eq!(step(&[], 3, Direction::Down), 0);
    }
}

//! The grid of a month. Pure date arithmetic.

/// Days of each week, `None` outside the month.
pub type Week = [Option<u8>; 7];

fn is_leap(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

pub fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        _ => 28,
    }
}

/// The day of the week of a date, Monday being 0 (Sakamoto's method).
fn weekday(year: u16, month: u8, day: u8) -> u8 {
    const SHIFT: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let month = month.clamp(1, 12);
    let year = u32::from(year) - u32::from(month < 3);
    let sunday_based = (year + year / 4 - year / 100
        + year / 400
        + SHIFT[usize::from(month - 1)]
        + u32::from(day))
        % 7;
    ((sunday_based + 6) % 7) as u8
}

/// The weeks of a month, each starting on `first` (Monday being 0).
pub fn weeks(year: u16, month: u8, first: u8) -> Vec<Week> {
    let leading = (weekday(year, month, 1) + 7 - first % 7) % 7;
    let days = days_in_month(year, month);
    let cells = usize::from(leading + days).div_ceil(7) * 7;
    (0..cells)
        .map(|cell| {
            let day = cell as i32 - i32::from(leading) + 1;
            (1..=i32::from(days)).contains(&day).then_some(day as u8)
        })
        .collect::<Vec<_>>()
        .as_chunks::<7>()
        .0
        .to_vec()
}

/// The month `step` months away.
pub fn shift(year: u16, month: u8, step: i32) -> (u16, u8) {
    let months = i32::from(year) * 12 + i32::from(month) - 1 + step;
    (
        months.div_euclid(12) as u16,
        months.rem_euclid(12) as u8 + 1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn february_has_29_days_in_leap_years_only() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
    }

    #[test]
    fn a_month_starts_on_its_weekday() {
        // 1 December 2026 is a Tuesday.
        let monday_first = weeks(2026, 12, 0);
        assert_eq!(monday_first[0][..3], [None, Some(1), Some(2)]);
        assert_eq!(monday_first.len(), 5);
        assert_eq!(monday_first[4][3], Some(31));
        assert_eq!(monday_first[4][4], None);
        let sunday_first = weeks(2026, 12, 6);
        assert_eq!(sunday_first[0][..3], [None, None, Some(1)]);
    }

    #[test]
    fn months_shift_across_years() {
        assert_eq!(shift(2026, 12, 1), (2027, 1));
        assert_eq!(shift(2026, 1, -1), (2025, 12));
        assert_eq!(shift(2026, 6, -18), (2024, 12));
    }
}

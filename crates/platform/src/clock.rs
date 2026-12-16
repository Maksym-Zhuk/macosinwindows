//! The date and time, written the way the user's locale writes them.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
    DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx,
    LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER, TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{PCWSTR, w};

/// Weekday, day and month, such as "нд, 13 груд.".
const DATE: PCWSTR = w!("ddd, d MMM");

/// The current moment, ready to be shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Now {
    pub date: String,
    /// Without seconds, in the user's 12 or 24 hour form.
    pub time: String,
}

fn text(buffer: &[u16], length: i32) -> String {
    // The length includes the terminating zero.
    let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&buffer[..length.min(buffer.len())])
}

/// How the date is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateFormat {
    /// Weekday, day and month, such as "нд, 13 груд.".
    Short,
    /// The short date of the user's region.
    Numeric,
    Hidden,
}

pub fn now() -> Now {
    now_with(DateFormat::Short, false)
}

/// The current moment, the date written as asked and the time with or without
/// seconds.
pub fn now_with(date_format: DateFormat, seconds: bool) -> Now {
    let mut date = [0u16; 80];
    let mut time = [0u16; 80];
    // A null locale name stands for the user's locale.
    let locale = PCWSTR::null();
    // SAFETY: the buffers are passed with their lengths; no time means now.
    unsafe {
        let date_length = match date_format {
            DateFormat::Short => GetDateFormatEx(
                locale,
                ENUM_DATE_FORMATS_FLAGS(0),
                None,
                DATE,
                Some(&mut date),
                PCWSTR::null(),
            ),
            DateFormat::Numeric => GetDateFormatEx(
                locale,
                DATE_SHORTDATE,
                None,
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            ),
            // Only the terminating zero.
            DateFormat::Hidden => 1,
        };
        let time_length = GetTimeFormatEx(
            locale,
            if seconds {
                TIME_FORMAT_FLAGS(0)
            } else {
                TIME_NOSECONDS
            },
            None,
            PCWSTR::null(),
            Some(&mut time),
        );
        Now {
            date: text(&date, date_length),
            time: text(&time, time_length),
        }
    }
}

/// A day of the calendar; `month` counts from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

pub fn today() -> Date {
    // SAFETY: no preconditions.
    let now = unsafe { GetLocalTime() };
    Date {
        year: now.wYear,
        month: now.wMonth as u8,
        day: now.wDay as u8,
    }
}

/// A date written the way `format` says, in the user's language.
fn formatted(date: &SYSTEMTIME, format: PCWSTR) -> String {
    let mut buffer = [0u16; 80];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(date),
            format,
            Some(&mut buffer),
            PCWSTR::null(),
        )
    };
    text(&buffer, length)
}

fn day(year: u16, month: u8, day: u8) -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: year,
        wMonth: u16::from(month),
        wDay: u16::from(day),
        ..Default::default()
    }
}

/// The heading of a month, such as "грудень 2026".
pub fn month_title(year: u16, month: u8) -> String {
    formatted(&day(year, month, 1), w!("MMMM yyyy"))
}

/// Short names of the days of the week, Monday first.
pub fn weekday_names() -> [String; 7] {
    // 1 January 2024 was a Monday.
    std::array::from_fn(|offset| formatted(&day(2024, 1, 1 + offset as u8), w!("ddd")))
}

/// The day a week starts on in the user's locale, counted from Monday.
pub fn first_weekday() -> u8 {
    let mut value = [0u16; 2];
    // SAFETY: with `LOCALE_RETURN_NUMBER` the buffer receives a `u32`, two
    // characters long.
    let read = unsafe {
        GetLocaleInfoEx(
            PCWSTR::null(),
            LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER,
            Some(&mut value),
        )
    };
    if read == 0 {
        return 0;
    }
    (u32::from(value[0]) % 7) as u8
}

/// When something happened, from a Windows file time: the time for today,
/// otherwise the day and month.
pub fn moment(file_time: i64) -> String {
    let file_time = FILETIME {
        dwLowDateTime: file_time as u32,
        dwHighDateTime: (file_time >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: valid in and out pointers.
    let converted = unsafe {
        FileTimeToSystemTime(&file_time, &mut utc)
            .and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut local))
    };
    if converted.is_err() {
        return String::new();
    }
    let now = today();
    if (local.wYear, local.wMonth, local.wDay) != (now.year, now.month.into(), now.day.into()) {
        return formatted(&local, w!("d MMM"));
    }
    let mut buffer = [0u16; 80];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&local),
            PCWSTR::null(),
            Some(&mut buffer),
        )
    };
    text(&buffer, length)
}

/// How long until the seconds change.
pub fn millis_to_next_second() -> u64 {
    // SAFETY: no preconditions.
    let now = unsafe { GetLocalTime() };
    1000u64.saturating_sub(u64::from(now.wMilliseconds)).max(1)
}

/// How long until the shown time changes.
pub fn millis_to_next_minute() -> u64 {
    // SAFETY: no preconditions.
    let now = unsafe { GetLocalTime() };
    let past = u64::from(now.wSecond) * 1000 + u64::from(now.wMilliseconds);
    60_000u64.saturating_sub(past).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_moment_has_a_date_and_a_time() {
        let now = now();
        assert!(now.date.chars().any(|c| c.is_ascii_digit()), "{}", now.date);
        assert!(
            now.time.contains(':') || now.time.contains('.'),
            "{}",
            now.time
        );
        assert!(!now.time.ends_with('\0'));
    }

    #[test]
    fn the_calendar_has_names_and_a_first_day() {
        assert!(month_title(2026, 12).contains("2026"));
        let names = weekday_names();
        assert!(names.iter().all(|name| !name.is_empty()), "{names:?}");
        assert!(first_weekday() < 7);
        assert!(!moment(133_000_000_000_000_000).is_empty());
    }

    #[test]
    fn the_date_and_the_seconds_can_be_asked_for() {
        let plain = now_with(DateFormat::Short, false);
        let long = now_with(DateFormat::Short, true);
        assert!(
            long.time.len() > plain.time.len(),
            "{} {}",
            long.time,
            plain.time
        );
        assert!(now_with(DateFormat::Hidden, false).date.is_empty());
        assert!(
            now_with(DateFormat::Numeric, false)
                .date
                .chars()
                .any(|c| c.is_ascii_digit())
        );
        assert!((1..=1000).contains(&millis_to_next_second()));
    }

    #[test]
    fn the_next_minute_is_at_most_a_minute_away() {
        assert!((1..=60_000).contains(&millis_to_next_minute()));
    }
}

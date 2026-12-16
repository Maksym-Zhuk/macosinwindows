//! The Recycle Bin.

use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::core::{HSTRING, PCWSTR};

/// Counts items on all drives. Returns `true` when the state cannot be read.
pub fn is_empty() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a null root path queries every drive; `cbSize` is set.
    let result = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) };
    result.is_err() || { info.i64NumItems } == 0
}

pub fn open() -> windows::core::Result<()> {
    crate::launch::open(&HSTRING::from("shell:RecycleBinFolder"))
}

/// Empties the bin after the system's own confirmation dialog. Blocks until
/// the user answers: call it off the UI thread.
pub fn empty() -> windows::core::Result<()> {
    crate::icons::with_com(|| {
        // SAFETY: no owner window, all drives, and no flags that would skip the
        // confirmation.
        unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 0) }
    })
}

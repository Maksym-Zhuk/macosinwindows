//! The language Windows itself is shown in.

use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// The primary language identifier of Ukrainian.
const UKRAINIAN: u16 = 0x22;

pub fn windows_is_ukrainian() -> bool {
    // SAFETY: no preconditions.
    let language = unsafe { GetUserDefaultUILanguage() };
    // The low ten bits name the language, the rest its region.
    language & 0x3ff == UKRAINIAN
}

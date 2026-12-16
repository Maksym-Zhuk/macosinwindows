//! Starting the shell when the user signs in: a value of the `Run` key of the
//! current user. Changed only by the switch in the shell's settings.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE: PCWSTR = w!("macosinwindows");

/// Quoted, as the path may hold spaces.
fn command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether the shell is set to start with Windows.
pub fn is_enabled() -> bool {
    let mut size = 0u32;
    // SAFETY: with no buffer only the size is asked for.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    status.is_ok()
}

/// Starts the program running now with Windows, or stops doing so.
pub fn set_enabled(enabled: bool) -> io::Result<()> {
    if !enabled {
        // SAFETY: deletes only this program's value.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        return status.ok().map_err(io::Error::other);
    }
    let text = HSTRING::from(command(&std::env::current_exe()?));
    // With the terminating zero, in bytes.
    let bytes = (text.len() + 1) * size_of::<u16>();
    // SAFETY: the data is a zero-terminated string of the size passed.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            REG_SZ.0,
            Some(text.as_ptr().cast()),
            bytes as u32,
        )
    };
    status.ok().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_path_with_spaces_is_quoted() {
        let exe = PathBuf::from(r"C:\Program Files\shell.exe");
        assert_eq!(command(&exe), r#""C:\Program Files\shell.exe""#);
    }
}

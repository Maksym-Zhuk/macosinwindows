//! Starting programs.

use config::AppTarget;
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// Blocks until the shell has started the target; call it off the UI thread.
pub fn launch(target: &AppTarget) -> windows::core::Result<()> {
    open(&crate::parsing_name(target))
}

/// Starts the target as administrator; Windows asks the user first.
pub fn launch_elevated(target: &AppTarget) -> windows::core::Result<()> {
    execute(&crate::parsing_name(target), w!("runas"))
}

pub(crate) fn open(file: &HSTRING) -> windows::core::Result<()> {
    execute(file, PCWSTR::null())
}

fn execute(file: &HSTRING, verb: PCWSTR) -> windows::core::Result<()> {
    crate::icons::with_com(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI,
            lpVerb: verb,
            lpFile: PCWSTR(file.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `file` and `verb` outlive the call and `cbSize` is set.
        unsafe {
            // Lets the new program come to the front even though the shell's
            // window may be gone by the time it shows its own.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            ShellExecuteExW(&mut info)
        }
    })
}

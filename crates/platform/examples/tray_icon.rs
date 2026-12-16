//! Probe of the tray: starts the shell's tray window, lets the programs that
//! run put their icons again, adds an icon of its own and clicks it.
//!
//! `cargo run -p platform --example tray_icon [legacy]`

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use platform::tray::{self, Click, Icon};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, IDI_APPLICATION, LoadIconW, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, TranslateMessage, WM_USER, WNDCLASSW,
};
use windows::core::w;

const CALLBACK: u32 = WM_USER + 7;

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == CALLBACK {
        println!(
            "  the icon was told: event {:#06x}, id {}, wparam {:#x}",
            lparam.0 & 0xFFFF,
            (lparam.0 >> 16) & 0xFFFF,
            wparam.0
        );
        return LRESULT(0);
    }
    // SAFETY: the default handling of a message of our window.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn pump(seconds: f32) {
    let until = Instant::now() + Duration::from_secs_f32(seconds);
    let mut message = MSG::default();
    while Instant::now() < until {
        // SAFETY: the window belongs to this thread.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn main() {
    let legacy = std::env::args().any(|argument| argument == "legacy");
    let held: Arc<Mutex<Vec<Icon>>> = Arc::default();
    let seen = held.clone();
    tray::start(move |icons| {
        println!("the tray holds {} icons", icons.len());
        if let Ok(mut seen) = seen.lock() {
            *seen = icons;
        }
        true
    });

    // SAFETY: a window of this process, and an icon of the system.
    unsafe {
        let module = GetModuleHandleW(None).expect("module");
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            lpszClassName: w!("TrayProbe"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            Default::default(),
            w!("TrayProbe"),
            w!("probe"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
        .expect("window");

        // Programs that run answer the broadcast with their icons.
        pump(3.0);
        println!("-- icons of the programs that run:");
        for icon in held.lock().expect("lock").iter() {
            println!(
                "   {:<28} {:<40} picture: {}",
                icon.program,
                icon.tip,
                icon.image.is_some()
            );
        }

        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 42,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: LoadIconW(None, IDI_APPLICATION).expect("icon"),
            ..Default::default()
        };
        for (index, unit) in "Tray probe".encode_utf16().enumerate() {
            data.szTip[index] = unit;
        }
        println!(
            "-- adding an icon of our own: {:?}",
            Shell_NotifyIconW(NIM_ADD, &data)
        );
        if !legacy {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            println!(
                "   version 4: {:?}",
                Shell_NotifyIconW(NIM_SETVERSION, &data)
            );
        }
        pump(0.5);

        let key = held
            .lock()
            .expect("lock")
            .iter()
            .find(|icon| icon.tip == "Tray probe")
            .map(|icon| icon.key);
        match key {
            Some(key) => {
                println!("-- the shell has it; clicking:");
                for click in [Click::Left, Click::Right, Click::Double] {
                    println!(" {click:?}");
                    tray::click(key, click, (100, 100));
                    pump(0.4);
                }
            }
            None => println!("-- the shell did NOT see our icon"),
        }
        println!("-- deleting: {:?}", Shell_NotifyIconW(NIM_DELETE, &data));
        pump(0.5);
    }
    tray::stop();
    pump(0.5);
    println!("the tray window is up: {}", tray::running());
}

//! Prints what the window tracker sees, for a few seconds.
//! `cargo run -p platform --example list_windows`

use std::sync::mpsc;
use std::time::{Duration, Instant};

fn main() {
    let (sender, receiver) = mpsc::channel();
    platform::windows_tracker::start(move |snapshot| sender.send(snapshot).is_ok());

    let deadline = Instant::now() + Duration::from_secs(5);
    while let Ok(snapshot) =
        receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        println!(
            "--- foreground {:?}, fullscreen {}, attention {:?}",
            snapshot.foreground, snapshot.fullscreen, snapshot.attention
        );
        for window in snapshot.windows {
            println!(
                "{:?} min={} aumid={:?} exe={:?} title={:?}",
                window.id, window.minimized, window.app.aumid, window.app.exe, window.title
            );
        }
    }
}

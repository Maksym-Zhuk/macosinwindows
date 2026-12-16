//! Writes the touchpad's frames to a file in the format of the `gestures`
//! tests:
//!
//! cargo run -p platform --example record_touchpad -- <file> [seconds]

use std::io::Write as _;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let path = arguments.next().ok_or("name a file to write to")?;
    let seconds: u64 = arguments.next().map_or(Ok(5), |text| text.parse())?;

    let (sender, frames) = mpsc::channel();
    platform::touchpad::start(move |frame| {
        // Fails only after the recording ended.
        let _ = sender.send(gestures::replay::line(frame));
    });

    let mut file = std::fs::File::create(&path)?;
    println!("touch the pad: recording for {seconds} s into {path}");
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut count = 0;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match frames.recv_timeout(left) {
            Ok(line) => {
                writeln!(file, "{line}")?;
                count += 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    println!("{count} frames");
    Ok(())
}

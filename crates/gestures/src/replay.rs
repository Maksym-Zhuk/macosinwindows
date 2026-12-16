//! Recorded contacts as text, so that real movements can be replayed in tests.
//!
//! One frame per line: the time in milliseconds, then `id:x:y` for every
//! finger. A line with only a time is a frame without fingers. `#` starts a
//! comment.

use std::fmt::Write as _;

use crate::{Contact, Frame};

/// The line for a frame, without its end.
pub fn line(frame: &Frame) -> String {
    let mut line = frame.time_ms.to_string();
    for contact in &frame.contacts {
        // Writing into a string cannot fail.
        let _ = write!(line, " {}:{:.4}:{:.4}", contact.id, contact.x, contact.y);
    }
    line
}

fn contact(text: &str) -> Option<Contact> {
    let mut parts = text.split(':');
    let contact = Contact {
        id: parts.next()?.parse().ok()?,
        x: parts.next()?.parse().ok()?,
        y: parts.next()?.parse().ok()?,
    };
    parts.next().is_none().then_some(contact)
}

/// Reads a recording. The error is the number of the first bad line.
pub fn parse(text: &str) -> Result<Vec<Frame>, usize> {
    let mut frames = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        let Some(time) = words.next() else {
            continue;
        };
        let time_ms = time.parse().map_err(|_| number + 1)?;
        let contacts = words
            .map(contact)
            .collect::<Option<Vec<_>>>()
            .ok_or(number + 1)?;
        frames.push(Frame { time_ms, contacts });
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_reads_back() {
        let frames = vec![
            Frame {
                time_ms: 5,
                contacts: vec![Contact {
                    id: 3,
                    x: 0.25,
                    y: 0.5,
                }],
            },
            Frame {
                time_ms: 12,
                contacts: Vec::new(),
            },
        ];
        let text: Vec<String> = frames.iter().map(line).collect();
        assert_eq!(parse(&text.join("\n")), Ok(frames));
    }

    #[test]
    fn comments_are_skipped_and_mistakes_located() {
        assert_eq!(parse("# nothing\n\n").map(|frames| frames.len()), Ok(0));
        assert_eq!(parse("1 1:0.5:0.5\n2 1:0.5"), Err(2));
    }
}

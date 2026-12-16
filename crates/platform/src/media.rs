//! What is playing, as Windows' media controls report it. Every function
//! blocks: call it off the UI thread.

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

/// Pictures larger than this are not worth reading.
const MAX_ART: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// The cover as the program gave it: PNG or JPEG bytes.
    pub art: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    PlayPause,
    Next,
    Previous,
}

fn session() -> windows::core::Result<Session> {
    Manager::RequestAsync()?.join()?.GetCurrentSession()
}

fn read_art(picture: &IRandomAccessStreamReference) -> windows::core::Result<Option<Vec<u8>>> {
    let stream = picture.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > MAX_ART {
        return Ok(None);
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size as u32)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(Some(bytes))
}

fn read() -> windows::core::Result<Playing> {
    let session = session()?;
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let status = session.GetPlaybackInfo()?.PlaybackStatus()?;
    Ok(Playing {
        title: properties.Title()?.to_string(),
        artist: properties.Artist()?.to_string(),
        playing: status == PlaybackStatus::Playing,
        art: properties
            .Thumbnail()
            .ok()
            .and_then(|picture| read_art(&picture).ok().flatten()),
    })
}

/// `None` when no program offers anything to play.
pub fn playing() -> Option<Playing> {
    // Without a session the call reports an error.
    read().ok().filter(|playing| !playing.title.is_empty())
}

pub fn control(control: Control) {
    let done = session().and_then(|session| {
        let operation = match control {
            Control::PlayPause => session.TryTogglePlayPauseAsync()?,
            Control::Next => session.TrySkipNextAsync()?,
            Control::Previous => session.TrySkipPreviousAsync()?,
        };
        operation.join()
    });
    if let Err(error) = done {
        tracing::warn!(%error, ?control, "cannot control the playback");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only reads: nothing is played or skipped.
    #[test]
    fn asking_what_plays_does_not_fail() {
        let _ = playing();
    }
}

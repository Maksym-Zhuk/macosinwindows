//! The Bluetooth radio. Every function blocks: call it off the UI thread.

use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};

fn bluetooth_radio() -> windows::core::Result<Option<Radio>> {
    let radios = Radio::GetRadiosAsync()?.join()?;
    for radio in radios {
        if radio.Kind()? == RadioKind::Bluetooth {
            return Ok(Some(radio));
        }
    }
    Ok(None)
}

/// Whether Bluetooth is on; `None` without a radio.
pub fn bluetooth() -> Option<bool> {
    let radio = bluetooth_radio()
        .inspect_err(|error| tracing::warn!(%error, "cannot read Bluetooth"))
        .ok()??;
    Some(radio.State().ok()? == RadioState::On)
}

/// Turns Bluetooth on or off. False when Windows does not allow it.
pub fn set_bluetooth(on: bool) -> windows::core::Result<bool> {
    let Some(radio) = bluetooth_radio()? else {
        return Ok(false);
    };
    let state = if on { RadioState::On } else { RadioState::Off };
    Ok(radio.SetStateAsync(state)?.join()? == RadioAccessStatus::Allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only reads: the radio is not switched.
    #[test]
    fn the_radio_can_be_asked_for() {
        assert!(bluetooth_radio().is_ok());
    }
}

//! The Bluetooth devices that are paired with this computer. Windows lets a
//! program read them and whether they are connected; connecting one is for the
//! system's own settings. Every function blocks: call it off the UI thread.

use std::collections::HashSet;

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::core::HSTRING;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub connected: bool,
}

/// The paired devices, connected ones first, then by name.
pub fn paired() -> windows::core::Result<Vec<Device>> {
    let mut found = Vec::new();
    let classic = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
    for info in DeviceInformation::FindAllAsyncAqsFilter(&classic)?.join()? {
        let id: HSTRING = info.Id()?;
        let connected = BluetoothDevice::FromIdAsync(&id)
            .and_then(|operation| operation.join())
            .and_then(|device| device.ConnectionStatus())
            .is_ok_and(|status| status == BluetoothConnectionStatus::Connected);
        found.push(Device {
            id: id.to_string(),
            name: info.Name()?.to_string(),
            connected,
        });
    }
    let low_energy = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
    for info in DeviceInformation::FindAllAsyncAqsFilter(&low_energy)?.join()? {
        let id: HSTRING = info.Id()?;
        let connected = BluetoothLEDevice::FromIdAsync(&id)
            .and_then(|operation| operation.join())
            .and_then(|device| device.ConnectionStatus())
            .is_ok_and(|status| status == BluetoothConnectionStatus::Connected);
        found.push(Device {
            id: id.to_string(),
            name: info.Name()?.to_string(),
            connected,
        });
    }
    Ok(tidy(found))
}

/// One entry per name (a device may show up both ways), the connected one wins.
fn tidy(mut devices: Vec<Device>) -> Vec<Device> {
    devices.retain(|device| !device.name.is_empty());
    devices.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.cmp(&b.name)));
    let mut seen = HashSet::new();
    devices.retain(|device| seen.insert(device.name.clone()));
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, connected: bool) -> Device {
        Device {
            id: name.into(),
            name: name.into(),
            connected,
        }
    }

    #[test]
    fn connected_devices_come_first_and_names_are_not_repeated() {
        let devices = tidy(vec![
            device("Mouse", false),
            device("Buds", false),
            device("Mouse", true),
            device("", true),
        ]);
        let names: Vec<_> = devices
            .iter()
            .map(|d| (d.name.as_str(), d.connected))
            .collect();
        assert_eq!(names, [("Mouse", true), ("Buds", false)]);
    }

    // Only reads: nothing is connected or changed.
    #[test]
    fn the_paired_devices_can_be_listed() {
        assert!(paired().is_ok());
    }
}

//! Volume, network, battery and keyboard layout, for the status bar.
//!
//! One thread owns the COM objects. Callbacks only post into its channel; it
//! reads what changed and publishes a [`Status`] whenever something differs.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::core::{PCWSTR, implement};

use crate::audio::{self, Output};
use crate::keyboard::{self, Layout};

/// How often the keyboard layout is read; Windows reports no change of it.
const LAYOUT_CHECK: Duration = Duration::from_millis(300);
/// The signal strength changes without a network event.
const NETWORK_CHECK: Duration = Duration::from_secs(10);
const BATTERY_CHECK: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub percent: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Network {
    #[default]
    Offline,
    /// Signal strength from 0 to 5.
    Wifi {
        bars: u8,
    },
    Wired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `None` without an output device.
    pub volume: Option<Volume>,
    pub network: Network,
    /// Whether the default microphone is muted; `None` without one.
    pub microphone: Option<bool>,
    /// `None` without a battery.
    pub battery: Option<Battery>,
    pub layout: Option<Layout>,
    /// The sound devices that can play, and the id of the one in use.
    pub outputs: Vec<Output>,
    pub output: Option<String>,
}

enum Event {
    VolumeChanged,
    DeviceChanged,
    NetworkChanged,
    SetVolume(u8),
    SetMuted(bool),
    SetMicMuted(bool),
    SetOutput(String),
}

static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();

/// Starts the watcher thread. `publish` runs on it and returning `false` stops
/// the publishing. Only the first call has an effect.
pub fn start(publish: impl FnMut(Status) -> bool + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    if EVENTS.set(sender.clone()).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("status".into())
        .spawn(move || run(sender, receiver, publish));
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the status watcher");
    }
}

fn post(event: Event) {
    if let Some(sender) = EVENTS.get() {
        // Fails only while shutting down.
        let _ = sender.send(event);
    }
}

/// Sets the volume of the default output device, in percent.
pub fn set_volume(percent: u8) {
    post(Event::SetVolume(percent.min(100)));
}

pub fn set_muted(muted: bool) {
    post(Event::SetMuted(muted));
}

/// Mutes or unmutes the default microphone for every program.
pub fn set_mic_muted(muted: bool) {
    post(Event::SetMicMuted(muted));
}

/// Makes a device from [`Status::outputs`] the default one.
pub fn set_output(id: String) {
    post(Event::SetOutput(id));
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeListener(Sender<Event>);

impl IAudioEndpointVolumeCallback_Impl for VolumeListener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = self.0.send(Event::VolumeChanged);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceListener(Sender<Event>);

impl IMMNotificationClient_Impl for DeviceListener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        let _ = self.0.send(Event::DeviceChanged);
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Event::DeviceChanged);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Event::DeviceChanged);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(Event::DeviceChanged);
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// The default output device and the listener registered on it.
struct Endpoint {
    volume: IAudioEndpointVolume,
    listener: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    fn open(
        devices: &IMMDeviceEnumerator,
        events: &Sender<Event>,
        flow: EDataFlow,
    ) -> Option<Self> {
        // SAFETY: COM is initialised on this thread.
        unsafe {
            let device = devices.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            let listener: IAudioEndpointVolumeCallback = VolumeListener(events.clone()).into();
            if let Err(error) = volume.RegisterControlChangeNotify(&listener) {
                tracing::warn!(%error, "volume changes will not be noticed");
            }
            Some(Self { volume, listener })
        }
    }

    fn read(&self) -> Option<Volume> {
        // SAFETY: the interface is alive.
        unsafe {
            let level = self.volume.GetMasterVolumeLevelScalar().ok()?;
            let muted = self.volume.GetMute().ok()?.as_bool();
            Some(Volume {
                percent: (level * 100.0).round().clamp(0.0, 100.0) as u8,
                muted,
            })
        }
    }

    fn set_volume(&self, percent: u8) {
        // SAFETY: the interface is alive; no event context is passed.
        let set = unsafe {
            self.volume
                .SetMasterVolumeLevelScalar(f32::from(percent) / 100.0, std::ptr::null())
        };
        if let Err(error) = set {
            tracing::warn!(%error, "cannot set the volume");
        }
    }

    fn set_muted(&self, muted: bool) {
        // SAFETY: as above.
        if let Err(error) = unsafe { self.volume.SetMute(muted, std::ptr::null()) } {
            tracing::warn!(%error, "cannot mute");
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: unregisters what `open` registered; fails harmlessly if the
        // device is gone.
        unsafe {
            let _ = self.volume.UnregisterControlChangeNotify(&self.listener);
        }
    }
}

fn read_network() -> Network {
    // An error means there is no connection.
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return Network::Offline;
    };
    if !profile.IsWlanConnectionProfile().unwrap_or(false) {
        return Network::Wired;
    }
    let bars = profile.GetSignalBars().and_then(|bars| bars.Value());
    Network::Wifi {
        bars: bars.unwrap_or(5),
    }
}

fn battery_of(status: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    // 128 means no battery, 255 that the state is unknown.
    if status.BatteryFlag == 255 || status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100
    {
        return None;
    }
    Some(Battery {
        percent: status.BatteryLifePercent,
        charging: status.ACLineStatus == 1,
    })
}

fn read_battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a valid out pointer.
    unsafe { GetSystemPowerStatus(&mut status).ok()? };
    battery_of(&status)
}

fn run(sender: Sender<Event>, events: Receiver<Event>, mut publish: impl FnMut(Status) -> bool) {
    // SAFETY: this thread lives as long as the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

    // SAFETY: COM is initialised.
    let devices: Option<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .inspect_err(|error| tracing::warn!(%error, "no audio devices"))
            .ok();
    // Held for as long as the thread runs: registering does not add a reference,
    // and a notification to a freed listener crashes the process.
    let listener: IMMNotificationClient = DeviceListener(sender.clone()).into();
    if let Some(devices) = &devices {
        // SAFETY: `listener` outlives the registration.
        if let Err(error) = unsafe { devices.RegisterEndpointNotificationCallback(&listener) } {
            tracing::warn!(%error, "a new output device will not be noticed");
        }
    }
    let handler = NetworkStatusChangedEventHandler::new(|_| {
        post(Event::NetworkChanged);
        Ok(())
    });
    if let Err(error) = NetworkInformation::NetworkStatusChanged(&handler) {
        tracing::warn!(%error, "network changes will be noticed with a delay");
    }

    let open = || {
        devices
            .as_ref()
            .and_then(|d| Endpoint::open(d, &sender, eRender))
    };
    let open_mic = || {
        devices
            .as_ref()
            .and_then(|d| Endpoint::open(d, &sender, eCapture))
    };
    let muted = |mic: &Option<Endpoint>| mic.as_ref().and_then(Endpoint::read).map(|v| v.muted);
    let read_outputs = || devices.as_ref().map(audio::outputs).unwrap_or_default();
    let mut endpoint = open();
    let mut mic = open_mic();
    let (outputs, output) = read_outputs();
    let mut status = Status {
        volume: endpoint.as_ref().and_then(Endpoint::read),
        microphone: muted(&mic),
        network: read_network(),
        battery: read_battery(),
        layout: keyboard::current(),
        outputs,
        output,
    };
    let mut published = None;
    let (mut network_at, mut battery_at) = (Instant::now(), Instant::now());
    loop {
        if published.as_ref() != Some(&status) {
            if !publish(status.clone()) {
                return;
            }
            published = Some(status.clone());
        }

        match events.recv_timeout(LAYOUT_CHECK) {
            Ok(Event::VolumeChanged) => {
                status.volume = endpoint.as_ref().and_then(Endpoint::read);
                status.microphone = muted(&mic);
            }
            Ok(Event::DeviceChanged) => {
                endpoint = open();
                mic = open_mic();
                status.volume = endpoint.as_ref().and_then(Endpoint::read);
                status.microphone = muted(&mic);
                (status.outputs, status.output) = read_outputs();
            }
            Ok(Event::SetOutput(id)) => {
                // The change comes back as a notification.
                if let Err(error) = audio::set_default(&id) {
                    tracing::warn!(%error, "cannot change the output device");
                }
            }
            Ok(Event::NetworkChanged) => status.network = read_network(),
            Ok(Event::SetVolume(percent)) => {
                if let Some(endpoint) = &endpoint {
                    endpoint.set_volume(percent);
                    status.volume = endpoint.read();
                }
            }
            Ok(Event::SetMuted(muted)) => {
                if let Some(endpoint) = &endpoint {
                    endpoint.set_muted(muted);
                    status.volume = endpoint.read();
                }
            }
            Ok(Event::SetMicMuted(on)) => {
                if let Some(mic) = &mic {
                    mic.set_muted(on);
                }
                status.microphone = muted(&mic);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Keeps the last layout while the shell's own window has the focus.
        if let Some(layout) = keyboard::current() {
            status.layout = Some(layout);
        }
        if network_at.elapsed() >= NETWORK_CHECK {
            status.network = read_network();
            network_at = Instant::now();
        }
        if battery_at.elapsed() >= BATTERY_CHECK {
            status.battery = read_battery();
            battery_at = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_without_a_battery_has_none() {
        let status = |flag, percent, line| SYSTEM_POWER_STATUS {
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            ACLineStatus: line,
            ..Default::default()
        };
        assert_eq!(battery_of(&status(128, 255, 1)), None);
        assert_eq!(battery_of(&status(255, 50, 0)), None);
        assert_eq!(battery_of(&status(1, 255, 0)), None);
        assert_eq!(
            battery_of(&status(8, 87, 1)),
            Some(Battery {
                percent: 87,
                charging: true
            })
        );
    }
}

//! The sound output devices and choosing which one is the default.
//!
//! Windows has no documented call to change the default device. The interface
//! used by the sound settings, `IPolicyConfig`, has been the same since Vista;
//! only the method needed here is declared, after placeholders for the ones
//! before it. Every function needs COM initialised on the calling thread.

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, IMMDevice, IMMDeviceEnumerator, eCommunications, eConsole,
    eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR};
use windows_core::HRESULT;

use crate::identity::string_property;

/// An output device the user can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Passed back to [`set_default`].
    pub id: String,
    pub name: String,
}

/// `PKEY_Device_FriendlyName`.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn get_mix_format(&self) -> HRESULT;
    unsafe fn get_device_format(&self) -> HRESULT;
    unsafe fn reset_device_format(&self) -> HRESULT;
    unsafe fn set_device_format(&self) -> HRESULT;
    unsafe fn get_processing_period(&self) -> HRESULT;
    unsafe fn set_processing_period(&self) -> HRESULT;
    unsafe fn get_share_mode(&self) -> HRESULT;
    unsafe fn set_share_mode(&self) -> HRESULT;
    unsafe fn get_property_value(&self) -> HRESULT;
    unsafe fn set_property_value(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}

/// Copies and frees a string the system allocated.
fn take(text: PWSTR) -> Option<String> {
    // SAFETY: a string from COM, read once and then freed.
    unsafe {
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        copy
    }
}

fn describe(device: &IMMDevice) -> Option<Output> {
    // SAFETY: COM is initialised by the caller.
    unsafe {
        let id = take(device.GetId().ok()?)?;
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let name = string_property(&store, &FRIENDLY_NAME).unwrap_or_else(|| id.clone());
        Some(Output { id, name })
    }
}

/// The devices that can play now, and the id of the default one.
pub(crate) fn outputs(devices: &IMMDeviceEnumerator) -> (Vec<Output>, Option<String>) {
    // SAFETY: COM is initialised by the caller.
    unsafe {
        let default = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|device| device.GetId().ok())
            .and_then(take);
        let Ok(found) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return (Vec::new(), default);
        };
        let outputs = (0..found.GetCount().unwrap_or(0))
            .filter_map(|index| found.Item(index).ok())
            .filter_map(|device| describe(&device))
            .collect();
        (outputs, default)
    }
}

/// Makes a device the one everything plays on.
pub(crate) fn set_default(id: &str) -> windows::core::Result<()> {
    let id = HSTRING::from(id);
    // SAFETY: COM is initialised by the caller; the string outlives the calls.
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy
                .set_default_endpoint(PCWSTR(id.as_ptr()), role)
                .ok()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::Media::Audio::MMDeviceEnumerator;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    use super::*;

    // Only reads: the default device is not changed.
    #[test]
    fn the_default_device_is_among_the_outputs() {
        // SAFETY: COM stays initialised for the life of the test thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).expect("audio");
            let (outputs, default) = outputs(&devices);
            if let Some(default) = default {
                assert!(outputs.iter().any(|output| output.id == default));
                assert!(outputs.iter().all(|output| !output.name.is_empty()));
            }
        }
    }
}

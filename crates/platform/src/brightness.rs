//! The brightness of a built-in display, through WMI. Every function blocks and
//! needs no COM set up by the caller.

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VariantToUInt32};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_CONNECT_USE_MAX_WAIT,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE,
    WbemLocator,
};
use windows::core::{BSTR, PCWSTR, w};

/// Runs `work` against the `root\WMI` namespace.
fn with_wmi<T>(
    work: impl FnOnce(&IWbemServices) -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    // SAFETY: a successful initialisation is paired with `CoUninitialize`.
    let initialised = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    // SAFETY: COM is initialised; the interfaces are released before leaving.
    let result = unsafe {
        (|| {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let services = locator.ConnectServer(
                &BSTR::from(r"ROOT\WMI"),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                &BSTR::new(),
                None,
            )?;
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            work(&services)
        })()
    };
    if initialised {
        // SAFETY: paired with the call above on the same thread.
        unsafe { CoUninitialize() };
    }
    result
}

/// The first object a query finds.
///
/// # Safety
/// COM is initialised on this thread.
unsafe fn first(
    services: &IWbemServices,
    query: &str,
) -> windows::core::Result<Option<IWbemClassObject>> {
    // SAFETY: the caller's guarantee; the array has room for one object.
    unsafe {
        let found = services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(query),
            WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0),
            None,
        )?;
        let mut objects = [None];
        let mut returned = 0;
        found
            .Next(WBEM_INFINITE, &mut objects, &mut returned)
            .ok()?;
        let [object] = objects;
        Ok(object)
    }
}

/// # Safety
/// `object` is alive and `name` is a property of it.
unsafe fn property(object: &IWbemClassObject, name: PCWSTR) -> windows::core::Result<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: the caller's guarantee; a valid out pointer.
    unsafe { object.Get(name, 0, &mut value, None, None)? };
    Ok(value)
}

/// In percent; `None` without a built-in display that reports it.
pub fn get() -> Option<u8> {
    let read = with_wmi(|services| {
        // SAFETY: COM is initialised by `with_wmi`.
        unsafe {
            let query = "SELECT * FROM WmiMonitorBrightness WHERE Active=TRUE";
            let Some(monitor) = first(services, query)? else {
                return Ok(None);
            };
            let value = property(&monitor, w!("CurrentBrightness"))?;
            Ok(Some(VariantToUInt32(&value)?.min(100) as u8))
        }
    });
    // Desktop computers answer "not supported", which is not worth a warning.
    read.inspect_err(|error| tracing::debug!(%error, "no brightness"))
        .ok()
        .flatten()
}

/// Sets the brightness of the built-in display, in percent.
pub fn set(percent: u8) -> windows::core::Result<()> {
    with_wmi(|services| {
        // SAFETY: COM is initialised by `with_wmi`; every out pointer is valid.
        unsafe {
            let query = "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE";
            let Some(monitor) = first(services, query)? else {
                return Ok(());
            };
            let path = property(&monitor, w!("__PATH"))?;
            let path = BSTR::try_from(&path)?;

            let mut class = None;
            services.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                Default::default(),
                None,
                Some(&mut class),
                None,
            )?;
            let Some(class) = class else {
                return Ok(());
            };
            let mut signature = None;
            class.GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut signature,
                std::ptr::null_mut(),
            )?;
            let Some(signature) = signature else {
                return Ok(());
            };
            let arguments = signature.SpawnInstance(0)?;
            arguments.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            arguments.Put(w!("Brightness"), 0, &VARIANT::from(percent.min(100)), 0)?;
            services.ExecMethod(
                &path,
                &BSTR::from("WmiSetBrightness"),
                Default::default(),
                None,
                &arguments,
                None,
                None,
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only reads: the brightness is not changed.
    #[test]
    fn a_reading_is_a_percentage() {
        assert!(get().is_none_or(|percent| percent <= 100));
    }
}

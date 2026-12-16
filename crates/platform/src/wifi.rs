//! Wi-Fi through the WLAN API: the radio, the networks in range and joining
//! one.
//!
//! One thread owns the handle. The system's notification callback only posts
//! into its channel. A password lives only until the profile with it is handed
//! to Windows, and is never logged.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::WLAN_NOTIFICATION_SOURCES;
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA_PSK,
    DOT11_AUTH_ALGO_WPA3_SAE, DOT11_AUTH_ALGORITHM, DOT11_CIPHER_ALGO_CCMP, DOT11_CIPHER_ALGO_NONE,
    DOT11_CIPHER_ALGO_TKIP, DOT11_CIPHER_ALGORITHM, DOT11_SSID, L2_NOTIFICATION_DATA,
    WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE,
    WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_NOTIFICATION_DATA, WLAN_CONNECTION_PARAMETERS,
    WLAN_INTERFACE_INFO_LIST, WLAN_NOTIFICATION_SOURCE_ACM, WLAN_NOTIFICATION_SOURCE_MSM,
    WLAN_PHY_RADIO_STATE, WLAN_RADIO_STATE, WlanCloseHandle, WlanConnect, WlanDeleteProfile,
    WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle,
    WlanQueryInterface, WlanRegisterNotification, WlanScan, WlanSetInterface, WlanSetProfile,
    dot11_BSS_type_infrastructure, dot11_radio_state_off, dot11_radio_state_on,
    wlan_connection_mode_profile, wlan_intf_opcode_radio_state,
    wlan_notification_acm_connection_attempt_fail, wlan_notification_acm_connection_complete,
};
use windows::core::{GUID, HSTRING, PCWSTR};

/// Read again even without notifications.
const REFRESH: Duration = Duration::from_secs(5);
/// Notifications come in bursts.
const DEBOUNCE: Duration = Duration::from_millis(200);
/// An attempt to connect that says nothing for this long has failed.
const CONNECT_PATIENCE: Duration = Duration::from_secs(25);

const ACCESS_DENIED: u32 = 5;
const REASON_SUCCESS: u32 = 0;

/// How a network is protected, as far as the shell can join it itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    /// A password: WPA, WPA2 or WPA3 for home networks.
    Personal(Personal),
    /// Sign-in with an account and the like: Windows' own list does it.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Personal {
    authentication: &'static str,
    encryption: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// The name as sent over the air.
    pub ssid: Vec<u8>,
    pub name: String,
    /// Signal strength from 0 to 5.
    pub bars: u8,
    pub security: Security,
    /// Windows has a profile for it and needs no password.
    pub saved: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The password cannot be one.
    PasswordFormat,
    /// Windows could not join: most often a wrong password.
    Refused,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// `None` without a Wi-Fi adapter.
    pub radio: Option<bool>,
    pub networks: Vec<Network>,
    /// Windows refused to list networks; it may ask for location access.
    pub denied: bool,
    /// The network being joined.
    pub connecting: Option<Vec<u8>>,
    /// The last failed attempt.
    pub failure: Option<(Vec<u8>, Failure)>,
}

enum Command {
    Changed,
    /// Windows finished an attempt with this reason code.
    Connected(u32),
    Scan,
    SetRadio(bool),
    Connect {
        network: Network,
        password: Option<String>,
    },
}

static COMMANDS: OnceLock<Sender<Command>> = OnceLock::new();

/// Starts the Wi-Fi thread. `publish` runs on it and returning `false` stops
/// the publishing. Only the first call has an effect.
pub fn start(publish: impl FnMut(State) -> bool + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    if COMMANDS.set(sender).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("wifi".into())
        .spawn(move || run(receiver, publish));
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the Wi-Fi watcher");
    }
}

fn post(command: Command) {
    if let Some(sender) = COMMANDS.get() {
        // Fails only while shutting down.
        let _ = sender.send(command);
    }
}

/// Looks for networks again.
pub fn scan() {
    post(Command::Scan);
}

pub fn set_radio(on: bool) {
    post(Command::SetRadio(on));
}

/// Joins a network from [`State::networks`]; a new protected one needs its
/// password.
pub fn connect(network: Network, password: Option<String>) {
    post(Command::Connect { network, password });
}

unsafe extern "system" fn on_notification(
    data: *mut L2_NOTIFICATION_DATA,
    _context: *mut core::ffi::c_void,
) {
    // SAFETY: the system passes a valid notification for the duration of the
    // call.
    let Some(data) = (unsafe { data.as_ref() }) else {
        return;
    };
    let code = data.NotificationCode as i32;
    let connection = data.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM
        && (code == wlan_notification_acm_connection_complete.0
            || code == wlan_notification_acm_connection_attempt_fail.0);
    if connection
        && data.dwDataSize as usize >= size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>()
        && !data.pData.is_null()
    {
        // SAFETY: the size was checked for this code's structure.
        let result = unsafe { &*(data.pData as *const WLAN_CONNECTION_NOTIFICATION_DATA) };
        post(Command::Connected(result.wlanReasonCode));
    } else {
        post(Command::Changed);
    }
}

/// The handle and the first adapter.
struct Client {
    handle: HANDLE,
    interface: Option<GUID>,
}

impl Client {
    fn open() -> Option<Self> {
        let mut handle = HANDLE::default();
        let mut version = 0;
        // SAFETY: valid out pointers.
        let opened = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
        if opened != 0 {
            tracing::warn!(code = opened, "the WLAN service is not available");
            return None;
        }
        // SAFETY: the callback is `'static` and takes no context.
        let registered = unsafe {
            WlanRegisterNotification(
                handle,
                WLAN_NOTIFICATION_SOURCES(
                    WLAN_NOTIFICATION_SOURCE_ACM.0 | WLAN_NOTIFICATION_SOURCE_MSM.0,
                ),
                true,
                Some(on_notification),
                None,
                None,
                None,
            )
        };
        if registered != 0 {
            tracing::warn!(code = registered, "Wi-Fi changes will be seen late");
        }
        let mut client = Self {
            handle,
            interface: None,
        };
        client.find_interface();
        Some(client)
    }

    fn find_interface(&mut self) {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        // SAFETY: the list is read within its count and then freed.
        unsafe {
            if WlanEnumInterfaces(self.handle, None, &mut list) != 0 {
                return;
            }
            self.interface =
                ((*list).dwNumberOfItems > 0).then(|| (*list).InterfaceInfo[0].InterfaceGuid);
            WlanFreeMemory(list.cast());
        }
    }

    fn radio_states(&self, interface: &GUID) -> Option<WLAN_RADIO_STATE> {
        let mut size = 0;
        let mut data = std::ptr::null_mut();
        // SAFETY: the returned block holds a `WLAN_RADIO_STATE` and is freed.
        unsafe {
            let queried = WlanQueryInterface(
                self.handle,
                interface,
                wlan_intf_opcode_radio_state,
                None,
                &mut size,
                &mut data,
                None,
            );
            if queried != 0 {
                return None;
            }
            let state = (size as usize >= size_of::<WLAN_RADIO_STATE>())
                .then(|| *(data as *const WLAN_RADIO_STATE));
            WlanFreeMemory(data);
            state
        }
    }

    fn radio(&self, interface: &GUID) -> Option<bool> {
        let state = self.radio_states(interface)?;
        let phys = (state.dwNumberOfPhys as usize).min(state.PhyRadioState.len());
        Some(state.PhyRadioState[..phys].iter().any(|phy| {
            phy.dot11SoftwareRadioState == dot11_radio_state_on
                && phy.dot11HardwareRadioState == dot11_radio_state_on
        }))
    }

    fn set_radio(&self, on: bool) {
        let Some(interface) = self.interface else {
            return;
        };
        let Some(state) = self.radio_states(&interface) else {
            return;
        };
        let phys = (state.dwNumberOfPhys as usize).min(state.PhyRadioState.len());
        for phy in &state.PhyRadioState[..phys] {
            let wanted = WLAN_PHY_RADIO_STATE {
                dwPhyIndex: phy.dwPhyIndex,
                dot11SoftwareRadioState: if on {
                    dot11_radio_state_on
                } else {
                    dot11_radio_state_off
                },
                dot11HardwareRadioState: phy.dot11HardwareRadioState,
            };
            // SAFETY: the data matches the opcode and its size.
            let set = unsafe {
                WlanSetInterface(
                    self.handle,
                    &interface,
                    wlan_intf_opcode_radio_state,
                    size_of::<WLAN_PHY_RADIO_STATE>() as u32,
                    (&raw const wanted).cast(),
                    None,
                )
            };
            if set != 0 {
                tracing::warn!(code = set, "cannot switch the Wi-Fi radio");
            }
        }
    }

    /// The networks in range, or the error code.
    fn networks(&self, interface: &GUID) -> Result<Vec<Network>, u32> {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        // SAFETY: the entries follow the header, `dwNumberOfItems` of them; the
        // block is freed after they are copied.
        unsafe {
            let got = WlanGetAvailableNetworkList(self.handle, interface, 0, None, &mut list);
            if got != 0 {
                return Err(got);
            }
            let first = (&raw const (*list).Network).cast::<WLAN_AVAILABLE_NETWORK>();
            let entries = std::slice::from_raw_parts(first, (*list).dwNumberOfItems as usize);
            let networks = entries.iter().filter_map(network).collect();
            WlanFreeMemory(list.cast());
            Ok(merge(networks))
        }
    }

    fn scan(&self) {
        if let Some(interface) = self.interface {
            // SAFETY: a valid handle and interface.
            let scanned = unsafe { WlanScan(self.handle, &interface, None, None, None) };
            if scanned != 0 {
                tracing::debug!(code = scanned, "cannot scan for networks");
            }
        }
    }

    fn delete_profile(&self, name: &HSTRING) {
        if let Some(interface) = self.interface {
            // SAFETY: a valid handle, interface and string.
            unsafe { WlanDeleteProfile(self.handle, &interface, name, None) };
        }
    }

    /// Starts joining. The name of a profile made for the attempt comes back,
    /// so that it can be removed should the attempt fail.
    fn connect(
        &self,
        network: &Network,
        password: Option<&str>,
    ) -> Result<Option<HSTRING>, Failure> {
        let interface = self.interface.ok_or(Failure::Refused)?;
        let name = HSTRING::from(network.name.as_str());
        let mut made = None;
        if !network.saved {
            let xml = profile_xml(network, password).ok_or(Failure::PasswordFormat)?;
            let xml = HSTRING::from(xml);
            let mut reason = 0;
            // SAFETY: the strings outlive the call.
            let set = unsafe {
                WlanSetProfile(
                    self.handle,
                    &interface,
                    0,
                    &xml,
                    PCWSTR::null(),
                    true,
                    None,
                    &mut reason,
                )
            };
            if set != 0 {
                tracing::warn!(code = set, reason, "Windows rejected the network profile");
                return Err(Failure::Refused);
            }
            made = Some(name.clone());
        }
        let parameters = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        // SAFETY: the profile name outlives the call.
        let connected = unsafe { WlanConnect(self.handle, &interface, &parameters, None) };
        if connected != 0 {
            tracing::warn!(code = connected, "cannot connect");
            if let Some(made) = &made {
                self.delete_profile(made);
            }
            return Err(Failure::Refused);
        }
        Ok(made)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `open`.
        unsafe { WlanCloseHandle(self.handle, None) };
    }
}

fn security(secured: bool, auth: DOT11_AUTH_ALGORITHM, cipher: DOT11_CIPHER_ALGORITHM) -> Security {
    let encryption = match cipher {
        DOT11_CIPHER_ALGO_CCMP => Some("AES"),
        DOT11_CIPHER_ALGO_TKIP => Some("TKIP"),
        _ => None,
    };
    if !secured {
        return Security::Open;
    }
    if auth == DOT11_AUTH_ALGO_80211_OPEN && cipher == DOT11_CIPHER_ALGO_NONE {
        return Security::Open;
    }
    let authentication = match auth {
        DOT11_AUTH_ALGO_WPA_PSK => "WPAPSK",
        DOT11_AUTH_ALGO_RSNA_PSK => "WPA2PSK",
        DOT11_AUTH_ALGO_WPA3_SAE => "WPA3SAE",
        _ => return Security::Other,
    };
    match encryption {
        Some(encryption) => Security::Personal(Personal {
            authentication,
            encryption,
        }),
        None => Security::Other,
    }
}

fn network(entry: &WLAN_AVAILABLE_NETWORK) -> Option<Network> {
    let ssid: &DOT11_SSID = &entry.dot11Ssid;
    let length = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    // Hidden networks have no name to show.
    if length == 0 {
        return None;
    }
    let ssid = ssid.ucSSID[..length].to_vec();
    Some(Network {
        name: String::from_utf8_lossy(&ssid).into_owned(),
        ssid,
        bars: (entry.wlanSignalQuality.min(100) as u8).div_ceil(20),
        security: security(
            entry.bSecurityEnabled.as_bool(),
            entry.dot11DefaultAuthAlgorithm,
            entry.dot11DefaultCipherAlgorithm,
        ),
        saved: entry.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
        connected: entry.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
    })
}

/// One entry per network: the list has one with and one without the profile.
fn merge(found: Vec<Network>) -> Vec<Network> {
    let mut merged: Vec<Network> = Vec::new();
    for network in found {
        match merged.iter_mut().find(|known| known.ssid == network.ssid) {
            Some(known) => {
                known.bars = known.bars.max(network.bars);
                known.saved |= network.saved;
                known.connected |= network.connected;
            }
            None => merged.push(network),
        }
    }
    // The current one first, then by strength, then by name.
    merged.sort_by(|a, b| (b.connected, b.bars, &a.name).cmp(&(a.connected, a.bars, &b.name)));
    merged
}

fn escape(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&apos;".to_owned(),
            other => other.to_string(),
        })
        .collect()
}

/// Whether the text can be a password of a home network: 8 to 63 printable
/// characters, or the 64 hexadecimal digits of the key itself.
fn password_is_valid(password: &str) -> bool {
    let printable = password.chars().all(|c| (' '..='~').contains(&c));
    let key = password.len() == 64 && password.chars().all(|c| c.is_ascii_hexdigit());
    key || (printable && (8..=63).contains(&password.len()))
}

/// The profile Windows is given for a new network. `None` when the password
/// cannot be one, or the network needs more than a password.
fn profile_xml(network: &Network, password: Option<&str>) -> Option<String> {
    let name = escape(&network.name);
    let hex: String = network
        .ssid
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    let security = match network.security {
        Security::Open => concat!(
            "<authEncryption><authentication>open</authentication>",
            "<encryption>none</encryption><useOneX>false</useOneX></authEncryption>"
        )
        .to_owned(),
        Security::Personal(personal) => {
            let password = password.filter(|password| password_is_valid(password))?;
            let key_type = if password.len() == 64 {
                "networkKey"
            } else {
                "passPhrase"
            };
            format!(
                "<authEncryption><authentication>{}</authentication>\
                 <encryption>{}</encryption><useOneX>false</useOneX></authEncryption>\
                 <sharedKey><keyType>{key_type}</keyType><protected>false</protected>\
                 <keyMaterial>{}</keyMaterial></sharedKey>",
                personal.authentication,
                personal.encryption,
                escape(password)
            )
        }
        Security::Other => return None,
    };
    Some(format!(
        "<?xml version=\"1.0\"?>\
         <WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
         <name>{name}</name>\
         <SSIDConfig><SSID><hex>{hex}</hex><name>{name}</name></SSID></SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security>{security}</security></MSM>\
         </WLANProfile>"
    ))
}

/// What one attempt to join is waiting for.
struct Attempt {
    ssid: Vec<u8>,
    /// Removed again if the attempt fails.
    profile: Option<HSTRING>,
    started: Instant,
}

fn read(client: &mut Client, state: &mut State) {
    if client.interface.is_none() {
        client.find_interface();
    }
    let Some(interface) = client.interface else {
        state.radio = None;
        state.networks.clear();
        return;
    };
    state.radio = client.radio(&interface);
    match client.networks(&interface) {
        Ok(networks) => {
            state.networks = networks;
            state.denied = false;
        }
        Err(code) => {
            state.networks.clear();
            state.denied = code == ACCESS_DENIED;
        }
    }
}

fn run(commands: Receiver<Command>, mut publish: impl FnMut(State) -> bool) {
    let Some(mut client) = Client::open() else {
        publish(State::default());
        return;
    };
    let mut state = State::default();
    let mut attempt: Option<Attempt> = None;
    let mut published = None;
    loop {
        read(&mut client, &mut state);
        state.connecting = attempt.as_ref().map(|attempt| attempt.ssid.clone());
        if published.as_ref() != Some(&state) {
            if !publish(state.clone()) {
                return;
            }
            published = Some(state.clone());
        }

        let mut next = match commands.recv_timeout(REFRESH) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(command) = next {
            match command {
                Command::Changed => {}
                Command::Connected(reason) => {
                    if let Some(attempt) = attempt.take()
                        && reason != REASON_SUCCESS
                    {
                        tracing::info!(reason, "could not join the network");
                        if let Some(profile) = &attempt.profile {
                            client.delete_profile(profile);
                        }
                        state.failure = Some((attempt.ssid, Failure::Refused));
                    }
                }
                Command::Scan => client.scan(),
                Command::SetRadio(on) => client.set_radio(on),
                Command::Connect { network, password } => {
                    state.failure = None;
                    match client.connect(&network, password.as_deref()) {
                        Ok(profile) => {
                            attempt = Some(Attempt {
                                ssid: network.ssid,
                                profile,
                                started: Instant::now(),
                            });
                        }
                        Err(failure) => state.failure = Some((network.ssid, failure)),
                    }
                }
            }
            next = commands.recv_timeout(DEBOUNCE).ok();
        }
        if attempt
            .as_ref()
            .is_some_and(|attempt| attempt.started.elapsed() > CONNECT_PATIENCE)
            && let Some(attempt) = attempt.take()
        {
            if let Some(profile) = &attempt.profile {
                client.delete_profile(profile);
            }
            state.failure = Some((attempt.ssid, Failure::Refused));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WPA2: Security = Security::Personal(Personal {
        authentication: "WPA2PSK",
        encryption: "AES",
    });

    fn network(name: &str, security: Security) -> Network {
        Network {
            ssid: name.as_bytes().to_vec(),
            name: name.into(),
            bars: 3,
            security,
            saved: false,
            connected: false,
        }
    }

    #[test]
    fn a_profile_escapes_names_and_passwords() {
        let xml = profile_xml(&network("a<&b", WPA2), Some("pa<ss>word&")).expect("xml");
        assert!(xml.contains("<name>a&lt;&amp;b</name>"), "{xml}");
        assert!(xml.contains("<keyMaterial>pa&lt;ss&gt;word&amp;</keyMaterial>"));
        assert!(xml.contains("<hex>613C2662</hex>"));
        assert!(xml.contains("<authentication>WPA2PSK</authentication>"));
    }

    #[test]
    fn a_protected_network_needs_a_possible_password() {
        let net = network("home", WPA2);
        for wrong in [None, Some("short"), Some("ünicode-password")] {
            assert_eq!(profile_xml(&net, wrong), None, "{wrong:?}");
        }
        let long = "a".repeat(64);
        let xml = profile_xml(&net, Some(&long)).expect("a raw key");
        assert!(xml.contains("<keyType>networkKey</keyType>"));
    }

    #[test]
    fn an_open_network_needs_none_and_others_cannot_be_made() {
        let xml = profile_xml(&network("cafe", Security::Open), None).expect("xml");
        assert!(xml.contains("<authentication>open</authentication>"));
        assert!(!xml.contains("sharedKey"));
        assert_eq!(
            profile_xml(&network("work", Security::Other), Some("password1")),
            None
        );
    }

    #[test]
    fn one_entry_per_network_with_the_current_first() {
        let mut saved = network("home", WPA2);
        saved.saved = true;
        saved.connected = true;
        saved.bars = 2;
        let strong = Network {
            bars: 5,
            ..network("other", WPA2)
        };
        let merged = merge(vec![strong, network("home", WPA2), saved]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].name, "home");
        assert_eq!((merged[0].bars, merged[0].saved), (3, true));
    }

    // Only reads: nothing is connected or switched.
    #[test]
    fn the_networks_can_be_listed() {
        if let Some(client) = Client::open()
            && let Some(interface) = client.interface
        {
            let _ = client.radio(&interface);
            assert!(
                client
                    .networks(&interface)
                    .is_ok_and(|found| found.iter().all(|n| n.bars <= 5))
            );
        }
    }
}

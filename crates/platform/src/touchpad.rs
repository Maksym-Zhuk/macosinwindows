//! The contacts on a Precision Touchpad, read as raw input.
//!
//! One thread owns a hidden window that receives `WM_INPUT` and only copies the
//! reports into a channel; a second thread takes them apart with the HID parser
//! and puts frames together. The input arrives in the background too.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use gestures::assemble::{Assembler, Slot};
use gestures::{Contact, Frame};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidP_GetCaps, HidP_GetUsageValue,
    HidP_GetUsages, HidP_GetValueCaps, HidP_Input, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RID_INPUT, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDI_PREPARSEDDATA, RIM_TYPEHID,
    RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WNDCLASSW,
};
use windows::core::w;

const PAGE_GENERIC: u16 = 0x01;
const PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const USAGE_TOUCHPAD: u16 = 0x05;
const USAGE_TIP: u16 = 0x42;
const USAGE_CONFIDENCE: u16 = 0x47;
const USAGE_CONTACT_ID: u16 = 0x51;
const USAGE_CONTACT_COUNT: u16 = 0x54;

/// A touchpad that stops reporting with fingers down is taken to be empty.
const SILENCE: Duration = Duration::from_millis(200);

/// The reports of one `WM_INPUT`.
struct Input {
    device: isize,
    report_size: usize,
    data: Vec<u8>,
}

static INPUTS: OnceLock<Sender<Input>> = OnceLock::new();

/// Starts reading the touchpad. `publish` gets every frame on a background
/// thread and must not block. Only the first call has an effect.
pub fn start(publish: impl FnMut(&Frame) + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    if INPUTS.set(sender).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("touchpad".into())
        .spawn(move || run_parser(receiver, publish))
        .and_then(|_| {
            thread::Builder::new()
                .name("touchpad-input".into())
                .spawn(run_window)
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the touchpad reader");
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_INPUT
        && let Some(input) = read_input(HRAWINPUT(lparam.0 as *mut _))
        && let Some(sender) = INPUTS.get()
    {
        // Fails only while shutting down.
        let _ = sender.send(input);
    }
    // SAFETY: forwarding the unchanged message, which also frees the input.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Copies the HID reports of a raw input message.
fn read_input(handle: HRAWINPUT) -> Option<Input> {
    let header = size_of::<RAWINPUTHEADER>() as u32;
    let mut size = 0u32;
    // SAFETY: with no buffer only the size is written.
    unsafe { GetRawInputData(handle, RID_INPUT, None, &mut size, header) };
    if size < size_of::<RAWINPUTHEADER>() as u32 {
        return None;
    }
    // Aligned for `RAWINPUT`.
    let mut buffer = vec![0u64; size.div_ceil(8) as usize];
    // SAFETY: the buffer holds `size` bytes.
    let read = unsafe {
        GetRawInputData(
            handle,
            RID_INPUT,
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            header,
        )
    };
    if read != size {
        return None;
    }
    // SAFETY: the system wrote a `RAWINPUT`, followed by the report bytes.
    unsafe {
        let raw = &*(buffer.as_ptr().cast::<RAWINPUT>());
        if raw.header.dwType != RIM_TYPEHID.0 {
            return None;
        }
        let report_size = raw.data.hid.dwSizeHid as usize;
        let length = report_size.checked_mul(raw.data.hid.dwCount as usize)?;
        let start = (&raw const raw.data.hid.bRawData).cast::<u8>();
        let offset = start.offset_from(buffer.as_ptr().cast::<u8>()) as usize;
        if report_size == 0 || offset + length > size as usize {
            return None;
        }
        Some(Input {
            device: raw.header.hDevice.0 as isize,
            report_size,
            data: std::slice::from_raw_parts(start, length).to_vec(),
        })
    }
}

fn run_window() {
    // SAFETY: the class and window live as long as the process, and the thread
    // pumps their messages.
    unsafe {
        let created = GetModuleHandleW(None).and_then(|instance| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: w!("macosinwindows.touchpad"),
                ..Default::default()
            };
            RegisterClassW(&class);
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        });
        let registered = created.and_then(|window| {
            let device = RAWINPUTDEVICE {
                usUsagePage: PAGE_DIGITIZER,
                usUsage: USAGE_TOUCHPAD,
                dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
                hwndTarget: window,
            };
            RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32)
        });
        if let Err(error) = registered {
            tracing::warn!(%error, "no touchpad gestures");
            return;
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

/// The range a value may take.
#[derive(Debug, Clone, Copy)]
struct Range {
    min: i32,
    max: i32,
}

impl Range {
    fn fraction(self, value: u32) -> f32 {
        let span = (self.max - self.min).max(1) as f32;
        (value as i32 - self.min) as f32 / span
    }
}

/// Where one finger is in a report.
#[derive(Debug)]
struct Finger {
    collection: u16,
    x: Range,
    y: Range,
    /// Height of the pad over its width.
    aspect: f32,
}

/// How to read one touchpad's reports.
struct Device {
    /// The parser's description of the device, as the system handed it out.
    preparsed: Vec<u64>,
    fingers: Vec<Finger>,
    assembler: Assembler,
}

fn value_caps(preparsed: PHIDP_PREPARSED_DATA) -> Vec<HIDP_VALUE_CAPS> {
    let mut caps = HIDP_CAPS::default();
    // SAFETY: the preparsed data is the device's own.
    if unsafe { HidP_GetCaps(preparsed, &mut caps) } != HIDP_STATUS_SUCCESS {
        return Vec::new();
    }
    let mut length = caps.NumberInputValueCaps;
    let mut values = vec![HIDP_VALUE_CAPS::default(); length as usize];
    // SAFETY: the array has the length passed.
    let read =
        unsafe { HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut length, preparsed) };
    if read != HIDP_STATUS_SUCCESS {
        return Vec::new();
    }
    values.truncate(length as usize);
    values
}

fn usage_of(caps: &HIDP_VALUE_CAPS) -> u16 {
    // SAFETY: `IsRange` says which member of the union is set.
    unsafe {
        if caps.IsRange {
            caps.Anonymous.Range.UsageMin
        } else {
            caps.Anonymous.NotRange.Usage
        }
    }
}

/// The finger slots of a device, in their order in the report.
fn fingers(caps: &[HIDP_VALUE_CAPS]) -> Vec<Finger> {
    let find = |collection: u16, usage: u16| {
        caps.iter().find(|caps| {
            caps.UsagePage == PAGE_GENERIC
                && caps.LinkCollection == collection
                && usage_of(caps) == usage
        })
    };
    let mut collections: Vec<u16> = caps
        .iter()
        .filter(|caps| caps.UsagePage == PAGE_GENERIC && usage_of(caps) == USAGE_X)
        .map(|caps| caps.LinkCollection)
        .collect();
    collections.sort_unstable();
    collections.dedup();
    collections
        .into_iter()
        .filter_map(|collection| {
            let x = find(collection, USAGE_X)?;
            let y = find(collection, USAGE_Y)?;
            // The physical size gives the true shape; without it the logical
            // units are taken to be square.
            let physical = (x.PhysicalMax - x.PhysicalMin, y.PhysicalMax - y.PhysicalMin);
            let logical = (x.LogicalMax - x.LogicalMin, y.LogicalMax - y.LogicalMin);
            let (width, height) = if physical.0 > 0 && physical.1 > 0 {
                physical
            } else {
                logical
            };
            Some(Finger {
                collection,
                x: Range {
                    min: x.LogicalMin,
                    max: x.LogicalMax,
                },
                y: Range {
                    min: y.LogicalMin,
                    max: y.LogicalMax,
                },
                aspect: height.max(1) as f32 / width.max(1) as f32,
            })
        })
        .collect()
}

impl Device {
    fn open(handle: isize) -> Option<Self> {
        let handle = HANDLE(handle as *mut _);
        let mut size = 0u32;
        // SAFETY: with no buffer only the size is written.
        unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, None, &mut size) };
        if size == 0 {
            return None;
        }
        let mut preparsed = vec![0u64; size.div_ceil(8) as usize];
        // SAFETY: the buffer holds `size` bytes.
        let read = unsafe {
            GetRawInputDeviceInfoW(
                Some(handle),
                RIDI_PREPARSEDDATA,
                Some(preparsed.as_mut_ptr().cast()),
                &mut size,
            )
        };
        if read == u32::MAX {
            return None;
        }
        let data = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
        let fingers = fingers(&value_caps(data));
        if fingers.is_empty() {
            return None;
        }
        tracing::info!(slots = fingers.len(), "touchpad found");
        Some(Self {
            preparsed,
            fingers,
            assembler: Assembler::default(),
        })
    }

    fn value(&self, report: &[u8], page: u16, collection: u16, usage: u16) -> Option<u32> {
        let mut value = 0u32;
        // SAFETY: the preparsed data belongs to the device that sent `report`.
        let status = unsafe {
            HidP_GetUsageValue(
                HidP_Input,
                page,
                Some(collection),
                usage,
                &mut value,
                PHIDP_PREPARSED_DATA(self.preparsed.as_ptr() as isize),
                report,
            )
        };
        (status == HIDP_STATUS_SUCCESS).then_some(value)
    }

    /// The digitizer buttons that are set for one finger.
    fn buttons(&self, report: &mut [u8], collection: u16) -> Vec<u16> {
        let mut usages = [0u16; 8];
        let mut length = usages.len() as u32;
        // SAFETY: as in `value`; the array has the length passed.
        let status = unsafe {
            HidP_GetUsages(
                HidP_Input,
                PAGE_DIGITIZER,
                Some(collection),
                usages.as_mut_ptr(),
                &mut length,
                PHIDP_PREPARSED_DATA(self.preparsed.as_ptr() as isize),
                report,
            )
        };
        if status != HIDP_STATUS_SUCCESS {
            return Vec::new();
        }
        usages[..length as usize].to_vec()
    }

    fn read(&mut self, time_ms: u64, report: &mut [u8]) -> Option<Frame> {
        // Reports of other collections carry no contact count.
        let count = self.value(report, PAGE_DIGITIZER, 0, USAGE_CONTACT_COUNT)?;
        let slots: Vec<Slot> = self
            .fingers
            .iter()
            .filter_map(|finger| {
                let x = self.value(report, PAGE_GENERIC, finger.collection, USAGE_X)?;
                let y = self.value(report, PAGE_GENERIC, finger.collection, USAGE_Y)?;
                let id = self
                    .value(report, PAGE_DIGITIZER, finger.collection, USAGE_CONTACT_ID)
                    .unwrap_or(u32::from(finger.collection));
                let buttons = self.buttons(report, finger.collection);
                // A palm is reported without confidence.
                let touching = buttons.contains(&USAGE_TIP) && buttons.contains(&USAGE_CONFIDENCE);
                Some(Slot {
                    contact: Contact {
                        id,
                        x: finger.x.fraction(x),
                        y: finger.y.fraction(y) * finger.aspect,
                    },
                    touching,
                })
            })
            .collect();
        self.assembler.feed(time_ms, count as usize, &slots)
    }
}

fn run_parser(inputs: Receiver<Input>, mut publish: impl FnMut(&Frame)) {
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u64;
    let mut devices: HashMap<isize, Option<Device>> = HashMap::new();
    let mut touched = false;
    loop {
        let input = if touched {
            inputs.recv_timeout(SILENCE)
        } else {
            inputs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let mut input = match input {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => {
                touched = false;
                publish(&Frame {
                    time_ms: now(),
                    contacts: Vec::new(),
                });
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let device = devices
            .entry(input.device)
            .or_insert_with(|| Device::open(input.device));
        let Some(device) = device else {
            continue;
        };
        for report in input.data.chunks_exact_mut(input.report_size) {
            if let Some(frame) = device.read(now(), report) {
                touched = !frame.contacts.is_empty();
                publish(&frame);
            }
        }
    }
}

/// Which of Windows' own gestures with several fingers are on. The shell reads
/// these settings and never changes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemGestures {
    pub three_finger_swipes: bool,
    pub four_finger_swipes: bool,
}

/// `None` on a computer without a Precision Touchpad.
pub fn system_gestures() -> Option<SystemGestures> {
    let read = |name| {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: the buffer matches the size passed.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad"),
                name,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut size),
            )
        };
        status.is_ok().then_some(value)
    };
    // The key exists on every computer with such a pad.
    read(w!("CursorSpeed"))?;
    // A missing value means the default, which is on.
    Some(SystemGestures {
        three_finger_swipes: read(w!("ThreeFingerSlideEnabled")).is_none_or(|value| value != 0),
        four_finger_swipes: read(w!("FourFingerSlideEnabled")).is_none_or(|value| value != 0),
    })
}

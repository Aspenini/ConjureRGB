//! HID collections and PCI devices, through SetupAPI and the HID class driver.

use crate::Reports;
use crate::asus_neo;
use crate::chimera;
use crate::lamp_array::{Attributes, Lamps, USAGE_PAGE};
use rgb_core::hardware::{Direction, Field};
use rgb_core::{DeviceError, Rgb};
use rgb_devices::registry::{HidId, PciMatch};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;

/// One top-level collection of a HID device.
#[derive(Debug, Clone)]
pub struct Interface {
    path: Vec<u16>,
    pub id: HidId,
    /// Report lengths in bytes, with the id.
    pub input: u16,
    pub output: u16,
    pub feature: u16,
}

impl Interface {
    /// The part of the path that depends on where the device is plugged in.
    pub fn place(&self) -> String {
        let path = String::from_utf16_lossy(&self.path).to_lowercase();
        path.split('#').nth(2).unwrap_or_default().into()
    }
}

pub(super) struct DeviceSet(pub(super) HDEVINFO);

impl Drop for DeviceSet {
    fn drop(&mut self) {
        // SAFETY: the set is valid and owned by this value.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

struct Handle(HANDLE);

// SAFETY: a file or event handle may be used from any thread.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and owned by this value.
        unsafe { CloseHandle(self.0) };
    }
}

struct Preparsed(PHIDP_PREPARSED_DATA);

// SAFETY: the data is not changed after it was made.
unsafe impl Send for Preparsed {}

impl Preparsed {
    fn of(file: &Handle) -> Option<Self> {
        let mut data: PHIDP_PREPARSED_DATA = 0;
        // SAFETY: `data` receives a pointer that is freed when this value is dropped.
        unsafe { HidD_GetPreparsedData(file.0, &mut data) }.then_some(Preparsed(data))
    }
}

impl Drop for Preparsed {
    fn drop(&mut self) {
        // SAFETY: made by HidD_GetPreparsedData and freed once.
        unsafe { HidD_FreePreparsedData(self.0) };
    }
}

fn last_error() -> DeviceError {
    // SAFETY: no preconditions.
    match unsafe { GetLastError() } {
        ERROR_DEVICE_NOT_CONNECTED
        | ERROR_FILE_NOT_FOUND
        | ERROR_PATH_NOT_FOUND
        | ERROR_BAD_COMMAND
        | ERROR_NO_SUCH_DEVICE
        | ERROR_INVALID_HANDLE => DeviceError::Gone,
        ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION => {
            DeviceError::Io("another program has exclusive use of the device".into())
        }
        code => DeviceError::Io(std::io::Error::from_raw_os_error(code as i32).to_string()),
    }
}

fn open_file(path: &[u16], access: u32, flags: u32) -> Result<Handle, DeviceError> {
    // SAFETY: `path` ends in a zero.
    let file = unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        CreateFileW(path.as_ptr(), access, share, null(), OPEN_EXISTING, flags, null_mut())
    };
    if file == INVALID_HANDLE_VALUE { Err(last_error()) } else { Ok(Handle(file)) }
}

/// Every HID collection present. The files are opened without read or write access, which asks
/// Windows what it knows and sends nothing to the device.
pub fn interfaces() -> Result<Vec<Interface>, String> {
    let mut class = Default::default();
    // SAFETY: `class` is a valid place for a GUID.
    unsafe { HidD_GetHidGuid(&mut class) };
    // SAFETY: the pointers are valid or null as allowed.
    let set = unsafe {
        let flags = DIGCF_PRESENT | DIGCF_DEVICEINTERFACE;
        SetupDiGetClassDevsW(&class, null(), null_mut(), flags)
    };
    if set == INVALID_HANDLE_VALUE as HDEVINFO {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let set = DeviceSet(set);
    let mut found = Vec::new();
    for index in 0.. {
        let mut data = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: the set and the pointers are valid.
        if unsafe { SetupDiEnumDeviceInterfaces(set.0, null(), &class, index, &mut data) } == 0 {
            break;
        }
        if let Some(interface) = interface_path(&set, &data).and_then(inspect) {
            found.push(interface);
        }
    }
    Ok(found)
}

fn interface_path(set: &DeviceSet, data: &SP_DEVICE_INTERFACE_DATA) -> Option<Vec<u16>> {
    let mut size = 0;
    // SAFETY: asks for the size only.
    unsafe { SetupDiGetDeviceInterfaceDetailW(set.0, data, null_mut(), 0, &mut size, null_mut()) };
    if size < 6 {
        return None;
    }
    // 32-bit units give the structure the alignment it needs.
    let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
    let detail = buffer.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    // SAFETY: the buffer has the size that was asked for, and `cbSize` is the fixed part.
    unsafe {
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        let (none, more) = (null_mut(), null_mut());
        if SetupDiGetDeviceInterfaceDetailW(set.0, data, detail, size, none, more) == 0 {
            return None;
        }
    }
    // The path follows the 4-byte size field and ends in a zero.
    let units: Vec<u16> = buffer[1..].iter().flat_map(|v| [*v as u16, (*v >> 16) as u16]).collect();
    let end = units.iter().position(|c| *c == 0)?;
    Some(units[..=end].to_vec())
}

fn inspect(path: Vec<u16>) -> Option<Interface> {
    let file = open_file(&path, 0, 0).ok()?;
    let size = size_of::<HIDD_ATTRIBUTES>() as u32;
    let mut ids = HIDD_ATTRIBUTES { Size: size, ..Default::default() };
    let data = Preparsed::of(&file)?;
    let mut caps = HIDP_CAPS::default();
    // SAFETY: the file, the data and the out pointers are valid.
    let known = unsafe {
        HidD_GetAttributes(file.0, &mut ids)
            && HidP_GetCaps(data.0, &mut caps) == HIDP_STATUS_SUCCESS
    };
    known.then(|| Interface {
        id: HidId {
            vendor: ids.VendorID,
            product: ids.ProductID,
            revision: ids.VersionNumber,
            interface: interface_number(&String::from_utf16_lossy(&path)),
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            feature: caps.FeatureReportByteLength,
        },
        input: caps.InputReportByteLength,
        output: caps.OutputReportByteLength,
        feature: caps.FeatureReportByteLength,
        path,
    })
}

/// What the reports of a collection are made of, as Windows' parser understood the device's
/// description of itself. Nothing is sent to the device.
pub fn fields(i: &Interface) -> Vec<Field> {
    let Some(data) = open_file(&i.path, 0, 0).ok().and_then(|f| Preparsed::of(&f)) else {
        return Vec::new();
    };
    let mut caps = HIDP_CAPS::default();
    // SAFETY: the data and the out pointer are valid.
    if unsafe { HidP_GetCaps(data.0, &mut caps) } != HIDP_STATUS_SUCCESS {
        return Vec::new();
    }
    let kinds = [
        (Direction::Input, HidP_Input, caps.NumberInputValueCaps, caps.NumberInputButtonCaps),
        (Direction::Output, HidP_Output, caps.NumberOutputValueCaps, caps.NumberOutputButtonCaps),
        (
            Direction::Feature,
            HidP_Feature,
            caps.NumberFeatureValueCaps,
            caps.NumberFeatureButtonCaps,
        ),
    ];
    // For a single usage the second number is reserved.
    let usage = |is_range: bool, range: [u16; 2]| match range {
        [first, last] if is_range && first != last => format!("{first:04X}-{last:04X}"),
        [first, _] => format!("{first:04X}"),
    };
    let mut found = Vec::new();
    for (direction, kind, mut values, mut buttons) in kinds {
        let mut list = vec![HIDP_VALUE_CAPS::default(); values.into()];
        // SAFETY: the list has room for as many entries as `values` says.
        let status = unsafe { HidP_GetValueCaps(kind, list.as_mut_ptr(), &mut values, data.0) };
        if status == HIDP_STATUS_SUCCESS {
            found.extend(list.iter().take(values.into()).map(|c| {
                // SAFETY: any bits are valid numbers in both forms of the union.
                let range = unsafe { [c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax] };
                Field {
                    direction,
                    report: format!("{:02X}", c.ReportID),
                    usage_page: format!("{:04X}", c.UsagePage),
                    usage: usage(c.IsRange, range),
                    bits: c.BitSize,
                    count: c.ReportCount,
                }
            }));
        }
        let mut list = vec![HIDP_BUTTON_CAPS::default(); buttons.into()];
        // SAFETY: the list has room for as many entries as `buttons` says.
        let status = unsafe { HidP_GetButtonCaps(kind, list.as_mut_ptr(), &mut buttons, data.0) };
        if status == HIDP_STATUS_SUCCESS {
            found.extend(list.iter().take(buttons.into()).map(|c| {
                // SAFETY: any bits are valid numbers in both forms of the union.
                let range = unsafe { [c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax] };
                let several = if c.IsRange { range[1].saturating_sub(range[0]) + 1 } else { 1 };
                Field {
                    direction,
                    report: format!("{:02X}", c.ReportID),
                    usage_page: format!("{:04X}", c.UsagePage),
                    usage: usage(c.IsRange, range),
                    bits: 1,
                    count: several.max(c.ReportCount),
                }
            }));
        }
    }
    found
}

/// `\\?\hid#vid_046d&pid_c08b&mi_01&col05#…` is interface 1.
fn interface_number(path: &str) -> Option<u8> {
    let path = path.to_ascii_lowercase();
    let digits = path.split("&mi_").nth(1)?.get(..2)?;
    u8::from_str_radix(digits, 16).ok()
}

/// Every PCI device present, with the part of its id that says which slot it is in.
pub fn pci_devices() -> Result<Vec<(PciMatch, String)>, String> {
    let bus: Vec<u16> = "PCI\0".encode_utf16().collect();
    // SAFETY: the pointers are valid or null as allowed.
    let set = unsafe {
        let flags = DIGCF_PRESENT | DIGCF_ALLCLASSES;
        SetupDiGetClassDevsW(null(), bus.as_ptr(), null_mut(), flags)
    };
    if set == INVALID_HANDLE_VALUE as HDEVINFO {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let set = DeviceSet(set);
    let mut found = Vec::new();
    for index in 0.. {
        let size = size_of::<SP_DEVINFO_DATA>() as u32;
        let mut data = SP_DEVINFO_DATA { cbSize: size, ..Default::default() };
        let mut id = [0u16; 256];
        // SAFETY: the set, the data and the buffer are valid for the lengths given.
        unsafe {
            if SetupDiEnumDeviceInfo(set.0, index, &mut data) == 0 {
                break;
            }
            let length = id.len() as u32;
            if SetupDiGetDeviceInstanceIdW(set.0, &data, id.as_mut_ptr(), length, null_mut()) == 0 {
                continue;
            }
        }
        let end = id.iter().position(|c| *c == 0).unwrap_or(id.len());
        found.extend(parse_pci(&String::from_utf16_lossy(&id[..end])));
    }
    Ok(found)
}

/// `PCI\VEN_10DE&DEV_2B85&SUBSYS_53031462&REV_A1\4&…`
pub(super) fn parse_pci(id: &str) -> Option<(PciMatch, String)> {
    let mut parts = id.split('\\');
    let (_, ids, place) = (parts.next()?, parts.next()?, parts.next()?);
    let field = |name: &str, from: usize| {
        let value = ids.split('&').find_map(|p| p.strip_prefix(name))?;
        u16::from_str_radix(value.get(from..from + 4)?, 16).ok()
    };
    let id = PciMatch {
        vendor: field("VEN_", 0)?,
        device: field("DEV_", 0)?,
        subdevice: field("SUBSYS_", 0)?,
        subvendor: field("SUBSYS_", 4)?,
    };
    Some((id, place.to_lowercase()))
}

/// A collection opened for input and output reports.
pub struct HidPort {
    file: Handle,
    done: Handle,
    input: usize,
    output: usize,
}

const WRITE_TIME: Duration = Duration::from_millis(500);

impl HidPort {
    pub fn open(i: &Interface) -> Result<Self, DeviceError> {
        let file = open_file(&i.path, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED)?;
        // SAFETY: makes an unnamed event.
        let done = unsafe { CreateEventW(null(), 1, 0, null()) };
        if done.is_null() {
            return Err(last_error());
        }
        Ok(HidPort { file, done: Handle(done), input: i.input.into(), output: i.output.into() })
    }

    /// Runs one overlapped operation. `None` means it did not finish in time and was cancelled.
    fn run(
        &mut self,
        time: Duration,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> Result<Option<usize>, DeviceError> {
        let mut state = OVERLAPPED { hEvent: self.done.0, ..Default::default() };
        let mut moved = 0;
        // SAFETY: `state` and the caller's buffer live until GetOverlappedResult has returned
        // with waiting on, after which the system no longer uses them.
        unsafe {
            if start(self.file.0, &mut state) == 0 && GetLastError() != ERROR_IO_PENDING {
                return Err(last_error());
            }
            let milliseconds = time.as_micros().div_ceil(1000) as u32;
            if WaitForSingleObject(self.done.0, milliseconds) != WAIT_OBJECT_0 {
                CancelIoEx(self.file.0, &state);
            }
            if GetOverlappedResult(self.file.0, &state, &mut moved, 1) == 0 {
                return match GetLastError() {
                    ERROR_OPERATION_ABORTED => Ok(None),
                    _ => Err(last_error()),
                };
            }
        }
        Ok(Some(moved as usize))
    }
}

impl Reports for HidPort {
    fn write(&mut self, report: &[u8]) -> Result<(), DeviceError> {
        if report.len() != self.output {
            return Err(DeviceError::Unexpected(format!("its reports have {} bytes", self.output)));
        }
        let (data, length) = (report.as_ptr(), report.len() as u32);
        // SAFETY: `report` outlives `run`, which waits for the operation to end.
        self.run(WRITE_TIME, |f, o| unsafe { WriteFile(f, data, length, null_mut(), o) })?
            .map(drop)
            .ok_or_else(|| DeviceError::Io("the device did not take a report".into()))
    }

    fn read(&mut self, report: &mut [u8], time: Duration) -> Result<Option<usize>, DeviceError> {
        if report.len() < self.input {
            return Err(DeviceError::Unexpected(format!("its reports have {} bytes", self.input)));
        }
        let (data, length) = (report.as_mut_ptr(), self.input as u32);
        // SAFETY: `report` outlives `run`, which waits for the operation to end.
        self.run(time, |f, o| unsafe { ReadFile(f, data, length, null_mut(), o) })
    }
}

/// The lighting controller of ASUS's board. It is only sent the reports that
/// [`asus_neo::Report`] has.
pub struct BoardPort {
    port: HidPort,
    last: Option<Instant>,
}

impl BoardPort {
    pub fn open(i: &Interface) -> Result<Self, DeviceError> {
        const LENGTH: u16 = asus_neo::LENGTH as u16;
        if (i.input, i.output, i.feature) != (LENGTH, LENGTH, 0) {
            let lengths = format!("reports of {}/{}/{} bytes", i.input, i.output, i.feature);
            return Err(DeviceError::Unexpected(lengths));
        }
        Ok(BoardPort { port: HidPort::open(i)?, last: None })
    }
}

impl asus_neo::Port for BoardPort {
    fn send(&mut self, report: asus_neo::Report) -> Result<(), DeviceError> {
        if let Some(last) = self.last {
            std::thread::sleep(asus_neo::PACE.saturating_sub(last.elapsed()));
        }
        self.last = Some(Instant::now());
        self.port.write(&report.bytes())
    }

    fn receive(&mut self) -> Result<Option<[u8; asus_neo::LENGTH]>, DeviceError> {
        let mut answer = [0; asus_neo::LENGTH];
        Ok(self.port.read(&mut answer, WRITE_TIME)?.map(|_| answer))
    }
}

/// The lighting collection of a Chimera device. It is only sent the feature reports that
/// [`chimera::Report`] has.
pub struct ChimeraPort(Handle);

impl ChimeraPort {
    pub fn open(i: &Interface) -> Result<Self, DeviceError> {
        if usize::from(i.feature) != chimera::LENGTH {
            let length = format!("feature reports of {} bytes", i.feature);
            return Err(DeviceError::Unexpected(length));
        }
        Ok(ChimeraPort(open_file(&i.path, GENERIC_READ | GENERIC_WRITE, 0)?))
    }
}

impl chimera::Port for ChimeraPort {
    fn send(&mut self, report: chimera::Report) -> Result<(), DeviceError> {
        let report = report.bytes();
        // SAFETY: the buffer is valid for its length, and is only read.
        let ok = unsafe { HidD_SetFeature(self.0.0, report.as_ptr().cast(), report.len() as u32) };
        if ok { Ok(()) } else { Err(last_error()) }
    }
}

/// Where Windows keeps what the firmware says about the PC, copied when it starts.
pub const FIRMWARE: &str = r"HARDWARE\DESCRIPTION\System\BIOS";

/// The mainboard's product name. Empty if there is none.
pub fn board_name() -> String {
    machine_text(FIRMWARE, "BaseBoardProduct")
}

/// The text up to the first zero.
pub fn text(units: &[u16]) -> String {
    let end = units.iter().position(|c| *c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end]).trim().into()
}

/// A text about this PC from the registry. Empty if there is none.
pub fn machine_text(key: &str, value: &str) -> String {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(key), wide(value));
    let mut name = [0u16; 128];
    let mut size = size_of_val(&name) as u32;
    // SAFETY: the strings end in a zero, and `size` is the size of `name` in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            name.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status == ERROR_SUCCESS { text(&name) } else { String::new() }
}

/// The feature reports of a LampArray. Report ids and layouts differ between devices, so
/// Windows' parser places every value.
pub struct LampPort {
    file: Handle,
    data: Preparsed,
    length: usize,
}

mod usage {
    pub const ARRAY: u16 = 0x02;
    pub const LAMP_COUNT: u16 = 0x03;
    pub const WIDTH: u16 = 0x04;
    pub const HEIGHT: u16 = 0x05;
    pub const REQUEST: u16 = 0x20;
    pub const LAMP_ID: u16 = 0x21;
    pub const RESPONSE: u16 = 0x22;
    pub const X: u16 = 0x23;
    pub const Y: u16 = 0x24;
    pub const RED: u16 = 0x51;
    pub const GREEN: u16 = 0x52;
    pub const BLUE: u16 = 0x53;
    pub const INTENSITY: u16 = 0x54;
    pub const FLAGS: u16 = 0x55;
    pub const RANGE_UPDATE: u16 = 0x60;
    pub const FIRST: u16 = 0x61;
    pub const LAST: u16 = 0x62;
    pub const CONTROL: u16 = 0x70;
    pub const AUTONOMOUS: u16 = 0x71;
}

impl LampPort {
    pub fn open(i: &Interface) -> Result<Self, DeviceError> {
        let file = open_file(&i.path, GENERIC_READ | GENERIC_WRITE, 0)?;
        let data = Preparsed::of(&file).ok_or_else(last_error)?;
        Ok(LampPort { file, data, length: i.feature.into() })
    }

    /// The report whose collection has usage `collection`, found by a value it must contain.
    fn report_id(&self, collection: u16, value: u16) -> Result<u8, DeviceError> {
        let missing = || DeviceError::Unexpected(format!("report {collection:#04x} is missing"));
        let mut count = 32;
        let mut caps = [HIDP_VALUE_CAPS::default(); 32];
        // SAFETY: `caps` has room for `count` entries.
        let status = unsafe {
            HidP_GetSpecificValueCaps(
                HidP_Feature,
                USAGE_PAGE,
                0,
                value,
                caps.as_mut_ptr(),
                &mut count,
                self.data.0,
            )
        };
        if status != HIDP_STATUS_SUCCESS {
            return Err(missing());
        }
        let caps = &caps[..usize::from(count).min(32)];
        caps.iter().find(|c| c.LinkUsage == collection).map(|c| c.ReportID).ok_or_else(missing)
    }

    fn set(&self, report: &mut [u8], usage: u16, value: u32) -> Result<(), DeviceError> {
        // SAFETY: the report is as long as the preparsed data says.
        let status = unsafe {
            let (data, length) = (report.as_mut_ptr(), report.len() as u32);
            HidP_SetUsageValue(HidP_Feature, USAGE_PAGE, 0, usage, value, self.data.0, data, length)
        };
        if status == HIDP_STATUS_SUCCESS {
            Ok(())
        } else {
            Err(DeviceError::Unexpected(format!("value {usage:#04x} is missing")))
        }
    }

    fn get(&self, report: &[u8], usage: u16) -> Result<u32, DeviceError> {
        let mut value = 0;
        // SAFETY: the report is as long as the preparsed data says; it is only read.
        let status = unsafe {
            let (data, length) = (report.as_ptr().cast_mut(), report.len() as u32);
            HidP_GetUsageValue(
                HidP_Feature,
                USAGE_PAGE,
                0,
                usage,
                &mut value,
                self.data.0,
                data,
                length,
            )
        };
        if status == HIDP_STATUS_SUCCESS {
            Ok(value)
        } else {
            Err(DeviceError::Unexpected(format!("value {usage:#04x} is missing")))
        }
    }

    fn receive(&self, id: u8) -> Result<Vec<u8>, DeviceError> {
        let mut report = vec![0; self.length];
        report[0] = id;
        // SAFETY: the buffer is valid for its length.
        let ok = unsafe {
            HidD_GetFeature(self.file.0, report.as_mut_ptr().cast(), report.len() as u32)
        };
        if ok { Ok(report) } else { Err(last_error()) }
    }

    fn send(&self, id: u8, values: &[(u16, u32)]) -> Result<(), DeviceError> {
        let mut report = vec![0; self.length];
        report[0] = id;
        values.iter().try_for_each(|(usage, value)| self.set(&mut report, *usage, *value))?;
        // SAFETY: the buffer is valid for its length.
        let ok =
            unsafe { HidD_SetFeature(self.file.0, report.as_ptr().cast(), report.len() as u32) };
        if ok { Ok(()) } else { Err(last_error()) }
    }
}

impl Lamps for LampPort {
    fn attributes(&mut self) -> Result<Attributes, DeviceError> {
        let report = self.receive(self.report_id(usage::ARRAY, usage::LAMP_COUNT)?)?;
        Ok(Attributes {
            lamps: self.get(&report, usage::LAMP_COUNT)?,
            width: self.get(&report, usage::WIDTH)?,
            height: self.get(&report, usage::HEIGHT)?,
        })
    }

    fn position(&mut self, lamp: u32) -> Result<[u32; 2], DeviceError> {
        let request = self.report_id(usage::REQUEST, usage::LAMP_ID)?;
        self.send(request, &[(usage::LAMP_ID, lamp)])?;
        let report = self.receive(self.report_id(usage::RESPONSE, usage::X)?)?;
        if self.get(&report, usage::LAMP_ID)? != lamp {
            return Err(DeviceError::Unexpected("it described another lamp".into()));
        }
        Ok([self.get(&report, usage::X)?, self.get(&report, usage::Y)?])
    }

    fn set_autonomous(&mut self, on: bool) -> Result<(), DeviceError> {
        let id = self.report_id(usage::CONTROL, usage::AUTONOMOUS)?;
        self.send(id, &[(usage::AUTONOMOUS, on.into())])
    }

    fn set_range(
        &mut self,
        first: u32,
        last: u32,
        c: Rgb,
        complete: bool,
    ) -> Result<(), DeviceError> {
        let id = self.report_id(usage::RANGE_UPDATE, usage::FIRST)?;
        let values = [
            (usage::FLAGS, u32::from(complete)),
            (usage::FIRST, first),
            (usage::LAST, last),
            (usage::RED, c.r.into()),
            (usage::GREEN, c.g.into()),
            (usage::BLUE, c.b.into()),
            (usage::INTENSITY, 255),
        ];
        self.send(id, &values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_ids_are_read_correctly() {
        let path = r"\\?\HID#VID_046D&PID_C08B&MI_01&Col05#8&1a2b&0&0004#{4d1e55b2}";
        assert_eq!(interface_number(path), Some(1));
        assert_eq!(interface_number(r"\\?\hid#vid_046d&pid_c08b#7&1"), None);
        let (id, place) =
            parse_pci(r"PCI\VEN_10DE&DEV_2B85&SUBSYS_53031462&REV_A1\4&2283F625&0&0019").unwrap();
        let card =
            PciMatch { vendor: 0x10de, device: 0x2b85, subvendor: 0x1462, subdevice: 0x5303 };
        assert_eq!((id, place.as_str()), (card, "4&2283f625&0&0019"));
        assert!(parse_pci(r"PCI\VEN_10DE&DEV_2B85\1").is_none());
    }

    /// Looks at this PC's devices without sending anything to them.
    #[test]
    fn enumeration_works() {
        assert!(pci_devices().unwrap().iter().any(|(id, _)| id.vendor != 0));
        interfaces().unwrap();
    }
}

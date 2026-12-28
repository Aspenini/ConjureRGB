//! Start at login, and spotting other software that controls lights. Other programs are only
//! ever named to the user here. The one that can be closed is in `aura`.

use crate::wide;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Registry::*;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "ConjureRGB";

fn check(status: u32) -> io::Result<()> {
    if status == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(status as i32)) }
}

/// Adds or removes the current user's login entry for the engine.
pub fn set_start_at_login(program: &Path, enabled: bool) -> io::Result<()> {
    let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
    if enabled {
        let command = wide(&format!("\"{}\"", program.display()));
        check(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        })
    } else {
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            status => check(status),
        }
    }
}

/// Program name, and what to call it.
const LIGHTING_PROGRAMS: &[(&str, &str)] = &[
    ("signalrgb.exe", "SignalRGB"),
    ("openrgb.exe", "OpenRGB"),
    ("lightingservice.exe", "ASUS Aura (LightingService)"),
    ("armourycrate.exe", "ASUS Armoury Crate"),
    ("icue.exe", "Corsair iCUE"),
    ("lghub_agent.exe", "Logitech G HUB"),
    ("logi_lamparray_service.exe", "Logitech Dynamic Lighting service"),
    ("msi.centralserver.exe", "MSI Center"),
    ("ledkeeper2.exe", "MSI Mystic Light"),
    ("razer synapse service.exe", "Razer Synapse"),
    ("razerappengine.exe", "Razer Synapse"),
    ("nzxt cam.exe", "NZXT CAM"),
    ("l-connect 3.exe", "Lian Li L-Connect"),
    ("steelseriesggclient.exe", "SteelSeries GG"),
];

/// Running programs known to write to the same kinds of devices.
pub fn lighting_conflicts() -> Vec<String> {
    let running = processes();
    let is_running = |program: &str| running.iter().any(|p| p.file.eq_ignore_ascii_case(program));
    let mut found: Vec<String> = Vec::new();
    for (program, label) in LIGHTING_PROGRAMS {
        if is_running(program) && !found.iter().any(|f| f == label) {
            found.push((*label).into());
        }
    }
    if dynamic_lighting_enabled() {
        found.push("Windows Dynamic Lighting".into());
    }
    found
}

/// A running program.
pub(crate) struct Process {
    pub id: u32,
    pub parent: u32,
    /// Such as `Notepad.exe`.
    pub file: String,
}

pub(crate) fn processes() -> Vec<Process> {
    let mut found = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE {
            let snapshot = OwnedHandle::from_raw_handle(snapshot);
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
            while more != 0 {
                let name = &entry.szExeFile;
                let length = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                found.push(Process {
                    id: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                    file: String::from_utf16_lossy(&name[..length]),
                });
                more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
            }
        }
    }
    found
}

/// Whether Windows itself is set to drive LampArray devices.
pub fn dynamic_lighting_enabled() -> bool {
    let (key, value) = (wide(r"Software\Microsoft\Lighting"), wide("AmbientLightingEnabled"));
    let (mut data, mut size) = (0u32, 4u32);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut data).cast(),
            &mut size,
        )
    };
    status == 0 && data != 0
}

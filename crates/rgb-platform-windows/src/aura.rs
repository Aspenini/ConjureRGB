//! Closing the service that ASUS's software drives lights with, if the user turned that on.
//!
//! It is asked to stop the way Services in Windows does it, never ended by force, and nothing else
//! of ASUS's is touched. Only administrators may stop it, so the user is asked once to let their
//! own account stop this one service. ConjureRGB itself never runs as administrator.

use crate::{pipe, wide};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::Storage::FileSystem::READ_CONTROL;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

const NAME: &str = "LightingService";
/// How long it gets to stop.
const PATIENCE: Duration = Duration::from_secs(5);

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn open(access: u32) -> io::Result<Handle> {
    let handle = |raw: SC_HANDLE| {
        if raw.is_null() { Err(io::Error::last_os_error()) } else { Ok(Handle(raw)) }
    };
    unsafe {
        let manager = handle(OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT))?;
        handle(OpenServiceW(manager.0, wide(NAME).as_ptr(), access))
    }
}

/// Whether ASUS's service is on this PC. The name alone is too general to go by.
pub fn installed() -> bool {
    let Ok(service) = open(SERVICE_QUERY_CONFIG) else { return false };
    // Windows never needs more than 8 KB, and u64 gives the alignment it needs.
    let mut buffer = vec![0u64; 1024];
    let mut needed = 0;
    unsafe {
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        QueryServiceConfigW(service.0, config, 8192, &mut needed) != 0
            && text((*config).lpDisplayName).to_uppercase().starts_with("ASUS")
    }
}

/// # Safety
/// `from` must be null or point to text that ends with a zero.
unsafe fn text(from: *const u16) -> String {
    if from.is_null() {
        return String::new();
    }
    unsafe {
        let length = (0..).take_while(|i| *from.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(from, length))
    }
}

fn state(service: &Handle) -> io::Result<u32> {
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    match unsafe { QueryServiceStatus(service.0, &mut status) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(status.dwCurrentState),
    }
}

/// Stops the service and waits until it has. `None` if there was nothing to stop.
pub fn close() -> Option<Result<(), String>> {
    let running = |s: &Handle| state(s).is_ok_and(|s| s == SERVICE_RUNNING);
    open(SERVICE_QUERY_STATUS).ok().filter(running).filter(|_| installed())?;
    Some(stop().map_err(|e| {
        match e.raw_os_error().map(|e| e as u32) {
            Some(ERROR_ACCESS_DENIED) => "Windows did not allow it. Turn the setting off and on \
                                      again to give permission."
                .into(),
            _ => e.to_string(),
        }
    }))
}

fn stop() -> io::Result<()> {
    let service = open(SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } == 0 {
        let error = io::Error::last_os_error();
        // It may have stopped by itself in between.
        if error.raw_os_error() != Some(ERROR_SERVICE_NOT_ACTIVE as i32) {
            return Err(error);
        }
    }
    let deadline = Instant::now() + PATIENCE;
    while state(&service)? != SERVICE_STOPPED {
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "It did not stop in time."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Lets this user stop the service, or takes that back. Windows asks the user for permission,
/// unless nothing has to change.
pub fn allow(on: bool) -> Result<(), String> {
    if !installed() {
        return if on { Err("ASUS's lighting service is not installed".into()) } else { Ok(()) };
    }
    if on && open(SERVICE_STOP).is_ok() {
        return Ok(());
    }
    let change = || -> io::Result<()> {
        let rule = format!("(A;;WP;;;{})", pipe::user_sid()?);
        let Some(rights) = changed(&rights()?, &rule, on) else { return Ok(()) };
        run_as_administrator("sc.exe", &format!("sdset {NAME} {rights}"))
    };
    change().map_err(|e| match e.raw_os_error().map(|e| e as u32) {
        Some(ERROR_CANCELLED) => "Permission was not given".into(),
        _ => format!("Windows did not change the permission: {e}"),
    })?;
    if on && open(SERVICE_STOP).is_err() {
        return Err("Windows did not change the permission".into());
    }
    Ok(())
}

/// The access rights in `rights` with `rule` added or removed. `None` if that changes nothing.
fn changed(rights: &str, rule: &str, on: bool) -> Option<String> {
    match (rights.contains(rule), on) {
        (false, true) => Some(format!("{rights}{rule}")),
        (true, false) => Some(rights.replace(rule, "")),
        _ => None,
    }
}

/// Who may do what with the service, in Windows's text form.
fn rights() -> io::Result<String> {
    let service = open(READ_CONTROL)?;
    let mut buffer = vec![0u64; 1024];
    let (mut needed, mut out) = (0, null_mut());
    unsafe {
        let descriptor = buffer.as_mut_ptr().cast();
        let part = DACL_SECURITY_INFORMATION;
        if QueryServiceObjectSecurity(service.0, part, descriptor, 8192, &mut needed) == 0
            || ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                part,
                &mut out,
                null_mut(),
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let rights = text(out);
        LocalFree(out.cast());
        // Anything else would replace rights that were not understood.
        if rights.starts_with("D:") && rights.ends_with(')') && !rights.contains(' ') {
            Ok(rights)
        } else {
            Err(io::Error::other("its access rights are in an unknown form"))
        }
    }
}

/// Runs a program that is part of Windows, after Windows asked the user, and waits for it.
/// The thread should be one that ends afterwards.
fn run_as_administrator(program: &str, arguments: &str) -> io::Result<()> {
    let mut folder = [0u16; 260];
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let length = GetSystemDirectoryW(folder.as_mut_ptr(), folder.len() as u32) as usize;
        let folder = String::from_utf16_lossy(&folder[..length.min(folder.len())]);
        let file = wide(&format!(r"{folder}\{program}"));
        let (verb, arguments) = (wide("runas"), wide(arguments));
        let mut start = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: arguments.as_ptr(),
            nShow: SW_HIDE,
            ..std::mem::zeroed()
        };
        if ShellExecuteExW(&mut start) == 0 {
            return Err(io::Error::last_os_error());
        }
        if start.hProcess.is_null() {
            return Err(io::Error::other("it did not start"));
        }
        let process = OwnedHandle::from_raw_handle(start.hProcess);
        WaitForSingleObject(process.as_raw_handle(), INFINITE);
        let mut code = 0;
        GetExitCodeProcess(process.as_raw_handle(), &mut code);
        if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_to_stop_is_added_and_it_can_be_taken_back() {
        let before = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCLCSWLOCRRC;;;IU)";
        let rule = "(A;;WP;;;S-1-5-21-1-2-3-1001)";
        let after = changed(before, rule, true).unwrap();
        assert_eq!(after, format!("{before}{rule}"));
        assert_eq!(changed(&after, rule, true), None);
        assert_eq!(changed(&after, rule, false).unwrap(), before);
        assert_eq!(changed(before, rule, false), None);
    }

    /// Only reads, and only where the service exists.
    #[test]
    fn the_rights_on_this_pc_are_understood() {
        if installed() {
            let rights = rights().unwrap();
            eprintln!("{rights}");
            assert!(changed(&rights, "(A;;WP;;;S-1-0-0)", true).is_some());
        }
    }
}

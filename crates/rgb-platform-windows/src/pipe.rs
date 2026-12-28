//! A named pipe only the current user can open.
//!
//! The pipe's access list names one account, connections from other computers are refused, and a
//! client checks that the pipe belongs to its own user before it says anything.

use crate::wide;
use rgb_core::Paths;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const MAX_CONNECTIONS: u32 = 16;
const BUFFER: u32 = 64 * 1024;

/// The current user's SID in text form, such as `S-1-5-21-…`.
pub(crate) fn user_sid() -> io::Result<String> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        // TOKEN_USER is followed by the SID it points to; u64 gives the alignment it needs.
        let mut buffer = [0u64; 32];
        let mut length = 0;
        let ok = GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut length,
        );
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        sid_text((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// # Safety
/// `sid` must point to a valid SID.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let length = (0..).take_while(|i| *text.add(*i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(out)
    }
}

fn pipe_name(paths: &Paths, sid: &str) -> Vec<u16> {
    let suffix = paths.instance.as_ref().map(|i| format!("-{i}")).unwrap_or_default();
    wide(&format!(r"\\.\pipe\ConjureRGB-{sid}{suffix}"))
}

pub enum BindError {
    /// Another engine is already serving this user.
    AlreadyRunning,
    Io(io::Error),
}

pub struct Server {
    name: Vec<u16>,
    sid: String,
    next: Option<OwnedHandle>,
}

impl Server {
    /// Claims the pipe. Only one process can, which is what keeps the engine to one instance.
    pub fn bind(paths: &Paths) -> Result<Self, BindError> {
        let sid = user_sid().map_err(BindError::Io)?;
        let mut server = Server { name: pipe_name(paths, &sid), sid, next: None };
        match server.create(true) {
            Ok(handle) => server.next = Some(handle),
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                return Err(BindError::AlreadyRunning);
            }
            Err(e) => return Err(BindError::Io(e)),
        }
        Ok(server)
    }

    fn create(&self, first: bool) -> io::Result<OwnedHandle> {
        // Owner and sole grantee: this user. "P" blocks inherited entries.
        let sddl = wide(&format!("O:{0}D:P(A;;GA;;;{0})", self.sid));
        unsafe {
            let mut descriptor = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
            let handle = CreateNamedPipeW(
                self.name.as_ptr(),
                PIPE_ACCESS_DUPLEX | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                MAX_CONNECTIONS,
                BUFFER,
                BUFFER,
                0,
                &attributes,
            );
            let error = io::Error::last_os_error();
            LocalFree(descriptor);
            if handle == INVALID_HANDLE_VALUE {
                Err(error)
            } else {
                Ok(OwnedHandle::from_raw_handle(handle))
            }
        }
    }

    /// Waits for the next client.
    pub fn accept(&mut self) -> io::Result<File> {
        let handle = match self.next.take() {
            Some(handle) => handle,
            None => self.create(false)?,
        };
        if unsafe { ConnectNamedPipe(handle.as_raw_handle(), null_mut()) } == 0 {
            let error = io::Error::last_os_error();
            // The client was faster, and with the second one has already left again. Reading then
            // finds the end, as with any client that leaves.
            let early = [ERROR_PIPE_CONNECTED, ERROR_NO_DATA].map(|e| Some(e as i32));
            if !early.contains(&error.raw_os_error()) {
                return Err(error);
            }
        }
        // Another instance exists before this one is handed over, so the name never lapses.
        self.next = self.create(false).ok();
        Ok(File::from(handle))
    }
}

/// Connects to the running engine. `NotFound` means there is none.
pub fn connect(paths: &Paths) -> io::Result<File> {
    let sid = user_sid()?;
    let name = pipe_name(paths, &sid);
    for _ in 0..5 {
        // Identification level: the server may learn who is calling but not act as them.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            let file = unsafe { File::from_raw_handle(handle) };
            return if owner(&file)? == sid {
                Ok(file)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "another account is using the engine's pipe name",
                ))
            };
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) {
            return Err(error);
        }
        unsafe { WaitNamedPipeW(name.as_ptr(), 500) };
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "the engine is too busy to answer"))
}

fn owner(file: &File) -> io::Result<String> {
    unsafe {
        let (mut sid, mut descriptor) = (null_mut(), null_mut());
        let status = GetSecurityInfo(
            file.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let text = sid_text(sid);
        LocalFree(descriptor);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// As `conjure start` does, which only wants to know that the engine is there.
    #[test]
    fn a_client_that_leaves_at_once_does_not_close_the_pipe() {
        let paths = Paths {
            config: "".into(),
            data: "".into(),
            instance: Some(format!("test-hasty-{}", std::process::id())),
        };
        let Ok(mut server) = Server::bind(&paths) else { panic!("cannot bind") };
        drop(connect(&paths).unwrap());
        let _ = server.accept();
        assert!(connect(&paths).is_ok());
    }

    #[test]
    fn one_server_and_many_clients() {
        let paths = Paths {
            config: "".into(),
            data: "".into(),
            instance: Some(format!("test-{}", std::process::id())),
        };
        assert_eq!(connect(&paths).unwrap_err().kind(), io::ErrorKind::NotFound);
        let Ok(mut server) = Server::bind(&paths) else { panic!("cannot bind") };
        assert!(matches!(Server::bind(&paths), Err(BindError::AlreadyRunning)));
        let echo = std::thread::spawn(move || {
            for _ in 0..3 {
                let mut client = server.accept().unwrap();
                let mut byte = [0];
                client.read_exact(&mut byte).unwrap();
                client.write_all(&byte).unwrap();
            }
        });
        for i in 0..3u8 {
            let mut client = connect(&paths).unwrap();
            client.write_all(&[i]).unwrap();
            let mut byte = [0];
            client.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [i]);
        }
        echo.join().unwrap();
    }
}

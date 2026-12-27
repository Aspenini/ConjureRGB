//! Which apps have sound, so that one of them can be followed instead of everything.

use crate::com::{Apartment, Com, check};
use crate::{sound, system, wide};
use rgb_core::SoundApp;
use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Com::CLSCTX_ALL;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::core::{GUID, HRESULT};

const MANAGER: GUID = GUID::from_u128(0x77aa99a0_1bd6_484f_8bc7_2c654c9a9b6f);
const CONTROL: GUID = GUID::from_u128(0xbfb7ff88_7239_4fc9_8fa2_07c950be9c6d);

type Object = *mut c_void;

/// The apps that have opened a sound output, whether or not they are playing, by name.
pub fn list() -> Vec<SoundApp> {
    // COM is set up per thread, and the caller's belongs to the caller.
    let found = std::thread::spawn(|| {
        let _apartment = Apartment::enter()?;
        sessions(&sound::enumerator()?)
    });
    let sessions = found.join().ok().and_then(Result::ok).unwrap_or_default();
    let mut apps: Vec<SoundApp> = Vec::new();
    // Following an app opens an output of our own, which plays nothing.
    for (id, _) in sessions.into_iter().filter(|(id, _)| *id != std::process::id()) {
        let Some(path) = path(id) else { continue };
        let Some(file) = path.file_name().map(|f| f.to_string_lossy().into_owned()) else {
            continue;
        };
        if apps.iter().any(|a| a.file.eq_ignore_ascii_case(&file)) {
            continue;
        }
        let stem = path.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let mut name = description(&path).unwrap_or_else(|| stem.clone());
        if apps.iter().any(|a| a.name == name) {
            name = format!("{name} ({stem})");
        }
        apps.push(SoundApp { file, name });
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// The process to follow for an app: the first of its processes that started the others, and
/// preferably of those that play something.
pub(crate) fn process(enumerator: &Com, file: &str, current: Option<u32>) -> Option<u32> {
    let all = system::processes();
    let is_app = |p: &&system::Process| p.file.eq_ignore_ascii_case(file);
    let root = |id: u32| {
        let mut at = all.iter().find(|p| p.id == id).filter(is_app)?;
        // Bounded, as the ids of ended processes are used again and could form a circle.
        for _ in 0..16 {
            match all.iter().find(|p| p.id == at.parent && p.id != at.id).filter(is_app) {
                Some(parent) => at = parent,
                None => break,
            }
        }
        Some(at.id)
    };
    let sessions = sessions(enumerator).unwrap_or_default();
    let playing = sessions.iter().filter_map(|(id, on)| Some((1 + u8::from(*on), root(*id)?)));
    let running = all.iter().filter(is_app).filter_map(|p| Some((0, root(p.id)?)));
    playing.chain(running).max_by_key(|(rank, id)| (*rank, Some(*id) == current)).map(|(_, id)| id)
}

/// The processes with an open sound output, and whether something is playing.
fn sessions(enumerator: &Com) -> Result<Vec<(u32, bool)>, HRESULT> {
    type EnumEndpoints =
        unsafe extern "system" fn(Object, EDataFlow, DEVICE_STATE, *mut Object) -> HRESULT;
    type Count<T> = unsafe extern "system" fn(Object, *mut T) -> HRESULT;
    type Item<T> = unsafe extern "system" fn(Object, T, *mut Object) -> HRESULT;
    type Get = unsafe extern "system" fn(Object, *mut Object) -> HRESULT;
    let mut found = Vec::new();
    // SAFETY: the numbers are the places of EnumAudioEndpoints in IMMDeviceEnumerator, GetCount
    // and Item in IMMDeviceCollection, GetSessionEnumerator in IAudioSessionManager2, GetCount
    // and GetSession in IAudioSessionEnumerator, and GetState and GetProcessId in
    // IAudioSessionControl2. Every pointer is to a value of the type the method writes.
    unsafe {
        let mut object = null_mut();
        let list = enumerator.method::<EnumEndpoints>(3);
        let result = list(enumerator.0, eRender, DEVICE_STATE_ACTIVE, &mut object);
        let devices = Com::take(result, object)?;
        let mut count = 0u32;
        check(devices.method::<Count<u32>>(3)(devices.0, &mut count))?;
        for i in 0..count {
            // A device may go away at any time, which is no reason to miss the others.
            let one = || -> Result<Vec<(u32, bool)>, HRESULT> {
                let mut object = null_mut();
                let result = devices.method::<Item<u32>>(4)(devices.0, i, &mut object);
                let device = Com::take(result, object)?;
                let manager = sound::activate(&device, &MANAGER, CLSCTX_ALL)?;
                let mut object = null_mut();
                let result = manager.method::<Get>(5)(manager.0, &mut object);
                let list = Com::take(result, object)?;
                let mut count = 0i32;
                check(list.method::<Count<i32>>(3)(list.0, &mut count))?;
                let mut sessions = Vec::new();
                for i in 0..count {
                    let mut object = null_mut();
                    let result = list.method::<Item<i32>>(4)(list.0, i, &mut object);
                    let Ok(session) = Com::take(result, object) else { continue };
                    let Ok(session) = session.cast(&CONTROL) else { continue };
                    let (mut state, mut id) = (0i32, 0u32);
                    check(session.method::<Count<i32>>(3)(session.0, &mut state))?;
                    check(session.method::<Count<u32>>(14)(session.0, &mut id))?;
                    // Windows' own sounds have no process.
                    if id != 0 && state != AudioSessionStateExpired {
                        sessions.push((id, state == AudioSessionStateActive));
                    }
                }
                Ok(sessions)
            };
            found.extend(one().unwrap_or_default());
        }
    }
    Ok(found)
}

fn path(process: u32) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the handle is closed when dropped, and `length` is the size of the buffer.
    let ok = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        QueryFullProcessImageNameW(handle.as_raw_handle(), 0, buffer.as_mut_ptr(), &mut length)
    };
    (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize])))
}

/// What a program calls itself, as Task Manager shows it.
fn description(path: &std::path::Path) -> Option<String> {
    let file = wide(path.to_str()?);
    // SAFETY: the buffer has the size Windows asked for. Windows returns pointers into it with
    // the length of what is there, in bytes for the translation and in characters for the text.
    unsafe {
        let size = GetFileVersionInfoSizeW(file.as_ptr(), null_mut());
        let mut block = vec![0u32; (size as usize).div_ceil(4)];
        if size == 0 || GetFileVersionInfoW(file.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0
        {
            return None;
        }
        let query = |what: &str| {
            let (what, mut at, mut length) = (wide(what), null_mut(), 0);
            let ok = VerQueryValueW(block.as_ptr().cast(), what.as_ptr(), &mut at, &mut length);
            (ok != 0 && !at.is_null() && length > 0).then_some((at.cast::<u16>(), length as usize))
        };
        let (language, _) = query(r"\VarFileInfo\Translation").filter(|(_, bytes)| *bytes >= 4)?;
        let (language, page) = (*language, *language.add(1));
        let (text, length) =
            query(&format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.chars().take(60).collect())
    }
}

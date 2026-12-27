//! Reads graphics card temperatures through NVML, NVIDIA's documented monitoring library, which
//! comes with the driver. Only the functions named here are looked up, and all of them only read.

use crate::sensors::Shared;
use crate::wide;
use rgb_core::Live;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::*;

type Device = *mut c_void;
/// 0 is success.
type Status = i32;

/// `NVML_TEMPERATURE_GPU`: the sensor of the chip itself.
const CHIP: u32 = 0;
const EVERY: Duration = Duration::from_millis(1000);
const RETRY: Duration = Duration::from_secs(5);

struct Nvml {
    library: HMODULE,
    shutdown: unsafe extern "C" fn() -> Status,
    count: unsafe extern "C" fn(*mut u32) -> Status,
    device: unsafe extern "C" fn(u32, *mut Device) -> Status,
    temperature: unsafe extern "C" fn(Device, u32, *mut u32) -> Status,
}

impl Nvml {
    fn load() -> Option<Self> {
        let name = wide("nvml.dll");
        // SAFETY: loads the driver's library from the system folder only. The types are those of
        // NVIDIA's header for the functions asked for, and each pointer is checked before use.
        unsafe {
            let library = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return None;
            }
            let load = || {
                type Any = unsafe extern "system" fn() -> isize;
                let find = |name: &std::ffi::CStr| GetProcAddress(library, name.as_ptr().cast());
                let start: unsafe extern "C" fn() -> Status =
                    std::mem::transmute::<Any, _>(find(c"nvmlInit_v2")?);
                let nvml = Nvml {
                    library,
                    shutdown: std::mem::transmute::<Any, unsafe extern "C" fn() -> Status>(find(
                        c"nvmlShutdown",
                    )?),
                    count: std::mem::transmute::<Any, unsafe extern "C" fn(*mut u32) -> Status>(
                        find(c"nvmlDeviceGetCount_v2")?,
                    ),
                    device: std::mem::transmute::<
                        Any,
                        unsafe extern "C" fn(u32, *mut Device) -> Status,
                    >(find(c"nvmlDeviceGetHandleByIndex_v2")?),
                    temperature: std::mem::transmute::<
                        Any,
                        unsafe extern "C" fn(Device, u32, *mut u32) -> Status,
                    >(find(c"nvmlDeviceGetTemperature")?),
                };
                if start() == 0 {
                    return Some(nvml);
                }
                // It was not started, so it is not to be shut down either.
                std::mem::forget(nvml);
                None
            };
            let loaded = load();
            if loaded.is_none() {
                FreeLibrary(library);
            }
            loaded
        }
    }

    /// The temperature of the warmest card.
    fn read(&self) -> Option<u32> {
        // SAFETY: the library is started, and every pointer is to a value of the type it writes.
        unsafe {
            let mut count = 0;
            if (self.count)(&mut count) != 0 {
                return None;
            }
            let read = |i| {
                let (mut device, mut celsius) = (null_mut(), 0);
                let ok = (self.device)(i, &mut device) == 0
                    && (self.temperature)(device, CHIP, &mut celsius) == 0;
                ok.then_some(celsius)
            };
            (0..count.min(16)).filter_map(read).filter(|c| *c < 200).max()
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: it was started, and nothing from the library is used after this.
        unsafe {
            (self.shutdown)();
            FreeLibrary(self.library);
        }
    }
}

pub(crate) fn follow(shared: &Shared) {
    while !shared.has_ended() {
        if let Some(nvml) = Nvml::load() {
            while let Some(celsius) = nvml.read().filter(|_| !shared.has_ended()) {
                shared.set(Live { gpu_temperature: Some(celsius as f32), ..Default::default() });
                shared.wait(EVERY);
            }
        }
        shared.fail("No NVIDIA graphics card gives its temperature.".into());
        shared.wait(RETRY);
    }
}

//! The one NVAPI function this application needs, and the few to find the right card.
//!
//! NVAPI hands out its functions by number. None that change clocks, voltages, power or fans is
//! ever looked up here. The bus write itself is reachable only through [`LightingBus`], which
//! fixes the port and address of the lighting controller.

use crate::msi::{ADDRESS, I2c, PORT, Register};
use rgb_core::DeviceError;
use rgb_devices::registry::PciMatch;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::*;

type Gpu = *mut c_void;
type Status = i32;

const INITIALIZE: u32 = 0x0150_e828;
const ENUM_PHYSICAL_GPUS: u32 = 0xe5ac_921f;
const GET_PCI_IDENTIFIERS: u32 = 0x2ddf_b66e;
/// Not in NVIDIA's public header; its use for lighting is documented by OpenRGB.
const I2C_WRITE_EX: u32 = 0x283a_c65a;

/// `NV_I2C_INFO_V3` from NVIDIA's public header.
#[repr(C)]
struct I2cInfo {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    /// Shifted left by one.
    device_address: u8,
    register: *mut u8,
    register_size: u32,
    data: *mut u8,
    size: u32,
    /// Deprecated; must be 0xFFFF.
    speed: u32,
    /// 0 keeps the bus's own speed.
    speed_khz: u32,
    port: u8,
    is_port_set: u32,
}

const I2C_INFO_VERSION: u32 = size_of::<I2cInfo>() as u32 | 3 << 16;

struct Nvapi {
    enum_gpus: unsafe extern "C" fn(*mut Gpu, *mut u32) -> Status,
    identifiers: unsafe extern "C" fn(Gpu, *mut u32, *mut u32, *mut u32, *mut u32) -> Status,
    write: unsafe extern "C" fn(Gpu, *mut I2cInfo, *mut u32) -> Status,
}

/// Loads NVAPI once. It stays loaded, as NVIDIA's driver does not expect to be unloaded.
fn nvapi() -> Result<&'static Nvapi, DeviceError> {
    static LOADED: OnceLock<Option<Nvapi>> = OnceLock::new();
    LOADED
        .get_or_init(load)
        .as_ref()
        .ok_or_else(|| DeviceError::Io("the NVIDIA driver is not available".into()))
}

fn load() -> Option<Nvapi> {
    let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
    // SAFETY: loads the driver's library from the system folder only. The types are those of
    // NVIDIA's header for the numbers asked for, and each pointer is checked before use.
    unsafe {
        let library = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if library.is_null() {
            return None;
        }
        let query = GetProcAddress(library, c"nvapi_QueryInterface".as_ptr().cast())?;
        let query: unsafe extern "C" fn(u32) -> *const c_void = std::mem::transmute(query);
        let find = |id| Some(query(id)).filter(|p| !p.is_null());
        let initialize: unsafe extern "C" fn() -> Status = std::mem::transmute(find(INITIALIZE)?);
        if initialize() != 0 {
            return None;
        }
        Some(Nvapi {
            enum_gpus: std::mem::transmute::<
                *const c_void,
                unsafe extern "C" fn(*mut Gpu, *mut u32) -> Status,
            >(find(ENUM_PHYSICAL_GPUS)?),
            identifiers: std::mem::transmute::<
                *const c_void,
                unsafe extern "C" fn(Gpu, *mut u32, *mut u32, *mut u32, *mut u32) -> Status,
            >(find(GET_PCI_IDENTIFIERS)?),
            write: std::mem::transmute::<
                *const c_void,
                unsafe extern "C" fn(Gpu, *mut I2cInfo, *mut u32) -> Status,
            >(find(I2C_WRITE_EX)?),
        })
    }
}

/// The lighting controller of one graphics card.
pub struct LightingBus {
    api: &'static Nvapi,
    gpu: Gpu,
}

// SAFETY: NVAPI handles are plain identifiers and its functions may be called from any thread.
unsafe impl Send for LightingBus {}

impl LightingBus {
    /// Finds the card by all four of its PCI identifiers, as NVIDIA's driver reports them.
    pub fn open(wanted: PciMatch) -> Result<Self, DeviceError> {
        let api = nvapi()?;
        let mut gpus: [Gpu; 64] = [null_mut(); 64];
        let mut count = 0;
        // SAFETY: NVAPI writes at most 64 handles and the count.
        if unsafe { (api.enum_gpus)(gpus.as_mut_ptr(), &mut count) } != 0 {
            return Err(DeviceError::Gone);
        }
        let mut matching = gpus[..(count as usize).min(64)].iter().filter(|gpu| {
            let (mut device, mut subsystem, mut revision, mut external) = (0, 0, 0, 0);
            // SAFETY: the handle came from NVAPI and the pointers are valid.
            let status = unsafe {
                (api.identifiers)(**gpu, &mut device, &mut subsystem, &mut revision, &mut external)
            };
            status == 0 && identifiers(device, subsystem) == wanted
        });
        match (matching.next(), matching.next()) {
            (Some(gpu), None) => Ok(LightingBus { api, gpu: *gpu }),
            (None, _) => Err(DeviceError::Gone),
            // Which handle is which card cannot be told, so neither is written to.
            _ => Err(DeviceError::Unexpected("there are two identical cards".into())),
        }
    }
}

/// NVAPI packs the device over the vendor.
fn identifiers(device: u32, subsystem: u32) -> PciMatch {
    PciMatch {
        vendor: device as u16,
        device: (device >> 16) as u16,
        subvendor: subsystem as u16,
        subdevice: (subsystem >> 16) as u16,
    }
}

impl I2c for LightingBus {
    fn write(&mut self, register: Register, data: &[u8]) -> Result<(), DeviceError> {
        let mut register = register as u8;
        let mut info = I2cInfo {
            version: I2C_INFO_VERSION,
            display_mask: 0,
            is_ddc_port: 0,
            device_address: ADDRESS << 1,
            register: &mut register,
            register_size: 1,
            data: data.as_ptr().cast_mut(),
            size: data.len() as u32,
            speed: 0xffff,
            speed_khz: 0,
            port: PORT,
            is_port_set: 1,
        };
        let mut unused = 0;
        // SAFETY: the structure has the layout its version names, and what it points to lives
        // until the call returns. A write only reads the data.
        match unsafe { (self.api.write)(self.gpu, &mut info, &mut unused) } {
            0 => Ok(()),
            status => Err(DeviceError::Io(format!("the graphics driver refused (code {status})"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_has_the_layout_of_the_header() {
        assert_eq!(size_of::<I2cInfo>(), 64);
        assert_eq!(std::mem::offset_of!(I2cInfo, register), 16);
        assert_eq!(std::mem::offset_of!(I2cInfo, data), 32);
        assert_eq!(std::mem::offset_of!(I2cInfo, port), 52);
        assert_eq!(I2C_INFO_VERSION, 0x0003_0040);
    }

    #[test]
    fn identifiers_are_unpacked() {
        let id = identifiers(0x2b85_10de, 0x5303_1462);
        assert_eq!((id.vendor, id.device), (0x10de, 0x2b85));
        assert_eq!((id.subvendor, id.subdevice), (0x1462, 0x5303));
    }
}

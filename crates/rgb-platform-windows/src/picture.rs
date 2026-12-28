//! Reading pictures with the decoders that come with Windows.

use crate::com::{Apartment, Com, check};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_sys::core::{GUID, HRESULT};

/// Kinds of files to offer. Some need a codec that Windows may lack, which reading then reports.
pub const EXTENSIONS: [&str; 11] =
    ["png", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "tif", "tiff", "heic", "avif"];

/// Pictures are made at most this wide and high, which is plenty for telling their colors.
const LONGEST: u32 = 160;

type Object = *mut c_void;

// `windows-sys` leaves out the Windows Imaging Component; these are from wincodec.h.
const FACTORY_CLASS: GUID = GUID::from_u128(0xcacaf262_9370_4615_a13b_9f5539da4c0a);
const FACTORY: GUID = GUID::from_u128(0xec5ec8a9_c395_4314_9c77_54d7a935ff70);
const RGBA_32: GUID = GUID::from_u128(0xf5c7ad2d_6a8d_43dd_a7a8_a29935261ae9);
const DECODE_ON_DEMAND: i32 = 0;
const INTERPOLATE_FANT: i32 = 3;
const NO_DITHER: i32 = 0;
const CUSTOM_PALETTE: i32 = 0;
const UNKNOWN_FORMAT: HRESULT = 0x88982F07_u32 as i32;
const NO_CODEC: HRESULT = 0x88982F50_u32 as i32;

pub fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|e| EXTENSIONS.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

/// The pixels of a picture made small, as red, green, blue and alpha. May take a moment.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let path = path.to_path_buf();
    // COM is set up per thread, and this one may already use it in another way.
    let reader = std::thread::Builder::new().name("picture".into()).spawn(move || {
        let _apartment = Apartment::enter()?;
        decode(&path)
    });
    let result = reader.map_err(|e| e.to_string())?.join();
    result.map_err(|_| "reading it failed".to_string())?.map_err(|e| match e {
        UNKNOWN_FORMAT | NO_CODEC => "Windows cannot open this kind of picture".into(),
        // One of Windows' usual errors, such as a missing file, in COM's wrapping.
        _ if e as u32 >> 16 == 0x8007 => std::io::Error::from_raw_os_error(e & 0xffff).to_string(),
        _ => std::io::Error::from_raw_os_error(e).to_string(),
    })
}

fn decode(path: &Path) -> Result<Vec<u8>, HRESULT> {
    use std::os::windows::ffi::OsStrExt;
    type Open = unsafe extern "system" fn(
        Object,
        *const u16,
        *const GUID,
        u32,
        i32,
        *mut Object,
    ) -> HRESULT;
    type Frame = unsafe extern "system" fn(Object, u32, *mut Object) -> HRESULT;
    type Size = unsafe extern "system" fn(Object, *mut u32, *mut u32) -> HRESULT;
    type Create = unsafe extern "system" fn(Object, *mut Object) -> HRESULT;
    type Scale = unsafe extern "system" fn(Object, Object, u32, u32, i32) -> HRESULT;
    type Convert =
        unsafe extern "system" fn(Object, Object, *const GUID, i32, Object, f64, i32) -> HRESULT;
    type Copy = unsafe extern "system" fn(Object, *const c_void, u32, u32, *mut u8) -> HRESULT;

    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the types are those of the methods at these places in wincodec.h. Every object is
    // held for as long as it is used, `name` ends in a zero, and the buffer has the size given.
    unsafe {
        let mut object = null_mut();
        let made = CoCreateInstance(
            &FACTORY_CLASS,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &FACTORY,
            &mut object,
        );
        let factory = Com::take(made, object)?;

        let (open, mut object) = (factory.method::<Open>(3), null_mut());
        let opened = open(
            factory.0,
            name.as_ptr(),
            std::ptr::null(),
            GENERIC_READ,
            DECODE_ON_DEMAND,
            &mut object,
        );
        let decoder = Com::take(opened, object)?;
        let mut object = null_mut();
        let frame = Com::take(decoder.method::<Frame>(13)(decoder.0, 0, &mut object), object)?;

        let (mut width, mut height) = (0, 0);
        check(frame.method::<Size>(3)(frame.0, &mut width, &mut height))?;
        let shrink = f64::from(LONGEST) / f64::from(width.max(height).max(LONGEST));
        let [width, height] =
            [width, height].map(|v| ((f64::from(v) * shrink).round() as u32).max(1));

        let mut object = null_mut();
        let scaler = Com::take(factory.method::<Create>(11)(factory.0, &mut object), object)?;
        let scale = scaler.method::<Scale>(8);
        check(scale(scaler.0, frame.0, width, height, INTERPOLATE_FANT))?;

        let mut object = null_mut();
        let converter = Com::take(factory.method::<Create>(10)(factory.0, &mut object), object)?;
        let convert = converter.method::<Convert>(8);
        check(convert(
            converter.0,
            scaler.0,
            &RGBA_32,
            NO_DITHER,
            null_mut(),
            0.0,
            CUSTOM_PALETTE,
        ))?;

        let mut pixels = vec![0; (width * height * 4) as usize];
        let copy = converter.method::<Copy>(7);
        let size = pixels.len() as u32;
        check(copy(converter.0, std::ptr::null(), width * 4, size, pixels.as_mut_ptr()))?;
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bitmap of one color per half, larger than what is read.
    fn bitmap(width: u32, height: u32, left: [u8; 3], right: [u8; 3]) -> Vec<u8> {
        let size = 54 + width * height * 4;
        let mut file = b"BM".to_vec();
        for v in [size, 0, 54, 40, width, height, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            file.extend(v.to_le_bytes());
        }
        for i in 0..width * height {
            let [r, g, b] = if i % width < width / 2 { left } else { right };
            file.extend([b, g, r, 0]);
        }
        file
    }

    #[test]
    fn pictures_are_read_small() {
        let file = std::env::temp_dir().join(format!("conjure-picture-{}.bmp", std::process::id()));
        std::fs::write(&file, bitmap(640, 320, [250, 20, 0], [0, 40, 200])).unwrap();
        let pixels = read(&file).unwrap();
        assert_eq!(pixels.len(), 160 * 80 * 4);
        assert_eq!(
            (&pixels[..4], &pixels[159 * 4..160 * 4]),
            (&[250, 20, 0, 255][..], &[0, 40, 200, 255][..])
        );

        std::fs::write(&file, "not a picture").unwrap();
        assert_eq!(read(&file).unwrap_err(), "Windows cannot open this kind of picture");
        std::fs::remove_file(&file).unwrap();
        assert!(read(&file).unwrap_err().ends_with("(os error 2)"), "it is gone");
    }
}

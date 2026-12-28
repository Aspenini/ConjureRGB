//! Reading pictures with the decoders that come with Windows.

use crate::com::Apartment;
use std::path::Path;
use windows::Win32::Foundation::{E_FAIL, WINCODEC_ERR_UNKNOWNIMAGEFORMAT};
use windows::Win32::Foundation::{GENERIC_READ, WINCODEC_ERR_COMPONENTNOTFOUND};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::core::{Error, HRESULT, HSTRING};

/// Kinds of files to offer. Some need a codec that Windows may lack, which reading then reports.
pub const EXTENSIONS: [&str; 11] =
    ["png", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "tif", "tiff", "heic", "avif"];

/// Pictures are made at most this wide and high, which is plenty for telling their colors.
const LONGEST: u32 = 160;

pub fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|e| EXTENSIONS.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

/// The pixels of a picture made small, as red, green, blue and alpha. May take a moment.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let name = HSTRING::from(path);
    // COM is set up per thread, and this one may already use it in another way.
    let reader = std::thread::Builder::new().name("picture".into()).spawn(move || {
        let _apartment = Apartment::enter().map_err(|e| Error::from_hresult(HRESULT(e)))?;
        decode(|factory| {
            // SAFETY: `name` lives until this returns.
            unsafe {
                let on_demand = WICDecodeMetadataCacheOnDemand;
                factory.CreateDecoderFromFilename(&name, None, GENERIC_READ, on_demand)
            }
        })
    });
    let result = reader.map_err(|e| e.to_string())?.join();
    result.map_err(|_| "reading it failed".to_string())?.map_err(|e: Error| match e.code() {
        WINCODEC_ERR_UNKNOWNIMAGEFORMAT | WINCODEC_ERR_COMPONENTNOTFOUND => {
            "Windows cannot open this kind of picture".into()
        }
        _ => e.message(),
    })
}

/// Like [`read`], for a picture that is not a file. The thread must be using COM.
pub(crate) fn read_stream(stream: &IStream) -> Result<Vec<u8>, Error> {
    decode(|factory| {
        // SAFETY: the stream is valid for as long as it is borrowed.
        unsafe {
            factory.CreateDecoderFromStream(
                stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
        }
    })
}

fn decode(
    open: impl FnOnce(&IWICImagingFactory) -> Result<IWICBitmapDecoder, Error>,
) -> Result<Vec<u8>, Error> {
    // SAFETY: COM is in use on this thread, the sizes come from the picture itself, and the
    // buffer is as large as the scaled picture.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = open(&factory)?.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if width == 0 || height == 0 {
            return Err(E_FAIL.into());
        }
        let shrink = f64::from(LONGEST) / f64::from(width.max(height).max(LONGEST));
        let [width, height] =
            [width, height].map(|v| ((f64::from(v) * shrink).round() as u32).max(1));
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut pixels = vec![0; (width * height * 4) as usize];
        converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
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
        assert!(read(&file).unwrap_err().contains("find the file"), "it is gone");
    }
}

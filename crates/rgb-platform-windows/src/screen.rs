//! What the main screen shows, reduced to a few colors. The graphics card makes the picture small
//! before it is read, and only the colors are kept.

use crate::sensors::Shared;
use rgb_core::Live;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};

const EVERY: Duration = Duration::from_millis(33);
const RETRY: Duration = Duration::from_secs(1);
/// Tries before saying that something is wrong. The screen is out of reach for a moment whenever its
/// mode changes, and while the PC is locked.
const TRIES: u32 = 4;
/// How long to wait for the first picture.
const FIRST: Duration = Duration::from_secs(3);
/// How long to wait for the screen to change before looking whether this is still wanted.
const PATIENCE: u32 = 100;
/// The small picture is at most this wide and high.
const LONGEST: u32 = 96;
const COLUMNS: usize = 16;

pub(crate) fn follow(shared: &Shared) {
    let mut failures = 0;
    while !shared.has_ended() {
        let result = Capture::open().and_then(|mut capture| {
            let opened = Instant::now();
            let mut seen = false;
            while !shared.has_ended() {
                let start = Instant::now();
                if let Some((pixels, width)) = capture.read()? {
                    let screen = rgb_effects::across(&pixels, width, COLUMNS);
                    shared.set(Live { screen, ..Default::default() });
                    (failures, seen) = (0, true);
                } else if !seen && opened.elapsed() > FIRST {
                    return Err(E_FAIL.into());
                }
                std::thread::sleep(EVERY.saturating_sub(start.elapsed()));
            }
            Ok(())
        });
        if result.is_err() {
            failures += 1;
            if failures == TRIES {
                shared.fail("Windows does not let apps see the screen right now.".into());
            }
            shared.wait(RETRY);
        }
    }
}

struct Capture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutputDuplication,
    rotation: DXGI_MODE_ROTATION,
    /// Made for the first picture, which tells its size and format.
    shrinker: Option<Shrinker>,
}

/// A copy of the screen with ever smaller versions of itself, one of which can be read.
struct Shrinker {
    copy: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    small: ID3D11Texture2D,
    level: u32,
    width: u32,
    height: u32,
}

impl Capture {
    fn open() -> Result<Self> {
        // SAFETY: plain calls into DXGI and Direct3D with valid arguments. Everything they return
        // is counted and freed by its wrapper.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let (adapter, output, about) = main_output(&factory).ok_or(E_FAIL)?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device = device.ok_or(E_FAIL)?;
            let context = context.ok_or(E_FAIL)?;
            // Games should never wait for this.
            if let Ok(dxgi) = device.cast::<IDXGIDevice>() {
                let _ = dxgi.SetGPUThreadPriority(-7);
            }
            let output = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            Ok(Capture { device, context, output, rotation: about.Rotation, shrinker: None })
        }
    }

    /// The screen made small, upright, and its width. `None` if there is nothing new.
    fn read(&mut self) -> Result<Option<(Vec<u8>, usize)>> {
        let mut about = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut frame = None;
        // SAFETY: both arguments are valid for writing.
        match unsafe { self.output.AcquireNextFrame(PATIENCE, &mut about, &mut frame) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            result => result?,
        }
        // Only the pointer may have moved.
        let new = about.LastPresentTime != 0 || self.shrinker.is_none();
        let shrunk = frame.filter(|_| new).map(|frame| self.shrink(&frame.cast()?));
        // SAFETY: a frame was acquired above.
        unsafe { self.output.ReleaseFrame()? };
        shrunk.transpose()?;
        let Some(s) = self.shrinker.as_ref().filter(|_| new) else { return Ok(None) };
        let (width, height) = (s.width as usize, s.height as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `small` was made for reading, and Direct3D gives `height` rows of `RowPitch`
        // bytes, which are valid until it is unmapped.
        unsafe {
            self.context.Map(&s.small, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let length = pitch * (height - 1) + width * 4;
            let bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), length);
            let result = upright(bytes, pitch, width, height, self.rotation);
            self.context.Unmap(&s.small, 0);
            Ok(Some(result))
        }
    }

    /// Has the graphics card make `frame` small, ready to be read.
    fn shrink(&mut self, frame: &ID3D11Texture2D) -> Result<()> {
        if self.shrinker.is_none() {
            self.shrinker = Shrinker::new(&self.device, frame)?;
        }
        let (context, Some(s)) = (&self.context, &self.shrinker) else { return Ok(()) };
        // SAFETY: the copy has the size and format of the frame, and `small` those of `level`.
        unsafe {
            context.CopySubresourceRegion(&s.copy, 0, 0, 0, 0, frame, 0, None);
            context.GenerateMips(&s.view);
            context.CopySubresourceRegion(&s.small, 0, 0, 0, 0, &s.copy, s.level, None);
        }
        Ok(())
    }
}

impl Shrinker {
    /// `None` for what is not a picture yet: in HDR mode the first frame is an empty one of another
    /// format. Windows turns those that follow into ordinary pixels.
    fn new(device: &ID3D11Device, frame: &ID3D11Texture2D) -> Result<Option<Self>> {
        // SAFETY: the descriptions are complete, and everything returned is checked.
        unsafe {
            let mut about = D3D11_TEXTURE2D_DESC::default();
            frame.GetDesc(&mut about);
            if about.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Ok(None);
            }
            let longest = about.Width.max(about.Height);
            let level = (0..16).find(|l| longest >> l <= LONGEST).unwrap_or(0);
            let copy = D3D11_TEXTURE2D_DESC {
                MipLevels: level + 1,
                ArraySize: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..about
            };
            let (width, height) = ((about.Width >> level).max(1), (about.Height >> level).max(1));
            let small = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                ..copy
            };
            let make = |about: &D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D> {
                let mut texture = None;
                device.CreateTexture2D(about, None, Some(&mut texture))?;
                Ok(texture.ok_or(E_FAIL)?)
            };
            let (copy, small) = (make(&copy)?, make(&small)?);
            let mut view = None;
            device.CreateShaderResourceView(&copy, None, Some(&mut view))?;
            let view = view.ok_or(E_FAIL)?;
            Ok(Some(Shrinker { copy, view, small, level, width, height }))
        }
    }
}

/// The screen with the taskbar, whose top left corner is where Windows counts from.
///
/// # Safety
/// Only calls into DXGI; `factory` must be valid.
unsafe fn main_output(
    factory: &IDXGIFactory1,
) -> Option<(IDXGIAdapter1, IDXGIOutput, DXGI_OUTPUT_DESC)> {
    // SAFETY: as above. Both lists end with an error.
    unsafe {
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                let Ok(about) = output.GetDesc() else { continue };
                let corner = (about.DesktopCoordinates.left, about.DesktopCoordinates.top);
                if about.AttachedToDesktop.as_bool() && corner == (0, 0) {
                    return Some((adapter, output, about));
                }
            }
        }
        None
    }
}

/// Turns the picture of a rotated screen the way people see it, and puts its colors in the order
/// red, green, blue. Returns the new width as well.
fn upright(
    bytes: &[u8],
    pitch: usize,
    width: usize,
    height: usize,
    rotation: DXGI_MODE_ROTATION,
) -> (Vec<u8>, usize) {
    let turned = matches!(rotation, DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270);
    let (across, down) = if turned { (height, width) } else { (width, height) };
    let mut out = Vec::with_capacity(across * down * 4);
    for y in 0..down {
        for x in 0..across {
            let (from_x, from_y) = match rotation {
                DXGI_MODE_ROTATION_ROTATE90 => (y, height - 1 - x),
                DXGI_MODE_ROTATION_ROTATE180 => (width - 1 - x, height - 1 - y),
                DXGI_MODE_ROTATION_ROTATE270 => (width - 1 - y, x),
                _ => (x, y),
            };
            let at = from_y * pitch + from_x * 4;
            out.extend([bytes[at + 2], bytes[at + 1], bytes[at], 255]);
        }
    }
    (out, across)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_screens_are_turned_upright() {
        // Two rows of three, with padding, numbered in blue, green, red order.
        let mut bytes = Vec::new();
        for row in [[1, 2, 3], [4, 5, 6]] {
            row.iter().for_each(|v| bytes.extend([0, 0, *v, 0]));
            bytes.extend([99; 4]);
        }
        let turned = |rotation| {
            let (pixels, width) = upright(&bytes, 16, 3, 2, rotation);
            (pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>(), width)
        };
        assert_eq!(turned(DXGI_MODE_ROTATION_IDENTITY), (vec![1, 2, 3, 4, 5, 6], 3));
        assert_eq!(turned(DXGI_MODE_ROTATION_ROTATE90), (vec![4, 1, 5, 2, 6, 3], 2));
        assert_eq!(turned(DXGI_MODE_ROTATION_ROTATE180), (vec![6, 5, 4, 3, 2, 1], 3));
        assert_eq!(turned(DXGI_MODE_ROTATION_ROTATE270), (vec![3, 6, 2, 5, 1, 4], 2));
    }
}

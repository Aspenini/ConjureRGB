//! Follows the sound the PC plays, through WASAPI's loopback mode. No microphone is opened, and
//! the samples go straight into an [`Analyzer`]: nothing is kept, written or sent anywhere.

use crate::sensors::Shared;
use rgb_core::{Analyzer, Live};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::core::{GUID, HRESULT};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const PAUSE: Duration = Duration::from_millis(8);
/// How often to check that Windows still plays through the same device.
const CHECK: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(2);
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

const ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const CLIENT: GUID = GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
const CAPTURE: GUID = GUID::from_u128(0xc8adbd64_e71e_48a0_a4de_185c395cd317);

type Object = *mut c_void;

/// A counted reference to a COM object. Methods are called by their place in the interface, as
/// `windows-sys` has functions only.
struct Com(Object);

impl Com {
    /// The method at `index`.
    ///
    /// # Safety
    /// `F` must be the type of that method in the interface this object has.
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: a COM object starts with a pointer to its table of methods.
        unsafe { std::mem::transmute_copy(&*(*self.0.cast::<*const usize>()).add(index)) }
    }

    /// Takes what a method returned through its last argument.
    fn take(result: HRESULT, object: Object) -> Result<Com, HRESULT> {
        check(result)?;
        if object.is_null() { Err(-1) } else { Ok(Com(object)) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `Release` is third in every interface; this gives up the one reference held.
        unsafe { self.method::<unsafe extern "system" fn(Object) -> u32>(2)(self.0) };
    }
}

fn check(result: HRESULT) -> Result<(), HRESULT> {
    if result < 0 { Err(result) } else { Ok(()) }
}

/// COM on this thread, for as long as it lives.
struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, HRESULT> {
        // SAFETY: the thread has not used COM before.
        check(unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) })?;
        Ok(Apartment)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: it was entered on this thread, and all objects are gone.
        unsafe { CoUninitialize() };
    }
}

struct Listener {
    capture: Com,
    client: Com,
    id: Vec<u16>,
}

fn enumerator() -> Result<Com, HRESULT> {
    let mut object = null_mut();
    // SAFETY: the class and interface belong together, and `object` receives the reference.
    let result = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, null_mut(), CLSCTX_ALL, &ENUMERATOR, &mut object)
    };
    Com::take(result, object)
}

/// The device Windows plays sound through, and its name for comparing.
fn output(enumerator: &Com) -> Result<(Com, Vec<u16>), HRESULT> {
    type GetDefault = unsafe extern "system" fn(Object, EDataFlow, ERole, *mut Object) -> HRESULT;
    type GetId = unsafe extern "system" fn(Object, *mut *mut u16) -> HRESULT;
    // SAFETY: these are methods 4 of IMMDeviceEnumerator and 5 of IMMDevice. The name ends in a
    // zero and is ours to free.
    unsafe {
        let mut object = null_mut();
        let find = enumerator.method::<GetDefault>(4);
        let device = Com::take(find(enumerator.0, eRender, eConsole, &mut object), object)?;
        let mut name = null_mut();
        check(device.method::<GetId>(5)(device.0, &mut name))?;
        let length = (0..).take_while(|i| *name.add(*i) != 0).count();
        let id = std::slice::from_raw_parts(name, length).to_vec();
        CoTaskMemFree(name.cast());
        Ok((device, id))
    }
}

impl Listener {
    fn open(enumerator: &Com) -> Result<Self, HRESULT> {
        type Activate = unsafe extern "system" fn(
            Object,
            *const GUID,
            CLSCTX,
            *const c_void,
            *mut Object,
        ) -> HRESULT;
        type Initialize = unsafe extern "system" fn(
            Object,
            AUDCLNT_SHAREMODE,
            u32,
            i64,
            i64,
            *const WAVEFORMATEX,
            *const GUID,
        ) -> HRESULT;
        type GetService = unsafe extern "system" fn(Object, *const GUID, *mut Object) -> HRESULT;
        type Start = unsafe extern "system" fn(Object) -> HRESULT;

        let (device, id) = output(enumerator)?;
        let frame = CHANNELS * size_of::<f32>() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: CHANNELS,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * u32::from(frame),
            nBlockAlign: frame,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // Loopback hears what the device plays; the others have Windows convert to our format.
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // A fifth of a second, in units of 100 ns.
        let buffer = 2_000_000;
        // SAFETY: these are methods 3 of IMMDevice, and 3, 14 and 10 of IAudioClient, called in
        // the order its documentation requires. Pointers are to values that outlive the calls.
        unsafe {
            let mut object = null_mut();
            let activate = device.method::<Activate>(3);
            let result = activate(device.0, &CLIENT, CLSCTX_ALL, null(), &mut object);
            let client = Com::take(result, object)?;
            let initialize = client.method::<Initialize>(3);
            let shared = AUDCLNT_SHAREMODE_SHARED;
            check(initialize(client.0, shared, flags, buffer, 0, &format, null()))?;
            let mut object = null_mut();
            let service = client.method::<GetService>(14);
            let capture = Com::take(service(client.0, &CAPTURE, &mut object), object)?;
            check(client.method::<Start>(10)(client.0))?;
            Ok(Listener { capture, client, id })
        }
    }

    /// Takes in everything that has been played since the last call. Returns the number of
    /// samples, which is 0 while nothing plays.
    fn listen(&self, analyzer: &mut Analyzer) -> Result<u32, HRESULT> {
        type GetBuffer = unsafe extern "system" fn(
            Object,
            *mut *mut u8,
            *mut u32,
            *mut u32,
            *mut u64,
            *mut u64,
        ) -> HRESULT;
        type ReleaseBuffer = unsafe extern "system" fn(Object, u32) -> HRESULT;
        type NextSize = unsafe extern "system" fn(Object, *mut u32) -> HRESULT;
        let mut heard = 0;
        loop {
            // SAFETY: these are methods 5, 3 and 4 of IAudioCaptureClient. `data` holds `frames`
            // frames of the format asked for until the buffer is released.
            unsafe {
                let mut size = 0;
                check(self.capture.method::<NextSize>(5)(self.capture.0, &mut size))?;
                if size == 0 {
                    return Ok(heard);
                }
                let (mut data, mut frames, mut flags) = (null_mut(), 0, 0);
                let get = self.capture.method::<GetBuffer>(3);
                let result =
                    get(self.capture.0, &mut data, &mut frames, &mut flags, null_mut(), null_mut());
                check(result)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT as u32 != 0 || data.is_null();
                for frame in 0..frames as usize {
                    let at = |channel| data.cast::<f32>().add(frame * 2 + channel).read_unaligned();
                    analyzer.push(if silent { 0.0 } else { (at(0) + at(1)) / 2.0 });
                }
                heard += frames;
                check(self.capture.method::<ReleaseBuffer>(4)(self.capture.0, frames))?;
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: `Stop` is method 11 of IAudioClient.
        unsafe {
            self.client.method::<unsafe extern "system" fn(Object) -> HRESULT>(11)(self.client.0)
        };
    }
}

pub(crate) fn follow(shared: &Shared) {
    let result = Apartment::enter().and_then(|_apartment| {
        let enumerator = enumerator()?;
        while !shared.has_ended() {
            // It ends when headphones are unplugged, for example. Then there is a new device.
            if follow_device(shared, &enumerator).is_err() {
                shared.fail("Windows has no sound output to follow.".into());
                shared.wait(RETRY);
            }
        }
        Ok(())
    });
    if let Err(code) = result {
        shared.fail(format!("Windows did not let the sound be followed ({code:#010x})."));
    }
}

fn follow_device(shared: &Shared, enumerator: &Com) -> Result<(), HRESULT> {
    let listener = Listener::open(enumerator)?;
    let mut analyzer = Analyzer::new(RATE);
    let (mut last, mut checked) = (Instant::now(), Instant::now());
    while !shared.has_ended() {
        let heard = listener.listen(&mut analyzer)?;
        if heard > 0 {
            last = Instant::now();
        } else if last.elapsed() > Duration::from_millis(60) {
            // Windows delivers nothing while nothing plays, so the silence is filled in.
            let missed = last.elapsed().min(Duration::from_millis(500)).as_secs_f32();
            (0..(missed * RATE as f32) as u32).for_each(|_| analyzer.push(0.0));
            last = Instant::now();
        }
        let mut live = Live::default();
        analyzer.read(&mut live);
        shared.set(live);
        if checked.elapsed() > CHECK {
            checked = Instant::now();
            if output(enumerator)?.1 != listener.id {
                return Ok(());
            }
        }
        std::thread::sleep(PAUSE);
    }
    Ok(())
}

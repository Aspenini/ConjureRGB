//! Follows the sound the PC plays, or that of one app, through WASAPI's loopback mode. No
//! microphone is opened, and the samples go straight into an [`Analyzer`]: nothing is kept,
//! written or sent anywhere.

use crate::apps;
use crate::com::{Apartment, Com, check};
use crate::sensors::Shared;
use rgb_core::{Analyzer, Listen, Live};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Com::StructuredStorage::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::Variant::VT_BLOB;
use windows_sys::core::{GUID, HRESULT};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const PAUSE: Duration = Duration::from_millis(8);
/// How often to check that Windows still plays through the same device, or the app still runs.
const CHECK: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(2);
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

const ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const CLIENT: GUID = GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
const CAPTURE: GUID = GUID::from_u128(0xc8adbd64_e71e_48a0_a4de_185c395cd317);

const UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const AGILE: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);
const HANDLER: GUID = GUID::from_u128(0x41d949ab_9862_444a_80f6_c261334da5eb);

type Object = *mut c_void;

struct Listener {
    capture: Com,
    client: Com,
}

/// Whose sound is followed.
#[derive(PartialEq)]
enum Target {
    /// Everything that goes to the output with this name.
    Output(Vec<u16>),
    /// A process and those it started.
    Process(u32),
}

pub(crate) fn enumerator() -> Result<Com, HRESULT> {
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

/// Asks a device for one of the things it can do.
pub(crate) fn activate(device: &Com, what: &GUID, context: CLSCTX) -> Result<Com, HRESULT> {
    type Activate = unsafe extern "system" fn(
        Object,
        *const GUID,
        CLSCTX,
        *const c_void,
        *mut Object,
    ) -> HRESULT;
    let mut object = null_mut();
    // SAFETY: this is method 3 of IMMDevice.
    let result =
        unsafe { device.method::<Activate>(3)(device.0, what, context, null(), &mut object) };
    Com::take(result, object)
}

/// Waits for Windows to open the sound of one process. Windows takes a COM object to call back,
/// which starts with a pointer to its methods like any other.
#[repr(C)]
struct Handler {
    methods: *const Methods,
    references: AtomicU32,
    done: Sender<()>,
    /// Kept here since Windows may read it until it calls back.
    parameters: AUDIOCLIENT_ACTIVATION_PARAMS,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut Handler, *const GUID, *mut Object) -> HRESULT,
    add: unsafe extern "system" fn(*mut Handler) -> u32,
    release: unsafe extern "system" fn(*mut Handler) -> u32,
    completed: unsafe extern "system" fn(*mut Handler, Object) -> HRESULT,
}

// SAFETY, for all four: Windows passes the pointer it was given, which is valid until the last
// reference is released, and may call from any thread, which the fields used here allow.
unsafe extern "system" fn query(this: *mut Handler, id: *const GUID, out: *mut Object) -> HRESULT {
    const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as HRESULT;
    unsafe {
        let same = |g: &GUID| {
            let id = &*id;
            (g.data1, g.data2, g.data3, g.data4) == (id.data1, id.data2, id.data3, id.data4)
        };
        if [UNKNOWN, AGILE, HANDLER].iter().any(same) {
            add(this);
            *out = this.cast();
            0
        } else {
            *out = null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn add(this: *mut Handler) -> u32 {
    unsafe { (*this).references.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut Handler) -> u32 {
    unsafe {
        let left = (*this).references.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}

unsafe extern "system" fn completed(this: *mut Handler, _operation: Object) -> HRESULT {
    let _ = unsafe { (*this).done.send(()) };
    0
}

static METHODS: Methods = Methods { query, add, release, completed };

/// Opens the sound of a process and those it started, wherever it plays.
fn open_process(id: u32) -> Result<Com, HRESULT> {
    const TIMEOUT: HRESULT = 0x8007_05b4_u32 as HRESULT;
    type GetResult = unsafe extern "system" fn(Object, *mut HRESULT, *mut Object) -> HRESULT;
    let (done, wait) = channel();
    let handler = Box::into_raw(Box::new(Handler {
        methods: &METHODS,
        references: AtomicU32::new(1),
        done,
        parameters: AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: id,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        },
    }));
    // SAFETY: the handler is a COM object as Windows expects, and `Com` gives up our reference to
    // it. The parameters live in it, and are described as the documentation asks. The result is
    // read with method 3 of IActivateAudioInterfaceAsyncOperation once Windows has called back.
    unsafe {
        let handler_reference = Com(handler.cast());
        let mut described = PROPVARIANT::default();
        let inner = &mut described.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB {
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: (&raw mut (*handler).parameters).cast(),
        };
        let mut object = null_mut();
        let path = VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK;
        let result = ActivateAudioInterfaceAsync(
            path,
            &CLIENT,
            &described,
            handler_reference.0,
            &mut object,
        );
        let operation = Com::take(result, object)?;
        wait.recv_timeout(Duration::from_secs(5)).map_err(|_| TIMEOUT)?;
        let (mut result, mut object) = (0, null_mut());
        check(operation.method::<GetResult>(3)(operation.0, &mut result, &mut object))?;
        Com::take(result, object)
    }
}

impl Listener {
    fn open(enumerator: &Com, target: &Target) -> Result<Self, HRESULT> {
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

        let client = match target {
            Target::Output(_) => activate(&output(enumerator)?.0, &CLIENT, CLSCTX_ALL)?,
            Target::Process(id) => open_process(*id)?,
        };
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
        // Loopback hears what is played; the others have Windows convert to our format.
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // A fifth of a second, in units of 100 ns.
        let buffer = 2_000_000;
        // SAFETY: these are methods 3, 14 and 10 of IAudioClient, called in the order its
        // documentation requires. Pointers are to values that outlive the calls.
        unsafe {
            let initialize = client.method::<Initialize>(3);
            let shared = AUDCLNT_SHAREMODE_SHARED;
            check(initialize(client.0, shared, flags, buffer, 0, &format, null()))?;
            let mut object = null_mut();
            let service = client.method::<GetService>(14);
            let capture = Com::take(service(client.0, &CAPTURE, &mut object), object)?;
            check(client.method::<Start>(10)(client.0))?;
            Ok(Listener { capture, client })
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

pub(crate) fn follow(shared: &Shared, listen: &Listen) {
    let result = Apartment::enter().and_then(|_apartment| {
        let enumerator = enumerator()?;
        while !shared.has_ended() {
            // It ends when headphones are unplugged or the app is closed, for example. Then there
            // is something new to follow, or nothing.
            match target(&enumerator, listen, None) {
                Ok(target) => {
                    if let Err(code) = follow_target(shared, &enumerator, listen, &target) {
                        shared.fail(format!("Windows ended following the sound ({code:#010x})."));
                        shared.wait(RETRY);
                    }
                }
                Err(problem) => {
                    shared.fail(problem);
                    shared.wait(RETRY);
                }
            }
        }
        Ok(())
    });
    if let Err(code) = result {
        shared.fail(format!("Windows did not let the sound be followed ({code:#010x})."));
    }
}

/// What to follow now, or why there is nothing. If an app is not running, its sound is not
/// replaced by everything else.
fn target(enumerator: &Com, listen: &Listen, now: Option<&Target>) -> Result<Target, String> {
    match listen {
        Listen::Everything => match output(enumerator) {
            Ok((_, name)) => Ok(Target::Output(name)),
            Err(_) => Err("Windows has no sound output to follow.".into()),
        },
        Listen::App(app) => {
            let now = now.and_then(|t| if let Target::Process(id) = t { Some(*id) } else { None });
            let id = apps::process(enumerator, &app.file, now);
            id.map(Target::Process).ok_or_else(|| format!("Waiting for {} to open.", app.name))
        }
    }
}

fn follow_target(
    shared: &Shared,
    enumerator: &Com,
    listen: &Listen,
    current: &Target,
) -> Result<(), HRESULT> {
    let listener = Listener::open(enumerator, current)?;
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
            if target(enumerator, listen, Some(current)).as_ref() != Ok(current) {
                return Ok(());
            }
        }
        std::thread::sleep(PAUSE);
    }
    Ok(())
}

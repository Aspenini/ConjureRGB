//! The engine's invisible window: the tray icon, and the messages Windows sends when the PC
//! sleeps, wakes, shuts down or gains a device.

use crate::wide;
use std::cell::RefCell;
use std::io;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the engine does about each event. All of these run on the window's thread.
pub trait Events {
    /// The tray icon was clicked.
    fn open(&self);
    fn set_paused(&self, paused: bool);
    fn is_paused(&self) -> bool;
    /// The names of all profiles, and that of the one in use.
    fn profiles(&self) -> (Vec<String>, String);
    fn use_profile(&self, name: &str);
    /// The PC is about to sleep. Windows waits about two seconds.
    fn suspend(&self);
    fn resume(&self);
    /// The user is signing out or the PC is shutting down. The process may end on return.
    fn end_session(&self);
    fn devices_changed(&self);
}

/// `NIN_KEYSELECT`, which windows-sys does not name: the icon was picked with the keyboard.
const KEY_SELECT: u32 = NIN_SELECT | 1;
const TRAY: u32 = WM_APP + 1;
const QUIT: u32 = WM_APP + 2;
const NOTE: u32 = WM_APP + 3;
const DEVICE_TIMER: usize = 1;
/// One plug event arrives as a burst of messages; act once it has settled.
const DEVICE_SETTLE_MS: u32 = 750;
const DBT_DEVNODES_CHANGED: usize = 0x0007;
const MENU_OPEN: usize = 1;
const MENU_PAUSE: usize = 2;
const MENU_QUIT: usize = 3;
/// The first profile; the others follow.
const MENU_PROFILES: usize = 100;
/// Resource id of the program's icon.
const ICON: usize = 1;

struct Context {
    events: Box<dyn Events>,
    /// Sent to every window when Explorer restarts and forgets its tray icons.
    taskbar_created: u32,
}

thread_local! {
    static CONTEXT: RefCell<Option<std::rc::Rc<Context>>> = const { RefCell::new(None) };
}

/// The window, once there is one, and what is still to be said from its icon.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static NOTES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Shows a notification from the tray icon, as soon as there is one. Can be called from any
/// thread, also before [`run`].
pub fn notify(title: &str, text: &str) {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).push((title.into(), text.into()));
    let window = WINDOW.load(Ordering::SeqCst);
    if window != 0 {
        unsafe { PostMessageW(window as HWND, NOTE, 0, 0) };
    }
}

unsafe fn show_notes(window: HWND) {
    let mut notes = NOTES.lock().unwrap_or_else(|e| e.into_inner());
    // Without an icon, such as before the taskbar is there, they wait for it.
    notes.retain(|(title, text)| unsafe {
        let mut data = icon_data(window);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        fill(&mut data.szInfoTitle, title);
        fill(&mut data.szInfo, text);
        Shell_NotifyIconW(NIM_MODIFY, &data) == 0
    });
}

/// Copies as much of `from` as fits, always ending with a zero.
fn fill(to: &mut [u16], from: &str) {
    let room = to.len() - 1;
    to.iter_mut().zip(from.encode_utf16().take(room)).for_each(|(to, from)| *to = from);
}

/// Ends [`run`] from any thread.
#[derive(Clone, Copy)]
pub struct Quitter(isize);

impl Quitter {
    pub fn quit(self) {
        unsafe { PostMessageW(self.0 as HWND, QUIT, 0, 0) };
    }
}

/// Shows the tray icon and handles events until [`Quitter::quit`] is called or the user picks
/// Quit. `ready` receives the way to stop it.
pub fn run(events: Box<dyn Events>, ready: impl FnOnce(Quitter)) -> io::Result<()> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = wide("ConjureRGB.Engine");
        let definition = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&definition) == 0 {
            return Err(io::Error::last_os_error());
        }
        CONTEXT.set(Some(std::rc::Rc::new(Context {
            events,
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        })));
        // A real top-level window, never shown: message-only windows get no broadcasts.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        // Needed on PCs with Modern Standby, which send no suspend broadcast otherwise.
        let power = RegisterSuspendResumeNotification(window, DEVICE_NOTIFY_WINDOW_HANDLE);
        add_icon(window);
        WINDOW.store(window as isize, Ordering::SeqCst);
        show_notes(window);
        ready(Quitter(window as isize));
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if power != 0 {
            UnregisterSuspendResumeNotification(power);
        }
        CONTEXT.set(None);
        Ok(())
    }
}

unsafe fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data
}

unsafe fn add_icon(window: HWND) {
    unsafe {
        let mut data = icon_data(window);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = TRAY;
        let instance = GetModuleHandleW(null());
        data.hIcon = LoadImageW(
            instance,
            ICON as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        fill(&mut data.szTip, "ConjureRGB");
        if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }
}

unsafe fn show_menu(window: HWND, context: &Context, x: i32, y: i32) {
    unsafe {
        let menu = CreatePopupMenu();
        let paused = context.events.is_paused();
        let add = |id: usize, text: &str| AppendMenuW(menu, MF_STRING, id, wide(text).as_ptr());
        add(MENU_OPEN, "Open ConjureRGB");
        add(MENU_PAUSE, if paused { "Resume lighting" } else { "Pause lighting" });
        let (profiles, current) = context.events.profiles();
        if profiles.len() > 1 {
            // Destroyed with the menu it is part of.
            let choices = CreatePopupMenu();
            for (i, name) in profiles.iter().enumerate() {
                // A single ampersand would underline the letter after it.
                let text = wide(&name.replace('&', "&&"));
                AppendMenuW(choices, MF_STRING, MENU_PROFILES + i, text.as_ptr());
            }
            if let Some(at) = profiles.iter().position(|p| *p == current) {
                let (first, last) = (MENU_PROFILES as u32, MENU_PROFILES + profiles.len() - 1);
                let at = first + at as u32;
                CheckMenuRadioItem(choices, first, last as u32, at, MF_BYCOMMAND);
            }
            AppendMenuW(menu, MF_POPUP, choices as usize, wide("Profile").as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        add(MENU_QUIT, "Quit");
        SetMenuDefaultItem(menu, MENU_OPEN as u32, 0);
        // Without this the menu does not close when the user clicks elsewhere.
        SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let picked = TrackPopupMenu(menu, flags, x, y, 0, window, null());
        DestroyMenu(menu);
        match picked as usize {
            MENU_OPEN => context.events.open(),
            MENU_PAUSE => context.events.set_paused(!paused),
            MENU_QUIT => {
                DestroyWindow(window);
            }
            picked => {
                let name = picked.checked_sub(MENU_PROFILES).and_then(|i| profiles.get(i));
                name.into_iter().for_each(|n| context.events.use_profile(n));
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(context) = CONTEXT.with_borrow(Clone::clone) else {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    unsafe {
        match message {
            TRAY => {
                // Version 4 packs the event in the low word and the position in wparam.
                let (x, y) = (wparam as i16 as i32, (wparam >> 16) as i16 as i32);
                match lparam as u32 & 0xffff {
                    NIN_SELECT | KEY_SELECT | NIN_BALLOONUSERCLICK => context.events.open(),
                    WM_CONTEXTMENU => show_menu(window, &context, x, y),
                    _ => {}
                }
                0
            }
            NOTE => {
                show_notes(window);
                0
            }
            QUIT => {
                DestroyWindow(window);
                0
            }
            WM_POWERBROADCAST => {
                match wparam as u32 {
                    PBT_APMSUSPEND => context.events.suspend(),
                    PBT_APMRESUMEAUTOMATIC => context.events.resume(),
                    _ => {}
                }
                1
            }
            WM_DEVICECHANGE => {
                if wparam == DBT_DEVNODES_CHANGED {
                    SetTimer(window, DEVICE_TIMER, DEVICE_SETTLE_MS, None);
                }
                1
            }
            WM_TIMER if wparam == DEVICE_TIMER => {
                KillTimer(window, DEVICE_TIMER);
                context.events.devices_changed();
                0
            }
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION => {
                if wparam != 0 {
                    context.events.end_session();
                }
                0
            }
            WM_DESTROY => {
                WINDOW.store(0, Ordering::SeqCst);
                Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
                PostQuitMessage(0);
                0
            }
            _ if message == context.taskbar_created => {
                add_icon(window);
                show_notes(window);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

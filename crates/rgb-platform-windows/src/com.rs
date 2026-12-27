//! The little of COM that following sound needs.

use std::ffi::c_void;
use std::ptr::null;
use windows_sys::Win32::System::Com::*;
use windows_sys::core::{GUID, HRESULT};

type Object = *mut c_void;

/// A counted reference to a COM object. Methods are called by their place in the interface, as
/// `windows-sys` has functions only.
pub(crate) struct Com(pub Object);

impl Com {
    /// The method at `index`.
    ///
    /// # Safety
    /// `F` must be the type of that method in the interface this object has.
    pub unsafe fn method<F: Copy>(&self, index: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: a COM object starts with a pointer to its table of methods.
        unsafe { std::mem::transmute_copy(&*(*self.0.cast::<*const usize>()).add(index)) }
    }

    /// Takes what a method returned through its last argument.
    pub fn take(result: HRESULT, object: Object) -> Result<Com, HRESULT> {
        check(result)?;
        if object.is_null() { Err(-1) } else { Ok(Com(object)) }
    }

    /// The same object through another of its interfaces.
    pub fn cast(&self, interface: &GUID) -> Result<Com, HRESULT> {
        type Query = unsafe extern "system" fn(Object, *const GUID, *mut Object) -> HRESULT;
        let mut object = std::ptr::null_mut();
        // SAFETY: `QueryInterface` is first in every interface.
        let result = unsafe { self.method::<Query>(0)(self.0, interface, &mut object) };
        Com::take(result, object)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `Release` is third in every interface; this gives up the one reference held.
        unsafe { self.method::<unsafe extern "system" fn(Object) -> u32>(2)(self.0) };
    }
}

pub(crate) fn check(result: HRESULT) -> Result<(), HRESULT> {
    if result < 0 { Err(result) } else { Ok(()) }
}

/// COM on this thread, for as long as it lives.
pub(crate) struct Apartment;

impl Apartment {
    pub fn enter() -> Result<Self, HRESULT> {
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

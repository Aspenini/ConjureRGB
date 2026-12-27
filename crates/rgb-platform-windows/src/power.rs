//! Reads how much power the processor uses from Windows' own "Energy Meter" performance counters.
//! They need no driver and no administrator rights, and can only be read.

use crate::sensors::Shared;
use crate::wide;
use rgb_core::Live;
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::System::Performance::*;

const EVERY: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(5);

struct Meter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Meter {
    fn open() -> Option<Self> {
        // The parts of a processor have counters of their own, so all are asked for and the ones
        // of whole processors picked out.
        let path = wide(r"\Energy Meter(*)\Power");
        let mut meter = Meter { query: null_mut(), counter: null_mut() };
        // SAFETY: the path ends in a zero, and the handles go to fields of the right type.
        let ok = unsafe {
            PdhOpenQueryW(null(), 0, &mut meter.query) == 0
                && PdhAddEnglishCounterW(meter.query, path.as_ptr(), 0, &mut meter.counter) == 0
                // Power is the energy used between two readings; this is the first.
                && PdhCollectQueryData(meter.query) == 0
        };
        ok.then_some(meter)
    }

    /// Watts used by all processors since the last call.
    fn read(&self) -> Option<f32> {
        type Item = PDH_FMT_COUNTERVALUE_ITEM_W;
        let (mut size, mut count) = (0, 0);
        // SAFETY: the first call only asks for the size in bytes. The buffer is at least that
        // large and aligned for the items, whose names are zero-terminated and lie inside it.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let get = |size: &mut u32, count: &mut u32, items| {
                PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, size, count, items)
            };
            if get(&mut size, &mut count, null_mut()) != PDH_MORE_DATA {
                return None;
            }
            let mut buffer = vec![Item::default(); (size as usize).div_ceil(size_of::<Item>())];
            if get(&mut size, &mut count, buffer.as_mut_ptr()) != 0 {
                return None;
            }
            let watts = buffer.iter().take(count as usize).filter_map(|item| {
                let value = &item.FmtValue;
                let valid = matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA);
                let length = (0..).take_while(|i| *item.szName.add(*i) != 0).count();
                let name = std::slice::from_raw_parts(item.szName, length);
                let name = String::from_utf16_lossy(name).to_ascii_uppercase();
                // The counter is in milliwatts.
                (valid && name.ends_with("_PKG"))
                    .then(|| value.Anonymous.doubleValue as f32 / 1000.0)
            });
            watts.filter(|w| (0.0..5000.0).contains(w)).reduce(|a, b| a + b)
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        // SAFETY: closing the query also frees its counter, and neither is used after this.
        unsafe { PdhCloseQuery(self.query) };
    }
}

pub(crate) fn follow(shared: &Shared) {
    while !shared.has_ended() {
        if let Some(meter) = Meter::open() {
            shared.wait(EVERY);
            while let Some(watts) = meter.read().filter(|_| !shared.has_ended()) {
                shared.set(Live { cpu_power: Some(watts), ..Default::default() });
                shared.wait(EVERY);
            }
        }
        shared.fail("Windows does not tell how much power this processor uses.".into());
        shared.wait(RETRY);
    }
}

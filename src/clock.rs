//! Host time: mach absolute ticks, the clock ScreenCaptureKit stamps frames with.

use std::sync::OnceLock;
use std::time::Duration;

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

/// The current host time in mach ticks.
pub fn now() -> u64 {
    // SAFETY: mach_absolute_time has no preconditions.
    unsafe { mach_absolute_time() }
}

/// Milliseconds in a span of mach ticks.
pub fn ms(ticks: i64) -> f64 {
    ticks as f64 * ratio() / 1e6
}

/// Mach ticks in a duration.
pub fn ticks(d: Duration) -> u64 {
    (d.as_nanos() as f64 / ratio()) as u64
}

/// Nanoseconds per mach tick.
fn ratio() -> f64 {
    static RATIO: OnceLock<f64> = OnceLock::new();
    *RATIO.get_or_init(|| {
        let mut info = Timebase { numer: 0, denom: 0 };
        // SAFETY: the pointer is to a live, writable struct with the C layout of
        // mach_timebase_info_data_t.
        unsafe { mach_timebase_info(&mut info) };
        f64::from(info.numer) / f64::from(info.denom)
    })
}

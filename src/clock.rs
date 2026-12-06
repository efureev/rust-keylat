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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_time_moves_forward_at_the_rate_of_the_wall_clock() {
        let (t0, w0) = (now(), std::time::Instant::now());
        std::thread::sleep(Duration::from_millis(30));
        let (t1, w1) = (now(), std::time::Instant::now());
        let host = ms((t1 - t0) as i64);
        let wall = (w1 - w0).as_secs_f64() * 1000.0;
        assert!((host - wall).abs() < 1.0, "host {host} ms, wall {wall} ms");
    }

    #[test]
    fn ticks_and_milliseconds_convert_both_ways() {
        let t = ticks(Duration::from_millis(250));
        assert!((ms(t as i64) - 250.0).abs() < 0.001, "{}", ms(t as i64));
        assert_eq!(ms(0), 0.0);
        assert!(ms(-(t as i64)) < 0.0);
    }
}

//! The time and the one source of uniqueness a session needs, handed in by
//! the host rather than read here, so the crate runs where `std`'s clock
//! panics (a browser's WebAssembly).
//!
//! Method Budget's clock (its `method_session::clock`), so the two apps' hosts
//! install the same thing. Here it gives quick repeats joining one undo step
//! and autosave's quiet period (on a clock that never goes back), today's
//! date (the Calendar tab's month, the exchange file's stamp) and names
//! unique to each open schedule.
//!
//! A host installs its [`Clock`] once, before the first session, with
//! [`install`]. The desktop app turns on the `std-clock` feature instead,
//! which makes the system clock the default; without it (a browser that
//! never installs one) the clock reads 0, so steps are undated and every
//! quick repeat joins its step until the host installs a real clock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// Where a session gets the time.
pub trait Clock: Send + Sync {
    /// Milliseconds since the Unix epoch (0 when the clock is before it).
    fn wall_ms(&self) -> u64;
    /// Milliseconds on a clock that never goes back, from any start.
    fn mono_ms(&self) -> u64;
    /// A short name no other call, in this or any other running copy of
    /// the app, gives out: lowercase letters, digits and `-` only.
    fn unique(&self) -> String;
    /// A new schedule id (decision 251): 32 lowercase hex digits no other schedule has.
    /// By default two of the standard library's randomly keyed hashes of a
    /// [`Clock::unique`] name: random on the desktop, and on a host without the operating
    /// system's randomness as unique as that name.
    fn schedule_id(&self) -> String {
        use std::hash::BuildHasher as _;
        let name = self.unique();
        let a = std::collections::hash_map::RandomState::new().hash_one((&name, 1u8));
        let b = std::collections::hash_map::RandomState::new().hash_one((&name, 2u8));
        format!("{a:016x}{b:016x}")
    }
    /// Today's date where the user is. By default the UTC date of [`Clock::wall_ms`]
    /// (`None` before the epoch); the desktop's clock reads the local date.
    fn today(&self) -> Option<method_schedule_core::Date> {
        let ms = self.wall_ms();
        (ms > 0).then_some(method_schedule_core::Date((ms / 86_400_000) as i32))
    }
}

static CLOCK: OnceLock<Box<dyn Clock>> = OnceLock::new();

/// Makes `clock` the one every session uses. Only the first call counts,
/// and only before anything has read the time: `false` when it came too
/// late and the clock already in use stays.
pub fn install(clock: Box<dyn Clock>) -> bool {
    CLOCK.set(clock).is_ok()
}

fn clock() -> &'static dyn Clock {
    CLOCK.get_or_init(default_clock).as_ref()
}

/// Now, in milliseconds since the Unix epoch.
pub fn wall_ms() -> u64 {
    clock().wall_ms()
}

/// Now, in milliseconds on the clock that never goes back.
pub fn mono_ms() -> u64 {
    clock().mono_ms()
}

/// Today's date where the user is (see [`Clock::today`]).
pub fn today() -> Option<method_schedule_core::Date> {
    clock().today()
}

/// A name nobody else gets (see [`Clock::unique`]).
pub fn unique() -> String {
    clock().unique()
}

/// A new schedule id (see [`Clock::schedule_id`]).
pub fn schedule_id() -> String {
    clock().schedule_id()
}

#[cfg(any(test, feature = "std-clock"))]
fn default_clock() -> Box<dyn Clock> {
    Box::new(SystemClock)
}

#[cfg(not(any(test, feature = "std-clock")))]
fn default_clock() -> Box<dyn Clock> {
    Box::new(Stopped)
}

/// No clock: always 0, and a counter for uniqueness (enough within one
/// page; a browser host installs its own).
#[cfg_attr(any(test, feature = "std-clock"), allow(dead_code))]
struct Stopped;

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Clock for Stopped {
    fn wall_ms(&self) -> u64 {
        0
    }

    fn mono_ms(&self) -> u64 {
        0
    }

    fn unique(&self) -> String {
        format!("{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
    }
}

/// The operating system's clocks and the process id (the desktop).
#[cfg(any(test, feature = "std-clock"))]
pub struct SystemClock;

#[cfg(any(test, feature = "std-clock"))]
impl Clock for SystemClock {
    fn wall_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }

    fn mono_ms(&self) -> u64 {
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        let start = *START.get_or_init(std::time::Instant::now);
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn unique(&self) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        format!(
            "{:x}-{nanos:x}-{:x}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )
    }
    /// The local date, as the budget exchange file stamps it.
    #[cfg(not(target_arch = "wasm32"))]
    fn today(&self) -> Option<method_schedule_core::Date> {
        method_schedule_format::exchange::local_today()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_clock_is_the_system_clock() {
        assert!(wall_ms() > 1_600_000_000_000);
        let a = mono_ms();
        assert!(mono_ms() >= a);
        assert_ne!(unique(), unique());
        assert!(unique()
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
    }

    #[test]
    fn the_stopped_clock_reads_zero_and_still_gives_unique_names() {
        assert_eq!((Stopped.wall_ms(), Stopped.mono_ms()), (0, 0));
        assert_ne!(Stopped.unique(), Stopped.unique());
    }
}

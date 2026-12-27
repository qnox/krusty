//! The one gate over live reference-compiler runs, shared by the test binaries and the library's
//! own unit tests, so that every launch of a reference compiler that is costly in memory takes
//! its permit from the same place.
//!
//! A thread that already holds a permit takes no second one: a recorded reference that runs a
//! fixture producer, which gates itself, would otherwise wait on its own permit.

use std::cell::Cell;
use std::io;
use std::marker::PhantomData;
use std::process::{Command, Output};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Memory one live reference compile may take: kotlinc-native starts a JVM whose default heap
/// reaches 3 GiB and then runs the native linker.
const LIVE_REFERENCE_KIB: u64 = 4 * 1024 * 1024;

/// Gate over the live Native reference compiles in flight. It remembers who holds a permit, so a
/// waiter that gives up can say which references it was queued behind.
pub struct LiveReferences {
    holders: Mutex<Vec<String>>,
    freed: Condvar,
}

/// A held permit; dropping it frees the slot. It stays on the thread that took it, because the
/// thread's own holding flag is what keeps a nested acquisition from waiting on itself.
pub struct Permit(
    Option<(&'static LiveReferences, String)>,
    PhantomData<*const ()>,
);

thread_local! {
    static HOLDING: Cell<bool> = const { Cell::new(false) };
}

static LIVE_REFERENCES: LiveReferences = LiveReferences::new();

impl LiveReferences {
    pub const fn new() -> Self {
        Self {
            holders: Mutex::new(Vec::new()),
            freed: Condvar::new(),
        }
    }

    /// Wait for a slot among `cap`, or fail naming the holders after `wait`.
    pub fn acquire(&'static self, cap: usize, label: &str, wait: Duration) -> Permit {
        if HOLDING.with(Cell::get) {
            return Permit(None, PhantomData);
        }
        let deadline = Instant::now() + wait;
        let mut holders = held(&self.holders);
        while holders.len() >= cap {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "live reference {label} waited {wait:?} for a permit held by {holders:?}"
            );
            holders = self
                .freed
                .wait_timeout(holders, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        holders.push(label.to_owned());
        HOLDING.with(|holding| holding.set(true));
        Permit(Some((self, label.to_owned())), PhantomData)
    }

    #[cfg(test)]
    fn holders(&self) -> usize {
        held(&self.holders).len()
    }
}

impl Default for LiveReferences {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let Some((gate, label)) = self.0.take() else {
            return;
        };
        HOLDING.with(|holding| holding.set(false));
        let mut holders = held(&gate.holders);
        if let Some(at) = holders.iter().position(|holder| *holder == label) {
            holders.swap_remove(at);
        }
        drop(holders);
        gate.freed.notify_one();
    }
}

fn held(mutex: &Mutex<Vec<String>>) -> MutexGuard<'_, Vec<String>> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Take a permit from the process-wide gate for the live reference `label`, waiting as long as
/// `KRUSTY_LIVE_REFERENCE_WAIT_MS` allows (20 minutes by default). The gate is as wide as the
/// compiler pool, or narrower where the host's memory cannot hold that many.
pub fn acquire_live_reference(label: &str) -> Permit {
    LIVE_REFERENCES.acquire(
        live_reference_cap(server_pool_cap(), memory_total_kib()),
        label,
        permit_wait_deadline(),
    )
}

/// How heavy a reference-compiler launch is. A Kotlin/Native compile is a whole JVM plus the
/// native linker and takes a permit; the JS and Wasm compilers are far lighter and must not queue
/// behind it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    Light,
    Heavy,
}

/// Run a reference compiler to completion and collect its output: the one place a test launches
/// one outside a persistent server, for the test binaries and the library's unit tests alike. A
/// `Heavy` launch holds a permit while it runs; `label` names it to a waiter that gives up.
pub fn run_reference(command: &mut Command, label: &str, weight: Weight) -> io::Result<Output> {
    let _permit = (weight == Weight::Heavy).then(|| acquire_live_reference(label));
    command.output()
}

/// How many persistent JVMs a pool that is not counted against the resident-server budget may
/// hold: half the CPUs, clamped to [1, 6]. `KRUSTY_SERVER_POOL` overrides in either direction.
pub fn server_pool_cap() -> usize {
    pool_cap_override().unwrap_or_else(|| (cpus() / 2).clamp(1, 6))
}

/// `KRUSTY_SERVER_POOL`, when it holds a positive integer.
pub fn pool_cap_override() -> Option<usize> {
    std::env::var("KRUSTY_SERVER_POOL")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n >= 1)
}

/// The CPUs this process may use.
pub fn cpus() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// How long a test waits for a permit before it fails naming the holders.
pub fn permit_wait_deadline() -> Duration {
    Duration::from_millis(timeout_ms_from(
        "KRUSTY_LIVE_REFERENCE_WAIT_MS",
        std::env::var("KRUSTY_LIVE_REFERENCE_WAIT_MS")
            .ok()
            .as_deref(),
        20 * 60 * 1000,
    ))
}

/// A positive millisecond count from an environment variable's text, or `default_ms` when unset.
pub fn timeout_ms_from(name: &str, raw: Option<&str>, default_ms: u64) -> u64 {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return default_ms;
    };
    match raw.parse::<u32>() {
        Ok(value) if value > 0 => u64::from(value),
        _ => panic!("{name} must be an integer from 1 through 4294967295, got {raw}"),
    }
}

/// Total memory of this host in KiB, where the platform reports it.
fn memory_total_kib() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// How many live reference compiles may run at once: the compiler pool's width, or fewer where
/// the host's memory cannot hold that many. A 7.6 GiB hosted runner killed the lane with exit 137
/// when four of them started together.
pub fn live_reference_cap(pool_cap: usize, memory_kib: Option<u64>) -> usize {
    let by_memory = memory_kib.map_or(usize::MAX, |kib| {
        usize::try_from(kib / LIVE_REFERENCE_KIB).unwrap_or(usize::MAX)
    });
    pool_cap.min(by_memory).max(1)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_small_host_runs_one_live_reference_at_a_time() {
        const GIB: u64 = 1024 * 1024;
        assert_eq!(live_reference_cap(2, Some(7 * GIB + GIB * 6 / 10)), 1);
        assert_eq!(live_reference_cap(2, Some(15 * GIB + GIB * 6 / 10)), 2);
        assert_eq!(live_reference_cap(6, Some(15 * GIB + GIB * 6 / 10)), 3);
        assert_eq!(live_reference_cap(2, Some(1)), 1);
        assert_eq!(live_reference_cap(3, None), 3);
    }

    #[test]
    fn live_references_never_exceed_the_cap() {
        static GATE: LiveReferences = LiveReferences::new();
        static PEAK: AtomicUsize = AtomicUsize::new(0);
        let workers: Vec<_> = (0..8)
            .map(|n| {
                std::thread::spawn(move || {
                    let _permit = GATE.acquire(2, &format!("w{n}"), Duration::from_secs(60));
                    PEAK.fetch_max(GATE.holders(), Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(20));
                })
            })
            .collect();
        for worker in workers {
            worker.join().expect("worker");
        }
        assert!(PEAK.load(Ordering::SeqCst) <= 2);
        assert_eq!(GATE.holders(), 0);
    }

    #[test]
    fn a_waiter_that_times_out_names_the_holder() {
        static GATE: LiveReferences = LiveReferences::new();
        let holder = std::thread::spawn(|| {
            let _holder = GATE.acquire(1, "slot-a", Duration::from_secs(1));
            std::thread::sleep(Duration::from_millis(800));
        });
        while GATE.holders() == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let message = std::panic::catch_unwind(|| {
            GATE.acquire(1, "slot-b", Duration::from_millis(50));
        })
        .expect_err("the second reference cannot get a permit");
        let message = message.downcast_ref::<String>().expect("assert message");
        assert_eq!(
            message,
            "live reference slot-b waited 50ms for a permit held by [\"slot-a\"]"
        );
        holder.join().expect("holder");
    }

    #[test]
    fn a_thread_that_holds_a_permit_takes_no_second_one() {
        static GATE: LiveReferences = LiveReferences::new();
        let outer = GATE.acquire(1, "outer", Duration::from_secs(1));
        let inner = GATE.acquire(1, "inner", Duration::from_millis(50));
        assert_eq!(GATE.holders(), 1);
        drop(inner);
        assert_eq!(GATE.holders(), 1, "the nested release keeps the outer slot");
        drop(outer);
        assert_eq!(GATE.holders(), 0);
    }

    #[test]
    fn a_permit_stays_on_its_thread() {
        // This call is ambiguous, and does not compile, if `Permit` is `Send`.
        trait AmbiguousIfSend<A> {
            fn check() {}
        }
        impl<T: ?Sized> AmbiguousIfSend<()> for T {}
        impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}
        <Permit as AmbiguousIfSend<_>>::check();
    }

    #[test]
    fn a_light_launch_takes_no_permit_and_returns_the_output() {
        let mut echo = Command::new("echo");
        echo.arg("ok");
        let output = run_reference(&mut echo, "echo", Weight::Light).expect("run echo");
        assert_eq!(output.stdout, b"ok\n");
    }

    #[test]
    fn the_wait_deadline_defaults_to_twenty_minutes() {
        assert_eq!(permit_wait_deadline(), Duration::from_secs(20 * 60));
    }
}

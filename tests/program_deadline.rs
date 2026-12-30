//! When a box program that has not finished counts as hung.
//!
//! The limit that catches a miscompiled loop is the CPU time the program itself has used. A machine
//! that stops scheduling the program for a while (an overloaded or paused CI runner) spends wall
//! time but none of the program's CPU time, so it does not turn a healthy program into a hung one.
//! A program that blocks without using the CPU is still ended, by a much longer wall-clock limit.
//!
//! A program ended by either limit is reported with what its process and the machine were doing
//! ([`ProgramClock::evidence`]), so a limit a healthy program ran into can be explained.

use std::cell::Cell;
use std::time::{Duration, Instant};

#[path = "program_deadline/evidence.rs"]
mod evidence;

#[derive(Clone, Copy, Debug)]
pub struct ProgramDeadline {
    /// CPU time the program's process may use, over all of its threads.
    pub cpu: Duration,
    /// Wall time it may take, whatever it is doing.
    pub wall: Duration,
}

/// Which limit a program ran into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expired {
    Cpu(Duration),
    Wall(Duration),
}

impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cpu(limit) => write!(
                f,
                "the program did not finish within {}s of CPU time",
                limit.as_secs()
            ),
            Self::Wall(limit) => {
                write!(f, "the program did not finish within {}s", limit.as_secs())
            }
        }
    }
}

/// One program's run against its deadline.
pub struct ProgramClock {
    deadline: ProgramDeadline,
    process: u32,
    started: Instant,
    /// What the process had used before this run: a resident process serves many programs.
    cpu_before: Duration,
    /// The process's and the machine's counters when this run started.
    before: evidence::Counters,
    /// When the limit was last checked, and the longest time between two checks. The caller
    /// checks every few milliseconds, so a long gap means the harness itself was not running.
    checked: Cell<Instant>,
    longest_gap: Cell<Duration>,
}

impl ProgramClock {
    pub fn start(process: u32, deadline: ProgramDeadline) -> Self {
        let cpu_before = process_cpu_time(process).unwrap_or_default();
        let before = evidence::Counters::read(process);
        let started = Instant::now();
        Self {
            deadline,
            process,
            started,
            cpu_before,
            before,
            checked: Cell::new(started),
            longest_gap: Cell::default(),
        }
    }

    pub fn expired(&self) -> Option<Expired> {
        let now = Instant::now();
        let gap = now - self.checked.replace(now);
        self.longest_gap.set(self.longest_gap.get().max(gap));
        let used =
            process_cpu_time(self.process).map(|total| total.saturating_sub(self.cpu_before));
        if used.is_some_and(|used| used > self.deadline.cpu) {
            Some(Expired::Cpu(self.deadline.cpu))
        } else if self.started.elapsed() > self.deadline.wall {
            Some(Expired::Wall(self.deadline.wall))
        } else {
            None
        }
    }

    /// What the process and the machine did during this run. Read it before ending the process.
    pub fn evidence(&self) -> String {
        format!(
            "at the limit: {:.2}s of wall time, longest gap between checks {:.2}s; {}",
            self.started.elapsed().as_secs_f64(),
            self.longest_gap.get().as_secs_f64(),
            self.before
                .since(&evidence::Counters::read(self.process), self.process)
        )
    }
}

/// The CPU time `process` has used so far, or `None` once it is gone.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn process_cpu_time(process: u32) -> Option<Duration> {
    let mut clock: libc::clockid_t = 0;
    // SAFETY: `clock` is a writable clock id; a process that does not exist is reported as an error.
    if unsafe { libc::clock_getcpuclockid(process as libc::pid_t, &mut clock) } != 0 {
        return None;
    }
    let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: `time` is writable storage for one `timespec`.
    if unsafe { libc::clock_gettime(clock, time.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: a successful `clock_gettime` initialized the complete value.
    let time = unsafe { time.assume_init() };
    Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

/// Other hosts offer no portable clock for another process, so only the wall limit applies there.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn process_cpu_time(_process: u32) -> Option<Duration> {
    None
}

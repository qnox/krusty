//! When a box program that has not finished counts as hung.
//!
//! The limit that catches a miscompiled loop is the CPU time the program itself has used. A machine
//! that stops scheduling the program for a while (an overloaded or paused CI runner) spends wall
//! time but none of the program's CPU time, so it does not turn a healthy program into a hung one.
//! A program that blocks without using the CPU is still ended, by a much longer wall-clock limit.

use std::time::{Duration, Instant};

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
}

impl ProgramClock {
    pub fn start(process: u32, deadline: ProgramDeadline) -> Self {
        Self {
            deadline,
            process,
            started: Instant::now(),
            cpu_before: process_cpu_time(process).unwrap_or_default(),
        }
    }

    pub fn expired(&self) -> Option<Expired> {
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

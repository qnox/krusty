//! When a program that has run past its wall-clock deadline is hung rather than starved.
//!
//! A box program is tiny: one that is still running after the lane's deadline is a miscompiled
//! loop. On a shared runner running other jobs a correct program can also overrun the wall clock
//! without computing: it waits for a CPU that the machine gives to something else. The two differ
//! in what the process consumed. A hung loop spends the deadline's worth of CPU time in the
//! deadline's worth of wall time; a starved program spends a fraction of it. So the deadline is
//! reached when the program has used the CPU time the deadline allows, and a program that stops
//! computing without ending, or one the machine starves for [`HARD_LIMIT_FACTOR`] deadlines, is
//! stopped at that wall-clock limit.
//!
//! Where the process's CPU time cannot be read (anywhere but Linux) the wall clock alone decides,
//! as it always did.

use std::time::{Duration, Instant};

/// How many deadlines of wall-clock time a program that is not consuming CPU may take.
const HARD_LIMIT_FACTOR: u32 = 6;

/// The deadline of one program run by the process `pid`.
pub struct RunDeadline {
    pid: u32,
    limit: Duration,
    started: Instant,
    cpu_at_start: Option<Duration>,
}

impl RunDeadline {
    /// Start timing a run of at most `limit` that the process `pid` begins now.
    pub fn start(pid: u32, limit: Duration) -> Self {
        Self {
            pid,
            limit,
            started: Instant::now(),
            cpu_at_start: process_cpu_time(pid),
        }
    }

    /// Whether the run has used up its deadline.
    pub fn expired(&self) -> bool {
        let cpu = self
            .cpu_at_start
            .zip(process_cpu_time(self.pid))
            .map(|(start, now)| now.saturating_sub(start));
        reached(self.started.elapsed(), cpu, self.limit)
    }
}

/// The deadline's rule, given the wall-clock time the run has taken and the CPU time it has used.
/// A run never ends before `limit` of wall-clock time, so that a program that computes for that
/// long is stopped exactly when it always was.
fn reached(wall: Duration, cpu: Option<Duration>, limit: Duration) -> bool {
    if wall <= limit {
        return false;
    }
    match cpu {
        Some(cpu) => cpu >= limit || wall >= limit * HARD_LIMIT_FACTOR,
        None => true,
    }
}

/// The CPU time, user plus system, the process `pid` and its threads have consumed so far.
#[cfg(target_os = "linux")]
fn process_cpu_time(pid: u32) -> Option<Duration> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, in parentheses, may itself contain spaces and parentheses; every field
    // after the last closing parenthesis is a plain number. `utime` and `stime` are fields 14 and
    // 15 of the line, the 12th and 13th after the state.
    let after_name = &stat[stat.rfind(')')? + 1..];
    let mut fields = after_name.split_whitespace().skip(11);
    let user: u64 = fields.next()?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    // SAFETY: `sysconf` reads a process-wide constant.
    let ticks = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    (ticks > 0).then(|| Duration::from_secs_f64((user + system) as f64 / ticks as f64))
}

#[cfg(not(target_os = "linux"))]
fn process_cpu_time(_pid: u32) -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn a_run_is_never_stopped_before_its_wall_clock_deadline() {
        assert!(!reached(secs(10), Some(secs(40)), LIMIT));
        assert!(!reached(secs(3), None, LIMIT));
    }

    #[test]
    fn a_run_that_computed_for_the_deadline_is_hung() {
        assert!(reached(secs(11), Some(secs(10)), LIMIT));
    }

    #[test]
    fn a_run_the_machine_starved_gets_more_wall_clock_time() {
        assert!(!reached(secs(19), Some(secs(2)), LIMIT));
        assert!(!reached(secs(59), Some(secs(9)), LIMIT));
    }

    #[test]
    fn a_run_that_never_computes_is_stopped_at_the_hard_limit() {
        assert!(reached(secs(60), Some(Duration::ZERO), LIMIT));
    }

    #[test]
    fn without_a_cpu_reading_the_wall_clock_decides() {
        assert!(reached(secs(11), None, LIMIT));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_cpu_time_of_a_spinning_process_grows_and_of_a_sleeping_one_does_not() {
        use std::process::Command;
        let mut spinning = Command::new("sh")
            .args(["-c", "while :; do :; done"])
            .spawn()
            .expect("start a spinning shell");
        let mut sleeping = Command::new("sleep").arg("5").spawn().expect("start sleep");
        std::thread::sleep(Duration::from_millis(600));
        let spun = process_cpu_time(spinning.id()).expect("the spinning process is readable");
        let slept = process_cpu_time(sleeping.id()).expect("the sleeping process is readable");
        let _ = spinning.kill();
        let _ = sleeping.kill();
        let _ = spinning.wait();
        let _ = sleeping.wait();
        assert!(spun >= Duration::from_millis(100), "{spun:?}");
        assert!(slept < Duration::from_millis(100), "{slept:?}");
    }
}

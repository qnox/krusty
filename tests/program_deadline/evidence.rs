//! What a program's process and the machine did over one run, read from `/proc`.
//!
//! The deadline counts the CPU time the kernel charges the process. That alone cannot tell a
//! program that ran that long from one charged for time it did not execute, so a failure also
//! says how the time splits, which threads hold it and what the whole machine was doing.

/// Counters of one process and of the machine at one moment. Hosts without `/proc` have none.
#[derive(Default)]
pub(super) struct Counters {
    process: Option<Stat>,
    /// The `cpu` line of `/proc/stat`, in clock ticks.
    machine: Option<Vec<u64>>,
}

/// The fields of one `/proc/<pid>/stat` or `/proc/<pid>/task/<tid>/stat` line.
#[derive(Debug, PartialEq)]
struct Stat {
    name: String,
    state: char,
    major_faults: u64,
    user: u64,
    system: u64,
}

/// The command name is parenthesised and may itself hold spaces and parentheses.
fn parse(line: &str) -> Option<Stat> {
    let (head, tail) = line.rsplit_once(") ")?;
    let (_, name) = head.split_once(" (")?;
    let fields = tail.split_whitespace().collect::<Vec<_>>();
    Some(Stat {
        name: name.to_string(),
        state: fields.first()?.chars().next()?,
        major_faults: fields.get(9)?.parse().ok()?,
        user: fields.get(11)?.parse().ok()?,
        system: fields.get(12)?.parse().ok()?,
    })
}

fn read_stat(path: impl AsRef<std::path::Path>) -> Option<Stat> {
    parse(std::fs::read_to_string(path).ok()?.trim_end())
}

#[cfg(unix)]
fn seconds(ticks: u64) -> f64 {
    // SAFETY: `sysconf` reads a system constant.
    let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    ticks as f64 / per_second.max(1) as f64
}

#[cfg(not(unix))]
fn seconds(ticks: u64) -> f64 {
    ticks as f64
}

impl Counters {
    pub(super) fn read(process: u32) -> Self {
        let machine = std::fs::read_to_string("/proc/stat").ok().and_then(|stat| {
            let line = stat.lines().next()?.strip_prefix("cpu ")?;
            line.split_whitespace()
                .map(|ticks| ticks.parse().ok())
                .collect()
        });
        Self {
            process: read_stat(format!("/proc/{process}/stat")),
            machine,
        }
    }

    /// What happened between these counters and `now`, with the threads `process` has now.
    pub(super) fn since(&self, now: &Self, process: u32) -> String {
        let (Some(before), Some(after)) = (&self.process, &now.process) else {
            return "no process counters".to_string();
        };
        let mut report = format!(
            "the process used {:.2}s user and {:.2}s system with {} major faults",
            seconds(after.user.saturating_sub(before.user)),
            seconds(after.system.saturating_sub(before.system)),
            after.major_faults.saturating_sub(before.major_faults),
        );
        let mut threads = std::fs::read_dir(format!("/proc/{process}/task"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|task| read_stat(task.path().join("stat")))
            .collect::<Vec<_>>();
        threads.sort_by(|left, right| {
            (right.user + right.system)
                .cmp(&(left.user + left.system))
                .then_with(|| left.name.cmp(&right.name))
        });
        report.push_str("; busiest threads since they started:");
        for thread in threads.iter().take(6) {
            report.push_str(&format!(
                " [{} {} {:.2}s+{:.2}s]",
                thread.name,
                thread.state,
                seconds(thread.user),
                seconds(thread.system),
            ));
        }
        if let (Some(before), Some(after)) = (&self.machine, &now.machine) {
            // user nice system idle iowait irq softirq steal
            let delta = after
                .iter()
                .zip(before)
                .take(8)
                .map(|(after, before)| after.saturating_sub(*before))
                .collect::<Vec<_>>();
            let total = delta.iter().sum::<u64>().max(1);
            let percent = |index: usize| delta.get(index).map_or(0, |ticks| ticks * 100 / total);
            report.push_str(&format!(
                "; machine: {}% idle, {}% iowait, {}% steal",
                percent(3),
                percent(4),
                percent(7),
            ));
        }
        report
    }
}

#[test]
fn a_stat_line_is_read_past_a_name_holding_spaces_and_parentheses() {
    assert_eq!(
        parse("12 (V8 (Worker) 1) R 1 2 3 4 5 6 7 8 9 250 11 12 0 0 20"),
        Some(Stat {
            name: "V8 (Worker) 1".to_string(),
            state: 'R',
            major_faults: 9,
            user: 11,
            system: 12,
        })
    );
}

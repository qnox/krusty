//! Compile time and peak memory of krusty against kotlinc on each plugin corpus.
//!
//! Only the cases that compile to byte-identical classes are measured, each in a fresh process of
//! both compilers with the same sources, classpath and plugin. One case runs at a time, so the two
//! compilers never compete for the machine.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use krusty::conformance::plugin_corpus::PluginCorpus;

use super::{common, plugin_box_corpus};

/// One compiler process: its wall time and the largest resident set of the process tree it ran.
#[derive(Clone, Copy)]
struct Cost {
    millis: u64,
    peak_kib: u64,
}

/// How long one compile may take: `KRUSTY_PLUGIN_COST_TIMEOUT_SECONDS`, or the ordinary test
/// deadline of 120 seconds.
fn deadline() -> Duration {
    let seconds = std::env::var("KRUSTY_PLUGIN_COST_TIMEOUT_SECONDS").map_or(120, |value| {
        value
            .parse()
            .expect("KRUSTY_PLUGIN_COST_TIMEOUT_SECONDS is a number of seconds")
    });
    Duration::from_secs(seconds)
}

/// Runs the compile of `case`, killing the compiler and everything it started at `limit`.
fn run(case: &str, mut command: Command, log: &Path, limit: Duration) -> Cost {
    let output = std::fs::File::create(log).expect("create the compiler log");
    command
        .stdin(Stdio::null())
        .stdout(output.try_clone().expect("share the compiler log"))
        .stderr(output)
        // Its own process group, so the deadline reaches the whole tree.
        .process_group(0);
    let started = Instant::now();
    // `wait4` reaps the child and reports its resource use.
    // Only the pid is kept: `wait4` reaps the child and reports its resource use.
    let pid = command.spawn().expect("start the compiler").id();
    let pid = libc::pid_t::try_from(pid).expect("a process id");
    let (finished, waiting) = channel::<()>();
    let watchdog = std::thread::spawn(move || {
        let expired = waiting.recv_timeout(limit) == Err(RecvTimeoutError::Timeout);
        if expired {
            // SAFETY: `kill` takes no pointers; `-pid` names the group the child leads.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
        expired
    });
    let mut status = 0;
    // SAFETY: `status` and `usage` are valid for writes, and `pid` is this process's own child,
    // which nothing else waits for.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::wait4(pid, &mut status, 0, &mut usage), pid);
        usage
    };
    let millis = u64::try_from(started.elapsed().as_millis()).expect("a short compile");
    drop(finished);
    assert!(
        !watchdog.join().expect("the deadline thread"),
        "{case}: {command:?} ran past {limit:?}"
    );
    assert!(
        libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0,
        "{case}: {command:?} failed:\n{}",
        std::fs::read_to_string(log).unwrap_or_default()
    );
    // Linux reports `ru_maxrss` in KiB and macOS in bytes.
    let unit = if cfg!(target_os = "macos") { 1024 } else { 1 };
    Cost {
        millis,
        peak_kib: u64::try_from(usage.ru_maxrss).expect("a resident size") / unit,
    }
}

fn median(mut values: Vec<u64>) -> u64 {
    values.sort_unstable();
    values[values.len() / 2]
}

/// `<plugin> <lane> <cases> <krusty ms> <kotlinc ms> <krusty MiB> <kotlinc MiB>`: the total wall
/// time over the measured cases and the median peak memory of one compile.
fn cost_line(plugin: &str, costs: &[(Cost, Cost)]) -> String {
    let millis =
        |side: fn(&(Cost, Cost)) -> Cost| costs.iter().map(|c| side(c).millis).sum::<u64>();
    let mib = |side: fn(&(Cost, Cost)) -> Cost| {
        median(costs.iter().map(|c| side(c).peak_kib).collect()) / 1024
    };
    format!(
        "{plugin} rewrite {} {} {} {} {}\n",
        costs.len(),
        millis(|c| c.0),
        millis(|c| c.1),
        mib(|c| c.0),
        mib(|c| c.1),
    )
}

fn measure(corpus: &PluginCorpus) -> Option<String> {
    let version = krusty::kotlin_version::environment_release();
    if !corpus.kotlin.contains(version) {
        return None;
    }
    let identical = plugin_box_corpus::identical_cases(corpus);
    let kotlinc = krusty::toolchain::kotlinc_path().expect("the reference Kotlin compiler");
    let stubs = plugin_box_corpus::compile_stubs(corpus);
    let limit = deadline();
    let mut costs = Vec::new();
    for case in &identical {
        let prepared = krusty::conformance::prepare_test_source(
            &case.source,
            krusty::conformance::TestTarget::Jvm,
        );
        // A multi-module or mixed Java case is several compiler runs, not one comparable compile.
        if krusty::conformance::split_modules(&prepared).is_some() {
            continue;
        }
        let (sources, java) = krusty::conformance::split_files(&prepared)
            .unwrap_or_else(|reason| panic!("{}: {reason}", case.key));
        if !java.is_empty() {
            continue;
        }
        // The plugin and settings the case's directives select, as the reference oracle compiles it.
        let configuration = krusty::conformance::unit_compiler_configuration(
            &prepared,
            sources.iter().map(|(_, text)| text.as_str()),
        )
        .unwrap_or_else(|reason| panic!("{}: {reason}", case.key));
        // krusty's command line cannot select what only the reference's can, so such a case has
        // no comparable compile.
        let reference_only = krusty::conformance::reference_only_kotlinc_arguments(&prepared)
            .unwrap_or_else(|reason| panic!("{}: {reason}", case.key));
        if !reference_only.is_empty() {
            continue;
        }
        let mut settings = configuration.arguments;
        for (flag, level) in [
            ("-language-version", configuration.language_version),
            ("-api-version", configuration.api_version),
        ] {
            if let Some(level) = level {
                settings.extend([flag.to_string(), level.to_string()]);
            }
        }
        let dir = common::scratch_dir().expect("a scratch directory");
        let files: Vec<PathBuf> = sources
            .iter()
            .map(|(name, text)| {
                let file = dir.join(name).with_extension("kt");
                std::fs::create_dir_all(file.parent().expect("a source directory"))
                    .expect("create the source directory");
                std::fs::write(&file, text).expect("write the case source");
                file
            })
            .collect();
        let mut classpath = common::classpath_jars_for(&prepared);
        classpath.extend_from_slice(&stubs);
        let classpath = std::env::join_paths(&classpath).expect("a classpath");
        let compile = |compiler: &Path, out: &str| {
            let mut command = Command::new(compiler);
            command
                .args(&files)
                .arg("-d")
                .arg(dir.join(out))
                .arg("-cp")
                .arg(&classpath)
                .args(&settings);
            run(&case.key, command, &dir.join(format!("{out}.log")), limit)
        };
        costs.push((
            compile(&common::krusty_binary(), "krusty"),
            compile(&kotlinc, "kotlinc"),
        ));
    }
    (!costs.is_empty()).then(|| cost_line(&corpus.plugin, &costs))
}

/// Writes one line per plugin corpus to `KRUSTY_PLUGIN_COST`. Without that variable there is
/// nothing to write and nothing is compiled.
#[test]
fn measure_plugin_compile_cost() {
    let Some(report) = std::env::var_os("KRUSTY_PLUGIN_COST") else {
        return;
    };
    let lines: String = krusty::conformance::plugin_corpus::all()
        .iter()
        .filter(|corpus| corpus.directive.is_some() && !corpus.upstream.is_empty())
        .filter_map(measure)
        .collect();
    std::fs::write(report, lines).expect("write the plugin cost report");
}

#[test]
fn a_cost_line_totals_time_and_takes_the_median_peak() {
    let cost = |millis, peak_kib| Cost { millis, peak_kib };
    let costs = [
        (cost(10, 1024), cost(1000, 4096)),
        (cost(30, 3072), cost(2000, 8192)),
        (cost(20, 2048), cost(3000, 6144)),
    ];
    assert_eq!(
        cost_line("parcelize", &costs),
        "parcelize rewrite 3 60 6000 2 6\n"
    );
}

#[test]
#[should_panic(expected = "slow.kt:")]
fn a_compile_past_its_deadline_is_killed_and_named() {
    let dir = common::scratch_dir().expect("a scratch directory");
    let mut command = Command::new("sh");
    command.args(["-c", "sleep 60; true"]);
    run(
        "slow.kt",
        command,
        &dir.join("log"),
        Duration::from_millis(100),
    );
}

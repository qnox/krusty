//! Kotlin compiler conformance suite (`compiler/testData/codegen/box`).
//!
//! Each corpus case either passes or fails. Unsupported syntax, resolution, lowering, emission, or
//! harness behavior is a failure, never an exclusion from the denominator.
//!
//! Performance design:
//!   - In-process compilation (no krusty subprocess)
//!   - Rayon parallel compilation across all CPU cores
//!   - One persistent JVM runner per rayon thread (no per-test JVM restarts)
//!   - No javac: the runner loads bytes with a per-test ClassLoader + reflection
//!
//! Env vars:
//!   KRUSTY_REF_JAVA_HOME / JAVA_HOME
//!   KRUSTY_BOX_LIMIT        cap on files scanned (default: all)
//!   KRUSTY_BOX_CASE_TIMEOUT_MS  per-case box() deadline (default: 300000, at most half the pass budget)
//!   KRUSTY_BLESS_BOX_EXPECTATIONS=1  rewrite the JVM applicability inventory (full local only)
//!
//! Every applicable case must pass. Every run is also held to that version's exact JVM
//! not-applicable inventory; see `box_ratchet`.
//! The kotlin-stdlib jar is located from local caches (`common::stdlib_jar`) and supplied via
//! `-classpath` only to `// WITH_STDLIB` tests, plus the JVM runner's runtime classpath.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use super::box_byte_ratchet;
use super::box_byte_score;
use super::box_jvm_compile::{
    compile_blocks, compile_module_test, compile_multifile, find_box_class, unit_options,
    COROUTINE_HELPERS, T_EMIT,
};
use super::box_ratchet::{self, Platform};
use super::box_reference_classes;
use super::common;

#[path = "kotlin_box_ir_jvm_conformance/entry.rs"]
mod entry;
#[path = "kotlin_box_ir_jvm_conformance/outcomes.rs"]
mod outcomes;
pub(super) use super::box_jvm_compile::{compile_box_case, CompileFailure, CompiledClasses};

// BoxRunner.java source embedded at compile time; compiled once at test start.
const BOX_RUNNER_SRC: &str = r#"
import java.io.*;
import java.util.concurrent.*;

public class BoxRunner {
    static final long TIMEOUT_MS = __TIMEOUT_MS__L;
    static final ExecutorService EXEC = Executors.newCachedThreadPool(r -> {
        Thread t = new Thread(r);
        t.setDaemon(true);
        return t;
    });

    public static void main(String[] args) throws Exception {
        DataInputStream din = new DataInputStream(new BufferedInputStream(System.in, 65536));
        DataOutputStream dout = new DataOutputStream(new BufferedOutputStream(System.out, 4096));
        // Redirect System.out so test code (e.g. println) can't corrupt the protocol pipe.
        // Capture dout before the redirect so our own writes still go to the real stdout.
        System.setOut(System.err);
        while (true) {
            int n;
            try { n = din.readInt(); } catch (EOFException e) { break; }
            String[] names = new String[n];
            byte[][] data = new byte[n][];
            for (int i = 0; i < n; i++) {
                int nl = din.readUnsignedShort();
                names[i] = new String(din.readNBytes(nl), "UTF-8");
                int dl = din.readInt();
                data[i] = din.readNBytes(dl);
            }
            int bl = din.readUnsignedShort();
            String boxClass = new String(din.readNBytes(bl), "UTF-8");
            final String[] namesF = names;
            final byte[][] dataF = data;
            final String boxClassF = boxClass;
            Future<String> future = EXEC.submit(() -> {
                try {
                    TestClassLoader ldr = new TestClassLoader(namesF, dataF);
                    Class<?> cls = ldr.loadClass(boxClassF);
                    String r = (String) cls.getMethod("box").invoke(null);
                    return r == null ? "null" : r;
                } catch (Throwable t) {
                    Throwable cause = (t instanceof java.lang.reflect.InvocationTargetException && t.getCause() != null) ? t.getCause() : t;
                    return "ERROR:" + cause.getClass().getSimpleName() + ":" + cause.getMessage();
                }
            });
            String result;
            try {
                result = future.get(TIMEOUT_MS, TimeUnit.MILLISECONDS);
            } catch (TimeoutException e) {
                future.cancel(true);
                result = "ERROR:TimeoutException:box() exceeded " + TIMEOUT_MS + "ms";
            } catch (ExecutionException e) {
                result = "ERROR:" + e.getCause().getClass().getSimpleName() + ":" + e.getCause().getMessage();
            }
            byte[] rb = result.getBytes("UTF-8");
            dout.writeInt(rb.length);
            dout.write(rb);
            dout.flush();
        }
    }
}

class TestClassLoader extends ClassLoader {
    private java.util.HashMap<String, byte[]> classes = new java.util.HashMap<>();
    TestClassLoader(String[] names, byte[][] data) {
        super(ClassLoader.getSystemClassLoader());
        for (int i = 0; i < names.length; i++)
            classes.put(names[i].replace('/', '.'), data[i]);
    }
    @Override protected Class<?> findClass(String name) throws ClassNotFoundException {
        byte[] b = classes.get(name);
        if (b != null) return defineClass(name, b, 0, b.length);
        throw new ClassNotFoundException(name);
    }
}
"#;

// Backend-applicability, classpath directives, and module splitting are the SINGLE source of truth in
// `krusty::conformance` (shared with the `survey` bin so the two never drift).
use krusty::conformance::{backend_applicable, frontend_applicable, split_modules};

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn discover_box_dir() -> PathBuf {
    if let Some(path) = krusty::toolchain::box_corpus_dir() {
        return path;
    }

    let out = Command::new("just")
        .arg("box-corpus")
        .current_dir(krusty::toolchain::checkout_root())
        .output()
        .unwrap_or_else(|e| {
            panic!("failed to provision Kotlin box corpus via `just box-corpus`: {e}")
        });
    if !out.status.success() {
        panic!(
            "`just box-corpus` failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if path.is_dir() {
        path
    } else {
        panic!(
            "`just box-corpus` returned a non-existent path: {}",
            path.display()
        );
    }
}

// Sub-phase timers (ns, accumulated across all files and threads).
static T_LEX: AtomicU64 = AtomicU64::new(0);
static T_PARSE: AtomicU64 = AtomicU64::new(0);
static T_SIGS: AtomicU64 = AtomicU64::new(0);
static T_CHECK: AtomicU64 = AtomicU64::new(0);

/// Peak resident-set size for the current process in KiB.
///
/// `getrusage` reports bytes on macOS and KiB on the other Unix targets supported by the test
/// harness. Keeping this measurement in the harness avoids exposing an OS process-inspection API
/// from the JVM classpath provider merely to support profiling.
#[cfg(unix)]
fn peak_process_rss_kb() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: `usage` points to writable storage for exactly one `rusage`; `getrusage` initializes
    // it on success, which is checked before `assume_init`.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: a successful `getrusage` call initialized the complete value.
    let bytes_or_kib = u64::try_from(unsafe { usage.assume_init() }.ru_maxrss).ok()?;
    #[cfg(target_os = "macos")]
    {
        Some(bytes_or_kib.div_ceil(1024))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(bytes_or_kib)
    }
}

#[cfg(not(unix))]
fn peak_process_rss_kb() -> Option<u64> {
    None
}

#[derive(Clone)]
struct ActiveBoxCase {
    path: PathBuf,
    phase: String,
    since: Instant,
}

fn mark_box_case_phase(
    active: &[Mutex<Option<ActiveBoxCase>>],
    worker: usize,
    path: &Path,
    phase: &str,
) {
    *active[worker].lock().unwrap() = Some(ActiveBoxCase {
        path: path.to_path_buf(),
        phase: phase.to_string(),
        since: Instant::now(),
    });
}

/// Whether the corpus case targets this gate. Compiler coverage is deliberately absent: a targeted
/// case whose selected configuration krusty cannot compile is an applicable failure, never an
/// applicability exclusion.
fn gate_applicable(src: &str, no_run: bool) -> bool {
    if no_run {
        frontend_applicable(src, krusty::conformance::BACKENDS)
    } else {
        backend_applicable(src, krusty::conformance::BACKENDS)
    }
}

#[test]
fn historical_levels_reach_the_typed_configuration_channel() {
    let source = "// LANGUAGE_VERSION: 1.9\n// API_VERSION: 1.8\nfun box() = \"OK\"\n";
    assert!(gate_applicable(source, false));
    let options = unit_options(source, []).expect("historical levels are typed harness inputs");
    assert_eq!(
        options.language_settings.language_version,
        krusty::language_version::LanguageVersion::new(1, 9)
    );
    assert_eq!(
        options.language_settings.api_version,
        krusty::language_version::LanguageVersion::new(1, 8)
    );
}

#[test]
fn typed_levels_preserve_every_other_language_setting() {
    let source = "// LANGUAGE_VERSION: 1.9\n\
                  // API_VERSION: 1.8\n\
                  // LANGUAGE: +MultiPlatformProjects\n\
                  // OPT_IN: sample.ExperimentalApi\n\
                  // EXPLICIT_API_MODE: STRICT\n\
                  // ASSERTIONS_MODE: always-disable\n\
                  fun box() = \"OK\"\n";
    let options = unit_options(source, []).expect("the complete typed configuration is retained");
    let features = &options.language_settings.features;

    assert!(!features.has("ContextParameters"));
    assert!(features.has("MultiPlatformProjects"));
    assert!(features.has("ExplicitApiStrict"));
    assert!(features.has("AssertionsAlwaysDisable"));
    assert_eq!(
        features.opted_in().collect::<Vec<_>>(),
        ["sample.ExperimentalApi"]
    );
}

/// Read exactly `buf.len()` bytes from `fd`, aborting after `deadline`.
///
/// Uses `poll(2)` so we never block permanently on an unresponsive JVM — the
/// Java-side `Future.get(2000ms)` is only a best-effort guard; if the JVM's
/// main thread itself stalls we still need an OS-level escape hatch.
fn read_exact_deadline(fd: i32, buf: &mut [u8], deadline: Instant) -> std::io::Result<()> {
    let mut pos = 0;
    while pos < buf.len() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "BoxRunner read timeout",
            ));
        }
        // poll(2) to wait up to `remaining` for data, but cap at 1 s so we
        // re-check the deadline even if remaining is very large.
        let poll_ms = remaining.as_millis().min(1000) as i32;
        let ready = unsafe {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            libc::poll(&mut pfd, 1, poll_ms) > 0 && (pfd.revents & libc::POLLIN != 0)
        };
        if !ready {
            continue; // loop back and re-check deadline
        }
        let n = unsafe {
            libc::read(
                fd,
                buf[pos..].as_mut_ptr() as *mut libc::c_void,
                (buf.len() - pos) as libc::size_t,
            )
        };
        match n {
            -1 => {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            0 => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "BoxRunner EOF",
                ));
            }
            n => pos += n as usize,
        }
    }
    Ok(())
}

/// One thread's JVM runners. `kotlin-reflect` is a separate process: a property reference's
/// `getDelegate()` calls `getReflected()`, which loads `kotlin-reflect` whenever that jar is
/// visible and then enforces reflection accessibility. Tests that do not say `// WITH_REFLECT`
/// must not see the jar, or `::p.getDelegate()` stops throwing `KotlinReflectionNotSupportedError`.
struct ThreadRunners {
    runners: HashMap<RunnerKey, BoxRunner>,
}

/// What distinguishes one persistent JVM from another: the JDK it runs on (a `boxModernJdk`
/// case's directory names it; every other case runs on the harness JDK), whether it enables
/// preview features, and whether it sees `kotlin-reflect`.
#[derive(Clone, PartialEq, Eq, Hash)]
struct RunnerKey {
    java_home: Option<PathBuf>,
    preview: bool,
    reflect: bool,
}

/// A persistent JVM subprocess that accepts class bytes and runs box().
struct BoxRunner {
    _child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl BoxRunner {
    fn new(java: &str, preview: bool, runner_cp: &str, stdlib: &str) -> Self {
        let cp = if stdlib.is_empty() {
            runner_cp.to_string()
        } else {
            format!("{runner_cp}:{stdlib}")
        };
        let mut command = Command::new(java);
        if preview {
            // `JvmBoxRunner` passes the same flag for a case declaring `ENABLE_JVM_PREVIEW`.
            command.arg("--enable-preview");
        }
        let mut child = command
            .args(["-cp", &cp, "BoxRunner"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to launch BoxRunner JVM");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        BoxRunner {
            _child: child,
            stdin,
            stdout,
        }
    }

    /// Send class bytes and box class name; return the result string. An error means the
    /// BoxRunner subprocess died or stopped answering, and the caller should restart it.
    fn run(&mut self, classes: &[(String, Vec<u8>)], box_class: &str) -> std::io::Result<String> {
        // Write: [u32 n][for each: u16 name_len, name, u32 data_len, data][u16 box_len, box_name]
        let n = classes.len() as u32;
        self.stdin.write_all(&n.to_be_bytes())?;
        for (name, data) in classes {
            let nl = name.len() as u16;
            self.stdin.write_all(&nl.to_be_bytes())?;
            self.stdin.write_all(name.as_bytes())?;
            let dl = data.len() as u32;
            self.stdin.write_all(&dl.to_be_bytes())?;
            self.stdin.write_all(data)?;
        }
        let bl = box_class.len() as u16;
        self.stdin.write_all(&bl.to_be_bytes())?;
        self.stdin.write_all(box_class.as_bytes())?;
        self.stdin.flush()?;

        // Read: [u32 result_len][result_bytes]
        // The JVM cancels box() at its own deadline. Wait 8s past that so a slow pipe
        // cannot surface a client timeout while the JVM is still inside its budget.
        let deadline =
            Instant::now() + Duration::from_millis(box_case_timeout_ms().saturating_add(8_000));
        let fd = self.stdout.as_raw_fd();
        let mut len_buf = [0u8; 4];
        read_exact_deadline(fd, &mut len_buf, deadline)?;
        let rlen = u32::from_be_bytes(len_buf) as usize;
        let mut result = vec![0u8; rlen];
        read_exact_deadline(fd, &mut result, deadline)?;
        Ok(String::from_utf8_lossy(&result).into_owned())
    }
}

/// Milliseconds `BoxRunner` waits for one `box()` call: `KRUSTY_BOX_CASE_TIMEOUT_MS`, or the shared
/// hang limit, but never more than half of the pass's own `KRUSTY_CONFORMANCE_TIMEOUT_SECONDS`, so a
/// hung case is reported before the pass is killed. The value is compiled into that run's runner.
fn box_case_timeout_ms_from(raw: Option<&str>, pass_budget_seconds: Option<&str>) -> u64 {
    let pass_budget = common::timeout_ms_from(
        "KRUSTY_CONFORMANCE_TIMEOUT_SECONDS",
        pass_budget_seconds,
        600,
    );
    let default = pass_budget
        .saturating_mul(500)
        .min(common::BOX_HANG_LIMIT_MS);
    common::timeout_ms_from("KRUSTY_BOX_CASE_TIMEOUT_MS", raw, default)
}

fn box_case_timeout_ms() -> u64 {
    box_case_timeout_ms_from(
        std::env::var("KRUSTY_BOX_CASE_TIMEOUT_MS").ok().as_deref(),
        std::env::var("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS")
            .ok()
            .as_deref(),
    )
}

fn box_runner_source(timeout_ms: u64) -> String {
    BOX_RUNNER_SRC.replace("__TIMEOUT_MS__", &timeout_ms.to_string())
}

#[test]
fn box_case_timeout_is_the_hang_limit_within_the_pass_budget_unless_overridden() {
    assert_eq!(box_case_timeout_ms_from(None, None), 300_000);
    assert_eq!(box_case_timeout_ms_from(Some(""), Some("2400")), 300_000);
    assert_eq!(box_case_timeout_ms_from(Some("  "), Some("120")), 60_000);
    assert_eq!(box_case_timeout_ms_from(Some("8000"), None), 8_000);
    assert_eq!(box_case_timeout_ms_from(Some("1"), Some("120")), 1);
    assert_eq!(
        box_case_timeout_ms_from(Some("4294967295"), None),
        u64::from(u32::MAX)
    );
}

#[test]
fn box_case_timeout_rejects_values_that_are_not_positive_integers() {
    for raw in [
        "0",
        "nope",
        "-5",
        "8_000",
        "4294967296",
        "9223372036854775807",
        "18446744073709551615",
    ] {
        let panicked =
            std::panic::catch_unwind(|| box_case_timeout_ms_from(Some(raw), None)).is_err();
        assert!(panicked, "{raw}");
    }
}

/// Compile and run BoxRunner.java once, return path to the directory with BoxRunner.class.
fn setup_runner(java_home: &str, _work: &Path) -> PathBuf {
    // Cache the compiled runner in a stable location keyed by the source hash — BoxRunner.java is
    // static for one deadline, so javac runs once across all test runs, not every invocation
    // (~1.8s saved per run).
    let runner_src = box_runner_source(box_case_timeout_ms());
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in runner_src.bytes() {
        hash = (hash ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let runner_dir = Path::new(krusty::toolchain::checkout_root())
        .join(format!("target/box_runner_{hash:016x}"));
    if runner_dir.join("BoxRunner.class").is_file() {
        return runner_dir; // already compiled
    }
    fs::create_dir_all(&runner_dir).unwrap();
    let src_path = runner_dir.join("BoxRunner.java");
    fs::write(&src_path, &runner_src).unwrap();
    let javac = format!("{java_home}/bin/javac");
    let out = Command::new(&javac)
        .args([
            "-source",
            "8",
            "-target",
            "8",
            "-d",
            runner_dir.to_str().unwrap(),
        ])
        .arg(&src_path)
        .output()
        .expect("javac failed to launch");
    if !out.status.success() {
        panic!(
            "BoxRunner.java compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    runner_dir
}

#[test]
fn count_reports_have_stable_machine_format() {
    use super::common::conformance_report::count_report;

    // Percentages round down: only equal counts may display 100.0%.
    assert_eq!(count_report(3064, 7352), "41.6 3064 7352\n");
    assert_eq!(count_report(24811524, 47290709), "52.4 24811524 47290709\n");
    assert_eq!(count_report(3145, 3146), "99.9 3145 3146\n");
    assert_eq!(count_report(7, 7), "100.0 7 7\n");
    assert_eq!(count_report(0, 0), "0.0 0 0\n");
}

/// Base frame of a folded stack: the sampled thread's name, or its id when it has none.
fn profile_thread_label(name: &str, id: u64) -> String {
    if name.is_empty() {
        id.to_string()
    } else {
        name.to_string()
    }
}

/// One inferno-folded line: `thread;root;…;leaf count`. `leaf_first` is the sampled stack in
/// backtrace order (innermost frame first), which the line reverses into root-first order.
fn profile_folded_line(thread_label: &str, leaf_first: &[&str], count: isize) -> String {
    let mut line = String::from(thread_label);
    for name in leaf_first.iter().rev() {
        line.push(';');
        line.push_str(name);
    }
    line.push(' ');
    line.push_str(&count.to_string());
    line
}

#[test]
fn profile_folds_stacks_root_first() {
    assert_eq!(
        profile_folded_line("worker", &["leaf", "middle", "root"], 12),
        "worker;root;middle;leaf 12"
    );
    // A stack sampled with no resolvable frame still carries its thread and count.
    assert_eq!(profile_folded_line("7", &[], 3), "7 3");
    assert_eq!(profile_thread_label("", 42), "42");
    assert_eq!(profile_thread_label("worker", 42), "worker");
}

/// Symbolize the sampled profile, write `target/flamegraph.svg`, and print the hotspot table.
///
/// pprof's own `report().build()` resolves and demangles every frame of every distinct stack. A
/// full-corpus profile holds ~10^5 distinct stacks over only a few thousand distinct instruction
/// pointers, so that is ~10^7 single-threaded symbol lookups — many minutes, well past the harness
/// deadline, which kills the run and leaves a 0-byte SVG behind. Resolve each instruction pointer
/// once into a memo and fold the stacks out of that instead.
fn write_flamegraph(guard: &pprof::ProfilerGuard<'_>) {
    /// One instruction pointer's symbols: several when the compiler inlined into it.
    struct Resolved {
        /// Demangled names, innermost inlined frame first.
        names: Vec<String>,
        /// pprof's own sampling handler; it and the frame below it are not part of the workload.
        signal_handler: bool,
    }

    // Drop any SVG an earlier run left behind before doing anything that can bail out, so a run that
    // writes no flamegraph cannot leave a stale one to be read as this run's profile.
    let path = Path::new(krusty::toolchain::checkout_root()).join("target/flamegraph.svg");
    let _ = std::fs::remove_file(&path);

    let report = match guard.report().build_unresolved() {
        Ok(report) => report,
        Err(e) => {
            eprintln!("profiler: could not read the sampled profile: {e}");
            return;
        }
    };

    let t0 = Instant::now();
    let mut memo: std::collections::HashMap<usize, Resolved> = std::collections::HashMap::new();
    for frames in report.data.keys() {
        for frame in &frames.frames {
            let ip = frame.ip() as usize;
            if memo.contains_key(&ip) {
                continue;
            }
            let mut names: Vec<String> = Vec::new();
            backtrace::resolve_frame(frame, |symbol| {
                // `{:#}` demangles and drops the trailing `::h<hash>`, so one function reached from
                // different stacks folds into a single flamegraph frame.
                names.push(match symbol.name() {
                    Some(name) => format!("{name:#}"),
                    None => "unknown".to_string(),
                });
            });
            let signal_handler = names
                .iter()
                // macOS prepends an underscore even to `#[no_mangle]` symbols.
                .any(|n| n == "perf_signal_handler" || n == "_perf_signal_handler");
            memo.insert(
                ip,
                Resolved {
                    names,
                    signal_handler,
                },
            );
        }
    }
    let symbolize_ms = t0.elapsed().as_millis();

    let mut folded: Vec<String> = Vec::with_capacity(report.data.len());
    let mut leaf: std::collections::HashMap<&str, isize> = std::collections::HashMap::new();
    let mut total: isize = 0;
    for (frames, count) in &report.data {
        total += *count;
        let mut stack: Vec<&str> = Vec::new();
        let mut frame_iter = frames.frames.iter();
        while let Some(frame) = frame_iter.next() {
            let Some(resolved) = memo.get(&(frame.ip() as usize)) else {
                continue;
            };
            if resolved.signal_handler {
                frame_iter.next();
                continue;
            }
            stack.extend(resolved.names.iter().map(String::as_str));
        }
        // Terminal-readable hotspots: aggregate samples by the innermost krusty frame. The raw leaf
        // is usually the sampling/backtrace/thread trampoline; the SVG keeps the full stack.
        if let Some(name) = stack
            .iter()
            .find(|n| n.starts_with("krusty::") || n.starts_with("<krusty::"))
        {
            *leaf.entry(name).or_default() += *count;
        }
        let thread = String::from_utf8_lossy(&frames.thread_name[..frames.thread_name_length]);
        folded.push(profile_folded_line(
            &profile_thread_label(&thread, frames.thread_id),
            &stack,
            *count,
        ));
    }

    if folded.is_empty() {
        eprintln!("profiler: no samples collected, no flamegraph written");
        return;
    }
    match std::fs::File::create(&path) {
        Ok(f) => {
            let mut options = pprof::flamegraph::Options::default();
            match pprof::flamegraph::from_lines(
                &mut options,
                folded.iter().map(|s| s.as_str()),
                f,
            ) {
                Ok(()) => eprintln!(
                    "flamegraph written to {} ({} stacks over {} addresses, symbolized in {symbolize_ms}ms)",
                    path.display(),
                    folded.len(),
                    memo.len()
                ),
                Err(e) => eprintln!("profiler: flamegraph write failed: {e}"),
            }
        }
        Err(e) => eprintln!("profiler: cannot create {}: {e}", path.display()),
    }

    let mut v: Vec<_> = leaf.into_iter().collect();
    v.sort_by_key(|frame| std::cmp::Reverse(frame.1));
    eprintln!("--- profiler: top krusty frames ({total} samples) ---");
    for (name, c) in v.into_iter().take(25) {
        eprintln!("  {:>5.1}%  {name}", 100.0 * c as f64 / total.max(1) as f64);
    }
}

#[test]
fn a_single_file_marker_compiles_under_its_declared_stem() {
    let classes = compile_multifile(
        "// FILE: declared.kt\nfun box(): String = \"OK\"\n",
        "fallback",
        &[],
        None,
    )
    .expect("a named Kotlin block is a complete compilation unit");

    assert_eq!(find_box_class(&classes).as_deref(), Some("DeclaredKt"));
}

/// The repository-owned regression for folded common sources must enter through the same
/// `// MODULE:` path as the box corpus. That path alone turns `ModuleUnit.common_file_count` into
/// the dependency-first `SourceInput::common()` prefix.
#[test]
fn folded_common_optional_expectation_uses_module_harness() {
    const COMMON: &str = "package folded\n\
class Registry {\n\
    companion object {\n\
        @kotlin.js.JsStatic\n\
        fun value(): String = \"OK\"\n\
    }\n\
}\n";
    const PLATFORM: &str = "package folded\n\
fun box(): String = Registry.value()\n";
    // The text before the first `// MODULE:` is part of the first module's first file.
    const LEADING: &str = "// WITH_STDLIB\n// LANGUAGE: +MultiPlatformProjects\n";
    let source = format!(
        "{LEADING}\
         // MODULE: common\n\
         // FILE: Common.kt\n\
         {COMMON}\
         // MODULE: platform()()(common)\n\
         // FILE: Platform.kt\n\
         {PLATFORM}"
    );
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let classpath = common::classpath_jars_for(&source);
    let classes = compile_module_test(&source, &classpath, Some(jdk.as_path()), &|_| {})
        .expect("the folded common source compiles through the module harness");
    let box_class = classes
        .box_class()
        .expect("the platform source emits box()");
    let classes: Vec<_> = classes
        .flat
        .into_iter()
        .filter(|(_, bytes)| bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]))
        .collect();

    // kotlinc's test infrastructure compiles the partitioned files, which keep the test data's
    // line numbers, so the reference compiles the same unit the module harness compiled.
    let modules = split_modules(&source).expect("the fixture declares two modules");
    let units = krusty::conformance::module_units(&modules);
    let [unit] = units.as_slice() else {
        panic!("the folded common module compiles into the platform unit: {units:?}");
    };
    assert_eq!(
        unit.common_file_count, 1,
        "Common.kt is the folded common source"
    );
    let reference_root = common::scratch_dir().expect("allocate reference source-set directory");
    let reference_output = reference_root.join("classes");
    let mut arguments = vec![
        "-d".to_string(),
        reference_output.to_string_lossy().into_owned(),
        "-module-name".to_string(),
        unit.name.clone(),
        "-Xmulti-platform".to_string(),
    ];
    let mut paths = Vec::new();
    for (index, (name, text)) in unit.files.iter().enumerate() {
        let path = reference_root.join(format!("{name}.kt"));
        fs::write(&path, text).expect("write reference source");
        if index < unit.common_file_count {
            arguments.push(format!("-Xcommon-sources={}", path.to_string_lossy()));
        }
        paths.push(path.to_string_lossy().into_owned());
    }
    arguments.extend(paths);
    let (reference_status, reference_diagnostics) =
        common::kotlinc_compile(&arguments).expect("reference compiler is provisioned");
    assert_eq!(
        reference_status, 0,
        "kotlinc rejected the folded source-set fixture: {reference_diagnostics}"
    );
    let reference = super::box_reference_classes::read_class_tree(&reference_output)
        .expect("read reference classes");
    let _ = fs::remove_dir_all(reference_root);
    assert_eq!(
        compare_class_sets(&classes, &reference),
        Ok(()),
        "the module-harness output must be byte-identical to kotlinc"
    );

    assert_eq!(
        common::run_box(&classes, &box_class, std::slice::from_ref(&stdlib)),
        Some("OK".to_string())
    );
}

/// `Box.of<Int>(1)` is a Java method's type variable bound to a primitive. That argument is the
/// boxed platform type, so the call is `Box<Int!>!` and is assignable to `Box<Int?>`.
#[test]
fn jvm_calls_a_constructor_with_actualized_unsigned_parameters() {
    let source =
        include_str!("box_regressions/multimodule/unsignedConstructorAcrossFragmentFiles.kt");
    let classpath = common::classpath_jars_for(source);
    let jdk = common::jdk_modules();
    let mut language = krusty::language_settings::LanguageSettings::from_environment();
    language.features = krusty::features::LangFeatures::from_source_in_environment(source);
    let classes = super::box_lane::with_source_fragments(source, |inputs| {
        let stems = inputs
            .iter()
            .map(|input| {
                input
                    .file_stem
                    .expect("a corpus file has a stem")
                    .to_owned()
            })
            .collect::<Vec<_>>();
        common::source_set_compile::compile_inputs(
            inputs,
            &stems,
            &classpath,
            Some(jdk.as_path()),
            None,
            None,
            &language,
        )
    })
    .expect("the shared program compiles");
    let box_class = find_box_class(&classes).expect("the shared program defines box()");
    assert_eq!(
        common::run_box(&classes, &box_class, &classpath).as_deref(),
        Some("OK")
    );
}

#[test]
fn default_setter_lines_match_the_written_property_type() {
    assert_plugin_case_matches_kotlinc(
        include_str!("box_regressions/defaultSetterTypeLines.kt"),
        "defaultSetterTypeLines",
    );
}

#[test]
fn local_operator_receiver_assertions_are_byte_identical() {
    let source = krusty::conformance::prepare_test_source(
        include_str!("box_regressions/localOperatorReceiverAssertions.kt"),
        krusty::conformance::TestTarget::Jvm,
    );
    let stem = "localOperatorReceiverAssertions";
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, stem, &classpath, Some(jdk.as_path()), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty rejected the box: {failure:?}"));
    let reference = box_reference_classes::checked_prepared_box(&source, stem)
        .unwrap_or_else(|error| panic!("kotlinc oracle: {error}"));
    assert_eq!(
        compare_qualified_class_sets(
            &compiled.qualified(),
            &box_byte_score::qualified_from_reference(&reference),
        ),
        Ok(()),
    );
    let box_class = compiled
        .box_class()
        .expect("the shared program emits box()");
    assert_eq!(
        common::run_box(&compiled.flat, &box_class, &classpath).as_deref(),
        Some("OK"),
    );
}

#[test]
fn java_explicit_primitive_type_argument_box_is_byte_identical() {
    let path = Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/javaExplicitPrimitiveTypeArgument.kt");
    let source = fs::read_to_string(&path).expect("read the owned box");
    let source =
        krusty::conformance::prepare_test_source(&source, krusty::conformance::TestTarget::Jvm);
    let stem = "javaExplicitPrimitiveTypeArgument";
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, stem, &classpath, Some(jdk.as_path()), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty rejected the box: {failure:?}"));
    let reference = box_reference_classes::checked_prepared_box(&source, stem)
        .unwrap_or_else(|error| panic!("kotlinc oracle: {error}"));
    let krusty_classes = compiled.qualified();
    let reference_classes = box_byte_score::qualified_from_reference(&reference);
    if let Err(error) = compare_qualified_class_sets(&krusty_classes, &reference_classes) {
        let dump = Path::new("/tmp/java-primitive-box-diff");
        let _ = dump_class_sets(dump, stem, &source, &krusty_classes, &reference_classes);
        panic!("{error} (classes dumped to {})", dump.display());
    }
    let box_class = compiled.box_class().expect("the box emits box()");
    assert_eq!(
        common::run_box(&compiled.flat, &box_class, &classpath),
        Some("OK".to_string())
    );
}

/// `Optional.ofNullable` of a nullable reference is `Optional<T>`. The value's nullability stays
/// on the parameter, so both a `String?` and `null` satisfy `Optional<String>`.
#[test]
fn java_optional_of_nullable_box_is_byte_identical() {
    let path = Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/javaOptionalOfNullable.kt");
    let source = fs::read_to_string(&path).expect("read the owned box");
    let source =
        krusty::conformance::prepare_test_source(&source, krusty::conformance::TestTarget::Jvm);
    let stem = "javaOptionalOfNullable";
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, stem, &classpath, Some(jdk.as_path()), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty rejected the box: {failure:?}"));
    let reference = box_reference_classes::checked_prepared_box(&source, stem)
        .unwrap_or_else(|error| panic!("kotlinc oracle: {error}"));
    let krusty_classes = compiled.qualified();
    let reference_classes = box_byte_score::qualified_from_reference(&reference);
    compare_qualified_class_sets(&krusty_classes, &reference_classes)
        .unwrap_or_else(|error| panic!("{error}"));
    let box_class = compiled.box_class().expect("the box emits box()");
    assert_eq!(
        common::run_box(&compiled.flat, &box_class, &classpath),
        Some("OK".to_string())
    );
}

/// A Java SAM constructor may name the non-null form of a nullable parameter. `accept` still
/// receives that value.
#[test]
fn java_sam_nullable_parameter_box_is_byte_identical() {
    let path = Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/javaSamNullableParameter.kt");
    let source = fs::read_to_string(&path).expect("read the owned box");
    let source =
        krusty::conformance::prepare_test_source(&source, krusty::conformance::TestTarget::Jvm);
    let stem = "javaSamNullableParameter";
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, stem, &classpath, Some(jdk.as_path()), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty rejected the box: {failure:?}"));
    let reference = box_reference_classes::checked_prepared_box(&source, stem)
        .unwrap_or_else(|error| panic!("kotlinc oracle: {error}"));
    let krusty_classes = compiled.qualified();
    let reference_classes = box_byte_score::qualified_from_reference(&reference);
    compare_qualified_class_sets(&krusty_classes, &reference_classes)
        .unwrap_or_else(|error| panic!("{error}"));
    let box_class = compiled.box_class().expect("the box emits box()");
    assert_eq!(
        common::run_box(&compiled.flat, &box_class, &classpath),
        Some("OK".to_string())
    );
}

/// `completedFuture(null)` expected as `Future<String?>` uses that type argument. The null has no
/// type of its own, so the call is not `CompletableFuture<Nothing?>`.
#[test]
fn java_null_argument_expected_type_box_is_byte_identical() {
    let path = Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/javaNullArgumentExpectedType.kt");
    let source = fs::read_to_string(&path).expect("read the owned box");
    let source =
        krusty::conformance::prepare_test_source(&source, krusty::conformance::TestTarget::Jvm);
    let stem = "javaNullArgumentExpectedType";
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, stem, &classpath, Some(jdk.as_path()), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty rejected the box: {failure:?}"));
    let reference = box_reference_classes::checked_prepared_box(&source, stem)
        .unwrap_or_else(|error| panic!("kotlinc oracle: {error}"));
    let krusty_classes = compiled.qualified();
    let reference_classes = box_byte_score::qualified_from_reference(&reference);
    compare_qualified_class_sets(&krusty_classes, &reference_classes)
        .unwrap_or_else(|error| panic!("{error}"));
    let box_class = compiled.box_class().expect("the box emits box()");
    assert_eq!(
        common::run_box(&compiled.flat, &box_class, &classpath),
        Some("OK".to_string())
    );
}

/// The shared atomicfu regression's JVM classes are kotlinc's and its atomicfu plugin's, byte for
/// byte.
#[test]
fn atomicfu_field_updaters_are_byte_identical_to_kotlinc() {
    assert_plugin_case_matches_kotlinc(
        include_str!("box_regressions/atomicfu/fieldUpdaters.kt"),
        "fieldUpdaters",
    );
}

/// The shared atomic-array regression's JVM classes are kotlinc's and its atomicfu plugin's, byte
/// for byte: `java.util.concurrent.atomic` arrays, their getters, and the element operations, update
/// functions and extension calls that use them.
#[test]
fn atomicfu_atomic_arrays_are_byte_identical_to_kotlinc() {
    assert_plugin_case_matches_kotlinc(
        include_str!("box_regressions/atomicfu/atomicArrays.kt"),
        "atomicArrays",
    );
}

/// The shared delegated-atomic regression's JVM classes are kotlinc's and its atomicfu plugin's,
/// byte for byte: a property delegated to an atomic is the atomic's volatile field.
#[test]
fn atomicfu_delegated_property_is_byte_identical_to_kotlinc() {
    assert_plugin_case_matches_kotlinc(
        include_str!("box_regressions/multimodule/atomicfuDependencyDelegatedProperty.kt"),
        "atomicfuDependencyDelegatedProperty",
    );
}

/// Each Compose fixture, JVM-only and so outside the portable box regressions, compiles to exactly
/// the classes the reference compiler and its Compose plugin emit, byte for byte, and both builds
/// pass its `box()`, which composes and recomposes the transformed functions through a recording
/// composer.
#[test]
fn compose_restartable_functions_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("restartableFunctions");
}

#[test]
fn compose_hidden_class_annotation_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("hiddenClassAnnotation");
}

#[test]
fn compose_if_branches_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("ifBranches");
}

#[test]
fn compose_tracked_parameters_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("trackedParameters");
}

#[test]
fn compose_cross_file_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("crossFileCalls");
}

#[test]
fn compose_result_functions_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("resultFunctions");
}

#[test]
fn compose_result_callbacks_preserve_the_compiled_abi_and_trace_order() {
    let stem = "resultCallbackParameters";
    let source = krusty::conformance::prepare_test_source(
        include_str!("fixtures/compose/resultCallbackParameters.kt"),
        krusty::conformance::TestTarget::Jvm,
    );
    box_reference_classes::checked_prepared_box(&source, stem)
        .expect("the reference compiler compiles the ABI fixture and its box() returns OK");
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, stem, &classpath, Some(jdk.as_path()), &|_| {})
        .expect("krusty compiles the ABI fixture");
    let box_class = find_box_class(&compiled.flat).expect("the fixture emits box()");
    assert_eq!(
        common::run_box(&compiled.flat, &box_class, &classpath).as_deref(),
        Some("OK"),
    );
}

#[test]
fn compose_result_callbacks_reject_value_escapes_and_unplanned_invocations() {
    let source = r#"// WITH_STDLIB
// WITH_COMPOSE
import androidx.compose.runtime.Composable

@Composable
fun returnValue(callback: @Composable () -> String): Any = callback

@Composable
fun alias(callback: @Composable () -> String): String {
    val local = callback
    return local()
}

private fun ordinary(value: Any): Any = value

@Composable
fun passValue(callback: @Composable () -> String): Any = ordinary(callback)

@Composable
fun branch(flag: Boolean, callback: @Composable () -> String): String =
    if (flag) callback() else "skipped"
"#;
    let source =
        krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm);
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let Err(CompileFailure::Rejected { errors, .. }) = compile_box_case(
        &source,
        "resultCallbackUses",
        &classpath,
        Some(jdk.as_path()),
        &|_| {},
    ) else {
        panic!("the Compose transform rejects unsupported uses of a result callback");
    };
    let value_escape = "krusty's Compose compiler plugin does not support a composable lambda \
        parameter used other than by calling it or passing it to a composable lambda parameter yet; \
        compile this module with kotlinc";
    let unplanned_invocation = "krusty's Compose compiler plugin does not support a composable \
        callback invocation outside a supported expression yet; compile this module with kotlinc";
    assert_eq!(
        errors,
        [
            value_escape,
            value_escape,
            value_escape,
            unplanned_invocation
        ]
    );
}

#[test]
fn compose_result_callbacks_reject_source_arguments() {
    let source = r#"// WITH_STDLIB
// WITH_COMPOSE
import androidx.compose.runtime.Composable

@Composable
fun evaluate(block: @Composable () -> String): String = block()

@Composable
fun decorate(prefix: String, block: @Composable (Int) -> String): String = prefix + block(7)

@Composable
fun screen() {
    evaluate { "first" }
    decorate("prefix:") { "second$it" }
}
"#;
    let source =
        krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm);
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let Err(CompileFailure::Rejected { errors, .. }) = compile_box_case(
        &source,
        "resultCallbackSourceArguments",
        &classpath,
        Some(jdk.as_path()),
        &|_| {},
    ) else {
        panic!("the Compose transform rejects a source argument for a result callback");
    };
    let source_argument =
        "krusty's Compose compiler plugin does not support a source argument for \
        a composable callback with a result yet; compile this module with kotlinc";
    let lambda = "krusty's Compose compiler plugin does not support a lambda in a composable \
        function yet; compile this module with kotlinc";
    assert_eq!(errors, [lambda, source_argument, source_argument]);
}

#[test]
fn compose_default_arguments_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("defaultArguments");
}

#[test]
fn compose_computed_defaults_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("computedDefaults");
}

#[test]
fn compose_lambda_parameters_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("lambdaParameters");
}

#[test]
fn compose_lambda_applier_schemes_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("lambdaSchemes");
}

#[test]
fn compose_singleton_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("singletonLambdas");
}

#[test]
fn compose_remembered_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("rememberedLambdas");
}

#[test]
fn compose_library_property_reads_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryPropertyReads");
}

#[test]
fn compose_library_member_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryMemberCalls");
}

#[test]
fn compose_remember_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("rememberCall");
}

#[test]
fn compose_state_concatenation_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("stateConcatenation");
}

#[test]
fn compose_class_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("classStability");
}

#[test]
fn compose_class_stability_keeps_java_origin_apart_from_mapped_builtins() {
    assert_compose_fixture_matches_kotlinc("classStabilityJavaOrigin");
}

#[test]
fn compose_runtime_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("runtimeStability");
}

#[test]
fn compose_generic_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("genericStability");
}

#[test]
fn compose_returned_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("returnedLambdas");
}

#[test]
fn compose_chosen_returned_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("chosenReturnedLambdas");
}

#[test]
fn compose_value_class_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("valueClassStability");
}

#[test]
fn compose_library_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryCalls");
}

#[test]
fn compose_library_default_arguments_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryDefaultArguments");
}

#[test]
fn compose_inferred_parameter_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("inferredStability");
}

#[test]
fn compose_runtime_parameter_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("runtimeParameterStability");
}

#[test]
fn compose_library_calls_with_many_parameters_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryManyParameters");
}

#[test]
fn compose_qualified_library_call_names_its_selector_in_source_information() {
    assert_compose_fixture_matches_kotlinc("libraryDefaultArgumentsSized");
}

#[test]
fn compose_library_extension_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryExtensionCalls");
}

#[test]
fn compose_file_extension_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("fileExtensionCalls");
}

#[test]
fn compose_extension_receiver_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("extensionReceiverStability");
}

#[test]
fn compose_captured_locals_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("capturedLocals");
}

#[test]
fn compose_captured_local_read_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("capturedLocalRead");
}

#[test]
fn compose_receiver_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("receiverLambdas");
}

#[test]
fn compose_receiver_invoke_trivia_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("receiverInvokeTrivia");
}

#[test]
fn compose_library_receiver_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryReceiverLambdas");
}

#[test]
fn compose_function_type_parameters_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("functionTypeParameters");
}

#[test]
fn compose_library_lambda_parameters_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("libraryLambdaParameters");
}

#[test]
fn compose_unmemoized_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("unmemoizedLambdas");
}

#[test]
fn compose_overloaded_recomposition_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("overloadedRecompositionLambdas");
}

#[test]
fn compose_lambdas_in_plain_functions_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("lambdasInPlainFunctions");
}

#[test]
fn compose_captured_lambdas_in_plain_functions_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("capturedLambdasInPlainFunctions");
}

#[test]
fn compose_lambdas_in_member_functions_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("lambdasInMemberFunctions");
}

#[test]
fn compose_member_functions_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("memberFunctions");
}

#[test]
fn compose_abstract_members_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("abstractMembers");
}

#[test]
fn compose_member_call_stability_follows_tracked_order_like_kotlinc() {
    assert_compose_fixture_matches_kotlinc("memberRuntimeStability");
}

#[test]
fn compose_layout_calls_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("layoutCalls");
}

#[test]
fn compose_call_initializers_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("callInitializers");
}

#[test]
fn compose_call_arguments_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("callArguments");
}

#[test]
fn compose_calls_as_call_arguments_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("callsAsCallArguments");
}

#[test]
fn compose_stored_lambdas_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("storedLambdas");
}

#[test]
fn compose_root_package_keys_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("rootPackageKeys");
}

#[test]
fn compose_captured_call_arguments_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("capturedCallArguments");
}

#[test]
fn compose_initializer_stability_arguments_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("initializerStabilityArguments");
}

#[test]
fn compose_generic_class_members_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("genericClassMembers");
}

#[test]
fn compose_lambda_local_sharing_a_slot_with_an_owner_local_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("lambdaLocalSharingASlotWithAnOwnerLocal");
}

#[test]
fn compose_vararg_parameters_are_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("varargParameters");
}

#[test]
fn compose_generic_field_stability_is_byte_identical_to_kotlinc() {
    assert_compose_fixture_matches_kotlinc("genericFieldStability");
}

fn assert_compose_fixture_matches_kotlinc(stem: &str) {
    let path = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/compose")
        .join(format!("{stem}.kt"));
    let source = fs::read_to_string(&path).expect("read the Compose fixture");
    assert_plugin_case_matches_kotlinc(&source, stem);
}

/// A compiler plugin's case compiles to exactly the classes the reference compiler and that plugin
/// emit, byte for byte, and both builds pass its `box()`.
fn assert_plugin_case_matches_kotlinc(source: &str, stem: &str) {
    let source =
        krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm);
    let reference = box_reference_classes::checked_prepared_box(&source, stem)
        .expect("the reference compiler compiles the fixture and its box() returns OK");
    let classpath = common::classpath_jars_for(&source);
    let classes = krusty_classes_matching_reference(&source, stem, &classpath, &reference)
        .unwrap_or_else(|difference| panic!("{difference}"));
    let box_class = find_box_class(&classes).expect("the fixture emits box()");
    assert_eq!(
        common::run_box(&classes, &box_class, &classpath),
        Some("OK".to_string())
    );
}

/// Compile a case with krusty, every module its own, and require each module's classes to equal
/// the reference compiler's byte for byte. `Ok` carries all of krusty's class files; `Err` names the
/// first difference, or says krusty could not compile the case.
pub(super) fn krusty_classes_matching_reference(
    source: &str,
    stem: &str,
    classpath: &[PathBuf],
    reference: &box_reference_classes::ReferenceClasses,
) -> Result<KrustyClasses, String> {
    krusty_classes_against_reference(source, stem, classpath, reference)?
}

/// Every class file krusty wrote for a case, by its path.
pub(super) type KrustyClasses = Vec<(String, Vec<u8>)>;

/// [`krusty_classes_matching_reference`], keeping apart a case krusty cannot compile (the outer
/// `Err`) from classes that differ from the reference compiler's (the inner `Err`, which names the
/// first difference).
pub(super) fn krusty_classes_against_reference(
    source: &str,
    stem: &str,
    classpath: &[PathBuf],
    reference: &box_reference_classes::ReferenceClasses,
) -> Result<Result<KrustyClasses, String>, String> {
    let jdk = common::jdk_modules();
    // Every module is krusty's own: a library module is compiled before the modules using it.
    let compiled = if source.contains("// MODULE:") {
        compile_module_test(source, classpath, Some(jdk.as_path()), &|_| {})
    } else {
        compile_multifile(source, stem, classpath, Some(jdk.as_path()))
            .map(CompiledClasses::single_module)
    }
    .map_err(|failure| format!("krusty cannot compile the case: {failure:?}"))?;
    let class_file = |(_, bytes): &&(String, Vec<u8>)| bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
    for (module, range) in &compiled.module_ranges {
        let classes: Vec<_> = compiled.flat[range.clone()]
            .iter()
            .filter(class_file)
            .cloned()
            .collect();
        let Some(expected) = reference.module(module) else {
            return Ok(Err(format!(
                "the reference compiler emits no module {module}"
            )));
        };
        if let Err(difference) = compare_class_sets(&classes, expected) {
            return Ok(Err(format!("module {module}: {difference}")));
        }
    }
    Ok(Ok(compiled
        .flat
        .iter()
        .filter(class_file)
        .cloned()
        .collect()))
}

/// `(module, internal name)` of every class in one inventory.
type QualifiedClassNames = BTreeSet<(String, String)>;

/// Module-qualified class names of krusty's gate compile and of the reference inventory for one
/// case, or `None` when the reference compiler is not provisioned.
fn gate_and_reference_class_names(
    src: &str,
    stem: &str,
    jdk: krusty::conformance::BoxJdk<'_>,
) -> Option<(QualifiedClassNames, QualifiedClassNames)> {
    let classpath = common::classpath_jars_for(src);
    let krusty = compile_box_case(src, stem, &classpath, jdk.classpath_root(), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty must compile {stem}: {failure:?}"));
    let reference = match box_reference_classes::reference_compile(
        src,
        stem,
        &classpath,
        jdk,
        COROUTINE_HELPERS,
    ) {
        Ok(reference) => box_byte_score::qualified_from_reference(&reference),
        Err(error) if error == "kotlinc unavailable" => return None,
        Err(error) => panic!("reference compiler rejected {stem}: {error}"),
    };
    Some((
        krusty.qualified().into_keys().collect(),
        reference.into_keys().collect(),
    ))
}

/// Real corpus cases whose directive changes the emitted class population: class lambdas
/// (`functionNtoString`), class SAM wrappers (`sameWrapperClass2`), and no `$DefaultImpls`
/// (`kt46389_jvmDefault`). The reference inventory must be compiled under the same mode as the
/// gate's compile, so both sides list the same module-qualified classes.
#[test]
fn reference_inventories_follow_each_units_codegen_modes() {
    let Some(box_dir) = krusty::toolchain::box_corpus_dir() else {
        return;
    };
    if krusty::toolchain::kotlinc_path().is_none() {
        return;
    }
    let roots = krusty::conformance::BoxJdkRoots::new(
        krusty::toolchain::box_mock_jdk_rt_jar(&box_dir).unwrap_or_else(|error| panic!("{error}")),
        Some(Path::new(&common::java_home()).join("lib").join("modules")).filter(|p| p.is_file()),
    );
    for (case, mode_marker, emitted) in [
        (
            "functions/functionNtoString.kt",
            "FunctionNtoStringKt$box$1",
            true,
        ),
        (
            "sam/constructors/sameWrapperClass2.kt",
            "SameWrapperClass2Kt$sam$SAM$0",
            true,
        ),
        ("bridges/kt46389_jvmDefault.kt", "I$DefaultImpls", false),
    ] {
        let src = krusty::conformance::prepare_test_source(
            &fs::read_to_string(box_dir.join(case)).expect("read corpus case"),
            krusty::conformance::TestTarget::Jvm,
        );
        let stem = Path::new(case).file_stem().unwrap().to_str().unwrap();
        let Some((gate, reference)) =
            gate_and_reference_class_names(&src, stem, roots.select(&src))
        else {
            return;
        };
        assert_eq!(
            reference, gate,
            "{case}: reference and gate class inventories"
        );
        assert_eq!(
            reference.contains(&(
                box_reference_classes::MAIN_MODULE.to_string(),
                mode_marker.to_string()
            )),
            emitted,
            "{case}: whether {mode_marker} is emitted, in {reference:?}"
        );
    }
}

/// Two modules pinning different `JVM_DEFAULT_MODE`s each compile under their own: the library's
/// `no-compatibility` drops its `$DefaultImpls`, while the consumer keeps kotlinc's default holder.
#[test]
fn module_codegen_modes_stay_with_their_unit() {
    let src = "// MODULE: lib\n\
               // FILE: lib.kt\n\
               // JVM_DEFAULT_MODE: no-compatibility\n\
               interface Base { fun f(): String = \"O\" }\n\
               // MODULE: main(lib)\n\
               // FILE: main.kt\n\
               interface Derived : Base { fun g(): String = \"K\" }\n\
               class Impl : Derived\n\
               fun box(): String = Impl().f() + Impl().g()\n";
    let jdk = common::jdk_modules();
    let jdk = krusty::conformance::BoxJdk::Full {
        root: Some(jdk.as_path()),
    };
    let Some((gate, reference)) = gate_and_reference_class_names(src, "main", jdk) else {
        return;
    };
    let qualified = |module: &str, name: &str| (module.to_string(), name.to_string());
    assert_eq!(
        reference,
        BTreeSet::from([
            qualified("lib", "Base"),
            qualified("main", "Derived"),
            qualified("main", "Derived$DefaultImpls"),
            qualified("main", "Impl"),
            qualified("main", "MainKt"),
        ])
    );
    assert_eq!(gate, reference);
}

/// Modes written before the first `// MODULE:` are every module's, but a module that names
/// kotlinc's default (`INDY`, `enable`) keeps it: the library compiles its class lambdas, class SAM
/// wrappers and `$DefaultImpls` holder, the consumer its indy lambdas and default methods, and
/// krusty's classes match kotlinc's byte for byte.
#[test]
fn a_modules_explicit_default_mode_overrides_the_case_mode() {
    let source = "// LAMBDAS: CLASS\n\
                  // SAM_CONVERSIONS: CLASS\n\
                  // JVM_DEFAULT_MODE: disable\n\
                  // MODULE: lib\n\
                  // FILE: Lib.kt\n\
                  package modes\n\
                  \n\
                  fun interface Task { fun run(): String }\n\
                  interface Label { fun value(): String = \"OK\" }\n\
                  fun invoke(task: Task): String = task.run()\n\
                  \n\
                  // MODULE: main(lib)\n\
                  // LAMBDAS: INDY\n\
                  // SAM_CONVERSIONS: INDY\n\
                  // JVM_DEFAULT_MODE: enable\n\
                  // FILE: Main.kt\n\
                  import modes.*\n\
                  \n\
                  class Impl : Label\n\
                  fun box(): String {\n\
                  \x20   val f: () -> String = { Impl().value() }\n\
                  \x20   return invoke(Task { f() })\n\
                  }\n";
    let reference = box_reference_classes::checked_prepared_box(source, "main")
        .expect("the reference compiler compiles the case and its box() returns OK");
    let classpath = common::classpath_jars_for(source);
    let jdk = common::jdk_modules();
    let compiled = compile_module_test(source, &classpath, Some(jdk.as_path()), &|_| {})
        .expect("krusty compiles the case");
    let class_file = |(_, bytes): &&(String, Vec<u8>)| bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
    let mut names = BTreeSet::new();
    for (module, range) in &compiled.module_ranges {
        let classes: Vec<_> = compiled.flat[range.clone()]
            .iter()
            .filter(class_file)
            .cloned()
            .collect();
        names.extend(
            classes
                .iter()
                .map(|(name, _)| (module.clone(), name.trim_end_matches(".class").to_string())),
        );
        let expected = reference
            .module(module)
            .unwrap_or_else(|| panic!("the reference compiler emits module {module}"));
        assert_eq!(
            compare_class_sets(&classes, expected),
            Ok(()),
            "module {module}"
        );
    }
    let qualified = |module: &str, name: &str| (module.to_string(), name.to_string());
    assert_eq!(
        names,
        BTreeSet::from([
            qualified("lib", "modes/Label"),
            qualified("lib", "modes/Label$DefaultImpls"),
            qualified("lib", "modes/LibKt"),
            qualified("lib", "modes/Task"),
            qualified("main", "Impl"),
            qualified("main", "MainKt"),
        ])
    );
}

#[test]
#[cfg(unix)]
fn peak_process_rss_is_observable() {
    assert!(
        peak_process_rss_kb().is_some_and(|rss| rss > 0),
        "the memory profiler must not silently report zero RSS on a supported host"
    );
}

#[test]
fn kotlin_codegen_box_conformance() {
    eprintln!("box setup: discover corpus");
    let box_dir = discover_box_dir();
    eprintln!("box setup: corpus={}", box_dir.display());
    let java_home = env("KRUSTY_REF_JAVA_HOME")
        .or_else(|| env("JAVA_HOME"))
        .expect("box conformance requires KRUSTY_REF_JAVA_HOME or JAVA_HOME");
    let java = format!("{java_home}/bin/java");
    // The JDK bootclasspath as an explicit `-classpath` entry, selected per test like JetBrains'
    // runner: the corpus checkout's mock `rt.jar` unless the test declares `// FULL_JDK`, which
    // selects the running JDK's `lib/modules` jimage. Tests always run on the real JVM.
    let jdk_roots = krusty::conformance::BoxJdkRoots::new(
        krusty::toolchain::box_mock_jdk_rt_jar(&box_dir).unwrap_or_else(|error| panic!("{error}")),
        Some(Path::new(&java_home).join("lib").join("modules")).filter(|p| p.is_file()),
    )
    .with_jdk_homes(
        super::jdk_homes::available_jdks(&[11, 17, 21])
            .into_iter()
            .map(|(release, home)| (release as u16, home)),
    );
    // Locate a real kotlin-stdlib jar (drop-in `-classpath`), used for `// WITH_STDLIB` tests at
    // compile time and on the JVM at runtime. No bespoke env var.
    eprintln!("box setup: locate Kotlin runtime jars");
    let stdlib_jar = common::stdlib_jar();
    // Runtime classpath. kotlin-stdlib, kotlin-test, stdlib-jdk8, coroutines, annotations and the
    // Compose runtime stay on every runner. kotlin-reflect does not: `PropertyReference.getDelegate` upgrades to the
    // reflection implementation as soon as that jar is visible. `// WITH_REFLECT` tests get a
    // second per-thread JVM whose classpath is this one plus kotlin-reflect. The compile classpath
    // stays directive-exact either way.
    let reflect_jar = common::dist_jar("kotlin-reflect.jar")
        .or_else(|| common::find_jar("kotlin-reflect-", &["sources"]));
    let mut plain_jars = Vec::new();
    let mut reflect_jars = Vec::new();
    let mut add_runtime_jar = |jar: Option<PathBuf>, plain: bool| {
        let Some(jar) = jar else {
            return;
        };
        let text = jar.to_string_lossy().into_owned();
        if plain {
            plain_jars.push(text.clone());
        }
        reflect_jars.push(text);
    };
    add_runtime_jar(Some(stdlib_jar.clone()), true);
    add_runtime_jar(common::kotlin_test_jar(), true);
    add_runtime_jar(reflect_jar, false);
    add_runtime_jar(common::find_jar("kotlin-stdlib-jdk8", &[]), true);
    add_runtime_jar(common::find_jar("kotlinx-coroutines-core", &["jdk8"]), true);
    add_runtime_jar(common::find_jar("annotations-", &[]), true);
    // `// WITH_COMPOSE` cases run against the Compose runtime; no other case loads its classes.
    for jar in krusty::toolchain::compose_runtime_jars()
        .into_iter()
        .flatten()
    {
        add_runtime_jar(Some(jar), true);
    }
    // `// WITH_SERIALIZATION` cases run against the kotlinx.serialization runtime the plugin's
    // generated code calls.
    for jar in [
        krusty::toolchain::serialization_core_jar(),
        krusty::toolchain::serialization_json_jar(),
    ] {
        add_runtime_jar(jar, true);
    }
    let runtime_classpath = plain_jars.join(":");
    let reflect_runtime_classpath = reflect_jars.join(":");
    eprintln!("box setup: Kotlin runtime jars ready");
    let limit: usize = env("KRUSTY_BOX_LIMIT")
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let mut files = super::box_inventory::discover(&box_dir, krusty::conformance::TestTarget::Jvm)
        .unwrap_or_else(|error| panic!("{error}"));
    let corpus: BTreeSet<String> = files
        .iter()
        .map(|file| box_ratchet::corpus_key(&box_dir, file))
        .collect();
    let full_run = env("KRUSTY_BOX_ONLY").is_none() && limit == usize::MAX;
    // KRUSTY_BOX_ONLY: run only files whose path contains this substring — a focused single-test debug
    // loop (pair with a `trace`-feature build + KRUSTY_TRACE=<category>). Empty/unset runs the corpus.
    if let Some(only) = env("KRUSTY_BOX_ONLY") {
        files.retain(|f| f.to_string_lossy().contains(&only));
    }
    // KRUSTY_BOX_LIMIT caps the run for fast dev rounds. Sample evenly across the *sorted* corpus
    // (a stride) rather than truncating to the first N — the first N are all `annotations/…`, which
    // would hide coverage in every other package. A full (unset) run keeps the whole corpus.
    files = krusty::conformance::evenly_sample(files, limit);
    eprintln!("box setup: scheduled {} cases", files.len());

    let work = std::env::temp_dir().join(format!("krusty_box_{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();

    // Compile BoxRunner.java once.
    let runner_cp = setup_runner(&java_home, &work);
    let runner_cp_str = runner_cp.to_str().unwrap().to_string();
    eprintln!("box setup: JVM runner ready");

    // Build a thread pool with a large stack (8 MiB) so deeply-nested source files don't
    // overflow the default 2 MiB Rayon stack during recursive descent parsing/checking.
    let mut pb = rayon::ThreadPoolBuilder::new()
        // Generous worker stacks: the recursive-descent parser/lowering uses far more stack per frame in
        // an unoptimized (`--profile gate`) build than in `--release`, so a deeply nested test would
        // overflow an 8 MB stack. 64 MB keeps the fast-iteration profile robust.
        .stack_size(64 * 1024 * 1024);
    if let Some(n) = env("KRUSTY_TEST_THREADS").and_then(|v| v.parse::<usize>().ok()) {
        pb = pb.num_threads(n);
    }
    let pool = pb.build().unwrap();
    let n_threads = pool.current_num_threads();
    eprintln!("box setup: compiler pool ready ({n_threads} workers)");
    let runners: Vec<Mutex<ThreadRunners>> = (0..n_threads)
        .map(|_| {
            Mutex::new(ThreadRunners {
                runners: HashMap::new(),
            })
        })
        .collect();
    let completed = Arc::new(AtomicUsize::new(0));
    let recent_failures: Arc<Mutex<Vec<(PathBuf, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let active: Arc<Vec<Mutex<Option<ActiveBoxCase>>>> =
        Arc::new((0..n_threads).map(|_| Mutex::new(None)).collect());
    let progress_done = Arc::new(AtomicBool::new(false));
    let progress_thread = {
        let completed = completed.clone();
        let recent_failures = recent_failures.clone();
        let active = active.clone();
        let progress_done = progress_done.clone();
        let total = files.len();
        std::thread::spawn(move || {
            let started = Instant::now();
            eprintln!("box progress: 0/{total} (starting)");
            while !progress_done.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_secs(10));
                if progress_done.load(Ordering::Relaxed) {
                    break;
                }
                let elapsed = started.elapsed();
                let done = completed.load(Ordering::Relaxed);
                let rate = done as f64 / elapsed.as_secs_f64().max(0.001);
                let mut slow: Vec<ActiveBoxCase> = active
                    .iter()
                    .filter_map(|slot| slot.lock().unwrap().clone())
                    .filter(|case| case.since.elapsed() >= Duration::from_secs(2))
                    .collect();
                slow.sort_by_key(|case| std::cmp::Reverse(case.since.elapsed()));
                eprintln!(
                    "box progress: {done}/{total} in {:.1}s ({rate:.1} cases/s)",
                    elapsed.as_secs_f64()
                );
                for case in slow.into_iter().take(16) {
                    eprintln!(
                        "  active {:.1}s [{}] {}",
                        case.since.elapsed().as_secs_f64(),
                        case.phase,
                        case.path.display()
                    );
                }
                for (path, why) in recent_failures.lock().unwrap().iter().rev().take(8) {
                    eprintln!("  recent failure {}: {why}", path.display());
                }
            }
        })
    };

    // Phase timers (nanoseconds, accumulated across threads).
    let t_compile = AtomicU64::new(0);
    let t_jvm = AtomicU64::new(0);
    let t_closure = AtomicU64::new(0);
    let t_read = AtomicU64::new(0);
    let t_cpjars = AtomicU64::new(0);
    let t_total_start = std::time::Instant::now();

    // Optional sampling profiler → flamegraph SVG (KRUSTY_FLAMEGRAPH=1). Captures all rayon worker
    // threads via SIGPROF; off by default so normal runs aren't perturbed.
    let flame_guard = if env("KRUSTY_FLAMEGRAPH").is_some() {
        Some(
            pprof::ProfilerGuardBuilder::default()
                .frequency(997)
                .blocklist(&["libc", "libgcc", "pthread", "vdso"])
                .build()
                .expect("start profiler"),
        )
    } else {
        None
    };

    let no_run = env("KRUSTY_NO_RUN").is_some();
    let byte_diff_on = env("KRUSTY_BYTE_DIFF").is_some();
    // Byte-equality scoring reference-compiles every applicable case, so it is active only when a
    // score is actually wanted: a JVM byte report (`KRUSTY_JVM_BYTE_REPORT`, set by
    // `conformance-run.sh`), an opt-in byte diff, or a focused `KRUSTY_BOX_ONLY` inspection. A plain
    // full-suite box run, or one that asks only for the case report, stays a correctness-only gate
    // and never pays the reference-compile cost. `KRUSTY_NO_RUN` compiles without running `box()`,
    // so it never scores.
    let score_on = !no_run
        && (env("KRUSTY_JVM_BYTE_REPORT").is_some()
            || byte_diff_on
            || env("KRUSTY_BOX_ONLY").is_some());
    let class_dump = env("KRUSTY_CLASS_DUMP").map(PathBuf::from);
    let byte_diffs: Mutex<Vec<(PathBuf, ByteDiff)>> = Mutex::new(Vec::new());

    // Heap profiler (`--features dhat-heap`): its `Drop` at end of scope writes `dhat-heap.json` with
    // bytes-alive-at-peak by allocation call stack. Pair with `KRUSTY_NO_RUN=1` to profile the compiler
    // alone, and `KRUSTY_BOX_LIMIT` to keep the (instrumented, slower) run short.
    #[cfg(feature = "dhat-heap")]
    let _dhat = krusty::dhat::Profiler::new_heap();

    // Parallel phase: compile each test in-process, run in the per-thread JVM.
    let results: Vec<(PathBuf, TestResult, box_byte_score::CaseScore)> = pool.install(|| {
        files
            .par_iter()
            .map(|file| {
                let tid = rayon::current_thread_index().unwrap_or(0);
                mark_box_case_phase(&active, tid, file, "read");
                if env("KRUSTY_BOX_TRACE_CASES").is_some() {
                    eprintln!("box case {}", file.display());
                }
                let tc0 = std::time::Instant::now();
                let tr0 = std::time::Instant::now();
                let src = fs::read_to_string(file)
                    .unwrap_or_else(|error| panic!("reading box case {}: {error}", file.display()));
                // Apply the target- and feature-specific corpus placeholders before compilation.
                let src = krusty::conformance::prepare_test_source(
                    &src,
                    krusty::conformance::TestTarget::Jvm,
                );
                // A `boxModernJdk` case compiles against, and runs on, the JDK its directory names.
                let modern = super::box_inventory::codegen_relative(&box_dir, file)
                    .and_then(|relative| krusty::conformance::modern_jdk(&relative));
                let src = match modern {
                    Some(jdk) => krusty::conformance::with_default_directives(&src, jdk),
                    None => src,
                };
                t_read.fetch_add(tr0.elapsed().as_nanos() as u64, Ordering::Relaxed);
                let __ret = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let owned = super::box_inventory::owned(file);
                    assert!(
                        !owned || !no_run,
                        "owned box regressions require execution, not KRUSTY_NO_RUN"
                    );
                    let stem = file
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .unwrap_or("File")
                        .to_string();
                    // A program naming a key that fixes a JVM kotlinc defect has no `OK` from
                    // kotlinc to require; the box lane checks that the program without its keys
                    // fails as kotlinc does, and this lane that the fixed program answers `OK`.
                    let jvm_defect = owned
                        && krusty::kotlin_version::QuirkFixes::changes_answer_on(
                            &src,
                            krusty::kotlin_version::KotlincPlatform::Jvm,
                        );
                    let owned_reference = (owned && !jvm_defect).then(|| {
                        box_reference_classes::checked_prepared_box(&src, &stem)
                            .unwrap_or_else(|error| panic!("required JVM oracle: {error}"))
                    });
                    if !gate_applicable(&src, no_run) {
                        return (
                            file.clone(),
                            TestResult::NotApplicable {
                                excluded_by_target: !krusty::conformance::target_backend_applicable(
                                    &src,
                                    krusty::conformance::BACKENDS,
                                ),
                            },
                            box_byte_score::CaseScore::NotScored,
                        );
                    }
                    // Directive-exact compile classpath (WITH_STDLIB/WITH_REFLECT/STDLIB_JDK8/WITH_COROUTINES).
                    mark_box_case_phase(&active, tid, file, "classpath");
                    let tj0 = std::time::Instant::now();
                    let compile_cp = common::classpath_jars_for(&src);
                    t_cpjars.fetch_add(tj0.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    let owned_jdk = owned.then(common::jdk_modules);
                    let jdk = match (owned_jdk.as_deref(), modern) {
                        (Some(root), _) => krusty::conformance::BoxJdk::Full { root: Some(root) },
                        (None, Some(modern)) => jdk_roots
                            .for_release(modern.release)
                            .unwrap_or_else(|error| panic!("{}: {error}", file.display())),
                        (None, None) => jdk_roots.select(&src),
                    };
                    let modern_jdk_home =
                        modern.and_then(|_| jdk.home().map(|(home, _)| home.to_path_buf()));
                    let jdk_modules = jdk.classpath_root();

                    // A program naming a JVM quirk fix has no `OK` from kotlinc to require. It must
                    // still be kotlinc that fails, and krusty must fail the same way without the
                    // keys, so the fix is what makes the program answer `OK`.
                    if jvm_defect {
                        assert!(
                            box_reference_classes::checked_prepared_box(&src, &stem).is_err(),
                            "{stem} names a JVM quirk fix, but kotlinc answers OK"
                        );
                        let unfixed = compile_box_case(
                            &krusty::kotlin_version::QuirkFixes::without_test_directives(&src),
                            &stem,
                            &compile_cp,
                            jdk_modules,
                            &|_| {},
                        );
                        if let Ok(unfixed) = unfixed {
                            let entry = unfixed.box_class().unwrap_or_else(|| {
                                panic!("{stem}: the unfixed program emitted no box()")
                            });
                            assert_ne!(
                                common::run_box(&unfixed.flat, &entry, &compile_cp).as_deref(),
                                Some("OK"),
                                "{stem}: without its quirk keys krusty must fail as kotlinc does"
                            );
                        }
                    }

                    // Box outcome and krusty's module-qualified classes (`None` when krusty emitted
                    // nothing). The reference compile and scoring run after, so a failed box still
                    // scores against the reference denominator.
                    let (test_result, compiled) = (|| -> (TestResult, Option<CompiledClasses>) {
                        let t0 = std::time::Instant::now();
                        mark_box_case_phase(&active, tid, file, "compile");
                        let compiled =
                            compile_box_case(&src, &stem, &compile_cp, jdk_modules, &|phase| {
                                mark_box_case_phase(&active, tid, file, phase)
                            });
                        let compiled = match compiled {
                            Ok(c) if !c.flat.is_empty() => c,
                            rejected => {
                                match &rejected {
                                    Err(CompileFailure::Rejected { report, .. }) => {
                                        eprintln!("{report}")
                                    }
                                    Err(CompileFailure::CommandLineRefused(refusals)) => {
                                        eprintln!(
                                            "{}: command line refused: {}",
                                            file.display(),
                                            refusals.messages.join("; ")
                                        )
                                    }
                                    Err(CompileFailure::Harness(reason)) => {
                                        eprintln!("{}: {reason}", file.display())
                                    }
                                    Ok(_) => {}
                                }
                                return (
                                    TestResult::Fail(
                                        "compiler rejected the corpus case".to_string(),
                                    ),
                                    None,
                                );
                            }
                        };
                        t_compile.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
                        mark_box_case_phase(&active, tid, file, "post-compile");
                        if let Some(dump) = &class_dump {
                            if let Err(error) =
                                dump_compiled_classes(dump, &stem, &src, &compiled.flat)
                            {
                                return (
                                    TestResult::Fail(format!("failed to dump classes: {error}")),
                                    None,
                                );
                            }
                        }
                        let box_class = match compiled.box_class() {
                            Some(c) => c,
                            None => {
                                return (
                                    TestResult::Fail(
                                        "emitted classes contain no `box()` entry point"
                                            .to_string(),
                                    ),
                                    Some(compiled),
                                )
                            }
                        };

                        // KRUSTY_NO_RUN: compile + lower only (no JVM execution) — for profiling the
                        // front-end/codegen cost in isolation. A lowered file counts as Pass.
                        if no_run {
                            return (TestResult::Pass, Some(compiled));
                        }

                        // Execute in the per-thread persistent JVM. Reflection tests use the runner
                        // that can see kotlin-reflect; every other test uses the runner that cannot.
                        let wants_reflect = krusty::conformance::extra_libs(&src).reflect;
                        let classpath = if wants_reflect {
                            &reflect_runtime_classpath
                        } else {
                            &runtime_classpath
                        };
                        let mut guard = runners[tid].lock().unwrap();
                        let key = RunnerKey {
                            java_home: modern_jdk_home.clone(),
                            preview: krusty::conformance::needs_preview(&src),
                            reflect: wants_reflect,
                        };
                        let java = match &key.java_home {
                            Some(home) => format!("{}/bin/java", home.display()),
                            None => java.clone(),
                        };
                        let slot = guard.runners.remove(&key);
                        let mut slot = Some(slot.unwrap_or_else(|| {
                            BoxRunner::new(&java, key.preview, &runner_cp_str, classpath)
                        }));
                        let t1 = std::time::Instant::now();
                        mark_box_case_phase(&active, tid, file, "jvm");
                        let result = match slot.as_mut().unwrap().run(&compiled.flat, &box_class) {
                            Ok(r) => r,
                            Err(error) => {
                                // BoxRunner died (JVM crash/OOM); restart it for the next test.
                                slot = None;
                                format!("ERROR:BoxRunnerCrash: {error}")
                            }
                        };
                        if let Some(runner) = slot {
                            guard.runners.insert(key, runner);
                        }
                        t_jvm.fetch_add(t1.elapsed().as_nanos() as u64, Ordering::Relaxed);

                        if result == "OK" {
                            (TestResult::Pass, Some(compiled))
                        } else {
                            (TestResult::Fail(result), Some(compiled))
                        }
                    })();

                    // Reference-compile this exact topology once for both the byte diff and the
                    // byte-equality score. A passing box credits each class's equal leading bytes;
                    // a failed box scores zero against the reference denominator; a
                    // reference failure fails the run. `KRUSTY_NO_RUN` disables scoring but not an
                    // opt-in byte diff.
                    let reference = (score_on || byte_diff_on).then(|| {
                        mark_box_case_phase(&active, tid, file, "reference");
                        owned_reference
                            .clone()
                            .map(Ok)
                            .unwrap_or_else(|| {
                                box_reference_classes::reference_compile(
                                    &src,
                                    &stem,
                                    &compile_cp,
                                    jdk,
                                    COROUTINE_HELPERS,
                                )
                            })
                            .map(|reference| box_byte_score::qualified_from_reference(&reference))
                    });
                    // krusty reproduces kotlinc's bytes by default. A program that names a quirk fix
                    // compares the classes krusty emits without its keys, since the fixed classes
                    // are meant to differ from kotlinc's broken ones.
                    let unfixed = (jvm_defect && (score_on || byte_diff_on)).then(|| {
                        compile_box_case(
                            &krusty::kotlin_version::QuirkFixes::without_test_directives(&src),
                            &stem,
                            &compile_cp,
                            jdk_modules,
                            &|_| {},
                        )
                        .ok()
                    });
                    let byte_classes = if jvm_defect { unfixed.flatten() } else { None };
                    let byte_classes = if jvm_defect {
                        byte_classes.as_ref()
                    } else {
                        compiled.as_ref()
                    };
                    if let (true, Some(compiled), Some(reference)) =
                        (byte_diff_on, byte_classes, reference.as_ref())
                    {
                        let outcome = byte_diff_classes(
                            &src,
                            &stem,
                            &compiled.qualified(),
                            reference.as_ref().map_err(String::as_str),
                        );
                        byte_diffs.lock().unwrap().push((file.clone(), outcome));
                    }
                    let case_score = match reference.as_ref() {
                        Some(reference) if score_on => {
                            let box_passed = matches!(test_result, TestResult::Pass);
                            let krusty = byte_classes
                                .map(CompiledClasses::qualified)
                                .unwrap_or_default();
                            box_byte_score::score_case(
                                reference.as_ref().map_err(String::as_str),
                                box_passed,
                                &krusty,
                            )
                        }
                        _ => box_byte_score::CaseScore::NotScored,
                    };

                    (file.clone(), test_result, case_score)
                }))
                .unwrap_or_else(|panic| {
                    let message = panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("non-string panic payload");
                    // A caught compiler panic is a failed box, not a silently unscored applicable
                    // case: for a scoring run, reference-compile the applicable case and score zero
                    // matched bytes against the real reference `.class` sizes. Applicability is a pure
                    // directive scan over the source, so it cannot re-trigger the backend panic. The
                    // box outcome stays FAIL (carrying the panic diagnostics) for the manifest gate,
                    // and a reference-infrastructure failure still fails the run closed.
                    let case_score = if score_on {
                        if gate_applicable(&src, no_run) {
                            let stem = file
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("File")
                                .to_string();
                            let compile_cp = common::classpath_jars_for(&src);
                            let jdk = match modern {
                                Some(modern) => jdk_roots
                                    .for_release(modern.release)
                                    .unwrap_or_else(|error| panic!("{}: {error}", file.display())),
                                None => jdk_roots.select(&src),
                            };
                            let reference = box_reference_classes::reference_compile(
                                &src,
                                &stem,
                                &compile_cp,
                                jdk,
                                COROUTINE_HELPERS,
                            )
                            .map(|reference| box_byte_score::qualified_from_reference(&reference));
                            box_byte_score::score_case(
                                reference.as_ref().map_err(String::as_str),
                                false,
                                &box_byte_score::QualifiedClasses::new(),
                            )
                        } else {
                            box_byte_score::CaseScore::NotScored
                        }
                    } else {
                        box_byte_score::CaseScore::NotScored
                    };
                    (
                        file.clone(),
                        TestResult::Fail(format!("compiler panic: {message}")),
                        case_score,
                    )
                });
                t_closure.fetch_add(tc0.elapsed().as_nanos() as u64, Ordering::Relaxed);
                if let TestResult::Fail(why) = &__ret.1 {
                    let summary = why.lines().next().unwrap_or(why).to_string();
                    recent_failures
                        .lock()
                        .unwrap()
                        .push((file.clone(), summary));
                }
                *active[tid].lock().unwrap() = None;
                completed.fetch_add(1, Ordering::Relaxed);
                __ret
            })
            .collect()
    });
    progress_done.store(true, Ordering::Relaxed);
    progress_thread.thread().unpark();
    progress_thread.join().unwrap();

    // Peak-memory snapshot (KRUSTY_MEM_REPORT=1): process RSS after all compiles, the point where the
    // classpath caches are warmest. Confirms whether the per-thread LRU caps bound RSS. For a per-cache /
    // per-allocation-site breakdown, run this binary under `dhat`/`heaptrack` or call `Classpath::
    // cache_report()` from a focused profiling test.
    if env("KRUSTY_MEM_REPORT").is_some() {
        match peak_process_rss_kb() {
            Some(rss_kb) => eprintln!(
                "mem: peak process RSS = {:.1} MiB ({} threads)",
                rss_kb as f64 / 1024.0,
                n_threads,
            ),
            None => eprintln!("mem: peak process RSS unavailable ({} threads)", n_threads),
        }
    }
    // Cache hit-rate summary: whole-process efficiency of every classpath cache, for sizing the caps.
    // Emitted through the `cache` trace category (build `--features trace`, run `KRUSTY_TRACE=cache`);
    // a no-op otherwise, so it never touches the differential harness's stdout/stderr on a normal run.
    krusty::jvm::classpath::trace_cache_stats();

    // Emit the flamegraph (if profiling was on) before computing summaries.
    if let Some(g) = flame_guard {
        write_flamegraph(&g);
    }

    let total_ms = t_total_start.elapsed().as_millis();
    let compile_ms = t_compile.load(Ordering::Relaxed) / 1_000_000;
    let jvm_ms = t_jvm.load(Ordering::Relaxed) / 1_000_000;
    let lex_ms = T_LEX.load(Ordering::Relaxed) / 1_000_000;
    let parse_ms = T_PARSE.load(Ordering::Relaxed) / 1_000_000;
    let sigs_ms = T_SIGS.load(Ordering::Relaxed) / 1_000_000;
    let check_ms = T_CHECK.load(Ordering::Relaxed) / 1_000_000;
    let emit_ms = T_EMIT.load(Ordering::Relaxed) / 1_000_000;
    let closure_ms = t_closure.load(Ordering::Relaxed) / 1_000_000;
    let read_ms = t_read.load(Ordering::Relaxed) / 1_000_000;
    let cpjars_ms = t_cpjars.load(Ordering::Relaxed) / 1_000_000;
    eprintln!("timing (wall={total_ms}ms, thread-sum): closure={closure_ms}ms [read={read_ms}ms cpjars={cpjars_ms}ms compile={compile_ms}ms (lex={lex_ms} parse={parse_ms} sigs={sigs_ms} check={check_ms} emit={emit_ms}) jvm={jvm_ms}ms]");
    if score_on {
        eprintln!(
            "{}",
            box_reference_classes::reference_profile(
                box_reference_classes::reference_stats(),
                common::kotlinc_server::kotlinc_server_stats()
            )
        );
    }

    // Publish live kotlinc recordings before this process returns so GHA can cache the complete
    // archive and a cache-write failure is reported here, rather than silently swallowed by the
    // process-exit safety hook.
    common::byte_dump::flush_recorded_class_dumps();

    let _ = fs::remove_dir_all(&work);

    let mut compiled = 0usize;
    let mut passed = 0usize;
    let mut not_applicable = 0usize;
    let mut failures: Vec<String> = Vec::new();
    // Integer byte-score accumulators (kept exact; the display percentage is derived only below).
    let mut byte_score = box_byte_score::ByteScore::default();
    let mut scored_cases = 0usize;
    let mut reference_failures: Vec<String> = Vec::new();
    // Applicable cases a scoring run left without a score (e.g. a compiler panic unwound before the
    // reference compile). Enforces "no silently unscored applicable case".
    let mut unscored_applicable: Vec<String> = Vec::new();

    // KRUSTY_BOX_LIST=<path>: write one `PASS|FAIL <file>` line per corpus file, sorted.
    let mut listing: Vec<String> = Vec::new();
    for (file, r, score) in &results {
        match r {
            TestResult::NotApplicable { .. } => not_applicable += 1,
            TestResult::Pass => {
                compiled += 1;
                passed += 1;
            }
            TestResult::Fail(why) => {
                compiled += 1;
                failures.push(format!("{}: {why}", file.display()));
            }
        }
        match score {
            box_byte_score::CaseScore::NotScored => {
                if score_on && !matches!(r, TestResult::NotApplicable { .. }) {
                    unscored_applicable.push(file.display().to_string());
                }
            }
            box_byte_score::CaseScore::Scored(case) => {
                byte_score.add(*case);
                scored_cases += 1;
            }
            box_byte_score::CaseScore::RefFail(why) => {
                reference_failures.push(format!("{}: {why}", file.display()));
            }
        }
        if env("KRUSTY_BOX_LIST").is_some() {
            let tag = match r {
                TestResult::NotApplicable { .. } => "NOT-APPLICABLE",
                TestResult::Pass => "PASS",
                TestResult::Fail(_) => "FAIL",
            };
            listing.push(format!("{tag} {}", file.display()));
        }
    }
    if let Some(path) = env("KRUSTY_BOX_LIST") {
        listing.sort();
        let _ = fs::write(&path, listing.join("\n"));
    }

    // Performance + coverage trend log: append one CSV row per run so trends are visible over time.
    // Under target/ (untracked); inspect with `column -ts, target/ir_conformance_trend.csv`.
    {
        use std::io::Write;
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = std::path::Path::new(krusty::toolchain::checkout_root())
            .join("target/ir_conformance_trend.csv");
        let new = !path.exists();
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            if new {
                let _ = writeln!(f, "epoch,scanned,compiled,passed,failed,wall_ms,compile_ms,lex_ms,parse_ms,sigs_ms,check_ms,emit_ms,jvm_ms");
            }
            let _ = writeln!(f, "{epoch},{},{compiled},{passed},{},{total_ms},{compile_ms},{lex_ms},{parse_ms},{sigs_ms},{check_ms},{emit_ms},{jvm_ms}", files.len(), failures.len());
        }
    }

    eprintln!("\n=== Kotlin codegen/box conformance ===");
    eprintln!(
        "cases: {}  | applicable: {}  | krusty-compiled: {compiled}  | box()=OK: {passed}  | FAIL: {}  | not-applicable: {not_applicable}",
        files.len(),
        files.len() - not_applicable,
        failures.len()
    );
    if byte_diff_on {
        let mut diffs = byte_diffs.into_inner().unwrap();
        diffs.sort_by_key(|(path, _)| path.clone());
        let (mut identical, mut divergent, mut ref_fail) = (0usize, 0, 0);
        let report_path = std::path::Path::new(krusty::toolchain::checkout_root())
            .join("target/byte_diff_report.txt");
        let mut report = String::new();
        for (file, d) in &diffs {
            let (tag, why) = match d {
                ByteDiff::Identical => {
                    identical += 1;
                    ("IDENTICAL", String::new())
                }
                ByteDiff::Divergent(w) => {
                    divergent += 1;
                    ("DIVERGENT", w.clone())
                }
                ByteDiff::RefFail(w) => {
                    ref_fail += 1;
                    ("REF-FAIL", w.clone())
                }
            };
            report.push_str(&format!("{tag}\t{}\t{why}\n", file.display()));
        }
        let _ = fs::write(&report_path, &report);
        eprintln!(
            "byte-diff: identical {identical} | divergent {divergent} | ref-fail {ref_fail}  (report: {})",
            report_path.display()
        );
    }
    let fail_cap = env("KRUSTY_FAIL_CAP")
        .and_then(|v| v.parse().ok())
        .unwrap_or(25usize);
    for f in failures.iter().take(fail_cap) {
        eprintln!("  FAIL {f}");
    }
    if !no_run && super::box_junit::requested() {
        outcomes::report(&box_dir, &results, &corpus);
    }
    if score_on {
        // A reference compile/infrastructure failure fails the run with the identifiable case(s) and
        // cause — never counted as a normal zero-credit box failure, never silently dropped.
        if !reference_failures.is_empty() {
            for f in reference_failures.iter().take(fail_cap) {
                eprintln!("  REF-FAIL {f}");
            }
            panic!(
                "reference compilation failed for {} applicable case(s); first: {}",
                reference_failures.len(),
                reference_failures[0]
            );
        }
        // Every applicable case must be scored once reference failures are ruled out: no applicable
        // case is silently left unscored.
        assert!(
            unscored_applicable.is_empty(),
            "{} applicable case(s) were left unscored (e.g. a compiler panic): {}",
            unscored_applicable.len(),
            unscored_applicable
                .iter()
                .take(fail_cap)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
        let pct = if byte_score.total == 0 {
            0.0
        } else {
            100.0 * byte_score.matched as f64 / byte_score.total as f64
        };
        eprintln!(
            "byte-score: matched {} | total {} | {pct:.1}%  ({scored_cases} applicable cases scored)",
            byte_score.matched, byte_score.total
        );
    }
    if env("KRUSTY_BOX_LIST").is_some() {
        for (file, r, _) in &results {
            let tag = match r {
                TestResult::NotApplicable { .. } => "NOT-APPLICABLE",
                TestResult::Pass => "PASS",
                TestResult::Fail(_) => "FAIL",
            };
            eprintln!("  {tag} {}", file.display());
        }
    }
    if let Some(path) = env("KRUSTY_CONFORMANCE_REPORT") {
        let applicable = files.len() - not_applicable;
        fs::write(
            &path,
            super::common::conformance_report::count_report(passed as u64, applicable as u64),
        )
        .unwrap_or_else(|err| panic!("failed to write conformance report: {err}"));
    }
    if let Some(path) = env("KRUSTY_JVM_BYTE_REPORT") {
        // The same applicable cases, counted in `.class` bytes. A scoring-off run (KRUSTY_NO_RUN)
        // reports 0/0.
        fs::write(
            &path,
            super::common::conformance_report::count_report(byte_score.matched, byte_score.total),
        )
        .unwrap_or_else(|err| panic!("failed to write JVM byte report: {err}"));
    }
    if no_run {
        eprintln!("box expectations: skipped (KRUSTY_NO_RUN compiles without running box())");
    } else {
        check_jvm_outcomes(&box_dir, &results, &corpus, full_run);
        // Byte identity is judged where the run reference-compiled and scored its cases, which a
        // run asks for with the JVM byte report. A narrowed run (the smoke check's sample) can only
        // catch a case that newly diverges; staleness needs the whole corpus.
        if score_on && env("KRUSTY_JVM_BYTE_REPORT").is_some() {
            enforce_byte_identity(&box_dir, &results, full_run);
        }
    }
    // A full run with zero passes means box() never ran (broken corpus discovery or JVM runner).
    // A deliberate `KRUSTY_BOX_ONLY` selection may legitimately pick only known-failing cases (the
    // documented way to inspect a failed box's byte score), so there it is enough that an applicable
    // case was discovered and attempted.
    if env("KRUSTY_BOX_ONLY").is_some() {
        assert!(
            files.len() - not_applicable > 0,
            "KRUSTY_BOX_ONLY matched no applicable box case — check the selector / JDK"
        );
    } else {
        assert!(
            passed > 0,
            "no box() cases ran — check Kotlin box corpus discovery / JDK"
        );
    }
}

/// Reject every applicable failure and hold exclusions to the exact JVM applicability inventory.
fn check_jvm_outcomes(
    box_dir: &Path,
    results: &[(PathBuf, TestResult, box_byte_score::CaseScore)],
    corpus: &BTreeSet<String>,
    full_run: bool,
) {
    let version = krusty::kotlin_version::environment_release();
    let failures: Vec<String> = results
        .iter()
        .filter_map(|(file, result, _)| match result {
            TestResult::Fail(reason) => Some(format!(
                "{}: {reason}",
                box_ratchet::corpus_key(box_dir, file)
            )),
            TestResult::NotApplicable { .. } if super::box_inventory::owned(file) => Some(format!(
                "{}: owned portable box case may not be not-applicable",
                box_ratchet::corpus_key(box_dir, file)
            )),
            TestResult::Pass | TestResult::NotApplicable { .. } => None,
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} applicable JVM box case(s) failed:\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
    let outcomes = outcomes::by_key(box_dir, results);
    let bless = box_ratchet::bless_requested(env("KRUSTY_BLESS_BOX_EXPECTATIONS").as_deref())
        .unwrap_or_else(|error| panic!("{error}"));
    if bless {
        assert!(
            full_run,
            "KRUSTY_BLESS_BOX_EXPECTATIONS needs a full run: unset KRUSTY_BOX_ONLY and KRUSTY_BOX_LIMIT"
        );
        assert!(
            env("CI").is_none(),
            "KRUSTY_BLESS_BOX_EXPECTATIONS is refused under CI: expectations are blessed locally and reviewed"
        );
        let not_applicable_path = box_ratchet::not_applicable_path(Platform::Jvm, version);
        let existing = box_ratchet::load_path(&not_applicable_path, false);
        let not_applicable = box_ratchet::recorded_exclusions(&existing, &outcomes);
        box_ratchet::write_not_applicable(Platform::Jvm, version, &not_applicable).unwrap_or_else(
            |err| panic!("failed to replace {}: {err}", not_applicable_path.display()),
        );
        eprintln!(
            "JVM box expectations: wrote {} expected not-applicable cases to {}",
            not_applicable.len(),
            not_applicable_path.display(),
        );
        return;
    }
    let expected = box_ratchet::load(Platform::Jvm, version);
    assert!(
        expected.failures.is_empty(),
        "JVM expected-failure inventories are obsolete; remove every entry from {}",
        box_ratchet::failure_path(Platform::Jvm, version).display()
    );
    let mismatches = box_ratchet::compare(&expected, &outcomes, corpus);
    assert!(
        mismatches.is_empty(),
        "{}",
        box_ratchet::failed_line(
            &box_ratchet::expectations_subject(Platform::Jvm),
            &mismatches.report(Platform::Jvm, version)
        )
    );
    eprintln!(
        "JVM box applicability matches {} ({} expected not-applicable)",
        box_ratchet::not_applicable_path(Platform::Jvm, version).display(),
        expected.not_applicable.len(),
    );
}

/// The per-case byte-identity ratchet: every scored case whose classes are not byte-for-byte
/// kotlinc's must be in the committed inventory, and no identical case may be.
fn enforce_byte_identity(
    box_dir: &Path,
    results: &[(PathBuf, TestResult, box_byte_score::CaseScore)],
    full_run: bool,
) {
    let non_identical: BTreeSet<String> = results
        .iter()
        .filter_map(|(file, _, score)| match score {
            box_byte_score::CaseScore::Scored(score) if !box_byte_ratchet::is_identical(*score) => {
                Some(box_ratchet::corpus_key(box_dir, file))
            }
            _ => None,
        })
        .collect();
    let bless = env("KRUSTY_BLESS_BOX_BYTE_IDENTITY").is_some_and(|value| value == "1");
    assert!(
        !bless || env("CI").is_none(),
        "KRUSTY_BLESS_BOX_BYTE_IDENTITY is refused under CI: the inventory is blessed locally and reviewed"
    );
    assert!(
        !bless || full_run,
        "KRUSTY_BLESS_BOX_BYTE_IDENTITY needs a full run: unset KRUSTY_BOX_ONLY and KRUSTY_BOX_LIMIT"
    );
    box_byte_ratchet::enforce(
        "jvm",
        krusty::kotlin_version::environment_release(),
        &non_identical,
        bless,
        full_run,
    );
}

enum TestResult {
    NotApplicable { excluded_by_target: bool },
    Pass,
    Fail(String),
}

// ===================== Byte-identity differential mode =====================
//
// `KRUSTY_BYTE_DIFF=1`: every corpus file krusty compiles is ALSO compiled with the reference
// kotlinc (persistent in-process server, content-keyed on-disk cache under
// `target/cache/ref-classes/`) and the two module-qualified class sets are compared BYTE-FOR-BYTE,
// reusing the reference inventory the byte-equality score reads. Metric line:
// `byte-diff: identical I | divergent D | ref-fail R`; per-file detail lands in
// `target/byte_diff_report.txt`. Every applicable shape — ordinary, `// FILE:` multi-file, mixed
// Java, and `// MODULE:` multi-module — is diffed; `box_reference_classes` mirrors the case's
// topology. A reference failure is reported explicitly as REF-FAIL, never excluded by shape.

enum ByteDiff {
    Identical,
    Divergent(String),
    RefFail(String),
}

fn fnv64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Byte-compare krusty's emitted class set against the reference compiler's: the same class-name
/// set, every class byte-equal. `Err` carries the FIRST difference (one per file keeps the report
/// scannable; the next run surfaces the next difference).
fn compare_class_sets(
    krusty: &[(String, Vec<u8>)],
    reference: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let mut k: std::collections::BTreeMap<&str, &[u8]> = krusty
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    for (name, rbytes) in reference {
        let Some(kb) = k.remove(name.as_str()) else {
            return Err(format!("missing class {name}"));
        };
        if kb != rbytes.as_slice() {
            let off = kb
                .iter()
                .zip(rbytes.iter())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| kb.len().min(rbytes.len()));
            return Err(format!(
                "class {name}: bytes differ at offset {off} (krusty {} B, kotlinc {} B)",
                kb.len(),
                rbytes.len()
            ));
        }
    }
    if let Some((extra, _)) = k.iter().next() {
        return Err(format!("extra class {extra}"));
    }
    Ok(())
}

/// Exact comparison for a module-qualified inventory. The module is part of the artifact identity:
/// two modules may legally emit the same internal class name and both must be checked.
fn compare_qualified_class_sets(
    krusty: &box_byte_score::QualifiedClasses,
    reference: &box_byte_score::QualifiedClasses,
) -> Result<(), String> {
    for ((module, name), reference_bytes) in reference {
        let Some(krusty_bytes) = krusty.get(&(module.clone(), name.clone())) else {
            return Err(format!("missing class {module}/{name}"));
        };
        if krusty_bytes != reference_bytes {
            let offset = krusty_bytes
                .iter()
                .zip(reference_bytes)
                .position(|(left, right)| left != right)
                .unwrap_or_else(|| krusty_bytes.len().min(reference_bytes.len()));
            return Err(format!(
                "class {module}/{name}: bytes differ at offset {offset} (krusty {} B, kotlinc {} B)",
                krusty_bytes.len(),
                reference_bytes.len()
            ));
        }
    }
    if let Some((module, name)) = krusty.keys().find(|key| !reference.contains_key(*key)) {
        return Err(format!("extra class {module}/{name}"));
    }
    Ok(())
}

/// `KRUSTY_BYTE_DIFF_DUMP=<dir>`: write a divergent file's two class sets side by side
/// (`<dir>/<stem>-<hash>/{krusty,kotlinc}/<module>/…`) so divergences can be classified offline.
fn dump_class_sets(
    dir: &Path,
    stem: &str,
    src: &str,
    krusty: &box_byte_score::QualifiedClasses,
    reference: &box_byte_score::QualifiedClasses,
) -> std::io::Result<()> {
    let root = dir.join(format!("{stem}-{:016x}", fnv64(src.as_bytes())));
    let write = |side: &str, name: &str, bytes: &[u8]| {
        let p = root.join(side).join(format!("{name}.class"));
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(p, bytes)
    };
    for ((module, name), bytes) in krusty {
        write("krusty", &format!("{module}/{name}"), bytes)?;
    }
    for ((module, name), bytes) in reference {
        write("kotlinc", &format!("{module}/{name}"), bytes)?;
    }
    fs::write(root.join("source.kt"), src)
}

/// `KRUSTY_CLASS_DUMP=<dir>`: write every compiled file's classes to `<dir>/<stem>-<hash>/`, with no
/// reference compile. Two dumps from two builds show whether a change moved any output byte, which
/// is how a refactor that must not change output is checked across the whole corpus.
fn dump_compiled_classes(
    dir: &Path,
    stem: &str,
    src: &str,
    classes: &[(String, Vec<u8>)],
) -> std::io::Result<()> {
    let root = dir.join(format!("{stem}-{:016x}", fnv64(src.as_bytes())));
    for (name, bytes) in classes {
        let path = root.join(format!("{name}.class"));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
    }
    Ok(())
}

/// The full per-file byte-diff decision from the same exact-topology reference inventory used for
/// scoring. Every applicable shape is diffed; a reference failure is explicit (REF-FAIL), never a
/// case that disappears from the population by shape.
fn byte_diff_classes(
    src: &str,
    stem: &str,
    krusty: &box_byte_score::QualifiedClasses,
    reference: Result<&box_byte_score::QualifiedClasses, &str>,
) -> ByteDiff {
    match reference {
        Err(error) => ByteDiff::RefFail(error.to_string()),
        Ok(reference) => match compare_qualified_class_sets(krusty, reference) {
            Ok(()) => ByteDiff::Identical,
            Err(why) => {
                if let Some(dump) = env("KRUSTY_BYTE_DIFF_DUMP") {
                    if let Err(error) =
                        dump_class_sets(Path::new(&dump), stem, src, krusty, reference)
                    {
                        return ByteDiff::Divergent(format!(
                            "{why}; failed to dump divergent class sets: {error}"
                        ));
                    }
                }
                ByteDiff::Divergent(why)
            }
        },
    }
}

#[test]
fn compare_class_sets_identical_and_divergent() {
    use std::collections::BTreeMap;
    let k = vec![("A".to_string(), vec![1u8, 2, 3])];
    let mut r = BTreeMap::new();
    r.insert("A".to_string(), vec![1u8, 2, 3]);
    assert!(compare_class_sets(&k, &r).is_ok());

    r.insert("A".to_string(), vec![1u8, 9, 3]);
    let e = compare_class_sets(&k, &r).unwrap_err();
    assert!(e.contains("offset 1"), "{e}");

    let mut r2 = BTreeMap::new();
    r2.insert("A".to_string(), vec![1u8, 2, 3]);
    r2.insert("B".to_string(), vec![4u8]);
    assert!(compare_class_sets(&k, &r2)
        .unwrap_err()
        .contains("missing class B"));

    let r3 = BTreeMap::new();
    assert!(compare_class_sets(&k, &r3)
        .unwrap_err()
        .contains("extra class A"));
}

#[test]
fn qualified_class_comparison_does_not_collapse_duplicate_module_names() {
    let mut krusty = box_byte_score::QualifiedClasses::new();
    krusty.insert(("left".to_string(), "sample/Dup".to_string()), vec![1, 2]);
    krusty.insert(("right".to_string(), "sample/Dup".to_string()), vec![3, 4]);
    let mut reference = krusty.clone();
    reference.insert(("right".to_string(), "sample/Dup".to_string()), vec![3, 9]);

    assert_eq!(
        compare_qualified_class_sets(&krusty, &reference),
        Err(
            "class right/sample/Dup: bytes differ at offset 1 (krusty 2 B, kotlinc 2 B)"
                .to_string()
        )
    );
    reference.remove(&("left".to_string(), "sample/Dup".to_string()));
    reference.insert(("right".to_string(), "sample/Dup".to_string()), vec![3, 4]);
    assert_eq!(
        compare_qualified_class_sets(&krusty, &reference),
        Err("extra class left/sample/Dup".to_string())
    );
    assert_eq!(
        compare_qualified_class_sets(&reference, &krusty),
        Err("missing class left/sample/Dup".to_string())
    );
}

#[test]
fn local_classifier_class_set_and_declaration_mapping_match_kotlinc_exactly() {
    let source = r#"
interface Probe {
    fun read(): Int
    fun `class`(): Int = read()
}
fun consume(value: Any?) {}
fun calculate(): Probe {
    consume { 41 }
    val value = object : Probe { override fun read() = 42 }
    class Marker {
        fun make(): Probe = object : Probe { override fun read() = 43 }
    }
    consume(Marker().make())
    return value
}
fun classLiteral(): Any {
    consume(Probe::class)
    return object : Probe { override fun read() = 44 }
}
fun callableNamedClass(): Any {
    consume(Probe::`class`)
    return object : Probe { override fun read() = 45 }
}
"#;
    let stem = "NamingContract";
    let classpath = vec![common::stdlib_jar()];
    let jdk = krusty::jvm::classpath::platform_jdk_modules(None);
    let krusty = compile_blocks(
        source,
        &[(stem.to_string(), source.to_string())],
        &classpath,
        &[],
        jdk.as_deref(),
        None,
        &[],
    )
    .expect("the production JVM path must compile the local-class naming fixture");
    let reference = match super::box_reference_classes::reference_compile(
        source,
        stem,
        &classpath,
        krusty::conformance::BoxJdk::Full { root: None },
        COROUTINE_HELPERS,
    ) {
        Ok(reference) => reference.flatten(),
        Err(error) if error == "kotlinc unavailable" => return,
        Err(error) => panic!("reference compiler rejected local-class naming fixture: {error}"),
    };

    let shared_expected = std::collections::BTreeSet::from([
        "NamingContractKt".to_string(),
        "NamingContractKt$calculate$Marker".to_string(),
        "NamingContractKt$calculate$Marker$make$1".to_string(),
        "NamingContractKt$calculate$value$1".to_string(),
        "NamingContractKt$callableNamedClass$2".to_string(),
        "NamingContractKt$classLiteral$1".to_string(),
        "Probe".to_string(),
        "Probe$DefaultImpls".to_string(),
    ]);
    let intentional_kotlinc_only =
        std::collections::BTreeSet::from(["NamingContractKt$callableNamedClass$1".to_string()]);
    let kotlinc_expected = shared_expected
        .union(&intentional_kotlinc_only)
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let krusty_names = krusty
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let reference_names = reference
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        reference_names, kotlinc_expected,
        "unexpected kotlinc declaration mapping"
    );
    assert_eq!(
        krusty_names, shared_expected,
        "shared source declarations must map to the exact same class set; kotlinc's additional \
         callable-reference class is intentionally absent because krusty realizes that reference \
         with invokedynamic"
    );
    assert_eq!(
        reference_names
            .difference(&krusty_names)
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        intentional_kotlinc_only,
        "the only representation-specific class is kotlinc's callable-reference carrier"
    );
}

#[test]
fn language_directive_args_parse() {
    let src = "// LANGUAGE: +ContextParameters -SomethingElse\nfun box() = \"OK\"\n";
    assert_eq!(
        common::language_directives::kotlinc_args(src),
        vec![
            "-XXLanguage:+ContextParameters",
            "-XXLanguage:-SomethingElse"
        ]
    );
}

// PLATFORM-SPECIFIC: the JVM's order of class initialization (`class_initialization_order`).
#[test]
fn jvm_class_initialization_follows_the_jvm_order() {
    let stem = "classInitializationOrder";
    let source = super::class_initialization_order::program(super::class_initialization_order::JVM);
    box_reference_classes::checked_box(&source, stem)
        .expect("kotlinc's JVM program must produce the JVM trace");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let classpath = common::classpath_jars_for(&source);
    let classes = compile_module_test(&source, &classpath, Some(jdk.as_path()), &|_| {})
        .expect("krusty compiles the program");
    let box_class = classes.box_class().expect("the main module emits box()");
    let classes: Vec<_> = classes
        .flat
        .into_iter()
        .filter(|(_, bytes)| bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]))
        .collect();
    assert_eq!(
        common::run_box(&classes, &box_class, std::slice::from_ref(&stdlib)),
        Some("OK".to_string())
    );
}

#[test]
fn compose_rejects_a_composable_constructor_parameter_it_does_not_retype() {
    let source = r#"// WITH_STDLIB
// WITH_COMPOSE
import androidx.compose.runtime.Composable

class Plain(content: @Composable () -> Unit) {
    private val stored: Any = content
}

class Ordinary(val label: String)
"#;
    let source =
        krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm);
    let classpath = common::classpath_jars_for(&source);
    let jdk = common::jdk_modules();
    let Err(CompileFailure::Rejected { errors, .. }) = compile_box_case(
        &source,
        "composableConstructorParameter",
        &classpath,
        Some(jdk.as_path()),
        &|_| {},
    ) else {
        panic!("the Compose transform rejects a composable constructor parameter");
    };
    assert_eq!(
        errors,
        [
            "krusty's Compose compiler plugin does not support the composable function type in \
        `Plain` yet; compile this module with kotlinc"
        ]
    );
}

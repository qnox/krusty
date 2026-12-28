//! krusty CLI driver — a kotlinc-compatible front end over the linear, per-file streaming pipeline:
//! lex+parse all files → collect signatures globally → for each file: typecheck → emit `.class` →
//! drop the file's arenas. Output goes to a directory or a `.jar` (kotlinc `-d`).

use std::path::Path;

use krusty::diag::DiagSink;
use krusty::jvm::classpath::Classpath;
use krusty::jvm::jvm_libraries::JvmLibraries;
use krusty_cli::command_server::Printed;
use krusty_cli::staged_output::StagedOutput;
use krusty_cli::worker::{FailureKind, WorkFailure};
use krusty_cli::{cli, kotlinc_arguments, verify};

/// The compiler's allocation pattern (many short-lived vectors and strings) runs markedly faster on
/// mimalloc than on the platform allocator; see the dependency's note in `Cargo.toml`.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// What a thread of a krusty process that serves requests does when no request is running:
/// give the system back the memory its heap holds free. The allocator keeps a thread's freed
/// pages with that thread for its next allocation, and returns unused memory only as later
/// allocations come by, so a process that goes quiet after a compilation would stay as large as
/// that compilation made it.
fn give_back_free_memory() -> krusty::worker_pool::AtRest {
    extern "C" {
        /// mimalloc's `mi_collect`: free what the calling thread's heap holds unused, and with
        /// `force` return it to the system at once.
        fn mi_collect(force: bool);
    }
    // SAFETY: `mi_collect` belongs to the allocator this binary links as `ALLOCATOR`. It takes
    // no pointer, may be called from any thread at any time, and frees only memory that no
    // allocation holds.
    std::sync::Arc::new(|| unsafe { mi_collect(true) })
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // `krusty cinterop …` is Kotlin/Native's `cinterop` tool: a `.def` file to an interop library.
    if argv.first().is_some_and(|command| command == "cinterop") {
        run_cinterop(&argv[1..]);
        return;
    }
    // `krusty kotlinc-native …` is Kotlin/Native's compiler: sources and KLIBs to a static program
    // or a library.
    if argv
        .first()
        .is_some_and(|command| command == "kotlinc-native")
    {
        run_kotlinc_native(&argv[1..]);
        return;
    }
    // `krusty command-server` runs the command lines a build tool sends it, all in this process.
    if argv
        .first()
        .is_some_and(|command| command == "command-server")
    {
        run_command_server();
        return;
    }
    // `krusty verify-compile …` compiles a compilation kotlinc compiled too and records how krusty
    // did; `krusty verify-report …` turns a build's records into its verify report.
    if argv
        .first()
        .is_some_and(|command| command == "verify-compile")
    {
        run_verify_compile(&argv[1..]);
        return;
    }
    if argv
        .first()
        .is_some_and(|command| command == "verify-report")
    {
        run_verify_report(&argv[1..]);
        return;
    }
    // Bazel starts a persistent worker by appending `--persistent_worker` to the tool's command
    // line; every actual compilation then arrives as a work request on stdin.
    if argv
        .iter()
        .any(|argument| argument == "--persistent_worker")
    {
        run_persistent_worker(&argv);
        return;
    }
    let status = run_command_line(argv, &mut |text| print!("{text}"), &mut |text| {
        eprint!("{text}")
    });
    if status != 0 {
        std::process::exit(status);
    }
}

/// Serve command lines from standard input until it ends (`krusty_cli::command_server`). This
/// thread and the pool's run them; a thread of its own waits for the requests.
fn run_command_server() {
    let output = std::sync::Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let fed = std::sync::Mutex::new(Ok(()));
    krusty::worker_pool::Pool::of_process().run_submitted(&give_back_free_memory(), |submit| {
        let served = krusty_cli::request_stream::serve(
            &mut std::io::stdin().lock(),
            &output,
            &|line| {
                krusty_cli::command_server::accept(line, run_command_line, |path| {
                    krusty::jvm::classpath::forget_entries(&[path.to_path_buf()]);
                    // What was just dropped is free memory in the threads that allocated it.
                    krusty::worker_pool::Pool::of_process().rest();
                })
            },
            submit,
        );
        *fed.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = served;
    });
    let fed = fed
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Err(error) = fed {
        eprintln!("krusty: command-server: {error}");
        std::process::exit(2);
    }
}

/// Run one command line a build tool has for krusty and return its exit status: a compilation, or
/// one of the questions a build tool asks before one. These are
/// `compilation-fingerprint <kotlinc arguments>`, the digest of everything that compilation reads,
/// so that a build tool keeps the previous output while it is unchanged;
/// `classpath-fingerprint [--view-cache <dir>] <kotlinc arguments>`, the digest of what it observes
/// of its classpath, so that a body-only edit upstream leaves a dependent's output in place; and
/// `refusals <kotlinc arguments>`, what of it krusty refuses, for the build to leave to kotlinc.
pub fn run_command_line(argv: Vec<String>, stdout: Printed<'_>, stderr: Printed<'_>) -> i32 {
    match argv.first().map(String::as_str) {
        Some("compilation-fingerprint") => print_digest(
            krusty_cli::compilation_fingerprint::fingerprint(argv[1..].to_vec()),
            stdout,
            stderr,
        ),
        Some("classpath-fingerprint") => run_classpath_fingerprint(&argv[1..], stdout, stderr),
        Some("refusals") => run_refusals(argv[1..].to_vec(), stdout, stderr),
        _ => run_compiler(argv, stdout, stderr),
    }
}

/// Print a fingerprint and return 0, or say why there is none and return 1.
fn print_digest(
    fingerprint: Result<impl std::fmt::Display, String>,
    stdout: Printed<'_>,
    stderr: Printed<'_>,
) -> i32 {
    match fingerprint {
        Ok(fingerprint) => {
            stdout(format_args!("{fingerprint}\n"));
            0
        }
        Err(error) => {
            stderr(format_args!("error: {error}\n"));
            1
        }
    }
}

fn run_classpath_fingerprint(argv: &[String], stdout: Printed<'_>, stderr: Printed<'_>) -> i32 {
    let (view_cache, arguments) = match argv.first().map(String::as_str) {
        Some("--view-cache") => match argv.get(1) {
            Some(directory) => (Some(std::path::PathBuf::from(directory)), &argv[2..]),
            None => {
                stderr(format_args!("error: --view-cache needs a directory\n"));
                return 1;
            }
        },
        _ => (None, argv),
    };
    print_digest(
        krusty_cli::compilation_fingerprint::classpath_fingerprint(
            arguments.to_vec(),
            view_cache.as_deref(),
        ),
        stdout,
        stderr,
    )
}

/// Run the compiler as its command line `argv` asks and return the exit status. Everything it
/// has to say goes to `stdout` and `stderr`, and nothing ends the process, so one process can
/// run many command lines.
pub fn run_compiler(argv: Vec<String>, stdout: Printed<'_>, stderr: Printed<'_>) -> i32 {
    let opts = cli::parse(argv);

    // kotlinc rejects a malformed command line before anything else, in these words.
    if let Some(report) = argument_error_report(&opts) {
        stderr(format_args!("{report}"));
        return 1;
    }
    if opts.print_version {
        stdout(format_args!("{}\n", cli::version_line()));
        return 0;
    }
    if opts.print_help {
        stdout(format_args!("{}\n", cli::HELP));
        return 0;
    }
    if let Some(report) = error_report(&opts) {
        stderr(format_args!("{report}"));
        return opts.error_exit_status();
    }
    stderr(format_args!("{}", parse_report(&opts)));
    if opts.sources.is_empty()
        && !opts.allow_no_source_files
        && opts.retired_version_error.is_none()
    {
        stderr(format_args!(
            "krusty: no source files. Use -help for usage.\n"
        ));
        return 2;
    }

    match compile(&opts, stderr) {
        Ok(emitted) => {
            stdout(format_args!(
                "ok: emitted {emitted} class file(s) to {}\n",
                opts.dest.display()
            ));
            0
        }
        Err(error) => {
            stderr(format_args!("{error}"));
            if error.plugin_refusal {
                EXIT_PLUGIN_REFUSAL
            } else {
                1
            }
        }
    }
}

/// The exit status of a compilation that failed only because a native compiler plugin does not
/// implement a construct of valid source yet. Any other failure exits 1, so a build can hand just
/// this one to kotlinc without reading the report.
pub const EXIT_PLUGIN_REFUSAL: i32 = 3;

/// Why [`compile`] failed: the rendered report, and whether every error in it is a native plugin's
/// refusal of source kotlinc compiles.
#[derive(Debug)]
pub struct CompileError {
    pub report: String,
    pub plugin_refusal: bool,
}

impl From<String> for CompileError {
    fn from(report: String) -> Self {
        Self {
            report,
            plugin_refusal: false,
        }
    }
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.report)
    }
}

/// Compile what the `kotlinc-native` arguments describe, or print the diagnostics and exit 1.
fn run_kotlinc_native(arguments: &[String]) {
    let options = match krusty_cli::kotlinc_native::parse(arguments) {
        Ok(krusty_cli::kotlinc_native::Invocation::Help) => {
            println!("{}", krusty_cli::kotlinc_native::HELP);
            return;
        }
        Ok(krusty_cli::kotlinc_native::Invocation::Compile(options)) => options,
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!("info: use krusty kotlinc-native -help for more information");
            std::process::exit(1);
        }
    };
    if let Err(error) = krusty::kotlin_version::validate_release(options.features.release()) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
    match krusty_native::compile_native(&options) {
        Ok(compiled) => eprint!("{}", compiled.warnings),
        Err(error) => {
            eprint!("{error}");
            std::process::exit(1);
        }
    }
}

/// Build the interop library the `cinterop` arguments describe, or say why not and exit 1.
fn run_cinterop(arguments: &[String]) {
    match krusty_cli::cinterop::parse(arguments) {
        Ok(krusty_cli::cinterop::Invocation::Help) => println!("{}", krusty_cli::cinterop::HELP),
        Ok(krusty_cli::cinterop::Invocation::GeneratorIdentity) => {
            println!("{}", krusty_native::GENERATOR)
        }
        Ok(krusty_cli::cinterop::Invocation::Build(options)) => {
            if let Err(error) = krusty_native::cinterop::build_interop_library(&options) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!("info: use krusty cinterop -help for more information");
            std::process::exit(1);
        }
    }
}

/// Print each part of the command line krusty refuses, one per line, and return 1 when there is
/// one; return 0 when krusty compiles the whole request. See [`refusals`]; a command line that
/// fails for any other reason returns 2 with the report the compilation fails with, and neither
/// compiler runs.
fn run_refusals(argv: Vec<String>, stdout: Printed<'_>, stderr: Printed<'_>) -> i32 {
    let opts = cli::parse(argv);
    match refusals(&opts) {
        Ok(refused) => {
            for refusal in &refused {
                stdout(format_args!("{refusal}\n"));
            }
            i32::from(!refused.is_empty())
        }
        Err(report) => {
            stderr(format_args!("{report}"));
            2
        }
    }
}

/// The parts of the command line krusty refuses: the refusals a compilation with the same
/// arguments reports as errors before it reads a source, a kotlinc argument, output shape or
/// language feature krusty does not implement, or a compiler plugin it neither reimplements nor
/// hosts. A command line that fails for any other reason fails kotlinc too, so it is no refusal:
/// it is the error, the report the compilation fails with.
fn refusals(opts: &cli::Options) -> Result<Vec<String>, String> {
    let invalid = argument_error_report(opts)
        .or_else(|| {
            opts.fails_kotlinc_too()
                .then(|| error_report(opts))
                .flatten()
        })
        .or_else(|| {
            configuration_report(opts)
                .err()
                .map(|report| parse_report(opts) + &report)
        });
    if let Some(report) = invalid {
        return Err(report);
    }
    let plugins = opts.resolve_plugins_with_module_ir_host(&[]);
    Ok(opts
        .refusals
        .iter()
        .cloned()
        .chain(plugins.errors)
        .collect())
}

/// Compile one compilation kotlinc has compiled too, and record whether krusty supports it, how
/// long it took, its peak memory and how its output differs from kotlinc's. The record is the
/// result: a refused or failed compilation still exits 0, since the build ships kotlinc's output.
fn run_verify_compile(argv: &[String]) {
    let started = std::time::Instant::now();
    let arguments = verify::VerifyCompileArguments::parse(argv).unwrap_or_else(|error| {
        eprintln!("error: {error}\n{}", verify::VERIFY_COMPILE_USAGE);
        std::process::exit(2);
    });
    let mut record = verify::CompilationRecord {
        compilation: arguments.compilation.clone(),
        source_set: arguments.source_set.clone(),
        kotlin_version: arguments.kotlin_version.clone(),
        outcome: verify::Outcome::Unsupported {
            reasons: arguments.unsupported.clone(),
        },
        kotlinc_millis: arguments.kotlinc_millis,
        krusty_millis: None,
        krusty_peak_rss_bytes: None,
    };
    let opts = cli::parse(arguments.kotlinc_arguments.clone());
    // Only a request that compiles has a destination, and only the `-d` it names: a request
    // without kotlinc arguments must not reach the parser's default output.
    let destination = (!arguments.kotlinc_arguments.is_empty()).then_some(opts.dest.as_path());
    // Nothing is written, and the previous record is not removed, until the layout is proven safe.
    if let Err(error) = verify::check_layout(&arguments.reference, destination, &arguments.record) {
        eprintln!("error: {error}");
        std::process::exit(2);
    }
    // A record left by an earlier invocation never stands in for this one, even if this one fails.
    let _ = std::fs::remove_file(&arguments.record);
    // The destination is verify's own, proven apart from kotlinc's output: an earlier run's classes
    // must not appear as krusty's.
    if let Some(destination) = destination.filter(|destination| destination.is_dir()) {
        if let Err(error) = std::fs::remove_dir_all(destination) {
            eprintln!("error: cannot clear {}: {error}", destination.display());
            std::process::exit(2);
        }
    }
    // A request without kotlinc arguments is one the build tool already knows krusty does not
    // support; one with arguments but no Kotlin source compiles nothing.
    if !arguments.kotlinc_arguments.is_empty()
        && !opts.sources.iter().any(|source| source.ends_with(".kt"))
    {
        record.outcome = verify::Outcome::NoSources;
        // Neither compiler compiled anything, so there is no time to compare.
        record.kotlinc_millis = None;
    } else if arguments.unsupported.is_empty() {
        record.outcome = match refusals(&opts) {
            Err(report) => verify::Outcome::Failed {
                errors: error_lines(&report),
            },
            Ok(refused) if !refused.is_empty() => verify::Outcome::Unsupported { reasons: refused },
            Ok(_) => {
                eprint!("{}", parse_report(&opts));
                // A panic is one more way krusty fails this compilation, not a reason to lose the
                // record of the build's other compilations.
                let compiled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    compile(&opts, &mut |text| eprint!("{text}"))
                }))
                .unwrap_or_else(|payload| {
                    Err(CompileError::from(format!(
                        "error: internal compiler panic: {}\n",
                        panic_text(&*payload)
                    )))
                });
                record.krusty_millis = Some(started.elapsed().as_millis() as u64);
                record.krusty_peak_rss_bytes = verify::peak_rss_bytes();
                match compiled {
                    Err(error) if error.plugin_refusal => verify::Outcome::Unsupported {
                        reasons: error_lines(&error.report),
                    },
                    Err(error) => verify::Outcome::Failed {
                        errors: error_lines(&error.report),
                    },
                    Ok(_) => match verify::compare_outputs(
                        &arguments.reference,
                        &opts.dest,
                        if arguments.kotlin_outputs_only {
                            verify::ReferenceOutputs::KotlinOnly
                        } else {
                            verify::ReferenceOutputs::All
                        },
                    ) {
                        Ok(comparison) => verify::Outcome::Compiled { comparison },
                        Err(error) => {
                            eprintln!("error: cannot compare the outputs: {error}");
                            std::process::exit(2);
                        }
                    },
                }
            }
        };
    }
    let json = serde_json::to_string_pretty(&record).expect("a record serializes");
    if let Some(parent) = arguments.record.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = std::fs::write(&arguments.record, json + "\n") {
        eprintln!(
            "error: cannot write {}: {error}",
            arguments.record.display()
        );
        std::process::exit(2);
    }
    println!("{}", verify::record_line(&record));
}

/// The error lines of a failed compilation's report, or the whole report when none is marked.
fn error_lines(report: &str) -> Vec<String> {
    let lines = report.lines().filter(|line| !line.trim().is_empty());
    let errors = lines
        .clone()
        .filter(|line| line.contains("error: "))
        .map(str::to_string)
        .collect::<Vec<_>>();
    if errors.is_empty() {
        lines.map(str::to_string).collect()
    } else {
        errors
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| text.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_string())
}

/// Write the HTML, Markdown and issue reports of a build's verify records, and say where.
fn run_verify_report(argv: &[String]) {
    let arguments = verify::VerifyReportArguments::parse(argv).unwrap_or_else(|error| {
        eprintln!("error: {error}\n{}", verify::VERIFY_REPORT_USAGE);
        std::process::exit(2);
    });
    let fail = |error: String| -> ! {
        eprintln!("error: {error}");
        std::process::exit(2);
    };
    // Every input is known and kept apart from the reports before any report is removed.
    let files = arguments
        .record_files()
        .unwrap_or_else(|error| fail(format!("cannot list the records: {error}")));
    if let Err(error) = verify::check_report_layout(&arguments.out, &files) {
        fail(error);
    }
    // An earlier invocation's report never survives this one, even when this one fails.
    for name in verify::REPORT_FILES {
        let path = arguments.out.join(name);
        if let Err(error) = std::fs::remove_file(&path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                fail(format!("cannot remove {}: {error}", path.display()));
            }
        }
    }
    let records = files
        .iter()
        .map(|file| {
            let text = std::fs::read_to_string(file)
                .unwrap_or_else(|error| fail(format!("cannot read {}: {error}", file.display())));
            serde_json::from_str::<verify::CompilationRecord>(&text).unwrap_or_else(|error| {
                fail(format!(
                    "{} is not a verify record: {error}",
                    file.display()
                ))
            })
        })
        .collect::<Vec<_>>();
    let environment = verify::Environment {
        krusty_version: cli::VERSION.to_string(),
        build_tool: arguments.build_tool.clone(),
        jdk: arguments.jdk.clone(),
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
    };
    let issue_url = verify::issue_url(&records, &environment, arguments.share_names);
    let [html, markdown, issue] = verify::REPORT_FILES;
    let outputs = [
        (
            html,
            verify::render_html(&records, &environment, &issue_url),
        ),
        (
            markdown,
            verify::render_markdown(&records, &environment, &issue_url),
        ),
        (
            issue,
            verify::issue_body(&records, &environment, arguments.share_names, true),
        ),
    ];
    std::fs::create_dir_all(&arguments.out).unwrap_or_else(|error| {
        fail(format!(
            "cannot create {}: {error}",
            arguments.out.display()
        ))
    });
    for (name, text) in &outputs {
        let path = arguments.out.join(name);
        std::fs::write(&path, text)
            .unwrap_or_else(|error| fail(format!("cannot write {}: {error}", path.display())));
    }
    println!("{}", verify::summary_line(&verify::Summary::of(&records)));
    println!("report: {}", arguments.out.join(html).display());
    println!(
        "submit it to help prioritize krusty: open the report's issue button, or paste {} into {}",
        arguments.out.join(issue).display(),
        verify::NEW_ISSUE_URL,
    );
}

/// Serve Bazel work requests until stdin closes.
///
/// The process is REUSED across requests, which is the point of a worker: the classpath decoding a
/// compilation pays for is still warm for the next target that shares those jars. `startup` is the
/// worker's own command line, which configures every request (`krusty_cli::worker::WorkerSetup`).
fn run_persistent_worker(startup: &[String]) {
    let setup = match krusty_cli::worker::WorkerSetup::from_startup(startup) {
        Ok(setup) => setup,
        Err(error) => {
            eprintln!("krusty: worker: {error}");
            std::process::exit(2);
        }
    };
    let serving = krusty_cli::worker::Serving::new(setup, std::sync::Arc::new(serve_work_unit));
    let output = std::sync::Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let served = std::sync::Mutex::new(Ok(()));
    // The requests are jobs on the process's pool: this thread and the pool's run them, and a
    // thread of its own waits for bazel's next request.
    krusty::worker_pool::Pool::of_process().run_submitted(&give_back_free_memory(), |submit| {
        let ended = krusty_cli::request_stream::serve(
            &mut std::io::stdin().lock(),
            &output,
            &|line| Ok(serving.accept(line)),
            submit,
        );
        *served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = ended;
    });
    let served = served
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Err(error) = served {
        eprintln!("krusty: worker: {error}");
        std::process::exit(1);
    }
}

/// Compile one work request. A panic inside the compiler must fail ONE request, not the worker
/// process: bazel would otherwise lose the worker mid-build and report it as a crash rather than
/// as this target's failure. `compile` has `expect`s, and a compiler does panic in the field.
fn serve_work_unit(unit: krusty_cli::worker::WorkUnit) -> Result<String, WorkFailure> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compile_work_unit(unit)))
        .unwrap_or_else(|payload| {
            let detail = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".to_string());
            Err(WorkFailure::new(
                FailureKind::Internal,
                format!("krusty: internal compiler panic: {detail}\n"),
            ))
        })
}

/// Run one translated work request and answer with what its compilation printed. The warnings and
/// notes a command line writes to standard error belong to this request alone, and the worker's
/// standard error is shared by every request it is serving, so they go back in the response.
fn compile_work_unit(unit: krusty_cli::worker::WorkUnit) -> Result<String, WorkFailure> {
    let mut printed = String::new();
    match build_work_unit(unit, &mut printed) {
        Ok(()) => Ok(printed),
        Err(failure) => Err(failure.after(printed)),
    }
}

/// Compile one translated work request, then satisfy the outputs bazel declared for the action.
/// `printed` takes what the compilation would write to a command line's standard error.
fn build_work_unit(
    unit: krusty_cli::worker::WorkUnit,
    printed: &mut String,
) -> Result<(), WorkFailure> {
    let argv = unit.compiler_arguments();
    let failed = |report: String| WorkFailure::new(FailureKind::Errors, report);

    // A module with no Kotlin sources (an export wrapper, or a jar that only carries resources)
    // still has a declared output. Running the compiler would also demand a Kotlin distribution
    // the action does not have.
    if unit.sources.is_empty() {
        StagedOutput::new(&unit.output_jar)
            .commit()
            .map_err(|error| {
                failed(format!(
                    "krusty: cannot write output to {}: {error}\n",
                    unit.output_jar.display()
                ))
            })?;
    } else {
        let opts = cli::parse(argv);
        let errors: Vec<&str> = opts
            .argument_errors
            .iter()
            .chain(&opts.errors)
            .chain(&opts.retired_version_error)
            .map(String::as_str)
            .collect();
        if !errors.is_empty() {
            return Err(WorkFailure::new(
                FailureKind::CommandLine,
                format!("krusty: {}\n", errors.join("; ")),
            ));
        }
        compile(&opts, &mut |text| printed.push_str(&text.to_string())).map_err(|error| {
            let kind = if error.plugin_refusal {
                FailureKind::Unimplemented
            } else {
                FailureKind::Errors
            };
            WorkFailure::new(kind, error.report)
        })?;
    }
    // A mixed target's Java compiles against the Kotlin classes just written, into the same jar.
    let java_entries = if !unit.java.sources.is_empty() {
        let java_home = std::env::var_os("JAVA_HOME")
            .filter(|home| !home.is_empty())
            .map(std::path::PathBuf::from)
            .ok_or_else(|| {
                failed(
                    "krusty: the target has Java sources, and compiling them needs JAVA_HOME\n"
                        .to_string(),
                )
            })?;
        unit.java
            .compile_into(&java_home, &unit.classpath, &unit.output_jar)
            .map_err(|error| failed(format!("krusty: {error}\n")))?
    } else {
        Vec::new()
    };
    krusty_cli::worker::package_resources(&unit.output_jar, &unit.resources)
        .map_err(|error| failed(format!("krusty: {error}\n")))?;

    // Bazel fails an action whose DECLARED outputs are missing, so both must exist.
    if let Some(abi_jar) = &unit.abi_jar {
        krusty_cli::worker::write_abi_jar(&unit.output_jar, abi_jar, &java_entries).map_err(
            |error| {
                failed(format!(
                    "krusty: cannot write {}: {error}\n",
                    abi_jar.display()
                ))
            },
        )?;
    }
    if let Some(cri_file) = &unit.cri_file {
        std::fs::write(cri_file, b"").map_err(|error| {
            failed(format!(
                "krusty: cannot write {}: {error}\n",
                cri_file.display()
            ))
        })?;
    }
    Ok(())
}

/// Compile one source set, as configured. Returns the number of emitted class files, or a rendered
/// error report.
///
/// kotlinc's syntax errors, which reject the command line before anything else, in its words.
fn argument_error_report(opts: &cli::Options) -> Option<String> {
    if opts.argument_errors.is_empty() {
        return None;
    }
    let mut report = String::new();
    for error in &opts.argument_errors {
        report.push_str(&format!("error: {}\n", kotlinc_arguments::render(error)));
    }
    report.push_str("info: use -help for more information\n");
    Some(report)
}

/// The options krusty reports and exits on before compiling: invalid ones, as kotlinc's `error:`
/// lines, and ones krusty refuses, as `krusty: error:` lines.
fn error_report(opts: &cli::Options) -> Option<String> {
    if opts.errors.is_empty() {
        return None;
    }
    Some(
        opts.errors
            .iter()
            .map(|error| {
                if opts.refusals.contains(error) {
                    format!("krusty: error: {error}\n")
                } else {
                    format!("error: {error}\n")
                }
            })
            .chain(
                opts.retired_version_error
                    .iter()
                    .map(|error| format!("error: {error}\n")),
            )
            .collect(),
    )
}

/// What a compilation reports once the command line parses: kotlinc's syntax warnings and its
/// `-XXLanguage` problems, then the options krusty skips.
fn parse_report(opts: &cli::Options) -> String {
    let mut report = String::new();
    for warning in &opts.argument_warnings {
        report.push_str(&format!(
            "warning: {}\n",
            kotlinc_arguments::render(warning)
        ));
    }
    for problem in &opts.language_feature_problems {
        let severity = if problem.is_error { "error" } else { "warning" };
        report.push_str(&format!(
            "{severity}: {}\n",
            kotlinc_arguments::render(&problem.message)
        ));
    }
    for ig in &opts.ignored {
        report.push_str(&format!("krusty: ignoring unsupported option '{ig}'\n"));
    }
    report
}

/// kotlinc reports the configuration errors, then the configuration warnings, some of which
/// `-Xwarning-level` may promote. Any error, or an error among the `-XXLanguage` problems the
/// [`parse_report`] holds, fails the invocation once everything is reported: the report is then
/// the error.
fn configuration_report(opts: &cli::Options) -> Result<String, String> {
    let mut report = String::new();
    let mut failed = opts
        .language_feature_problems
        .iter()
        .any(|problem| problem.is_error);
    let mut unconfigured_warning_under_werror = false;
    for error in &opts.configuration_errors {
        report.push_str(&format!("error: {error}\n"));
        failed = true;
    }
    for warning in &opts.warnings {
        let message =
            krusty::diag::render_message(warning.name, &warning.message, opts.diagnostic_names);
        match opts
            .warning_policy
            .command_line_disposition(warning.level_name())
        {
            cli::WarningDisposition::Warning => {
                report.push_str(&format!("warning: {message}\n"));
            }
            cli::WarningDisposition::Error => {
                report.push_str(&format!("error: {message}\n"));
                failed = true;
            }
            cli::WarningDisposition::Disabled => {}
            cli::WarningDisposition::WarningAndFail => {
                report.push_str(&format!("warning: {message}\n"));
                unconfigured_warning_under_werror = true;
            }
        }
    }
    if let Some(error) = &opts.retired_version_error {
        report.push_str(&format!("error: {error}\n"));
        failed = true;
    }
    if failed {
        return Err(report);
    }
    if unconfigured_warning_under_werror {
        report.push_str("error: warnings found and -Werror specified\n");
        return Err(report);
    }
    Ok(report)
}

/// Extracted from `main` so the Bazel persistent worker can run a compilation and REPORT its failure
/// instead of terminating: a worker that exits on a broken source takes the whole build's worker
/// process down with it.
pub fn compile(opts: &cli::Options, stderr: Printed<'_>) -> Result<usize, CompileError> {
    let report = configuration_report(opts)?;
    stderr(format_args!("{report}"));
    let report_fragment_notes = |stderr: Printed<'_>| {
        for note in &opts.fragment_library_notes {
            stderr(format_args!("info: {note}\n"));
        }
    };
    if opts.report_all_warnings {
        report_fragment_notes(stderr);
    }

    let version = match opts.kotlin_reference_version {
        Some(version) => version,
        None => krusty::kotlin_version::configured_target()
            .map_err(|error| format!("krusty: {error}\n"))?,
    };
    krusty::kotlin_version::validate_release(version)
        .map_err(|error| format!("krusty: {error}\n"))?;
    let mut diags = DiagSink::new();
    let mut sources = Vec::new();
    let mut stems = Vec::new();
    for path in &opts.sources {
        let src = std::fs::read_to_string(path)
            .map_err(|error| format!("krusty: cannot read {path}: {error}\n"))?;
        stems.push(file_stem(path));
        sources.push(src);
    }

    // Say so BEFORE an entry is silently dropped by the reader: a missing or unopenable jar
    // otherwise surfaces only as unresolved references with nothing pointing at the jar.
    for problem in cli::classpath_entry_problems(&opts.classpath) {
        stderr(format_args!("{problem}\n"));
    }
    opts.check_jdk_release().map_err(|errors| {
        errors
            .iter()
            .map(krusty::jvm::compilation_inputs::JdkReleaseError::report_line)
            .collect::<String>()
    })?;
    let inputs = opts
        .compilation_inputs()
        .map_err(|error| format!("krusty: {error}\n"))?;
    let effective_classpath = inputs.effective_classpath().to_vec();
    let plugins = opts.resolve_plugins_with_module_ir_host(&effective_classpath);
    for note in &plugins.notes {
        stderr(format_args!("info: {note}\n"));
    }
    // kotlinc announces the argument before it compiles anything.
    if opts.jvm_enable_preview {
        stderr(format_args!("info: using preview Java language features\n"));
    }
    if !plugins.errors.is_empty() {
        return Err(plugins
            .errors
            .iter()
            .map(|error| format!("error: {error}\n"))
            .collect::<String>()
            .into());
    }
    let hosted_plugins = plugins.hosted_jars;
    let hosted_options = plugins.hosted_options;
    let mut started_host = if hosted_plugins.is_empty() {
        None
    } else {
        if !opts.sources.iter().all(|path| path.ends_with(".kt")) {
            return Err(CompileError {
                report: "error: hosted compiler plugins are only supported on Kotlin-only compilations\n"
                    .to_string(),
                plugin_refusal: true,
            });
        }
        struct PrintedWriter<'a, 'b>(Printed<'a>, std::marker::PhantomData<&'b ()>);
        impl std::io::Write for PrintedWriter<'_, '_> {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                let text = String::from_utf8_lossy(buf);
                (self.0)(format_args!("{text}"));
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut writer = PrintedWriter(stderr, std::marker::PhantomData);
        let started = krusty_cli::plugin_host::start_hosted_plugins(
            version,
            &hosted_plugins,
            &hosted_options,
            &mut writer,
        )
        .map_err(|failure| match failure {
            krusty_cli::plugin_host::HostedPluginFailure::Refusal(message) => CompileError {
                report: format!("error: {message}\n"),
                plugin_refusal: true,
            },
            krusty_cli::plugin_host::HostedPluginFailure::CompilationError(message) => {
                CompileError {
                    report: format!("error: {message}\n"),
                    plugin_refusal: false,
                }
            }
        })?;
        Some(started)
    };
    let source_friend_paths = opts
        .sources
        .iter()
        .enumerate()
        .filter_map(|(index, source)| {
            opts.source_friend_paths
                .get(source)
                .map(|paths| (index as u32, paths.clone()))
        });
    let cp = std::sync::Arc::new(
        Classpath::new_with_friend_paths_and_jdk_release(
            effective_classpath,
            opts.friend_paths.clone(),
            inputs.ct_sym_release(),
        )
        .with_source_friend_paths(source_friend_paths),
    );
    // Construction is fallible: a corrupt selected dependency remains a terminal frontend
    // diagnostic and never becomes a queryable provider with an empty symbol index.
    let libraries = JvmLibraries::new(cp.clone()).map(|libraries| {
        libraries
            .with_api_version(opts.language_settings.api_version)
            .with_jsr305(opts.jsr305.clone())
            .with_concurrent_map_purely_implemented(
                opts.language_settings
                    .features
                    .has("ConcurrentMapPurelyImplemented"),
            )
    });
    let platform =
        krusty::frontend::PlatformProvider::jvm(libraries).with_native_plugins(match started_host
            .as_ref()
            .and_then(|started| started.status_plugin())
        {
            Some(status) => plugins.native.with_status_plugin(status),
            None => plugins.native,
        });
    let source_inputs = opts
        .sources
        .iter()
        .zip(&sources)
        .zip(&stems)
        .map(|((path, source), stem)| {
            let input = krusty::source::SourceInput::new(
                krusty::source::kind(Path::new(path))
                    .expect("CLI source collection must classify every source"),
                source,
            )
            .with_file_stem(stem);
            let input = match opts.source_fragments.get(path) {
                Some(fragment) => input.with_fragment(*fragment),
                None => input,
            };
            if opts.common_sources.contains(path) {
                input.common()
            } else {
                input
            }
        })
        .collect::<Vec<_>>();
    // The module name reaches diagnostics that spell it (an `expect` with no `actual` names the
    // module it looked in), never resolution.
    let session =
        krusty::features::Session::new(opts.language_settings.features.clone(), &opts.module_name);
    let session =
        session.with_actualization_past_frontend_errors(opts.actualizes_past_frontend_errors);
    let session = match opts.worker_threads {
        Some(threads) => session.with_worker_threads(threads),
        None => session,
    };
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &source_inputs,
        platform,
        &session,
        &mut diags,
    );

    // A `-jvm-target` sets the emitted class-file version (kotlinc's `jvmToolchain(25)` ⇒ v69).
    // Absent, the backend keeps krusty's v52 default.
    let backend = opts.jvm_backend(cp);
    // Each file's classes are staged as soon as they are emitted rather than held for the whole
    // module; nothing reaches `-d` unless the compilation succeeds.
    let mut output = StagedOutput::new(&opts.dest);
    let mut emitted = 0;
    if let Some(started) = started_host.as_mut().filter(|started| started.generates_ir) {
        if !diags.has_errors() {
            started
                .open_session(opts, &inputs)
                .map_err(|failure| match failure {
                    krusty_cli::plugin_host::HostedPluginFailure::Refusal(message) => {
                        CompileError {
                            report: format!("error: {message}\n"),
                            plugin_refusal: true,
                        }
                    }
                    krusty_cli::plugin_host::HostedPluginFailure::CompilationError(message) => {
                        CompileError {
                            report: format!("error: {message}\n"),
                            plugin_refusal: false,
                        }
                    }
                })?;
            krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin(
                analysis,
                &stems,
                &opts.sources,
                &backend,
                &mut *started
                    .host
                    .lock()
                    .expect("no thread panics while it holds the plugin host"),
                &mut diags,
                &mut |_, (rel, bytes)| {
                    if rel.ends_with(".class") {
                        emitted += 1;
                    }
                    output.write(&rel, &bytes);
                },
            );
        }
    } else {
        krusty::compiler::emit_analyzed_to(
            analysis,
            &stems,
            &backend,
            &mut diags,
            &mut |(rel, bytes)| {
                if rel.ends_with(".class") {
                    emitted += 1;
                }
                output.write(&rel, &bytes);
            },
        );
    }

    // Render each diagnostic against ITS OWN source file (by `Diagnostic::file`), once — not the
    // whole list against every file, which mis-attributed multi-file errors to the wrong source.
    let display_paths: Vec<String> = opts
        .sources
        .iter()
        .map(|path| cli::diagnostic_path(path))
        .collect();
    let rendered: Vec<(&str, &str)> = display_paths
        .iter()
        .zip(&sources)
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    // Apply named compiler-warning policy before deciding whether the frontend failed. A warning
    // promoted by `-Xwarning-level=<NAME>:error` is an ordinary source error; an explicit
    // `warning` level exempts that diagnostic from global `-Werror`, and `disabled` removes it.
    let mut compiler_warning_under_werror = false;
    let mut keep = |name, severity: &mut krusty::diag::Severity| {
        if *severity != krusty::diag::Severity::Warning {
            return true;
        }
        match opts.warning_policy.compiler_disposition(name) {
            cli::WarningDisposition::Disabled => false,
            cli::WarningDisposition::Warning => true,
            cli::WarningDisposition::Error => {
                *severity = krusty::diag::Severity::Error;
                true
            }
            cli::WarningDisposition::WarningAndFail => {
                compiler_warning_under_werror = true;
                true
            }
        }
    };
    diags
        .diags
        .retain_mut(|diagnostic| keep(diagnostic.name, &mut diagnostic.severity));
    diags
        .module_diagnostics
        .retain_mut(|diagnostic| keep(Some(diagnostic.name), &mut diagnostic.severity));

    if diags.has_errors() {
        let plugin_refusal = diags.failed_only_on_plugin_refusals();
        // Like kotlinc, a failed compilation reports its errors only, unless
        // `-Xreport-all-warnings` keeps its warnings too. `-Werror` adds no summary then: the
        // compilation has already failed on its errors.
        if !opts.report_all_warnings {
            diags
                .diags
                .retain(|diagnostic| diagnostic.severity == krusty::diag::Severity::Error);
            diags
                .module_diagnostics
                .retain(|diagnostic| diagnostic.severity == krusty::diag::Severity::Error);
        }
        return Err(CompileError {
            report: diags.render_all(&rendered, opts.diagnostic_names),
            plugin_refusal,
        });
    }
    // The same typed policy owns ordinary compiler and module warnings. Unlike command-line
    // configuration warnings, these are suppressed by `-nowarn`; `-Werror` reports them and fails
    // before any output is written.
    if compiler_warning_under_werror {
        // kotlinc reports unlocated module warnings before its -Werror summary, then the located
        // source warnings. Keep those three ledger segments distinct instead of prepending the
        // summary to the generic renderer (which owns module-before-source order for an ordinary
        // successful compilation).
        let module_warnings = std::mem::take(&mut diags.module_diagnostics);
        let mut report = String::new();
        for warning in module_warnings {
            report.push_str("warning: ");
            report.push_str(&warning.message(opts.diagnostic_names));
            report.push('\n');
        }
        report.push_str("error: warnings found and -Werror specified\n");
        report.push_str(&diags.render_all(&rendered, opts.diagnostic_names));
        return Err(report.into());
    }
    if !opts.report_all_warnings {
        report_fragment_notes(stderr);
    }
    stderr(format_args!(
        "{}",
        diags.render_all(&rendered, opts.diagnostic_names)
    ));

    output.commit().map_err(|error| {
        format!(
            "krusty: cannot write output to {}: {error}\n",
            opts.dest.display()
        )
    })?;
    Ok(emitted)
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("File")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRESSIVE: &str = "'-progressive' is meaningful only for the latest language version \
                               (2.4), while this build uses 2.3\nCompiler behavior in such mode \
                               is undefined; consider moving to the latest stable version or \
                               turning off progressive mode.";

    fn report(arguments: &[&str]) -> Result<String, String> {
        let mut argv = vec!["-progressive", "-language-version", "2.3"];
        argv.extend(arguments);
        argv.push("f.kt");
        let opts = cli::parse(argv.into_iter().map(str::to_string));
        // The boundary: krusty refuses the compilation itself.
        assert_eq!(
            opts.refusals,
            ["krusty does not implement the language feature \
              'ForbidExposingLessVisibleTypesInInline' selected by '-progressive'"],
            "{arguments:?}"
        );
        configuration_report(&opts)
    }

    /// The `-progressive` warning goes through the command-line warning policy under its kotlinc
    /// name. Each expected report is kotlinc 2.4.21's complete stderr for `fun main() {}` with the
    /// same arguments, and an `Err` is kotlinc's exit status 1 (measured). krusty itself refuses a
    /// `-progressive` build below the latest language version (it does not model every progressive
    /// feature), so this proves the policy over the report, not a compilation.
    #[test]
    fn the_progressive_warning_follows_its_named_level() {
        let warning = format!("warning: {PROGRESSIVE}\n");
        for (arguments, expected) in [
            (vec![], Ok(warning.clone())),
            (
                vec!["-Xwarning-level=COMPILER_ARGUMENTS_WARNING:disabled"],
                Ok(String::new()),
            ),
            (
                vec!["-Xwarning-level=COMPILER_ARGUMENTS_WARNING:warning"],
                Ok(warning.clone()),
            ),
            (
                vec!["-Xwarning-level=COMPILER_ARGUMENTS_WARNING:error"],
                Err(format!("error: {PROGRESSIVE}\n")),
            ),
            (
                vec!["-Werror"],
                Err(format!(
                    "{warning}error: warnings found and -Werror specified\n"
                )),
            ),
            (
                vec![
                    "-Werror",
                    "-Xwarning-level=COMPILER_ARGUMENTS_WARNING:warning",
                ],
                Ok(warning.clone()),
            ),
            (
                vec!["-Xrender-internal-diagnostic-names"],
                Ok(format!(
                    "warning: [COMPILER_ARGUMENTS_WARNING] {PROGRESSIVE}\n"
                )),
            ),
        ] {
            assert_eq!(report(&arguments), expected, "{arguments:?}");
        }
    }

    /// What a command line printed on each stream, and its exit status.
    fn ran(arguments: &[&str]) -> (String, String, i32) {
        let (mut stdout, mut stderr) = (String::new(), String::new());
        let status = run_compiler(
            arguments
                .iter()
                .map(|&argument| argument.to_owned())
                .collect(),
            &mut |text| stdout.push_str(&text.to_string()),
            &mut |text| stderr.push_str(&text.to_string()),
        );
        (stdout, stderr, status)
    }

    #[test]
    fn a_command_line_reports_to_its_caller_and_returns_its_exit_status() {
        assert_eq!(
            ran(&["-version"]),
            (format!("{}\n", cli::version_line()), String::new(), 0)
        );
        assert_eq!(
            ran(&[]),
            (
                String::new(),
                "krusty: no source files. Use -help for usage.\n".to_owned(),
                2
            )
        );
        assert_eq!(
            ran(&["-Xbackend-threads=-1", "A.kt"]),
            (
                String::new(),
                "error: -Xbackend-threads value cannot be negative\n".to_owned(),
                1
            )
        );
        let missing = "/krusty-no-such-directory/Missing.kt";
        let unreadable = std::fs::read_to_string(missing).expect_err("no such file");
        assert_eq!(
            ran(&[missing, "-no-stdlib", "-no-jdk"]),
            (
                String::new(),
                format!("krusty: cannot read {missing}: {unreadable}\n"),
                1
            )
        );
    }
}

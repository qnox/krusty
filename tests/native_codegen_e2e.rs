//! Kotlin to a native executable through krusty's OWN code generator and linker.
//!
//! The frontend produces checked common IR; the Cranelift backend lowers it to a relocatable
//! object; krusty's linker joins that with the runtime that was prebuilt when krusty itself was
//! built, and writes a static ELF executable — which is then RUN and its output compared. The
//! public C ABI is a header beside those objects, not a C translation of the program. Nothing here
//! inspects generated code, for the same reason the rest of the native track never did: code that
//! reads right and prints the wrong thing is exactly what a shape assertion cannot catch.
//!
//! Skips (never fails) when this build of krusty carries no prebuilt runtime for the host, which
//! happens when no C cross-compiler was available at krusty's build time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use krusty::backend::{Artifact, Backend as _};
use krusty::diag::DiagSink;
use krusty::source::SourceInput;
use krusty_native::{Arch, CraneliftBackend, NativeTarget, Os};

use super::common;

static NEXT_SCRATCH_ID: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "krusty-codegen-{tag}-{}-{}",
            std::process::id(),
            NEXT_SCRATCH_ID.fetch_add(1, Ordering::Relaxed),
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create scratch directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn executable(&self, target: NativeTarget) -> PathBuf {
        self.path().join(if target.os == Os::Windows {
            "program.exe"
        } else {
            "program"
        })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn concurrent_native_codegen_scratch_directories_are_unique() {
    const WORKERS: usize = 32;

    let start = std::sync::Arc::new(std::sync::Barrier::new(WORKERS));
    let workers = (0..WORKERS)
        .map(|_| {
            let start = std::sync::Arc::clone(&start);
            std::thread::spawn(move || {
                start.wait();
                let scratch = Scratch::new("parallel-uniqueness");
                scratch.path().to_owned()
            })
        })
        .collect::<Vec<_>>();
    let paths = workers
        .into_iter()
        .map(|worker| worker.join().expect("scratch allocation worker"))
        .collect::<std::collections::HashSet<_>>();

    assert_eq!(paths.len(), WORKERS);
}

fn host() -> Option<NativeTarget> {
    let target = NativeTarget::host()?;
    (krusty_native::can_link(target)
        && krusty::toolchain::stdlib_jar().is_some()
        && krusty::toolchain::jdk_modules().is_some())
    .then_some(target)
}

/// Compile `sources` with the Cranelift backend for `target`.
fn objects_of(artifacts: &[Artifact]) -> Vec<&[u8]> {
    artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect()
}

fn compile(sources: &[(&str, &str)], target: NativeTarget) -> (Vec<Artifact>, Vec<String>) {
    let (artifacts, diags) = compile_with_sink(sources, target);
    (artifacts, diags.diags.into_iter().map(|d| d.msg).collect())
}

fn compile_with_sink(sources: &[(&str, &str)], target: NativeTarget) -> (Vec<Artifact>, DiagSink) {
    // The JVM front end resolves against the classpath kotlinc would: the stdlib and the JDK.
    let classpath = std::sync::Arc::new(krusty::toolchain::stdlib_and_jdk_classpath());
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath)
            .expect("JVM provider initialization"),
    );
    let inputs = sources
        .iter()
        .map(|(stem, source)| SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    let stems = sources
        .iter()
        .map(|(stem, _)| (*stem).to_string())
        .collect::<Vec<_>>();
    let mut features = krusty::features::LangFeatures::from_environment();
    for (_, source) in sources {
        features.apply_source_directives(source);
    }
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target).verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), platform),
        &krusty::features::Session::from(features.clone()),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    (artifacts, diags)
}

/// Compile, link with krusty's linker, run, and return stdout.
fn run(source: &str) -> String {
    let target = host().expect("checked by the caller");
    let (artifacts, diagnostics) = compile(&[("Main", source)], target);
    assert!(
        diagnostics.is_empty(),
        "the code generator rejected the program: {diagnostics:?}"
    );
    let objects = objects_of(&artifacts);
    assert!(!objects.is_empty(), "no object was emitted");
    let image = krusty_native::link_program(&objects, target)
        .unwrap_or_else(|error| panic!("krusty's linker must link the program: {error}"));

    let scratch = Scratch::new("run");
    let executable = scratch.executable(target);
    std::fs::write(&executable, &image).expect("write executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
    }
    // `env_clear`: no PATH, no JAVA_HOME — nothing but the binary itself.
    let output = common::run_freshly_written(std::process::Command::new(&executable).env_clear())
        .expect("run the built executable");
    assert!(
        output.status.success(),
        "the built executable must exit cleanly: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn hello_world_runs_through_krustys_own_code_generator_and_linker() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    assert_eq!(
        run("fun main() {\n    println(\"Hello, world!\")\n}\n"),
        "Hello, world!\n"
    );
}

#[test]
fn the_executable_is_a_static_elf_with_no_interpreter() {
    let target = NativeTarget::new(Arch::X86_64, Os::Linux);
    if !krusty_native::can_link(target) {
        eprintln!("skipping: this build of krusty has no prebuilt runtime for {target}");
        return;
    }
    let (artifacts, diagnostics) = compile(&[("Main", "fun main() { println(\"hi\") }")], target);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let names = artifacts
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    assert!(
        names.iter().filter(|name| name.ends_with(".o")).count() >= 1
            && names.iter().any(|name| name.ends_with(".h"))
            && names
                .iter()
                .all(|name| name.ends_with(".o") || name.ends_with(".h")),
        "the code generator emits relocatable objects and a C ABI header, never C source: {names:?}"
    );
    let objects = objects_of(&artifacts);
    let image = krusty_native::link_program(&objects, target).expect("link");
    assert_eq!(&image[..4], b"\x7fELF");
    assert_eq!(
        image[16], 2,
        "ET_EXEC: a static executable, not a relocatable or a PIE"
    );
    assert_eq!(
        u16::from_le_bytes([image[18], image[19]]),
        target.arch.elf_machine()
    );
    // Two PT_LOAD program headers and no PT_INTERP: nothing loads this but the kernel.
    assert_eq!(
        u16::from_le_bytes([image[56], image[57]]),
        2,
        "program header count"
    );
    for i in 0..2 {
        let off = 64 + 56 * i;
        assert_eq!(
            u32::from_le_bytes(image[off..off + 4].try_into().unwrap()),
            1,
            "PT_LOAD"
        );
    }
}

/// The ELF header's `e_machine`: what architecture a binary is for.
fn elf_machine(image: &[u8]) -> u16 {
    u16::from_le_bytes([image[18], image[19]])
}

#[test]
fn one_host_links_a_static_executable_for_every_supported_architecture() {
    if krusty::toolchain::stdlib_jar().is_none() || krusty::toolchain::jdk_modules().is_none() {
        eprintln!("skipping: needs the Kotlin stdlib and a JDK");
        return;
    }
    // The Go property, now with nothing but krusty in the loop: the code generator emits each
    // architecture's object and krusty's linker joins it with that architecture's prebuilt
    // runtime. Every produced binary is asserted to be for the architecture asked for; the host's
    // is also RUN. The others cannot be executed here (no emulator), so for them the assertion is
    // that the link resolved every symbol and every relocation — a wrong relocation kind or an
    // out-of-range field fails the link, not the run. The program uses a class hierarchy so the
    // descriptors, vtables and constructor path are cross-compiled too, not only straight code.
    let mut linked = Vec::new();
    for &target in NativeTarget::ALL {
        if !krusty_native::can_link(target) {
            eprintln!("skipping {target}: no prebuilt runtime in this build");
            continue;
        }
        let (artifacts, diagnostics) = compile(
            &[(
                "Main",
                "open class Greeting(val who: String) { open fun text(): String = \"Hello, $who!\" }\n\
                 class Counted(who: String, val n: Long) : Greeting(who) {\n\
                 \x20   override fun text(): String = super.text() + \" $n\"\n\
                 }\n\
                 fun fib(n: Int): Int = if (n < 2) n else fib(n - 1) + fib(n - 2)\n\
                 fun main() {\n\
                 \x20   var total = 0L\n\
                 \x20   for (i in 1..10) { if (i % 2 == 0) continue; total = total + fib(i) }\n\
                 \x20   val g: Greeting = Counted(\"world\", total)\n\
                 \x20   println(g.text())\n\
                 }\n",
            )],
            target,
        );
        assert!(diagnostics.is_empty(), "{target}: {diagnostics:?}");
        let objects = objects_of(&artifacts);
        let image = krusty_native::link_program(&objects, target)
            .unwrap_or_else(|error| panic!("linking for {target} must succeed: {error}"));
        match target.os {
            Os::Linux => {
                assert_eq!(&image[..4], b"\x7fELF", "{target}");
                assert_eq!(image[16], 2, "{target}: ET_EXEC");
                assert_eq!(
                    elf_machine(&image),
                    target.arch.elf_machine(),
                    "{target}: wrong machine"
                );
            }
            Os::MacOs => {
                assert_eq!(&image[..4], b"\xcf\xfa\xed\xfe", "{target}: Mach-O 64");
                assert_eq!(&image[4..8], b"\x0c\0\0\x01", "{target}: CPU_TYPE_ARM64");
            }
            Os::Windows => {
                assert_eq!(&image[..2], b"MZ");
                let offset = u32::from_le_bytes(image[60..64].try_into().unwrap()) as usize;
                assert_eq!(&image[offset..offset + 6], b"PE\0\0\x64\x86");
            }
        }
        if Some(target) == NativeTarget::host() {
            let scratch = Scratch::new(&format!("cross-{target}"));
            let executable = scratch.executable(target);
            std::fs::write(&executable, &image).expect("write");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
            let output =
                common::run_freshly_written(std::process::Command::new(&executable).env_clear())
                    .expect("run");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "Hello, world! 55\n",
                "{target}"
            );
        }
        linked.push(target);
    }
    assert!(
        linked.len() > 1,
        "cross-compilation is a requirement, not a bonus: only {linked:?} could be linked"
    );
}

#[test]
fn arithmetic_locals_and_control_flow_run() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    assert_eq!(run("fun main() { println(1 + 2) }"), "3\n");
    assert_eq!(
        run("fun main() {\n\
             \x20   var i = 0\n\
             \x20   while (i < 3) { println(i); i = i + 1 }\n\
             }\n"),
        "0\n1\n2\n",
        "a `while` with a mutable local"
    );
    assert_eq!(
        run("fun main() { for (i in 1..3) println(i) }"),
        "1\n2\n3\n",
        "a lowered `for`: its step is a statement update and its overflow guard a labeled `break`"
    );
    assert_eq!(
        run("fun main() {\n\
             \x20   var i = 0\n\
             \x20   do { i = i + 1; if (i == 2) continue; println(i) } while (i < 4)\n\
             \x20   outer@ for (a in 1..3) { for (b in 1..3) { if (b == 2) break@outer; println(\"$a$b\") } }\n\
             }\n"),
        "1\n3\n4\n11\n",
        "`do…while`, `continue`, and a labeled `break` out of a nested loop"
    );
}

#[test]
fn a_function_call_and_recursion_run() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    assert_eq!(
        run(
            "fun greet(name: String): String = \"Hello, \" + name + \"!\"\n\
             fun main() { println(greet(\"world\")) }\n"
        ),
        "Hello, world!\n"
    );
    assert_eq!(
        run(
            "fun fib(n: Int): Int = if (n < 2) n else fib(n - 1) + fib(n - 2)\n\
             fun main() { println(fib(10)) }\n"
        ),
        "55\n",
        "`if` in expression position, and a self-recursive call"
    );
    assert_eq!(
        run("fun sign(n: Int): String {\n\
             \x20   if (n < 0) return \"negative\"\n\
             \x20   return when { n == 0 -> \"zero\"; else -> \"positive\" }\n\
             }\n\
             fun main() { println(sign(-3)); println(sign(0)); println(sign(7)) }\n"),
        "negative\nzero\npositive\n",
        "an early `return` inside an `if` leaves the arm with no edge to the merge"
    );
}

#[test]
fn a_string_template_renders_its_values() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    assert_eq!(
        run("fun main() {\n\
             \x20   val n = 5\n\
             \x20   val flag = true\n\
             \x20   println(\"n = $n, twice = ${n * 2}, $flag, ${'c'}, ${10L}\")\n\
             \x20   println(\"$n\")\n\
             }\n"),
        "n = 5, twice = 10, true, c, 10\n5\n"
    );
}

#[test]
fn non_ascii_text_survives_the_round_trip() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    assert_eq!(
        run("fun main() { println(\"héllo → 世界 1\") }"),
        "héllo → 世界 1\n"
    );
}

#[test]
fn integer_arithmetic_follows_kotlin_where_the_machine_traps_or_wraps_differently() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Every value goes through a function so the answer cannot come from constant folding in the
    // frontend. These are the cases where the machine's own instruction would trap (`idiv` on
    // `MIN_VALUE / -1`), ignore the count, or wrap differently from Kotlin.
    let program = "fun add(a: Int, b: Int): Int = a + b\n\
                   fun negate(a: Int): Int = -a\n\
                   fun divide(a: Int, b: Int): Int = a / b\n\
                   fun remainder(a: Int, b: Int): Int = a % b\n\
                   fun shiftLeft(a: Int, bits: Int): Int = a shl bits\n\
                   fun shiftRight(a: Int, bits: Int): Int = a shr bits\n\
                   fun shiftRightUnsigned(a: Int, bits: Int): Int = a ushr bits\n\
                   fun wide(a: Long, b: Long): Long = a * b\n\
                   fun narrow(a: Byte, b: Byte): Int = a + b\n\
                   fun main() {\n\
                   \x20   val min = -2147483647 - 1\n\
                   \x20   println(add(2147483647, 1))\n\
                   \x20   println(negate(min))\n\
                   \x20   println(divide(min, -1))\n\
                   \x20   println(remainder(-7, 3))\n\
                   \x20   println(shiftLeft(1, 32))\n\
                   \x20   println(shiftRight(-16, 2))\n\
                   \x20   println(shiftRightUnsigned(-1, 28))\n\
                   \x20   println(wide(4000000000L, 3L))\n\
                   \x20   println(narrow(100, 100))\n\
                   }\n";
    assert_eq!(
        run(program),
        "-2147483648\n-2147483648\n-2147483648\n-1\n1\n-4\n15\n12000000000\n200\n",
        "Kotlin wraps on overflow, masks shift counts, and widens `Byte + Byte` to `Int`"
    );
}

#[test]
fn comparisons_and_boolean_logic_run() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    assert_eq!(
        run("fun bigger(a: Double, b: Double): Boolean = a > b\n\
             fun between(x: Int, lo: Int, hi: Int): Boolean = x >= lo && x <= hi\n\
             fun either(a: Boolean, b: Boolean): Boolean = a || b\n\
             fun order(a: Char, b: Char): Int = a.compareTo(b)\n\
             fun main() {\n\
             \x20   println(bigger(2.5, 1.5))\n\
             \x20   println(bigger(1.5, 2.5))\n\
             \x20   println(between(5, 1, 10))\n\
             \x20   println(between(15, 1, 10))\n\
             \x20   println(either(false, true))\n\
             \x20   println(order('a', 'b'))\n\
             \x20   println(1L == 1L)\n\
             \x20   println(2 != 2)\n\
             }\n"),
        "true\nfalse\ntrue\nfalse\ntrue\n-1\ntrue\nfalse\n"
    );
}

#[test]
fn a_null_check_and_identity_stay_pointer_comparisons() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `x == null` is `x === null` in Kotlin — no `equals` is ever called, so it must not go through
    // the runtime's structural comparison (which would be a call on a null receiver). `===` is
    // address identity on references, and stays one even when the two values are equal.
    assert_eq!(
        run("fun build(n: Int): String = \"value-$n\"\n\
             fun main() {\n\
             \x20   val s: String? = build(1)\n\
             \x20   val n: String? = null\n\
             \x20   println(s == null)\n\
             \x20   println(n == null)\n\
             \x20   println(n != null)\n\
             \x20   println(s === s)\n\
             \x20   println(build(1) === build(1))\n\
             \x20   println(build(1) == build(1))\n\
             }\n"),
        "false\ntrue\nfalse\ntrue\nfalse\ntrue\n",
        "`===` compares addresses where `==` compares contents"
    );
}

#[test]
fn an_unsupported_construct_is_declined_with_a_diagnostic() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // `kotlin.Result` stands in here, because it is the largest remaining cluster on the backlog.
    // The contract under test is not WHICH construct is refused but that the backend SAYS so —
    // emitting a partial object that links and misbehaves would be far worse than refusing.
    //
    // It has been `try`/`finally`, then an unsigned RANGE, then an unsigned `downTo` as a loop
    // HEADER, then `downTo` as a VALUE — each of which now lowers. A decline test has to name
    // something still declined, so this moves as the backlog does, and it moving is the point:
    // each time, the thing it named became supported.
    let (artifacts, diagnostics) = compile(
        &[(
            "Main",
            "fun main() {\n\
             \x20   println(runCatching { 1 }.getOrNull())\n\
             }\n",
        )],
        target,
    );
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.contains("native backend does not support")),
        "expected a declining diagnostic, got {diagnostics:?}"
    );
    assert!(
        artifacts.is_empty(),
        "a declined file must emit no object: {:?}",
        artifacts.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
}

/// Compile `sources` for the host and render every diagnostic as `file:line:column: …`, in
/// emission order, against the files they belong to.
fn rendered_diagnostics(sources: &[(&str, &str)], target: NativeTarget) -> (Vec<Artifact>, String) {
    let (artifacts, diags) = compile_with_sink(sources, target);
    let files: Vec<(String, &str)> = sources
        .iter()
        .map(|(stem, text)| (format!("{stem}.kt"), *text))
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), *text))
        .collect();
    (
        artifacts,
        diags.render_all(&files, krusty::diag::DiagnosticNames::Hidden),
    )
}

#[test]
fn declines_with_the_same_message_are_reported_at_each_ones_own_position() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // The same still-declined construct twice, at different lines and columns, in the second file
    // of a module and below code that lowers. A file stops at its first decline, so it reports the
    // first occurrence once; with that one gone, the second is reported at its own position. The
    // message is identical both times: only the node decides where it lands.
    let helpers = "package demo\nfun one(): Int = 1\n";
    let both = "package demo\n\nfun main() {\n    println(one())\n  val a = runCatching { 1 }.getOrNull()\n    val x = 2; println(runCatching { x }.getOrNull())\n}\n";
    let second = "package demo\n\nfun main() {\n    println(one())\n  val a = 1\n    val x = 2; println(runCatching { x }.getOrNull())\n}\n";
    let (artifacts, rendered) =
        rendered_diagnostics(&[("Helpers", helpers), ("Main", both)], target);
    assert_eq!(
        rendered,
        "Main.kt:5:11: error: krusty: the native backend does not support the member `kotlin.Result.getOrNull` yet\n  val a = runCatching { 1 }.getOrNull()\n          ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
    assert!(artifacts.iter().all(|(name, _)| name != "Main.o"));
    let (_, rendered) = rendered_diagnostics(&[("Helpers", helpers), ("Main", second)], target);
    assert_eq!(
        rendered,
        "Main.kt:6:24: error: krusty: the native backend does not support the member `kotlin.Result.getOrNull` yet\n    val x = 2; println(runCatching { x }.getOrNull())\n                       ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
}

#[test]
fn a_decline_nested_in_lowered_expressions_is_reported_at_the_innermost_one() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // The decline surfaces through the argument list, `listOf`, the `println` call and the
    // statement around them; the node it names is the innermost one, the `getOrNull` call.
    let main = "fun main() {\n    println(listOf(1, runCatching { 2 }.getOrNull()))\n}\n";
    let (_, rendered) = rendered_diagnostics(&[("Main", main)], target);
    assert_eq!(
        rendered,
        "Main.kt:2:23: error: krusty: the native backend does not support the member `kotlin.Result.getOrNull` yet\n    println(listOf(1, runCatching { 2 }.getOrNull()))\n                      ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
}

#[test]
fn a_library_module_defines_no_entry_point() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    let (artifacts, diagnostics) =
        compile(&[("Greeter", "fun greet(): String = \"hi\"\n")], target);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        artifacts.iter().any(|(name, _)| name == "Greeter.o"),
        "{:?}",
        artifacts.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
    // A module with no `main` is a library; inventing an entry point for it would produce a program
    // that silently does nothing. Linked alone, the runtime's `_start` has nothing to call.
    let objects = objects_of(&artifacts);
    match krusty_native::link_program(&objects, target) {
        Err(krusty_native::ProgramLinkError::UndefinedSymbol(symbol)) => {
            assert_eq!(symbol, "kt_program_entry");
        }
        other => panic!("a library must not link into a program: {other:?}"),
    }
}

#[test]
fn a_program_that_allocates_heavily_runs_under_collection() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Each iteration builds a fresh string through a template — several heap objects, all garbage
    // by the next iteration except the one `last` holds. 200,000 iterations is tens of megabytes
    // of allocation, far past the collector's threshold, so this runs through many automatic
    // collections with `last` and the literals rooted in registers and stack slots the whole time
    // — the conservative root scan has to find them where Cranelift put them.
    assert_eq!(
        run("fun main() {\n\
             \x20   var i = 0\n\
             \x20   var last = \"\"\n\
             \x20   while (i < 200000) {\n\
             \x20       last = \"item-$i:${i * 2}\"\n\
             \x20       i = i + 1\n\
             \x20   }\n\
             \x20   println(last)\n\
             \x20   println(\"done after $i\")\n\
             }\n"),
        "item-199999:399998\ndone after 200000\n"
    );
}

#[test]
fn the_same_source_produces_the_same_object_for_a_given_target() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // Reproducibility is what the build layer's content-addressed cache assumes
    // (`docs/BUILD_AND_NATIVE_PLAN.md`, phase 5), and with no other compiler in the loop the whole
    // object is krusty's to pin — not only the source it used to emit.
    let program = "fun fib(n: Int): Int = if (n < 2) n else fib(n - 1) + fib(n - 2)\n\
                   fun main() { for (i in 1..5) println(\"$i: ${fib(i)}\") }\n";
    let first = compile(&[("Main", program)], target).0;
    let second = compile(&[("Main", program)], target).0;
    assert!(!first.is_empty());
    assert_eq!(first, second, "code generation must be deterministic");
}

#[test]
fn a_string_literal_with_an_unpaired_surrogate_is_declined() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // Kotlin admits a lone surrogate in a string; UTF-8 cannot encode one and the runtime's strings
    // are UTF-8. Emitting some other bytes would be a silent miscompilation, so the file declines.
    let (artifacts, diagnostics) =
        compile(&[("Main", "fun main() { println(\"\\uD800\") }")], target);
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.contains("unpaired surrogate")),
        "expected the backend to decline, got {diagnostics:?}"
    );
    assert!(artifacts.is_empty());
}

#[test]
fn identity_equality_on_primitives_compares_values() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `===` between two `Long`s is value equality in Kotlin (identity on primitives is `==`, with
    // a deprecation warning). Boxing each side and comparing the boxes would answer `false`.
    assert_eq!(
        run("fun id(x: Long) = x\n\
             fun add(a: Long, b: Long) = a + b\n\
             fun main() {\n\
             \x20   println(id(0L) === id(0L))\n\
             \x20   println(id(add(123456789L, 1L)) !== id(123456790L))\n\
             \x20   val s = \"x\"\n\
             \x20   println(s === s)\n\
             }\n"),
        "true\nfalse\ntrue\n"
    );
}

#[test]
fn an_unsigned_integer_is_not_the_signed_one_sharing_its_bits() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `UInt` is a value class over `Int`, and common lowering erases it to the `Int` it wraps.
    // These are the two questions that erasure answers wrongly if nothing else is done: a boxed
    // one must not BE an `Int`, and printing one must not print the signed number sharing its
    // bits. The whole family was declined until both could be answered.
    assert_eq!(
        run("fun same(x: UInt) = x as? Int\n             fun main() {\n             \x20   println(same(1u) == null)\n             \x20   println(UInt.MAX_VALUE)\n             \x20   println(ULong.MAX_VALUE)\n             \x20   println(UByte.MAX_VALUE)\n             }\n"),
        "true\n4294967295\n18446744073709551615\n255\n"
    );
}

#[test]
fn top_level_properties_initialize_before_main_and_hold_their_values() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Initializers run in declaration order, before the entry function — where the JVM would have
    // run the facade's `<clinit>`. `tag` prints as each one is evaluated, so a reordering shows up
    // in the output, and `derived` reads `base`, which only works if `base` was assigned first.
    assert_eq!(
        run("fun tag(s: String, n: Int): Int { println(s); return n }\n\
             val base: Int = tag(\"base\", 4)\n\
             val derived: Int = base * 10\n\
             var counter: Int = 0\n\
             val name: String = \"kotlin\"\n\
             fun bump(): Int { counter = counter + 1; return counter }\n\
             fun main() {\n\
             \x20   println(base)\n\
             \x20   println(derived)\n\
             \x20   println(name)\n\
             \x20   println(bump())\n\
             \x20   println(bump())\n\
             \x20   counter = 40\n\
             \x20   println(bump())\n\
             }\n"),
        "base\n4\n40\nkotlin\n1\n2\n41\n"
    );
}

#[test]
fn a_top_level_property_is_a_collector_root() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `kept` holds a HEAP string (built by a template, so it is not a literal in static storage)
    // and nothing else references it: only the registered global root keeps it alive. The loop
    // then allocates far past the collection threshold, so the string survives many collections
    // with its slot as its sole root. Without `kt_gc_add_global_root` this printed reused bytes.
    assert_eq!(
        run("val kept: String = \"kept-${1 + 1}\"\n\
             var last: String = \"\"\n\
             fun main() {\n\
             \x20   var i = 0\n\
             \x20   while (i < 100000) {\n\
             \x20       last = \"garbage-$i\"\n\
             \x20       i = i + 1\n\
             \x20   }\n\
             \x20   println(kept)\n\
             \x20   println(last)\n\
             }\n"),
        "kept-2\ngarbage-99999\n"
    );
}

#[test]
fn a_top_level_property_with_custom_accessors_runs_their_bodies() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `doubled` has no storage at all — a read is a call. `guarded` has storage and both accessors
    // written in source; `field` inside them is the backing slot, not a recursive accessor call.
    assert_eq!(
        run("var backing: Int = 3\n\
             val doubled: Int get() = backing * 2\n\
             var guarded: Int = 1\n\
             \x20   get() = field + 100\n\
             \x20   set(v) { field = if (v < 0) 0 else v }\n\
             fun main() {\n\
             \x20   println(doubled)\n\
             \x20   backing = 5\n\
             \x20   println(doubled)\n\
             \x20   println(guarded)\n\
             \x20   guarded = -7\n\
             \x20   println(guarded)\n\
             \x20   guarded = 7\n\
             \x20   println(guarded)\n\
             }\n"),
        "6\n10\n101\n100\n107\n"
    );
}

#[test]
fn structural_equality_on_references_asks_the_receiver() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `==` on references is `equals`, not an address comparison: two separately built strings with
    // the same text are equal, a class with an overridden `equals` answers for itself, one without
    // falls back to identity, and `null` equals only `null`. Every value here is built at runtime
    // so no literal can be shared into a false positive.
    assert_eq!(
        run("class Point(val x: Int, val y: Int) {\n\
             \x20   override fun equals(other: Any?): Boolean = other is Point && other.x == x && other.y == y\n\
             \x20   override fun hashCode(): Int = x * 31 + y\n\
             }\n\
             class Opaque(val v: Int)\n\
             fun build(n: Int): String = \"value-$n\"\n\
             fun main() {\n\
             \x20   println(build(1) == build(1))\n\
             \x20   println(build(1) == build(2))\n\
             \x20   println(Point(1, 2) == Point(1, 2))\n\
             \x20   println(Point(1, 2) == Point(3, 4))\n\
             \x20   println(Point(1, 2) != Point(3, 4))\n\
             \x20   println(Opaque(1) == Opaque(1))\n\
             \x20   val o = Opaque(1)\n\
             \x20   println(o == o)\n\
             \x20   val missing: String? = null\n\
             \x20   println(missing == build(1))\n\
             \x20   println(build(1) == missing)\n\
             \x20   val boxed: Int? = 5\n\
             \x20   println(boxed == 5)\n\
             \x20   println(boxed == 6)\n\
             }\n"),
        "true\nfalse\ntrue\nfalse\ntrue\nfalse\ntrue\nfalse\nfalse\ntrue\nfalse\n"
    );
}

#[test]
fn a_when_whose_arms_have_different_types_is_carried_as_a_reference() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `when (s) { "a" -> 1; else -> null }` is `Int?`. Taking the first arm's type would carry it
    // as `Int` and store the `null` arm's pointer into a 32-bit slot — so the result is a
    // reference whenever the arms' carriers disagree, and the `Int` arm boxes on its way out.
    assert_eq!(
        run("fun pick(s: String): Int? = when (s) {\n\
             \x20   \"a\" -> 1\n\
             \x20   \"b\" -> 2\n\
             \x20   else -> null\n\
             }\n\
             fun describe(n: Int): Any = if (n > 0) n else \"negative\"\n\
             fun main() {\n\
             \x20   println(pick(\"a\"))\n\
             \x20   println(pick(\"b\"))\n\
             \x20   println(pick(\"z\"))\n\
             \x20   println(pick(\"z\") == null)\n\
             \x20   println(pick(\"a\") == 1)\n\
             \x20   println(describe(5))\n\
             \x20   println(describe(-5))\n\
             }\n"),
        "1\n2\nnull\ntrue\ntrue\n5\nnegative\n"
    );
}

#[test]
fn boxing_a_small_value_hands_out_the_same_object() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Kotlin lets a program observe box identity for small values (`===` on two boxings of `true`
    // is true), because both the JVM and Kotlin/Native cache them. The cached range is the JVM's:
    // -128..127 for the integer types and both `Boolean`s. Above it, identity is unspecified and
    // only equality is asserted here.
    assert_eq!(
        run("fun boxed(b: Boolean): Any = b\n\
             fun boxedInt(n: Int): Any = n\n\
             fun main() {\n\
             \x20   println(boxed(true) === boxed(true))\n\
             \x20   println(boxed(false) === boxed(false))\n\
             \x20   println(boxed(true) === boxed(false))\n\
             \x20   println(boxed(true) == boxed(true))\n\
             \x20   println(boxedInt(127) === boxedInt(127))\n\
             \x20   println(boxedInt(-128) === boxedInt(-128))\n\
             \x20   println(boxedInt(5) === boxedInt(6))\n\
             \x20   println(boxedInt(1000) == boxedInt(1000))\n\
             \x20   println(boxedInt(42))\n\
             \x20   println(boxedInt(1000))\n\
             }\n"),
        "true\ntrue\nfalse\ntrue\ntrue\ntrue\nfalse\ntrue\n42\n1000\n"
    );
}

#[test]
fn a_long_outside_the_cache_is_not_confused_with_one_inside_it() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // The cache slot is picked by the WHOLE value. Each `Long` here has a low word that lands in
    // -128..127 while the value does not — `Long.MIN_VALUE`'s low word is zero, `Long.MAX_VALUE`'s
    // is -1, and `1L shl 32` is zero again — so a slot chosen from the low word alone would hand
    // back whatever was cached for that small number, and the value would come out changed.
    assert_eq!(
        run("fun boxed(n: Long): Any = n\n\
             fun main() {\n\
             \x20   println(boxed(0L))\n\
             \x20   println(boxed(Long.MIN_VALUE))\n\
             \x20   println(boxed(-1L))\n\
             \x20   println(boxed(Long.MAX_VALUE))\n\
             \x20   println(boxed(1L shl 32))\n\
             \x20   println(boxed(0L) === boxed(0L))\n\
             \x20   println(boxed(Long.MIN_VALUE) == boxed(Long.MIN_VALUE))\n\
             \x20   println(boxed(0L) == boxed(Long.MIN_VALUE))\n\
             }\n"),
        "0\n-9223372036854775808\n-1\n9223372036854775807\n4294967296\ntrue\ntrue\nfalse\n"
    );
}

#[test]
fn a_not_null_assertion_passes_a_value_through_and_fails_on_null() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    assert_eq!(
        run(
            "fun maybe(n: Int): String? = if (n > 0) \"value-$n\" else null\n\
             fun boxed(n: Int): Int? = if (n > 0) n else null\n\
             fun main() {\n\
             \x20   println(maybe(1)!!)\n\
             \x20   println(boxed(7)!! + 1)\n\
             }\n"
        ),
        "value-1\n8\n"
    );
    // On null it must fail loudly rather than carry the null onward: there are no exceptions yet,
    // so the honest realization is a diagnosable exit naming what happened.
    let (artifacts, diagnostics) = compile(
        &[(
            "Main",
            "fun maybe(n: Int): String? = if (n > 0) \"value-$n\" else null\n\
             fun main() { println(\"before\"); println(maybe(0)!!) }\n",
        )],
        target,
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let objects = objects_of(&artifacts);
    let image = krusty_native::link_program(&objects, target).expect("link");
    let scratch = Scratch::new("notnull");
    let executable = scratch.executable(target);
    std::fs::write(&executable, &image).expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = common::run_freshly_written(std::process::Command::new(&executable).env_clear())
        .expect("run");
    assert!(!output.status.success(), "a `!!` on null must not continue");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "before\n");
    // `!!` raises Kotlin's `NullPointerException`, which a program may CATCH; uncaught, it reaches
    // the entry and is reported there. kotlinc gives that exception no message, and neither does
    // this — `null as T` is the one that names a type, and the two are observably different.
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("kotlin.NullPointerException"),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_slice_between_the_halves_of_one_character_keeps_the_selected_utf16_units() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // Kotlin lets a program cut a surrogate pair in half and answers with an unpaired surrogate.
    // The runtime retains that UTF-16 unit in its three-byte WTF-8 spelling rather than rejecting
    // the program or replacing the value.
    let (artifacts, diagnostics) = compile(
        &[(
            "Main",
            "fun main() {\n\
             \x20   val wide = \"a\\uD834\\uDD1Eb\"\n\
             \x20   println(\"before\")\n\
             \x20   println(wide.substring(0, 2))\n\
             }\n",
        )],
        target,
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let objects = objects_of(&artifacts);
    let image = krusty_native::link_program(&objects, target).expect("link");
    let scratch = Scratch::new("surrogate");
    let executable = scratch.executable(target);
    std::fs::write(&executable, &image).expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = common::run_freshly_written(std::process::Command::new(&executable).env_clear())
        .expect("run");
    assert!(output.status.success(), "stderr: {:?}", output.stderr);
    assert_eq!(output.stdout, b"before\na\xed\xa0\xb4\n");
    assert!(output.stderr.is_empty(), "stderr: {:?}", output.stderr);
}

#[test]
fn a_throw_a_program_wrote_stops_it_and_says_what_happened() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // The half that matters: a `TODO`, an `error` or a failed `require` must STOP the program. A
    // Kotlin exception is not catchable on this target — `try` declines whole — so the realization
    // is a diagnosable exit, and what it says has to name what the program asked for.
    for (source, expected) in [
        (
            "fun main() { println(\"before\"); TODO(\"the rest of it\") }\n",
            "An operation is not implemented: the rest of it",
        ),
        (
            "fun main() { println(\"before\"); TODO() }\n",
            "An operation is not implemented.",
        ),
        (
            "fun main() { println(\"before\"); error(\"nothing to do\") }\n",
            "nothing to do",
        ),
        (
            "fun main() { println(\"before\"); require(1 > 2) }\n",
            "Failed requirement.",
        ),
        (
            "fun main() { println(\"before\"); check(1 > 2) }\n",
            "Check failed.",
        ),
    ] {
        let (artifacts, diagnostics) = compile(&[("Main", source)], target);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
        let objects = objects_of(&artifacts);
        let image = krusty_native::link_program(&objects, target).expect("link");
        let scratch = Scratch::new("throw");
        let executable = scratch.executable(target);
        std::fs::write(&executable, &image).expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output =
            common::run_freshly_written(std::process::Command::new(&executable).env_clear())
                .expect("run");
        assert!(
            !output.status.success(),
            "{source}: a throw must not continue"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "before\n",
            "{source}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{source}: stderr {:?} does not name {expected:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn a_lambda_is_an_object_that_can_be_passed_called_and_returned() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A function value crosses a call boundary, is stored in a local, and is invoked through a
    // parameter that knows only its arity — so every function value of an arity has to be callable
    // one way, which is what the boxing convention at the thunk is for.
    assert_eq!(
        run("fun applyTo(f: (Int) -> Int, n: Int): Int = f(n)\n\
             fun twice(f: (Int) -> Int, n: Int): Int = f(f(n))\n\
             fun adder(by: Int): (Int) -> Int = { x -> x + by }\n\
             fun main() {\n\
             \x20   val inc = { x: Int -> x + 1 }\n\
             \x20   println(applyTo(inc, 5))\n\
             \x20   println(twice(inc, 5))\n\
             \x20   println(applyTo(adder(10), 5))\n\
             \x20   println(applyTo({ x -> x * x }, 7))\n\
             \x20   val join = { a: String, b: String -> a + b }\n\
             \x20   println(join(\"na\", \"me\"))\n\
             \x20   val nothing = { }\n\
             \x20   nothing()\n\
             \x20   println(\"done\")\n\
             }\n"),
        "6\n7\n15\n49\nname\ndone\n"
    );
}

#[test]
fn a_lambda_captures_a_mutable_local_by_reference() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A captured `var` is one cell shared by the closure and the frame that made it, not a copy:
    // writes on either side are visible to the other. A captured `val` is just its value.
    assert_eq!(
        run("fun run(f: () -> Unit) { f() }\n\
             fun main() {\n\
             \x20   var count = 0\n\
             \x20   val label = \"n\"\n\
             \x20   val bump = { count = count + 1 }\n\
             \x20   run(bump)\n\
             \x20   run(bump)\n\
             \x20   println(count)\n\
             \x20   count = 10\n\
             \x20   run(bump)\n\
             \x20   println(count)\n\
             \x20   var text = \"\"\n\
             \x20   val append = { s: String -> text = text + label + s }\n\
             \x20   append(\"a\")\n\
             \x20   append(\"b\")\n\
             \x20   println(text)\n\
             }\n"),
        "2\n11\nnanb\n"
    );
}

#[test]
fn a_function_value_survives_collection_with_its_captures() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // The closure holds the only reference to a heap string, and the loop allocates far past the
    // collection threshold while calling it — so the capture has to be traced through the function
    // object's own descriptor, at the offset the generator laid it out at.
    assert_eq!(
        run("fun main() {\n\
             \x20   val kept = \"kept-${1 + 1}\"\n\
             \x20   val describe = { n: Int -> \"$kept:$n\" }\n\
             \x20   var last = \"\"\n\
             \x20   var i = 0\n\
             \x20   while (i < 100000) {\n\
             \x20       last = describe(i)\n\
             \x20       i = i + 1\n\
             \x20   }\n\
             \x20   println(last)\n\
             \x20   println(describe(7))\n\
             }\n"),
        "kept-2:99999\nkept-2:7\n"
    );
}

#[test]
fn a_lambda_that_captures_nothing_is_one_object() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `{}` written once is one object however often it is evaluated — with nothing to capture
    // there is nothing to allocate, so the instance is static storage and `===` sees it. A lambda
    // that DOES capture is a fresh object each time, because each holds its own captured values.
    // `hashCode` is not asserted here: `equals`/`hashCode` on a function value are declined for
    // now, because a value of function type no longer says whether a lambda or a callable
    // reference produced it, and the two want different answers.
    assert_eq!(
        run("fun generate(): () -> Unit = {}\n\
             fun adder(by: Int): (Int) -> Int = { x -> x + by }\n\
             fun main() {\n\
             \x20   println(generate() === generate())\n\
             \x20   println(adder(1) === adder(1))\n\
             \x20   println(adder(1)(10))\n\
             }\n"),
        "true\nfalse\n11\n"
    );
}

#[test]
fn the_unit_value_is_the_runtimes_own() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `Unit` is one value for the whole program, so it is the runtime's rather than something each
    // file declares — which is also why a file that merely mentions it needs nothing emitted.
    assert_eq!(
        run("fun nothing(): Unit = Unit\n\
             fun main() {\n\
             \x20   println(nothing())\n\
             \x20   println(nothing() === Unit)\n\
             \x20   val u: Any = Unit\n\
             \x20   println(u == Unit)\n\
             }\n"),
        "kotlin.Unit\ntrue\ntrue\n"
    );
}

#[test]
fn arrays_read_write_and_know_their_size() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A primitive array and a reference array, built three ways: element by element, sized and
    // zero-filled, and filled by a loop. Every element kind has a stride of its own, and reading
    // back what was written is what proves the generator and the runtime agree on it.
    assert_eq!(
        run("fun main() {\n\
             \x20   val ints = intArrayOf(3, 1, 4)\n\
             \x20   println(ints.size)\n\
             \x20   println(ints[0])\n\
             \x20   ints[0] = ints[2]\n\
             \x20   println(ints[0])\n\
             \x20   val zeros = IntArray(4)\n\
             \x20   println(zeros.size)\n\
             \x20   println(zeros[3])\n\
             \x20   var i = 0\n\
             \x20   var total = 0\n\
             \x20   while (i < ints.size) { total = total + ints[i]; i = i + 1 }\n\
             \x20   println(total)\n\
             \x20   val words = arrayOf(\"a\", \"bb\")\n\
             \x20   println(words.size)\n\
             \x20   println(words[1])\n\
             \x20   words[0] = words[1]\n\
             \x20   println(words[0])\n\
             \x20   val longs = longArrayOf(1L, 2L)\n\
             \x20   println(longs[1])\n\
             \x20   val flags = booleanArrayOf(true, false)\n\
             \x20   println(flags[0])\n\
             \x20   println(flags[1])\n\
             \x20   val chars = charArrayOf('k', 't')\n\
             \x20   println(chars[1])\n\
             \x20   val bytes = byteArrayOf(7, 8)\n\
             \x20   println(bytes[1])\n\
             }\n"),
        "3\n3\n4\n4\n0\n9\n2\nbb\nbb\n2\ntrue\nfalse\nt\n8\n"
    );
}

#[test]
fn an_array_index_outside_its_bounds_fails_loudly() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // Kotlin throws IndexOutOfBoundsException; there are no exceptions yet, so the honest
    // realization is a diagnosable exit. A negative index must be caught by the same check.
    for index in ["3", "-1"] {
        let (artifacts, diagnostics) = compile(
            &[(
                "Main",
                &format!(
                    "fun at(a: IntArray, i: Int): Int = a[i]\n\
                     fun main() {{ println(\"before\"); println(at(intArrayOf(1, 2, 3), {index})) }}\n"
                ),
            )],
            target,
        );
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let objects = artifacts
            .iter()
            .filter(|(name, _)| name.ends_with(".o"))
            .map(|(_, bytes)| bytes.as_slice())
            .collect::<Vec<_>>();
        let image = krusty_native::link_program(&objects, target).expect("link");
        let scratch = Scratch::new("bounds");
        let executable = scratch.executable(target);
        std::fs::write(&executable, &image).expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output =
            common::run_freshly_written(std::process::Command::new(&executable).env_clear())
                .expect("run");
        assert!(!output.status.success(), "index {index} must not continue");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "before\n");
        // Kotlin's `IndexOutOfBoundsException`, which a program may catch; uncaught, it is
        // reported at the entry like any other.
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("kotlin.IndexOutOfBoundsException"),
            "index {index}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn a_reference_array_is_traced_through_collection() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // The array holds the only reference to each of its heap strings, and the loop allocates far
    // past the collection threshold — so the elements have to be traced as references, at the
    // stride the descriptor declares. A `LongArray` of the same element width must NOT be walked
    // as pointers, which is why the descriptor carries both the stride and whether to look inside.
    assert_eq!(
        run("fun main() {\n\
             \x20   val kept = arrayOfNulls<String>(3)\n\
             \x20   var i = 0\n\
             \x20   while (i < 3) { kept[i] = \"kept-$i\"; i = i + 1 }\n\
             \x20   val decoys = LongArray(3)\n\
             \x20   i = 0\n\
             \x20   while (i < 3) { decoys[i] = 140737488355328L + i; i = i + 1 }\n\
             \x20   var garbage = \"\"\n\
             \x20   var n = 0\n\
             \x20   while (n < 100000) { garbage = \"garbage-$n\"; n = n + 1 }\n\
             \x20   println(kept[0])\n\
             \x20   println(kept[2])\n\
             \x20   println(decoys[1])\n\
             \x20   println(garbage)\n\
             }\n"),
        "kept-0\nkept-2\n140737488355329\ngarbage-99999\n"
    );
}

#[test]
fn a_reference_array_of_a_primitive_boxes_at_the_element_boundary() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `Array<Int>` stores BOXED elements, unlike `IntArray`. A read therefore produces a reference
    // where the reader may want an `Int` — the conversion belongs at the element boundary, which
    // is the same place the JVM puts its `checkcast` and `intValue()`.
    assert_eq!(
        run("fun main() {\n\
             \x20   val a = arrayOfNulls<Int>(5)\n\
             \x20   for (i in 0..4) a[i] = i + 1\n\
             \x20   var sum = 0\n\
             \x20   for (el in (a as Array<Int>)) sum = sum + el\n\
             \x20   println(sum)\n\
             \x20   val ints = IntArray(5)\n\
             \x20   for (i in 0..4) ints[i] = i + 1\n\
             \x20   var plain = 0\n\
             \x20   for (el in ints) plain = plain + el\n\
             \x20   println(plain)\n\
             }\n"),
        "15\n15\n"
    );
}

#[test]
fn a_callable_reference_is_a_function_value_like_any_other() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `::f` and `obj::m` differ from a lambda in how they are written and in nothing else that
    // matters: common lowering synthesizes the adapter that calls the referenced function, and a
    // bound receiver is simply the first value the reference carries. So a reference with nothing
    // bound is one object, as `{}` is.
    assert_eq!(
        run("class Greeter(val name: String) {\n\
             \x20   fun greet(): String = \"hi ${name}\"\n\
             \x20   fun loud(n: Int): String = \"HI ${name} $n\"\n\
             }\n\
             fun double(n: Int): Int = n * 2\n\
             fun applyTo(f: (Int) -> Int, n: Int): Int = f(n)\n\
             fun call(f: () -> String): String = f()\n\
             fun callWith(f: (Int) -> String, n: Int): String = f(n)\n\
             fun main() {\n\
             \x20   println(applyTo(::double, 5))\n\
             \x20   val g = Greeter(\"k\")\n\
             \x20   println(call(g::greet))\n\
             \x20   println(callWith(g::loud, 7))\n\
             \x20   val f = ::double\n\
             \x20   println(f(21))\n\
             \x20   var total = 0\n\
             \x20   val fns = arrayOfNulls<(Int) -> Int>(3)\n\
             \x20   val ref: (Int) -> Int = ::double\n\
             \x20   var i = 0\n\
             \x20   while (i < 3) { fns[i] = ref; i = i + 1 }\n\
             \x20   i = 0\n\
             \x20   while (i < 3) { total = total + fns[i]!!(i); i = i + 1 }\n\
             \x20   println(total)\n\
             }\n"),
        "10\nhi k\nHI k 7\n42\n6\n",
        "a reference is stored, passed and called like any other function value"
    );
}

#[test]
fn two_references_to_one_declaration_are_equal_through_two_variables() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Kotlin compares function values by the DECLARATION they name and the receiver they bind, so
    // `::double == ::double` is true even though each is its own object. Nothing at the comparison
    // can see that: both variables are spelled `(Int) -> Int`, which a lambda wears too. The
    // OBJECT answers instead — a reference's table carries an `equals` keyed by the declaration,
    // a lambda's carries `kotlin.Any`'s identity — and this used to be declined for want of that.
    assert_eq!(
        run("fun double(n: Int): Int = n * 2\n\
             fun main() {\n\
             \x20   val a: (Int) -> Int = ::double\n\
             \x20   val b: (Int) -> Int = ::double\n\
             \x20   val lambda: (Int) -> Int = { it * 2 }\n\
             \x20   println(a == b)\n\
             \x20   println(a == lambda)\n\
             \x20   println(a.hashCode() == b.hashCode())\n\
             }\n"),
        "true\nfalse\ntrue\n"
    );
}

#[test]
fn a_unit_tail_call_before_a_bare_return_becomes_a_loop() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // In a `Unit` function a call with nothing after it but `return` IS in tail position, so
    // `tailrec` promises it costs no stack. A million frames is far past what any stack holds, so
    // this program printing its answer is the whole assertion: were the call left recursive the
    // process would die on its stack guard page instead. The non-tail call is the control — it
    // stays an ordinary call, and recurses only the one level the source asks for.
    assert_eq!(
        run("var reached = 0\n\
             tailrec fun countDown(n: Int) {\n\
             \x20   if (n == 0) return\n\
             \x20   if (n == 500000) reached = n\n\
             \x20   countDown(n - 1)\n\
             \x20   return\n\
             }\n\
             tailrec fun branchy(n: Int) {\n\
             \x20   if (n > 500000) {\n\
             \x20       branchy(n - 1)\n\
             \x20   } else if (n > 0) {\n\
             \x20       branchy(n - 1)\n\
             \x20       return\n\
             \x20   }\n\
             }\n\
             fun main() {\n\
             \x20   countDown(1000000)\n\
             \x20   println(reached)\n\
             \x20   branchy(1000000)\n\
             \x20   println(\"deep\")\n\
             }\n"),
        "500000\ndeep\n"
    );
}

#[test]
fn the_stdlib_scope_functions_are_expanded_at_the_call_site() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `apply`/`also` yield the receiver, `let`/`run` yield the block's result, and all four hand
    // the block the receiver — evaluated exactly once, which the counter pins: `next()` runs once
    // per call however often the block mentions the value it returned.
    assert_eq!(
        run("class Box(var n: Int) {\n\
             \x20   fun twice(): Int = n * 2\n\
             }\n\
             var calls = 0\n\
             fun next(): Box { calls = calls + 1; return Box(3) }\n\
             fun main() {\n\
             \x20   val applied = next().apply { n = n + 1 }\n\
             \x20   println(applied.n)\n\
             \x20   val also = next().also { it.n = it.n + 10 }\n\
             \x20   println(also.n)\n\
             \x20   println(next().let { it.n + it.twice() })\n\
             \x20   println(next().run { n + twice() })\n\
             \x20   val captured = 100\n\
             \x20   println(next().let { it.n + captured })\n\
             \x20   println(calls)\n\
             }\n"),
        "4\n13\n9\n9\n103\n5\n"
    );
}

#[test]
fn a_scope_function_whose_block_is_a_function_value_runs() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `apply { … }` written at the call site is spliced by the checked lowering and never reaches
    // the generator. This is the other shape: the block arrives as a function-typed PARAMETER, so
    // there is nothing to splice and the call has to be realized — invoke the block on the
    // receiver, then yield what Kotlin's signature says. The counter pins the receiver being
    // evaluated once.
    assert_eq!(
        run("class Box(var n: Int)\n\
             var made = 0\n\
             fun fresh(): Box { made = made + 1; return Box(2) }\n\
             fun build(instructions: Box.() -> Unit): Box = fresh().apply(instructions)\n\
             fun over(block: (Box) -> Unit): Box = fresh().also(block)\n\
             fun read(block: (Box) -> Int): Int = fresh().let(block)\n\
             fun on(block: Box.() -> Int): Int = fresh().run(block)\n\
             fun main() {\n\
             \x20   println(build { n = n + 5 }.n)\n\
             \x20   println(over { it.n = it.n + 7 }.n)\n\
             \x20   println(read { it.n + 30 })\n\
             \x20   println(on { n + 40 })\n\
             \x20   println(made)\n\
             }\n"),
        "7\n9\n32\n42\n4\n"
    );
}

#[test]
fn a_scope_function_whose_block_is_a_captured_function_value_runs() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // The function value reaches the scope function through an object's capture field, not a
    // local or parameter of the calling body. It is still one stored value: evaluated once and
    // invoked, whether the capture is a plain field or the shared cell of a captured `var`.
    assert_eq!(
        run("interface Sink { fun accept(value: Int?): Int }\n\
             fun captured(block: (Int) -> Int): Sink = object : Sink {\n\
             \x20   override fun accept(value: Int?): Int = value?.let(block) ?: -1\n\
             }\n\
             fun shared(start: (Int) -> Int): Sink {\n\
             \x20   var block = start\n\
             \x20   val sink = object : Sink {\n\
             \x20       override fun accept(value: Int?): Int = value!!.let(block)\n\
             \x20   }\n\
             \x20   block = { it * 3 }\n\
             \x20   return sink\n\
             }\n\
             fun main() {\n\
             \x20   println(captured { it + 1 }.accept(41))\n\
             \x20   println(captured { it + 1 }.accept(null))\n\
             \x20   println(shared { it + 1 }.accept(5))\n\
             }\n"),
        "42\n-1\n15\n"
    );
}

#[test]
fn an_extension_property_is_read_and_written_through_its_accessors() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // An extension property has no storage of its own — there is no object to keep a field in —
    // so every access is a call to its accessor, with the receiver as an argument. A `var` one
    // writes through its setter, and the receiver is what the setter changes.
    assert_eq!(
        run("class Cell(var value: Int)\n\
             val Cell.doubled: Int get() = value * 2\n\
             var Cell.raised: Int\n\
             \x20   get() = value + 1\n\
             \x20   set(next) { value = next - 1 }\n\
             fun main() {\n\
             \x20   val cell = Cell(20)\n\
             \x20   println(cell.doubled)\n\
             \x20   println(cell.raised)\n\
             \x20   cell.raised = 100\n\
             \x20   println(cell.value)\n\
             \x20   println(cell.doubled)\n\
             }\n"),
        "40\n21\n99\n198\n"
    );
}

#[test]
fn a_data_class_gets_kotlins_equality_hashing_and_rendering() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A data class is only a data class if its synthesized members answer what Kotlin says. The
    // checked lowering writes those members; what the generator supplies is the per-field hash and
    // comparison they are written in terms of, and each is Kotlin's own answer rather than the
    // machine's: a `Long` folds its halves so the high word survives the truncation to `Int`, a
    // `Boolean` is 1231 or 1237, and a `String` field compares by content.
    assert_eq!(
        run("data class Point(val x: Int, val y: Int)\n\
             data class Tagged(val name: String, val big: Long, val flag: Boolean)\n\
             fun main() {\n\
             \x20   println(Point(1, 2) == Point(1, 2))\n\
             \x20   println(Point(1, 2) == Point(1, 3))\n\
             \x20   println(Point(1, 2).hashCode() == Point(1, 2).hashCode())\n\
             \x20   println(Point(1, 2).hashCode() == Point(2, 1).hashCode())\n\
             \x20   println(Point(1, 2).toString())\n\
             \x20   val (a, b) = Point(3, 4)\n\
             \x20   println(a + b)\n\
             \x20   println(Tagged(\"a\" + \"b\", 1L shl 40, true) == Tagged(\"ab\", 1L shl 40, true))\n\
             \x20   println(Tagged(\"ab\", 1L, true) == Tagged(\"ab\", 2L, true))\n\
             \x20   println(Tagged(\"ab\", 1L, true).hashCode() == Tagged(\"ab\", 1L, true).hashCode())\n\
             }\n"),
        "true\nfalse\ntrue\nfalse\nPoint(x=1, y=2)\n7\ntrue\nfalse\ntrue\n"
    );
}

#[test]
fn a_floating_point_data_class_field_compares_by_its_bits() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `Double.equals` is not `==`, and it disagrees with it in BOTH directions: `NaN` equals
    // itself, and the two zeroes are distinct. Comparing the reinterpreted bits is exactly Kotlin's
    // rule, where the comparison instruction answers the other way round on both of those values.
    // The hash follows from the same bits, which is what makes `NaN`'s hash a number at all.
    assert_eq!(
        run("data class Wide(val x: Double)\n\
             data class Narrow(val y: Float)\n\
             fun main() {\n\
             \x20   println(Wide(1.5) == Wide(1.5))\n\
             \x20   println(Wide(1.5) == Wide(2.5))\n\
             \x20   println(Wide(Double.NaN) == Wide(Double.NaN))\n\
             \x20   println(Wide(0.0) == Wide(-0.0))\n\
             \x20   println(Wide(Double.NaN).hashCode() == Wide(Double.NaN).hashCode())\n\
             \x20   println(Wide(0.0).hashCode() == Wide(-0.0).hashCode())\n\
             \x20   println(Narrow(Float.NaN) == Narrow(Float.NaN))\n\
             \x20   println(Narrow(0.0f) == Narrow(-0.0f))\n\
             \x20   println(Wide(1.5))\n\
             \x20   println(Narrow(2.5f))\n\
             }\n"),
        "true\nfalse\ntrue\nfalse\ntrue\nfalse\ntrue\nfalse\nWide(x=1.5)\nNarrow(y=2.5)\n"
    );
}

#[test]
fn same_module_interface_records_link_across_object_files() {
    let source = include_str!("box_regressions/funInterfaceLambdaAcrossFiles.kt");
    let (_, source) = source
        .split_once("// FILE: interfaces.kt")
        .expect("interfaces file");
    let (interfaces, body) = source.split_once("// FILE: box.kt").expect("box file");
    assert_eq!(
        common::compile_and_run_files_with_stdlib(&[("interfaces", interfaces), ("box", body)])
            .as_deref(),
        Some("OK"),
    );
    let entry = format!("{body}\nfun main() {{ println(box()) }}");
    for &target in NativeTarget::ALL {
        if !krusty_native::can_link(target) {
            continue;
        }
        let (artifacts, diagnostics) =
            compile(&[("interfaces", interfaces), ("box", &entry)], target);
        assert!(diagnostics.is_empty(), "{target}: {diagnostics:?}");
        let image =
            krusty_native::link_program(&objects_of(&artifacts), target).unwrap_or_else(|error| {
                panic!("{target} could not link the interface records: {error}")
            });
        if Some(target) == NativeTarget::host() {
            let scratch = Scratch::new("native-interface-records");
            let path = scratch.executable(target);
            std::fs::write(&path, image).expect("write linked interface regression");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let output = common::run_freshly_written(&mut std::process::Command::new(path))
                .expect("run same-module interface regression");
            assert!(output.status.success());
            assert_eq!(output.stdout, b"OK\n");
        }
    }
}

#[test]
fn an_interface_dispatches_through_a_program_wide_slot() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A call through an interface-typed value knows only the interface, so the slot number it uses
    // has to mean the same member in every class implementing it — which is what the program-wide
    // numbering above every class's own slots buys. The cases that have to work: a plain override,
    // a default body the class does not override, an interface property, a second interface on the
    // same class, an interface extending another, and a method the class INHERITS rather than
    // declares (`Sub` satisfies `Named` with `Base`'s method, and `Base` knows nothing of `Named`).
    assert_eq!(
        run("interface Named {\n\
             \x20   fun name(): String\n\
             \x20   fun greet(): String = \"hi \" + name()\n\
             \x20   val tag: String\n\
             }\n\
             interface Counted { fun count(): Int }\n\
             interface Both : Named, Counted\n\
             class One : Named {\n\
             \x20   override fun name() = \"one\"\n\
             \x20   override val tag = \"t1\"\n\
             }\n\
             class Two : Both {\n\
             \x20   override fun name() = \"two\"\n\
             \x20   override fun greet() = \"hey \" + name()\n\
             \x20   override fun count() = 2\n\
             \x20   override val tag = \"t2\"\n\
             }\n\
             open class Base { open fun name() = \"base\" }\n\
             class Sub : Base(), Named { override val tag = \"t3\" }\n\
             fun describe(named: Named): String = named.greet() + \"/\" + named.tag\n\
             fun main() {\n\
             \x20   println(describe(One()))\n\
             \x20   println(describe(Two()))\n\
             \x20   println(describe(Sub()))\n\
             \x20   val both: Both = Two()\n\
             \x20   println(both.count())\n\
             \x20   val counted: Counted = Two()\n\
             \x20   println(counted.count())\n\
             }\n"),
        "hi one/t1\nhey two/t2\nhi base/t3\n2\n2\n"
    );
}

#[test]
fn an_interface_answers_is_and_as() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // An interface is not on the single-inheritance chain `is` walks, so each type carries the
    // interfaces it implements — transitively, which is what makes the base of an interface, and
    // an interface of a superclass, answer as well as the one the class names itself.
    assert_eq!(
        run("interface Base\n\
             interface Derived : Base\n\
             open class Holder : Derived\n\
             class Sub : Holder()\n\
             class Other\n\
             fun main() {\n\
             \x20   val sub: Any = Sub()\n\
             \x20   println(sub is Derived)\n\
             \x20   println(sub is Base)\n\
             \x20   println(sub is Holder)\n\
             \x20   val other: Any = Other()\n\
             \x20   println(other is Base)\n\
             \x20   println((sub as Base) === sub)\n\
             \x20   println((other as? Base) == null)\n\
             }\n"),
        "true\ntrue\ntrue\nfalse\ntrue\ntrue\n"
    );
}

#[test]
fn an_inherited_method_reaches_an_interfaces_number_through_a_bridge() {
    let Some(target) = host() else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    let _ = target;
    // `Raw.foo(): Int` is what `Boxed.foo(): Any` gets here, and the two disagree about the
    // machine: one answers an unboxed integer, the other a reference. Pointing the interface's
    // number at the inherited method would have a caller read that integer as a pointer, so the
    // number holds a bridge wearing the interface's carrier instead — which is what the JVM emits
    // a bridge method for.
    //
    // Nothing in this class is declared `override`: `Both` satisfies `Boxed.foo` with a method
    // `Raw` knows nothing about, which is the fake override the interface pass registers.
    assert_eq!(
        run("interface Boxed { fun foo(): Any }\n\
             open class Raw { fun foo(): Int = 42 }\n\
             class Both : Raw(), Boxed\n\
             fun main() {\n\
             \x20   val b: Boxed = Both()\n\
             \x20   println(b.foo())\n\
             \x20   println(Both().foo())\n\
             }\n"),
        "42\n42\n"
    );
}

#[test]
fn a_lambda_becomes_the_fun_interface_it_is_converted_to() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A SAM conversion changes the TYPE a function value wears, and a type is a table here: the
    // object holds its captures like any lambda, but a caller reaches it through the interface's
    // own member number. What it inherits from the interface matters too — a default method, and a
    // `kotlin.Any` member the interface overrides, both answer as an ordinary implementor's would.
    assert_eq!(
        run("fun interface Mapper {\n\
             \x20   fun map(n: Int): Int\n\
             \x20   fun twice(n: Int): Int = map(map(n))\n\
             }\n\
             fun interface Named { override fun toString(): String }\n\
             var seen = 0\n\
             fun interface Action { fun run() }\n\
             fun apply(m: Mapper, n: Int) = m.map(n)\n\
             fun render(value: Any) = value.toString()\n\
             fun main() {\n\
             \x20   println(apply({ it + 1 }, 20))\n\
             \x20   val by = 5\n\
             \x20   println(apply({ it + by }, 20))\n\
             \x20   val doubler = Mapper { it * 2 }\n\
             \x20   println(doubler.twice(3))\n\
             \x20   println(render(Named { \"named\" }))\n\
             \x20   val action = Action { seen = 7 }\n\
             \x20   action.run()\n\
             \x20   println(seen)\n\
             }\n"),
        "21\n25\n12\nnamed\n7\n"
    );
}

#[test]
fn converting_a_null_function_value_to_a_fun_interface_yields_null() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Kotlin converts a nullable function value to a `fun interface` by yielding null when it is
    // null — not a wrapper around nothing, which would answer `!= null` and then call `invoke` on
    // the null inside.
    assert_eq!(
        run("var ran = 0\n\
             fun interface Runner { fun go() }\n\
             fun isNull(r: Runner?): Boolean {\n\
             \x20   if (r == null) return true\n\
             \x20   r.go()\n\
             \x20   return false\n\
             }\n\
             fun maybe(empty: Boolean): (() -> Unit)? = if (empty) null else {{ ran = ran + 1 }}\n\
             fun main() {\n\
             \x20   println(isNull(maybe(true)))\n\
             \x20   println(isNull(maybe(false)))\n\
             \x20   println(ran)\n\
             }\n"),
        "true\nfalse\n1\n"
    );
}

#[test]
fn an_inner_class_reaches_its_enclosing_instance() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // An `inner` class carries its outer instance in a field, stored before the superclass
    // constructor runs — Kotlin's own order, which a base-class `init` can observe. Reading
    // `this@Outer`, or an outer member without qualifying it, is a load of that field; writing one
    // reaches the same object the outer still holds, which is what the counter shows.
    assert_eq!(
        run("open class Base(val tag: String)\n\
             class Outer(var n: Int) {\n\
             \x20   inner class Inner : Base(\"inner\") {\n\
             \x20       fun sum(): Int = n + 1\n\
             \x20       fun qualified(): Int = this@Outer.n * 2\n\
             \x20       fun bump() { n = n + 5 }\n\
             \x20       fun label(): String = tag\n\
             \x20   }\n\
             \x20   inner class Deep {\n\
             \x20       inner class Deeper {\n\
             \x20           fun reach(): Int = this@Outer.n\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             fun main() {\n\
             \x20   val outer = Outer(20)\n\
             \x20   val inner = outer.Inner()\n\
             \x20   println(inner.sum())\n\
             \x20   println(inner.qualified())\n\
             \x20   println(inner.label())\n\
             \x20   inner.bump()\n\
             \x20   println(outer.n)\n\
             \x20   println(outer.Deep().Deeper().reach())\n\
             }\n"),
        "21\n40\ninner\n25\n25\n"
    );
}

#[test]
fn a_call_may_leave_arguments_out() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A default is written in the CALLEE's frame and may read an earlier parameter, so it cannot
    // be evaluated at the call site. Each omission shape gets a wrapper that declares the callee's
    // whole frame, fills the missing slots in declaration order, and calls through. A defaulted
    // call on an open member still dispatches on its receiver: filling arguments does not decide
    // which implementation runs.
    assert_eq!(
        run("fun greet(name: String, greeting: String = \"hi \"): String = greeting + name\n\
             fun span(a: Int, b: Int = a + 1): Int = b - a\n\
             fun three(a: Int, b: Int = 2, c: Int = 3): Int = a * 100 + b * 10 + c\n\
             open class Base(val mark: String) {\n\
             \x20   open fun tag(text: String, suffix: String = mark): String = text + suffix\n\
             }\n\
             class Loud(mark: String) : Base(mark) {\n\
             \x20   override fun tag(text: String, suffix: String): String = text + suffix + \"!\"\n\
             }\n\
             data class Point(val x: Int, val y: Int)\n\
             fun main() {\n\
             \x20   println(greet(\"k\"))\n\
             \x20   println(greet(\"k\", \"yo \"))\n\
             \x20   println(span(10))\n\
             \x20   println(three(1))\n\
             \x20   println(three(1, c = 9))\n\
             \x20   val base: Base = Base(\".\")\n\
             \x20   println(base.tag(\"a\"))\n\
             \x20   val loud: Base = Loud(\".\")\n\
             \x20   println(loud.tag(\"a\"))\n\
             \x20   println(Point(1, 2).copy(y = 9))\n\
             }\n"),
        "hi k\nyo k\n1\n123\n129\na.\na.!\nPoint(x=1, y=9)\n"
    );
}

#[test]
fn an_override_the_tables_do_not_record_still_dispatches() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A member EXTENSION's override has no entry in the frontend's override tables. Left at that,
    // it takes a slot of its own and a call through the base's type reaches the base's body — a
    // wrong answer with nothing to signal it. The IR still says what is needed: a declaration
    // WITHOUT `override` is listed as a fresh one, so a method absent from that list which matches
    // an inherited member by name and machine signature is that member's override.
    assert_eq!(
        run("open class Base {\n\
             \x20   open fun String.decorate(): String = \"base:\" + this\n\
             }\n\
             class Derived : Base() {\n\
             \x20   override fun String.decorate(): String = \"derived:\" + this\n\
             }\n\
             fun render(base: Base): String { with(base) { return \"x\".decorate() } }\n\
             fun main() {\n\
             \x20   println(render(Base()))\n\
             \x20   println(render(Derived()))\n\
             }\n"),
        "base:x\nderived:x\n"
    );
}

#[test]
fn a_class_may_have_more_than_one_constructor() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A secondary constructor delegates and then runs its own body, and Kotlin's order is what is
    // being realized: a `this(…)` delegation reaches another constructor of the same class, which
    // runs the class's initializers, while a `super(…)` one runs them here — a class with no
    // primary constructor has nowhere else to run them. A chain of secondaries is the same rule
    // applied twice.
    assert_eq!(
        run("var order = \"\"\n\
             class Point(val x: Int, val y: Int) {\n\
             \x20   init { order += \"p\" }\n\
             \x20   constructor(both: Int) : this(both, both) { order += \"s\" }\n\
             \x20   constructor() : this(7) { order += \"t\" }\n\
             }\n\
             open class Base(val tag: String) { init { order += \"b\" } }\n\
             class Sub : Base {\n\
             \x20   init { order += \"i\" }\n\
             \x20   constructor(n: Int) : super(\"s\" + n) { order += \"c\" }\n\
             }\n\
             fun main() {\n\
             \x20   val square = Point(3)\n\
             \x20   println(square.x + square.y)\n\
             \x20   println(Point().x)\n\
             \x20   order = \"\"\n\
             \x20   println(Sub(1).tag)\n\
             \x20   println(order)\n\
             }\n"),
        "6\n7\ns1\nbic\n"
    );
}

#[test]
fn an_enum_class_is_built_whole_when_it_is_touched() {
    use common::native_backend::{native_image, run_native_image};

    let Some(target) = NativeTarget::host().filter(|target| krusty_native::can_link(*target))
    else {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    };
    // Kotlin initializes an enum as a whole: every constant in declaration order, then the
    // companion — so a program that only ever mentions one constant still runs every constructor,
    // and in that order. Each constant is a singleton, so identity answers as equality does;
    // `toString` is the name, not the identity `kotlin.Any` would give; and `values()` hands back a
    // fresh array each call.
    let source = "var order = \"\"\n\
             enum class Step(val weight: Int) {\n\
             \x20   FIRST(1), SECOND(2);\n\
             \x20   init { order += name + \"(\" + weight + \")\" }\n\
             \x20   companion object { init { order += \"|companion\" } }\n\
             }\n\
             fun describe(step: Step) = when (step) {\n\
             \x20   Step.FIRST -> \"one\"\n\
             \x20   Step.SECOND -> \"two\"\n\
             }\n\
             fun main() {\n\
             \x20   val selected = Step.SECOND\n\
             \x20   println(selected.name)\n\
             \x20   println(order)\n\
             \x20   println(Step.SECOND.ordinal)\n\
             \x20   println(Step.FIRST.toString())\n\
             \x20   println(Step.FIRST === Step.FIRST)\n\
             \x20   println(Step.FIRST == Step.SECOND)\n\
             \x20   println(describe(Step.SECOND))\n\
             \x20   println(Step.values().size)\n\
             \x20   println(Step.values()[0].weight)\n\
             \x20   println(Step.valueOf(\"SECOND\").ordinal)\n\
             }\n";
    let stem = "EnumInitialization";
    let image = native_image(&[(stem, source)], target)
        .expect("the Native enum fixture requires the selected Native stdlib KLIB and must compile and link");
    let output = run_native_image(&image, stem, &[], b"").expect("run the Native enum fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "SECOND\nFIRST(1)SECOND(2)|companion\n1\nFIRST\ntrue\nfalse\ntwo\n2\n1\n1\n"
    );
}

#[test]
fn enum_and_companion_initializers_run_without_stdlib_calls() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Keep this independent of String.plus or any other stdlib body: it isolates constructor and
    // companion initialization from dependency-call realization.
    assert_eq!(
        run("var initialized = 0\n\
             enum class Marker {\n\
             \x20   FIRST, SECOND;\n\
             \x20   init { initialized += 1 }\n\
             \x20   companion object { init { initialized += 10 } }\n\
             }\n\
             fun main() {\n\
             \x20   val selected = Marker.SECOND\n\
             \x20   println(selected.name)\n\
             \x20   println(initialized)\n\
             }\n"),
        "SECOND\n12\n"
    );
}

#[test]
fn an_adapted_callable_reference_runs() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A reference is ADAPTED when the function it names does not match the type it is used as: an
    // argument left to its default, a `vararg` given one element, a result discarded because the
    // expected type returns `Unit`. The checked lowering builds an adapter for each, and the
    // adapter is an ordinary function — so these need nothing of the generator beyond what any
    // reference needs, which is what removing the decline showed.
    assert_eq!(
        run(
            "fun greet(name: String, mark: String = \"!\"): String = name + mark\n\
             fun join(vararg parts: String): String {\n\
             \x20   var joined = \"\"\n\
             \x20   for (part in parts) joined += part\n\
             \x20   return joined\n\
             }\n\
             var counted = 0\n\
             fun count(): Int { counted = counted + 1; return counted }\n\
             class Box(val n: Int) { fun plus(extra: Int = 5): Int = n + extra }\n\
             fun apply(f: (String) -> String) = f(\"k\")\n\
             fun run(f: () -> Unit) { f() }\n\
             fun value(f: () -> Int) = f()\n\
             fun main() {\n\
             \x20   println(apply(::greet))\n\
             \x20   println(apply(::join))\n\
             \x20   run(::count)\n\
             \x20   println(counted)\n\
             \x20   println(value(Box(10)::plus))\n\
             }\n"
        ),
        "k!\nk\n1\n15\n"
    );
}

#[test]
fn a_class_declared_inside_a_function_runs() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A local class is a class: the checked lowering lifts it to the file with its captures turned
    // into leading constructor parameters, so by the time the generator sees it there is nothing
    // local left. That is what removing the decline showed — the model and the constructor path
    // already handled it, and the decline was a claim about a difficulty that was not there.
    assert_eq!(
        run("fun make(base: Int): Int {\n\
             \x20   class Adder(val extra: Int) { fun sum() = base + extra }\n\
             \x20   return Adder(2).sum()\n\
             }\n\
             fun main() {\n\
             \x20   class Counter(val n: Int) { fun twice() = n * 2 }\n\
             \x20   class Box<T>(val v: T) { fun get(): T = v }\n\
             \x20   println(Counter(21).twice())\n\
             \x20   println(Box(42).get())\n\
             \x20   println(make(40))\n\
             }\n"),
        "42\n42\n42\n"
    );
}

#[test]
fn an_object_expression_implements_its_supertypes() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `object : T { … }` is a class with one instance, built where it is written. Its constructor
    // is NOT its class's first declaration, so the checked lowering cannot recognize it as primary
    // and names it by its parameter list the way it names a secondary — which is why construction
    // now falls back to the primary when the list is the primary's own.
    assert_eq!(
        run("interface A { fun a(): Int }\n\
             interface B { fun b(): Int }\n\
             abstract class Base(val n: Int) { abstract fun twice(): Int }\n\
             interface P { fun p(): Int }\n\
             class Holder(val n: Int) { fun make(): P = object : P { override fun p() = n } }\n\
             fun supplier(n: Int): P = object : P { override fun p() = n + 1 }\n\
             fun main() {\n\
             \x20   val both = object : A, B {\n\
             \x20       override fun a() = 20\n\
             \x20       override fun b() = 22\n\
             \x20   }\n\
             \x20   println(both.a() + both.b())\n\
             \x20   val based = object : Base(21) { override fun twice() = n * 2 }\n\
             \x20   println(based.twice())\n\
             \x20   println(Holder(42).make().p())\n\
             \x20   println(supplier(41).p())\n\
             \x20   val counter = object {\n\
             \x20       var seen = 0\n\
             \x20       fun next(): Int { seen += 1; return seen }\n\
             \x20   }\n\
             \x20   counter.next()\n\
             \x20   println(counter.next() + 40)\n\
             }\n"),
        "42\n42\n42\n42\n42\n"
    );
}

#[test]
fn a_local_class_shares_the_mutable_locals_it_captures() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `var a` that a local or anonymous class writes is ONE variable, not two: the class does not
    // get a copy, it gets the cell the enclosing function moved the variable into. The checked
    // lowering does the moving and marks which field carries the cell; `native::captures` is what
    // says that field holds a reference, and without it the write lands in a copy and the enclosing
    // function reads the value it started with.
    assert_eq!(
        run("fun box(): String {\n\
             \x20   var counted = 1\n\
             \x20   object { init { counted = 2 } }\n\
             \x20   var named = \"a\"\n\
             \x20   val setter = object { fun set() { named = \"b\" } }\n\
             \x20   setter.set()\n\
             \x20   var total = 0\n\
             \x20   class Bump { fun go() { total += 5 } }\n\
             \x20   Bump().go()\n\
             \x20   Bump().go()\n\
             \x20   return \"\" + counted + named + total\n\
             }\n\
             fun main() { println(box()) }\n"),
        "2b10\n"
    );
}

#[test]
fn a_local_classs_properties_keep_their_own_identities() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A local class's body properties are numbered from the body, while the legacy source
    // coordinate numbers the constructor's `val` parameters first. Counting one against the other
    // bound every read of a property to the NEXT one — `a` read `b` — so `val b = a + 1` saw
    // nothing and `p.a` answered with `b`. Both backends were wrong in the same way, which is why
    // this reads the same values through krusty's JVM backend too (see the dual run in
    // `tests/common`).
    assert_eq!(
        run("fun box(): String {\n\
             \x20   class P(val n: Int) {\n\
             \x20       val a = n * 2\n\
             \x20       val b = a + 1\n\
             \x20       val c = b + 1\n\
             \x20   }\n\
             \x20   val p = P(3)\n\
             \x20   return \"\" + p.n + \" \" + p.a + \" \" + p.b + \" \" + p.c\n\
             }\n\
             fun main() { println(box()) }\n"),
        "3 6 7 8\n"
    );
}

#[test]
fn a_function_declared_inside_a_member_is_called_where_it_was_declared() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A local function inside a member or an `init` block is lifted to a STATIC function owned by
    // the class. That owner is a JVM placement fact — there is no facade here for the function to
    // be placed differently from — so to this generator it is a function with a symbol, and the
    // call is direct.
    assert_eq!(
        run("class Counted {\n\
             \x20   val value: Int\n\
             \x20   init {\n\
             \x20       fun ten(): Int = 10\n\
             \x20       value = ten()\n\
             \x20   }\n\
             \x20   fun doubled(): Int {\n\
             \x20       fun twice(n: Int) = n * 2\n\
             \x20       return twice(value)\n\
             \x20   }\n\
             }\n\
             fun main() {\n\
             \x20   println(Counted().value)\n\
             \x20   println(Counted().doubled())\n\
             }\n"),
        "10\n20\n"
    );
}

#[test]
fn a_companion_constant_is_read_wherever_it_is_named() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A `const val` in a companion is stored on the OUTER class on the JVM, and the IR records
    // that owner. Here the owner says nothing — a slot is a slot — and what it could have said
    // something about, WHEN the initializer runs, a `const` settles: the initializer is a
    // compile-time constant, so program-start initialization is indistinguishable from the
    // companion's own.
    assert_eq!(
        run("class Limits {\n\
             \x20   companion object {\n\
             \x20       const val MAX = 42\n\
             \x20       const val NAME = \"limit\"\n\
             \x20   }\n\
             }\n\
             object Solo { const val ONE = 1 }\n\
             fun main() {\n\
             \x20   println(Limits.MAX)\n\
             \x20   println(Limits.NAME)\n\
             \x20   println(Solo.ONE)\n\
             }\n"),
        "42\nlimit\n1\n"
    );
}

#[test]
fn a_secondary_constructor_may_delegate_to_the_root_class() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A class with no primary constructor whose secondary delegates to `super()` reaches
    // `kotlin.Any`, which is not declared in any file — and needs nothing to be, because the root
    // declares no state and no constructor to run. The class's own initializers still run, folded
    // into this constructor's body by the checked lowering.
    assert_eq!(
        run("class Boxed {\n\
             \x20   val label: String\n\
             \x20   var seen = 0\n\
             \x20   init { seen = 1 }\n\
             \x20   constructor(text: String) { label = text }\n\
             \x20   constructor() : this(\"none\")\n\
             }\n\
             fun main() {\n\
             \x20   println(Boxed(\"here\").label)\n\
             \x20   println(Boxed().label)\n\
             \x20   println(Boxed().seen)\n\
             }\n"),
        "here\nnone\n1\n"
    );
}

#[test]
fn a_strings_length_counts_utf16_code_units() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Kotlin's `String.length` counts UTF-16 CODE UNITS, and a krusty string holds UTF-8, so the
    // answer is neither the byte length nor the code-point count. A code point below U+0080 is one
    // byte and one unit; `é` is two bytes and one unit; `中` is three bytes and one unit; an emoji
    // above U+FFFF is four bytes and a SURROGATE PAIR, which is two units. A length reporting
    // bytes would answer 10 for the third line rather than 5, and one counting code points 4.
    assert_eq!(
        run("fun main() {\n\
             \x20   println(\"\".length)\n\
             \x20   println(\"abc\".length)\n\
             \x20   println(\"aé中🙂\".length)\n\
             \x20   println(\"ab\" + \"cé中🙂\")\n\
             \x20   println((\"ab\" + \"cé中🙂\").length)\n\
             }\n"),
        "0\n3\n5\nabcé中🙂\n7\n"
    );
}

#[test]
fn the_root_class_can_be_constructed() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `Any()` is declared in no file and needs none: the root has no state and no constructor, so
    // the whole of constructing one is an object carrying the runtime's own `kotlin.Any` type. Two
    // of them are distinct, and each is itself.
    assert_eq!(
        run("fun main() {\n\
             \x20   val a = Any()\n\
             \x20   val b = Any()\n\
             \x20   println(a === a)\n\
             \x20   println(a === b)\n\
             \x20   println(a == b)\n\
             }\n"),
        "true\nfalse\nfalse\n"
    );
}

#[test]
fn a_declaration_that_stores_a_default_stores_nothing() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `var flag = false` in a class body emits no store, and that is Kotlin's rule rather than an
    // optimization: the base constructor's call to `setup()` reaches the override and writes the
    // fields BEFORE the subclass's initializers would run, so a store here would overwrite what
    // the program just observed. A later `init { … }` assigning the same value is a different
    // statement and still runs, which is why the store's identity comes from the IR rather than
    // from its shape.
    assert_eq!(
        run("open class Base {\n\
             \x20   open fun setup() {}\n\
             \x20   init { setup() }\n\
             }\n\
             class Derived : Base() {\n\
             \x20   override fun setup() {\n\
             \x20       flag = true\n\
             \x20       count = 4\n\
             \x20       label = \"set\"\n\
             \x20   }\n\
             \x20   var flag = false\n\
             \x20   var count = 0\n\
             \x20   var label: String? = null\n\
             \x20   var reset = 7\n\
             \x20   init { reset = 0 }\n\
             }\n\
             fun main() {\n\
             \x20   val d = Derived()\n\
             \x20   println(d.flag)\n\
             \x20   println(d.count)\n\
             \x20   println(d.label)\n\
             \x20   println(d.reset)\n\
             }\n"),
        "true\n4\nset\n0\n"
    );
}

#[test]
fn a_construction_may_leave_arguments_out() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A constructor's defaults are a function's problem with the object already in hand: a default
    // may read an EARLIER parameter, so it has to be evaluated in the constructor's own frame. Each
    // omission shape therefore gets a wrapper that declares that frame, fills the missing slots in
    // declaration order and calls the constructor — the allocation stays at the call site, because
    // allocating is not a default's to do. `class B : A()` reaches the same wrapper: a superclass
    // delegation that leaves arguments out is the same call written without parentheses of its own.
    assert_eq!(
        run(
            "open class Greeting(val name: String, val mark: String = \"!\", val full: String = name + mark)\n\
             open class Base(val label: String = \"base\")\n\
             class Derived : Base()\n\
             var built = 0\n\
             fun next(): String { built += 1; return built.toString() }\n\
             class Counted(val tag: String = next())\n\
             fun main() {\n\
             \x20   val one = Greeting(\"k\")\n\
             \x20   println(one.name + one.mark + one.full)\n\
             \x20   val two = Greeting(\"k\", \"?\")\n\
             \x20   println(two.full)\n\
             \x20   println(Greeting(\"k\", \"?\", \"given\").full)\n\
             \x20   println(Derived().label)\n\
             \x20   println(object : Base() {}.label)\n\
             \x20   println(Counted().tag + Counted().tag)\n\
             }\n"
        ),
        "k!k!\nk?\ngiven\nbase\nbase\n12\n"
    );
}

#[test]
fn an_enum_with_no_constants_is_still_an_enum() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `enum class Empty` declares no constants and is a real Kotlin declaration all the same.
    // Enum-ness was being read off the CONSTANT LIST, which makes this one indistinguishable from
    // a class that is not an enum: it was skipped when slots were declared and then panicked the
    // moment `values()` looked itself up. The answers fall out once it is registered — a
    // zero-length array, and a `valueOf` with no candidate to find.
    assert_eq!(
        run("enum class Empty\n\
             fun main() {\n\
             \x20   println(Empty.values().size)\n\
             \x20   println(Empty.values() === Empty.values())\n\
             }\n"),
        "0\nfalse\n"
    );
}

#[test]
fn an_enum_constant_may_have_a_body() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `ADD { … }` is not the enum: it is an instance of a synthesized subclass, which is how it
    // overrides a member and how it can declare state of its own. Common IR names that subclass on
    // the entry and records only the USER parameter types on it, because the JVM's enum ABI gives
    // its constructor a leading `(String name, int ordinal)` that is a realization rather than a
    // Kotlin fact. This generator stores the name and ordinal itself. The constant constructs the
    // subclass through its bare primary constructor; that constructor's recorded superclass call
    // evaluates and passes the user arguments to the selected enum constructor. Everything else
    // about a constant, `values()`, `valueOf`, `toString`, `is`, is unchanged because the subclass
    // inherits the enum's whole layout and table.
    //
    // `Plain.B.name + Plain.B.ordinal` is here for a gap this found in passing: `name` and
    // `ordinal` belong to `kotlin.Enum`, which no file declares, so the checked property table had
    // nothing to say about their types and a concatenation of one could not be typed.
    assert_eq!(
        run("enum class Op(val tag: String) {\n\
             \x20   ADD(\"+\") { override fun apply(a: Int, b: Int) = a + b },\n\
             \x20   MUL(\"*\") {\n\
             \x20       val scale = 2\n\
             \x20       override fun apply(a: Int, b: Int) = a * b * scale\n\
             \x20   };\n\
             \x20   abstract fun apply(a: Int, b: Int): Int\n\
             \x20   fun described(): String = tag + name + ordinal\n\
             }\n\
             enum class Plain { A, B }\n\
             fun main() {\n\
             \x20   println(Op.ADD.apply(2, 3))\n\
             \x20   println(Op.MUL.apply(2, 3))\n\
             \x20   println(Op.MUL.described())\n\
             \x20   println(Op.valueOf(\"ADD\").apply(1, 1))\n\
             \x20   for (op in Op.values()) println(op.toString())\n\
             \x20   println(Op.ADD is Op)\n\
             \x20   println(Plain.B.name + Plain.B.ordinal)\n\
             }\n"),
        "5\n12\n*MUL1\n2\nADD\nMUL\ntrue\nB1\n"
    );
}

#[test]
fn floating_point_values_render_as_kotlin_renders_them() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Kotlin's `toString` for a floating-point value is the SHORTEST decimal that reads back as
    // exactly that value, printed plainly while the magnitude is in `[10^-3, 10^7)` and as
    // `d.dddEn` outside it. The runtime works that out with exact integer arithmetic
    // (`krusty_fp.c`); every value here is one where a shorter algorithm gives a different answer —
    // `0.1` has no exact binary form, `0.1 + 0.2` needs all seventeen digits, `9999999.0` and
    // `1.0E7` sit either side of the format boundary, and `Double.MIN_VALUE` is the case where the
    // shortest decimal is deliberately NOT what Kotlin prints.
    assert_eq!(
        run(
            "fun main() {\n\
             \x20   println(0.0)\n\
             \x20   println(-0.0)\n\
             \x20   println(0.1)\n\
             \x20   println(0.1 + 0.2)\n\
             \x20   println(1.0 / 3.0)\n\
             \x20   println(9999999.0)\n\
             \x20   println(1.0E7)\n\
             \x20   println(0.001)\n\
             \x20   println(1.0E-4)\n\
             \x20   println(Double.MIN_VALUE)\n\
             \x20   println(Double.MAX_VALUE)\n\
             \x20   println(1.0 / 0.0)\n\
             \x20   println(0.0 / 0.0)\n\
             \x20   println(1.0f / 3.0f)\n\
             \x20   println(Float.MIN_VALUE)\n\
             \x20   val boxed: Any = 2.5\n\
             \x20   println(boxed)\n\
             \x20   println(\"x=\" + 1.5 + \" y=\" + 2.5f)\n\
             }\n"
        ),
        "0.0\n-0.0\n0.1\n0.30000000000000004\n0.3333333333333333\n9999999.0\n1.0E7\n0.001\n1.0E-4\n4.9E-324\n1.7976931348623157E308\nInfinity\nNaN\n0.33333334\n1.4E-45\n2.5\nx=1.5 y=2.5\n"
    );
}

#[test]
fn what_kotlin_asks_of_a_value_directly() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // Two questions Kotlin asks of a value directly. `is Double` needs the runtime's own type for
    // one, which it has now that a floating-point value has a box; `isNaN` and its siblings are
    // one comparison each, emitted here rather than called into the runtime so the operand is
    // never boxed to ask about its bits.
    //
    // `'A' + 1` is here because those two made it reachable: Kotlin declares `Char.plus(Int): Char`
    // and only `Char.minus(Char): Int`, so the boxed result is a `Char` holding `'B'` — where the
    // rule for the OTHER narrow types, that arithmetic on them is `Int` arithmetic, would have
    // boxed an `Int` holding 66.
    assert_eq!(
        run("fun main() {\n\
             \x20   val boxed: Any = 'A' + 1\n\
             \x20   println(boxed)\n\
             \x20   println(boxed is Char)\n\
             \x20   println(boxed == 'B')\n\
             \x20   val gap: Any = 'B' - 'A'\n\
             \x20   println(gap is Int)\n\
             \x20   println(('z' - 1).toString())\n\
             \x20   val d: Any = 1.0\n\
             \x20   val f: Any = 1.0f\n\
             \x20   println(d is Double)\n\
             \x20   println(f is Float)\n\
             \x20   println(d is Float)\n\
             \x20   println((0.0 / 0.0).isNaN())\n\
             \x20   println((1.0 / 0.0).isInfinite())\n\
             \x20   println(1.0.isFinite())\n\
             \x20   println((1.0 / 0.0).isFinite())\n\
             \x20   println((0.0f / 0.0f).isNaN())\n\
             }\n"),
        "B\ntrue\ntrue\ntrue\ny\ntrue\ntrue\nfalse\ntrue\ntrue\ntrue\nfalse\ntrue\n"
    );
}
/// A callable reference is equal by WHAT IT REFERS TO, not by identity.
///
/// Kotlin's four rules in one program: two unbound references to the same declaration are equal
/// though they are different objects; two bound ones with the same receiver are equal; two bound
/// ones with different receivers are not; and a bound one never equals an unbound one. `hashCode`
/// has to agree with each `equals` it is paired with.
///
/// The values cross as `Any` on purpose. That is how the corpus asks — `checkEqual(x: Any, y: Any)`
/// — and it is the case the generator cannot see statically, so the answer has to come from the
/// object's own table rather than from anything known at the call.
#[test]
fn a_callable_reference_is_equal_by_what_it_refers_to() {
    common::expect_native_box(
        "class Foo\n\
         fun Foo.topLevelExtension(): Unit {}\n\
         fun box(): String {\n\
         \x20   val foo = Foo()\n\
         \x20   val bar = Foo()\n\
         \x20   val a: Any = Foo::topLevelExtension\n\
         \x20   val b: Any = Foo::topLevelExtension\n\
         \x20   if (a != b) return \"fail unbound\"\n\
         \x20   if (a.hashCode() != b.hashCode()) return \"fail unbound hash\"\n\
         \x20   val c: Any = foo::topLevelExtension\n\
         \x20   val d: Any = foo::topLevelExtension\n\
         \x20   if (c != d) return \"fail bound\"\n\
         \x20   if (c.hashCode() != d.hashCode()) return \"fail bound hash\"\n\
         \x20   val e: Any = bar::topLevelExtension\n\
         \x20   if (c == e) return \"fail different receivers\"\n\
         \x20   if (c == a) return \"fail bound vs unbound\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "RefEquality",
        "OK",
    );
}

#[test]
fn a_branch_ending_in_a_local_it_declares_still_has_a_value() {
    // A `when` types itself BEFORE lowering any arm, to know whether its merge block carries a
    // value. A branch spliced from an inline function ends in a local that branch declares, and
    // the slot map that answers a local's type is a lowering artifact — empty until the declaring
    // statement is emitted. So the branch had no type, the `when` typed as no-value, every arm was
    // lowered as a statement, and the destination read zero.
    //
    // `Array(n) { … }` is how that shape arrives in practice: it is an inline function, so
    // `if (c) Array(2) { 1 } else Array(5) { 1 }` answered an array of size 0 while the same
    // constructor answered 2 outside a branch. Nothing about the defect is specific to arrays.
    common::expect_box_ok_with_stdlib(
        "fun box(): String {\n\
         \x20   val c = true\n\
         \x20   val direct = Array(2) { 1 }\n\
         \x20   val inIf = if (c) Array(2) { 1 } else Array(5) { 1 }\n\
         \x20   val inWhen = when { c -> Array(2) { 1 }; else -> Array(5) { 1 } }\n\
         \x20   val sized = Array(if (c) 2 else 5) { 1 }\n\
         \x20   val counted = if (c) (1..3).map { it * 2 } else emptyList()\n\
         \x20   if (direct.size != 2) return \"fail direct: ${direct.size}\"\n\
         \x20   if (inIf.size != 2) return \"fail inIf: ${inIf.size}\"\n\
         \x20   if (inWhen.size != 2) return \"fail inWhen: ${inWhen.size}\"\n\
         \x20   if (sized.size != 2) return \"fail sized: ${sized.size}\"\n\
         \x20   if (counted.size != 3) return \"fail counted: ${counted.size}\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "P",
    );
}

#[test]
fn a_break_inside_an_expression_leaves_the_loop_with_the_expression_half_built() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `x + break` jumps out while the concatenation is still being assembled, so the store and
    // the loop's back edge never happen and the block opened for them ends in whatever the
    // abandoned expression had already materialized — a constant, with no terminator after it.
    // Cranelift rejects such a block, so the whole function was refused. The value is the point
    // as much as the compile: `x` must keep the value it had, the loop must be left once, and
    // the `continue` arm must go round exactly as many times as it is told.
    assert_eq!(
        run("fun main() {\n\
             \x20   var x = \"OK\"\n\
             \x20   while (true) {\n\
             \x20       x = x + break\n\
             \x20   }\n\
             \x20   println(x)\n\
             \x20   var seen = 0\n\
             \x20   var i = 0\n\
             \x20   while (i < 3) {\n\
             \x20       i = i + 1\n\
             \x20       val skip = \"\" + if (i == 2) continue else \"\"\n\
             \x20       seen = seen + skip.length + 1\n\
             \x20   }\n\
             \x20   println(seen)\n\
             }\n"),
        "OK\n2\n"
    );
}

#[test]
fn a_break_in_an_expression_under_a_finally_still_runs_the_finally() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // The same shape with a `finally` between the jump and the loop it leaves. The `continue` in
    // the body is abandoned mid-expression exactly as above, and on its way out it still has to
    // run the `finally` — whose own `break` is abandoned mid-expression in turn.
    assert_eq!(
        run("fun main() {\n\
             \x20   var x = \"OK\"\n\
             \x20   var ran = 0\n\
             \x20   while (true) {\n\
             \x20       try {\n\
             \x20           x = x + continue\n\
             \x20       } finally {\n\
             \x20           ran = ran + 1\n\
             \x20           x = x + break\n\
             \x20       }\n\
             \x20   }\n\
             \x20   println(x)\n\
             \x20   println(ran)\n\
             }\n"),
        "OK\n1\n"
    );
}

#[test]
fn a_collection_literal_calls_its_companion_operator_on_the_companion() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `operator fun of` is an ordinary member of the companion object, but the literal spells no
    // receiver for it. The call used to be emitted with the arguments alone — one short of the
    // declaration — which the code generator's verifier refused outright. Both overloads are
    // exercised so the shortfall is visible at two different arities.
    assert_eq!(
        run("// LANGUAGE: +CollectionLiterals\n\
             class MyList(val data: String) {\n\
             \x20   companion object {\n\
             \x20       operator fun of(vararg parts: String) = MyList(parts.size.toString())\n\
             \x20       operator fun of(first: String, second: String) = MyList(first + second)\n\
             \x20   }\n\
             }\n\
             fun main() {\n\
             \x20   val pair: MyList = [\"O\", \"K\"]\n\
             \x20   val many: MyList = [\"a\", \"b\", \"c\"]\n\
             \x20   val none: MyList = []\n\
             \x20   println(pair.data)\n\
             \x20   println(many.data)\n\
             \x20   println(none.data)\n\
             }\n"),
        "OK\n3\n0\n"
    );
}

#[test]
fn a_result_declared_narrower_than_the_value_it_returns_is_converted() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // A value typed by a type PARAMETER is carried as a reference, whatever the parameter is
    // bounded by. `fun <T : Int> foo(x: T): Int = x` returns that reference where the declaration
    // says a machine integer, so the `return` has to unbox — it used to hand the pointer straight
    // back, which the code generator's verifier refused (`result 0 has type i64, must match …
    // i32`). The nullable bound is the same shape one level out.
    assert_eq!(
        run("fun <T : Int> width(x: T): Int = x\n\
             fun <T : Long> wide(x: T): Long = x\n\
             fun <T : Boolean> truth(x: T): Boolean = x\n\
             fun main() {\n\
             \x20   println(width(17))\n\
             \x20   val computed = 3 + 4\n\
             \x20   println(width(computed))\n\
             \x20   println(wide(9000000000L))\n\
             \x20   println(truth(true))\n\
             }\n"),
        "17\n7\n9000000000\ntrue\n"
    );
}

#[test]
fn an_override_that_answers_unit_still_answers_the_base_a_value() {
    if host().is_none() {
        eprintln!("skipping: this build of krusty has no prebuilt native runtime for the host");
        return;
    }
    // `A.foo(): Any` overridden by `B.foo(): Unit`. The override's slot produces no machine value,
    // so the bridge standing in the base's slot returned nothing at all where the base's signature
    // promises a reference. `Unit` is a real Kotlin value and the runtime owns the one instance of
    // it; a caller going through `A` must get that instance back.
    assert_eq!(
        run("open class A {\n\
             \x20   open fun foo(): Any = 42\n\
             }\n\
             open class B : A() {\n\
             \x20   override fun foo(): Unit { }\n\
             }\n\
             fun main() {\n\
             \x20   val a: A = B()\n\
             \x20   println(a.foo() == Unit)\n\
             \x20   println(a.foo())\n\
             \x20   val plain: A = A()\n\
             \x20   println(plain.foo())\n\
             }\n"),
        "true\nkotlin.Unit\n42\n"
    );
}

#[test]
fn a_floating_point_comparison_stays_ieee_when_an_operand_arrives_boxed() {
    // Kotlin compares two floating-point operands by IEEE rules whenever both static types are the
    // floating-point type itself — including through a type parameter bounded by it and through its
    // nullable form. `NaN == NaN` is then false and `0.0 == -0.0` true, and BOTH verdicts reverse
    // once an operand widens to `Any`, where `equals` answers the total order instead. A boxed
    // operand does not change which rule applies, so the box is opened rather than handed to the
    // total order; `null` is not a number and is answered before any unboxing.
    //
    // Run on both backends and REQUIRED of the native one: a decline is the defect this pins, and
    // the ordinary cross-check treats a decline as a skip.
    let source = "fun <T : Double> sameDouble(d: Double, v: T): Boolean = d == v\n\
         fun <T : Float> sameFloat(f: Float, v: T): Boolean = f == v\n\
         fun box(): String {\n\
         \x20   val nan = Double.NaN\n\
         \x20   if (sameDouble(nan, nan)) return \"fail: NaN == NaN through a type parameter\"\n\
         \x20   if (!sameDouble(0.0, -0.0)) return \"fail: 0.0 != -0.0 through a type parameter\"\n\
         \x20   if (sameFloat(Float.NaN, Float.NaN)) return \"fail: Float NaN == NaN\"\n\
         \x20   if (!sameFloat(0.0f, -0.0f)) return \"fail: Float 0.0 != -0.0\"\n\
         \x20   val widened: Any = nan\n\
         \x20   if (widened != widened) return \"fail: a widened NaN is not itself\"\n\
         \x20   val absent: Double? = null\n\
         \x20   val quiet: Double? = nan\n\
         \x20   if (quiet == quiet) return \"fail: NaN? == NaN?\"\n\
         \x20   if (quiet == absent) return \"fail: NaN? == null\"\n\
         \x20   if (absent != absent) return \"fail: null != null\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "Ieee");
    common::expect_native_box(source, "Ieee", "OK");
}

#[test]
fn an_interface_property_implemented_at_another_representation_is_bridged() {
    // `interface C { var size: Int }` implemented by `class B : C, A<Int>()` where `A<T>` declares
    // `var size: T`. The interface's accessors carry a machine integer and the inherited ones carry
    // a reference, so pointing the interface's number at them would have a caller read that integer
    // as a pointer. The number takes a bridge wearing the interface's carrier instead — and the
    // same holds in the other direction, where `D` overrides with an `Int` a base slot that carries
    // a reference, so the base's own slot takes one too.
    //
    // A is neither `open` nor an override in `size`, and B overrides nothing: no declaration in the
    // file says this property dispatches, which is why the fact has to be read off the interface it
    // is handed to.
    let source = "open class A<T> {\n\
         \x20   open var size: T = 56 as T\n\
         }\n\
         interface C {\n\
         \x20   var size: Int\n\
         }\n\
         open class B : C, A<Int>()\n\
         open class D : B() {\n\
         \x20   override var size: Int = 117\n\
         }\n\
         fun <T> widen(a: A<T>, value: T) {\n\
         \x20   a.size = value\n\
         }\n\
         fun box(): String {\n\
         \x20   val b = B()\n\
         \x20   if (b.size != 56) return \"fail 1: ${b.size}\"\n\
         \x20   b.size = 55\n\
         \x20   if (b.size != 55) return \"fail 2: ${b.size}\"\n\
         \x20   val c: C = b\n\
         \x20   if (c.size != 55) return \"fail 3: ${c.size}\"\n\
         \x20   c.size = 57\n\
         \x20   if (c.size != 57) return \"fail 4: ${c.size}\"\n\
         \x20   widen(b, 42)\n\
         \x20   if (b.size != 42) return \"fail 5: ${b.size}\"\n\
         \x20   val d = D()\n\
         \x20   if (d.size != 117) return \"fail 6: ${d.size}\"\n\
         \x20   widen(d, 42)\n\
         \x20   if (d.size != 42) return \"fail 7: ${d.size}\"\n\
         \x20   val dc: C = d\n\
         \x20   if (dc.size != 42) return \"fail 8: ${dc.size}\"\n\
         \x20   dc.size = 7\n\
         \x20   if (d.size != 7) return \"fail 9: ${d.size}\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "IfaceProp");
    common::expect_native_box(source, "IfaceProp", "OK");
}

#[test]
fn a_unit_typed_local_is_still_a_value_that_can_be_read() {
    // `Unit` is a VALUE in Kotlin and the runtime owns the one instance of it, so a local of that
    // type holds no machine value — there is nothing to put in a variable. It is still readable:
    // the declaration was dropped and every later mention of the local reported a slot that was
    // never declared. A read now answers `Unit`, which a position wanting a reference turns into
    // the singleton, exactly as a `Unit`-returning call's result does.
    let source = "fun sideEffect(text: String): Unit {}\n\
         fun explicit() {\n\
         \x20   return Unit\n\
         }\n\
         fun box(): String {\n\
         \x20   val answered = sideEffect(\"first\")\n\
         \x20   if (answered.toString() != \"kotlin.Unit\") return \"fail 1: $answered\"\n\
         \x20   val returned = explicit()\n\
         \x20   if (returned.toString() != \"kotlin.Unit\") return \"fail 2: $returned\"\n\
         \x20   val written: Unit = Unit\n\
         \x20   if (written != Unit) return \"fail 3\"\n\
         \x20   if (answered != returned) return \"fail 4\"\n\
         \x20   if (answered !== Unit) return \"fail 5\"\n\
         \x20   val widened: Any = answered\n\
         \x20   if (widened !== Unit) return \"fail 6\"\n\
         \x20   var reassigned: Unit = Unit\n\
         \x20   reassigned = sideEffect(\"second\")\n\
         \x20   if (reassigned.toString() != \"kotlin.Unit\") return \"fail 7\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "UnitLocal");
    common::expect_native_box(source, "UnitLocal", "OK");
}

#[test]
fn a_do_while_condition_reads_what_its_body_declares() {
    // Kotlin scopes a `do`-block's locals into the `while` that closes it, so the condition is the
    // one place a loop test may read a local the BODY declares. The test was lowered before the
    // body whatever the loop's shape, so those reads found a slot that did not exist yet. The
    // block it fills is the same; only when it is filled changes.
    let source = "fun box(): String {\n\
         \x20   var x = 0\n\
         \x20   do {\n\
         \x20       x++\n\
         \x20       val limit = x + 5\n\
         \x20   } while (limit < 10)\n\
         \x20   if (x != 5) return \"fail 1: $x\"\n\
         \x20   var rounds = 0\n\
         \x20   do {\n\
         \x20       val left = \"X\"\n\
         \x20       val right = \"Y\"\n\
         \x20       rounds++\n\
         \x20   } while (left + right != \"XY\")\n\
         \x20   if (rounds != 1) return \"fail 2: $rounds\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "DoWhileScope");
    common::expect_native_box(source, "DoWhileScope", "OK");
}

#[test]
fn a_break_a_diverging_finally_swallows_does_not_leave_the_loop() {
    // `while (true) { try { break } finally { return x } }`: the `finally` returns before the
    // `break` arrives, so the break never completes and the loop is never left. The exit was
    // marked reachable at the `break` regardless, which made the position after the loop live —
    // and a function whose body is a `while (true)` nothing leaves may end there, because that
    // position is `Nothing`. Marking it reachable turned such a function into one that falls off
    // its end. The mark now happens where the jump does.
    let source = "class Trace {\n\
         \x20   var seen = \"\"\n\
         \x20   operator fun plus(step: String): Trace {\n\
         \x20       seen += step\n\
         \x20       return this\n\
         \x20   }\n\
         \x20   override fun toString(): String = seen\n\
         }\n\
         fun swallowed(): Trace {\n\
         \x20   val trace = Trace()\n\
         \x20   while (true) {\n\
         \x20       try {\n\
         \x20           trace + \"Try\"\n\
         \x20           break\n\
         \x20       } finally {\n\
         \x20           return trace + \"Finally\"\n\
         \x20       }\n\
         \x20   }\n\
         }\n\
         fun box(): String {\n\
         \x20   val answered = swallowed().toString()\n\
         \x20   if (answered != \"TryFinally\") return \"fail 1: $answered\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "SwallowedBreak");
    common::expect_native_box(source, "SwallowedBreak", "OK");
}

#[test]
fn an_exhaustive_when_whose_arms_all_return_ends_the_function() {
    // A `when` over an enum or a sealed hierarchy needs no `else` because the frontend proved one
    // unreachable. This generator cannot repeat that proof — it does not have the hierarchy — so
    // the `when` keeps a fall-through edge, and a function whose every arm returns then looks like
    // one that falls off its end. It was declined; the end is now the runtime's loud failure,
    // which is where kotlinc puts `NoWhenBranchMatchedException` for the same reason.
    let source = "enum class Single { ONLY }\n\
         sealed class Outcome {\n\
         \x20   class Failed(val why: String) : Outcome()\n\
         \x20   class Worked(val answer: String) : Outcome()\n\
         }\n\
         fun overEnum(value: Single): String {\n\
         \x20   when (value) {\n\
         \x20       Single.ONLY -> return \"enum\"\n\
         \x20   }\n\
         }\n\
         fun overSealed(outcome: Outcome): String {\n\
         \x20   when (outcome) {\n\
         \x20       is Outcome.Failed -> throw IllegalStateException(outcome.why)\n\
         \x20       is Outcome.Worked -> return outcome.answer\n\
         \x20   }\n\
         }\n\
         fun overBoolean(flag: Boolean): String {\n\
         \x20   when (flag) {\n\
         \x20       true -> return \"yes\"\n\
         \x20       false -> return \"no\"\n\
         \x20   }\n\
         }\n\
         fun box(): String {\n\
         \x20   if (overEnum(Single.ONLY) != \"enum\") return \"fail 1\"\n\
         \x20   if (overSealed(Outcome.Worked(\"worked\")) != \"worked\") return \"fail 2\"\n\
         \x20   if (overBoolean(true) != \"yes\") return \"fail 3\"\n\
         \x20   if (overBoolean(false) != \"no\") return \"fail 4\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "ExhaustiveWhenEnd");
    common::expect_native_box(source, "ExhaustiveWhenEnd", "OK");
}

#[test]
fn an_is_check_asks_a_scalar_operand_through_its_box() {
    // Kotlin has no subtyping among the primitive types, so an `is` check on a scalar reads as
    // settled — but `5 is Number` and `1u is Comparable<UInt>` are true, and answering those needs
    // a hierarchy this generator does not have. Each primitive's box carries the descriptor that
    // does, an unsigned one its own, so boxing and asking the runtime is both correct and the only
    // rule needed. `Unit` is the same question with the singleton as the operand.
    let source = "fun <T> asGiven(value: T): T = value\n\
         fun box(): String {\n\
         \x20   val whole: Int = 5\n\
         \x20   if (whole !is Number) return \"fail 1\"\n\
         \x20   if (whole !is Comparable<Int>) return \"fail 2\"\n\
         \x20   val wide: Long = 1L\n\
         \x20   if (wide !is Long) return \"fail 3\"\n\
         \x20   val fraction: Double = 1.1\n\
         \x20   if (fraction !is Double) return \"fail 4\"\n\
         \x20   val unsigned: UInt = 1u\n\
         \x20   if (unsigned !is UInt) return \"fail 5\"\n\
         \x20   val nothingness: Unit = asGiven(Unit)\n\
         \x20   if (nothingness !is Unit) return \"fail 6\"\n\
         \x20   val widened: Any = unsigned\n\
         \x20   if (widened is Int) return \"fail 7\"\n\
         \x20   if (widened !is UInt) return \"fail 8\"\n\
         \x20   val boxed: Any = whole\n\
         \x20   if (boxed !is Int) return \"fail 9\"\n\
         \x20   if (boxed is Long) return \"fail 10\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "IsScalar");
    common::expect_native_box(source, "IsScalar", "OK");
}

#[test]
fn a_class_may_extend_an_exception_the_runtime_owns() {
    // `kotlin.Throwable` and the exceptions Kotlin declares under it are classes no file declares,
    // and the layout pass declined any class extending one. The runtime already carries a `KType`
    // and a storage layout for each, which is the same arrangement `kotlin.Enum` has had all along:
    // the base's fields come first, its `toString` fills `kotlin.Any`'s slot, and the subclass's
    // descriptor points at the runtime's — which is the whole of what makes a `catch` clause take
    // the subclass, since matching a clause walks exactly that chain.
    let source = "class Plain : Exception(\"plain\")\n\
         class Named(message: String) : Exception(message)\n\
         class Silent : Throwable()\n\
         class State(message: String) : IllegalStateException(message)\n\
         fun box(): String {\n\
         \x20   if (Named(\"foo\").message != \"foo\") return \"fail 1\"\n\
         \x20   if (Silent().message != null) return \"fail 2: ${Silent().message}\"\n\
         \x20   val caught = try {\n\
         \x20       throw Plain()\n\
         \x20   } catch (e: Throwable) {\n\
         \x20       e.message\n\
         \x20   }\n\
         \x20   if (caught != \"plain\") return \"fail 3: $caught\"\n\
         \x20   val byBase = try {\n\
         \x20       throw Named(\"base\")\n\
         \x20   } catch (e: Exception) {\n\
         \x20       e.message\n\
         \x20   }\n\
         \x20   if (byBase != \"base\") return \"fail 4: $byBase\"\n\
         \x20   val precise = try {\n\
         \x20       throw State(\"precise\")\n\
         \x20   } catch (e: IllegalStateException) {\n\
         \x20       e.message\n\
         \x20   }\n\
         \x20   if (precise != \"precise\") return \"fail 5: $precise\"\n\
         \x20   var order = \"\"\n\
         \x20   try {\n\
         \x20       throw Silent()\n\
         \x20   } catch (e: Exception) {\n\
         \x20       order += \"wrong\"\n\
         \x20   } catch (e: Throwable) {\n\
         \x20       order += \"right\"\n\
         \x20   }\n\
         \x20   if (order != \"right\") return \"fail 6: $order\"\n\
         \x20   if (Named(\"shown\").toString() != \"Named: shown\") return \"fail 7: ${Named(\"shown\")}\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "RuntimeBase");
    common::expect_native_box(source, "RuntimeBase", "OK");
}

#[test]
fn a_list_answers_its_first_and_last_element() {
    // `first()` and `last()` with no predicate are a question about the ends of the list, which
    // the runtime already had the pieces for. Kotlin raises `NoSuchElementException` on an empty
    // one rather than answering null, and the distinction is not academic: a list of a nullable
    // element type has a perfectly good null first element, and the two must stay apart.
    //
    // The one-argument forms take a LAMBDA and are a different question entirely — an inline
    // declaration whose body decides which element — so they are not these.
    let source = "fun box(): String {\n\
         \x20   val letters = listOf(\"O\", \"K\", \"!\")\n\
         \x20   if (letters.first() != \"O\") return \"fail 1\"\n\
         \x20   if (letters.last() != \"!\") return \"fail 2\"\n\
         \x20   val one = listOf(7)\n\
         \x20   if (one.first() != 7) return \"fail 3\"\n\
         \x20   if (one.last() != 7) return \"fail 4\"\n\
         \x20   val nullable: List<String?> = listOf(null, \"x\")\n\
         \x20   if (nullable.first() != null) return \"fail 5\"\n\
         \x20   if (nullable.last() != \"x\") return \"fail 6\"\n\
         \x20   val empty = listOf<String>()\n\
         \x20   var raised = \"none\"\n\
         \x20   try {\n\
         \x20       empty.first()\n\
         \x20   } catch (e: NoSuchElementException) {\n\
         \x20       raised = \"first\"\n\
         \x20   }\n\
         \x20   if (raised != \"first\") return \"fail 7: $raised\"\n\
         \x20   try {\n\
         \x20       empty.last()\n\
         \x20   } catch (e: NoSuchElementException) {\n\
         \x20       raised = \"last\"\n\
         \x20   }\n\
         \x20   if (raised != \"last\") return \"fail 8: $raised\"\n\
         \x20   return \"OK\"\n\
         }\n";
    common::expect_box_ok_with_stdlib(source, "ListEnds");
    common::expect_native_box(source, "ListEnds", "OK");
}

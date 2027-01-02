//! A cinterop library that ships the C code of its `.def` file as LLVM bitcode, as Kotlin/Native's
//! own `cinterop` writes it: krusty links the helpers a program calls by translating that bitcode,
//! and the program prints what Kotlin/Native's own build of it prints.

use super::common;
use super::interop::{c_compiler, Scratch};
use std::path::Path;
use std::process::Command;

/// Helpers that only call and return: a constant, a call into the C library with a pointer
/// argument and an `unsigned long` result, and a call with no arguments. `extern` declarations,
/// not includes, so the library declares exactly these four.
const DEFINITION: &str = "\
package = stubs
---
extern unsigned long strlen(const char *);
extern int getpid(void);
int answer(void) { return 42; }
unsigned long length_of(const char *text) { return strlen(text); }
int current_pid(void) { return getpid(); }
";

const PROGRAM: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlinx.cinterop.*
import stubs.answer
import stubs.current_pid
import stubs.length_of

fun main() {
    println(answer())
    println(memScoped {
        val text = allocArray<ByteVar>(6)
        for ((index, letter) in \"hello\".withIndex()) text[index] = letter.code.toByte()
        text[5] = 0
        length_of(text)
    })
    println(current_pid() > 0)
}
";

fn run(executable: &Path) -> String {
    let output = common::run_freshly_written(&mut Command::new(executable)).expect("run");
    assert!(output.status.success(), "exit {:?}", output.status.code());
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

#[test]
fn helpers_a_library_carries_as_bitcode_run_as_kotlin_natives_build_of_them_does() {
    let on_linux_x64 = krusty_native::NativeTarget::host().is_some_and(|target| {
        target.konan_name() == Some("linux_x64") && krusty_native::can_link(target)
    });
    if !on_linux_x64 {
        return;
    }
    if c_compiler().is_none() || crate::reference_recording_support::kotlin_native_root().is_none()
    {
        return;
    }
    let scratch = Scratch::new();
    let work = &scratch.0;
    let definition = work.join("stubs.def");
    std::fs::write(&definition, DEFINITION).expect("write the definition");
    let include = work.join("include");
    std::fs::create_dir_all(&include).expect("create the include directory");
    let library =
        common::kotlin_native_cinterop(&definition, &include, &[], &work.join("stubs-klib"));
    let oracle_dir = work.join("oracle");
    std::fs::create_dir_all(&oracle_dir).expect("create the oracle directory");
    let main = oracle_dir.join("main.kt");
    std::fs::write(&main, PROGRAM).expect("write the program");
    let (built, _) = crate::reference_invocation_support::run_reference(
        krusty::compilation_target::CompilationTarget::Native,
        &oracle_dir,
        std::slice::from_ref(&main),
        &["-l".to_owned(), library.display().to_string()],
        true,
    )
    .expect("the Kotlin/Native distribution built the program");
    assert_eq!(built.status, 0, "official program: {}", built.stderr);
    let expected = run(&oracle_dir.join("program.kexe"));
    assert_eq!(expected, "42\n5\ntrue\n");

    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-l"])
        .arg(&library)
        .arg("-o")
        .arg(work.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        (
            compiled.status.code(),
            String::from_utf8_lossy(&compiled.stdout).into_owned(),
            String::from_utf8_lossy(&compiled.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty compiles and links the program silently"
    );
    assert_eq!(run(&work.join("app.kexe")), expected);
}

/// C code in a `.def` file: helpers defined `static` as `posix.def` defines its, one of them
/// updating a global variable the code defines.
const SECTION_DEFINITION: &str = "\
package = section
headers = limits.h
---
int counter;
extern int *__h_errno_location(void);
static int resolver_code(void) { return *__h_errno_location(); }
static int largest(void) { return INT_MAX; }
static int add_ints(int a, int b) { return a + b; }
static int bump(int by) { counter += by; return counter; }
static double halve(double value) { return value / 2; }
";

const SECTION_PROGRAM: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import section.add_ints
import section.bump
import section.halve
import section.largest

fun main() {
    println(add_ints(3, 4))
    println(bump(5))
    println(bump(-2))
    println(halve(7.0))
    println(largest())
}
";

/// The C code of a `.def` file built by krusty's own cinterop is machine code in the library's
/// `included/` directory, which krusty links and Kotlin/Native links alike.
#[test]
fn c_code_of_a_def_file_that_krusty_compiles_links_in_krusty_and_in_kotlin_native() {
    let on_linux_x64 = krusty_native::NativeTarget::host().is_some_and(|target| {
        target.konan_name() == Some("linux_x64") && krusty_native::can_link(target)
    });
    if !on_linux_x64 {
        return;
    }
    if c_compiler().is_none() || crate::reference_recording_support::kotlin_native_root().is_none()
    {
        return;
    }
    let scratch = Scratch::new();
    let work = &scratch.0;
    let definition = work.join("section.def");
    std::fs::write(&definition, SECTION_DEFINITION).expect("write the definition");
    let library = work.join("section.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(&definition)
        .arg("-o")
        .arg(&library)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stdout).into_owned(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty cinterop builds the library silently"
    );
    let oracle_dir = work.join("oracle");
    std::fs::create_dir_all(&oracle_dir).expect("create the oracle directory");
    let main = oracle_dir.join("main.kt");
    std::fs::write(&main, SECTION_PROGRAM).expect("write the program");
    let (official, _) = crate::reference_invocation_support::run_reference(
        krusty::compilation_target::CompilationTarget::Native,
        &oracle_dir,
        std::slice::from_ref(&main),
        &["-l".to_owned(), library.display().to_string()],
        true,
    )
    .expect("the Kotlin/Native distribution built the program");
    assert_eq!(official.status, 0, "official program: {}", official.stderr);
    let expected = run(&oracle_dir.join("program.kexe"));
    assert_eq!(expected, "7\n5\n3\n3.5\n2147483647\n");

    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-l"])
        .arg(&library)
        .arg("-o")
        .arg(work.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        (
            compiled.status.code(),
            String::from_utf8_lossy(&compiled.stdout).into_owned(),
            String::from_utf8_lossy(&compiled.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty compiles and links the program silently"
    );
    assert_eq!(run(&work.join("app.kexe")), expected);
}

/// Two libraries that each define a `static` helper of one name and expose it from a package of
/// their own: a program that uses both links, and prints what Kotlin/Native prints.
const FIRST_DEFINITION: &str = "\
package = first
---
static int helper(void) { return 1; }
";

const SECOND_DEFINITION: &str = "\
package = second
---
static int helper(void) { return 2; }
";

const TWO_LIBRARIES_PROGRAM: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

fun main() {
    println(first.helper())
    println(second.helper())
}
";

#[test]
fn two_libraries_that_define_a_static_helper_of_one_name_link_into_one_program() {
    let on_linux_x64 = krusty_native::NativeTarget::host().is_some_and(|target| {
        target.konan_name() == Some("linux_x64") && krusty_native::can_link(target)
    });
    if !on_linux_x64 {
        return;
    }
    if c_compiler().is_none() || crate::reference_recording_support::kotlin_native_root().is_none()
    {
        return;
    }
    let scratch = Scratch::new();
    let work = &scratch.0;
    let build_library = |name: &str, definition: &str| {
        let path = work.join(format!("{name}.def"));
        std::fs::write(&path, definition).expect("write the definition");
        let library = work.join(format!("{name}.klib"));
        let built = Command::new(common::krusty_binary())
            .arg("cinterop")
            .arg("-def")
            .arg(&path)
            .arg("-o")
            .arg(&library)
            .output()
            .expect("run krusty cinterop");
        assert_eq!(
            (
                built.status.code(),
                String::from_utf8_lossy(&built.stdout).into_owned(),
                String::from_utf8_lossy(&built.stderr).into_owned()
            ),
            (Some(0), String::new(), String::new()),
            "krusty cinterop builds {name} silently"
        );
        library
    };
    let libraries = [
        build_library("first", FIRST_DEFINITION),
        build_library("second", SECOND_DEFINITION),
    ];
    let library_arguments: Vec<String> = libraries
        .iter()
        .flat_map(|library| ["-l".to_owned(), library.display().to_string()])
        .collect();
    let oracle_dir = work.join("oracle");
    std::fs::create_dir_all(&oracle_dir).expect("create the oracle directory");
    let main = oracle_dir.join("main.kt");
    std::fs::write(&main, TWO_LIBRARIES_PROGRAM).expect("write the program");
    let (official, _) = crate::reference_invocation_support::run_reference(
        krusty::compilation_target::CompilationTarget::Native,
        &oracle_dir,
        std::slice::from_ref(&main),
        &library_arguments,
        true,
    )
    .expect("the Kotlin/Native distribution built the program");
    assert_eq!(official.status, 0, "official program: {}", official.stderr);
    let expected = run(&oracle_dir.join("program.kexe"));
    assert_eq!(expected, "1\n2\n");

    let compiled = Command::new(common::krusty_binary())
        .arg("kotlinc-native")
        .args(&library_arguments)
        .arg("-o")
        .arg(work.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        (
            compiled.status.code(),
            String::from_utf8_lossy(&compiled.stdout).into_owned(),
            String::from_utf8_lossy(&compiled.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty compiles and links the program silently"
    );
    assert_eq!(run(&work.join("app.kexe")), expected);
}

/// One helper that only computes and one that calls into the C library, each called from a
/// function of its own so the code of each call can be read apart.
const HAND_OFF_DEFINITION: &str = "\
package = handoff
---
extern int getpid(void);
int add_one(int x) { return x + 1; }
int current_pid(void) { return getpid(); }
";

const HAND_OFF_PROGRAM: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import handoff.add_one
import handoff.current_pid

fun computes(x: Int): Int = add_one(x)

fun reaches_the_c_library(): Int = current_pid()

fun main() {
    println(computes(41))
    println(reaches_the_c_library() > 0)
}
";

/// The program lets other threads take the mutator lock around a call into C only when the
/// callee can wait: the helper that computes is called in place, the one that calls `getpid` is
/// bracketed by `kt_native_enter` and `kt_native_leave`.
#[test]
fn a_call_of_a_helper_that_cannot_wait_keeps_the_mutator_lock() {
    let on_linux_x64 = krusty_native::NativeTarget::host().is_some_and(|target| {
        target.konan_name() == Some("linux_x64") && krusty_native::can_link(target)
    });
    if !on_linux_x64 || c_compiler().is_none() {
        return;
    }
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return;
    }
    let Ok(disassembler) = which_objdump() else {
        return;
    };
    let scratch = Scratch::new();
    let work = &scratch.0;
    let definition = work.join("handoff.def");
    std::fs::write(&definition, HAND_OFF_DEFINITION).expect("write the definition");
    let include = work.join("include");
    std::fs::create_dir_all(&include).expect("create the include directory");
    let library =
        common::kotlin_native_cinterop(&definition, &include, &[], &work.join("handoff-klib"));
    let main = work.join("main.kt");
    std::fs::write(&main, HAND_OFF_PROGRAM).expect("write the program");
    let compiled = Command::new(common::krusty_binary())
        .env("KRUSTY_NATIVE_SYMBOL_TABLE", "1")
        .args(["kotlinc-native", "-l"])
        .arg(&library)
        .arg("-o")
        .arg(work.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        (
            compiled.status.code(),
            String::from_utf8_lossy(&compiled.stderr).into_owned()
        ),
        (Some(0), String::new()),
        "krusty compiles and links the program"
    );
    assert_eq!(run(&work.join("app.kexe")), "42\ntrue\n");
    let listing = Command::new(disassembler)
        .arg("-d")
        .arg(work.join("app.kexe"))
        .output()
        .expect("disassemble the program");
    let listing = String::from_utf8_lossy(&listing.stdout).into_owned();
    // The function the program wrote calls the module's function that holds the call into C, so
    // the calls of both are read.
    let direct_calls = |function: &str| -> Vec<String> {
        let mut inside = false;
        let mut found = Vec::new();
        for line in listing.lines() {
            if line.ends_with(">:") {
                inside = line.ends_with(&format!("<{function}>:"));
            } else if inside && line.contains("call") {
                found.push(
                    line.rsplit('<')
                        .next()
                        .unwrap_or("")
                        .trim_end_matches('>')
                        .to_owned(),
                );
            }
        }
        found
    };
    let calls = |function: &str| -> Vec<String> {
        let mut all = direct_calls(function);
        for callee in direct_calls(function) {
            if callee.starts_with("kt_mod_app_") {
                all.extend(direct_calls(&callee));
            }
        }
        all
    };
    let hand_offs = |function: &str| {
        calls(function)
            .iter()
            .filter(|callee| *callee == "kt_native_enter")
            .count()
    };
    assert_eq!(
        (
            hand_offs("computes__Int"),
            hand_offs("reaches_the_c_library")
        ),
        (0, 1),
        "the helper that computes is called in place, the one that calls the C library is \
         bracketed by the hand-off of the lock"
    );
}

fn which_objdump() -> Result<&'static str, ()> {
    Command::new("objdump")
        .arg("--version")
        .output()
        .map(|_| "objdump")
        .map_err(|_| ())
}

#[test]
fn foreign_calls_omit_lock_hand_off_only_for_direct_non_blocking_symbols() {
    use krusty::backend::Backend as _;
    use krusty::diag::DiagSink;
    use krusty::features::Session;
    use krusty::source::SourceInput;
    use krusty_native::{Arch, CraneliftBackend, Entry, NativeTarget};

    let target = NativeTarget::new(Arch::X86_64, krusty_native::Os::Linux);
    let Some(stdlib) = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    ) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB is unavailable"
        );
        return;
    };
    if let Err(error) = krusty_native::cinterop::target_sysroot(target) {
        panic!("the pinned Native sysroot is required: {error}");
    }
    let scratch = Scratch::new();
    let header = scratch.0.join("calls.h");
    std::fs::write(
        &header,
        "typedef struct { double x; double y; } Pair;\n\
         int fast_add(int a, int b);\n\
         int slow_call(int a);\n\
         Pair fast_pair(double x, double y);\n\
         Pair slow_pair(double x, double y);\n",
    )
    .expect("write header");
    let definition = scratch.0.join("calls.def");
    std::fs::write(
        &definition,
        "package = calls\nheaders = calls.h\nheaderFilter = calls.h\n",
    )
    .expect("write def");
    let klib = scratch.0.join("calls.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-target")
        .arg(target.konan_name().expect("a Kotlin/Native target name"))
        .arg("-def")
        .arg(&definition)
        .arg("-compiler-option")
        .arg(format!("-I{}", scratch.0.display()))
        .arg("-o")
        .arg(&klib)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new())
    );

    let non_blocking: krusty::fx_hash::HashSet<String> = ["fast_add", "fast_pair"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let emit_objects = |source: &str| -> Vec<Vec<u8>> {
        let (libraries, _imports) = krusty_native::NativeKlibInputs::open(
            &[
                krusty::klib_libraries::KlibLibraryInput::dependency(klib.clone()),
                krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
                    stdlib.clone(),
                    krusty::klib_libraries::KlibStdlibSemantics::Native,
                ),
            ],
            target,
            krusty::klib_libraries::KlibSignatureLink::default(),
        )
        .expect("open interop library")
        .into_parts();
        let inputs = [SourceInput::kotlin(source).with_file_stem("calls")];
        let stems = ["calls".to_owned()];
        let mut diags = DiagSink::new();
        let backend = CraneliftBackend::new(target)
            .with_entry(Entry::Box)
            .with_non_blocking_c_functions(non_blocking.clone())
            .verified();
        let analysis = krusty::frontend::analyze_source_set_streaming(
            &inputs,
            krusty::frontend::PlatformProvider::new(
                backend.compilation_target(),
                Box::new(libraries),
            ),
            &Session::new(krusty::features::LangFeatures::from_environment(), "calls"),
            &mut diags,
        );
        let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
        assert_eq!(
            diags.render_all(
                &[("calls.kt", source)],
                krusty::diag::DiagnosticNames::Hidden
            ),
            ""
        );
        artifacts
            .into_iter()
            .filter(|(name, _)| name.ends_with(".o"))
            .map(|(_, bytes)| bytes)
            .collect()
    };
    let references_lock_handoff = |objects: &[Vec<u8>]| -> bool {
        let enter = b"\0kt_native_enter\0";
        objects
            .iter()
            .any(|bytes| bytes.windows(enter.len()).any(|w| w == enter))
    };

    let cases = [
        (
            "direct non-blocking C call",
            "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
             import calls.fast_add\n\
             fun run(a: Int, b: Int): Int = fast_add(a, b)\n\
             fun box(): String = \"OK\"\n",
            false,
        ),
        (
            "direct blocking C call",
            "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
             import calls.slow_call\n\
             fun run(a: Int): Int = slow_call(a)\n\
             fun box(): String = \"OK\"\n",
            true,
        ),
        (
            "direct non-blocking struct C call",
            "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
             import calls.fast_pair\n\
             import calls.Pair\n\
             import kotlinx.cinterop.CValue\n\
             fun run(x: Double, y: Double): CValue<Pair> = fast_pair(x, y)\n\
             fun box(): String = \"OK\"\n",
            false,
        ),
        (
            "direct blocking struct C call",
            "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
             import calls.slow_pair\n\
             import calls.Pair\n\
             import kotlinx.cinterop.CValue\n\
             fun run(x: Double, y: Double): CValue<Pair> = slow_pair(x, y)\n\
             fun box(): String = \"OK\"\n",
            true,
        ),
        (
            "indirect scalar C call",
            "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
             import kotlinx.cinterop.CFunction\n\
             import kotlinx.cinterop.CPointer\n\
             import kotlinx.cinterop.invoke\n\
             fun run(fn: CPointer<CFunction<(Int) -> Int>>): Int = fn(1)\n\
             fun box(): String = \"OK\"\n",
            true,
        ),
        (
            "indirect struct C call",
            "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
             import calls.Pair\n\
             import calls.fast_pair\n\
             import kotlinx.cinterop.CFunction\n\
             import kotlinx.cinterop.CPointer\n\
             import kotlinx.cinterop.CValue\n\
             import kotlinx.cinterop.invoke\n\
             fun run(fn: CPointer<CFunction<(CValue<Pair>) -> Double>>): Double = fn(fast_pair(1.0, 2.0))\n\
             fun box(): String = \"OK\"\n",
            true,
        ),
    ];
    for (label, source, expects_handoff) in cases {
        let objects = emit_objects(source);
        assert!(!objects.is_empty(), "{label}: lowered to an object");
        assert_eq!(
            references_lock_handoff(&objects),
            expects_handoff,
            "{label}"
        );
    }
}

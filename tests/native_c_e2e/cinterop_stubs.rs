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

//! A library body kotlinc-native compiled against an interop KLIB, lowered by krusty: its calls of
//! the KLIB's C functions bind by exact signature to the interop declarations the consumer links,
//! and are made as direct C calls.
//!
//! PLATFORM-SPECIFIC: cinterop and `platform.posix` exist only on Kotlin/Native, and the producer
//! is the official Kotlin/Native compiler.

use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::backend::Backend as _;
use krusty::diag::{DiagSink, DiagnosticNames};
use krusty::klib_libraries::{KlibLibraryInput, KlibSignatureLink, KlibStdlibSemantics};
use krusty::source::SourceInput;
use krusty_native::{Arch, CraneliftBackend, Entry, NativeTarget};

use super::common;
use super::interop::{
    c_compiler, c_object, fixture, Scratch, POINTER_IMPLEMENTATION, SUM_IMPLEMENTATION,
};
use krusty::features::Session;

const SUM_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.directc.krusty_fixture_sum

fun answer(): Int = krusty_fixture_sum(19, 23)
";

const SUM_CONSUMER: &str = "\
import lib.answer

fun box(): String = if (answer() == 42) \"OK\" else \"wrong: ${answer()}\"
";

const THREAD_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.pthread_self

fun thread(): ULong = pthread_self()
";

const THREAD_CONSUMER: &str = "\
import lib.thread

fun box(): String = if (thread() != 0UL) \"OK\" else \"fail: ${thread()}\"
";

const PROCESS_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.getpid

fun process(): Int = getpid()
";

const ERRNO_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.close
import platform.posix.errno
import platform.posix.kill

fun failedClose(): Int {
    close(-1)
    return errno
}

fun failedCalls(): String {
    close(-1)
    val first = errno
    kill(2147483647, 0)
    val second = errno
    val kept = errno
    return \"$first/$second/$kept\"
}
";

const ERRNO_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import lib.failedCalls
import lib.failedClose
import platform.posix.close
import platform.posix.errno

fun box(): String {
    close(-1)
    if (errno != 9) return \"source EBADF expected, got $errno\"
    val own = failedClose()
    if (own != 9) return \"EBADF expected, got $own\"
    val calls = failedCalls()
    return if (calls == \"9/3/3\") \"OK\" else \"errno across calls: $calls\"
}
";

const LIBC_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import kotlinx.cinterop.*
import platform.posix.*

fun filesAndNames(): String {
    if (access(\"/\", F_OK) != 0) return \"access of a directory\"
    if (access(\"/krusty-missing\", F_OK) != -1 || errno != ENOENT) return \"access of a missing path: $errno\"
    val directory = \"/tmp/krusty_libc_${getpid()}\"
    if (mkdir(directory, 493u) != 0) return \"mkdir: $errno\"
    val from = \"$directory/from\"
    val to = \"$directory/to\"
    val descriptor = open(from, O_WRONLY or O_CREAT, 420)
    if (descriptor < 0) return \"open: $errno\"
    close(descriptor)
    for (suffix in listOf(\"/\", \"/.\", \"/..\", \"/../from\")) {
        if (realpath(from + suffix, null) != null || errno != ENOTDIR) return \"realpath through a file with $suffix: $errno\"
    }
    if (rename(from, to) != 0) return \"rename: $errno\"
    if (access(from, F_OK) == 0) return \"the old name remains\"
    if (access(to, R_OK or W_OK) != 0) return \"the new name\"
    if (remove(to) != 0) return \"remove of a file: $errno\"
    if (remove(directory) != 0) return \"remove of a directory: $errno\"
    if (access(directory, F_OK) == 0) return \"the directory remains\"
    val resolved = realpath(\"/usr/../tmp/./\", null) ?: return \"realpath: $errno\"
    val text = resolved.toKString()
    free(resolved)
    if (text != \"/tmp\") return \"realpath gave $text\"
    if (realpath(\"/krusty-missing/x\", null) != null || errno != ENOENT) return \"realpath of a missing path: $errno\"
    if (rename(\"/krusty-missing\", \"/krusty-other\") != -1 || errno != ENOENT) return \"rename of a missing path\"
    return \"OK\"
}

fun timeAndMemory(): String = memScoped {
    val moment = alloc<time_tVar>()
    val fields = alloc<tm>()
    val seen = StringBuilder()
    for (seconds in longArrayOf(1_000_000_000L, -1L, 951_782_400L, 0L, 4_102_444_800L)) {
        moment.value = seconds
        if (gmtime_r(moment.ptr, fields.ptr) == null) return@memScoped \"gmtime_r: $errno\"
        seen.append(\"${fields.tm_year + 1900}-${fields.tm_mon + 1}-${fields.tm_mday} ${fields.tm_hour}:${fields.tm_min}:${fields.tm_sec} w${fields.tm_wday} y${fields.tm_yday};\")
    }
    val block = malloc(100u)?.reinterpret<ByteVar>() ?: return@memScoped \"malloc\"
    for (index in 0 until 100) block[index] = index.toByte()
    val grown = realloc(block, 5000u)?.reinterpret<ByteVar>() ?: return@memScoped \"realloc\"
    for (index in 0 until 100) if (grown[index] != index.toByte()) return@memScoped \"realloc lost byte $index\"
    free(grown)
    val zeroed = calloc(64u, 8u)?.reinterpret<ByteVar>() ?: return@memScoped \"calloc\"
    for (index in 0 until 512) if (zeroed[index] != 0.toByte()) return@memScoped \"calloc byte $index\"
    free(zeroed)
    val pause = alloc<timespec>()
    pause.tv_sec = 0
    pause.tv_nsec = 1_000_000
    if (pselect(0, null, null, null, pause.ptr, null) != 0) return@memScoped \"pselect: $errno\"
    if (pause.tv_sec != 0L || pause.tv_nsec != 1_000_000L) return@memScoped \"pselect changed its timeout\"
    seen.toString()
}
";

const LIBC_CONSUMER: &str = "\
import lib.filesAndNames
import lib.timeAndMemory

fun box(): String {
    val files = filesAndNames()
    if (files != \"OK\") return files
    val timeAndMemory = timeAndMemory()
    return if (timeAndMemory == \"2001-9-9 1:46:40 w0 y251;1969-12-31 23:59:59 w3 y364;2000-2-29 0:0:0 w2 y59;1970-1-1 0:0:0 w4 y0;2100-1-1 0:0:0 w5 y0;\") \"OK\" else timeAndMemory
}
";

const RESOLVER_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import kotlinx.cinterop.*
import platform.posix.*

fun describe(host: String?, service: String?, flags: Int, family: Int, socktype: Int): String = memScoped {
    val hints = alloc<addrinfo>()
    hints.ai_flags = flags
    hints.ai_family = family
    hints.ai_socktype = socktype
    hints.ai_protocol = 0
    val found = alloc<CPointerVar<addrinfo>>()
    val status = getaddrinfo(host, service, hints.ptr, found.ptr)
    if (status != 0) return@memScoped \"error $status\"
    val text = StringBuilder()
    var entry = found.value
    while (entry != null) {
        val info = entry.pointed
        val address = info.ai_addr!!
        fun bytesOf(pointer: CPointer<*>, count: Int): String {
            val bytes = pointer.reinterpret<ByteVar>()
            return (0 until count).joinToString(\".\") { (bytes[it].toInt() and 0xFF).toString(16) }
        }
        var rendered = \"\"
        val port: Int
        if (info.ai_family == AF_INET) {
            val v4 = address.reinterpret<sockaddr_in>().pointed
            rendered = bytesOf(v4.sin_addr.ptr, 4)
            port = ((v4.sin_port.toInt() and 0xFF) shl 8) or ((v4.sin_port.toInt() shr 8) and 0xFF)
        } else {
            val v6 = address.reinterpret<sockaddr_in6>().pointed
            rendered = bytesOf(v6.sin6_addr.ptr, 16)
            port = ((v6.sin6_port.toInt() and 0xFF) shl 8) or ((v6.sin6_port.toInt() shr 8) and 0xFF)
        }
        text.append(\"${info.ai_family}/${info.ai_socktype}/${info.ai_protocol}/${info.ai_addrlen} $rendered:$port ${info.ai_canonname?.toKString()};\")
        entry = info.ai_next
    }
    freeaddrinfo(found.value)
    text.toString()
}

fun resolved(): String {
    val rows = ArrayList<String>()
    rows += describe(\"127.0.0.1\", \"80\", 0, 0, 0)
    rows += describe(\"::1\", \"8080\", 0, 0, SOCK_STREAM)
    rows += describe(\"localhost\", \"8080\", 0, AF_INET, SOCK_STREAM)
    rows += describe(\"localhost\", \"http\", AI_CANONNAME, AF_INET, SOCK_STREAM)
    rows += describe(null, \"9000\", AI_PASSIVE, 0, SOCK_STREAM)
    rows += describe(null, \"9000\", 0, 0, SOCK_STREAM)
    rows += describe(null, \"9000\", AI_PASSIVE, AF_INET, SOCK_DGRAM)
    rows += describe(\"192.168.1.5\", \"80\", AI_V4MAPPED, AF_INET6, SOCK_STREAM)
    rows += describe(\"192.168.1.5\", \"80\", 0, AF_INET6, SOCK_STREAM)
    rows += describe(\"192.168.1.5\", \"80\", AI_NUMERICHOST or AI_CANONNAME, 0, SOCK_STREAM)
    rows += describe(\"localhost\", \"80\", AI_NUMERICHOST, 0, 0)
    rows += describe(\"127.0.0.1\", \"no-such-service\", 0, 0, SOCK_STREAM)
    rows += describe(\"127.0.0.1\", \"80\", AI_NUMERICSERV, 0, SOCK_STREAM)
    rows += describe(\"127.0.0.1\", \"http\", AI_NUMERICSERV, 0, SOCK_STREAM)
    rows += describe(\"127.0.0.1\", null, 0, 0, SOCK_DGRAM)
    rows += describe(null, null, 0, 0, 0)
    rows += describe(\"127.0.0.1\", \"80\", 0, 99, 0)
    rows += describe(\"127.0.0.1\", \"80\", 0, 0, 77)
    rows += describe(\"127.0.0.1\", \"80\", 0x4000, 0, 0)
    rows += describe(\"a\".repeat(260) + \".invalid\", \"80\", 0, 0, SOCK_STREAM)
    return rows.joinToString(\"\\n\")
}
";

const RESOLVER_CONSUMER: &str = "\
import lib.resolved

fun box(): String = resolved().replace(\"\\n\", \"|\")
";

const C_STRING_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.O_RDONLY
import platform.posix.close
import platform.posix.open
import platform.posix.strlen

fun measured(text: String?): Int = strlen(text).toInt()

fun opened(path: String?): Boolean {
    val descriptor = open(path, O_RDONLY)
    if (descriptor >= 0) close(descriptor)
    return descriptor >= 0
}

fun failure(): Int = throw IllegalStateException(\"later argument\")

fun openedWithFailingMode(path: String?): String =
    try {
        open(path, failure())
        \"the call ran\"
    } catch (e: IllegalStateException) {
        e.message ?: \"no message\"
    }

fun openedWithFailingVariadicMode(path: String?): String =
    try {
        open(path, O_RDONLY, failure().toUInt())
        \"the call ran\"
    } catch (e: IllegalStateException) {
        e.message ?: \"no message\"
    }
";

const C_STRING_CONSUMER: &str = "\
import lib.opened
import lib.openedWithFailingMode
import lib.openedWithFailingVariadicMode
import lib.measured

fun box(): String {
    if (measured(\"4242\") != 4) return \"strlen gave ${measured(\"4242\")}\"
    if (measured(\"\") != 0) return \"strlen of the empty string\"
    if (measured(\"h\\u00e9\") != 3) return \"strlen of two-byte text gave ${measured(\"h\\u00e9\")}\"
    if (!opened(\"/dev/null\")) return \"open of /dev/null failed\"
    val thrown = openedWithFailingMode(\"/dev/null\")
    if (thrown != \"later argument\") return \"a later argument that throws gave $thrown\"
    val variadicThrown = openedWithFailingVariadicMode(\"/dev/null\")
    if (variadicThrown != \"later argument\") {
        return \"a later variadic argument that throws gave $variadicThrown\"
    }
    return if (opened(\"/nonexistent/krusty\")) \"open of a missing file succeeded\" else \"OK\"
}
";

const C_GLOBAL_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.fflush
import platform.posix.stderr
import platform.posix.stdout

fun streamsDiffer(): Boolean = stderr != null && stdout != null && stderr != stdout

fun flushed(): Int = fflush(stderr)
";

const C_GLOBAL_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import lib.flushed
import lib.streamsDiffer
import platform.posix.stderr
import platform.posix.stdout

fun box(): String {
    if (stderr == stdout) return \"source streams are one\"
    if (!streamsDiffer()) return \"library streams are one\"
    return if (flushed() == 0) \"OK\" else \"flush failed\"
}
";

const C_ADDRESS_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.SIGPIPE
import platform.posix.SIG_DFL
import platform.posix.SIG_ERR
import platform.posix.SIG_IGN
import platform.posix.signal

fun handlersDiffer(): Boolean = SIG_IGN != SIG_DFL && SIG_IGN != SIG_ERR && SIG_DFL != SIG_ERR

fun ignoreBrokenPipes(): Boolean {
    signal(SIGPIPE, SIG_IGN)
    return signal(SIGPIPE, SIG_IGN) == SIG_IGN
}
";

const C_ADDRESS_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlinx.cinterop.toLong
import lib.handlersDiffer
import lib.ignoreBrokenPipes
import platform.posix.SIG_DFL
import platform.posix.SIG_ERR
import platform.posix.SIG_IGN

fun box(): String {
    if (SIG_DFL.toLong() != 0L || SIG_IGN.toLong() != 1L || SIG_ERR.toLong() != -1L) {
        return \"the handler constants are ${SIG_DFL.toLong()}, ${SIG_IGN.toLong()}, ${SIG_ERR.toLong()}\"
    }
    if (!handlersDiffer()) return \"library handler constants are equal\"
    return if (ignoreBrokenPipes()) \"OK\" else \"the previous handler is not SIG_IGN\"
}
";

const VARIADIC_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import platform.posix.F_GETFD
import platform.posix.fcntl

fun descriptorFlags(): Int = fcntl(1, F_GETFD)
";

const VARIADIC_CONSUMER: &str = "\
import lib.descriptorFlags

fun box(): String = if (descriptorFlags() >= 0) \"OK\" else \"fcntl failed\"
";

const PROCESS_CONSUMER: &str = "\
import lib.process

fun box(): String = if (process() > 0) \"OK\" else \"fail\"
";

/// The host target the regressions link and run on, when this machine can.
pub(super) fn host() -> Option<NativeTarget> {
    NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))
}

pub(super) fn require(what: &str) {
    assert!(
        std::env::var_os("KRUSTY_REQUIRE_KOTLIN_NATIVE").is_none(),
        "{what} is required"
    );
}

/// The library kotlinc-native compiles from `source` with `arguments`, or `None` without a
/// Kotlin/Native distribution.
fn official_library(work: &Path, source: &str, arguments: &[String]) -> Option<PathBuf> {
    let file = work.join("lib.kt");
    std::fs::write(&file, source).expect("write the producer source");
    let mut arguments = arguments.to_vec();
    arguments.push("-nopack".to_owned());
    let (produced, library) = crate::reference_invocation_support::run_reference(
        krusty::compilation_target::CompilationTarget::Native,
        work,
        &[file],
        &arguments,
        false,
    )?;
    assert_eq!(produced.status, 0, "official producer: {}", produced.stderr);
    Some(library)
}

const STATIC_C_FUNCTION_HEADER: &str =
    "@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\nimport kotlinx.cinterop.*\n\n";

/// Each program hands `staticCFunction` something kotlinc rejects, with the diagnostic kotlinc's
/// frontend reports: its first sentence, then every use of a captured value, with no excerpt.
const STATIC_C_FUNCTION_REJECTED: [(&str, &str, &str); 5] = [
    (
        "a captured local",
        "fun f(): CPointer<CFunction<(Int) -> Int>> {\n    var x = 1\n    return staticCFunction<Int, Int> { it + x }\n}\n",
        "main.kt:7:12: error: kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda, but captures at:\n    main.kt:7:45: x\n",
    ),
    (
        "a captured this",
        "class A {\n    val v = 2\n    fun f(): CPointer<CFunction<(Int) -> Int>> = staticCFunction<Int, Int> { it + v }\n}\n",
        "main.kt:7:50: error: kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda, but captures at:\n    main.kt:7:83: <this>\n",
    ),
    (
        "several uses of captured locals",
        "fun f(x: Int, y: Int): CPointer<CFunction<(Int) -> Int>> =\n    staticCFunction<Int, Int> { x + x + y }\n",
        "main.kt:6:5: error: kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda, but captures at:\n    main.kt:6:33: x\n    main.kt:6:37: x\n    main.kt:6:41: y\n",
    ),
    (
        "a bound reference",
        "class A { fun g(i: Int): Int = i }\n\nfun f(a: A): CPointer<CFunction<(Int) -> Int>> = staticCFunction(a::g)\n",
        "main.kt:7:50: error: kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda, but captures at:\n    main.kt:7:66: a\n",
    ),
    (
        "a function value that is not written as a literal",
        "fun f(): CPointer<CFunction<(Int) -> Int>> {\n    val h = { i: Int -> i }\n    return staticCFunction(h)\n}\n",
        "main.kt:7:12: error: kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda\n",
    ),
];

#[test]
fn static_c_function_rejects_what_captures_with_kotlincs_diagnostic() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    for (index, (what, body, expected)) in STATIC_C_FUNCTION_REJECTED.iter().enumerate() {
        let source = format!("{STATIC_C_FUNCTION_HEADER}{body}");
        let oracle = scratch.0.join(format!("oracle{index}"));
        std::fs::create_dir_all(&oracle).expect("create the oracle directory");
        let main = oracle.join("main.kt");
        std::fs::write(&main, &source).expect("write the rejected program");
        let (official, _) = crate::reference_invocation_support::run_reference(
            krusty::compilation_target::CompilationTarget::Native,
            &oracle,
            &[main],
            &[],
            true,
        )
        .expect("the Kotlin/Native distribution compiled the program");
        let official_diagnostics = official
            .stderr
            .replace(&format!("{}/", oracle.display()), "")
            .lines()
            .filter(|line| !line.starts_with("Picked up") && !line.starts_with("warning:"))
            .map(|line| format!("{line}\n"))
            .collect::<String>();
        assert_eq!(
            official_diagnostics, *expected,
            "kotlinc-native reports {what} this way"
        );
        let Err(diagnostics) = compile_consumer(target, std::slice::from_ref(&stdlib), &source)
        else {
            panic!("krusty accepted {what}");
        };
        assert_eq!(diagnostics, *expected, "krusty reports {what} like kotlinc");
    }
}

/// What kotlinc-native's own program over the producer and consumer prints.
pub(super) fn official_program_output(work: &Path, producer: &str, consumer: &str) -> String {
    let library = work.join("lib.kt");
    let main = work.join("main.kt");
    std::fs::write(&library, producer).expect("write the producer source");
    std::fs::write(
        &main,
        format!("{consumer}\nfun main() {{ println(box()) }}\n"),
    )
    .expect("write the consumer source");
    let (built, _) = crate::reference_invocation_support::run_reference(
        krusty::compilation_target::CompilationTarget::Native,
        work,
        &[library, main],
        &[],
        true,
    )
    .expect("the Kotlin/Native distribution built the producer");
    assert_eq!(built.status, 0, "official program: {}", built.stderr);
    let output = common::run_freshly_written(&mut Command::new(work.join("program.kexe")))
        .expect("run the official program");
    assert!(
        output.status.success(),
        "official program exit {:?}",
        output.status
    );
    String::from_utf8(output.stdout).expect("the official output is UTF-8")
}

/// The consumer's objects compiled by krusty against `libraries`, or its rendered diagnostics.
fn compile_consumer(
    target: NativeTarget,
    libraries: &[KlibLibraryInput],
    consumer: &str,
) -> Result<Vec<Vec<u8>>, String> {
    compile_consumer_with_platform(
        target,
        libraries,
        consumer,
        &krusty_native::PlatformLibraries::none(),
    )
}

/// As [`compile_consumer`], with krusty's own `platform` libraries standing in for the stock
/// ones among `libraries`.
fn compile_consumer_with_platform(
    target: NativeTarget,
    libraries: &[KlibLibraryInput],
    consumer: &str,
    platform: &krusty_native::PlatformLibraries,
) -> Result<Vec<Vec<u8>>, String> {
    let (objects, imports) = compile_consumer_with_imports(target, libraries, consumer, platform)?;
    // `krusty cinterop` carries the target C library's exports in every library it makes: it is
    // offered to the link, and imported only for a name nothing else defines.
    assert!(
        imports.iter().all(|library| matches!(
            library.soname(),
            "libc.so.6" | "libpthread.so.0" | "libdl.so.2"
        )),
        "the consumer is offered no library but the target C library"
    );
    Ok(objects)
}

pub(super) fn compile_consumer_with_imports(
    target: NativeTarget,
    libraries: &[KlibLibraryInput],
    consumer: &str,
    platform: &krusty_native::PlatformLibraries,
) -> Result<(Vec<Vec<u8>>, Vec<krusty_native::ImportLibrary>), String> {
    let (libraries, imports) = krusty_native::NativeKlibInputs::open_with_platform(
        libraries,
        target,
        KlibSignatureLink::default(),
        platform,
    )
    .map(krusty_native::NativeKlibInputs::into_parts)
    .expect("open the consumer's KLIBs");
    let inputs = [SourceInput::kotlin(consumer).with_file_stem("main")];
    let stems = ["main".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .with_entry_module("main".to_owned())
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            backend.compilation_target(),
            Box::new(libraries.for_compilation()),
        ),
        &Session::new(krusty::features::LangFeatures::from_environment(), "main"),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    if !diags.diags.is_empty() {
        return Err(diags.render_all(&[("main.kt", consumer)], DiagnosticNames::Hidden));
    }
    Ok((
        artifacts
            .into_iter()
            .filter(|(name, _)| name.ends_with(".o"))
            .map(|(_, bytes)| bytes)
            .collect(),
        imports,
    ))
}

/// Link `objects` as a static program and return what it prints.
fn run_static(target: NativeTarget, scratch: &Path, objects: &[Vec<u8>]) -> String {
    let objects = objects.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let image = krusty_native::link_program(&objects, target).expect("link the Native program");
    let executable = scratch.join("program");
    std::fs::write(&executable, image).expect("write the Native program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("make the Native program executable");
    }
    let output = common::run_freshly_written(Command::new(&executable).env_clear())
        .expect("run the Native program");
    assert!(output.status.success(), "exit {:?}", output.status.code());
    String::from_utf8(output.stdout).expect("the Native output is UTF-8")
}

/// `krusty cinterop` over the `pthread.h` part of Kotlin/Native's posix.def, under the platform
/// library's own unique name.
fn krusty_posix(scratch: &Path) -> PathBuf {
    let klib = scratch.join("posix.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(
            Path::new(krusty::toolchain::checkout_root())
                .join("tests/fixtures/native_cinterop/posix_pthread.def"),
        )
        .args(["-Xccall-mode", "direct"])
        .args([
            "-Xmodule-name",
            "org.jetbrains.kotlin.native.platform.posix",
        ])
        .arg("-o")
        .arg(&klib)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stdout).into_owned(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty cinterop builds the posix KLIB silently"
    );
    klib
}

pub(super) fn stdlib() -> Option<KlibLibraryInput> {
    krusty::toolchain::kotlin_stdlib_klib(krusty::compilation_target::CompilationTarget::Native)
        .map(|stdlib| KlibLibraryInput::platform_stdlib(stdlib, KlibStdlibSemantics::Native))
}

#[test]
fn an_official_library_body_calls_its_interop_klib_c_function_directly() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let Some(library) = official_library(
        &scratch.0,
        SUM_PRODUCER,
        &["-l".to_owned(), fixture().display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(fixture()),
            KlibLibraryInput::dependency(library),
        ],
        SUM_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        SUM_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the library body's C call answers through the real fixture"
    );
}

#[test]
fn an_official_library_body_calls_platform_posix_served_by_the_runtime() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    assert_eq!(
        official_program_output(&oracle, THREAD_PRODUCER, THREAD_CONSUMER),
        "OK\n"
    );
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, THREAD_PRODUCER, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let posix = krusty_posix(&scratch.0);
    let objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(posix),
            KlibLibraryInput::dependency(library),
        ],
        THREAD_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the runtime's own POSIX layer serves the library body's pthread_self"
    );
}

// PLATFORM-SPECIFIC: glibc declares `stat` `extern inline` in its header, a body whose out-of-line
// definition is the symbol a call names; only a library whose cinterop reads that header sees it.
const STAT_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.statcall.stat
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr

fun box(): String = memScoped {
    val status = alloc<fixture.statcall.stat>()
    if (stat(\"/\", status.ptr) != 0) return@memScoped \"stat failed\"
    if ((status.st_mode.toInt() and 0xF000) != 0x4000) return@memScoped \"not a directory: ${status.st_mode}\"
    if (stat(\"/krusty-no-such-path\", status.ptr) == 0) return@memScoped \"a missing path was found\"
    \"OK\"
}
";

#[test]
fn a_source_calls_stat_which_the_header_defines_extern_inline() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let klib = scratch.0.join("statcall.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(
            Path::new(krusty::toolchain::checkout_root())
                .join("tests/fixtures/native_cinterop/stat_call.def"),
        )
        .args(["-Xccall-mode", "direct"])
        .arg("-o")
        .arg(&klib)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stdout).into_owned(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty cinterop builds the stat KLIB silently"
    );
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(klib)],
        STAT_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`stat` reaches the runtime's own definition"
    );
}

// PLATFORM-SPECIFIC: `platform.posix` is the Kotlin/Native platform library.
const STRUCT_SIZE_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
@file:Suppress(\"DEPRECATION_ERROR\")
package lib

import kotlinx.cinterop.alignOf
import kotlinx.cinterop.sizeOf
import kotlinx.cinterop.typeOf
import platform.posix.pthread_mutex_t

fun mutexSize(): Long = sizeOf<pthread_mutex_t>()

fun mutexType(): Any = typeOf<pthread_mutex_t>()

fun mutexAlign(): Int = alignOf<pthread_mutex_t>()
";

const STRUCT_SIZE_CONSUMER: &str = "\
@file:Suppress(\"DEPRECATION_ERROR\")
import kotlinx.cinterop.typeOf
import lib.mutexAlign
import lib.mutexSize
import lib.mutexType
import platform.posix.pthread_mutex_t

@OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
fun box(): String {
    if (mutexType() !== mutexType()) return \"typeOf is not one object per struct\"
    if (mutexType() !== typeOf<pthread_mutex_t>()) return \"typeOf differs between modules\"
    if (mutexType() !== pthread_mutex_t.Companion) return \"typeOf is not the companion\"

    if (mutexSize() != 40L) return \"mutexSize is ${mutexSize()}\"
    if (mutexAlign() != 8) return \"mutexAlign is ${mutexAlign()}\"
    return \"OK\"
}
";

#[test]
fn an_official_library_body_reads_the_size_of_an_interop_struct_from_its_generated_companion() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    assert_eq!(
        official_program_output(&oracle, STRUCT_SIZE_PRODUCER, STRUCT_SIZE_CONSUMER),
        "OK\n",
        "kotlinc-native answers the size and alignment this regression expects"
    );
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, STRUCT_SIZE_PRODUCER, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let posix = krusty_posix(&scratch.0);
    let objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(posix),
            KlibLibraryInput::dependency(library),
        ],
        STRUCT_SIZE_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "an interop struct's generated companion has no body: its `typeOf` is the \
         `CStructVar.Type(size, align)` its `@CStruct.VarType` describes"
    );
}

// PLATFORM-SPECIFIC: `platform.posix` is the Kotlin/Native platform library.
const MUTEX_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import kotlinx.cinterop.Arena
import kotlinx.cinterop.alloc
import kotlinx.cinterop.ptr
import platform.posix.*

class Mutex {
    private val arena = Arena()
    private val mutex: pthread_mutex_t = arena.alloc()

    init {
        require(pthread_mutex_init(mutex.ptr, null) == 0)
    }

    fun <T> locked(block: () -> T): T {
        pthread_mutex_lock(mutex.ptr)
        try {
            return block()
        } finally {
            pthread_mutex_unlock(mutex.ptr)
        }
    }

    fun dispose() {
        pthread_mutex_destroy(mutex.ptr)
        arena.clear()
    }
}
";

const MUTEX_CONSUMER: &str = "\
import lib.Mutex

fun box(): String {
    val mutex = Mutex()
    val result = mutex.locked { \"OK\" }
    mutex.dispose()
    return result
}
";

#[test]
fn an_official_library_class_owns_a_posix_mutex_through_the_platform_library() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    assert_eq!(
        official_program_output(&oracle, MUTEX_PRODUCER, MUTEX_CONSUMER),
        "OK\n"
    );
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, MUTEX_PRODUCER, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let posix = krusty_posix(&scratch.0);
    let objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(posix),
            KlibLibraryInput::dependency(library),
        ],
        MUTEX_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a library class allocates a `pthread_mutex_t` in an arena and locks through it"
    );
}

#[test]
fn an_official_library_body_calling_an_undeclared_interop_function_declines_exactly() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let Some(library) = official_library(&scratch.0, PROCESS_PRODUCER, &[]) else {
        return require("the Kotlin/Native distribution");
    };
    // The `pthread.h` KLIB declares no `getpid`: the body's call names a declaration no reachable
    // library has, whatever the stock platform library declared.
    let posix = krusty_posix(&scratch.0);
    let diagnostics = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(posix),
            KlibLibraryInput::dependency(library),
        ],
        PROCESS_CONSUMER,
    )
    .expect_err("the consumer declines the library body");
    assert_eq!(
        diagnostics,
        "main.kt:1:1: error: cannot lower a selected KLIB dependency body: the KLIB body of \
         `lib.process` (it calls `platform.posix.getpid`, which no reachable library serializes \
         its declaration)\nimport lib.process\n^\n"
    );
}

const RECORD_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.structs.krusty_fixture_record
import fixture.structs.krusty_record
import kotlinx.cinterop.pointed

fun describe(): String {
    val record = krusty_fixture_record()!!.pointed
    val before = \"${record.tag},${record.small},${record.count},${record.wide},${record.ratio}\"
    record.count = 77
    record.wide = 5000000000L
    record.ratio = 0.5
    return \"$before;${record.count},${record.wide},${record.ratio}\"
}

fun chained(): Int = krusty_fixture_record()!!.pointed.next!!.pointed.count

fun cleared(): String {
    val record = krusty_fixture_record()!!.pointed
    val saved = record.next
    record.next = null
    val whileNull = record.next == null
    record.next = saved
    return \"$whileNull,${record.next == saved}\"
}
";

const RECORD_CONSUMER: &str = "\
import lib.chained
import lib.cleared
import lib.describe

fun box(): String {
    val text = describe()
    if (text != \"-3,12,40,9000000000,2.5;77,5000000000,0.5\") return \"wrong: $text\"
    if (cleared() != \"true,true\") return \"wrong cleared: ${cleared()}\"
    return if (chained() == 77) \"OK\" else \"wrong chained: ${chained()}\"
}
";

/// The C records `krusty_fixture_record` answers: one whose `next` is itself.
const RECORD_IMPLEMENTATION: &str = "\
struct krusty_record {
    signed char tag;
    short small;
    int count;
    long long wide;
    double ratio;
    struct krusty_record *next;
};
static struct krusty_record record = {-3, 12, 40, 9000000000LL, 2.5, 0};
struct krusty_record *krusty_fixture_record(void) {
    record.next = &record;
    return &record;
}
";

const POINTED_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.structs.krusty_fixture_record
import fixture.structs.krusty_record
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toLong

fun addressRoundTrips(): Boolean {
    val record: CPointer<krusty_record> = krusty_fixture_record()!!
    return record.pointed.ptr.toLong() == record.toLong()
}
";

const POINTED_CONSUMER: &str = "\
import lib.addressRoundTrips

fun box(): String = if (addressRoundTrips()) \"OK\" else \"fail\"
";

#[test]
fn an_official_library_body_takes_the_address_of_an_interop_struct() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let structs = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/native_cinterop/struct_fields.klib");
    let Some(library) = official_library(
        &scratch.0,
        POINTED_PRODUCER,
        &["-l".to_owned(), structs.display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(structs),
            KlibLibraryInput::dependency(library),
        ],
        POINTED_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        RECORD_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the struct's address is the pointer it was read through"
    );
}

const POINTED_SOURCE_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.LongVar
import kotlinx.cinterop.interpretPointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toCPointer
import kotlinx.cinterop.toLong

fun box(): String {
    val raw = 4096L.toCPointer<LongVar>()!!
    val pointed = interpretPointed<LongVar>(raw.rawValue)
    val address = pointed.ptr.toLong()
    return if (address == 4096L) \"OK\" else \"wrong address: $address\"
}
";

#[test]
fn a_source_call_passes_a_carried_class_to_a_type_parameter_bounded_by_its_ancestor_as_its_address()
{
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let objects = compile_consumer(target, &[stdlib], POINTED_SOURCE_CONSUMER)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`T.ptr` receives the address of the struct it was called on"
    );
}

const POINTED_PROPERTY_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.LongVar
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toCPointer
import kotlinx.cinterop.toLong

fun box(): String {
    val raw = 4096L.toCPointer<LongVar>()!!
    val pointed = raw.pointed
    val address = pointed.ptr.toLong()
    return if (address == 4096L) \"OK\" else \"wrong address: $address\"
}
";

#[test]
fn a_source_read_of_an_inline_library_property_expands_its_getter() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let objects = compile_consumer(target, &[stdlib], POINTED_PROPERTY_CONSUMER)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`CPointer<T>.pointed` reads the pointee at the pointer's address"
    );
}

const ADDRESS_EQUALITY_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.LongVar
import kotlinx.cinterop.interpretPointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toCPointer

fun box(): String {
    val first = 4096L.toCPointer<LongVar>()!!
    val same = 4096L.toCPointer<LongVar>()!!
    val other = 8192L.toCPointer<LongVar>()!!
    if (first != same) return \"equal pointers differ\"
    if (first == other) return \"different pointers are equal\"
    if (interpretPointed<LongVar>(first.rawValue).ptr != same) return \"the address of a pointee differs\"
    return \"OK\"
}
";

#[test]
fn a_source_comparison_of_pointers_compares_their_addresses() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let objects = compile_consumer(target, &[stdlib], ADDRESS_EQUALITY_CONSUMER)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`==` of two pointers is the comparison of the addresses they carry"
    );
}

#[test]
fn an_official_library_body_reads_and_writes_the_fields_of_an_interop_struct() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let structs = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/native_cinterop/struct_fields.klib");
    let Some(library) = official_library(
        &scratch.0,
        RECORD_PRODUCER,
        &["-l".to_owned(), structs.display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(structs),
            KlibLibraryInput::dependency(library),
        ],
        RECORD_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        RECORD_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the library body reads and writes the C record in place"
    );
}

const GENERIC_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.structs.krusty_fixture_record
import fixture.structs.krusty_record
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toLong
import kotlinx.cinterop.reinterpret

fun <T> identity(value: T): T = value

fun viaList(): Int {
    val record = krusty_fixture_record()!!.pointed
    val held: List<krusty_record> = listOf(record)
    val same = held[0].ptr.toLong() == record.ptr.toLong()
    return held[0].count + if (same) 1000 else 0
}

fun viaIdentity(): Int {
    val record = krusty_fixture_record()!!.pointed
    val back = identity(record)
    back.count = 91
    return record.count + if (back.ptr.toLong() == record.ptr.toLong()) 1000 else 0
}

fun viaReinterpret(): Int = krusty_fixture_record()!!.pointed.reinterpret<krusty_record>().count

fun boxedIsAnObject(): Boolean {
    val record = krusty_fixture_record()!!.pointed
    val any: Any = record
    return any is krusty_record && any !is String
}
";

const GENERIC_CONSUMER: &str = "\
import lib.boxedIsAnObject
import lib.viaIdentity
import lib.viaList
import lib.viaReinterpret

fun box(): String {
    if (viaList() != 1040) return \"wrong list: ${viaList()}\"
    if (viaIdentity() != 1091) return \"wrong identity: ${viaIdentity()}\"
    if (viaReinterpret() != 91) return \"wrong reinterpret: ${viaReinterpret()}\"
    return if (boxedIsAnObject()) \"OK\" else \"wrong is-check\"
}
";

#[test]
fn an_official_library_body_carries_an_interop_struct_through_a_type_parameter() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let structs = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/native_cinterop/struct_fields.klib");
    let Some(library) = official_library(
        &scratch.0,
        GENERIC_PRODUCER,
        &["-l".to_owned(), structs.display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(structs),
            KlibLibraryInput::dependency(library),
        ],
        GENERIC_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        RECORD_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a struct held at a type parameter keeps its address and its class"
    );
}

const POINTER_EQUALITY_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.structs.krusty_fixture_record
import fixture.structs.krusty_record
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr

fun samePointer(): Boolean {
    val held: List<krusty_record> = listOf(krusty_fixture_record()!!.pointed)
    val first = held[0].ptr
    val second = krusty_fixture_record()!!.pointed.ptr
    return first == second
}
";

const POINTER_EQUALITY_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import fixture.structs.krusty_fixture_record
import fixture.structs.krusty_record
import kotlinx.cinterop.CPointer
import lib.samePointer

data class Holder(val pointer: CPointer<krusty_record>)

fun box(): String {
    if (!samePointer()) return \"different pointers\"
    val first = Holder(krusty_fixture_record()!!)
    val second = Holder(krusty_fixture_record()!!)
    if (first != second) return \"data class compares pointer fields by box\"
    return if (first.hashCode() == second.hashCode()) \"OK\" else \"different hashes\"
}
";

#[test]
fn an_official_library_body_compares_two_pointers_to_one_interop_struct() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let structs = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/native_cinterop/struct_fields.klib");
    let Some(library) = official_library(
        &scratch.0,
        POINTER_EQUALITY_PRODUCER,
        &["-l".to_owned(), structs.display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(structs),
            KlibLibraryInput::dependency(library),
        ],
        POINTER_EQUALITY_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        RECORD_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "two pointers to one struct compare equal by address"
    );
}

const ADDRESS_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.structs.krusty_fixture_record
import kotlinx.cinterop.NativePtr
import kotlinx.cinterop.pointed
import kotlinx.cinterop.rawPtr

fun sameAddress(): Boolean =
    krusty_fixture_record()!!.pointed.rawPtr == krusty_fixture_record()!!.pointed.rawPtr

fun addressIsSet(): Boolean = krusty_fixture_record()!!.pointed.rawPtr != NativePtr.NULL
";

const ADDRESS_CONSUMER: &str = "\
import lib.addressIsSet
import lib.sameAddress

fun box(): String {
    if (!addressIsSet()) return \"null address\"
    return if (sameAddress()) \"OK\" else \"different addresses\"
}
";

#[test]
fn an_official_library_body_reads_the_address_of_an_interop_struct() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let structs = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/native_cinterop/struct_fields.klib");
    let Some(library) = official_library(
        &scratch.0,
        ADDRESS_PRODUCER,
        &["-l".to_owned(), structs.display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(structs),
            KlibLibraryInput::dependency(library),
        ],
        ADDRESS_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        RECORD_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a library body reads the address of a C record through the inherited rawPtr accessor"
    );
}

const POINTER_ARGUMENT_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import fixture.directc.krusty_fixture_pointer
import kotlinx.cinterop.CPointed
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.rawValue

@Suppress(\"UNCHECKED_CAST\")
fun viaPointed(): Long {
    val base = krusty_fixture_pointer(null)!! as CPointer<CPointed>
    return krusty_fixture_pointer(base.pointed.ptr)!!.rawValue.toLong()
}
";

const POINTER_ARGUMENT_CONSUMER: &str = "\
import lib.viaPointed

fun box(): String = if (viaPointed() == 4097L) \"OK\" else \"wrong: ${viaPointed()}\"
";

#[test]
fn an_official_library_body_passes_the_ptr_of_a_pointed_to_a_values_ref_parameter() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let Some(library) = official_library(
        &scratch.0,
        POINTER_ARGUMENT_PRODUCER,
        &["-l".to_owned(), fixture().display().to_string()],
    ) else {
        return require("the Kotlin/Native distribution");
    };
    let mut objects = compile_consumer(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(fixture()),
            KlibLibraryInput::dependency(library),
        ],
        POINTER_ARGUMENT_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        POINTER_IMPLEMENTATION,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the generic `ptr` getter's CPointer crosses the CValuesRef parameter as its address"
    );
}

/// Compile `consumer_source` against a library built from `producer_source` by the official
/// compiler, with the posix library krusty carries; the official program must answer `OK` first.
fn run_against_official_library_with_carried_posix(
    producer_source: &str,
    consumer_source: &str,
    message: &str,
) {
    run_against_official_output(producer_source, consumer_source, Some("OK"), message);
}

/// As [`run_against_official_library_with_carried_posix`], but the consumer's `box()` result is
/// whatever the Kotlin/Native distribution's own run of the same program prints: the oracle, not a
/// literal. `expected` pins that result too when the program has one known answer.
fn run_against_official_output(
    producer_source: &str,
    consumer_source: &str,
    expected: Option<&str>,
    message: &str,
) {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return require("the Kotlin/Native distribution");
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    let official = official_program_output(&oracle, producer_source, consumer_source);
    let official = official.strip_suffix('\n').unwrap_or(&official).to_string();
    if let Some(expected) = expected {
        assert_eq!(official, expected, "the official program's own answer");
    }
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, producer_source, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let stock_posix = root
        .join("klib/platform")
        .join("linux_x64")
        .join("org.jetbrains.kotlin.native.platform.posix");
    let platform = krusty_native::PlatformLibraries::prebuilt(
        krusty::kotlin_version::environment_release(),
        target,
    )
    .expect("the carried platform libraries");
    let objects = compile_consumer_with_platform(
        target,
        &[
            stdlib,
            KlibLibraryInput::dependency(stock_posix),
            KlibLibraryInput::dependency(library),
        ],
        consumer_source,
        &platform,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}{official}", krusty_native::BOX_RESULT_FRAME),
        "{}",
        message
    );
}

#[test]
fn a_library_body_calls_the_c_librarys_files_time_and_memory_functions_served_by_the_runtime() {
    run_against_official_library_with_carried_posix(
        LIBC_PRODUCER,
        LIBC_CONSUMER,
        "access, rename, remove, realpath, gmtime_r, the malloc family and pselect match glibc",
    );
}

#[test]
fn a_library_body_resolves_addresses_and_services_as_the_c_library_does() {
    run_against_official_output(
        RESOLVER_PRODUCER,
        RESOLVER_CONSUMER,
        None,
        "getaddrinfo answers numeric hosts, /etc/hosts, services and every error as glibc does",
    );
}

#[test]
fn an_official_library_body_reads_errno_through_the_carried_posix_library() {
    run_against_official_library_with_carried_posix(
        ERRNO_PRODUCER,
        ERRNO_CONSUMER,
        "the library body reads errno through krusty's own posix library",
    );
}

const DIRECTORY_ENTRY_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import kotlinx.cinterop.pointed
import kotlinx.cinterop.toKString
import platform.posix.closedir
import platform.posix.opendir
import platform.posix.readdir

fun firstEntryNameLength(): Int {
    val directory = opendir(\".\") ?: return -1
    val entry = readdir(directory) ?: return -2
    val length = entry.pointed.d_name.toKString().length
    closedir(directory)
    return length
}
";

const DIRECTORY_ENTRY_CONSUMER: &str = "\
import lib.firstEntryNameLength

fun box(): String {
    val length = firstEntryNameLength()
    return if (length > 0) \"OK\" else \"no entry name: $length\"
}
";

#[test]
fn an_official_library_body_reads_an_array_member_of_a_c_struct() {
    run_against_official_library_with_carried_posix(
        DIRECTORY_ENTRY_PRODUCER,
        DIRECTORY_ENTRY_CONSUMER,
        "the library body reads the array member d_name of a directory entry",
    );
}

#[test]
fn an_official_library_body_passes_strings_to_c_functions() {
    run_against_official_library_with_carried_posix(
        C_STRING_PRODUCER,
        C_STRING_CONSUMER,
        "the library body passes a String to a fixed and to a variadic C function",
    );
}

#[test]
fn an_official_library_body_reads_a_c_global_through_the_carried_posix_library() {
    run_against_official_library_with_carried_posix(
        C_GLOBAL_PRODUCER,
        C_GLOBAL_CONSUMER,
        "the library body reads the C global stderr through krusty's own posix library",
    );
}

#[test]
fn an_official_library_body_reads_a_pointer_constant_macro_through_the_carried_posix_library() {
    run_against_official_library_with_carried_posix(
        C_ADDRESS_PRODUCER,
        C_ADDRESS_CONSUMER,
        "the library body reads SIG_IGN and installs it with signal",
    );
}

#[test]
fn an_official_library_body_calls_a_variadic_c_function_with_an_empty_pack() {
    run_against_official_library_with_carried_posix(
        VARIADIC_PRODUCER,
        VARIADIC_CONSUMER,
        "the library body passes an empty vararg pack to a variadic C function",
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop` exists only in the Kotlin/Native stdlib.
const SIZE_OF_PRODUCER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package lib

import kotlinx.cinterop.LongVar
import kotlinx.cinterop.alignOf
import kotlinx.cinterop.sizeOf

fun longSize(): Long = sizeOf<LongVar>()

fun longAlign(): Int = alignOf<LongVar>()
";

const SIZE_OF_LIBRARY_CONSUMER: &str = "\
import lib.longAlign
import lib.longSize

fun box(): String {
    if (longSize() != 8L) return \"longSize is ${longSize()}\"
    if (longAlign() != 8) return \"longAlign is ${longAlign()}\"
    return \"OK\"
}
";

#[test]
fn an_official_library_body_reads_the_companion_of_its_c_variable_type_argument() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, SIZE_OF_PRODUCER, SIZE_OF_LIBRARY_CONSUMER),
        "OK\n",
        "kotlinc-native answers the sizes this regression expects"
    );
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, SIZE_OF_PRODUCER, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(library)],
        SIZE_OF_LIBRARY_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a library body's `typeOf<T>()` is the companion of `T`, laid out with its superclasses \
         in the one unit that reads it"
    );
}

const KTYPE_ARGUMENTS_PRODUCER: &str = "\
package lib

import kotlin.reflect.KType

fun argumentCount(type: KType): Int = type.arguments.size
";

const KTYPE_ARGUMENTS_LIBRARY_CONSUMER: &str = "\
import kotlin.reflect.typeOf
import lib.argumentCount

fun box(): String {
    if (argumentCount(typeOf<String>()) != 0) return \"String has arguments\"
    if (argumentCount(typeOf<Map<String, List<Int>>>()) != 2) return \"Map has no two arguments\"
    return \"OK\"
}
";

#[test]
fn a_library_body_reading_ktype_arguments_is_laid_out_with_the_projection_list() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(
            &oracle,
            KTYPE_ARGUMENTS_PRODUCER,
            KTYPE_ARGUMENTS_LIBRARY_CONSUMER
        ),
        "OK\n",
        "kotlinc-native answers the counts this regression expects"
    );
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, KTYPE_ARGUMENTS_PRODUCER, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(library)],
        KTYPE_ARGUMENTS_LIBRARY_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a library body's `KType.arguments` builds the stdlib's `KTypeProjectionList`, which the \
         unit lays out with its superclasses"
    );
}

const KTYPE_ARGUMENTS_MEMBER_PRODUCER: &str = "\
package lib

import kotlin.reflect.KType

class Walker(private val type: KType) : Iterator<Int> {
    private var done = false
    override fun hasNext(): Boolean = !done
    override fun next(): Int {
        done = true
        return type.arguments.size
    }
}

fun total(type: KType): Int {
    var sum = 0
    for (count in Walker(type)) sum += count
    return sum
}
";

const KTYPE_ARGUMENTS_MEMBER_CONSUMER: &str = "\
import kotlin.reflect.typeOf
import lib.total

fun box(): String {
    if (total(typeOf<String>()) != 0) return \"String has arguments\"
    if (total(typeOf<Map<String, List<Int>>>()) != 2) return \"Map has no two arguments\"
    return \"OK\"
}
";

#[test]
fn a_library_member_only_dispatch_reaches_reads_ktype_arguments_in_one_unit() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(
            &oracle,
            KTYPE_ARGUMENTS_MEMBER_PRODUCER,
            KTYPE_ARGUMENTS_MEMBER_CONSUMER
        ),
        "OK\n",
        "kotlinc-native answers the counts this regression expects"
    );
    let producer = scratch.0.join("producer");
    std::fs::create_dir_all(&producer).expect("create the producer directory");
    let library = official_library(&producer, KTYPE_ARGUMENTS_MEMBER_PRODUCER, &[])
        .expect("the Kotlin/Native distribution built the oracle");
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(library)],
        KTYPE_ARGUMENTS_MEMBER_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "an iterator's `next` reads `KType.arguments`; the member is reached only by dispatch, so \
         the unit roots the projection list's constructor with its superclasses once the closure \
         reaches it"
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop` exists only in the Kotlin/Native stdlib.
const SIZE_OF_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.IntVar
import kotlinx.cinterop.LongVar
import kotlinx.cinterop.alignOf
import kotlinx.cinterop.sizeOf

fun box(): String {
    if (sizeOf<IntVar>() != 4L) return \"sizeOf<IntVar> is ${sizeOf<IntVar>()}\"
    if (sizeOf<LongVar>() != 8L) return \"sizeOf<LongVar> is ${sizeOf<LongVar>()}\"
    if (alignOf<LongVar>() != 8) return \"alignOf<LongVar> is ${alignOf<LongVar>()}\"
    return \"OK\"
}
";

#[test]
fn a_source_call_of_size_of_reads_the_companion_of_its_type_argument() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, "", SIZE_OF_CONSUMER),
        "OK\n",
        "kotlinc-native answers the sizes this regression expects"
    );
    let objects = compile_consumer(target, &[stdlib], SIZE_OF_CONSUMER)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`sizeOf<T>()` and `alignOf<T>()` read `T`'s companion `CVariable.Type`, as kotlinc's \
         interop lowering resolves `typeOf<T>()`"
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop` exists only in the Kotlin/Native stdlib.
const PINNED_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.get
import kotlinx.cinterop.set
import kotlinx.cinterop.usePinned

fun box(): String {
    val numbers = intArrayOf(5, 3, 9, 1)
    var sum = 0
    numbers.usePinned { pinned ->
        val address = pinned.addressOf(0)
        for (index in 0 until numbers.size) sum += address[index]
        address[1] = 40
    }
    if (sum != 18) return \"sum: $sum\"
    if (numbers[1] != 40) return \"write: ${numbers[1]}\"
    val bytes = ByteArray(3)
    bytes.usePinned { it.addressOf(2)[0] = 7 }
    return if (bytes[2] == 7.toByte()) \"OK\" else \"bytes: ${bytes.toList()}\"
}
";

#[test]
fn a_source_pins_an_array_and_reads_and_writes_through_its_element_address() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, "", PINNED_CONSUMER),
        "OK\n"
    );
    let objects = compile_consumer(target, &[stdlib], PINNED_CONSUMER)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`usePinned` addresses the array's elements in place"
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop` exists only in the Kotlin/Native stdlib.
const MEM_SCOPED_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.IntVar
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.value

fun box(): String = memScoped {
    val x = alloc<IntVar>()
    x.value = 42
    if (x.value == 42) \"OK\" else \"fail: ${x.value}\"
}
";

#[test]
fn a_source_mem_scoped_allocates_and_reads_native_memory() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, "", MEM_SCOPED_CONSUMER),
        "OK\n"
    );
    let objects = compile_consumer(target, &[stdlib], MEM_SCOPED_CONSUMER)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`memScoped {{ alloc<IntVar>() }}` allocates, writes and reads native memory"
    );
}

// PLATFORM-SPECIFIC: the program is consumed from an official Kotlin/Native library; the same
// inference is checked on every backend by box_regressions/DependencyMemberGenericResultFromLambda.kt.
#[test]
fn a_library_member_generic_call_infers_the_result_from_a_lambda_using_the_producer_type() {
    run_against_official_library_with_carried_posix(
        "package lib\n\nenum class Mode { SAFE, UNSAFE }\nclass Box<T>(val value: T)\nclass Runner {\n    fun <T1, T2> exec(mode: Mode, producer: () -> T1, job: (T1) -> T2): Box<T2> = Box(job(producer()))\n}\n",
        "import lib.*\n\nfun <X> pass(runner: Runner, x: X): X = runner.exec(Mode.SAFE, { x }) { it }.value\n\nfun box(): String = if (Runner().exec(Mode.SAFE, { 20 }) { it + 1 }.value == 21 && pass(Runner(), \"carried\") == \"carried\") \"OK\" else \"wrong\"\n",
        "T2 is inferred from the lambda body that uses T1",
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop.staticCFunction` and `platform.posix` exist only in the
// Kotlin/Native stdlib and platform libraries.
const STATIC_C_FUNCTION_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.posix.*

fun worker(data: COpaquePointer?): COpaquePointer? {
    val total = data!!.reinterpret<IntVar>()
    total.pointed.value = total.pointed.value + 40
    return null
}

fun box(): String {
    val total = nativeHeap.alloc<IntVar>()
    val thread = nativeHeap.alloc<ULongVar>()
    total.value = 2
    if (pthread_create(thread.ptr, null, staticCFunction { data ->
            val cell = data!!.reinterpret<IntVar>()
            cell.pointed.value = cell.pointed.value * 10
            null
        }, total.ptr) != 0) return \"create\"
    pthread_join(thread.value, null)
    if (total.value != 20) return \"lambda: ${total.value}\"
    if (pthread_create(thread.ptr, null, staticCFunction(::worker), total.ptr) != 0) return \"create\"
    pthread_join(thread.value, null)
    val result = total.value
    nativeHeap.free(total)
    nativeHeap.free(thread)
    return if (result == 60) \"OK\" else \"reference: $result\"
}
";

#[test]
fn a_source_hands_c_a_static_c_function_from_a_lambda_and_from_a_function_reference() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, "", STATIC_C_FUNCTION_CONSUMER),
        "OK\n"
    );
    let posix = krusty_posix(&scratch.0);
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(posix)],
        STATIC_C_FUNCTION_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`pthread_create` runs the entry of a lambda and of `::worker` as C calls it"
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop.staticCFunction` and `platform.posix` exist only in the
// Kotlin/Native stdlib and platform libraries. `pthread_create` here makes a thread the runtime
// did not start, which enters Kotlin through the entry `staticCFunction` returns.
const STATIC_C_FUNCTION_THREADS_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.posix.*
import kotlin.concurrent.AtomicInt

val finished = AtomicInt(0)
val kept = AtomicInt(0)

@Suppress(\"RETURN_VALUE_NOT_USED\")
fun churn(data: COpaquePointer?): COpaquePointer? {
    var keep = ArrayList<String>()
    for (i in 0 until 20000) {
        keep.add(\"s\" + i)
        if (keep.size > 100) keep = ArrayList()
    }
    kept.addAndGet(keep.size)
    finished.incrementAndGet()
    return null
}

fun box(): String {
    val threads = nativeHeap.allocArray<ULongVar>(4)
    for (i in 0 until 4) {
        if (pthread_create(threads + i, null, staticCFunction(::churn), null) != 0) return \"create\"
    }
    for (i in 0 until 4) pthread_join(threads[i], null)
    return \"finished=${finished.value} kept=${kept.value}\"
}
";

#[test]
fn several_threads_c_started_enter_kotlin_through_static_c_functions_and_allocate_concurrently() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, "", STATIC_C_FUNCTION_THREADS_CONSUMER),
        "finished=4 kept=8\n"
    );
    let posix = krusty_posix(&scratch.0);
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(posix)],
        STATIC_C_FUNCTION_THREADS_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}finished=4 kept=8", krusty_native::BOX_RESULT_FRAME),
        "each thread takes the mutator lock on entry, so their allocations and collections serialize"
    );
}

// PLATFORM-SPECIFIC: `qsort` and `staticCFunction` are Kotlin/Native's posix binding and interop
// library. The static runtime supplies `qsort` itself, so the program links no C library.
const QSORT_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.posix.*

fun compare(a: COpaquePointer?, b: COpaquePointer?): Int =
    a!!.reinterpret<IntVar>().pointed.value - b!!.reinterpret<IntVar>().pointed.value

fun box(): String {
    val numbers = intArrayOf(5, 3, 9, 1, 7, -2, 0)
    numbers.usePinned { pinned ->
        qsort(pinned.addressOf(0), numbers.size.convert(), 4.convert(), staticCFunction { a, b ->
            a!!.reinterpret<IntVar>().pointed.value - b!!.reinterpret<IntVar>().pointed.value
        })
    }
    if (numbers.joinToString(\",\") != \"-2,0,1,3,5,7,9\") return \"lambda: ${numbers.joinToString(\",\")}\"
    val descending = intArrayOf(5, 3, 9, 1)
    descending.usePinned { pinned ->
        qsort(pinned.addressOf(0), descending.size.convert(), 4.convert(), staticCFunction { a, b ->
            b!!.reinterpret<IntVar>().pointed.value - a!!.reinterpret<IntVar>().pointed.value
        })
    }
    if (descending.joinToString(\",\") != \"9,5,3,1\") return \"descending: ${descending.joinToString(\",\")}\"
    val byReference = intArrayOf(4, 2, 8, 6)
    byReference.usePinned { pinned ->
        qsort(pinned.addressOf(0), byReference.size.convert(), 4.convert(), staticCFunction(::compare))
    }
    if (byReference.joinToString(\",\") != \"2,4,6,8\") return \"reference: ${byReference.joinToString(\",\")}\"
    return \"OK\"
}
";

#[test]
fn qsort_sorts_through_a_static_c_function_comparator() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return require("the Kotlin/Native distribution");
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(official_program_output(&oracle, "", QSORT_CONSUMER), "OK\n");
    let stock_posix = root
        .join("klib/platform")
        .join("linux_x64")
        .join("org.jetbrains.kotlin.native.platform.posix");
    let platform = krusty_native::PlatformLibraries::prebuilt(
        krusty::kotlin_version::environment_release(),
        target,
    )
    .expect("the carried platform libraries");
    let objects = compile_consumer_with_platform(
        target,
        &[stdlib, KlibLibraryInput::dependency(stock_posix)],
        QSORT_CONSUMER,
        &platform,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`qsort` orders an array through a staticCFunction comparator as kotlinc-native's program does"
    );
}

// PLATFORM-SPECIFIC: `refTo` and `staticCFunction` exist only in Kotlin/Native's cinterop. A C
// function receives the pinned array's address and calls back into Kotlin, which collects garbage
// while the array is still pinned: the bytes the callback reads through the address must be intact.
const VALUES_REF_CALLBACK_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class, kotlin.native.runtime.NativeRuntimeApi::class)
import fixture.valuesref.*
import kotlinx.cinterop.*

fun box(): String {
    val bytes = ByteArray(4) { (it + 1).toByte() }
    val sum = rv_visit(bytes.refTo(0), bytes.size, staticCFunction { data, count ->
        val garbage = ArrayList<IntArray>()
        for (round in 0 until 50) garbage.add(IntArray(1000))
        kotlin.native.runtime.GC.collect()
        var total = 0
        for (index in 0 until count) total += data!![index]
        total
    })
    return if (sum == 10) \"OK\" else \"sum: $sum\"
}
";

const VALUES_REF_CALLBACK_C: &str = r#"
typedef int (*rv_visit_t)(const char *data, int count);
int rv_visit(const char *data, int count, rv_visit_t visit) { return visit(data, count); }
"#;

#[test]
fn a_referenced_array_stays_pinned_while_a_callback_collects_garbage() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    let library = scratch.0.join("values_ref_callback.klib");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_cinterop");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(fixtures.join("values_ref_callback.def"))
        .args(["-Xccall-mode", "direct"])
        .current_dir(&fixtures)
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
        "krusty cinterop builds the callback fixture silently"
    );
    let mut objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(library)],
        VALUES_REF_CALLBACK_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    objects.push(super::interop::c_object(
        &super::interop::c_compiler().expect("a host C compiler"),
        &scratch.0,
        VALUES_REF_CALLBACK_C,
    ));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`array.refTo(0)` keeps the array pinned for the call, so a collection in the callback \
         leaves the bytes the C function was handed intact"
    );
}

// PLATFORM-SPECIFIC: `platform.posix` is the Kotlin/Native platform library.
const COND_MEM_SCOPED_CONSUMER: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import platform.posix.*

fun box(): String = memScoped {
    val condition = alloc<pthread_cond_t>()
    val initialized = pthread_cond_init(condition.ptr, null)
    val destroyed = pthread_cond_destroy(condition.ptr)
    if (initialized == 0 && destroyed == 0) \"OK\" else \"fail: $initialized $destroyed\"
}
";

#[test]
fn a_source_initializes_and_destroys_a_condition_variable_allocated_in_mem_scoped() {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let scratch = Scratch::new();
    if crate::reference_recording_support::kotlin_native_root().is_none() {
        return require("the Kotlin/Native distribution");
    }
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    assert_eq!(
        official_program_output(&oracle, "", COND_MEM_SCOPED_CONSUMER),
        "OK\n"
    );
    let posix = krusty_posix(&scratch.0);
    let objects = compile_consumer(
        target,
        &[stdlib, KlibLibraryInput::dependency(posix)],
        COND_MEM_SCOPED_CONSUMER,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    assert_eq!(
        run_static(target, &scratch.0, &objects),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a `pthread_cond_t` allocated by `memScoped` is initialized and destroyed in place"
    );
}

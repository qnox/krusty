//! Programs that call the C library and run in a dynamic image, compared with what
//! kotlinc-native builds from the same source.

use std::process::Command;

use super::common;
use super::dependency_bodies::{
    compile_consumer_with_imports, host, official_program_output, require, stdlib,
};
use super::interop::{c_compiler, Scratch};
use krusty::klib_libraries::KlibLibraryInput;

/// A string converted by the C library's `iconv`, which only a dynamic image can call.
const ICONV_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.malloc

fun cString(vararg codes: Int): CPointer<ByteVar> {
    val p = malloc((codes.size + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in codes.indices) p[i] = codes[i].toByte()
    p[codes.size] = 0
    return p
}

fun box(): String {
    val cd = iconv_open(cString(0x49, 0x53, 0x4f, 0x2d, 0x38, 0x38, 0x35, 0x39, 0x2d, 0x31), cString(0x55, 0x54, 0x46, 0x2d, 0x38))
    if (cd == null || cd.toLong() == -1L) return \"iconv_open failed\"
    val input = cString(0x63, 0x61, 0x66, 0xc3, 0xa9)
    val out = malloc(16u)!!.reinterpret<ByteVar>()
    val inLeft = malloc(8u)!!.reinterpret<LongVar>()
    inLeft.pointed.value = 5
    val outLeft = malloc(8u)!!.reinterpret<LongVar>()
    outLeft.pointed.value = 16
    val inCell = malloc(8u)!!.reinterpret<LongVar>()
    inCell.pointed.value = input.toLong()
    val outCell = malloc(8u)!!.reinterpret<LongVar>()
    outCell.pointed.value = out.toLong()
    val rc = iconv(cd, inCell.reinterpret<CPointerVar<ByteVar>>(), inLeft.reinterpret<ULongVar>(), outCell.reinterpret<CPointerVar<ByteVar>>(), outLeft.reinterpret<ULongVar>())
    var text = \"rc=\" + rc + \" bytes=\"
    for (i in 0 until (16 - outLeft.pointed.value).toInt()) text += (out[i].toInt() and 0xff).toString() + \",\"
    return text
}
";

/// `PT_INTERP`, the program header that names a dynamic image's loader.
fn names_a_loader(image: &[u8]) -> bool {
    let half = |at: usize| u16::from_le_bytes([image[at], image[at + 1]]) as usize;
    let offset = u64::from_le_bytes(image[0x20..0x28].try_into().expect("e_phoff")) as usize;
    let (size, count) = (half(0x36), half(0x38));
    (0..count).any(|index| {
        let at = offset + index * size;
        u32::from_le_bytes(image[at..at + 4].try_into().expect("p_type")) == 3
    })
}

// PLATFORM-SPECIFIC: `platform.iconv` is a Kotlin/Native platform library, and the C library is
// imported only by the Native linker.
#[test]
fn a_program_calling_iconv_links_the_c_library_and_prints_what_kotlinc_native_prints() {
    dynamic_program_prints_what_kotlinc_native_prints(ICONV_SOURCE, "rc=0 bytes=99,97,102,233,\n");
}

/// `iconv` rejecting a byte no UTF-8 sequence starts with reports it through `errno`, which the C
/// library and the program's own `platform.posix.errno` must read as one value.
const ICONV_ERRNO_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.errno
import platform.posix.malloc

fun cString(vararg codes: Int): CPointer<ByteVar> {
    val p = malloc((codes.size + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in codes.indices) p[i] = codes[i].toByte()
    p[codes.size] = 0
    return p
}

fun box(): String {
    val cd = iconv_open(cString(0x49, 0x53, 0x4f, 0x2d, 0x38, 0x38, 0x35, 0x39, 0x2d, 0x31), cString(0x55, 0x54, 0x46, 0x2d, 0x38))
    if (cd == null || cd.toLong() == -1L) return \"iconv_open failed\"
    val input = cString(0x61, 0xff, 0x62)
    val out = malloc(16u)!!.reinterpret<ByteVar>()
    val inLeft = malloc(8u)!!.reinterpret<LongVar>()
    inLeft.pointed.value = 3
    val outLeft = malloc(8u)!!.reinterpret<LongVar>()
    outLeft.pointed.value = 16
    val inCell = malloc(8u)!!.reinterpret<LongVar>()
    inCell.pointed.value = input.toLong()
    val outCell = malloc(8u)!!.reinterpret<LongVar>()
    outCell.pointed.value = out.toLong()
    val rc = iconv(cd, inCell.reinterpret<CPointerVar<ByteVar>>(), inLeft.reinterpret<ULongVar>(), outCell.reinterpret<CPointerVar<ByteVar>>(), outLeft.reinterpret<ULongVar>())
    return \"rc=\" + rc + \" errno=\" + errno + \" left=\" + inLeft.pointed.value
}
";

#[test]
fn a_failing_iconv_call_sets_the_errno_the_program_reads() {
    dynamic_program_prints_what_kotlinc_native_prints(
        ICONV_ERRNO_SOURCE,
        "rc=18446744073709551615 errno=84 left=2\n",
    );
}

/// A platform library's declarations carry no `@ExperimentalForeignApi` (the distribution makes
/// them with `-Xdisable-experimental-annotation`), so a call that takes no pointer needs no
/// opt-in under either compiler.
const PLATFORM_CALLS_WITHOUT_OPT_IN_SOURCE: &str = "\
import platform.posix.abs
import platform.posix.sched_yield

fun box(): String = \"yield=\" + sched_yield() + \" abs=\" + abs(-5)
";

// PLATFORM-SPECIFIC: `platform.posix` is a Kotlin/Native platform library.
#[test]
fn a_platform_call_taking_no_pointer_needs_no_opt_in_as_under_kotlinc_native() {
    dynamic_program_prints_what_kotlinc_native_prints(
        PLATFORM_CALLS_WITHOUT_OPT_IN_SOURCE,
        "yield=0 abs=5\n",
    );
}

/// kotlinc-native's output for `source`, and what krusty's dynamic program prints. `None` when
/// this host or checkout lacks a requirement (which `require` turns into a failure where CI
/// demands it); a result always carries kotlinc-native's real, non-empty answer.
fn dynamic_program_outputs(source: &str) -> Option<(String, String)> {
    let target = host()?;
    let Some(stdlib) = stdlib() else {
        require("the Native stdlib KLIB");
        return None;
    };
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        require("the Kotlin/Native distribution");
        return None;
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    let expected = official_program_output(&oracle, "", source);
    let stock = |name: &str| {
        KlibLibraryInput::dependency(
            root.join("klib/platform/linux_x64")
                .join(format!("org.jetbrains.kotlin.native.platform.{name}")),
        )
    };
    let platform = krusty_native::PlatformLibraries::prebuilt(
        krusty::kotlin_version::environment_release(),
        target,
    )
    .expect("the made platform libraries");
    let (objects, imports) = compile_consumer_with_imports(
        target,
        &[stdlib, stock("posix"), stock("iconv")],
        source,
        &platform,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    let objects = objects.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let image = krusty_native::link_program_with_libraries(&objects, &imports, target)
        .expect("link the Native program");
    assert!(
        names_a_loader(&image),
        "a program calling `iconv` is dynamic"
    );
    let executable = scratch.0.join("program");
    std::fs::write(&executable, image).expect("write the Native program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("make the Native program executable");
    }
    let output = common::run_freshly_written(Command::new(&executable).env_clear())
        .expect("run the Native program");
    assert_eq!(output.status.code(), Some(0));
    assert!(
        !expected.is_empty(),
        "kotlinc-native printed nothing, so it proves nothing"
    );
    Some((
        expected,
        String::from_utf8(output.stdout).expect("UTF-8 output"),
    ))
}

/// A dynamic program's `box()` answer must be what kotlinc-native's program printed.
fn dynamic_program_prints_what_kotlinc_native_prints(source: &str, official: &str) {
    let Some((expected, krusty)) = dynamic_program_outputs(source) else {
        return;
    };
    assert_eq!(expected, official, "kotlinc-native's answer");
    assert_eq!(
        krusty,
        format!(
            "{}{}",
            krusty_native::BOX_RESULT_FRAME,
            expected.trim_end_matches('\n')
        ),
        "the C library answers as it does in the program kotlinc-native builds"
    );
}

const ICONV_THREAD_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.*

fun cString(vararg codes: Int): CPointer<ByteVar> {
    val p = malloc((codes.size + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in codes.indices) p[i] = codes[i].toByte()
    p[codes.size] = 0
    return p
}

fun convertedSum(): Int {
    val cd = iconv_open(cString(0x49, 0x53, 0x4f, 0x2d, 0x38, 0x38, 0x35, 0x39, 0x2d, 0x31), cString(0x55, 0x54, 0x46, 0x2d, 0x38))
    val input = cString(0x63, 0x61, 0x66, 0xc3, 0xa9)
    val out = malloc(16u)!!.reinterpret<ByteVar>()
    val inLeft = malloc(8u)!!.reinterpret<LongVar>()
    inLeft.pointed.value = 5
    val outLeft = malloc(8u)!!.reinterpret<LongVar>()
    outLeft.pointed.value = 16
    val inCell = malloc(8u)!!.reinterpret<LongVar>()
    inCell.pointed.value = input.toLong()
    val outCell = malloc(8u)!!.reinterpret<LongVar>()
    outCell.pointed.value = out.toLong()
    iconv(cd, inCell.reinterpret<CPointerVar<ByteVar>>(), inLeft.reinterpret<ULongVar>(), outCell.reinterpret<CPointerVar<ByteVar>>(), outLeft.reinterpret<ULongVar>())
    var sum = 0
    for (i in 0 until (16 - outLeft.pointed.value).toInt()) sum += out[i].toInt() and 0xff
    return sum
}

fun worker(data: COpaquePointer?): COpaquePointer? {
    val cell = data!!.reinterpret<IntVar>()
    cell.pointed.value = convertedSum()
    return null
}

fun box(): String {
    val thread = nativeHeap.alloc<pthread_tVar>()
    val cell = nativeHeap.alloc<IntVar>()
    cell.value = 0
    if (pthread_create(thread.ptr, null, staticCFunction(::worker), cell.ptr) != 0) return \"create\"
    pthread_join(thread.value, null)
    return \"thread=\" + cell.value + \" main=\" + convertedSum()
}
";

/// A thread the C library starts calls `iconv`, as a Ktor server's worker threads do.
#[test]
fn a_thread_started_through_the_c_library_calls_iconv_in_a_dynamic_program() {
    dynamic_program_prints_what_kotlinc_native_prints(ICONV_THREAD_SOURCE, "thread=531 main=531\n");
}

/// Every `pthread_*` call here reaches one provider: a handle or attribute that the C library
/// wrote is never read by the runtime's own thread layer.
const THREAD_HANDLES_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.*

fun converterOpens(): Boolean {
    val cd = iconv_open(\"UTF-8\", \"UTF-8\")
    if (cd == null || cd.toLong() == -1L) return false
    iconv_close(cd)
    return true
}

fun report(data: COpaquePointer?): COpaquePointer? {
    val cells = data!!.reinterpret<LongVar>()
    cells[1] = pthread_self().toLong()
    cells[0] = 1
    return null
}

fun awaitValue(cells: CPointer<LongVar>) {
    while (cells[0] == 0L) usleep(1000u)
}

fun box(): String {
    if (!converterOpens()) return \"iconv_open failed\"
    val handle = nativeHeap.alloc<pthread_tVar>()

    val detached = nativeHeap.allocArray<LongVar>(2)
    if (pthread_create(handle.ptr, null, staticCFunction(::report), detached) != 0) return \"create\"
    val detach = pthread_detach(handle.value)
    awaitValue(detached)
    val same = pthread_equal(handle.value, detached[1].convert()) != 0
    val other = pthread_equal(handle.value, pthread_self()) != 0

    val attributes = nativeHeap.alloc<pthread_attr_t>()
    pthread_attr_init(attributes.ptr)
    pthread_attr_setstacksize(attributes.ptr, 262144u)
    pthread_attr_setdetachstate(attributes.ptr, PTHREAD_CREATE_DETACHED)
    val started = nativeHeap.allocArray<LongVar>(2)
    val created = pthread_create(handle.ptr, attributes.ptr, staticCFunction(::report), started)
    pthread_attr_destroy(attributes.ptr)
    if (created != 0) return \"create detached\"
    awaitValue(started)

    return \"detach=\" + detach + \" same=\" + same + \" other=\" + other +
        \" detached=\" + started[0]
}
";

#[test]
fn a_dynamic_program_detaches_and_compares_c_library_threads() {
    dynamic_program_prints_what_kotlinc_native_prints(
        THREAD_HANDLES_SOURCE,
        "detach=0 same=true other=false detached=1\n",
    );
}

/// What `atexit` registered runs when the program ends, after `box()`'s answer. The handler writes
/// through `write(2)`, which needs neither `printf` nor the `stdout` variable.
#[test]
fn an_atexit_handler_runs_when_a_dynamic_program_ends() {
    let source = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.*

fun bye() {
    val text = malloc(4u)!!.reinterpret<ByteVar>()
    text[0] = 0x62
    text[1] = 0x79
    text[2] = 0x65
    text[3] = 0x0a
    write(1, text, 4u)
}

fun box(): String {
    val cd = iconv_open(\"UTF-8\", \"UTF-8\")
    if (cd == null || cd.toLong() == -1L) return \"iconv\"
    iconv_close(cd)
    if (atexit(staticCFunction(::bye)) != 0) return \"atexit\"
    return \"OK\"
}
";
    let Some((expected, krusty)) = dynamic_program_outputs(source) else {
        return;
    };
    assert_eq!(
        expected, "OK\nbye\n",
        "kotlinc-native runs the handler at exit"
    );
    assert_eq!(
        krusty,
        format!("{}OKbye\n", krusty_native::BOX_RESULT_FRAME),
        "the C library's exit runs the handler after the answer"
    );
}

/// The runtime's own thread (`Worker.start`) runs a job that calls `iconv`.
const ICONV_WORKER_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.*
import kotlin.concurrent.AtomicInt

fun cString(vararg codes: Int): CPointer<ByteVar> {
    val p = malloc((codes.size + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in codes.indices) p[i] = codes[i].toByte()
    p[codes.size] = 0
    return p
}

fun convertedSum(): Int {
    val cd = iconv_open(cString(0x49, 0x53, 0x4f, 0x2d, 0x38, 0x38, 0x35, 0x39, 0x2d, 0x31), cString(0x55, 0x54, 0x46, 0x2d, 0x38))
    val input = cString(0x63, 0x61, 0x66, 0xc3, 0xa9)
    val out = malloc(16u)!!.reinterpret<ByteVar>()
    val inLeft = malloc(8u)!!.reinterpret<LongVar>()
    inLeft.pointed.value = 5
    val outLeft = malloc(8u)!!.reinterpret<LongVar>()
    outLeft.pointed.value = 16
    val inCell = malloc(8u)!!.reinterpret<LongVar>()
    inCell.pointed.value = input.toLong()
    val outCell = malloc(8u)!!.reinterpret<LongVar>()
    outCell.pointed.value = out.toLong()
    iconv(cd, inCell.reinterpret<CPointerVar<ByteVar>>(), inLeft.reinterpret<ULongVar>(), outCell.reinterpret<CPointerVar<ByteVar>>(), outLeft.reinterpret<ULongVar>())
    var sum = 0
    for (i in 0 until (16 - outLeft.pointed.value).toInt()) sum += out[i].toInt() and 0xff
    return sum
}

val cell = AtomicInt(0)

@OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)
fun box(): String {
    val worker = kotlin.native.concurrent.Worker.start()
    worker.executeAfter(0L, { cell.value = convertedSum() })
    worker.requestTermination(true).result
    return \"worker=\" + cell.value + \" main=\" + convertedSum()
}
";

/// A thread the runtime starts itself (`kt_thread_start`) calls `iconv` in a dynamic program.
#[test]
fn a_worker_thread_calls_iconv_in_a_dynamic_program() {
    dynamic_program_prints_what_kotlinc_native_prints(ICONV_WORKER_SOURCE, "worker=531 main=531\n");
}

/// A shared library the test builds from source: a variable its constructor has changed by the
/// time `dlopen` returns, and a variable a loaded program reads from any thread.
const LOADED_LIBRARY: &str = "\
int krusty_answer = 40;
int krusty_constructed = 0;
__attribute__((constructor)) static void init(void) { krusty_constructed = 2; }
";

/// What a program does with a library it loads at run time, on the main thread, on a thread the C
/// library starts, and across the allocations that make the collector run.
fn loading_source(library: &std::path::Path) -> String {
    format!(
        "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.posix.*

fun readAnswer(handle: COpaquePointer?): Int {{
    val answer = dlsym(handle, \"krusty_answer\") ?: return -1
    val constructed = dlsym(handle, \"krusty_constructed\") ?: return -2
    return answer.reinterpret<IntVar>().pointed.value + constructed.reinterpret<IntVar>().pointed.value
}}

fun worker(data: COpaquePointer?): COpaquePointer? {{
    val cell = data!!.reinterpret<IntVar>()
    val handle = dlopen(\"{path}\", RTLD_NOW)
    cell.pointed.value = readAnswer(handle)
    dlclose(handle)
    return null
}}

fun box(): String {{
    val handle = dlopen(\"{path}\", RTLD_NOW) ?: return \"dlopen failed\"
    var kept = 0
    for (round in 0 until 20000) {{
        val chunk = IntArray(256)
        chunk[0] = round
        kept += chunk[0] and 1
    }}
    val missing = dlsym(handle, \"krusty_no_such_symbol\")
    val thread = nativeHeap.alloc<pthread_tVar>()
    val cell = nativeHeap.alloc<IntVar>()
    cell.value = 0
    if (pthread_create(thread.ptr, null, staticCFunction(::worker), cell.ptr) != 0) return \"create\"
    pthread_join(thread.value, null)
    val here = readAnswer(handle)
    val closed = dlclose(handle)
    return \"main=\" + here + \" thread=\" + cell.value + \" kept=\" + kept + \" missing=\" + (missing == null) + \" closed=\" + closed
}}
",
        path = library.display()
    )
}

/// `dlopen`, `dlsym` and `dlclose` need the C library's loader, so a program that reaches them is
/// a dynamic one; the library it loads runs its constructor, answers from another thread, and the
/// collector runs while it is mapped.
#[test]
fn a_program_that_loads_a_shared_library_at_run_time_is_dynamic() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    // Not `Scratch`: the program's own build makes one at the same path in this thread and clears it.
    let directory =
        std::env::temp_dir().join(format!("krusty-loaded-library-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("create the shared library's directory");
    let source = directory.join("loaded.c");
    std::fs::write(&source, LOADED_LIBRARY).expect("write the shared library's source");
    let library = directory.join("libloaded.so");
    let built = Command::new(&compiler)
        .args(["-shared", "-fPIC", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run the C compiler");
    assert!(
        built.status.success(),
        "build the shared library: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let outputs = dynamic_program_outputs(&loading_source(&library));
    std::fs::remove_dir_all(&directory).expect("remove the shared library's directory");
    let Some((expected, krusty)) = outputs else {
        return;
    };
    assert_eq!(
        expected, "main=42 thread=42 kept=10000 missing=true closed=0\n",
        "kotlinc-native's answer"
    );
    assert_eq!(
        krusty,
        format!(
            "{}{}",
            krusty_native::BOX_RESULT_FRAME,
            expected.trim_end_matches('\n')
        ),
        "the loaded library answers as it does in the program kotlinc-native builds"
    );
}

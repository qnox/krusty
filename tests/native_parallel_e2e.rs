//! Programs compiled with `-Xnative-parallel` behave as they do without it: the exception in
//! flight lives in each thread's own block instead of one global, and nothing else shows.

use std::path::{Path, PathBuf};

use super::common;

/// Compile `source` with `krusty kotlinc-native` and the given extra arguments, and answer the
/// program. `None` where Kotlin/Native or a linkable host is missing.
fn compile(source: &str, arguments: &[&str]) -> Option<PathBuf> {
    let target = krusty_native::NativeTarget::host()?;
    if !krusty_native::can_link(target) || target.konan_name() != Some("linux_x64") {
        return None;
    }
    std::env::var_os("KRUSTY_KOTLIN_NATIVE").filter(|root| !root.is_empty())?;
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let path = work.join("Program.kt");
    std::fs::write(&path, source).expect("write the program");
    let compiled = std::process::Command::new(common::krusty_binary())
        .arg("kotlinc-native")
        .args(arguments)
        .arg(&path)
        .arg("-o")
        .arg(work.join("program"))
        .output()
        .expect("run krusty kotlinc-native");
    assert!(
        compiled.status.success(),
        "krusty rejected the program: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    Some(work.join("program.kexe"))
}

/// [`compile`], then run the program and return its standard output.
fn run(source: &str, arguments: &[&str]) -> Option<String> {
    compile(source, arguments).map(|program| execute(&program))
}

fn execute(program: &Path) -> String {
    let run = std::process::Command::new(program)
        .output()
        .expect("run the program");
    assert!(
        run.status.success(),
        "the program exited with {}: {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8(run.stdout).expect("text output")
}

/// The platform libraries of the Kotlin/Native distribution the tests run against, as `-l` arguments,
/// or `None` where there is no distribution or its platform libraries are not provisioned.
fn platform_library_arguments() -> Option<Vec<String>> {
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE").filter(|root| !root.is_empty())?;
    let platform = Path::new(&root).join("klib/platform/linux_x64");
    let libraries = [
        "org.jetbrains.kotlin.native.platform.posix",
        "org.jetbrains.kotlin.native.platform.builtin",
    ]
    .map(|name| platform.join(name));
    if !libraries.iter().all(|library| library.exists()) {
        return None;
    }
    Some(
        libraries
            .iter()
            .flat_map(|library| ["-l".to_string(), library.to_string_lossy().into_owned()])
            .collect(),
    )
}

// PLATFORM-SPECIFIC: `Worker`, `pthread_create` and `iconv` exist only on Native. `iconv` is the
// C library's, so the program is linked dynamically and the C library starts its threads and owns
// their thread pointers. Workers and a thread the program starts itself run loops that leave the
// lock, allocate and catch their own exceptions; each must get the answer it gets alone.
const DYNAMIC_THREADS_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlin.concurrent.AtomicLong
import kotlin.native.concurrent.TransferMode
import kotlin.native.concurrent.Worker
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.*

fun cString(text: String): CPointer<ByteVar> {
    val p = malloc((text.length + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in text.indices) p[i] = text[i].code.toByte()
    p[text.length] = 0
    return p
}

fun work(seed: Int): Long {
    val values = LongArray(64) { (seed + it).toLong() }
    var sum = 0L
    for (round in 0 until 3_000) {
        for (i in 0 until 2_000) sum = sum * 31 + values[i and 63]
        try {
            if (round % 3 == 0) throw IllegalStateException("${seed + round}")
        } catch (e: IllegalStateException) {
            sum += e.message!!.toInt()
        }
        values[round and 63] = "$sum".length.toLong()
    }
    return sum
}

val fromTheCLibrary = AtomicLong(0L)

fun threadBody(argument: COpaquePointer?): COpaquePointer? {
    fromTheCLibrary.value = work(20)
    return null
}

fun main() {
    iconv_close(iconv_open(cString("UTF-8"), cString("UTF-8")))
    val workers = List(3) { Worker.start() }
    val jobs = workers.mapIndexed { i, worker ->
        worker.execute(TransferMode.SAFE, { i }) { work(it) }
    }
    val thread = nativeHeap.alloc<pthread_tVar>()
    pthread_create(thread.ptr, null, staticCFunction(::threadBody), null)
    val mine = work(10)
    pthread_join(thread.value, null)
    println(mine == work(10))
    println(fromTheCLibrary.value == work(20))
    for ((i, job) in jobs.withIndex()) println(job.result == work(i))
    for (worker in workers) worker.requestTermination().result
}
"#;

#[test]
fn threads_of_a_dynamic_program_keep_their_own_state_under_the_parallel_switch() {
    let libraries = platform_library_arguments().map(|mut arguments| {
        let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE").expect("checked with the libraries");
        let iconv = Path::new(&root)
            .join("klib/platform/linux_x64/org.jetbrains.kotlin.native.platform.iconv");
        arguments.extend(["-l".to_string(), iconv.to_string_lossy().into_owned()]);
        arguments
    });
    expect_with_libraries(
        libraries,
        DYNAMIC_THREADS_PROGRAM,
        &[&[], &["-Xnative-parallel"]],
        "true\ntrue\ntrue\ntrue\ntrue\n",
    );
}

/// `program` run by krusty with each of `switches` and by kotlinc-native: all must print `expected`.
fn expect_the_same_as_kotlinc_native(program: &str, switches: &[&[&str]], expected: &str) {
    expect_with_libraries(platform_library_arguments(), program, switches, expected);
}

/// The same, with krusty given `libraries` as its `-l` arguments.
fn expect_with_libraries(
    libraries: Option<Vec<String>>,
    program: &str,
    switches: &[&[&str]],
    expected: &str,
) {
    let Some(libraries) = libraries else {
        eprintln!("skipping: no Kotlin/Native distribution with platform libraries");
        return;
    };
    let reference = common::kotlinc_native_program_against(&[], program);
    assert_eq!(reference, expected, "kotlinc-native");
    for extra in switches {
        let mut arguments: Vec<&str> = vec!["-target", "linux_x64"];
        arguments.extend(libraries.iter().map(String::as_str));
        arguments.extend_from_slice(extra);
        let Some(output) = run(program, &arguments) else {
            eprintln!("skipping: no linkable linux_x64 host");
            return;
        };
        assert_eq!(output, expected, "krusty {extra:?}");
    }
}

/// The shared portable regression, run through `main` so the program can be compiled by
/// `krusty kotlinc-native` with and without the switch. The box harness establishes the same
/// program's result through kotlinc; here it must answer `OK` in both modes.
const THROWING_PROGRAM: &str = concat!(
    include_str!("box_regressions/ThrowCatchFinallyAcrossFrames.kt"),
    "\nfun main() { println(box()) }\n"
);

#[test]
fn a_program_that_throws_and_catches_answers_the_same_with_the_parallel_switch() {
    let Some(plain) = run(THROWING_PROGRAM, &["-target", "linux_x64"]) else {
        eprintln!("skipping: no Kotlin/Native distribution or linkable linux_x64 host");
        return;
    };
    let parallel = run(
        THROWING_PROGRAM,
        &["-target", "linux_x64", "-Xnative-parallel"],
    )
    .expect("the same host");
    assert_eq!(plain, "OK\n");
    assert_eq!(parallel, plain);
}

// PLATFORM-SPECIFIC: Native `Worker` threads have no JVM or kotlinc-JS counterpart.
const WORKER_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

class Boom(val n: Int) : Exception("boom")

fun work(seed: Int): Long {
    var sum = 0L
    for (i in 0 until 60_000) {
        try {
            if ((i + seed) % 5 == 0) throw Boom(i)
            sum += i
        } catch (e: Boom) {
            sum -= e.n
        }
    }
    return sum
}

class Slot { var result = 0L; var done = false }

fun main() {
    val main = Worker.current
    val slots = Array(3) { Slot() }
    val workers = Array(3) { Worker.start() }
    for (i in 0 until 3) workers[i].executeAfter(0) {
        slots[i].result = work(i)
        slots[i].done = true
        main.executeAfter(0) {}
    }
    val mine = work(10)
    while (!slots.all { it.done }) main.park(30_000_000, true)
    for (worker in workers) worker.requestTermination(true)
    println(mine)
    for (i in 0 until 3) println(slots[i].result == work(i))
}
"#;

#[test]
fn threads_that_throw_and_catch_keep_their_own_exceptions_under_the_parallel_switch() {
    let Some(plain) = run(WORKER_PROGRAM, &["-target", "linux_x64"]) else {
        eprintln!("skipping: no Kotlin/Native distribution or linkable linux_x64 host");
        return;
    };
    let parallel = run(
        WORKER_PROGRAM,
        &["-target", "linux_x64", "-Xnative-parallel"],
    )
    .expect("the same host");
    assert_eq!(parallel, plain);
    assert!(plain.ends_with("true\ntrue\ntrue\n"), "{plain}");
}

// PLATFORM-SPECIFIC: `Worker` and the POSIX calls exist only on Native. Four threads compute and
// make a short foreign call after every step, the way a server's threads write to sockets; each
// must get the answer it gets alone, and a fifth thread that stays inside a blocking `read` meanwhile
// must not keep them from running. Waiting threads take the lock from a thread that is inside a
// foreign call instead of sleeping until it is woken from another core.
const FOREIGN_CALL_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker
import kotlinx.cinterop.*
import platform.posix.*

val finished = AtomicInt(0)
val blocked = AtomicInt(0)

fun steps(seed: Int): Long {
    val fd = open("/dev/null", O_WRONLY)
    val buf = nativeHeap.allocArray<ByteVar>(1)
    var sum = 0L
    for (i in 0 until 20_000) {
        var x = seed.toLong()
        for (k in 0 until 200) { x = x * 31 + k }
        sum += x
        write(fd, buf, 1u)
    }
    close(fd)
    return sum
}

class Result(var value: Long = 0L)

fun main() {
    val main = Worker.current
    val ends = nativeHeap.allocArray<IntVar>(2)
    check(pipe(ends) == 0)
    val readEnd = ends[0]
    val writeEnd = ends[1]
    val blocker = Worker.start()
    blocker.executeAfter(0) {
        val byte = nativeHeap.allocArray<ByteVar>(1)
        blocked.value = 1
        read(readEnd, byte, 1u)
        blocked.value = 2
        main.executeAfter(0) {}
    }
    while (blocked.value == 0) main.park(1_000, true)
    val expected = LongArray(4) { steps(it) }
    val workers = Array(4) { Worker.start() }
    val results = Array(4) { Result() }
    for (i in 0 until 4) workers[i].executeAfter(0) {
        results[i].value = steps(i)
        finished.incrementAndGet()
        main.executeAfter(0) {}
    }
    while (finished.value < 4) main.park(30_000_000, true)
    for (i in 0 until 4) println(results[i].value == expected[i])
    println(blocked.value)
    write(writeEnd, nativeHeap.allocArray<ByteVar>(1), 1u)
    while (blocked.value != 2) main.park(30_000_000, true)
    println(blocked.value)
    for (w in workers) w.requestTermination(true)
    blocker.requestTermination(true)
}
"#;

#[test]
fn threads_that_make_short_foreign_calls_and_one_that_blocks_all_finish() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").filter(|root| !root.is_empty())
    else {
        eprintln!("skipping: no Kotlin/Native distribution");
        return;
    };
    let platform = Path::new(&root).join("klib/platform/linux_x64");
    let posix = platform.join("org.jetbrains.kotlin.native.platform.posix");
    let builtin = platform.join("org.jetbrains.kotlin.native.platform.builtin");
    if !posix.exists() || !builtin.exists() {
        eprintln!("skipping: no platform libraries");
        return;
    }
    let (posix, builtin) = (posix.to_string_lossy(), builtin.to_string_lossy());
    for extra in [&[][..], &["-Xnative-parallel"][..]] {
        let mut arguments = vec!["-target", "linux_x64", "-l", &posix, "-l", &builtin];
        arguments.extend_from_slice(extra);
        let Some(output) = run(FOREIGN_CALL_PROGRAM, &arguments) else {
            eprintln!("skipping: no linkable linux_x64 host");
            return;
        };
        assert_eq!(output, "true\ntrue\ntrue\ntrue\n1\n2\n", "{extra:?}");
    }
}

// PLATFORM-SPECIFIC: `Worker` and the POSIX calls exist only on Native. A singleton is published before
// its initializer has built it, so a thread that makes a foreign call inside the initializer must keep
// the lock: the thread that reads the object meanwhile waits for it and sees it complete.
const INITIALIZER_FOREIGN_CALL_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker
import kotlinx.cinterop.*
import platform.posix.*

val started = AtomicInt(0)
val finished = AtomicInt(0)

object Slow {
    var ready = 0
    init {
        started.value = 1
        val fd = open("/dev/null", O_WRONLY)
        val buf = nativeHeap.allocArray<ByteVar>(1)
        for (i in 0 until 200_000) write(fd, buf, 1u)
        close(fd)
        ready = 42
    }
}

fun main() {
    val main = Worker.current
    val worker = Worker.start()
    worker.executeAfter(0) {
        Slow.ready
        finished.value = 1
        main.executeAfter(0) {}
    }
    while (started.value == 0) main.park(100, true)
    println(Slow.ready)
    while (finished.value == 0) main.park(1_000_000, true)
    worker.requestTermination(true)
}
"#;

#[test]
fn a_foreign_call_in_an_initializer_does_not_expose_the_half_built_object() {
    expect_the_same_as_kotlinc_native(
        INITIALIZER_FOREIGN_CALL_PROGRAM,
        &[&[][..], &["-Xnative-parallel"][..]],
        "42\n",
    );
}

// PLATFORM-SPECIFIC: `staticCFunction` and the POSIX calls exist only on Native. A foreign call inside an
// initializer keeps the lock, so a callback from it, which also needs the lock, must run on the lock the
// thread already holds instead of waiting for itself.
const INITIALIZER_CALLBACK_PROGRAM: &str = r#"
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.posix.*

object Sorted {
    val text: String
    init {
        val values = nativeHeap.allocArray<IntVar>(5)
        for (i in 0 until 5) values[i] = (5 - i) * 7 % 11
        qsort(values, 5u, 4u, staticCFunction { a: COpaquePointer?, b: COpaquePointer? ->
            val list = ArrayList<Int>()
            for (k in 0 until 50) list.add(k)
            a!!.reinterpret<IntVar>().pointed.value - b!!.reinterpret<IntVar>().pointed.value + (list.size - 50)
        })
        text = (0 until 5).joinToString(",") { values[it].toString() }
    }
}

fun main() { println(Sorted.text) }
"#;

#[test]
fn a_callback_from_a_foreign_call_in_an_initializer_runs() {
    expect_the_same_as_kotlinc_native(INITIALIZER_CALLBACK_PROGRAM, &[&[][..]], "2,3,6,7,10\n");
}

// PLATFORM-SPECIFIC: `Worker` and the POSIX calls exist only on Native. An initializer's foreign call that
// blocks until another Kotlin thread acts must not hang the program: a thread that has waited for the
// lock a while takes it from the thread that kept it, and that thread waits for it when its call returns.
const INITIALIZER_BLOCKING_CALL_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlin.native.concurrent.Worker
import kotlinx.cinterop.*
import platform.posix.*

val ends = nativeHeap.allocArray<IntVar>(2)

object Waits {
    val answer: Int
    init {
        val byte = nativeHeap.allocArray<ByteVar>(1)
        read(ends[0], byte, 1u)
        answer = 42
    }
}

fun main() {
    check(pipe(ends) == 0)
    val worker = Worker.start()
    worker.executeAfter(0) {
        write(ends[1], nativeHeap.allocArray<ByteVar>(1), 1u)
    }
    println(Waits.answer)
    worker.requestTermination(true)
}
"#;

#[test]
fn an_initializer_whose_foreign_call_waits_for_another_thread_does_not_hang() {
    expect_the_same_as_kotlinc_native(INITIALIZER_BLOCKING_CALL_PROGRAM, &[&[][..]], "42\n");
}

// PLATFORM-SPECIFIC: `Worker` and the POSIX calls exist only on Native. Two objects whose initializers
// each read the other, with a foreign call in each, built by one thread: the second read finds the
// first object under construction and sees it as it is, as in Kotlin/Native. Another thread that is
// not part of the cycle keeps running while both initializers are away in their calls.
const INITIALIZER_CYCLE_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker
import kotlinx.cinterop.*
import platform.posix.*

val ticks = AtomicInt(0)

fun pause() {
    val fd = open("/dev/null", O_WRONLY)
    val buf = nativeHeap.allocArray<ByteVar>(1)
    for (i in 0 until 20_000) write(fd, buf, 1u)
    close(fd)
}

object A { val v: Int; init { pause(); v = B.v + 1 } }
object B { val v: Int; init { pause(); v = A.v + 1 } }

fun main() {
    val main = Worker.current
    val worker = Worker.start()
    worker.executeAfter(0) {
        for (i in 0 until 1000) ticks.incrementAndGet()
        main.executeAfter(0) {}
    }
    println(A.v)
    println(B.v)
    while (ticks.value < 1000) main.park(1_000_000, true)
    println(ticks.value)
    worker.requestTermination(true)
}
"#;

#[test]
fn two_initializers_that_read_each_other_see_the_one_under_construction() {
    expect_the_same_as_kotlinc_native(
        INITIALIZER_CYCLE_PROGRAM,
        &[&[][..], &["-Xnative-parallel"][..]],
        "2\n1\n1000\n",
    );
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. A library's file initializer sets its flag
// before it has built the properties, and the loop in it gives the lock up to the other workers
// every slice, so a worker that finds the flag set must wait for the initializer instead of
// reading a property that is not built yet.
const LIBRARY_FILE_INITIALIZER_SOURCE: &str = r#"
package lib

val table: IntArray = build()

private fun build(): IntArray {
    val values = IntArray(64)
    var sum = 0
    for (i in 0 until 60_000_000) {
        sum += i
        values[i and 63] = sum
    }
    for (i in 0 until 64) values[i] = i + 1
    return values
}

fun first(): Int = table[0]
"#;

const LIBRARY_FILE_INITIALIZER_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)
import kotlin.native.concurrent.*
import kotlin.concurrent.AtomicInt
import lib.*

val results = Array(4) { AtomicInt(-9) }

fun main() {
    val workers = Array(4) { Worker.start() }
    for (i in 0 until 4) workers[i].executeAfter(0L) { results[i].value = first() }
    for (worker in workers) worker.requestTermination().result
    println(results.map { it.value })
}
"#;

#[test]
fn workers_that_read_a_library_property_wait_for_its_file_initializer() {
    let Some(libraries) = platform_library_arguments() else {
        eprintln!("skipping: no Kotlin/Native distribution with platform libraries");
        return;
    };
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let source = work.join("Lib.kt");
    std::fs::write(&source, LIBRARY_FILE_INITIALIZER_SOURCE).expect("write the library");
    let library = common::kotlinc_native_library(&[&source], &[], &work.join("lib"));
    let expected = "[1, 1, 1, 1]\n";
    let reference =
        common::kotlinc_native_program_against(&[&library], LIBRARY_FILE_INITIALIZER_PROGRAM);
    assert_eq!(reference, expected, "kotlinc-native");
    let library = library.to_string_lossy().into_owned();
    for extra in [&[][..], &["-Xnative-parallel"][..]] {
        let mut arguments: Vec<&str> = vec!["-target", "linux_x64"];
        arguments.extend(libraries.iter().map(String::as_str));
        arguments.extend(["-l", library.as_str()]);
        arguments.extend_from_slice(extra);
        let Some(output) = run(LIBRARY_FILE_INITIALIZER_PROGRAM, &arguments) else {
            eprintln!("skipping: no linkable linux_x64 host");
            return;
        };
        assert_eq!(output, expected, "krusty {extra:?}");
    }
}

// PLATFORM-SPECIFIC: `Worker` and the POSIX calls exist only on Native. A thread that waited for an
// initializer that then fails reads the state again, so it gets the failure any later reader gets.
const FAILING_INITIALIZER_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker
import kotlinx.cinterop.*
import platform.posix.*

val started = AtomicInt(0)
val finished = AtomicInt(0)
var workerAnswer = ""

object Slow {
    var ready = 0
    init {
        started.value = 1
        val fd = open("/dev/null", O_WRONLY)
        val buf = nativeHeap.allocArray<ByteVar>(1)
        for (i in 0 until 200_000) write(fd, buf, 1u)
        close(fd)
        throw IllegalStateException("boom")
    }
}

fun touch(): String = try {
    Slow.ready.toString()
} catch (e: Throwable) {
    e::class.simpleName ?: "?"
}

fun main() {
    val main = Worker.current
    val worker = Worker.start()
    worker.executeAfter(0) {
        workerAnswer = touch()
        finished.value = 1
        main.executeAfter(0) {}
    }
    while (started.value == 0) main.park(100, true)
    val mine = touch()
    while (finished.value == 0) main.park(1_000_000, true)
    worker.requestTermination(true)
    println(listOf(workerAnswer, mine).joinToString(","))
}
"#;

#[test]
fn a_thread_that_waited_for_an_initializer_that_fails_gets_the_failure() {
    expect_the_same_as_kotlinc_native(
        FAILING_INITIALIZER_PROGRAM,
        &[&[][..], &["-Xnative-parallel"][..]],
        "ExceptionInInitializerError,NoClassDefFoundError\n",
    );
}

// A chain of objects that each read the next one is valid at any depth: nothing limits how many
// initializers a thread is inside.
const NESTED_INITIALIZERS_PROGRAM: &str = r#"
fun main() { println(O0.value) }
object O0 { val value = O1.value + 1 }
object O1 { val value = O2.value + 1 }
object O2 { val value = O3.value + 1 }
object O3 { val value = O4.value + 1 }
object O4 { val value = O5.value + 1 }
object O5 { val value = O6.value + 1 }
object O6 { val value = O7.value + 1 }
object O7 { val value = O8.value + 1 }
object O8 { val value = O9.value + 1 }
object O9 { val value = O10.value + 1 }
object O10 { val value = O11.value + 1 }
object O11 { val value = O12.value + 1 }
object O12 { val value = O13.value + 1 }
object O13 { val value = O14.value + 1 }
object O14 { val value = O15.value + 1 }
object O15 { val value = O16.value + 1 }
object O16 { val value = O17.value + 1 }
object O17 { val value = O18.value + 1 }
object O18 { val value = O19.value + 1 }
object O19 { val value = O20.value + 1 }
object O20 { val value = O21.value + 1 }
object O21 { val value = O22.value + 1 }
object O22 { val value = O23.value + 1 }
object O23 { val value = O24.value + 1 }
object O24 { val value = O25.value + 1 }
object O25 { val value = O26.value + 1 }
object O26 { val value = O27.value + 1 }
object O27 { val value = O28.value + 1 }
object O28 { val value = O29.value + 1 }
object O29 { val value = O30.value + 1 }
object O30 { val value = O31.value + 1 }
object O31 { val value = O32.value + 1 }
object O32 { val value = O33.value + 1 }
object O33 { val value = O34.value + 1 }
object O34 { val value = O35.value + 1 }
object O35 { val value = O36.value + 1 }
object O36 { val value = O37.value + 1 }
object O37 { val value = O38.value + 1 }
object O38 { val value = O39.value + 1 }
object O39 { val value = 39 }
"#;

#[test]
fn forty_nested_initializers_run() {
    expect_the_same_as_kotlinc_native(
        NESTED_INITIALIZERS_PROGRAM,
        &[&[][..], &["-Xnative-parallel"][..]],
        "78\n",
    );
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. A call of a method the runtime implements (a
// map's `equals`, a list's iterator) is a virtual call, which takes no lock back around it, and the
// method allocates.
const RUNTIME_METHODS_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

data class Key(val name: String, val index: Int)

fun virtualCalls(n: Int): Int {
    var hits = 0
    for (i in 0 until n) {
        val a = mapOf(Key("k$i", i) to "v$i", Key("x", 0) to "y")
        val b = mapOf(Key("k$i", i) to "v$i", Key("x", 0) to "y")
        if (a == b && a.hashCode() == b.hashCode()) hits++
        val set: Set<Key> = setOf(Key("s", i), Key("t", i))
        if (Key("t", i) in set) hits++
        val items: Iterable<Int> = listOf(i, i + 1)
        for (item in items) hits += item and 1
        hits += a.toString().length and 1
        if (i % 1000 == 0) {
            val spent = items.iterator()
            spent.next()
            spent.next()
            try {
                spent.next()
            } catch (e: NoSuchElementException) {
                hits++
            }
        }
    }
    return hits
}

fun main() {
    println(virtualCalls(20_000))
    val workers = Array(4) { Worker.start() }
    val futures = workers.map { it.execute(TransferMode.SAFE, { 100_000 }) { n -> virtualCalls(n) } }
    println(virtualCalls(100_000))
    println(futures.map { it.result })
    workers.forEach { it.requestTermination().result }
}
"#;

#[test]
fn runtime_methods_called_virtually_allocate_while_workers_run() {
    expect_the_same_as_kotlinc_native(
        RUNTIME_METHODS_PROGRAM,
        &[&[][..], &["-Xnative-parallel"][..]],
        "69110\n309190\n[309190, 309190, 309190, 309190]\n",
    );
}

/// Four workers that reach each of `count` objects, enums and companions at the same moment. Each
/// initializer counts itself, and the program prints how many ran and how many declarations two
/// workers saw as different instances.
fn simultaneous_first_use_program(count: usize) -> String {
    let mut declarations = String::new();
    let mut branches = String::new();
    for i in 0..count {
        declarations.push_str(&format!(
            "object O{i} {{ val value = work() }}\n\
             enum class E{i} {{ A; val value = work() }}\n\
             class C{i} {{ companion object {{ val value = work() }} }}\n"
        ));
        let first = 3 * i;
        branches.push_str(&format!(
            "    {first} -> O{i}\n    {} -> E{i}.A\n    {} -> C{i}.Companion\n",
            first + 1,
            first + 2
        ));
    }
    let total = 3 * count;
    format!(
        r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)
import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.*

val built = AtomicInt(0)
val arrived = AtomicInt(0)

fun work(): Int {{
    var x = 0
    for (i in 0 until 200_000) x = x * 31 + i
    built.incrementAndGet()
    return x
}}

{declarations}
fun touch(i: Int): Any = when (i) {{
{branches}    else -> Unit
}}

fun main() {{
    val workers = Array(4) {{ Worker.start() }}
    val futures = workers.map {{ worker ->
        worker.execute(TransferMode.SAFE, {{ 4 }}) {{ count ->
            val seen = Array<Any?>({total}) {{ null }}
            for (i in 0 until {total}) {{
                arrived.incrementAndGet()
                while (arrived.value < count * (i + 1)) {{}}
                seen[i] = touch(i)
            }}
            seen
        }}
    }}
    val results = futures.map {{ it.result }}
    workers.forEach {{ it.requestTermination().result }}
    println(built.value)
    println((0 until {total}).count {{ i -> results.any {{ it[i] !== results[0][i] }} }})
}}
"#
    )
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native.
#[test]
fn an_initializer_runs_once_when_workers_reach_it_together() {
    expect_the_same_as_kotlinc_native(
        &simultaneous_first_use_program(16),
        &[&[][..], &["-Xnative-parallel"][..]],
        "48\n0\n",
    );
}

// PLATFORM-SPECIFIC: `Worker.execute` is Kotlin/Native's own, a call its compiler realizes. The
// expected output is what kotlinc-native prints for the same program.
const WORKER_EXECUTE_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

fun spin(n: Int): Long { var x = 1L; for (i in 0 until n) x = x * 6364136223846793005L + 1442695040888963407L; return x }

class Box(val values: IntArray)

@Suppress("RETURN_VALUE_NOT_USED")
fun main() {
    val workers = Array(3) { Worker.start() }
    val futures = workers.mapIndexed { i, w -> w.execute(TransferMode.SAFE, { 1000 * (i + 1) }) { n -> spin(n) } }
    var s = 0L
    for (f in futures) s = s xor f.result
    println("spin=$s")
    val boxed = workers[0].execute(TransferMode.SAFE, { Box(IntArray(4) { it * 3 }) }) { b -> b.values.sum() }
    println("sum=${boxed.result}")
    val text = workers[1].execute(TransferMode.SAFE, { "ab" }) { it + it }
    println("text=${text.result}")
    val later = workers[2].execute(TransferMode.SAFE, { 7 }) { it * 6 }
    println("state=${later.state in listOf(FutureState.SCHEDULED, FutureState.COMPUTED)} value=${later.result}")
    try {
        workers[0].execute(TransferMode.SAFE, { error("producer failed") }) { _: Nothing -> 1 }
    } catch (e: IllegalStateException) {
        println("caught=${e.message}")
    }
    workers.forEach { it.requestTermination().result }
}
"#;

#[test]
fn worker_execute_runs_the_producer_here_and_the_job_on_the_worker() {
    let Some(output) = run(WORKER_EXECUTE_PROGRAM, &["-target", "linux_x64"]) else {
        eprintln!("skipping: no Kotlin/Native distribution or linkable linux_x64 host");
        return;
    };
    assert_eq!(
        output,
        "spin=1668494255365508609\nsum=18\ntext=abab\nstate=true value=42\ncaught=producer failed\n"
    );
    let parallel = run(
        WORKER_EXECUTE_PROGRAM,
        &["-target", "linux_x64", "-Xnative-parallel"],
    )
    .expect("the same host");
    assert_eq!(parallel, output);
}

// PLATFORM-SPECIFIC: how a `Worker.execute` job that throws or is dropped answers its future is
// Kotlin/Native's own. The expected output is what kotlinc-native prints for the same program.
const WORKER_EXECUTE_OUTCOMES_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.*

fun pause() { Worker.current.park(200_000) }

@Suppress("RETURN_VALUE_NOT_USED")
fun main() {
    setUnhandledExceptionHook { println("hook: ${it.message}") }
    val w = Worker.start(errorReporting = false)
    val f = w.execute(TransferMode.SAFE, { 1 }) { n -> if (n == 1) error("job failed"); n }
    val g = w.execute(TransferMode.SAFE, { 2 }) { it }
    println(g.result)
    println(f.state)
    try { println(f.result) } catch (e: Throwable) { println("${e::class.simpleName}: ${e.message}") }
    println(f.state)
    val slow = w.execute(TransferMode.SAFE, { 1 }) { n -> pause(); if (n == 1) error("late"); n }
    try { println(slow.result) } catch (e: Throwable) { println("${e::class.simpleName}: ${e.message}") }
    println(slow.state)
    // A job that is still running while main asks the worker to end and queues behind it. It waits
    // on a flag: a `park` would return as soon as the termination job arrived.
    val started = AtomicInt(0)
    val release = AtomicInt(0)
    w.execute(TransferMode.SAFE, { started to release }) { (running, go) ->
        running.value = 1
        while (go.value == 0) {}
    }
    while (started.value == 0) {}
    val stop = w.requestTermination(false)
    val queued = w.execute(TransferMode.SAFE, { 1 }) { it }
    release.value = 1
    stop.result
    println(queued.state)
    try { println(queued.result) } catch (e: Throwable) { println("${e::class.simpleName}: ${e.message}") }
    println(queued.state)
    val reporting = Worker.start()
    val reported = reporting.execute(TransferMode.SAFE, { 1 }) { n -> if (n == 1) error("reported"); n }
    reporting.execute(TransferMode.SAFE, { 1 }) { it }.result
    println(reported.state)
    println("end")
}
"#;

#[test]
fn a_failed_or_dropped_execute_job_is_recorded_in_its_future() {
    let expected = "2\nTHROWN\nIllegalStateException: null\nTHROWN\n\
                    IllegalStateException: null\nTHROWN\n\
                    CANCELLED\nIllegalStateException: Future is cancelled\nINVALID\n\
                    THROWN\nend\n";
    for arguments in [
        &["-target", "linux_x64"][..],
        &["-target", "linux_x64", "-Xnative-parallel"][..],
    ] {
        let Some(output) = run(WORKER_EXECUTE_OUTCOMES_PROGRAM, arguments) else {
            eprintln!("skipping: no Kotlin/Native distribution or linkable linux_x64 host");
            return;
        };
        assert_eq!(output, expected, "{arguments:?}");
    }
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. Each worker runs a loop of scalar arithmetic,
// which runs in an unlocked window under `-Xnative-parallel`, while the main thread allocates
// until the collector has run many times; every result must still be what the loop computes alone.
const WINDOW_LOOP_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

fun spin(n: Int, seed: Long): Long {
    var x = seed
    for (i in 0 until n) {
        x = x * 6364136223846793005L + 1442695040888963407L
        if (x % 7L == 3L) x += i
    }
    return x
}

// Assigning a scalar to an `Any` variable boxes it, which allocates: this loop must keep the lock.
fun boxedLoop(n: Int): Int {
    var last: Any = 0
    var i = 0
    while (i < n) { last = i; i++ }
    return last as Int
}

class Node(val value: Int, val next: Node?)

fun main() {
    val workers = Array(3) { Worker.start() }
    val futures = Array(3) { i ->
        workers[i].execute(TransferMode.SAFE, { i + 1 }) { seed -> spin(60_000_000, seed.toLong()) + boxedLoop(3_000_000) }
    }
    var kept: Node? = null
    var total = 0L
    for (round in 0 until 400) {
        var list: Node? = null
        for (i in 0 until 2_000) list = Node(i, list)
        var sum = 0L
        var node = list
        while (node != null) { sum += node.value; node = node.next }
        total += sum
        if (round % 100 == 0) kept = list
    }
    println("alloc=$total kept=${kept != null}")
    for (i in 0 until 3) println(futures[i].result == spin(60_000_000, (i + 1).toLong()) + boxedLoop(3_000_000))
    workers.forEach { it.requestTermination().result }
}
"#;

#[test]
fn loops_of_scalar_arithmetic_run_in_windows_while_another_thread_allocates_and_collects() {
    let Some(plain) = run(WINDOW_LOOP_PROGRAM, &["-target", "linux_x64"]) else {
        eprintln!("skipping: no Kotlin/Native distribution or linkable linux_x64 host");
        return;
    };
    let parallel = run(
        WINDOW_LOOP_PROGRAM,
        &["-target", "linux_x64", "-Xnative-parallel"],
    )
    .expect("the same host");
    assert_eq!(parallel, plain);
    assert_eq!(plain, "alloc=799600000 kept=true\ntrue\ntrue\ntrue\n");
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. Each worker sums a primitive array in loops
// that run in an unlocked window under `-Xnative-parallel` while the main thread allocates and
// collects. One loop runs past the array's end: its exception must be raised with the lock held
// again, caught in the worker, and the worker must go on allocating afterwards.
const ARRAY_LOOP_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

fun scan(a: IntArray, rounds: Int): Long {
    var sum = 0L
    var r = 0
    while (r < rounds) {
        var i = 0
        while (i < a.size) { sum += a[i] * (r and 3); i++ }
        r++
    }
    return sum
}

fun overrun(a: IntArray): Int {
    var i = 0
    var s = 0
    while (i <= a.size) { s += a[i]; i++ }
    return s
}

class Node(val value: Int, val next: Node?)

fun work(base: Int): Long {
    val a = IntArray(1000) { it }
    val caught = try { overrun(a); 0L } catch (e: IndexOutOfBoundsException) { 1L }
    var kept: Node? = null
    for (i in 0 until 1000) kept = Node(i, kept)
    return scan(a, 20_000) + caught + (if (kept != null) 0L else base.toLong())
}

fun main() {
    val workers = Array(3) { Worker.start() }
    val futures = Array(3) { i -> workers[i].execute(TransferMode.SAFE, { i }) { base -> work(base) } }
    var total = 0L
    for (round in 0 until 400) {
        var list: Node? = null
        for (i in 0 until 2_000) list = Node(i, list)
        var node = list
        while (node != null) { total += node.value; node = node.next }
    }
    println("alloc=$total")
    for (i in 0 until 3) println(futures[i].result)
    workers.forEach { it.requestTermination().result }
}
"#;

#[test]
fn loops_reading_primitive_arrays_run_in_windows_and_raise_their_exceptions_with_the_lock() {
    let Some(plain) = run(ARRAY_LOOP_PROGRAM, &["-target", "linux_x64"]) else {
        eprintln!("skipping: no Kotlin/Native distribution or linkable linux_x64 host");
        return;
    };
    let parallel = run(
        ARRAY_LOOP_PROGRAM,
        &["-target", "linux_x64", "-Xnative-parallel"],
    )
    .expect("the same host");
    assert_eq!(parallel, plain);
    assert_eq!(
        plain,
        "alloc=799600000\n14985000001\n14985000001\n14985000001\n"
    );
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. N workers each run the same arithmetic loop:
// without the switch they take N times as long as one; with it, on a host with the cores, they
// take about as long as one.
const SCALING_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

fun spin(n: Int): Long {
    var x = 1L
    for (i in 0 until n) x = x * 6364136223846793005L + 1442695040888963407L
    return x
}

fun main(args: Array<String>) {
    val count = args[0].toInt()
    val workers = Array(count) { Worker.start() }
    val futures = workers.map { worker -> worker.execute(TransferMode.SAFE, { 300_000_000 }) { n -> spin(n) } }
    var folded = 0L
    for (future in futures) folded = folded xor future.result
    println(folded)
    workers.forEach { it.requestTermination().result }
}
"#;

/// The best of five runs: other tests share the machine, and a run that one of them slowed says
/// nothing about whether the workers overlap.
/// Several workers throw, catch, initialize and allocate while others collect without pause. An
/// exception that escapes a job is in flight while the job's thread takes the lock back, so it has
/// to be a root there, and everything else a thread holds has to survive the same collections.
#[test]
fn workers_keep_what_they_hold_while_other_workers_collect() {
    expect_the_same_as_kotlinc_native(
        r##"@file:OptIn(
    kotlin.native.runtime.NativeRuntimeApi::class,
    kotlin.native.concurrent.ObsoleteWorkersApi::class,
    kotlin.experimental.ExperimentalNativeApi::class,
)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.TransferMode
import kotlin.native.concurrent.Worker
import kotlin.native.runtime.GC

class Failure(val payload: String) : RuntimeException(payload)

class Node(val text: String, val next: Node?)

object Names {
    val all = Array(64) { "name-$it" }
}

val matched = AtomicInt(0)
val mismatched = AtomicInt(0)

fun chain(seed: Int): Node {
    var head: Node? = null
    for (i in 0 until 40) head = Node("node-$seed-$i", head)
    return head!!
}

fun intact(node: Node, seed: Int): Boolean {
    var at: Node? = node
    var i = 39
    while (at != null) {
        if (at.text != "node-$seed-$i") return false
        at = at.next
        i--
    }
    return i == -1
}

fun raise(seed: Int): Int = throw Failure("job-$seed")

fun catches(seed: Int): Int {
    var sum = 0
    for (round in 0 until 40) {
        val kept = chain(round)
        try {
            raise(seed * 100 + round)
        } catch (e: Failure) {
            if (e.payload == "job-${seed * 100 + round}") sum++
        } finally {
            if (Names.all[round % 64] == "name-${round % 64}") sum++
        }
        if (round % 7 == 0) GC.collect()
        if (intact(kept, round)) sum++
    }
    return sum
}

fun main() {
    setUnhandledExceptionHook { e ->
        chain(1)
        GC.collect()
        chain(2)
        if (e.message?.startsWith("job-") == true && (e as Failure).payload == e.message) {
            matched.incrementAndGet()
        } else {
            mismatched.incrementAndGet()
        }
    }
    val collectors = List(2) { Worker.start() }
    val throwers = List(4) { Worker.start() }
    val collecting = collectors.map { worker ->
        worker.execute(TransferMode.SAFE, { 0 }) { _ ->
            var done = 0
            for (i in 0 until 400) {
                val kept = chain(i)
                GC.collect()
                if (intact(kept, i)) done++
            }
            done
        }
    }
    for (i in 0 until 100) {
        for ((w, worker) in throwers.withIndex()) {
            val seed = i * 4 + w
            worker.executeAfter(0L) {
                chain(seed)
                raise(seed)
            }
        }
    }
    val results = List(40) { i ->
        throwers[i % 4].execute(TransferMode.SAFE, { i }) { seed ->
            val kept = chain(seed)
            val caught = catches(seed)
            if (intact(kept, seed)) Pair("result-$seed", caught) else Pair("broken", 0)
        }
    }
    var good = 0
    for ((i, future) in results.withIndex()) {
        val (name, caught) = future.result
        if (name == "result-$i" && caught == 120) good++
    }
    val collected = collecting.sumOf { it.result }
    for (worker in throwers + collectors) worker.requestTermination().result
    println("results $good collected $collected matched ${matched.value} mismatched ${mismatched.value}")
}
"##,
        &[&[], &["-Xnative-parallel"]],
        "results 40 collected 800 matched 400 mismatched 0\n",
    );
}

/// An exception that leaves a `staticCFunction` ends the process with Kotlin/Native's report, with
/// and without the switch: it is read from the slot of the thread that raised it.
#[test]
fn an_exception_that_leaves_a_callback_is_reported_under_the_parallel_switch() {
    let Some(libraries) = platform_library_arguments() else {
        eprintln!("skipping: no Kotlin/Native distribution with platform libraries");
        return;
    };
    for extra in [&[][..], &["-Xnative-parallel"]] {
        let mut arguments: Vec<&str> = vec!["-target", "linux_x64"];
        arguments.extend(libraries.iter().map(String::as_str));
        arguments.extend_from_slice(extra);
        let Some(program) = compile(
            r##"@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import kotlinx.cinterop.*
import platform.posix.*

fun main() {
    val values = intArrayOf(3, 1, 2)
    values.usePinned {
        qsort(it.addressOf(0), 3u, 4u, staticCFunction { _: COpaquePointer?, _: COpaquePointer? ->
            val leaked: Int = error("leaked")
            leaked
        })
    }
    println("not reached")
}
"##,
            &arguments,
        ) else {
            eprintln!("skipping: no linkable linux_x64 host");
            return;
        };
        let run = std::process::Command::new(program)
            .output()
            .expect("run the program");
        assert_eq!(
            (
                run.status.code(),
                String::from_utf8_lossy(&run.stderr).as_ref()
            ),
            (
                Some(134),
                "Uncaught Kotlin exception: kotlin.IllegalStateException: leaked\n"
            ),
            "krusty {extra:?}"
        );
    }
}

/// An exception that escapes `main` is held by nothing but the thread's exception slot until it is
/// reported, while `main`'s window closes and other threads collect.
#[test]
fn an_exception_that_leaves_main_is_reported_while_workers_collect() {
    let Some(libraries) = platform_library_arguments() else {
        eprintln!("skipping: no Kotlin/Native distribution with platform libraries");
        return;
    };
    let mut arguments: Vec<&str> = vec!["-target", "linux_x64", "-Xnative-parallel"];
    arguments.extend(libraries.iter().map(String::as_str));
    let Some(program) = compile(
        r##"@file:OptIn(
    kotlin.native.runtime.NativeRuntimeApi::class,
    kotlin.native.concurrent.ObsoleteWorkersApi::class,
)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.TransferMode
import kotlin.native.concurrent.Worker
import kotlin.native.runtime.GC

val collecting = AtomicInt(0)

class Node(val text: String, val next: Node?)

fun chain(): Node {
    var head: Node? = null
    for (i in 0 until 200) head = Node("node-$i", head)
    return head!!
}

fun raise(depth: Int): Int {
    if (depth > 0) return raise(depth - 1) + 1
    val marker = "escaped"
    throw IllegalStateException("$marker from main")
}

fun main() {
    val collectors = List(3) { Worker.start() }
    for (worker in collectors) {
        worker.execute(TransferMode.SAFE, { 0 }) { _ ->
            collecting.incrementAndGet()
            while (true) {
                chain()
                GC.collect()
            }
        }
    }
    while (collecting.value < 3) {}
    println(raise(64))
}
"##,
        &arguments,
    ) else {
        eprintln!("skipping: no linkable linux_x64 host");
        return;
    };
    for _ in 0..20 {
        let run = std::process::Command::new(&program)
            .output()
            .expect("run the program");
        assert_eq!(
            (
                run.status.code(),
                String::from_utf8_lossy(&run.stderr).as_ref()
            ),
            (
                Some(134),
                "Exception in thread \"main\" kotlin.IllegalStateException: escaped from main\n"
            )
        );
    }
}

fn seconds_for(program: &Path, workers: usize) -> f64 {
    (0..5)
        .map(|_| {
            let start = std::time::Instant::now();
            let run = std::process::Command::new(program)
                .arg(workers.to_string())
                .output()
                .expect("run the program");
            assert!(
                run.status.success(),
                "{}",
                String::from_utf8_lossy(&run.stderr)
            );
            start.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn workers_running_arithmetic_loops_scale_with_cores_under_the_parallel_switch() {
    assert_scales_with_cores(SCALING_PROGRAM);
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. The same, for loops that read a primitive
// array.
const ARRAY_SCALING_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

fun scan(n: Int): Long {
    val a = IntArray(1024) { it * 31 }
    var sum = 0L
    var r = 0
    while (r < n) {
        var i = 0
        while (i < a.size) { sum += a[i] xor r; i++ }
        r++
    }
    return sum
}

fun main(args: Array<String>) {
    val count = args[0].toInt()
    val workers = Array(count) { Worker.start() }
    val futures = workers.map { worker -> worker.execute(TransferMode.SAFE, { 300_000 }) { n -> scan(n) } }
    var folded = 0L
    for (future in futures) folded = folded xor future.result
    println(folded)
    workers.forEach { it.requestTermination().result }
}
"#;

#[test]
fn workers_reading_arrays_in_loops_scale_with_cores_under_the_parallel_switch() {
    assert_scales_with_cores(ARRAY_SCALING_PROGRAM);
}

// PLATFORM-SPECIFIC: `Worker` exists only on Native. Each job first catches what a failing
// initializer and a raising comparator throw, both through runtime calls made with the lock.
const RAISING_SCALING_PROGRAM: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.*

object Broken {
    val value: Int = error("broken")
}

fun caught(): Int {
    var count = 0
    try {
        Broken.value
    } catch (e: Throwable) {
        count++
    }
    try {
        mutableListOf(2, 1).sortWith(Comparator { _, _ -> error("unordered") })
    } catch (e: IllegalStateException) {
        count++
    }
    return count
}

fun scan(n: Int): Long {
    val a = IntArray(1024) { it * 31 }
    var sum = caught().toLong()
    var r = 0
    while (r < n) {
        var i = 0
        while (i < a.size) { sum += a[i] xor r; i++ }
        r++
    }
    return sum
}

fun main(args: Array<String>) {
    val count = args[0].toInt()
    val workers = Array(count) { Worker.start() }
    val futures = workers.map { worker -> worker.execute(TransferMode.SAFE, { 300_000 }) { n -> scan(n) } }
    var folded = 0L
    for (future in futures) folded = folded xor future.result
    println(folded)
    workers.forEach { it.requestTermination().result }
}
"#;

#[test]
fn workers_that_caught_exceptions_from_runtime_calls_still_scale_with_cores() {
    assert_scales_with_cores(RAISING_SCALING_PROGRAM);
}

/// Timing tests take turns: one running beside another measures the other's load.
static TIMED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn assert_scales_with_cores(source: &str) {
    let _turn = TIMED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    if cores < 4 {
        eprintln!("skipping: fewer than four cores");
        return;
    }
    let Some(target) = krusty_native::NativeTarget::host() else {
        return;
    };
    if !krusty_native::can_link(target) || target.konan_name() != Some("linux_x64") {
        return;
    }
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none_or(|root| root.is_empty()) {
        return;
    }
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let path = work.join("Program.kt");
    std::fs::write(&path, source).expect("write the program");
    let compile = |name: &str, extra: &[&str]| {
        let output = std::process::Command::new(common::krusty_binary())
            .arg("kotlinc-native")
            .args(["-target", "linux_x64"])
            .args(extra)
            .arg(&path)
            .arg("-o")
            .arg(work.join(name))
            .output()
            .expect("run krusty kotlinc-native");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        work.join(format!("{name}.kexe"))
    };
    let parallel = compile("parallel", &["-Xnative-parallel"]);
    let one = seconds_for(&parallel, 1);
    let four = seconds_for(&parallel, 4);
    assert!(
        four < one * 2.0,
        "four workers took {four:.2}s, one took {one:.2}s: the loops did not run side by side"
    );
    let plain = compile("plain", &[]);
    assert!(
        seconds_for(&plain, 4) > four * 1.5,
        "without the switch four workers must still take longer than with it"
    );
}

//! Safepoint polls and the fair mutator lock: a thread that loops in Kotlin gives the lock to one
//! that has waited, and an initializer that publishes state before it is built keeps it.

use super::{host, Lane, NativeLane, Outcome};

/// A singleton is published before its initializer finishes, so a thread that loops inside the
/// initializer must keep the lock: a thread that reads the object meanwhile sees it complete.
#[test]
fn native_a_loop_in_a_singleton_initializer_does_not_expose_a_half_built_object() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

object Slow {
    var total = 0L
    var ready = 0
    init {
        var i = 0L
        while (i < 400_000_000L) { total += i and 3L; i++ }
        ready = 42
    }
}

fun box(): String {
    val worker = Worker.start()
    worker.executeAfter(0) { Slow.ready }
    // The worker holds the lock inside the initializer; this thread waits for it.
    Worker.current.park(5_000, false)
    val seen = Slow.ready
    worker.requestTermination(true)
    return if (seen == 42) "OK" else "saw a half-built object: $seen"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeSingletonInitializerLoop",
        &[(
            "nativeSingletonInitializerLoop.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeSingletonInitializerLoop");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; kotlinc-native runs threads in parallel and prints `OK`. Here threads take turns on one
/// lock, and a thread that loops in Kotlin without blocking must still give the lock to one that has
/// waited for it: the worker spins until the main thread, which can only run once the worker lets
/// it, sets the flag.
#[test]
fn native_a_thread_that_loops_in_kotlin_gives_the_lock_to_a_waiting_thread() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.Volatile
import kotlin.native.concurrent.Worker

@Volatile var stop = false

fun box(): String {
    val main = Worker.current
    val worker = Worker.start()
    var done = false
    var spun = 0L
    worker.executeAfter(0) {
        while (!stop) { spun++ }
        done = true
        main.executeAfter(0) {}
    }
    // Parking gives up the lock; the worker takes it and loops without ever blocking.
    main.park(20_000, false)
    // Taking the lock back means waiting for the worker's loop to hand it over.
    stop = true
    if (!main.park(5_000_000, true)) return "the worker never finished"
    if (!done) return "not done"
    if (spun <= 0L) return "the worker never ran"
    worker.requestTermination(true)
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeLoopGivesUpTheLock",
        &[(
            "nativeLoopGivesUpTheLock.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeLoopGivesUpTheLock");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; kotlinc-native runs the threads in parallel and prints `OK`. Several threads wait for the
/// lock while the holder loops in Kotlin until all of them have run, so some waiter must always be
/// timing its wait and ask the holder to hand the lock over, also when the one that did gives up its
/// claim just as another waiter goes to sleep. The interleaving that loses the claim depends on
/// scheduling, so this test shows the rule rather than pinning one interleaving: without the
/// retry of the claim, a run that hits it never ends.
#[test]
fn native_a_loop_in_kotlin_hands_the_lock_over_to_every_one_of_several_waiting_threads() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker

val ran = AtomicInt(0)
val waiters = 6

fun box(): String {
    val main = Worker.current
    val holder = Worker.start()
    val others = Array(waiters) { Worker.start() }
    var spun = 0L
    holder.executeAfter(0) {
        // Never blocks: it ends only when every waiter has been given the lock to run.
        while (ran.value < waiters) { spun++ }
        main.executeAfter(0) {}
    }
    // The holder takes the lock and loops; the waiters queue up behind it.
    main.park(20_000, false)
    for (worker in others) worker.executeAfter(0) { ran.incrementAndGet() }
    if (!main.park(20_000_000, true)) return "the holder was never asked to hand the lock over"
    if (ran.value != waiters) return "only ${ran.value} of $waiters waiters ran"
    holder.requestTermination(true)
    for (worker in others) worker.requestTermination(true)
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeLoopHandsOverToEveryWaiter",
        &[(
            "nativeLoopHandsOverToEveryWaiter.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeLoopHandsOverToEveryWaiter");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; kotlinc-native prints `OK`. Threads that allocate in loops hand the lock to each other
/// every time slice, so a collection finds each thread parked in a safepoint, with its references in
/// registers and on its stack: every thread must compute what it computes alone.
#[test]
fn native_threads_that_allocate_while_taking_turns_keep_everything_they_reach() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.concurrent.Worker

class Node(val value: Int, val next: Node?)

fun work(seed: Int): Long {
    var sum = 0L
    for (round in 0 until 120) {
        var head: Node? = null
        for (i in 0 until 20000) head = Node(i + seed, head)
        var n = head
        while (n != null) { sum += n.value; n = n.next }
        val map = HashMap<Int, String>()
        for (i in 0 until 2000) map[i] = "v" + (i + seed)
        for (i in 0 until 2000) sum += map[i]!!.length
    }
    return sum
}

class Slot { var result = 0L; var done = false }

fun box(): String {
    val main = Worker.current
    val count = 3
    val expected = LongArray(count) { work(it) }
    val slots = Array(count) { Slot() }
    val workers = Array(count) { Worker.start() }
    for (i in 0 until count) workers[i].executeAfter(0) {
        slots[i].result = work(i)
        slots[i].done = true
        main.executeAfter(0) {}
    }
    val mine = work(100)
    if (mine != work(100)) return "the main thread computed two answers"
    while (!slots.all { it.done }) {
        if (!main.park(30_000_000, true)) return "a worker never finished"
    }
    for (i in 0 until count) if (slots[i].result != expected[i]) return "worker " + i + " computed " + slots[i].result + ", alone " + expected[i]
    for (worker in workers) worker.requestTermination(true)
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeThreadsTakeTurnsAllocating",
        &[(
            "nativeThreadsTakeTurnsAllocating.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeThreadsTakeTurnsAllocating");
}

/// Run `sources` (the first is the entry) and expect `OK`.
fn expect_ok(stem: &str, sources: &[(&str, &str)]) {
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let files: Vec<(String, String)> = sources
        .iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect();
    let outcome = lane.compile_and_run(&std::env::temp_dir(), stem, &files, sources[0].1);
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// PLATFORM-SPECIFIC: `Worker` exists only on Native. A file's top-level properties are set while
/// its initializer runs, with the flag already saying it is under way, so a thread that loops there
/// must keep the lock: a thread that reads a property of that file meanwhile sees it set.
#[test]
fn native_a_loop_in_a_top_level_initializer_does_not_expose_unset_properties() {
    const MAIN: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

fun box(): String {
    val worker = Worker.start()
    worker.executeAfter(0) { readyFlag() }
    Worker.current.park(5_000, false)
    val seen = readyFlag()
    worker.requestTermination(true)
    return if (seen == 42) "OK" else "saw an unset property: $seen"
}
"#;
    const DATA: &str = r#"
val total: Long = run {
    var sum = 0L
    var i = 0L
    while (i < 400_000_000L) { sum += i and 3L; i++ }
    sum
}
val ready: Int = 42

fun readyFlag(): Int = ready
"#;
    expect_ok(
        "nativeTopLevelInitializerLoop",
        &[("Main.kt", MAIN), ("Data.kt", DATA)],
    );
}

/// PLATFORM-SPECIFIC: `Worker` exists only on Native. An enum's entries are published as they are
/// built, so a thread that loops in an entry's constructor keeps the lock until the class is done.
#[test]
fn native_a_loop_in_an_enum_entry_does_not_expose_a_half_built_class() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

enum class Gate(val ready: Int) {
    Open(build()),
    Shut(42);
}

fun build(): Int {
    var sum = 0L
    var i = 0L
    while (i < 400_000_000L) { sum += i and 3L; i++ }
    return 42 + (sum - sum).toInt()
}

fun box(): String {
    val worker = Worker.start()
    worker.executeAfter(0) { Gate.Shut.ready }
    Worker.current.park(5_000, false)
    val seen = Gate.Shut.ready + Gate.Open.ready
    worker.requestTermination(true)
    return if (seen == 84) "OK" else "saw a half-built class: $seen"
}
"#;
    expect_ok("nativeEnumEntryLoop", &[("Main.kt", SOURCE)]);
}

/// PLATFORM-SPECIFIC: `Worker` exists only on Native. A companion whose statics throw leaves the
/// initializer, so the thread must give the lock back: a worker that has to run afterwards would
/// otherwise wait for ever.
#[test]
fn native_a_companion_whose_statics_throw_does_not_keep_the_lock() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

class Holder {
    companion object {
        val first = 1
    }
}

object Boom {
    val value: Int = if (first()) throw IllegalStateException("no") else 1
    private fun first() = true
}

fun box(): String {
    try {
        Boom.value
        return "no exception"
    } catch (e: Throwable) {
    }
    var ran = false
    val worker = Worker.start()
    worker.executeAfter(0) { ran = true }
    Worker.current.park(200_000, false)
    worker.requestTermination(true)
    return if (ran) "OK" else "the worker never ran"
}
"#;
    expect_ok("nativeStaticsThrowKeepNoLock", &[("Main.kt", SOURCE)]);
}

//! Allocation from per-thread chunk leases.

use super::{host, Lane, NativeLane, Outcome};

/// Once a second thread exists each thread allocates from chunks it leases. A collection returns
/// every lease, and a thread that ends returns its own, so objects allocated before, between and
/// after both keep their contents.
#[test]
fn native_leased_allocation_survives_collections_and_ended_threads() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.native.runtime.NativeRuntimeApi::class)

import kotlin.native.concurrent.Worker
import kotlin.native.runtime.GC

class Small(val n: Int)
class Wide(val a: Long, val b: Long, val c: Long, val d: Long, val e: Long)

fun churn(seed: Int): Long {
    val kept = ArrayList<Any>()
    var sum = 0L
    for (i in 0 until 40_000) {
        val small = Small(seed + i)
        val wide = Wide(i.toLong(), 1, 2, 3, 4)
        if (i % 7 == 0) { kept.add(small); kept.add(wide) }
        sum += small.n + wide.a
    }
    GC.collect()
    for (o in kept) { sum += if (o is Small) o.n.toLong() else (o as Wide).e }
    return sum
}

class Slot { var result = 0L; var done = false }

fun box(): String {
    val main = Worker.current
    val before = churn(1)
    val slots = Array(2) { Slot() }
    val workers = Array(2) { Worker.start() }
    for (i in 0 until 2) workers[i].executeAfter(0) {
        slots[i].result = churn(1)
        slots[i].done = true
        main.executeAfter(0) {}
    }
    val during = churn(1)
    while (!slots.all { it.done }) {
        if (!main.park(30_000_000, true)) return "a worker never finished"
    }
    for (worker in workers) worker.requestTermination(true)
    val after = churn(1)
    if (before != during) return "main changed: $before $during"
    if (slots.any { it.result != before }) return "a worker differs from $before"
    if (after != before) return "after the workers ended: $after $before"
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeLeasedAllocation",
        &[("nativeLeasedAllocation.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeLeasedAllocation");
}

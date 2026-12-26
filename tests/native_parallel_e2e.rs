//! Programs compiled with `-Xnative-parallel` behave as they do without it: the exception in
//! flight lives in each thread's own block instead of one global, and nothing else shows.

use std::path::Path;

use super::common;

/// Compile `source` with `krusty kotlinc-native` and the given extra arguments, run the program,
/// and return its standard output. `None` where Kotlin/Native or a linkable host is missing.
fn run(source: &str, arguments: &[&str]) -> Option<String> {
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
    Some(execute(&work.join("program.kexe")))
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

const THROWING_PROGRAM: &str = r#"
class Boom(val n: Int) : Exception("boom " + n)

fun deep(n: Int): Int {
    if (n == 0) throw Boom(7)
    return deep(n - 1) + 1
}

fun guarded(n: Int): String =
    try {
        deep(n).toString()
    } catch (e: Boom) {
        "caught " + e.n
    } finally {
        total += 1
    }

var total = 0

fun main() {
    println(guarded(3))
    println(guarded(50))
    var sum = 0
    for (i in 0 until 2000) {
        try {
            if (i % 3 == 0) throw Boom(i)
            sum += i
        } catch (e: Boom) {
            sum -= e.n
        }
    }
    println(sum)
    println(total)
    try {
        val list = listOf(1, 2, 3)
        println(list[5])
    } catch (e: IndexOutOfBoundsException) {
        println("index")
    }
    try {
        println(1 / (total - total))
    } catch (e: ArithmeticException) {
        println("arithmetic")
    }
}
"#;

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
    assert_eq!(
        plain,
        "caught 7\ncaught 7\n666334\n2\nindex\narithmetic\n"
    );
    assert_eq!(parallel, plain);
}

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

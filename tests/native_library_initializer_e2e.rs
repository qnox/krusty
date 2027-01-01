//! A library's file initializer runs to the end before another thread reads the properties it
//! builds.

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
    let mut arguments: Vec<&str> = vec!["-target", "linux_x64"];
    arguments.extend(libraries.iter().map(String::as_str));
    arguments.extend(["-l", library.as_str()]);
    let Some(output) = run(LIBRARY_FILE_INITIALIZER_PROGRAM, &arguments) else {
        eprintln!("skipping: no linkable linux_x64 host");
        return;
    };
    assert_eq!(output, expected, "krusty");
}

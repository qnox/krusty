//! A coroutine runtime without `SpillingKt.nullOutSpilledVariable`, as older stdlibs ship, leaves a
//! function to the emit-time state machine, which places its own suspension markers around a
//! suspension inside an inline lambda.

use std::path::{Path, PathBuf};

use super::common;

const SOURCE: &str = r#"
import kotlin.coroutines.*

suspend fun leaf(): String = "OK"
inline fun <R> applied(block: () -> R): R = block()
suspend fun work(): String = applied { leaf() }

fun box(): String {
    var result = "no result"
    val body: suspend () -> Unit = { result = work() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
"#;

/// `jar` without the class that declares the spill probe.
fn without_spill_probe(jar: &Path) -> PathBuf {
    let directory = common::scratch_dir().expect("a scratch directory");
    let stripped = directory.join("kotlin-stdlib.jar");
    let mut original = zip::ZipArchive::new(std::fs::File::open(jar).unwrap()).unwrap();
    let mut copy = zip::ZipWriter::new(std::fs::File::create(&stripped).unwrap());
    let mut removed = 0;
    for index in 0..original.len() {
        let entry = original.by_index_raw(index).unwrap();
        if entry.name().unwrap() == "kotlin/coroutines/jvm/internal/SpillingKt.class" {
            removed += 1;
        } else {
            copy.raw_copy_file(entry).unwrap();
        }
    }
    copy.finish().unwrap();
    assert_eq!(removed, 1, "the stdlib declares the probe once");
    stripped
}

#[test]
fn a_suspension_in_an_inline_lambda_compiles_and_runs() {
    let stdlib = without_spill_probe(&common::stdlib_jar());
    assert_eq!(
        common::compile_and_run_box(SOURCE, "Main", &[stdlib], Some(&common::jdk_modules()))
            .as_deref(),
        Some("OK")
    );
}

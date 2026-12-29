//! A generic result read at `Nothing?` follows each Kotlin/Wasm target's reference compiler.
//!
//! PLATFORM-SPECIFIC: kotlinc-wasm checks a generic declaration's result at the call and yields
//! `null` for an inlined body's `as T`, where the JVM and kotlinc-native pass the value through
//! both. One shared program cannot assert both, so this owning test runs the same program under
//! the exact Kotlin/Wasm reference compiler for each target and requires the product program to
//! observe what it observes.

use crate::box_lane::{Lane, Outcome};
use crate::kotlin_box_wasm_conformance::{focused_wasm_lane_available, WasmLane};
use krusty::compilation_target::CompilationTarget;
use krusty_wasm::WasmTarget;

const PROGRAM: &str = r#"
inline fun <T> inlined(value: Any?): T = value as T

fun <T> erased(value: Any?): T = value as T

class Held<T>(private val value: Any?) {
    fun get(): T = value as T
}

fun outcome(block: () -> Any?): String =
    try {
        "value " + block()
    } catch (e: ClassCastException) {
        "cast"
    }

fun observed(): String {
    val one: Any? = 1
    val none: Any? = null
    return listOf(
        outcome { inlined<Nothing?>(one) },
        outcome { erased<Nothing?>(one) },
        outcome { Held<Nothing?>(one).get() },
        outcome { erased<Nothing?>(one); 2 },
        outcome { inlined<Nothing?>(one); 3 },
        outcome { val kept: Any? = erased<Nothing?>(one); kept },
        outcome { erased<Nothing?>(none) },
        outcome { inlined<Nothing?>(none) },
    ).joinToString()
}
"#;

#[test]
fn a_generic_result_read_at_nothing_answers_as_each_reference_target_does() {
    let stem = "wasmGenericNothingResults";
    for (target, compilation_target) in [
        (WasmTarget::Js, CompilationTarget::WasmJs),
        (WasmTarget::Wasi, CompilationTarget::WasmWasi),
    ] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let work = std::env::temp_dir().join(format!("{stem}-{}", target.name()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let reference_source = work.join(format!("{stem}.kt"));
        std::fs::write(
            &reference_source,
            format!("{PROGRAM}\nfun main() {{\n    println(observed())\n}}\n"),
        )
        .unwrap();
        let reference = crate::reference_wasm_program::run_wasm_reference_program(
            compilation_target,
            &work,
            &[reference_source],
        )
        .expect("the exact Kotlin/Wasm reference compiler is provisioned")
        .unwrap_or_else(|error| panic!("{} reference: {error}", target.name()));
        let expected = reference.trim_end();
        let source = format!(
            "// FILE: {stem}.kt\n{PROGRAM}\nfun box(): String {{\n    val seen = observed()\n    \
             return if (seen == \"{expected}\") \"OK\" else \"FAIL \" + seen\n}}\n"
        );
        let (units, _) =
            krusty::conformance::split_files(&source).expect("the program names its one file");
        assert_eq!(
            lane.compile_and_run(&work, stem, &units, &source),
            Outcome::Pass,
            "{stem} on {} against the reference's `{expected}`",
            target.name()
        );
        std::fs::remove_dir_all(work).unwrap();
    }
}

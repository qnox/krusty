//! krusty's Kotlin/Wasm programs reproduce kotlinc-wasm's defects and platform behaviors by default.
//!
//! PLATFORM-SPECIFIC: Kotlin's Native and Wasm standard library grows `ArrayList` before
//! reading the argument to `addAll`. Kotlin/Wasm also initializes classes after constructor
//! arguments. These programs check those platform behaviors against each exact kotlinc-wasm.

use super::{focused_wasm_lane_available, WasmLane};
use crate::box_lane::{Lane, Outcome};
use krusty::compilation_target::CompilationTarget;
use krusty_wasm::WasmTarget;

const LIST_ADD_ALL_OF_ITS_RANGE: &str = include_str!("kotlinc_defects/listAddAllOfItsRange.kt");
const CLASS_INITIALIZATION_ORDER: &str =
    include_str!("kotlinc_defects/classInitializationOrder.kt");

#[test]
fn a_list_appending_a_range_of_itself_raises_as_kotlinc_wasm_does() {
    matches_kotlinc_wasm(
        "wasmListAddAllOfItsRange",
        LIST_ADD_ALL_OF_ITS_RANGE,
        &[],
        "raised [1, 2, 3, null, null]",
    );
}

#[test]
fn a_class_initializes_after_its_constructor_arguments_as_kotlinc_wasm_does() {
    matches_kotlinc_wasm(
        "wasmClassInitializationOrder",
        CLASS_INITIALIZATION_ORDER,
        &["-XXLanguage:+CompanionBlocksAndExtensions".to_string()],
        "aBD",
    );
}

/// Require each target's exact kotlinc-wasm, given `arguments`, to answer `with_defect` for
/// `program`'s `box()`, and the product program to answer the same.
fn matches_kotlinc_wasm(stem: &str, program: &str, arguments: &[String], with_defect: &str) {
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
        let work = crate::common::scratch_dir().expect("allocate the Wasm reference directory");
        let reference_source = work.join(format!("{stem}.kt"));
        std::fs::write(
            &reference_source,
            format!("{program}\nfun main() {{\n    println(box())\n}}\n"),
        )
        .unwrap();
        let reference = crate::reference_wasm_program::run_wasm_reference_program_with(
            compilation_target,
            &work,
            &[reference_source],
            arguments,
        )
        .expect("the exact Kotlin/Wasm reference compiler is provisioned")
        .unwrap_or_else(|error| panic!("{} reference: {error}", target.name()));
        let expected = reference.trim_end();
        assert_eq!(
            expected,
            with_defect,
            "kotlinc-wasm {} no longer has the defect",
            target.name()
        );
        let program = program.replacen("fun box()", "fun observed()", 1);
        let source = format!(
            "// FILE: {stem}.kt\n{program}\nfun box(): String {{\n    val seen = observed()\n    \
             return if (seen == \"{expected}\") \"OK\" else \"FAIL \" + seen\n}}\n"
        );
        let (units, _) = krusty::conformance::split_files(&source)
            .expect("the defect program names its one file");
        assert_eq!(
            lane.compile_and_run(&work, stem, &units, &source),
            Outcome::Pass,
            "{stem} on {} against the reference's `{expected}`",
            target.name()
        );
        std::fs::remove_dir_all(work).unwrap();
    }
}

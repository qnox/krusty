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
        "raised [1, 2, 3, null, null]; raised [1, 2, 3, 2, 3]",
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

#[test]
fn integer_division_by_zero_obeys_the_wasm_message_profile() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = include_str!("kotlinc_defects/integerDivisionByZeroMessage.kt").replacen(
        "fun box()",
        "fun observed()",
        1,
    );
    let stem = "wasmIntegerDivisionByZeroMessage";
    let quirk = Quirk::WasmIntegerDivisionByZeroHasPlatformMessage;
    let named = format!("-Xjvm-platform-behavior={}", quirk.name());
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend("").unwrap();
        let default_features = LangFeatures::from_environment();
        let default_message = if default_features.reference().has(quirk) {
            "Division by zero"
        } else {
            "/ by zero"
        };
        for (suffix, features, expected) in [
            ("default", default_features.clone(), default_message),
            ("jvm", default_features.with_fixes(fixes), "/ by zero"),
        ] {
            let program = format!(
                "{source}\nfun box(): String {{ val seen = observed(); \
                 return if (seen == {expected:?}) \"OK\" else \"message: \" + seen }}\n"
            );
            let inputs = [(stem.to_owned(), program.clone())];
            let compiled = super::box_lane::compile_with_features(
                &inputs,
                &program,
                lane.test_target(),
                &backend,
                "box",
                super::DECLINE_PREFIX,
                &features,
            )
            .unwrap();
            assert_eq!(
                lane.run_artifacts(&work, stem, suffix, &program, compiled),
                Outcome::Pass,
                "{} {suffix} divide-by-zero message",
                target.name()
            );
        }
    }
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn signed_long_remainder_messages_follow_the_wasm_oracle() {
    let source = include_str!("kotlinc_defects/longRemainderByZeroMessage.kt");
    let stem = "wasmLongRemainderByZeroMessage";
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let reference_source = work.join(format!("{stem}.kt"));
    // A Kotlin/Wasm JS host may implement print with console.log. Frame the value inside one
    // print so a host line ending is outside the answer, including when the value ends in one.
    let frame = krusty::backend::BOX_RESULT_FRAME;
    let kotlin_frame = frame.replace('\0', "\\u0000");
    std::fs::write(
        &reference_source,
        format!(
            "{source}\nfun main() {{ print(\"{kotlin_frame}\" + box() + \"{kotlin_frame}\") }}\n"
        ),
    )
    .unwrap();
    let observed = source.replacen("fun box()", "fun observed()", 1);
    for (target, target_kind) in [
        (WasmTarget::Js, CompilationTarget::WasmJs),
        (WasmTarget::Wasi, CompilationTarget::WasmWasi),
    ] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let stdout = crate::reference_wasm_program::run_wasm_reference_program(
            target_kind,
            &work,
            std::slice::from_ref(&reference_source),
        )
        .expect("the exact Kotlin/Wasm compiler is provisioned")
        .unwrap_or_else(|error| panic!("{} reference: {error}", target.name()));
        let framed = stdout
            .strip_prefix(frame)
            .unwrap_or_else(|| panic!("{} unframed reference output: {stdout:?}", target.name()));
        let (expected, transport) = framed
            .rsplit_once(frame)
            .unwrap_or_else(|| panic!("{} incomplete reference frame: {stdout:?}", target.name()));
        assert!(
            matches!(transport, "" | "\n" | "\r\n") && !expected.contains(frame),
            "{} unexpected reference output: {stdout:?}",
            target.name()
        );
        let program = format!(
            "{observed}\nfun box(): String {{ val seen = observed(); \
             return if (seen == {expected:?}) \"OK\" else \"message: \" + seen }}\n"
        );
        let inputs = [(stem.to_owned(), program.clone())];
        assert_eq!(
            lane.compile_and_run(&work, stem, &inputs, &program),
            Outcome::Pass,
            "{} signed Long remainder against the reference message {expected:?}",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

//! Differential bytecode-identity checks for dispatch receivers, extension receivers, and
//! widened value-class/scalar operands on calls whose named arguments reorder evaluation order.

use super::common;

fn assert_byte_identical_and_ok_with_deps(
    stem: &str,
    lib_sources: &[(&str, &str)],
    source: &str,
    classes: &[&str],
) {
    let mut classpath = Vec::new();
    if !lib_sources.is_empty() {
        let lib_out = common::kotlinc_lib_out(lib_sources)
            .unwrap_or_else(|| panic!("{stem}: kotlinc lib compilation failed"));
        classpath.push(lib_out);
    }
    classpath.push(common::stdlib_jar());
    for class in classes {
        if !lib_sources.is_empty() {
            let diffs = common::class_bytes_diffs_against_kotlinc(
                stem,
                lib_sources,
                source,
                class,
                &[class],
            )
            .unwrap_or_else(|| panic!("{stem}/{class}: reference kotlinc unavailable"));
            for diff in diffs {
                diff.unwrap_or_else(|error| panic!("{stem}/{class}: {error}"));
            }
        } else {
            match common::byte_diff_against_kotlinc_cp(stem, source, class, &classpath) {
                Some(Ok(())) => {}
                Some(Err(error)) => panic!("{stem}/{class}: {error}"),
                None => panic!("{stem}/{class}: reference kotlinc unavailable"),
            }
        }
    }
    let output =
        common::compile_and_run_box(source, stem, &classpath, Some(&common::jdk_modules()))
            .unwrap_or_else(|| panic!("{stem}: box runner failed to compile/execute"));
    assert_eq!(output, "OK", "{stem}: unexpected box() output: {output:?}");
}

fn assert_byte_identical_and_ok(stem: &str, source: &str, classes: &[&str]) {
    assert_byte_identical_and_ok_with_deps(stem, &[], source, classes);
}

#[test]
fn top_level_and_member_extension_receivers_match_kotlinc() {
    assert_byte_identical_and_ok(
        "ReorderedReceiversTopAndMember",
        include_str!("box_regressions/reorderedReceiversTopAndMember.kt"),
        &["Host", "ReorderedReceiversTopAndMemberKt"],
    );
}

#[test]
fn inline_default_smart_cast_safe_call_and_slot_order_match_kotlinc() {
    assert_byte_identical_and_ok(
        "ReorderedReceiversEdgeCases",
        include_str!("box_regressions/reorderedReceiversEdgeCases.kt"),
        &["Obj", "Base", "Sub", "ReorderedReceiversEdgeCasesKt"],
    );
}

#[test]
fn unit_unsigned_and_value_class_reordered_receivers_and_args_match_kotlinc() {
    let source = include_str!("box_regressions/reorderedReceiversValues.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    assert_byte_identical_and_ok(
        "ReorderedReceiversValues",
        &source,
        &["Box", "ReorderedReceiversValuesKt"],
    );
}

#[test]
fn cross_module_dependency_reordered_receivers_match_kotlinc() {
    let source = include_str!("box_regressions/multimodule/reorderedReceiversCrossModule.kt");
    let modules = krusty::conformance::split_modules(source).expect("a library and its consumer");
    let [library, main] = modules.as_slice() else {
        panic!("one library and its consumer")
    };
    let [(_, library)] = library.files.as_slice() else {
        panic!("the library file")
    };
    let [(_, main)] = main.files.as_slice() else {
        panic!("the consumer file")
    };
    assert_byte_identical_and_ok_with_deps(
        "ReorderedReceiversCrossModule",
        &[("lib.kt", library)],
        main,
        &["ReorderedReceiversCrossModuleKt"],
    );
}

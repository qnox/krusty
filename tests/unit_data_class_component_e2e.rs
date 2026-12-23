//! Differential bytecode-identity checks for `Unit`-typed data-class `componentN()` methods and
//! `Unit`-bounded type parameters (`<T : Unit>`).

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
fn plain_nullable_generic_and_private_unit_data_class_components_match_kotlinc() {
    let source = include_str!("box_regressions/unitDataClassComponentVariants.kt");
    assert_byte_identical_and_ok(
        "UnitDataClassComponentVariants",
        source,
        &[
            "Plain",
            "Nullable",
            "Generic",
            "GenericNull",
            "Priv",
            "UnitDataClassComponentVariantsKt",
        ],
    );
}

#[test]
fn unit_data_class_component_overriding_interfaces_matches_kotlinc() {
    let source = include_str!("box_regressions/unitDataClassComponentOverrides.kt");
    assert_byte_identical_and_ok(
        "UnitDataClassComponentOverrides",
        source,
        &[
            "IAny",
            "IUnit",
            "OverAny",
            "OverStr",
            "OverUnit",
            "UnitDataClassComponentOverridesKt",
        ],
    );
}

#[test]
fn cross_module_unit_data_class_component_matches_kotlinc() {
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/crossModuleUnitDataClassComponent.kt"
    ))
    .expect("two-module Unit data-class component regression");
    let [lib_module, main_module] = modules.as_slice() else {
        panic!("expected lib and main modules");
    };
    let [(lib_name, lib_source)] = lib_module.files.as_slice() else {
        panic!("expected one library file");
    };
    let [(_, main_source)] = main_module.files.as_slice() else {
        panic!("expected one consumer file");
    };
    let lib_file = if lib_name.ends_with(".kt") {
        lib_name.clone()
    } else {
        format!("{lib_name}.kt")
    };
    let lib = [(lib_file.as_str(), lib_source.as_str())];
    assert_byte_identical_and_ok_with_deps(
        "CrossModuleUnitDataClassComponent",
        &lib,
        main_source,
        &["CrossModuleUnitDataClassComponentKt"],
    );
}

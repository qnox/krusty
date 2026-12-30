//! Differential bytecode-identity checks for intersection fake-override calls across
//! supertype preorder (same-depth interfaces, unequal-depth interfaces, abstract superclass +
//! interface, generic substitution unification, primitive unboxing, type-parameter intersection
//! bounds, multi-file, and compiled library dependencies).
//! The portable programs live under `tests/box_regressions/`.

use super::common;

const DEPTHS: &str = include_str!("box_regressions/intersectionFakeOverrideDepths.kt");
const ABSTRACT_SUPERCLASS: &str = include_str!("box_regressions/intersectionAbstractSuperclass.kt");
const GENERIC_OVERLOADS: &str = include_str!("box_regressions/intersectionGenericOverloads.kt");
const GENERIC_INT_CALLERS: &str =
    include_str!("box_regressions/multimodule/intersectionGenericIntCallers.kt");
const PRIMITIVE_RETURNS: &str = include_str!("box_regressions/intersectionPrimitiveReturns.kt");
const PRIMITIVE_CROSS_MODULE: &str =
    include_str!("box_regressions/multimodule/intersectionPrimitiveCrossModule.kt");
const WIDENED_NARROWING: &str = include_str!("box_regressions/widenedOverrideNarrowing.kt");
const TYPE_PARAM_BOUNDS: &str = include_str!("box_regressions/intersectionTypeParamBounds.kt");
const CROSS_MODULE_CALLER: &str =
    include_str!("box_regressions/multimodule/crossModuleIntersectionCaller.kt");
const MULTIFILE_FAKE_OVERRIDES: &str =
    include_str!("box_regressions/intersectionMultifileFakeOverrides.kt");

/// The library and consumer `(file_name, source)` pairs of a two-module fixture.
fn two_module_sources(program: &str) -> ((String, String), String) {
    let modules = krusty::conformance::split_modules(program).expect("a two-module program");
    let lib = modules
        .iter()
        .find(|module| module.name == "lib")
        .expect("lib module");
    assert_eq!(lib.files.len(), 1);
    let main = modules
        .iter()
        .find(|module| module.name == "main")
        .expect("main module");
    assert_eq!(main.files.len(), 1);
    let (lib_stem, lib_source) = &lib.files[0];
    (
        (format!("{lib_stem}.kt"), lib_source.clone()),
        main.files[0].1.clone(),
    )
}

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
fn same_and_unequal_depth_interface_intersection_fake_overrides_match_kotlinc() {
    assert_byte_identical_and_ok(
        "IntersectionFakeOverrideDepths",
        DEPTHS,
        &[
            "IntersectionFakeOverrideDepthsKt",
            "IC1",
            "IC2",
            "ID1",
            "ID2",
            "IE1",
            "IE2",
            "IF1",
            "IF2",
            "Impl",
        ],
    );
}

#[test]
fn abstract_superclass_and_interface_intersection_fake_overrides_match_kotlinc() {
    assert_byte_identical_and_ok(
        "IntersectionAbstractSuperclass",
        ABSTRACT_SUPERCLASS,
        &[
            "IntersectionAbstractSuperclassKt",
            "AbsMix1",
            "AbsMix2",
            "Concrete1",
            "Concrete2",
        ],
    );
}

#[test]
fn generic_substitution_and_overload_intersection_fake_overrides_match_kotlinc() {
    assert_byte_identical_and_ok(
        "IntersectionGenericOverloads",
        GENERIC_OVERLOADS,
        &[
            "IntersectionGenericOverloadsKt",
            "IGenStr",
            "IStrGen",
            "IGenIntStr",
            "IOver12",
            "GenStrImpl",
            "GenIntStrImpl",
            "OverImpl",
        ],
    );

    let ((lib_file, lib_source), caller_source) = two_module_sources(GENERIC_INT_CALLERS);
    assert_byte_identical_and_ok_with_deps(
        "IntersectionGenericIntCallers",
        &[(lib_file.as_str(), lib_source.as_str())],
        &caller_source,
        &["IntersectionGenericIntCallersKt"],
    );
}

#[test]
fn primitive_vs_reference_intersection_fake_overrides_match_kotlinc() {
    assert_byte_identical_and_ok(
        "IntersectionPrimitiveReturns",
        PRIMITIVE_RETURNS,
        &[
            "IntersectionPrimitiveReturnsKt",
            "IIntAny1",
            "IIntAny2",
            "N1",
            "N2",
            "N12",
            "PrimImpl",
        ],
    );

    let ((lib_file, lib_source), caller_source) = two_module_sources(PRIMITIVE_CROSS_MODULE);
    assert_byte_identical_and_ok_with_deps(
        "IntersectionPrimitiveCrossModule",
        &[(lib_file.as_str(), lib_source.as_str())],
        &caller_source,
        &["IntersectionPrimitiveCrossModuleKt"],
    );
}

#[test]
fn widened_override_call_result_narrowing_and_coercions_match_kotlinc() {
    assert_byte_identical_and_ok(
        "WidenedOverrideNarrowing",
        WIDENED_NARROWING,
        &[
            "WidenedOverrideNarrowingKt",
            "Wide",
            "Narrow",
            "Pick",
            "Word",
        ],
    );
}

#[test]
fn unmerged_type_parameter_intersection_bounds_match_kotlinc() {
    assert_byte_identical_and_ok(
        "IntersectionTypeParamBounds",
        TYPE_PARAM_BOUNDS,
        &["IntersectionTypeParamBoundsKt", "Impl"],
    );
}

#[test]
fn multifile_and_cross_module_intersection_fake_overrides_match_kotlinc() {
    let ((lib_file, lib_source), caller_source) = two_module_sources(CROSS_MODULE_CALLER);
    assert_byte_identical_and_ok_with_deps(
        "CrossModuleIntersectionCaller",
        &[(lib_file.as_str(), lib_source.as_str())],
        &caller_source,
        &["CrossModuleIntersectionCallerKt"],
    );

    let (kotlin, java) =
        krusty::conformance::split_files(MULTIFILE_FAKE_OVERRIDES).expect("multi-file fixture");
    assert!(java.is_empty());
    assert_eq!(kotlin.len(), 2);
    let a_name = format!("{}.kt", kotlin[0].0);
    let b_name = format!("{}.kt", kotlin[1].0);
    let a_src = kotlin[0].1.as_str();
    let b_src = kotlin[1].1.as_str();

    let dir = common::scratch_dir().expect("scratch dir");
    let ref_dir = dir.join("ref");
    std::fs::create_dir_all(&ref_dir).expect("ref dir");
    let a_path = dir.join(&a_name);
    let b_path = dir.join(&b_name);
    std::fs::write(&a_path, a_src).expect("write Defs.kt");
    std::fs::write(&b_path, b_src).expect("write Callers.kt");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        ref_dir.to_string_lossy().into_owned(),
        a_path.to_string_lossy().into_owned(),
        b_path.to_string_lossy().into_owned(),
    ])
    .expect("kotlinc unavailable");
    assert_eq!(code, 0, "kotlinc multi-file compile failed: {stderr}");

    let krusty_classes = common::compile_in_process_files(
        &[(a_name.as_str(), a_src), (b_name.as_str(), b_src)],
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    )
    .expect("krusty multi-file compile failed");
    for class in [
        "DefsKt",
        "CallersKt",
        "IA",
        "IB",
        "IC1",
        "IC2",
        "IWrapB",
        "IE2",
        "Impl",
    ] {
        let ref_path = ref_dir.join(format!("{class}.class"));
        if !ref_path.exists() {
            continue;
        }
        let ref_bytes = std::fs::read(&ref_path).expect("read ref class");
        let (_, krusty_bytes) = krusty_classes
            .iter()
            .find(|(name, _)| name == class)
            .unwrap_or_else(|| panic!("krusty missing multi-file class {class}"));
        if krusty_bytes != &ref_bytes {
            let offset = krusty_bytes
                .iter()
                .zip(ref_bytes.iter())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| krusty_bytes.len().min(ref_bytes.len()));
            panic!(
                "multi-file class {class} diverges at offset {offset} (krusty {} B, kotlinc {} B)",
                krusty_bytes.len(),
                ref_bytes.len()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    let box_out = common::compile_and_run_box_files(
        &[(a_name.as_str(), a_src), (b_name.as_str(), b_src)],
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    )
    .expect("multi-file box runner failed");
    assert_eq!(box_out, "OK");
}

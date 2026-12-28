//! Reading an inherited or delegated property on a class that also implements a mapped Kotlin
//! collection/map/CharSequence interface must dispatch using only the property's own overridden
//! declaration policy (both within one file and across files).

use super::common;

fn assert_module_matches_kotlinc_and_runs_ok(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    assert_eq!(
        common::compile_and_run_files_with_stdlib(sources).as_deref(),
        Some("OK")
    );
}

const SINGLE_FILE: &str =
    include_str!("box_regressions/inheritedCollectionPropertyGetterDispatch.kt");
const CROSS_FILE: &str =
    include_str!("box_regressions/inheritedCollectionPropertyGetterDispatchAcrossFiles.kt");

#[test]
fn single_file_inherited_delegated_and_direct_collection_properties_match_kotlinc() {
    assert_module_matches_kotlinc_and_runs_ok(&[("Main.kt", SINGLE_FILE)]);
}

#[test]
fn cross_file_collection_and_plain_base_properties_match_kotlinc() {
    let (files, java) = krusty::conformance::split_files(CROSS_FILE).expect("// FILE: blocks");
    assert!(java.is_empty());
    let [(base_stem, base), (main_stem, main)] = files.as_slice() else {
        panic!("expected two Kotlin files, found {}", files.len());
    };
    assert_eq!((base_stem.as_str(), main_stem.as_str()), ("Base", "Main"));
    assert_module_matches_kotlinc_and_runs_ok(&[
        ("Base.kt", base.as_str()),
        ("Main.kt", main.as_str()),
    ]);
}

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

fn assert_native_links_and_runs_ok(sources: &[(&str, &str)]) {
    let target =
        krusty_native::NativeTarget::new(krusty_native::Arch::X86_64, krusty_native::Os::Linux);
    match common::native_backend::native_image(sources, target) {
        Ok(image) => assert!(!image.is_empty(), "linked Native image must be non-empty"),
        Err(common::native_backend::NativeBox::Unavailable) => {}
        Err(common::native_backend::NativeBox::Declined(reason)) => {
            panic!("Native compile declined: {reason}")
        }
        Err(other) => panic!("Native compile/link failed: {}", other.as_failure()),
    }
    common::expect_native_sources(sources, "OK");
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

#[test]
fn single_file_inherited_delegated_and_direct_collection_properties_compile_and_run_on_native() {
    assert_native_links_and_runs_ok(&[("Main", SINGLE_FILE)]);
}

#[test]
fn cross_file_collection_and_plain_base_properties_compile_and_run_on_native() {
    let (files, java) = krusty::conformance::split_files(CROSS_FILE).expect("// FILE: blocks");
    assert!(java.is_empty());
    let [(base_stem, base), (main_stem, main)] = files.as_slice() else {
        panic!("expected two Kotlin files, found {}", files.len());
    };
    assert_eq!((base_stem.as_str(), main_stem.as_str()), ("Base", "Main"));
    assert_native_links_and_runs_ok(&[("Base", base.as_str()), ("Main", main.as_str())]);
}

#[test]
fn cross_file_polymorphic_collection_size_getters_compile_and_run_on_native() {
    let base = r#"
open class CrossPlainBase {
    open val size: Int = 78
}

interface WithDefaultSize {
    val size: Int
        get() = 91
}

class DefaultSizeImpl : WithDefaultSize

abstract class AbstractSizeBase {
    abstract val size: Int
}
"#;
    let main = r#"
class CrossPlainCollection : CrossPlainBase(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

class DelegatedSizeCollection(d: WithDefaultSize) : WithDefaultSize by d, Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

abstract class AbstractSizeCollection : AbstractSizeBase(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

class ConcreteSizeCollection : AbstractSizeCollection() {
    override val size: Int = 42
}

fun collectionSize(c: Collection<String>): Int = c.size

fun box(): String {
    if (collectionSize(CrossPlainCollection()) != 78) return "fail plain"
    if (collectionSize(DelegatedSizeCollection(DefaultSizeImpl())) != 91) return "fail delegated"
    if (collectionSize(ConcreteSizeCollection()) != 42) return "fail abstract"
    return "OK"
}
"#;
    assert_eq!(
        common::compile_and_run_files_with_stdlib(&[("Base.kt", base), ("Main.kt", main)])
            .as_deref(),
        Some("OK")
    );
    assert_native_links_and_runs_ok(&[("Base", base), ("Main", main)]);
}

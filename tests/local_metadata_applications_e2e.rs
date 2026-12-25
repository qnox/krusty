//! Metadata baselines whose source does not need exposed anonymous result publication.

// PLATFORM: complete JVM facade metadata payloads against the reference compiler.
use super::common;

fn assert_facade_metadata(stem: &str, source: &str) {
    let file = format!("{stem}.kt");
    let classes = common::classes_against_kotlinc_module(&[(&file, source)]);
    let name = format!("{stem}Kt");
    let metadata = |bytes: &Vec<u8>| {
        let info = krusty::jvm::classreader::parse_class(bytes).expect("readable class");
        (
            format!("{:?}", info.meta),
            common::kotlin_metadata::kotlin_metadata_ints(bytes),
            common::kotlin_metadata::kotlin_metadata_d1_parts(bytes),
            common::raw_kotlin_metadata(bytes),
        )
    };
    assert_eq!(
        metadata(&classes.krusty[&name]),
        metadata(&classes.reference[&name])
    );
}

#[test]
fn private_generic_anonymous_factory_metadata_matches_kotlinc() {
    assert_facade_metadata(
        "GenericAnonymousMetadataBaseline",
        r#"
interface Token<T>
private fun <T> copy(value: T) = object : Token<T> {}
fun box(): String = "OK"
"#,
    );
}

const ANONYMOUS_RESULT_EXPOSURE: &str = include_str!(
    "box_regressions/anonymousFactoryExposurePolicyPreservesPrivateAndLocalMembers.kt"
);

const ANONYMOUS_RESULT_BOUNDS: &str =
    include_str!("box_regressions/anonymousFactoryBoundsAndNestedResultsRunLikeKotlinc.kt");

const ANONYMOUS_RESULT_VARIANCE: &str = include_str!(
    "box_regressions/anonymousFactoryNegativeAndNestedParentPositionsRunLikeKotlinc.kt"
);

const ANONYMOUS_RESULT_NESTED_CAPTURES: &str =
    include_str!("box_regressions/anonymousFactoryNestedProjectedPayloadsRunLikeKotlinc.kt");

fn assert_complete_abi_and_metadata(classes: &common::ClassSets) {
    let inventory = |classes: &std::collections::BTreeMap<String, Vec<u8>>| {
        classes
            .iter()
            .map(|(name, bytes)| {
                let info = krusty::jvm::classreader::parse_class(bytes).expect("readable class");
                let header = format!(
                    "{:?}",
                    (
                        info.access,
                        info.this_class,
                        info.super_class,
                        info.interfaces(),
                        info.signature,
                        info.inner_classes,
                    )
                );
                (
                    name.clone(),
                    (
                        header,
                        common::member_table(bytes),
                        (
                            format!("{:?}", info.meta),
                            common::kotlin_metadata::kotlin_metadata_elements(bytes),
                        ),
                    ),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let actual = inventory(&classes.krusty);
    let expected = inventory(&classes.reference);
    let actual_abi = actual
        .iter()
        .map(|(name, (header, members, _))| (name.clone(), (header.clone(), members.clone())))
        .collect::<std::collections::BTreeMap<_, _>>();
    let expected_abi = expected
        .iter()
        .map(|(name, (header, members, _))| (name.clone(), (header.clone(), members.clone())))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(actual_abi, expected_abi, "complete class ABI");
    assert_eq!(actual, expected, "complete class metadata");
}

#[test]
fn anonymous_factory_exposure_preserves_complete_class_abi_and_metadata() {
    for (file, source) in [
        ("AnonymousResultExposure.kt", ANONYMOUS_RESULT_EXPOSURE),
        ("AnonymousResultBounds.kt", ANONYMOUS_RESULT_BOUNDS),
    ] {
        assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
            file, source,
        )]));
    }
}

#[test]
fn anonymous_factory_negative_and_nested_parent_positions_match_kotlinc() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "AnonymousResultVariance.kt",
        ANONYMOUS_RESULT_VARIANCE,
    )]));
}

#[test]
fn anonymous_factory_nested_projected_payloads_match_kotlinc() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "AnonymousResultNestedCaptures.kt",
        ANONYMOUS_RESULT_NESTED_CAPTURES,
    )]));
}

#[test]
fn anonymous_factory_bounds_preserve_complete_class_abi_and_metadata() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "AnonymousResultBounds.kt",
        ANONYMOUS_RESULT_BOUNDS,
    )]));
}

#[test]
fn a_named_local_class_keeps_its_own_formal_and_captured_method_formal() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "NamedLocalMetadata.kt",
        r#"
private fun <T> build(value: T): Any {
    class Local<U>(val own: U) { val captured: T = value }
    return Local(7)
}
fun box(): String { build("OK"); return "OK" }
"#,
    )]));
}

#[test]
fn a_named_local_formal_can_shadow_its_enclosing_method_formal() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "ShadowedLocalMetadata.kt",
        r#"
private fun <T> build(value: T): Any {
    class Local<T>(val own: T)
    return Local(value)
}
fun box(): String { build("OK"); return "OK" }
"#,
    )]));
}

#[test]
fn an_ordinary_inner_instance_keeps_its_outer_type_arguments() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "InnerApplicationMetadata.kt",
        r#"
class Outer<T>(val captured: T) { inner class Inner<U>(val own: U) }
fun make() = Outer("O").Inner("K")
fun box(): String { val value = make(); return value.own }
"#,
    )]));
}

#[test]
fn a_generic_local_data_class_copies_with_its_captured_formals() {
    assert_complete_abi_and_metadata(&common::classes_against_kotlinc_module(&[(
        "LocalDataClassCopyMetadata.kt",
        r#"
fun <A, B> pair(a: A, b: B): String {
    data class Local<C>(val c: C, val a: A, val b: B)
    val copied = Local("K", a, b).copy(c = "O")
    return copied.c + copied.component1() + Local(1, a, b).copy().a
}
fun box(): String = if (pair("x", 2) == "OOx") "OK" else pair("x", 2)
"#,
    )]));
}

/// A dependency's inline function whose object literal captures the function's own `T`: the
/// consumer reads the literal's classifier from a dependency fact, a non-inner class whose type
/// parameters include a captured one, and regenerates it at its inlined call.
#[test]
fn a_dependency_classifier_with_captured_formals_matches_kotlinc() {
    let classes = common::classes_against_kotlinc_lib(
        "DependencyCapturedFormals",
        &[(
            "Tokens.kt",
            r#"
interface Token<T> { fun value(): T }
inline fun <T> token(value: T): Token<T> = object : Token<T> {
    override fun value(): T = value
}
"#,
        )],
        r#"
fun <A> pick(value: A) = token(value)
fun box(): String = pick("O").value() + token("K").value()
"#,
    )
    .expect("reference provisions the dependency");
    assert_complete_abi_and_metadata(&classes);
}

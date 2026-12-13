//! A sealed hierarchy's metadata order, and what a `data object` synthesizes.
//!
//! Three facts, all measured against kotlinc 2.4.10 on the same fixture:
//!
//!   * `Class.nestedClassName` is in DECLARATION order. The IR arena is ordered by stable
//!     declaration id, which is not source order for every shape — a `data object` declared above a
//!     `data class` lands after it — so the metadata list has to be ordered explicitly.
//!   * a `data object`'s `hashCode()` is the hash of its SOURCE QUALIFIED NAME as a constant, not
//!     `0`. Returning `0` made every data object in a program hash alike.
//!   * its `equals` DISCARDS the narrowed value: there is no property to compare, so kotlinc emits
//!     the `checkcast` (the type test's own result) followed by `pop`, not a store into a local
//!     nothing loads.

use super::common;
use super::common::{compare_with_kotlinc_plugin, method_instructions};

fn fixture() -> &'static str {
    "sealed interface Origin { data object Owned : Origin; data class ImportedRef(val id: String) : Origin }\n"
}

/// `Owned` is declared FIRST but sorts second, and both declarations start on the same line. The
/// exact result therefore distinguishes stable declaration order from name, arena, and line order.
#[test]
fn a_sealed_classifiers_nested_names_are_in_declaration_order() {
    let Some(result) = common::byte_diff_against_kotlinc_cp_target(
        "SealedNestedOrder",
        fixture(),
        "Origin",
        &[common::stdlib_jar()],
        Some("25"),
    ) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    result.expect("Origin byte-identical to kotlinc");
}

/// The constant is `"Origin.Owned".hashCode()` — the source qualified name, dots for nesting —
/// and the narrowed value in `equals` is discarded rather than stored.
#[test]
fn a_data_object_hashes_its_qualified_name_and_discards_the_narrowed_value() {
    let Some(built) = compare_with_kotlinc_plugin(
        "DataObjectShape",
        fixture(),
        "Origin$Owned",
        &[common::stdlib_jar()],
        "25",
        &[],
    ) else {
        eprintln!("skipping: reference kotlinc or javap unavailable");
        return;
    };

    let reference_hash = method_instructions(&built.reference, "hashCode()");
    assert_ne!(
        reference_hash,
        Vec::<String>::new(),
        "kotlinc emits data-object hashCode instructions"
    );
    assert_eq!(
        method_instructions(&built.krusty, "hashCode()"),
        reference_hash,
        "data-object hashCode instruction sequence"
    );

    let reference_equals = method_instructions(&built.reference, "equals(java.lang.Object)");
    assert_ne!(
        reference_equals,
        Vec::<String>::new(),
        "kotlinc emits data-object equals instructions"
    );
    assert_eq!(
        method_instructions(&built.krusty, "equals(java.lang.Object)"),
        reference_equals,
        "data-object equals instruction sequence"
    );
}

#[test]
fn a_rewritten_default_method_preserves_the_sealed_header_pool_order() {
    let source = include_str!("box_regressions/sealedDefaultMethodWithRewrittenBody.kt");
    common::byte_diff_against_kotlinc_cp_target(
        "SealedDefaultMethod",
        source,
        "Ticket",
        &[common::stdlib_jar()],
        Some("17"),
    )
    .expect("reference kotlinc is provisioned")
    .expect("Ticket is byte-identical to kotlinc");
}

#[test]
fn data_objects_reject_overrides_of_any_equals_and_hash_code() {
    let source = r#"open class Parent {
    override fun equals(other: Any?) = super.equals(other)
    override fun hashCode() = 0
    open fun hashCode(value: Int) = value
}

data object Allowed : Parent() {
    override fun hashCode(value: Int) = value
    fun equals(other: Any?, tag: String) = false
}

data object Rejected : Parent() {
    typealias NullableAny = Any?
    override fun equals(other: NullableAny) = super.equals(other)
    override fun hashCode(): Int = 0
}
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("DataObjectOverrides.kt", source)]);
}

#[test]
fn context_parameters_do_not_make_a_data_object_member_an_any_override() {
    let source = r#"data object ContextOnly {
    context(value: Any?)
    override fun equals(): Boolean = false
}

data object ContextAndValue {
    context(value: String)
    override fun equals(other: Any?): Boolean = false
}

data object ContextHash {
    context(value: String)
    override fun hashCode(): Int = 0
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ContextualDataObject.kt", source)],
        &[common::stdlib_jar()],
        &[
            "-XXLanguage:+ContextParameters".to_owned(),
            "-Xrender-internal-diagnostic-names".to_owned(),
        ],
    );
    let expected = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        expected
            .iter()
            .map(|report| report.line)
            .collect::<Vec<_>>(),
        [3, 8, 13]
    );
    assert_eq!(result.krusty_code, result.reference_code);
    result.assert_identical_stderr("contextual data object overrides");
}

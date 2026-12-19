//! Reading a member off a USE-SITE PROJECTED type. Everything read out of `List<out Range>` is a
//! `Range`, so `first()` returns a `Range` and its members resolve. krusty let the generic-argument
//! projection escape as the call expression's top-level type, so `c[0].startOffset` resolved (the
//! indexed-member path specializes output position) while `c.first().startOffset` did not.
//!
//! Inferring a type parameter FROM a projected receiver is a separate gap and is not fixed here:
//! `c.map { it.startOffset }` still fails, because `T` does not bind from `List<out Range>` and the
//! lambda body is then checked against an inapplicable candidate.

use super::common;

fn run(source: &str) -> Option<String> {
    common::compile_and_run_box(
        source,
        "Main",
        std::slice::from_ref(&common::stdlib_jar()),
        Some(common::jdk_modules().as_path()),
    )
}

#[test]
fn a_member_reads_off_a_projected_extension_result() {
    let source = r#"
        class Range(val startOffset: Int, val endOffset: Int)

        fun firstStart(ranges: List<out Range>): Int = ranges.first().startOffset

        fun box(): String = "${firstStart(listOf(Range(7, 9)))}"
    "#;

    assert_eq!(run(source).as_deref(), Some("7"));
}

#[test]
fn a_projected_element_reads_the_same_as_an_indexed_one() {
    let source = r#"
        class Range(val startOffset: Int, val endOffset: Int)

        fun ends(ranges: List<out Range>): String =
            "${ranges[0].endOffset}${ranges.last().endOffset}"

        fun box(): String = ends(listOf(Range(1, 2), Range(3, 4)))
    "#;

    assert_eq!(run(source).as_deref(), Some("24"));
}

#[test]
fn an_invariant_receiver_still_reads_its_members() {
    let source = r#"
        class Range(val startOffset: Int, val endOffset: Int)

        fun starts(ranges: List<Range>): List<Int> = ranges.map { it.startOffset }

        fun box(): String = starts(listOf(Range(5, 6))).joinToString(",")
    "#;

    assert_eq!(run(source).as_deref(), Some("5"));
}
const CAPTURED_RECEIVERS: &str = include_str!(
    "box_regressions/receiverCapturesPreserveInvariantCovariantContravariantAndStarResults.kt"
);

// PLATFORM: complete JVM member signatures for the generic result and receiver applications.
#[test]
fn inferred_receiver_capture_signatures_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "ProjectedReceiverCaptures.kt",
        CAPTURED_RECEIVERS,
    )]);
    let name = "ProjectedReceiverCapturesKt";
    assert_eq!(
        common::member_table(classes.krusty.get(name).expect("compiled facade")),
        common::member_table(classes.reference.get(name).expect("reference facade")),
    );
}

const ANONYMOUS_RESULT_EXPOSURE: &str = include_str!(
    "box_regressions/anonymousFactoryExposurePolicyPreservesPrivateAndLocalMembers.kt"
);

// PLATFORM: complete JVM facade signatures distinguish exact and exposed anonymous results.
#[test]
fn anonymous_factory_exposure_policy_signatures_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "AnonymousResultExposure.kt",
        ANONYMOUS_RESULT_EXPOSURE,
    )]);
    let name = "AnonymousResultExposureKt";
    assert_eq!(
        common::member_table(classes.krusty.get(name).expect("compiled facade")),
        common::member_table(classes.reference.get(name).expect("reference facade")),
    );
}

const ANONYMOUS_RESULT_BOUNDS: &str =
    include_str!("box_regressions/anonymousFactoryBoundsAndNestedResultsRunLikeKotlinc.kt");

// PLATFORM: complete JVM signatures preserve written stars and approximate captured bounds.
#[test]
fn anonymous_factory_bounds_and_nested_results_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "AnonymousResultBounds.kt",
        ANONYMOUS_RESULT_BOUNDS,
    )]);
    let name = "AnonymousResultBoundsKt";
    assert_eq!(
        common::member_table(classes.krusty.get(name).expect("compiled facade")),
        common::member_table(classes.reference.get(name).expect("reference facade")),
    );
}

#[test]
fn anonymous_factory_multiple_parent_results_require_explicit_types_like_kotlinc() {
    let source = r#"
interface First
interface Second
open class Base
private fun interfaces() = object : First, Second {}
private fun baseAndInterface() = object : Base(), First {}
fun multipleInterfaces() = interfaces()
fun multipleParents() = baseAndInterface()
"#;
    let result = common::compiler_diagnostics(
        &[("Main.kt", source)],
        &[common::stdlib_jar(), common::jdk_modules()],
    );
    common::expect_identical_rejection(&result, "inferred anonymous results with multiple parents");
}

// The full metadata counterparts and their original fixtures are retained in #2653 and #2654.
fn assert_complete_class_abi(classes: &common::ClassSets) {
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
                (name.clone(), (header, common::member_table(bytes)))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let actual = inventory(&classes.krusty);
    let expected = inventory(&classes.reference);
    assert_eq!(actual, expected, "complete class ABI");
}

// PLATFORM: every generated class's complete header and member ABI at result publication.
#[test]
fn anonymous_factory_exposure_preserves_complete_class_abi() {
    for (file, source) in [
        ("AnonymousResultExposure.kt", ANONYMOUS_RESULT_EXPOSURE),
        ("AnonymousResultBounds.kt", ANONYMOUS_RESULT_BOUNDS),
    ] {
        assert_complete_class_abi(&common::classes_against_kotlinc_module(&[(file, source)]));
    }
}

const ANONYMOUS_RESULT_VARIANCE: &str = include_str!(
    "box_regressions/anonymousFactoryNegativeAndNestedParentPositionsRunLikeKotlinc.kt"
);

// PLATFORM: complete result and implementation ABI across negative and nested type positions.
#[test]
fn anonymous_factory_negative_and_nested_parent_class_abi_matches_kotlinc() {
    assert_complete_class_abi(&common::classes_against_kotlinc_module(&[(
        "AnonymousResultVariance.kt",
        ANONYMOUS_RESULT_VARIANCE,
    )]));
}

const ANONYMOUS_RESULT_GETTERS: &str =
    include_str!("box_regressions/anonymousFactoryInferredGettersRunLikeKotlinc.kt");

// PLATFORM: inferred getters expose their declaration result while private lambda methods stay exact.
#[test]
fn anonymous_factory_inferred_getters_preserve_complete_class_abi() {
    assert_complete_class_abi(&common::classes_against_kotlinc_module(&[(
        "AnonymousResultGetters.kt",
        ANONYMOUS_RESULT_GETTERS,
    )]));
}

#[test]
fn anonymous_factory_multiple_parent_function_input_requires_explicit_type_like_kotlinc() {
    let source = r#"
interface First
interface Second
private fun copy() = object : First, Second {}
private fun <T> consumer(value: T): (T) -> Unit = {}
fun input() = consumer(copy())
fun box(): String = "OK"
"#;
    let result = common::compiler_diagnostics(
        &[("Main.kt", source)],
        &[common::stdlib_jar(), common::jdk_modules()],
    );
    common::expect_identical_rejection(&result, "anonymous multiple-parent function input");
}

const ANONYMOUS_RESULT_NESTED_CAPTURES: &str =
    include_str!("box_regressions/anonymousFactoryNestedProjectedPayloadsRunLikeKotlinc.kt");

// PLATFORM: full class ABI for anonymous payloads inside captured projections.
#[test]
fn anonymous_factory_nested_projected_payload_class_abi_matches_kotlinc() {
    assert_complete_class_abi(&common::classes_against_kotlinc_module(&[(
        "AnonymousResultNestedCaptures.kt",
        ANONYMOUS_RESULT_NESTED_CAPTURES,
    )]));
}

const ANONYMOUS_ALIASED_PARENT: &str = r#"
open class Foo<T>(val x: T)
typealias FooStr = Foo<String>
val test = object : FooStr("OK") {}
fun box() = test.x
"#;

// PLATFORM: complete ABI retains type arguments supplied by an anonymous object's parent alias.
#[test]
fn anonymous_factory_aliased_parent_class_abi_matches_kotlinc() {
    assert_complete_class_abi(&common::classes_against_kotlinc_module(&[(
        "AnonymousAliasedParent.kt",
        ANONYMOUS_ALIASED_PARENT,
    )]));
}

#[test]
fn anonymous_factory_aliased_parent_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(ANONYMOUS_ALIASED_PARENT, "anonymous_aliased_parent");
}

// Complete constructor-alias inference oracles live in
// typealias_constructor_inference_e2e::parameterized_parent_aliases.

const ANONYMOUS_INTERFACE_PARENT_ALIASES: &str = r#"
interface Token<T>
typealias NestedToken<T> = Token<List<T>>
typealias StringTokens = NestedToken<String>
val fixed = object : StringTokens {}
private fun <T> copy(value: T) = object : NestedToken<T> {}
fun copied() = copy("OK")
fun box(): String {
    val first: Token<List<String>> = fixed
    val second: Token<List<String>> = copied()
    return "OK"
}
"#;

// PLATFORM: nested parameterized aliases retain captures in complete result and class signatures.
#[test]
fn anonymous_factory_interface_parent_alias_class_abi_matches_kotlinc() {
    assert_complete_class_abi(&common::classes_against_kotlinc_module(&[(
        "AnonymousInterfaceParentAliases.kt",
        ANONYMOUS_INTERFACE_PARENT_ALIASES,
    )]));
}

#[test]
fn anonymous_factory_interface_parent_alias_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(
        ANONYMOUS_INTERFACE_PARENT_ALIASES,
        "anonymous_interface_parent_aliases",
    );
}

#[test]
fn receiver_captures_reject_incompatible_explicit_arguments_and_closed_writes() {
    let source = r#"
interface Token<A>
fun <T> Token<T>.echo(value: T): T = value
fun wrongExplicit(value: Token<in Number>) = value.echo<String>("wrong")
fun closedOut(value: Token<out Number>) = value.echo(7)
fun closedStar(value: Token<*>) = value.echo(7)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn closed_receiver_input_named_argument_diagnostics_match_kotlinc() {
    let source = r#"
interface Bucket<A>
fun <T> Bucket<T>.put(prefix: String, value: T) {}
fun closed(value: Bucket<out Number>) = value.put(value = 7, prefix = "ok")
fun star(value: Bucket<*>) = value.put(prefix = "ok", value = 7)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn named_whole_array_varargs_retain_the_mapped_array_slot_in_recovery() {
    let source = r#"
interface Bucket<A>
fun <T> Bucket<T>.put(vararg values: T, prefix: String) {}
fun wrong(value: Bucket<Number>, elements: Array<Number>) =
    value.put(values = elements, prefix = 7)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn closed_receiver_input_nullable_argument_diagnostics_match_kotlinc() {
    let source = r#"
interface Bucket<A>
fun <T> Bucket<T>.put(value: T?) {}
fun allowed(value: Bucket<out Number>, star: Bucket<*>) {
    value.put(null)
    star.put(null)
}
fun closed(value: Bucket<out Number>) = value.put(7)
fun star(value: Bucket<*>) = value.put(7)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn closed_receiver_input_unrelated_argument_diagnostics_match_kotlinc() {
    let source = r#"
interface Bucket<A>
fun <T> Bucket<T>.fixed(value: String) {}
fun <T> Bucket<T>.bottom(value: Nothing) {}
fun unrelated(value: Bucket<out Number>) = value.fixed(7)
fun declaredBottom(value: Bucket<*>) = value.bottom(7)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn closed_receiver_input_context_argument_diagnostics_match_kotlinc() {
    let source = r#"
// LANGUAGE: +ContextParameters
interface Bucket<A>
context(prefix: String)
fun <T> Bucket<T>.put(value: T) {}
context(prefix: String)
fun closed(value: Bucket<out Number>) = value.put(7)
context(prefix: String)
fun star(value: Bucket<*>) = value.put(7)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn direct_receiver_inputs_follow_each_declared_projection() {
    let source = r#"
interface Bucket<A, B>
fun <A, B> Bucket<A, B>.first(value: A) {}
fun <A, B> Bucket<A, B>.second(value: B) {}
fun outThenStar(value: Bucket<out Number, *>) {
    value.first(7)
    value.second(7)
}
fun starThenOut(value: Bucket<*, out Number>) {
    value.first(7)
    value.second(7)
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn an_in_projected_receiver_formal_reads_nothing_from_an_out_projected_argument() {
    // `Expr<out Any>` and `Expr<*>` are `Expr<in S>` only for `S = Nothing`: the extension
    // applies, and its result exposes `Nothing`, as kotlinc reports.
    let source = "open class Expr<T>\n\
fun <S> Expr<in S>.sel(): List<S> = emptyList()\n\
fun f(c: Expr<out Any>): Int = c.sel()\n\
fun g(c: Expr<*>): Int = c.sel()\n";
    let sources = [("Main.kt", source)];
    let reference_args = common::language_directives::kotlinc_args(source);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        [
            "Main.kt:3:32: return type mismatch: expected 'Int', actual 'List<Nothing>'.",
            "Main.kt:4:26: return type mismatch: expected 'Int', actual 'List<Nothing>'.",
        ]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

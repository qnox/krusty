//! Kotlin 2.5's strict equality: an `equals` whose parameter carries an `@EqualityBound`, declared
//! or inherited from the overridden `equals`, reads that parameter as the bound inside its body.
//! The call only reaches the body with such a value because the body opens with
//! `if (this === other) return true` (outside a value class) and `if (other !is Bound) return
//! false`. Each program must answer `OK` from krusty.
//!
//! The contract is the test-only `StrictEquals` language feature, which each program enables with a
//! `LANGUAGE` directive, so it runs on every supported release.

use super::common;

/// `===` returns before the body, and only a value of the bound reaches it.
const IDENTITY_AND_TYPE_GUARDS: &str = "\
// LANGUAGE: +StrictEquals
var calls = 0

open class Base(val n: Int) {
    override fun equals(@EqualityBound(Base::class) other: Any?): Boolean {
        calls++
        return n == other.n
    }
}

class Child(n: Int, val extra: String) : Base(n) {
    override fun equals(@EqualityBound(Child::class) other: Any?): Boolean =
        n == other.n && extra == other.extra
}

fun box(): String {
    val base = Base(1)
    if (base != base) return \"identity\"
    if (calls != 0) return \"identity reached the body: $calls\"
    if (base != Base(1)) return \"equal\"
    if (calls != 1) return \"body calls: $calls\"
    if (Child(1, \"a\") == Base(1)) return \"a Base reached Child.equals\"
    if (Base(1).equals(\"1\")) return \"a String reached Base.equals\"
    if (Base(1).equals(null)) return \"null reached Base.equals\"
    return \"OK\"
}
";

#[test]
fn a_generic_equals_receiver_narrows_by_its_upper_bounds() {
    assert_ok(
        "GenericEqualityBounds",
        include_str!("box_regressions/StrictEqualsGenericReceiverBounds.kt"),
    );
}

#[test]
fn an_equals_overload_does_not_prove_the_any_equals_bound() {
    let source = r#"
// LANGUAGE: +StrictEquals
interface Marker
class A(val payload: Int) : Marker {
    override fun equals(@EqualityBound(A::class) other: Any?): Boolean =
        other is A && payload == other.payload
    override fun hashCode(): Int = payload
    fun equals(other: Marker?): Boolean = other == null
}
fun cannotNarrowOverloadedEquals(receiver: A, value: Marker?) {
    if (receiver.equals(value)) value.payload
}
"#;
    let mut features = krusty::features::LangFeatures::from_environment();
    features.apply_directive("+StrictEquals");
    let diagnostics = common::front_end_diagnostic_records_with_features_for(
        krusty::compilation_target::CompilationTarget::Jvm,
        source,
        &[common::stdlib_jar()],
        None,
        &features,
    );
    let actual: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.severity,
                diagnostic.name,
                diagnostic.span,
                diagnostic.msg.as_str(),
            )
        })
        .collect();
    let payload = (source.find("value.payload").unwrap() + "value.".len()) as u32;
    assert_eq!(
        actual,
        [(
            krusty::diag::Severity::Error,
            Some(krusty::diag::names::UNRESOLVED_REFERENCE),
            krusty::diag::Span::new(payload, payload + "payload".len() as u32),
            "Unresolved reference 'payload' on receiver of type 'Marker?'.",
        )],
        "{diagnostics:?}"
    );
    if kotlinc_admits_equality_bound() {
        let mut args = common::language_directives::kotlinc_args(source);
        args.push("-Xrender-internal-diagnostic-names".into());
        common::assert_error_blocks_match_kotlinc(&[("OverloadedEquals.kt", source)], &args);
    }
}

#[test]
fn a_true_safe_equals_call_uses_the_checked_receiver_intersection() {
    let source = r#"// LANGUAGE: +StrictEquals

interface Left {
    val left: String
    override fun equals(@EqualityBound(Left::class) other: Any?): Boolean
}

interface Right {
    val right: String
    override fun equals(@EqualityBound(Right::class) other: Any?): Boolean
}

fun requiresExecutedSelector(receiver: Any?, value: Any?): String {
    if (receiver is Left? && receiver is Right? && receiver?.equals(value) == true) {
        return value.left + value.right
    }
    return ""
}

fun nullDoesNotProveTrue(receiver: Left?, value: Any?) {
    if (receiver?.equals(value) != false) value.left
}
"#;
    let mut features = krusty::features::LangFeatures::from_environment();
    features.apply_directive("+StrictEquals");
    let diagnostics = common::front_end_diagnostic_records_with_features_for(
        krusty::compilation_target::CompilationTarget::Jvm,
        source,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
        &features,
    );
    let left = (source.find(" != false) value.left").unwrap() + " != false) value.".len()) as u32;
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].severity, krusty::diag::Severity::Error);
    assert_eq!(
        diagnostics[0].name,
        Some(krusty::diag::names::UNRESOLVED_REFERENCE)
    );
    assert_eq!(diagnostics[0].span, krusty::diag::Span::new(left, left + 4));
    if kotlinc_admits_equality_bound() {
        let mut args = common::language_directives::kotlinc_args(source);
        args.push("-Xrender-internal-diagnostic-names".into());
        common::assert_error_blocks_match_kotlinc(&[("SafeEqualityResult.kt", source)], &args);
    }
}

#[test]
fn a_binary_equality_uses_the_checked_receiver_intersection() {
    let source = r#"// LANGUAGE: +StrictEquals

interface Left {
    val left: String
    override fun equals(@EqualityBound(Left::class) other: Any?): Boolean
}

abstract class Right {
    abstract val right: String
    abstract override fun equals(@EqualityBound(Right::class) other: Any?): Boolean
}

fun combined(value: Any?, compared: Any): String {
    if (value is Left? && value is Right? && value == compared) {
        return compared.left + compared.right
    }
    if (value is Right? && value is Left? && value == compared) {
        return compared.right + compared.left
    }
    return "no match"
}

fun deliberatelyWidened(value: Left, compared: Any): String {
    if ((value as Any) == compared) return compared.left
    return "no match"
}
"#;
    let mut features = krusty::features::LangFeatures::from_environment();
    features.apply_directive("+StrictEquals");
    let diagnostics = common::front_end_diagnostic_records_with_features_for(
        krusty::compilation_target::CompilationTarget::Jvm,
        source,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
        &features,
    );
    let left = (source.rfind("compared.left").unwrap() + "compared.".len()) as u32;
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].severity, krusty::diag::Severity::Error);
    assert_eq!(
        diagnostics[0].name,
        Some(krusty::diag::names::UNRESOLVED_REFERENCE)
    );
    assert_eq!(diagnostics[0].span, krusty::diag::Span::new(left, left + 4));
    if kotlinc_admits_equality_bound() {
        let mut args = common::language_directives::kotlinc_args(source);
        args.push("-Xrender-internal-diagnostic-names".into());
        common::assert_error_blocks_match_kotlinc(
            &[("BinaryEqualityIntersection.kt", source)],
            &args,
        );
    }
}

/// An override without the annotation inherits the bound, and with it the guards.
const INHERITED_BOUND: &str = "\
// LANGUAGE: +StrictEquals
open class Base(val n: Int) {
    override fun equals(@EqualityBound(Base::class) other: Any?): Boolean = n == other.n
}

class Overriding(n: Int) : Base(n) {
    override fun equals(other: Any?): Boolean = n == other.n
}

fun box(): String {
    if (Overriding(1) != Base(1)) return \"equal\"
    if (Overriding(1) == Overriding(2)) return \"different\"
    if (Overriding(1) == Any()) return \"an Any reached Overriding.equals\"
    return \"OK\"
}
";

/// A value class has no identity: its `equals` keeps only the type test.
const VALUE_CLASS: &str = "\
// LANGUAGE: +StrictEquals +CustomEqualsInValueClasses
var calls = 0

@JvmInline
value class Id(val raw: Int) {
    override fun equals(@EqualityBound(Id::class) other: Any?): Boolean {
        calls++
        return raw == other.raw
    }
}

fun box(): String {
    val id: Any = Id(1)
    if (id != id) return \"equal\"
    if (calls == 0) return \"an identity guard skipped the value-class body\"
    if (id == 1) return \"an Int reached Id.equals\"
    return \"OK\"
}
";

/// Every program answers `OK`. kotlinc 2.4 rejects `@EqualityBound` ("only available in Kotlin 2.5
/// and newer"), so the comparison with kotlinc runs on the 2.5 release.
fn assert_ok(stem: &str, source: &str) {
    assert_eq!(common::expect_box_run_with_stdlib(source, stem), "OK");
}

#[test]
fn an_equality_bound_equals_returns_before_its_body_for_itself_and_other_types() {
    assert_ok("IdentityAndTypeGuards", IDENTITY_AND_TYPE_GUARDS);
}

#[test]
fn an_inherited_equality_bound_guards_the_overriding_body() {
    assert_ok("InheritedBound", INHERITED_BOUND);
}

#[test]
fn a_generic_equality_bound_reads_its_parameter_as_a_star_projection() {
    assert_ok(
        "ProjectedEqualityBound",
        include_str!("fixtures/ProjectedEqualityBound.kt"),
    );
}

#[test]
fn a_value_class_equality_bound_guards_only_the_type() {
    assert_ok("ValueClassBound", VALUE_CLASS);
}

/// The bound is part of the overridden parameter's declaration, so it crosses a module boundary
/// in `@Metadata`: a consuming module's override without the annotation still reads `other` as
/// the bound. The library is compiled by krusty and consumed by krusty; kotlinc 2.4 rejects `@EqualityBound`, so
/// the kotlinc consumer runs on the 2.5 release.
const LIBRARY_BOUND: &str = "\
// LANGUAGE: +StrictEquals
open class Base(val n: Int) {
    override fun equals(@EqualityBound(Base::class) other: Any?): Boolean = n == other.n
}
";

const CONSUMER_OVERRIDE: &str = "\
// LANGUAGE: +StrictEquals
class Overriding(n: Int) : Base(n) {
    override fun equals(other: Any?): Boolean = n == other.n
}

fun box(): String {
    if (Overriding(1) != Base(1)) return \"equal\"
    if (Overriding(1) == Overriding(2)) return \"different\"
    if (Overriding(1) == Any()) return \"an Any reached Overriding.equals\"
    return \"OK\"
}
";

#[test]
fn a_library_equality_bound_reaches_a_consuming_override() {
    // The library is built by krusty and consumed by krusty alone: the default library
    // cross-check would compile it with kotlinc 2.4, which rejects `@EqualityBound`.
    let library = common::compile_libs_build("LibraryBound", &[("Lib.kt", LIBRARY_BOUND)])
        .expect("krusty builds the library module");
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            CONSUMER_OVERRIDE,
            "Consumer",
            &[library.krusty_out().to_path_buf(), common::stdlib_jar()],
            Some(jdk.as_path()),
        )
        .as_deref(),
        Some("OK"),
        "krusty reads the bound from its own metadata",
    );
}

/// kotlinc 2.4 reports `@EqualityBound` as a declaration of Kotlin 2.5 and newer.
fn kotlinc_admits_equality_bound() -> bool {
    use krusty::kotlin_version::KotlinVersion;
    common::for_reference(&[
        (KotlinVersion::V2_4_21, false),
        (KotlinVersion::V2_5_0, true),
    ])
}

#[test]
fn equality_bound_annotations_require_the_strict_equals_feature() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"import kotlin.EqualityBound as Bound
import kotlin.reflect.KClass

annotation class EqualityBound(val type: KClass<*>)

interface Abstract {
    override fun equals(@Bound(Abstract::class) other: Any?): Boolean
}

class Concrete {
    override fun equals(@Bound(Concrete::class) other: Any?): Boolean = true
}

class OwnAnnotation {
    override fun equals(@EqualityBound(OwnAnnotation::class) other: Any?): Boolean = true
}
"#;
    let args = ["-Xrender-internal-diagnostic-names".into()];
    common::assert_error_blocks_match_kotlinc(&[("DisabledStrictEquals.kt", source)], &args);
}

/// From 2.5.0-RC kotlinc binds the generated `equals` of a data class, data object and value class
/// to its own class under `StrictEquals`; 2.4 leaves it unbound.
fn generated_equals_is_bound() -> bool {
    use krusty::kotlin_version::KotlinVersion;
    common::for_reference(&[
        (KotlinVersion::V2_4_21, false),
        (KotlinVersion::V2_5_0, true),
    ])
}

/// An equality that holds with the generated `equals` as the selected call proves the other
/// operand has the receiver's class. A nullable receiver proves only the nullable class for a
/// nullable operand, and calling `equals` directly narrows as `==` does.
fn generated_bound_narrows() -> String {
    krusty::conformance::prepare_test_source(
        include_str!("box_regressions/StrictEqualsGeneratedBound.kt"),
        krusty::conformance::TestTarget::Jvm,
    )
}

#[test]
fn a_generated_equals_bound_narrows_the_other_operand() {
    let source = generated_bound_narrows();
    let reference_args = common::language_directives::kotlinc_args(&source);
    if generated_equals_is_bound() {
        common::assert_sources_accepted_like_kotlinc(&[("main.kt", &source)], &reference_args);
        assert_ok("GeneratedBoundNarrows", &source);
    } else {
        common::assert_errors_match_kotlinc(&[("main.kt", &source)], &reference_args);
    }
}

/// Only the bound of the selected `equals` narrows its argument: `Any.equals` selected for an
/// `Any` receiver, a user-declared override, and a dependency's data class compiled without
/// `StrictEquals` leave the other operand an `Any` on every release.
const UNBOUND_EQUALS_KEEPS_DECLARED_TYPE: &str = "\
// LANGUAGE: +StrictEquals
data class Point(val x: Int)
data class Custom(val c: Int) {
    override fun equals(other: Any?): Boolean = other is Custom && other.c == c
    override fun hashCode(): Int = c
}

fun anyReceiver(a: Any): Int { if (a != Point(1)) return 0; return a.x }
fun custom(a: Any): Int { if (Custom(1) != a) return 0; return a.c }
fun pair(a: Any): Int { if (Pair(1, 2) != a) return 0; return a.first as Int }
";

#[test]
fn an_unbound_equals_keeps_the_declared_type() {
    common::assert_errors_match_kotlinc(
        &[("main.kt", UNBOUND_EQUALS_KEEPS_DECLARED_TYPE)],
        &common::language_directives::kotlinc_args(UNBOUND_EQUALS_KEEPS_DECLARED_TYPE),
    );
}

/// `Any.equals` selected for an `Any` receiver proves nothing about its argument, even when that
/// argument's class declares an equality bound. kotlinc 2.4 rejects `@EqualityBound`, so the
/// comparison with kotlinc runs on the 2.5 release.
const ANY_RECEIVER_OF_A_BOUND_CLASS: &str = "\
// LANGUAGE: +StrictEquals
open class Base(val n: Int) {
    override fun equals(@EqualityBound(Base::class) other: Any?): Boolean = n == other.n
}

fun anyReceiver(a: Any): Int { if (a == Base(1)) return a.n; return 0 }
";

#[test]
fn an_any_receiver_does_not_narrow_by_its_arguments_bound() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    common::assert_errors_match_kotlinc(
        &[("main.kt", ANY_RECEIVER_OF_A_BOUND_CLASS)],
        &common::language_directives::kotlinc_args(ANY_RECEIVER_OF_A_BOUND_CLASS),
    );
}

/// The generated bound crosses a module boundary in `@Metadata`: kotlinc and krusty both narrow by
/// a krusty-built library's data class when the consumer enables `StrictEquals`.
const LIBRARY_DATA_CLASS: &str = "\
// LANGUAGE: +StrictEquals
package lib
data class Point(val x: Int)
";

const LIBRARY_DATA_CLASS_CONSUMER: &str = "\
// LANGUAGE: +StrictEquals
import lib.Point
fun point(a: Any): Int { if (Point(1) != a) return 0; return a.x }
fun direct(a: Any): Int { if (!Point(1).equals(a)) return 0; return a.x }
fun safe(point: Point?, a: Any): Int { if (point?.equals(a) != true) return 0; return a.x }
";

#[test]
fn a_library_abstract_equality_bound_survives_a_nullable_call() {
    let source = include_str!("box_regressions/multimodule/strictEqualsLibraryBound.kt");
    let modules = krusty::conformance::split_modules(source).expect("a library and a consumer");
    let [(library_name, library_source)] = modules[0].files.as_slice() else {
        panic!("one library source");
    };
    let [(consumer_name, consumer)] = modules[1].files.as_slice() else {
        panic!("one consumer source");
    };
    let library_name = format!("{library_name}.kt");
    let consumer = format!("// LANGUAGE: +StrictEquals\n{consumer}");
    let library_source = format!("// LANGUAGE: +StrictEquals\n{library_source}");
    let library = common::compile_libs_build(
        "AbstractEqualityBound",
        &[(library_name.as_str(), library_source.as_str())],
    )
    .expect("compile the abstract equality bound into dependency metadata");
    let classpath = [library.krusty_out().to_path_buf(), common::stdlib_jar()];
    assert_eq!(
        common::expect_box_run(
            &consumer,
            consumer_name,
            &classpath,
            Some(&common::jdk_modules())
        ),
        "OK",
    );
}

#[test]
fn a_library_generated_equals_bound_narrows_in_the_consumer() {
    let library = common::compile_libs_build("LibraryDataClass", &[("Lib.kt", LIBRARY_DATA_CLASS)])
        .expect("krusty builds the library module");
    let reference_args = common::language_directives::kotlinc_args(LIBRARY_DATA_CLASS_CONSUMER);
    let result = common::compiler_diagnostics_with_reference_args(
        &[("main.kt", LIBRARY_DATA_CLASS_CONSUMER)],
        &[library.krusty_out().to_path_buf()],
        &reference_args,
    );
    let ledger = common::render_errors(&result.reference_stderr);
    assert_eq!(
        common::render_errors(&result.krusty_stderr),
        ledger,
        "krusty's ledger against kotlinc",
    );
    // 2.4 binds nothing, so both report the unresolved `x` on `Any`.
    let narrows = generated_equals_is_bound();
    assert_eq!(
        ledger.is_empty(),
        narrows,
        "kotlinc: {}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code == 0,
        narrows,
        "krusty: {}",
        result.krusty_stderr
    );
}

/// The generated `equals` of a generic data class is bound to the class without type arguments,
/// which kotlinc reads as the class with every argument star-projected: an equality proves the
/// other operand is a `Box<*>`, so its property of the type parameter's type reads as the upper
/// bound `Any?` whatever the receiver's own arguments are (the checked-FIR test at 2.5.0
/// pins that type; this one compares the accepted and rejected programs with kotlinc).
const GENERIC_DATA_CLASS_BOUND: &str = "\
// LANGUAGE: +StrictEquals
data class Box<T>(val t: T)

fun length(a: Box<String>, b: Any): Int { if (a == b) return b.t.length; return 0 }
fun erased(a: Box<String>, b: Any): Int { if (a == b) return b.t.hashCode(); return 0 }
fun star(a: Box<*>, b: Any): Any? { if (a == b) return b.t; return null }
";

#[test]
fn a_generic_data_class_bound_keeps_the_receivers_type_arguments() {
    common::assert_errors_match_kotlinc(
        &[("main.kt", GENERIC_DATA_CLASS_BOUND)],
        &common::language_directives::kotlinc_args(GENERIC_DATA_CLASS_BOUND),
    );
}

#[test]
fn explicit_equality_bounds_require_an_equals_override_and_a_supertype() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"// LANGUAGE: +StrictEquals
interface Target
class Invalid {
    override fun equals(@EqualityBound(Target::class) other: Any?): Boolean = true
}
fun outside(@EqualityBound(Target::class) p: Any?) = p
class Overloaded {
    fun equals(@EqualityBound(Target::class) other: String?): Boolean = true
}
class Allowed: Target {
    override fun equals(@EqualityBound(Target::class) other: Any?): Boolean = true
}
"#;
    let mut args = common::language_directives::kotlinc_args(source);
    args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(&[("ExplicitEqualityBound.kt", source)], &args);
}

#[test]
fn explicit_equality_bounds_must_narrow_the_overridden_contract() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"// LANGUAGE: +StrictEquals
interface Related {
    override fun equals(@EqualityBound(Related::class) other: Any?): Boolean
}

interface Unrelated

interface InvalidOwner {
    override fun equals(@EqualityBound(Unrelated::class) other: Any?): Boolean
}

class Incompatible : Related, Unrelated {
    override fun equals(@EqualityBound(Unrelated::class) other: Any?): Boolean = true
}

interface IncompatibleAbstract : Related, Unrelated {
    override fun equals(@EqualityBound(Unrelated::class) other: Any?): Boolean
}

class Inherited : Related {
    override fun equals(other: Any?): Boolean = true
}

class Narrow : Related {
    override fun equals(@EqualityBound(Narrow::class) other: Any?): Boolean = true
}
"#;
    let mut args = common::language_directives::kotlinc_args(source);
    args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(&[("InheritedEqualityBound.kt", source)], &args);
}

#[test]
fn an_inherited_equality_contract_uses_the_declaration_owner() {
    use krusty::diag::{names, Severity, Span};
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::KotlinVersion;

    let source = include_str!("fixtures/InheritedAndDelegatedEqualityContracts.kt");
    // Run the modeled stable contract even when the provisioned stdlib is from 2.4.21.
    let mut features = LangFeatures::for_release_default(KotlinVersion::V2_5_0);
    features.apply_directive("+StrictEquals");
    let diagnostics = common::front_end_diagnostic_records_with_features_for(
        krusty::compilation_target::CompilationTarget::Jvm,
        source,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
        &features,
    );
    let declaration_span = |declaration: &str| {
        let start = source.find(declaration).unwrap() as u32;
        Span::new(start, start + declaration.len() as u32)
    };
    let expected = [
        (
            names::EQUALITY_BOUND_MISMATCH_BY_DELEGATION,
            "class ForwardFromNarrower(impl: Both) : Left by impl, Right",
            "ForwardFromNarrower",
            " from delegation",
        ),
        (
            names::EQUALITY_BOUND_MISMATCH_ON_INHERITANCE,
            "class InheritedConcrete : Parent(), Right",
            "Parent",
            "",
        ),
        (
            names::EQUALITY_BOUND_MISMATCH_ON_INHERITANCE,
            "enum class InheritedEnum : Right { VALUE }",
            "InheritedEnum",
            "",
        ),
    ];
    assert_eq!(diagnostics.len(), expected.len(), "{diagnostics:#?}");
    for (diagnostic, (name, declaration, owner, delegation)) in diagnostics.iter().zip(expected) {
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.name, Some(name));
        assert_eq!(diagnostic.span, declaration_span(declaration));
        assert_eq!(
            diagnostic.msg,
            format!(
                "'fun equals(other: Any?): Boolean' defined in 'delegation.contract.{owner}' clashes with \
                 'fun equals(other: Any?): Boolean' defined in 'delegation.contract.Right'{delegation}: equality bounds are incompatible."
            ),
        );
    }

    if kotlinc_admits_equality_bound() {
        let mut args = common::language_directives::kotlinc_args(source);
        args.push("-Xrender-internal-diagnostic-names".into());
        common::assert_error_blocks_match_kotlinc(
            &[("InheritedAndDelegatedEqualityContracts.kt", source)],
            &args,
        );
    }
}

#[test]
fn a_generic_inner_class_is_its_own_equality_bound() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"// LANGUAGE: +StrictEquals
class Outer<T : CharSequence>(private val value: T) {
    inner class Inner {
        val content = value
        override fun equals(@EqualityBound(Inner::class) other: Any?): Boolean = true
        fun length(other: Any): Int = if (this == other) other.content.length else 0
    }
}
"#;
    let args = common::language_directives::kotlinc_args(source);
    common::assert_sources_accepted_like_kotlinc(&[("InnerEqualityBound.kt", source)], &args);
}

#[test]
fn equality_bounds_reject_fixed_type_arguments_of_resolved_aliases() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"// LANGUAGE: +StrictEquals
package api

open class Parent<T>
open class Pairing<A, B>
typealias Star = Parent<*>
typealias Forward<T> = Parent<T>
typealias Fixed = Parent<String>
typealias Projected = Parent<out CharSequence>
typealias Partial<T> = Pairing<T, String>

class StarUse : Parent<Int>() {
    override fun equals(@EqualityBound(Star::class) other: Any?): Boolean = true
}
class ForwardUse : Parent<Int>() {
    override fun equals(@EqualityBound(Forward::class) other: Any?): Boolean = true
}
class QualifiedUse : Parent<Int>() {
    override fun equals(@EqualityBound(api.Fixed::class) other: Any?): Boolean = true
}
class FixedUse : Parent<Int>() {
    override fun equals(@EqualityBound(Fixed::class) other: Any?): Boolean = true
}
class ProjectedUse : Parent<Int>() {
    override fun equals(@EqualityBound(Projected::class) other: Any?): Boolean = true
}
class PartialUse : Pairing<Int, String>() {
    override fun equals(@EqualityBound(Partial::class) other: Any?): Boolean = true
}
class NestedUse : Parent<Int>() {
    typealias Self = Parent<String>
    override fun equals(@EqualityBound(Self::class) other: Any?): Boolean = true
}
"#;
    let mut args = common::language_directives::kotlinc_args(source);
    args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(&[("AliasBounds.kt", source)], &args);
}

#[test]
fn a_typealias_does_not_make_an_equality_bound_argument_resolvable() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"// LANGUAGE: +StrictEquals

typealias AliasBound = EqualityBound

class ViaAlias {
    override fun equals(@AliasBound(ViaAlias::class) other: Any?): Boolean = true
}
"#;
    let imported = r#"// LANGUAGE: +StrictEquals

import kotlin.EqualityBound as ImportedBound

class ViaImport {
    override fun equals(@ImportedBound(ViaImport::class) other: Any?): Boolean = true
}
"#;
    let mut args = common::language_directives::kotlinc_args(source);
    args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(
        &[("ViaAlias.kt", source), ("ViaImport.kt", imported)],
        &args,
    );
}

#[test]
fn equality_use_sites_preserve_smartcast_intersections() {
    if !kotlinc_admits_equality_bound() {
        return;
    }
    let source = r#"// LANGUAGE: +StrictEquals

interface A {
    override fun equals(@EqualityBound(A::class) other: Any?): Boolean
}

open class B
open class C {
    override fun equals(@EqualityBound(C::class) other: Any?): Boolean = true
}
class Unrelated

fun suspicious(x: Any, y: Any): Boolean {
    if (x !is A || x !is B || y !is C) return false
    return x == y
}

fun incompatible(x: Any, y: Any): Boolean {
    if (x !is A || x !is B || y !is Unrelated) return false
    return x == y
}

fun compatible(x: Any, y: Any): Boolean {
    if (x !is A || x !is C || y !is B) return false
    return x == y
}

@Suppress("EQUALITY_SUSPICIOUS_BY_EQUALITY_BOUNDS")
fun suppressed(x: Any, y: Any): Boolean {
    if (x !is A || x !is B || y !is C) return false
    return x == y
}
"#;
    let args = common::language_directives::kotlinc_args(source);
    let diagnostics = common::compiler_diagnostics_with_reference_args(
        &[("IntersectionEqualityBounds.kt", source)],
        &[common::stdlib_jar()],
        &args,
    );
    assert_eq!(
        diagnostics.reference_code, 0,
        "{}",
        diagnostics.reference_stderr
    );
    assert_eq!(diagnostics.krusty_code, 0, "{}", diagnostics.krusty_stderr);
    let expected = common::compiler_warnings(&diagnostics.reference_stderr);
    assert_eq!(expected.len(), 2, "{expected:#?}");
    assert_eq!(
        common::compiler_warnings(&diagnostics.krusty_stderr),
        expected
    );
}

#[test]
fn an_equals_override_reports_an_intersection_of_unrelated_inherited_bounds() {
    let source = include_str!("fixtures/InheritedEqualityIntersection.kt");
    let mut features = krusty::features::LangFeatures::for_release_default(
        krusty::kotlin_version::KotlinVersion::V2_5_0,
    );
    features.apply_directive("+StrictEquals");
    let diagnostics = common::front_end_diagnostic_records_with_features_for(
        krusty::compilation_target::CompilationTarget::Jvm,
        source,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
        &features,
    );
    let declaration = "override fun equals(other: Any?): Boolean";
    let offset = source.find(declaration).unwrap() as u32;
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.severity, krusty::diag::Severity::Error);
    assert_eq!(
        diagnostic.name,
        Some(krusty::diag::names::INHERITED_INTERSECTION_EQUALITY_BOUND),
    );
    assert_eq!(
        diagnostic.span,
        krusty::diag::Span::new(offset, offset + declaration.len() as u32),
    );
    assert_eq!(
        diagnostic.msg,
        "Equality bound of 'fun equals(other: Any?): Boolean' is inferred to intersection type 'Ordered & Indexed'. Specify explicit equality bound.",
    );
    if kotlinc_admits_equality_bound() {
        let mut args = common::language_directives::kotlinc_args(source);
        args.push("-Xrender-internal-diagnostic-names".into());
        common::assert_error_blocks_match_kotlinc(
            &[("InheritedEqualityIntersection.kt", source)],
            &args,
        );
    }
}

#[test]
fn structural_equality_diagnostics_match_for_source_and_dependency_classes() {
    if !generated_equals_is_bound() {
        return;
    }
    let library = common::compile_libs_build(
        "StructuralEqualityDependency",
        &[(
            "Dependency.kt",
            "package lib\ndata class Remote(val value: Int)\nannotation class Tag",
        )],
    )
    .expect("compile the structural equality dependency");

    let comparisons = r#"import lib.Remote
import lib.Tag

data class Local(val value: Int)
open class Other

fun crossesDependency(local: Local, remote: Remote) = local == remote
fun checksAnAnnotation(tag: Tag, other: Other) = tag != other
fun usesSmartCast(value: Any, remote: Remote): Boolean {
    if (value !is Local) return false
    return value == remote
}
fun permitsOverlap(local: Local, unknown: Any) = local == unknown
"#;
    for (feature, warning_count) in [
        ("+StrictEqualsForStructuralClasses", 3),
        ("-StrictEqualsForStructuralClasses", 0),
    ] {
        let source = format!("// LANGUAGE: -StrictEquals {feature}\n{comparisons}");
        let args = common::language_directives::kotlinc_args(&source);
        let diagnostics = common::compiler_diagnostics_with_reference_args(
            &[("StructuralComparisons.kt", &source)],
            &[library.krusty_out().to_path_buf(), common::stdlib_jar()],
            &args,
        );
        assert_eq!(
            diagnostics.reference_code, 0,
            "{}",
            diagnostics.reference_stderr
        );
        assert_eq!(diagnostics.krusty_code, 0, "{}", diagnostics.krusty_stderr);
        assert_eq!(
            common::render_errors(&diagnostics.krusty_stderr),
            common::render_errors(&diagnostics.reference_stderr),
        );
        let expected = common::compiler_warnings(&diagnostics.reference_stderr);
        assert_eq!(expected.len(), warning_count, "{expected:#?}");
        assert_eq!(
            common::compiler_warnings(&diagnostics.krusty_stderr),
            expected,
        );
    }
}

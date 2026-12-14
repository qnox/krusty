//! Unresolved supertypes report the first failed segment at the supertype's source span.

use super::common;
use krusty::diag::{DiagSink, DiagnosticNames};
use krusty::frontend::analyze_source_set;
use krusty::libraries::EmptySymbolSource;

fn diags(src: &str) -> Vec<String> {
    common::front_end_diagnostics(src, &[], None)
}

#[test]
fn simple_missing_supertype_reports_name_at_use_site() {
    let ds = diags("class Foo : TotallyMissing {\n  fun b() = 2\n}\n");
    assert_eq!(
        ds,
        vec!["unresolved reference 'TotallyMissing'.".to_string()]
    );
}

#[test]
fn qualified_missing_supertype_reports_first_failing_segment() {
    let ds = diags("class Bar : deep.pkg.Missing3 {\n  fun c() = 3\n}\n");
    assert_eq!(ds, vec!["unresolved reference 'deep'.".to_string()]);
}

#[test]
fn existing_package_missing_class_reports_class_segment() {
    let ds = diags("class B : kotlin.Missing5 {\n  fun b() = 2\n}\n");
    assert_eq!(ds, vec!["unresolved reference 'Missing5'.".to_string()]);
}

#[test]
fn existing_outer_missing_nested_reports_nested_segment() {
    let ds = diags("class Outer\nclass D : Outer.Nope\n");
    assert_eq!(ds, vec!["unresolved reference 'Nope'.".to_string()]);
}

#[test]
fn each_missing_supertype_is_reported_once() {
    let ds = diags("class E : Missing1, Missing2()\n");
    assert_eq!(
        ds,
        vec![
            "unresolved reference 'Missing1'.".to_string(),
            "unresolved reference 'Missing2'.".to_string(),
        ]
    );
}

#[test]
fn qualified_supertype_uses_the_failed_segment_span() {
    let mut diagnostics = DiagSink::new();
    analyze_source_set(
        &["class Bar : deep.pkg.Missing3\n"],
        krusty::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &mut diagnostics,
    );
    let observed = diagnostics
        .diags
        .into_iter()
        .map(|diagnostic| {
            (
                diagnostic.file,
                diagnostic.span.lo,
                diagnostic.span.hi,
                diagnostic.message(DiagnosticNames::Hidden).into_owned(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        observed,
        vec![(0, 12, 16, "unresolved reference 'deep'.".to_string(),)]
    );
}

#[test]
fn failed_segment_is_recorded_per_file() {
    let diagnostics = common::front_end_diagnostics_files(
        &[
            "package a\nclass Outer\nfun f(value: Outer.Nope) = 0\n",
            "package b\nfun g(value: Outer.Nope) = 0\n",
        ],
        &[],
        None,
    );
    assert_eq!(
        diagnostics,
        vec![
            "unresolved reference 'Nope'.",
            "unresolved reference 'Outer'.",
        ]
    );
}

fn assert_matches_kotlinc(source: &str, args: &[&str], expected_errors: &[&str]) {
    let args = args
        .iter()
        .map(|arg| (*arg).to_string())
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics_with_shared_args(
        &[("SupertypeDiagnostics.kt", source)],
        &[common::stdlib_jar()],
        &args,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    let krusty_warnings = common::compiler_warnings(&krusty_output);
    let kotlinc_warnings = common::compiler_warnings(&result.reference_stderr);
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    let rendered = kotlinc_errors
        .iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect::<Vec<_>>();
    assert_eq!(rendered, expected_errors);
    assert!(kotlinc_warnings.is_empty());
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

#[test]
fn local_annotation_classes_match_kotlinc_diagnostics() {
    let source = r#"fun f() {
    annotation class Local
}
class Outer {
    annotation class ValidNested
}
"#;
    assert_matches_kotlinc(
        source,
        &["-Xrender-internal-diagnostic-names"],
        &["2:16: [LOCAL_ANNOTATION_CLASS_ERROR] Annotation class cannot be local."],
    );
}

#[test]
fn uninitialized_and_singleton_supertypes_match_kotlinc_diagnostics() {
    let source = r#"open class OpenBase
object Singleton
class Sub : OpenBase
class SubPrimary() : OpenBase
object Obj : OpenBase
class ExtendObj : Singleton
object ObjExtendObj : Singleton
class ValidBase : OpenBase()
class ValidSecondary : OpenBase {
    constructor() : super()
}
"#;
    assert_matches_kotlinc(
        source,
        &["-Xrender-internal-diagnostic-names"],
        &[
            "3:13: [SUPERTYPE_NOT_INITIALIZED] This type has a constructor, so it must be initialized here.",
            "4:22: [SUPERTYPE_NOT_INITIALIZED] This type has a constructor, so it must be initialized here.",
            "5:14: [SUPERTYPE_NOT_INITIALIZED] This type has a constructor, so it must be initialized here.",
            "6:19: [SINGLETON_IN_SUPERTYPE] Cannot extend an object.",
            "7:23: [SINGLETON_IN_SUPERTYPE] Cannot extend an object.",
        ],
    );
}

#[test]
fn supertype_and_typealias_projections_match_kotlinc_diagnostics() {
    let source = r#"open class C<T>
interface I<T>
typealias CStar = C<*>
typealias CIn = C<in Int>
typealias COut = C<out Int>
typealias COutT<T> = C<out T>
typealias CT<T> = C<T>
typealias IStar = I<*>
typealias CListStar = C<List<*>>

class Test1 : CStar()
class Test2 : CIn()
class Test3 : COut()
class Test5 : COutT<Int>()
class Test6 : IStar
class Test7 : CT<*>()
class Test8 : C<out Int>()
class Test9 : C<in Int>()
class Test10 : I<*>
class ValidNested : CListStar()
"#;
    let alias_msg = "Type alias with type projection ('in', 'out' or '*') in expanded type in constructor call or supertype position. See https://youtrack.jetbrains.com/issue/KT-60305.";
    let immediate_msg = "Projections for immediate arguments of a supertype are prohibited.";
    assert_matches_kotlinc(
        source,
        &["-Xrender-internal-diagnostic-names"],
        &[
            &format!("11:15: [CONSTRUCTOR_OR_SUPERTYPE_ON_TYPEALIAS_WITH_TYPE_PROJECTION_ERROR] {alias_msg}"),
            &format!("12:15: [CONSTRUCTOR_OR_SUPERTYPE_ON_TYPEALIAS_WITH_TYPE_PROJECTION_ERROR] {alias_msg}"),
            &format!("13:15: [CONSTRUCTOR_OR_SUPERTYPE_ON_TYPEALIAS_WITH_TYPE_PROJECTION_ERROR] {alias_msg}"),
            &format!("14:15: [CONSTRUCTOR_OR_SUPERTYPE_ON_TYPEALIAS_WITH_TYPE_PROJECTION_ERROR] {alias_msg}"),
            &format!("15:15: [CONSTRUCTOR_OR_SUPERTYPE_ON_TYPEALIAS_WITH_TYPE_PROJECTION_ERROR] {alias_msg}"),
            &format!("16:18: [PROJECTION_IN_IMMEDIATE_ARGUMENT_TO_SUPERTYPE] {immediate_msg}"),
            &format!("17:17: [PROJECTION_IN_IMMEDIATE_ARGUMENT_TO_SUPERTYPE] {immediate_msg}"),
            &format!("18:17: [PROJECTION_IN_IMMEDIATE_ARGUMENT_TO_SUPERTYPE] {immediate_msg}"),
            &format!("19:18: [PROJECTION_IN_IMMEDIATE_ARGUMENT_TO_SUPERTYPE] {immediate_msg}"),
        ],
    );
}

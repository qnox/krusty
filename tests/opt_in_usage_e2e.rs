//! kotlinc's opt-in checks: a use of a declaration whose markers are `@RequiresOptIn` annotation
//! classes reports at the use site unless the marker or `@OptIn(Marker::class)` is in force around
//! it, or the compiler was given `-opt-in=Marker`. The marker's level decides error or warning.

use super::common;

const MARKERS: &str = "@RequiresOptIn
annotation class A

@RequiresOptIn
annotation class B

@RequiresOptIn(level = RequiresOptIn.Level.WARNING, message = \"Be careful\")
annotation class Careful
";

fn source(body: &str) -> String {
    format!("{MARKERS}\n{body}")
}

#[test]
fn marked_declarations_report_at_each_use() {
    let src = source(
        "@A fun marked() = 1
@A class Exp { fun m() = 2; class Nested { fun n() = 3 } }
@A val prop = 4
@A object Obj { fun f() = 5 }
@B class Holder { companion object { fun create() = 6 } }
@A fun Int.ext() = 7
class Plain { @A fun member() = 8; @A val field = 9 }

fun use(plain: Plain) {
    marked()
    Exp().m()
    Exp.Nested().n()
    prop
    Obj.f()
    Holder.create()
    1.ext()
    plain.member()
    plain.field
    val reference = plain::member
}
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn signature_types_type_arguments_and_supertypes_need_the_marker() {
    let src = source(
        "@A interface Api
@A open class Base
@A class Exp

open class Plain
class C1 : Base(), Api
class C2 : Api, Plain()
class C3 : Comparable<Exp> { override fun compareTo(other: Exp) = 0 }

fun mk(): Exp? = null
fun take(e: Exp?) {}
fun <T> id(t: T) = t
fun <T> none(): List<T>? = null

class Holder { val typed: Exp? = null }

fun use(h: Holder, e: Exp) {
    mk()
    take(null)
    id<Exp?>(null)
    h.typed
    e
    val local: List<Exp>? = none()
}
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn enclosing_opt_in_accepts_the_marker() {
    let src = source(
        "@A fun a() = 1
@B fun b() = 2
@A class Exp

@OptIn(A::class, B::class)
fun accepted() {
    a()
    val f = { b() }
    fun local() = a()
}

@OptIn(A::class)
class AcceptedClass {
    fun m() = a()
    inner class In { fun n(e: Exp) = e }
    class Nested { fun n(e: Exp) = e }
}

@A fun propagates() = a()

fun statements() {
    @OptIn(B::class) val x = b()
    val y = @OptIn(B::class) b()
    a()
}
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn an_accessor_opt_in_covers_only_that_accessor() {
    let src = source(
        "@A fun a() = \"a\"
fun <T> call(f: () -> T): T = f()

class Accessors {
    val own: String
        @OptIn(A::class)
        get() = a()

    @get:OptIn(A::class)
    val getSite: String
        get() = a()

    @get:OptIn(A::class)
    val getSiteInitializer: String = a()

    @get:OptIn(A::class)
    var getSiteSetter: String
        get() = a()
        set(value) { a() }

    @set:OptIn(A::class)
    var setSite: String
        get() = a()
        set(value) { a() }

    var ownSetter: String = \"\"
        @OptIn(A::class)
        set(value) { field = a() + value }

    val lambdaInGetter: String
        @OptIn(A::class)
        get() = call { a() }
}

val topLevel: String
    @OptIn(A::class)
    get() { return a() }
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn an_opt_in_on_a_lambdas_trailing_value_covers_that_value() {
    let src = source(
        "@A fun a() = 1
fun <T> call(f: () -> T): T = f()

fun trailing() = call {
    @OptIn(A::class)
    a()
}

fun afterStatements() = call {
    val first = 1
    @OptIn(A::class)
    first + a()
}

fun onlyTheAnnotatedStatement() = call {
    a()
    @OptIn(A::class)
    a()
}
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn an_opt_in_on_a_bare_branch_value_covers_that_value() {
    let src = source(
        "@A fun a() = 1
@A class Exp { fun m() = 2 }

fun whenBranch(kind: String) = when (kind) {
    \"covered\" -> @OptIn(A::class) a()
    \"member\" -> @OptIn(A::class) Exp().m()
    \"uncovered\" -> a()
    else -> 0
}

fun ifBranch(flag: Boolean) = if (flag) @OptIn(A::class) a() else a()
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn enclosing_opt_in_reaches_members_of_an_anonymous_object() {
    let src = source(
        "@A fun experimental(): Int = 1

@OptIn(A::class)
class AcceptedAnonymous {
    fun read(): Int {
        val receiver = object {
            inner class Inner { fun value(): Int = experimental() }
            fun value(): Int = Inner().value()
        }
        return receiver.value()
    }
}

class RejectedAnonymous {
    fun read(): Int {
        val receiver = object {
            inner class Inner { fun value(): Int = experimental() }
            fun value(): Int = Inner().value()
        }
        return receiver.value()
    }
}
",
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

#[test]
fn file_opt_in_accepts_the_marker() {
    let src = format!(
        "@file:OptIn(A::class)\n{}",
        source(
            "@A fun a() = 1
@B fun b() = 2

fun use() {
    a()
    b()
}
"
        )
    );
    common::assert_errors_match_kotlinc(&[("main.kt", &src)], &[]);
}

/// An element's policies cover the arguments of its own annotations, before or after them.
#[test]
fn an_elements_own_policies_cover_its_annotation_arguments() {
    let src = "@RequiresOptIn annotation class M
@M const val C = \"x\"
annotation class Foo(val s: String)
@Foo(C) @OptIn(M::class) fun f() {}
@OptIn(M::class) @Foo(C) fun g() {}
@Deprecated(\"d\") const val D = \"y\"
@Foo(D) @Suppress(\"DEPRECATION\") fun h() {}
fun s() {
    @Foo(C) @OptIn(M::class) val x = 1
}
";
    common::assert_sources_accepted_like_kotlinc(&[("main.kt", src)], &[]);
}

/// A marker in another package, for the opt-ins below that name it through an import alias or a
/// qualified class literal.
const PACKAGED_MARKER: &str = "package p

@RequiresOptIn
annotation class M

@M fun exp() = 1
";

#[test]
fn an_opt_in_through_an_import_alias_accepts_the_marker() {
    let main = "import p.exp
import p.M as Alias

@OptIn(Alias::class)
fun viaAlias() = exp()

fun statementAlias() {
    @OptIn(Alias::class) val x = exp()
    val y = @OptIn(Alias::class) exp()
}
";
    let file_level = "@file:OptIn(Alias::class)

import p.exp
import p.M as Alias

fun fileLevel() = exp()
";
    common::assert_sources_accepted_like_kotlinc(
        &[
            ("markers.kt", PACKAGED_MARKER),
            ("main.kt", main),
            ("file_level.kt", file_level),
        ],
        &[],
    );
}

/// A class literal's receiver is an expression resolved left to right: a local or property named
/// like the marker's package wins the root, so `p.M::class` names nothing and accepts nothing.
#[test]
fn a_value_root_shadows_the_package_of_an_opt_in_marker() {
    let main = "import p.exp

fun shadowedByLocal() {
    val p = \"local\"
    @OptIn(p.M::class) val x = exp()
}

class Holder {
    val p = 0
    fun shadowedByProperty() {
        @OptIn(p.M::class) val y = exp()
    }
    @OptIn(p.M::class)
    fun declarationShadowedByProperty() = exp()
}

@OptIn(p.M::class)
fun qualified() = exp()
";
    common::assert_errors_match_kotlinc(&[("markers.kt", PACKAGED_MARKER), ("main.kt", main)], &[]);
}

#[test]
fn compiler_opt_in_accepts_the_marker() {
    let src = format!(
        "// OPT_IN: A, Outer.Nested\n{}",
        source(
            "class Outer {
    @RequiresOptIn
    annotation class Nested
}

@A fun a() = 1
@B fun b() = 2
@Outer.Nested fun nested() = 3

fun use() {
    a()
    b()
    nested()
}
"
        )
    );
    common::assert_errors_match_kotlinc(
        &[("main.kt", &src)],
        &["-opt-in=A".to_string(), "-opt-in=Outer.Nested".to_string()],
    );
}

#[test]
fn contract_builders_need_experimental_contracts() {
    let src = "import kotlin.contracts.*

fun contracted(v: Any?): Boolean {
    contract { returns(true) implies (v != null) }
    return v != null
}
";
    common::assert_errors_match_kotlinc(&[("main.kt", src)], &[]);
}

#[test]
fn warning_level_markers_warn_with_their_message() {
    let src = source(
        "@Careful fun careful() = 1

fun use() = careful()
",
    );
    let result = common::compiler_diagnostics(&[("main.kt", &src)], &[]);
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(
        result.krusty_code, 0,
        "{}{}",
        result.krusty_stdout, result.krusty_stderr
    );
    let reference = common::compiler_warnings(&result.reference_stderr);
    assert_eq!(
        reference,
        [common::CompilerError {
            file: "main.kt".to_string(),
            line: 12,
            column: 13,
            message: "be careful".to_string(),
        }]
    );
    assert_eq!(common::compiler_warnings(&result.krusty_stderr), reference);
    assert_eq!(common::compiler_errors(&result.krusty_stderr), []);
}

#[test]
fn in_process_compilation_keeps_warnings_without_treating_them_as_errors() {
    let src = source(
        "@Careful fun preview() = 1

fun box(): String { preview(); return \"OK\" }
",
    );
    let classpath = [common::stdlib_jar()];
    assert!(
        common::compile_in_process(&src, "InProcessWarning", &classpath, None).is_some(),
        "a warning must not reject an in-process compilation"
    );
    assert_eq!(
        common::compile_in_process_diagnostics(&src, "InProcessWarning", &classpath, None),
        ["be careful"],
        "the diagnostic helper must not hide a successful compilation's warning"
    );
}

#[test]
fn suppressing_the_opt_in_diagnostic_accepts_the_use() {
    let src = format!(
        "@file:Suppress(\"OPT_IN_USAGE_ERROR\")\n{}",
        source(
            "@A fun a() = 1

@Suppress(\"OPT_IN_USAGE_ERROR\")
fun local() = a()

fun use() = a()
"
        )
    );
    common::assert_accepted_like_kotlinc(&src);
}

#[test]
fn contract_builders_are_checked_like_calls() {
    let src = "@file:OptIn(kotlin.contracts.ExperimentalContracts::class)
import kotlin.contracts.*

fun runOnce(action: () -> Unit) {
    contract { callsInPlace(action, InvocationKind.EXACTLY_ONCE) }
    action()
}

fun nonNull(v: Any?): Boolean {
    contract { returns(true) implies (v != null) }
    return v != null
}
";
    common::assert_accepted_like_kotlinc(src);
}

#[test]
fn an_unresolved_compiler_opt_in_marker_warns_once_per_compilation() {
    let accepted = [
        ("first.kt", "// OPT_IN: no.such.Marker\nfun first() = 1\n"),
        ("second.kt", "// OPT_IN: no.such.Marker\nfun second() = 2\n"),
    ];
    let arguments = ["-opt-in=no.such.Marker".to_string()];
    let result = common::compiler_diagnostics_with_reference_args(&accepted, &[], &arguments);
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(
        result.krusty_code, 0,
        "{}{}",
        result.krusty_stdout, result.krusty_stderr
    );
    let reference = common::compiler_module_warnings(&result.reference_stderr);
    assert_eq!(
        reference,
        ["opt-in requirement marker 'no.such.Marker' is unresolved. Make sure it's present in the \
          module dependencies."]
    );
    assert_eq!(
        common::compiler_module_warnings(&result.krusty_stderr),
        reference
    );
    assert_eq!(common::compiler_warnings(&result.krusty_stderr), []);
    assert_eq!(common::compiler_errors(&result.krusty_stderr), []);

    // A failed compilation reports its errors only.
    let rejected = [(
        "main.kt",
        "// OPT_IN: no.such.Marker\nfun f(): Int = \"x\"\n",
    )];
    let result = common::compiler_diagnostics_with_reference_args(&rejected, &[], &arguments);
    common::expect_identical_rejection(&result, "unresolved marker beside an error");
    assert_eq!(
        common::compiler_module_warnings(&result.reference_stderr),
        Vec::<String>::new()
    );
    assert_eq!(
        common::compiler_module_warnings(&result.krusty_stderr),
        Vec::<String>::new()
    );
}

const COLLECTION_LITERALS_MARKER: &str = "package kotlin

@RequiresOptIn
annotation class ExperimentalCollectionLiteralsApi

@ExperimentalCollectionLiteralsApi
fun factory() = 1

@RequiresOptIn
annotation class OtherMarker

@OtherMarker
fun other() = 2
";

/// `+CollectionLiterals` accepts `kotlin.ExperimentalCollectionLiteralsApi` and no other marker.
///
/// kotlinc 2.5 accepts the marker under the feature (`FirOptInUsageBaseChecker`); the 2.4.x
/// checker has no such exemption, so this expectation is krusty's own ledger and the kotlinc
/// comparison for it runs on the 2.5 lane (the feature-off case below compares on every release).
#[test]
fn collection_literals_feature_accepts_only_its_own_marker() {
    let allow_kotlin_package = vec![
        "-Xallow-kotlin-package".to_string(),
        "-Xcollection-literals".to_string(),
    ];
    let enabled = "// LANGUAGE: +CollectionLiterals
fun use() {
    kotlin.factory()
    kotlin.other()
}
";
    assert_eq!(
        common::krusty_error_ledger_with_args(
            &[
                ("marker.kt", COLLECTION_LITERALS_MARKER),
                ("main.kt", enabled),
            ],
            &allow_kotlin_package,
        ),
        ["main.kt:4:12: this declaration needs opt-in. Its usage must be marked with '@kotlin.OtherMarker' or '@OptIn(kotlin.OtherMarker::class)'"]
    );
}

/// Without the feature the marker is an ordinary `@RequiresOptIn` one.
#[test]
fn the_marker_needs_opt_in_without_collection_literals() {
    let allow_kotlin_package = vec!["-Xallow-kotlin-package".to_string()];
    let disabled = "fun use() {
    kotlin.factory()
}
";
    common::assert_errors_match_kotlinc(
        &[
            ("marker.kt", COLLECTION_LITERALS_MARKER),
            ("main.kt", disabled),
        ],
        &allow_kotlin_package,
    );
}

#[test]
fn annotation_applications_check_the_annotation_classifiers_opt_in() {
    let uses = r#"@Experimental fun directMarker() {}
@RequiresMarker class ClassUse
@RequiresMarker fun functionUse() {}
fun typeUse(): @RequiresMarker String = ""
fun localUse() {
    @RequiresMarker val value = ""
}
@OptIn(Experimental::class)
@RequiresMarker class ScopeOptedIn
@RequiresMarker
@OptIn(Experimental::class)
class ScopeOptedInAfterUse
@RequiresMarker
@Suppress("OPT_IN_USAGE_ERROR")
class ScopeSuppressedAfterUse
@Suppress("OPT_IN_USAGE_ERROR")
@RequiresMarker class ScopeSuppressed
"#;
    let opted_in = r#"@file:OptIn(Experimental::class)
@RequiresMarker class FileOptedIn
"#;
    let declarations = r#"@RequiresOptIn
annotation class Experimental

@Experimental
@Target(AnnotationTarget.CLASS, AnnotationTarget.FUNCTION, AnnotationTarget.TYPE, AnnotationTarget.LOCAL_VARIABLE)
annotation class RequiresMarker
"#;
    common::assert_errors_match_kotlinc(
        &[
            ("Uses.kt", uses),
            ("OptedIn.kt", opted_in),
            ("Declarations.kt", declarations),
        ],
        &[],
    );
}

#[test]
fn annotation_opt_in_respects_constructor_parameter_and_accessor_scopes() {
    let source = r#"@RequiresOptIn
annotation class Experimental

@Experimental
@Target(AnnotationTarget.VALUE_PARAMETER, AnnotationTarget.PROPERTY_GETTER, AnnotationTarget.PROPERTY_SETTER)
annotation class RequiresMarker

class Primary @OptIn(Experimental::class) constructor(@RequiresMarker value: Int)

class Secondary {
    @OptIn(Experimental::class)
    constructor(@RequiresMarker value: Int)
}

class PrimaryParam(@RequiresMarker @OptIn(Experimental::class) value: Int)

class SecondaryParam {
    constructor(@RequiresMarker @OptIn(Experimental::class) value: Int)
}

fun parameter(@RequiresMarker @OptIn(Experimental::class) value: Int) = value

fun functionOpted(@RequiresMarker value: Int) = value
@OptIn(Experimental::class)
fun functionCoversParameter(@RequiresMarker value: Int) = value

@get:RequiresMarker
@get:OptIn(Experimental::class)
val propertySite: Int get() = 0

@set:RequiresMarker
@set:OptIn(Experimental::class)
var setterSite: Int = 0

@setparam:RequiresMarker
@set:OptIn(Experimental::class)
var setterParamSite: Int = 0

var directSetter: Int = 0
    @RequiresMarker
    @OptIn(Experimental::class)
    set(@RequiresMarker value) { field = value }

var isolatedGetter: Int = 0
    @RequiresMarker
    get() = field
    @OptIn(Experimental::class)
    set(value) { field = value }
"#;
    common::assert_errors_match_kotlinc(&[("Extra.kt", source)], &[]);
}

#[test]
fn type_annotation_opt_in_respects_its_host_and_type_use_policies() {
    let source = r#"@RequiresOptIn
annotation class Experimental

@Experimental
@Target(AnnotationTarget.TYPE)
annotation class RequiresMarker

@OptIn(Experimental::class)
fun top(): @RequiresMarker String = ""

fun rejected(): @RequiresMarker String = ""

@OptIn(Experimental::class)
val property: @RequiresMarker String = ""

class Member {
    @OptIn(Experimental::class)
    fun method(): @RequiresMarker String = ""

    @OptIn(Experimental::class)
    val field: @RequiresMarker String = ""
}

class Primary @OptIn(Experimental::class) constructor(value: @RequiresMarker Int)

class Secondary {
    @OptIn(Experimental::class)
    constructor(value: @RequiresMarker Int)
}

fun nested(): @RequiresMarker @Suppress("OPT_IN_USAGE_ERROR") String = ""
"#;
    common::assert_errors_match_kotlinc(&[("TypeScopes.kt", source)], &[]);
}

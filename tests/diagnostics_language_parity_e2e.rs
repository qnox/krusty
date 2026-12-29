//! Exact shared-language diagnostic wording and location parity with kotlinc.

use super::common;
use super::diagnostics_parity_support::{errors, first_error};

#[test]
fn shared_diagnostic_wording_matches_kotlinc() {
    let source = "fun breakOutside() { break }\n\
                  fun continueOutside() { continue }\n\
                  fun varargs(vararg first: Int, vararg second: Int) {}\n\
                  open class Base\n\
                  class Derived : Base() { override fun absent() {} }\n\
                  val topLevelThis: Any = this\n\
                  class ConstructorThis(val value: Any = this)";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("SharedDiagnostics.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        [
            "'break' and 'continue' are only allowed inside loops.",
            "'break' and 'continue' are only allowed inside loops.",
            "multiple vararg parameters are prohibited.",
            "multiple vararg parameters are prohibited.",
            "'absent' overrides nothing.",
            "'this' is not defined in this context.",
            "cannot access '<this>' before the instance has been initialized.",
        ]
    );
}

/// An inline function's inlinable parameter may only be invoked or passed on to an inline
/// parameter of another inline function. Every other read is `USAGE_IS_NOT_INLINABLE`: an
/// argument of a non-inline function (also through a safe call) or of a `noinline` parameter, the
/// receiver of a safe call, `!!` or an extension call, and a value stored in a local. A `noinline`
/// parameter is an ordinary value, and a contract only names the parameter.
#[test]
fn an_inline_parameter_is_only_invoked_or_inlined_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "InlineParameterUsage.kt",
            "fun plain(f: (Int) -> Unit): (Int) -> Int = { it }\n\
             inline fun inlined(f: (Int) -> Unit): (Int) -> Int = { it }\n\
             inline fun takesNoinline(noinline f: (Int) -> Unit) = f\n\
             inline fun ((Int) -> Unit).extension() {}\n\
             class Box {\n\
             \x20   inline fun call(f: (Int) -> Unit) { f(0) }\n\
             \x20   fun plainCall(f: (Int) -> Unit) { f(0) }\n\
             }\n\
             inline fun safe(box: Box?, i: Int?, s: (Int) -> Unit) {\n\
             \x20   box?.call(s)\n\
             \x20   box?.plainCall(s)\n\
             \x20   i?.let(s)\n\
             }\n\
             inline fun use(s: (Int) -> Unit, noinline n: ((Int) -> Unit)?, noinline k: (Int) -> Unit) {\n\
             \x20   plain(s)\n\
             \x20   inlined(s)\n\
             \x20   takesNoinline(s)\n\
             \x20   s(1)\n\
             \x20   s.invoke(2)\n\
             \x20   s?.invoke(3)\n\
             \x20   s!!.invoke(4)\n\
             \x20   s.extension()\n\
             \x20   val t = s\n\
             \x20   plain(k)\n\
             \x20   plain(n ?: {})\n\
             \x20   run { s(5) }\n\
             \x20   listOf(1).forEach(s)\n\
             \x20   if (t != k) println(t)\n\
             }\n\
             @OptIn(kotlin.contracts.ExperimentalContracts::class)\n\
             inline fun once(s: () -> Unit) {\n\
             \x20   kotlin.contracts.contract { callsInPlace(s, kotlin.contracts.InvocationKind.EXACTLY_ONCE) }\n\
             \x20   s()\n\
             }\n",
        )],
        &[],
    );
}

/// The forwarded-lambda program the box suite once ran: `c` passes its inlinable parameter to the
/// non-inline `callIt`, which needs it as a value, so kotlinc rejects the whole input. The runtime
/// behaviour is covered by the box suite's `noinline` variant.
#[test]
fn an_inline_parameter_forwarded_to_a_non_inline_function_is_rejected_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "InlineLambdaForwarded.kt",
            "inline fun a(f: () -> Int): Int = f()\n\
             inline fun b(f: () -> Int): Int = a(f) + 1\n\
             fun callIt(f: () -> Int): Int = f()\n\
             inline fun c(f: () -> Int): Int = callIt(f) * 2\n\
             fun box(): String {\n\
             \x20   if (b { 5 } != 6) return \"f0\"\n\
             \x20   if (c { 7 } != 14) return \"f1\"\n\
             \x20   return \"OK\"\n\
             }\n",
        )],
        &[],
    );
}

#[test]
fn prohibited_script_returns_match_kotlinc() {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    for (filename, source) in [
        ("ReturnStatement.kts", "return"),
        ("ReturnExpression.kts", "null ?: return"),
    ] {
        let stem = filename.strip_suffix(".kts").expect("a script file name");
        let input = krusty::frontend::SourceInput::kotlin_script(source).with_file_stem(stem);
        let krusty_diagnostics = common::front_end_diagnostics_inputs(
            &[input],
            std::slice::from_ref(&stdlib),
            Some(jdk.as_path()),
        );
        let (reference_code, reference_stderr) =
            common::kotlinc_named_source_result(filename, source);
        assert_ne!(
            reference_code, 0,
            "kotlinc unexpectedly accepted {source:?}"
        );
        let reference_error = first_error(&reference_stderr)
            .unwrap_or_else(|| panic!("kotlinc emitted no location diagnostic for {source:?}"));
        assert_eq!(
            krusty_diagnostics,
            [reference_error.message],
            "script source: {source:?}"
        );
        assert_eq!(
            krusty_diagnostics,
            ["'return' is prohibited here."],
            "script source: {source:?}"
        );
    }
}

#[test]
fn inherited_override_visibility_access_matches_kotlinc() {
    // An override written without a visibility modifier keeps the overridden member's visibility:
    // `plain` is protected in `Simple`, so the external call is rejected with the protected-member
    // diagnostic naming the subclass that now declares it.
    let source = "open class Base {\n\
                  \x20   protected open fun plain(): Int = 1\n\
                  }\n\
                  class Simple : Base() {\n\
                  \x20   override fun plain(): Int = 2\n\
                  }\n\
                  fun use(): Int = Simple().plain()\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("InheritedOverrideVisibility.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        ["cannot access 'fun plain(): Int': it is protected in 'Simple'."],
    );
}

#[test]
fn internal_override_visibility_access_matches_kotlinc_across_modules() {
    // An override written without a visibility modifier keeps the overridden member's `internal`,
    // so a dependent module cannot call it. Both compilers reject at the callee with the same
    // complete diagnostic.
    let lib = "open class Base {\n\
               \x20   internal open fun f(): Int = 1\n\
               }\n\
               class Derived : Base() {\n\
               \x20   override fun f(): Int = 2\n\
               }\n";
    let Some(library) = common::kotlinc_lib_out(&[("Lib.kt", lib)]) else {
        return;
    };
    let classpath = [library, common::stdlib_jar()];
    let result = common::compiler_diagnostics(
        &[("Use.kt", "fun use(): Int = Derived().f()\n")],
        &classpath,
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        kotlinc_errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        ["cannot access 'fun f(): Int': it is internal in 'Derived'."],
    );
}

#[test]
fn local_override_visibility_access_matches_kotlinc() {
    // kotlinc rejects the enclosing function's read of the local class's inherited-`protected`
    // override; the emitted class itself already carries the inherited visibility (see
    // `method_access_flags_e2e::local_override_keeps_overridden_visibility_like_kotlinc`).
    let source = "open class Base {\n\
                  \x20   protected open fun f(): Int = 1\n\
                  }\n\
                  fun box(): String {\n\
                  \x20   class Local : Base() {\n\
                  \x20       override fun f(): Int = 2\n\
                  \x20   }\n\
                  \x20   val touched = Local().f()\n\
                  \x20   return if (touched == 2) \"OK\" else \"fail\"\n\
                  }\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("LocalOverrideAccess.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        kotlinc_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [(
            8,
            27,
            "cannot access 'fun f(): Int': it is protected in file."
        )],
    );
}

/// An initializer has no function to return from: an `init` block, in a class as in an enum
/// entry, and a property initializer, top-level as in a class.
#[test]
fn an_initializer_return_is_prohibited_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "Init.kt",
            "val top: Int = null ?: return\n\
             class C {\n\
             \x20   val member: Int = null ?: return\n\
             \x20   init { return }\n\
             }\n\
             enum class E {\n\
             \x20   A {\n\
             \x20       init { if (true) return }\n\
             \x20   };\n\
             }\n",
        )],
        &[],
    );
}

/// A `return` ends a script, except in a property initializer and in the statement the script
/// ends with, which kotlinc reads as the script's result when it is an expression in kotlinc's
/// tree: a `return` or a `for` loop, but not a `while` loop or a statement followed by a declaration.
#[test]
fn a_script_return_is_prohibited_in_its_result_position_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[
            (
                "Positions.kts",
                "if (args.isEmpty()) return\n\
                 val x: Int = null ?: return\n\
                 println(x)\n\
                 for (a in args) return\n",
            ),
            ("Trailing.kts", "println(1)\nreturn\n"),
            ("Declared.kts", "println(1)\nreturn\nfun g() {}\n"),
            ("Looped.kts", "println(1)\nwhile (true) return\n"),
        ],
        &[],
    );
}

/// Only a contextual one-parameter function type introduces a lambda's implicit `it`. Without one
/// (an `Any` expectation, a `() -> R` parameter, a conditional branch, or no expectation at all) a
/// lambda that omits its parameter list declares no parameter and `it` is unresolved. A lexical
/// `it` is still captured, and a contextual one-parameter function type still binds it.
#[test]
fn implicit_it_needs_a_one_parameter_function_type_like_kotlinc() {
    let source = "fun take(f: () -> Unit) {}\n\
                  fun anyExpected() { val f: Any = { it } }\n\
                  fun noParameters() { take { it } }\n\
                  fun branch() { val g = if (true) { { it } } else null }\n\
                  fun bare() { val f = { it.toString() } }\n\
                  fun captured(it: Int) = { it + 1 }\n\
                  fun contextual() = listOf(1).map { { it } }";
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("ImplicitIt.kt", source)], std::slice::from_ref(&stdlib));
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, errors(&result.reference_stderr));
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (2, 36, "unresolved reference 'it'."),
            (3, 29, "unresolved reference 'it'."),
            (4, 38, "unresolved reference 'it'."),
            (5, 24, "unresolved reference 'it'."),
        ]
    );
}

/// A lambda that omits its parameter list fits both `() -> Unit` and `(Int) -> Unit`, whether or
/// not its body spells `it`, so the call is ambiguous. A written parameter list, even an empty
/// `{ -> }`, fixes the arity and selects one overload.
#[test]
fn lambda_arity_comes_from_its_written_parameter_list_like_kotlinc() {
    let source = "fun f(g: () -> Unit) = 0\n\
                  fun f(g: (Int) -> Unit) = 1\n\
                  fun spelled() = f { it }\n\
                  fun empty() = f { }\n\
                  fun arrow(): Int = f { -> }\n\
                  fun named(): Int = f { x -> }";
    let sources = [("LambdaArity.kt", source)];
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(&sources, std::slice::from_ref(&stdlib));
    assert_eq!(
        result.reference_code, 1,
        "kotlinc: {}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 1,
        "krusty: {}{}",
        result.krusty_stdout, result.krusty_stderr
    );
    let expected = common::reference_error_blocks(&sources, &[]);
    assert_eq!(
        common::krusty_error_blocks_with_args(&sources, &[]),
        expected
    );
    assert_eq!(
        expected,
        [
            "LambdaArity.kt:3:17: overload resolution ambiguity between candidates:",
            "| fun f(g: () -> Unit): Int",
            "| fun f(g: (Int) -> Unit): Int",
            "LambdaArity.kt:3:21: unresolved reference 'it'.",
            "LambdaArity.kt:4:15: overload resolution ambiguity between candidates:",
            "| fun f(g: () -> Unit): Int",
            "| fun f(g: (Int) -> Unit): Int",
        ]
    );
}

/// Every contextual one-parameter function type still binds `it`.
#[test]
fn implicit_it_with_a_one_parameter_function_type_runs_like_kotlinc() {
    let source = include_str!("box_regressions/implicitItContext.kt");
    assert_eq!(common::kotlinc_box_result(source), "OK");
    common::expect_box_ok_with_stdlib(source, "ImplicitItContext");
}

/// A lambda whose selected parameter is a bare type parameter is analysed standalone, and its
/// natural function type infers that parameter, as kotlinc does.
#[test]
fn a_lambda_for_a_bare_type_parameter_infers_it_like_kotlinc() {
    let source = include_str!("box_regressions/lambdaToBareTypeParameter.kt");
    assert_eq!(common::kotlinc_box_result(source), "OK");
    common::expect_box_ok_with_stdlib(source, "LambdaToBareTypeParameter");
}

/// A SAM conversion takes the method's parameters as a function type takes its own, so a lambda's
/// written parameter type must be a supertype of each. A star-projected SAM method takes the
/// projection's upper bound (`Any!`, `Any?`), unlike a star-projected `Function1`, whose
/// parameter is `Nothing` and so takes `{ i: Int -> i }`.
#[test]
fn a_sam_lambda_with_written_parameter_types_fits_the_method_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "SamLambdaParameters.kt",
            "fun interface F<R, P> { fun execute(p: P): R }\n\
             fun bar1(x: java.util.function.Function<*, *>) {}\n\
             fun bar2(x: Function1<*, *>) {}\n\
             fun bar3(x: F<*, *>) {}\n\
             fun bar4(x: java.util.function.Function<Any?, Any?>) {}\n\
             fun bar5(x: F<Any?, Int>) {}\n\
             fun test() {\n\
             \x20   bar1 { i: Int -> i }\n\
             \x20   bar2 { i: Int -> i }\n\
             \x20   bar3 { i: Int -> i }\n\
             \x20   bar4 { i: Int -> i }\n\
             \x20   bar5 { i: Int -> i }\n\
             \x20   bar5 { i: Number -> i }\n\
             \x20   bar5 { i -> i }\n\
             }\n",
        )],
        &[],
    );
}

#[test]
fn virtual_inline_members_and_inline_constructor_parameters_match_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "VirtualInlineMembers.kt",
            "enum class VirtualEnumFun {\n\
             \x20   A {\n\
             \x20       override fun foo(s: () -> String): String = s() + s()\n\
             \x20   };\n\
             \x20   open inline fun foo(s: () -> String): String = s()\n\
             \x20   inline fun okFinal(s: () -> String): String = s()\n\
             }\n\
             enum class VirtualEnumVal {\n\
             \x20   A {\n\
             \x20       override val foo: String get() = \"foo1\"\n\
             \x20       override val bar: String get() = \"bar1\"\n\
             \x20   };\n\
             \x20   open val foo: String\n\
             \x20       inline get() = \"foo\"\n\
             \x20   open inline val bar: String\n\
             \x20       get() = \"bar\"\n\
             }\n\
             enum class InlineCtorParam(open inline val bar: String) {\n\
             \x20   A(\"super\") {\n\
             \x20       override val bar: String get() = super.bar + \"!\"\n\
             \x20   };\n\
             \x20   open inline val baz: String get() = \"baz\"\n\
             }\n\
             interface VirtualInterface {\n\
             \x20   inline fun bad() {}\n\
             \x20   private inline fun okPrivate() {}\n\
             \x20   val p: Int\n\
             \x20       inline get() = 1\n\
             \x20   private val pp: Int\n\
             \x20       inline get() = 1\n\
             }\n\
             open class OpenHierarchy : VirtualInterface {\n\
             \x20   override inline fun bad() {}\n\
             \x20   final override inline fun okFinalOverride() {}\n\
             \x20   open inline fun badOpen() {}\n\
             }\n\
             class FinalHierarchy : VirtualInterface {\n\
             \x20   override inline fun bad() {}\n\
             \x20   inline fun okFinal() {}\n\
             }\n",
        )],
        &[],
    );
}

/// A `_` of a numeric literal must stand between two digits. kotlinc reads a misplaced one as part
/// of the literal and reports it on the whole literal: after the fraction or exponent
/// (`1.5_`, `1.5e5_`), before the exponent's digits (`1e_5`), before the point (`1_.5`) and after the
/// integer's last digit (`1_`).
#[test]
fn misplaced_underscores_in_numeric_literals_match_kotlinc() {
    let source = "fun exponent(): Double = 1e_5\n\
                  fun fraction(): Double = 1.5_\n\
                  fun afterExponent(): Double = 1.5e5_\n\
                  fun beforePoint(): Double = 1_.5\n\
                  fun trailing(): Int = 1_\n\
                  fun separated(): Double = 1_0.2_5e1_0\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("NumericLiteralUnderscores.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, 26, "incorrect usage of underscore in numeric literal."),
            (2, 26, "incorrect usage of underscore in numeric literal."),
            (3, 31, "incorrect usage of underscore in numeric literal."),
            (4, 29, "incorrect usage of underscore in numeric literal."),
            (5, 23, "incorrect usage of underscore in numeric literal."),
        ]
    );
}

/// A typealias that reaches itself, directly, through other aliases or through a type argument or
/// function type, is recursive. One that only names a recursive alias is not reported.
#[test]
fn a_recursive_typealias_is_reported_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "RecursiveAliases.kt",
            "typealias R = R\n\
             typealias L = List<L>\n\
             typealias A = B\n\
             typealias B = A\n\
             typealias F1 = (Int) -> F2\n\
             typealias F2 = (F1) -> Int\n\
             typealias F3 = (F1) -> Int\n\
             typealias Reaches = A\n\
             fun use(a: A, reaches: Reaches) {}\n\
             typealias Box<T> = List<T>\n\
             typealias T = Box<String>\n\
             typealias Twice<T> = Box<Box<T>>\n\
             fun shadowed(t: T, twice: Twice<T>): Int = t.size + twice.size\n",
        )],
        &[],
    );
}

/// A private member of an implicit receiver that fits the call is what the call names, ahead of a
/// farther declaration that does not fit.
#[test]
fn a_fitting_hidden_member_outranks_a_farther_declaration_that_does_not_fit_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "HiddenFittingMember.kt",
            "class A { private fun f(x: Int) = 1 }\n\
         fun f(x: String) = 2\n\
         fun a() = A().run { f(1) }\n",
        )],
        &[],
    );
}

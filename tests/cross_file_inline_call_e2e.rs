//! Cross-file calls to top-level `inline` functions: the defining file lowers + emits the inline
//! function as a facade static (kotlinc's `public static synthetic` shape), so a call from ANOTHER
//! source file of the same module links and runs. Same-file call sites still splice the body.

use super::common;

/// An inline function whose signature mentions a value class keeps the checked value-class return
/// through cross-file inlining. The result must use the carrier ABI rather than being misread as a
/// constructor call or falling back to an unmangled invocation.
#[test]
fn value_class_signature_inline_fun_cross_file_runs() {
    const LIB: &str = "inline fun new(init: (Z) -> Unit): Z = Z(42)\n\
                       @JvmInline\n\
                       value class Z(val value: Int)\n";
    const MAIN: &str = "fun box(): String =\n\
                        \x20   if (new(fun(z: Z) {}).value == 42) \"OK\" else \"Fail\"\n";
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box_files(
            &[("Lib.kt", LIB), ("Main.kt", MAIN)],
            &[stdlib],
            Some(jdk.as_path())
        )
        .as_deref(),
        Some("OK"),
        "cross-file value-class inline call must execute through its checked carrier ABI"
    );
}

/// Same-file call sites keep splicing (non-local return only works when the body is inlined).
#[test]
fn same_file_inline_still_splices() {
    const SRC: &str = "inline fun untilDone(x: Int, block: (Int) -> Unit): Int {\n\
                       \x20   block(x)\n\
                       \x20   return x + 1\n\
                       }\n\
                       fun box(): String {\n\
                       \x20   var hit = 0\n\
                       \x20   val r = untilDone(4) { hit = it; return@untilDone }\n\
                       \x20   return if (r == 5 && hit == 4) \"OK\" else \"fail: $r/$hit\"\n\
                       }\n";
    common::expect_box_ok_with_stdlib(SRC, "same_file_inline_splice_kept");
}

/// The inverse precedence case: a LOCAL function shadows an imported intrinsic inside this inline
/// body. Its directly passed lambda is safe in an emitted body, but it must execute normally rather
/// than be erased as contract DSL. Requiring the runtime result proves facade pre-check and checker
/// erasure agree on lexical identity; merely accepting the source would not catch accidental erasure.
#[test]
fn local_contract_shadow_executes_in_cross_file_inline_facade() {
    const LIB: &str = "import kotlin.contracts.*\n\
                       var localContractResult = \"\"\n\
                       inline fun runLocalContract(): String {\n\
                       \x20   val contract: (() -> Unit) -> Unit = { it() }\n\
                       \x20   contract { localContractResult = \"OK\" }\n\
                       \x20   return localContractResult\n\
                       }\n";
    const MAIN: &str = "fun box(): String = runLocalContract()\n";
    common::expect_box_ok_files_with_stdlib(
        &[("Lib.kt", LIB), ("Main.kt", MAIN)],
        "cross_file_local_contract_shadow_executes",
    );
}

/// A function-typed VARIABLE argument to a cross-file inline facade static: the variable's value
/// is a real closure, read at the call site and `invoke`d by the static like any other object.
#[test]
fn fun_typed_variable_arg_to_cross_file_inline() {
    const LIB: &str =
        "inline fun applyBoth(x: () -> String, y: () -> String): String = x() + y()\n";
    const MAIN: &str = "fun box(): String {\n\
                        \x20   val a = { \"O\" }\n\
                        \x20   val b = { \"K\" }\n\
                        \x20   return applyBoth(a, b)\n\
                        }\n";
    common::expect_box_ok_files_with_stdlib(
        &[("Lib.kt", LIB), ("Main.kt", MAIN)],
        "cross_file_inline_fun_typed_var_arg",
    );
}

/// A value-class receiver on a cross-file inline extension keeps the selected physical receiver
/// representation while the lambda is passed through the emitted facade method.
#[test]
fn value_class_receiver_inline_extension_cross_file_executes() {
    const LIB: &str = "@JvmInline\n\
                       value class Z(val value: Int)\n\
                       inline fun Z.transform(f: (Int) -> Int): Int = f(value)\n";
    const MAIN: &str =
        "fun box(): String = if (Z(21).transform { it * 2 } == 42) \"OK\" else \"fail\"\n";
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box_files(
            &[("Lib.kt", LIB), ("Main.kt", MAIN)],
            &[stdlib],
            Some(jdk.as_path())
        ),
        Some("OK".to_string()),
        "cross-file value-class-receiver inline extension"
    );
}

/// A reified parameter inferred from a value parameter, rather than the extension receiver, retains
/// that checked substitution through sibling-file inline specialization.
#[test]
fn reified_value_parameter_inline_extension_cross_file_executes() {
    const LIB: &str = "interface I\n\
                       inline fun <reified T : Any> I.check(value: T?): Boolean {\n\
                       \x20   T::class\n\
                       \x20   return value != null\n\
                       }\n";
    const MAIN: &str = "class C : I\n\
                        fun box(): String = if (C().check(1)) \"OK\" else \"fail\"\n";
    common::expect_box_ok_files_with_stdlib(
        &[("Lib.kt", LIB), ("Main.kt", MAIN)],
        "cross_file_reified_value_parameter_extension",
    );
}

/// A sibling-file `suspend operator` EXTENSION, reached through each of the three convention forms
/// (indexed access, compound assignment, comparison). None of these is an `Expr::Call`, so the
/// coroutine classification cannot find them by call shape — the checker keys the selected target to
/// the `Expr::Index`/binary node, or to the assignment STATEMENT, and lowering registers the
/// suspension from there.
///
/// These asserted REFUSAL while the file declaring a `suspend` extension was refused whole by
/// `gate:extension-suspend-fn`, and said so: "if this now compiles, assert the box() answer instead
/// of deleting the check". That gate is retired and the shapes run, so they assert the ANSWER now.
/// The stake is a wrong ANSWER, not a crash: were the call left linking against a stale pre-CPS
/// descriptor while its callee gained the CPS signature, the `NoSuchMethodError` would be swallowed
/// by the driving `Continuation` and `box()` would return "fail" instead of failing.
fn assert_module_answers_ok(sources: &[(&str, &str)], what: &str) {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box_files(sources, &[stdlib], Some(&jdk)),
        Some("OK".to_string()),
        "{what}: a sibling-file suspend extension operator must run through its CPS entry point"
    );
}

const SUSPEND_CONVENTION_MAIN: &str = "import kotlin.coroutines.*\n\
                                       class EC : Continuation<Unit> {\n\
                                       \x20   override val context: CoroutineContext = EmptyCoroutineContext\n\
                                       \x20   override fun resumeWith(result: Result<Unit>) {}\n\
                                       }\n";

#[test]
fn suspend_operator_get_convention_cross_file_executes() {
    const LIB: &str = "class Box(var v: Int)\n\
                       suspend operator fun Box.get(i: Int): Int = v + i\n";
    let main = format!(
        "{SUSPEND_CONVENTION_MAIN}fun box(): String {{\n\
         \x20   var r = 0\n\
         \x20   val b = Box(1)\n\
         \x20   suspend {{ r = b[1] }}.startCoroutine(EC())\n\
         \x20   return if (r == 2) \"OK\" else \"fail: $r\"\n\
         }}\n"
    );
    assert_module_answers_ok(&[("Lib.kt", LIB), ("Main.kt", &main)], "indexed access");
}

#[test]
fn suspend_operator_plus_assign_convention_cross_file_executes() {
    const LIB: &str = "class Box(var v: Int)\n\
                       suspend operator fun Box.plus(i: Int): Box = Box(v + i)\n";
    let main = format!(
        "{SUSPEND_CONVENTION_MAIN}fun box(): String {{\n\
         \x20   var r = 0\n\
         \x20   var b = Box(1)\n\
         \x20   suspend {{ b += 2; r = b.v }}.startCoroutine(EC())\n\
         \x20   return if (r == 3) \"OK\" else \"fail: $r\"\n\
         }}\n"
    );
    assert_module_answers_ok(
        &[("Lib.kt", LIB), ("Main.kt", &main)],
        "compound assignment",
    );
}

/// The comparison form runs once its suspension is out of the `if` CONDITION, which is half of what
/// the skip below is about. Binding the comparison to a local `val` first leaves the identical
/// cross-file `compareTo` selection and the identical captured-`var` store — so this is the control
/// that pins the convention itself as complete.
#[test]
fn suspend_operator_compare_to_convention_cross_file_runs_outside_an_if_condition() {
    const LIB: &str = "class Box(var v: Int)\n\
                       suspend operator fun Box.compareTo(o: Box): Int = v - o.v\n";
    let main = format!(
        "{SUSPEND_CONVENTION_MAIN}fun box(): String {{\n\
         \x20   var r = 0\n\
         \x20   val a = Box(1)\n\
         \x20   val b = Box(2)\n\
         \x20   suspend {{ val less = a < b; r = if (less) 7 else 9 }}.startCoroutine(EC())\n\
         \x20   return if (r == 7) \"OK\" else \"fail: $r\"\n\
         }}\n"
    );
    assert_module_answers_ok(&[("Lib.kt", LIB), ("Main.kt", &main)], "comparison");
}

/// A suspending comparison in an `if` condition whose result is stored into a captured variable
/// preserves both the convention target and the resumed branch value.
#[test]
fn suspend_operator_compare_to_convention_cross_file_runs_in_an_if_condition() {
    const LIB: &str = "class Box(var v: Int)\n\
                       suspend operator fun Box.compareTo(o: Box): Int = v - o.v\n";
    let main = format!(
        "{SUSPEND_CONVENTION_MAIN}fun box(): String {{\n\
         \x20   var r = 0\n\
         \x20   val a = Box(1)\n\
         \x20   val b = Box(2)\n\
         \x20   suspend {{ r = if (a < b) 7 else 9 }}.startCoroutine(EC())\n\
         \x20   return if (r == 7) \"OK\" else \"fail: $r\"\n\
         }}\n"
    );
    assert_module_answers_ok(
        &[("Lib.kt", LIB), ("Main.kt", &main)],
        "comparison in if condition",
    );
}

/// A callable reference supplies no explicit type-argument syntax. When a declaration's reified type
/// parameter occurs in neither its parameters nor its result, there is no inference evidence; kotlinc
/// rejects the reference semantically before backend realization matters.
#[test]
fn cross_file_ref_reports_uninferred_reified_type_argument() {
    const LIB: &str = "inline fun <reified T> tag(): String = \"t\"\n";
    const MAIN: &str = "fun box(): String {\n\
                        \x20   val f: () -> String = ::tag\n\
                        \x20   return f()\n\
                        }\n";
    let Some(diags) = common::module_front_end_diagnostics(&[("Lib.kt", LIB), ("Main.kt", MAIN)])
    else {
        return;
    };
    assert!(
        diags
            .iter()
            .any(|d| d.contains("not enough information to infer type variable")),
        "expected the type-inference diagnostic, got: {diags:?}"
    );
}

/// A bound reference must follow the same declaration-keyed facade decision as a direct call.
/// Generic inline extensions with safe bodies are now emitted even when they accept a function;
/// executing the reference verifies that resolution and lowering agree on the static receiver ABI.
#[test]
fn cross_file_bound_ref_to_emitted_inline_extension_executes() {
    const LIB: &str = "inline fun <T> T.tag(f: () -> String): String = f()\n";
    const MAIN: &str = "fun box(): String {\n\
                        \x20   val g: (() -> String) -> String = \"x\"::tag\n\
                        \x20   return g { \"OK\" }\n\
                        }\n";
    common::expect_box_ok_files_with_stdlib(
        &[("Lib.kt", LIB), ("Main.kt", MAIN)],
        "cross_file_bound_ref_emitted_inline_extension",
    );
}

/// The UNBOUND extension-reference route (`Type::extension`) has its own candidate selection before
/// it reaches the shared facade outcome. Execute it separately from `value::extension` so both
/// syntax forms prove that an emitted extension exposes its receiver as argument zero.
#[test]
fn cross_file_unbound_ref_to_emitted_inline_extension_executes() {
    const LIB: &str = "inline fun <T> T.tag(f: () -> String): String = f()\n";
    const MAIN: &str = "fun box(): String {\n\
                        \x20   val g: (String, () -> String) -> String = String::tag\n\
                        \x20   return g(\"x\") { \"OK\" }\n\
                        }\n";
    common::expect_box_ok_files_with_stdlib(
        &[("Lib.kt", LIB), ("Main.kt", MAIN)],
        "cross_file_unbound_ref_emitted_inline_extension",
    );
}

/// Guard against over-firing: references to fns that ARE facade-emitted (a plain fn, and an
/// inline fn eligible for the facade-static path) still resolve clean cross-file.
#[test]
fn cross_file_ref_to_emitted_fns_stays_clean() {
    const LIB: &str = "fun plain(x: Int): Int = x + 1\n\
                       inline fun twice(x: Int, block: (Int) -> Int): Int = block(block(x))\n";
    const MAIN: &str = "fun box(): String {\n\
                        \x20   val p: (Int) -> Int = ::plain\n\
                        \x20   val t: (Int, (Int) -> Int) -> Int = ::twice\n\
                        \x20   return \"OK\"\n\
                        }\n";
    let Some(diags) = common::module_front_end_diagnostics(&[("Lib.kt", LIB), ("Main.kt", MAIN)])
    else {
        return;
    };
    assert!(diags.is_empty(), "expected no diagnostics, got: {diags:?}");
}

/// A checker-only pipeline (the LSP path — no `prepare_module_symbols` registration) still resolves
/// the source declaration exactly. It does not need a JVM facade until lowering, so absence of backend
/// registration is not a source diagnostic.
#[test]
fn checker_only_pipeline_cross_file_ref_to_plain_fn_stays_clean() {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let diags = common::front_end_diagnostics_files(
        &[
            "fun plain(x: Int): Int = x + 1\n",
            "fun box(): String {\n\
             \x20   val p: (Int) -> Int = ::plain\n\
             \x20   return \"OK\"\n\
             }\n",
        ],
        &[stdlib],
        Some(jdk.as_path()),
    );
    assert!(diags.is_empty(), "expected no diagnostics, got: {diags:?}");
}

/// The ADAPTED-reference form (default-parameter adaptation): `::tag` passed to a
/// function-typed parameter of smaller arity still provides no evidence for the independent reified
/// parameter. Default adaptation must not invent an erased binding for it.
#[test]
fn cross_file_adapted_ref_reports_uninferred_reified_type_argument() {
    const LIB: &str = "inline fun <reified T> tag(x: String, y: Char = 'K'): String = x + y\n";
    const MAIN: &str = "fun <T, U> call(f: (T) -> U, x: T): U = f(x)\n\
                        fun box(): String = call(::tag, \"O\")\n";
    let Some(diags) = common::module_front_end_diagnostics(&[("Lib.kt", LIB), ("Main.kt", MAIN)])
    else {
        return;
    };
    assert!(
        diags
            .iter()
            .any(|d| d.contains("not enough information to infer type variable")),
        "expected the type-inference diagnostic, got: {diags:?}"
    );
}

/// The same-file form: a call from another class of the file is spliced too, and a private member
/// the spliced body reads is reached through the declaring class's synthetic accessor. A public
/// inline member cannot call that private inline member; kotlinc rejects it as a public-API inline
/// reaching a non-public-API inline function.
#[test]
fn inline_member_of_another_class_in_the_same_file_is_spliced() {
    const SRC: &str = "class Probe(private val value: Any?) {\n\
                       \x20   private inline fun <reified T> holds(): Boolean = value is T\n\
                       \x20   class Reader { fun read(p: Probe): Boolean = p.holds<Other>() }\n\
                       }\n\
                       class Other\n\
                       fun box(): String {\n\
                       \x20   if (!Probe.Reader().read(Probe(Other()))) return \"fail: reader\"\n\
                       \x20   if (Probe.Reader().read(Probe(null))) return \"fail: null\"\n\
                       \x20   return \"OK\"\n\
                       }\n";
    common::expect_box_ok_with_stdlib(SRC, "same_file_reified_inline_member");
}

/// An anonymous object declared in an `inline` function is constructed by the copied `new` at
/// each call site. Callers in another package reach that constructor, so it is public while the
/// class stays in the function's package.
#[test]
fn an_inline_anonymous_object_is_constructed_from_another_package() {
    const O: &str = "package test.o\n\
                     import test.I\n\
                     inline fun run(): String {\n\
                     \x20   return object : I { override fun run() = \"O\" }.run()\n\
                     }\n";
    const K: &str = "package test.k\n\
                     import test.I\n\
                     inline fun run(): String {\n\
                     \x20   return object : I { override fun run() = \"K\" }.run()\n\
                     }\n";
    const CALL: &str = "package test\n\
                        fun ok() = test.o.run() + test.k.run()\n";
    const MAIN: &str = "package test\n\
                        interface I { fun run(): String }\n\
                        fun box(): String {\n\
                        \x20   if (ok() != \"OK\") return \"fail\"\n\
                        \x20   return test.o.run() + test.k.run()\n\
                        }\n";
    let sources = [("1.kt", O), ("2.kt", K), ("3.kt", CALL), ("main.kt", MAIN)];
    let compiled = common::compile_and_run_files_with_stdlib(&sources)
        .expect("inline anonymous objects constructed from another package");
    assert_eq!(
        compiled,
        common::kotlinc_box_files_result(&sources, "test.MainKt")
    );
    assert_eq!(compiled, "OK");
}

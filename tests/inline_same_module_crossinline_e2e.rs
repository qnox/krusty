//! A same-module call whose callee takes a `crossinline` lambda is inlined from the callee's
//! compiled body, as kotlinc compiles it. The literal's body is compiled for the object that keeps
//! it, outside its own class: a property it writes goes through the setter, a private one through a
//! synthetic accessor, and its captured outer instance is the copy's `this$0`. A local return from
//! the literal joins its locals' scope at the lambda method's end. A bound reference's receiver is
//! the regenerated object's `receiver$inlined`, and a lambda class the callee's body declares around the
//! parameter is regenerated with it.

use super::common;

fn fixture_sources(source: &str, expected: &[&str]) -> Vec<(String, String)> {
    let (files, java) = krusty::conformance::split_files(source).expect("partition");
    assert!(java.is_empty());
    let files = files
        .into_iter()
        .map(|(stem, text)| (format!("{stem}.kt"), text))
        .collect::<Vec<_>>();
    assert_eq!(
        files
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        expected
    );
    files
}

const ACCESSORS_AND_RETURNS: &str =
    include_str!("box_regressions/compiledCrossinline/accessorsAndReturns.kt");

// PLATFORM-SPECIFIC: complete JVM class inventory and the original raw-byte comparisons.
#[test]
fn a_crossinline_literal_is_inlined_from_the_compiled_body_like_kotlinc() {
    let files = fixture_sources(ACCESSORS_AND_RETURNS, &["Declaration.kt", "Caller.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    // The regenerated objects still name the caller's source file and keep the literal's field in
    // their metadata; the classes around them are kotlinc's.
    for name in ["CallerKt", "Container", "DeclarationKt", "Foo", "Named"] {
        assert!(
            classes.krusty.get(name) == classes.reference.get(name),
            "{name} differs from kotlinc's bytes"
        );
    }
}

#[test]
fn a_crossinline_literal_inlined_from_the_compiled_body_runs() {
    let files = fixture_sources(ACCESSORS_AND_RETURNS, &["Declaration.kt", "Caller.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    common::expect_box_ok_files_with_stdlib(&sources, "CallerKt");
}

const WRAPPED: &str = include_str!("box_regressions/compiledCrossinline/wrappedParameter.kt");

#[test]
fn a_lambda_class_around_a_crossinline_parameter_is_regenerated_with_the_literal() {
    let files = fixture_sources(WRAPPED, &["Declaration.kt", "Caller.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    common::expect_box_ok_files_with_stdlib(&sources, "CallerKt");
}

const TOP_LEVEL: &str = include_str!("box_regressions/compiledCrossinline/topLevelProperty.kt");

#[test]
fn a_top_level_property_is_written_through_its_setter_from_code_other_classes_inline() {
    let files = fixture_sources(TOP_LEVEL, &["Declaration.kt", "Caller.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    common::expect_box_ok_files_with_stdlib(&sources, "CallerKt");
}

// kotlinc's `kt22304`: a callable reference and a lambda in an inline function's body are classes
// of that function's scope, which kotlinc makes public (`inInlineFunctionScope`), so a caller in
// another package can construct them. The caller's literal holds another inlined literal of its
// own, which is code of the literal's body, never a method of the caller.
const REFERENCE: &str = include_str!("box_regressions/compiledCrossinline/referenceClasses.kt");

#[test]
fn an_inline_functions_reference_class_is_public_to_a_caller_in_another_package() {
    let files = fixture_sources(REFERENCE, &["Library.kt", "Caller.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        common::kotlinc_box_files_result(&sources, "caller.CallerKt"),
        "OK",
        "kotlinc reference for a reference class constructed from another package",
    );
    common::expect_box_ok_files_with_stdlib(&sources, "caller.CallerKt");
}

// An object's own outer instance and the one an inlined lambda captures are both `this$0`; kotlinc
// renames the object's to `this$0$inline_fun` (`extractParametersMappingAndPatchConstructor`).
// They can be different objects of the same type, or of different types.
const OWN_OUTER_INSTANCE: &str =
    include_str!("box_regressions/compiledCrossinline/ownOuterInstance.kt");

#[test]
fn an_objects_own_outer_instance_is_renamed_beside_a_lambdas_captured_one() {
    let sources = fixture_sources(OWN_OUTER_INSTANCE, &["OwnOuterInstance.kt"]);
    common::expect_box_same_as_kotlinc(&sources[0].1, "OwnOuterInstance");
}

// PLATFORM-SPECIFIC: deliberate collision with JVM-generated outer-instance field names.
// The same object, declaring both the renamed outer instance's name and its first numbered
// candidate as fields of the outer instance's type. kotlinc numbers the rename by how many fields
// share the base name and declares `this$0$inline_fun$1` twice with one descriptor, a class the JVM
// refuses (`ClassFormatError: Duplicate field name`), which krusty reproduces by default
// (`InlineObjectRenamedFieldRepeatsADeclaredName`, pinned against kotlinc in
// `tests/kotlinc_defects_e2e.rs`). With the defect fixed, the copy skips every name the class
// holds and takes `this$0$inline_fun$2`.
const OWN_OUTER_INSTANCE_NAME_TAKEN: &str =
    include_str!("box_regressions/aRenamedOuterInstanceSkipsEveryFieldNameTheObjectDeclares.kt");

#[test]
fn a_renamed_outer_instance_skips_every_field_name_the_object_declares() {
    common::expect_box_ok_with_stdlib(OWN_OUTER_INSTANCE_NAME_TAKEN, "OwnOuterInstanceNameTaken");
}

const CONSTRUCTOR_LAMBDAS: &str =
    include_str!("box_regressions/compiledCrossinline/constructorLambdas.kt");

// PLATFORM-SPECIFIC: the copies' constructor descriptors and field order are JVM class layout.
#[test]
fn a_regenerated_constructor_inlines_the_lambdas_it_invokes_like_kotlinc() {
    let files = fixture_sources(CONSTRUCTOR_LAMBDAS, &["ConstructorLambdas.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn a_regenerated_constructor_inlining_the_lambdas_it_invokes_runs() {
    let files = fixture_sources(CONSTRUCTOR_LAMBDAS, &["ConstructorLambdas.kt"]);
    let sources = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    common::expect_box_ok_files_with_stdlib(&sources, "ConstructorLambdasKt");
}

// A callee whose compiled body keeps a crossinline lambda as a value (here the suspend literals
// `source`, `consumeEach` and `fold` materialize around their parameters) takes the byte splice
// (`LambdaKeptAsValue`), because kotlinc's inliner never meets such a use. The program chains the
// suspend literals through four calls of one module; kotlinc and krusty both run it to `OK`.
//
// PLATFORM-SPECIFIC: the route is the JVM byte inliner's, and kotlinc inlines these suspend
// literals into the regenerated objects, so the class files are not compared here until the
// byte inliner owns suspending literals.
const KEPT_AS_VALUE: &str = r#"import kotlin.coroutines.*

interface Sink {
    suspend fun send(item: Int)
}

interface Source {
    suspend fun consume(sink: Sink)
}

inline fun source(crossinline action: suspend Sink.() -> Unit): Source = object : Source {
    override suspend fun consume(sink: Sink) {
        action(sink)
    }
}

suspend inline fun Source.consumeEach(crossinline action: suspend (Int) -> Unit) {
    consume(object : Sink {
        override suspend fun send(item: Int) = action(item)
    })
}

suspend inline fun Source.fold(initial: Int, crossinline operation: suspend (Int, Int) -> Int): Int {
    var acc = initial
    consumeEach {
        acc = operation(acc, it)
    }
    return acc
}

inline fun Source.filter(crossinline predicate: (Int) -> Boolean): Source = source {
    consumeEach {
        if (predicate(it)) send(it)
    }
}

fun range(start: Int, count: Int): Source = source {
    for (i in start until start + count) send(i)
}

fun box(): String {
    var result = 0
    suspend { result = range(1, 4).filter { it % 2 == 0 }.fold(0) { a, b -> a + b } }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == 6) "OK" else "result $result"
}
"#;

#[test]
fn a_crossinline_lambda_a_compiled_body_keeps_as_a_value_runs_like_kotlinc() {
    let sources = [("KeptAsValue.kt", KEPT_AS_VALUE)];
    assert_eq!(
        common::kotlinc_box_files_result(&sources, "KeptAsValueKt"),
        "OK",
        "kotlinc reference for suspend literals chained through crossinline parameters",
    );
    common::expect_box_ok_files_with_stdlib(&sources, "KeptAsValueKt");
}

const FORWARDED_CROSSINLINE_DEFAULT_AND_STDLIB: &str =
    include_str!("box_regressions/crossinlineForwardedToDefaultAndStdlib.kt");

#[test]
fn crossinline_forwarded_into_default_ir_and_stdlib_inline_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(
        FORWARDED_CROSSINLINE_DEFAULT_AND_STDLIB,
        "CrossinlineForwardedDefaultAndStdlib",
    );
}

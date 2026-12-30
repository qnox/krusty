//! A callable reference to a generic `vararg` function, passed where the enclosing call declares
//! the function's input as one of its own type variables (`f: (T) -> Int`). kotlinc releases with
//! `Quirk::VarargReferenceTakesTypeVariableInputAsElement` (KT-90169) bind that input as one
//! collected element; later ones bind the whole array, as they already do for a concrete or
//! array-shaped input.
//!
//! The program is the shared box regression, whose `box()` only asserts that the cases agree on
//! one binding. A nullable input (`f: (T?) -> Int`) is applicable only under the element binding,
//! so the original combined program is retained in `varargReferenceTypeVariableInputBefore25.kt`
//! for those releases, alongside the isolated nullable control. These tests run each whole program
//! and also return its `describe()`, pinning which binding the reference release chooses.

use krusty::kotlin_version::Quirk;

use super::common;

const PORTABLE: &str = include_str!("box_regressions/varargReferenceTypeVariableInput.kt");
const BEFORE_25: &str = include_str!("box_regressions/varargReferenceTypeVariableInputBefore25.kt");
const NULLABLE: &str = include_str!("box_regressions/varargReferenceNullableTypeVariableInput.kt");

/// The shared program with its `box()` renamed `portableBox()`, and a `box()` that answers
/// `portableBox()`'s result followed by `describe()`.
fn source(program: &str) -> String {
    let portable = "fun box(): String {";
    assert_eq!(
        program.matches(portable).count(),
        1,
        "one box() in the fixture"
    );
    let renamed = program.replacen(portable, "fun portableBox(): String {", 1);
    format!("{renamed}\nfun box(): String = portableBox() + \";\" + describe()\n")
}

/// `box()`'s answer followed by every case's value, where `element` means an input from a call
/// type variable binds one element.
fn expected(element: bool, nullable: bool) -> String {
    let (count, first) = if element { (1, true) } else { (2, false) };
    let mut cases = vec![
        format!("top={count}"),
        format!("explicit={count}"),
        format!("let={count}"),
    ];
    if nullable {
        cases.push(format!("nullable={count}"));
    }
    cases.extend([
        format!("result={first}"),
        format!("list={count}"),
        format!("member={count}"),
        format!("extension={count}"),
        format!("local={count}"),
        format!("ownFormal={count}"),
        "receiverFormal=2".to_string(),
        "arrayInput=2".to_string(),
        "concreteVararg=2".to_string(),
        "primitive=3".to_string(),
        "declared=2".to_string(),
    ]);
    let cases = cases.join(",");
    format!("OK;{cases}")
}

#[test]
fn constructor_and_classpath_references_keep_the_selected_whole_vararg_array() {
    use krusty::conformance::{prepare_test_source, split_modules, TestTarget};

    // PLATFORM-SPECIFIC: compare the JVM callable-reference carrier names and descriptors.
    let modules = split_modules(include_str!(
        "box_regressions/multimodule/wholeVarargTargets.kt"
    ))
    .expect("parse the shared box fixture");
    let [library, main] = modules.as_slice() else {
        panic!("one library and one executable module");
    };
    let body = |module: &krusty::conformance::ModuleBlock, file: &str| {
        let [(_, source)] = module.files.as_slice() else {
            panic!("one Kotlin file in {}", module.name);
        };
        let header = format!("// FILE: {file}\n");
        let (_, source) = source
            .split_once(&header)
            .expect("find the named fixture file");
        prepare_test_source(source, TestTarget::Jvm)
    };
    let library_source = body(library, "Library.kt");
    let source = body(main, "WholeVarargTargets.kt");
    let library = common::kotlinc_lib_out(&[("Library.kt", &library_source)])
        .expect("compile the classpath fixture");
    for name in [
        "WholeVarargTargetsKt$box$external$1",
        "WholeVarargTargetsKt$box$constructor$1",
    ] {
        let classes = common::ModuleClassPair::compile_with_classpath(
            &[("WholeVarargTargets.kt", &source)],
            std::slice::from_ref(&library),
            name,
        );
        assert!(
            classes.kotlinc == classes.krusty,
            "{}",
            common::exact_class_difference(name, &classes.kotlinc, &classes.krusty)
        );
    }
}

#[test]
fn a_type_variable_input_binds_the_vararg_as_the_reference_release_does() {
    assert_reference_binding(PORTABLE, false);
}

#[test]
fn the_original_nullable_and_nonnullable_inputs_keep_the_reference_binding_together() {
    if !krusty::conformance::kotlinc_release_applicable(
        BEFORE_25,
        krusty::kotlin_version::environment_release(),
    )
    .expect("the shared fixture declares a valid release range")
    {
        return;
    }
    assert_reference_binding(BEFORE_25, true);
}

/// Where the reference release binds the whole array, the nullable input has no applicable
/// binding: kotlinc rejects the program, and krusty reports the same error at the same place.
#[test]
fn a_nullable_input_is_rejected_where_the_vararg_takes_the_whole_array() {
    let element = krusty::kotlin_version::ReferenceProfile::of_release(
        krusty::kotlin_version::environment_release(),
    )
    .has(Quirk::VarargReferenceTakesTypeVariableInputAsElement);
    if element {
        return;
    }
    common::assert_error_blocks_match_kotlinc(&[("Nullable.kt", NULLABLE)], &[]);
}

/// An input that is a receiver type argument an enclosing function's type parameter replaced is not
/// one of the call's own type variables, so no release binds the reference's vararg as one element
/// and the program has no error: `flatten` is `List<T>`, not `List<Any?>`.
#[test]
fn an_enclosing_type_parameter_input_is_not_a_variable_of_the_call() {
    const PROGRAM: &str =
        include_str!("box_regressions/varargReferenceEnclosingTypeParameterInput.kt");
    let result = common::compiler_diagnostics_with_reference_args(
        &[("Flatten.kt", PROGRAM)],
        &[common::stdlib_jar()],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = common::compiler_errors(&krusty_output);
    let kotlinc = common::compiler_errors(&result.reference_stderr);
    assert_eq!(kotlinc, [], "kotlinc");
    assert_eq!(krusty, kotlinc, "krusty output:\n{krusty_output}");
}

/// A captured array input (`CapturedType(out Array<…>)`) is not unwrapped to an array for whole-
/// array vararg adaptation: kotlinc rejects `holder.apply(::count)` with `INAPPLICABLE_CANDIDATE`,
/// and krusty matches that diagnostic on every release.
#[test]
fn a_captured_array_input_does_not_supply_a_whole_vararg_array() {
    const PROGRAM: &str = "\
class Holder<T>(val value: T) {
    fun apply(ifValue: (T) -> Int): Int = ifValue(value)
}

fun count(vararg names: String): Int = names.size

fun check(holder: Holder<out Array<String>>): Int = holder.apply(::count)
";
    common::assert_error_blocks_match_kotlinc(&[("CapturedVararg.kt", PROGRAM)], &[]);
}

fn assert_reference_binding(program: &str, nullable: bool) {
    let element = krusty::kotlin_version::ReferenceProfile::of_release(
        krusty::kotlin_version::environment_release(),
    )
    .has(Quirk::VarargReferenceTakesTypeVariableInputAsElement);
    let source = source(program);
    let reference = common::kotlinc_box_result(&source);
    assert_eq!(reference, expected(element, nullable), "kotlinc");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let krusty = common::compile_and_run_box(
        &source,
        "Main",
        std::slice::from_ref(&stdlib),
        Some(jdk.as_path()),
    );
    assert_eq!(krusty.as_deref(), Some(reference.as_str()), "krusty");
}

#[test]
fn bound_member_whole_vararg_references_use_the_receivers_selected_array() {
    // PLATFORM-SPECIFIC: compare the JVM carriers for the specialized bound array arguments.
    let source = include_str!("box_regressions/boundMemberVarargReference.kt");
    for name in [
        "BoundMemberVarargReferenceKt$box$concrete$1",
        "BoundMemberVarargReferenceKt$box$broad$1",
    ] {
        let classes =
            common::ModuleClassPair::compile(&[("BoundMemberVarargReference.kt", source)], name);
        assert!(
            classes.kotlinc == classes.krusty,
            "{}",
            common::exact_class_difference(name, &classes.kotlinc, &classes.krusty)
        );
    }
}

#[test]
fn the_whole_vararg_reference_invokes_with_its_selected_declaration_array() {
    // PLATFORM-SPECIFIC: compare the generated JVM wrapper bytecode for the shared program.
    let source = include_str!("box_regressions/wholeVarargReference.kt");
    for name in [
        "WholeVarargReferenceKt$box$concrete$1",
        "WholeVarargReferenceKt$box$generic$1",
    ] {
        let classes =
            common::ModuleClassPair::compile(&[("WholeVarargReference.kt", source)], name);
        assert!(
            classes.kotlinc == classes.krusty,
            "{}",
            common::exact_class_difference(name, &classes.kotlinc, &classes.krusty)
        );
    }
}

#[test]
fn nested_whole_vararg_reference_arrays_are_cast_at_the_copy_boundary() {
    // PLATFORM-SPECIFIC: compare the JVM array-copy checkcast in each generated carrier.
    let source = include_str!("box_regressions/nestedWholeVarargReference.kt");
    for class in [
        "NestedVarargReferenceKt$box$nested$1",
        "NestedVarargReferenceKt$box$flat$1",
    ] {
        let classes =
            common::ModuleClassPair::compile(&[("NestedVarargReference.kt", source)], class);
        assert!(
            classes.kotlinc == classes.krusty,
            "{}",
            common::exact_class_difference(class, &classes.kotlinc, &classes.krusty)
        );
    }
}

//! What a `KType` prints on both Wasm hosts.
//!
//! The JVM prints a `KType` in its own spelling (Java classes, and a note that reflection is
//! missing without kotlin-reflect), so this program has no JVM oracle. The expected text is what
//! kotlinc-wasm 2.4.0 prints for each of these types with Kotlin/Wasm's `KTypeImpl.toString`.
//! `typeOfStructuralEquality.kt` pins equality and hashing on every lane.

use super::{focused_wasm_lane_available, WasmLane};
use crate::box_lane::{Lane, Outcome};
use krusty_wasm::WasmTarget;

#[path = "wasm_associated_objects.rs"]
mod associated_objects;

const SOURCE: &str = "import kotlin.reflect.typeOf\n\
class G<T>\n\
interface A\n\
fun box(): String {\n\
    val described = typeOf<String>()\n\
    val erased: Any = described\n\
    if (\"$described\" != \"$erased\") return \"fail erased $described vs $erased\"\n\
    val typed: Any = typeOf<String>()\n\
    val other: Any = typeOf<List<String>>()\n\
    if (typed::class != other::class) return \"fail type class shared\"\n\
    if (typed::class.simpleName != \"KTypeImpl\") return \"fail type simple ${typed::class.simpleName}\"\n\
    if (typed::class.qualifiedName != \"kotlin.wasm.internal.KTypeImpl\") {\n\
        return \"fail type qualified ${typed::class.qualifiedName}\"\n\
    }\n\
    val printed = \"${typeOf<List<String>>()}|${typeOf<Map<in Number, out String?>?>()}|\" +\n\
        \"${typeOf<Array<*>>()}|${typeOf<IntArray>()}|${typeOf<Int?>()}|${typeOf<Any>()}|\" +\n\
        \"${typeOf<Unit>()}|${typeOf<G<A>>()}|${typeOf<() -> Unit>()}|\" +\n\
        \"${typeOf<List<Nothing>>()}|${typeOf<List<Nothing?>>()}|${typeOf<String>()}\"\n\
    return if (printed == \"kotlin.collections.List<kotlin.String>|\" +\n\
        \"kotlin.collections.Map<in kotlin.Number, out kotlin.String?>?|kotlin.Array<*>|\" +\n\
        \"kotlin.IntArray|kotlin.Int?|kotlin.Any|kotlin.Unit|G<A>|kotlin.Function0<kotlin.Unit>|\" +\n\
        \"kotlin.collections.List<kotlin.Nothing>|kotlin.collections.List<kotlin.Nothing?>|\" +\n\
        \"kotlin.String\") \"OK\" else printed\n\
}\n";
const STEM: &str = "wasmTypeOfText";

#[test]
fn a_type_prints_what_kotlin_wasm_prints() {
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, STEM),
            "{STEM} requires its {} lane",
            target.name()
        );
        assert_eq!(
            lane.compile_and_run(
                &std::env::temp_dir(),
                STEM,
                &[(format!("{STEM}.kt"), SOURCE.to_owned())],
                SOURCE,
            ),
            Outcome::Pass,
            "{STEM} on {}",
            target.name(),
        );
    }
}

/// A `typeOf` value and the same value read as `Any` share one `toString` analysis.
#[test]
fn a_type_of_value_prints_like_the_same_erased_reference() {
    let source = include_str!("box_regressions/wasmErasedAnyToString.kt");
    super::super::box_reference_classes::checked_box(source, "wasmErasedAnyToString")
        .expect("kotlinc must run the erased toString fixture");
    super::expect_wasm_box(source, "wasmErasedAnyToString");
}

/// `wasmClassLiterals.kt` compares a `typeOf` object beside class tokens. The JVM oracle
/// establishes that comparison; both Wasm hosts run the same source, including the object's table.
#[test]
fn a_type_of_object_compares_beside_class_literals() {
    let source = include_str!("box_regressions/wasmClassLiterals.kt");
    super::super::box_reference_classes::checked_box(source, "wasmClassLiterals")
        .expect("kotlinc must run the class-literal fixture");
    super::expect_wasm_box(source, "wasmClassLiterals");
}

/// `is` and `as?` against `KClass`: a class literal's token is one, nothing else is. The JVM
/// oracle answers first; both Wasm hosts run the same whole program every other lane runs.
#[test]
fn a_class_token_is_a_kclass_to_an_erased_test() {
    let source = include_str!("box_regressions/kClassTypeChecks.kt");
    super::super::box_reference_classes::checked_box(source, "kClassTypeChecks")
        .expect("kotlinc must run the KClass type-check fixture");
    super::expect_wasm_box(source, "kClassTypeChecks");
}

#[test]
fn type_of_with_recursive_bounds_declines_on_both_hosts() {
    use krusty::compilation_target::CompilationTarget;

    // Enable the common frontend's recursive-type support to exercise the Wasm backend rejection.
    const FEATURE: &str = "JvmSupportRecursiveTypeOf";
    let reference_options = [format!("-XXLanguage:+{FEATURE}")];
    for (stem, declaration, arguments) in [
        ("directBound", "<T : Comparable<T>>", "<Int>"),
        ("reachableBound", "<T : U, U : Comparable<U>>", "<Int, Int>"),
    ] {
        let source = format!(
            "// LANGUAGE: +{FEATURE}\n\
             import kotlin.reflect.typeOf\n\
             fun {declaration} describe(): String = typeOf<List<T>>().toString()\n\
             fun box(): String = describe{arguments}()\n"
        );
        for (target, reference_target) in [
            (WasmTarget::Js, CompilationTarget::WasmJs),
            (WasmTarget::Wasi, CompilationTarget::WasmWasi),
        ] {
            let lane = WasmLane { target };
            assert!(focused_wasm_lane_available(&lane, stem));
            let work = crate::common::scratch_dir().expect("Wasm reference directory");
            let name = format!("{stem}.kt");
            let path = work.join(&name);
            std::fs::write(&path, format!("{source}fun main() {{ print(box()) }}\n"))
                .expect("write Wasm reference program");
            let error = crate::reference_wasm_program::run_wasm_reference_program_with(
                reference_target,
                &work,
                &[path],
                &reference_options,
            )
            .expect("the exact Kotlin/Wasm compiler is provisioned")
            .expect_err("kotlinc was expected to reject the recursive bounds");
            // Keep the entire diagnostic and its cause. The Java frames and the temporary
            // checkout path vary between live invocations and recorded reference runs.
            let filename = format!("{name}:");
            let diagnostic = error
                .trim_end()
                .lines()
                .filter(|line| !line.starts_with('\t'))
                .map(|line| match line.rsplit_once('/') {
                    Some((_, file)) if file.starts_with(&filename) => file,
                    _ => line,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let expected = format!(
                concat!(
                    "reference program: exception: org.jetbrains.kotlin.backend.common.",
                    "CompilationException: Back-end: Please report this problem https://kotl.in/issue\n",
                    "{name}:3:1\n",
                    "Problem with `fun {declaration} describe(): String {{\n",
                    "  return typeOf<List<T>>() /*as Any */.toString()\n",
                    "}}\n\n`\n",
                    "Details: Internal error in body lowering: {cause}\n",
                    "Caused by: {cause}"
                ),
                name = name,
                declaration = declaration,
                cause = concat!(
                    "kotlin.NotImplementedError: An operation is not implemented: ",
                    "Non-reified type parameters with recursive bounds are not supported yet"
                ),
            );
            assert_eq!(diagnostic, expected, "{reference_target:?} {stem}");

            assert_eq!(
                lane.compile_and_run(&work, stem, &[(name, source.clone())], &source),
                Outcome::Declined(
                    "a `typeOf` of a type parameter with recursive bounds: `T`".into()
                ),
                "{target:?} {stem}"
            );
            std::fs::remove_dir_all(&work).expect("remove Wasm reference directory");
        }
    }
}

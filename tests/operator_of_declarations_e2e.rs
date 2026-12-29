//! The overloads of a companion `operator fun of`, which a collection literal calls.
//!
//! Each fixture goes through kotlinc and krusty and the complete reports are compared: message,
//! position and order all come from the reference compiler.

use super::common;
use common::Reported;

const LANGUAGE: &str = "-XXLanguage:+CollectionLiterals";

/// Compile `files` with both compilers; return both complete error ledgers.
fn both(stem: &str, files: &[(&str, &str)], flags: &[&str]) -> (Vec<Reported>, Vec<Reported>) {
    let dir = common::scratch_dir().expect("scratch dir");
    let sources: Vec<std::path::PathBuf> = files
        .iter()
        .map(|(name, text)| {
            let path = dir.join(name);
            std::fs::write(&path, text).expect("write a fixture file");
            path
        })
        .collect();
    let reference_out = dir.join(format!("{stem}-reference"));
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let mut reference_args = vec![
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
    ];
    reference_args.extend(flags.iter().map(|flag| (*flag).to_owned()));
    reference_args.extend(
        sources
            .iter()
            .map(|source| source.to_string_lossy().into_owned()),
    );
    let (status, reference) =
        common::kotlinc_compile(&reference_args).expect("reference kotlinc available");
    let out = std::process::Command::new(common::krusty_binary())
        .args(flags)
        .args(["-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join(format!("{stem}-krusty")))
        .args(&sources)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        status != 0,
        !out.status.success(),
        "the compilers disagree on whether this source is rejected\nreference:\n{reference}\nkrusty:\n{krusty}"
    );
    (common::reported(&reference), common::reported(&krusty))
}

fn assert_same(stem: &str, files: &[(&str, &str)], expected_count: usize) {
    let (reference, krusty) = both(stem, files, &[LANGUAGE]);
    assert_eq!(
        reference.len(),
        expected_count,
        "reference ledger: {reference:#?}"
    );
    assert_eq!(reference, krusty);
}

#[test]
fn nullable_result_is_reported_explicit_or_inferred() {
    assert_same(
        "of_nullable",
        &[(
            "Main.kt",
            "class Explicit { companion object {\n\
             \x20   operator fun of(vararg args: String): Explicit? = null\n\
             } }\n\
             class Implicit { companion object {\n\
             \x20   fun nullable(): Implicit? = null\n\
             \x20   operator fun of(vararg args: String) = nullable()\n\
             } }\n\
             class GenericExplicit<T> { companion object {\n\
             \x20   operator fun of(vararg args: String): GenericExplicit<String>? = null\n\
             } }\n",
        )],
        3,
    );
}

#[test]
fn results_must_match_the_vararg_overload() {
    assert_same(
        "of_inconsistent",
        &[(
            "Main.kt",
            "class A { companion object {\n\
             \x20   operator fun of(vararg s: String): A = A()\n\
             \x20   operator fun of(x: String): A? = null\n\
             } }\n\
             class B<T> { companion object {\n\
             \x20   operator fun of(vararg s: String): B<String> = B()\n\
             \x20   operator fun of(x: String): B<String> = B()\n\
             } }\n\
             class S { companion object {\n\
             \x20   operator fun of(vararg s: String): S? = null\n\
             \x20   operator fun of(x: String): S? = null\n\
             } }\n",
        )],
        4,
    );
}

#[test]
fn results_must_be_the_outer_classifier() {
    assert_same(
        "of_outer_classifier",
        &[(
            "Main.kt",
            "class D { companion object {\n\
             \x20   operator fun of(vararg s: String) = D\n\
             } }\n\
             class M { companion object {\n\
             \x20   operator fun of(vararg s: String): String? = null\n\
             } }\n\
             open class Base { companion object {\n\
             \x20   operator fun of(vararg s: String): Sub = Sub()\n\
             } }\n\
             class Sub : Base()\n\
             class G<T> { companion object {\n\
             \x20   operator fun <T> of(vararg s: T): G<String> = G()\n\
             } }\n\
             typealias A = Aliased\n\
             class Aliased { companion object {\n\
             \x20   operator fun of(vararg s: String): A = Aliased()\n\
             } }\n\
             class Both { companion object {\n\
             \x20   operator fun of(vararg s: String): Both = Both()\n\
             \x20   operator fun of(x: String): String = x\n\
             } }\n",
        )],
        5,
    );
}

#[test]
fn platform_inferred_result_is_potentially_nullable() {
    assert_same(
        "of_platform",
        &[
            (
                "Intermediate.java",
                "public class Intermediate {\n\
                 \x20   static <T> T flexible() { return null; }\n\
                 }\n",
            ),
            (
                "Main.kt",
                "class KotlinClass { companion object {\n\
                 \x20   operator fun of() = Intermediate.flexible<KotlinClass>()\n\
                 \x20   operator fun of(vararg ps: String): KotlinClass = KotlinClass()\n\
                 } }\n\
                 class ReversedClass { companion object {\n\
                 \x20   operator fun of(vararg ss: String) = Intermediate.flexible<ReversedClass>()\n\
                 } }\n",
            ),
        ],
        2,
    );
}

#[test]
fn matching_generic_overloads_agree_under_substitution() {
    assert_same(
        "of_generic",
        &[(
            "Main.kt",
            "class MyList<T> { companion object {\n\
             \x20   operator fun <T> of(vararg vs: T): MyList<T> = MyList()\n\
             \x20   operator fun <T> of(v: T): MyList<T> = MyList()\n\
             } }\n",
        )],
        0,
    );
}

#[test]
fn vararg_overloads_compare_value_types_and_generic_headers() {
    let source = r#"class Parameters<T> {
    companion object {
        operator fun <T> of(vararg all: T): Parameters<T> = Parameters()
        operator fun <U> of(item: U?): Parameters<U> = Parameters()
    }
}
class Reification<T> {
    companion object {
        operator fun <T> of(vararg all: T): Reification<T> = Reification()
        operator inline fun <reified U> of(): Reification<U> = Reification()
    }
}
class Bounds<T> {
    companion object {
        operator fun <T : CharSequence> of(vararg all: T): Bounds<T> = Bounds()
        operator fun <U : Any> of(): Bounds<U> = Bounds()
    }
}
class Accepted<T> {
    companion object {
        operator fun <T : CharSequence> of(vararg all: T): Accepted<T> = Accepted()
        operator fun <U : CharSequence> of(item: U): Accepted<U> = Accepted()
    }
}
class EquivalentBounds<T> {
    companion object {
        operator fun <T : Any> of(vararg all: T): EquivalentBounds<T> = EquivalentBounds()
        operator fun <U> of(item: U): EquivalentBounds<U> where U : Any = EquivalentBounds()
    }
}
"#;
    let (reference, actual) = both(
        "of_compatibility",
        &[("Main.kt", source)],
        &[LANGUAGE, "-Xrender-internal-diagnostic-names"],
    );
    assert_eq!(reference.len(), 3, "reference ledger: {reference:#?}");
    assert_eq!(actual, reference);
}

#[test]
fn operator_of_requires_collection_literals() {
    let source = r#"operator fun of(vararg values: String): String = ""
class Items {
    operator fun of(vararg values: String): Items = Items()
    companion object {
        operator fun of(vararg values: Int): Items? = null
    }
}
fun enclosing() {
    operator fun of(vararg values: String): String = ""
}
"#;
    let (reference, actual) = both(
        "of_without_collection_literals",
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names"],
    );
    assert_eq!(reference.len(), 4, "reference ledger: {reference:#?}");
    assert_eq!(actual, reference);
}

#[test]
fn platform_type_arguments_can_match_the_vararg_result() {
    assert_same(
        "of_flexible_argument",
        &[
            (
                "NotNull.java",
                r#"package org.jetbrains.annotations;

public @interface NotNull {}
"#,
            ),
            (
                "Intermediate.java",
                r#"import org.jetbrains.annotations.NotNull;
public class Intermediate {
    @NotNull static Holder<String> holder() { return new Holder<String>(); }
}
"#,
            ),
            (
                "Main.kt",
                r#"class Holder<T> {
    companion object {
        operator fun of() = Intermediate.holder()
        operator fun of(vararg values: String): Holder<String> = Holder()
    }
}
"#,
            ),
        ],
        0,
    );
}

#[test]
fn parameter_types_must_match_the_vararg_element() {
    assert_same(
        "of_parameter_types",
        &[(
            "inconsistentParameterTypes.kt",
            include_str!("fixtures/inconsistentParameterTypes.kt"),
        )],
        14,
    );
}

#[test]
fn type_parameters_must_match_the_vararg_overload() {
    assert_same(
        "of_type_parameters",
        &[(
            "typeParameterMismatches.kt",
            include_str!("fixtures/typeParameterMismatches.kt"),
        )],
        6,
    );
}

#[test]
fn reified_type_parameters_must_match_the_vararg_overload() {
    assert_same(
        "of_reified",
        &[(
            "reifiednessMismatches.kt",
            include_str!("fixtures/reifiednessMismatches.kt"),
        )],
        2,
    );
}

#[test]
fn a_typealias_must_not_expose_a_less_visible_expansion() {
    assert_same(
        "exposed_typealias",
        &[(
            "exposedExpandedType.kt",
            include_str!("fixtures/exposedExpandedType.kt"),
        )],
        20,
    );
}

#[test]
fn a_nested_class_of_the_same_name_is_not_the_outer_classifier() {
    assert_same(
        "of_nested_namesake",
        &[(
            "nestedNamesake.kt",
            "class C {\n    class C\n\n    companion object {\n        operator fun of(): C = C()\n        operator fun of(vararg args: String) = C()\n    }\n}\n",
        )],
        2,
    );
}

//! A Java declaration in a `@NullMarked` scope enhances its types, so kotlinc asserts no value
//! handed to it: neither an argument for a parameter that is a type variable, nor the value a
//! lambda produces for a functional interface whose result is that variable. The value that
//! leaves a Kotlin function with a declared type keeps its check. Classes are compared byte for
//! byte with kotlinc's.

use super::common;

#[test]
fn a_marked_type_variable_asserts_neither_its_argument_nor_a_lambda_result() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "Box.java",
            "package sample;\n\
             import java.util.function.Function;\n\
             @org.jspecify.annotations.NullMarked public class Box<T> {\n\
                 public static <T> Box<T> just(T value) { return new Box<>(); }\n\
                 public static <T> Box<T> empty() { return new Box<>(); }\n\
                 public Box<T> onError(Function<? super Throwable, ? extends Box<? extends T>> f) {\n\
                     return this;\n\
                 }\n\
             }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = r#"import sample.Box

fun recovered(source: Box<String>): Box<String> =
    source.onError { error ->
        println("recovering")
        Box.empty()
    }

fun declared(source: Box<String>): Box<String> =
    source.onError(fun(error: Throwable): Box<String> = Box.empty())

fun wrapped(deny: Boolean): Box<List<String>> {
    if (deny) {
        return Box.just(java.util.Collections.emptyList<String>())
    }
    return Box.empty()
}
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "MarkedTypeVariable",
        source,
        "MarkedTypeVariableKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin facade");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "a marked type variable must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

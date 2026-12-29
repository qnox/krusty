//! A Java `@NotNull List<T>` parameter is `(Mutable)List<T!>`, so a read-only list fits a generic
//! Java class's constructor as it fits the unannotated one.

use super::common;

const SOURCES: [(&str, &str); 2] = [
    (
        "org/jetbrains/annotations/NotNull.java",
        "package org.jetbrains.annotations;\n\
         public @interface NotNull {}\n",
    ),
    (
        "p/Box.java",
        "package p;\n\
         import org.jetbrains.annotations.NotNull;\n\
         import java.util.List;\n\
         import java.util.Map;\n\
         public class Box<T> {\n\
             public final Object held;\n\
             public Box(@NotNull List<T> values) { held = values; }\n\
             public Box(@NotNull Map<T, T> values) { held = values; }\n\
         }\n",
    ),
];

#[test]
fn a_read_only_collection_reaches_a_not_null_generic_constructor_parameter_like_kotlinc() {
    let sources = SOURCES.map(|(path, source)| (path.to_string(), source.to_string()));
    let Some((java_dir, _)) = common::javac_compile(&sources, &[]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    common::assert_class_code_matches_kotlinc_jdk_cp(
        "NotNullCollectionConstructor",
        "import p.Box\n\
         \n\
         fun inferred() = Box(listOf(\"a\")).held\n\
         fun written() = Box<String>(listOf(\"a\")).held\n\
         fun mapped() = Box(mapOf(\"a\" to \"b\")).held\n\
         fun mutable() = Box(mutableListOf(\"a\")).held\n",
        "NotNullCollectionConstructorKt",
        std::slice::from_ref(&java_dir),
    );
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}

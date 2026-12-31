//! A CLASSPATH annotation on an enum constant is resolved through the file's imports and emitted with
//! the retention its compiled annotation class declares: `@Retention(RUNTIME)` →
//! `RuntimeVisibleAnnotations`, `@Retention(BINARY)` → `RuntimeInvisibleAnnotations` — matching
//! kotlinc. (This is the `@SerialName` case: the annotation type lives in another module.)

use super::common;

const LIB: &str = "package lib\n\
    @Retention(AnnotationRetention.RUNTIME)\n\
    annotation class Vis(val v: String)\n\
    @Retention(AnnotationRetention.BINARY)\n\
    annotation class Inv(val v: String)\n\
    @Retention(AnnotationRetention.SOURCE)\n\
    annotation class Src(val v: String)\n";

fn role_bytes() -> Vec<u8> {
    let jdk = common::jdk_modules();
    let sl = common::stdlib_jar();
    let lib = common::compile_lib("annlib", LIB).expect("compile annotation lib");
    let classes = common::expect_compile_in_process(
        "package demo\n\
         import lib.Vis\n\
         import lib.Inv\n\
         import lib.Src\n\
         enum class Role {\n\
             @Vis(\"a\") @Inv(\"b\") @Src(\"c\") A,\n\
             B,\n\
         }\n",
        "File",
        &[lib, sl, jdk.clone()],
        Some(jdk.as_path()),
    );
    classes
        .into_iter()
        .find(|(n, _)| n == "demo/Role")
        .expect("demo/Role emitted")
        .1
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn kotlin_annotation_metadata_is_byte_identical_to_kotlinc() {
    let build = common::compile_libs_build("annotation_metadata_bytes", &[("Lib.kt", LIB)])
        .expect("compile annotation library with krusty");
    let reference = build
        .reference_out()
        .expect("compile annotation library with kotlinc");
    for classifier in ["Vis", "Inv", "Src"] {
        let relative = format!("lib/{classifier}.class");
        let krusty = std::fs::read(build.krusty_out().join(&relative))
            .unwrap_or_else(|error| panic!("read krusty {relative}: {error}"));
        let kotlinc = std::fs::read(reference.join(&relative))
            .unwrap_or_else(|error| panic!("read kotlinc {relative}: {error}"));
        assert_eq!(krusty, kotlinc, "{relative}");
    }
}

#[test]
fn classpath_annotation_retention_splits_visible_invisible_drops_source() {
    let bytes = role_bytes();
    assert!(
        contains(&bytes, "RuntimeVisibleAnnotations"),
        "no visible attr"
    );
    assert!(contains(&bytes, "Llib/Vis;"), "RUNTIME annotation missing");
    assert!(
        contains(&bytes, "RuntimeInvisibleAnnotations"),
        "no invisible attr"
    );
    assert!(contains(&bytes, "Llib/Inv;"), "BINARY annotation missing");
    assert!(
        !contains(&bytes, "Llib/Src;"),
        "SOURCE annotation must be dropped"
    );
}

#[test]
fn classpath_low_priority_annotation_reaches_overload_selection() {
    let library = common::compile_lib(
        "low_priority_metadata",
        r#"package lib
@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
@kotlin.internal.LowPriorityInOverloadResolution
fun choose(value: Int) = "low"
fun choose(value: Any) = "normal"
"#,
    )
    .expect("compile low-priority library");
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let classes = common::compile_in_process(
        "import lib.choose\nfun box(): String = choose(1)\n",
        "LowPriorityConsumer",
        &[library.clone(), stdlib.clone(), jdk.clone()],
        Some(jdk.as_path()),
    )
    .expect("compile consumer");
    let output = common::run_box(&classes, "LowPriorityConsumerKt", &[library, stdlib])
        .expect("pooled box runner unavailable");
    assert_eq!(output.trim(), "normal");
}

/// A RUNTIME annotation on a module-level source function reaches the emitted class file,
/// proving annotations travel through Signature -> FunctionInfo -> emission.
#[test]
fn module_function_annotation_is_emitted() {
    let jdk = common::jdk_modules();
    let sl = common::stdlib_jar();
    let lib = common::compile_lib("module_fn_annlib", LIB).expect("compile annotation lib");
    let classes = common::expect_compile_in_process(
        "package demo\n\
         import lib.Vis\n\
         @Vis(\"module-fun\")\n\
         fun annotated() {}\n\
         fun box(): String { annotated(); return \"OK\" }\n",
        "File",
        &[lib, sl, jdk.clone()],
        Some(jdk.as_path()),
    );
    let bytes = classes
        .into_iter()
        .find(|(n, _)| n == "demo/FileKt")
        .expect("demo/FileKt emitted")
        .1;
    assert!(
        contains(&bytes, "RuntimeVisibleAnnotations"),
        "no visible attr on module function"
    );
    assert!(
        contains(&bytes, "Llib/Vis;"),
        "RUNTIME annotation missing on module function"
    );
}

/// A Java annotation that declares no `@Retention` is CLASS-retained for Java, but kotlinc treats it
/// as RUNTIME and writes each Kotlin application into the visible attributes.
#[test]
fn a_java_annotation_without_retention_is_emitted_as_kotlinc_emits_it() {
    let java = [(
        "Plain.java".to_string(),
        "package lib;\npublic @interface Plain {}\n".to_string(),
    )];
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac compiles the Java annotation");
    common::assert_classes_identical_to_kotlinc_against_jdk(
        "Marked",
        "package demo\n\
         import lib.Plain\n\
         @Plain\n\
         class Marked {\n\
             @Plain fun marked(@Plain value: Int) = value\n\
         }\n",
        &["demo/Marked"],
        &[library],
    );
}

/// Without a `@Target`, a Java annotation keeps kotlinc's default targets: a constructor `val` also
/// annotates its property, and a property needs no backing field to take it.
#[test]
fn a_java_annotation_without_a_target_is_placed_on_properties_as_kotlinc_places_it() {
    let java = [(
        "Anywhere.java".to_string(),
        "package lib;\npublic @interface Anywhere {}\n".to_string(),
    )];
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac compiles the Java annotation");
    common::assert_classes_identical_to_kotlinc_against_jdk(
        "Placed",
        "package demo\n\
         import lib.Anywhere\n\
         class Placed(@Anywhere val constructed: Int) {\n\
             @Anywhere val computed get() = 2\n\
             @Anywhere val stored = 1\n\
         }\n",
        &["demo/Placed"],
        &[library],
    );
}

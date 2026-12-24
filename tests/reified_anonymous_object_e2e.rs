//! An anonymous object created inside `inline fun <reified T>` is a separate class at each call.
//! The declaration class keeps the reified marker. The call-site class uses the type argument.

use super::common;
use std::path::Path;

type CompiledClass = (String, Vec<u8>);
type MethodIdentity = (String, String, bool);
type AccessorSlot = (String, String);
type PropertyAccessors = (String, Option<AccessorSlot>, Option<AccessorSlot>);

fn collect_class_names(root: &Path, directory: &Path, names: &mut Vec<String>) {
    for entry in std::fs::read_dir(directory).expect("read compiler output") {
        let path = entry.expect("read compiler output entry").path();
        if path.is_dir() {
            collect_class_names(root, &path, names);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("class") {
            names.push(
                path.strip_prefix(root)
                    .expect("class below output root")
                    .with_extension("")
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            );
        }
    }
}

fn class_names(stem: &str, source: &str) -> (Vec<String>, Vec<String>) {
    let work = common::scratch_dir().expect("allocate anonymous-object fixture");
    let source_path = work.join(format!("{stem}.kt"));
    let krusty_output = work.join("krusty");
    let reference_output = work.join("reference");
    std::fs::write(&source_path, source).expect("write anonymous-object fixture");
    std::fs::create_dir_all(&krusty_output).expect("create krusty output");
    std::fs::create_dir_all(&reference_output).expect("create reference output");

    let krusty = std::process::Command::new(common::krusty_binary())
        .args(["-d", krusty_output.to_str().expect("UTF-8 output")])
        .arg("-no-reflect")
        .arg(&source_path)
        .output()
        .expect("run krusty");
    assert!(
        krusty.status.success(),
        "{stem}: krusty failed: {}",
        String::from_utf8_lossy(&krusty.stderr)
    );
    let reference_args = vec![
        "-d".to_string(),
        reference_output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        source_path.to_string_lossy().into_owned(),
    ];
    let (code, stderr) =
        common::kotlinc_compile(&reference_args).expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "{stem}: kotlinc failed: {stderr}");

    let mut krusty_names = Vec::new();
    collect_class_names(&krusty_output, &krusty_output, &mut krusty_names);
    krusty_names.sort();
    let mut reference_names = Vec::new();
    collect_class_names(&reference_output, &reference_output, &mut reference_names);
    reference_names.sort();
    let _ = std::fs::remove_dir_all(work);
    (reference_names, krusty_names)
}

const INSTANCE: &str = "\
interface Face { fun bar(x: Any): Boolean }\n\
class Token\n\
class Other\n\
inline fun <reified T> b(): Face = object : Face {\n\
    override fun bar(x: Any): Boolean = x is T\n\
}\n\
fun box(): String {\n\
    val face = b<Token>()\n\
    if (!face.bar(Token()) || face.bar(Other())) return \"fail\"\n\
    return \"OK\"\n\
}\n";

#[test]
fn inline_anonymous_object_preserves_its_enclosing_reified_parameter() {
    let source = r#"
        interface I {
            val selected: kotlin.reflect.KClass<*>
        }
        class C<T>

        private inline fun <reified T> C<T>.f() = object : I {
            override val selected = T::class
        }

        fun box(): String {
            val values = arrayOf(C<String>().f(), C<Int>().f())
            return if (values[0].selected == String::class && values[1].selected == Int::class) "OK"
            else "wrong reified types"
        }
    "#;

    let diagnostics = common::checker_diags_with_stdlib(source)
        .expect("the frontend test toolchain must be available");
    assert_eq!(diagnostics, Vec::<String>::new());
    common::expect_box_same_as_kotlinc(source, "ReifiedAnonymousProperty");
}

#[test]
fn a_reified_anonymous_instance_test_matches_kotlinc() {
    common::expect_box_same_as_kotlinc(INSTANCE, "ReifiedAnonymousInstance");
    let (reference, krusty) = class_names("ReifiedAnonymousInstance", INSTANCE);
    assert_eq!(krusty, reference);
    assert!(reference.iter().any(|name| name.contains("$$inlined$b$1")));
    assert!(reference
        .iter()
        .any(|name| name.ends_with("$b$1") && !name.contains("$$inlined$")));
}

const PROPERTIES: &str = "\
interface Cell<T> {\n\
    val item: T\n\
    var slot: T\n\
    fun shown(): String\n\
}\n\
class Token\n\
inline fun <reified T : Any> make(seed: T): Cell<T> = object : Cell<T> {\n\
    override val item: T\n\
        get() = if (T::class.simpleName != null) seed else seed\n\
    override var slot: T = seed\n\
        get() = field\n\
        set(value) {\n\
            val probe: Any = value\n\
            if (probe is T) field = value\n\
        }\n\
    val T.mark: Boolean\n\
        get() = T::class.simpleName != null\n\
    override fun shown(): String = if (item.mark) \"y\" else \"n\"\n\
}\n\
fun box(): String {\n\
    val cell = make(Token())\n\
    val first = cell.item\n\
    if (cell.shown() != \"y\") return \"mark\"\n\
    cell.slot = Token()\n\
    if (cell.slot === first) return \"slot\"\n\
    return \"OK\"\n\
}\n";

fn compiled_classes(stem: &str, source: &str) -> (Vec<CompiledClass>, Vec<CompiledClass>) {
    let work = common::scratch_dir().expect("allocate anonymous-object fixture");
    let source_path = work.join(format!("{stem}.kt"));
    let krusty_output = work.join("krusty");
    let reference_output = work.join("reference");
    std::fs::write(&source_path, source).expect("write anonymous-object fixture");
    std::fs::create_dir_all(&krusty_output).expect("create krusty output");
    std::fs::create_dir_all(&reference_output).expect("create reference output");
    let krusty = std::process::Command::new(common::krusty_binary())
        .args(["-d", krusty_output.to_str().expect("UTF-8 output")])
        .arg("-no-reflect")
        .arg(&source_path)
        .output()
        .expect("run krusty");
    assert!(
        krusty.status.success(),
        "{stem}: krusty failed: {}",
        String::from_utf8_lossy(&krusty.stderr)
    );
    let reference_args = vec![
        "-d".to_string(),
        reference_output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        source_path.to_string_lossy().into_owned(),
    ];
    let (code, stderr) =
        common::kotlinc_compile(&reference_args).expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "{stem}: kotlinc failed: {stderr}");
    let read = |root: &Path| {
        let mut classes = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory).expect("read compiler output") {
                let path = entry.expect("read compiler output entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().and_then(|extension| extension.to_str()) == Some("class")
                {
                    let name = path
                        .strip_prefix(root)
                        .expect("class below output root")
                        .with_extension("")
                        .to_string_lossy()
                        .replace(std::path::MAIN_SEPARATOR, "/");
                    classes.push((name, std::fs::read(&path).expect("read compiled class")));
                }
            }
        }
        classes.sort_by(|left, right| left.0.cmp(&right.0));
        classes
    };
    let compiled = (read(&reference_output), read(&krusty_output));
    let _ = std::fs::remove_dir_all(work);
    compiled
}

fn accessor_identity(
    info: &krusty::jvm::classreader::ClassInfo,
) -> (Vec<MethodIdentity>, Vec<PropertyAccessors>) {
    let mut methods = info
        .methods
        .iter()
        .map(|method| {
            (
                method.name.clone(),
                method.descriptor.clone(),
                method.is_bridge(),
            )
        })
        .collect::<Vec<_>>();
    methods.sort();
    let mut properties = info
        .kotlin_members()
        .expect("member metadata decodes")
        .class_properties
        .iter()
        .filter_map(|property| {
            let getter = property
                .getter
                .as_ref()
                .map(|getter| (getter.name.clone(), getter.desc.clone()));
            let setter = property
                .setter
                .as_ref()
                .map(|setter| (setter.name.clone(), setter.desc.clone()));
            (getter.is_some() || setter.is_some()).then_some((
                property.name.clone(),
                getter,
                setter,
            ))
        })
        .collect::<Vec<_>>();
    properties.sort();
    (methods, properties)
}

#[test]
fn a_reified_anonymous_object_copies_property_accessors_like_kotlinc() {
    common::expect_box_same_as_kotlinc(PROPERTIES, "ReifiedAnonymousProperties");
    let (reference, krusty) = compiled_classes("ReifiedAnonymousProperties", PROPERTIES);
    let reference_names = reference
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    let krusty_names = krusty
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    assert_eq!(krusty_names, reference_names);
    let inlined = reference_names
        .iter()
        .find(|name| name.contains("$$inlined$make$"))
        .expect("the call site has its own anonymous class")
        .clone();
    let reference_bytes = reference
        .iter()
        .find(|(name, _)| name == &inlined)
        .map(|(_, bytes)| bytes.as_slice())
        .expect("reference class");
    let krusty_bytes = krusty
        .iter()
        .find(|(name, _)| name == &inlined)
        .map(|(_, bytes)| bytes.as_slice())
        .expect("krusty class");
    let reference_info =
        krusty::jvm::classreader::parse_class(reference_bytes).expect("parse reference class");
    let krusty_info =
        krusty::jvm::classreader::parse_class(krusty_bytes).expect("parse krusty class");
    assert_eq!(
        accessor_identity(&krusty_info),
        accessor_identity(&reference_info),
        "{inlined} accessor, bridge, and metadata identities"
    );
}

#[test]
fn a_private_inline_anonymous_object_is_used_as_its_supertype() {
    // Two call sites each get a class. The values meet as the interface, not as the declaration
    // class, so neither copy is cast back to `...$f$1`.
    common::expect_box_same_as_kotlinc(
        r#"
interface I
class C<T>

private inline fun <reified T> C<T>.f() = object : I {
    val unused = T::class
}

fun box(): String {
    val t1 = C<String>().f()
    val t2 = C<String>().f()
    arrayOf(t1, t2)
    return "OK"
}
"#,
        "PrivateInlineAnonymousSupertype",
    );
}

const MATCHER: &str = r#"package lib

import kotlin.reflect.typeOf

inline fun <reified T> matcher(): (Any?) -> Boolean = object : (Any?) -> Boolean {
    override fun invoke(value: Any?): Boolean = value is T
}

inline fun <reified T> isA(value: Any?): Boolean = value is T

inline fun <reified T> forwarded(): (Any?) -> Boolean = object : (Any?) -> Boolean {
    override fun invoke(value: Any?): Boolean = isA<T>(value)
}

inline fun <reified T> typed(): () -> String = object : () -> String {
    override fun invoke(): String = typeOf<T>().toString()
}
"#;

const MATCHER_USE: &str = r#"import kotlin.reflect.typeOf
import lib.*

fun box(): String {
    if (!matcher<String>()("a") || matcher<String>()(1)) return "is"
    if (!forwarded<String>()("a") || forwarded<String>()(1)) return "forwarded"
    if (typed<String>()() != typeOf<String>().toString()) return "typeOf"
    return "OK"
}
"#;

#[test]
fn an_object_in_a_reified_body_keeps_its_markers_for_another_module() {
    // The consumer regenerates the dependency's own class; without its markers and the
    // `needClassReification` guard the copy would still test, forward or describe `Object`.
    let output = common::expect_box_run_against_ref("reified_object_markers", MATCHER, MATCHER_USE)
        .expect("reference kotlinc is provisioned");
    assert_eq!(output, "OK");
    let classes = common::classes_against_kotlinc_module(&[("Lib.kt", MATCHER)]);
    assert_eq!(
        classes.reference.keys().collect::<Vec<_>>(),
        [
            "lib/LibKt",
            "lib/LibKt$forwarded$1",
            "lib/LibKt$matcher$1",
            "lib/LibKt$typed$1",
        ]
    );
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

const CATCH_OBJECT: &str = r#"// LANGUAGE: +AllowReifiedTypeInCatchClause
package lib

interface CatchProbe {
    fun catches(block: () -> Unit): Boolean
}

inline fun <reified E : Throwable> catchProbe(): CatchProbe = object : CatchProbe {
    override fun catches(block: () -> Unit): Boolean = try {
        block()
        false
    } catch (ignored: E) {
        true
    }
}
"#;

#[test]
fn a_catch_marker_only_object_is_regenerated_for_another_module() {
    let output = common::expect_box_run_against_ref(
        "reified_catch_object_markers",
        CATCH_OBJECT,
        r#"// LANGUAGE: +AllowReifiedTypeInCatchClause
import lib.*

open class ParentFailure : Throwable()
class ChildFailure : ParentFailure()

fun box(): String {
    val probe = catchProbe<ChildFailure>()
    val child = probe.catches { throw ChildFailure() }
    val parentEscaped = try {
        probe.catches { throw ParentFailure() }
        false
    } catch (ignored: ParentFailure) {
        true
    }
    return if (child && parentEscaped) "OK" else "FAIL"
}
"#,
    )
    .expect("reference kotlinc is provisioned");
    assert_eq!(output, "OK");
    let classes = common::classes_against_kotlinc_module(&[("Lib.kt", CATCH_OBJECT)]);
    assert_eq!(
        classes.reference.keys().collect::<Vec<_>>(),
        ["lib/CatchProbe", "lib/LibKt", "lib/LibKt$catchProbe$1"]
    );
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_nested_inline_members_own_reified_catch_does_not_reify_its_object() {
    // This is the upstream `nestedReifiedCatch.kt` corpus case verbatim. The repository regression
    // asserts its exact `OK`; the JVM conformance matrix supplies the kotlinc differential oracle.
    common::expect_box_ok_with_stdlib(
        r#"// LANGUAGE: +AllowReifiedTypeInCatchClause

inline fun <reified E : Throwable> f(): String {
    try {
        return object {
            inline fun <reified E : Throwable> throwAndCatch(): String {
                try {
                    throw IllegalStateException("Fail 1")
                    return "Fail 2"
                } catch (e: E) {
                    return "OK"
                }
            }

            fun g(): String = throwAndCatch<IllegalStateException>()
        }.g()
    } catch (e: E) {
        return "Fail 3"
    }
}

fun box(): String {
    return f<AssertionError>()
}
"#,
        "NestedReifiedCatchInAnonymousObject",
    );
}

#[test]
fn inferred_anonymous_superclass_keeps_captured_type_parameter_identities() {
    let source = include_str!("reified_anonymous_object_e2e/capturedSuperclass.kt");
    let reference = common::kotlinc_box_files_result(
        &[("CapturedSuperclass.kt", source)],
        "test.CapturedSuperclassKt",
    );
    assert_eq!(reference, "OK");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(source, "CapturedSuperclass", &[stdlib], Some(jdk.as_path())),
        reference,
    );
}

#[test]
fn copied_anonymous_metadata_keeps_declaration_captures() {
    let source = include_str!("reified_anonymous_object_e2e/capturedSuperclass.kt");
    let (reference_classes, actual_classes) = compiled_classes("CapturedSuperclass", source);
    let copy = "test/CapturedSuperclassKt$box$$inlined$lift$1";
    let read = |classes: &[(String, Vec<u8>)]| {
        let bytes = &classes
            .iter()
            .find(|(name, _)| name == copy)
            .expect("call-site class")
            .1;
        krusty::jvm::classreader::parse_class(bytes).expect("read call-site class")
    };
    let reference = read(&reference_classes);
    let actual = read(&actual_classes);
    assert_eq!(actual.signature, reference.signature);
    let inspect = |classes: &[(String, Vec<u8>)]| {
        let directory = common::scratch_dir().expect("allocate metadata oracle");
        for (name, bytes) in classes {
            let path = directory.join(format!("{name}.class"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let driver = directory.join("CapturedMetadata.java");
        std::fs::write(
            &driver,
            include_str!("reified_anonymous_object_e2e/CapturedMetadata.java"),
        )
        .unwrap();
        let lib = krusty::toolchain::kotlinc_lib_dir().expect("exact compiler distribution");
        let classpath = std::env::join_paths([
            directory.clone(),
            lib.join("kotlin-compiler.jar"),
            lib.join("kotlin-stdlib.jar"),
        ])
        .unwrap();
        let output = common::javac_run(
            driver.to_str().unwrap(),
            classpath.to_str().unwrap(),
            directory.to_str().unwrap(),
            "CapturedMetadata",
        )
        .expect("run the compiler's metadata decoder");
        std::fs::remove_dir_all(directory).unwrap();
        output
    };
    let reference_metadata = inspect(&reference_classes);
    assert_eq!(reference_metadata, "1|test/Inv|true|0");
    assert_eq!(inspect(&actual_classes), reference_metadata);
}

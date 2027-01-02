//! `krusty kotlinc-native`: sources in several files compiled against the Native stdlib KLIB and
//! linked into a static program that runs.
//!
//! The program's answer is first established on the JVM lane from the same declarations; the
//! Native program checks it and fails with an uncaught exception when it differs.

use std::path::Path;
use std::process::{Command, Output};

use super::common;

const SHAPES: &str = "\
interface Shape {
    fun area(): Int
}

class Rectangle(private val width: Int, private val height: Int) : Shape {
    override fun area(): Int = width * height
}

fun Shape.doubled(): Int = area() * 2

fun total(shapes: List<Shape>): Int {
    var sum = 0
    for (shape in shapes) sum += shape.doubled()
    return sum
}
";

const MAIN: &str = "\
fun box(): String = if (total(listOf(Rectangle(2, 3), Rectangle(4, 5))) == 52) \"OK\" else \"fail\"

fun main() {
    val result = box()
    if (result != \"OK\") throw IllegalStateException(result)
}
";

fn completed(output: Output) -> (Option<i32>, String, String) {
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Whether this host links Native programs for a Kotlin/Native target and has the Native stdlib.
fn native_compiler_available() -> bool {
    let linkable = krusty_native::NativeTarget::host()
        .is_some_and(|target| target.konan_name().is_some() && krusty_native::can_link(target));
    if !linkable {
        return false;
    }
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    );
    assert!(
        stdlib.is_some() || std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
        "required Native stdlib KLIB is unavailable"
    );
    stdlib.is_some()
}

#[test]
fn a_program_from_several_files_compiles_links_and_runs() {
    if !native_compiler_available() {
        return;
    }
    common::expect_box_ok_with_stdlib(&format!("{SHAPES}\n{MAIN}"), "compilerCommand");

    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let shapes = scratch.join("shapes.kt");
    let main = scratch.join("main.kt");
    std::fs::write(&shapes, SHAPES).expect("write shapes.kt");
    std::fs::write(&main, MAIN).expect("write main.kt");

    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("app"))
        .arg(&shapes)
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    assert_eq!(completed(run), (Some(0), String::new(), String::new()));
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// The console functions and `Any?.toString()` run through their stdlib bodies: a safe call over
/// the argument and the root class's members, which the runtime dispatches on the receiver.
const PRINTING: &str = "\
class Named(private val name: String) {
    override fun toString(): String = \"Named($name)\"
}

fun render(value: Any?): String = value.toString()

fun box(): String {
    if (render(null) != \"null\") return \"absent\"
    if (render(42) != \"42\") return \"number\"
    if (render(Named(\"value\")) != \"Named(value)\") return \"named\"
    return \"OK\"
}

fun main() {
    val result = box()
    if (result != \"OK\") throw IllegalStateException(result)
    val absent: Any? = null
    println(\"text\")
    println(absent)
    println(42)
    println(Named(\"value\"))
    print(\"no newline\")
    println()
}
";

#[test]
fn a_program_prints_through_the_stdlib_bodies() {
    if !native_compiler_available() {
        return;
    }
    assert_eq!(common::kotlinc_box_result(PRINTING), "OK");
    common::expect_box_ok_with_stdlib(PRINTING, "compilerCommandPrinting");

    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let main = scratch.join("main.kt");
    std::fs::write(&main, PRINTING).expect("write main.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    assert_eq!(
        completed(run),
        (
            Some(0),
            "text\nnull\n42\nNamed(value)\nno newline\n".to_owned(),
            String::new()
        )
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// Iterables of the program next to the stdlib's: `map` reaches `collectionSizeOrDefault`, whose
/// body smart-casts its receiver to `Collection<*>` and reads `size` through the interface's
/// accessor, and `is` against a read-only collection interface answers for runtime collections
/// and for classes of the program alike.
const COLLECTION_CLASSES: &str = "\
class Letters : Iterable<String> {
    override fun iterator(): Iterator<String> = listOf(\"c\", \"b\", \"a\").iterator()
}

open class Pair2 : Collection<String> {
    override val size: Int get() = 2
    override fun isEmpty(): Boolean = size == 0
    override fun contains(element: String): Boolean = element == \"x\" || element == \"y\"
    override fun containsAll(elements: Collection<String>): Boolean {
        for (element in elements) if (!contains(element)) return false
        return true
    }
    override fun iterator(): Iterator<String> = listOf(\"x\", \"y\").iterator()
}

class SubPair : Pair2()

";

const COLLECTION_MAIN: &str = "\
fun sized(values: Iterable<String>): Boolean = values is Collection<*>

fun box(): String {
    val list: Iterable<String> = listOf(\"a\", \"bb\", \"ccc\")
    if (!sized(list)) return \"a list is a collection\"
    if (sized(Letters())) return \"a plain iterable is no collection\"
    if (!sized(Pair2())) return \"a program collection is a collection\"
    if (!sized(SubPair())) return \"a subclass of a program collection is a collection\"
    val anything: Any = Letters()
    if (anything !is Iterable<*>) return \"letters are iterable\"
    if (anything is List<*>) return \"letters are no list\"
    if (list.map { it.length } != listOf(1, 2, 3)) return \"map\"
    if (Letters().map { it + \"!\" } != listOf(\"c!\", \"b!\", \"a!\")) return \"map without a size\"
    if (list.filter { it.length > 1 } != listOf(\"bb\", \"ccc\")) return \"filter\"
    return \"OK\"
}

fun main() {
    val result = box()
    if (result != \"OK\") throw IllegalStateException(result)
    println(listOf(1, 2).map { it * 2 })
}
";

#[test]
fn a_program_maps_and_checks_collections_through_the_stdlib_bodies() {
    if !native_compiler_available() {
        return;
    }
    let source = format!("{COLLECTION_CLASSES}\n{COLLECTION_MAIN}");
    assert_eq!(common::kotlinc_box_result(&source), "OK");
    common::expect_box_ok_with_stdlib(&source, "compilerCommandCollections");

    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let classes = scratch.join("classes.kt");
    let main = scratch.join("main.kt");
    std::fs::write(&classes, COLLECTION_CLASSES).expect("write classes.kt");
    std::fs::write(&main, COLLECTION_MAIN).expect("write main.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("app"))
        .arg(&classes)
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    assert_eq!(
        completed(run),
        (Some(0), "[2, 4]\n".to_owned(), String::new())
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// `plus` on a list and `single` on text reach generic stdlib functions the program lowers
/// itself, a `when (subject)` block, and `Array<out T>.get` read through a projection.
const GENERIC_CALLS: &str = "\
fun box(): String {
    val joined = listOf(1) + 2
    val sole = \"K\".single()
    return if (joined == listOf(1, 2) && sole == 'K') \"OK\" else \"fail: $joined $sole\"
}

fun main() {
    println(listOf(\"a\") + \"b\")
    println(\"x\".single())
}
";

#[test]
fn a_program_calls_generic_stdlib_functions_through_their_bodies() {
    if !native_compiler_available() {
        return;
    }
    assert_eq!(common::kotlinc_box_result(GENERIC_CALLS), "OK");
    common::expect_box_ok_with_stdlib(GENERIC_CALLS, "compilerCommandGenericCalls");

    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let main = scratch.join("main.kt");
    std::fs::write(&main, GENERIC_CALLS).expect("write main.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    assert_eq!(
        completed(run),
        (Some(0), "[a, b]\nx\n".to_owned(), String::new())
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

const LIBRARY_OBJECTS: &str = "\
fun box(): String {
    val none = setOf<String>()
    val same = none === emptySet<Int>()
    return if (none.isEmpty() && same && Int.Companion === Int) \"OK\" else \"fail: $none $same\"
}

fun main() {
    println(setOf<String>())
    println(setOf<String>() === emptySet<Int>())
    println(Int.Companion === Int)
}
";

#[test]
fn a_program_reads_library_objects_through_the_stdlib_bodies() {
    if !native_compiler_available() {
        return;
    }
    assert_eq!(common::kotlinc_box_result(LIBRARY_OBJECTS), "OK");
    common::expect_box_ok_with_stdlib(LIBRARY_OBJECTS, "compilerCommandLibraryObjects");

    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let main = scratch.join("main.kt");
    std::fs::write(&main, LIBRARY_OBJECTS).expect("write main.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    assert_eq!(
        completed(run),
        (Some(0), "[]\ntrue\ntrue\n".to_owned(), String::new())
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

const COLLECTION_COPIES: &str = "\
fun box(): String {
    val fromArray = arrayOf(1, 2, 2).toSet()
    val fromList = listOf(3, 3).toSet()
    return if (fromArray == setOf(1, 2) && fromList == setOf(3)) \"OK\" else \"fail: $fromArray $fromList\"
}

fun main() {
    println(arrayOf(\"a\", \"b\", \"a\").toSet())
    println(listOf(3, 3).toSet())
    println(listOf<Int>().toSet())
}
";

#[test]
fn a_program_copies_collections_into_sets_through_the_stdlib_bodies() {
    if !native_compiler_available() {
        return;
    }
    assert_eq!(common::kotlinc_box_result(COLLECTION_COPIES), "OK");
    common::expect_box_ok_with_stdlib(COLLECTION_COPIES, "compilerCommandCollectionCopies");

    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let main = scratch.join("main.kt");
    std::fs::write(&main, COLLECTION_COPIES).expect("write main.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("app"))
        .arg(&main)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    assert_eq!(
        completed(run),
        (Some(0), "[a, b]\n[3]\n[]\n".to_owned(), String::new())
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

#[test]
fn a_source_error_is_reported_and_no_program_is_written() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let source = scratch.join("broken.kt");
    std::fs::write(&source, "fun main() {\n    missing()\n}\n").expect("write broken.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("broken"))
        .arg(&source)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (
            Some(1),
            String::new(),
            format!(
                "{}:2:5: error: unresolved reference 'missing'.\n    missing()\n    ^^^^^^^\n",
                source.display()
            )
        )
    );
    assert!(!scratch.join("broken.kexe").exists());
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

const COMMON: &str = "\
expect fun platformName(): String

expect class Counter() {
    fun next(): Int
}

fun greeting(): String = \"hello \" + platformName()
";

const NATIVE: &str = "\
actual fun platformName(): String = \"native\"

actual class Counter actual constructor() {
    private var count = 0
    actual fun next(): Int = ++count
}

fun box(): String {
    val counter = Counter()
    counter.next()
    return if (greeting() == \"hello native\" && counter.next() == 2) \"OK\" else \"fail\"
}

fun main() {
    val result = box()
    if (result != \"OK\") throw IllegalStateException(result)
}
";

/// A multiplatform source set as a build tool passes it: the common fragment's `expect`
/// declarations are actualized by the platform fragment that refines it.
#[test]
fn a_multiplatform_source_set_compiles_its_fragments_into_one_program() {
    if !native_compiler_available() {
        return;
    }
    common::expect_box_ok_with_stdlib(
        &format!(
            "// LANGUAGE: +MultiPlatformProjects\n// MODULE: common\n// FILE: common.kt\n{COMMON}\
             // MODULE: main()()(common)\n// FILE: native.kt\n{NATIVE}"
        ),
        "compilerCommandFragments",
    );

    assert_native_fragments(COMMON, NATIVE, "");
}

#[test]
fn native_fragments_use_builtin_members_of_the_actual_typealias() {
    if !native_compiler_available() {
        return;
    }
    let source = include_str!("box_regressions/multimodule/actualAliasBuiltinCrossWidthMembers.kt");
    let jvm_answer = super::fragment_arguments_e2e::builtin_alias_fragment_jvm_answer(source);
    assert_eq!(jvm_answer, "OK");
    let reference = common::kotlin_native_multimodule_outcome(source)
        .expect("the kotlinc-native oracle runs the fixture");
    assert!(
        matches!(reference, common::NativeModulesOutcome::Answer(answer) if answer == jvm_answer),
        "kotlinc-native must give the JVM kotlinc answer"
    );
    let modules =
        krusty::conformance::split_modules(source).expect("the fixture declares its fragments");
    let [common, platform] = modules.as_slice() else {
        panic!("the fixture has one common and one platform fragment");
    };
    let platform = format!("{}\nfun main() {{ println(box()) }}", platform.files[0].1);
    assert_native_fragments(&common.files[0].1, &platform, &format!("{jvm_answer}\n"));
}

fn assert_native_fragments(common_text: &str, native_text: &str, expected: &str) {
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let common_source = scratch.join("common.kt");
    let native_source = scratch.join("native.kt");
    std::fs::write(&common_source, common_text).expect("write common.kt");
    std::fs::write(&native_source, native_text).expect("write native.kt");

    let compiled = Command::new(common::krusty_binary())
        .args([
            "kotlinc-native",
            "-Xmulti-platform",
            "-Xexpect-actual-classes",
            "-Xfragments=common,native",
            "-Xfragment-refines=native:common",
        ])
        .arg(format!(
            "-Xfragment-sources=common:{}",
            common_source.display()
        ))
        .arg(format!(
            "-Xfragment-sources=native:{}",
            native_source.display()
        ))
        .arg("-o")
        .arg(scratch.join("app"))
        .arg(&common_source)
        .arg(&native_source)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles and links silently"
    );
    let run = common::run_freshly_written(&mut Command::new(scratch.join("app.kexe")))
        .expect("run the Native program");
    let (status, stdout, stderr) = completed(run);
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (Some(0), expected, "")
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

const NUMERIC_CLASS_ANNOTATIONS: &str = "\
package kotlin

import kotlin.reflect.KClass

@Target(AnnotationTarget.CLASS)
@Retention(AnnotationRetention.SOURCE)
annotation class NumericClass(vararg val actualizations: KClass<*>)
";

const NUMERIC_CLASS_COMMON: &str = "\
import kotlinx.cinterop.convert

@kotlin.NumericClass(Long::class)
expect class NSInteger {
    fun toLong(): Long
}

expect fun acceptNSInteger(num: NSInteger)
expect fun getNSInteger(): NSInteger
expect fun acceptLong(num: Long)

var sum: Long = 0L

@kotlin.NumericClass(UInt::class)
expect value class SizeT {
    fun toULong(): ULong
}

expect fun acceptSizeT(num: SizeT)
expect fun getSize(): SizeT
expect fun acceptULong(length: ULong)

sealed class OverloadVariant {
    data object NSInteger : OverloadVariant()
    data object Long : OverloadVariant()
    data object Int : OverloadVariant()
}

fun acceptNSIntegerOrInt(num: NSInteger) = OverloadVariant.NSInteger
fun acceptNSIntegerOrInt(num: Int) = OverloadVariant.Int
fun acceptLongOrInt(num: Long) = OverloadVariant.Long
fun acceptLongOrInt(num: Int) = OverloadVariant.Int

@OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
fun converted(): OverloadVariant = acceptNSIntegerOrInt(0.convert())

fun common(): String {
    acceptNSInteger(10)
    acceptNSInteger(1_000_000_000_000L)
    acceptLong(getNSInteger())
    acceptULong(getSize())
    acceptSizeT(30u)
    val _ignore1: OverloadVariant.Int = acceptNSIntegerOrInt(20)
    val _ignore2: OverloadVariant.Long = acceptLongOrInt(getNSInteger())
    var a: NSInteger = 10
    acceptNSInteger(a)
    acceptLong(a)
    var b: Long = getNSInteger()
    acceptNSInteger(b)
    var c: ULong = getSize()
    acceptULong(c)
    if (converted() !== OverloadVariant.NSInteger) return \"FAIL: convert\"
    @OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
    val narrowed: UByte = 300.convert()
    if (narrowed != 44.toUByte()) return \"FAIL: convert narrows to $narrowed\"
    @OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
    val widened: Long = (-1).convert()
    if (widened != -1L) return \"FAIL: convert widens to $widened\"
    return if (sum == 1_000_000_000_120L) \"OK\" else \"FAIL: sum = $sum\"
}
";

const NUMERIC_CLASS_NATIVE: &str = "\
actual typealias NSInteger = Long
actual fun acceptNSInteger(num: NSInteger) { sum += num }
actual fun getNSInteger(): NSInteger = 10L
actual fun acceptLong(num: Long) { sum += num }
actual typealias SizeT = UInt
actual fun acceptSizeT(num: SizeT) { sum += num.toLong() }
actual fun getSize() = 20.toUInt()
actual fun acceptULong(length: ULong) { sum += length.toLong() }

fun main() {
    val result = common()
    if (result != \"OK\") throw IllegalStateException(result)
}
";

/// `@kotlin.NumericClass` expect classes (KT-87284) actualized by builtin integers: the common
/// fragment converts between the class and its actualizations, and the platform fragment's
/// program runs those conversions as the builtin integers they actualize to.
///
/// kotlinc-native compiles the same three fragments first. Before Kotlin 2.5 it rejects the
/// conversions, and krusty must reject the program with the same error blocks (message, position
/// and order); from 2.5 both accept, link and run, and krusty's program must answer what
/// kotlinc's does.
#[test]
fn numeric_class_conversions_run_as_the_builtin_integers_they_actualize() {
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return;
    };
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let [annotations, common_source, native_source] = common::write_fixture_sources(
        &scratch,
        &[
            ("annotations.kt", NUMERIC_CLASS_ANNOTATIONS),
            ("common.kt", NUMERIC_CLASS_COMMON),
            ("native.kt", NUMERIC_CLASS_NATIVE),
        ],
    )
    .try_into()
    .expect("three fragment files");
    let arguments: Vec<std::ffi::OsString> = vec![
        "-Xmulti-platform".into(),
        "-Xexpect-actual-classes".into(),
        "-Xallow-kotlin-package".into(),
        "-XXLanguage:+AllowExpectValueClassesWithNoPrimaryConstructor".into(),
        "-Xfragments=common,native".into(),
        "-Xfragment-refines=native:common".into(),
        format!("-Xfragment-sources=common:{}", annotations.display()).into(),
        format!("-Xfragment-sources=common:{}", common_source.display()).into(),
        format!("-Xfragment-sources=native:{}", native_source.display()).into(),
        annotations.into_os_string(),
        common_source.into_os_string(),
        native_source.into_os_string(),
    ];
    let mut reference_args =
        crate::reference_recording_support::kotlin_native_program_arguments(&root);
    reference_args.extend(arguments.iter().cloned());
    reference_args.extend(["-o".into(), scratch.join("reference").into_os_string()]);
    let reference = common::kotlin_native_server::kotlinc_native(&root, &reference_args);
    let compiled = Command::new(common::krusty_binary())
        .arg("kotlinc-native")
        .args(&arguments)
        .arg("-o")
        .arg(scratch.join("app"))
        .output()
        .expect("run krusty kotlinc-native");
    let diagnostics = String::from_utf8_lossy(&compiled.stderr);
    assert_eq!(
        compiled.status.code(),
        Some(reference.status),
        "{diagnostics}"
    );
    assert_eq!(
        common::reference_error_blocks_from(&diagnostics),
        common::reference_error_blocks_from(&reference.stderr)
    );
    if reference.status == 0 {
        let run = |program: &str| {
            let path = scratch.join(format!("{program}.kexe"));
            common::run_freshly_written(&mut Command::new(path))
                .expect("run the independently linked Native program")
        };
        let expected = run("reference");
        assert!(expected.status.success(), "{expected:?}");
        let actual = run("app");
        assert_eq!(completed(actual), completed(expected));
    }
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// Without `-Xmulti-platform` the same sources are an ordinary module, so kotlinc's refusal of
/// `expect` and `actual` outside a multiplatform project stands.
#[test]
fn expect_and_actual_outside_a_multiplatform_project_are_reported() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let source = scratch.join("plain.kt");
    std::fs::write(&source, "expect fun f(): Int\n\nfun main() {}\n").expect("write plain.kt");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-o"])
        .arg(scratch.join("plain"))
        .arg(&source)
        .output()
        .expect("run krusty kotlinc-native");
    assert_eq!(
        completed(compiled),
        (
            Some(1),
            String::new(),
            format!(
                "{}:1:1: error: 'expect' and 'actual' declarations can be used only in \
                 multiplatform projects. Learn more about Kotlin Multiplatform: \
                 https://kotl.in/multiplatform-setup\nexpect fun f(): Int\n^^^^^^\n",
                source.display()
            )
        )
    );
    assert!(!scratch.join("plain.kexe").exists());
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A library module and the program that uses it, as one portable `// MODULE:` program.
const LIBRARY_PROGRAM: &str = include_str!("box_regressions/nativeProducedLibrary.kt");

/// The library module's source and the consumer's, which prints nothing and fails when `box()`
/// does not answer `OK`.
fn library_program_sources() -> (String, String) {
    let modules = krusty::conformance::split_modules(LIBRARY_PROGRAM)
        .expect("the library program is a valid // MODULE: graph");
    let [library, user] = modules.as_slice() else {
        panic!("the library program is a library and its user");
    };
    let text = |module: &krusty::conformance::ModuleBlock| {
        module
            .files
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<String>()
    };
    (
        text(library),
        format!(
            "{}\nfun main() {{\n    val result = box()\n    if (result != \"OK\") throw \
             IllegalStateException(result)\n}}\n",
            text(user)
        ),
    )
}

/// `-produce library` writes the module as a KLIB, the packed `.klib` or with `-nopack` the same
/// entries as a directory, and `-library` takes either into a program that runs.
#[test]
fn a_library_is_produced_packed_or_unpacked_and_a_program_runs_against_it() {
    if !native_compiler_available() {
        return;
    }
    let (library_source, user_source) = library_program_sources();
    // kotlinc-native builds and runs the same whole program first.
    let Some(oracle) = common::kotlin_native_multimodule_outcome(LIBRARY_PROGRAM) else {
        return;
    };
    assert_eq!(
        oracle,
        common::NativeModulesOutcome::Answer("OK".to_string())
    );
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let library = scratch.join("lib.kt");
    let user = scratch.join("main.kt");
    std::fs::write(&library, library_source).expect("write lib.kt");
    std::fs::write(&user, user_source).expect("write main.kt");

    let produce = |extra: &[&str], output: &str| {
        let produced = Command::new(common::krusty_binary())
            .args([
                "kotlinc-native",
                "-p",
                "library",
                "-module-name",
                "greeting",
            ])
            .args(extra)
            .arg("-o")
            .arg(scratch.join(output))
            .arg(&library)
            .output()
            .expect("run krusty kotlinc-native -p library");
        assert_eq!(
            completed(produced),
            (Some(0), String::new(), String::new()),
            "the library compiles silently"
        );
    };
    produce(&[], "packed");
    produce(&["-nopack"], "unpacked");
    let packed = scratch.join("packed.klib");
    let unpacked = scratch.join("unpacked");
    assert!(packed.is_file(), "a packed library is the .klib file");
    assert!(unpacked.is_dir(), "an unpacked library is the directory");
    assert!(unpacked.join("default/manifest").is_file());

    for (name, library) in [("packed", &packed), ("unpacked", &unpacked)] {
        let manifest = krusty::klib::KlibArchive::open(library)
            .expect("the produced library opens")
            .manifest()
            .expect("the produced library has a manifest");
        assert_eq!(
            manifest.unique_name(),
            Some("greeting"),
            "{name} library's module"
        );
        let app = scratch.join(format!("{name}-app"));
        let compiled = Command::new(common::krusty_binary())
            .args(["kotlinc-native", "-l"])
            .arg(library)
            .arg("-o")
            .arg(&app)
            .arg(&user)
            .output()
            .expect("run krusty kotlinc-native against the library");
        assert_eq!(
            completed(compiled),
            (Some(0), String::new(), String::new()),
            "the program compiles against the {name} library"
        );
        let run = common::run_freshly_written(&mut Command::new(app.with_extension("kexe")))
            .expect("run the Native program");
        assert_eq!(completed(run), (Some(0), String::new(), String::new()));
    }
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A library inline function that passes its own lambda parameter through another inline function
/// is expanded from the KLIB krusty wrote, a form the box lane (a kotlinc-native-written library)
/// does not reach.
const NESTED_INLINE_SPLICE: &str =
    include_str!("box_regressions/multimodule/DependencyInlinePassesItsLambdaToAnotherInline.kt");

/// Writes the program's library module as a KLIB with krusty, compiles its user module against
/// that file, and runs the result, which must answer `OK`: the route a box program through the
/// kotlinc-native-written library does not reach.
fn expect_box_through_written_library(program: &str) {
    if !native_compiler_available() {
        return;
    }
    let modules = krusty::conformance::split_modules(program)
        .expect("the program is a valid // MODULE: graph");
    // The JVM and kotlinc decide the answer first: both modules are one program there, each file
    // compiled as its own file.
    let files = modules
        .iter()
        .flat_map(|module| {
            module
                .files
                .iter()
                .map(|(name, text)| (format!("{}_{name}", module.name), text.as_str()))
        })
        .collect::<Vec<_>>();
    let whole = files
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect::<Vec<_>>();
    common::expect_box_ok_files_with_stdlib(&whole, "writtenLibraryProgram");
    let [library, user] = modules.as_slice() else {
        panic!("the program is a library and its user");
    };
    let text = |module: &krusty::conformance::ModuleBlock| {
        module
            .files
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<String>()
    };
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    std::fs::write(scratch.join("lib.kt"), text(library)).expect("write lib.kt");
    std::fs::write(
        scratch.join("main.kt"),
        format!(
            "{}\nfun main() {{\n    val result = box()\n    if (result != \"OK\") throw \
             IllegalStateException(result)\n}}\n",
            text(user)
        ),
    )
    .expect("write main.kt");
    let produced = Command::new(common::krusty_binary())
        .args([
            "kotlinc-native",
            "-p",
            "library",
            "-module-name",
            "lib",
            "-o",
        ])
        .arg(scratch.join("lib"))
        .arg(scratch.join("lib.kt"))
        .output()
        .expect("run krusty kotlinc-native -p library");
    assert_eq!(
        completed(produced),
        (Some(0), String::new(), String::new()),
        "the library compiles silently"
    );
    let app = scratch.join("app");
    let compiled = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-l"])
        .arg(scratch.join("lib.klib"))
        .arg("-o")
        .arg(&app)
        .arg(scratch.join("main.kt"))
        .output()
        .expect("run krusty kotlinc-native against the library");
    assert_eq!(
        completed(compiled),
        (Some(0), String::new(), String::new()),
        "the program compiles against the library"
    );
    let run = common::run_freshly_written(&mut Command::new(app.with_extension("kexe")))
        .expect("run the Native program");
    assert_eq!(completed(run), (Some(0), String::new(), String::new()));
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

#[test]
fn a_program_expands_an_inline_library_function_that_splices_its_lambda_into_another_inline() {
    expect_box_through_written_library(NESTED_INLINE_SPLICE);
}

/// A library whose functions use lambdas with a receiver (`run`, `with`, `apply`, and an inline
/// function taking one) is written, and its consumer runs it.
const LAMBDAS_WITH_RECEIVERS: &str =
    include_str!("box_regressions/multimodule/DependencyWritesLambdasWithReceivers.kt");

#[test]
fn a_library_whose_functions_use_lambdas_with_a_receiver_is_written_and_runs() {
    if native_compiler_available() {
        // kotlinc-native builds and runs the same whole program first.
        if let Some(oracle) = common::kotlin_native_multimodule_outcome(LAMBDAS_WITH_RECEIVERS) {
            assert_eq!(
                oracle,
                common::NativeModulesOutcome::Answer("OK".to_string())
            );
        }
    }
    expect_box_through_written_library(LAMBDAS_WITH_RECEIVERS);
}

/// A library whose classes declare delegated properties, one of them overriding an interface's
/// property and subclassed by the consumer, is written and its consumer runs it.
const DELEGATED_PROPERTIES: &str =
    include_str!("box_regressions/multimodule/DependencyWritesDelegatedProperties.kt");

#[test]
fn a_library_with_delegated_properties_is_written_and_runs() {
    if native_compiler_available() {
        // kotlinc-native builds and runs the same whole program first.
        if let Some(oracle) = common::kotlin_native_multimodule_outcome(DELEGATED_PROPERTIES) {
            assert_eq!(
                oracle,
                common::NativeModulesOutcome::Answer("OK".to_string())
            );
        }
    }
    expect_box_through_written_library(DELEGATED_PROPERTIES);
}

/// A library the KLIB writer cannot serialize completely is refused, and the refusal names the
/// first declaration it declines instead of every kind of top-level declaration.
#[test]
fn a_library_the_writer_declines_names_the_declaration() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let first = scratch.join("first.kt");
    let second = scratch.join("second.kt");
    std::fs::write(
        &first,
        "class Declined {\n    fun one(): Int = same(1)\n}\n",
    )
    .expect("write first.kt");
    std::fs::write(&second, "fun <T> same(value: T): T = value\n").expect("write second.kt");
    let produced = Command::new(common::krusty_binary())
        .args([
            "kotlinc-native",
            "-p",
            "library",
            "-module-name",
            "lib",
            "-o",
        ])
        .arg(scratch.join("lib"))
        .arg(&first)
        .arg(&second)
        .output()
        .expect("run krusty kotlinc-native -p library");
    let (code, stdout, stderr) = completed(produced);
    assert_eq!(code, Some(1));
    assert_eq!(stdout, "");
    assert_eq!(
        stderr.replace(&scratch.display().to_string(), "<dir>"),
        "<dir>/first.kt:1:1: error: krusty: the KLIB writer does not support a library whose \
         complete executable IR it cannot serialize: the class `Declined`\nclass Declined {\n^\n"
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A function the writer serializes does not hide a declined overload of the same name.
#[test]
fn a_library_the_writer_declines_names_the_overload() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let first = scratch.join("first.kt");
    let second = scratch.join("second.kt");
    std::fs::write(
        &first,
        "fun length(): Int = 0\n\nfun length(value: Int): Int = same(value)\n",
    )
    .expect("write first.kt");
    std::fs::write(&second, "fun <T> same(value: T): T = value\n").expect("write second.kt");
    let produced = Command::new(common::krusty_binary())
        .args([
            "kotlinc-native",
            "-p",
            "library",
            "-module-name",
            "lib",
            "-o",
        ])
        .arg(scratch.join("lib"))
        .arg(&first)
        .arg(&second)
        .output()
        .expect("run krusty kotlinc-native -p library");
    let (code, stdout, stderr) = completed(produced);
    assert_eq!(code, Some(1));
    assert_eq!(stdout, "");
    assert_eq!(
        stderr.replace(&scratch.display().to_string(), "<dir>"),
        "<dir>/first.kt:1:1: error: krusty: the KLIB writer does not support a library whose \
         complete executable IR it cannot serialize: the function `length`\nfun length(): Int = 0\n^\n"
    );
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A library compiled against another records it in its manifest's `depends`, so a consumer
/// resolves the chain.
#[test]
fn a_library_records_the_libraries_it_compiled_against() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let base = scratch.join("base.kt");
    let top = scratch.join("top.kt");
    std::fs::write(&base, "package base\n\nfun one(): Int = 1\n").expect("write base.kt");
    std::fs::write(
        &top,
        "package top\n\nimport base.one\n\nfun two(): Int = one() + 1\n",
    )
    .expect("write top.kt");
    let produce = |args: &[&std::ffi::OsStr]| {
        let produced = Command::new(common::krusty_binary())
            .args(["kotlinc-native", "-p", "library"])
            .args(args)
            .output()
            .expect("run krusty kotlinc-native -p library");
        assert_eq!(
            completed(produced),
            (Some(0), String::new(), String::new()),
            "the library compiles silently"
        );
    };
    let base_klib = scratch.join("base.klib");
    produce(&[
        "-module-name".as_ref(),
        "base".as_ref(),
        "-o".as_ref(),
        scratch.join("base").as_os_str(),
        base.as_os_str(),
    ]);
    produce(&[
        "-module-name".as_ref(),
        "top".as_ref(),
        "-l".as_ref(),
        base_klib.as_os_str(),
        "-o".as_ref(),
        scratch.join("top").as_os_str(),
        top.as_os_str(),
    ]);
    let manifest = krusty::klib::KlibArchive::open(&scratch.join("top.klib"))
        .expect("the produced library opens")
        .manifest()
        .expect("the produced library has a manifest");
    assert_eq!(manifest.depends(), vec!["stdlib", "base"]);
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A library the KLIB writer cannot serialize completely is refused: published as metadata alone,
/// its functions would have no bodies for a program to link. The writer does not write a call of a
/// generic function yet.
#[test]
fn a_library_without_complete_executable_ir_is_refused() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let first = scratch.join("first.kt");
    let second = scratch.join("second.kt");
    std::fs::write(&first, "fun one(): Int = same(1)\n").expect("write first.kt");
    std::fs::write(&second, "fun <T> same(value: T): T = value\n").expect("write second.kt");
    let produced = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-p", "library", "-o"])
        .arg(scratch.join("two"))
        .arg(&first)
        .arg(&second)
        .output()
        .expect("run krusty kotlinc-native -p library");
    assert_eq!(
        completed(produced),
        (
            Some(1),
            String::new(),
            format!(
                "{}:1:1: error: krusty: the KLIB writer does not support a library whose complete \
                 executable IR it cannot serialize: the function `one`\n\
                 fun one(): Int = same(1)\n^\n",
                first.display()
            )
        )
    );
    assert!(!scratch.join("two.klib").exists());
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A library of several source files is written whole: each file's functions carry the bodies a
/// program links.
#[test]
fn a_library_of_several_files_is_produced() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let first = scratch.join("first.kt");
    let second = scratch.join("second.kt");
    std::fs::write(&first, "fun one(): Int = two() - 1\n").expect("write first.kt");
    std::fs::write(&second, "fun two(): Int = 2\n").expect("write second.kt");
    let produced = Command::new(common::krusty_binary())
        .args(["kotlinc-native", "-p", "library", "-o"])
        .arg(scratch.join("two"))
        .arg(&first)
        .arg(&second)
        .output()
        .expect("run krusty kotlinc-native -p library");
    assert_eq!(completed(produced), (Some(0), String::new(), String::new()));
    assert!(scratch.join("two.klib").is_file());
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// A library rebuilt at the same unpacked output replaces the previous one whole; a directory that
/// is not a library is left alone.
#[test]
fn an_unpacked_library_replaces_the_previous_one_whole() {
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let source = scratch.join("lib.kt");
    std::fs::write(&source, "fun one(): Int = 1\n").expect("write lib.kt");
    let produce = |output: &Path| {
        let produced = Command::new(common::krusty_binary())
            .args(["kotlinc-native", "-p", "library", "-nopack", "-o"])
            .arg(output)
            .arg(&source)
            .output()
            .expect("run krusty kotlinc-native -p library");
        completed(produced)
    };
    let library = scratch.join("lib");
    assert_eq!(produce(&library), (Some(0), String::new(), String::new()));
    let stale = library.join("default/stale-fragment");
    std::fs::write(&stale, b"left by an earlier build").expect("write a stale entry");
    assert_eq!(produce(&library), (Some(0), String::new(), String::new()));
    assert!(!stale.exists(), "the previous library is replaced whole");

    let unrelated = scratch.join("unrelated");
    std::fs::create_dir(&unrelated).expect("create a directory");
    std::fs::write(unrelated.join("keep"), b"not a library").expect("write a file");
    assert_eq!(
        produce(&unrelated),
        (
            Some(1),
            String::new(),
            format!(
                "error: cannot write {}: a directory that is not a library is already there\n",
                unrelated.display()
            )
        )
    );
    assert!(unrelated.join("keep").is_file());
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

/// kotlinc reports no warning of a compilation that failed, unless `-Xreport-all-warnings` asks
/// for them; the whole report is compared with kotlinc-native's.
#[test]
fn a_failed_compilation_reports_its_warnings_only_when_asked_to() {
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return;
    };
    if !native_compiler_available() {
        return;
    }
    let scratch = common::scratch_dir().expect("allocate the compiler command's directory");
    let [warned, broken] = common::write_fixture_sources(
        &scratch,
        &[
            ("first.kt", "fun f() { \"a\".uppercase() }\n"),
            ("second.kt", "fun g() { val x: Int = \"no\" }\n"),
        ],
    )
    .try_into()
    .expect("two sources");
    let warning = format!(
        "{}:1:15: warning: unused return value of 'uppercase'.\n\
         fun f() {{ \"a\".uppercase() }}\n              ^^^^^^^^^\n",
        warned.display()
    );
    let error = format!(
        "{}:1:22: error: initializer type mismatch: expected 'Int', actual 'String'.\n\
         fun g() {{ val x: Int = \"no\" }}\n                     ^\n",
        broken.display()
    );
    for (flags, report) in [
        (vec![], error.clone()),
        (vec!["-Xreport-all-warnings"], warning + &error),
    ] {
        let mut arguments: Vec<std::ffi::OsString> = flags.into_iter().map(Into::into).collect();
        arguments.extend([warned.clone().into(), broken.clone().into()]);
        let mut reference_args =
            crate::reference_recording_support::kotlin_native_program_arguments(&root);
        reference_args.extend(arguments.iter().cloned());
        reference_args.extend(["-o".into(), scratch.join("reference").into_os_string()]);
        let reference = common::kotlin_native_server::kotlinc_native(&root, &reference_args);
        let compiled = Command::new(common::krusty_binary())
            .arg("kotlinc-native")
            .args(&arguments)
            .arg("-o")
            .arg(scratch.join("app"))
            .output()
            .expect("run krusty kotlinc-native");
        assert_eq!(
            completed(compiled),
            (Some(1), String::new(), report.clone())
        );
        // The reference compiler server names a source relative to its own directory.
        let named_by_file = |report: &str| {
            let directory = format!("{}/", scratch.display());
            let checkout = format!("{}/", krusty::toolchain::checkout_root());
            let relative = directory.trim_start_matches(checkout.as_str());
            report.replace(&directory, "").replace(relative, "")
        };
        assert_eq!(
            (reference.status, named_by_file(&reference.stderr)),
            (1, named_by_file(&report))
        );
    }
    std::fs::remove_dir_all(&scratch).expect("remove the compiler command's directory");
}

//! `companion { … }` block members are static members of the classifier that declares the block:
//! kotlinc places their functions, accessors and backing fields on that class (initialized by the
//! class's `<clinit>`) and records them in the class's `@Metadata`, while a written
//! `companion fun C.f()` stays on the file facade.
use super::common;

const LANGUAGE: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n";

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(&format!("{LANGUAGE}{src}"), "Main")
}

/// Compile `src` with kotlinc (the feature enabled by flag) and krusty, and require each of
/// `classes` to carry exactly kotlinc's fields and methods, in class-file order with their access
/// flags, descriptors and generic signatures, and exactly kotlinc's `@Metadata`.
fn assert_members_and_metadata_match_kotlinc(stem: &str, src: &str, classes: &[&str]) {
    assert_members_and_metadata_match_kotlinc_on(stem, src, classes, &[common::stdlib_jar()]);
}

/// [`assert_members_and_metadata_match_kotlinc`] over `classpath`, also requiring each field's
/// `ConstantValue`. Returns the comparisons for further checks.
fn assert_members_and_metadata_match_kotlinc_on(
    stem: &str,
    src: &str,
    classes: &[&str],
    classpath: &[std::path::PathBuf],
) -> Vec<common::ReferenceComparison> {
    let source = format!("{LANGUAGE}{src}");
    let mut comparisons = Vec::new();
    for class in classes {
        let comparison = common::compare_with_kotlinc_plugin(
            stem,
            &source,
            class,
            classpath,
            "17",
            &common::language_directives::kotlinc_args(LANGUAGE),
        )
        .expect("reference kotlinc and javap are provisioned");
        assert_eq!(
            common::member_table(&comparison.krusty_bytes),
            common::member_table(&comparison.reference_bytes),
            "{class}: kotlinc's member table"
        );
        assert_eq!(
            common::raw_kotlin_metadata(&comparison.krusty_bytes),
            common::raw_kotlin_metadata(&comparison.reference_bytes),
            "{class}: kotlinc's @Metadata"
        );
        comparisons.push(comparison);
    }
    comparisons
}

/// `box()`'s answer for a program with a stored property in an interface's `companion { … }`
/// block. 2.4.21 emits its field as a private static of the interface, which the JVM refuses to
/// load; krusty reproduces that ([`krusty::kotlin_version::Quirk::InterfaceBlockPropertyFieldIsPrivateStatic`]),
/// and `kotlinc_defects_e2e` compares it with kotlinc. From 2.5 the program runs on the JVM.
fn run_interface_block_program(src: &str, interface: &str) -> String {
    use krusty::kotlin_version::{Quirk, ReferenceProfile};
    let quirks = ReferenceProfile::of_release(krusty::kotlin_version::environment_release());
    if quirks.has(Quirk::InterfaceBlockPropertyFieldIsPrivateStatic) {
        let answer = common::compile_and_run_box_files(
            &[("Main.kt", &format!("{LANGUAGE}{src}"))],
            &[common::stdlib_jar()],
            Some(common::jdk_modules().as_path()),
        );
        assert_eq!(
            answer.as_deref(),
            Some(
                format!(
                    "ERROR:ClassFormatError:Illegal field modifiers in class {interface}: 0x1A"
                )
                .as_str()
            )
        );
        return "OK".to_string();
    }
    run(src).expect("interface block property")
}

#[test]
fn block_members_are_static_members_of_their_class() {
    const SRC: &str = "class A {\n\
        \x20   companion {\n\
        \x20       val v: String = \"O\"\n\
        \x20       fun f() = v + g()\n\
        \x20   }\n\
        }\n\
        companion fun A.g() = \"K\"\n\
        fun box() = A.f()\n";
    assert_members_and_metadata_match_kotlinc("BlockMembers", SRC, &["A", "BlockMembersKt"]);
    assert_eq!(run(SRC).expect("block members"), "OK");
}

#[test]
fn block_property_annotations_reach_the_marker_and_metadata() {
    const SRC: &str = "@Target(AnnotationTarget.PROPERTY)\n\
        annotation class Mark\n\
        class A {\n\
        \x20   companion {\n\
        \x20       @Mark val value: Int = 1\n\
        \x20   }\n\
        }\n";
    assert_members_and_metadata_match_kotlinc("BlockPropertyAnnotation", SRC, &["A"]);
}

#[test]
fn block_property_field_annotations_reach_the_exact_static_field() {
    const SRC: &str = "@Retention(AnnotationRetention.RUNTIME)\n\
        @Target(AnnotationTarget.FIELD)\n\
        annotation class Mark(val value: String)\n\
        class A {\n\
        \x20   companion {\n\
        \x20       @field:Mark(\"block\") val value: Int = 1\n\
        \x20   }\n\
        }\n";
    let comparison = assert_members_and_metadata_match_kotlinc_on(
        "BlockPropertyFieldAnnotation",
        SRC,
        &["A"],
        &[common::stdlib_jar()],
    )
    .pop()
    .expect("A comparison");
    let header = "private static final int value;";
    let reference = common::method_block(&comparison.reference, header);
    let krusty = common::method_block(&comparison.krusty, header);
    assert!(
        reference
            .iter()
            .any(|line| line == "RuntimeVisibleAnnotations:"),
        "kotlinc field carries the runtime annotation: {reference:#?}"
    );
    assert_eq!(krusty, reference, "field annotation facts match kotlinc");
}

#[test]
fn block_member_calls_block_member_and_companion_extension_unqualified() {
    const SRC: &str = "class A {\n\
        \x20   companion {\n\
        \x20       fun f(s: String) = g(s) + h()\n\
        \x20       fun h() = \"K\"\n\
        \x20   }\n\
        }\n\
        companion fun A.g(s: String) = s\n\
        fun box() = A.f(\"O\")\n";
    assert_eq!(run(SRC).expect("unqualified companion calls"), "OK");
}

/// Private block members are used from the class's own members and block, and from the classes
/// kotlinc reaches them through accessors from: a nested class, a lambda in it, and the carrier of
/// a reference written in a block body.
#[test]
fn instance_member_calls_inherited_and_private_block_members() {
    const SRC: &str = "open class Base {\n\
        \x20   companion { fun base() = \"O\" }\n\
        }\n\
        class C : Base() {\n\
        \x20   companion {\n\
        \x20       private val k = \"K\"\n\
        \x20       private fun own() = k\n\
        \x20       fun viaReferences() = (::own)() + (::k)()\n\
        \x20   }\n\
        \x20   fun ok() = base() + own()\n\
        \x20   class N {\n\
        \x20       fun viaNested() = own() + k\n\
        \x20       fun viaLambda(): String {\n\
        \x20           val l = { own() + k }\n\
        \x20           return l()\n\
        \x20       }\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   val r = C().ok() + C.viaReferences() + C.N().viaNested() + C.N().viaLambda()\n\
        \x20   return if (r == \"OKKKKKKK\") \"OK\" else r\n\
        }\n";
    common::expect_box_same_as_kotlinc(&format!("{LANGUAGE}{SRC}"), "PrivateBlockMembers");
}

/// A private block member used from another class — a nested class, a lambda there, an anonymous
/// object, and the carrier of a `::f`, `::p` or `::v` reference written in a block body or of a
/// `C::f` in a member — goes through its class's synthetic `access$…` accessors, which follow the
/// class's members in first-use order. The carriers are named after the declaring class.
#[test]
fn private_block_members_used_from_other_classes_go_through_class_accessors() {
    const SRC: &str = "abstract class Task {\n\
        \x20   abstract fun run(): Int\n\
        }\n\
        class C {\n\
        \x20   fun member(): Int {\n\
        \x20       val g = C::f\n\
        \x20       val h = C::p\n\
        \x20       return g(1) + h()\n\
        \x20   }\n\
        \x20   class N {\n\
        \x20       fun nested(): Int {\n\
        \x20           v = 4\n\
        \x20           val l = { y: Int -> f(y) + p }\n\
        \x20           return l(1) + v\n\
        \x20       }\n\
        \x20       fun anonymous(): Int {\n\
        \x20           val o = object : Task() {\n\
        \x20               override fun run(): Int = f(5) + v\n\
        \x20           }\n\
        \x20           return o.run()\n\
        \x20       }\n\
        \x20   }\n\
        \x20   companion {\n\
        \x20       private fun f(x: Int): Int = x\n\
        \x20       private val p: Int = 2\n\
        \x20       private var v: Int = 3\n\
        \x20       fun lam(): Int {\n\
        \x20           val g = { y: Int -> f(y) + p + v }\n\
        \x20           return g(1)\n\
        \x20       }\n\
        \x20       fun ref(): Int {\n\
        \x20           val g = ::f\n\
        \x20           return g(1)\n\
        \x20       }\n\
        \x20       fun pref(): Int {\n\
        \x20           val g = ::p\n\
        \x20           return g()\n\
        \x20       }\n\
        \x20       fun vref(): Int {\n\
        \x20           val g = ::v\n\
        \x20           g.set(6)\n\
        \x20           return g.get()\n\
        \x20       }\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   val r = C.lam() + C.ref() + C.pref() + C().member() + C.N().nested() + C.vref() +\n\
        \x20       C.N().anonymous()\n\
        \x20   return if (r == 36) \"OK\" else \"fail \" + r\n\
        }\n";
    const USERS: [&str; 7] = [
        "C$N",
        "C$N$anonymous$o$1",
        "C$member$g$1",
        "C$member$h$1",
        "C$ref$g$1",
        "C$pref$g$1",
        "C$vref$g$1",
    ];
    let mut classes = vec!["C"];
    classes.extend(USERS);
    let comparisons = assert_members_and_metadata_match_kotlinc_on(
        "BlockAccessors",
        SRC,
        &classes,
        &[common::stdlib_jar()],
    );
    for header in [
        "public static final int access$f(int);",
        "public static final int access$getP$p();",
        "public static final void access$setV$p(int);",
        "public static final int access$getV$p();",
    ] {
        let accessor = common::method_block(&comparisons[0].reference, header);
        assert!(!accessor.is_empty(), "kotlinc declares C.{header}");
        assert_eq!(
            common::method_block(&comparisons[0].krusty, header),
            accessor,
            "C.{header}"
        );
    }
    for (class, comparison) in USERS.iter().zip(&comparisons[1..]) {
        assert_eq!(
            common::member_blocks(&comparison.krusty),
            common::member_blocks(&comparison.reference),
            "{class}: kotlinc's members"
        );
    }
    common::expect_box_same_as_kotlinc(&format!("{LANGUAGE}{SRC}"), "BlockAccessors");
}

/// A private block function of an interface is a private static of the interface. Every other
/// class reaches it through the interface's `access$…` accessor, which as an interface method is
/// not `final` and is named by `InterfaceMethodref`s: the carriers of references written in a
/// default member and in the block, and a nested class and its lambda.
#[test]
fn private_interface_block_functions_go_through_interface_accessors() {
    const SRC: &str = "interface Shape {\n\
        \x20   fun area(): Int {\n\
        \x20       val g = Shape::scale\n\
        \x20       return g(3) + twice()\n\
        \x20   }\n\
        \x20   class Nested {\n\
        \x20       fun viaNested(): Int {\n\
        \x20           val l = { y: Int -> scale(y) }\n\
        \x20           return l(1) + scale(2)\n\
        \x20       }\n\
        \x20   }\n\
        \x20   companion {\n\
        \x20       private fun scale(x: Int): Int = x * 2\n\
        \x20       private fun twice(): Int {\n\
        \x20           val h = ::scale\n\
        \x20           return h(4)\n\
        \x20       }\n\
        \x20   }\n\
        }\n\
        class Square : Shape\n\
        fun box(): String {\n\
        \x20   val r = Square().area() + Shape.Nested().viaNested()\n\
        \x20   return if (r == 20) \"OK\" else \"fail\"\n\
        }\n";
    const USERS: [&str; 3] = ["Shape$Nested", "Shape$area$g$1", "Shape$twice$h$1"];
    let mut classes = vec!["Shape"];
    classes.extend(USERS);
    let comparisons = assert_members_and_metadata_match_kotlinc_on(
        "InterfaceBlockAccessors",
        SRC,
        &classes,
        &[common::stdlib_jar()],
    );
    let header = "public static int access$scale(int);";
    let accessor = common::method_block(&comparisons[0].reference, header);
    assert!(!accessor.is_empty(), "kotlinc declares Shape.{header}");
    assert_eq!(
        common::method_block(&comparisons[0].krusty, header),
        accessor,
        "Shape.{header}"
    );
    for (class, comparison) in USERS.iter().zip(&comparisons[1..]) {
        assert_eq!(
            common::member_blocks(&comparison.krusty),
            common::member_blocks(&comparison.reference),
            "{class}: kotlinc's members"
        );
    }
    common::expect_box_same_as_kotlinc(&format!("{LANGUAGE}{SRC}"), "InterfaceBlockAccessors");
}

/// Each release restricts storage in interface companion blocks at the offending modifier.
#[test]
fn interface_companion_block_storage_checks_use_the_declared_modifiers() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        interface Registry {\n\
        \x20   companion {\n\
        \x20       private val seed: Int = 1\n\
        \x20       private lateinit var count: String\n\
        \x20       lateinit var publicCount: String\n\
        \x20       private const val TOKEN = \"secret\"\n\
        \x20       const val RULE = \"public\"\n\
        \x20       private val derived: Int get() = 3\n\
        \x20       private fun next(): Int = derived\n\
        \x20   }\n\
        }\n\
        class Holder { companion {\n\
        \x20   lateinit var count: String\n\
        \x20   private const val TOKEN = \"class\"\n\
        } }\n\
        interface WithObject { companion object {\n\
        \x20   lateinit var count: String\n\
        \x20   private const val TOKEN = \"object\"\n\
        } }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn private_block_members_are_owned_by_their_class_not_their_file() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class Vault {\n\
        \x20   companion {\n\
        \x20       private fun hiddenCall(): String = \"O\"\n\
        \x20       private val hiddenValue: String = \"K\"\n\
        \x20   }\n\
        \x20   fun inside(): String = hiddenCall() + hiddenValue\n\
        }\n\
        private companion fun Vault.fileVisible(): String = \"OK\"\n\
        fun writtenControl(): String = Vault.fileVisible()\n\
        fun outside(): String {\n\
        \x20   return Vault.hiddenCall() + Vault.hiddenValue\n\
        }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn private_block_member_access_uses_the_declaring_class_lexical_boundary() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class Host {\n\
        \x20   companion { private fun ownerOnly(): String = \"OK\" }\n\
        \x20   class Nested { fun legal(): String = ownerOnly() }\n\
        \x20   class NestedOwner {\n\
        \x20       companion { private val innerOnly: String = \"hidden\" }\n\
        \x20   }\n\
        \x20   fun illegalFromEnclosing(): String = NestedOwner.innerOnly\n\
        \x20   class Sibling { fun illegalFromSibling(): String = NestedOwner.innerOnly }\n\
        }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn private_block_members_are_not_visible_from_another_file() {
    const DECLARATION: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class Secret { companion { private fun hidden(): String = \"hidden\" } }\n";
    const USE: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        fun illegal(): String = Secret.hidden()\n";
    common::assert_errors_match_kotlinc(
        &[("Secret.kt", DECLARATION), ("Use.kt", USE)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn kotlin_classifier_scope_does_not_inherit_companion_block_members() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        open class Parent {\n\
        \x20   companion { fun marker(): String = \"not inherited\" }\n\
        }\n\
        class Child : Parent()\n\
        fun invalid(): String { return Child.marker() }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn block_property_initializes_with_its_class_not_the_file() {
    const SRC: &str = "var initialized = false\n\
        fun initialize(): String {\n\
        \x20   initialized = true\n\
        \x20   return \"\"\n\
        }\n\
        class Foo {\n\
        \x20   companion { val p = initialize() }\n\
        }\n\
        companion val Foo.greeting: String = \"hi\"\n\
        companion fun Foo.salutation(): String = \"hello\"\n\
        fun box(): String {\n\
        \x20   if (Foo.greeting != \"hi\") return \"greeting\"\n\
        \x20   if (Foo.salutation() != \"hello\") return \"salutation\"\n\
        \x20   if (initialized) return \"a companion extension qualifier initialized its classifier\"\n\
        \x20   Foo.p\n\
        \x20   return if (initialized) \"OK\" else \"reading a block property did not\"\n\
        }\n";
    assert_eq!(run(SRC).expect("initialization order"), "OK");
}

#[test]
fn nested_class_block_members_belong_to_the_nested_class() {
    const SRC: &str = "class Outer {\n\
        \x20   class Nested {\n\
        \x20       companion { val v = \"OK\" }\n\
        \x20   }\n\
        }\n\
        fun box() = Outer.Nested.v\n";
    assert_members_and_metadata_match_kotlinc("NestedBlock", SRC, &["Outer$Nested"]);
    assert_eq!(run(SRC).expect("nested block"), "OK");
}

/// From 2.5 a class's static state initializes in program order on Native too: the statics written
/// after the `companion object` run after it, through the recorded `OwnStaticsAfterCompanion`
/// step. The program is the shared regression; the JVM kotlinc of the release answers `OK` first.
#[test]
fn class_statics_initialize_in_program_order_on_native_from_2_5() {
    const RELEASE: krusty::kotlin_version::KotlinVersion =
        krusty::kotlin_version::KotlinVersion::V2_5_0;
    let target = krusty_native::NativeTarget::host().filter(|t| krusty_native::can_link(*t));
    let cases = [
        (
            "InitializationOrder",
            include_str!("box_regressions/companionBlockInitializationOrderFrom2_5.kt"),
        ),
        (
            "InterfaceInitializationReentry",
            include_str!("box_regressions/interfaceBlockStorageCallsPrivateFunctions.kt"),
        ),
    ];
    for (name, source) in cases {
        let build = ReleaseBuild::new(
            name,
            source,
            RELEASE,
            &["+CompanionBlocks", "+CompanionExtensions"],
        );
        let (expected, _) = build.box_results();
        assert_eq!(expected, "OK", "{name} on kotlinc {RELEASE}");
        let Some(target) = target else { continue };
        let image =
            common::native_backend::native_image_in(&[(name, source)], target, Some(RELEASE))
                .unwrap_or_else(|outcome| {
                    panic!("the native backend must lower {name}: {outcome:?}")
                });
        let output = common::native_backend::run_native_image(&image, name, &[], b"")
            .unwrap_or_else(|outcome| panic!("{name} must run: {outcome:?}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let (_, answer) = stdout
            .split_once(krusty_native::BOX_RESULT_FRAME)
            .unwrap_or_else(|| panic!("{name} framed no answer: {stdout:?}"));
        assert_eq!(answer, expected, "{name} on Native under {RELEASE}");
    }
}

/// From 2.5 a file compiled with `CompanionBlocks` initializes a class on Native as the JVM does:
/// the superclass chain and the default-member superinterfaces first, each with its companion
/// object, whenever the class's companion is reached or the class is constructed. The program is
/// the shared regression; the JVM kotlinc of the release answers `OK` first.
#[test]
fn native_initializes_supertypes_before_a_companion_under_companion_blocks() {
    const RELEASE: krusty::kotlin_version::KotlinVersion =
        krusty::kotlin_version::KotlinVersion::V2_5_0;
    const SRC: &str = include_str!("box_regressions/companionObjectInitOrderSupertypesFirst.kt");
    let build = ReleaseBuild::new(
        "SupertypesFirst",
        SRC,
        RELEASE,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    let (expected, _) = build.box_results();
    assert_eq!(expected, "OK", "kotlinc {RELEASE}");
    let Some(target) = krusty_native::NativeTarget::host().filter(|t| krusty_native::can_link(*t))
    else {
        return;
    };
    // Without the quirk directives, so Native compiles as kotlinc-native does.
    let src = krusty::kotlin_version::QuirkFixes::without_test_directives(SRC);
    let image = common::native_backend::native_image_in(
        &[("SupertypesFirst", &src)],
        target,
        Some(RELEASE),
    )
    .unwrap_or_else(|outcome| panic!("the native backend must lower it: {outcome:?}"));
    let output = common::native_backend::run_native_image(&image, "SupertypesFirst", &[], b"")
        .unwrap_or_else(|outcome| panic!("the program must run: {outcome:?}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (_, answer) = stdout
        .split_once(krusty_native::BOX_RESULT_FRAME)
        .unwrap_or_else(|| panic!("the program framed no answer: {stdout:?}"));
    assert_eq!(answer, expected, "Native under {RELEASE}");
}

/// Under `CompanionBlocks` kotlinc-native initializes a class's supertypes first but still after
/// the constructor's arguments, which the JVM does not: the shared regression stops at its
/// `Argued(note("2"))` check with the order kotlinc-native 2.5.0 produces.
// PLATFORM-SPECIFIC: the answer is kotlinc-native's own, measured with the 2.5.0 distribution;
// the JVM answers `OK` for the same program.
#[test]
fn native_initializes_a_class_after_its_constructor_arguments_under_companion_blocks() {
    const RELEASE: krusty::kotlin_version::KotlinVersion =
        krusty::kotlin_version::KotlinVersion::V2_5_0;
    // Without the quirk directives, so the program compiles as kotlinc-native does.
    let src = krusty::kotlin_version::QuirkFixes::without_test_directives(include_str!(
        "box_regressions/companionBlockClassInitialization.kt"
    ));
    let Some(target) = krusty_native::NativeTarget::host().filter(|t| krusty_native::can_link(*t))
    else {
        return;
    };
    let image =
        common::native_backend::native_image_in(&[("BlockInit", &src)], target, Some(RELEASE))
            .unwrap_or_else(|outcome| panic!("the native backend must lower it: {outcome:?}"));
    let output = common::native_backend::run_native_image(&image, "BlockInit", &[], b"")
        .unwrap_or_else(|outcome| panic!("the program must run: {outcome:?}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (_, answer) = stdout
        .split_once(krusty_native::BOX_RESULT_FRAME)
        .unwrap_or_else(|| panic!("the program framed no answer: {stdout:?}"));
    assert_eq!(answer, "Fail: constructor arguments: 0BDCF1A2G");
}

/// A block member's source position is among its class's members, where it was written: the
/// accessors and functions of a block between two methods sit between those methods.
#[test]
fn block_members_keep_their_place_among_class_members() {
    const SRC: &str = "class Foo(val f: String) {\n\
        \x20   fun first() = f\n\
        \x20   companion {\n\
        \x20       val blockProp: String = \"b\"\n\
        \x20       fun describe() = blockProp\n\
        \x20   }\n\
        \x20   fun last() = f\n\
        \x20   companion { fun after() = \"OK\" }\n\
        }\n\
        fun box() = if (Foo(\"a\").first() + Foo(\"b\").last() + Foo.describe() == \"abb\") Foo.after() else \"FAIL\"\n";
    assert_members_and_metadata_match_kotlinc("BlockMemberPlace", SRC, &["Foo"]);
    assert_eq!(run(SRC).expect("block member place"), "OK");
}

/// An enum class's block members are declared members like an ordinary class's: the property's
/// storage is a private static behind a public static accessor, and the accessors and functions
/// precede the synthesized `values`/`valueOf`/`getEntries`.
#[test]
fn enum_class_block_members_are_declared_members() {
    const SRC: &str = "var initOrder = \"\"\n\
        enum class Foo(val f: String) {\n\
        \x20   Alpha(\"alpha\");\n\
        \x20   fun first() = f\n\
        \x20   companion {\n\
        \x20       val blockProp: String = run { initOrder += \"2\"; \"block\" }\n\
        \x20       var counter: Int = 0\n\
        \x20       fun describe() = blockProp + counter\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   if (Foo.Alpha.first() != \"alpha\") return \"first\"\n\
        \x20   Foo.counter++\n\
        \x20   if (Foo.describe() != \"block1\") return Foo.describe()\n\
        \x20   return if (initOrder == \"2\") \"OK\" else initOrder\n\
        }\n";
    assert_members_and_metadata_match_kotlinc("EnumBlock", SRC, &["Foo"]);
    assert_eq!(run(SRC).expect("enum block members"), "OK");
}

#[test]
fn block_property_beside_companion_object_property_keeps_its_field_name() {
    const SRC: &str = "class E {\n\
        \x20   companion { val value = \"O\" }\n\
        \x20   companion object { val value = \"K\" }\n\
        }\n\
        fun box() = E.value + E.Companion.value\n";
    assert_members_and_metadata_match_kotlinc("FieldNames", SRC, &["E"]);
    assert_eq!(run(SRC).expect("field names"), "OK");
}

#[test]
fn value_class_erasure_disambiguates_companion_object_storage() {
    const SRC: &str = "@JvmInline value class V(val value: Int)\n\
        class E {\n\
        \x20   companion { val x: Int = 1 }\n\
        \x20   companion object { val x: V = V(2) }\n\
        }\n\
        fun box(): String =\n\
        \x20   if (E.x == 1 && E.Companion.x.value == 2) \"OK\" else \"fail\"\n";
    assert_members_and_metadata_match_kotlinc("ErasedFieldNames", SRC, &["E"]);
    assert_eq!(run(SRC).expect("erased companion field names"), "OK");
}

#[test]
fn disambiguated_companion_storage_keeps_its_own_nullability() {
    const SRC: &str = "class C {\n\
        \x20   companion { val x: String? = null }\n\
        \x20   companion object { val x: String = \"K\" }\n\
        }\n\
        fun box(): String = if (C.x == null && C.Companion.x == \"K\") \"OK\" else \"fail\"\n";
    for comparison in assert_members_and_metadata_match_kotlinc_on(
        "DisambiguatedFieldNullability",
        SRC,
        &["C"],
        &[common::stdlib_jar()],
    ) {
        assert_eq!(
            common::member_blocks(&comparison.krusty),
            common::member_blocks(&comparison.reference),
            "C: disambiguated field annotations must match kotlinc's"
        );
    }
    assert_eq!(run(SRC).expect("disambiguated nullability"), "OK");
}

#[test]
fn property_reference_to_block_property_reads_its_class() {
    const SRC: &str = "class C {\n\
        \x20   companion { var p = \"FAIL\" }\n\
        }\n\
        fun box(): String {\n\
        \x20   C::p.set(\"OK\")\n\
        \x20   return (C::p)()\n\
        }\n";
    assert_eq!(run(SRC).expect("property reference"), "OK");
}

/// A block property with custom accessors is read and written through its class's static
/// accessors, unqualified from the class body and qualified from outside it.
#[test]
fn block_property_accessors_are_statics_of_their_class() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       val p: String get() = \"O\"\n\
        \x20       var backing: String = \"\"\n\
        \x20       var q: String\n\
        \x20           get() = backing\n\
        \x20           set(value) { backing = value }\n\
        \x20   }\n\
        \x20   fun g(): String { q = \"K\"; return p + q }\n\
        }\n\
        fun box(): String {\n\
        \x20   val r = C().g() + C.p + C.q\n\
        \x20   return if (r == \"OKOK\") \"OK\" else r\n\
        }\n";
    assert_eq!(run(SRC).expect("block property accessors"), "OK");
}

/// A block property with exactly one declared accessor keeps the compiler-default other one, and
/// other classes reach each side through its own accessor.
#[test]
fn block_property_with_one_declared_accessor_keeps_the_default_other() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       var log: Int = 0\n\
        \x20       var written: Int = 1\n\
        \x20           set(value) { log = value }\n\
        \x20       var read: Int = 2\n\
        \x20           get() = log + 10\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   C.written = 3\n\
        \x20   C.read = 4\n\
        \x20   val r = C.written + C.read\n\
        \x20   return if (r == 14) \"OK\" else r.toString()\n\
        }\n";
    assert_members_and_metadata_match_kotlinc(
        "OneDeclaredAccessor",
        SRC,
        &["C", "OneDeclaredAccessorKt"],
    );
    assert_eq!(run(SRC).expect("one declared block accessor"), "OK");
}

/// A stored block property's declared accessors read and write its static backing field through
/// `field`, like a top-level property's.
#[test]
fn block_property_accessors_use_their_backing_field() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       var written: Int = 0\n\
        \x20           set(value) { field = value + 1 }\n\
        \x20       var read: Int = 0\n\
        \x20           get() = field + 10\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   C.written = 1\n\
        \x20   C.read = 2\n\
        \x20   val r = C.written + C.read\n\
        \x20   return if (r == 14) \"OK\" else r.toString()\n\
        }\n";
    assert_members_and_metadata_match_kotlinc(
        "BlockBackingField",
        SRC,
        &["C", "BlockBackingFieldKt"],
    );
    assert_eq!(run(SRC).expect("block accessor backing field"), "OK");
}

#[test]
fn bare_classifier_call_invokes_block_and_extension_operators() {
    const SRC: &str = "class C(val s: String) {\n\
        \x20   companion { operator fun invoke(i: Int) = \"O\" }\n\
        \x20   companion object { operator fun invoke(c: Char) = \"FAIL\" }\n\
        }\n\
        class E\n\
        companion operator fun E.invoke(s: String) = s\n\
        fun box() = C(\"\").s + C(1) + E(\"K\")\n";
    assert_eq!(run(SRC).expect("implicit companion invoke"), "OK");
}

#[test]
fn companion_extensions_with_context_parameters_see_their_classifier_scope() {
    const SRC: &str = "class A { val k = \"K\" }\n\
        class C\n\
        context(a: A)\n\
        companion val C.o get() = \"O\"\n\
        context(a: A)\n\
        companion fun C.k() = a.k\n\
        context(_: A)\n\
        companion fun C.ok(): String = o + k()\n\
        fun <T, R> within(value: T, block: T.() -> R): R = value.block()\n\
        fun box() = within(A()) { C.ok() }\n";
    assert_eq!(run(SRC).expect("context companion extensions"), "OK");
}

#[test]
fn several_context_parameters_reach_a_companion_extension() {
    const SRC: &str = "class C1 { val o = \"O\" }\n\
        class C2 { val k = \"K\" }\n\
        class E { class I }\n\
        context(c1: C1, c2: C2)\n\
        companion fun E.foo() = c1.o + c2.k\n\
        context(c1: C1, c2: C2)\n\
        companion val E.a\n\
        \x20   get() = c1.o + c2.k\n\
        context(c1: C1, c2: C2)\n\
        companion fun E.I.bar() = c1.o + c2.k\n\
        context(c1: C1, c2: C2)\n\
        companion fun C2.baz() = c1.o + c2.k\n\
        fun box(): String {\n\
        \x20   with(C1()) {\n\
        \x20       with(C2()) {\n\
        \x20           if (E.foo() == \"OK\" && E.I.bar() == \"OK\" && C2.baz() == \"OK\")\n\
        \x20               return E.a\n\
        \x20           else return \"FAIL\"\n\
        \x20       }\n\
        \x20   }\n\
        }\n";
    assert_eq!(
        common::expect_box_run_with_stdlib(&format!("{LANGUAGE}{SRC}"), "Main"),
        "OK"
    );
}

#[test]
fn references_inside_a_block_name_block_members() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       lateinit var value: String\n\
        \x20       fun initialized() = ::value.isInitialized\n\
        \x20       fun k() = \"K\"\n\
        \x20       fun ref() = ::k\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   if (C.initialized()) return \"initialized\"\n\
        \x20   C.value = \"O\"\n\
        \x20   return C.value + C.ref()()\n\
        }\n";
    assert_eq!(run(SRC).expect("block member references"), "OK");
}

#[test]
fn static_scope_writes_and_increments_companion_properties() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       var n = 0\n\
        \x20       var s = \"\"\n\
        \x20       fun bump() { n++; ++n; n += 2; s += \"K\" }\n\
        \x20   }\n\
        }\n\
        companion var C.m = 1\n\
        companion fun C.more() { m++; m *= 3 }\n\
        fun box(): String {\n\
        \x20   C.bump()\n\
        \x20   C.more()\n\
        \x20   return if (\"${C.n}${C.s}${C.m}\" == \"4K6\") \"OK\" else \"${C.n}${C.s}${C.m}\"\n\
        }\n";
    assert_eq!(run(SRC).expect("static-scope writes"), "OK");
}

#[test]
fn static_scope_write_rung_precedes_an_outer_receiver() {
    const SRC: &str = "class Outer {\n\
        \x20   var assigned = \"outer\"\n\
        \x20   var added = 1\n\
        \x20   var incremented = 2\n\
        \x20   inner class Inner {\n\
        \x20       companion {\n\
        \x20           var assigned = \"inner\"\n\
        \x20           var added = 10\n\
        \x20           var incremented = 20\n\
        \x20       }\n\
        \x20       fun update(): String {\n\
        \x20           assigned = \"set\"\n\
        \x20           added += 5\n\
        \x20           incremented++\n\
        \x20           return this@Outer.assigned + \",\" + Inner.assigned + \",\" +\n\
        \x20               this@Outer.added + \",\" + Inner.added + \",\" +\n\
        \x20               this@Outer.incremented + \",\" + Inner.incremented\n\
        \x20       }\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   val result = Outer().let { it.Inner().update() }\n\
        \x20   return if (result == \"outer,set,1,15,2,21\") \"OK\" else result\n\
        }\n";
    common::expect_box_same_as_kotlinc(&format!("{LANGUAGE}{SRC}"), "OrderedStaticWrites");
}

#[test]
fn companion_modifier_and_context_clause_accept_both_prefix_orders() {
    const SRC: &str = "annotation class Mark\n\
        class Ambient\n\
        class Coordinate\n\
        context(_: Ambient) @Mark companion public fun Coordinate.first() = \"O\"\n\
        companion @Mark public context(_: Ambient) val Coordinate.second get() = \"K\"\n\
        fun <T, R> within(value: T, block: T.() -> R): R = value.block()\n\
        fun box() = within(Ambient()) { Coordinate.first() + Coordinate.second }\n";
    common::expect_box_same_as_kotlinc(&format!("{LANGUAGE}{SRC}"), "CompanionContextPrefixes");
}

#[test]
fn companion_extension_has_no_value_receiver() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class C { fun m() = 1 }\n\
        companion fun C.f() = this\n\
        companion fun C.g() = m()\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn kotlinc_resolves_block_members_from_krusty_metadata() {
    const LIB: &str = "class A {\n\
        \x20   companion {\n\
        \x20       fun foo() = \"O\"\n\
        \x20       var bar: String = \"\"\n\
        \x20   }\n\
        }\n";
    const MAIN: &str = "fun box(): String {\n\
        \x20   A.bar = \"K\"\n\
        \x20   return A.foo() + A.bar\n\
        }\n";
    let classes = common::expect_classes_with_stdlib(&format!("{LANGUAGE}{LIB}"), "Lib");
    let dir = common::scratch_dir().expect("scratch directory");
    let lib = dir.join("lib");
    for (name, bytes) in &classes {
        let path = lib.join(format!("{name}.class"));
        std::fs::create_dir_all(path.parent().expect("class directory")).expect("mkdir");
        std::fs::write(&path, bytes).expect("write class file");
    }
    let main = dir.join("Main.kt");
    std::fs::write(&main, MAIN).expect("write main");
    let mut args = common::language_directives::kotlinc_args(LANGUAGE);
    args.extend([
        "-d".to_string(),
        dir.join("out").to_string_lossy().into_owned(),
        "-cp".to_string(),
        lib.to_string_lossy().into_owned(),
        main.to_string_lossy().into_owned(),
    ]);
    let Some((code, stderr)) = common::kotlinc_compile(&args) else {
        return;
    };
    assert_eq!(
        code, 0,
        "kotlinc rejected krusty's class metadata: {stderr}"
    );
}

/// A block declared in another file of the module is reached through the module's declarations:
/// calls (with a default argument), reads, writes and property references all name the declaring
/// class, never a file facade.
#[test]
fn block_members_from_another_file_are_statics_of_their_class() {
    const DECLARING: &str = "class A {\n\
        \x20   companion {\n\
        \x20       fun f(suffix: String = \"K\"): String = \"O\" + suffix\n\
        \x20       var v: String = \"\"\n\
        \x20       val p: String get() = \"!\"\n\
        \x20   }\n\
        }\n";
    const USING: &str = "fun box(): String {\n\
        \x20   A.v = A.f()\n\
        \x20   val read = A::p\n\
        \x20   val written = A::v\n\
        \x20   val r = A.f(\"k\") + written() + read()\n\
        \x20   return if (r == \"OkOK!\") \"OK\" else r\n\
        }\n";
    common::expect_box_ok_files_with_stdlib(
        &[
            ("A.kt", &format!("{LANGUAGE}{DECLARING}")),
            ("Main.kt", &format!("{LANGUAGE}{USING}")),
        ],
        "SeparateFileBlock",
    );
}

#[test]
fn library_block_members_are_statics_of_their_class() {
    const LIB: &str = "var initialized = false\n\
        fun initialize(): String { initialized = true; return \"\" }\n\
        open class A {\n\
        \x20   companion {\n\
        \x20       fun foo() = \"O\"\n\
        \x20       var bar: String = initialize()\n\
        \x20       const val SUFFIX = \"!\"\n\
        \x20   }\n\
        }\n";
    const MAIN: &str = "class B : A() {\n\
        \x20   companion { fun own() = \"K\" }\n\
        }\n\
        fun box(): String {\n\
        \x20   if (initialized) return \"a companion block initialized before its class\"\n\
        \x20   A.bar = B.own()\n\
        \x20   if (!initialized) return \"writing A.bar did not initialize A\"\n\
        \x20   return if (A.SUFFIX == \"!\") A.foo() + A.bar else \"A.SUFFIX is \" + A.SUFFIX\n\
        }\n";
    let result = common::expect_box_run_against(
        "companion-block-library",
        &format!("{LANGUAGE}{LIB}"),
        &format!("{LANGUAGE}{MAIN}"),
    )
    .expect("reference kotlinc is provisioned");
    assert_eq!(result, "OK");
}

/// A library block's `const val` is a compile-time constant where it is used: kotlinc folds `A.N`
/// into another `const val`'s `ConstantValue`, into an annotation argument and into an ordinary
/// expression, and none of them reads a field of `A`.
#[test]
fn library_block_const_is_a_compile_time_constant() {
    const LIB: &str = "class A {\n\
        \x20   companion {\n\
        \x20       const val N = 7\n\
        \x20   }\n\
        }\n\
        annotation class Tag(val n: Int)\n";
    const MAIN: &str = "const val M = A.N + 1\n\
        @Tag(A.N) fun tagged() {}\n\
        fun read(): Int = A.N\n\
        fun box(): String = if (M == 8 && read() == 7) \"OK\" else \"M is \" + M\n";
    let library = common::kotlinc_library(&format!("{LANGUAGE}{LIB}"))
        .expect("reference kotlinc is provisioned");
    let comparisons = assert_members_and_metadata_match_kotlinc_on(
        "LibraryConst",
        MAIN,
        &["LibraryConstKt"],
        &[library, common::stdlib_jar()],
    );
    let comparison = &comparisons[0];
    for method in ["read()", "tagged()"] {
        assert_eq!(
            common::method_instructions(&comparison.krusty, method),
            common::method_instructions(&comparison.reference, method),
            "LibraryConstKt.{method}: kotlinc's instructions"
        );
    }
    let annotations = |javap: &str| {
        javap
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("Tag("))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        annotations(&comparison.krusty),
        annotations(&comparison.reference),
        "tagged's annotation argument"
    );
}

/// The same uses as [`block_members_from_another_file_are_statics_of_their_class`] against a
/// compiled library: krusty builds the library, reads its block members back through its classpath
/// provider, and names their declaring class for calls with defaults, reads, writes and references.
#[test]
fn compiled_library_block_members_are_statics_of_their_class() {
    const LIB: &str = "class A {\n\
        \x20   companion {\n\
        \x20       fun f(suffix: String = \"K\"): String = \"O\" + suffix\n\
        \x20       var v: String = \"\"\n\
        \x20       val p: String get() = \"!\"\n\
        \x20   }\n\
        }\n";
    const MAIN: &str = "fun box(): String {\n\
        \x20   A.v = A.f()\n\
        \x20   val read = A::p\n\
        \x20   val written = A::v\n\
        \x20   val r = A.f(\"k\") + written() + read()\n\
        \x20   return if (r == \"OkOK!\") \"OK\" else r\n\
        }\n";
    let result = common::expect_box_run_against(
        "companion-block-library-uses",
        &format!("{LANGUAGE}{LIB}"),
        &format!("{LANGUAGE}{MAIN}"),
    )
    .expect("reference kotlinc is provisioned");
    assert_eq!(result, "OK");
}

#[test]
fn static_scope_selects_nearest_applicable_associated_function() {
    // Inside a class, its own block members precede its companion object's members and top-level
    // functions; a farther classifier's block member is reached when the nearer one does not
    // apply, and an instance member still precedes every block member.
    const SRC: &str = "fun f() = \"top\"\n\
        fun h(x: Int) = \"top-h\"\n\
        open class Base { companion { fun g(s: String) = \"base-g\"; fun k() = \"base-k\" } }\n\
        class C : Base() {\n\
        \x20   companion { fun f() = \"block\"; fun g(i: Int) = \"c-g\"; fun k() = \"c-k\" }\n\
        \x20   companion object { fun f() = \"obj\"; fun h(x: Int) = \"obj-h\" }\n\
        \x20   fun t1() = f()\n\
        \x20   fun t2() = g(\"s\")\n\
        \x20   fun t3() = k()\n\
        }\n\
        class D {\n\
        \x20   fun f(x: Int = 0) = \"member\"\n\
        \x20   companion { fun f() = \"block\" }\n\
        \x20   fun t() = f()\n\
        }\n\
        class E { companion { fun h(x: Int) = \"block-h\" } }\n\
        companion fun E.t() = h(1)\n\
        fun box(): String {\n\
        \x20   val r = C().t1() + \",\" + C().t2() + \",\" + C().t3() + \",\" + D().t() + \",\" + E.t()\n\
        \x20   return if (r == \"block,base-g,c-k,member,block-h\") \"OK\" else r\n\
        }\n";
    assert_eq!(run(SRC).expect("static scope precedence"), "OK");
}

#[test]
fn associated_declarations_are_not_members_of_instances() {
    // A companion extension names its classifier, not a value of it: kotlinc rejects `C().f()`.
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class C\n\
        companion fun C.f() = \"f\"\n\
        companion val C.q get() = 2\n\
        fun use() {\n\
        \x20   C().f()\n\
        \x20   C().q\n\
        }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

/// A library block property with a context parameter is read through its class's static getter,
/// which takes the context argument and nothing else.
#[test]
fn library_block_property_takes_its_context_argument() {
    const LIB: &str = "class Ctx(val s: String)\n\
        class A {\n\
        \x20   companion {\n\
        \x20       context(c: Ctx) val greeting: String get() = c.s + \"K\"\n\
        \x20   }\n\
        }\n";
    const MAIN: &str = "fun <T, R> within(value: T, block: T.() -> R): R = value.block()\n\
        fun box(): String = within(Ctx(\"O\")) { A.greeting }\n";
    let result = common::expect_box_run_against_kotlinc(
        &format!("{LANGUAGE}{LIB}"),
        &format!("{LANGUAGE}{MAIN}"),
    )
    .expect("reference kotlinc is provisioned");
    assert_eq!(result, "OK");
}

/// An `internal` block property of a kotlinc-built library is invisible outside its module even
/// though its JVM accessor is public: both compilers reject the read with the same diagnostics,
/// and a friend module reads it.
#[test]
fn library_internal_block_property_is_invisible_outside_its_module() {
    const LIB: &str = "class A {\n\
        \x20   companion {\n\
        \x20       internal val hidden: Int get() = 1\n\
        \x20       val shown: Int get() = 2\n\
        \x20   }\n\
        }\n";
    const MAIN: &str = "fun read(): Int = A.hidden + A.shown\n";
    let library = common::kotlinc_library(&format!("{LANGUAGE}{LIB}"))
        .expect("reference kotlinc is provisioned");
    let classpath = [library.clone(), common::stdlib_jar(), common::jdk_modules()];
    let main = format!("{LANGUAGE}{MAIN}");
    let result = common::compiler_diagnostics_with_reference_args(
        &[("Main.kt", &main)],
        &classpath,
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
    common::expect_identical_rejection(&result, "internal library block property");
    assert_eq!(
        common::front_end_diagnostics_with_friend_paths(
            &main,
            &classpath,
            std::slice::from_ref(&library),
            None,
        ),
        Vec::<String>::new()
    );
}

/// An overloaded `::f` naming a block function from its class's static scope is selected by the
/// expected function type, in an inferred signature as in a body.
#[test]
fn static_scope_reference_is_selected_by_the_expected_function_type() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       fun f(x: Int): String = \"int\"\n\
        \x20       fun f(x: String): String = \"string\"\n\
        \x20   }\n\
        \x20   fun pick() = apply1(::f)\n\
        \x20   fun body(): String {\n\
        \x20       val g: (Int) -> String = ::f\n\
        \x20       return g(1)\n\
        \x20   }\n\
        }\n\
        fun apply1(g: (String) -> String) = g(\"s\")\n\
        fun box(): String {\n\
        \x20   val r = C().pick() + \",\" + C().body()\n\
        \x20   return if (r == \"string,int\") \"OK\" else r\n\
        }\n";
    assert_eq!(run(SRC).expect("expected reference type"), "OK");
}

/// Without an expected type the same overloaded `::f` is kotlinc's ambiguity, reported with both
/// candidates.
#[test]
fn static_scope_reference_without_an_expected_type_is_ambiguous() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class C {\n\
        \x20   companion {\n\
        \x20       fun f(x: Int): String = \"int\"\n\
        \x20       fun f(x: String): String = \"string\"\n\
        \x20   }\n\
        \x20   fun pick() = ::f\n\
        }\n";
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

#[test]
fn qualified_block_function_reference_is_selected_in_compact_signatures() {
    const SRC: &str = "class C {\n\
        \x20   companion {\n\
        \x20       fun f(x: Int): String = \"O\"\n\
        \x20       fun f(x: String): String = x\n\
        \x20   }\n\
        }\n\
        fun selected(): (Int) -> String = C::f\n\
        fun box() = selected()(1) + \"K\"\n";
    assert_eq!(run(SRC).expect("qualified block function reference"), "OK");
}

#[test]
fn qualified_overloaded_block_function_reference_has_one_ambiguity() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class C {\n\
        \x20   companion {\n\
        \x20       fun f(x: Int): String = \"int\"\n\
        \x20       fun f(x: String): String = \"string\"\n\
        \x20   }\n\
        }\n\
        fun ref() = C::f\n";
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", SRC)],
        &common::language_directives::kotlinc_args(LANGUAGE),
    );
}

/// A class's static scope directly follows its own instance receiver in the unqualified tower, so
/// an inner class's block declaration shadows the outer class's member of the same name, for a
/// call, a read and a `::f` reference, in checked bodies and inferred signatures alike.
#[test]
fn inner_static_scope_precedes_an_outer_implicit_receiver() {
    const SRC: &str = "class Outer {\n\
        \x20   fun f(): String = \"outer\"\n\
        \x20   val p: String get() = \"outer\"\n\
        \x20   inner class Inner {\n\
        \x20       companion {\n\
        \x20           fun f(): String = \"inner\"\n\
        \x20           val p: String get() = \"inner\"\n\
        \x20       }\n\
        \x20       fun call(): String = f()\n\
        \x20       fun read(): String = p\n\
        \x20       fun ref(): String = (::f)()\n\
        \x20       fun inferredCall() = f()\n\
        \x20       fun inferredRead() = p\n\
        \x20       fun inferredRef() = ::f\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   val i = Outer().Inner()\n\
        \x20   val r = i.call() + i.read() + i.ref() + i.inferredCall() + i.inferredRead() +\n\
        \x20       i.inferredRef()()\n\
        \x20   return if (r == \"innerinnerinnerinnerinnerinner\") \"OK\" else r\n\
        }\n";
    common::expect_box_same_as_kotlinc(&format!("{LANGUAGE}{SRC}"), "InnerStaticScope");
}

/// A block member has no `this`, but its classifier's static scope keeps the place on the tower it
/// has in the class body: ahead of the classifier's companion object. An unqualified `a` or
/// `foo(…)` inside the block names the block's own member, not the companion object's
/// (multiplatform/k2/expectStatic.kt).
#[test]
fn a_block_member_names_its_block_before_the_companion_object() {
    const SRC: &str = "interface Mark\n\
        object BlockMark : Mark\n\
        object ObjectMark : Mark\n\
        class Input\n\
        class A {\n\
        \x20   companion {\n\
        \x20       val a: Mark = BlockMark\n\
        \x20       fun foo(input: Input): Mark = a\n\
        \x20       fun bar(): Mark = foo(Input())\n\
        \x20   }\n\
        \x20   companion object {\n\
        \x20       val a: Mark = ObjectMark\n\
        \x20       fun foo(input: Input): Mark = a\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   val blockWins = A.a === BlockMark && A.bar() === BlockMark\n\
        \x20   val companionWins = A.Companion.a === ObjectMark &&\n\
        \x20       A.Companion.foo(Input()) === ObjectMark\n\
        \x20   return if (blockWins && companionWins) \"OK\" else \"fail\"\n\
        }\n";
    for comparison in assert_members_and_metadata_match_kotlinc_on(
        "BlockFirst",
        SRC,
        &["A"],
        &[common::stdlib_jar()],
    ) {
        assert_eq!(
            common::member_blocks(&comparison.krusty),
            common::member_blocks(&comparison.reference),
            "A: kotlinc's member code"
        );
    }
    assert_eq!(run(SRC).expect("block first"), "OK");
}

// PLATFORM-SPECIFIC: JVM member-table and metadata comparisons stay here; their complete
// portable programs also run through the shared backend/version inventory.
fn companion_block_source_files(program: &str) -> Vec<(String, String)> {
    let (files, java) = krusty::conformance::split_files(program).expect("valid companion program");
    assert!(
        java.is_empty(),
        "the companion programs are portable Kotlin"
    );
    files
        .into_iter()
        .map(|(name, source)| {
            let body = companion_block_file_body(&name, &source);
            (name, body)
        })
        .collect()
}

// The canonical splitter retains FILE comments and source-position padding. Keep those wrappers
// out of the E2E compiler inputs so each original per-file program stays byte for byte unchanged.
fn companion_block_file_body(name: &str, source: &str) -> String {
    let source = source
        .split_once(&format!("// FILE: {name}.kt\n"))
        .expect("the named canonical file")
        .1;
    krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm)
}

/// A value class's block members are statics of the value class named like its other realized
/// members: `-impl`, or kotlinc's hash when the signature mentions a value class. Their bodies
/// erase like any static's, so a block function can return the value class unboxed.
#[test]
fn value_class_block_members_take_the_value_class_member_names() {
    let files = companion_block_source_files(include_str!(
        "box_regressions/valueClassCompanionBlockMembers.kt"
    ));
    let [(_, src)] = files.as_slice() else {
        panic!("the whole same-file companion program")
    };
    let src = src.strip_prefix(LANGUAGE).expect("the companion feature");
    assert_members_and_metadata_match_kotlinc("ValueClassBlock", src, &["W"]);
    assert_eq!(run(src).expect("value class block members"), "OK");
}

#[test]
fn value_class_block_members_from_another_file_use_their_realized_names() {
    let sources = companion_block_source_files(include_str!(
        "box_regressions/valueClassCompanionBlockAcrossFiles.kt"
    ));
    common::expect_box_ok_files_with_stdlib(
        &sources
            .iter()
            .map(|(name, source)| (name.as_str(), source.as_str()))
            .collect::<Vec<_>>(),
        "SeparateFileValueClassBlock",
    );
}

#[test]
fn library_value_class_block_members_use_their_realized_names() {
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/valueClassCompanionBlockLibrary.kt"
    ))
    .expect("the whole library/consumer companion program");
    let [library, main] = modules.as_slice() else {
        panic!("one library and its consumer")
    };
    let [(library_name, library)] = library.files.as_slice() else {
        panic!("the original Lib.kt")
    };
    let [(main_name, main)] = main.files.as_slice() else {
        panic!("the original Main.kt")
    };
    let library = companion_block_file_body(library_name, library);
    let main = companion_block_file_body(main_name, main);
    let result =
        common::expect_box_run_against("value-class-companion-block-library", &library, &main)
            .expect("reference kotlinc is provisioned");
    assert_eq!(result, "OK");
}

/// An ordinary class's block function whose result is a value class, called from another file:
/// the call names the method its declaration emits.
#[test]
fn ordinary_class_block_function_returning_a_value_class_runs_from_another_file() {
    let sources = companion_block_source_files(include_str!(
        "box_regressions/ordinaryClassCompanionBlockValueResult.kt"
    ));
    common::expect_box_ok_files_with_stdlib(
        &sources
            .iter()
            .map(|(name, source)| (name.as_str(), source.as_str()))
            .collect::<Vec<_>>(),
        "SeparateFileOrdinaryBlockValueResult",
    );
}

/// A reference to a `companion { … }` member names its classifier, not a type, so kotlinc rejects
/// type arguments on any segment of its left-hand side
/// (`INVALID_QUALIFIER_IN_LHS_OF_CALLABLE_REFERENCE_TO_STATIC_ERROR`), and accepts the bare spellings.
#[test]
fn a_companion_block_member_reference_rejects_type_arguments_in_its_qualifier() {
    const SRC: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
        class Test<G> {\n\
        \x20   inner class Inner {\n\
        \x20       companion {\n\
        \x20           fun foo() {}\n\
        \x20       }\n\
        \x20   }\n\
        \x20   inner class GInner<D> {\n\
        \x20       companion {\n\
        \x20           fun foo() {}\n\
        \x20       }\n\
        \x20   }\n\
        \x20   fun test() {\n\
        \x20       Inner::foo\n\
        \x20       Test.Inner::foo\n\
        \x20       Test<Int>.Inner::foo\n\
        \x20       GInner::foo\n\
        \x20       GInner<Int>::foo\n\
        \x20       Test<Int>.GInner<Int>::foo\n\
        \x20   }\n\
        }\n";
    let mut args = common::language_directives::kotlinc_args(LANGUAGE);
    args.push("-XXLanguage:+ProperSupportOfInnerClassesInCallableReferenceLHS".to_string());
    common::assert_errors_match_kotlinc(&[("Main.kt", SRC)], &args);
}

/// One program compiled by a Kotlin release's kotlinc and by krusty pinned to that release, each
/// against that release's standard library.
struct ReleaseBuild {
    work: std::path::PathBuf,
    stdlib: std::path::PathBuf,
    facade: String,
    reference: std::path::PathBuf,
    krusty: std::path::PathBuf,
}

impl ReleaseBuild {
    /// Compile `src`, saved as `<stem>.kt`, with `release`'s kotlinc and with krusty under that
    /// release's language settings, both with the `-XXLanguage` `features`.
    fn new(
        stem: &str,
        src: &str,
        release: krusty::kotlin_version::KotlinVersion,
        features: &[&str],
    ) -> Self {
        let name = release.to_string();
        let work = common::scratch_dir().expect("allocate a scratch directory");
        let source = work.join(format!("{stem}.kt"));
        std::fs::write(&source, src).expect("write the fixture");
        let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&name)
            .unwrap_or_else(|| panic!("kotlinc {name}"))
            .join("kotlin-stdlib.jar");
        let build = ReleaseBuild {
            reference: work.join("kotlinc"),
            krusty: work.join("krusty"),
            facade: format!("{stem}Kt"),
            stdlib,
            work,
        };
        let mut args: Vec<String> = vec![
            source.to_string_lossy().into_owned(),
            "-no-stdlib".into(),
            "-cp".into(),
            build.stdlib.to_string_lossy().into_owned(),
            "-d".into(),
            build.reference.to_string_lossy().into_owned(),
        ];
        args.extend(
            features
                .iter()
                .map(|feature| format!("-XXLanguage:{feature}")),
        );
        let (code, stderr) = common::kotlinc_server::kotlinc_compile_for_release(&name, &args)
            .unwrap_or_else(|| panic!("kotlinc {name}"));
        assert_eq!(code, 0, "{stem}: kotlinc {name}: {stderr}");
        let settings = krusty::language_settings::LanguageSettings::for_release(
            release,
            krusty::language_version::LanguageVersion::default_for(release),
            None,
            &features
                .iter()
                .map(|feature| krusty::features::FeatureSetting {
                    feature: feature.trim_start_matches('+').to_string(),
                    enabled: true,
                })
                .collect::<Vec<_>>(),
        )
        .expect("release settings");
        let files = common::source_set_compile::compile(
            &[(&format!("{stem}.kt"), src)],
            std::slice::from_ref(&build.stdlib),
            Some(common::jdk_modules().as_path()),
            None,
            None,
            &settings,
        )
        .unwrap_or_else(|| panic!("{stem}: krusty compiles under {name}"));
        for (class, bytes) in files {
            let path = build
                .krusty
                .join(format!("{}.class", class.trim_end_matches(".class")));
            std::fs::create_dir_all(path.parent().expect("a class directory")).expect("mkdir");
            std::fs::write(path, bytes).expect("write a class");
        }
        build
    }

    /// kotlinc's bytes of `class`.
    fn reference_class(&self, class: &str) -> Vec<u8> {
        Self::read_class(&self.reference, class)
    }

    /// krusty's bytes of `class`.
    fn krusty_class(&self, class: &str) -> Vec<u8> {
        Self::read_class(&self.krusty, class)
    }

    fn read_class(dir: &std::path::Path, class: &str) -> Vec<u8> {
        std::fs::read(dir.join(format!("{class}.class")))
            .unwrap_or_else(|error| panic!("{class} in {}: {error}", dir.display()))
    }

    /// The class files one compiler wrote, by name.
    fn class_files(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("list the output")
            .map(|entry| {
                entry
                    .expect("an output entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.ends_with(".class"))
            .collect();
        names.sort();
        names
    }

    /// `box()`'s result from kotlinc's classes and from krusty's.
    fn box_results(&self) -> (String, String) {
        let run = |dir: &std::path::Path| {
            common::run_box(&[], &self.facade, &[self.stdlib.clone(), dir.to_path_buf()])
                .expect("the JVM runs box()")
        };
        (run(&self.reference), run(&self.krusty))
    }
}

impl Drop for ReleaseBuild {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

#[test]
fn companion_block_lateinit_accessors_keep_visibility_and_owner_calls() {
    use krusty::kotlin_version::KotlinVersion;

    const SOURCE: &str = r#"
open class Storage {
    companion {
        protected lateinit var protectedValue: String
        lateinit var protectedSetter: String
            protected set
        lateinit var publicValue: String
        private lateinit var privateValue: String
        protected var ordinary: String = ""

        fun update() {
            protectedValue = "O"
            protectedSetter = "K"
            publicValue = protectedValue
            privateValue = protectedSetter
            ordinary = publicValue
        }

        fun read() = ordinary + privateValue
    }
    fun ownRead() = protectedValue
}

fun box(): String {
    Storage.update()
    return Storage.read()
}
"#;
    let methods = |bytes: &[u8]| {
        krusty::jvm::classreader::parse_class(bytes)
            .expect("parse Storage")
            .methods
            .into_iter()
            .map(|method| (method.name, method.access))
            .collect::<Vec<_>>()
    };
    for (release, features) in [
        (
            KotlinVersion::V2_4_21,
            &["+CompanionBlocksAndExtensions"][..],
        ),
        (KotlinVersion::V2_5_0, &["+CompanionBlocks"][..]),
    ] {
        let build = ReleaseBuild::new("BlockAccessorCalls", SOURCE, release, features);
        let reference = build.reference_class("Storage");
        let actual = build.krusty_class("Storage");
        assert_eq!(
            methods(&actual),
            methods(&reference),
            "{release}: access flags"
        );
        for callee in [
            "getProtectedValue",
            "setProtectedValue",
            "getProtectedSetter",
            "setProtectedSetter",
            "getPublicValue",
            "setPublicValue",
            "getPrivateValue",
            "setPrivateValue",
            "getOrdinary",
            "setOrdinary",
        ] {
            assert_eq!(
                common::class_calls_method(&actual, callee),
                common::class_calls_method(&reference, callee),
                "{release}: calls to {callee}",
            );
        }
        assert_eq!(build.box_results(), ("OK".into(), "OK".into()), "{release}");
    }
}

/// A public block property of an interface is a static method of that interface. The read in
/// `box()` names it with an `InterfaceMethodref`; a `Methodref` fails to link.
#[test]
fn interface_block_property_is_read_through_an_interface_method() {
    const SRC: &str = "interface I {\n\
        \x20   companion {\n\
        \x20       val blockA: String = \"O\"\n\
        \x20   }\n\
        }\n\
        fun box() = I.blockA + \"K\"\n";
    assert_eq!(run_interface_block_program(SRC, "I"), "OK");
}

#[test]
fn companion_block_constants_are_used_in_bodies_and_annotations() {
    let source = concat!(
        include_str!("box_regressions/companionBlockCheckedConstants.kt"),
        r#"
object AnnotationCheck {
    @JvmStatic
    fun box(): String =
        if (Annotated::class.java.getAnnotation(Mark::class.java).text == "OKCX") "OK" else "annotation"
}
"#,
    );
    let build = ReleaseBuild::new(
        "CompanionBlockConstants",
        source,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    assert_eq!(build.box_results(), ("OK".into(), "OK".into()));
    // PLATFORM-SPECIFIC: Java reflection reads the annotation and the JVM interface uses a
    // separate holder class for the stored companion block property.
    for classes in [&build.reference, &build.krusty] {
        let classpath = [build.stdlib.clone(), classes.to_path_buf()];
        assert_eq!(
            common::run_box(&[], "AnnotationCheck", &classpath).expect("run the annotation check"),
            "OK"
        );
    }
    assert_eq!(build.krusty_class("I"), build.reference_class("I"));
    assert_eq!(
        build.krusty_class("Annotated"),
        build.reference_class("Annotated")
    );
}

/// Delegated block properties stay on the classifiers that declare them. Two `var a by …`
/// members, one on a class and one on an interface, would otherwise both publish `getA` on the
/// file facade.
#[test]
fn delegated_block_properties_stay_on_their_declaring_classifiers() {
    const SRC: &str = "import kotlin.properties.ReadWriteProperty\n\
        import kotlin.reflect.KProperty\n\
        class Store(var value: String) : ReadWriteProperty<Any?, String> {\n\
        \x20   override fun getValue(thisRef: Any?, property: KProperty<*>) = value\n\
        \x20   override fun setValue(thisRef: Any?, property: KProperty<*>, v: String) { value = v }\n\
        }\n\
        class C {\n\
        \x20   companion {\n\
        \x20       var a: String by Store(\"O\")\n\
        \x20   }\n\
        }\n\
        interface I {\n\
        \x20   companion {\n\
        \x20       var a: String by Store(\"K\")\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   val r = C.a + I.a\n\
        \x20   return if (r == \"OK\") \"OK\" else r\n\
        }\n";
    assert_eq!(run_interface_block_program(SRC, "I"), "OK");
}

/// On the 2.5 reference, a delegated companion property's `x$delegate` hoisted to its class is
/// part of the companion's initialization: it is stored before the companion's later properties
/// read it, even when a block property follows the companion object.
#[test]
fn hoisted_companion_delegate_initializes_with_its_companion_on_2_5() {
    const SRC: &str = "var log = \"\"\n\
        class A {\n\
        \x20   val p1 = 1\n\
        \x20   fun f1() = 1\n\
        \x20   fun f2() = 1\n\
        \x20   companion { val b0: String = run { log += \"0\"; \"0\" } }\n\
        \x20   companion object {\n\
        \x20       val x by lazy { log += \"X\"; \"O\" }\n\
        \x20       val y = x + \"K\"\n\
        \x20   }\n\
        \x20   companion { val block: String = run { log += \"B\"; \"b\" } }\n\
        }\n\
        fun box(): String {\n\
        \x20   val r = A.y + A.block\n\
        \x20   return if (r == \"OKb\") \"OK:$log\" else \"FAIL:$r:$log\"\n\
        }\n";
    let build = ReleaseBuild::new(
        "HoistedDelegate",
        SRC,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    let (expected, actual) = build.box_results();
    assert!(
        expected.starts_with("OK:"),
        "kotlinc ran the program: {expected}"
    );
    assert_eq!(actual, expected);
}

#[test]
fn enum_block_initializers_match_kotlincs_static_initializer_lines() {
    let source = include_str!("box_regressions/enumCompanionBlockSourceOrder.kt");
    let build = ReleaseBuild::new(
        "EnumBlockInitializerLines",
        source,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    let lines = |dir: &std::path::Path| {
        let path = dir.join("Ordered.class");
        let text = common::javap(&["-v", "-p", &path.to_string_lossy()]).expect("javap");
        let initializer = text.split_once("static {};").expect("enum <clinit>").1;
        initializer
            .lines()
            .map(str::trim)
            .take_while(|line| *line != "}")
            .filter(|line| line.starts_with("line "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let reference = lines(&build.reference);
    assert!(
        !reference.is_empty(),
        "kotlinc's enum initializer line table"
    );
    assert_eq!(lines(&build.krusty), reference);
}

/// From 2.5 a class's static state initializes in program order: the stores of the block
/// properties written before its `companion object`, the companion's construction, properties and
/// `init` blocks, then the block properties written after it. Before 2.5 every block property is
/// stored before the companion's initialization. krusty gives each release's own order. The
/// programs are the shared regressions, each pinned to the releases it belongs to.
#[test]
fn block_and_companion_object_initialization_follow_each_release() {
    for (release, features, source) in [
        (
            krusty::kotlin_version::KotlinVersion::V2_4_21,
            &["+CompanionBlocksAndExtensions"][..],
            include_str!("box_regressions/companionBlockInitializationOrderBefore2_5.kt"),
        ),
        (
            krusty::kotlin_version::KotlinVersion::V2_5_0,
            &["+CompanionBlocks", "+CompanionExtensions"][..],
            include_str!("box_regressions/companionBlockInitializationOrderFrom2_5.kt"),
        ),
    ] {
        let source =
            krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm);
        let build = ReleaseBuild::new("InitializationOrder", &source, release, features);
        let (expected, actual) = build.box_results();
        assert_eq!(expected, "OK", "{release}: kotlinc");
        assert_eq!(actual, expected, "{release}");
    }
}

#[test]
fn lateinit_block_fields_take_their_setters_visibility_like_kotlinc() {
    use krusty::kotlin_version::KotlinVersion;

    const SOURCE: &str = r#"
open class Storage {
    companion {
        lateinit var publicField: String
        internal lateinit var internalField: String
        protected lateinit var protectedField: String
        private lateinit var privateField: String
        lateinit var privateSetter: String
            private set
        lateinit var protectedSetter: String
            protected set
    }
}
"#;
    let field_access = |bytes: &[u8]| {
        krusty::jvm::classreader::parse_class(bytes)
            .expect("parse Storage")
            .fields
            .into_iter()
            .map(|field| (field.name, field.access))
            .collect::<Vec<_>>()
    };
    for (release, features) in [
        (
            KotlinVersion::V2_4_21,
            &["+CompanionBlocksAndExtensions"][..],
        ),
        (KotlinVersion::V2_5_0, &["+CompanionBlocks"][..]),
    ] {
        let build = ReleaseBuild::new("LateinitBlock", SOURCE, release, features);
        let reference = field_access(&build.reference_class("Storage"));
        assert_eq!(reference.len(), 6, "{release}: kotlinc backing fields");
        assert_eq!(
            field_access(&build.krusty_class("Storage")),
            reference,
            "{release}: backing field visibility"
        );
    }
}

#[test]
fn interface_storage_initializers_use_the_interfaces_private_call_bridges() {
    let source = include_str!("box_regressions/interfaceBlockStorageCallsPrivateFunctions.kt");
    let build = ReleaseBuild::new(
        "InterfaceStoragePrivateCalls",
        source,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks"],
    );
    let (expected, actual) = build.box_results();
    assert_eq!(expected, "OK", "kotlinc ran both storage initializers");
    assert_eq!(actual, expected);
    for class in ["I", "I$$PrivateFields1", "I$$PrivateFields2"] {
        let krusty = build.krusty_class(class);
        let reference = build.reference_class(class);
        assert_eq!(
            common::member_table(&krusty),
            common::member_table(&reference),
            "{class}: kotlinc's member table"
        );
        let krusty = krusty::jvm::classreader::parse_class(&krusty).expect("Krusty class metadata");
        let reference =
            krusty::jvm::classreader::parse_class(&reference).expect("kotlinc class metadata");
        assert_eq!(
            krusty.inner_classes, reference.inner_classes,
            "{class}: kotlinc's InnerClasses entries"
        );
    }
}

#[test]
fn hoisted_companion_initializers_read_the_singleton_like_kotlinc() {
    let source = include_str!("box_regressions/companionReadDuringPriorStaticInitialization.kt");
    let build = ReleaseBuild::new(
        "HoistedCompanionInitializer",
        source,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks"],
    );
    assert_eq!(
        build.krusty_class("Phased"),
        build.reference_class("Phased"),
        "Phased static initializer"
    );
}

/// From Kotlin 2.5 an interface's block properties are stored: kotlinc keeps their fields in
/// synthetic `$$PrivateFields1` (blocks before the companion object) and `$$PrivateFields2`
/// (blocks after it) classes behind the interface's static accessors, and the interface's
/// `<clinit>` initializes each class at its place around the companion object.
#[test]
fn interface_block_storage_follows_kotlinc_2_5() {
    const SRC: &str = "var log = \"\"\n\
        interface Ordered {\n\
        \x20   companion {\n\
        \x20       val before: String = run { log += \"A\"; \"a\" }\n\
        \x20       var counter: Int = run { log += \"B\"; 1 }\n\
        \x20       fun describe() = before + counter\n\
        \x20   }\n\
        \x20   companion object {\n\
        \x20       val inObject: String = run { log += \"C\"; \"c\" }\n\
        \x20       init { log += \"I\" }\n\
        \x20   }\n\
        \x20   companion {\n\
        \x20       const val tag = \"t\"\n\
        \x20       val after: String = run { log += \"D\"; \"d\" }\n\
        \x20   }\n\
        }\n\
        interface AfterObject {\n\
        \x20   companion object { val o = \"o\" }\n\
        \x20   companion { val late: String = run { log += \"L\"; \"l\" } }\n\
        }\n\
        fun box(): String {\n\
        \x20   Ordered.counter = Ordered.counter + 1\n\
        \x20   val values = Ordered.describe() + Ordered.inObject + Ordered.after + Ordered.tag\n\
        \x20   val late = AfterObject.late + AfterObject.o\n\
        \x20   return if (values == \"a2cdt\" && late == \"lo\") \"OK:$log\" else \"FAIL:$values:$late:$log\"\n\
        }\n";
    let build = ReleaseBuild::new(
        "InterfaceStorage",
        SRC,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    for class in [
        "Ordered",
        "Ordered$$PrivateFields1",
        "Ordered$$PrivateFields2",
        "AfterObject",
        "AfterObject$$PrivateFields2",
    ] {
        let (krusty, reference) = (build.krusty_class(class), build.reference_class(class));
        assert_eq!(
            common::member_table(&krusty),
            common::member_table(&reference),
            "{class}: kotlinc's member table"
        );
        assert_eq!(
            common::raw_kotlin_metadata(&krusty),
            common::raw_kotlin_metadata(&reference),
            "{class}: kotlinc's @Metadata"
        );
    }
    assert_eq!(
        ReleaseBuild::class_files(&build.krusty),
        ReleaseBuild::class_files(&build.reference),
        "kotlinc's class files"
    );
    let (expected, actual) = build.box_results();
    assert!(
        expected.starts_with("OK:"),
        "kotlinc ran the program: {expected}"
    );
    assert_eq!(actual, expected);
}

/// A block property's initializer runs in the private-fields class that stores it, so a private
/// block function it calls is reached through the accessor kotlinc gives that function, not
/// directly: the storage class cannot invoke an interface's private method.
#[test]
fn interface_block_initializer_reaches_a_private_block_function() {
    const SRC: &str =
        include_str!("box_regressions/interfaceBlockInitializerCallsPrivateBlockFunction.kt");
    let build = ReleaseBuild::new(
        "PrivateCallInStorage",
        SRC,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    let (expected, actual) = build.box_results();
    assert_eq!(expected, "OK", "kotlinc ran the program");
    assert_eq!(actual, expected);
    assert_eq!(
        ReleaseBuild::class_files(&build.krusty),
        ReleaseBuild::class_files(&build.reference),
        "kotlinc's class files"
    );
}

/// An interface's block-property storage keeps every fact of the property's field when it moves to
/// the private-fields class: a `@Volatile` var's `ACC_VOLATILE`, a generic type's `Signature`, and
/// FIELD-targeted annotations, beside its nullability. A class's own block storage keeps them too.
#[test]
fn interface_block_storage_keeps_its_field_facts() {
    const SRC: &str = "@Target(AnnotationTarget.FIELD)\n\
        annotation class Marker(val name: String)\n\
        interface Fielded {\n\
        \x20   companion {\n\
        \x20       val items: List<String> = listOf(\"i\")\n\
        \x20       @field:Marker(\"m\") val marked: String = \"m\"\n\
        \x20       @Volatile var flag: Int = 1\n\
        \x20   }\n\
        \x20   companion object {\n\
        \x20       val o = \"o\"\n\
        \x20   }\n\
        \x20   companion {\n\
        \x20       val later: Map<String, Int> = mapOf(\"l\" to 1)\n\
        \x20   }\n\
        }\n\
        class Owned {\n\
        \x20   companion {\n\
        \x20       @Volatile var count: Int = 0\n\
        \x20       val names: List<String> = listOf(\"n\")\n\
        \x20   }\n\
        }\n\
        fun box(): String {\n\
        \x20   Owned.count = Owned.names.size\n\
        \x20   Fielded.flag = Fielded.flag + Owned.count\n\
        \x20   val r = Fielded.items[0] + Fielded.marked + Fielded.flag + Fielded.o + Fielded.later.keys.first()\n\
        \x20   return if (r == \"im2ol\") \"OK\" else \"FAIL:$r\"\n\
        }\n";
    let build = ReleaseBuild::new(
        "InterfaceFieldFacts",
        SRC,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        &["+CompanionBlocks", "+CompanionExtensions"],
    );
    assert_eq!(
        ReleaseBuild::class_files(&build.krusty),
        ReleaseBuild::class_files(&build.reference),
        "kotlinc's class files"
    );
    let holders: Vec<String> = ReleaseBuild::class_files(&build.reference)
        .into_iter()
        .filter_map(|file| file.strip_suffix(".class").map(str::to_string))
        .filter(|class| class.starts_with("Fielded$$PrivateFields"))
        .collect();
    assert_eq!(
        holders.len(),
        2,
        "kotlinc's private-fields classes: {holders:?}"
    );
    // A class stores its own block properties; the same facts reach those fields.
    for class in holders.iter().map(String::as_str).chain(["Owned"]) {
        let (krusty, reference) = (build.krusty_class(class), build.reference_class(class));
        assert_eq!(
            common::member_table(&krusty),
            common::member_table(&reference),
            "{class}: kotlinc's fields, flags and signatures"
        );
        let disassembly = |dir: &std::path::Path| {
            let path = dir.join(format!("{class}.class"));
            common::javap(&["-v", "-p", &path.to_string_lossy()]).expect("javap is provisioned")
        };
        assert_eq!(
            common::member_blocks(&disassembly(&build.krusty)),
            common::member_blocks(&disassembly(&build.reference)),
            "{class}: kotlinc's field attributes and annotations"
        );
        assert_eq!(
            common::raw_kotlin_metadata(&krusty),
            common::raw_kotlin_metadata(&reference),
            "{class}: kotlinc's @Metadata"
        );
    }
    let (expected, actual) = build.box_results();
    assert_eq!(expected, "OK", "kotlinc ran the program");
    assert_eq!(actual, expected);
}

#[test]
fn protected_companion_block_members_use_the_classifier_access_scope() {
    let source = r#"
open class Base {
    companion {
        protected var storage: String = "value"
        protected fun read() = storage
    }
    fun own() = read()
}

class Child : Base() {
    fun inherited(): String {
        Base.storage = "updated"
        return Base.read()
    }
}
enum class Choice {
    First;
    companion {
        protected var storage = "enum"
        protected fun read() = storage
    }
    fun own() = read()
}
"#;
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let mut args = common::language_directives::kotlinc_args(LANGUAGE);
    args.push("-Xrender-internal-diagnostic-names".into());
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ProtectedAssociated.kt", source)],
        &[common::stdlib_jar()],
        &args,
    );
    if environment_release() >= KotlinVersion::V2_5_0 {
        assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
        assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
    } else {
        common::expect_identical_rejection(&result, "protected companion block subclass access");
    }
}

#[test]
fn companion_block_modifiers_use_their_lexical_classifier() {
    let source = r#"open class Owner {
    companion {
        protected fun valid() = 0
        protected lateinit var storage: String
    }
}
enum class Option {
    FIRST;
    companion { protected fun valid() = 0 }
}
interface Interface {
    internal fun ordinaryInternal() = 0

    companion {
        protected fun invalid() = 0
        internal fun blockInternal() = 0
        internal val storage = 0
    }
}
"#;
    let args = common::language_directives::kotlinc_args(LANGUAGE);
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &args);
}

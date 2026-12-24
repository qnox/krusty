//! Enum `entries` members for kotlinc byte-parity: Kotlin 2.x generates, on EVERY `enum class`, a
//! `private static final kotlin.enums.EnumEntries $ENTRIES` field (initialized in `<clinit>` from
//! `EnumEntriesKt.enumEntries($VALUES)`), a `public static EnumEntries<E> getEntries()` accessor, and a
//! private synthetic `$values()` array builder the `<clinit>` calls. krusty previously emitted neither
//! `$ENTRIES`/`getEntries` nor a `$values()` helper (it inlined the array build), so every enum class
//! diverged from kotlinc. Verified byte-identical in the differential harness; here we assert the
//! members exist and the enum still runs.

use super::common;

/// `None` means ONLY that the toolchain isn't provisioned — a source krusty REJECTS panics with its
/// diagnostics rather than skipping the assertions below.
fn classes(src: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    Some(common::expect_compile_in_process(
        src,
        "E",
        &[stdlib],
        Some(jdk.as_path()),
    ))
}

fn class_of(cs: &[(String, Vec<u8>)], name: &str) -> Option<krusty::jvm::classreader::ClassInfo> {
    cs.iter()
        .find(|(n, _)| n == name)
        .and_then(|(_, b)| krusty::jvm::classreader::parse_class(b).ok())
}

#[test]
fn enum_emits_entries_field_and_accessor() {
    let src = "enum class Color { RED, GREEN, BLUE }\n\
        fun box(): String = if (Color.RED.ordinal == 0) \"OK\" else \"no\"\n";
    let Some(cs) = classes(src) else {
        return; // toolchain unavailable
    };
    let ci = class_of(&cs, "Color").expect("Color class");

    // The `$ENTRIES` field, kotlinc's `entries` backing.
    let entries = ci
        .fields
        .iter()
        .find(|f| f.name == "$ENTRIES")
        .expect("$ENTRIES field");
    assert_eq!(entries.descriptor, "Lkotlin/enums/EnumEntries;");

    // The synthetic `$values()` array builder and the `getEntries()` accessor.
    assert!(
        ci.methods.iter().any(|m| m.name == "$values"),
        "missing $values() helper"
    );
    let get = ci
        .methods
        .iter()
        .find(|m| m.name == "getEntries")
        .expect("getEntries()");
    assert_eq!(get.descriptor, "()Lkotlin/enums/EnumEntries;");

    // Runs on a real JVM (the `<clinit>` `EnumEntriesKt.enumEntries` call resolves against stdlib).
    if let Some(box_class) = common::find_box_class(&cs) {
        let stdlib = common::stdlib_jar();
        assert_eq!(
            common::run_box(&cs, &box_class, &[stdlib]).as_deref(),
            Some("OK")
        );
    }
}

#[test]
fn plain_enum_ctor_is_private_nonsynthetic_with_signature() {
    // kotlinc's enum ctor is `private` (NOT synthetic) and carries a generic `Signature` listing only
    // the USER params (`()V` for a plain enum) — javap reads it to hide the synthetic `(String,int)`.
    // These three together make a plain enum's `<init>` byte-identical to kotlinc.
    let src = "enum class Color { RED, GREEN, BLUE }\nfun box(): String = \"OK\"\n";
    let Some(cs) = classes(src) else {
        return;
    };
    let ci = class_of(&cs, "Color").expect("Color class");
    let ctor = ci
        .methods
        .iter()
        .find(|m| m.name == "<init>")
        .expect("<init>");
    assert_eq!(
        ctor.access & 0x1000,
        0,
        "enum ctor must NOT be ACC_SYNTHETIC"
    );
    assert_ne!(ctor.access & 0x0002, 0, "enum ctor must be ACC_PRIVATE");
    assert_eq!(
        ctor.signature.as_deref(),
        Some("()V"),
        "enum ctor needs the `()V` generic Signature"
    );
}

#[test]
fn enum_with_ctor_and_method_still_emits_entries() {
    let src = "enum class Planet(val mass: Int) {\n\
        \x20   EARTH(5), MARS(6);\n\
        \x20   fun heavy(): Boolean = mass > 5\n\
        }\n\
        fun box(): String = if (Planet.MARS.heavy()) \"OK\" else \"no\"\n";
    let Some(cs) = classes(src) else {
        return;
    };
    let ci = class_of(&cs, "Planet").expect("Planet class");
    assert!(ci.fields.iter().any(|f| f.name == "$ENTRIES"));
    assert!(ci.methods.iter().any(|m| m.name == "getEntries"));
    assert!(ci.methods.iter().any(|m| m.name == "$values"));
    if let Some(box_class) = common::find_box_class(&cs) {
        let stdlib = common::stdlib_jar();
        assert_eq!(
            common::run_box(&cs, &box_class, &[stdlib]).as_deref(),
            Some("OK")
        );
    }
}

#[test]
fn enum_entries_stays_visible_through_a_companion_value() {
    const SRC: &str = "\
enum class Mode(val state: String) {\n\
    A(\"a\"), B(\"b\");\n\
    companion object {\n\
        fun fromName(name: String): Mode? = Mode.entries.find { it.state == name }\n\
        fun text() = Mode.entries.joinToString { it.state }\n\
    }\n\
}\n\
fun listed() = Mode.entries.joinToString { it.state }\n\
fun box(): String {\n\
    if (listed() != \"a, b\") return \"listed\"\n\
    if (Mode.text() != \"a, b\") return \"text\"\n\
    if (Mode.fromName(\"b\") != Mode.B) return \"find\"\n\
    return \"OK\"\n\
}\n";
    common::expect_box_same_as_kotlinc(SRC, "enum_companion_entries");
}

#[test]
fn a_companion_member_named_entries_stays_on_the_companion() {
    const SRC: &str = "\
enum class Shadow {\n\
    A;\n\
    companion object {\n\
        val entries = 1\n\
    }\n\
}\n\
fun box(): String {\n\
    if (Shadow.entries.size != 1) return \"size\"\n\
    if (Shadow.Companion.entries != 1) return \"companion\"\n\
    return \"OK\"\n\
}\n";
    common::expect_box_same_as_kotlinc(SRC, "enum_companion_entries_member");
}

#[test]
fn inferred_enum_entries_outranks_a_companion_member() {
    const SRC: &str = "\
enum class Shadow {\n\
    A;\n\
    companion object {\n\
        val entries = 7\n\
    }\n\
}\n\
fun count() = Shadow.entries.size\n\
fun companionValue() = Shadow.Companion.entries\n\
fun box(): String {\n\
    if (count() != 1) return \"count\"\n\
    if (companionValue() != 7) return \"companion\"\n\
    return \"OK\"\n\
}\n";
    common::expect_box_same_as_kotlinc(SRC, "enum_companion_entries_inferred");
}

#[test]
fn a_local_root_named_like_the_enum_is_not_reinterpreted() {
    const SRC: &str = "\
enum class Mode { A; companion object }\n\
class Holder(val entries: String)\n\
fun box(): String {\n\
    val Mode = Holder(\"OK\")\n\
    return Mode.entries\n\
}\n";
    common::expect_box_same_as_kotlinc(SRC, "enum_entries_shadowed_root");
}

#[test]
fn an_inferred_parameter_root_named_like_the_enum_is_not_reinterpreted() {
    const SRC: &str = "\
enum class Mode { A; companion object }\n\
class Holder(val entries: String)\n\
fun read(Mode: Holder) = Mode.entries\n\
fun box(): String = read(Holder(\"OK\"))\n";
    common::expect_box_same_as_kotlinc(SRC, "enum_entries_shadowed_parameter_root");
}

#[test]
fn prioritized_unqualified_entries_inside_an_enum_beats_an_outer_property() {
    // `enumEntriesCompatibilityCheckPrioritized.kt`: bare `entries` inside the nested enum is the
    // synthetic property. A companion member, a nested object, a constructor property, an own
    // property, and an inherited interface property of that spelling keep their declarations.
    const SRC: &str = "\
// LANGUAGE: +PrioritizedEnumEntries\n\
enum class E0 {\n\
    A1;\n\
    companion object { val entries = \"OK\" }\n\
}\n\
object Shadowing {\n\
    val entries = \"OK\"\n\
    enum class E0 {\n\
        E;\n\
        fun test() = entries\n\
    }\n\
}\n\
enum class E01 {\n\
    ;\n\
    object entries { override fun toString() = \"OK\" }\n\
}\n\
enum class E02(val entries: String) {\n\
    E(\"OK\");\n\
    fun test() = entries\n\
}\n\
var e03Res: String? = null\n\
enum class E03 {\n\
    E(\"OK\");\n\
    constructor(entries: String) { e03Res = entries }\n\
}\n\
enum class E04 {\n\
    E;\n\
    val entries = \"OK\"\n\
    fun test() = entries\n\
}\n\
interface I05 { val entries: String get() = \"OK\" }\n\
enum class E05 : I05 {\n\
    E;\n\
    fun test() = entries\n\
}\n\
fun box(): String {\n\
    if (E0.entries.first().toString() != \"A1\") return \"companion\"\n\
    if (Shadowing.E0.E.test().first().toString() != \"E\") return \"shadow\"\n\
    if (E01.entries.toString() != \"OK\") return \"nested\"\n\
    if (E02.E.test() != \"OK\") return \"ctor-property\"\n\
    E03.E\n\
    if (e03Res != \"OK\") return \"ctor-param\"\n\
    if (E04.E.entries != \"OK\") return \"own-qualified\"\n\
    if (E04.E.test() != \"OK\") return \"own\"\n\
    if (E05.E.test() != \"OK\") return \"interface\"\n\
    return \"OK\"\n\
}\n";
    common::expect_box_same_as_kotlinc(SRC, "enum_entries_unqualified_prioritized");
}

#[test]
fn legacy_unqualified_entries_inside_an_enum_keeps_the_outer_property() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    const SRC: &str = "\
// LANGUAGE: -PrioritizedEnumEntries\n\
enum class E0 {\n\
    A;\n\
    companion object { val entries = \"OK\" }\n\
}\n\
object Shadowing {\n\
    val entries = \"OK\"\n\
    enum class E0 {\n\
        E;\n\
        fun test() = entries\n\
    }\n\
}\n\
fun box(): String {\n\
    if (E0.entries != \"OK\") return \"companion\"\n\
    if (Shadowing.E0.E.test() != \"OK\") return \"shadow\"\n\
    return \"OK\"\n\
}\n";
    if environment_release() >= KotlinVersion::V2_5_0 {
        let retired = common::compiler_diagnostics_with_shared_args(
            &[("EnumEntries.kt", SRC)],
            &[common::stdlib_jar()],
            &["-XXLanguage:-PrioritizedEnumEntries".to_owned()],
        );
        assert_eq!(retired.reference_code, 1, "{}", retired.reference_stderr);
        assert!(retired.reference_stderr.contains(
            "error: the following features cannot be disabled manually, because the version they first appeared in is no longer supported:\nPrioritizedEnumEntries"
        ));
        assert_eq!(retired.krusty_code, retired.reference_code);
        assert_eq!(retired.krusty_stderr, retired.reference_stderr);
        return;
    }
    common::expect_box_same_as_kotlinc(SRC, "enum_entries_unqualified_legacy");
}

#[test]
fn prioritized_unqualified_entries_write_does_not_fall_through_to_an_outer_var() {
    const SRC: &str = "\
// LANGUAGE: +PrioritizedEnumEntries\n\
object Holder {\n\
    var entries: Any = \"outer\"\n\
    enum class Choice {\n\
        One;\n\
        fun overwrite() { entries = \"changed\" }\n\
    }\n\
}\n";
    let result = common::compiler_diagnostics(&[("Write.kt", SRC)], &[common::stdlib_jar()]);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(
        common::compiler_errors(&result.krusty_stderr),
        common::compiler_errors(&result.reference_stderr),
        "a read-only property on the nearest tower rung must terminate write lookup"
    );
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
}

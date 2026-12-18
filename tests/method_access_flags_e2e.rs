//! Method access flags kotlinc derives from a declaration's shape. `ACC_VARARGS` marks a method
//! whose LAST physical parameter is its declared `vararg`, so Java can pass it in element form.
//! `ACC_FINAL` follows the member's own modality, not its class's. A reifiable function (one with a
//! `reified` type parameter) is `ACC_SYNTHETIC` and carries no nullability annotations.

use super::common;

/// Every placement of a `vararg`: last or not, behind a receiver or captures, on constructors, and
/// ahead of a suspend function's continuation.
const VARARGS: &str = include_str!("box_regressions/varargMethodsRun.kt");

/// Final, open, abstract, overriding and delegated-override members in open, final, abstract and
/// enum classes.
const MODALITY: &str = include_str!("box_regressions/modalityMembersRun.kt");

/// Reifiable functions at every placement: top level, member, companion, extension and private,
/// beside inline and generic functions that are not reifiable.
const REIFIED: &str = include_str!("box_regressions/reifiableFunctionsRun.kt");

#[test]
fn reifiable_functions_are_synthetic_and_unannotated_like_kotlinc() {
    assert_methods_match_kotlinc(
        "Reified",
        REIFIED,
        &["Holder", "Holder$Companion", "ReifiedKt"],
        method_shape,
    );
}

#[test]
fn final_flag_follows_member_modality_like_kotlinc() {
    assert_method_flags_match_kotlinc(
        "Modality",
        MODALITY,
        &[
            "Gauge", "Meter", "Dial", "Probe", "Relay", "Sealed", "Shaft",
        ],
    );
}

#[test]
fn vararg_method_flags_match_kotlinc() {
    assert_method_flags_match_kotlinc("Varargs", VARARGS, &["Crate", "Tier", "Shelf", "VarargsKt"]);
}

/// Visibility of overriding members: an override with NO visibility modifier keeps the overridden
/// member's visibility (transitively down an override chain, and the most permissive one when it
/// overrides several members), an explicit modifier wins, and a declared `protected abstract`
/// member stays protected. Covers functions, properties, an enum-entry body, and a constructor
/// property parameter.
const OVERRIDE_VISIBILITY: &str = include_str!("box_regressions/overrideVisibilityMembersRun.kt");

#[test]
fn override_without_modifier_keeps_overridden_visibility_like_kotlinc() {
    assert_method_flags_match_kotlinc(
        "OverrideVisibility",
        OVERRIDE_VISIBILITY,
        &[
            "Counter",
            "Middle",
            "Simple",
            "Widened",
            "Explicit",
            "Iface",
            "Impl",
            "BothBase",
            "BothIface",
            "Both",
            "PropBase",
            "PropDerived",
            "ParamBase",
            "ParamDerived",
        ],
    );
    // The enum and its entry subclass take the same assertion on every declared member row. Their
    // CONSTRUCTOR rows are left out: kotlinc routes entry construction through a synthetic
    // `DefaultConstructorMarker` constructor krusty does not emit, a pre-existing enum-entry shape
    // gap unrelated to member visibility.
    assert_methods_match_kotlinc(
        "OverrideVisibility",
        OVERRIDE_VISIBILITY,
        &["Mode", "Mode$SLOW"],
        |bytes| {
            method_flags(bytes)
                .into_iter()
                .filter(|(name, _, _)| !name.starts_with('<'))
                .collect()
        },
    );
}

/// A Kotlin subclass in the same package as a Java class whose member is package-private: kotlinc
/// normalizes the inherited package-private visibility to `protected`
/// (`JavaVisibilities.PackageVisibility.normalize()`), on the JVM access flags and in `@Metadata`
/// alike.
const JAVA_PACKAGE_PRIVATE_OVERRIDE: &str = "package j\n\
class Derived : Base() {\n\
    override fun plain() {}\n\
}\n";

#[test]
fn java_package_private_override_inherits_protected_like_kotlinc() {
    let Some((java, _)) = common::javac_compile(
        &[(
            "Base.java".to_string(),
            "package j; public class Base { void plain() {} }".to_string(),
        )],
        &[],
    ) else {
        return;
    };
    let comparison = common::compare_with_kotlinc_plugin_jdk_cp(
        "Derived",
        JAVA_PACKAGE_PRIVATE_OVERRIDE,
        "j/Derived",
        std::slice::from_ref(&java),
        "1.8",
        &[],
    )
    .expect("reference kotlinc and javap are provisioned");
    assert_eq!(
        method_flags(&comparison.krusty_bytes),
        method_flags(&comparison.reference_bytes),
        "j/Derived: methods"
    );
    assert_eq!(
        common::raw_kotlin_metadata(&comparison.krusty_bytes),
        common::raw_kotlin_metadata(&comparison.reference_bytes),
        "j/Derived: @Metadata"
    );
}

/// A protected Java collection parameter is the flexible `(Mutable)X!`. An override written with
/// the mutable face or the read-only face is that member, so a missing visibility modifier inherits
/// `protected` on the JVM access flags and in `@Metadata`. Covers a generic JDK method
/// (`LinkedHashMap.removeEldestEntry`), a generic `List<T>` parameter, its read-only spelling, and
/// a raw `Map.Entry` parameter whose classfile has no `Signature` attribute.
const JAVA_COLLECTION_OVERRIDE: &str = "import java.util.LinkedHashMap\n\
class MutableHost : LinkedHashMap<String, String>() {\n\
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, String>?): Boolean = false\n\
}\n\
class ReadOnlyHost : LinkedHashMap<String, String>() {\n\
    override fun removeEldestEntry(eldest: Map.Entry<String, String>?): Boolean = false\n\
}\n";

const JAVA_COLLECTION_FIXTURE_OVERRIDE: &str = "package j\n\
class MutableTake : ListBox<String>() {\n\
    override fun take(values: MutableList<String>?): Boolean = false\n\
}\n\
class ReadOnlyTake : ListBox<String>() {\n\
    override fun take(values: List<String>?): Boolean = false\n\
}\n\
class RawTake : RawBox() {\n\
    override fun take(eldest: MutableMap.MutableEntry<*, *>?): Boolean = false\n\
}\n";

#[test]
fn java_collection_override_inherits_protected_like_kotlinc() {
    assert_flags_and_metadata("MutableHost", JAVA_COLLECTION_OVERRIDE, "MutableHost", &[]);
    assert_flags_and_metadata(
        "ReadOnlyHost",
        JAVA_COLLECTION_OVERRIDE,
        "ReadOnlyHost",
        &[],
    );
    let Some((java, _)) = common::javac_compile(
        &[
            (
                "ListBox.java".to_string(),
                "package j;\nimport java.util.List;\npublic class ListBox<T> {\n    protected boolean take(List<T> values) { return false; }\n}\n".to_string(),
            ),
            (
                "RawBox.java".to_string(),
                "package j;\nimport java.util.Map;\npublic class RawBox {\n    @SuppressWarnings(\"rawtypes\")\n    protected boolean take(Map.Entry eldest) { return false; }\n}\n".to_string(),
            ),
        ],
        &[],
    ) else {
        return;
    };
    let extra = std::slice::from_ref(&java);
    assert_flags_and_metadata(
        "MutableTake",
        JAVA_COLLECTION_FIXTURE_OVERRIDE,
        "j/MutableTake",
        extra,
    );
    assert_flags_and_metadata(
        "ReadOnlyTake",
        JAVA_COLLECTION_FIXTURE_OVERRIDE,
        "j/ReadOnlyTake",
        extra,
    );
    assert_flags_and_metadata(
        "RawTake",
        JAVA_COLLECTION_FIXTURE_OVERRIDE,
        "j/RawTake",
        extra,
    );
}

fn assert_flags_and_metadata(name: &str, src: &str, class: &str, extra: &[std::path::PathBuf]) {
    let comparison =
        common::compare_with_kotlinc_plugin_jdk_cp(name, src, class, extra, "1.8", &[])
            .expect("reference kotlinc and javap are provisioned");
    assert_eq!(
        method_flags(&comparison.krusty_bytes),
        method_flags(&comparison.reference_bytes),
        "{class}: methods"
    );
    assert_eq!(
        common::raw_kotlin_metadata(&comparison.krusty_bytes),
        common::raw_kotlin_metadata(&comparison.reference_bytes),
        "{class}: @Metadata"
    );
}

/// A body-local classifier's override also keeps the overridden member's visibility: the local
/// class's override plan is published when its declaring body is checked, after the members were
/// predeclared, and `finalize_inherited_statuses` re-reads the corrected header once every body
/// has been.
const LOCAL_OVERRIDE_VISIBILITY: &str = include_str!("box_regressions/localOverrideMembersRun.kt");

#[test]
fn local_override_keeps_overridden_visibility_like_kotlinc() {
    assert_method_flags_match_kotlinc(
        "LocalOverrideVisibility",
        LOCAL_OVERRIDE_VISIBILITY,
        &[
            "Base",
            "LocalOverrideVisibilityKt",
            "LocalOverrideVisibilityKt$box$Local",
        ],
    );
}

/// `ACC_VARARGS` on every vararg member shape: a declared abstract member, an `abstract override`,
/// the concrete override under it, an interface member, an `open` member with its override, and the
/// jvm-default compatibility surface — a default member's `access$…$jd` bridge and `$DefaultImpls`
/// forwarder, republished too on a sub-interface that inherits the default without redeclaring it.
const ABSTRACT_VARARGS: &str = include_str!("box_regressions/abstractVarargMembersRun.kt");

#[test]
fn abstract_vararg_method_flags_match_kotlinc() {
    assert_method_flags_match_kotlinc(
        "AbstractVarargs",
        ABSTRACT_VARARGS,
        &[
            "Printer",
            "IndentingPrinter",
            "ConsolePrinter",
            "Logger",
            "Greeter",
            "Greeter$DefaultImpls",
            "FriendlyGreeter",
            "FriendlyGreeter$DefaultImpls",
            "OpenBase",
            "OpenDerived",
        ],
    );
}

/// An override of an `internal` member keeps `internal` and so stays JVM-public, as kotlinc's
/// does. kotlinc mangles the member's JVM name (`f$main`) and records the mangled name in the
/// `@Metadata` `jvm_signature` extension where krusty keeps the declared name — a pre-existing
/// mangling gap, visible for a declared `internal` member alike — so only each method's descriptor
/// and access flags are compared. The cross-module access rejection is covered by
/// `diagnostics_language_parity_e2e::internal_override_visibility_access_matches_kotlinc_across_modules`.
const INTERNAL_OVERRIDE: &str = include_str!("box_regressions/internalOverrideMembersRun.kt");

#[test]
fn internal_override_stays_jvm_public_like_kotlinc() {
    assert_methods_match_kotlinc(
        "InternalOverride",
        INTERNAL_OVERRIDE,
        &["Base", "Derived", "InternalOverrideKt"],
        |bytes| {
            method_flags(bytes)
                .into_iter()
                .map(|(_, descriptor, flags)| (descriptor, flags))
                .collect()
        },
    );
}

fn assert_method_flags_match_kotlinc(name: &str, src: &str, classes: &[&str]) {
    assert_methods_match_kotlinc(name, src, classes, method_flags);
}

fn assert_methods_match_kotlinc<T: PartialEq + std::fmt::Debug>(
    name: &str,
    src: &str,
    classes: &[&str],
    project: fn(&[u8]) -> Vec<T>,
) {
    let krusty = common::expect_classes_with_stdlib(src, name);
    let dir = common::scratch_dir().expect("scratch directory");
    let path = dir.join(format!("{name}.kt"));
    std::fs::write(&path, src).expect("write source");
    let out = dir.join("ref");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        out.to_string_lossy().into_owned(),
        path.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "{name}: kotlinc failed: {stderr}");
    for class in classes {
        let reference = std::fs::read(out.join(format!("{class}.class")))
            .unwrap_or_else(|_| panic!("kotlinc did not emit {class}"));
        let (_, emitted) = krusty
            .iter()
            .find(|(emitted, _)| emitted == class)
            .unwrap_or_else(|| panic!("krusty did not emit {class}"));
        assert_eq!(project(emitted), project(&reference), "{class}: methods");
    }
}

/// Each method's name, descriptor and access flags, in classfile order.
fn method_flags(bytes: &[u8]) -> Vec<(String, String, u16)> {
    let class = krusty::jvm::classreader::parse_class(bytes).expect("parse class");
    class
        .methods
        .iter()
        .map(|method| {
            (
                method.name.clone(),
                method.descriptor.clone(),
                method.access,
            )
        })
        .collect()
}

/// Each method's name, descriptor, access flags, generic signature and nullability annotations, in
/// classfile order.
fn method_shape(bytes: &[u8]) -> Vec<String> {
    let class = krusty::jvm::classreader::parse_class(bytes).expect("parse class");
    class
        .methods
        .iter()
        .map(|method| {
            format!(
                "{}{} {:#06x} {:?} returns {:?} parameters {:?}",
                method.name,
                method.descriptor,
                method.access,
                method.signature,
                method.return_nullability,
                method.parameter_nullability,
            )
        })
        .collect()
}

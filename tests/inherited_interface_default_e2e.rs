//! Conflicting inherited interface defaults (`KT-36188`).
//!
//! A direct clash of default expressions is rejected. When one default is reached through an
//! intermediate classifier, the call stays legal and uses the `$default` of the declaration found
//! first in a left-to-right depth-first supertype walk.

use super::common;
use std::fs;

const LEFTMOST_A: &str = "interface A {\n\
    fun foo(a: String = \"OK\"): String\n\
}\n\
interface A2 : A\n\
interface B {\n\
    fun foo(a: String = \"Fail\"): String\n\
}\n\
class Impl : A2, B {\n\
    override fun foo(a: String) = a\n\
}\n\
fun box(): String = Impl().foo()\n";

const LEFTMOST_B: &str = "interface A {\n\
    fun foo(a: String = \"OK\"): String\n\
}\n\
interface A2 : A\n\
interface B {\n\
    fun foo(a: String = \"Fail\"): String\n\
}\n\
class Impl : B, A2 {\n\
    override fun foo(a: String) = a\n\
}\n\
fun box(): String = Impl().foo()\n";

const THROUGH_SUBINTERFACE: &str = "interface A {\n\
    fun foo(a: String = \"OK\"): String\n\
}\n\
interface A2 : A\n\
interface B {\n\
    fun foo(a: String = \"Fail\"): String\n\
}\n\
interface C : A2, B\n\
class Impl : C {\n\
    override fun foo(a: String) = a\n\
}\n\
fun box(): String = Impl().foo()\n";

const SPLIT_DEFAULTS: &str = "interface A {\n\
    fun foo(a: String? = \"A\", b: String?): String\n\
}\n\
interface B {\n\
    fun foo(a: String?, b: String? = \"B\"): String\n\
}\n\
class Impl : A, B {\n\
    override fun foo(a: String?, b: String?) = \"$a$b\"\n\
}\n\
fun box(): String = Impl().foo()\n";

fn box_instructions(root: &std::path::Path, class: &str, bytes: &[u8]) -> Vec<String> {
    fs::create_dir_all(root).expect("class directory");
    let class_file = root.join(format!("{class}.class"));
    fs::write(&class_file, bytes).expect("write class");
    let disassembly = common::javap(&["-c", "-p", "-v", &class_file.to_string_lossy()])
        .expect("javap unavailable");
    let instructions = common::method_instructions(&disassembly, "String box();");
    assert!(!instructions.is_empty(), "missing box:\n{disassembly}");
    instructions
}

fn assert_inherited_default(name: &str, src: &str, expected: &str) {
    assert_eq!(
        common::expect_box_run_with_stdlib(src, name),
        expected,
        "{name}"
    );

    let root = common::scratch_dir().expect("scratch directory");
    let reference_dir = root.join("ref");
    fs::create_dir_all(&reference_dir).expect("reference output");
    let source = root.join(format!("{name}.kt"));
    fs::write(&source, src).expect("write fixture");
    let stdlib = common::stdlib_jar();
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
        "-classpath".to_string(),
        stdlib.to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "{name}: kotlinc rejected the fixture: {stderr}");
    let facade = format!("{name}Kt");
    let reference_bytes =
        fs::read(reference_dir.join(format!("{facade}.class"))).expect("kotlinc facade");
    let krusty_bytes = common::expect_classes_with_stdlib(src, name)
        .into_iter()
        .find(|(emitted, _)| emitted == &facade)
        .map(|(_, bytes)| bytes)
        .unwrap_or_else(|| panic!("{name}: krusty did not emit {facade}"));
    let reference = box_instructions(&reference_dir, &facade, &reference_bytes);
    let krusty = box_instructions(&root.join("krusty"), &facade, &krusty_bytes);
    assert_eq!(krusty, reference, "{facade}.box");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_leftmost_intermediate_supertype_supplies_the_default() {
    assert_inherited_default("InheritedDefaultLeft", LEFTMOST_A, "OK");
}

#[test]
fn the_first_listed_supertype_supplies_the_default() {
    assert_inherited_default("InheritedDefaultRight", LEFTMOST_B, "Fail");
}

#[test]
fn a_subinterface_keeps_its_leftmost_inherited_default() {
    assert_inherited_default("InheritedDefaultSub", THROUGH_SUBINTERFACE, "OK");
}

#[test]
fn split_defaults_use_the_leftmost_provider_and_its_complete_mask() {
    assert_inherited_default("InheritedDefaultSplit", SPLIT_DEFAULTS, "Anull");
}

const INTERMEDIATE_CLASS_WITH_INTERFACE: &str = "interface A {\n\
    fun foo(foo: Any? = \"A\"): String\n\
}\n\
interface B {\n\
    fun foo(foo: Any? = \"B\"): String\n\
}\n\
open class B2 : B {\n\
    override fun foo(foo: Any?): String = \"B2:$foo\"\n\
}\n\
open class C : B2(), A {\n\
    final override fun foo(foo: Any?): String = \"C:$foo\"\n\
}\n\
fun box(): String {\n\
    val c = C()\n\
    val a: A = c\n\
    return if (a.foo() == \"C:A\" && c.foo() == \"C:B\") \"OK\" else \"fail\"\n\
}\n";

const OPEN_CLASS_HIERARCHY_WITH_INTERFACE: &str = "open class B1 {\n\
    open fun foo(x: Int = 1): Int = x\n\
}\n\
open class B2 : B1() {\n\
    override fun foo(x: Int): Int = x + 10\n\
}\n\
interface A {\n\
    fun foo(x: Int = 2): Int\n\
}\n\
open class C : B2(), A {\n\
    final override fun foo(x: Int): Int = x + 100\n\
}\n\
fun box(): String {\n\
    val c = C()\n\
    val a: A = c\n\
    return if (a.foo() == 102 && c.foo() == 101) \"OK\" else \"fail\"\n\
}\n";

const TWO_INTERMEDIATE_INTERFACES: &str = "interface A {\n\
    fun foo(x: Int = 1): Int\n\
}\n\
interface B {\n\
    fun foo(x: Int = 2): Int\n\
}\n\
interface A2 : A {\n\
    override fun foo(x: Int): Int = x\n\
}\n\
interface B2 : B {\n\
    override fun foo(x: Int): Int = x\n\
}\n\
class C : A2, B2 {\n\
    override fun foo(x: Int): Int = x + 10\n\
}\n\
fun box(): String = if (C().foo() == 11) \"OK\" else \"fail\"\n";

fn assert_all_classes_byte_identical(name: &str, src: &str, classes: &[&str]) {
    assert_eq!(
        common::expect_box_run_with_stdlib(src, name),
        "OK",
        "{name}"
    );
    for class in classes {
        common::byte_diff_against_kotlinc_cp(name, src, class, &[common::stdlib_jar()])
            .expect("the reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{name}/{class} differs from kotlinc:\n{diff}"));
    }
}

#[test]
fn intermediate_class_override_plus_interface_matches_kotlinc_bytes() {
    assert_all_classes_byte_identical(
        "IntermediateClassWithInterfaceDefault",
        INTERMEDIATE_CLASS_WITH_INTERFACE,
        &[
            "A",
            "B",
            "B2",
            "C",
            "IntermediateClassWithInterfaceDefaultKt",
        ],
    );
}

#[test]
fn open_class_hierarchy_plus_interface_matches_kotlinc_bytes() {
    assert_all_classes_byte_identical(
        "OpenClassHierarchyDefault",
        OPEN_CLASS_HIERARCHY_WITH_INTERFACE,
        &["A", "B1", "B2", "C", "OpenClassHierarchyDefaultKt"],
    );
}

#[test]
fn two_intermediate_interface_overrides_match_kotlinc_bytes() {
    assert_all_classes_byte_identical(
        "TwoIntermediateInterfacesDefault",
        TWO_INTERMEDIATE_INTERFACES,
        &[
            "A",
            "B",
            "A2",
            "B2",
            "C",
            "TwoIntermediateInterfacesDefaultKt",
        ],
    );
}

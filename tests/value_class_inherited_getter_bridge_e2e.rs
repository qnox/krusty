//! Differential bytecode and execution tests for classes inheriting a final value-class
//! property getter to satisfy a direct or generic interface.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassInheritedGetterBridge.kt");

const LIBRARY_SRC: &str = r#"
@JvmInline value class OpId(val value: String)
interface Operation { val id: OpId }
open class Base { val id: OpId = OpId("x") }
"#;

const LIBRARY_CONSUMER_SRC: &str = r#"
interface GenId<T> { val id: T }
class D : Base(), GenId<OpId>
class Direct : Base(), Operation
fun box(): String {
    val d: GenId<OpId> = D()
    val direct: Operation = Direct()
    return if (d.id.value == "x" && direct.id.value == "x") "OK" else "Fail: ${d.id.value} ${direct.id.value}"
}
"#;

const SAME_MODULE_BASE_SRC: &str = r#"
@JvmInline value class OpId(val value: String)
open class Base { val id: OpId = OpId("x") }
"#;

const SAME_MODULE_MAIN_SRC: &str = r#"
interface GenId<T> { val id: T }
class CrossD : Base(), GenId<OpId>
open class SameBase { val id: OpId = OpId("y") }
class SameD : SameBase(), GenId<OpId>
fun box(): String {
    val c: GenId<OpId> = CrossD()
    val s: GenId<OpId> = SameD()
    return if (c.id.value == "x" && s.id.value == "y") "OK" else "Fail: ${c.id.value} ${s.id.value}"
}
"#;

#[test]
fn a_bridge_to_an_inherited_value_class_getter_calls_its_mangled_name() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassInheritedGetterBridge",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassInheritedGetterBridgeKt",
            "V",
            "FromInterface",
            "FromStored",
            "FromComputed",
            "FromDistantInterface",
            "Impl",
            "DelegatedNew",
            "DelegatedParam",
            "ImplSub",
            "DelegatedSub",
            "AbstractDelegated",
            "ConcreteDelegated",
        ],
    );
}

#[test]
fn library_final_value_class_getter_inherited_by_generic_and_direct_interfaces() {
    let lib = common::kotlinc_library(LIBRARY_SRC).expect("reference kotlinc compiles library");
    let report = common::classes_against_kotlinc_module_cp(
        &[("Main.kt", LIBRARY_CONSUMER_SRC)],
        std::slice::from_ref(&lib),
    );
    assert_eq!(report.differences(), Vec::<String>::new());
    let output = common::compile_and_run_box(
        LIBRARY_CONSUMER_SRC,
        "Main",
        &[lib, common::stdlib_jar()],
        None,
    );
    assert_eq!(output, Some("OK".to_string()));
}

#[test]
fn same_module_final_value_class_getter_inherited_across_files_and_same_file() {
    let report = common::classes_against_kotlinc_module(&[
        ("Base.kt", SAME_MODULE_BASE_SRC),
        ("Main.kt", SAME_MODULE_MAIN_SRC),
    ]);
    assert_eq!(report.differences(), Vec::<String>::new());
    let output = common::compile_and_run_box_files(
        &[
            ("Base.kt", SAME_MODULE_BASE_SRC),
            ("Main.kt", SAME_MODULE_MAIN_SRC),
        ],
        &[common::stdlib_jar()],
        None,
    );
    assert_eq!(output, Some("OK".to_string()));
}

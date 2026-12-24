//! An anonymous object declared in an interface companion initializer loads `$$INSTANCE`.
//!
//! The interface's `Companion` field is assigned only after the companion `<clinit>` returns, so a
//! `getstatic` of that field from the object is still null. A class companion publishes `Companion`
//! before its initializers run, and the object keeps that published field.
use super::common::{
    self, compare_with_kotlinc_plugin, expect_box_same_as_kotlinc, method_instructions,
};

const SRC: &str = r#"
class Payload(val text: String)
class Probe

inline fun Probe.read(block: Probe.() -> String): String = block()

interface Test {
    companion object {
        val x = Payload("O")
        val y1 = Test.x.text
        val y2 = Probe().read { x.text }
        val y3: String
        init {
            fun localFun() = x.text
            y3 = localFun()
        }
        fun method() = x.text
        val y4 = method()
        val anonObject = object {
            override fun toString() = x.text
        }
        val y5 = anonObject.toString()
    }
}

annotation class Anno {
    companion object {
        val x = Payload("K")
        val y1 = Anno.x.text
        val y2 = Probe().read { x.text }
        val y3: String
        init {
            fun localFun() = x.text
            y3 = localFun()
        }
        fun method() = x.text
        val y4 = method()
        val anonObject = object {
            override fun toString() = x.text
        }
        val y5 = anonObject.toString()
    }
}

class Holder {
    companion object {
        val x = Payload("C")
        val anonObject = object {
            override fun toString() = x.text
        }
        val y = anonObject.toString()
    }
}

fun box(): String {
    if (Test.y1 != "O" || Test.y2 != "O" || Test.y3 != "O" || Test.y4 != "O" || Test.y5 != "O") return "Test"
    if (Anno.y1 != "K" || Anno.y2 != "K" || Anno.y3 != "K" || Anno.y4 != "K" || Anno.y5 != "K") return "Anno"
    if (Holder.y != "C") return "Holder"
    return Test.x.text + Anno.x.text
}
"#;

#[test]
fn an_interface_companion_anonymous_object_reads_the_instance() {
    expect_box_same_as_kotlinc(SRC, "InterfaceCompanionAnon");
}

#[test]
fn interface_companion_initializers_follow_backing_storage() {
    let portable = include_str!("box_regressions/interfaceCompanionInitializerOwnership.kt");
    expect_box_same_as_kotlinc(portable, "InterfaceCompanionInitializerOwnership");
    for class in [
        "Computed",
        "Computed$Companion",
        "Stored",
        "Stored$Companion",
        "Constants",
        "Constants$Companion",
    ] {
        assert_same_static_initializer("InterfaceCompanionInitializerOwnership", portable, class);
    }
}

#[test]
fn a_fieldless_interface_companion_initializer_publishes_before_running_local_objects() {
    let portable = include_str!("box_regressions/interfaceCompanionInitializerOwnership.kt");
    let pair = compare_with_kotlinc_plugin(
        "InterfaceCompanionInitializerOwnership",
        portable,
        "Fieldless$Companion$1",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("initializer's anonymous object");
    assert_eq!(
        method_instructions(&pair.krusty, "toString();"),
        method_instructions(&pair.reference, "toString();")
    );
    for disassembly in [&pair.krusty, &pair.reference] {
        let (_, owner) = disassembly
            .lines()
            .find(|line| line.starts_with("EnclosingMethod:"))
            .and_then(|line| line.rsplit_once("//"))
            .expect("anonymous object enclosing class");
        assert_eq!(owner.trim(), "Fieldless");
    }
}

#[test]
fn hoisted_interface_companion_stores_remain_interleaved_with_init_blocks() {
    // PLATFORM-SPECIFIC: @JvmField controls the JVM field owner.
    let source = r#"
fun note(value: String): Int = value.length

interface Hoisted {
    companion object {
        @JvmField val first = note("first")
        init { note("middle") }
        @JvmField val second = note("second")
    }
}
"#;
    for class in ["Hoisted", "Hoisted$Companion"] {
        assert_same_static_initializer("InterfaceCompanionJvmFieldInit", source, class);
    }
}

fn assert_same_static_initializer(stem: &str, source: &str, class: &str) {
    let pair = compare_with_kotlinc_plugin(stem, source, class, &[common::stdlib_jar()], "17", &[])
        .unwrap_or_else(|| panic!("{class} did not compile"));
    assert_eq!(
        method_instructions(&pair.krusty, "static {};"),
        method_instructions(&pair.reference, "static {};"),
        "{class}.<clinit>"
    );
}

#[test]
fn the_anonymous_object_loads_the_companion_instance_field() {
    let cp = [common::stdlib_jar()];
    for class in [
        "Test$Companion$anonObject$1",
        "Anno$Companion$anonObject$1",
        "Holder$Companion$anonObject$1",
    ] {
        let built =
            compare_with_kotlinc_plugin("InterfaceCompanionAnon", SRC, class, &cp, "17", &[])
                .unwrap_or_else(|| panic!("{class} did not compile"));
        assert_eq!(
            method_instructions(&built.krusty, "toString();"),
            method_instructions(&built.reference, "toString();"),
            "{class}.toString"
        );
    }
}

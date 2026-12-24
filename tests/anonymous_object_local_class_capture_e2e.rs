//! An anonymous object that constructs a local class carries what that class captures.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const BOTH: &str =
    include_str!("box_regressions/anonymousObjectCapturesBothShadowedAndHiddenValues.kt");
const SHADOWED: &str =
    include_str!("box_regressions/anonymousObjectConstructsCapturingLocalClassShadowed.kt");
const PROGRAM: &str =
    include_str!("box_regressions/anonymousObjectConstructsCapturingLocalClass.kt");

#[test]
fn an_anonymous_object_constructing_a_capturing_local_class_runs_on_the_jvm() {
    expect_box_ok_with_stdlib(PROGRAM, "AnonymousObjectConstructsCapturingLocalClass");
}

#[test]
fn an_anonymous_object_constructing_a_capturing_local_class_runs_on_native() {
    // The JVM/kotlinc run establishes the expected result before Native is held to it.
    expect_box_ok_with_stdlib(PROGRAM, "AnonymousObjectConstructsCapturingLocalClass");
    expect_native_box(
        PROGRAM,
        "AnonymousObjectConstructsCapturingLocalClass",
        "OK",
    );
}

#[test]
fn a_nearer_variable_of_the_same_name_does_not_hide_the_local_class_capture() {
    expect_box_ok_with_stdlib(SHADOWED, "AnonymousObjectShadowedCapture");
    expect_native_box(SHADOWED, "AnonymousObjectShadowedCapture", "OK");
}

#[test]
fn an_object_captures_both_the_nearer_and_the_hidden_variable_of_one_name() {
    expect_box_ok_with_stdlib(BOTH, "AnonymousObjectBothCaptures");
    expect_native_box(BOTH, "AnonymousObjectBothCaptures", "OK");
}

#[test]
fn an_anonymous_object_in_constructor_or_enum_entry_beside_nested_class_matches_kotlinc() {
    const SRC: &str =
        include_str!("box_regressions/anonymousObjectInConstructorBesideNestedClass.kt");
    expect_box_ok_with_stdlib(SRC, "AnonymousObjectInConstructorBesideNestedClass");
    const PARITY_SRC: &str = r#"
interface Signal {
    fun fire(): String
}

interface Helper {
    fun ping(): String
}

private var callback: Signal? = null

private fun install(signal: Signal) {
    callback = signal
}

open class AlarmShape(val mode: Mode) {
    enum class Mode { A, B }

    private var note: String = ""

    constructor(tag: String) : this(Mode.A) {
        install(object : Signal {
            override fun fire(): String = "$mode:${tick(tag)}"
        })
    }

    private fun tick(tag: String): String {
        note = tag
        return note
    }
}

open class ConsoleShape protected constructor(val initial: Signal) {
    private inner class Inner {
        fun label(): String = initial.fire()
    }

    constructor(prefix: String) : this(
        object : Signal {
            override fun fire(): String = "$prefix:delegated"
        }
    )

    fun readInner(): String = Inner().label()
}

open class BaseCarrier(val signal: Signal)

open class SuperArgShape(name: String) : BaseCarrier(
    object : Signal {
        override fun fire(): String = "super:$name"
    }
) {
    class Nested {
        fun tag(): String = "nested"
    }
}

open class PrimaryDelegateShape(name: String) : Helper by object : Helper {
    override fun ping(): String = "prim-del:$name"
} {
    class Nested {
        fun tag(): String = "nested"
    }
}
"#;
    let classes =
        super::common::classes_against_kotlinc_module(&[("ConstructorParity.kt", PARITY_SRC)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

//! `UNINITIALIZED_ENUM_ENTRY` and `UNINITIALIZED_ENUM_COMPANION`: an enum entry or an enum's
//! companion object read by code that runs while the entries are being initialized, compared with
//! kotlinc's complete errors. Each program also holds the reads kotlinc accepts beside them.

use super::common;

#[test]
fn an_entry_read_from_entry_arguments_and_bodies_is_uninitialized_from_that_entry_on() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Entries.kt",
        r#"enum class E(val s: String) {
    A("a") { val i1 = B.s; val i2 = A.s },
    B("b") { val i1 = A.s; val i2 = C.s },
    C("c");
}
enum class F(val s: String) {
    P(Q.s), Q("q"), R(P.s)
}
"#,
    )]);
}

#[test]
fn an_entry_read_from_the_enum_class_instance_initialization_is_uninitialized() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Instance.kt",
        r#"enum class E(val s: String) {
    A("a"), B("b"), C("c");
    val x1 = A.s
    val x2 = C.s
    val x3 = E.B.s
    init { println(C.s) }
    fun f() = A.s
    val g: String get() = A.s
    companion object { val z = A.s; fun h() = z }
}
fun top() = E.A
"#,
    )]);
}

#[test]
fn an_entry_read_from_a_secondary_constructor_is_uninitialized() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Constructors.kt",
        r#"package p.q
class Outer {
    enum class N(val s: String) {
        X(Y.s), Y("y");
        constructor() : this(Y.s)
        constructor(x: Int) : this("a") { println(Y.s) }
    }
}
"#,
    )]);
}

#[test]
fn an_entry_of_another_enum_is_initialized_independently() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Cross.kt",
        r#"enum class G { X; val v = H.Y }
enum class H { Y; val v = G.X; val w = H.Y }
"#,
    )]);
}

#[test]
fn a_companion_use_from_the_init_section_is_uninitialized() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Companion.kt",
        r#"enum class SomeEnum(val x: Int) {
    A(companionFun().length),
    B(companionProp.length),
    C(SomeEnum.companionFun().length),
    D(SomeEnum.Companion.companionProp.length),
    E(extensionFun().length);
    val a = companionFun()
    val b = Companion.companionFun()
    init { println(companionProp) }
    constructor() : this(companionFun().length)
    constructor(s: String) : this(1) { println(companionFun()) }
    fun fn() = companionFun()
    companion object {
        val companionProp = "someString"
        fun companionFun(): String = "someString"
    }
}
fun SomeEnum.Companion.extensionFun(): String = companionFun()
"#,
    )]);
}

#[test]
fn only_code_evaluated_in_place_is_part_of_the_initialization() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "InPlace.kt",
        r#"@file:OptIn(ExperimentalContracts::class)

import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

inline fun <T> inPlaceRun(block: () -> T): T {
    contract { callsInPlace(block) }
    return block()
}

fun <T> nonInPlaceRun(block: () -> T): T = block()

enum class Enum(val s: String) {
    A("a") {
        val aInside = foo()
        val bInside = inPlaceRun { foo() }
        val cInside = nonInPlaceRun { foo() }
        val dInside = inPlaceRun { A.s }
        val eInside = nonInPlaceRun { A.s }
        val fInside = { foo() }
    },
    B("b") {
        init {
            val inLocal = object {
                val aObject = foo()
                val bObject = B.s
                fun fn() = foo()
            }
            class Local {
                val aLocal = foo()
                val bLocal = B.s
            }
            fun localFun() = foo() + B.s
        }
    };

    val a = inPlaceRun { foo() }
    val b = nonInPlaceRun { foo() }

    companion object {
        fun foo(): String = "foo()"
    }
}
"#,
    )]);
}

#[test]
fn an_anonymous_object_s_super_arguments_and_delegates_run_during_initialization() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "AnonymousSuper.kt",
        r#"open class Base(val e: Any?)

interface Face {
    fun face(): Int = 1
}

class FaceImpl(val e: Any?) : Face

enum class E {
    A, B;

    val viaSuper = object : Base(A) {}
    val viaDelegate = object : Face by FaceImpl(B) {}
    val viaCompanion = object : Base(foo()) {
        val inside = foo()
    }

    companion object {
        fun foo(): Int = 1
    }
}
"#,
    )]);
}

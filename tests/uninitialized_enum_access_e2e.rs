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

#[test]
fn the_companion_is_read_as_a_receiver_and_not_as_a_value() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Receivers.kt",
        r#"import kotlin.properties.ReadOnlyProperty

fun take(x: Any?) {}
fun <T> id(x: T) = x
fun Any.ext() = 1

enum class A(val f: Any?) {
    R2(Companion),
    R3(A),
    R4(A.Companion),
    R5(kk()),
    R6(A.kk()),
    R7(A.Companion.kk()),
    R8(Companion.v),
    R9(A.v),
    R10(::kk),
    R11(A.Companion::kk),
    R12(A::kk),
    R13(::v),
    R14(with(A) { v }),
    R15(with(A) { kk() }),
    R16(A.run { 1 }),
    R17(A.ext()),
    R18(ext()),
    R19(Companion.hashCode()),
    R20(A.toString()),
    R21(C),
    R22(A.C),
    R23(Companion.C),
    R24(A.Nested),
    R25(A.Nested.n),
    R26(A.Companion.Obj),
    R27(Obj.o),
    R28(id(A).v),
    R29(A.Companion as Any),
    R30((A.Companion).v),
    R31("$A"),
    R32(A == null),
    R33(take(A)),
    R34(A.plus(1)),
    R35(A + 1),
    R36(A[0]),
    R37(A()),
    R38(A.invoke()),
    R39(w),
    R40(w.length),
    R41(Companion::v.get()),
    R42(A.w.length),
    R43(if (true) A else null),
    R44(A.let { it }),
    R45(A.also { }.v),
    ;
    object Nested { const val n = 1 }
    companion object {
        const val C = 1
        val v = 1
        var w = ""
        object Obj { val o = 1 }
        fun kk() = 1
        operator fun plus(x: Int) = 1
        operator fun get(x: Int) = 1
        operator fun invoke() = 1
    }
}
"#,
    )]);
}

#[test]
fn an_operator_applied_to_the_companion_reads_it() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Operators.kt",
        r#"operator fun Any.getValue(t: Any?, p: kotlin.reflect.KProperty<*>) = 1
class Box { operator fun set(x: Any, y: Int) {} ; operator fun contains(x: Any) = true }
enum class A(val f: Any?) {
    X(1);
    init { A.w = "q" }
    init { w = "r" }
    init { A.w += "s" }
    init { A.n++ }
    init { A[0] = 1 }
    init { A += 1 }
    init { for (x in A) {} }
    init { val (a, b) = A }
    val d by A
    val e by Companion
    init { -A }
    init { !A }
    init { 1 in A }
    init { A in Box() }
    init { Box()[A] = 1 }
    init { A < 1 }
    init { A..1 }
    init { A == A }
    init { A === A }
    init { A?.v }
    init { A!!.v }
    init { (A as Any).hashCode() }
    init { A.run { v } }
    init { val l = A::v }
    init { when (A) { Companion -> 1; else -> 2 } }
    init { A ?: 1 }
    init { A infix_ 1 }
    init { val s = "${A.v}" }
    init { A.f() }
    init { val x = A; x.v }
    init { A.fp() }
    init { C.toString() }
    companion object {
        const val C = 1
        val v = 1
        var w = ""
        var n = 1
        val fp: () -> Int = { 1 }
        operator fun set(x: Int, y: Int) {}
        operator fun plusAssign(x: Int) {}
        operator fun iterator(): Iterator<Int> = listOf(1).iterator()
        operator fun component1() = 1
        operator fun component2() = 1
        operator fun unaryMinus() = 1
        operator fun not() = 1
        operator fun contains(x: Int) = true
        operator fun compareTo(x: Int) = 1
        operator fun rangeTo(x: Int) = 1
        infix fun infix_(x: Int) = 1
        val f: () -> Int = { 1 }
    }
}
"#,
    )]);
}

#[test]
fn a_callable_reference_or_an_argument_does_not_read_the_companion() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Values.kt",
        r#"enum class A(val f: Any?) { X(::kk), Y(A.Companion::kk); companion object { fun kk() = 1 } }
enum class E2(val s: Any?) { D(with(E2) { v }); companion object { val v = 1 } }
enum class G(val s: Any?) { C(G), D(G.Companion); companion object }
enum class B1(val x: Int) { A(CC), B(B1.CC), C(B1.Companion.CC); companion object { const val CC = 1 } }
enum class H(val x: Any?) {
    A(H.B), B(H.entries), C(H.values()), D(H.valueOf("A")), F(B);
    var w = 0
    companion object { var n = 0 }
    init { n++ }
    init { n += 1 }
    init { n = 2 }
    init { H.n = 3 }
    init { H.n += 3 }
    init { H.Companion.n++ }
}
"#,
    )]);
}

#[test]
fn a_static_member_and_a_property_call_do_not_read_the_companion() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Statics.kt",
        r#"enum class H(val x: Any?) {
    A(H.values()), B(H.valueOf("A")), C(H.C0), D(H.f()), E(H.v), F(H.C), G(H.Companion.f()), I(Companion.f), J(f());
    init { n++ }
    init { n += 1 }
    init { H += 1 }
    init { n-- }
    init { m[0] = 1 }
    init { m[0] += 1 }
    init { for (x in m) {} }
    init { H.n += 1 }
    companion object {
        var n = 0
        const val C0 = 1
        val v = 1
        val m = IntArray(1)
        val f: () -> Int = { 1 }
        operator fun plusAssign(x: Int) {}
        val C = 1
    }
}
"#,
    )]);
}

#[test]
fn a_member_extension_increment_reads_the_companion_it_extends() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "MemberExtensionWrite.kt",
        r#"enum class M(val x: Int) {
    A(1);
    var Companion.tag: Int
        get() = 0
        set(value) {}
    init {
        tag++
    }
    companion object
}
"#,
    )]);
}

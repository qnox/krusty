interface IFoo

OPTIONAL_JVM_INLINE_ANNOTATION
value class I32(val value: Int) : IFoo

OPTIONAL_JVM_INLINE_ANNOTATION
value class SN(val s: String?) : IFoo

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String) : IFoo

class BoxT<T>(val boxed: T)
class BoxBound<T : IFoo?>(val boxed: T)

fun nullCheckI32(b: BoxT<I32?>): Boolean = b.boxed != null
fun eqNullI32(b: BoxT<I32?>): Boolean = b.boxed == null
fun asAnyI32(b: BoxT<I32?>): Any? = b.boxed
fun asIfaceI32(b: BoxT<I32?>): IFoo? = b.boxed
fun asSelfI32(b: BoxT<I32?>): I32? = b.boxed
fun discardI32(b: BoxT<I32?>) {
    b.boxed
}

fun nullCheckUInt(b: BoxT<UInt?>): Boolean = b.boxed != null
fun asAnyUInt(b: BoxT<UInt?>): Any? = b.boxed
fun asSelfUInt(b: BoxT<UInt?>): UInt? = b.boxed
fun discardUInt(b: BoxT<UInt?>) {
    b.boxed
}

fun nullCheckSN(b: BoxT<SN?>): Boolean = b.boxed != null
fun asAnySN(b: BoxT<SN?>): Any? = b.boxed
fun asIfaceSN(b: BoxT<SN?>): IFoo? = b.boxed

fun nullCheckBoundI32(b: BoxBound<I32?>): Boolean = b.boxed != null
fun asIfaceBoundI32(b: BoxBound<I32?>): IFoo? = b.boxed
fun asSelfBoundI32(b: BoxBound<I32?>): I32? = b.boxed
fun asAnyBoundI32(b: BoxBound<I32?>): Any? = b.boxed

fun fnNullCheckI32(fn: () -> I32?): Boolean = fn() != null
fun fnAsAnyNullableI32(fn: () -> I32?): Any? = fn()
fun fnAsSelfNullableI32(fn: () -> I32?): I32? = fn()
fun fnSelfI32(fn: () -> I32): I32 = fn()
fun fnAsAnyI32(fn: () -> I32): Any = fn()
fun fnAsIfaceI32(fn: () -> I32): IFoo = fn()

fun fnNullCheckUInt(fn: () -> UInt?): Boolean = fn() != null

fun fnSelfS(fn: () -> S): S = fn()
fun fnAsAnyS(fn: () -> S): Any = fn()
fun fnAsIfaceS(fn: () -> S): IFoo = fn()
fun fnNullCheckNullableS(fn: () -> S?): Boolean = fn() != null
fun fnAsAnyNullableS(fn: () -> S?): Any? = fn()
fun fnAsIfaceNullableS(fn: () -> S?): IFoo? = fn()
fun fnAsSelfNullableS(fn: () -> S?): S? = fn()

fun fnSelfSN(fn: () -> SN): SN = fn()
fun fnAsAnySN(fn: () -> SN): Any = fn()
fun fnNullCheckNullableSN(fn: () -> SN?): Boolean = fn() != null

fun nonNullAsAnyI32(b: BoxT<I32>): Any = b.boxed
fun nonNullAsIfaceI32(b: BoxT<I32>): IFoo = b.boxed
fun nonNullAsSelfI32(b: BoxT<I32>): I32 = b.boxed
fun nonNullAsAnyS(b: BoxT<S>): Any = b.boxed
fun nonNullAsIfaceS(b: BoxT<S>): IFoo = b.boxed
fun nonNullAsSelfS(b: BoxT<S>): S = b.boxed

fun box(): String {
    val nullI32 = BoxT<I32?>(null)
    val someI32 = BoxT<I32?>(I32(7))
    if (nullCheckI32(nullI32)) return "fail nullCheckI32(null)"
    if (!nullCheckI32(someI32)) return "fail nullCheckI32(some)"
    if (!eqNullI32(nullI32)) return "fail eqNullI32(null)"
    if (eqNullI32(someI32)) return "fail eqNullI32(some)"
    if (asAnyI32(nullI32) != null) return "fail asAnyI32(null)"
    if (asAnyI32(someI32) != I32(7)) return "fail asAnyI32(some)"
    if (asIfaceI32(nullI32) != null) return "fail asIfaceI32(null)"
    if (asIfaceI32(someI32) != I32(7)) return "fail asIfaceI32(some)"
    if (asSelfI32(nullI32) != null) return "fail asSelfI32(null)"
    if (asSelfI32(someI32) != I32(7)) return "fail asSelfI32(some)"
    discardI32(nullI32)
    discardI32(someI32)

    val nullUInt = BoxT<UInt?>(null)
    val someUInt = BoxT<UInt?>(9u)
    if (nullCheckUInt(nullUInt)) return "fail nullCheckUInt(null)"
    if (!nullCheckUInt(someUInt)) return "fail nullCheckUInt(some)"
    if (asAnyUInt(nullUInt) != null) return "fail asAnyUInt(null)"
    if (asAnyUInt(someUInt) != 9u) return "fail asAnyUInt(some)"
    if (asSelfUInt(nullUInt) != null) return "fail asSelfUInt(null)"
    if (asSelfUInt(someUInt) != 9u) return "fail asSelfUInt(some)"
    discardUInt(nullUInt)
    discardUInt(someUInt)

    val nullSN = BoxT<SN?>(null)
    val emptySN = BoxT<SN?>(SN(null))
    val someSN = BoxT<SN?>(SN("ok"))
    if (nullCheckSN(nullSN)) return "fail nullCheckSN(null)"
    if (!nullCheckSN(emptySN)) return "fail nullCheckSN(empty)"
    if (asAnySN(nullSN) != null) return "fail asAnySN(null)"
    if (asAnySN(emptySN) != SN(null)) return "fail asAnySN(empty)"
    if (asIfaceSN(someSN) != SN("ok")) return "fail asIfaceSN(some)"

    val boundNull = BoxBound<I32?>(null)
    val boundSome = BoxBound<I32?>(I32(11))
    if (nullCheckBoundI32(boundNull)) return "fail nullCheckBoundI32(null)"
    if (!nullCheckBoundI32(boundSome)) return "fail nullCheckBoundI32(some)"
    if (asIfaceBoundI32(boundSome) != I32(11)) return "fail asIfaceBoundI32"
    if (asSelfBoundI32(boundSome) != I32(11)) return "fail asSelfBoundI32"
    if (asAnyBoundI32(boundSome) != I32(11)) return "fail asAnyBoundI32"

    if (fnNullCheckI32 { null }) return "fail fnNullCheckI32(null)"
    if (!fnNullCheckI32 { I32(1) }) return "fail fnNullCheckI32(some)"
    if (fnAsAnyNullableI32 { null } != null) return "fail fnAsAnyNullableI32"
    if (fnAsSelfNullableI32 { I32(2) } != I32(2)) return "fail fnAsSelfNullableI32"
    if (fnSelfI32 { I32(3) } != I32(3)) return "fail fnSelfI32"
    if (fnAsAnyI32 { I32(4) } != I32(4)) return "fail fnAsAnyI32"
    if (fnAsIfaceI32 { I32(5) } != I32(5)) return "fail fnAsIfaceI32"

    if (fnNullCheckUInt { null }) return "fail fnNullCheckUInt(null)"
    if (!fnNullCheckUInt { 5u }) return "fail fnNullCheckUInt(some)"

    if (fnSelfS { S("a") } != S("a")) return "fail fnSelfS"
    if (fnAsAnyS { S("b") } != S("b")) return "fail fnAsAnyS"
    if (fnAsIfaceS { S("c") } != S("c")) return "fail fnAsIfaceS"
    if (fnNullCheckNullableS { null }) return "fail fnNullCheckNullableS(null)"
    if (!fnNullCheckNullableS { S("d") }) return "fail fnNullCheckNullableS(some)"
    if (fnAsAnyNullableS { null } != null) return "fail fnAsAnyNullableS"
    if (fnAsIfaceNullableS { S("e") } != S("e")) return "fail fnAsIfaceNullableS"
    if (fnAsSelfNullableS { S("f") } != S("f")) return "fail fnAsSelfNullableS"

    if (fnSelfSN { SN(null) } != SN(null)) return "fail fnSelfSN"
    if (fnAsAnySN { SN("g") } != SN("g")) return "fail fnAsAnySN"
    if (fnNullCheckNullableSN { null }) return "fail fnNullCheckNullableSN(null)"
    if (!fnNullCheckNullableSN { SN(null) }) return "fail fnNullCheckNullableSN(empty)"

    val boxI32 = BoxT(I32(12))
    if (nonNullAsAnyI32(boxI32) != I32(12)) return "fail nonNullAsAnyI32"
    if (nonNullAsIfaceI32(boxI32) != I32(12)) return "fail nonNullAsIfaceI32"
    if (nonNullAsSelfI32(boxI32) != I32(12)) return "fail nonNullAsSelfI32"

    val boxS = BoxT(S("hi"))
    if (nonNullAsAnyS(boxS) != S("hi")) return "fail nonNullAsAnyS"
    if (nonNullAsIfaceS(boxS) != S("hi")) return "fail nonNullAsIfaceS"
    if (nonNullAsSelfS(boxS) != S("hi")) return "fail nonNullAsSelfS"

    return "OK"
}

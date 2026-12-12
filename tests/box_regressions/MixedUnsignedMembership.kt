// WITH_STDLIB
fun ubUi(x: UByte, a: UInt, b: UInt) = x in a..b
fun uiUb(x: UInt, a: UByte, b: UByte) = x in a..b
fun usUl(x: UShort, a: ULong, b: ULong) = x in a..b
fun ulUi(x: ULong, a: UInt, b: UInt) = x in a..b
fun ubUsNot(x: UByte, a: UShort, b: UShort) = x !in a..b

fun ulUl(x: ULong, a: ULong, b: ULong) = x in a..b
fun constantBounds(x: ULong) = x in UInt.MIN_VALUE..UInt.MAX_VALUE
fun literalBounds(x: ULong) = x in 0U..1U

fun <T : UInt> containsGenericValue(x: T, a: ULong, b: ULong) = x in a..b
fun <T : UInt> containsGenericBounds(x: ULong, a: T, b: T) = x in a..b
fun <T : UInt, U : T> containsChainedBound(x: U, a: ULong, b: ULong) = x in a..b

fun box(): String {
    if (!ubUi(5u, 1u, 9u) || ubUi(200u, 1u, 9u) || ubUi(0u, 1u, 9u)) return "ubUi"
    if (!uiUb(255u, 0u, 255u) || uiUb(256u, 0u, 255u)) return "uiUb"
    if (!usUl(7u, 0uL, 7uL) || usUl(8u, 0uL, 7uL)) return "usUl"
    if (!ulUi(4294967295uL, 0u, 4294967295u) || ulUi(4294967296uL, 0u, 4294967295u)) return "ulUi"
    if (ubUsNot(5u, 1u, 9u) || !ubUsNot(10u, 1u, 9u)) return "ubUsNot"
    if (!ulUl(5uL, 1uL, 9uL) || ulUl(10uL, 1uL, 9uL)) return "ulUl"
    if (!constantBounds(4294967295uL) || constantBounds(4294967296uL)) return "constantBounds"
    if (!literalBounds(1uL) || literalBounds(2uL)) return "literalBounds"
    if (!containsGenericValue(4294967295u, 0uL, 4294967295uL) || containsGenericValue(4294967295u, 0uL, 1uL)) return "genericValue"
    if (!containsGenericBounds(4294967295uL, 0u, 4294967295u) || containsGenericBounds(4294967296uL, 0u, 4294967295u)) return "genericBounds"
    if (!containsChainedBound<UInt, UInt>(4294967295u, 0uL, 4294967295uL)) return "chainedBound"
    return "OK"
}

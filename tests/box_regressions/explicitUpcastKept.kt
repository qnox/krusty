// Written upcasts `x as Supertype` stay in the source; kotlinc emits no `checkcast` for them
// because the operand's static type is already a subtype of the target.

interface Marker

class Impl(val s: String) : Marker, Comparable<Impl> {
    override fun compareTo(other: Impl): Int = s.compareTo(other.s)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val v: Int) : Marker

class Holder(val value: UInt) {
    fun getU(): Comparable<UInt> = value
}

fun comparableOfUInt(holder: Holder): Boolean = holder.getU() != 13u as Comparable<UInt>

fun upcastUIntParam(x: UInt): Comparable<UInt> = x as Comparable<UInt>

fun upcastUIntLiteral(): Comparable<UInt> = 13u as Comparable<UInt>

fun upcastUIntToAny(x: UInt): Any = x as Any

fun upcastNullableUIntToAny(x: UInt?): Any = x as Any

fun upcastNullableUIntToAnyNullable(x: UInt?): Any? = x as Any?

fun upcastNullableUIntToComparable(x: UInt?): Comparable<UInt> = x as Comparable<UInt>

fun upcastNullableULong(x: ULong?): Comparable<ULong>? = x as Comparable<ULong>?

fun upcastToAny(x: String): Any = x as Any

fun upcastNullableToAnyNullable(x: String?): Any? = x as Any?

fun upcastNonNullToAnyNullable(x: String): Any? = x as Any?

fun upcastToInterface(x: Impl): Marker = x as Marker

fun upcastToComparable(x: Impl): Comparable<Impl> = x as Comparable<Impl>

fun upcastGenericList(x: List<String>): Collection<String> = x as Collection<String>

fun upcastGenericNullableList(x: ArrayList<String>?): Collection<String>? = x as Collection<String>?

fun upcastNullableInt(x: Int?): Any? = x as Any?

fun upcastValueClassToMarker(x: Wrapped): Marker = x as Marker

fun upcastValueClassToAny(x: Wrapped): Any = x as Any

fun upcastSmartCast(x: Any): Any {
    if (x is String) return x as CharSequence
    return x as Any
}

fun upcastTypeParameter(x: String): Comparable<String> = x as Comparable<String>

fun <T : Marker> upcastBound(x: T): Marker = x as Marker

fun box(): String {
    if (comparableOfUInt(Holder(13u))) return "FAIL 1"
    if (!comparableOfUInt(Holder(14u))) return "FAIL 2"
    if (upcastUIntParam(3u) != 3u) return "FAIL 21"
    if (upcastUIntLiteral() != 13u) return "FAIL 22"
    if (upcastUIntToAny(4u) != 4u) return "FAIL 23"
    if (upcastNullableUIntToAny(5u) != 5u) return "FAIL 24"
    if (upcastNullableUIntToAnyNullable(null) != null) return "FAIL 25"
    if (upcastNullableUIntToAnyNullable(6u) != 6u) return "FAIL 26"
    if (upcastNullableUIntToComparable(8u) != 8u) return "FAIL 29"
    if (upcastNullableULong(7uL) != 7uL) return "FAIL 27"
    if (upcastNullableULong(null) != null) return "FAIL 28"
    if (upcastToAny("a") != "a") return "FAIL 3"
    if (upcastNullableToAnyNullable(null) != null) return "FAIL 4"
    if (upcastNullableToAnyNullable("b") != "b") return "FAIL 5"
    if (upcastNonNullToAnyNullable("c") != "c") return "FAIL 6"
    val impl = Impl("d")
    if (upcastToInterface(impl) !== impl) return "FAIL 7"
    if (upcastToComparable(impl) !== impl) return "FAIL 8"
    val list = listOf("e")
    if (upcastGenericList(list) !== list) return "FAIL 9"
    if (upcastGenericNullableList(null) != null) return "FAIL 10"
    if (upcastNullableInt(null) != null) return "FAIL 13"
    if (upcastNullableInt(7) != 7) return "FAIL 14"
    if ((upcastValueClassToMarker(Wrapped(8)) as Wrapped).v != 8) return "FAIL 15"
    if ((upcastValueClassToAny(Wrapped(9)) as Wrapped).v != 9) return "FAIL 16"
    if (upcastSmartCast("f") != "f") return "FAIL 17"
    if (upcastSmartCast(1) != 1) return "FAIL 18"
    if (upcastTypeParameter("g") != "g") return "FAIL 19"
    if (upcastBound(impl) !== impl) return "FAIL 20"
    return "OK"
}

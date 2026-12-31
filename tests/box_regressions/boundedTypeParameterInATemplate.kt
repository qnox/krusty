// A template renders the value of a type parameter bounded by a value class or an unsigned type
// as the class does, not as the value that class wraps.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Anything(val value: Any)

fun <T : UInt> alone(value: T) = "$value"
fun <T : UInt> among(value: T) = "n$value m$value"
fun <T : UByte> bytes(value: T) = "n$value"
fun <T : UShort> shorts(value: T) = "n" + value
fun <T : ULong> longs(value: T) = "n" + value
fun <T : UInt?> nullable(value: T) = "n$value"
fun <T : UInt?> asserted(value: T) = "n${value!!}"
fun <T : UInt> optional(value: T?) = "n$value"
fun <T : UInt> element(values: List<T>) = "${values[0]} n${values[0]}"
fun <T : UInt> branch(value: T, other: T, first: Boolean) = "n${if (first) value else other}"

fun <T : Count> count(value: T) = "$value n$value"
fun <T : Count?> nullableCount(value: T) = "$value n$value"
fun <T : Name> name(value: T) = "$value n$value"
fun <T : Name?> nullableName(value: T) = "$value n$value"
fun <T : Name> names(values: List<T>) = "${values[0]} n${values[0]}"
fun <T : Anything> anything(value: T) = "$value n$value"

class Holder<T : UInt>(val value: T) {
    fun text() = "n$value"
}

inline fun <T : UInt> inlined(value: T) = "n$value"

fun box(): String {
    val big = UInt.MAX_VALUE
    val numbers = listOf(
        alone(big), among(big), bytes(listOf<UByte>(200u)[0]), shorts(listOf<UShort>(60000u)[0]),
        longs(ULong.MAX_VALUE), nullable(big), nullable<UInt?>(null), asserted(big), optional(big),
        element(listOf(big)), branch(1u, big, false), Holder(big).text(), inlined(big),
    ).joinToString()
    val expectedNumbers = "4294967295, n4294967295 m4294967295, n200, n60000, " +
        "n18446744073709551615, n4294967295, nnull, n4294967295, n4294967295, " +
        "4294967295 n4294967295, n4294967295, n4294967295, n4294967295"
    if (numbers != expectedNumbers) return numbers
    val classes = listOf(
        count(Count(1)), nullableCount(Count(2)), name(Name("a")), nullableName(Name("b")),
        nullableName<Name?>(null), names(listOf(Name("d"))),
        anything(Anything("e")),
    ).joinToString()
    val expectedClasses = "Count(value=1) nCount(value=1), Count(value=2) nCount(value=2), " +
        "Name(text=a) nName(text=a), Name(text=b) nName(text=b), null nnull, " +
        "Name(text=d) nName(text=d), Anything(value=e) nAnything(value=e)"
    return if (classes == expectedClasses) "OK" else classes
}

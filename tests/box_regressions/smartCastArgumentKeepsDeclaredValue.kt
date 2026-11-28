// A smart-cast stable value passed to a parameter that accepts its declared type is passed as
// itself; only a parameter that needs the narrowed type receives the cast value.

fun takesAny(value: Any?): String = "any:$value"

fun takesInt(value: Int): Int = value + 1

fun takesString(value: String): Int = value.length

fun nullable(x: Int?, y: Any): String {
    if (x == null) return "null"
    return "${y.equals(x)}/${takesAny(x)}/${takesInt(x)}"
}

fun reference(value: Any): String {
    if (value !is String) return "other"
    return "${takesAny(value)}/${takesString(value)}"
}

fun chained(x: Int?): Boolean? = x?.hashCode()?.equals(x)

fun box(): String {
    if (nullable(null, 1) != "null") return "fail null"
    if (nullable(42, 42) != "true/any:42/43") return "fail nullable: " + nullable(42, 42)
    if (reference(7) != "other") return "fail other"
    if (reference("abc") != "any:abc/3") return "fail reference: " + reference("abc")
    if (chained(42) != true) return "fail chained"
    if (chained(null) != null) return "fail chained null"
    return "OK"
}

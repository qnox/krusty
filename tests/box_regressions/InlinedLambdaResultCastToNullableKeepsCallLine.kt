fun fromNonNull(x: String): CharSequence? = run { x }
fun fromNullable(x: String?): CharSequence? = run { x }

fun box(): String {
    if (fromNonNull("OK").toString() != "OK") return "fromNonNull"
    if (fromNullable("OK").toString() != "OK" || fromNullable(null) != null) return "fromNullable"
    return "OK"
}

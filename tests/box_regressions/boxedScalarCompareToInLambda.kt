// A lambda handed to a generic Java-style parameter (`Comparator<in T>`) sees its parameters as
// platform types over the element type. `compareTo` on one of them is still the builtin scalar
// comparison: both operands are unboxed and compared, never the JDK wrapper's own `compareTo`.
fun box(): String {
    val longs = listOf(5L, -3L, 9L, 0L, Long.MIN_VALUE).sortedWith { a, b -> a.compareTo(b) }
    if (longs != listOf(Long.MIN_VALUE, -3L, 0L, 5L, 9L)) return "Long $longs"
    val ints = listOf(5, -3, 9, 0, Int.MIN_VALUE).sortedWith { a, b -> a.compareTo(b) }
    if (ints != listOf(Int.MIN_VALUE, -3, 0, 5, 9)) return "Int $ints"
    val bytes = listOf<Byte>(5, -3, 9, 0).sortedWith { a, b -> a.compareTo(b) }
    if (bytes != listOf<Byte>(-3, 0, 5, 9)) return "Byte $bytes"
    val shorts = listOf<Short>(5, -3, 9, 0).sortedWith { a, b -> a.compareTo(b) }
    if (shorts != listOf<Short>(-3, 0, 5, 9)) return "Short $shorts"
    val doubles = listOf(5.5, -3.5, 9.5, 0.0).sortedWith { a, b -> a.compareTo(b) }
    if (doubles != listOf(-3.5, 0.0, 5.5, 9.5)) return "Double $doubles"
    val floats = listOf(5.5f, -3.5f, 9.5f, 0.0f).sortedWith { a, b -> a.compareTo(b) }
    if (floats != listOf(-3.5f, 0.0f, 5.5f, 9.5f)) return "Float $floats"
    val chars = listOf('z', 'a', '\uFFFF', 'm').sortedWith { a, b -> a.compareTo(b) }
    if (chars != listOf('a', 'm', 'z', '\uFFFF')) return "Char $chars"
    val booleans = listOf(true, false, true).sortedWith { a, b -> a.compareTo(b) }
    if (booleans != listOf(false, true, true)) return "Boolean $booleans"
    return "OK"
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class W(val v: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z<T : Int>(val x: T = 1234 as T) {
    constructor(a: T = 1234 as T, b: Int) : this(a)

    fun read(y: T = 1234 as T): Int = y

    fun readWithExtra(y: T = 1234 as T, extra: Int = 1): Int = y + extra

    fun readWithValue(y: T = 1234 as T, w: W = W(5)): Int = y + w.v

    fun Int.readExt(y: T = 1234 as T, w: W = W(5)): Int = this + y + w.v
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class L<T : Long>(val x: T = 1234L as T) {
    fun read(y: T = 1234L as T): Long = y
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class S<T : String>(val x: T = "foobar" as T)

fun box(): String {
    val z = Z<Int>()
    if (z.x != 1234) return "fail z"
    if (Z<Int>(b = 1).x != 1234) return "fail z secondary"
    if (z.read() != 1234) return "fail z.read()"
    if (z.readWithExtra(y = 7) != 8) return "fail z.readWithExtra(7)"
    if (z.readWithValue() != 1239) return "fail z.readWithValue()"
    with(z) {
        if (10.readExt() != 1249) return "fail z.readExt()"
        if (10.readExt(y = 7) != 22) return "fail z.readExt(y)"
        if (10.readExt(w = W(6)) != 1250) return "fail z.readExt(w)"
    }
    val l = L<Long>()
    if (l.x != 1234L) return "fail l"
    if (l.read() != 1234L) return "fail l.read()"
    if (S<String>().x != "foobar") return "fail s"
    return "OK"
}

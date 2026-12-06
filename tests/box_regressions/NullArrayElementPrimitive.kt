// WITH_STDLIB
// A null `Array<Int?>` element stays null for a reference consumer. A primitive consumer unboxes
// it, and that unbox throws.

fun primitive(n: Int): Int = n

fun box(): String {
    val a = arrayOfNulls<Int>(1)
    val asReference: Any? = a[0]
    if (asReference != null) return "FAIL reference"
    return try {
        primitive(a[0] as Int).toString()
    } catch (e: NullPointerException) {
        "OK"
    }
}

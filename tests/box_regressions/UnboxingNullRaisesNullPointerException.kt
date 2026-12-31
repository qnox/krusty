// WITH_STDLIB
// Unboxing reads a box's value in place, and a null still raises the NullPointerException `!!`
// raises, which an enclosing handler catches; a cast of a null fails too. A present box yields its
// value for every built-in primitive.

fun <T> hold(value: T): T = value

fun npe(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (e: NullPointerException) {
        true
    }

// A cast of a null is a ClassCastException on Wasm and a NullPointerException elsewhere.
fun nullCastFails(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (e: NullPointerException) {
        true
    } catch (e: ClassCastException) {
        true
    }

fun box(): String {
    val b: Byte? = hold<Byte?>(-7)
    val s: Short? = hold<Short?>(-300)
    val i: Int? = hold<Int?>(123456)
    val l: Long? = hold<Long?>(-9000000000L)
    val c: Char? = hold<Char?>('q')
    val z: Boolean? = hold<Boolean?>(true)
    val f: Float? = hold<Float?>(1.5f)
    val d: Double? = hold<Double?>(-2.25)
    if (b!! + 0 != -7) return "Byte ${b}"
    if (s!! + 0 != -300) return "Short ${s}"
    if (i!! != 123456) return "Int ${i}"
    if (l!! != -9000000000L) return "Long ${l}"
    if (c!! != 'q') return "Char ${c}"
    if (!z!!) return "Boolean ${z}"
    if (f!! != 1.5f) return "Float ${f}"
    if (d!! != -2.25) return "Double ${d}"

    val nb: Byte? = hold<Byte?>(null)
    val ns: Short? = hold<Short?>(null)
    val ni: Int? = hold<Int?>(null)
    val nl: Long? = hold<Long?>(null)
    val nc: Char? = hold<Char?>(null)
    val nz: Boolean? = hold<Boolean?>(null)
    val nf: Float? = hold<Float?>(null)
    val nd: Double? = hold<Double?>(null)
    if (!npe { nb!! }) return "null Byte did not raise"
    if (!npe { ns!! }) return "null Short did not raise"
    if (!npe { ni!! }) return "null Int did not raise"
    if (!npe { nl!! }) return "null Long did not raise"
    if (!npe { nc!! }) return "null Char did not raise"
    if (!npe { nz!! }) return "null Boolean did not raise"
    if (!npe { nf!! }) return "null Float did not raise"
    if (!npe { nd!! }) return "null Double did not raise"

    val any: Any? = hold<Any?>(null)
    if (!nullCastFails { val x = any as Int; if (x == 0) return@nullCastFails }) return "null cast to Int did not raise"
    var after = 0
    try {
        after = ni!! + 1
        return "unbox of null fell through"
    } catch (e: NullPointerException) {
        if (e.message != null) return "message ${e.message}"
    }
    if (after != 0) return "assigned after raise"
    return "OK"
}

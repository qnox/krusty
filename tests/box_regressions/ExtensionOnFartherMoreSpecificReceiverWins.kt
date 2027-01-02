interface A
interface B : A
interface C : B

class Y : C, A

fun A.go(): String = "A"
fun B.go(): Int = 1

// The call's receiver reaches `A` before `B`, but the extension on `B` is the more specific one.
val property = Y().go()
fun inferred() = Y().go()
fun declared(): Int = Y().go()

// A default the more specific extension leaves out, and a type parameter on it, do not make it lose.
fun A.defaulted(): String = "A"
fun B.defaulted(x: Int = 0): Int = x + 1
fun <T> List<T>.pick(value: Int, extra: String = ""): String = "list"
fun Any.pick(extra: String = "", value: Int): Int = value

val defaultedResult = Y().defaulted()
val pickResult = listOf(1).pick(value = 1)

fun box(): String {
    val viaDefaulted: Int = defaultedResult
    val viaPick: String = pickResult
    if (viaDefaulted != 1 || viaPick != "list") return "FAIL defaults"

    val viaProperty: Int = property
    val viaInferred: Int = inferred()
    if (viaProperty != 1 || viaInferred != 1 || declared() != 1) return "FAIL"
    return "OK"
}

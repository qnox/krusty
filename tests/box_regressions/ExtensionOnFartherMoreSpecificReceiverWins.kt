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

fun box(): String {
    val viaProperty: Int = property
    val viaInferred: Int = inferred()
    if (viaProperty != 1 || viaInferred != 1 || declared() != 1) return "FAIL"
    return "OK"
}

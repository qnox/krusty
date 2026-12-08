// WITH_STDLIB
// A dependency's template of literal text alone, which its KLIB serializes as a template whose
// parts are all string constants, from another module.
// MODULE: lib
// FILE: Library.kt
package fixture

const val NAME = "lib"

class Failure {
    fun summary(): String = "failed in ${NAME}!"
    fun report(): String = "Please report " + "this incident"
    fun details(): String = "one, " + "two, " + "three"
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val failure = Failure()
    if (failure.summary() != "failed in lib!") return "fail: ${failure.summary()}"
    if (failure.report() != "Please report this incident") return "fail: ${failure.report()}"
    if (failure.details() != "one, two, three") return "fail: ${failure.details()}"
    return "OK"
}

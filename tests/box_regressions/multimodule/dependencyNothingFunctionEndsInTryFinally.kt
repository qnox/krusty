// MODULE: lib
// FILE: Fail.kt
package fixture.nothing

var cleanups = 0

fun fail(code: Int): Nothing {
    val message = "failed"
    try {
        throw IllegalStateException(message)
    } finally {
        cleanups += code
    }
}

fun spin(limit: Int): Nothing {
    var steps = 0
    try {
        while (true) {
            steps++
            if (steps == limit) throw IllegalArgumentException("done")
        }
    } finally {
        cleanups += 10
    }
}

fun check(code: Int): Int {
    try {
        fail(code)
    } catch (e: IllegalStateException) {
        return cleanups
    }
}

fun checkSpin(): Int {
    try {
        spin(3)
    } catch (e: IllegalArgumentException) {
        return cleanups
    }
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.nothing

fun box(): String {
    if (check(1) != 1) return "fail"
    if (checkSpin() != 11) return "spin"
    return "OK"
}

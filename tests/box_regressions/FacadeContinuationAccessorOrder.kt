// WITH_STDLIB
// FILE: Deferred.kt
package deferred

private suspend fun pending(produce: suspend () -> Int): Int {
    val result = produce()
    return result + 1
}

private fun secret(): Int = 41

class Reader {
    fun read(): Int = secret()
}

suspend fun resumeThroughPrivate(produce: suspend () -> Int): Int = pending(produce)

fun checkAccess(): String = if (Reader().read() == 41) "OK" else "FAIL"

// FILE: Direct.kt
package direct

private suspend fun pending(produce: suspend () -> Int): Int {
    val result = produce()
    return result + 1
}

private fun secret(): Int = 41

class Reader {
    suspend fun readPending(produce: suspend () -> Int): Int = pending(produce)
    fun read(): Int = secret()
}

suspend fun resumeThroughPrivate(produce: suspend () -> Int): Int = pending(produce)

fun checkAccess(): String = if (Reader().read() == 41) "OK" else "FAIL"

// FILE: Member.kt
package member

class Outer {
    private suspend fun pending(produce: suspend () -> Int): Int {
        val result = produce()
        return result + 1
    }

    private fun secret(): Int = 41

    inner class Reader {
        fun read(): Int = secret()
    }

    suspend fun resumeThroughPrivate(produce: suspend () -> Int): Int = pending(produce)
}

fun checkAccess(): String = if (Outer().Reader().read() == 41) "OK" else "FAIL"

// FILE: Main.kt
fun box(): String {
    check(deferred.checkAccess() == "OK")
    check(direct.checkAccess() == "OK")
    check(member.checkAccess() == "OK")
    return "OK"
}

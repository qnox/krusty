// MODULE: scopes
// FILE: Scopes.kt
package scopes

open class Scope {
    var top: (() -> Unit)? = null

    inline fun defer(crossinline block: () -> Unit) {
        val previous = top
        top = {
            try {
                block()
            } finally {
                previous?.invoke()
            }
        }
    }
}

class Mem : Scope()

inline fun <R> mem(block: Mem.() -> R): R {
    val scope = Mem()
    try {
        return scope.block()
    } finally {
        scope.top?.invoke()
    }
}

// MODULE: user(scopes)
// FILE: User.kt
package user

import scopes.*

fun run(log: StringBuilder): String = mem {
    defer { log.append("a") }
    defer { log.append("b") }
    "v"
}

// MODULE: main(scopes, user)
// FILE: main.kt
import user.run

fun box(): String {
    val log = StringBuilder()
    val result = run(log)
    return if (result == "v" && log.toString() == "ba") "OK" else "FAIL: $result $log"
}

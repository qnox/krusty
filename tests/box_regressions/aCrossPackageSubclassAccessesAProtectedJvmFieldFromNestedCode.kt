// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// A subclass in another package accesses the field directly, from a lambda, and from nested code,
// and reads the hoisted companion field; all of it links and runs.
// FILE: a/Parent.kt
package a

open class Parent {
    @JvmField protected var depth: Int = 0

    companion object {
        @JvmField protected var shared: Int = 7
    }
}
// FILE: b/Child.kt
package b

import a.Parent

class Child : Parent() {
    fun direct(): Int {
        depth += 1
        return depth
    }

    fun fromObject(): Int {
        object : Runnable {
            override fun run() {
                depth += 1
            }
        }.run()
        return depth
    }

    fun fromLambda(): Int {
        val add = { depth += 10 }
        add()
        return depth
    }

    fun companionRead(): Int = shared

    inner class Nested {
        fun read(): Int = depth
    }
}

fun box(): String {
    val child = Child()
    if (child.direct() != 1) return "direct"
    if (child.fromObject() != 2) return "object"
    if (child.fromLambda() != 12) return "lambda"
    if (child.companionRead() != 7) return "companion"
    if (child.Nested().read() != 12) return "nested"
    return "OK"
}

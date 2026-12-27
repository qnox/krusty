// An object and a companion whose initializers throw, read twice from another module: each read
// throws, as it does in the module that declares them.

// MODULE: lib
// FILE: Library.kt
package fixture

object Broken {
    val value: Int = error("object boom")
}

class Owner {
    companion object {
        val value: Int = error("companion boom")
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    var objectFailures = 0
    var companionFailures = 0
    repeat(2) {
        try {
            Broken.value
        } catch (e: Throwable) {
            objectFailures++
        }
        try {
            Owner.value
        } catch (e: Throwable) {
            companionFailures++
        }
    }
    if (objectFailures != 2) return "fail object: $objectFailures"
    if (companionFailures != 2) return "fail companion: $companionFailures"
    return "OK"
}

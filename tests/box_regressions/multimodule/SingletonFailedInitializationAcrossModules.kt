// FIX_KOTLINC_DEFECTS: WasmPublishesObjectWhoseInitializerFailed
// An object or a companion whose initializer throws, read twice from another module, fails each
// read: a failed initialization is never published as a built singleton. The exception differs by
// platform (the JVM rethrows a different one on the second read), so only the failure is asserted.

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

fun fails(read: () -> Int): Boolean =
    try {
        read()
        false
    } catch (e: Throwable) {
        true
    }

fun box(): String {
    val objects = listOf(fails { Broken.value }, fails { Broken.value })
    if (objects != listOf(true, true)) return "object: $objects"
    val companions = listOf(fails { Owner.value }, fails { Owner.value })
    if (companions != listOf(true, true)) return "companion: $companions"
    return "OK"
}

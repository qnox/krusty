// MODULE: m1
// FILE: m1.kt
package pkg

fun lib(): Int = 1

// MODULE: m2(m1)
// FILE: box.kt
package pkg

fun box(): String {
    if (lib() != 1) return "lib"
    return if (KotlinVersion.CURRENT.isAtLeast(1, 0)) "OK" else "version"
}

// LANGUAGE: +CompanionBlocksAndExtensions
// FILE: A.kt
package store

class A {
    companion {
        var w: String = ""; internal set
        internal var v: String = ""
        @PublishedApi internal var published: String = ""
        internal fun f(): String = "!"
    }
}

internal fun sameFileReference(): String {
    val ref = A::v
    ref.set("K")
    return ref.get()
}

// FILE: Main.kt
package store

fun box(): String {
    val ref = A::w
    ref.set("O")
    A.published = "P"
    val r = ref.get() + sameFileReference() + A.f() + A.published
    return if (r == "OK!P") "OK" else r
}

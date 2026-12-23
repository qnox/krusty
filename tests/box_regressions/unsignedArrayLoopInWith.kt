@file:OptIn(ExperimentalUnsignedTypes::class)

import kotlin.jvm.JvmInline

fun sumInWith(xs: UIntArray): UInt = with(xs) {
    var sum = 0u
    for (x in xs) {
        sum += x
    }
    sum
}

fun indexedInWith(xs: UIntArray): String = with(xs) {
    var s = ""
    for ((i, x) in withIndex()) {
        s += "$i=$x;"
    }
    s
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

fun nameInWith(name: Name): Int {
    return with(name) { 1 }
}

fun lengthInWith(xs: UIntArray): Int {
    return with(xs) { 1 }
}

fun box(): String {
    if (nameInWith(Name("a")) != 1 || lengthInWith(uintArrayOf(1u)) != 1) return "fail with"

    if (sumInWith(uintArrayOf(1u, 2u, 3u)) != 6u) return "fail sum"
    val indexed = indexedInWith(uintArrayOf(7u, 8u))
    if (indexed != "0=7;1=8;") return "fail indexed: $indexed"
    return "OK"
}
